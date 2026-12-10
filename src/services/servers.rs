//! Servidores de desarrollo locales y sus puertos (espejo de services/servers.py).
//! Escucha `ss`, agrupa contenedores Docker y recuerda cómo se arrancó cada servidor.
use crate::core::core;
use crate::util::{after, every, has, run, spawn, wall};
use gtk::glib;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DEV_RUNTIMES: &[&str] = &[
    "node", "bun", "deno", "python", "python3", "java", "php", "ruby", "dotnet", "go", "air", "uvicorn",
    "gunicorn", "puma", "rails", "beam.smp", "npm", "pnpm", "yarn", "esbuild",
];
const DEV_PORTS: &[(u16, u16)] = &[(3000, 3999), (4000, 4999), (5000, 5999), (8000, 8999), (9000, 9999)];
const FRAMEWORKS: &[(&str, &str)] = &[
    ("vite", "Vite"), ("next", "Next.js"), ("nest", "NestJS"), ("react-scripts", "React"), ("nodemon", "Nodemon"),
    ("ts-node", "ts-node"), ("uvicorn", "Uvicorn"), ("gunicorn", "Gunicorn"), ("runserver", "Django"),
    ("flask", "Flask"), ("spring", "Spring"), ("artisan", "Laravel"), ("rails", "Rails"), ("express", "Express"),
    ("http.server", "Servidor estático"),
];
/// Procesos que lanzan el servidor de verdad: se sube hasta ellos para recordar «npm run dev».
const LAUNCHERS: &[&str] = &[
    "npm", "pnpm", "yarn", "npx", "bun", "bunx", "deno", "nodemon", "turbo", "nx", "ng", "mvn", "gradle",
    "gradlew", "cargo", "make", "poetry", "pipenv", "uv", "npm-cli", "yarn.cjs",
];
const SHELLS: &[&str] = &["sh", "dash", "bash", "zsh"];
const RECENT_MAX: usize = 8;
const DOCKER_FORMAT: &str = "{{.ID}}\t{{.Names}}\t{{.State}}\t{{.Ports}}\t{{.Label \"com.docker.compose.project\"}}\t{{.Label \"com.docker.compose.service\"}}\t{{.Image}}";

fn logs() -> PathBuf {
    glib::user_cache_dir().join("isla-dinamica/servers")
}

// ── procesos ──
#[derive(Clone)]
struct Info {
    ppid: u32,
    cwd: String,
    argv: Vec<String>,
    path: String,
}

fn exe(pid: u32) -> String {
    fs::read_link(format!("/proc/{pid}/exe")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn normalize_python(name: &str) -> &str {
    match name.strip_prefix("python") {
        Some(rest) if rest.chars().all(|c| c.is_ascii_digit() || c == '.') => "python",
        _ => name,
    }
}

fn runtime(comm: &str, exe: &str) -> Option<String> {
    let base = exe.rsplit('/').next().unwrap_or("");
    [comm, base].into_iter().map(normalize_python).find(|n| DEV_RUNTIMES.contains(n)).map(str::to_owned)
}

fn dev_port(p: u16) -> bool {
    DEV_PORTS.iter().any(|(a, b)| *a <= p && p <= *b)
}

/// (carpeta del proyecto, línea de comandos) de un proceso propio.
fn proc(pid: u32) -> (String, String) {
    let cwd = fs::read_link(format!("/proc/{pid}/cwd")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let cmd = fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| String::from_utf8_lossy(&b).replace('\0', " ").trim().to_owned())
        .unwrap_or_default();
    (cwd, cmd)
}

fn proc_info(pid: u32) -> Option<Info> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let ppid = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
    let argv = fs::read(format!("/proc/{pid}/cmdline")).ok()?
        .split(|b| *b == 0).filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let cwd = fs::read_link(format!("/proc/{pid}/cwd")).ok()?.to_string_lossy().into_owned();
    // solo el PATH del entorno: el resto puede llevar secretos
    let path = fs::read(format!("/proc/{pid}/environ")).ok()
        .and_then(|e| e.split(|b| *b == 0).find(|v| v.starts_with(b"PATH=")).map(|v| String::from_utf8_lossy(&v[5..]).into_owned()))
        .unwrap_or_default();
    Some(Info { ppid, cwd, argv, path })
}

fn stat_field(pid: u32, n: usize) -> Option<f64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(n)?.parse().ok()
}

