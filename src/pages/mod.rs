//! Páginas del panel: piezas comunes y registro.
#![allow(clippy::type_complexity)]
pub mod capture;
mod github;
mod home;
mod lists;
mod more;
mod power;
mod projects;
mod servers;
mod time;
mod tools;
mod weather;

use crate::core::{core, Live};
use crate::ui::w::*;
use crate::util::{has, hm, spawn};
use crate::window::Win;
use gtk::{prelude::*, Align, Widget};
use std::cell::RefCell;

pub type PageName = &'static str;

#[derive(Default)]
pub struct Page {
    pub name: PageName,
    pub root: gtk::Box,
    /// redibuja cuando cambia alguno de los datos de `watch`
    pub fill: Option<Box<dyn Fn()>>,
    pub watch: &'static [&'static str],
    pub seen: RefCell<Option<Vec<u64>>>,
    /// al entrar en la página
    pub open: Option<Box<dyn Fn()>>,
    /// en cada refresco (lo que cambia cada segundo)
    pub live: Option<Box<dyn Fn(&Live)>>,
    /// al cerrarse el panel
    pub collapse: Option<Box<dyn Fn()>>,
    /// el usuario está escribiendo: no arrastrar la isla
    pub typing: Option<Box<dyn Fn() -> bool>>,
    /// espera un segundo clic: no cerrar tan rápido
    pub waiting: Option<Box<dyn Fn() -> bool>>,
}

pub fn build(w: &'static Win) -> Vec<Page> {
    let mut v = vec![
        home::home(w), more::more(w), lists::wifi(w), lists::bt(w), lists::usb(w), lists::notifs(w), lists::clip(w), lists::tasks(w),
        time::timer(w), time::pomo(w), power::power(w), weather::weather(w),
        tools::system(w), tools::network(w), tools::downloads(w), tools::reminders(w), tools::fx(w), tools::record(w), tools::ms(w),
        servers::servers(w),
        projects::projects(w),
    ];
    v.extend(github::github_pages(w));
    v.extend(PENDING.iter().map(|(name, title)| pending(w, name, title)));
    v
}

/// Páginas del original que aún no se han portado.
const PENDING: [(PageName, &str); 1] = [("presence", "Presencia")];

fn pending(w: &'static Win, name: PageName, title: &str) -> Page {
    let root = page_box(w, title, None, "home");
    empty(&root, "Pendiente de portar a Rust");
    Page { name, root, ..Default::default() }
}

/// Caja de una página con su cabecera: volver (a `back`), título, hora y (opcional) un control a la derecha.
fn page_box(w: &'static Win, title: &str, right: Option<&Widget>, back: PageName) -> gtk::Box {
    let b = vbox(8);
    b.margins(16, 12, 16, 14);
    let head = hbox(6);
    head.add_(&button("ctrl", &icon("go-previous-symbolic"), "Volver", move || w.go(back)));
    head.fill(&label(title, "title"));
    let clk = fixed(&hm(), "c-time", 0.0);
    clk.set_valign(Align::Center);
    w.clocks.borrow_mut().push(clk.clone());
    if let Some(r) = right {
        r.set_valign(Align::Center);
        head.end(r);
        head.pack_end(&clk, false, false, 4);
    } else {
        head.end(&clk);
    }
    b.add_(&head);
    b
}

/// Encabezado de sección plegable (se recuerda en la configuración); devuelve si está abierta.
/// La página debe vigilar «fold». `today`: novedades del día, visibles aunque esté plegada.
fn fold(b: &gtk::Box, key: &'static str, title: &str, total: usize, today: usize, top: bool) -> bool {
    let closed = core().cfg.borrow().data["collapsed"].as_array().is_some_and(|l| l.iter().any(|k| k == key));
    let r = hbox(6);
    r.add_(&icon_px(if closed { "pan-end-symbolic" } else { "pan-down-symbolic" }, 12));
    r.add_(&label(&format!("{title} · {total}"), "section"));
    if today > 0 {
        let l = fixed(&format!("{today}  hoy"), "badge new", 0.5);
        l.set_valign(Align::Center);
        r.end(&l);
    }
    let head = button("sechead", &r, if closed { "Mostrar" } else { "Ocultar" }, move || {
        {
            let mut c = core().cfg.borrow_mut();
            if let Some(l) = c.data["collapsed"].as_array_mut() {
                l.retain(|k| k != key);
                if !closed {
                    l.push(key.into());
                }
            }
            c.save();
        }
        core().changed("fold");
    });
    if top {
        head.set_margin_top(4);
    }
    b.add_(&head);
    !closed
}

fn copy(w: &'static Win, text: &str) {
    crate::services::clip::Clip::copy(text);
    w.set_hover(false, None);
    core().ev_pill(1.5, "edit-copy-symbolic", Some("green"), "Copiado");
}

/// Panel de la configuración del sistema.
// shortcut: solo KDE, GNOME, Budgie y Cinnamon; añadir MATE/XFCE/LXQt si se usa la isla allí
fn settings(w: &'static Win, kde: &str, gnome: &str) {
    let de = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let (bin, arg) = if de.contains("kde") {
        ("systemsettings", kde)
    } else if de.contains("budgie") {
        ("budgie-control-center", gnome)
    } else if de.contains("cinnamon") {
        ("cinnamon-settings", if gnome == "wifi" { "network" } else { gnome })
    } else {
        ("gnome-control-center", gnome)
    };
    if has(bin) {
        spawn(&[bin, arg]);
    }
    w.set_hover(false, None);
}
