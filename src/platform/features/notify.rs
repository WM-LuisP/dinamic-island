//! Notificaciones (port de platform/notify.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_xdg_portal(t: &Tools, _: &Desktop) -> bool { t.has_xdg_desktop_portal }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Notificaciones (DBus)",
        vec![
            Method::new("DBus org.freedesktop.Notifications", has_dbus, None),
            Method::new("xdg-desktop-portal", has_xdg_portal, Some("xdg-desktop-portal")),
        ],
    )
}
