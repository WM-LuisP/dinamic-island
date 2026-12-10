// Pestaña </>: panel de desarrollo estilo GitHub Desktop sobre el repo
// seleccionado — estado, commit, push/pull/fetch, descartar, ramas, log con
// diff, PRs/CI, notificaciones gh y cuentas (cambio con gate de contraseña).
use super::*;
use crate::providers::gitops::{self, Branch};
use crate::providers::repos::{self, Account, Notif};
use gtk4::prelude::*;

#[derive(Default)]
pub struct DevState {
    /// Repo abierto en el panel (None = lista de repos).
    pub repo: Option<String>,
    /// Texto del commit / URL de clonado (vive aquí para no perderlo con el refresco).
    pub compose: String,
    /// Descartar cambios pendiente de confirmación (segundo clic).
    pub confirm_discard: bool,
    pub accounts: Vec<Account>,
    pub notifs: Vec<Notif>,
    /// Ramas del repo abierto (cargadas al abrir el panel).
    pub branches: Vec<Branch>,
    /// Diff mostrado: (hash, texto).
    pub diff: Option<(String, String)>,
}

pub enum DevMsg {
    Notifs(Vec<Notif>),
    Accounts(Vec<Account>),
    Branches(Vec<Branch>),
    /// (hash, diff)
    Diff(String, String),
    Flash(String),
    Err(String),
}

pub fn apply(ui: &Rc<Ui>, m: DevMsg) {
    match m {
        DevMsg::Notifs(n) => {
            ui.state.borrow_mut().dev.notifs = n;
            render(ui);
        }
        DevMsg::Accounts(a) => {
            ui.state.borrow_mut().dev.accounts = a;
            render(ui);
        }
        DevMsg::Branches(b) => {
            ui.state.borrow_mut().dev.branches = b;
            render(ui);
        }
        DevMsg::Diff(hash, text) => {
            ui.state.borrow_mut().dev.diff = Some((hash, text));
            render(ui);
        }
        DevMsg::Flash(t) => flash(ui, t, 3),
        DevMsg::Err(e) => flash(ui, format!("⚠ {e}"), 5),
    }
}

/// Acción dev en hilo de fondo con resultado por el canal.
fn dev_action(ui: &Rc<Ui>, f: impl FnOnce() -> Result<String, String> + Send + 'static, ok: &str) {
    let tx = ui.dev_out.clone();
    let ok = ok.to_string();
    std::thread::spawn(move || {
        let msg = match f() {
            Ok(o) if o.trim().is_empty() => DevMsg::Flash(format!("✓ {ok}")),
            Ok(o) => DevMsg::Flash(format!("✓ {ok}: {}", o.trim().lines().next().unwrap_or(""))),
            Err(e) => DevMsg::Err(e),
        };
        let _ = tx.send(msg);
    });
}

/// Abre el panel de un repo (desde la lista o desde una fila de repo).
pub fn open(ui: &Rc<Ui>, path: &str) {
    {
        let mut st = ui.state.borrow_mut();
        st.dev.repo = Some(path.to_string());
        st.dev.confirm_discard = false;
        st.dev.diff = None;
        st.dev.branches.clear();
        st.page = Page::Dev;
    }
    refresh_branches(ui, path);
    sync_visibility(ui);
    render(ui);
}

/// Carga las ramas en background (git bloquea).
fn refresh_branches(ui: &Rc<Ui>, path: &str) {
    let path = path.to_string();
    let tx = ui.dev_out.clone();
    std::thread::spawn(move || match gitops::branches(&path) {
        Ok(b) => {
            let _ = tx.send(DevMsg::Branches(b));
        }
        Err(e) => {
            let _ = tx.send(DevMsg::Err(e));
        }
    });
}

pub(super) fn build(ui: &Rc<Ui>) {
    let st = ui.state.borrow();
    match st.dev.repo.clone() {
        Some(path) => panel(ui, &st, &path),
        None => list_repos(ui, &st),
    }
}

