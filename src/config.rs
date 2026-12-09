use dirs::config_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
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
        };
        let s = toml::to_string(&cfg).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.repos, cfg.repos);
        assert_eq!(back.scan_depth, 2);
        assert_eq!(back.modules_active.len(), 2);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.scan_depth, 1);
        assert!(cfg.ignorar.contains(&"code".to_string()));
        assert!(cfg.repos.is_empty());
    }
}
