//! Audio: volumen / sonidos (port de platform/audio.py).
use crate::platform::chain::{Method, Tools};
use crate::platform::desktop::Desktop;

fn has_wpctl(t: &Tools, _: &Desktop) -> bool { t.has_wpctl }
fn has_pactl(t: &Tools, _: &Desktop) -> bool { t.has_pactl }
fn has_alsa(_: &Tools, _: &Desktop) -> bool { std::process::Command::new("which").arg("amixer").status().map(|s| s.success()).unwrap_or(false) }
fn has_dbus(_: &Tools, _: &Desktop) -> bool { true }
fn has_canberra(_: &Tools, _: &Desktop) -> bool { std::process::Command::new("which").arg("canberra-gtk-play").status().map(|s| s.success()).unwrap_or(false) }

pub fn VOLUME_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Volumen",
        vec![
            Method::new("wpctl (WirePlumber/PipeWire)", has_wpctl, Some("wireplumber")),
            Method::new("pactl (PulseAudio/PipeWire)", has_pactl, Some("pulseaudio-utils")),
            Method::new("amixer (ALSA)", has_alsa, Some("alsa-utils")),
            Method::new("DBus org.freedesktop.portal.Settings", has_dbus, None),
        ],
    )
}

pub fn SOUND_FEATURE() -> crate::platform::features::Feature {
    crate::platform::features::Feature::new(
        "Reproducir sonidos",
        vec![
            Method::new("canberra-gtk-play", has_canberra, Some("libcanberra")),
            Method::new("DBus org.freedesktop.portal.Settings", has_dbus, None),
        ],
    )
}
