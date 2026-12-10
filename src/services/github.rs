//! Pull requests de GitHub con la herramienta `gh`, por cuenta (espejo de services/github.py).
use crate::core::core;
use crate::services::ghaccounts::valid_login;
use crate::util::{ago_long, has, iso_ts, wall};
use gtk::glib;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const EVERY_MS: u64 = 5 * 60 * 1000;

const KINDS: &[(&str, &str)] = &[
    ("PullRequest", "PR"), ("Issue", "Issue"), ("Commit", "Commit"), ("Release", "Release"),
    ("Discussion", "Discusión"), ("CheckSuite", "CI"), ("WorkflowRun", "CI"),
];
const REASONS: &[(&str, &str)] = &[
    ("review_requested", "te piden revisión"), ("mention", "te mencionaron"), ("team_mention", "mencionan a tu equipo"),
    ("assign", "te asignaron"), ("author", "novedad en lo tuyo"), ("comment", "nuevo comentario"),
    ("state_change", "cambió de estado"), ("ci_activity", "actividad de CI"), ("subscribed", "repo que sigues"),
    ("manual", "hilo que sigues"), ("security_alert", "alerta de seguridad"), ("invitation", "invitación"),
];

pub fn kind_label(kind: &str) -> String {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, v)| (*v).to_owned()).unwrap_or_else(|| kind.to_owned())
}

pub fn reason_label(reason: &str) -> String {
    REASONS.iter().find(|(k, _)| *k == reason).map(|(_, v)| (*v).to_owned()).unwrap_or_else(|| reason.to_owned())
}

/// URL de la web a partir de la URL de la API de una notificación (las PR usan /pull/, no /pulls/).
pub fn html_url(api_url: &str, repo: &str) -> String {
    const PREFIX: &str = "https://api.github.com/repos/";
    let Some(rest) = api_url.strip_prefix(PREFIX) else {
        return if repo.is_empty() { "https://github.com/notifications".into() } else { format!("https://github.com/{repo}") };
    };
    let mut parts: Vec<&str> = rest.split('/').collect();
    if parts.len() >= 4 && parts[2] == "pulls" {
        parts[2] = "pull";
    } else if parts.len() >= 4 && parts[2] == "commits" {
        parts[2] = "commit";
    } else if parts.len() >= 4 && parts[2] == "releases" {
        return format!("https://github.com/{}/{}/releases", parts[0], parts[1]);
    }
    format!("https://github.com/{}", parts.join("/"))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboxItem {
    pub key: String,
    pub title: String,
    pub repo: String,
    pub kind: String,
    pub reason: String,
    pub url: String,
    pub updated: Option<f64>,
}

pub fn inbox_item(raw: &Value) -> InboxItem {
    let subj = raw.get("subject").cloned().unwrap_or(Value::Null);
    let repo = raw.get("repository").and_then(|r| r.get("full_name")).and_then(Value::as_str).unwrap_or("").to_owned();
    let id = raw.get("id").map(|v| match v { Value::String(s) => s.clone(), other => other.to_string() }).unwrap_or_default();
    let updated_at = raw.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let title = subj.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or("(sin título)").to_owned();
    let subj_url = subj.get("url").and_then(Value::as_str).unwrap_or("");
    InboxItem {
        key: format!("{id}@{updated_at}"),
        title,
        repo: repo.clone(),
        kind: kind_label(subj.get("type").and_then(Value::as_str).unwrap_or("")),
        reason: reason_label(raw.get("reason").and_then(Value::as_str).unwrap_or("")),
        url: html_url(subj_url, &repo),
        updated: iso_ts(updated_at),
    }
}

pub const PR_VIEW: &str = "number,title,body,author,url,state,isDraft,additions,deletions,changedFiles,baseRefName,\
headRefName,mergeable,reviewDecision,statusCheckRollup,commits,createdAt";

/// Método de fusión permitido por el repo: merge, si no squash, si no rebase.
#[derive(Clone, Copy, Default)]
pub struct MergeInfo { pub merge: bool, pub squash: bool, pub rebase: bool }

pub fn merge_flag(repo_info: Option<&MergeInfo>) -> &'static str {
    let info = repo_info.copied().unwrap_or(MergeInfo { merge: true, ..Default::default() });
    if info.merge { "--merge" } else if info.squash { "--squash" } else if info.rebase { "--rebase" } else { "--merge" }
}

