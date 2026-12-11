//! Portapapeles (port de platform/clipboard.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_wl_clipboard(t: &Tools, d: &Desktop) -> bool { d.wayland() && (t.has_wpctl || t.has_pactl) }
fn has_xclip(_: &Tools, _: &Desktop) -> bool { std::process::Command::new("which").arg("xclip").status().map(|s| s.success()).unwrap_or(false) }
fn has_xsel(_: &Tools, _: &Desktop) -> bool { std::process::Command::new("which").arg("xsel").status().map(|s| s.success()).unwrap_or(false) }
fn has_gtk(_: &Tools, _: &Desktop) -> bool { true }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Portapapeles",
        vec![
            Method::new("wl-clipboard (Wayland)", has_wl_clipboard, Some("wl-clipboard")),
            Method::new("xclip (X11)", has_xclip, Some("xclip")),
            Method::new("xsel (X11)", has_xsel, Some("xsel")),
            Method::new("GTK clipboard", has_gtk, None),
        ],
    )
}
