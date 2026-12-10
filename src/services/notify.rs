//! Avisos del escritorio: se observan las llamadas Notify del bus y se maneja «No molestar».
use super::bus::{self, Dict};
use super::modes::settings;
use crate::core::core;
use crate::util::{every, strip_markup, wall};
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

pub struct Notif {
    pub app: String,
    pub icon: String,
    pub pixbuf: Option<Pixbuf>,
    pub summary: String,
    pub body: String,
    pub desktop: String,
    pub time: f64,
    pub urgent: bool,
    pub ms: Option<&'static str>,
    pub action: Option<Rc<dyn Fn()>>,
}

const RULE: &str = "type='method_call',interface='org.freedesktop.Notifications',member='Notify'";
const NOTIF: &str = "org.freedesktop.Notifications";
const NOTIF_PATH: &str = "/org/freedesktop/Notifications";

/// Conexión propia: una en modo monitor ya no sirve para nada más.
fn monitor() -> Result<gio::DBusConnection, glib::Error> {
    let addr = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, None::<&gio::Cancellable>)?;
    let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
    let conn = gio::DBusConnection::for_address_sync(&addr, flags, None, None::<&gio::Cancellable>)?;
    // corre en el hilo de GDBus: el trabajo se pasa al bucle principal
    conn.add_filter(|_, msg, _| {
        if msg.member().as_deref() == Some("Notify") && msg.interface().as_deref() == Some(NOTIF) {
            if let Some(b) = msg.body().filter(|b| b.n_children() >= 7) {
                glib::idle_add_once(move || {
                    if let Some(n) = parse(&b) {
                        core().on_notify(n);
                    }
                });
            }
        }
        None
    });
    conn.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus.Monitoring", "BecomeMonitor",
                   Some(&(vec![RULE], 0u32).to_variant()), None, gio::DBusCallFlags::NONE, 2000, None::<&gio::Cancellable>)?;
    Ok(conn)
}

/// Imagen incrustada (iiibiiay). La manda cualquier programa: se comprueba antes de dársela a GdkPixbuf.
fn image(v: &glib::Variant) -> Option<Pixbuf> {
    if v.type_().as_str() != "(iiibiiay)" {
        return None;
    }
    let n = |i| v.child_value(i).get::<i32>().unwrap_or(0);
    let (w, h, stride, bits, ch) = (n(0), n(1), n(2), n(4), n(5));
    let alpha = v.child_value(3).get::<bool>()?;
    let data = v.child_value(6);
    let data = data.fixed_array::<u8>().ok()?;
    let sane = (1..=2048).contains(&w) && (1..=2048).contains(&h) && bits == 8 && ch == if alpha { 4 } else { 3 } && (w * ch..=65536).contains(&stride);
    if !sane || data.len() < (stride as usize) * (h as usize - 1) + (w * ch) as usize {
        return None;
    }
    Some(Pixbuf::from_bytes(&glib::Bytes::from(data), Colorspace::Rgb, alpha, 8, w, h, stride))
}

fn parse(b: &glib::Variant) -> Option<Notif> {
    let text = |i| b.child_value(i).get::<String>();
    let (app, mut icon, summary, body) = (text(0)?, text(2)?, text(3)?, text(4)?);
    let hints: Dict = b.child_value(6).get()?;
    let hint = |k: &str| hints.get(k).and_then(|v| v.get::<String>()).unwrap_or_default();
    let mut pixbuf = ["image-data", "image_data", "icon_data"].iter().find_map(|k| hints.get(*k)).and_then(image);
    let mut path = hint("image-path");
    if path.is_empty() {
        path = hint("image_path");
    }
    if pixbuf.is_none() && (icon.starts_with('/') || icon.starts_with("file://")) {
        if path.is_empty() {
            path = icon.clone();
        }
        icon.clear();
    }
    if pixbuf.is_none() && !path.is_empty() {
        pixbuf = Pixbuf::from_file_at_size(path.trim_start_matches("file://"), 96, 96).ok();
    }
    let n = Notif {
        app: if app.is_empty() { "Sistema".into() } else { app },
        icon: if icon.is_empty() { "preferences-system-notifications-symbolic".into() } else { icon },
        pixbuf, summary: strip_markup(&summary), body: strip_markup(&body), desktop: hint("desktop-entry"), time: wall(),
        urgent: hints.get("urgency").and_then(|v| v.get::<u8>()) == Some(2), ms: None, action: None,
    };
    Some(n)
}

/// ¿Viene de Teams o de Outlook? (llegan desde Chrome o sus PWA)
pub fn ms_kind(n: &Notif) -> Option<&'static str> {
    let t = [&n.app, &n.desktop, &n.summary, &n.body].map(|s| s.to_lowercase()).join(" ");
    if t.contains("ompifgpmddkgmclendfeacglnodjjndh") || t.contains("teams") {
        Some("teams")
    } else if ["outlook", "office.com", "office365"].iter().any(|k| t.contains(k)) {
        Some("outlook")
    } else {
        None
    }
}

