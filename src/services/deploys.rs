//! Despliegues en vivo: los que Railway (u otra plataforma) reporta a GitHub como «deployments».
use crate::core::core;
use crate::services::github::sh_async;
use crate::util::{every, has, iso_ts, safe_web_url, wall};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub const ACTIVE_STATES: &[&str] = &["IN_PROGRESS", "QUEUED", "PENDING", "WAITING"];
pub const DONE_STATES: &[&str] = &["SUCCESS", "FAILURE", "ERROR"];
pub const STUCK_AFTER: f64 = 45.0 * 60.0;   // «en curso» hace más de esto: la plataforma no informó el final
const REPOS_REFRESH: f64 = 1800.0;
const RECENT_KEEP: i64 = 21 * 86400;
const RECENT_MAX: usize = 12;

const REPOS_Q: &str = "query { viewer {
  organizations(first: 10) { nodes { repositories(first: 20, orderBy: {field: PUSHED_AT, direction: DESC}) {
    nodes { nameWithOwner pushedAt isArchived } } } }
  repositories(first: 10, ownerAffiliations: [OWNER], orderBy: {field: PUSHED_AT, direction: DESC}) {
    nodes { nameWithOwner pushedAt isArchived } } } }";

const DEPLOY_FIELDS: &str = "nameWithOwner deployments(last: 4, orderBy: {field: CREATED_AT, direction: ASC}) { nodes {
  id environment createdAt state creator { login } commit { messageHeadline abbreviatedOid }
  latestStatus { state createdAt environmentUrl logUrl } } }";

