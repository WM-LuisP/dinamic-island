//! Cadena de métodos para cada función (port de platform/chain.py).
use crate::platform::desktop::{Desktop, DesktopFamily, SessionType};

/// Un método para implementar una función en un escritorio/sesión.
#[derive(Debug, Clone)]
pub struct Method {
    pub name: String,
    pub check: fn(&Tools, &Desktop) -> bool,
    pub hint: Option<String>,
}

impl Method {
    pub fn new(name: &str, check: fn(&Tools, &Desktop) -> bool, hint: Option<&str>) -> Self {
        Self { name: name.into(), check, hint: hint.map(|s| s.into()) }
    }

    pub fn available(&self, tools: &Tools, desktop: &Desktop) -> bool {
        (self.check)(tools, desktop)
    }
}

/// Herramientas disponibles en el sistema.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub has_loginctl: bool,
    pub has_gnome_screensaver: bool,
    pub has_xset: bool,
    pub has_wpctl: bool,
    pub has_pactl: bool,
    pub has_brightnessctl: bool,
    pub has_light: bool,
    pub has_dbus: bool,
    pub has_grim: bool,
    pub has_slurp: bool,
    pub has_spectacle: bool,
    pub has_maim: bool,
    pub has_scrot: bool,
    pub has_wf_recorder: bool,
    pub has_ffmpeg: bool,
    pub has_gnome_control_center: bool,
    pub has_kde_systemsettings: bool,
    pub has_budgie_control_center: bool,
    pub has_cinnamon_settings: bool,
    pub has_xdg_screensaver: bool,
    pub has_xdg_desktop_portal: bool,
}

impl Tools {
    pub fn new() -> Self {
        let check = |cmd: &str| std::process::Command::new("which").arg(cmd).status().map(|s| s.success()).unwrap_or(false);
        Self {
            has_loginctl: check("loginctl"),
            has_gnome_screensaver: check("gnome-screensaver-command"),
            has_xset: check("xset"),
            has_wpctl: check("wpctl"),
            has_pactl: check("pactl"),
            has_brightnessctl: check("brightnessctl"),
            has_light: check("light"),
            has_dbus: check("dbus-send"),
            has_grim: check("grim"),
            has_slurp: check("slurp"),
            has_spectacle: check("spectacle"),
            has_maim: check("maim"),
            has_scrot: check("scrot"),
            has_wf_recorder: check("wf-recorder"),
            has_ffmpeg: check("ffmpeg"),
            has_gnome_control_center: check("gnome-control-center"),
            has_kde_systemsettings: check("systemsettings"),
            has_budgie_control_center: check("budgie-control-center"),
            has_cinnamon_settings: check("cinnamon-settings"),
            has_xdg_screensaver: check("xdg-screensaver"),
            has_xdg_desktop_portal: check("xdg-desktop-portal"),
        }
    }
}