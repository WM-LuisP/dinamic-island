//! Proyectos: estado y operaciones git de los repos dentro de las carpetas vigiladas (espejo de services/gitwatch.py).
use crate::core::core;
use crate::util::{after, every, exec, wall};
use gtk::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const SKIP: &[&str] = &["node_modules", ".venv", "venv", "env", "__pycache__", "dist", "build", "vendor", "target",
                         ".next", ".cache", ".idea", ".vscode", "uploads"];
const DEPTH: usize = 4;
const COMMITS_MAX: usize = 15;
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
/// locales): estas claves por entorno mandan sobre el repo. `user`: la operación la pidió el usuario (hooks sí).
fn auth_pairs(token: Option<&str>, user: bool) -> Vec<(String, String)> {
    let mut pairs = vec![("core.fsmonitor".to_owned(), "false".to_owned())];
    if !user {
        pairs.extend([("core.hooksPath".to_owned(), "/dev/null".to_owned()),
                      ("protocol.ext.allow".to_owned(), "never".to_owned()),
                      ("protocol.file.allow".to_owned(), "never".to_owned())]);
    }
    if token.is_some() {
        // helper que entrega el token por variable de entorno, nunca en la línea de comandos
        let helper = "!f() { test \"$1\" = get || exit 0; echo username=x-access-token; echo \"password=$ISLA_GH_TOKEN\"; }; f";
        pairs.push(("credential.https://github.com.helper".to_owned(), String::new()));
        pairs.push(("credential.https://github.com.helper".to_owned(), helper.to_owned()));
    }
    pairs
}

/// `git -C repo …` con el entorno seguro: `Some((ok, stdout, stderr))`; `None` si no se pudo ni ejecutar.
fn git_out(repo: &str, args: &[&str], secs: u64, token: Option<&str>, user: bool) -> Option<(bool, String, String)> {
    let mut argv = vec!["git".to_owned(), "-C".to_owned(), repo.to_owned()];
    argv.extend(args.iter().map(|a| (*a).to_owned()));
    let pairs = auth_pairs(token, user);
    let mut env: Vec<(String, String)> = vec![("GIT_TERMINAL_PROMPT".into(), "0".into()), ("GIT_ASKPASS".into(), "true".into()),
                                              ("LC_ALL".into(), "C".into()), ("GIT_SSH_COMMAND".into(), GIT_SSH.into()),
                                              ("GIT_CONFIG_COUNT".into(), pairs.len().to_string())];
    for (i, (k, v)) in pairs.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{i}"), k.clone()));
        env.push((format!("GIT_CONFIG_VALUE_{i}"), v.clone()));
    }
    if let Some(t) = token {
        env.push(("ISLA_GH_TOKEN".into(), t.to_owned()));
    }
    let refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let argv_refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    exec(&argv_refs, &refs, secs)
}

fn git_str(repo: &str, args: &[&str], secs: u64) -> Option<String> {
    git_out(repo, args, secs, None, false).filter(|(ok, _, _)| *ok).map(|(_, out, _)| out)
}

/// «owner/repo» de una URL remota de GitHub (https o ssh); None si no es de GitHub.
pub fn github_slug(url: &str) -> Option<String> {
    let rest = &url[url.find("github.com")? + "github.com".len()..];
    let rest = rest.trim_start_matches([':', '/']);
    let (owner, rest) = rest.split_once('/')?;
    let ok_owner = !owner.is_empty() && owner.len() <= 39
        && owner.starts_with(|c: char| c.is_ascii_alphanumeric())
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let name = rest.split(['/', '?', '#']).next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    let ok_name = !name.is_empty() && name.len() <= 100 && name != "." && name != ".."
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    (ok_owner && ok_name).then(|| format!("{owner}/{name}"))
}

/// ¿El remoto está en la red (https, ssh, user@host:ruta)? Las rutas locales, file:// y ext:: no: con ellas
/// un `.git/config` ajeno podría ejecutar un programa (uploadpack) en el fetch automático.
pub fn network_remote(url: &str) -> bool {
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

// ── estado de un repo ──
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Commit {
    pub sha: String,
    pub author: String,
    pub ts: Option<f64>,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stash {
    pub reference: String,
    pub sha: String,
    pub branch: Option<String>,
    pub msg: String,
    pub ts: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Branch {
    pub name: String,
    pub remote: bool,
    pub ts: i64,
    pub subject: String,
}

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
    pub remote: Option<String>,
    pub slug: Option<String>,
    pub mine: bool,
    pub merging: bool,
    pub merge_from: Option<String>,
    pub conflict_files: Vec<String>,
    pub incoming: Vec<Commit>,
    pub outgoing: Vec<Commit>,
    pub stashes: Vec<Stash>,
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

/// `git log --format=%h␟%an␟%ct␟%s␟%b␞` → commits (del más nuevo al más viejo).
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e').filter_map(|rec| {
        let rec = rec.trim_matches('\n');
        let p: Vec<&str> = rec.split('\x1f').collect();
        if p.len() < 4 || p[0].is_empty() {
            return None;
        }
        Some(Commit { sha: p[0].into(), author: p[1].into(), ts: p[2].parse::<f64>().ok(),
                      subject: p[3].into(), body: p.get(4).map_or("", |b| b.trim()).to_owned() })
    }).collect()
}

/// `git stash list --format=%gd␟%H␟%gs␟%ct` → stashes, del más nuevo al más viejo.
pub fn parse_stashes(out: &str) -> Vec<Stash> {
    out.lines().filter_map(|line| {
        let p: Vec<&str> = line.split('\x1f').collect();
        if p.len() < 4 {
            return None;
        }
        let gs = p[2];
        let (branch, msg) = [("WIP on ", true), ("On ", true)].iter().find_map(|(pre, _)| {
            gs.strip_prefix(pre).and_then(|r| r.split_once(": "))
                .map(|(b, m)| (Some(b.to_owned()), m.to_owned()))
        }).unwrap_or((None, gs.to_owned()));
        Some(Stash { reference: p[0].into(), sha: p[1].into(), branch, msg, ts: p[3].parse::<f64>().ok() })
    }).collect()
}