/// Lista de repos para abrir el panel + clonado.
fn list_repos(ui: &Rc<Ui>, st: &State) {
    let card = section("REPOS");
    if st.repos.is_empty() {
        card.append(&label("sin repos configurados"));
    }
    for r in &st.repos {
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let mut marks = String::new();
        if r.is_dirty {
            marks.push_str("● ");
        }
        if r.ahead > 0 {
            marks.push_str(&format!("↑{} ", r.ahead));
        }
        if r.behind > 0 {
            marks.push_str(&format!("↓{} ", r.behind));
        }
        row.append(&label(&format!("{} {marks}", r.name)));
        let path = r.path.clone();
        row.append(&button(ui, "›", "Abrir panel", move |ui| {
            open(ui, &path);
        }));
        card.append(&row);
    }
    ui.detail.append(&card);

    let card = section("CLONAR");
    let url = st.dev.compose.clone();
    let e = entry(ui, &url, "URL del repo", |t| {
        // el texto vive en State; se lee al pulsar (evita perder el foco)
        let _ = t;
    });
    {
        let u = ui.clone();
        e.connect_changed(move |e| u.state.borrow_mut().dev.compose = e.text().to_string());
    }
    card.append(&e);
    card.append(&button(ui, "⬇ clonar", "git clone", move |ui| {
        let url = ui.state.borrow().dev.compose.trim().to_string();
        if url.is_empty() {
            flash(ui, "⚠ pega una URL", 3);
            return;
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let dest = format!(
            "{home}/{}",
            url.trim_end_matches('/').rsplit('/').next().unwrap_or("repo")
        );
        ui.state.borrow_mut().dev.compose.clear();
        dev_action(ui, move || gitops::clone(&url, &dest), "clonado");
    }));
    ui.detail.append(&card);
}

/// Panel completo del repo seleccionado.
fn panel(ui: &Rc<Ui>, st: &State, path: &str) {
    let Some(r) = st.repos.iter().find(|x| x.path == path) else {
        ui.detail.append(&label("repo no encontrado"));
        return;
    };
    let gh = st.gh.get(path);

    // Cabecera + estado
    let card = section("ESTADO");
    let head = GtkBox::new(Orientation::Horizontal, 6);
    head.append(&label(&format!("</> {}", r.name)));
    head.append(&button(ui, "←", "Volver a la lista", |ui| {
        ui.state.borrow_mut().dev.repo = None;
        render(ui);
    }));
    card.append(&head);
    card.append(&label(&format!(
        " {}{} ↑{} ↓{}",
        r.branch,
        if r.is_dirty { " ●" } else { "" },
        r.ahead,
        r.behind
    )));
    if let Some(g) = gh {
        let ci = match g.ci {
            repos::Ci::Ok => "CI ✓",
            repos::Ci::Failed => "CI ✗",
            repos::Ci::Running => "CI …",
            repos::Ci::None => "CI –",
        };
        card.append(&label(&format!("{ci} · {} PR", g.prs.len())));
    }
    ui.detail.append(&card);

    // Commit: entry protegido (texto en State) + acciones
    let card = section("ACCIONES");
    let compose = st.dev.compose.clone();
    let e = entry(ui, &compose, "mensaje de commit", |_| {});
    {
        let u = ui.clone();
        e.connect_changed(move |e| u.state.borrow_mut().dev.compose = e.text().to_string());
    }
    card.append(&e);

    let row = GtkBox::new(Orientation::Horizontal, 6);
    let path_c = path.to_string();
    row.append(&button(ui, "✔ commit", "git commit", move |ui| {
        let msg = ui.state.borrow().dev.compose.trim().to_string();
        if msg.is_empty() {
            flash(ui, "⚠ escribe un mensaje", 3);
            return;
        }
        let path = path_c.clone();
        ui.state.borrow_mut().dev.compose.clear();
        dev_action(ui, move || gitops::commit(&path, &msg), "commit");
    }));
    let path_c = path.to_string();
    row.append(&button(ui, "⇡ push", "git push", move |ui| {
        let path = path_c.clone();
        dev_action(ui, move || gitops::push(&path), "push");
    }));
    let path_c = path.to_string();
    row.append(&button(ui, "⇣ pull", "git pull --ff-only", move |ui| {
        let path = path_c.clone();
        dev_action(ui, move || gitops::pull(&path), "pull");
    }));
    let path_c = path.to_string();
    row.append(&button(ui, "⟳ fetch", "git fetch", move |ui| {
        let path = path_c.clone();
        dev_action(ui, move || gitops::fetch(&path), "fetch");
    }));
    card.append(&row);

    // Descartar cambios: 2 clics (irreversible)
    let confirming = st.dev.confirm_discard;
    let txt = if confirming { "⚠ ¿seguro? pulsa otra vez" } else { "🗑 descartar" };
    let path_c = path.to_string();
    card.append(&button(
        ui,
        txt,
        "reset --hard + clean -fd (irreversible)",
        move |ui| {
            if !ui.state.borrow().dev.confirm_discard {
                ui.state.borrow_mut().dev.confirm_discard = true;
                render(ui);
                return;
            }
            ui.state.borrow_mut().dev.confirm_discard = false;
            let path = path_c.clone();
            dev_action(ui, move || gitops::discard(&path), "cambios descartados");
        },
    ));
    ui.detail.append(&card);

    // Ramas: cambiar (2º clic sobre la actual no hace nada) + crear
    let card = section("RAMAS");
    if st.dev.branches.is_empty() {
        card.append(&label("cargando ramas…"));
    }
    for b in &st.dev.branches {
        let mark = if b.current { "⌂ " } else { "  " };
        let track = if b.track.is_empty() {
            String::new()
        } else {
            format!(" {}", b.track)
        };
        let row = GtkBox::new(Orientation::Horizontal, 6);
        row.append(&label(&format!("{mark}{}{track}", b.name)));
        if !b.current {
            let path_c = path.to_string();
            let name = b.name.clone();
            row.append(&button(ui, "→", "git checkout", move |ui| {
                let (path, name) = (path_c.clone(), name.clone());
                dev_action(
                    ui,
                    move || gitops::checkout(&path, &name).map(|_| String::new()),
                    "rama cambiada",
                );
            }));
        }
        card.append(&row);
    }
    let new_branch = entry(ui, "", "nombre de rama nueva", |_| {});
    card.append(&new_branch);
    let path_c = path.to_string();
    card.append(&button(ui, "+ crear rama", "git checkout -b", move |ui| {
        let name = new_branch.text().to_string();
        if name.trim().is_empty() {
            flash(ui, "⚠ escribe un nombre", 3);
            return;
        }
        let path = path_c.clone();
        dev_action(
            ui,
            move || gitops::create_branch(&path, name.trim()).map(|_| String::new()),
            "rama creada",
        );
    }));
    ui.detail.append(&card);

    // PR de mi rama + PRs abiertos
    if let Some(g) = gh {
        let mine: Vec<&repos::Pr> = g.prs.iter().filter(|p| p.head == r.branch).collect();
        let others: Vec<&repos::Pr> = g.prs.iter().filter(|p| p.head != r.branch).collect();
        if !mine.is_empty() || !others.is_empty() {
            let card = section("PRS Y CI");
            if let Some(p) = mine.first() {
                let url = format!("https://github.com/{}/pull/{}", slug_of(r), p.n);
                card.append(&label(&format!("PR de esta rama: #{} {}", p.n, p.title)));
                card.append(&button(ui, "↗ abrir PR", "github.com", move |_| {
                    let _ = open_url(&url);
                }));
            }
            if !others.is_empty() {
                let sub = label("otros PR");
                sub.add_css_class("dim");
                card.append(&sub);
                for p in others.iter().take(5) {
                    let url = format!("https://github.com/{}/pull/{}", slug_of(r), p.n);
                    let row = GtkBox::new(Orientation::Horizontal, 6);
                    row.append(&label(&format!("#{} {}", p.n, truncate(&p.title, 26))));
                    row.append(&button(ui, "↗", "Abrir PR", move |_| {
                        let _ = open_url(&url);
                    }));
                    card.append(&row);
                }
            }
            ui.detail.append(&card);
        }
    }

    // Log: últimos 20 commits, diff al pulsar (2º clic lo cierra)
    let card = section("HISTORIAL");
    match gitops::log(path, 20) {
        Ok(log) => {
            let shown = st.dev.diff.as_ref().map(|(h, _)| h.clone());
            for c in &log {
                let selected = shown.as_deref() == Some(c.hash.as_str());
                let path_c = path.to_string();
                let hash = c.hash.clone();
                let b = button(
                    ui,
                    &format!("{} {}", if selected { "▾" } else { "▸" }, truncate(&c.subject, 34)),
                    &c.hash,
                    move |ui| {
                        let cur = ui.state.borrow().dev.diff.as_ref().map(|(h, _)| h.clone());
                        if cur.as_deref() == Some(hash.as_str()) {
                            ui.state.borrow_mut().dev.diff = None;
                            render(ui);
                            return;
                        }
                        let path = path_c.clone();
                        let hash = hash.clone();
                        let tx = ui.dev_out.clone();
                        std::thread::spawn(move || match gitops::show(&path, &hash) {
                            Ok(d) => {
                                let _ = tx.send(DevMsg::Diff(hash, d));
                            }
                            Err(e) => {
                                let _ = tx.send(DevMsg::Err(e));
                            }
                        });
                    },
                );
                b.set_halign(Align::Start);
                card.append(&b);
            }
        }
        Err(e) => card.append(&label(&format!("⚠ {e}"))),
    }
    if let Some((hash, text)) = &st.dev.diff {
        let l = Label::new(Some(text));
        l.set_wrap(true);
        l.set_selectable(true);
        l.add_css_class("mono");
        l.set_tooltip_text(Some(hash));
        card.append(&l);
    }
    ui.detail.append(&card);
}

/// Subpágina GitHub: CI y PRs por repo, avisos y cuentas gh.
pub(super) fn github(ui: &Rc<Ui>) {
    let st = ui.state.borrow();

    let card = section("REPOS Y CI");
    if st.repos.is_empty() {
        card.append(&label("sin repos configurados"));
    }
    for r in &st.repos {
        let state = match st.gh.get(&r.path) {
            Some(g) => {
                let ci = match g.ci {
                    repos::Ci::Ok => "CI ✓",
                    repos::Ci::Failed => "CI ✗",
                    repos::Ci::Running => "CI …",
                    repos::Ci::None => "CI –",
                };
                format!("{ci} · {} PR", g.prs.len())
            }
            None => "sin datos gh".to_string(),
        };
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let text = label(&format!("{} · {state}", r.name));
        text.set_hexpand(true);
        row.append(&text);
        let path = r.path.clone();
        row.append(&button(ui, "›", "Abrir panel del repo", move |ui| {
            open(ui, &path);
        }));
        card.append(&row);
    }
    ui.detail.append(&card);

    // Notificaciones gh (marcar leído)
    if !st.dev.notifs.is_empty() {
        let card = section("AVISOS GH");
        for n in st.dev.notifs.iter().take(5) {
            let row = GtkBox::new(Orientation::Horizontal, 6);
            row.append(&label(&format!("• {} ({})", truncate(&n.title, 28), n.kind)));
            let id = n.id.clone();
            row.append(&button(ui, "✓", "Marcar leído", move |ui| {
                let id = id.clone();
                dev_action(
                    ui,
                    move || repos::gh_mark_read(&id).map(|_| String::new()),
                    "leído",
                );
            }));
            card.append(&row);
        }
        ui.detail.append(&card);
    }

    // Cuentas gh: cambio con gate de contraseña (polkit / sistema KDE)
    let card = section("CUENTA GH");
    if st.dev.accounts.is_empty() {
        card.append(&label("(sin cuentas gh)"));
    }
    for a in &st.dev.accounts {
        let row = GtkBox::new(Orientation::Horizontal, 6);
        row.append(&label(&format!(
            "{} {}",
            if a.active { "●" } else { "○" },
            a.login
        )));
        if !a.active {
            let login = a.login.clone();
            row.append(&button(ui, "cambiar", "Pide tu contraseña del sistema", move |ui| {
                let login = login.clone();
                let tx = ui.dev_out.clone();
                std::thread::spawn(move || {
                    // Fail secure: sin contraseña de sistema, no se cambia.
                    if !repos::polkit_confirm() {
                        let _ = tx.send(DevMsg::Err("cambio cancelado".into()));
                        return;
                    }
                    match repos::gh_switch(&login) {
                        Ok(()) => {
                            let _ = tx.send(DevMsg::Accounts(repos::gh_accounts().unwrap_or_default()));
                            let _ = tx.send(DevMsg::Flash(format!("✓ cuenta {login}")));
                        }
                        Err(e) => {
                            let _ = tx.send(DevMsg::Err(e));
                        }
                    }
                });
            }));
        }
        card.append(&row);
    }
    ui.detail.append(&card);
}

/// Subpágina Puertos: procesos escuchando y recetas recordadas.
pub(super) fn ports(ui: &Rc<Ui>) {
    let st = ui.state.borrow();
    let card = section("PUERTOS Y RECETAS");
    if st.ports.is_empty() {
        card.append(&label("sin puertos abiertos"));
    }
    for p in &st.ports {
        card.append(&port_row(ui, p, st.confirm_kill == Some(p.pid)));
    }
    let stopped: Vec<&Recipe> = st
        .recipes
        .iter()
        .filter(|r| !st.ports.iter().any(|p| p.argv == r.argv && p.cwd == r.cwd))
        .collect();
    if !stopped.is_empty() {
        let sub = label("detenidos");
        sub.add_css_class("dim");
        card.append(&sub);
    }
    for r in stopped {
        card.append(&stopped_row(ui, r));
    }
    ui.detail.append(&card);
}

fn slug_of(r: &repos::RepoState) -> String {
    r.remote_url
        .as_deref()
        .and_then(repos::github_slug)
        .unwrap_or_default()
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{t}…")
    }
}
