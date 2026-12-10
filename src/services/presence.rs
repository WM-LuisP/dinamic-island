//! Servicio de presencia: detección de rostro y bloqueo de pantalla.
//! Basado en presence.py, identity.py, lockguard.py del original Python/GTK3.

use crate::config::Config;
use crate::core::{core, Event, Kind};
use crate::util::{after, every, spawn, wall};
use gtk::glib;
use opencv::{core, highgui, imgproc, objdetect, prelude::*, videoio};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// Estado de la detección de presencia.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PresenceState {
    /// Usuario presente (rostro detectado o actividad reciente)
    Present,
    /// Usuario ausente (sin rostro y sin actividad)
    Away,
    /// En período de aviso antes de bloquear
    Warning,
    /// Bloqueando/apagando pantalla
    Locking,
}

impl Default for PresenceState {
    fn default() -> Self {
        PresenceState::Present
    }
}

/// Configuración de presencia desde config.json
#[derive(Clone, Debug)]
pub struct PresenceConfig {
    pub minutes: u64,      // minutos sin presencia antes de avisar
    pub warn: u64,         // segundos de aviso antes de bloquear
    pub paused_until: f64, // timestamp hasta cuando está pausado
    pub start: String,     // hora inicio (HH:MM)
    pub end: String,       // hora fin (HH:MM)
    pub days: Vec<u8>,     // días de la semana (0=domingo)
}

impl Default for PresenceConfig {
    fn default() -> Self {
        Self {
            minutes: 5,
            warn: 30,
            paused_until: 0.0,
            start: "08:00".to_string(),
            end: "18:00".to_string(),
            days: vec![0, 1, 2, 3, 4], // L-V
        }
    }
}

/// Servicio de presencia con detección facial vía OpenCV.
pub struct Presence {
    pub state: Cell<PresenceState>,
    pub last_activity: Cell<f64>,
    pub last_face_seen: Cell<u64>,
    pub warning_started: Cell<Option<u64>>,
    pub face_cascade: Arc<Mutex<Option<objdetect::CascadeClassifier>>>,
    pub camera: Arc<Mutex<Option<videoio::VideoCapture>>>,
    pub running: Arc<AtomicBool>,
    pub thread_handle: RefCell<Option<thread::JoinHandle<()>>>,
}

impl Default for Presence {
    fn default() -> Self {
        Self {
            state: Cell::new(PresenceState::Present),
            last_activity: Cell::new(wall()),
            last_face_seen: Cell::new(0),
            warning_started: Cell::new(None),
            face_cascade: Arc::new(Mutex::new(None)),
            camera: Arc::new(Mutex::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            thread_handle: RefCell::new(None),
        }
    }
}

impl Presence {
    /// Inicia el servicio de presencia.
    pub fn start(&self) {
        if !core().cfg.borrow().feature("presence") {
            return;
        }
        if self.running.swap(true, Ordering::SeqCst) {
            return; // ya está corriendo
        }

        // Cargar clasificador de rostros
        if let Err(e) = self.load_face_cascade() {
            eprintln!("presence: no se pudo cargar cascade: {e}");
            self.running.store(false, Ordering::SeqCst);
            return;
        }

        // Abrir cámara
        if let Err(e) = self.open_camera() {
            eprintln!("presence: no se pudo abrir cámara: {e}");
            self.running.store(false, Ordering::SeqCst);
            return;
        }

        // Hilo de detección
        let running = self.running.clone();
        let face_cascade = self.face_cascade.clone();
        let camera = self.camera.clone();
        let last_face_seen = self.last_face_seen.clone();
        let state = self.state.clone();
        let warning_started = self.warning_started.clone();
        let last_activity = self.last_activity.clone();

        let handle = thread::spawn(move || {
            Self::detection_loop(
                running,
                face_cascade,
                camera,
                last_face_seen,
                state,
                warning_started,
                last_activity,
            );
        });

        self.thread_handle.borrow_mut().replace(handle);

        // Tick cada segundo para evaluar estado
        every(1000, || core().presence_tick());
    }

    /// Detiene el servicio de presencia.
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.thread_handle.borrow_mut().take() {
            let _ = handle.join();
        }
        if let Some(mut cam) = self.camera.lock().unwrap().take() {
            let _ = cam.release();
        }
    }

    /// Carga el clasificador Haar para detección de rostros.
    fn load_face_cascade(&self) -> opencv::Result<()> {
        let mut cascade = objdetect::CascadeClassifier::default()?;
        // Usar el clasificador frontal por defecto de OpenCV
        let cascade_path = format!(
            "{}/haarcascade_frontalface_default.xml",
            std::env::var("OPENCV_HAAR_CASCADES").unwrap_or_else(|_| "/usr/share/opencv4/haarcascades".to_string())
        );
        cascade.load(&cascade_path)?;
        self.face_cascade.lock().unwrap().replace(cascade);
        Ok(())
    }

