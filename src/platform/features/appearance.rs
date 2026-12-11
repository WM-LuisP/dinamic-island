//! Apariencia: tema oscuro / modo noche (port de platform/appearance.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_gtk(_: &Tools, _: &Desktop) -> bool { true }
fn has_kde_look(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Kde }
fn has_gnome_appearance(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Gnome }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }

pub fn DARK_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Tema oscuro",
        vec![
            Method::new("GTK (gtk-application-prefer-dark-theme)", has_gtk, None),
            Method::new("KDE (lookandfeel)", has_kde_look, None),
            Method::new("GNOME (color-scheme)", has_gnome_appearance, None),
            Method::new("DBus org.freedesktop.portal.Settings", has_dbus, None),
        ],
    )
}

pub fn NIGHT_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Modo noche (luz nocturna)",
        vec![
            Method::new("GNOME Night Light", has_gnome_appearance, None),
            Method::new("KDE Night Color", has_kde_look, None),
            Method::new("DBus org.freedesktop.portal.Settings", has_dbus, None),
        ],
    )
}
