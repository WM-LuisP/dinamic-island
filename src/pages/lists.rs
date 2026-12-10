//! Páginas que son una lista: Wi-Fi, Bluetooth, medios extraíbles, avisos, portapapeles y tareas en curso.
use super::{copy, page_box, settings, Page};
use crate::core::core;
use crate::services::{modes::Drives, net::Net};
use crate::ui::bubbles::activities;
use crate::ui::w::*;
use crate::util::ago;
use crate::window::Win;
use gtk::{gio, prelude::*, Align, Label};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn wifi(w: &'static Win) -> Page {
    let sw = Switch::new(|on| core().wifi.set_enabled(on));
    let root = page_box(w, "Wi-Fi", Some(sw.w.upcast_ref()), "home");
    let status = label("", "dim");
    root.add_(&status);
    let list = vbox(2);
    root.add_(&scroller(&list, 230));
    let asked: Rc<RefCell<Option<Net>>> = Rc::default(); // red de la que se está pidiendo la contraseña
    let (pw, entry) = (hbox(8), gtk::Entry::new());
    entry.set_hexpand(true);
    entry.set_visibility(false);
    let send = {
        let (asked, pw, entry) = (asked.clone(), pw.clone(), entry.clone());
        move || {
            let net = asked.take();
            if let Some(net) = net {
                core().wifi.connect(&net, Some(&entry.text()));
                entry.set_text("");
                pw.hide();
            }
        }
    };
    let s2 = send.clone();
    entry.connect_activate(move |_| s2());
    pw.fill(&entry);
    pw.add_(&text_button("chip", "Conectar", send));
    pw.show_all();
    pw.hide();
    pw.set_no_show_all(true);
    root.add_(&pw);
    let foot = hbox(8);
    foot.add_(&text_button("chip", "Buscar redes", || core().wifi.scan()));
    foot.end(&text_button("chip", "Más ajustes", move || settings(w, "kcm_networkmanagement", "wifi")));
    root.add_(&foot);

    let (a2, pw2, e2) = (asked.clone(), pw.clone(), entry.clone());
    let fill = move || {
        let wf = &core().wifi;
        let on = wf.enabled.get();
        sw.set(on);
        let text = if let Some(b) = &*wf.busy.borrow() {
            format!("Conectando a {b}…")
        } else if let Some(a) = &*wf.active.borrow() {
            format!("Conectado a {a}")
        } else if wf.wired.get() {
            "Conectado por cable".into()
        } else {
            if on { "Sin conexión" } else { "Wi-Fi desactivado" }.into()
        };
        let err = wf.error.borrow().clone();
        set_accent(&status, err.as_ref().map(|_| "red"));
        status.set_text(&err.unwrap_or(text));
        clear(&list);
        let nets = wf.nets.borrow();
        for n in nets.iter().filter(|_| on) {
            let q = match n.signal {
                76.. => "excellent",
                51.. => "good",
                26.. => "ok",
                _ => "weak",
            };
            let sub = if n.inuse { "Conectada" } else if wf.known.borrow().contains(&n.ssid) { "Guardada" } else if n.secure { "Protegida" } else { "Abierta" };
            let cb: Option<Box<dyn Fn()>> = if n.inuse { None } else {
                let (n, asked, pw, entry) = (n.clone(), a2.clone(), pw2.clone(), e2.clone());
                Some(Box::new(move || {
                    if !core().wifi.connect(&n, None) {
                        *asked.borrow_mut() = Some(n.clone());
                        entry.set_placeholder_text(Some(&format!("Contraseña de «{}»", n.ssid)));
                        pw.show();
                        entry.grab_focus();
                        w.refresh();
                    }
                }))
            };
            let extra = if n.secure { vec![icon("changes-prevent-symbolic").upcast()] } else { vec![] };
            list.add_(&row(Row { icon: &format!("network-wireless-signal-{q}-symbolic"), title: &n.ssid, sub, extra,
                                 accent: n.inuse.then_some("blue"), ..Default::default() }, cb));
        }
        if on && nets.is_empty() {
            empty(&list, if wf.scanning.get() { "Buscando redes…" } else { "No se encontraron redes" });
        }
        list.show_all();
    };
    let (a3, e3) = (asked.clone(), entry.clone());
    Page {
        name: "wifi", root, fill: Some(Box::new(fill)), watch: &["wifi"],
        open: Some(Box::new(|| {
            core().wifi.refresh();
            core().wifi.scan();
        })),
        // la contraseña a medio escribir no se queda en el campo
        collapse: Some(Box::new(move || {
            asked.take();
            entry.set_text("");
            pw.hide();
        })),
        typing: Some(Box::new(move || a3.borrow().is_some() && e3.has_focus())),
        ..Default::default()
    }
}