/// Quita la línea con el dominio que Chrome añade al texto.
pub fn clean_body(body: &str) -> String {
    let origin = |l: &str| {
        let l = l.trim().to_lowercase();
        l.rsplit_once('.').is_some_and(|(a, tld)| !a.is_empty() && ["com", "net", "org", "io", "us"].contains(&tld)
            && a.chars().all(|c| c.is_alphanumeric() || "_.-".contains(c)))
    };
    body.lines().filter(|l| !l.trim().is_empty() && !origin(l)).collect::<Vec<_>>().join("\n")
}

enum Dnd {
    Kde,
    Settings(gio::Settings, &'static str, bool),
}

// shortcut: «No molestar» solo en KDE, GNOME y Cinnamon; añadir mako/dunst/SwayNC si se usa la isla allí
#[derive(Default)]
pub struct Notifications {
    pub dnd: Cell<bool>,
    backend: OnceCell<Option<Dnd>>,
    cookie: Cell<Option<u32>>,
    conn: RefCell<Option<gio::DBusConnection>>,
}

impl Notifications {
    /// Antes de crear las ventanas: Inicio solo pone la casilla si hay con qué manejarla.
    pub fn detect(&self, session: &gio::DBusConnection) {
        let info = session.call_sync(Some(NOTIF), NOTIF_PATH, NOTIF, "GetServerInformation", None, None, gio::DBusCallFlags::NONE, 1000, None::<&gio::Cancellable>);
        let server = info.ok().and_then(|v| v.child_value(0).str().map(str::to_lowercase)).unwrap_or_default();
        let b = if server.contains("plasma") || server.contains("kde") {
            Some(Dnd::Kde)
        } else if server.contains("cinnamon") {
            settings("org.cinnamon.desktop.notifications", "display-notifications").map(|s| Dnd::Settings(s, "display-notifications", true))
        } else if server.contains("gnome") {
            settings("org.gnome.desktop.notifications", "show-banners").map(|s| Dnd::Settings(s, "show-banners", true))
        } else {
            None
        };
        let _ = self.backend.set(b);
    }

    pub fn supported(&self) -> bool {
        matches!(self.backend.get(), Some(Some(_)))
    }

    pub fn start(&'static self) {
        match monitor() {
            Ok(c) => *self.conn.borrow_mut() = Some(c),
            Err(e) => eprintln!("avisos: el bus no permite observar Notify: {e}"),
        }
        self.poll();
        if self.supported() {
            every(3000, || self.poll());
        }
    }

    fn set(&self, on: bool) {
        if self.dnd.replace(on) != on {
            core().refresh();
        }
    }

    fn poll(&'static self) {
        match self.backend.get() {
            Some(Some(Dnd::Kde)) => bus::call(&core().session, NOTIF, NOTIF_PATH, bus::PROPS, "Get", Some((NOTIF, "Inhibited").to_variant()), 500, |r| {
                self.set(r.and_then(|v| v.child_value(0).as_variant()?.get()).unwrap_or(self.cookie.get().is_some()));
            }),
            Some(Some(Dnd::Settings(s, k, inv))) => self.set(s.boolean(k) != *inv),
            _ => {}
        }
    }

    pub fn toggle_dnd(&'static self) {
        let session = &core().session;
        match self.backend.get() {
            Some(Some(Dnd::Kde)) => match self.cookie.take() {
                Some(c) => bus::call(session, NOTIF, NOTIF_PATH, NOTIF, "UnInhibit", Some((c,).to_variant()), 1000, |_| self.poll()),
                None => {
                    let p = ("isla-dinamica", "No molestar", Dict::new()).to_variant();
                    bus::call(session, NOTIF, NOTIF_PATH, NOTIF, "Inhibit", Some(p), 1000, |r| {
                        self.cookie.set(r.and_then(|v| v.child_value(0).get()));
                        self.poll();
                    });
                }
            },
            Some(Some(Dnd::Settings(s, k, _))) => {
                let _ = s.set_boolean(k, !s.boolean(k));
                self.poll();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teams_y_dominios() {
        assert_eq!(clean_body("teams.microsoft.com\n\nHola Ana.\nver ejemplo.com ya"), "Hola Ana.\nver ejemplo.com ya");
        assert_eq!(clean_body("sub.mi-sitio.IO"), "");
    }

    #[test]
    fn imagen_maliciosa() {
        let v = |w: i32, h: i32, stride: i32, len: usize| (w, h, stride, false, 8i32, 3i32, vec![0u8; len]).to_variant();
        assert!(image(&v(4, 4, 12, 48)).is_some());
        for bad in [v(4, 4, 12, 40), v(-1, 4, 12, 48), v(100, 100, 12, 48), v(4, 4, 2, 48), v(4, 0, 12, 48)] {
            assert!(image(&bad).is_none());
        }
        assert!(image(&"x".to_variant()).is_none());
    }
}
