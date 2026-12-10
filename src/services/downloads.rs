//! Descargas en curso (Chrome: *.crdownload, Firefox: *.part) y terminadas en la carpeta Descargas.
use crate::core::core;
use crate::util::{after, every, wall};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Sin cambios en este tiempo, está detenida.
const STALL: f64 = 60.0;

#[derive(Clone)]
pub struct File {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub mtime: f64,
    /// de las que están en curso
    pub speed: f64,
    pub started: f64,
    seen: f64,
}

#[derive(Default)]
pub struct Downloads {
    pub active: RefCell<Vec<File>>,
    pub recent: RefCell<Vec<File>>,
    pub stalled: RefCell<Vec<File>>,
    ticking: Cell<bool>,
    mon: OnceCell<gio::FileMonitor>,
}

pub fn dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(|| glib::home_dir().join("Downloads"))
}

pub fn fmt_size(b: u64) -> String {
    for (unit, k) in [("GB", 1u64 << 30), ("MB", 1 << 20), ("KB", 1 << 10)] {
        if b >= k {
            return format!("{:.1} {unit}", b as f64 / k as f64);
        }
    }
    format!("{b} B")
}

fn partial(name: &str) -> Option<&str> {
    name.strip_suffix(".crdownload").or_else(|| name.strip_suffix(".part"))
}

/// Solo documentos y multimedia sin código ni macros se abren con un clic.
pub fn safe_to_open(name: &str) -> bool {
    const EXT: &str = " png jpg jpeg gif webp svg bmp heic avif mp4 mkv webm mov avi mp3 ogg oga flac wav m4a opus pdf txt md csv json log \
odt ods odp docx xlsx pptx doc xls ppt zip tar gz xz 7z rar ";
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| EXT.contains(&format!(" {} ", e.to_lowercase())))
}

fn list(dir: &Path) -> Vec<File> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let m = std::fs::metadata(e.path()).ok().filter(|m| m.is_file())?;
        let mtime = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
        Some(File { name: e.file_name().to_string_lossy().into(), path: e.path(), size: m.len(), mtime, speed: 0.0, started: 0.0, seen: 0.0 })
    }).collect()
}

impl Downloads {
    pub fn start(&'static self) {
        let f = gio::File::for_path(dir());
        if let Ok(m) = f.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, None::<&gio::Cancellable>) {
            m.connect_changed(|_, _, _, _| self.kick(400));
            let _ = self.mon.set(m);
        }
        self.scan(&dir());
        every(30_000, || self.scan(&dir())); // por si el monitor se pierde algo
    }

    fn kick(&'static self, ms: u64) {
        if !self.ticking.replace(true) {
            after(ms, || {
                self.ticking.set(false);
                self.scan(&dir());
                if !self.active.borrow().is_empty() {
                    self.kick(1000);
                }
            });
        }
    }

    fn scan(&self, dir: &Path) {
        if !core().feature("downloads") {
            return;
        }
        let now = wall();
        let (started, ended, changed) = self.apply(list(dir), now);
        for (d, done) in ended {
            core().ev_download(&d, done);
        }
        if changed || started {
            core().changed("downloads");
        }
    }

    /// → (hay en curso, las que terminaron y si fue bien, si cambió algo)
    fn apply(&self, all: Vec<File>, now: f64) -> (bool, Vec<(File, bool)>, bool) {
        let (parts, mut files): (Vec<File>, Vec<File>) = all.into_iter().partition(|f| partial(&f.name).is_some());
        files.retain(|f| !f.name.starts_with('.'));
        files.sort_by(|a, b| b.mtime.total_cmp(&a.mtime));
        let (stalled, mut live): (Vec<File>, Vec<File>) = parts.into_iter().map(|f| File { name: partial(&f.name).unwrap_or("").into(), ..f })
            .partition(|f| now - f.mtime > STALL);
        let old = self.active.take();
        for f in &mut live {
            let prev = old.iter().find(|o| o.path == f.path);
            f.seen = now;
            f.started = prev.map_or(now, |o| o.started);
            f.speed = prev.map_or(0.0, |o| f.size.saturating_sub(o.size) as f64 / (now - o.seen).max(0.2) * 0.6 + o.speed * 0.4);
        }
        // el parcial desapareció: terminó si hay un archivo nuevo, si no se canceló
        let has = |l: &[File], f: &File| l.iter().any(|x| x.path == f.path);
        let ended = old.iter().filter(|o| !has(&live, o) && !has(&stalled, o)).map(|o| {
            let unnamed = o.name.starts_with("Sin confirmar") || o.name.starts_with("Unconfirmed");
            let done = files.iter().find(|f| now - f.mtime < 120.0 && (unnamed || f.name == o.name));
            (done.unwrap_or(o).clone(), done.is_some())
        }).collect();
        files.truncate(8);
        let same = |a: &[File], b: &[File]| a.iter().map(|f| &f.path).eq(b.iter().map(|f| &f.path));
        let changed = !same(&old, &live) || !same(&self.recent.borrow(), &files) || !same(&self.stalled.borrow(), &stalled);
        let any = !live.is_empty();
        *self.active.borrow_mut() = live;
        *self.recent.borrow_mut() = files;
        *self.stalled.borrow_mut() = stalled;
        (any, ended, changed)
    }

    /// La más reciente en curso.
    pub fn main(&self) -> Option<File> {
        self.active.borrow().iter().max_by(|a, b| a.started.total_cmp(&b.started)).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descarga() {
        let f = |name: &str, size, mtime| File { name: name.into(), path: name.into(), size, mtime, speed: 0.0, started: 0.0, seen: 0.0 };
        let d = Downloads::default();
        assert!(d.apply(vec![f("a.pdf.crdownload", 1000, 100.0), f("viejo.zip.part", 5, 1.0)], 100.0).0);
        assert_eq!((d.main().unwrap().name.as_str(), d.stalled.borrow().len()), ("a.pdf", 1));
        d.apply(vec![f("a.pdf.crdownload", 3000, 101.0)], 102.0);
        assert_eq!(d.main().unwrap().speed, 600.0);
        let (live, ended, _) = d.apply(vec![f("a.pdf", 4000, 103.0)], 103.0);
        assert!(!live && ended.len() == 1 && ended[0].1);
        d.apply(vec![f("b.iso.part", 1, 104.0)], 104.0);
        assert!(!d.apply(vec![], 105.0).1[0].1); // cancelada
        assert!(safe_to_open("x.PDF") && !safe_to_open("x.sh") && !safe_to_open("sin") && !safe_to_open("x.docm"));
    }
}
