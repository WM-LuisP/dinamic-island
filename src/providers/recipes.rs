// Recetas de proceso: aunque el proceso muera queda listado como detenido y
// se puede relanzar. Persistencia en ~/.local/share/isla-dinamica/procesos.toml.
use crate::providers::ports::ProcessRecipe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub port: u16,
    /// PID de la última relanzada; `None` = detenida.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Solo PATH/VIRTUAL_ENV y similares: lo justo para relanzar venv/nvm.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl Recipe {
    /// Un proceso sigue "corriendo" si su PID existe para el usuario.
    pub fn is_running(&self) -> bool {
        self.pid.is_some_and(pid_alive)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct RecipeStore {
    recipes: Vec<Recipe>,
}

pub fn recipes_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_default()
        .join("isla-dinamica")
        .join("procesos.toml")
}

pub fn load_recipes() -> Result<Vec<Recipe>, String> {
    let path = recipes_path();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let store: RecipeStore = toml::from_str(&content).map_err(|e| e.to_string())?;
    Ok(store.recipes)
}

pub fn save_recipes(recipes: &[Recipe]) -> Result<(), String> {
    let path = recipes_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let store = RecipeStore {
        recipes: recipes.to_vec(),
    };
    let content = toml::to_string_pretty(&store).map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| e.to_string())
}

/// Variables que permiten relanzar fuera de la terminal original. Lista cerrada:
/// nunca se guarda el resto del entorno (puede tener tokens).
const ENV_KEYS: &[&str] = &["PATH", "VIRTUAL_ENV", "CONDA_PREFIX", "NVM_BIN", "NODE_ENV"];

pub fn filter_env(raw: &str) -> BTreeMap<String, String> {
    raw.split('\0')
        .filter_map(|kv| kv.split_once('='))
        .filter(|(k, _)| ENV_KEYS.contains(k))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Misma receta = mismo argv + cwd: actualiza pid/puerto/env; si no, la añade.
pub fn upsert(list: &mut Vec<Recipe>, r: Recipe) {
    match list.iter_mut().find(|x| x.argv == r.argv && x.cwd == r.cwd) {
        Some(x) => {
            x.pid = r.pid;
            x.port = r.port;
            if !r.env.is_empty() {
                x.env = r.env;
            }
        }
        None => list.push(r),
    }
}

pub fn recipe_from(process: &ProcessRecipe) -> Recipe {
    let env = fs::read_to_string(format!("/proc/{}/environ", process.pid))
        .map(|raw| filter_env(&raw))
        .unwrap_or_default();
    Recipe {
        env,
        name: process.name.clone(),
        argv: process.argv.clone(),
        cwd: process.cwd.clone(),
        port: process.port,
        pid: Some(process.pid),
    }
}

/// Relanza la receta con `setsid` en su cwd; stdout/stderr a log en `log_dir`.
/// Devuelve el PID. El cwd vacío usa el actual.
pub fn relaunch(recipe: &Recipe, log_dir: &Path) -> Result<u32, String> {
    if recipe.argv.is_empty() {
        return Err("receta sin argv".to_string());
    }
    fs::create_dir_all(log_dir).map_err(|e| e.to_string())?;
    let log_path = log_dir.join(format!("{}.log", recipe.name));
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| e.to_string())?;
    let err_log = log.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = Command::new("setsid");
    cmd.args(&recipe.argv)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(err_log))
        .envs(&recipe.env);
    if !recipe.cwd.is_empty() {
        cmd.current_dir(&recipe.cwd);
    }
    let mut child = cmd.spawn().map_err(|e| format!("relanzar {:?}: {}", recipe.argv, e))?;
    let pid = child.id();
    // Recoge al hijo al morir: si no, queda zombi y parece vivo.
    std::thread::spawn(move || child.wait());
    Ok(pid)
}

/// Vivo = existe y no es zombi.
pub fn pid_alive(pid: u32) -> bool {
    proc_state(pid).is_some_and(|s| s != 'Z')
}

/// Estado según /proc/<pid>/stat (R, S, T = pausado, Z = zombi...).
/// Formato "pid (comm) S ...": comm puede tener espacios → leer tras el último ')'.
pub fn proc_state(pid: u32) -> Option<char> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.trim_start().chars().next()
}

