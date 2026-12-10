//! Música (MPRIS) y volumen (PipeWire/PulseAudio), sin bloquear la interfaz.
use super::bus::{self, Dict};
use crate::core::core;
use crate::util::{after, has, run, spawn, tied};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::Rc;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const IFACE: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Default, PartialEq)]
pub struct Track {
    pub name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: String,
    pub length: f64,
    pub position: f64,
    pub playing: bool,
}

fn int(v: Option<&glib::Variant>) -> f64 {
    // la especificación dice «x», pero hay reproductores que mandan otros enteros o «d»
    v.and_then(|v| v.get::<i64>().map(|n| n as f64).or_else(|| v.get::<u64>().map(|n| n as f64))
        .or_else(|| v.get::<i32>().map(f64::from)).or_else(|| v.get::<u32>().map(f64::from)).or_else(|| v.get::<f64>())).unwrap_or(0.0)
}

fn track(name: &str, props: &Dict) -> Option<Track> {
    let meta: Dict = props.get("Metadata").and_then(|v| v.get()).unwrap_or_default();
    let text = |k: &str| meta.get(k).and_then(|v| v.get::<String>()).unwrap_or_default();
    let status: String = props.get("PlaybackStatus").and_then(|v| v.get()).unwrap_or_default();
    let title = text("xesam:title");
    if title.is_empty() || !(status == "Playing" || status == "Paused") {
        return None;
    }
    let artist = meta.get("xesam:artist").and_then(|v| v.get::<Vec<String>>()).unwrap_or_else(|| vec![text("xesam:artist")]);
    Some(Track {
        name: name.into(), title, playing: status == "Playing",
        artist: artist.into_iter().filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", "),
        album: text("xesam:album"), art: text("mpris:artUrl"),
        length: int(meta.get("mpris:length")) / 1e6, position: int(props.get("Position")) / 1e6,
    })
}

/// El que suena (mejor el último activo); si no, el último activo en pausa o el primero.
fn pick(found: &BTreeMap<String, Track>, last: &str) -> Option<Track> {
    let key = |t: &&Track| (t.playing, t.name == last);
    found.values().rev().max_by_key(key).cloned()
}

#[derive(Default)]
pub struct Media {
    last: RefCell<String>,
    busy: Cell<bool>,
}

impl Media {
    pub fn poll(&'static self) {
        if self.busy.replace(true) {
            return;
        }
        let bus = &core().session;
        bus::call(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", None, 300, move |r| {
            let names: Vec<String> = r.and_then(|v| v.child_value(0).get()).unwrap_or_default();
            let names: Vec<String> = names.into_iter().filter(|n| n.starts_with(PREFIX)).collect();
            if names.is_empty() {
                return self.done(None);
            }
            let left = Rc::new(Cell::new(names.len()));
            let found = Rc::new(RefCell::new(BTreeMap::new()));
            for n in names {
                let (left, found) = (left.clone(), found.clone());
                bus::call(&core().session, &n.clone(), PATH, bus::PROPS, "GetAll", Some((IFACE,).to_variant()), 300, move |r| {
                    if let Some(t) = r.and_then(|v| v.child_value(0).get::<Dict>()).and_then(|p| track(&n, &p)) {
                        found.borrow_mut().insert(n, t);
                    }
                    left.set(left.get() - 1);
                    if left.get() == 0 {
                        let t = pick(&found.borrow(), &self.last.borrow());
                        self.done(t);
                    }
                });
            }
        });
    }

    fn done(&self, t: Option<Track>) {
        self.busy.set(false);
        *self.last.borrow_mut() = t.as_ref().map(|t| t.name.clone()).unwrap_or_default();
        core().set_media(t);
    }

    pub fn command(&'static self, method: &'static str) {
        let name = core().media.borrow().as_ref().map(|m| m.name.clone());
        if let Some(n) = name {
            bus::call(&core().session, &n, PATH, IFACE, method, None, 1000, |_| {});
            after(180, || self.poll());
        }
    }
}