/// Enlace del despliegue: el log o la web que informó la plataforma si es una URL segura;
/// si no, la lista de despliegues del repo en GitHub.
pub fn deploy_url(log_url: Option<&str>, environment_url: Option<&str>, repo: &str) -> String {
    for url in [log_url, environment_url].into_iter().flatten() {
        if safe_web_url(url) { return url.to_owned(); }
    }
    format!("https://github.com/{repo}/deployments")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deploy {
    pub id: String, pub repo: String, pub name: String, pub env: String, pub project: String, pub state: String,
    pub created: f64, pub changed: f64, pub url: String, pub commit: String, pub by: String,
}

#[derive(Default)]
pub struct Deploys {
    pub items: RefCell<HashMap<String, Deploy>>,   // id → despliegue
    pub repos: RefCell<Vec<String>>,
    repos_t: Cell<f64>,
    pub loading: Cell<bool>, pub updated: Cell<f64>, pub error: RefCell<String>,
    known: RefCell<Option<HashMap<String, Deploy>>>,   // vistos (None = primera carga); guarda el anterior
    next_at: Cell<f64>,
}

impl Deploys {
    pub fn start(&'static self) {
        self.next_at.set(wall() + 6.0);
        every(30_000, || core().deploys.tick());
    }

    fn tick(&'static self) {
        if wall() >= self.next_at.get() && !self.loading.get() { self.refresh(); }
    }

    /// Otra cuenta: olvidar repos y despliegues de la anterior y volver a consultar.
    pub fn reset(&'static self) {
        *self.items.borrow_mut() = HashMap::new();
        *self.repos.borrow_mut() = Vec::new();
        self.repos_t.set(0.0); *self.known.borrow_mut() = None; *self.error.borrow_mut() = String::new();
        core().changed("github"); self.refresh();
    }

    fn env(&self) -> Vec<(String, String)> {
        let acc = &core().gh_accounts;
        acc.env(acc.current().as_deref())
    }

    /// Consulta. `repos` se refresca si hace más de 30 min.
    pub fn refresh(&'static self) {
        if self.loading.get() { return; }
        if !core().feature("deploys") || !has("gh") { self.next_at.set(wall() + 120.0); return; }
        self.loading.set(true); core().changed("github");
        let env = self.env();
        if self.repos.borrow().is_empty() || wall() - self.repos_t.get() > REPOS_REFRESH {
            let argv = vec!["gh".into(), "api".into(), "graphql".into(), "-f".into(), format!("query={REPOS_Q}")];
            sh_async(&argv, &env, move |ok, out, err| core().deploys.got_repos(ok, out, err));
        } else { self.query(); }
    }

    fn got_repos(&'static self, ok: bool, out: String, err: String) {
        let mut found = Vec::new();
        if ok {
            if let Some(v) = serde_json::from_str::<serde_json::Value>(&out).ok().and_then(|v| v.get("data").and_then(|d| d.get("viewer")).cloned()) {
                let mut nodes: Vec<serde_json::Value> = v.get("organizations").and_then(|o| o.get("nodes")).and_then(serde_json::Value::as_array).cloned().unwrap_or_default()
                    .iter().flat_map(|o| o.get("repositories").and_then(|r| r.get("nodes")).and_then(serde_json::Value::as_array).cloned().unwrap_or_default()).collect();
                if let Some(owned) = v.get("repositories").and_then(|r| r.get("nodes")).and_then(serde_json::Value::as_array) { nodes.extend(owned.clone()); }
                let cutoff = wall() - RECENT_KEEP as f64;
                let mut fresh: Vec<(String, f64)> = nodes.iter().filter_map(|n| {
                    let name = n.get("nameWithOwner")?.as_str()?.to_owned();
                    let pushed = n.get("pushedAt").and_then(serde_json::Value::as_str).and_then(iso_ts).unwrap_or(0.0);
                    let archived = n.get("isArchived").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    (!archived && pushed > cutoff).then_some((name, pushed))
                }).collect();
                fresh.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                found = fresh.into_iter().map(|(n, _)| n).take(15).collect();
            } else { eprintln!("deploys repos: json"); }
        }
        if found.is_empty() {   // sin repos: ver como error
            let msg = if err.trim().is_empty() { "sin repos".to_owned() } else { err.chars().take(200).collect() };
            return self.fail(msg);
        }
        *self.repos.borrow_mut() = found; self.repos_t.set(wall());
        self.query();
    }

    fn query(&'static self) {
        let repos = self.repos.borrow().clone();
        let mut parts = Vec::new();
        for (i, full) in repos.iter().enumerate() {
            let Some((owner, name)) = full.split_once('/') else { continue };
            parts.push(format!("r{i}: repository(owner: \"{owner}\", name: \"{name}\") {{ {DEPLOY_FIELDS} }}"));
        }
        if parts.is_empty() { return self.fail("sin repos".into()); }
        let argv = vec!["gh".into(), "api".into(), "graphql".into(), "-f".into(), format!("query=query {{ {} }}", parts.join(" "))];
        let env = self.env();
        sh_async(&argv, &env, move |ok, out, err| core().deploys.done(ok, out, err));
    }

    fn fail(&'static self, err: String) {
        self.loading.set(false); *self.error.borrow_mut() = "No se pudo consultar GitHub".into();
        eprintln!("deploys error: {}", err.trim().chars().take(200).collect::<String>());
        self.next_at.set(wall() + 120.0); core().changed("github");
    }

    fn item(repo: &str, n: &serde_json::Value) -> Deploy {
        let st = n.get("latestStatus").cloned().unwrap_or(serde_json::Value::Null);
        let env_name = n.get("environment").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
        let created = n.get("createdAt").and_then(serde_json::Value::as_str).and_then(iso_ts).unwrap_or(0.0);
        let changed = st.get("createdAt").and_then(serde_json::Value::as_str).and_then(iso_ts).unwrap_or(created);
        let log_url = st.get("logUrl").and_then(serde_json::Value::as_str);
        let env_url = st.get("environmentUrl").and_then(serde_json::Value::as_str);
        let project = if env_name.contains(" / ") { env_name.split(" / ").next().unwrap_or("").to_owned() } else { String::new() };
        let env_short = env_name.rsplit(" / ").next().unwrap_or("").to_owned();
        let commit: String = n.get("commit").and_then(|c| c.get("messageHeadline")).and_then(serde_json::Value::as_str).unwrap_or("").chars().take(80).collect();
        Deploy {
            id: n.get("id").and_then(serde_json::Value::as_str).unwrap_or("").to_owned(),
            repo: repo.to_owned(),
            name: repo.split('/').next_back().unwrap_or(repo).to_owned(),
            env: env_short, project,
            state: st.get("state").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty())
                .or_else(|| n.get("state").and_then(serde_json::Value::as_str)).unwrap_or("PENDING").to_owned(),
            created, changed, url: deploy_url(log_url, env_url, repo), commit,
            by: n.get("creator").and_then(|c| c.get("login")).and_then(serde_json::Value::as_str).unwrap_or("").to_owned(),
        }
    }

    fn done(&'static self, ok: bool, out: String, err: String) {
        if !ok { return self.fail(err); }
        let Some(data) = serde_json::from_str::<serde_json::Value>(&out).ok().and_then(|v| v.get("data").cloned()) else {
            return self.fail("respuesta no válida".into());
        };
        let mut items: HashMap<String, Deploy> = HashMap::new();
        if let Some(repos) = data.as_object() {
            for repo_val in repos.values() {
                let Some(repo_val) = repo_val.as_object() else { continue };
                let repo_name = repo_val.get("nameWithOwner").and_then(serde_json::Value::as_str).unwrap_or("");
                let Some(deployments) = repo_val.get("deployments").and_then(|d| d.get("nodes")).and_then(serde_json::Value::as_array) else { continue };
                for n in deployments {
                    let d = Self::item(repo_name, n);
                    if !d.id.is_empty() { items.insert(d.id.clone(), d); }
                }
            }
        }
        self.apply(items);
    }

    /// Actualiza con despliegues nuevos y avisa de los que terminaron.
    pub fn apply(&'static self, items: HashMap<String, Deploy>) {
        let old_items = self.items.borrow().clone();
        if self.known.borrow().is_some() {
            for (id, d) in &items {
                let old = old_items.get(id);
                let was_active = old.is_some_and(|o| ACTIVE_STATES.contains(&o.state.as_str()));
                let fresh_done = old.is_none() && wall() - d.changed < 600.0;
                if DONE_STATES.contains(&d.state.as_str()) && (was_active || fresh_done) {
                    core().ev_deploy("done", d);
                } else if ACTIVE_STATES.contains(&d.state.as_str()) && old.is_none() {
                    core().ev_deploy("start", d);
                }
            }
        }
        *self.known.borrow_mut() = Some(items.clone());   // marca que ya hubo primera carga
        *self.items.borrow_mut() = items;                 // sustitución completa
        self.loading.set(false); self.updated.set(wall()); *self.error.borrow_mut() = String::new(); core().changed("github");
        self.next_at.set(wall() + if self.active().is_empty() { 90.0 } else { 30.0 });
    }

    pub fn stuck(d: &Deploy) -> bool { ACTIVE_STATES.contains(&d.state.as_str()) && wall() - d.created > STUCK_AFTER }

    pub fn active(&self) -> Vec<Deploy> {
        let mut v: Vec<Deploy> = self.items.borrow().values().filter(|d| ACTIVE_STATES.contains(&d.state.as_str()) && !Self::stuck(d)).cloned().collect();
        v.sort_by(|a, b| a.created.partial_cmp(&b.created).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    pub fn recent(&self, n: Option<usize>) -> Vec<Deploy> {
        let mut v: Vec<Deploy> = self.items.borrow().values().filter(|d| !ACTIVE_STATES.contains(&d.state.as_str()) || Self::stuck(d)).cloned().collect();
        v.sort_by(|a, b| b.changed.partial_cmp(&a.changed).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(n.unwrap_or(RECENT_MAX));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deploy_url_segura() {
        assert_eq!(deploy_url(Some("https://x.com/log"), None, "a/b"), "https://x.com/log");
        assert_eq!(deploy_url(Some("javascript:alert(1)"), Some("https://x.com/app"), "a/b"), "https://x.com/app");
        assert_eq!(deploy_url(Some("file:///etc/passwd"), Some("file:///x"), "a/b"), "https://github.com/a/b/deployments");
        assert_eq!(deploy_url(None, None, "a/b"), "https://github.com/a/b/deployments");
    }

    #[test]
    fn stuck_activo_viejo() {
        let d = Deploy { state: "IN_PROGRESS".into(), created: wall() - STUCK_AFTER - 1.0, ..Default::default() };
        assert!(Deploys::stuck(&d));
        let fresh = Deploy { state: "IN_PROGRESS".into(), created: wall() - 60.0, ..Default::default() };
        assert!(!Deploys::stuck(&fresh));
        let done = Deploy { state: "SUCCESS".into(), created: wall() - STUCK_AFTER - 1.0, ..Default::default() };
        assert!(!Deploys::stuck(&done));
    }
}
