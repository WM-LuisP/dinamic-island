//! Sesión: logout / inhibir suspensión (port de platform/session.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_loginctl(t: &Tools, _: &Desktop) -> bool { t.has_loginctl }
fn has_gnome_session(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Gnome }
fn has_kde_session(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Kde }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_xdg_portal(t: &Tools, _: &Desktop) -> bool { t.has_xdg_desktop_portal }

pub fn LOGOUT_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Cerrar sesión",
        vec![
            Method::new("loginctl terminate-session", has_loginctl, Some("systemd")),
            Method::new("GNOME Session", has_gnome_session, None),
            Method::new("KDE Session", has_kde_session, None),
            Method::new("DBus org.gnome.SessionManager", has_dbus, None),
        ],
    )
}

pub fn INHIBIT_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Inhibir suspensión",
        vec![
            Method::new("loginctl inhibit", has_loginctl, Some("systemd")),
            Method::new("xdg-desktop-portal", has_xdg_portal, Some("xdg-desktop-portal")),
            Method::new("DBus org.freedesktop.login1", has_dbus, None),
        ],
    )
}
