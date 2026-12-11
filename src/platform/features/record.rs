//! Grabación de pantalla (port de platform/record.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_wf_recorder(t: &Tools, d: &Desktop) -> bool { d.wayland() && d.wlr() && t.has_wf_recorder }
fn has_ffmpeg_x11(t: &Tools, d: &Desktop) -> bool { d.x11() && t.has_ffmpeg }
fn has_gnome_shell(_: &Tools, d: &Desktop) -> bool { d.family == crate::platform::desktop::DesktopFamily::Gnome && d.wayland() }

pub fn FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Grabación de pantalla",
        vec![
            Method::new("wf-recorder (wlroots Wayland)", has_wf_recorder, Some("wf-recorder")),
            Method::new("ffmpeg (X11)", has_ffmpeg_x11, Some("ffmpeg")),
            Method::new("GNOME Shell screencast (Wayland)", has_gnome_shell, None),
        ],
    )
}
