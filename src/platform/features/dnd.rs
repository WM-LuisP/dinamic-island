//! Do Not Disturb (port de platform/dnd.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_gnome_dnd(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Gnome }
fn has_kde_dnd(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Kde }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "No molestar (DND)",
        vec![
            Method::new("DBus org.freedesktop.Notifications", has_dbus, None),
            Method::new("GNOME DND", has_gnome_dnd, None),
            Method::new("KDE DND", has_kde_dnd, None),
        ],
    )
}

pub fn CENTER_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Centro de notificaciones",
        vec![
            Method::new("GNOME", has_gnome_dnd, None),
            Method::new("KDE", has_kde_dnd, None),
        ],
    )
}