/// statusCheckRollup de `gh pr view` → SUCCESS / FAILURE / PENDING / None.
pub fn ci_state(rollup: Option<&Vec<Value>>) -> Option<String> {
    let mut states: HashSet<String> = HashSet::new();
    for c in rollup? {
        let st = c.get("conclusion").and_then(Value::as_str)
            .or_else(|| c.get("state").and_then(Value::as_str))
            .or_else(|| c.get("status").and_then(Value::as_str)).unwrap_or("").to_uppercase();
        states.insert(st);
    }
    if states.is_empty() { return None; }
    if states.iter().any(|s| matches!(s.as_str(), "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED")) {
        return Some("FAILURE".into());
    }
    if states.iter().any(|s| matches!(s.as_str(), "PENDING" | "IN_PROGRESS" | "QUEUED" | "EXPECTED" | "WAITING" | "")) {
        return Some("PENDING".into());
    }
    Some("SUCCESS".into())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pr {
    pub id: String, pub num: u32, pub title: String, pub url: String, pub repo: String, pub author: String,
    pub draft: bool, pub updated: Option<f64>, pub merged: Option<f64>, pub review: Option<String>, pub ci: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PrCommit { pub oid: String, pub message_headline: String, pub committed_date: String, pub authors: Vec<String> }

#[derive(Clone, Debug, Default)]
pub struct PrDetail {
    pub number: u32, pub title: String, pub body: String, pub author: String, pub url: String, pub state: String,
    pub draft: bool, pub additions: u32, pub deletions: u32, pub changed_files: u32, pub base: String, pub head: String,
    pub mergeable: String, pub created: String, pub ci: Option<String>, pub commits: Vec<PrCommit>,
}

fn pr_from_node(node: &Value) -> Option<Pr> {
    let first = node.get("commits").and_then(|c| c.get("nodes")).and_then(Value::as_array).and_then(|c| c.first());
    let roll_state = first.and_then(|c| c.get("commit")).and_then(|c| c.get("statusCheckRollup"))
        .and_then(|r| r.get("state")).and_then(Value::as_str).map(str::to_owned);
    Some(Pr {
        id: node.get("id")?.as_str()?.to_owned(),
        num: node.get("number")?.as_u64()? as u32,
        title: node.get("title").and_then(Value::as_str).unwrap_or("").to_owned(),
        url: node.get("url").and_then(Value::as_str).unwrap_or("").to_owned(),
        repo: node.get("repository").and_then(|r| r.get("nameWithOwner")).and_then(Value::as_str).unwrap_or("").to_owned(),
        author: node.get("author").and_then(|a| a.get("login")).and_then(Value::as_str).unwrap_or("").to_owned(),
        draft: node.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        updated: node.get("updatedAt").and_then(Value::as_str).and_then(iso_ts),
        merged: node.get("mergedAt").and_then(Value::as_str).and_then(iso_ts),
        review: node.get("reviewDecision").and_then(Value::as_str).map(str::to_owned),
        ci: roll_state,
    })
}

const FIELDS: &str = "... on PullRequest { id number title url isDraft updatedAt mergedAt reviewDecision \
    repository { nameWithOwner } author { login } \
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }";

pub struct GitHub {
    pub login: Option<String>,
    pub state: &'static str,   // loading | ok | noauth | nogh | error
    pub error: String,
    pub review: Vec<Pr>, pub mine: Vec<Pr>, pub merged: Vec<Pr>, pub theirs: Vec<Pr>, pub inbox: Vec<InboxItem>,
    pub access: HashMap<String, Option<bool>>,   // slug → acceso+push; None = sin acceso; ausente = sin comprobar
    pub repo_info: HashMap<String, MergeInfo>,
    pub updated: f64, pub loading: bool, pub recheck: bool,
    known: Option<HashSet<String>>,                       // ids de revisión pedida ya vistas
    prev: HashMap<String, (Option<String>, Option<String>)>,   // id → (ci, review)
    merged_seen: Option<HashSet<String>>,
    seen: Option<HashSet<String>>,                        // claves de bandeja ya avisadas
    theirs_seen: Option<HashSet<String>>,
    alerted: HashSet<String>,                             // URLs ya avisadas
}

impl GitHub {
    pub fn new(login: Option<String>) -> Self {
        Self { login, state: "loading", error: String::new(), review: vec![], mine: vec![], merged: vec![], theirs: vec![],
               inbox: vec![], access: HashMap::new(), repo_info: HashMap::new(), updated: 0.0, loading: false, recheck: false,
               known: None, prev: HashMap::new(), merged_seen: None, seen: None, theirs_seen: None, alerted: HashSet::new() }
    }

    pub fn my_repos(&self, slugs: &[String]) -> Vec<String> { my_repos(slugs, &self.access) }
    pub fn unchecked(&self, slugs: &[String]) -> Vec<String> { unchecked(slugs, &self.access) }
    pub fn has_access(&self, slug: &str) -> bool { self.access.get(slug).is_some_and(|x| x.is_some()) }
    pub fn can_push(&self, slug: &str) -> bool { self.access.get(slug).is_some_and(|x| *x == Some(true)) }
}

pub fn my_repos(slugs: &[String], access: &HashMap<String, Option<bool>>) -> Vec<String> {
    let mut v: Vec<String> = slugs.iter().filter(|s| !s.is_empty() && access.get(*s).is_some_and(|x| x.is_some())).cloned().collect();
    v.sort(); v.dedup(); v
}

pub fn unchecked(slugs: &[String], access: &HashMap<String, Option<bool>>) -> Vec<String> {
    slugs.iter().filter(|s| !s.is_empty() && !access.contains_key(*s)).cloned().collect()
}

// ── ejecución ──
fn sh_capture(argv: &[String], env: &[(String, String)], secs: u64) -> (bool, String, String) {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let env_refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    crate::util::exec(&refs, &env_refs, secs).map_or((false, String::new(), String::new()), |(ok, o, e)| (ok, o, e))
}

fn err_tail(err: &str, fallback: &str) -> String { err.trim().lines().last().unwrap_or(fallback).to_owned() }

fn noauth_from(err: &str) -> bool {
    let low = err.to_lowercase();
    ["auth login", "not logged", "authentication", "401"].iter().any(|k| low.contains(k))
}

/// Lanza `argv` sin bloquear con `GH_TOKEN`/`LC_ALL`; cb(ok, stdout, stderr) en el hilo de GTK.
pub fn sh_async(argv: &[String], env: &[(String, String)], cb: impl FnOnce(bool, String, String) + 'static) {
    let launcher = gtk::gio::SubprocessLauncher::new(gtk::gio::SubprocessFlags::STDOUT_PIPE | gtk::gio::SubprocessFlags::STDERR_PIPE);
    launcher.setenv("LC_ALL", "C", true);
    for (k, v) in env { launcher.setenv(k, v, true); }
    let args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    match launcher.spawn(&args) {
        Err(e) => cb(false, String::new(), e.to_string()),
        Ok(p) => {
            let p2 = p.clone();
            p.communicate_utf8_async(None::<String>, None::<&gtk::gio::Cancellable>, move |r| match r {
                Ok((o, e)) => cb(p2.is_successful(), o.map(|g| g.to_string()).unwrap_or_default(), e.map(|g| g.to_string()).unwrap_or_default()),
                Err(e) => cb(false, String::new(), e.to_string()),
            });
        }
    }
}

pub struct RefreshInput {
    pub login: String, pub env: Vec<(String, String)>, pub slugs: Vec<String>,
    pub access: HashMap<String, Option<bool>>, pub repo_info: HashMap<String, MergeInfo>,
}

pub struct RefreshOut {
    pub ok: bool, pub noauth: bool, pub error: String,
    pub mine: Vec<Pr>, pub review: Vec<Pr>, pub merged: Vec<Pr>, pub theirs: Vec<Pr>, pub inbox: Option<Vec<InboxItem>>,
    pub access: HashMap<String, Option<bool>>, pub repo_info: HashMap<String, MergeInfo>,
}

fn check_access(input: &RefreshInput, access: &mut HashMap<String, Option<bool>>, repo_info: &mut HashMap<String, MergeInfo>) {
    let mut todo: Vec<String> = input.slugs.iter().filter(|s| !s.is_empty() && !access.contains_key(*s)).cloned().collect();
    todo.sort(); todo.dedup();
    if todo.is_empty() { return; }
    let mut parts = Vec::new();
    for (i, slug) in todo.iter().enumerate() {
        let Some((owner, name)) = slug.split_once('/') else { continue };
        parts.push(format!(
            "r{i}: repository(owner: \"{owner}\", name: \"{name}\") {{ viewerPermission mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed }}"));
    }
    if parts.is_empty() { return; }
    let argv = vec!["gh".into(), "api".into(), "graphql".into(), "-f".into(), format!("query=query {{ {} }}", parts.join(" "))];
    let (ok, out, err) = sh_capture(&argv, &input.env, 30);
    let data = serde_json::from_str::<Value>(&out).ok().and_then(|v| v.get("data").cloned()).unwrap_or(Value::Null);
    if !ok && data.is_null() {
        eprintln!("github access: {}", err.trim().chars().take(200).collect::<String>());
        return;
    }
    for (i, slug) in todo.iter().enumerate() {
        let r = data.get(format!("r{i}"));
        let perm = r.and_then(|r| r.get("viewerPermission")).and_then(Value::as_str);
        let push = perm.is_some_and(|p| matches!(p, "ADMIN" | "MAINTAIN" | "WRITE"));
        access.insert(slug.clone(), if perm.is_some() { Some(push) } else { None });
        if let Some(r) = r {
            repo_info.insert(slug.clone(), MergeInfo {
                merge: r.get("mergeCommitAllowed").and_then(Value::as_bool).unwrap_or(true),
                squash: r.get("squashMergeAllowed").and_then(Value::as_bool).unwrap_or(false),
                rebase: r.get("rebaseMergeAllowed").and_then(Value::as_bool).unwrap_or(false),
            });
        }
    }
}

fn query_prs(input: &RefreshInput, access: &HashMap<String, Option<bool>>, mut out: RefreshOut) -> RefreshOut {
    if !valid_login(&input.login) { out.ok = false; out.error = "La cuenta de gh tiene un nombre no válido".into(); return out; }
    let login = &input.login;
    let mine_slugs = my_repos(&input.slugs, access);
    let theirs = if mine_slugs.is_empty() { String::new() } else {
        let repo_terms = mine_slugs.iter().map(|r| format!("repo:{r}")).collect::<Vec<_>>().join(" ");
        format!("theirs: search(query: \"is:pr is:open archived:false -author:{login} {repo_terms}\", type: ISSUE, first: 25) {{ nodes {{ {FIELDS} }} }} ")
    };
    let week_ago = glib::DateTime::from_unix_local((wall() - 7.0 * 86400.0) as i64).ok()
        .and_then(|d| d.format("%Y-%m-%d").ok()).unwrap_or_default();
    let q = format!(
        "query {{ {theirs}mine: search(query: \"is:pr is:open archived:false author:{login}\", type: ISSUE, first: 25) {{ nodes {{ {FIELDS} }} }} \
         review: search(query: \"is:pr is:open archived:false review-requested:{login}\", type: ISSUE, first: 25) {{ nodes {{ {FIELDS} }} }} \
         merged: search(query: \"is:pr is:merged author:{login} merged:>={week_ago}\", type: ISSUE, first: 10) {{ nodes {{ {FIELDS} }} }} }}");
    let argv = vec!["gh".into(), "api".into(), "graphql".into(), "-f".into(), format!("query={q}")];
    let (ok, stdout, err) = sh_capture(&argv, &input.env, 30);
    if !ok {
        out.ok = false; out.noauth = noauth_from(&err);
        out.error = "No se pudo consultar GitHub (¿sin conexión?)".into();
        eprintln!("github error: {}", err.trim().chars().take(200).collect::<String>());
        return out;
    }
    let Some(data) = serde_json::from_str::<Value>(&stdout).ok().and_then(|v| v.get("data").cloned()) else {
        out.ok = false; out.error = "No se pudo consultar GitHub (¿sin conexión?)".into(); return out;
    };
    let list = |key: &str| data.get(key).and_then(|k| k.get("nodes")).and_then(Value::as_array).cloned().unwrap_or_default();
    let parse = |key: &str| list(key).iter().filter(|n| !n.is_null()).filter_map(pr_from_node).collect::<Vec<Pr>>();
    let mut mine = parse("mine");
    let mut review = parse("review");
    let mut merged = parse("merged");
    let review_ids: HashSet<String> = review.iter().map(|p| p.id.clone()).collect();
    let mut theirs_list = parse("theirs");
    theirs_list.retain(|p| !review_ids.contains(&p.id));
    let desc = |a: Option<f64>, b: Option<f64>| b.unwrap_or(0.0).partial_cmp(&a.unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal);
    mine.sort_by(|a, b| desc(a.updated, b.updated));
    review.sort_by(|a, b| desc(a.updated, b.updated));
    merged.sort_by(|a, b| desc(a.merged, b.merged));
    theirs_list.sort_by(|a, b| desc(a.updated, b.updated));
    out.ok = true; out.mine = mine; out.review = review; out.merged = merged; out.theirs = theirs_list;
    let (nok, nout, nerr) = sh_capture(&["gh".into(), "api".into(), "notifications?per_page=30".into()], &input.env, 30);
    if !nok {
        eprintln!("github inbox error: {}", nerr.trim().chars().take(200).collect::<String>());
    } else if let Ok(raw) = serde_json::from_str::<Vec<Value>>(&nout) {
        let mut items: Vec<InboxItem> = raw.iter().filter(|r| r.get("unread").and_then(Value::as_bool).unwrap_or(true)).map(inbox_item).collect();
        items.sort_by(|a, b| b.updated.unwrap_or(0.0).partial_cmp(&a.updated.unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal));
        out.inbox = Some(items);
    } else { eprintln!("github inbox error: json"); }
    out
}

pub fn run_refresh(input: RefreshInput) -> RefreshOut {
    let mut out = RefreshOut { ok: false, noauth: false, error: String::new(), mine: vec![], review: vec![], merged: vec![],
                               theirs: vec![], inbox: None, access: input.access.clone(), repo_info: input.repo_info.clone() };
    check_access(&input, &mut out.access, &mut out.repo_info);
    let access = out.access.clone();   // `query_prs` recibe una foto; `out` sigue intacto
    query_prs(&input, &access, out)
}

fn fire(login: &str, kind: &str, p: &Pr) { core().ev_github(login, kind, p); }

pub enum InboxPayload { Item(InboxItem), Summary { count: usize, items: Vec<InboxItem> } }

/// GitHub::refresh — lanza la consulta en un hilo y aplica el resultado.
pub fn refresh(rc: &Rc<RefCell<GitHub>>) {
    {
        let mut g = rc.borrow_mut();
        if g.loading || !core().feature("github") { return; }
        if !has("gh") { g.state = "nogh"; g.loading = false; core().changed("github"); return; }
        g.loading = true; core().changed("github");
    }
    let login_hint = rc.borrow().login.clone();
    let slugs: Vec<String> = core().git.repos().iter().filter(|s| s.error.is_none()).filter_map(|s| s.slug.clone()).collect();
    let acc_login = login_hint.clone().or_else(|| core().gh_accounts.current());
    let env = core().gh_accounts.env(acc_login.as_deref());
    let access = rc.borrow().access.clone();
    let repo_info = rc.borrow().repo_info.clone();
    let key = core().gh_accounts.current().unwrap_or_default();
    crate::util::spawn_main(
        move || fetch(login_hint, env, slugs, access, repo_info),
        move |(login, out)| apply_key(key, login, out));
}

/// Hilo auxiliar: login + consultas; nunca toca `core()`.
fn fetch(login_hint: Option<String>, env: Vec<(String, String)>, slugs: Vec<String>,
         access: HashMap<String, Option<bool>>, repo_info: HashMap<String, MergeInfo>) -> (String, RefreshOut) {
    let login = match login_hint {
        Some(l) if valid_login(&l) => l,
        _ => {
            let (ok, out, err) = sh_capture(&["gh".into(), "api".into(), "user".into(), "--jq".into(), ".login".into()], &env, 30);
            if !ok {
                let noauth = noauth_from(&err);
                eprintln!("github error: {}", err.trim().chars().take(200).collect::<String>());
                return (String::new(), RefreshOut { ok: false, noauth, error: String::new(), mine: vec![], review: vec![],
                    merged: vec![], theirs: vec![], inbox: None, access, repo_info });
            }
            out.trim().to_owned()
        }
    };
    let out = run_refresh(RefreshInput { login: login.clone(), env, slugs, access, repo_info });
    (login, out)
}

fn apply_key(key: String, login: String, out: RefreshOut) {
    let rc = core().gh_services.borrow().get(&key).cloned();
    if let Some(rc) = rc { apply(rc, login, out); }
    else {   // servicio ya no está (cambio de cuenta): aplica a la cuenta actual si coincide
        if let Some(rc) = core().gh_services.borrow().get(&core().gh_accounts.current().unwrap_or_default()).cloned() { apply(rc, login, out); }
    }
}

fn apply(rc: Rc<RefCell<GitHub>>, login: String, out: RefreshOut) {
    let mut g = rc.borrow_mut();
    if !out.ok {
        g.loading = false;
        if out.noauth { g.state = "noauth"; g.login = None; } else { g.state = "error"; g.error = out.error; }
        core().changed("github"); return;
    }
    // primero CI y revisiones de mis PR; al final las revisiones pedidas, que son lo más importante
    for p in &out.mine {
        if let Some(old) = g.prev.get(&p.id).cloned() {
            if old.0.as_deref().is_some_and(|c| matches!(c, "PENDING" | "EXPECTED"))
                && p.ci.as_deref().is_some_and(|c| matches!(c, "SUCCESS" | "FAILURE" | "ERROR")) {
                fire(&login, "ci", p);
            }
            if p.review != old.1 && p.review.as_deref().is_some_and(|r| matches!(r, "APPROVED" | "CHANGES_REQUESTED")) {
                fire(&login, "decision", p);
            }
        }
    }
    g.prev = out.mine.iter().map(|p| (p.id.clone(), (p.ci.clone(), p.review.clone()))).collect();
    let merged_ids: HashSet<String> = out.merged.iter().map(|p| p.id.clone()).collect();
    if let Some(known) = &g.merged_seen {
        for p in &out.merged { if !known.contains(&p.id) { fire(&login, "merged", p); } }
    }
    g.merged_seen = Some(merged_ids);
    let theirs_ids: HashSet<String> = out.theirs.iter().map(|p| p.id.clone()).collect();
    if let Some(known) = &g.theirs_seen {
        let known = known.clone();
        for p in out.theirs.iter().rev() {   // la más reciente queda arriba
            if !known.contains(&p.id) && !g.alerted.contains(&p.url) && !p.url.is_empty() {
                g.alerted.insert(p.url.clone()); fire(&login, "new_pr", p);
            }
        }
    }
    g.theirs_seen = Some(theirs_ids);
    let review_ids: HashSet<String> = out.review.iter().map(|p| p.id.clone()).collect();
    if let Some(known) = &g.known { let known = known.clone(); for p in &out.review { if !known.contains(&p.id) { fire(&login, "review", p); } } }
    g.known = Some(review_ids);

    if let Some(items) = out.inbox {
        let keys: HashSet<String> = items.iter().map(|i| i.key.clone()).collect();
        if g.seen.is_none() {   // al arrancar: un resumen, no una alerta por cada una
            if !items.is_empty() { core().ev_github_inbox(&login, "inbox_summary", InboxPayload::Summary { count: items.len(), items: items.clone() }); }
        } else {
            let known = g.seen.clone().unwrap_or_default();
            let new: Vec<InboxItem> = items.iter().filter(|i| !known.contains(&i.key)).cloned().collect();
            if new.len() > 5 {   // muchas de golpe: un resumen
                core().ev_github_inbox(&login, "inbox_summary", InboxPayload::Summary { count: new.len(), items: new });
            } else {
                for i in new.iter().rev().cloned() {
                    g.alerted.insert(i.url.clone());
                    core().ev_github_inbox(&login, "inbox", InboxPayload::Item(i));
                }
            }
        }
        g.seen = Some(g.seen.clone().unwrap_or_default().union(&keys).cloned().collect());
        g.inbox = items;
    }

    g.mine = out.mine; g.review = out.review; g.merged = out.merged; g.theirs = out.theirs;
    g.access = out.access; g.repo_info = out.repo_info;
    g.login = Some(login); g.state = "ok"; g.error = String::new(); g.loading = false; g.updated = wall();
    let recheck = g.recheck; g.recheck = false;
    drop(g); core().changed("github");
    if recheck { refresh(&rc); }   // repos nuevos mientras consultaba
}

// ── una PR: detalle y acciones (como esta cuenta) ──
pub fn pr_detail(rc: &Rc<RefCell<GitHub>>, p: &Pr, cb: impl FnOnce(Option<PrDetail>, String) + 'static) {
    let login = rc.borrow().login.clone().or_else(|| core().gh_accounts.current());
    let env = core().gh_accounts.env(login.as_deref());
    let argv = vec!["gh".into(), "pr".into(), "view".into(), p.num.to_string(), "-R".into(), p.repo.clone(),
                    "--json".into(), PR_VIEW.into()];
    sh_async(&argv, &env, move |ok, out, err| {
        if !ok { cb(None, err_tail(&err, "No se pudo abrir la PR")); return; }
        let Ok(d) = serde_json::from_str::<Value>(&out) else { cb(None, "respuesta no válida".into()); return; };
        let mut commits = Vec::new();
        if let Some(list) = d.get("commits").and_then(Value::as_array) {
            for cm in list {
                let mut authors: Vec<String> = cm.get("authors").and_then(Value::as_array).map(|a| a.iter()
                    .map(|x| x.get("login").and_then(Value::as_str).filter(|s| !s.is_empty())
                        .or_else(|| x.get("name").and_then(Value::as_str)).unwrap_or("").to_owned())
                    .filter(|s| !s.is_empty()).collect()).unwrap_or_default();
                if authors.is_empty() { if let Some(s) = cm.get("authors").and_then(Value::as_str).filter(|s| !s.is_empty()) { authors.push(s.to_owned()); } }
                commits.push(PrCommit {
                    oid: cm.get("oid").and_then(Value::as_str).unwrap_or("").to_owned(),
                    message_headline: cm.get("messageHeadline").and_then(Value::as_str).unwrap_or("").to_owned(),
                    committed_date: cm.get("committedDate").and_then(Value::as_str).unwrap_or("").to_owned(),
                    authors,
                });
            }
        }
        let detail = PrDetail {
            number: d.get("number").and_then(Value::as_u64).unwrap_or(0) as u32,
            title: d.get("title").and_then(Value::as_str).unwrap_or("").to_owned(),
            body: d.get("body").and_then(Value::as_str).unwrap_or("").to_owned(),
            author: d.get("author").and_then(|a| a.get("login")).and_then(Value::as_str).unwrap_or("").to_owned(),
            url: d.get("url").and_then(Value::as_str).unwrap_or("").to_owned(),
            state: d.get("state").and_then(Value::as_str).unwrap_or("").to_owned(),
            draft: d.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
            additions: d.get("additions").and_then(Value::as_u64).unwrap_or(0) as u32,
            deletions: d.get("deletions").and_then(Value::as_u64).unwrap_or(0) as u32,
            changed_files: d.get("changedFiles").and_then(Value::as_u64).unwrap_or(0) as u32,
            base: d.get("baseRefName").and_then(Value::as_str).unwrap_or("").to_owned(),
            head: d.get("headRefName").and_then(Value::as_str).unwrap_or("").to_owned(),
            mergeable: d.get("mergeable").and_then(Value::as_str).unwrap_or("").to_owned(),
            created: d.get("createdAt").and_then(Value::as_str).unwrap_or("").to_owned(),
            ci: ci_state(d.get("statusCheckRollup").and_then(Value::as_array)),
            commits,
        };
        cb(Some(detail), String::new());
    });
}

pub fn pr_action(rc: &Rc<RefCell<GitHub>>, p: &Pr, action: &'static str, body: String, cb: impl FnOnce(bool, String) + 'static) {
    let n = p.num.to_string(); let repo = p.repo.clone();
    let login = rc.borrow().login.clone().or_else(|| core().gh_accounts.current());
    let env = core().gh_accounts.env(login.as_deref());
    let mut argv: Vec<String> = vec!["gh".into()];
    match action {
        "approve" => {
            argv.extend(["pr".into(), "review".into(), n, "-R".into(), repo, "--approve".into()]);
            if !body.is_empty() { argv.extend(["-b".into(), body]); }
        }
        "changes" => argv.extend(["pr".into(), "review".into(), n, "-R".into(), repo, "--request-changes".into(),
                                  "-b".into(), if body.is_empty() { "Pido cambios".into() } else { body }]),
        "merge" => {
            let flag = { let g = rc.borrow(); merge_flag(g.repo_info.get(&p.repo)).to_owned() };
            argv.extend(["pr".into(), "merge".into(), n, "-R".into(), repo, flag]);
        }
        "close" => {
            argv.extend(["pr".into(), "close".into(), n, "-R".into(), repo]);
            if !body.is_empty() { argv.extend(["-c".into(), body]); }
        }
        _ => { cb(false, "Acción desconocida".into()); return; }
    }
    let done_msg = match action { "approve" => "Aprobada", "changes" => "Cambios pedidos", "merge" => "Fusionada", _ => "Cerrada" };
    let rc2 = rc.clone();
    sh_async(&argv, &env, move |ok, _out, err| {
        let msg = if ok { done_msg.to_owned() } else { err_tail(&err, "Falló") };
        cb(ok, msg); if ok { refresh(&rc2); }
    });
}

/// Texto secundario y color de una PR.
pub fn describe(p: &Pr, mine: bool) -> (String, Option<&'static str>) {
    let mut bits = vec![format!("{}#{}", p.repo, p.num)];
    if let Some(merged) = p.merged { bits.push(format!("fusionada {}", ago_long(merged))); return (bits.join(" · "), None); }
    if !mine && !p.author.is_empty() { bits.push(p.author.clone()); }
    if p.draft { bits.push("Borrador".into()); }
    match p.ci.as_deref() {
        Some("SUCCESS") => bits.push("✓ CI".into()), Some("FAILURE") | Some("ERROR") => bits.push("✗ CI".into()),
        Some("PENDING") | Some("EXPECTED") => bits.push("● CI en curso".into()), _ => {}
    }
    if mine {
        match p.review.as_deref() {
            Some("APPROVED") => bits.push("Aprobada".into()), Some("CHANGES_REQUESTED") => bits.push("Cambios pedidos".into()),
            Some("REVIEW_REQUIRED") => bits.push("Falta revisión".into()), _ => {}
        }
    }
    bits.push(ago_long(p.updated.unwrap_or(0.0)));
    let accent = if p.ci.as_deref().is_some_and(|c| matches!(c, "FAILURE" | "ERROR")) { Some("red") }
        else if p.review.as_deref() == Some("CHANGES_REQUESTED") { Some("orange") }
        else if mine && p.review.as_deref() == Some("APPROVED") && p.ci.as_deref().is_none_or(|c| c == "SUCCESS") { Some("green") }
        else { None };
    (bits.join(" · "), accent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn html_url_convierte_api_a_web() {
        assert_eq!(html_url("https://api.github.com/repos/a/b/pulls/1", "a/b"), "https://github.com/a/b/pull/1");
        assert_eq!(html_url("https://api.github.com/repos/a/b/commits/abc", "a/b"), "https://github.com/a/b/commit/abc");
        assert_eq!(html_url("https://api.github.com/repos/a/b/releases/1", "a/b"), "https://github.com/a/b/releases");
        assert_eq!(html_url("", "a/b"), "https://github.com/a/b");
        assert_eq!(html_url("", ""), "https://github.com/notifications");
    }

    #[test]
    fn inbox_item_mapea() {
        let raw = json!({"id": "5", "updated_at": "2026-12-01T10:00:00Z", "reason": "review_requested", "unread": true,
            "subject": {"title": "Fix", "type": "PullRequest", "url": "https://api.github.com/repos/a/b/pulls/2"},
            "repository": {"full_name": "a/b"}});
        let i = inbox_item(&raw);
        assert_eq!(i.key, "5@2026-12-01T10:00:00Z");
        assert_eq!(i.kind, "PR");
        assert_eq!(i.reason, "te piden revisión");
        assert_eq!(i.url, "https://github.com/a/b/pull/2");
        assert_eq!(i.repo, "a/b");
        assert!(i.updated.is_some());
    }

    #[test]
    fn ci_state_combina() {
        assert_eq!(ci_state(None), None);
        assert_eq!(ci_state(Some(&vec![])), None);
        assert_eq!(ci_state(Some(&vec![json!({"conclusion":"SUCCESS"}), json!({"state":"SUCCESS"})])).as_deref(), Some("SUCCESS"));
        assert_eq!(ci_state(Some(&vec![json!({"conclusion":"SUCCESS"}), json!({"conclusion":"FAILURE"})])).as_deref(), Some("FAILURE"));
        assert_eq!(ci_state(Some(&vec![json!({"state":"PENDING"}), json!({"conclusion":"SUCCESS"})])).as_deref(), Some("PENDING"));
    }

    #[test]
    fn merge_flag_elige_metodo() {
        assert_eq!(merge_flag(None), "--merge");
        assert_eq!(merge_flag(Some(&MergeInfo { merge: true, ..Default::default() })), "--merge");
        assert_eq!(merge_flag(Some(&MergeInfo { squash: true, ..Default::default() })), "--squash");
        assert_eq!(merge_flag(Some(&MergeInfo { rebase: true, ..Default::default() })), "--rebase");
        assert_eq!(merge_flag(Some(&MergeInfo::default())), "--merge");
    }

    #[test]
    fn describe_marca_ci_y_revision() {
        let p = Pr { repo: "a/b".into(), num: 3, title: "t".into(), author: "x".into(), ci: Some("FAILURE".into()),
                     review: Some("CHANGES_REQUESTED".into()), updated: Some(wall() - 120.0), ..Default::default() };
        let (sub, accent) = describe(&p, true);
        assert!(sub.contains("a/b#3") && sub.contains("✗ CI") && sub.contains("Cambios pedidos"));
        assert_eq!(accent, Some("red"));
    }
}