/// SIGTERM, espera hasta 5 s y, si sigue vivo, SIGKILL.
pub fn stop_and_wait(pid: u32) {
    use nix::sys::signal::{kill, Signal};
    let p = nix::unistd::Pid::from_raw(pid as i32);
    let _ = kill(p, Signal::SIGCONT); // un proceso pausado no atiende SIGTERM
    let _ = kill(p, Signal::SIGTERM);
    for _ in 0..50 {
        if !pid_alive(pid) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = kill(p, Signal::SIGKILL);
    for _ in 0..20 {
        if !pid_alive(pid) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Detiene (si corre) y relanza con la misma receta. Bloquea: llamar fuera del hilo de UI.
pub fn restart(recipe: &Recipe, log_dir: &Path) -> Result<u32, String> {
    if let Some(pid) = recipe.pid.filter(|p| pid_alive(*p)) {
        stop_and_wait(pid);
    }
    relaunch(recipe, log_dir)
}

pub fn log_dir() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("isla-dinamica")
        .join("logs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::ports::ProcessStatus;

    fn sample() -> Recipe {
        Recipe {
            name: "http".into(),
            argv: vec!["sleep".into(), "60".into()],
            cwd: String::new(),
            port: 8000,
            pid: None,
            env: Default::default(),
        }
    }

    #[test]
    fn env_keeps_only_relevant_keys() {
        let raw = "HOME=/h\0PATH=/venv/bin:/usr/bin\0VIRTUAL_ENV=/venv\0SECRET_TOKEN=x\0";
        let env = filter_env(raw);
        assert_eq!(env.get("PATH").map(String::as_str), Some("/venv/bin:/usr/bin"));
        assert_eq!(env.get("VIRTUAL_ENV").map(String::as_str), Some("/venv"));
        assert!(!env.contains_key("SECRET_TOKEN"), "nunca guardar secretos");
        assert!(!env.contains_key("HOME"));
    }

    #[test]
    fn upsert_updates_same_command_and_adds_new() {
        let mut list = vec![sample()];
        let mut again = sample();
        again.pid = Some(77);
        upsert(&mut list, again);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].pid, Some(77));

        let mut other = sample();
        other.argv = vec!["node".into(), "server.js".into()];
        upsert(&mut list, other);
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn relaunch_applies_saved_env() {
        let mut r = sample();
        r.name = "envtest".into();
        r.argv = vec!["sh".into(), "-c".into(), "echo $VIRTUAL_ENV".into()];
        r.env.insert("VIRTUAL_ENV".into(), "/mi/venv".into());
        let log_dir = std::env::temp_dir().join(format!("isla-envlog-{}", std::process::id()));
        relaunch(&r, &log_dir).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let log = fs::read_to_string(log_dir.join("envtest.log")).unwrap();
        assert!(log.contains("/mi/venv"), "log: {log}");
        let _ = fs::remove_dir_all(&log_dir);
    }

    #[test]
    fn roundtrip_toml() {
        let dir = std::env::temp_dir().join(format!("isla-rec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("procesos.toml");
        let recipes = vec![sample()];
        let store = RecipeStore {
            recipes: recipes.clone(),
        };
        let content = toml::to_string_pretty(&store).unwrap();
        fs::write(&path, &content).unwrap();
        let back: RecipeStore = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.recipes, recipes);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recipe_keeps_pid_of_running_process() {
        let proc = ProcessRecipe {
            pid: 4242,
            argv: vec!["python3".into(), "-m".into(), "http.server".into()],
            cmdline: "python3 -m http.server".into(),
            cwd: "/tmp".into(),
            port: 8000,
            name: "python3".into(),
            status: ProcessStatus::Running,
        };
        let r = recipe_from(&proc);
        assert_eq!(r.pid, Some(4242));
        assert_eq!(r.argv, proc.argv);
        assert_eq!(r.port, 8000);
    }

    #[test]
    fn relaunch_spawns_and_logs() {
        let recipe = sample();
        let log_dir = std::env::temp_dir().join(format!("isla-logs-{}", std::process::id()));
        let pid = relaunch(&recipe, &log_dir).expect("relanzar sleep");
        assert!(pid > 0);

        let mut live = recipe.clone();
        live.pid = Some(pid);
        assert!(live.is_running(), "el proceso relanzado debe seguir vivo");

        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGKILL,
        )
        .ok();
        let _ = fs::remove_dir_all(&log_dir);
    }

    #[test]
    fn restart_replaces_process() {
        let mut r = sample();
        r.name = "restarttest".into();
        let log_dir = std::env::temp_dir().join(format!("isla-rs-{}", std::process::id()));
        r.pid = Some(relaunch(&r, &log_dir).unwrap());
        let old = r.clone();
        let new_pid = restart(&r, &log_dir).unwrap();
        assert_ne!(Some(new_pid), old.pid);
        assert!(!old.is_running(), "el viejo debe morir (sin quedar zombi)");
        r.pid = Some(new_pid);
        assert!(r.is_running());
        stop_and_wait(new_pid);
        let _ = fs::remove_dir_all(&log_dir);
    }

    #[test]
    fn empty_argv_is_rejected() {
        let mut r = sample();
        r.argv.clear();
        let dir = std::env::temp_dir().join("isla-logs-empty");
        assert!(relaunch(&r, &dir).is_err());
    }
}