// ── volumen ──
pub fn parse_volume(out: &str) -> (f64, bool) {
    let muted = out.contains("MUTED") || out.contains("Mute: yes");
    let v = match out.find('%') {
        Some(i) => {
            let head = &out[..i].trim_end();
            let start = head.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |j| j + 1);
            head[start..].parse::<f64>().unwrap_or(0.0) / 100.0
        }
        None => out.split_once("Volume:").and_then(|(_, r)| r.split_whitespace().next()?.parse().ok()).unwrap_or(0.0),
    };
    (v.clamp(0.0, 1.0), muted)
}

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const PA_SINK: &str = "@DEFAULT_SINK@";

#[derive(Default)]
pub struct Volume {
    pub value: Cell<f64>,
    pub muted: Cell<bool>,
    ready: Cell<bool>,
    pending: Cell<bool>,
}

impl Volume {
    pub fn start(&'static self) {
        self.read();
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_PIPE);
        launcher.setenv("LC_ALL", "C", true);
        let argv = tied(&["pactl", "subscribe"]);
        let argv: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
        if let Some(out) = launcher.spawn(&argv).ok().and_then(|p| p.stdout_pipe()) {
            self.listen(gio::DataInputStream::new(&out));
        }
    }

    fn listen(&'static self, s: gio::DataInputStream) {
        s.clone().read_line_utf8_async(glib::Priority::DEFAULT, None::<&gio::Cancellable>, move |r| {
            if let Ok(Some(line)) = r {
                if (line.contains("on sink") || line.contains("on server")) && !self.pending.replace(true) {
                    after(40, || {
                        self.pending.set(false);
                        self.read();
                    });
                }
                self.listen(s);
            }
        });
    }

    fn read(&'static self) {
        let argv: &[&str] = if has("wpctl") { &["wpctl", "get-volume", SINK] } else { &["sh", "-c", "pactl get-sink-volume @DEFAULT_SINK@; pactl get-sink-mute @DEFAULT_SINK@"] };
        run(argv, None, move |ok, out, _| {
            if !ok {
                return;
            }
            let (v, m) = parse_volume(out);
            if (v - self.value.get()).abs() > 0.004 || m != self.muted.get() {
                self.value.set(v);
                self.muted.set(m);
                if self.ready.get() {
                    core().ev_volume(v, m);
                }
            }
            self.ready.set(true); // la primera lectura no es un cambio: no se avisa
        });
    }

    pub fn step(up: bool) {
        if has("wpctl") {
            spawn(&["wpctl", "set-volume", "-l", "1.0", SINK, if up { "5%+" } else { "5%-" }]);
        } else {
            spawn(&["pactl", "set-sink-volume", PA_SINK, if up { "+5%" } else { "-5%" }]);
        }
    }

    pub fn set(v: f64) {
        if has("wpctl") {
            spawn(&["wpctl", "set-volume", "-l", "1.0", SINK, &format!("{v:.2}")]);
        } else {
            spawn(&["pactl", "set-sink-volume", PA_SINK, &format!("{:.0}%", v * 100.0)]);
        }
    }

    pub fn toggle_mute() {
        if has("wpctl") {
            spawn(&["wpctl", "set-mute", SINK, "toggle"]);
        } else {
            spawn(&["pactl", "set-sink-mute", PA_SINK, "toggle"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumen() {
        assert_eq!(parse_volume("Volume: 0.45 [MUTED]"), (0.45, true));
        assert_eq!(parse_volume("Volume: front-left: 29491 /  45% / -20 dB\nMute: no"), (0.45, false));
        assert_eq!(parse_volume("Volume: 1.20"), (1.0, false));
        assert_eq!(parse_volume(""), (0.0, false));
    }

    #[test]
    fn elige_reproductor() {
        let t = |n: &str, playing| (n.to_string(), Track { name: n.into(), playing, ..Default::default() });
        let f = BTreeMap::from([t("a", false), t("b", true), t("c", true)]);
        assert_eq!(pick(&f, "c").unwrap().name, "c");
        assert_eq!(pick(&f, "a").unwrap().name, "b");
        let f = BTreeMap::from([t("a", false), t("b", false)]);
        assert_eq!(pick(&f, "b").unwrap().name, "b");
        assert_eq!(pick(&f, "").unwrap().name, "a");
    }
}
