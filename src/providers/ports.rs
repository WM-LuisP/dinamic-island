// Parser real de /proc/net/tcp{,6} + inode→PID vía /proc/<pid>/fd.
// Sin dependencias: lee sysfs directamente. Procesos de otros usuarios no son
// visibles sin root y quedan fuera de la lista.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessRecipe {
    pub pid: u32,
    pub argv: Vec<String>,
    pub cmdline: String,
    pub cwd: String,
    pub port: u16,
    pub name: String,
    pub status: ProcessStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ProcessStatus {
    Running,
    Stopped,
    Terminated,
}

/// Devuelve (puerto, inode) de las entradas LISTEN (state 0A) de /proc/net/tcp.
/// Columnas: sl local rem st tx:rx tr:when retrnsmt uid timeout inode.
pub fn parse_tcp_listeners(content: &str) -> Vec<(u16, u64)> {
    let mut out = Vec::new();
    for line in content.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || f[3] != "0A" {
            continue;
        }
        let port = match f[1].rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok()) {
            Some(p) => p,
            None => continue,
        };
        if let Ok(inode) = f[9].parse::<u64>() {
            out.push((port, inode));
        }
    }
    out
}

/// inode → PID leyendo /proc/<pid>/fd (solo los PIDs legibles por el usuario).
pub fn map_inodes_to_pids(proc_dir: &Path, inodes: &[u64]) -> HashMap<u64, u32> {
    let wanted: HashSet<u64> = inodes.iter().copied().collect();
    let mut map = HashMap::new();
    let entries = match fs::read_dir(proc_dir) {
        Ok(e) => e,
        Err(_) => return map,
    };
    for entry in entries.flatten() {
        let pid: u32 = match entry.file_name().to_str().and_then(|s| s.parse().ok()) {
            Some(p) => p,
            None => continue,
        };
        let fds = match fs::read_dir(entry.path().join("fd")) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for fd in fds.flatten() {
            let link = match fs::read_link(fd.path()) {
                Ok(l) => l,
                Err(_) => continue,
            };
            let s = link.to_string_lossy();
            if let Some(num) = s.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']')) {
                if let Ok(inode) = num.parse::<u64>() {
                    if wanted.contains(&inode) {
                        map.entry(inode).or_insert(pid);
                    }
                }
            }
        }
    }
    map
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Lista puertos LISTEN con su proceso. `proc_dir` es "/proc" en producción;
/// en tests es un fixture con la misma estructura.
pub fn list_listening_ports_from(proc_dir: &Path) -> Result<Vec<ProcessRecipe>, String> {
    let tcp = read_trimmed(&proc_dir.join("net/tcp")).unwrap_or_default();
    let tcp6 = read_trimmed(&proc_dir.join("net/tcp6")).unwrap_or_default();
    let mut listeners = parse_tcp_listeners(&tcp);
    listeners.extend(parse_tcp_listeners(&tcp6));

    let inodes: Vec<u64> = listeners.iter().map(|(_, i)| *i).collect();
    let pids = map_inodes_to_pids(proc_dir, &inodes);

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (port, inode) in listeners {
        let pid = match pids.get(&inode) {
            Some(p) => *p,
            None => continue,
        };
        // IPv4 + IPv6 del mismo proceso = una sola entrada
        if !seen.insert((port, pid)) {
            continue;
        }
        let base = proc_dir.join(pid.to_string());
        let name = read_trimmed(&base.join("comm")).unwrap_or_else(|| "?".to_string());
        let argv: Vec<String> = fs::read_to_string(base.join("cmdline"))
            .map(|s| {
                s.split('\0')
                    .filter(|x| !x.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let cmdline = if argv.is_empty() {
            name.clone()
        } else {
            argv.join(" ")
        };
        let cwd = fs::read_link(base.join("cwd"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(ProcessRecipe {
            pid,
            argv,
            cmdline,
            cwd,
            port,
            name,
            status: ProcessStatus::Running,
        });
    }
    Ok(out)
}

pub fn list_listening_ports() -> Result<Vec<ProcessRecipe>, String> {
    list_listening_ports_from(Path::new("/proc"))
}

/// Señales reales. `stop`=SIGTERM, `kill`=SIGKILL, `pause`=SIGSTOP, `resume`=SIGCONT.
pub fn control_process(pid: u32, action: &str) -> Result<String, String> {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;
    let target = Pid::from_raw(pid as i32);
    let signal = match action {
        "stop" => Signal::SIGTERM,
        "kill" => Signal::SIGKILL,
        "pause" => Signal::SIGSTOP,
        "resume" => Signal::SIGCONT,
        _ => return Err(format!("Acción no reconocida: {}", action)),
    };
    kill(target, signal).map_err(|e| format!("{} sobre pid {}: {}", action, pid, e))?;
    Ok(format!("{} enviado a pid {}", action, pid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn fixture() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("isla-proc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("net")).unwrap();
        // Una línea LISTEN en :1F40 (8000), inode 12345; otra en ESTABLISHED (se ignora)
        fs::write(
            dir.join("net/tcp"),
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
             0: 00000000:1F40 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0000000000000000 100 0 0 10 0\n\
             1: 0100007F:0050 0100007F:C350 01 00000000:00000000 00:00000000 00000000     0        0 99999 1 0000000000000000 100 0 0 10 0\n",
        )
        .unwrap();
        // Mismo proceso escuchando también en IPv6 (otro inode): debe salir una sola vez
        fs::write(
            dir.join("net/tcp6"),
            "  sl  local_address remote_address st tx_queue rx_queue tr tm->when retrnsmt uid timeout inode\n\
             0: 00000000000000000000000000000000:1F40 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000 0 0 12346 1 0000000000000000 100 0 0 10 0\n",
        )
        .unwrap();

        let p = dir.join("12345");
        fs::create_dir_all(p.join("fd")).unwrap();
        fs::write(p.join("comm"), "python3\n").unwrap();
        fs::write(p.join("cmdline"), "python3\0-m\0http.server\08000\0").unwrap();
        let cwd_target = dir.join("cwd-sim");
        fs::create_dir_all(&cwd_target).unwrap();
        symlink(&cwd_target, p.join("cwd")).unwrap();
        symlink("socket:[12345]", p.join("fd/3")).unwrap();
        symlink("socket:[12346]", p.join("fd/4")).unwrap();
        dir
    }

    #[test]
    fn parse_only_listens() {
        let content = "sl local rem st\n0: 00000000:1F40 00000000:0000 0A 0:0 00:0 0 0 0 12345 1\n";
        assert_eq!(parse_tcp_listeners(content), vec![(8000, 12345)]);
    }

    #[test]
    fn lists_process_behind_port() {
        let dir = fixture();
        let got = list_listening_ports_from(&dir).unwrap();
        assert_eq!(got.len(), 1, "solo LISTEN visibles: {:?}", got);
        let r = &got[0];
        assert_eq!(r.port, 8000);
        assert_eq!(r.pid, 12345);
        assert_eq!(r.name, "python3");
        assert!(r.cmdline.contains("http.server"), "cmdline: {}", r.cmdline);
        assert!(r.cwd.ends_with("cwd-sim"), "cwd: {}", r.cwd);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unknown_action() {
        assert!(control_process(1, "explode").is_err());
    }
}
