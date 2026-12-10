//! Grabación de pantalla con wf-recorder (Wayland) o ffmpeg (X11); se guarda en Vídeos/Grabaciones.
// shortcut: sin la extensión de GNOME ni el portal; KWin no acepta wf-recorder, así que en KDE Wayland haría falta el portal con PipeWire
use crate::core::core;
use crate::util::{after, has, mono, run};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const AUDIO: [(&str, &str); 3] = [("none", "Sin audio"), ("mic", "Micrófono"), ("system", "Sonido del equipo")];

pub struct Recorder {
    proc: RefCell<Option<gio::Subprocess>>,
    started: Cell<Option<f64>>,
    pub audio: Cell<&'static str>,
    pub error: RefCell<Option<String>>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self { proc: RefCell::default(), started: Cell::default(), audio: Cell::new("none"), error: RefCell::default() }
    }
}

pub fn folder() -> PathBuf {
    let d = glib::user_special_dir(glib::UserDirectory::Videos).unwrap_or_else(|| glib::home_dir().join("Vídeos")).join("Grabaciones");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// `geo` = «x,y WxH»
fn argv(wayland: bool, geo: &str, path: &str, device: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = if wayland {
        ["wf-recorder", "-y", "-g", geo, "-f", path, "-c", "libx264", "-p", "preset=veryfast", "-p", "crf=23", "-x", "yuv420p"].map(String::from).into()
    } else {
        let (pos, size) = geo.split_once(' ').unwrap_or((geo, ""));
        let display = std::env::var("DISPLAY").unwrap_or(":0".into());
        ["ffmpeg", "-y", "-f", "x11grab", "-video_size", size, "-framerate", "30", "-i", &format!("{display}+{pos}")].map(String::from).into()
    };
    match (wayland, device) {
        (true, Some(d)) => a.push(format!("--audio={d}")),
        (false, d) => {
            if let Some(d) = d {
                a.extend(["-f", "pulse", "-i", d].map(String::from));
            }
            a.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p"].map(String::from));
            if d.is_some() {
                a.extend(["-c:a", "aac"].map(String::from));
            }
            a.push(path.into());
        }
        _ => {}
    }
    a
}

impl Recorder {
    pub fn available(&self) -> bool {
        has(if core().wayland { "wf-recorder" } else { "ffmpeg" })
    }

    pub fn active(&self) -> bool {
        self.started.get().is_some()
    }

    pub fn elapsed(&self) -> f64 {
        self.started.get().map_or(0.0, |t| mono() - t)
    }

    /// Con monitor graba esa pantalla; sin él se elige un área con slurp.
    pub fn record(&'static self, monitor: Option<&gdk::Monitor>) {
        let geo = monitor.map(|m| m.geometry()).map(|g| format!("{},{} {}x{}", g.x(), g.y(), g.width(), g.height()));
        after(250, move || match geo {
            Some(g) => self.begin(&g),
            None => {
                core().set_hidden(true);
                run(&["slurp", "-d", "-b", "00000099", "-c", "ff453aff", "-s", "00000000", "-w", "2"], None, |ok, out, err| {
                    core().set_hidden(false);
                    if ok && !out.trim().is_empty() {
                        self.begin(out.trim());
                    } else if !has("slurp") {
                        self.fail(err);
                    }
                });
            }
        });
    }

    fn fail(&self, err: &str) {
        let e = err.trim().lines().last().unwrap_or("No se pudo grabar").to_owned();
        core().ev_pill(6.0, "dialog-error-symbolic", Some("red"), &format!("La grabación falló · {e}"));
        *self.error.borrow_mut() = Some(e);
        core().changed("rec");
    }

    fn begin(&'static self, geo: &str) {
        if self.active() || !self.available() {
            return;
        }
        let audio = self.audio.get();
        if audio == "none" {
            return self.launch(geo, None);
        }
        let geo = geo.to_owned();
        run(&["pactl", if audio == "mic" { "get-default-source" } else { "get-default-sink" }], None, move |_, out, _| {
            let d = out.trim();
            let d = if audio == "mic" { d.to_owned() } else { format!("{d}.monitor") };
            self.launch(&geo, (!out.trim().is_empty()).then_some(d.as_str()));
        });
    }

    fn launch(&'static self, geo: &str, device: Option<&str>) {
        let stamp = glib::DateTime::now_local().ok().and_then(|d| d.format("Grabación %Y-%m-%d %H-%M-%S.mp4").ok());
        let path = folder().join(stamp.as_deref().unwrap_or("Grabación.mp4"));
        let a = argv(core().wayland, geo, &path.to_string_lossy(), device);
        let a: Vec<&OsStr> = a.iter().map(OsStr::new).collect();
        match gio::Subprocess::newv(&a, gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_PIPE) {
            Err(e) => self.fail(e.message()),
            Ok(p) => {
                p.communicate_utf8_async(None, None::<&gio::Cancellable>, move |r| {
                    let err = r.ok().and_then(|r| r.1).unwrap_or_default();
                    self.done(&path, &err);
                });
                *self.proc.borrow_mut() = Some(p);
                *self.error.borrow_mut() = None;
                self.started.set(Some(mono()));
                for w in core().wins() {
                    w.page.set("record");
                }
                core().changed("rec");
            }
        }
    }

    pub fn stop(&self) {
        if let Some(p) = &*self.proc.borrow() {
            p.send_signal(2); // SIGINT: cierra bien el archivo
        }
    }

    fn done(&self, path: &Path, err: &str) {
        let secs = self.elapsed();
        self.started.set(None);
        self.proc.take();
        for w in core().wins() {
            if w.page.get() == "record" && !w.hover.get() {
                w.page.set("home");
            }
        }
        match std::fs::metadata(path) {
            Ok(m) if m.len() > 1024 => {
                core().ev_recorded(path, secs, m.len());
                core().changed("rec");
            }
            r => {
                if r.is_ok() {
                    let _ = std::fs::remove_file(path);
                }
                self.fail(err);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::argv;

    #[test]
    fn orden() {
        let a = argv(true, "1,2 3x4", "/x.mp4", Some("mic")).join(" ");
        assert!(a.starts_with("wf-recorder -y -g 1,2 3x4 -f /x.mp4") && a.ends_with("--audio=mic"));
        let a = argv(false, "1,2 3x4", "/x.mp4", None).join(" ");
        assert!(a.contains("-video_size 3x4") && a.contains("+1,2 ") && a.ends_with("yuv420p /x.mp4"));
    }
}
