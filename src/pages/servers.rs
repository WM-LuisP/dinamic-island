//! Servidores de desarrollo locales: abrir, detener, reiniciar y relanzar los detenidos.
use super::{page_box, Page};
use crate::core::core;
use crate::services::servers::{join_argv, Docker, Entry, Recent, Server};
use crate::ui::w::*;
use crate::util::{after, ago, hm_at, open_web};
use crate::window::Win;
use gtk::prelude::*;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

fn folder(r: &Recent) -> String {
    Path::new(&r.cwd).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| r.cwd.clone())
}

pub fn servers(w: &'static Win) -> Page {
    // acción que espera el segundo clic (clave) y el aviso compartido
    let confirm: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let hint = label_x("", "dim small", 0.5);
    let ask: Rc<dyn Fn(String, String) -> bool> = {
        let (confirm, hint) = (confirm.clone(), hint.clone());
        Rc::new(move |key, text| {
            if confirm.borrow().as_deref() == Some(key.as_str()) {
                *confirm.borrow_mut() = None;
                hint.set_text("");
                return true;
            }
            *confirm.borrow_mut() = Some(key.clone());
            hint.set_text(&text);
            let (c, h) = (confirm.clone(), hint.clone());
            after(6000, move || {
                if c.borrow().as_deref() == Some(key.as_str()) {
                    *c.borrow_mut() = None;
                    h.set_text("");
                }
            });
            false
        })
    };
    let reset: Rc<dyn Fn()> = {
        let (confirm, hint) = (confirm.clone(), hint.clone());
        Rc::new(move || {
            *confirm.borrow_mut() = None;
            hint.set_text("");
        })
    };
    let scan = button("ctrl", &icon("view-refresh-symbolic"), "Escanear puertos ahora (servidores y Docker)", || {});
    scan.connect_clicked({
        let (h, b, z) = (hint.clone(), scan.clone(), reset.clone());
        move |_| {
            z(); // un escaneo cancela la confirmación pendiente
            b.set_sensitive(false);
            h.set_text("Escaneando puertos…");
            let (h, b) = (h.clone(), b.clone());
            core().servers.scan(move |found| {
                b.set_sensitive(true);
                let text = match found {
                    None => "⚠ No se pudo escanear (falta «ss»)".to_owned(),
                    Some(0) => "Escaneo hecho · nada escuchando".to_owned(),
                    Some(n) => format!("Escaneo hecho · {n} servidor{}", if n == 1 { "" } else { "es" }),
                };
                h.set_text(&text);
                let h = h.clone();
                after(4000, move || {
                    if h.text() == text {
                        h.set_text("");
                    }
                });
            });
        }
    });
    let root = page_box(w, "Servidores locales", Some(scan.upcast_ref()), "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 380));
    root.add_(&hint);

    let open = move |url: String| {
        button("ctrl", &icon("web-browser-symbolic"), "Abrir en el navegador", move || {
            let url = url.clone();
            w.collapse_then(move || {
                open_web(&url);
            });
        })
    };

    let plain_row = {
        let (ask, hint) = (ask.clone(), hint.clone());
        move |s: &Server| {
            let mut extra: Vec<gtk::Widget> = vec![open(s.url.clone()).upcast()];
            if s.mine {
                if let Some(c) = &s.launch {
                    let port = s.port;
                    let (ask, tip, hint) = (ask.clone(), join_argv(c), hint.clone());
                    extra.push(button("ctrl", &icon("view-refresh-symbolic"), &format!("Reiniciar: detener y volver a lanzar {tip}"), move || {
                        if ask(format!("restart:{port}"), format!("Vuelve a pulsar ↻ para reiniciar el servidor del puerto {port}"))
                            && !core().servers.restart(port) {
                            hint.set_text("No sé cómo se arrancó este servidor");
                        }
                    }).upcast());
                }
                let port = s.port;
                let ask = ask.clone();
                extra.push(button("ctrl", &icon("process-stop-symbolic"), "Detener (pide confirmación); la isla recuerda el comando", move || {
                    if ask(format!("stop:{port}"), format!("Vuelve a pulsar ■ para detener el servidor del puerto {port}")) {
                        core().servers.stop(port);
                    }
                }).upcast());
            }
            let mut sub = format!(":{} · {}", s.port, s.kind);
            if let Some(t) = s.started {
                sub += &format!(" · desde las {}", hm_at(t));
            }
            let r = row(Row { icon: "network-server-symbolic", title: &s.name, sub: &sub, accent: s.mine.then_some("green"), extra, ..Default::default() }, None);
            if let Some(c) = &s.launch {
                r.set_tooltip_text(Some(&format!("{}\nen {}", join_argv(c), s.cwd)));
            }
            r
        }
    };

    let docker_row = {
        let ask = ask.clone();
        move |g: &Docker| {
            let mut parts = Vec::new();
            if let Some(p) = g.port {
                parts.push(format!(":{p}"));
            }
            parts.push(g.kind.clone());
            parts.push(if g.containers.len() <= 3 { g.services.join(", ") } else { format!("{} contenedores", g.containers.len()) });
            let sub = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
            let mut extra: Vec<gtk::Widget> = Vec::new();
            if let Some(u) = &g.url {
                extra.push(open(u.clone()).upcast());
            }
            let (key, ask2) = (g.key.clone(), ask.clone());
            extra.push(button("ctrl", &icon("view-refresh-symbolic"), "Reiniciar (docker restart)", move || {
                if ask2(format!("drestart:{key}"), format!("Vuelve a pulsar ↻ para reiniciar {} (docker restart)", key.trim_start_matches("docker:"))) {
                    core().servers.docker_restart(&key);
                }
            }).upcast());
            let (key, ask2) = (g.key.clone(), ask.clone());
            extra.push(button("ctrl", &icon("process-stop-symbolic"), "Detener (docker stop); la isla lo recuerda para volver a arrancarlo", move || {
                if ask2(format!("dstop:{key}"), format!("Vuelve a pulsar ■ para detener {} (docker stop)", key.trim_start_matches("docker:"))) {
                    core().servers.docker_stop(&key);
                }
            }).upcast());
            let r = row(Row { icon: "application-x-addon-symbolic", title: &g.name, sub: &sub, accent: Some("green"), extra, ..Default::default() }, None);
            let ports = if g.ports.is_empty() { String::new() } else {
                format!("\nPuertos: {}", g.ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", "))
            };
            r.set_tooltip_text(Some(&format!("Contenedores: {}{ports}", g.containers.join(", "))));
            r
        }
    };

    let stopped_row = {
        let (hint, reset) = (hint.clone(), reset.clone());
        move |i: usize, r: &Recent| {
            let n = r.docker.len();
            let sub = if !r.docker.is_empty() {
                [
                    r.port.map(|p| format!(":{p}")).unwrap_or_default(),
                    r.kind.replace("Docker Compose", "Compose"),
                    format!("{n} contenedor{}", if n == 1 { "" } else { "es" }),
                    if r.when > 0.0 { ago(r.when) } else { String::new() },
                ].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
            } else {
                [
                    r.port.map(|p| format!(":{p}")).unwrap_or_default(),
                    folder(r),
                    if r.when > 0.0 { ago(r.when) } else { String::new() },
                ].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
            };
            let (h, z) = (hint.clone(), reset.clone());
            let extra: Vec<gtk::Widget> = vec![
                button("ctrl", &icon("media-playback-start-symbolic"),
                       &if r.docker.is_empty() { format!("Relanzar {}", join_argv(&r.argv)) } else { "Arrancar (docker start)".to_owned() },
                       move || {
                    let (ok, msg) = core().servers.relaunch(i);
                    let text = if ok { msg } else { format!("⚠ {msg}") };
                    h.set_text(&text);
                }).upcast(),
                button("ctrl", &icon("window-close-symbolic"), "Olvidar", move || {
                    z();
                    core().servers.forget(i);
                }).upcast(),
            ];
            let title = if r.name.is_empty() { folder(r) } else { r.name.clone() };
            let icon = if r.docker.is_empty() { "network-server-symbolic" } else { "application-x-addon-symbolic" };
            let row = row(Row { icon, title: &title, sub: &sub, extra, ..Default::default() }, None);
            if !r.docker.is_empty() {
                row.set_tooltip_text(Some(&format!("docker start {}", r.docker.join(" "))));
            } else {
                row.set_tooltip_text(Some(&format!("{}\nen {}", join_argv(&r.argv), r.cwd)));
            }
            row
        }
    };

    let fill = move || {
        let sv = &core().servers;
        let rows = sv.all();
        let stopped = sv.stopped();
        clear(&list);
        if !rows.is_empty() && !stopped.is_empty() {
            list.add_(&label(&format!("CORRIENDO · {}", rows.len()), "section"));
        }
        for e in &rows {
            match e {
                Entry::Docker(g) => list.add_(&docker_row(g)),
                Entry::Plain(s) => list.add_(&plain_row(s)),
            }
        }
        if rows.is_empty() {
            empty(&list, "No hay servidores de desarrollo corriendo");
        }
        if !stopped.is_empty() {
            let l = label(&format!("DETENIDOS · {}", stopped.len()), "section");
            l.set_margin_top(6);
            list.add_(&l);
        }
        for (i, r) in &stopped {
            list.add_(&stopped_row(*i, r));
        }
        list.show_all();
    };

    let open_page = reset.clone();
    let collapse = reset.clone();
    let waiting = {
        let confirm = confirm.clone();
        move || confirm.borrow().is_some()
    };
    Page {
        name: "servers", root, fill: Some(Box::new(fill)), watch: &["servers"],
        open: Some(Box::new(move || {
            open_page();
            core().servers.refresh();
        })),
        collapse: Some(Box::new(move || collapse())),
        waiting: Some(Box::new(waiting)),
        ..Default::default()
    }
}