/// Hora (epoch) en que arrancó un proceso, a partir de /proc.
// shortcut: 100 tics/s (x86 y casi todo ARM); preguntar a sysconf si se usa con HZ distinto
fn started(pid: u32) -> Option<f64> {
    let ticks = stat_field(pid, 19)?;
    let boot: f64 = fs::read_to_string("/proc/stat").ok()?
        .lines().find(|l| l.starts_with("btime"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(boot + ticks / 100.0)
}

fn pgrp(pid: u32) -> Option<u32> {
    stat_field(pid, 2).map(|v| v as u32)
}

/// argv real; npm y compañía cambian su título a una sola cadena («npm run dev»).
fn argv_of(p: &Info) -> Vec<String> {
    if p.argv.len() == 1 && p.argv[0].contains(' ') {
        let v = shlex(&p.argv[0]);
        if !v.is_empty() {
            return v;
        }
    }
    p.argv.clone()
}

/// shlex.split mínimo: comillas simples/dobles y escape con barra.
fn shlex(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = it.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                any = true;
            }
            None if c == '\\' => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            None => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_launcher(argv: &[String]) -> bool {
    if argv.is_empty() {
        return false;
    }
    let names: Vec<String> = argv.iter().take(2).map(|a| {
        let base = a.rsplit('/').next().unwrap_or(a);
        [".cjs", ".js"].into_iter().find_map(|e| base.strip_suffix(e)).unwrap_or(base).to_owned()
    }).collect();
    if SHELLS.contains(&names[0].as_str()) {
        return argv.iter().skip(1).take(2).any(|a| a == "-c");
    }
    names.iter().any(|n| LAUNCHERS.contains(&n.as_str())) || argv[0].ends_with("yarn.cjs")
}

#[derive(Clone, Default, PartialEq)]
pub struct Spec {
    pub top: u32,
    pub pid: u32,
    pub argv: Vec<String>,
    pub cwd: String,
    pub path: String,
    pub top_started: Option<f64>,
    pub pid_started: Option<f64>,
}

/// Cómo se arrancó el servidor que escucha en `pid`: sube por los padres de la misma carpeta
/// mientras sean lanzadores (npm, pnpm, nodemon, `sh -c`…).
fn launch_spec(pid: u32) -> Option<Spec> {
    let p = proc_info(pid)?;
    let (mut top, mut cur) = (pid, p.clone());
    for _ in 0..8 {
        let parent = if cur.ppid > 1 { proc_info(cur.ppid) } else { None };
        let Some(parent) = parent else { break };
        if parent.cwd != p.cwd || !is_launcher(&argv_of(&parent)) {
            break;
        }
        top = cur.ppid;
        cur = parent;
    }
    Some(Spec {
        top,
        pid,
        argv: argv_of(&cur),
        cwd: p.cwd,
        path: if cur.path.is_empty() { p.path } else { cur.path },
        top_started: started(top),
        pid_started: started(pid),
    })
}

// ── `ss` ──
#[derive(Clone, Default, PartialEq)]
pub struct Server {
    pub port: u16,
    pub pid: Option<u32>,
    pub cwd: String,
    pub spec: Option<Spec>,
    pub launch: Option<Vec<String>>,
    pub name: String,
    pub kind: String,
    pub mine: bool,
    pub url: String,
    pub started: Option<f64>,
}

fn parse_user(line: &str) -> Option<(&str, u32)> {
    let i = line.find("(\"")? + 2;
    let rest = &line[i..];
    let name = &rest[..rest.find('"')?];
    let after = &rest[name.len() + 1..];
    let num: String = after.get(after.find("pid=")? + 4..)?.chars().take_while(char::is_ascii_digit).collect();
    Some((name, num.parse().ok()?))
}

fn home() -> String {
    glib::home_dir().to_string_lossy().into_owned()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
}

/// Servidores (uno por puerto) a partir de `ss -ltnpH`.
pub fn parse_ss(text: &str) -> HashMap<u16, Server> {
    let mut found = HashMap::new();
    let home = home();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Some((host, port)) = cols[3].rsplit_once(':') else { continue };
        let Ok(port) = port.parse::<u16>() else { continue };
        if let Some((_, iface)) = host.split_once('%') {
            if !iface.contains("lo") {
                continue; // solo en una interfaz como tailscale0: no es de desarrollo
            }
        }
        let (mut comm, mut pid) = (None, None);
        if let Some((name, p)) = parse_user(line) {
            match runtime(name, &exe(p)) {
                Some(r) => {
                    comm = Some(r);
                    pid = Some(p);
                }
                None => continue, // Claude, Chrome, VS Code…: puertos internos
            }
        }
        if comm.is_none() && !dev_port(port) {
            continue; // de otro usuario (root, Docker) y fuera de los puertos típicos
        }
        if found.contains_key(&port) {
            continue;
        }
        let (cwd, cmd) = pid.map_or((String::new(), String::new()), proc);
        let low = cmd.to_lowercase();
        let fw = FRAMEWORKS.iter().find(|(k, _)| low.contains(k)).map(|(_, v)| *v);
        let project = if !cwd.is_empty() && cwd != home {
            Path::new(&cwd).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            String::new()
        };
        let name = if !project.is_empty() {
            project
        } else if let Some(f) = fw {
            f.to_owned()
        } else if let Some(c) = &comm {
            c.clone()
        } else {
            "Docker / sistema".into()
        };
        let kind = match (fw, &comm) {
            (Some(f), _) => f.to_owned(),
            (None, Some(c)) => capitalize(c),
            _ => "Otro usuario o Docker".into(),
        };
        let spec = pid.and_then(launch_spec);
        found.insert(port, Server {
            port,
            pid,
            cwd,
            launch: spec.as_ref().map(|s| s.argv.clone()),
            spec,
            name,
            kind,
            mine: pid.is_some(),
            url: format!("http://localhost:{port}"),
            started: pid.and_then(started),
        });
    }
    found
}

// ── Docker ──
#[derive(Clone, Default)]
struct Container {
    name: String,
    state: String,
    ports: Vec<u16>,
    project: String,
    service: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct Docker {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub containers: Vec<String>,
    pub services: Vec<String>,
    pub ports: Vec<u16>,
    pub port: Option<u16>,
    pub url: Option<String>,
}

/// Puertos del equipo publicados por un contenedor («0.0.0.0:8080->80/tcp» → [8080]).
fn host_ports(text: &str) -> Vec<u16> {
    let mut set = HashSet::new();
    for (i, _) in text.match_indices("->") {
        let tok = text[..i].rsplit([',', ' ']).next().unwrap_or("");
        let p = tok.rsplit(':').next().unwrap_or("");
        let (a, b) = p.split_once('-').map_or((p, p), |(a, b)| (a, b));
        if let (Ok(a), Ok(b)) = (a.parse::<u16>(), b.parse::<u16>()) {
            for x in a..=b.min(a.saturating_add(50)) {
                set.insert(x);
            }
        }
    }
    let mut v: Vec<u16> = set.into_iter().collect();
    v.sort();
    v
}

fn parse_docker_ps(text: &str) -> Vec<Container> {
    text.lines().filter_map(|line| {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 7 {
            return None;
        }
        Some(Container {
            name: cols[1].to_owned(), state: cols[2].to_owned(), ports: host_ports(cols[3]),
            project: cols[4].to_owned(), service: cols[5].to_owned(),
        })
    }).collect()
}

fn docker_groups(containers: &[Container]) -> HashMap<String, Docker> {
    let mut groups: HashMap<String, Docker> = HashMap::new();
    for c in containers.iter().filter(|c| c.state == "running") {
        let name = if c.project.is_empty() { c.name.clone() } else { c.project.clone() };
        let key = format!("docker:{name}");
        let g = groups.entry(key.clone()).or_insert_with(|| Docker {
            key,
            name: name.clone(),
            kind: if c.project.is_empty() { "Docker".into() } else { "Docker Compose".into() },
            ..Default::default()
        });
        g.containers.push(c.name.clone());
        g.services.push(if c.service.is_empty() { c.name.clone() } else { c.service.clone() });
        g.ports.extend(c.ports.iter().copied());
    }
    for g in groups.values_mut() {
        let mut order: Vec<usize> = (0..g.containers.len()).collect();
        order.sort_by(|a, b| g.containers[*a].cmp(&g.containers[*b]));
        g.containers = order.iter().map(|x| g.containers[*x].clone()).collect();
        g.services = order.iter().map(|x| g.services[*x].clone()).collect();
        g.ports.sort();
        g.ports.dedup();
        g.port = g.ports.first().copied();
        g.url = g.port.map(|p| format!("http://localhost:{p}"));
    }
    groups
}

fn without_docker(items: HashMap<u16, Server>, groups: &HashMap<String, Docker>) -> HashMap<u16, Server> {
    let taken: HashSet<u16> = groups.values().flat_map(|g| g.ports.iter().copied()).collect();
    items.into_iter().filter(|(p, s)| !taken.contains(p) || s.mine).collect()
}

// ── recordados ──
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recent {
    pub name: String,
    pub port: Option<u16>,
    pub kind: String,
    pub cwd: String,
    pub argv: Vec<String>,
    pub path: String,
    pub docker: Vec<String>,
    pub when: f64,
}

fn valid_container(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty() && b.len() <= 128 && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(*c, b'_' | b'.' | b'-'))
}

fn live_key(cwd: &str, argv: &[String]) -> String {
    format!("{cwd}\u{0}{}", argv.join("\u{0}"))
}

fn key_of(r: &Recent) -> String {
    if r.docker.is_empty() {
        live_key(&r.cwd, &r.argv)
    } else {
        format!("docker:{}", if r.name.is_empty() { &r.docker[0] } else { &r.name })
    }
}

fn remember(recent: &[Recent], mut item: Recent, now: f64) -> Vec<Recent> {
    item.when = now;
    let key = key_of(&item);
    if !item.docker.is_empty() {
        if let Some(old) = recent.iter().find(|r| key_of(r) == key) {
            // mismo proyecto de compose: una entrada con todos sus contenedores
            item.docker.extend(old.docker.iter().cloned());
            item.docker.sort();
            item.docker.dedup();
            item.port = item.port.or(old.port);
        }
    }
    let mut out = vec![item];
    out.extend(recent.iter().filter(|r| key_of(r) != key).cloned());
    out.truncate(RECENT_MAX);
    out
}

/// Los recordados que no están corriendo ahora.
fn not_running(recent: &[Recent], running: &HashMap<u16, Server>, docker: &HashMap<String, Docker>) -> Vec<Recent> {
    let live: HashSet<String> = running.values().map(|s| live_key(&s.cwd, s.launch.as_deref().unwrap_or(&[]))).collect();
    let up: HashSet<&str> = docker.values().flat_map(|g| g.containers.iter().map(String::as_str)).collect();
    recent.iter().filter(|r| {
        let all_up = !r.docker.is_empty() && r.docker.iter().all(|c| up.contains(c.as_str()));
        !all_up && (!r.docker.is_empty() || !live.contains(&live_key(&r.cwd, &r.argv)))
    }).cloned().collect()
}

fn to_json(r: &Recent) -> Value {
    if r.docker.is_empty() {
        json!({"name": r.name, "port": r.port, "kind": r.kind, "cwd": r.cwd, "argv": r.argv, "path": r.path, "when": r.when})
    } else {
        json!({"name": r.name, "port": r.port, "kind": r.kind, "docker": r.docker, "when": r.when})
    }
}

fn string_list(v: &Value) -> Option<Vec<String>> {
    v.as_array()?.iter().map(|x| x.as_str().map(str::to_owned)).collect()
}

fn from_json(v: &Value) -> Option<Recent> {
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
    let kind = v.get("kind").and_then(Value::as_str).unwrap_or("").to_owned();
    let port = v.get("port").and_then(Value::as_u64).filter(|p| *p <= 65535).map(|p| p as u16);
    let when = v.get("when").and_then(Value::as_f64).filter(|w| *w >= 0.0).unwrap_or(0.0);
    if let Some(d) = v.get("docker") {
        let names = string_list(d)?;
        if names.is_empty() || !names.iter().all(|n| valid_container(n)) {
            return None;
        }
        return Some(Recent {
            name: if name.is_empty() { names[0].clone() } else { name },
            port,
            kind: if kind.is_empty() { "Docker".into() } else { kind },
            docker: names,
            when,
            ..Default::default()
        });
    }
    let cwd = v.get("cwd").and_then(Value::as_str).filter(|s| !s.is_empty())?.to_owned();
    let argv = string_list(v.get("argv")?)?;
    if argv.is_empty() {
        return None;
    }
    Some(Recent {
        name, port, kind, cwd, argv,
        path: v.get("path").and_then(Value::as_str).unwrap_or("").to_owned(),
        when,
        ..Default::default()
    })
}

// ── lanzar ──
fn clean_path(path: &str) -> String {
    let mut out = Vec::new();
    for d in path.split(':') {
        if d.starts_with('/') && !out.contains(&d) {
            out.push(d);
        }
    }
    out.join(":")
}

fn executable(p: &Path) -> bool {
    p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

fn which(prog: &str, path: &str) -> Option<PathBuf> {
    path.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(prog)).find(|p| executable(p))
}

/// Línea de comandos citada para mostrar («npm run dev», «'/ruta con espacios' x»).
pub fn join_argv(argv: &[String]) -> String {
    argv.iter().map(|a| if a.is_empty() || a.chars().any(|c| c.is_whitespace() || "'\"\\$`".contains(c)) {
        format!("'{}'", a.replace('\'', "'\\''"))
    } else {
        a.clone()
    }).collect::<Vec<_>>().join(" ")
}

fn launch(r: &Recent) -> (bool, String) {
    if !Path::new(&r.cwd).is_dir() {
        return (false, format!("La carpeta ya no existe: {}", r.cwd));
    }
    if r.argv.is_empty() {
        return (false, "No hay comando que relanzar".into());
    }
    let path = clean_path(&r.path);
    let prog = &r.argv[0];
    // «./mvnw» o una ruta: la escribió quien arrancó el servidor; un nombre suelto se busca solo en el PATH limpio
    let found = if prog.contains('/') { Path::new(&r.cwd).join(prog) } else {
        match which(prog, &path) {
            Some(p) => p,
            None => return (false, format!("No se encuentra «{prog}»")),
        }
    };
    if !executable(&found) {
        return (false, format!("No se encuentra «{prog}»"));
    }
    let dir = logs();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let open = || OpenOptions::new().append(true).create(true).mode(0o600).open(dir.join(format!("{}-{}.log",
        r.name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect::<String>().trim_matches('-'),
        r.port.map_or("0".into(), |p| p.to_string()))));
    let (Ok(out), Ok(err)) = (open(), open()) else {
        return (false, "No se pudo abrir el log".into());
    };
    let mut cmd = Command::new(&found);
    cmd.arg0(prog).args(&r.argv[1..]).current_dir(&r.cwd).env("PATH", &path)
        .stdin(Stdio::null()).stdout(Stdio::from(out)).stderr(Stdio::from(err));
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait(); // recoger al hijo cuando termine (sin zombis)
            });
            (true, format!("Relanzado: {}", join_argv(&r.argv)))
        }
        Err(e) => (false, format!("No se pudo arrancar: {}", e.raw_os_error().map_or_else(|| e.to_string(), |c| std::io::Error::from_raw_os_error(c).to_string()))),
    }
}