    /// Abre la cámara por defecto.
    fn open_camera(&self) -> opencv::Result<()> {
        let mut cam = videoio::VideoCapture::new(0, videoio::CAP_ANY)?;
        if !cam.is_opened()? {
            return Err(opencv::Error::new(
                core::StsError,
                "No se pudo abrir la cámara",
            ));
        }
        // Configurar resolución baja para rendimiento
        cam.set(videoio::CAP_PROP_FRAME_WIDTH, 320.0)?;
        cam.set(videoio::CAP_PROP_FRAME_HEIGHT, 240.0)?;
        cam.set(videoio::CAP_PROP_FPS, 5.0)?;
        self.camera.lock().unwrap().replace(cam);
        Ok(())
    }

    /// Bucle principal de detección facial.
    fn detection_loop(
        running: Arc<AtomicBool>,
        face_cascade: Arc<Mutex<Option<objdetect::CascadeClassifier>>>,
        camera: Arc<Mutex<Option<videoio::VideoCapture>>>,
        last_face_seen: Cell<u64>,
        state: Cell<PresenceState>,
        warning_started: Cell<Option<u64>>,
        last_activity: Cell<f64>,
    ) {
        let mut frame = core::Mat::default();
        let mut gray = core::Mat::default();
        let mut faces = core::Vector::<core::Rect>::new();

        while running.load(Ordering::SeqCst) {
            // Capturar frame
            let mut cam_guard = camera.lock().unwrap();
            if let Some(cam) = cam_guard.as_mut() {
                if cam.read(&mut frame).is_ok() && !frame.empty() {
                    // Convertir a escala de grises
                    let mut gray2 = core::Mat::default();
                    let _ = imgproc::cvt_color(&frame, &mut gray2, imgproc::COLOR_BGR2GRAY, 0);
                    let _ = imgproc::equalize_hist(&gray2, &mut gray);

                    // Detectar rostros
                    let mut cascade_guard = face_cascade.lock().unwrap();
                    if let Some(cascade) = cascade_guard.as_mut() {
                        let _ = cascade.detect_multi_scale(
                            &gray,
                            &mut faces,
                            1.1,
                            3,
                            objdetect::CASCADE_SCALE_IMAGE,
                            core::Size::new(30, 30),
                            core::Size::new(0, 0),
                        );

                        if faces.len() > 0 {
                            last_face_seen.set(wall() as u64);
                            if state.get() == PresenceState::Away || state.get() == PresenceState::Warning {
                                state.set(PresenceState::Present);
                                warning_started.set(None);
                                // Notificar al hilo principal
                                glib::idle_add_local(|| {
                                    core().presence_face_detected();
                                    glib::ControlFlow::Break
                                });
                            }
                        }
                    }
                }
            }
            drop(cam_guard);

            // Pequeña pausa para no consumir 100% CPU
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Registra actividad del usuario (teclado/ratón).
    pub fn activity(&self) {
        self.last_activity.set(wall());
        if self.state.get() == PresenceState::Away || self.state.get() == PresenceState::Warning {
            self.state.set(PresenceState::Present);
            self.warning_started.set(None);
            core().presence_face_detected(); // reutiliza la misma notificación
        }
    }

    /// Verifica si estamos en horario activo.
    fn in_active_hours(&self) -> bool {
        let cfg = core().cfg.borrow();
        let presence = &cfg.data["presence"];
        let now = wall() as u64;
        let now_secs = now % 86400; // segundos desde medianoche

        // Verificar día de la semana (0=domingo en chrono, pero wall() usa Unix epoch)
        let empty_vec = vec![];
        let days = presence["days"].as_array().unwrap_or(&empty_vec);
        let today = (now / 86400 + 4) % 7; // ajustar: 1970-01-01 era jueves (4)
        if !days.iter().any(|d| d.as_u64().unwrap_or(99) == today) {
            return false;
        }

        // Verificar hora
        let start = presence["start"].as_str().unwrap_or("08:00");
        let end = presence["end"].as_str().unwrap_or("18:00");
        let start_secs = Self::parse_time(start).unwrap_or(8 * 3600);
        let end_secs = Self::parse_time(end).unwrap_or(18 * 3600);

        now_secs >= start_secs && now_secs <= end_secs
    }

    /// Parsea HH:MM a segundos.
    fn parse_time(s: &str) -> Option<u64> {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() == 2 {
            parts[0].parse::<u64>().ok().and_then(|h| {
                parts[1].parse::<u64>().ok().map(|m| h * 3600 + m * 60)
            })
        } else {
            None
        }
    }

    /// Obtiene la configuración de presencia.
    fn config(&self) -> PresenceConfig {
        let cfg = core().cfg.borrow();
        let p = &cfg.data["presence"];
        PresenceConfig {
            minutes: p["minutes"].as_u64().unwrap_or(5),
            warn: p["warn"].as_u64().unwrap_or(30),
            paused_until: p["paused_until"].as_f64().unwrap_or(0.0),
            start: p["start"].as_str().unwrap_or("08:00").to_string(),
            end: p["end"].as_str().unwrap_or("18:00").to_string(),
            days: p["days"].as_array().unwrap_or(&vec![]).iter().filter_map(|v| v.as_u64().map(|x| x as u8)).collect(),
        }
    }

    /// Tick periódico (llamado desde core cada segundo).
    pub fn tick(&self) {
        if !core().cfg.borrow().feature("presence") {
            return;
        }

        let cfg = self.config();
        let now = wall();

        // Verificar si está pausado
        if now < cfg.paused_until {
            return;
        }

        // Verificar horario activo
        if !self.in_active_hours() {
            return;
        }

        let state = self.state.get();
        let last_face = self.last_face_seen.get() as f64;
        let last_act = self.last_activity.get();
        let minutes_ago = cfg.minutes as f64 * 60.0;
        let warn_secs = cfg.warn as f64;

        // Usuario presente si hubo rostro o actividad reciente
        let recent_presence = (now - last_face) < minutes_ago || (now - last_act) < minutes_ago;

        match state {
            PresenceState::Present => {
                if !recent_presence {
                    // Empezar período de aviso
                    self.state.set(PresenceState::Warning);
                    self.warning_started.set(Some(now as u64));
                    core().ev_pill(warn_secs as f64, "dialog-warning-symbolic", Some("orange"), "Sin presencia");
                }
            }
            PresenceState::Warning => {
                if recent_presence {
                    // Usuario volvió
                    self.state.set(PresenceState::Present);
                    self.warning_started.set(None);
                    core().presence_face_detected();
                } else if let Some(warn_start) = self.warning_started.get() {
                    let warn_start_f = warn_start as f64;
                    if now - warn_start_f >= warn_secs {
                        // Tiempo de aviso agotado -> bloquear
                        self.state.set(PresenceState::Locking);
                        self.lock_screen();
                    } else {
                        // Actualizar cuenta atrás en la píldora
                        let remaining = warn_secs - (now - warn_start_f);
                        core().ev_pill(remaining as f64, "dialog-warning-symbolic", Some("orange"), "Bloqueando en");
                    }
                }
            }
            PresenceState::Locking => {
                // Esperar a que termine el bloqueo
            }
            PresenceState::Away => {
                if recent_presence {
                    self.state.set(PresenceState::Present);
                    core().presence_face_detected();
                }
            }
        }
    }

    /// Bloquea la pantalla y apaga el monitor.
    pub fn lock_screen(&self) {
        // Intentar bloquear con loginctl (systemd)
        let _ = std::process::Command::new("loginctl").args(["lock-session"]).status();

        // Apagar pantalla con DPMS
        let _ = std::process::Command::new("xset").args(["dpms", "force", "off"]).status();

        // También intentar con gnome-screensaver o similar
        let _ = std::process::Command::new("gnome-screensaver-command").args(["-l"]).status();

        // Marcar como away después de bloquear
        after(2000, || {
            core().presence_locked();
        });
    }

    /// Pausa la detección por N minutos.
    pub fn pause(&self, minutes: u64) {
        let mut cfg = core().cfg.borrow_mut();
        let now = wall();
        cfg.data["presence"]["paused_until"] = (now + minutes as f64 * 60.0).into();
        cfg.save();
        self.state.set(PresenceState::Present);
        self.warning_started.set(None);
    }

    /// Reanuda la detección.
    pub fn resume(&self) {
        let mut cfg = core().cfg.borrow_mut();
        cfg.data["presence"]["paused_until"] = (0.0_f64).into();
        cfg.save();
    }

    /// Verifica si está pausado.
    pub fn is_paused(&self) -> bool {
        let cfg = core().cfg.borrow();
        let paused = cfg.data["presence"]["paused_until"].as_f64().unwrap_or(0.0);
        wall() < paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_time() {
        assert_eq!(Presence::parse_time("08:00"), Some(8 * 3600));
        assert_eq!(Presence::parse_time("18:30"), Some(18 * 3600 + 30 * 60));
        assert_eq!(Presence::parse_time("00:00"), Some(0));
        assert_eq!(Presence::parse_time("23:59"), Some(23 * 3600 + 59 * 60));
        assert_eq!(Presence::parse_time("invalid"), None);
    }
}