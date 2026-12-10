// Monitor del sistema desde /proc y comandos baratos: CPU %, RAM usada e
// indicadores de micrófono/cámara en uso (pactl / fuser). Sin crates nuevos.
use std::fs;
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct SysMon {
    pub cpu_pct: u8,
    pub ram_used_pct: u8,
    pub ram_text: String,
    pub mic_on: bool,
    pub cam_on: bool,
}

/// (busy, total) jiffies acumulados de la línea "cpu" de /proc/stat.
fn read_cpu() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    let line = s.lines().next()?;
    let mut it = line
        .split_whitespace()
        .skip(1)
        .map(|x| x.parse::<u64>().unwrap_or(0));
    let user = it.next()?;
    let nice = it.next()?;
    let system = it.next()?;
    let idle = it.next()?;
    let iowait = it.next().unwrap_or(0);
    let irq = it.next().unwrap_or(0);
    let softirq = it.next().unwrap_or(0);
    let steal = it.next().unwrap_or(0);
    let idle_all = idle + iowait;
    let total = user + nice + system + idle_all + irq + softirq + steal;
    Some((total - idle_all, total))
}

fn read_ram() -> Option<(u8, String)> {
    let s = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("MemTotal:") {
            total = v.split_whitespace().next()?.parse().ok()?;
        } else if let Some(v) = line.strip_prefix("MemAvailable:") {
            avail = v.split_whitespace().next()?.parse().ok()?;
        }
    }
    if total == 0 {
        return None;
    }
    let used_kb = total - avail;
    let pct = (used_kb * 100 / total) as u8;
    let text = format!(
        "{:.1} / {:.1} GB",
        used_kb as f64 / 1_048_576.0,
        total as f64 / 1_048_576.0
    );
    Some((pct, text))
}

/// Las fuentes `.monitor` son la salida de audio, no un micrófono.
fn parse_mic(out: &str) -> bool {
    out.lines().any(|l| {
        let name = l.split('\t').nth(1).unwrap_or("");
        l.ends_with("RUNNING") && !name.ends_with(".monitor")
    })
}

fn mic_on() -> bool {
    Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()
        .map(|o| parse_mic(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(false)
}

fn cam_on() -> bool {
    Command::new("fuser")
        .arg("/dev/video0")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Muestra completa; `last_cpu` guarda el sample anterior para el delta de CPU.
pub fn sample(last_cpu: &mut Option<(u64, u64)>) -> SysMon {
    let cur = read_cpu();
    let cpu_pct = match (*last_cpu, cur) {
        (Some((pb, pt)), Some((cb, ct))) if ct > pt => {
            let dt = ct - pt;
            let db = cb.saturating_sub(pb);
            ((db * 100 / dt.max(1)) as u8).min(100)
        }
        _ => 0,
    };
    *last_cpu = cur;
    let (ram_used_pct, ram_text) = read_ram().unwrap_or((0, String::new()));
    SysMon {
        cpu_pct,
        ram_used_pct,
        ram_text,
        mic_on: mic_on(),
        cam_on: cam_on(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_line_parses() {
        // el /proc/stat real de la máquina debe parsear
        assert!(read_cpu().is_some());
    }

    #[test]
    fn mic_ignores_monitors() {
        assert!(!parse_mic("58\tout.monitor\tPipeWire\ts32le\tRUNNING\n59\tin\tPipeWire\ts32le\tIDLE"));
        assert!(parse_mic("59\tin\tPipeWire\ts32le\tRUNNING"));
    }

    #[test]
    fn ram_line_parses() {
        let (pct, text) = read_ram().unwrap();
        assert!(pct <= 100);
        assert!(text.contains("GB"));
    }
}
