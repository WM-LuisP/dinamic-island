//! Detección de escritorio y sesión (port de platform/desktop.py).
use std::collections::HashMap;

/// Familia de escritorio detectada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopFamily {
    Budgie,
    Gnome,
    Kde,
    Cinnamon,
    Mate,
    Xfce,
    Lxqt,
    Lxde,
    Pantheon,
    Deepin,
    Unity,
    Cosmic,
    Sway,
    Hyprland,
    Wayfire,
    River,
    Labwc,
    Niri,
    Other,
}

impl DesktopFamily {
    pub fn label(&self) -> &'static str {
        match self {
            DesktopFamily::Budgie => "Budgie",
            DesktopFamily::Gnome => "GNOME",
            DesktopFamily::Kde => "KDE Plasma",
            DesktopFamily::Cinnamon => "Cinnamon",
            DesktopFamily::Mate => "MATE",
            DesktopFamily::Xfce => "XFCE",
            DesktopFamily::Lxqt => "LXQt",
            DesktopFamily::Lxde => "LXDE",
            DesktopFamily::Pantheon => "Pantheon",
            DesktopFamily::Deepin => "Deepin",
            DesktopFamily::Unity => "Unity",
            DesktopFamily::Cosmic => "COSMIC",
            DesktopFamily::Sway => "sway",
            DesktopFamily::Hyprland => "Hyprland",
            DesktopFamily::Wayfire => "Wayfire",
            DesktopFamily::River => "river",
            DesktopFamily::Labwc => "labwc",
            DesktopFamily::Niri => "niri",
            DesktopFamily::Other => "Otro escritorio",
        }
    }

    pub fn is_wlr(&self) -> bool {
        matches!(self, DesktopFamily::Sway | DesktopFamily::Hyprland | DesktopFamily::Wayfire | DesktopFamily::River | DesktopFamily::Labwc)
    }
}

/// Tipo de sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionType {
    Wayland,
    X11,
    Unknown,
}

/// Información del escritorio detectado.
#[derive(Debug, Clone)]
pub struct Desktop {
    pub family: DesktopFamily,
    pub session: SessionType,
    pub compositor: String,
    pub xwayland: bool,
}

impl Desktop {
    pub fn wayland(&self) -> bool {
        matches!(self.session, SessionType::Wayland)
    }

    pub fn x11(&self) -> bool {
        matches!(self.session, SessionType::X11)
    }

    pub fn wlr(&self) -> bool {
        self.wayland() && (self.family.is_wlr() || WLR_COMPOSITORS.contains(&self.compositor.as_str()))
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.family.label(), if self.xwayland { "X11" } else { self.session_str() })
    }

    fn session_str(&self) -> &'static str {
        match self.session {
            SessionType::Wayland => "Wayland",
            SessionType::X11 => "X11",
            SessionType::Unknown => "Unknown",
        }
    }

    /// Detecta el escritorio a partir de las variables de entorno.
    pub fn detect() -> Self {
        let env: HashMap<String, String> = std::env::vars().collect();

        // Sesión
        let session = env.get("XDG_SESSION_TYPE").map(|s| s.to_lowercase()).unwrap_or_default();
        let session = if session == "wayland" {
            SessionType::Wayland
        } else if session == "x11" {
            SessionType::X11
        } else if env.contains_key("WAYLAND_DISPLAY") {
            SessionType::Wayland
        } else if env.contains_key("DISPLAY") {
            SessionType::X11
        } else {
            SessionType::Unknown
        };

        // Compositor por variable de entorno
        let compositor = if env.contains_key("SWAYSOCK") { "sway".into() }
        else if env.contains_key("HYPRLAND_INSTANCE_SIGNATURE") { "hyprland".into() }
        else if env.contains_key("WAYFIRE_SOCKET") { "wayfire".into() }
        else if env.contains_key("LABWC_PID") { "labwc".into() }
        else if env.contains_key("NIRI_SOCKET") { "niri".into() }
        else { String::new() };

        // Familia por XDG_CURRENT_DESKTOP, etc.
        let family = Self::detect_family(&env).unwrap_or_else(|| {
            if !compositor.is_empty() {
                Self::family_from_compositor(&compositor)
            } else {
                DesktopFamily::Other
            }
        });

        let xwayland = session == SessionType::Wayland && env.contains_key("DISPLAY");

        Self { family, session, compositor, xwayland }
    }

    fn detect_family(env: &HashMap<String, String>) -> Option<DesktopFamily> {
        for var in ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION", "GDMSESSION"] {
            if let Some(val) = env.get(var) {
                if let Some(fam) = Self::family_from(val) {
                    return Some(fam);
                }
            }
        }
        None
    }

    fn family_from(value: &str) -> Option<DesktopFamily> {
        let tokens: Vec<String> = value.replace('/', ":").split(':').map(|s| s.trim().to_lowercase()).collect();
        for token in tokens {
            if token.is_empty() { continue; }
            // Orden importa: Budgie antes que GNOME
            if token == "budgie" || token.contains("budgie") { return Some(DesktopFamily::Budgie); }
            if token == "cinnamon" || token == "x-cinnamon" { return Some(DesktopFamily::Cinnamon); }
            if token == "kde" || token == "plasma" { return Some(DesktopFamily::Kde); }
            if token == "mate" { return Some(DesktopFamily::Mate); }
            if token == "xfce" { return Some(DesktopFamily::Xfce); }
            if token == "lxqt" { return Some(DesktopFamily::Lxqt); }
            if token == "lxde" { return Some(DesktopFamily::Lxde); }
            if token == "pantheon" { return Some(DesktopFamily::Pantheon); }
            if token == "deepin" || token == "dde" { return Some(DesktopFamily::Deepin); }
            if token == "unity" { return Some(DesktopFamily::Unity); }
            if token == "cosmic" { return Some(DesktopFamily::Cosmic); }
            if token == "sway" { return Some(DesktopFamily::Sway); }
            if token == "hyprland" { return Some(DesktopFamily::Hyprland); }
            if token == "wayfire" { return Some(DesktopFamily::Wayfire); }
            if token == "river" { return Some(DesktopFamily::River); }
            if token == "labwc" { return Some(DesktopFamily::Labwc); }
            if token == "niri" { return Some(DesktopFamily::Niri); }
            if token == "gnome" { return Some(DesktopFamily::Gnome); }
        }
        None
    }

    fn family_from_compositor(comp: &str) -> DesktopFamily {
        match comp {
            "sway" => DesktopFamily::Sway,
            "hyprland" => DesktopFamily::Hyprland,
            "wayfire" => DesktopFamily::Wayfire,
            "labwc" => DesktopFamily::Labwc,
            "niri" => DesktopFamily::Niri,
            _ => DesktopFamily::Other,
        }
    }
}

const WLR_COMPOSITORS: &[&str] = &["sway", "hyprland", "wayfire", "river", "labwc"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_family_from() {
        assert_eq!(Desktop::family_from("Budgie:GNOME"), Some(DesktopFamily::Budgie));
        assert_eq!(Desktop::family_from("KDE"), Some(DesktopFamily::Kde));
        assert_eq!(Desktop::family_from("plasma"), Some(DesktopFamily::Kde));
        assert_eq!(Desktop::family_from("GNOME"), Some(DesktopFamily::Gnome));
        assert_eq!(Desktop::family_from("X-Cinnamon"), Some(DesktopFamily::Cinnamon));
    }
}