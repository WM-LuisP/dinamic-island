//! ~/.config/isla-dinamica/config.json: las mismas claves que la isla en Python, guardado 0600.
use gtk::glib;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub struct Config {
    pub data: Map<String, Value>,
    pub(crate) path: PathBuf,
}

fn defaults() -> Map<String, Value> {
    let v = json!({
        "city": null, "dock": {"edge": "top", "pos": 0.5}, "features": {}, "collapsed": [],
        "git_folders": ["~/Documentos/WM"], "github_account": null, "account_folders": {}, "git_ignored": [],
        "servers_recent": [],
        "pomodoro": {"work": 25, "short": 5, "long": 15, "every": 4, "auto": true},
        "presence": {"minutes": 5, "warn": 30, "paused_until": 0, "start": "08:00", "end": "18:00", "days": [0, 1, 2, 3, 4]},
        "quotas": {
            "claude": {"daily": 1000000, "weekly": 5000000, "reset_daily": "00:00", "reset_weekly": "00:00"},
            "codex": {"daily": 1000000, "weekly": 5000000, "reset_daily": "00:00", "reset_weekly": "00:00"},
            "opencode": {"daily": 1000000, "weekly": 5000000, "reset_daily": "00:00", "reset_weekly": "00:00"},
            "vscode": {"daily": 1000000, "weekly": 5000000, "reset_daily": "00:00", "reset_weekly": "00:00"}
        }
    });
    match v {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

/// Une lo guardado a los valores por defecto; lo que no tiene el tipo esperado se ignora.
pub fn merge(text: &str) -> Map<String, Value> {
    let mut d = defaults();
    if let Ok(Value::Object(loaded)) = serde_json::from_str(text) {
        for (k, v) in loaded {
            match (d.get_mut(&k), v) {
                // «dock» no se carga: la isla siempre arranca arriba y centrada
                _ if k == "dock" => {}
                (Some(Value::Object(m)), Value::Object(n)) => {
                    for (a, b) in n {
                        match m.get(&a) {
                            Some(x) if std::mem::discriminant(x) != std::mem::discriminant(&b) => {}
                            _ => {
                                m.insert(a, b);
                            }
                        }
                    }
                }
                (Some(Value::Object(_) | Value::Array(_)), v) if !v.is_array() => {}
                (Some(Value::Object(_)), _) => {}
                (_, v) => {
                    d.insert(k, v);
                }
            }
        }
    }
    d
}

/// Escribe de una vez, solo legible por el usuario.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp); // `mode` solo se aplica al crear
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    std::fs::rename(tmp, path)
}

impl Config {
    pub fn load() -> Self {
        let path = glib::user_config_dir().join("isla-dinamica/config.json");
        Self { data: merge(&std::fs::read_to_string(&path).unwrap_or_default()), path }
    }

    pub fn save(&self) {
        let text = serde_json::to_string_pretty(&self.data).unwrap_or_default();
        if let Err(e) = write_private(&self.path, &text) {
            eprintln!("No se pudo guardar la configuración: {e}");
        }
    }

    pub fn feature(&self, name: &str) -> bool {
        self.data["features"].get(name).and_then(Value::as_bool).unwrap_or(name != "presence")
    }

    pub fn set_feature(&mut self, name: &str, on: bool) {
        self.data["features"][name] = on.into();
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezcla() {
        let d = merge(r#"{"city":"Cali","dock":{"edge":"left"},"pomodoro":{"work":50,"auto":"x"},"features":{"fx":false},"collapsed":7,"otra":1}"#);
        assert_eq!(d["city"], "Cali");
        assert_eq!(d["dock"]["edge"], "top");
        assert_eq!(d["pomodoro"]["work"], 50);
        assert_eq!(d["pomodoro"]["auto"], true);
        assert_eq!(d["features"]["fx"], false);
        assert!(d["collapsed"].is_array());
        assert_eq!(d["otra"], 1); // lo desconocido se conserva
        assert_eq!(merge("basura"), defaults());
    }
}
