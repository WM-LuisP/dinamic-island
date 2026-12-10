use dirs::config_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub repo_roots: Vec<String>,
    #[serde(default = "default_depth")]
    pub scan_depth: u8,
    #[serde(default)]
    pub modules_active: Vec<String>,
    /// Procesos cuyos puertos no se muestran (nombre exacto de /proc/<pid>/comm).
    #[serde(default = "default_ignorar")]
    pub ignorar: Vec<String>,
    /// Escribe/borra el .desktop de autostart al arrancar.
    #[serde(default)]
    pub autostart: bool,
    /// Índice del monitor (Wayland layer-shell); 0 = principal.
    #[serde(default)]
    pub monitor: u8,
    /// Ciudad para el clima (None = según la zona horaria del sistema).
    #[serde(default)]
    pub city: Option<String>,
    /// Reloj en formato 24 h (false = 12 h con AM/PM).
    #[serde(default = "default_hour24")]
    pub hour24: bool,
}

fn default_hour24() -> bool {
    true
}

fn default_ignorar() -> Vec<String> {
    ["code", "claude", "opencode-cli"].map(String::from).to_vec()
}

fn default_depth() -> u8 {
    1
}

impl Default for Config {
    fn default() -> Self {
        Self {
            repos: Vec::new(),
            repo_roots: Vec::new(),
            scan_depth: default_depth(),
            modules_active: Vec::new(),
            ignorar: default_ignorar(),
            autostart: false,
            monitor: 0,
            city: None,
            hour24: true,
        }
    }
}

pub fn get_config_path() -> PathBuf {
    config_dir()
        .unwrap_or_default()
        .join("isla-dinamica")
        .join("config.toml")
}

/// Lee ~/.config/isla-dinamica/config.toml; si no existe, crea uno por defecto.
pub fn load_config() -> Result<Config, String> {
    let path = get_config_path();
    if !path.exists() {
        let default = Config {
            repos: Vec::new(),
            repo_roots: Vec::new(),
            scan_depth: default_depth(),
            modules_active: vec!["ports".to_string()],
            ignorar: default_ignorar(),
            autostart: false,
            monitor: 0,
            city: None,
            hour24: true,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let content = toml::to_string_pretty(&default).map_err(|e| e.to_string())?;
        fs::write(&path, content).map_err(|e| e.to_string())?;
        println!("Config por defecto creado en {}", path.display());
        return Ok(default);
    }
    let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    toml::from_str(&content).map_err(|e| e.to_string())
}

const AUTOSTART_MARKER: &str = "Name=Isla Dinámica";

/// Guarda la config completa en config.toml (usado por el toggle de autostart).
pub fn save(cfg: &Config) -> Result<(), String> {
    let path = get_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| e.to_string())
}

/// Sincroniza ~/.config/autostart/isla-dinamica.desktop con `enabled`.
/// Si está desactivado, solo borra el archivo si lo escribimos nosotros.
pub fn sync_autostart(enabled: bool, exe: &std::path::Path) -> Result<(), String> {
    let dir = dirs::config_dir().unwrap_or_default().join("autostart");
    sync_autostart_in(&dir, enabled, exe)
}

fn sync_autostart_in(dir: &std::path::Path, enabled: bool, exe: &std::path::Path) -> Result<(), String> {
    let path = dir.join("isla-dinamica.desktop");
    if !enabled {
        if let Ok(content) = fs::read_to_string(&path) {
            if content.contains(AUTOSTART_MARKER) {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
        }
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Isla Dinámica\nExec={}\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    fs::write(&path, content).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_default() {
        let cfg = Config {
            repos: vec!["/a".into()],
            repo_roots: vec!["/b".into()],
            scan_depth: 2,
            modules_active: vec!["ports".into(), "repos".into()],
            ignorar: vec![],
            autostart: true,
            monitor: 1,
            city: Some("Bogotá".into()),
            hour24: false,
        };
        let s = toml::to_string(&cfg).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.repos, cfg.repos);
        assert_eq!(back.scan_depth, 2);
        assert_eq!(back.modules_active.len(), 2);
        assert!(back.autostart);
        assert_eq!(back.monitor, 1);
        assert_eq!(back.city.as_deref(), Some("Bogotá"));
        assert!(!back.hour24);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.scan_depth, 1);
        assert!(cfg.ignorar.contains(&"code".to_string()));
        assert!(cfg.repos.is_empty());
        assert!(!cfg.autostart);
        assert_eq!(cfg.monitor, 0);
        assert_eq!(cfg.city, None);
        assert!(cfg.hour24);
    }

    #[test]
    fn autostart_writes_and_removes_own_file() {
        let dir = std::env::temp_dir().join(format!("isla-autostart-{}", std::process::id()));
        let exe = std::path::Path::new("/usr/bin/isla-dinamica");
        sync_autostart_in(&dir, true, exe).unwrap();
        let path = dir.join("isla-dinamica.desktop");
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("Exec=/usr/bin/isla-dinamica"));
        sync_autostart_in(&dir, false, exe).unwrap();
        assert!(!path.exists());
        // ajeno: no se borra
        std::fs::write(&path, "[Desktop Entry]\nName=Otra\n").unwrap();
        sync_autostart_in(&dir, false, exe).unwrap();
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