fn terminate(spec: &Spec) {
    let mut pids = Vec::new();
    for pid in [spec.top, spec.pid] {
        if pid > 0 && !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    let own = pgrp(std::process::id());
    for pid in pids {
        let want = if pid == spec.top { spec.top_started } else { spec.pid_started };
        let now = started(pid);
        if want.is_some() && (now.is_none() || (now.unwrap() - want.unwrap()).abs() > 1.0) {
            continue; // ese PID ya es otro proceso (o terminó): no se toca
        }
        if pid == spec.top && pgrp(pid) == Some(pid) && Some(pid) != own {
            spawn(&["kill", "-TERM", &format!("-{pid}")]);
        } else {
            spawn(&["kill", "-TERM", &pid.to_string()]);
        }
    }
}

// ── servicio ──
pub enum Entry {
    Plain(Server),
    Docker(Docker),
}

type Waiter = Box<dyn FnOnce(Option<usize>)>;

#[derive(Default)]
pub struct Servers {
    items: RefCell<HashMap<u16, Server>>,
    docker: RefCell<HashMap<String, Docker>>,
    first: Cell<bool>,
    /// puertos que detuvimos desde la isla (no es una caída)
    stopping: RefCell<HashSet<u16>>,
    restart: RefCell<HashMap<u16, Recent>>,
    docker_busy: RefCell<HashSet<String>>,
    stopping_docker: RefCell<HashSet<String>>,
    has_docker: Cell<bool>,
    waiters: RefCell<Vec<Waiter>>,
}

impl Servers {
    pub fn start(&'static self) {
        self.first.set(true);
        self.has_docker.set(has("docker"));
        self.refresh();
        every(4000, || core().servers.refresh());
    }

    /// revisa cada 4 s; avisa cuando un servidor arranca o se cae
    pub fn refresh(&'static self) {
        if !core().feature("servers") {
            if !self.items.borrow().is_empty() {
                self.items.borrow_mut().clear();
                core().changed("servers");
            }
            return;
        }
        run(&["ss", "-ltnpH"], None, move |ok, out, _| self.done(ok, out));
    }

    /// Escaneo a mano (botón de la página): `cb(cuántos hay)` al terminar, o `cb(None)` si `ss` falló.
    pub fn scan(&'static self, cb: impl FnOnce(Option<usize>) + 'static) {
        self.waiters.borrow_mut().push(Box::new(cb));
        run(&["ss", "-ltnpH"], None, move |ok, out, _| self.done(ok, out));
    }

    fn done(&'static self, ok: bool, out: &str) {
        if !ok {
            return self.answer(None);
        }
        let items = parse_ss(out);
        if !self.has_docker.get() {
            self.apply(items, Some(HashMap::new()));
            return self.answer(self.count());
        }
        run(&["docker", "ps", "--format", DOCKER_FORMAT], None, move |dok, dout, _| {
            // si el demonio no responde, se deja Docker como estaba (no es que se hayan caído todos)
            self.apply(items, if dok { Some(docker_groups(&parse_docker_ps(dout))) } else { None });
            self.answer(self.count());
        });
    }

    fn count(&self) -> Option<usize> {
        Some(self.items.borrow().len() + self.docker.borrow().len())
    }

    fn answer(&self, found: Option<usize>) {
        for cb in self.waiters.take() {
            cb(found);
        }
    }

    fn apply(&self, mut items: HashMap<u16, Server>, docker: Option<HashMap<String, Docker>>) {
        if let Some(mut groups) = docker {
            for key in self.docker_busy.borrow().iter() {
                if let Some(old) = self.docker.borrow().get(key) {
                    groups.entry(key.clone()).or_insert_with(|| old.clone()); // se está reiniciando o deteniendo
                }
            }
            items = without_docker(items, &groups);
            self.apply_docker(groups);
        }
        if !self.first.get() {
            let old = self.items.borrow();
            for (port, s) in &items {
                if !old.contains_key(port) {
                    core().ev_server("up", &s.name, Some(s.port));
                }
            }
            for (port, s) in old.iter() {
                if items.contains_key(port) {
                    continue;
                }
                if let Some(entry) = self.restart.borrow_mut().remove(port) {
                    self.stopping.borrow_mut().remove(port);
                    let kind = if launch(&entry).0 { "restarting" } else { "failed" };
                    core().ev_server(kind, &s.name, Some(s.port));
                } else if self.stopping.borrow_mut().remove(port) {
                    core().ev_server("stopped", &s.name, Some(s.port));
                } else {
                    self.remember_server(s);
                    core().ev_server("down", &s.name, Some(s.port));
                }
            }
        }
        self.first.set(false);
        let changed = {
            let old = self.items.borrow();
            old.len() != items.len() || items.iter().any(|(p, s)| old.get(p).is_none_or(|o| o.name != s.name))
        };
        *self.items.borrow_mut() = items;
        if changed {
            core().changed("servers");
        }
    }

    fn apply_docker(&self, groups: HashMap<String, Docker>) {
        if !self.first.get() {
            for (key, g) in &groups {
                if !self.docker.borrow().contains_key(key) {
                    core().ev_server("up", &g.name, g.port);
                }
            }
            for (key, g) in self.docker.borrow().iter() {
                if groups.contains_key(key) {
                    continue;
                }
                if self.stopping_docker.borrow_mut().remove(key) {
                    core().ev_server("stopped", &g.name, g.port);
                } else {
                    self.remember_docker(g);
                    core().ev_server("down", &g.name, g.port);
                }
            }
        }
        let changed = {
            let old = self.docker.borrow();
            old.len() != groups.len() || groups.iter().any(|(k, g)| old.get(k).is_none_or(|o| o.ports != g.ports))
        };
        *self.docker.borrow_mut() = groups;
        if changed {
            core().changed("servers"); // también en la primera pasada: si no, la página no se entera
        }
    }

    // ── recordados ──
    fn recent(&self) -> Vec<Recent> {
        core().cfg.borrow().data.get("servers_recent").and_then(Value::as_array)
            .map(|l| l.iter().filter_map(from_json).collect()).unwrap_or_default()
    }

    fn save_recent(&self, entry: Recent) {
        let list = remember(&self.recent(), entry, wall());
        let mut c = core().cfg.borrow_mut();
        c.data["servers_recent"] = Value::Array(list.iter().map(to_json).collect());
        c.save();
    }

    fn remember_server(&self, s: &Server) -> Option<Recent> {
        let spec = s.spec.as_ref().filter(|s| !s.argv.is_empty())?;
        let entry = Recent {
            name: s.name.clone(), port: Some(s.port), kind: s.kind.clone(), cwd: spec.cwd.clone(),
            argv: spec.argv.clone(), path: spec.path.clone(), ..Default::default()
        };
        self.save_recent(entry.clone());
        Some(entry)
    }

    fn remember_docker(&self, g: &Docker) {
        self.save_recent(Recent {
            name: g.name.clone(), port: g.port, kind: g.kind.clone(), docker: g.containers.clone(), ..Default::default()
        });
    }

    // ── acciones ──
    pub fn stop(&self, port: u16) {
        let items = self.items.borrow();
        let Some(s) = items.get(&port).filter(|s| s.pid.is_some()) else { return };
        self.remember_server(s);
        self.stopping.borrow_mut().insert(port);
        let spec = s.spec.clone().unwrap_or_else(|| Spec { top: s.pid.unwrap_or(0), pid: s.pid.unwrap_or(0), ..Default::default() });
        terminate(&spec);
    }

    /// Detiene y, en cuanto el puerto queda libre, vuelve a lanzar el mismo comando en la misma carpeta.
    pub fn restart(&self, port: u16) -> bool {
        let (s, spec) = {
            let items = self.items.borrow();
            let Some(s) = items.get(&port).filter(|s| s.pid.is_some()) else { return false };
            (s.clone(), s.spec.clone())
        };
        let Some(entry) = self.remember_server(&s) else { return false };
        self.restart.borrow_mut().insert(port, entry);
        self.stopping.borrow_mut().insert(port);
        terminate(&spec.unwrap_or_else(|| Spec { top: s.pid.unwrap_or(0), pid: s.pid.unwrap_or(0), ..Default::default() }));
        true
    }

    pub fn relaunch(&'static self, index: usize) -> (bool, String) {
        let recent = self.recent();
        let Some(r) = recent.get(index) else { return (false, "Ya no está en la lista".into()) };
        if !r.docker.is_empty() {
            if !r.docker.iter().all(|n| valid_container(n)) {
                return (false, "Nombre de contenedor no válido".into());
            }
            let mut argv = vec!["docker".to_owned(), "start".to_owned(), "--".to_owned()];
            argv.extend(r.docker.iter().cloned());
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            let entry = r.clone();
            run(&refs, None, move |ok, _, _| {
                if !ok {
                    core().ev_server("failed", &entry.name, entry.port);
                }
                self.refresh_soon();
            });
            self.save_recent(r.clone());
            return (true, format!("Arrancando {} (docker start)", r.name));
        }
        let (ok, msg) = launch(r);
        if ok {
            self.save_recent(r.clone()); // sube al principio de la lista
            after(1500, || core().servers.refresh()); // que aparezca al arrancar
        }
        (ok, msg)
    }

    pub fn forget(&self, index: usize) {
        let mut recent = self.recent();
        if index < recent.len() {
            recent.remove(index);
            let mut c = core().cfg.borrow_mut();
            c.data["servers_recent"] = Value::Array(recent.iter().map(to_json).collect());
            c.save();
        }
    }

    pub fn docker_stop(&'static self, key: &str) {
        let Some(g) = self.docker.borrow().get(key).cloned() else { return };
        self.remember_docker(&g);
        self.stopping_docker.borrow_mut().insert(key.to_owned());
        self.docker_action("stop", key);
    }

    pub fn docker_restart(&'static self, key: &str) {
        let Some(g) = self.docker.borrow().get(key).cloned() else { return };
        core().ev_server("restarting", &g.name, g.port);
        self.docker_action("restart", key);
    }

    fn docker_action(&'static self, verb: &str, key: &str) {
        let Some(g) = self.docker.borrow().get(key).cloned() else { return };
        self.docker_busy.borrow_mut().insert(key.to_owned());
        let mut argv = vec!["docker".to_owned(), verb.to_owned(), "--".to_owned()];
        argv.extend(g.containers.iter().cloned());
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        let key = key.to_owned();
        run(&refs, None, move |ok, _, _| {
            self.docker_busy.borrow_mut().remove(&key);
            if !ok {
                self.stopping_docker.borrow_mut().remove(&key);
                core().ev_server("failed", &g.name, g.port);
            }
            self.refresh_soon();
        });
    }

    fn refresh_soon(&'static self) {
        after(400, || core().servers.refresh());
    }

    // ── consultas ──
    /// Lo que corre: servidores sueltos y proyectos de Docker, los propios primero.
    pub fn all(&self) -> Vec<Entry> {
        let mut rows: Vec<Entry> = self.items.borrow().values().cloned().map(Entry::Plain)
            .chain(self.docker.borrow().values().cloned().map(Entry::Docker)).collect();
        rows.sort_by_key(|e| match e {
            Entry::Plain(s) => (!s.mine, false, s.port),
            Entry::Docker(d) => (false, true, d.port.unwrap_or(0)),
        });
        rows
    }

    /// Comandos recordados que no están corriendo, con su índice en `recent`.
    pub fn stopped(&self) -> Vec<(usize, Recent)> {
        let recent = self.recent();
        let keep = not_running(&recent, &self.items.borrow(), &self.docker.borrow());
        keep.into_iter().filter_map(|r| recent.iter().position(|x| *x == r).map(|i| (i, r))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_runtime() {
        assert_eq!(runtime("node", "/usr/bin/node").as_deref(), Some("node"));
        assert_eq!(runtime("python3.12", "/usr/bin/python3.12").as_deref(), Some("python"));
        assert_eq!(runtime("MainThread", "/opt/node/bin/node").as_deref(), Some("node"));
        assert_eq!(runtime("code", "/usr/share/code/code"), None);
        assert_eq!(normalize_python("python3"), "python");
        assert_eq!(normalize_python("pythonista"), "pythonista");
    }

    #[test]
    fn parsea_ss() {
        let text = "\
LISTEN 0 4096 127.0.0.1:3000 0.0.0.0:* users:((\"node\",pid=999999,fd=20))
LISTEN 0 4096 *:5173 *:* users:((\"node\",pid=999998,fd=21))
LISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:*
LISTEN 0 4096 192.168.1.5%eth0:3000 0.0.0.0:*
LISTEN 0 4096 0.0.0.0:22 0.0.0.0:*
";
        let f = parse_ss(text);
        assert_eq!(f.len(), 2); // 53 en lo y 22 fuera de puertos dev se descartan
        assert_eq!(f[&3000].kind, "Node");
        assert!(f[&3000].mine);
        assert_eq!(f[&5173].name, "node");
    }

    #[test]
    fn parsea_docker() {
        let text = "abc\tweb-1\trunning\t0.0.0.0:8080->80/tcp, [::]:8080->80/tcp\tproj\tweb\tnginx\n\
def\tdb-1\trunning\t5432/tcp\tproj\tdb\tpostgres\n\
ghi\tsolo\trunning\t0.0.0.0:9000-9002->90-92/tcp\t\t\tsoloimg\n";
        let groups = docker_groups(&parse_docker_ps(text));
        assert_eq!(groups.len(), 2);
        let p = &groups["docker:proj"];
        assert_eq!(p.port, Some(8080));
        assert_eq!(p.services, vec!["db", "web"]);
        assert_eq!(groups["docker:solo"].ports, vec![9000, 9001, 9002]);
    }

    #[test]
    fn puertos_publicados() {
        assert_eq!(host_ports("0.0.0.0:8080->80/tcp, [::]:8080->80/tcp"), vec![8080]);
        assert_eq!(host_ports("127.0.0.1:3000->3000/tcp"), vec![3000]);
        assert_eq!(host_ports("5432/tcp"), Vec::<u16>::new());
    }

    #[test]
    fn recuerda_sin_repetir() {
        let e = |name: &str, cwd: &str| Recent { name: name.into(), cwd: cwd.into(), argv: vec!["npm".into(), "run".into(), "dev".into()], ..Default::default() };
        let mut list = Vec::new();
        for i in 0..10 {
            list = remember(&list, e(&format!("s{i}"), &format!("/p{i}")), 100.0 + i as f64);
        }
        assert_eq!(list.len(), RECENT_MAX);
        assert_eq!(list[0].name, "s9");
        let list = remember(&list, e("s9", "/p9"), 200.0);
        assert_eq!(list[0].when, 200.0);
        assert_eq!(list.iter().filter(|r| r.name == "s9").count(), 1);
    }

    #[test]
    fn json_ida_y_vuelta() {
        let r = Recent { name: "Web".into(), port: Some(3000), kind: "Vite".into(), cwd: "/p".into(),
                          argv: vec!["npm".into(), "run".into(), "dev".into()], path: "/usr/bin".into(), when: 5.0, ..Default::default() };
        assert_eq!(from_json(&to_json(&r)), Some(r));
        assert_eq!(from_json(&json!({"cwd": "", "argv": ["x"]})), None);
        assert_eq!(from_json(&json!({"docker": ["--privileged"]})), None);
    }

    #[test]
    fn separa_comandos() {
        assert_eq!(shlex("npm run dev"), vec!["npm", "run", "dev"]);
        assert_eq!(shlex("sh -c \"npm run dev\""), vec!["sh", "-c", "npm run dev"]);
        assert_eq!(shlex("'a b' c"), vec!["a b", "c"]);
        assert!(is_launcher(&["npm".into(), "run".into(), "dev".into()]));
        assert!(is_launcher(&["sh".into(), "-c".into(), "x".into()]));
        assert!(!is_launcher(&["node".into(), "server.js".into()]));
    }

    #[test]
    fn limpia_path() {
        assert_eq!(clean_path("/usr/bin:.:/usr/bin::/opt/x:/usr/bin"), "/usr/bin:/opt/x");
        assert!(valid_container("web-1"));
        assert!(!valid_container("--privileged"));
    }
}
