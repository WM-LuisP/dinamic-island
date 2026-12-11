//! Detección de shell/panel presente (port de platform/shell.py).
use std::process::Command;

/// Verifica si hay un panel/shell presente que pueda cubrir la isla.
pub fn present() -> bool {
    // Verificar paneles conocidos
    let panels = [
        "plasmashell",      // KDE
        "gnome-shell",      // GNOME
        "budgie-panel",     // Budgie
        "cinnamon",         // Cinnamon
        "mate-panel",       // MATE
        "xfce4-panel",      // XFCE
        "lxqt-panel",       // LXQt
        "lxpanel",          // LXDE
        "waybar",           // Waybar
        "eww",              // eww
        "polybar",          // Polybar
    ];

    for panel in panels {
        if Command::new("pgrep").arg("-x").arg(panel).status().map(|s| s.success()).unwrap_or(false) {
            return true;
        }
    }
    false
}