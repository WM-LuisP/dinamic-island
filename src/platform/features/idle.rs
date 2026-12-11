//! Detección de inactividad (port de platform/idle.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_xdg_screensaver(t: &Tools, _: &Desktop) -> bool { t.has_xdg_screensaver }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_wlr_idle_notify(_: &Tools, d: &Desktop) -> bool { d.wlr() }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Inactividad (idle)",
        vec![
            Method::new("xdg-screensaver", has_xdg_screensaver, Some("xdg-screensaver")),
            Method::new("DBus org.freedesktop.ScreenSaver", has_dbus, None),
            Method::new("wlroots ext-idle-notify (wlr)", has_wlr_idle_notify, None),
        ],
    )
}
