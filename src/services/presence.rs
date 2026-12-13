//! Servicio de presencia: detección de rostro, rastreo de uso del equipo y bloqueo condicional.
//! Reglas:
//! - Se rastrea si el equipo está en uso (videollamada no cuenta como uso del usuario).
//! - Tras X minutos de inactividad, se activa la detección de presencia.
//! - Se toma una foto con la cámara y se valida según el modo elegido:
//!   a) Cualquier persona presente → no bloquea.
//!   b) Rostro específico (el del usuario) → no bloquea.
//! - Si no se cumple ningún criterio, se muestra un indicador de "fantasma" (burbuja)
//!   y se toman capturas cada 30s durante 1.5 min. Si tras eso aún no hay nadie, se bloquea.
//! - Movimiento de mouse (caso a) también evita el bloqueo.

use crate::config::Config;
use crate::core::{core, Event, Kind};
use crate::util::{after, every, spawn, wall};
use gtk::glib;
use opencv::{core, highgui, imgproc, objdetect, prelude::*, videoio};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Estado de la detección de presencia.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PresenceState {
    /// Usuario presente (rostro detectado o actividad reciente)
    Present,
    /// Usuario ausente (después de bloqueo)
    Away,
    /// Usuario ausente, en período de aviso antes de decidir bloqueo
    Warning,
    /// Modo fantasma: sin nadie, tomando capturas periódicas
    Ghost,
    /// Bloqueando/apagando pantalla
    Locking,
}

impl Default for PresenceState {
    fn default() -> Self {
        PresenceState::Present
    }
}

/// Modo de validación de presencia.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PresenceMode {
    /// Cualquier rostro detectado cuenta como presencia
    #[default]
    Any,
    /// Solo el rostro registrado del usuario cuenta
    Specific,
}

impl PresenceMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            PresenceMode::Any => "any",
            PresenceMode::Specific => "specific",
        }
    }
}

/// Configuración de presencia desde config.json
#[derive(Clone, Debug)]
pub struct PresenceConfig {
    pub minutes: u64,           // minutos de inactividad antes de activar detección
    pub warn: u64,              // segundos de aviso antes de bloquear
    pub paused_until: f64,      // timestamp hasta cuando está pausado
    pub start: String,          // hora inicio (HH:MM)
    pub end: String,            // hora fin (HH:MM)
    pub days: Vec<u8>,          // días de la semana (0=domingo)
    pub mode: PresenceMode,     // modo de validación (any/specific)
    pub ghost_captures: u64,    // número de capturas en modo fantasma (30 = 1.5 min cada 30s)
    pub ghost_interval_ms: u64, // intervalo entre capturas fantasma (ms)
    pub video_call_processes: Vec<String>, // procesos que indican videollamada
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
            mode: PresenceMode::Any,
            ghost_captures: 30, // 30 capturas × 30s = 15 min... ajuste: 3 capturas cada 30s = 1.5 min
            ghost_interval_ms: 30_000,
            video_call_processes: vec![
                "zoom".to_string(),
                "teams".to_string(),
                "meet".to_string(),
                "webex".to_string(),
                "skype".to_string(),
                "discord".to_string(),
                "slack".to_string(),
            ],
        }
    }
}

/// Servicio de presencia con detección facial vía OpenCV.
pub struct Presence {
    pub state: Cell<PresenceState>,
    pub last_activity: Cell<f64>,
    pub last_face_seen: Cell<u64>,
    pub warning_started: Cell<Option<u64>>,
    pub ghost_started: Cell<Option<u64>>,
    pub ghost_capture_count: Cell<u64>,
    pub last_ghost_capture: Cell<f64>,
    pub mode: Cell<PresenceMode>,
    pub face_cascade: Arc<Mutex<Option<objdetect::CascadeClassifier>>>,
    pub camera: Arc<Mutex<Option<videoio::VideoCapture>>>,
    pub running: Arc<AtomicBool>,
    pub thread_handle: RefCell<Option<thread::JoinHandle<()>>>,
    /// Rostro de referencia (modo specific) como matriz de píxeles gris.
    pub reference_face: RefCell<Option<core::Mat>>,
}

