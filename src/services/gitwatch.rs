//! Proyectos: estado git de los repos dentro de las carpetas vigiladas (espejo de services/gitwatch.py).
use crate::core::core;
use crate::util::{after, every, wall};
use gtk::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SKIP: &[&str] = &["node_modules", ".venv", "venv", "env", "__pycache__", "dist", "build", "vendor", "target",
                         ".next", ".cache", ".idea", ".vscode", "uploads"];
const DEPTH: usize = 4;
const FETCH_EVERY: f64 = 300.0; // git fetch en segundo plano (para saber si estás atrás)
const AHEAD_GRACE: f64 = 900.0; // commits locales sin subir durante este tiempo → aviso (una vez)
const GIT_SSH: &str = "ssh -o BatchMode=yes -o ConnectTimeout=8";

fn home() -> String {
    glib::home_dir().to_string_lossy().into_owned()
}

/// Ruta absoluta y sin «.» ni «..», como `os.path.abspath`.
pub fn expand(p: &str) -> String {
    let p = match p.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", home()),
        _ => p.to_owned(),
    };
    let path = Path::new(&p);
    let abs = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(path) };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => { out.pop(); }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

/// «~/Documentos/WM» en vez de la ruta completa bajo la carpeta personal.
pub fn short(p: &str) -> String {
    let h = home();
    if p == h || p.starts_with(&format!("{h}/")) {
        format!("~{}", &p[h.len()..])
    } else {
        p.to_owned()
    }
}

fn base_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_owned())
}

/// El propio `folder` si es repo; si no, los repos que contiene (sin entrar en repos ni en dependencias).
pub fn find_repos(folder: &str) -> Vec<String> {
    find_at(&expand(folder), DEPTH)
}

fn find_at(folder: &str, depth: usize) -> Vec<String> {
    let p = Path::new(folder);
    if p.join(".git").is_dir() || p.join(".git").is_file() {
        return vec![folder.to_owned()];
    }
    if depth == 0 {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(p) else { return Vec::new() };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    let mut out = Vec::new();
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || SKIP.contains(&name.as_str()) {
            continue;
        }
        // file_type no sigue enlaces simbólicos: igual que follow_symlinks=False
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            out.extend(find_at(&e.path().to_string_lossy(), depth - 1));
        }
    }
    out
}

// ── git sin bloquear ni confiar en el repo ──
/// Un `.git/config` ajeno puede ejecutar comandos cuando la isla corre git sola (fsmonitor, hooks, remotos
/// locales): estas claves por entorno mandan sobre el repo.
fn auth_pairs(token: Option<&str>) -> Vec<(String, String)> {
    let mut pairs = vec![("core.fsmonitor".to_owned(), "false".to_owned()),
                         ("core.hooksPath".to_owned(), "/dev/null".to_owned()),
                         ("protocol.ext.allow".to_owned(), "never".to_owned()),
                         ("protocol.file.allow".to_owned(), "never".to_owned())];
    if token.is_some() {
        // helper que entrega el token por variable de entorno, nunca en la línea de comandos
        let helper = "!f() { test \"$1\" = get || exit 0; echo username=x-access-token; echo \"password=$ISLA_GH_TOKEN\"; }; f";
        pairs.push(("credential.https://github.com.helper".to_owned(), String::new()));
        pairs.push(("credential.https://github.com.helper".to_owned(), helper.to_owned()));
    }
    pairs
}

/// Espera a un hijo con límite; si se pasa, lo mata (git a la red puede colgarse).
fn wait_timeout(mut child: std::process::Child, secs: u64) -> Option<(bool, Vec<u8>)> {
    use std::io::Read;
    let out = child.stdout.take();
    let err = child.stderr.take();
    let read = |r: Option<std::process::ChildStdout>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut b);
            }
            b
        })
    };
    let t_out = read(out);
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut r) = err {
            let _ = r.read_to_end(&mut b);
        }
        b
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() >= Duration::from_secs(secs) => {
                let _ = child.kill();
                break child.wait().ok()?;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    };
    let stdout = t_out.join().ok()?;
    let _ = t_err.join();
    Some((status.success(), stdout))
}

/// `git -C repo …` con el entorno seguro. `Some((ok, stdout))`; `None` si no se pudo ni ejecutar.
fn git(repo: &str, args: &[&str], secs: u64, token: Option<&str>) -> Option<(bool, String)> {
    let pairs = auth_pairs(token);
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo).args(args)
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "true")
        .env("LC_ALL", "C").env("GIT_SSH_COMMAND", GIT_SSH)
        .env("GIT_CONFIG_COUNT", pairs.len().to_string())
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (i, (k, v)) in pairs.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), k).env(format!("GIT_CONFIG_VALUE_{i}"), v);
    }
    if let Some(t) = token {
        cmd.env("ISLA_GH_TOKEN", t);
    }
    let child = cmd.spawn().ok()?;
    let (ok, stdout) = wait_timeout(child, secs)?;
    Some((ok, String::from_utf8_lossy(&stdout).into_owned()))
}