pub fn bt(w: &'static Win) -> Page {
    let sw = Switch::new(|on| core().bt.set_powered(on));
    let root = page_box(w, "Bluetooth", Some(sw.w.upcast_ref()), "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 230));
    let foot = hbox(0);
    foot.end(&text_button("chip", "Añadir dispositivo", move || settings(w, "kcm_bluetooth", "bluetooth")));
    root.add_(&foot);
    let fill = move || {
        let b = &core().bt;
        sw.set(b.powered.get());
        clear(&list);
        if !b.available() {
            empty(&list, "No hay adaptador Bluetooth");
        } else if !b.powered.get() {
            empty(&list, "Bluetooth desactivado");
        } else {
            let devs = b.devices.borrow();
            for d in devs.iter() {
                let mut sub = if b.busy.borrow().contains(&d.path) { "Conectando…" } else if d.connected { "Conectado" } else { "Desconectado · clic para conectar" }.to_owned();
                if let (true, Some(p)) = (d.connected, d.battery) {
                    sub += &format!(" · {p}%");
                }
                let path = d.path.clone();
                list.add_(&row(Row { icon: &d.icon, title: &d.name, sub: &sub, accent: d.connected.then_some("blue"), ..Default::default() },
                               Some(Box::new(move || core().bt.toggle_device(&path)))));
            }
            if devs.is_empty() {
                empty(&list, "No hay dispositivos vinculados");
            }
        }
        list.show_all();
    };
    Page { name: "bt", root, fill: Some(Box::new(fill)), watch: &["bt"], open: Some(Box::new(|| core().bt.refresh())), ..Default::default() }
}

pub fn usb(w: &'static Win) -> Page {
    let root = page_box(w, "Medios extraíbles", None, "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 250));
    let fill = move || {
        clear(&list);
        let vols = core().drives.items();
        for v in &vols {
            let names = v.symbolic_icon().downcast::<gio::ThemedIcon>().map(|i| i.names()).unwrap_or_default();
            let ic = names.first().map_or("drive-removable-media-symbolic", |n| n.as_str());
            let (v1, v2) = (v.clone(), v.clone());
            let ej = button("ctrl", &icon("media-eject-symbolic"), "Expulsar", move || Drives::eject(&v1));
            let sub = if v.get_mount().is_some() { "Montado · clic para abrir" } else { "Clic para montar y abrir" };
            list.add_(&row(Row { icon: ic, title: &v.name(), sub, extra: vec![ej.upcast()], ..Default::default() },
                           Some(Box::new(move || w.collapse_then(|| Drives::open(&v2))))));
        }
        if vols.is_empty() {
            empty(&list, "No hay medios extraíbles conectados");
        }
        list.show_all();
    };
    Page { name: "usb", root, fill: Some(Box::new(fill)), watch: &["usb"], ..Default::default() }
}

pub fn notifs(w: &'static Win) -> Page {
    let clear_btn = text_button("chip danger", "Borrar", || {
        core().notifs.borrow_mut().clear();
        core().unread.set(0);
        core().changed("notifs");
    });
    let root = page_box(w, "Notificaciones", Some(clear_btn.upcast_ref()), "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 290));
    let fill = move || {
        clear(&list);
        let all = core().notifs.borrow();
        for n in all.iter() {
            let title = if n.summary.is_empty() { &n.app } else { &n.summary };
            let body = if n.body.is_empty() { String::new() } else { format!(" — {}", n.body) };
            let (n1, n2) = (n.clone(), n.clone());
            let rm = button("ctrl", &icon("window-close-symbolic"), "Quitar", move || {
                core().notifs.borrow_mut().retain(|x| !Rc::ptr_eq(x, &n1));
                core().changed("notifs");
            });
            list.add_(&row(Row { icon: &n.icon, title, sub: &format!("{} · {}{body}", n.app, ago(n.time)), pixbuf: n.pixbuf.as_ref(),
                                 extra: vec![rm.upcast()], ..Default::default() },
                           Some(Box::new(move || w.collapse_then(|| core().open_notif(&n2))))));
        }
        if all.is_empty() {
            empty(&list, "No hay notificaciones");
        }
        list.show_all();
    };
    let open = || {
        if core().unread.replace(0) > 0 {
            core().refresh();
        }
    };
    Page { name: "notifs", root, fill: Some(Box::new(fill)), watch: &["notifs"], open: Some(Box::new(open)), ..Default::default() }
}

pub fn clip(w: &'static Win) -> Page {
    let clear_btn = text_button("chip danger", "Borrar todo", || core().clip.clear());
    let root = page_box(w, "Portapapeles", Some(clear_btn.upcast_ref()), "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 280));
    let fill = move || {
        clear(&list);
        let items = core().clip.items();
        for t in &items {
            let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
            let (lines, n) = (t.matches('\n').count() + 1, t.chars().count());
            let sub = if lines > 1 { format!("{lines} líneas · {n} caracteres") } else { format!("{n} caracteres") };
            let (t1, t2) = (t.clone(), t.clone());
            let rm = button("ctrl", &icon("window-close-symbolic"), "Quitar", move || core().clip.remove(&t1));
            list.add_(&row(Row { title: &one, sub: &sub, extra: vec![rm.upcast()], ..Default::default() }, Some(Box::new(move || copy(w, &t2)))));
        }
        if items.is_empty() {
            empty(&list, "Copia algo y aparecerá aquí");
        }
        list.show_all();
    };
    Page { name: "clip", root, fill: Some(Box::new(fill)), watch: &["clip"], ..Default::default() }
}

/// Todo lo que la isla tiene en marcha; se llega con la burbuja «+N».
pub fn tasks(w: &'static Win) -> Page {
    let root = page_box(w, "Tareas en curso", None, "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 250));
    let (first, subs) = (Cell::new(true), RefCell::new(Vec::<(&'static str, Label)>::new()));
    let live = move |l: &crate::core::Live| {
        if w.page.get() != "tasks" {
            return first.set(true); // al volver se redibuja con lo que haya entonces
        }
        let acts = activities(core(), l);
        let mut subs = subs.borrow_mut();
        // solo se reconstruye si cambia qué hay en curso (sin parpadeo)
        if first.replace(false) || !subs.iter().map(|s| s.0).eq(acts.iter().map(|a| a.key)) {
            clear(&list);
            subs.clear();
            if acts.is_empty() {
                empty(&list, "No hay tareas en curso");
            }
            for a in &acts {
                let inner = hbox(10);
                inner.add_(&icon_px(&a.icon, 24));
                let txt = vbox(0);
                txt.set_valign(Align::Center);
                let title = if a.label.is_empty() { a.tip.split(" · ").next().unwrap_or(a.key) } else { a.label };
                txt.add_(&label(title, "subtitle"));
                let sub = label(&a.tip, "dim");
                txt.add_(&sub);
                inner.fill(&txt);
                let page = a.page;
                list.add_(&button("row", &inner, "Abrir", move || w.go(page)));
                subs.push((a.key, sub));
            }
            list.show_all();
        }
        for (a, (_, lb)) in acts.iter().zip(subs.iter()) {
            if lb.text() != a.tip {
                lb.set_text(&a.tip);
            }
        }
    };
    Page { name: "tasks", root, live: Some(Box::new(live)), ..Default::default() }
}