impl Default for Presence {
    fn default() -> Self {
        Self {
            state: Cell::new(PresenceState::Present),
            last_activity: Cell::new(wall()),
            last_face_seen: Cell::new(0),
            warning_started: Cell::new(None),
            ghost_started: Cell::new(None),
            ghost_capture_count: Cell::new(0),
            last_ghost_capture: Cell::new(0.0),
            mode: Cell::new(PresenceMode::Any),
            face_cascade: Arc::new(Mutex::new(None)),
            camera: Arc::new(Mutex::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            thread_handle: RefCell::new(None),
            reference_face: RefCell::new(None),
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

        // Cargar rostro de referencia si existe (modo specific)
        self.load_reference_face();

        // Hilo de detección continua de rostros
        let running = self.running.clone();
        let face_cascade = self.face_cascade.clone();
        let camera = self.camera.clone();
        let last_face_seen = self.last_face_seen.clone();
        let state = self.state.clone();
        let warning_started = self.warning_started.clone();
        let mode = self.mode.clone();

        let handle = thread::spawn(move || {
            Self::detection_loop(
                running,
                face_cascade,
                camera,
                last_face_seen,
                state,
                warning_started,
                mode,
            );
        });

        self.thread_handle.borrow_mut().replace(handle);

        // Tick cada segundo para evaluar estado de presencia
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

    /// Establece el modo de validación.
    pub fn set_mode(&self, mode: PresenceMode) {
        self.mode.set(mode);
    }

    /// Retorna el modo actual.
    pub fn get_mode(&self) -> PresenceMode {
        self.mode.get()
    }

    /// Registra una foto de referencia del rostro del usuario (modo specific).
    pub fn set_reference_face(&self, mat: core::Mat) {
        let mut gray = core::Mat::default();
        let _ = imgproc::cvt_color(&mat, &mut gray, imgproc::COLOR_BGR2GRAY, 0);
        let mut resized = core::Mat::default();
        let _ = imgproc::resize(&gray, &mut resized, core::Size::new(100, 100), 0.0, 0.0, imgproc::INTER_AREA);
        self.reference_face.borrow_mut().replace(resized);
    }

    /// Carga el rostro de referencia desde disco si existe.
    fn load_reference_face(&self) {
        let home = match std::env::var("HOME") {
            Ok(h) => h,
            Err(_) => return,
        };
        let path = format!("{home}/.config/isla/face_reference.png");
        if std::path::Path::new(&path).is_file() {
            if let Ok(img) = opencv::imgcodecs::imread(&path, opencv::imgcodecs::IMREAD_GRAYSCALE) {
                if !img.empty() {
                    let mut resized = core::Mat::default();
                    let _ = imgproc::resize(&img, &mut resized, core::Size::new(100, 100), 0.0, 0.0, imgproc::INTER_AREA);
                    self.reference_face.borrow_mut().replace(resized);
                }
            }
        }
    }

    /// Guarda el rostro de referencia en disco.
    fn save_reference_face(&self) {
        let home = match std::env::var("HOME") {
            Ok(h) => h,
            Err(_) => return,
        };
        let dir = format!("{home}/.config/isla");
        let _ = std::fs::create_dir_all(&dir);
        let path = format!("{dir}/face_reference.png");
        if let Some(mat) = self.reference_face.borrow().as_ref() {
            let _ = opencv::imgcodecs::imwrite(&path, mat, &core::Vector::new());
        }
    }

    /// ¿Hay un rostro de referencia guardado?
    pub fn has_reference_face(&self) -> bool {
        self.reference_face.borrow().as_ref().map(|m| !m.empty()).unwrap_or(false)
    }

    /// Borra el rostro de referencia (disco + memoria).
    pub fn clear_reference_face(&self) {
        *self.reference_face.borrow_mut() = None;
        if let Ok(home) = std::env::var("HOME") {
            let _ = std::fs::remove_file(format!("{home}/.config/isla/face_reference.png"));
        }
    }

    /// Captura un rostro desde la cámara y lo guarda como referencia.
    /// Devuelve Ok(()) o un mensaje de error legible.
    pub fn capture_reference_face(&self) -> Result<(), String> {
        self.ensure_camera().map_err(|e| format!("No se pudo abrir la cámara: {e}"))?;
        self.ensure_cascade().map_err(|e| format!("No se pudo cargar detector facial: {e}"))?;

        let mut cam_guard = self.camera.lock().unwrap();
        let cam = cam_guard.as_mut().ok_or("Cámara no disponible")?;
        let mut frame = core::Mat::default();
        // algunos drivers entregan el primer frame vacío/calibrando
        let mut ok = false;
        for _ in 0..10 {
            if cam.read(&mut frame).is_ok() && !frame.empty() { ok = true; break; }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        if !ok { return Err("No se pudo leer un frame de la cámara".into()); }
        drop(cam_guard);

        let mut gray = core::Mat::default();
        imgproc::cvt_color(&frame, &mut gray, imgproc::COLOR_BGR2GRAY, 0).map_err(|e| e.to_string())?;
        let mut gray_eq = core::Mat::default();
        imgproc::equalize_hist(&gray, &mut gray_eq).map_err(|e| e.to_string())?;

        let mut faces = core::Vector::<core::Rect>::new();
        let mut cascade_guard = self.face_cascade.lock().unwrap();
        let cascade = cascade_guard.as_mut().ok_or("Detector facial no cargado")?;
        cascade.detect_multi_scale(&gray_eq, &mut faces, 1.1, 3, objdetect::CASCADE_SCALE_IMAGE, core::Size::new(60, 60), core::Size::new(0, 0)).map_err(|e| e.to_string())?;
        drop(cascade_guard);

        if faces.is_empty() {
            return Err("No se detectó ningún rostro. Mira a la cámara con buena luz.".into());
        }
        // tomar el rostro más grande
        let mut best = faces.get(0).map_err(|e| e.to_string())?;
        for i in 1..faces.len() {
            let r = faces.get(i).map_err(|e| e.to_string())?;
            if r.width * r.height > best.width * best.height { best = r; }
        }
        let roi = core::Mat::roi(&gray_eq, best).map_err(|e| e.to_string())?;
        let mut resized = core::Mat::default();
        imgproc::resize(&roi, &mut resized, core::Size::new(100, 100), 0.0, 0.0, imgproc::INTER_AREA).map_err(|e| e.to_string())?;
        let mut norm = core::Mat::default();
        imgproc::equalize_hist(&resized, &mut norm).map_err(|e| e.to_string())?;
        self.reference_face.borrow_mut().replace(norm);
        self.save_reference_face();
        Ok(())
    }

    /// Prueba de detección: devuelve un mensaje para mostrar al usuario.
    pub fn test_detection(&self) -> String {
        if let Err(e) = self.ensure_camera() { return format!("Cámara no disponible: {e}"); }
        if let Err(e) = self.ensure_cascade() { return format!("Detector no disponible: {e}"); }

        let mut cam_guard = self.camera.lock().unwrap();
        let Some(cam) = cam_guard.as_mut() else { return "Cámara no disponible".into(); };
        let mut frame = core::Mat::default();
        let mut ok = false;
        for _ in 0..10 {
            if cam.read(&mut frame).is_ok() && !frame.empty() { ok = true; break; }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        if !ok { return "No se pudo capturar imagen de la cámara".into(); }
        drop(cam_guard);

        let mut gray = core::Mat::default();
        if imgproc::cvt_color(&frame, &mut gray, imgproc::COLOR_BGR2GRAY, 0).is_err() { return "Error procesando imagen".into(); }
        let mut gray_eq = core::Mat::default();
        let _ = imgproc::equalize_hist(&gray, &mut gray_eq);

        let mut faces = core::Vector::<core::Rect>::new();
        let mut cascade_guard = self.face_cascade.lock().unwrap();
        let Some(cascade) = cascade_guard.as_mut() else { return "Detector no cargado".into(); };
        let _ = cascade.detect_multi_scale(&gray_eq, &mut faces, 1.1, 3, objdetect::CASCADE_SCALE_IMAGE, core::Size::new(40, 40), core::Size::new(0, 0));
        drop(cascade_guard);

        let n = faces.len();
        if n == 0 { return "No se detectó ningún rostro.".into(); }
        let mode = self.mode.get();
        match mode {
            PresenceMode::Any => format!("Detectado: {} rostro(s). Modo 'cualquier persona' => presente.", n),
            PresenceMode::Specific => {
                if !self.has_reference_face() {
                    format!("Detectado: {} rostro(s), pero no hay rostro de referencia registrado.", n)
                } else if self.match_face() {
                    format!("Detectado: {} rostro(s). Coincide con tu rostro registrado ✓", n)
                } else {
                    format!("Detectado: {} rostro(s), pero NO coincide con tu rostro registrado.", n)
                }
            }
        }
    }

    /// Asegura que la cámara esté abierta (la abre si no).
    fn ensure_camera(&self) -> opencv::Result<()> {
        let mut guard = self.camera.lock().unwrap();
        let needs_open = guard.as_ref().map(|c| !c.is_opened().unwrap_or(false)).unwrap_or(true);
        if needs_open {
            let mut cam = videoio::VideoCapture::new(0, videoio::CAP_ANY)?;
            if !cam.is_opened()? {
                return Err(opencv::Error::new(core::StsError, "No se pudo abrir la cámara"));
            }
            cam.set(videoio::CAP_PROP_FRAME_WIDTH, 320.0)?;
            cam.set(videoio::CAP_PROP_FRAME_HEIGHT, 240.0)?;
            cam.set(videoio::CAP_PROP_FPS, 5.0)?;
            *guard = Some(cam);
        }
        Ok(())
    }

    /// Asegura que el cascade esté cargado.
    fn ensure_cascade(&self) -> opencv::Result<()> {
        let mut guard = self.face_cascade.lock().unwrap();
        if guard.is_none() {
            let mut cascade = objdetect::CascadeClassifier::default()?;
            let cascade_path = format!(
                "{}/haarcascade_frontalface_default.xml",
                std::env::var("OPENCV_HAAR_CASCADES").unwrap_or_else(|_| "/usr/share/opencv4/haarcascades".to_string())
            );
            let loaded = cascade.load(&cascade_path)?;
            if !loaded || cascade.empty()? {
                return Err(opencv::Error::new(core::StsError, "No se pudo cargar haarcascade"));
            }
            *guard = Some(cascade);
        }
        Ok(())
    }

    /// Carga el clasificador Haar para detección de rostros.
    fn load_face_cascade(&self) -> opencv::Result<()> {
        let mut cascade = objdetect::CascadeClassifier::default()?;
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
        cam.set(videoio::CAP_PROP_FRAME_WIDTH, 320.0)?;
        cam.set(videoio::CAP_PROP_FRAME_HEIGHT, 240.0)?;
        cam.set(videoio::CAP_PROP_FPS, 5.0)?;
        self.camera.lock().unwrap().replace(cam);
        Ok(())
    }

    /// Bucle principal de detección facial (hilo separado).
    fn detection_loop(
        running: Arc<AtomicBool>,
        face_cascade: Arc<Mutex<Option<objdetect::CascadeClassifier>>>,
        camera: Arc<Mutex<Option<videoio::VideoCapture>>>,
        last_face_seen: Cell<u64>,
        state: Cell<PresenceState>,
        warning_started: Cell<Option<u64>>,
        mode: Cell<PresenceMode>,
    ) {
        let mut frame = core::Mat::default();
        let mut gray = core::Mat::default();
        let mut faces = core::Vector::<core::Rect>::new();

        while running.load(Ordering::SeqCst) {
            let mut cam_guard = camera.lock().unwrap();
            if let Some(cam) = cam_guard.as_mut() {
                if cam.read(&mut frame).is_ok() && !frame.empty() {
                    let mut gray2 = core::Mat::default();
                    let _ = imgproc::cvt_color(&frame, &mut gray2, imgproc::COLOR_BGR2GRAY, 0);
                    let _ = imgproc::equalize_hist(&gray2, &mut gray);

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

                            // Si hay rostro y estábamos en warning o ghost, volver a present
                            let st = state.get();
                            if st == PresenceState::Warning || st == PresenceState::Ghost {
                                state.set(PresenceState::Present);
                                warning_started.set(None);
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

            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Registra actividad del usuario (teclado/ratón).
    pub fn activity(&self) {
        self.last_activity.set(wall());
        let st = self.state.get();
        if st == PresenceState::Away || st == PresenceState::Warning || st == PresenceState::Ghost {
            self.state.set(PresenceState::Present);
            self.warning_started.set(None);
            self.ghost_started.set(None);
            self.ghost_capture_count.set(0);
            core().presence_face_detected();
        }
    }

    /// Verifica si hay una videollamada activa (procesos conocidos).
    fn is_video_call_active(&self) -> bool {
        let cfg = self.config();
        if cfg.video_call_processes.is_empty() {
            return false;
        }
        // Revisar /proc para procesos activos
        let Ok(entries) = std::fs::read_dir("/proc") else { return false };
        for entry in entries.flatten() {
            let pid = match entry.file_name().to_str() {
                Some(s) => s.parse::<u32>().ok(),
                None => continue,
            };
            let Some(pid) = pid else { continue };
            let cmdline_path = format!("/proc/{pid}/cmdline");
            if let Ok(cmdline) = std::fs::read_to_string(&cmdline_path) {
                let lower = cmdline.to_lowercase();
                if cfg.video_call_processes.iter().any(|p| lower.contains(&p.to_lowercase())) {
                    return true;
                }
            }
        }
        false
    }

    /// Verifica si estamos en horario activo.
    fn in_active_hours(&self) -> bool {
        let cfg = core().cfg.borrow();
        let presence = &cfg.data["presence"];
        let now = wall() as u64;
        let now_secs = now % 86400;

        let empty_vec = vec![];
        let days = presence["days"].as_array().unwrap_or(&empty_vec);
        let today = (now / 86400 + 4) % 7;
        if !days.iter().any(|d| d.as_u64().unwrap_or(99) == today) {
            return false;
        }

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
        let mode_str = p["mode"].as_str().unwrap_or("any");
        let mode = if mode_str == "specific" {
            PresenceMode::Specific
        } else {
            PresenceMode::Any
        };
        PresenceConfig {
            minutes: p["minutes"].as_u64().unwrap_or(5),
            warn: p["warn"].as_u64().unwrap_or(30),
            paused_until: p["paused_until"].as_f64().unwrap_or(0.0),
            start: p["start"].as_str().unwrap_or("08:00").to_string(),
            end: p["end"].as_str().unwrap_or("18:00").to_string(),
            days: p["days"].as_array().unwrap_or(&vec![]).iter().filter_map(|v| v.as_u64().map(|x| x as u8)).collect(),
            mode,
            ghost_captures: p["ghost_captures"].as_u64().unwrap_or(3),
            ghost_interval_ms: p["ghost_interval_ms"].as_u64().unwrap_or(30_000),
            video_call_processes: p["video_call_processes"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect(),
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

        // Si hay videollamada activa, el equipo está "en uso" pero no por el usuario directamente.
        // No activar presencia por inactividad durante videollamada.
        if self.is_video_call_active() {
            self.state.set(PresenceState::Present);
            self.warning_started.set(None);
            self.ghost_started.set(None);
            self.ghost_capture_count.set(0);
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
            PresenceState::Away => {
                if recent_presence {
                    self.state.set(PresenceState::Present);
                    core().presence_face_detected();
                }
            }
            PresenceState::Warning => {
                if recent_presence {
                    // Usuario volvió (actividad o rostro)
                    self.state.set(PresenceState::Present);
                    self.warning_started.set(None);
                    core().presence_face_detected();
                } else if let Some(warn_start) = self.warning_started.get() {
                    let warn_start_f = warn_start as f64;
                    if now - warn_start_f >= warn_secs {
                        // Tiempo de aviso agotado -> entrar en modo fantasma
                        self.state.set(PresenceState::Ghost);
                        self.ghost_started.set(Some(now as u64));
                        self.ghost_capture_count.set(0);
                        self.last_ghost_capture.set(0.0);
                        core().ev_pill(0.0, "emblem-unreadable-symbolic", Some("red"), "Modo fantasma");
                    } else {
                        let remaining = warn_secs - (now - warn_start_f);
                        core().ev_pill(remaining as f64, "dialog-warning-symbolic", Some("orange"), "Bloqueando en");
                    }
                }
            }
            PresenceState::Ghost => {
                // Tomar capturas periódicas y validar presencia
                if recent_presence {
                    // Alguien regresó durante modo fantasma
                    self.state.set(PresenceState::Present);
                    self.ghost_started.set(None);
                    self.ghost_capture_count.set(0);
                    core().presence_face_detected();
                    return;
                }

                // Verificar si ya pasó el tiempo total de modo fantasma
                if let Some(ghost_start) = self.ghost_started.get() {
                    let ghost_start_f = ghost_start as f64;
                    let total_ghost_time = cfg.ghost_captures as f64 * (cfg.ghost_interval_ms as f64 / 1000.0);
                    if now - ghost_start_f >= total_ghost_time {
                        // Tiempo agotado sin nadie -> bloquear
                        self.state.set(PresenceState::Locking);
                        self.lock_screen();
                        return;
                    }
                }

                // Tomar captura periódica
                if now - self.last_ghost_capture.get() >= cfg.ghost_interval_ms as f64 / 1000.0 {
                    self.take_ghost_capture();
                    self.last_ghost_capture.set(now);
                    self.ghost_capture_count.set(self.ghost_capture_count.get() + 1);
                }
            }
            PresenceState::Locking => {
                // Esperar a que termine el bloqueo
            }
        }
    }

    /// Toma una captura en modo fantasma y valida si hay alguien.
    fn take_ghost_capture(&self) {
        let mut cam_guard = self.camera.lock().unwrap();
        let Some(cam) = cam_guard.as_mut() else { return };

        let mut frame = core::Mat::default();
        if cam.read(&mut frame).is_err() || frame.empty() {
            return;
        }

        let mut gray = core::Mat::default();
        let _ = imgproc::cvt_color(&frame, &mut gray, imgproc::COLOR_BGR2GRAY, 0);
        let mut gray_eq = core::Mat::default();
        let _ = imgproc::equalize_hist(&gray, &mut gray_eq);

        let mut faces = core::Vector::<core::Rect>::new();
        let mut cascade_guard = self.face_cascade.lock().unwrap();
        if let Some(cascade) = cascade_guard.as_mut() {
            let _ = cascade.detect_multi_scale(
                &gray_eq,
                &mut faces,
                1.1,
                3,
                objdetect::CASCADE_SCALE_IMAGE,
                core::Size::new(30, 30),
                core::Size::new(0, 0),
            );
        }
        drop(cascade_guard);
        drop(cam_guard);

        if faces.len() > 0 {
            // Hay rostro(s) detectado(s)
            let mode = self.mode.get();
            let recognized = match mode {
                PresenceMode::Any => true, // cualquier rostro cuenta
                PresenceMode::Specific => {
                    // Comparar con rostro de referencia
                    self.match_face()
                }
            };

            if recognized {
                // Rostro válido -> volver a present
                self.state.set(PresenceState::Present);
                self.ghost_started.set(None);
                self.ghost_capture_count.set(0);
                self.last_face_seen.set(wall() as u64);
                core().presence_face_detected();
            }
            // Si no se reconoce (modo specific y no es el usuario), continuar en ghost
        }
        // Si no hay caras, continuar en ghost
    }

    /// Compara un rostro detectado con el rostro de referencia (modo specific).
    /// Usa diferencia absoluta media entre una captura actual y la referencia.
    fn match_face(&self) -> bool {
        // Obtener el rostro de referencia
        let reference = self.reference_face.borrow();
        let Some(ref_mat) = reference.as_ref() else { return false };
        if ref_mat.empty() {
            return false;
        }
        let ref_clone = ref_mat.clone();
        drop(reference);

        // Tomar una captura actual
        let mut cam_guard = self.camera.lock().unwrap();
        let Some(cam) = cam_guard.as_mut() else { return false };

        let mut frame = core::Mat::default();
        if cam.read(&mut frame).is_err() || frame.empty() {
            return false;
        }
        drop(cam_guard);

        let mut gray = core::Mat::default();
        let _ = imgproc::cvt_color(&frame, &mut gray, imgproc::COLOR_BGR2GRAY, 0);
        let mut gray_eq = core::Mat::default();
        let _ = imgproc::equalize_hist(&gray, &mut gray_eq);
        let mut resized = core::Mat::default();
        let _ = imgproc::resize(&gray_eq, &mut resized, core::Size::new(100, 100), 0.0, 0.0, imgproc::INTER_AREA);
        let mut resized_eq = core::Mat::default();
        let _ = imgproc::equalize_hist(&resized, &mut resized_eq);

        let mut diff = core::Mat::default();
        if let Ok(()) = core::absdiff(&resized_eq, &ref_clone, &mut diff) {
            if let Ok(mean_val) = core::mean(&diff, &core::Mat::default()) {
                let mean = mean_val[0];
                if mean < 40.0 {
                    return true;
                }
            }
        }
        false
    }

    /// Bloquea la pantalla y apaga el monitor.
    pub fn lock_screen(&self) {
        let _ = std::process::Command::new("loginctl").args(["lock-session"]).status();
        let _ = std::process::Command::new("xset").args(["dpms", "force", "off"]).status();
        let _ = std::process::Command::new("gnome-screensaver-command").args(["-l"]).status();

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
        self.ghost_started.set(None);
        self.ghost_capture_count.set(0);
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

    /// Verifica si está en modo fantasma.
    pub fn is_ghost(&self) -> bool {
        self.state.get() == PresenceState::Ghost
    }

    /// Retorna el progreso del modo fantasma (0.0 - 1.0).
    pub fn ghost_progress(&self) -> f64 {
        if self.state.get() != PresenceState::Ghost {
            return 0.0;
        }
        let cfg = self.config();
        if let Some(ghost_start) = self.ghost_started.get() {
            let ghost_start_f = ghost_start as f64;
            let now = wall();
            let total = cfg.ghost_captures as f64 * (cfg.ghost_interval_ms as f64 / 1000.0);
            if total > 0.0 {
                return ((now - ghost_start_f) / total).clamp(0.0, 1.0);
            }
        }
        0.0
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

    #[test]
    fn mode_as_str() {
        assert_eq!(PresenceMode::Any.as_str(), "any");
        assert_eq!(PresenceMode::Specific.as_str(), "specific");
    }

    #[test]
    fn default_mode_is_any() {
        assert_eq!(PresenceConfig::default().mode, PresenceMode::Any);
    }
}