fn git_str(repo: &str, args: &[&str], secs: u64) -> Option<String> {
    git(repo, args, secs, None).filter(|(ok, _)| *ok).map(|(_, out)| out)
}

/// ¿El remoto está en la red (https, ssh, user@host:ruta)? Las rutas locales, file:// y ext:: no: con ellas
/// un `.git/config` ajeno podría ejecutar un programa (uploadpack) en el fetch automático.
fn network_remote(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.starts_with('-') {
        return false;
    }
    let low = url.to_ascii_lowercase();
    if ["http://", "https://", "ssh://", "git://"].iter().any(|s| low.starts_with(s)) {
        return true;
    }
    let Some((head, rest)) = url.split_once(':') else { return false };
    if head.is_empty() || head.contains('/') || head.contains('\\') || rest.starts_with('/') || rest.starts_with('\\') {
        return false;
    }
    match head.split_once('@') {
        Some((user, host)) => !user.is_empty() && !host.is_empty(),
        None => head.contains('.'),
    }
}

fn parse_ts(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok()
}

// ── estado de un repo ──
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub modified: u32,
    pub untracked: u32,
    pub conflicts: u32,
    pub stash: u32,
    pub last_ts: Option<f64>,
    pub last_msg: String,
    pub error: Option<String>,
}

pub fn changes(s: &Status) -> u32 {
    s.staged + s.modified + s.untracked + s.conflicts
}

/// «↑2 ↓1 · 3 cambios · 1 stash» o «al día».
pub fn summary(s: &Status) -> String {
    let mut parts = Vec::new();
    if s.ahead > 0 || s.behind > 0 {
        let mut arrows = Vec::new();
        if s.ahead > 0 {
            arrows.push(format!("↑{}", s.ahead));
        }
        if s.behind > 0 {
            arrows.push(format!("↓{}", s.behind));
        }
        parts.push(arrows.join(" "));
    }
    if s.conflicts > 0 {
        parts.push(format!("{} en conflicto", s.conflicts));
    }
    let n = s.staged + s.modified + s.untracked;
    if n > 0 {
        parts.push(format!("{n} cambio{}", if n == 1 { "" } else { "s" }));
    }
    if s.stash > 0 {
        parts.push(format!("{} stash", s.stash));
    }
    if s.upstream.is_none() && s.branch.as_deref().is_some_and(|b| b != "(detached)") {
        parts.push("sin remoto".into());
    }
    if parts.is_empty() {
        "al día".into()
    } else {
        parts.join(" · ")
    }
}

