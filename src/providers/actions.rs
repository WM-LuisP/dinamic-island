// src/providers/actions.rs

use std::path::Path;
use crate::activity::Activity;
use crate::activity::ActivitySource;
use crate::core::Core; // Para reportar actividades
use crate::window::Win; // Para manipular la ventana

/// Maneja las acciones del sistema: captura, bloqueo y apagado.
pub struct Actions;

impl Actions {
    /// Realiza una captura de pantalla.
    pub fn capture_screen(monitor: Option<&gdk::Monitor>) {
        if let Some(core_ref) = Core::get() {
            core_ref.screenshot(monitor); // Usar el método existente en Core
            // Podríamos reportar una actividad de captura si es relevante.
        }
    }

    /// Bloquea la isla (oculta ventanas y limpia portapapeles).
    pub fn set_island_locked(locked: bool) {
        if let Some(core_ref) = Core::get() {
            core_ref.set_locked(locked);
        }
    }

    /// Apaga la pantalla (ej. vía loginctl o comando específico del entorno).
    pub fn shutdown_screen() {
        // Implementación real dependerá del entorno (loginctl, pm-actions, etc.)
        // Shortcut: loginctl lock-session
        // Por ahora, solo loggeamos la intención.
        if let Some(core_ref) = Core::get() {
             core_ref.show_event(5.0, Activity::new(ActivitySource::System, 1, "Pantalla Bloqueada/Apagada".into(), "Ejecutando comando de apagado de pantalla.".into()));
        }
    }
}