/// `git for-each-ref` → ramas a las que se puede cambiar: locales y luego las de origin sin copia local,
/// cada grupo de la más reciente a la más vieja; sin la actual.
pub fn parse_branches(out: &str, current: &str) -> Vec<Branch> {
    let (mut local, mut remote) = (Vec::new(), Vec::new());
    for line in out.lines() {
        let p: Vec<&str> = line.split('\x1f').collect();
        if p.len() < 3 {
            continue;
        }
        let b = Branch { name: String::new(), remote: false, ts: p[1].parse().unwrap_or(0), subject: p[2].into() };
        if let Some(name) = p[0].strip_prefix("refs/heads/") {
            local.push(Branch { name: name.into(), ..b });
        } else if let Some(name) = p[0].strip_prefix("refs/remotes/origin/") {
            if p[0] != "refs/remotes/origin/HEAD" {
                remote.push(Branch { name: name.into(), remote: true, ..b });
            }
        }
    }
    let names: HashSet<String> = local.iter().map(|b| b.name.clone()).collect();
    remote.retain(|b| !names.contains(&b.name));
    let mut out = Vec::new();
    for mut group in [local, remote] {
        group.sort_by_key(|b| -b.ts);
        out.extend(group.into_iter().filter(|b| b.name != current));
    }
    out
}

/// Rama que se está fusionando, según la primera línea de MERGE_MSG.
fn parse_merge_msg(text: &str) -> Option<String> {
    let first = text.lines().next()?;
    let rest = first.strip_prefix("Merge ")?;
    let rest = rest.strip_prefix("remote-tracking ").unwrap_or(rest).strip_prefix("branch ")?;
    rest.strip_prefix('\'')?.split_once('\'').map(|(name, _)| name.to_owned())
}

fn merge_source(repo: &str) -> Option<String> {
    let rel = git_str(repo, &["rev-parse", "--git-path", "MERGE_MSG"], 10)?;
    fs::read_to_string(Path::new(repo).join(rel.trim())).ok().and_then(|t| parse_merge_msg(&t))
}

fn conflict_files(repo: &str) -> Vec<String> {
    git_str(repo, &["diff", "--name-only", "--diff-filter=U"], 10)
        .map(|o| o.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()).unwrap_or_default()
}

pub fn commit_list(repo: &str, range: &str) -> Vec<Commit> {
    let n = format!("-n{COMMITS_MAX}");
    let args = ["log", &n, "--format=%h%x1f%an%x1f%ct%x1f%s%x1f%b%x1e", range];
    git_str(repo, &args, 20).map(|o| parse_log(&o)).unwrap_or_default()
}

fn repo_status(repo: &str) -> Status {
    let Some(out) = git_str(repo, &["status", "--porcelain=v2", "--branch"], 10) else {
        return Status { path: repo.to_owned(), name: base_name(repo), error: Some("no se pudo leer".into()), ..Default::default() };
    };
    let mut s = parse_status(repo, &out);
    s.merging = git_str(repo, &["rev-parse", "-q", "--verify", "MERGE_HEAD"], 10).is_some();
    if s.merging {
        s.merge_from = merge_source(repo);
    }
    if s.conflicts > 0 {
        s.conflict_files = conflict_files(repo);
    }
    s.stashes = parse_stashes(&git_str(repo, &["stash", "list", "--format=%gd%x1f%H%x1f%gs%x1f%ct"], 10).unwrap_or_default());
    s.stash = s.stashes.len() as u32;
    if let Some(up) = &s.upstream {
        let remote = up.split('/').next().unwrap_or("");
        s.remote = git_str(repo, &["remote", "get-url", remote], 10).map(|x| x.trim().to_owned()).filter(|x| !x.is_empty());
        s.slug = s.remote.as_deref().and_then(github_slug);
        if s.behind > 0 {
            s.incoming = commit_list(repo, "HEAD..@{u}");
        }
        if s.ahead > 0 {
            s.outgoing = commit_list(repo, "@{u}..HEAD");
        }
    }
    if let Some(log) = git_str(repo, &["log", "-1", "--format=%ct%x09%s"], 10) {
        if let Some((ts, msg)) = log.trim_end().split_once('\t') {
            s.last_ts = ts.parse::<f64>().ok();
            s.last_msg = msg.to_owned();
        }
    }
    s
}

// ── ramas ──
pub fn list_branches(repo: &str) -> Vec<Branch> {
    let out = git_str(repo, &["for-each-ref", "--format=%(refname)%1f%(committerdate:unix)%1f%(subject)",
                               "refs/heads", "refs/remotes/origin"], 20).unwrap_or_default();
    let head = git_str(repo, &["branch", "--show-current"], 10).unwrap_or_default();
    parse_branches(&out, head.trim())
}