/// `git status --porcelain=v2 --branch` → estado (sin tocar el disco).
fn parse_status(path: &str, text: &str) -> Status {
    let mut s = Status { path: path.to_owned(), name: base_name(path), ..Default::default() };
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("# branch.head ") {
            s.branch = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("# branch.upstream ") {
            s.upstream = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("# branch.ab ") {
            let mut it = v.split_whitespace();
            s.ahead = it.next().and_then(|x| x.trim_start_matches('+').parse().ok()).unwrap_or(0);
            s.behind = it.next().and_then(|x| x.trim_start_matches('-').parse().ok()).unwrap_or(0);
        } else if line.starts_with("1 ") || line.starts_with("2 ") {
            let xy = line.as_bytes().get(2..4);
            if let Some(xy) = xy {
                s.staged += u32::from(xy[0] != b'.');
                s.modified += u32::from(xy[1] != b'.');
            }
        } else if line.starts_with("u ") {
            s.conflicts += 1;
        } else if line.starts_with("? ") {
            s.untracked += 1;
        }
    }
    s
}

fn repo_status(repo: &str) -> Status {
    let Some(out) = git_str(repo, &["status", "--porcelain=v2", "--branch"], 10) else {
        return Status { path: repo.to_owned(), name: base_name(repo), error: Some("no se pudo leer".into()), ..Default::default() };
    };
    let mut s = parse_status(repo, &out);
    s.stash = git_str(repo, &["stash", "list", "--format=%gd"], 10)
        .map_or(0, |o| o.lines().filter(|l| !l.trim().is_empty()).count() as u32);
    if let Some(log) = git_str(repo, &["log", "-1", "--format=%ct%x09%s"], 10) {
        if let Some((ts, msg)) = log.trim_end().split_once('\t') {
            s.last_ts = parse_ts(ts);
            s.last_msg = msg.to_owned();
        }
    }
    s
}

// ── servicio ──
#[derive(Default)]
pub struct GitWatch {
    repos: RefCell<Vec<Status>>,
    updated: Cell<Option<f64>>,
    busy: Cell<bool>,
    last_fetch: Cell<f64>,
    behind: RefCell<HashMap<String, u32>>,
    ahead_since: RefCell<HashMap<String, f64>>,
    ahead_warned: RefCell<HashSet<String>>,
}

impl GitWatch {
    pub fn start(&'static self) {
        // el primer escaneo lee los repos al momento; el primer fetch (lento, va a la red) llega 30 s después
        self.last_fetch.set(wall() - FETCH_EVERY + 30.0);
        after(6000, || core().git.kick());
        every(60_000, || core().git.kick());
    }

    pub fn repos(&self) -> Vec<Status> {
        self.repos.borrow().clone()
    }

    pub fn updated(&self) -> Option<f64> {
        self.updated.get()
    }

    pub fn folders(&self) -> Vec<String> {
        core().cfg.borrow().data["git_folders"].as_array()
            .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }

    /// Repos desconectados: siguen en el disco, pero la isla no los mira.
    pub fn ignored(&self) -> Vec<String> {
        core().cfg.borrow().data["git_ignored"].as_array()
            .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }

    fn account(&self) -> Option<String> {
        core().cfg.borrow().data["github_account"].as_str().map(str::to_owned)
    }

    fn account_folders(&self) -> Vec<String> {
        let login = self.account();
        let cfg = core().cfg.borrow();
        login.and_then(|l| cfg.data["account_folders"].get(&l).and_then(Value::as_array).cloned())
            .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }

    /// (carpetas a escanear, proyectos de la cuenta): las globales de «Proyectos» y las de la cuenta.
    fn scan_folders(&self) -> Vec<String> {
        let folders = self.folders();
        let mine = self.account_folders();
        folders.iter().cloned().chain(mine.into_iter().filter(|f| !folders.contains(f))).collect()
    }

    pub fn refresh(&'static self, fetch: bool) {
        if fetch {
            self.last_fetch.set(0.0);
        }
        self.kick();
    }

    fn kick(&'static self) {
        if !core().feature("git") || self.busy.get() {
            return;
        }
        self.busy.set(true);
        let folders = self.scan_folders();
        let fetch = wall() - self.last_fetch.get() > FETCH_EVERY;
        let mut seen: HashSet<String> = self.ignored().into_iter().collect();
        std::thread::spawn(move || {
            let mut repos = Vec::new();
            for f in &folders {
                for r in find_repos(f) {
                    if seen.insert(r.clone()) {
                        repos.push(r);
                    }
                }
            }
            if fetch {
                for r in &repos {
                    let url = git_str(r, &["remote", "get-url", "origin"], 10).unwrap_or_default();
                    if !network_remote(&url) {
                        continue; // sin remoto de red: nada que bajar (y nada que ejecutar)
                    }
                    let _ = git(r, &["fetch", "--quiet", "--no-tags", "--prune", "origin"], 25, None);
                }
            }
            let out: Vec<Status> = repos.iter().map(|r| repo_status(r)).collect();
            glib::idle_add_once(move || core().git.apply(out, fetch));
        });
    }

    fn apply(&'static self, mut repos: Vec<Status>, fetched: bool) {
        self.busy.set(false);
        if fetched {
            self.last_fetch.set(wall());
        }
        let now = wall();
        for s in &repos {
            let old = self.behind.borrow().get(&s.path).copied();
            if old.is_some_and(|o| s.behind > o) {
                core().ev_git("behind", s);
            }
            self.behind.borrow_mut().insert(s.path.clone(), s.behind);
            self.check_ahead(s, now);
        }
        // con algo pendiente o un error primero, luego por nombre
        repos.sort_by(|a, b| {
            let key = |s: &Status| (s.error.is_none() && !(changes(s) > 0 || s.ahead > 0 || s.behind > 0 || s.stash > 0),
                                   s.name.to_lowercase());
            key(a).cmp(&key(b))
        });
        *self.repos.borrow_mut() = repos;
        self.updated.set(Some(now));
        core().changed("git");
    }

    /// Avisa una vez cuando un repo lleva AHEAD_GRACE con commits sin subir; se rearma al sincronizar.
    fn check_ahead(&self, s: &Status, now: f64) {
        if s.ahead > 0 && s.upstream.is_some() {
            let since = *self.ahead_since.borrow_mut().entry(s.path.clone()).or_insert(now);
            if now - since >= AHEAD_GRACE && self.ahead_warned.borrow_mut().insert(s.path.clone()) {
                core().ev_git("ahead", s);
            }
        } else {
            self.ahead_since.borrow_mut().remove(&s.path);
            self.ahead_warned.borrow_mut().remove(&s.path);
        }
    }

    // ── carpetas ──
    pub fn add_folder(&'static self, path: &str) -> Result<(), String> {
        let p = short(&expand(path));
        if !Path::new(&expand(&p)).is_dir() {
            return Err("No existe esa carpeta".into());
        }
        if self.folders().iter().any(|f| expand(f) == expand(&p)) {
            return Err("Ya la estoy vigilando".into());
        }
        if find_repos(&p).is_empty() {
            return Err("No encontré repos git ahí".into());
        }
        {
            let mut c = core().cfg.borrow_mut();
            if let Some(l) = c.data["git_folders"].as_array_mut() {
                l.push(Value::String(p));
            }
            c.save();
        }
        self.refresh(false);
        Ok(())
    }

    pub fn remove_folder(&'static self, folder: &str) {
        {
            let mut c = core().cfg.borrow_mut();
            if let Some(l) = c.data["git_folders"].as_array_mut() {
                l.retain(|f| f.as_str() != Some(folder));
            }
            c.save();
        }
        self.refresh(false);
    }

    pub fn disconnect(&'static self, path: &str) {
        let p = expand(path);
        {
            let mut c = core().cfg.borrow_mut();
            let ignored = c.data["git_ignored"].as_array_mut();
            if let Some(l) = ignored {
                if !l.iter().any(|v| v.as_str() == Some(&p)) {
                    l.push(Value::String(p.clone()));
                }
            }
            c.save();
        }
        self.repos.borrow_mut().retain(|s| s.path != p);
        core().changed("git");
    }

    pub fn reconnect(&'static self, path: &str) {
        let p = expand(path);
        {
            let mut c = core().cfg.borrow_mut();
            if let Some(l) = c.data["git_ignored"].as_array_mut() {
                l.retain(|v| v.as_str() != Some(&p));
            }
            c.save();
        }
        self.refresh(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_porcelana() {
        let text = "\
# branch.oid abc
# branch.head main
# branch.upstream origin/main
# branch.ab +2 -1
1 .M N... 100644 100644 100644 a b f.txt
1 A. N... 100644 100644 100644 a b g.txt
2 R. N... 100644 100644 100644 a b r.txt\tf.txt
u UU N... 100644 100644 100644 100644 a b c.txt
? nuevo.txt
";
        let s = parse_status("/tmp/x", text);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!((s.staged, s.modified, s.untracked, s.conflicts), (2, 1, 1, 1));
        assert_eq!(changes(&s), 5);
        assert_eq!(summary(&s), "↑2 ↓1 · 1 en conflicto · 4 cambios");
    }

    #[test]
    fn resumen_sin_remoto() {
        let s = Status { name: "x".into(), branch: Some("main".into()), ..Default::default() };
        assert_eq!(summary(&s), "sin remoto");
        let s = Status { name: "x".into(), branch: Some("(detached)".into()), ..Default::default() };
        assert_eq!(summary(&s), "al día");
        let s = Status { upstream: Some("origin/main".into()), ahead: 1, stash: 3, ..Default::default() };
        assert_eq!(summary(&s), "↑1 · 3 stash");
    }

    #[test]
    fn remotos_de_red() {
        assert!(network_remote("https://github.com/a/b.git"));
        assert!(network_remote("ssh://git@github.com/a/b"));
        assert!(network_remote("git@github.com:a/b.git"));
        assert!(network_remote("github.com:a/b"));
        assert!(!network_remote("file:///tmp/r"));
        assert!(!network_remote("ext::sh -c 'tocado'"));
        assert!(!network_remote("/tmp/repo"));
        assert!(!network_remote("../repo"));
        assert!(!network_remote("-oProxyCommand=x:y"));
        assert!(!network_remote(""));
    }

    #[test]
    fn encuentra_repos() {
        let root = std::env::temp_dir().join(format!("isla-git-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for p in ["repo/.git", "grupo/otro/.git", "grupo/node_modules/ignorado/.git", "grupo/.oculto/x/.git"] {
            fs::create_dir_all(root.join(p)).unwrap();
        }
        let found = find_repos(root.to_str().unwrap());
        let names: Vec<String> = found.iter().map(|p| expand(p)).collect();
        assert_eq!(names.len(), 2);
        assert!(names.iter().any(|p| p.ends_with("repo")));
        assert!(names.iter().any(|p| p.ends_with("otro")));
        assert_eq!(find_repos(root.join("repo").to_str().unwrap()).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}
