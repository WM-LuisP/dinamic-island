//! Actividades en curso: la de más prioridad va en la píldora y el resto en burbujas a su lado.
use super::draw::Rgb;
use super::style::{BUB_GAP, H};
use crate::core::{Core, Live};
use crate::util::{fmt_secs, mono, wall};

#[derive(Clone, Default, PartialEq)]
pub struct Act {
    pub key: &'static str,
    pub label: &'static str,
    pub icon: String,
    pub accent: Option<&'static str>,
    pub page: &'static str,
    pub tip: String,
    pub progress: Option<f64>,
    pub art: bool,
    pub count: usize,
}

impl Act {
    /// «Opción · estado»; Bluetooth ya trae «dispositivo · batería» y no lleva prefijo.
    pub fn tooltip(&self) -> String {
        [self.label, &self.tip].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
    }
}

pub fn ring(accent: Option<&str>) -> Rgb {
    match accent {
        Some("orange") => (1.0, 0.62, 0.04),
        Some("green") => (0.19, 0.82, 0.35),
        Some("red") => (1.0, 0.27, 0.23),
        Some("blue") => (0.04, 0.52, 1.0),
        _ => (1.0, 1.0, 1.0),
    }
}

/// Esquina de cada burbuja, alineadas al final de la ventana.
pub fn rects(n: usize, w: f64, h: f64, vertical: bool) -> Vec<(f64, f64)> {
    let (size, gap) = (H as f64, BUB_GAP as f64);
    let ext = n as f64 * (size + gap);
    (0..n).map(|i| {
        let off = ext - gap - i as f64 * (size + gap);
        if vertical { (w / 2.0 - size / 2.0, h - off) } else { (w - off, h / 2.0 - size / 2.0) }
    }).collect()
}

/// Las que no están en la píldora, como mucho `limit`, y una «+N» si sobran.
pub fn slots(acts: &[Act], shown: &[&str], limit: usize, more: bool) -> Vec<Act> {
    let mut rest: Vec<Act> = acts.iter().filter(|a| !shown.contains(&a.key)).cloned().collect();
    let hidden = rest.len().saturating_sub(limit);
    rest.truncate(limit);
    if more && hidden > 0 {
        rest.push(Act { key: "more", label: "Tareas en curso", page: "tasks", count: hidden, tip: format!("{hidden} más"), ..Default::default() });
    }
    rest
}

pub fn activities(c: &Core, l: &Live) -> Vec<Act> {
    let mut v = vec![];
    let au = c.feature("audio").then(|| c.audio.snapshot());
    if let Some((call, since)) = au.as_ref().and_then(|a| a.call.clone()) {
        v.push(Act { key: "call", label: "Llamada", icon: "call-start-symbolic".into(), accent: Some("green"), page: "home",
                     tip: format!("{call} · {}", fmt_secs(mono() - since)), ..Default::default() });
    }
    if let (true, Some(m)) = (l.playing, &l.media) {
        let tip = if m.artist.is_empty() { m.title.clone() } else { format!("{} · {}", m.title, m.artist) };
        v.push(Act { key: "media", label: "Música", icon: "audio-x-generic-symbolic".into(), accent: Some("green"), page: "home",
                     art: c.art.borrow().is_some(), tip, ..Default::default() });
    }
    let p = c.pomo.borrow();
    if p.active {
        v.push(Act { key: "pomo", label: "Pomodoro", icon: "timer-symbolic".into(), accent: Some(p.phase.accent()), page: "pomo",
                     progress: Some(1.0 - p.left() / p.length(p.phase)), tip: format!("{} · {}", p.phase.label(), fmt_secs(p.left())),
                     ..Default::default() });
    }
    if c.feature("bt_bubble") {
        let devs = c.bt.devices.borrow();
        if let Some(d) = devs.iter().filter(|d| d.connected).min_by_key(|d| d.name.to_lowercase()) {
            let pct = d.battery;
            v.push(Act { key: "bt", icon: d.icon.clone(), accent: Some("blue"), page: "bt", progress: pct.map(|p| p as f64 / 100.0),
                         tip: pct.map_or(d.name.clone(), |p| format!("{} · {p}%", d.name)), ..Default::default() });
        }
    }
    if c.recorder.active() {
        v.push(Act { key: "rec", label: "Grabación", icon: "media-record-symbolic".into(), accent: Some("red"), page: "record",
                     tip: fmt_secs(c.recorder.elapsed()), ..Default::default() });
    }
    if let Some(r) = c.reminders.next().filter(|r| c.feature("reminders") && r.at - wall() < 300.0) {
        v.push(Act { key: "reminder", label: "Recordatorio", icon: "alarm-symbolic".into(), accent: Some("blue"), page: "reminders", tip: r.text,
                     ..Default::default() });
    }
    if let Some(d) = c.downloads.main().filter(|_| c.feature("downloads")) {
        v.push(Act { key: "download", label: "Descargas", icon: "folder-download-symbolic".into(), accent: Some("blue"), page: "downloads",
                     tip: d.name, ..Default::default() });
    }
    if let Some(a) = au.filter(|a| !l.playing && a.call.is_none() && a.audible && !a.outputs.is_empty()) {
        v.push(Act { key: "audio", label: "Audio", icon: "audio-speakers-symbolic".into(), accent: Some("green"), page: "home",
                     tip: a.outputs.join(", "), ..Default::default() });
    }
    if let Some(left) = l.timer_left {
        v.push(Act { key: "timer", label: "Temporizador", icon: "alarm-symbolic".into(), accent: Some("orange"), page: "timer",
                     progress: Some(1.0 - left / c.timer_total.get().max(1.0)), tip: fmt_secs(left), ..Default::default() });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huecos() {
        let acts: Vec<Act> = ["media", "pomo", "bt", "timer"].map(|key| Act { key, ..Default::default() }).into();
        let keys = |v: Vec<Act>| v.iter().map(|a| a.key).collect::<Vec<_>>();
        assert_eq!(keys(slots(&acts, &["media"], 2, true)), ["pomo", "bt", "more"]);
        assert_eq!(keys(slots(&acts, &["media"], 2, false)), ["pomo", "bt"]);
        assert!(slots(&[], &[], 2, true).is_empty());
        assert_eq!(rects(2, 210.0, 34.0, false), [(136.0, 0.0), (176.0, 0.0)]);
    }
}
