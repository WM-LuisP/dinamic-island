//! Historial del portapapeles: solo en memoria, sin secretos y con caducidad de 30 min.
use crate::core::core;
use crate::util::{every, has, mono, spawn_stdin, tied};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::RefCell;
use std::ffi::OsStr;

const LIMIT: usize = 40;
const MAX_AGE: f64 = 1800.0;

/// ¿Parece una contraseña, clave o token? Entonces no se guarda. No marca URLs, rutas, correos, UUID ni hashes.
pub fn looks_secret(text: &str) -> bool {
    let t = text.trim();
    if t.contains("PRIVATE KEY-----") {
        return true;
    }
    if t.is_empty() || t.contains(char::is_whitespace) {
        return false;
    }
    const PREFIX: [&str; 18] = ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "sk-", "sk_live_", "rk_live_", "pk_live_",
                                "xoxa", "xoxb", "xoxp", "xoxr", "xoxs", "glpat-", "npm_", "ya29."];
    let after = |p: &str, n: usize, ok: fn(char) -> bool| t.strip_prefix(p).is_some_and(|r| r.chars().take(n).filter(|c| ok(*c)).count() == n);
    let key = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
    let jwt = t.starts_with("eyJ") && t.split('.').count() == 3 && t.split('.').nth(1).is_some_and(|p| p.starts_with("eyJ"));
    if PREFIX.iter().any(|p| t.starts_with(p)) || jwt || after("AKIA", 12, key) || after("ASIA", 12, key)
        || after("AIza", 20, |c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return true;
    }
    let uuid = t.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && t.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
    if t.chars().count() < 16 || t.contains(['/', '@']) || uuid {
        return false;
    }
    t.chars().filter(char::is_ascii_digit).count() >= 3 && t.contains(char::is_lowercase) && t.contains(char::is_uppercase)
}

#[derive(Default)]
pub struct Clip {
    items: RefCell<Vec<(String, f64)>>,
}

impl Clip {
    pub fn start(&'static self) {
        every(60_000, || {
            let n = self.items.borrow().len();
            self.items.borrow_mut().retain(|i| mono() - i.1 < MAX_AGE);
            if self.items.borrow().len() != n {
                core().changed("clip");
            }
        });
        if core().wayland && has("wl-paste") {
            // lo que un gestor de contraseñas marca como secreto ni siquiera se lee
            let argv = tied(&["wl-paste", "-n", "-t", "text", "--watch", "sh", "-c",
                              "wl-paste -l 2>/dev/null | grep -q x-kde-passwordManagerHint && exit 0; cat; printf '\\036'"]);
            let argv: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
            let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
            if let Some(out) = gio::Subprocess::newv(&argv, flags).ok().and_then(|p| p.stdout_pipe()) {
                return self.listen(gio::DataInputStream::new(&out));
            }
        }
        let cb = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        cb.connect_local("owner-change", false, |v| {
            v[0].get::<gtk::Clipboard>().ok()?.request_text(|_, t| {
                if let Some(t) = t {
                    core().clip.add(t);
                }
            });
            None
        });
    }

    fn listen(&'static self, s: gio::DataInputStream) {
        s.clone().read_upto_async(b"\x1e", glib::Priority::DEFAULT, None::<&gio::Cancellable>, move |r| {
            let Ok(data) = r else { return };
            // el separador; sin él, el proceso terminó
            if BufferedInputStreamExt::read_byte(&s, None::<&gio::Cancellable>).is_err() {
                return;
            }
            self.add(&String::from_utf8_lossy(&data));
            self.listen(s);
        });
    }

    pub fn add(&self, text: &str) {
        if text.trim().is_empty() || looks_secret(text) || core().locked.get() {
            return;
        }
        let mut v = self.items.borrow_mut();
        v.retain(|i| i.0 != text);
        v.insert(0, (text.to_owned(), mono()));
        v.truncate(LIMIT);
        core().changed("clip");
    }

    pub fn items(&self) -> Vec<String> {
        self.items.borrow().iter().map(|i| i.0.clone()).collect()
    }

    pub fn remove(&self, text: &str) {
        self.items.borrow_mut().retain(|i| i.0 != text);
        core().changed("clip");
    }

    pub fn clear(&self) {
        self.items.borrow_mut().clear();
        core().changed("clip");
    }

    pub fn copy(text: &str) {
        if core().wayland && has("wl-copy") {
            spawn_stdin(&["wl-copy"], text);
        } else {
            gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::looks_secret;

    #[test]
    fn secretos() {
        for s in ["ghp_abc", "AKIAABCDEFGHIJKL", "eyJhbGciOi.eyJzdWIi.abc-_", "-----BEGIN RSA PRIVATE KEY-----\nx", "aB3dE5fG7hI9jK1l", "AIzaSyA1234567890abcdefgh"] {
            assert!(looks_secret(s), "{s}");
        }
        for s in ["hola", "https://x.com/aB3dE5fG7hI9", "123e4567-e89b-12d3-a456-426614174000", "e04e125a0b1c2d3e4f5061728394a5b6c7d8e9f0", "una frase Con 123 números", "yo@Correo123.com", ""] {
            assert!(!looks_secret(s), "{s}");
        }
    }
}
