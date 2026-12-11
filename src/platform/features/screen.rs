//! Apagado de pantalla (port de platform/screen.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_xset(t: &Tools, _: &Desktop) -> bool { t.has_xset }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_wlr_output_power(_: &Tools, d: &Desktop) -> bool { d.wlr() }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Apagar pantalla",
        vec![
            Method::new("xset dpms force off", has_xset, Some("xorg-xset")),
            Method::new("DBus org.freedesktop.ScreenSaver", has_dbus, None),
            Method::new("wlroots output-power (wlr)", has_wlr_output_power, None),
        ],
    )
}
