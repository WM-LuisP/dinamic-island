//! Qué apps suenan, llamadas, nivel real por bandas y quién usa la cámara o el micrófono.
//!
//! El nivel se mide del «monitor» de la salida con parec, solo mientras algo suena. Se nombra
//! «isla peak detect» para que el detector de micrófono no lo tome por una grabación.
use crate::core::core;
use crate::util::{has, mono, tied};
use gtk::glib;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const RATE: f64 = 8000.0;
const CHUNK: usize = 400;
const BANDS: [f64; 4] = [125.0, 375.0, 1250.0, 3250.0];
const BANDS_D: [f64; 10] = [80.0, 130.0, 200.0, 300.0, 450.0, 700.0, 1050.0, 1600.0, 2400.0, 3400.0];
const CLIENT: &str = "isla-dinamica-meter";
const IGNORE: [&str; 8] = ["pw-play", "paplay", "aplay", "canberra-gtk-play", "speech-dispatcher", "parec", "pw-record", "pw-cat"];

pub struct Meter {
    pub levels: Option<Vec<f64>>,
    pub level: f64,
    loud_at: f64,
}

pub static METER: Mutex<Meter> = Mutex::new(Meter { levels: None, level: 0.0, loud_at: 0.0 });
/// Las funciones «audio» y «privacy», copiadas aquí para los hilos.
pub static AUDIO_ON: AtomicBool = AtomicBool::new(true);
pub static PRIVACY_ON: AtomicBool = AtomicBool::new(true);
static DETAIL_UNTIL: AtomicU64 = AtomicU64::new(0);

pub fn levels() -> Option<Vec<f64>> {
    if AUDIO_ON.load(Ordering::Relaxed) { METER.lock().unwrap().levels.clone() } else { None }
}

/// Espectro detallado durante 1,5 s (reproductor desplegado).
pub fn want_detail() {
    DETAIL_UNTIL.store(((mono() + 1.5) * 1000.0) as u64, Ordering::Relaxed);
}

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    pub outputs: Vec<String>,
    pub mic: Vec<String>,
    /// (app, desde cuándo)
    pub call: Option<(String, f64)>,
    pub audible: bool,
}

#[derive(Default)]
pub struct AudioWatch {
    st: RefCell<Snapshot>,
    /// (cámara, micrófono)
    pub privacy: RefCell<(Vec<String>, Vec<String>)>,
}

pub fn pretty(name: &str) -> String {
    let n = name.trim();
    match n.to_lowercase().as_str() {
        "" => "Una app".into(),
        "chrome" | "google-chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "obs" => "OBS".into(),
        _ => {
            let mut c = n.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

fn prop<'a>(s: &'a Value, k: &str) -> &'a str {
    s["properties"][k].as_str().unwrap_or("")
}

fn app(s: &Value) -> String {
    let n = prop(s, "application.name");
    pretty(if n.is_empty() { prop(s, "application.process.binary") } else { n })
}

fn meter(s: &Value) -> bool {
    prop(s, "media.name").to_lowercase().contains("peak detect")
}

/// Apps que reproducen: sin pausar y sin contar los sonidos de aviso.
pub fn outputs(list: &Value) -> Vec<String> {
    uniq(list, |s| prop(s, "application.name") != CLIENT && !meter(s) && !IGNORE.contains(&prop(s, "application.process.binary"))
        && prop(s, "media.role") != "event")
}

/// Apps que graban del micrófono (no las que graban lo que suena).
pub fn mics(list: &Value) -> Vec<String> {
    uniq(list, |s| !meter(s) && prop(s, "stream.capture.sink") != "true" && !prop(s, "target.object").ends_with(".monitor")
        && prop(s, "application.name") != CLIENT)
}

fn uniq(list: &Value, keep: impl Fn(&Value) -> bool) -> Vec<String> {
    let it = list.as_array().into_iter().flatten();
    it.filter(|s| !s["corked"].as_bool().unwrap_or(false) && keep(s)).map(app).collect::<BTreeSet<_>>().into_iter().collect()
}

fn streams(kind: &str) -> Value {
    let out = Command::new("pactl").args(["-f", "json", "list", kind]).env("LC_ALL", "C").stderr(Stdio::null()).output();
    out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or(Value::Null)
}

/// Procesos del usuario con /dev/video* abierto, sin contar la propia isla.
fn camera_users() -> Vec<String> {
    let (mut named, mut any) = (BTreeSet::new(), false);
    let me = std::process::id().to_string();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if pid == me || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let fds = std::fs::read_dir(e.path().join("fd")).into_iter().flatten().flatten();
        if fds.filter_map(|f| std::fs::read_link(f.path()).ok()).any(|l| l.starts_with("/dev/") && l.to_string_lossy().starts_with("/dev/video")) {
            any = true;
            let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
            if !["pipewire", "wireplumber", "pipewire-pulse"].contains(&comm.trim()) {
                named.insert(pretty(&comm));
            }
        }
    }
    if any && named.is_empty() {
        named.insert("Una app (vía PipeWire)".into());
    }
    named.into_iter().collect()
}

