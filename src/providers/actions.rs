// Acciones de escritorio: captura, grabación, bloqueo, pantalla, sesión y
// modo avión. Usa la primera herramienta instalada; sin crates nuevos.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn has(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let o = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&o.stderr);
    Err(format!("{cmd}: {}", err.lines().next().unwrap_or("error")))
}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Ruta nueva `dir/isla-<epoch>.<ext>`; crea la carpeta si falta.
fn new_file(dir: Option<PathBuf>, ext: &str) -> Result<PathBuf, String> {
    let dir = dir.or_else(dirs::home_dir).ok_or("sin carpeta de usuario")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok(dir.join(format!("isla-{secs}.{ext}")))
}

/// Captura de una región (bloquea hasta que el usuario la elige).
pub fn screenshot() -> Result<(), String> {
    let path = new_file(dirs::picture_dir(), "png")?;
    let p = path.to_str().ok_or("ruta no válida")?;
    if wayland() && has("grim") && has("slurp") {
        let o = Command::new("slurp")
            .output()
            .map_err(|e| format!("slurp: {e}"))?;
        if !o.status.success() {
            return Err("captura cancelada".into());
        }
        let region = String::from_utf8_lossy(&o.stdout);
        run("grim", &["-g", region.trim(), p])
    } else if has("spectacle") {
        run("spectacle", &["-b", "-n", "-r", "-o", p])
    } else if !wayland() && has("maim") {
        run("maim", &["-s", p])
    } else if !wayland() && has("scrot") {
        run("scrot", &["-s", p])
    } else {
        Err("instala spectacle (KDE) o grim + slurp".into())
    }
}

/// Empieza a grabar la pantalla; se detiene con `stop_recording`.
pub fn start_recording() -> Result<(Child, PathBuf), String> {
    let path = new_file(dirs::video_dir(), "mp4")?;
    let mut cmd = if wayland() {
        if !has("wf-recorder") {
            return Err("instala wf-recorder".into());
        }
        let mut c = Command::new("wf-recorder");
        c.arg("-f").arg(&path);
        c
    } else {
        // x11grab solo en X11: en Wayland grabaría negro.
        let display = std::env::var("DISPLAY").map_err(|_| "sin DISPLAY")?;
        let mut c = Command::new("ffmpeg");
        c.args(["-loglevel", "error", "-f", "x11grab", "-i", &display])
            .arg(&path);
        c
    };
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("grabación: {e}"))?;
    Ok((child, path))
}

/// SIGINT (para que cierre bien el archivo) y espera; hilo de fondo.
pub fn stop_recording(mut child: Child, path: &Path) -> Result<(), String> {
    use nix::sys::signal::{kill, Signal};
    // Ya terminada: su pid podría ser de otro proceso.
    if child.try_wait().map_err(|e| e.to_string())?.is_none() {
        let pid = nix::unistd::Pid::from_raw(child.id() as i32);
        kill(pid, Signal::SIGINT).map_err(|e| e.to_string())?;
        child.wait().map_err(|e| e.to_string())?;
    }
    if path.is_file() {
        Ok(())
    } else {
        Err("la grabación no generó archivo".into())
    }
}

pub fn lock() -> Result<(), String> {
    run("loginctl", &["lock-session"])
}

pub fn screen_off() -> Result<(), String> {
    if has("kscreen-doctor") {
        run("kscreen-doctor", &["--dpms", "off"])
    } else if wayland() {
        Err("apagar pantalla: sin soporte en este compositor".into())
    } else {
        run("xset", &["dpms", "force", "off"])
    }
}

pub fn logout() -> Result<(), String> {
    let id = std::env::var("XDG_SESSION_ID").map_err(|_| "sin XDG_SESSION_ID")?;
    run("loginctl", &["terminate-session", &id])
}

pub fn airplane(on: bool) -> Result<(), String> {
    run("nmcli", &["radio", "all", if on { "off" } else { "on" }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_reports_failure() {
        assert!(has("sh"));
        assert!(!has("no-existe-este-comando"));
        assert!(run("sh", &["-c", "exit 0"]).is_ok());
        assert_eq!(
            run("sh", &["-c", "echo malo >&2; exit 1"]),
            Err("sh: malo".into())
        );
    }

    #[test]
    fn stop_recording_interrupts_and_checks_file() {
        let path = std::env::temp_dir().join(format!("isla-grab-{}", std::process::id()));
        let sleep = || Command::new("sleep").arg("30").spawn().unwrap();
        assert!(stop_recording(sleep(), &path).is_err());
        std::fs::write(&path, "x").unwrap();
        assert!(stop_recording(sleep(), &path).is_ok());
        let _ = std::fs::remove_file(&path);
    }
}
