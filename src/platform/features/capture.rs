//! Captura de pantalla (port de platform/capture.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_grim_slurp(t: &Tools, d: &Desktop) -> bool { d.wayland() && t.has_grim && t.has_slurp }
fn has_spectacle(t: &Tools, _: &Desktop) -> bool { t.has_spectacle }
fn has_maim(t: &Tools, _: &Desktop) -> bool { t.has_maim }
fn has_scrot(t: &Tools, _: &Desktop) -> bool { t.has_scrot }
fn has_gnome_screenshot(t: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Gnome && std::process::Command::new("which").arg("gnome-screenshot").status().map(|s| s.success()).unwrap_or(false) }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Captura de pantalla",
        vec![
            Method::new("grim + slurp (Wayland)", has_grim_slurp, Some("grim slurp")),
            Method::new("spectacle (KDE)", has_spectacle, Some("spectacle")),
            Method::new("maim (X11)", has_maim, Some("maim")),
            Method::new("scrot (X11)", has_scrot, Some("scrot")),
            Method::new("gnome-screenshot (GNOME)", has_gnome_screenshot, Some("gnome-screenshot")),
        ],
    )
}