impl AudioWatch {
    pub fn start(&self) {
        std::thread::spawn(|| {
            let mut child: Option<Child> = None;
            loop {
                let (outs, mic) = if AUDIO_ON.load(Ordering::Relaxed) {
                    (outputs(&streams("sink-inputs")), mics(&streams("source-outputs")))
                } else {
                    (vec![], vec![])
                };
                let want = !outs.is_empty();
                glib::idle_add_once(move || core().audio.apply(outs, mic));
                let dead = child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
                if !want || dead {
                    if let Some(mut c) = child.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    let mut m = METER.lock().unwrap();
                    m.levels = None;
                    m.level = 0.0;
                }
                if want && child.is_none() {
                    child = start_meter();
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
        std::thread::spawn(|| loop {
            let (cam, mic) = if PRIVACY_ON.load(Ordering::Relaxed) {
                (camera_users(), mics(&streams("source-outputs")))
            } else {
                (vec![], vec![])
            };
            glib::idle_add_once(move || core().audio.privacy_update(cam, mic));
            std::thread::sleep(Duration::from_secs(3));
        });
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut s = self.st.borrow().clone();
        s.audible = !s.outputs.is_empty() && mono() - METER.lock().unwrap().loud_at < 1.5;
        s
    }

    fn apply(&self, outputs: Vec<String>, mic: Vec<String>) {
        let call = mic.iter().find(|a| outputs.contains(a)).cloned();
        let mut s = self.st.borrow_mut();
        let call = match (&s.call, call) {
            (Some(old), Some(new)) if old.0 == new => s.call.clone(),
            (_, new) => new.map(|a| (a, mono())),
        };
        let new = Snapshot { outputs, mic, call, audible: false };
        if *s != new {
            *s = new;
            core().refresh();
        }
    }

    fn privacy_update(&self, cam: Vec<String>, mic: Vec<String>) {
        let old = self.privacy.replace((cam.clone(), mic.clone()));
        if old.0.is_empty() && !cam.is_empty() {
            core().ev_privacy(true, &cam);
        }
        if old.1.is_empty() && !mic.is_empty() {
            core().ev_privacy(false, &mic);
        }
        if old != (cam, mic) {
            core().refresh();
        }
    }

    pub fn privacy_summary(&self) -> String {
        let p = self.privacy.borrow();
        [("Cámara", &p.0), ("Micrófono", &p.1)].iter().filter(|x| !x.1.is_empty())
            .map(|(n, l)| format!("{n}: {}", l.join(", "))).collect::<Vec<_>>().join(" · ")
    }
}

fn start_meter() -> Option<Child> {
    let sink = Command::new("pactl").arg("get-default-sink").output().ok()?;
    let sink = String::from_utf8_lossy(&sink.stdout).trim().to_owned();
    if sink.is_empty() || !has("parec") {
        return None;
    }
    let dev = format!("{sink}.monitor");
    let argv = tied(&["parec", "-d", &dev, "--rate", "8000", "--channels", "1", "--format", "s16le", "--latency-msec", "50",
                      "--client-name", CLIENT, "--stream-name", "isla peak detect"]);
    let mut c = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = c.stdout.take()?;
    std::thread::spawn(move || {
        let mut an = Analyzer::default();
        let mut buf = [0u8; CHUNK * 2];
        while out.read_exact(&mut buf).is_ok() {
            let x: Vec<f64> = buf.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f64).collect();
            let detail = mono() * 1000.0 < DETAIL_UNTIL.load(Ordering::Relaxed) as f64;
            let (levels, level, loud) = an.step(&x, detail);
            let mut m = METER.lock().unwrap();
            m.levels = Some(levels);
            m.level = level;
            if loud {
                m.loud_at = mono();
            }
        }
    });
    Some(c)
}

#[derive(Default)]
struct Analyzer {
    peak: f64,
    peaks: [Vec<f64>; 2],
}

impl Analyzer {
    /// (niveles por banda, nivel general, si se oye)
    fn step(&mut self, x: &[f64], detail: bool) -> (Vec<f64>, f64, bool) {
        let rms = (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt() / 32768.0;
        let (win, bands): (usize, &[f64]) = if detail { (200, &BANDS_D) } else { (128, &BANDS) };
        // ganancia automática: cada banda y el total usan su propio techo, que decae despacio
        self.peak = rms.max(self.peak * 0.995).max(0.01);
        let loud = (rms / self.peak * 1.15).min(1.0);
        let peaks = &mut self.peaks[detail as usize];
        peaks.resize(bands.len(), 0.01);
        let w = &x[x.len() - win..];
        let out = bands.iter().zip(peaks).map(|(f, p)| {
            let c = 2.0 * (std::f64::consts::TAU * (win as f64 * f / RATE).round() / win as f64).cos();
            let (s1, s2) = w.iter().fold((0.0, 0.0), |(s1, s2), v| (v + c * s1 - s2, s1));
            let m = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / (win as f64 * 32768.0);
            *p = m.max(*p * 0.985).max(0.002);
            if rms > 0.002 { ((m / *p).powf(0.8) * (0.35 + 0.65 * loud)).min(1.0) } else { 0.0 }
        }).collect();
        (out, if rms > 0.002 { loud } else { 0.0 }, rms > 0.004)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quien_suena_y_graba() {
        let l = json!([
            {"corked": false, "properties": {"application.name": "firefox"}},
            {"corked": true, "properties": {"application.name": "Spotify"}},
            {"corked": false, "properties": {"application.process.binary": "pw-play"}},
            {"corked": false, "properties": {"application.name": "x", "media.name": "isla Peak Detect"}},
            {"corked": false, "properties": {"application.name": "obs", "target.object": "alsa.monitor"}}]);
        assert_eq!(outputs(&l), ["Firefox", "OBS"]);
        assert_eq!(mics(&l), ["Firefox", "Pw-play"]);
        assert!(outputs(&Value::Null).is_empty());
    }

    #[test]
    fn banda_correcta() {
        let x: Vec<f64> = (0..CHUNK).map(|i| (i as f64 * std::f64::consts::TAU * 1250.0 / RATE).sin() * 20000.0).collect();
        let (l, level, loud) = Analyzer::default().step(&x, false);
        assert!(l[2] > 0.9 && l[0] < 0.5, "{l:?}");
        assert!(level > 0.9 && loud);
        assert_eq!(Analyzer::default().step(&[0.0; CHUNK], true).0, vec![0.0; 10]);
    }
}
