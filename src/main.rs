mod config;
mod core;
mod pages;
mod services;
mod ui;
mod util;
mod window;

use gtk::{gdk, gio, prelude::*};
use std::os::unix::process::CommandExt;

fn main() {
    let x11 = std::env::var("GDK_BACKEND").as_deref() == Ok("x11");
    if gtk::init().is_err() {
        eprintln!("isla-dinamica: no hay pantalla");
        std::process::exit(1);
    }
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let layer = wayland && !x11 && gtk_layer_shell::is_supported();
    // Wayland sin layer-shell (GNOME): por XWayland al menos se puede colocar la ventana
    if wayland && !layer && !x11 {
        if let Ok(exe) = std::env::current_exe() {
            eprintln!("isla-dinamica: {}", std::process::Command::new(exe).env("GDK_BACKEND", "x11").exec());
        }
        std::process::exit(1);
    }
    let app = gtk::Application::new(Some("cl.luis.IslaDinamica"), gio::ApplicationFlags::default());
    let started = std::cell::Cell::new(false);
    app.connect_activate(move |a| {
        if started.replace(true) {
            return;
        }
        let css = gtk::CssProvider::new();
        if let Err(e) = css.load_from_data(ui::style::CSS.as_bytes()) {
            eprintln!("estilo: {e}");
        }
        if let Some(s) = gdk::Screen::default() {
            gtk::StyleContext::add_provider_for_screen(&s, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        std::mem::forget(a.hold());
        if let Err(e) = core::Core::start(a, layer, wayland) {
            eprintln!("isla-dinamica: sin bus de sesión: {e}");
            std::process::exit(1);
        }
        #[cfg(debug_assertions)]
        if let Ok(dir) = std::env::var("ISLA_SHOT") {
            shots(dir.into());
        }
    });
    app.run_with_args::<&str>(&[]);
}

/// Dibuja cada página en un PNG para compararla con el original.
#[cfg(debug_assertions)]
fn shots(dir: std::path::PathBuf) {
    fn step(dir: std::path::PathBuf, mut names: std::vec::IntoIter<&'static str>) {
        let Some(w) = core::core().wins().into_iter().next() else { return };
        let Some(name) = names.next() else { return core::core().app.quit() };
        if name != "compact" {
            w.force(name);
        }
        util::after(900, move || {
            // con la pantalla bloqueada GTK no recoloca nada por sí solo
            let (a, b) = w.gtk.size();
            w.gtk.show();
            w.gtk.preferred_size();
            w.gtk.size_allocate(&gtk::Allocation::new(0, 0, a, b));
            let s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, a, b).unwrap();
            w.gtk.draw(&gtk::cairo::Context::new(&s).unwrap());
            if let Some(p) = gdk::pixbuf_get_from_surface(&s, 0, 0, a, b) {
                let _ = p.savev(dir.join(format!("{name}.png")), "png", &[]);
            }
            step(dir, names);
        });
    }
    let names = vec!["compact", "home", "more", "wifi", "bt", "usb", "timer", "pomo", "power", "notifs", "clip", "weather", "tasks", "system", "network", "downloads", "reminders", "fx", "record", "ms", "servers", "projects", "github"];
    util::after(5000, move || step(dir, names.into_iter()));
}
