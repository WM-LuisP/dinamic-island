//! Capturas de pantalla: se guardan en Imágenes/Capturas y se copian al portapapeles.
use crate::core::{core, Event, Kind};
use crate::services::bus;
use crate::util::{after, has, open_path, run, spawn};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::{gdk, gio, glib, prelude::*};
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn target() -> PathBuf {
    let pics = glib::user_special_dir(glib::UserDirectory::Pictures).unwrap_or_else(|| glib::home_dir().join("Imágenes"));
    let now = glib::DateTime::now_local().ok().and_then(|d| d.format("Captura %Y-%m-%d %H-%M-%S.png").ok());
    pics.join("Capturas").join(now.as_deref().unwrap_or("Captura.png"))
}

pub fn screenshot(monitor: Option<&gdk::Monitor>) {
    let path = target();
    let geo = monitor.map(|m| m.geometry());
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    core().set_hidden(true);
    after(250, move || start(path, geo));
}

fn start(path: PathBuf, geo: Option<gdk::Rectangle>) {
    let p = path.to_string_lossy().into_owned();
    let cmd = |argv: &[&str]| {
        let path = path.clone();
        run(argv, None, move |ok, _, _| saved(ok, &path));
    };
    let g = geo.map(|g| (g.x(), g.y(), g.width(), g.height()));
    if has("grim") && has("slurp") && core().wayland {
        match g {
            Some((x, y, w, h)) => cmd(&["grim", "-g", &format!("{x},{y} {w}x{h}"), &p]),
            None => run(&["slurp", "-d", "-b", "00000099", "-c", "ffffffff", "-s", "00000000", "-w", "2", "-B", "ffffff22"], None, move |ok, out, _| {
                if ok && !out.trim().is_empty() {
                    run(&["grim", "-g", out.trim(), &p], None, move |ok, _, _| saved(ok, &path));
                } else {
                    core().set_hidden(false);
                }
            }),
        }
    } else if has("spectacle") {
        // el original captura todo el escritorio también en «Recorte»; con -r se elige el área
        cmd(&["spectacle", "-b", "-n", if g.is_some() { "-m" } else { "-r" }, "-o", &p]);
    } else if has("maim") && !core().wayland {
        match g {
            Some((x, y, w, h)) => cmd(&["maim", "-g", &format!("{w}x{h}+{x}+{y}"), &p]),
            None => cmd(&["maim", "-s", &p]),
        }
    } else {
        portal(path);
    }
}

/// El portal del escritorio pregunta qué capturar y responde con la ruta del archivo.
fn portal(path: PathBuf) {
    let bus = &core().session;
    let token = format!("isla{}", glib::random_int());
    let me = bus.unique_name().unwrap_or_default().trim_start_matches(':').replace('.', "_");
    let req = format!("/org/freedesktop/portal/desktop/request/{me}/{token}");
    bus::on(bus, Some("org.freedesktop.portal.Desktop"), "org.freedesktop.portal.Request", "Response", Some(&req), move |_, p| {
        if p.child_value(0).get::<u32>() != Some(0) {
            return core().set_hidden(false); // cancelada
        }
        let uri = p.child_value(1).get::<bus::Dict>().and_then(|d| d.get("uri")?.get::<String>());
        let src = uri.and_then(|u| gio::File::for_uri(&u).path());
        saved(src.is_some_and(|s| std::fs::copy(s, &path).is_ok()), &path);
    });
    let opts = bus::Dict::from([("interactive".into(), true.to_variant()), ("handle_token".into(), token.to_variant())]);
    bus::call(bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Screenshot",
              "Screenshot", Some(("", opts).to_variant()), 5000, |r| {
        if r.is_none() {
            saved(false, Path::new(""));
        }
    });
}

fn saved(ok: bool, path: &Path) {
    let c = core();
    c.set_hidden(false);
    if !ok {
        return c.ev_pill(3.0, "dialog-warning-symbolic", Some("red"), "No se pudo capturar");
    }
    let p = path.to_string_lossy();
    if c.wayland && has("wl-copy") {
        spawn(&["sh", "-c", "wl-copy -t image/png < \"$1\"", "sh", &p]);
    } else if has("xclip") {
        spawn(&["sh", "-c", "xclip -selection clipboard -t image/png < \"$1\"", "sh", &p]);
    }
    let file = path.to_path_buf();
    c.show_event(7.0, Event {
        kind: Kind::Card, pixbuf: Pixbuf::from_file_at_size(path, 160, 160).ok(), icon: "camera-photo-symbolic".into(), app: "Captura".into(),
        title: "Guardada y copiada al portapapeles".into(), body: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        action: Some(Rc::new(move || open_path(&file))), ..Default::default()
    });
}
