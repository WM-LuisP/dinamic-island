//! Proyectos: estado git de los repos vigilados y las carpetas que se vigilan.
use super::{page_box, Page};
use crate::core::core;
use crate::services::gitwatch::{self, Status};
use crate::ui::w::*;
use crate::util::{after, ago_long, has, open_path, spawn, wall};
use crate::window::Win;
use gtk::prelude::*;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

const MSG: &str = "Puedes agregar un repo o una carpeta que contenga varios";

fn open_in_editor(path: &str) {
    for ed in ["code", "cursor", "codium", "subl"] {
        if has(ed) {
            spawn(&[ed, path]);
            return;
        }
    }
    open_path(Path::new(path));
}

pub fn projects(w: &'static Win) -> Page {
    // «¿Seguro?»: clave del botón que espera el segundo clic
    let ask: Rc<RefCell<Option<String>>> = Rc::default();
    let msg = label(MSG, "dim small");
    let confirm: Rc<dyn Fn(String, String, Rc<dyn Fn()>)> = {
        let (ask, msg) = (ask.clone(), msg.clone());
        Rc::new(move |key, text, f| {
            let hit = ask.borrow().as_deref() == Some(key.as_str());
            if hit {
                *ask.borrow_mut() = None;
                msg.set_text(MSG);
                set_accent(&msg, None);
                f();
                return;
            }
            *ask.borrow_mut() = Some(key.clone());
            msg.set_text(&text);
            set_accent(&msg, Some("orange"));
            core().changed("git"); // redibuja: ese botón pasa a «¿Seguro?»
            let (a, m) = (ask.clone(), msg.clone());
            after(8000, move || {
                if a.borrow().as_deref() == Some(key.as_str()) {
                    *a.borrow_mut() = None;
                    m.set_text(MSG);
                    set_accent(&m, None);
                    core().changed("git");
                }
            });
        })
    };
    let danger: Rc<dyn Fn(String, &'static str, String, String, Rc<dyn Fn()>) -> gtk::Widget> = {
        let (ask, confirm) = (ask.clone(), confirm.clone());
        Rc::new(move |key, ic, tip, text, f| {
            let hit = ask.borrow().as_deref() == Some(key.as_str());
            if hit {
                let (c, f) = (confirm.clone(), f.clone());
                text_button("chip danger confirm", "¿Seguro?", move || c(key.clone(), String::new(), f.clone())).upcast()
            } else {
                let c = confirm.clone();
                button("ctrl", &icon(ic), &tip, move || c(key.clone(), text.clone(), f.clone())).upcast()
            }
        })
    };
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar (incluye git fetch)",
                         || core().git.refresh(true));
    let root = page_box(w, "Proyectos", Some(refresh.upcast_ref()), "home");
    let body = vbox(2);
    let list = vbox(2);
    body.add_(&list);
    let head = label("CARPETAS VIGILADAS", "section");
    head.set_margin_top(8);
    body.add_(&head);
    let folders = vbox(2);
    body.add_(&folders);
    let ignored = vbox(2);
    body.add_(&ignored);

    let entry_row = hbox(6);
    entry_row.set_margin_top(4);
    let entry = gtk::Entry::new();
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some("Agregar carpeta, p. ej. ~/proyectos"));
    let add: Rc<dyn Fn(Option<String>)> = {
        let (entry, msg) = (entry.clone(), msg.clone());
        Rc::new(move |path| {
            let path = path.unwrap_or_else(|| entry.text().trim().to_owned());
            w.gtk.set_focus(None::<&gtk::Widget>);
            if path.is_empty() {
                msg.set_text("Escribe la ruta de la carpeta o elígela con el botón");
                set_accent(&msg, Some("orange"));
                return;
            }
            match core().git.add_folder(&path) {
                Err(e) => {
                    msg.set_text(&format!("{e}: {}", gitwatch::short(&gitwatch::expand(&path))));
                    set_accent(&msg, Some("orange"));
                }
                Ok(()) => {
                    entry.set_text("");
                    msg.set_text(&format!("Vigilando {}", gitwatch::short(&gitwatch::expand(&path))));
                    set_accent(&msg, Some("green"));
                }
            }
        })
    };
    let choose = {
        let add = add.clone();
        button("ctrl", &icon("folder-open-symbolic"), "Elegir carpeta…", move || {
            let dlg = gtk::FileChooserNative::new(Some("Carpeta a vigilar"), None::<&gtk::Window>,
                                                  gtk::FileChooserAction::SelectFolder, Some("Vigilar"), Some("Cancelar"));
            let docs = gtk::glib::home_dir().join("Documentos");
            if docs.is_dir() {
                dlg.set_current_folder(&docs);
            }
            if dlg.run() == gtk::ResponseType::Accept {
                if let Some(p) = dlg.file().and_then(|f| f.path()) {
                    add(Some(p.to_string_lossy().into_owned()));
                }
            }
            dlg.destroy();
        })
    };
    entry_row.fill(&entry);
    entry_row.add_(&choose);
    entry_row.add_(&text_button("chip", "Agregar", {
        let add = add.clone();
        move || add(None)
    }));
    entry.connect_activate({
        let add = add.clone();
        move |_| add(None)
    });
    body.add_(&entry_row);
    body.add_(&msg);
    root.add_(&scroller(&body, 470));

    let repo_row = {
        let danger = danger.clone();
        move |s: &Status| -> gtk::Widget {
            let p = s.path.clone();
            let disc = danger(format!("repo:{}", s.path), "window-close-symbolic", "Desconectar de la isla".into(),
                              format!("¿Desconectar {}? La isla dejará de vigilarlo. Pulsa «¿Seguro?»", s.name),
                              Rc::new({ let p = p.clone(); move || core().git.disconnect(&p) }));
            if let Some(err) = &s.error {
                return row(Row { icon: "dialog-warning-symbolic", title: &s.name, sub: err, accent: Some("red"),
                                 extra: vec![disc], ..Default::default() }, None).upcast();
            }
            let text = gitwatch::summary(s);
            let accent = if s.conflicts > 0 {
                Some("red")
            } else if s.behind > 0 {
                Some("blue")
            } else if gitwatch::changes(s) > 0 || s.ahead > 0 {
                Some("orange")
            } else {
                None
            };
            let mut sub = format!("{} · {text}", s.branch.as_deref().unwrap_or("?"));
            if let Some(t) = s.last_ts {
                sub += &format!(" · último commit {}", ago_long(t));
            }
            let open = button("ctrl", &icon("folder-open-symbolic"), "Abrir carpeta", {
                let p = p.clone();
                move || w.collapse_then({ let p = p.clone(); move || open_path(Path::new(&p)) })
            });
            let icon = if text == "al día" { "emblem-ok-symbolic" } else { "document-edit-symbolic" };
            row(Row { icon, title: &s.name, sub: &sub, accent, extra: vec![open.upcast(), disc], ..Default::default() },
                Some(Box::new({
                    let p = p.clone();
                    move || w.collapse_then({ let p = p.clone(); move || open_in_editor(&p) })
                })))
            .upcast()
        }
    };

    let folder_row = {
        let danger = danger.clone();
        move |f: &str, n: usize| {
            let unwatch = danger(format!("folder:{f}"), "list-remove-symbolic", "Dejar de vigilar".into(),
                                 format!("¿Dejar de vigilar {f}? Pulsa «¿Seguro?» (no se borra nada del disco)"),
                                 Rc::new({ let f = f.to_owned(); move || core().git.remove_folder(&f) }));
            let sub = format!("{n} repo{}", if n == 1 { "" } else { "s" });
            row(Row { icon: "folder-symbolic", title: f, sub: &sub, extra: vec![unwatch], ..Default::default() }, None)
        }
    };

    let fill = {
        let (list, folders, ignored, msg) = (list.clone(), folders.clone(), ignored.clone(), msg.clone());
        move || {
            let g = &core().git;
            let repos = g.repos();
            clear(&list);
            if !repos.is_empty() {
                let dirty = repos.iter().filter(|s| s.error.is_none() && gitwatch::summary(s) != "al día").count();
                let extra = if dirty > 0 { format!(" · {dirty} con pendientes") } else { String::new() };
                list.add_(&label(&format!("REPOS · {}{extra}", repos.len()), "section"));
            }
            for s in &repos {
                list.add_(&repo_row(s));
            }
            if repos.is_empty() {
                empty(&list, if g.updated().is_none() { "Buscando repos…" } else { "No hay repos en las carpetas vigiladas" });
            }
            clear(&folders);
            for f in g.folders() {
                let base = gitwatch::expand(&f);
                let n = repos.iter().filter(|s| s.path == base || s.path.starts_with(&format!("{base}/"))).count();
                folders.add_(&folder_row(&f, n));
            }
            clear(&ignored);
            let gone = g.ignored();
            if !gone.is_empty() {
                let h = label(&format!("DESCONECTADOS · {}", gone.len()), "section");
                h.set_margin_top(8);
                ignored.add_(&h);
            }
            for p in &gone {
                let (m, p2) = (msg.clone(), p.clone());
                let back = text_button("chip", "Volver a conectar", move || {
                    core().git.reconnect(&p2);
                    m.set_text(&format!("Conectado de nuevo {}", gitwatch::short(&p2)));
                    set_accent(&m, Some("green"));
                });
                let name = Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty()).unwrap_or_else(|| p.clone());
                let sub = format!("{} · la isla no lo vigila", gitwatch::short(p));
                ignored.add_(&row(Row { icon: "action-unavailable-symbolic", title: &name, sub: &sub,
                                        extra: vec![back.upcast()], ..Default::default() }, None));
            }
            list.show_all();
            folders.show_all();
            ignored.show_all();
        }
    };

    let reset = {
        let (ask, msg) = (ask.clone(), msg.clone());
        move || {
            if ask.borrow_mut().take().is_some() {
                msg.set_text(MSG);
                set_accent(&msg, None);
            }
        }
    };
    let waiting = {
        let ask = ask.clone();
        move || ask.borrow().is_some()
    };
    let collapse = reset.clone();
    Page {
        name: "projects", root, fill: Some(Box::new(fill)), watch: &["git"],
        open: Some(Box::new(|| {
            let g = &core().git;
            if g.updated().is_none_or(|t| wall() - t > 20.0) {
                g.refresh(false);
            }
        })),
        collapse: Some(Box::new(collapse)),
        waiting: Some(Box::new(waiting)),
        ..Default::default()
    }
}
