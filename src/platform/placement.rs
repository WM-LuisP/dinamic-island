//! Backends de colocación de ventana (port de platform/placement.py).
use crate::platform::desktop::Desktop;
use std::collections::HashMap;

/// Backend de ventana disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    LayerShell,
    X11,
}

impl Backend {
    pub fn name(&self) -> &'static str {
        match self {
            Backend::LayerShell => "layer-shell",
            Backend::X11 => "x11",
        }
    }
}

/// Todos los backends conocidos.
pub fn BACKENDS() -> HashMap<&'static str, Backend> {
    let mut m = HashMap::new();
    m.insert("layer-shell", Backend::LayerShell);
    m.insert("x11", Backend::X11);
    m
}

/// Verifica si layer-shell está soportado (port de ui/placement.py layer_shell_supported).
pub fn layer_shell_supported() -> bool {
    // En GTK3/4, layer-shell se verifica en tiempo de ejecución
    // Aquí devolvemos true si estamos en Wayland con compositor wlroots
    let desktop = Desktop::detect();
    desktop.wayland() && desktop.wlr()
}