//! Monitor del sistema: CPU, RAM, temperatura y procesos que más consumen.
use crate::core::core;
use crate::util::wall;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs::read_to_string;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub static ON: AtomicBool = AtomicBool::new(true);
const HISTORY: usize = 40;

/// nombre, % de un núcleo, bytes
pub type Proc = (String, f64, f64);

#[derive(Default)]
pub struct SysMon {
    pub cpu: RefCell<VecDeque<f64>>,
    pub ram: RefCell<VecDeque<f64>>,
    pub temp: RefCell<VecDeque<f64>>,
    /// (usada, total)
    pub mem: Cell<(f64, f64)>,
    pub top: RefCell<Vec<Proc>>,
    hog_since: RefCell<HashMap<String, f64>>,
    said: RefCell<HashMap<String, f64>>,
}

pub fn push(q: &RefCell<VecDeque<f64>>, v: f64) {
    let mut q = q.borrow_mut();
    q.push_back(v);
    if q.len() > HISTORY {
        q.pop_front();
    }
}

fn temp_path() -> Option<PathBuf> {
    let named = |p: PathBuf, names: &[&str]| read_to_string(p).is_ok_and(|n| names.contains(&n.trim()));
    let mut hw: Vec<_> = std::fs::read_dir("/sys/class/hwmon").into_iter().flatten().flatten().map(|e| e.path()).collect();
    hw.sort();
    hw.iter().find(|h| named(h.join("name"), &["coretemp", "k10temp", "zenpower", "cpu_thermal"]) && h.join("temp1_input").exists())
        .map(|h| h.join("temp1_input"))
        .or_else(|| (0..20).map(|z| PathBuf::from(format!("/sys/class/thermal/thermal_zone{z}")))
            .find(|z| named(z.join("type"), &["x86_pkg_temp", "TCPU", "acpitz"])).map(|z| z.join("temp")))
}

/// (total, inactivo) de la primera línea de /proc/stat
fn cpu_times(stat: &str) -> (f64, f64) {
    let v: Vec<f64> = stat.lines().next().unwrap_or("").split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    (v.iter().sum(), v.get(3).unwrap_or(&0.0) + v.get(4).unwrap_or(&0.0))
}

// shortcut: 100 tics/s y páginas de 4 KiB (x86 y casi todo ARM); preguntar a sysconf si se usa con páginas de 16 KiB
fn parse_proc(stat: &str) -> Option<(String, f64, f64)> {
    let (a, b) = (stat.find('(')?, stat.rfind(')')?);
    let rest: Vec<&str> = stat.get(b + 2..)?.split_whitespace().collect();
    let n = |i: usize| rest.get(i)?.parse::<f64>().ok();
    Some((stat[a + 1..b].to_owned(), (n(11)? + n(12)?) / 100.0, n(21)? * 4096.0))
}

fn procs() -> HashMap<u32, (String, f64, f64)> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| {
        let pid = e.file_name().to_str()?.parse().ok()?;
        Some((pid, parse_proc(&read_to_string(e.path().join("stat")).ok()?)?))
    }).collect()
}

impl SysMon {
    pub fn start(&self) {
        std::thread::spawn(|| {
            let temp = temp_path();
            let sample = || (cpu_times(&read_to_string("/proc/stat").unwrap_or_default()), procs(), Instant::now());
            let mut prev = sample();
            loop {
                std::thread::sleep(Duration::from_secs(3));
                let on = ON.load(Ordering::Relaxed);
                let now = sample();
                if on {
                    let (total, idle) = (now.0.0 - prev.0.0, now.0.1 - prev.0.1);
                    let cpu = if total > 0.0 { 100.0 * (1.0 - idle / total) } else { 0.0 };
                    let dt = now.2.duration_since(prev.2).as_secs_f64().max(0.1);
                    let mut by: HashMap<&str, (f64, f64)> = HashMap::new();
                    for (pid, (name, secs, rss)) in &now.1 {
                        if let Some(old) = prev.1.get(pid) {
                            let e = by.entry(name).or_default();
                            e.0 += 100.0 * (secs - old.1) / dt;
                            e.1 += rss;
                        }
                    }
                    let mut top: Vec<Proc> = by.into_iter().map(|(n, v)| (n.to_owned(), v.0, v.1)).collect();
                    top.sort_by(|a, b| b.1.total_cmp(&a.1));
                    top.truncate(6);
                    let info = read_to_string("/proc/meminfo").unwrap_or_default();
                    let mem = |k: &str| info.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) * 1024.0;
                    let (tot, avail) = (mem("MemTotal:"), mem("MemAvailable:"));
                    let t = temp.as_ref().and_then(|p| read_to_string(p).ok()?.trim().parse::<f64>().ok()).map(|t| t / 1000.0);
                    glib::idle_add_once(move || core().sysmon.update(cpu, tot, tot - avail, t, top));
                }
                prev = now;
            }
        });
    }

    fn update(&self, cpu: f64, total: f64, used: f64, temp: Option<f64>, top: Vec<Proc>) {
        push(&self.cpu, cpu);
        self.mem.set((used, total));
        push(&self.ram, if total > 0.0 { 100.0 * used / total } else { 0.0 });
        if let Some(t) = temp {
            push(&self.temp, t);
        }
        self.check(&top, total, used, temp);
        *self.top.borrow_mut() = top;
        core().changed("sysmon");
    }

    /// El mismo aviso, como mucho cada 10 minutos.
    fn say(&self, key: String, kind: &str, name: &str, value: f64) {
        let now = wall();
        if now - self.said.borrow().get(&key).copied().unwrap_or(0.0) > 600.0 {
            self.said.borrow_mut().insert(key, now);
            core().ev_sysmon(kind, name, value);
        }
    }

    fn check(&self, top: &[Proc], total: f64, used: f64, temp: Option<f64>) {
        let now = wall();
        let mut hog = self.hog_since.borrow_mut();
        hog.retain(|n, _| top.iter().any(|p| p.0 == *n && p.1 >= 90.0));
        for p in top.iter().filter(|p| p.1 >= 90.0) {
            if now - *hog.entry(p.0.clone()).or_insert(now) >= 45.0 {
                self.say(format!("cpu {}", p.0), "cpu", &p.0, p.1);
            }
        }
        let free = if total > 0.0 { 100.0 * (total - used) / total } else { 100.0 };
        if free < 10.0 {
            self.say("ram".into(), "ram", top.first().map_or("", |p| &p.0), free);
        }
        if let Some(t) = temp.filter(|t| *t >= 90.0) {
            self.say("temp".into(), "temp", "", t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat() {
        assert_eq!(cpu_times("cpu  10 0 10 70 10 0 0\ncpu0 1"), (100.0, 80.0));
        let s = "12 (a (b) c) S 1 2 3 4 5 6 7 8 9 10 150 50 0 0 20 0 1 0 99 1000 3";
        assert_eq!(parse_proc(s), Some(("a (b) c".into(), 2.0, 12288.0)));
        assert_eq!(parse_proc("basura"), None);
    }
}
