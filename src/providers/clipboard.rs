// src/providers/clipboard.rs

use std::process::Command;
use crate::activity::Activity;
use crate::activity::ActivitySource;
use crate::core::Core; // Necesario para acceder a core().show_event()
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

/// Servicio para monitorear el portapapeles.
pub struct Clip {
    active: AtomicBool,
    last_content: std::sync::Mutex<Option<String>>,
}

impl Clip {
    pub fn new() -> Self {
        Clip {
            active: AtomicBool::new(false),
            last_content: std::sync::Mutex::new(None),
        }
    }

    pub fn start(&self) {
        if self.active.swap(true, Ordering::SeqCst) {
            return; // Ya corriendo
        }
        // Usar un hilo separado para el polling
        thread::spawn(move || {
            loop {
                // En un entorno GTK real, el polling debe hacerse a través de un glib::timeout_add_local_full
                // Pero por simplicidad de prueba/migración, simulamos un intervalo corto.
                thread::sleep(std::time::Duration::from_millis(500)); 
                
                if let Ok(content) = self.read_clipboard() {
                    let mut last = self.last_content.lock().unwrap();
                    if last.as_ref() != Some(&content) {
                        *last = Some(content.clone());
                        // Notificar actividad al core
                        if let Some(core_ref) = Core::get() {
                            core_ref.show_event(1.5, Activity::new(ActivitySource::System, 3, "Portapapeles actualizado".into(), format!("Contenido: {}...", content.chars().take(30).collect::<String>())));
                        }
                    }
                } else {
                    // Error de lectura, no notificar.
                }
            }
        });
    }

    pub fn clear(&self) {
        let mut last = self.last_content.lock().unwrap();
        *last = None;
    }

    fn read_clipboard(&self) -> Result<String, String> {
        // Intentar Wayland primero, luego X11
        if cfg!(target_os = "linux") {
            // Preferir wl-paste si está disponible (Wayland)
            if Command::new("wl-paste").arg("").output().is_ok() {
                let output = Command::new("wl-paste").output().map_err(|e| format!("wl-paste error: {}", e))?;
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                    return Ok(stdout);
                }
            }
            // Fallback a xclip (X11)
            let output = Command::new("xclip").args(&["-o"]).output().map_err(|e| format!("xclip error: {}", e))?;
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                return Ok(stdout);
            }
        }
        Err("No se encontró wl-paste ni xclip, o ambos fallaron.".to_string())
    }
}