pub fn default_branch(repo: &str) -> Option<String> {
    if let Some(r) = git_str(repo, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], 10) {
        if let Some(name) = r.trim().strip_prefix("origin/") {
            return Some(name.to_owned());
        }
    }
    ["main", "master", "devel", "develop"].into_iter()
        .find(|b| git_str(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{b}")], 10).is_some())
        .map(str::to_owned)
}

fn quote(text: &str) -> String {
    text.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// Página de GitHub para crear la PR de `head` hacia `base` (se confirma allí).
pub fn compare_url(slug: &str, base: &str, head: &str) -> String {
    format!("https://github.com/{slug}/compare/{}...{}?expand=1", quote(base), quote(head))
}

/// None si se puede abrir la PR de `head` a `base`; si no, el aviso (la rama de origen debe estar subida).
pub fn pr_check(repo: &str, base: &str, head: &str) -> Option<String> {
    if base == head {
        return Some("Elige dos ramas distintas".into());
    }
    let in_remote = |name: &str| git_str(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{name}")], 10).is_some();
    if !in_remote(base) {
        return Some(format!("La rama {base} no está en GitHub"));
    }
    if !in_remote(head) {
        return Some(format!("Sube la rama {head} primero"));
    }
    let n = git_str(repo, &["rev-list", "--count", &format!("refs/remotes/origin/{head}..refs/heads/{head}")], 20)
        .and_then(|o| o.trim().parse::<u32>().ok()).unwrap_or(0);
    (n > 0).then(|| format!("La rama {head} tiene {n} commit{} sin subir: súbelos primero", if n == 1 { "" } else { "s" }))
}

/// Nombre de rama que se puede pasar a git sin riesgo: nada que empiece por «-» (sería una opción) ni
/// caracteres que git no admite en una referencia.
pub fn valid_branch(name: &str) -> bool {
    let bad = |c: char| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c);
    !name.is_empty() && name.len() <= 250 && !name.starts_with('-') && !name.chars().any(bad)
        && !name.contains("..") && !name.contains("@{") && !name.starts_with('/') && !name.ends_with('/')
        && !name.ends_with(".lock") && !name.starts_with('.') && !name.contains("/.")
}

const BLOCK_SWITCH: &str = "Haz commit o descarta los cambios antes de cambiar de rama";
const BLOCK_MERGE: &str = "Haz commit o descarta los cambios antes del merge";

/// Parámetros de una operación git; se usan según el tipo.
#[derive(Clone, Default)]
pub struct Op {
    pub branch: Option<String>,
    pub base: Option<String>,
    pub name: Option<String>,
    pub remote: bool,
    pub base_remote: bool,
    pub switch: bool,
    pub reference: Option<String>,
    pub sha: Option<String>,
}

fn files_msg(files: &[String], suffix: &str) -> String {
    let names: Vec<&str> = files.iter().take(4).map(String::as_str).collect();
    let mut text = format!("{} archivo{}{suffix}", files.len(), if files.len() == 1 { "" } else { "s" });
    if !files.is_empty() {
        text += &format!(": {}{}", names.join(", "), if files.len() > 4 { "…" } else { "" });
    }
    text
}

/// Operación git sobre un repo (bloqueante: llamarla en un hilo). Devuelve (ok, mensaje).
pub fn run_op(repo: &str, kind: &str, token: Option<&str>, o: &Op) -> (bool, String) {
    let git = |args: &[&str], secs: u64| -> (bool, String) {
        match git_out(repo, args, secs, token, true) {
            Some((ok, out, err)) => {
                let source = if err.trim().is_empty() { out } else { err };
                (ok, source.trim().lines().last().unwrap_or("").to_owned())
            }
            None => (false, "No se pudo ejecutar git".into()),
        }
    };
    if kind == "pull" {
        let (ok, msg) = git(&["pull", "--ff-only"], 90);
        return (ok, if ok { "Bajados: el repo está al día".into() } else { msg });
    }
    if kind == "push" {
        let st = repo_status(repo);
        let (ok, msg) = if st.upstream.is_some() {
            git(&["push"], 90)
        } else {   // publicar rama
            let cur = git_str(repo, &["branch", "--show-current"], 10).map(|c| c.trim().to_owned()).unwrap_or_default();
            if cur.is_empty() { return (false, "No hay rama para subir".into()); }
            git(&["push", "-u", "origin", &cur], 90)
        };
        return (ok, if ok { "Subidos al remoto".into() } else { msg });
    }
    for val in [&o.branch, &o.base, &o.name].into_iter().flatten() {
        let val = val.trim();
        if matches!(kind, "switch" | "create" | "merge" | "rename" | "delete") && !val.is_empty() && !valid_branch(val) {
            return (false, format!("Nombre de rama no válido: {}", &val[..val.len().min(60)]));
        }
    }
    match kind {
        "switch" => {
            if changes(&repo_status(repo)) > 0 {
                return (false, BLOCK_SWITCH.into());
            }
            let branch = o.branch.clone().unwrap_or_default();
            let target = if o.remote { format!("origin/{branch}") } else { branch.clone() };
            let mut args = vec!["switch"];
            if o.remote {
                args.push("--track");
            }
            args.push(&target);
            let (ok, msg) = git(&args, 90);
            (ok, if ok { format!("Ahora estás en {branch}") } else { msg })
        }
        "create" => {
            let name = o.name.as_deref().unwrap_or("").trim().to_owned();
            let base = o.base.clone().unwrap_or_default();
            if name.is_empty() {
                return (false, "Escribe el nombre de la rama nueva".into());
            }
            if git_str(repo, &["check-ref-format", "--branch", &name], 10).is_none() {
                return (false, format!("Nombre de rama no válido: {name}"));
            }
            if git_str(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")], 10).is_some() {
                return (false, format!("Ya existe la rama {name}"));
            }
            let reference = if o.base_remote { format!("origin/{base}") } else { base.clone() };
            if o.switch {
                if changes(&repo_status(repo)) > 0 {
                    return (false, BLOCK_SWITCH.into());
                }
                let (ok, msg) = git(&["switch", "--no-track", "-c", &name, &reference], 90);
                (ok, if ok { format!("Creada {name} desde {base}; ahora estás en ella") } else { msg })
            } else {
                let (ok, msg) = git(&["branch", "--no-track", &name, &reference], 90);
                (ok, if ok { format!("Creada {name} desde {base}") } else { msg })
            }
        }
        "merge" => {
            if changes(&repo_status(repo)) > 0 {
                return (false, BLOCK_MERGE.into());
            }
            let branch = o.branch.clone().unwrap_or_default();
            let cur = git_str(repo, &["branch", "--show-current"], 10).map(|c| c.trim().to_owned()).filter(|c| !c.is_empty())
                .unwrap_or_else(|| "HEAD".into());
            let target = if o.remote { format!("origin/{branch}") } else { branch.clone() };
            let (ok, msg) = git(&["merge", "--no-edit", &target], 90);
            if ok {
                (true, format!("Fusionada {branch} en {cur}"))
            } else {
                let files = conflict_files(repo);
                (false, if files.is_empty() { msg } else { format!("Conflictos en {}", files_msg(&files, "")) })
            }
        }
        "merge_abort" => {
            let (ok, msg) = git(&["merge", "--abort"], 90);
            (ok, if ok { "Merge cancelado: todo quedó como antes".into() } else { msg })
        }
        "merge_finish" => {
            let files = conflict_files(repo);
            if !files.is_empty() {
                return (false, format!("Aún hay {}", files_msg(&files, " en conflicto")));
            }
            let (ok, msg) = git(&["commit", "--no-edit"], 180); // puede pedir la contraseña de la llave GPG
            (ok, if ok { "Merge terminado".into() } else { msg })
        }
        "stash_pop" | "stash_drop" => {
            let reference = o.reference.clone().unwrap_or_default();
            let cur = git_str(repo, &["rev-parse", "--verify", "--quiet", &reference], 10);
            if cur.as_deref().map(str::trim) != o.sha.as_deref() {
                return (false, "La lista de stash cambió; vuelve a intentarlo".into());
            }
            let (ok, msg) = git(&["stash", if kind == "stash_pop" { "pop" } else { "drop" }, &reference], 90);
            (ok, if ok { if kind == "stash_pop" { "Stash aplicado".into() } else { "Stash borrado".into() } } else { msg })
        }
        "rename" => {
            let cur = git_str(repo, &["branch", "--show-current"], 10).map(|c| c.trim().to_owned()).unwrap_or_default();
            let src = o.branch.clone().filter(|b| !b.is_empty()).unwrap_or_else(|| cur.clone());
            let name = o.name.as_deref().unwrap_or("").trim().to_owned();
            if src.is_empty() || cur.is_empty() { return (false, "No hay rama para renombrar".into()); }
            if name.is_empty() { return (false, "Escribe el nombre nuevo".into()); }
            if !valid_branch(&name) { return (false, format!("Nombre de rama no válido: {name}")); }
            if git_str(repo, &["check-ref-format", "--branch", &name], 10).is_none() {
                return (false, format!("Nombre de rama no válido: {name}"));
            }
            if git_str(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")], 10).is_some() {
                return (false, format!("Ya existe la rama {name}"));
            }
            let (ok, msg) = git(&["branch", "-m", &src, &name], 30);
            (ok, if ok { format!("Renombrada {src} → {name}") } else { msg })
        }
        "delete" => {
            let name = o.branch.clone().unwrap_or_default();
            let cur = git_str(repo, &["branch", "--show-current"], 10).map(|c| c.trim().to_owned()).unwrap_or_default();
            if name.is_empty() { return (false, "Elige la rama a borrar".into()); }
            if name == cur { return (false, "No puedes borrar la rama actual".into()); }
            let (ok, msg) = git(&["branch", "-D", &name], 30);   // confirmación ya pedida en la página
            (ok, if ok { format!("Borrada {name}") } else { msg })
        }
        "revert" => {
            if changes(&repo_status(repo)) > 0 { return (false, BLOCK_MERGE.into()); }
            let sha = o.sha.clone().unwrap_or_default();
            if !valid_rev(&sha) { return (false, "Commit no válido".into()); }
            let (ok, msg) = git(&["revert", "--no-edit", &sha], 90);
            if ok { (true, format!("Revertido {sha}")) } else { (false, msg) }
        }
        "checkout_commit" => {
            if changes(&repo_status(repo)) > 0 { return (false, BLOCK_SWITCH.into()); }
            let sha = o.sha.clone().unwrap_or_default();
            if !valid_rev(&sha) { return (false, "Commit no válido".into()); }
            let (ok, msg) = git(&["switch", "--detach", &sha], 90);
            (ok, if ok { format!("En el commit {sha} (rama suelta); vuelve con «Cambiar»") } else { msg })
        }
        "cherry_pick" => {
            if changes(&repo_status(repo)) > 0 { return (false, BLOCK_MERGE.into()); }
            let sha = o.sha.clone().unwrap_or_default();
            if !valid_rev(&sha) { return (false, "Commit no válido".into()); }
            let (ok, msg) = git(&["cherry-pick", &sha], 90);
            if ok { (true, format!("Commit {sha} copiado a la rama actual")) } else { (false, msg) }
        }
        _ => (false, format!("Operación desconocida: {kind}")),
    }
}

// ── cambios en el disco (GitHub Desktop): archivos, diff, stage, commit, historial ──
pub fn valid_rev(s: &str) -> bool { s.len() >= 4 && s.len() <= 40 && s.chars().all(|c| c.is_ascii_hexdigit()) }

#[derive(Clone, Debug, Default)]
pub struct Change {
    pub path: String,
    pub orig: Option<String>,      // nombre anterior (rename/copy)
    pub x: u8, pub y: u8,          // columnas XY de `git status` ('.' = nada; 0 si conflicto/sin seguimiento)
    pub staged: bool, pub unstaged: bool,
    pub untracked: bool, pub conflicted: bool,
}

impl Change {
    /// Letra de estado principal: M/A/D/R/C/T o '?' o 'U'.
    pub fn kind(&self) -> char {
        if self.conflicted { 'U' } else if self.untracked { '?' } else if self.x != b'.' { self.x as char } else { self.y as char }
    }
    pub fn label(&self) -> &'static str {
        match self.kind() {
            'A' => "Añadido", 'D' => "Borrado", 'R' => "Renombrado", 'C' => "Copiado", 'T' => "Tipo cambiado",
            'U' => "En conflicto", '?' => "Nuevo", _ => "Modificado",
        }
    }
}

/// `git status --porcelain=v2 -z`. Una entrada por archivo; staged y unstaged pueden coexistir.
pub fn work_changes(repo: &str) -> Vec<Change> {
    let out = match git_out(repo, &["status", "--porcelain=v2", "-z"], 10, None, false).filter(|(ok, _, _)| *ok) {
        Some((_, o, _)) => o, None => return vec![],
    };
    let mut out_changes = Vec::new();
    let mut fields = out.split('\0');
    while let Some(line) = fields.next() {
        let line = line.strip_prefix('\n').unwrap_or(line);
        if line.is_empty() { continue; }
        let kind = line.as_bytes()[0];
        if kind == b'?' {
            let path = line[1..].trim_start().to_owned();
            if !path.is_empty() { out_changes.push(Change { path, untracked: true, ..Default::default() }); }
            continue;
        }
        if !matches!(kind, b'1' | b'2' | b'u') || line.len() < 4 { continue; }
        let xy = &line[2..4]; let x = xy.as_bytes()[0]; let y = xy.as_bytes()[1];
        let rest = line[4..].trim_start();
        let conflicted = kind == b'u';
        let path = match kind {
            b'1' => rest.splitn(7, ' ').nth(6).unwrap_or("").to_owned(),
            b'2' => rest.splitn(8, ' ').nth(7).unwrap_or("").to_owned(),
            _ => rest.splitn(9, ' ').nth(8).unwrap_or("").to_owned(),   // u
        };
        if path.is_empty() { continue; }
        let orig = if kind == b'2' { fields.next().filter(|p| !p.is_empty()).map(str::to_owned) } else { None };
        out_changes.push(Change {
            path, orig, x, y,
            staged: !conflicted && kind != b'u' && x != b'.' && x != 0,
            unstaged: !conflicted && y != b'.' && y != 0,
            untracked: false, conflicted,
        });
    }
    out_changes
}

/// `git diff`. `mode`: `work` | `staged` | `head`. Capado a `DIFF_MAX`.
pub fn file_diff(repo: &str, ch: &Change) -> String {
    const DIFF_MAX: usize = 200_000;
    let trunc = |s: String| if s.len() > DIFF_MAX { format!("{}\n…(diff recortado)", s.chars().take(DIFF_MAX).collect::<String>()) } else { s };
    if ch.conflicted {
        let d = git_str(repo, &["diff", "--", &ch.path], 10).unwrap_or_default();
        return trunc(d);
    }
    if ch.untracked {
        let p = Path::new(repo).join(ch.path.trim_end_matches('/'));
        if p.is_dir() { return format!("(directorio nuevo: {})", ch.path); }
        return match fs::read(&p) {
            Ok(bytes) => {
                if bytes.iter().take(8192).any(|b| *b == 0) { "(archivo binario)".into() }
                else { trunc(format!("archivo nuevo · {} líneas\n\n{}", String::from_utf8_lossy(&bytes).lines().count(),
                                     String::from_utf8_lossy(&bytes))) }
            }
            Err(e) => format!("(no se pudo leer: {e})"),
        };
    }
    let mode = if ch.staged && ch.unstaged { "head" } else if ch.staged { "staged" } else { "work" };
    let args: Vec<&str> = match mode {
        "staged" => vec!["diff", "--cached", "--", &ch.path],
        "head" => vec!["diff", "HEAD", "--", &ch.path],
        _ => vec!["diff", "--", &ch.path],
    };
    trunc(git_str(repo, &args, 10).unwrap_or_default())
}

// ── stage / unstage / descartar / commit ──
pub fn stage(repo: &str, paths: &[String]) -> (bool, String) { git_paths(repo, &["add", "-A", "--"], paths, 30) }
pub fn unstage(repo: &str, paths: &[String]) -> (bool, String) { git_paths(repo, &["restore", "--staged", "--"], paths, 30) }

fn git_paths(repo: &str, pre: &[&str], paths: &[String], secs: u64) -> (bool, String) {
    if paths.is_empty() { return (true, String::new()); }
    let mut args: Vec<String> = pre.iter().map(|s| (*s).to_owned()).collect();
    args.extend(paths.iter().cloned());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match git_out(repo, &refs, secs, None, true) {
        Some((ok, out, err)) => { let m = if err.trim().is_empty() { out } else { err }; (ok, m.trim().lines().last().unwrap_or("").to_owned()) }
        None => (false, "No se pudo ejecutar git".into()),
    }
}

/// Descarta los cambios de un archivo (staged y unstaged); si no tiene seguimiento, lo borra. Requiere confirmación.
pub fn discard(repo: &str, ch: &Change) -> (bool, String) {
    if ch.conflicted { return (false, "Cancela el merge o resuelve el conflicto".into()); }
    if ch.untracked {
        let trimmed = ch.path.trim_end_matches('/');
        let args = ["clean", "-fd", "--", trimmed];
        return match git_out(repo, &args, 30, None, true) {
            Some((ok, _, err)) => (ok, if ok { String::new() } else { err.trim().to_owned() }),
            None => (false, "No se pudo ejecutar git".into()),
        };
    }
    match git_out(repo, &["restore", "--staged", "--worktree", "--", &ch.path], 30, None, true) {
        Some((ok, _, err)) => (ok, err.trim().to_owned()), None => (false, "No se pudo ejecutar git".into()),
    }
}

/// `git commit` de lo que está en el stage. Título obligatorio; descripción opcional.
pub fn commit(repo: &str, title: &str, body: &str) -> (bool, String) {
    let title = title.trim();
    if title.is_empty() { return (false, "Escribe el título del commit".into()); }
    let mut args = vec!["commit".to_owned(), "-m".to_owned(), title.to_owned()];
    if !body.trim().is_empty() { args.extend(["-m".to_owned(), body.trim().to_owned()]); }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match git_out(repo, &refs, 180, None, true) {   // puede pedir la contraseña de la llave GPG
        Some((ok, out, err)) => { let m = if err.trim().is_empty() { out } else { err }; (ok, m.trim().lines().last().unwrap_or("").to_owned()) }
        None => (false, "No se pudo ejecutar git".into()),
    }
}

// ── historial ──
#[derive(Clone, Debug, Default)]
pub struct FileChange { pub kind: String, pub path: String, pub orig: Option<String> }

pub fn history_head(repo: &str, n: usize) -> Vec<Commit> {
    let arg_n = format!("-n{n}");
    let args = ["log", &arg_n, "--format=%h%x1f%an%x1f%ct%x1f%s%x1f%b%x1e", "HEAD"];
    git_str(repo, &args, 20).map(|o| parse_log(&o)).unwrap_or_default()
}

pub fn commit_files(repo: &str, sha: &str) -> Vec<FileChange> {
    let out = git_str(repo, &["diff-tree", "--no-commit-id", "--name-status", "-r", "--root", sha], 10).unwrap_or_default();
    out.lines().filter(|l| !l.is_empty()).map(|line| {
        let mut p = line.split('\t');
        let kind = p.next().unwrap_or("").to_owned();
        let first = p.next().unwrap_or("").to_owned();
        let rest = p.next().map(str::to_owned);
        if kind.starts_with('R') || kind.starts_with('C') {   // renombrar/copiar: orig\tdest
            FileChange { kind: kind.chars().next().unwrap_or('R').to_string(), orig: Some(first), path: rest.unwrap_or_default() }
        } else { FileChange { kind: kind.chars().next().unwrap_or('M').to_string(), path: first, orig: None } }
    }).collect()
}

pub fn commit_diff(repo: &str, sha: &str) -> String {
    const DIFF_MAX: usize = 200_000;
    let d = git_str(repo, &["show", "--format=", sha], 10).unwrap_or_default();
    if d.len() > DIFF_MAX { format!("{}\n…(diff recortado)", d.chars().take(DIFF_MAX).collect::<String>()) } else { d }
}

// ── clonar / crear / añadir repos ──
/// `gh repo clone` `source` en `dest`. `source`: URL, `git@…`, o `owner/repo`. Bloqueante (hilo).
pub fn clone_blocking(source: &str, dest: &str, token: Option<&str>) -> (bool, String) {
    let source = source.trim(); 
    let source_ok = !source.is_empty() && !source.starts_with('-') && !source.chars().any(char::is_whitespace);
    let env: Vec<(&str, &str)> = token.map(|t| vec![("GH_TOKEN", t)]).unwrap_or_default();
    let out = if !source_ok { None } else { crate::util::exec(&["gh", "repo", "clone", source, dest], &env, 120) };
    match out {
        Some((ok, o, e)) => { let m = if e.trim().is_empty() { o } else { e }; (ok, m.trim().lines().last().unwrap_or("").to_owned()) }
        None => (false, "No se pudo ejecutar gh repo clone".into()),
    }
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
    pub fetching: Cell<bool>,
    pub fetched: Cell<Option<f64>>,
    pub syncing: RefCell<HashMap<String, &'static str>>,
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

    /// Segundos hasta el próximo fetch automático (para el pie de la página GitHub).
    pub fn next_fetch(&self) -> i64 {
        (self.last_fetch.get() + FETCH_EVERY - wall()).max(0.0) as i64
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

    pub fn account(&self) -> Option<String> {
        core().cfg.borrow().data["github_account"].as_str().map(str::to_owned)
    }

    /// Proyectos que sigue la cuenta de GitHub elegida (config «account_folders»).
    pub fn account_folders(&self) -> Vec<String> {
        let login = self.account();
        let cfg = core().cfg.borrow();
        login.and_then(|l| cfg.data["account_folders"].get(&l).and_then(Value::as_array).cloned())
            .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }

    fn account_roots(&self) -> Vec<String> {
        self.account_folders().iter().map(|f| expand(f)).collect()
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
        self.fetching.set(fetch);
        if fetch {
            core().changed("git");
        }
        let mut seen: HashSet<String> = self.ignored().into_iter().collect();
        let tokens: HashMap<String, Option<String>> =
            self.repos.borrow().iter().filter(|s| s.error.is_none()).map(|s| (s.path.clone(), core().git_token(s))).collect();
        let roots = self.account_roots();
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
                    let token = tokens.get(r).and_then(Option::as_deref);
                    let _ = git_out(r, &["fetch", "--quiet", "--no-tags", "--prune", "origin"], 25, token, false);
                }
            }
            let out: Vec<Status> = repos.iter().map(|r| {
                let mut s = repo_status(r);
                s.mine = roots.iter().any(|m| r == m || r.starts_with(&format!("{m}/")));
                s
            }).collect();
            crate::util::idle_once(move || core().git.apply(out, fetch));
        });
    }

    fn apply(&'static self, mut repos: Vec<Status>, fetched: bool) {
        self.busy.set(false);
        self.fetching.set(false);
        if fetched {
            self.last_fetch.set(wall());
            self.fetched.set(Some(wall()));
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
        core().git_changed();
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

    // ── operaciones (en un hilo, una por repo) ──
    pub fn op(&'static self, path: &str, kind: &'static str, o: Op, done: impl FnOnce(bool, String) + 'static) {
        if self.syncing.borrow().contains_key(path) {
            return;
        }
        self.syncing.borrow_mut().insert(path.to_owned(), kind);
        core().changed("git");
        let token = self.repos.borrow().iter().find(|s| s.path == path).and_then(|s| core().git_token(s));
        let path = path.to_owned();
        let job_path = path.clone();
        crate::util::spawn_main(
            move || run_op(&job_path, kind, token.as_deref(), &o),
            move |(ok, msg)| {
                core().git.syncing.borrow_mut().remove(&path);
                done(ok, msg);
                core().git.refresh(false);
            });
    }

    /// pull («solo avance rápido») o push.
    pub fn sync(&'static self, path: &str, kind: &'static str, done: impl FnOnce(bool, String) + 'static) {
        self.op(path, kind, Op::default(), done);
    }

    /// Ramas a las que se puede cambiar y rama por defecto del remoto (en un hilo).
    pub fn branches(path: &str, cb: impl FnOnce(Vec<Branch>, Option<String>) + 'static) {
        let path = path.to_owned();
        crate::util::spawn_main(
            move || (list_branches(&path), default_branch(&path)),
            move |(branches, default)| cb(branches, default));
    }

    /// Trabajo git en un hilo (stage/commit/checkout…), una por repo; luego re-escanea.
    pub fn worker(&'static self, repo: &str, kind: &'static str, job: impl FnOnce(String) -> (bool, String) + Send + 'static,
                  done: impl FnOnce(bool, String) + 'static) {
        if self.syncing.borrow().contains_key(repo) { return; }
        self.syncing.borrow_mut().insert(repo.to_owned(), kind); core().changed("git");
        let path = repo.to_owned();
        let job_path = path.clone();
        crate::util::spawn_main(
            move || job(job_path.clone()),
            move |(ok, msg)| {
                core().git.syncing.borrow_mut().remove(&path);
                done(ok, msg); core().git.refresh(false); core().changed("git");
            });
    }

    /// Clona un repo (URL, `owner/repo` o URL ssh) en `dest` y lo añade a las carpetas vigiladas.
    pub fn clone_repo(&'static self, source: &str, dest: &str, done: impl FnOnce(bool, String) + 'static) {
        let dest_exp = expand(dest);
        let source = source.trim().to_owned();
        let login = core().gh_accounts.current();
        let token = core().gh_accounts.token(login.as_deref());
        let dest2 = dest_exp.clone();
        crate::util::spawn_main(
            move || clone_blocking(&source, &dest_exp, token.as_deref()),
            move |(ok, msg)| {
                let msg = if ok {
                    match core().git.add_folder(&dest2) {
                        Ok(()) => msg, Err(e) => format!("Clonado, pero no se pudo vigilar: {e}"),
                    }
                } else { msg };
                done(ok, msg); core().changed("git");
            });
    }

    /// Crea un repo nuevo vacío (`git init`) y lo vigila. Si `publish`, lo publica en GitHub privado con `gh`.
    pub fn create_repo(&'static self, dest: &str, publish: bool, done: impl FnOnce(bool, String) + 'static) {
        let dest_exp = expand(dest);
        let login = core().gh_accounts.current();
        let token = if publish { core().gh_accounts.token(login.as_deref()) } else { None };
        let name = base_name(&dest_exp);
        let dest2 = dest_exp.clone();
        crate::util::spawn_main(
            move || {
                let (mut ok, mut msg) = (true, String::new());
                if let Err(e) = fs::create_dir_all(&dest_exp) { ok = false; msg = e.to_string(); }
                if ok {
                    match crate::util::exec(&["git", "init", "-C", &dest_exp, "-b", "main"], &[("LC_ALL", "C")], 30) {
                        Some((gok, _, gerr)) => { if !gok { ok = false; msg = gerr.trim().to_owned(); } }
                        None => { ok = false; msg = "No se pudo ejecutar git".into(); }
                    }
                }
                if ok && publish {
                    let env: Vec<(&str, &str)> = token.as_deref().map(|t| vec![("GH_TOKEN", t)]).unwrap_or_default();
                    match crate::util::exec(&["gh", "repo", "create", &name, "--source", &dest_exp, "--private", "--remote", "origin"], &env, 60) {
                        Some((pok, _, perr)) => { if !pok { ok = false; msg = perr.trim().lines().last().unwrap_or("").to_owned(); } }
                        None => { ok = false; msg = "No se pudo ejecutar gh".into(); }
                    }
                }
                (ok, msg)
            },
            move |(ok, msg)| {
                let msg = if ok { match core().git.add_folder(&dest2) { Ok(()) => format!("Creado {}", dest2), Err(e) => format!("Creado, pero: {e}") } } else { msg };
                done(ok, msg); core().changed("git");
            });
    }

    /// `gh pr checkout`. La rama de la PR se pide en `num`. Requiere repo sin cambios.
    pub fn checkout_pr(&'static self, repo: &str, num: u32, done: impl FnOnce(bool, String) + 'static) {
        let repo = repo.to_owned();
        if self.syncing.borrow().contains_key(&repo) { return; }
        self.syncing.borrow_mut().insert(repo.clone(), "checkout_pr"); core().changed("git");
        let login = core().gh_accounts.current();
        let token = core().gh_accounts.token(login.as_deref());
        let repo2 = repo.clone();
        let num_s = num.to_string();
        let repo3 = repo.clone();
        let num_s2 = num_s.clone();
        crate::util::spawn_main(
            move || {
                let env: Vec<(&str, &str)> = token.as_deref().map(|t| vec![("GH_TOKEN", t)]).unwrap_or_default();
                if changes(&repo_status(&repo2)) > 0 { (false, BLOCK_SWITCH.to_owned()) } else {
                    match crate::util::exec_in(Some(&repo2), &["gh", "pr", "checkout", &num_s], &env, 90) {
                        Some((ok, o, e)) => { let m = if e.trim().is_empty() { o } else { e }; (ok, m.trim().lines().last().unwrap_or("").to_owned()) }
                        None => (false, "No se pudo ejecutar gh".into()),
                    }
                }
            },
            move |(ok, msg)| {
                core().git.syncing.borrow_mut().remove(&repo3);
                done(ok, if ok { format!("Rama de la PR #{num_s2} pedida") } else { msg });
                core().git.refresh(false);
            });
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

    /// Añade un proyecto (repo o carpeta con repos) a la cuenta elegida; error legible si no.
    pub fn add_account_folder(&'static self, path: &str) -> Result<(), String> {
        let login = self.account().ok_or("Elige primero una cuenta de GitHub")?;
        let p = short(&expand(path));
        if !Path::new(&expand(&p)).is_dir() {
            return Err("No existe esa carpeta".into());
        }
        if self.account_folders().iter().any(|f| expand(f) == expand(&p)) {
            return Err(format!("Ya está en los proyectos de @{login}"));
        }
        if find_repos(&p).is_empty() {
            return Err("No encontré repos git ahí".into());
        }
        {
            let mut c = core().cfg.borrow_mut();
            let folders = c.data["account_folders"].as_object_mut().ok_or("Config inválida")?;
            let list = folders.entry(login).or_insert_with(|| Value::Array(Vec::new()));
            let list = list.as_array_mut().ok_or("Config inválida")?;
            list.push(Value::String(p));
            c.save();
        }
        self.refresh(false);
        Ok(())
    }

    pub fn remove_account_folder(&'static self, folder: &str) {
        let Some(login) = self.account() else { return };
        {
            let mut c = core().cfg.borrow_mut();
            let Some(folders) = c.data["account_folders"].as_object_mut() else { return };
            let Some(list) = folders.get_mut(&login).and_then(Value::as_array_mut) else { return };
            list.retain(|f| f.as_str() != Some(folder));
            if list.is_empty() {
                folders.remove(&login);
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
2 R. N... 100644 100644 100644 a b r.txt\tt.txt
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

    #[test]
    fn slug_de_github() {
        assert_eq!(github_slug("https://github.com/WMBLACKCODE/wmservice-backend.git").as_deref(),
                   Some("WMBLACKCODE/wmservice-backend"));
        assert_eq!(github_slug("git@github.com:owner/repo.git").as_deref(), Some("owner/repo"));
        assert_eq!(github_slug("ssh://git@github.com/owner/repo").as_deref(), Some("owner/repo"));
        assert_eq!(github_slug("https://gitlab.com/owner/repo.git"), None);
        assert_eq!(github_slug("https://github.com/owner/../repo"), None);
        assert_eq!(github_slug("https://github.com/-bad/repo"), None);
        assert_eq!(github_slug(""), None);
    }

    #[test]
    fn parsea_log_y_stashes() {
        let log = "abc\x1fAna\x1f1700000000\x1fArregla el bug\x1fDetalle línea 1\x1e\
def\x1fLuis\x1f1700000100\x1fOtra cosa\x1e";
        let c = parse_log(log);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].sha, "abc");
        assert_eq!(c[0].author, "Ana");
        assert_eq!(c[0].ts, Some(1_700_000_000.0));
        assert_eq!(c[0].subject, "Arregla el bug");
        assert_eq!(c[0].body, "Detalle línea 1");
        assert_eq!(c[1].body, "");

        let st = parse_stashes("stash@{0}\x1fabc\x1fWIP on main: 1234 prueba\x1f1700000000\n\
stash@{1}\x1fdef\x1fOn feat/login: arreglo\x1f1700000100\n");
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].reference, "stash@{0}");
        assert_eq!(st[0].branch.as_deref(), Some("main"));
        assert_eq!(st[0].msg, "1234 prueba");
        assert_eq!(st[1].branch.as_deref(), Some("feat/login"));
        assert_eq!(st[1].ts, Some(1_700_000_100.0));
    }

    #[test]
    fn ramas_locales_y_remotas() {
        let out = "refs/heads/main\x1f100\x1factual\n\
refs/heads/vieja\x1f50\x1fvieja\n\
refs/remotes/origin/main\x1f100\x1factual\n\
refs/remotes/origin/nueva\x1f90\x1fnueva\n\
refs/remotes/origin/HEAD\x1f100\x1fx\n";
        let b = parse_branches(out, "main");
        let names: Vec<(&str, bool)> = b.iter().map(|b| (b.name.as_str(), b.remote)).collect();
        assert_eq!(names, vec![("vieja", false), ("nueva", true)]);
    }

    #[test]
    fn mensaje_de_merge() {
        assert_eq!(parse_merge_msg("Merge branch 'feature' into main\n\n").as_deref(), Some("feature"));
        assert_eq!(parse_merge_msg("Merge remote-tracking branch 'origin/x' into y\n").as_deref(), Some("origin/x"));
        assert_eq!(parse_merge_msg("otra cosa"), None);
    }

    #[test]
    fn ramas_validas() {
        for ok in ["main", "feat/login", "fix-1.2", "a_b/c"] {
            assert!(valid_branch(ok), "{ok}");
        }
        for bad in ["", "-x", "--orphan=x", "a..b", "a b", "a~b", "a^b", "a:b", "a?b", "a*b", "a[b", "a\\b",
                    "x.lock", ".x", "a/.b", "a/", "/a", "a@{b"] {
            assert!(!valid_branch(bad), "{bad}");
        }
    }

    #[test]
    fn url_de_comparacion() {
        assert_eq!(compare_url("o/r", "main", "feat/x"),
                   "https://github.com/o/r/compare/main...feat/x?expand=1");
    }


    #[test]
    fn iso_de_github() {
        assert_eq!(crate::util::iso_ts("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(crate::util::iso_ts("no"), None);
    }
}
