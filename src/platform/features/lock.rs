//! Bloqueo de pantalla (port de platform/lock.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_loginctl(t: &Tools, _: &Desktop) -> bool { t.has_loginctl }
fn has_gnome_screensaver(t: &Tools, _: &Desktop) -> bool { t.has_gnome_screensaver }
fn has_xset(t: &Tools, _: &Desktop) -> bool { t.has_xset }
fn has_xdg_screensaver(t: &Tools, _: &Desktop) -> bool { t.has_xdg_screensaver }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Bloquear pantalla",
        vec![
            Method::new("loginctl lock-session", has_loginctl, Some("systemd")),
            Method::new("gnome-screensaver-command -l", has_gnome_screensaver, Some("gnome-screensaver")),
            Method::new("xset dpms force off", has_xset, Some("xorg-xset")),
            Method::new("xdg-screensaver lock", has_xdg_screensaver, Some("xdg-screensaver")),
            Method::new("DBus org.freedesktop.ScreenSaver", has_dbus, None),
        ],
    )
}
