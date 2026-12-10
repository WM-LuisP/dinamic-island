//! Cuentas de GitHub con sesión en `gh`: las detecta todas y elige la de la isla.
//!
//! La isla no toca la cuenta activa de `gh` en la terminal: cada consulta lleva el token de la cuenta
//! elegida en `GH_TOKEN`. Los secretos no aparecen en la línea de comandos ni se guardan.
use crate::core::core;
use crate::util::{exec, has};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;

pub const HOST: &str = "github.com";

/// Salida de `gh auth status` → (logins en orden, login activo o None).
pub fn parse_status(text: &str, host: &str) -> (Vec<String>, Option<String>) {
    let mut logins: Vec<String> = Vec::new();
    let (mut active, mut cur): (Option<String>, Option<String>) = (None, None);
    for line in text.lines() {
        if let Some(i) = line.find("Logged in to ") {
            let rest = &line[i + "Logged in to ".len()..];
            cur = rest.split_once(" account ").and_then(|(h, rest)| {
                if h != host {
                    return None;
                }
                let login = rest.split_whitespace().next()?;
                Some(login.to_owned())
            });
            if let Some(l) = &cur {
                if !logins.contains(l) {
                    logins.push(l.clone());
                }
            }
            continue;
        }
        if let Some(i) = line.find("Active account:") {
            let rest = line[i + "Active account:".len()..].trim_start();
            if rest.starts_with("true") && cur.is_some() {
                active = cur.clone();
            }
        }
    }
    (logins, active)
}

/// Nombre de usuario de GitHub válido (se inserta en consultas GraphQL como dato, no como sintaxis).
pub fn valid_login(login: &str) -> bool {
    !login.is_empty() && login.len() <= 39
        && login.starts_with(|c: char| c.is_ascii_alphanumeric())
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

#[derive(Default)]
pub struct GhAccounts {
    logins_cell: RefCell<Vec<String>>,          // cuentas con sesión en gh
    active_cell: RefCell<Option<String>>,       // cuenta activa en la terminal
    pub error: RefCell<String>,
    pub loading: Cell<bool>,
    tokens: Mutex<HashMap<String, Option<String>>>,
}

/// `_sh` síncrono (hilos auxiliares): LC_ALL=C, tope de tiempo.
fn sh(argv: &[&str], secs: u64) -> (bool, String, String) {
    exec(argv, &[("LC_ALL", "C")], secs).map_or((false, String::new(), String::new()), |(ok, o, e)| (ok, o, e))
}

impl GhAccounts {
    /// Cuenta elegida: la guardada si sigue con sesión; si no, la activa de `gh`.
    pub fn current(&self) -> Option<String> {
        let saved = core().cfg.borrow().data["github_account"].as_str().map(str::to_owned);
        if let Some(s) = saved.filter(|s| self.logins().iter().any(|l| l == s)) {
            return Some(s);
        }
        self.gh_active().or_else(|| self.logins().first().cloned())
    }

    pub fn logins(&self) -> Vec<String> { self.logins_cell.borrow().clone() }
    pub fn gh_active(&self) -> Option<String> { self.active_cell.borrow().clone() }

    /// Vuelve a leer las cuentas de `gh auth status`.
    pub fn load(&'static self) {
        if !has("gh") {
            self.logins_cell.borrow_mut().clear();
            *self.active_cell.borrow_mut() = None;
            core().changed("github");
            return;
        }
        self.loading.set(true);
        crate::util::spawn_main(
            || {
                let (_ok, out, err) = sh(&["gh", "auth", "status", "--hostname", HOST], 8);
                parse_status(&format!("{out}\n{err}"), HOST)
            },
            move |(logins, active)| {
                let known = logins.clone();
                *self.logins_cell.borrow_mut() = logins;
                *self.active_cell.borrow_mut() = active;
                self.loading.set(false);
                {   // olvida tokens de cuentas que ya no tienen sesión
                    let mut t = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
                    t.retain(|k, _| known.iter().any(|l| l == k));
                }
                core().changed("github");
            });
    }

    /// Token de `gh` para una cuenta (cacheado); bloquea un poco: llamar fuera del hilo de GTK si se puede.
    pub fn token(&self, login: Option<&str>) -> Option<String> {
        let login = login.map(str::to_owned).or_else(|| self.current())?;
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = tokens.get(&login) {
            return cached.clone();
        }
        let (ok, out, _err) = sh(&["gh", "auth", "token", "--hostname", HOST, "--user", &login], 8);
        let tok = if ok && !out.trim().is_empty() { Some(out.trim().to_owned()) } else { None };
        tokens.insert(login, tok.clone());
        tok
    }

    /// Variables extra para que `gh` actúe como esa cuenta sin cambiar la activa de la terminal.
    pub fn env(&self, login: Option<&str>) -> Vec<(String, String)> {
        self.token(login).map(|t| vec![("GH_TOKEN".to_owned(), t)]).unwrap_or_default()
    }

    /// Cambia la cuenta de GitHub de la isla (no toca la activa de la terminal).
    pub fn set_current(&'static self, login: &str) -> Result<(), String> {
        if login.is_empty() {
            return Err("Elige una cuenta".into());
        }
        if !self.logins().iter().any(|l| l == login) {
            return Err(format!("@{login} no tiene sesión en gh"));
        }
        {
            let mut c = core().cfg.borrow_mut();
            c.data["github_account"] = Value::String(login.to_owned());
            c.save();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
github.com
  ✓ Logged in to github.com account WM-LuisP (keyring)
  - Active account: true
  - Git operations protocol: https
  - Token: gho_************************************
  - Token scopes: 'gist', 'read:org', 'repo', 'workflow'

  ✓ Logged in to github.com account BitBro404 (keyring)
  - Active account: false
  - Git operations protocol: https
  - Token: gho_************************************
  - Token scopes: 'gist', 'read:org', 'repo', 'workflow'

  ✓ Logged in to gitlab.com account Otro (keyring)
  - Active account: true";

    #[test]
    fn parsea_status_multicuenta() {
        let (logins, active) = parse_status(SAMPLE, "github.com");
        assert_eq!(logins, vec!["WM-LuisP".to_owned(), "BitBro404".to_owned()]);
        assert_eq!(active.as_deref(), Some("WM-LuisP"));
    }

    #[test]
    fn login_valido() {
        assert!(valid_login("BitBro404"));
        assert!(valid_login("a-b-c1"));
        assert!(!valid_login(""));
        assert!(!valid_login("-x"));
        assert!(valid_login("x-"));   // GitHub no lo admite, pero el regex original sí
        assert!(valid_login("a--b"));
        assert!(!valid_login("a b"));
        assert!(!valid_login("a'\"b"));
    }
}
