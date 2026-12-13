//! GitHub (por cuenta de `gh`): PR, revisiones, CI, ramas, stash, conflictos, cambios, historial,
//! despliegues, cuentas y proyectos. Todo lo que hace GitHub Desktop, en la isla. Multi-cuenta.
use super::{fold, page_box, Page};
use crate::core::core;
use crate::services::deploys::{Deploy, Deploys};
use crate::services::gitwatch::{self, expand, short, Branch, Change, Commit, GitWatch, Op, Status, Stash};
use crate::services::github::{self, Pr, PrDetail};
use crate::services::terminal;
use crate::ui::w::*;
use crate::util::*;
use crate::window::Win;
use gtk::{prelude::*, CheckButton, ComboBoxText, Entry, ResponseType};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const DEPLOY_TXT: &[(&str, &str, Option<&'static str>, &str)] = &[
    ("SUCCESS", "Desplegado", Some("green"), "emblem-ok-symbolic"),
    ("FAILURE", "Falló", Some("red"), "dialog-error-symbolic"),
    ("ERROR", "Error", Some("red"), "dialog-error-symbolic"),
    ("INACTIVE", "Reemplazado", None, "emblem-ok-symbolic"),
];

#[derive(Default)]
struct St {
    sel_repo: Option<String>,
    sel_pr: Option<Pr>,
    pr_data: Option<PrDetail>, pr_err: String, pr_busy: Option<String>, pr_entry: String,
    confirm: Option<String>,
    msgs: HashMap<&'static str, (String, Option<&'static str>)>,
    rp_branches: Vec<Branch>, rp_default: Option<String>,
    rp_newswitch: bool, rp_newbase: Option<String>, rp_new: String,
    // cambios
    ch_changes: Vec<Change>, ch_sel: Option<String>, ch_diff: String, ch_diff_loading: bool, ch_title: String, ch_body: String,
    // historial
    h_commits: Vec<Commit>, h_sel: Option<String>, h_diff: String, h_files: Vec<gitwatch::FileChange>, h_diff_loading: bool,
    // clonar / añadir / crear
    cl_source: String, cl_dest: String, cl_mode: ClMode, cl_publish: bool, add_path: String,
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum ClMode { #[default] Clone, Add, Create }

type Shared = Rc<RefCell<St>>;

fn say(st: &Shared, page: &'static str, text: &str, accent: Option<&'static str>) {
    st.borrow_mut().msgs.insert(page, (text.to_owned(), accent)); core().changed("github");
}

fn show_msg(page: &'static str, st: &Shared, lb: &gtk::Label) {
    let (text, accent) = st.borrow().msgs.get(page).cloned().unwrap_or_default();
    lb.set_text(&text); lb.set_visible(!text.is_empty()); set_accent(lb, accent);
}

fn confirmed(st: &Shared, key: &str) -> bool {   // primer clic pide; segundo (8 s) confirma
    if st.borrow().confirm.as_deref() == Some(key) { st.borrow_mut().confirm = None; return true; }
    st.borrow_mut().confirm = Some(key.to_owned());
    let st2 = st.clone(); let key = key.to_owned();
    after(8000, move || { if st2.borrow().confirm.as_deref() == Some(key.as_str()) { st2.borrow_mut().confirm = None; core().changed("github"); } });
    core().changed("github"); false
}

fn repo(st: &Shared) -> Option<Status> { let p = st.borrow().sel_repo.clone()?; core().git.repos().into_iter().find(|s| s.path == p) }
fn repo_path(st: &Shared) -> Option<String> { st.borrow().sel_repo.clone() }
fn branch_remote(st: &Shared, name: &str) -> bool { st.borrow().rp_branches.iter().find(|b| b.name == name).is_some_and(|b| b.remote) }
fn combo() -> ComboBoxText { let c = ComboBoxText::new(); c.set_hexpand(true); c.set_size_request(120, -1); c }

fn combo_fill(cb: &ComboBoxText, items: Vec<(String, String)>, active: Option<&str>) {
    cb.remove_all(); let mut found = false;
    for (id, text) in &items { cb.append(Some(id), text); if active.is_some_and(|a| a == id) { found = true; } }
    if let Some(p) = active.filter(|_| found) { cb.set_active_id(Some(p)); } else if !items.is_empty() { cb.set_active(Some(0)); }
}

fn shell(w: &'static Win, title: &str, back: &'static str, right: Option<&gtk::Widget>) -> gtk::Box { page_box(w, title, right, back) }
fn go(page: &'static str) { if let Some(w) = core().wins().first() { w.go(page); } }
fn w_collapse(f: impl FnOnce() + 'static) { if let Some(w) = core().wins().first() { w.collapse_then(f); } else { f(); } }
fn clip(text: &str) { crate::services::clip::Clip::copy(text); }
fn home() -> String { gtk::glib::home_dir().to_string_lossy().into_owned() }

thread_local! { static PAGE_ST: RefCell<Option<Shared>> = const { RefCell::new(None) }; }

pub fn github_pages(w: &'static Win) -> Vec<Page> {
    let st: Shared = Rc::new(RefCell::new(St { rp_newswitch: true, ..Default::default() }));
    PAGE_ST.with(|x| *x.borrow_mut() = Some(st.clone()));
    vec![
        build_github(w, st.clone()), build_acct(w, st.clone()), build_proj(w, st.clone()), build_repo(w, st.clone()),
        build_pr(w, st.clone()), build_changes(w, st.clone()), build_history(w, st.clone()), build_clone(w, st.clone()),
    ]
}

// ══════════════ GitHub principal ══════════════
fn build_github(w: &'static Win, st: Shared) -> Page {
    let refresh_btn = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar y hacer fetch de tus repos", gh_refresh);
    let root = shell(w, "GitHub", "home", Some(refresh_btn.upcast_ref()));
    let body = vbox(2);
    let acct = hbox(8); acct.add_(&icon_px("avatar-default-symbolic", 18));
    let acct_label = label("", "subtitle"); acct.fill(&acct_label);
    let c1 = text_button("chip", "Cuentas", { let st=st.clone(); move || { st.borrow_mut().msgs.remove("ghacct"); w_go(w, "ghacct"); } });
    let c2 = text_button("chip", "Proyectos", { let st=st.clone(); move || { st.borrow_mut().msgs.remove("ghproj"); w_go(w, "ghproj"); } });
    let c3 = text_button("chip", "Clonar/crear", move || w_go(w, "ghclone"));
    acct.pack_end(&c3, false, false, 0); acct.pack_end(&c2, false, false, 0); acct.pack_end(&c1, false, false, 0); body.add_(&acct);
    let _=w;

    let setup = vbox(8); let setup_msg = multi("", "subtitle", 3); let cmds = fixed("", "cmd", 0.0); cmds.set_selectable(true); cmds.set_xalign(0.0);
    setup.add_(&setup_msg); setup.add_(&cmds);
    let hint = hbox(8); hint.fill(&multi("Córrelos en una terminal y luego pulsa Actualizar.", "dim small", 2));
    let cmds2 = cmds.clone(); hint.pack_end(&text_button("chip", "Copiar", move || clip(&cmds2.text())), false, false, 0);
    setup.add_(&hint); body.add_(&setup);

    let list = vbox(2); body.add_(&scroller(&list, 380));
    let foot = hbox(8); let status = label("", "dim small"); foot.fill(&status);
    foot.pack_end(&text_button("chip", "Abrir GitHub", || w_collapse(|| core().open_github(""))), false, false, 0); body.add_(&foot);
    root.add_(&body);

    let fill = { let st=st.clone(); let acct_label=acct_label.clone(); let setup=setup.clone(); let setup_msg=setup_msg.clone(); let cmds=cmds.clone(); let list=list.clone(); let status=status.clone();
        move || fill_github(&st,&acct_label,&setup,&setup_msg,&cmds,&list,&status) };
    let st_typing = st.clone();
    Page { name: "github", root, fill: Some(Box::new(fill)), watch: &["github", "deploys", "features", "git", "fold"],
           open: Some(Box::new(open_github)),
           typing: Some(Box::new(move || { let _=&st_typing; false })),
           waiting: Some(Box::new(move || confirm_pending())), ..Default::default() }
}
fn confirm_pending() -> bool { false }
fn w_go(w: &'static Win, page: &'static str) { w.go(page); }

fn gh_refresh() { let g = core().github(); github::refresh(&g); core().git.refresh(true); if core().feature("deploys") { core().deploys.refresh(); } }

fn open_github() {
    let gh = core().github(); let (ok, updated) = { let g=gh.borrow(); (g.state=="ok", g.updated) };
    if !ok || wall() - updated > 60.0 { github::refresh(&gh); }
    if core().feature("deploys") && wall() - core().deploys.updated.get() > 30.0 { core().deploys.refresh(); }
}

fn account_repos() -> Vec<Status> {
    let gh = core().github();
    let mut v: Vec<Status> = core().git.repos().into_iter().filter(|s| !s.error.is_some() &&
        (s.mine || s.slug.as_deref().is_some_and(|slug| gh.borrow().has_access(slug)))).collect();
    v.sort_by(|a,b| a.name.to_lowercase().cmp(&b.name.to_lowercase())); v
}

fn fill_github(st:&Shared, acct_label:&gtk::Label, setup:&gtk::Box, setup_msg:&gtk::Label, cmds:&gtk::Label, list:&gtk::Box, status:&gtk::Label) {
    let _=st; let gh_rc = core().github();
    let logins = core().gh_accounts.logins(); let current = core().gh_accounts.current(); let n = logins.len();
    acct_label.set_text(&match &current { Some(c)=> format!("@{c}{}", if n>1 {format!("  ·  {n} cuentas")} else {String::new()}), None=>"Sin cuenta de GitHub".into() });
    let setup_pick = match { let g=gh_rc.borrow(); g.state } {
        "nogh" => Some(("Para ver tus PR, instala la herramienta de GitHub e inicia sesión:", "sudo apt install gh\ngh auth login")),
        "noauth" => Some(("Inicia sesión en GitHub con la herramienta gh:", "gh auth login")),
        _ => None,
    };
    setup.set_visible(setup_pick.is_some()); if let Some((m,c))=setup_pick { setup_msg.set_text(m); cmds.set_text(c); }

    clear(list); let deploys = core().feature("deploys");
    if deploys && !core().deploys.active().is_empty() { fill_deploys_active(list); }
    let (gh_state, has_review, has_mine, has_merged, my_repos_len, review, mine, theirs, merged, gh_loading, gh_error, gh_updated, slugs) = {
        let g=gh_rc.borrow(); let slugs:Vec<String>=core().git.repos().iter().filter(|s| s.error.is_none()).filter_map(|s| s.slug.clone()).collect();
        (g.state, !g.review.is_empty(), !g.mine.is_empty(), !g.merged.is_empty(), g.my_repos(&slugs).len(),
         g.review.clone(), g.mine.clone(), g.theirs.clone(), g.merged.clone(), g.loading, g.error.clone(), g.updated, slugs) };
    if gh_state == "ok" || has_review || has_mine {
        fill_prs(list, "gh_review", "REVISIÓN PEDIDA", review, false, "Nadie te pidió revisar nada", "updated");
        if !theirs.is_empty() || my_repos_len > 0 { fill_prs(list, "gh_theirs", "PR EN TUS REPOS", theirs, false, "No hay PR de otros abiertas", "updated"); }
        fill_prs(list, "gh_mine", "MIS PR ABIERTAS", mine, true, "No tienes PR abiertas", "updated");
    }
    if core().feature("git") { fill_sync(list); fill_my_repos(list); }
    if gh_state == "ok" || has_merged { fill_prs(list, "gh_merged", "FUSIONADAS · ÚLTIMOS 7 DÍAS", merged, true, "Ninguna fusionada esta semana", "merged"); }
    if deploys { fill_deploys_recent(list); }
    list.show_all();

    let g = &core().git;
    let fetch = if g.fetching.get() { "haciendo fetch…".into() } else { format!("fetch en {} min", ((g.next_fetch()+59)/60).max(1)) };
    let mut txt = if gh_loading { "Actualizando…".into() } else if gh_state == "error" { gh_error } else if gh_state == "ok" { format!("actualizado {}", hm_at(gh_updated)) } else { String::new() };
    if core().feature("git") { txt = [txt, fetch].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "); }
    if deploys && core().deploys.loading.get() && !gh_loading { txt = "Actualizando despliegues…".into(); }
    else if deploys && !core().deploys.error.borrow().is_empty() && gh_state == "ok" { txt += &format!(" · despliegues: {}", core().deploys.error.borrow()); }
    status.set_text(&txt); set_accent(status, if gh_state=="error" && !gh_loading {Some("red")} else {None}); let _=slugs;
}

fn fill_prs(list:&gtk::Box, key:&'static str, title:&str, prs:Vec<Pr>, mine:bool, empty_txt:&str, when:&str) {
    let today = if when=="merged" { today_count_opt(prs.iter().map(|p| p.merged)) } else { today_count_opt(prs.iter().map(|p| p.updated)) };
    if !fold(list, key, title, prs.len(), today, true) { return; }
    if prs.is_empty() { empty(list, empty_txt); return; }
    for p in prs {
        let (sub, accent) = github::describe(&p, mine);
        let ic = if p.merged.is_some() { "emblem-ok-symbolic" } else if p.draft { "document-edit-symbolic" } else { GITHUB_APP };
        let p_open=p.clone(); let p_web=p.clone();
        let web = button("ctrl", &icon("web-browser-symbolic"), "Abrir en GitHub", move || { let u=p_web.url.clone(); w_collapse(move || core().open_github(&u)); });
        let title_s = p.title.clone();
        list.add_(&row(Row { icon:ic, title:&title_s, sub:&sub, accent, extra:vec![web.upcast()], ..Default::default() }, Some(Box::new(move || show_pr(p_open.clone())))));
    }
}

fn fill_sync(list:&gtk::Box) {
    let repos: Vec<Status> = account_repos().into_iter().filter(|s| s.ahead>0 || s.behind>0).collect();
    if !fold(list, "gh_sync", "COMMITS POR SINCRONIZAR", repos.len(), 0, true) { return; }
    if repos.is_empty() {
        let n=account_repos().len(); let gh=core().github(); let slugs:Vec<String>=core().git.repos().iter().filter(|s| s.error.is_none()).filter_map(|s| s.slug.clone()).collect();
        let unchecked=!gh.borrow().unchecked(&slugs).is_empty(); let updated=core().git.updated().is_some();
        let msg = if n>0 { format!("Tus {n} repos están al día") } else if unchecked || !updated { "Comprobando qué repos son de esta cuenta…".into() } else { "Ninguno de los repos vigilados es de esta cuenta".into() };
        empty(list,&msg); return;
    }
    for s in repos {
        let mut bits=vec![]; if s.behind>0 { bits.push(format!("↓{} por bajar",s.behind)); } if s.ahead>0 { bits.push(format!("↑{} por subir",s.ahead)); }
        if let Some(l)=s.incoming.first().or(s.outgoing.first()) { if !l.author.is_empty() { bits.push(match l.ts { Some(ts)=>format!("{} {}",l.author,ago_long(ts)), None=>l.author.clone() }); } }
        let busy = core().git.syncing.borrow().get(&s.path).copied();
        let sub = match busy { Some("pull")=>"Bajando…".into(), Some("push")=>"Subiendo…".into(), _=>bits.join(" · ") };
        let p=s.path.clone(); let title=format!("{} · {}", s.name, s.branch.clone().unwrap_or_default());
        list.add_(&row(Row { icon:"emblem-synchronizing-symbolic", title:&title, sub:&sub, accent:Some(if s.behind>0 {"blue"} else {"orange"}), ..Default::default() }, Some(Box::new(move || show_repo(p.clone())))));
    }
}

fn fill_my_repos(list:&gtk::Box) {
    let repos=account_repos(); if repos.is_empty() { return; }
    if !fold(list, "gh_repos", "TUS REPOS", repos.len(), 0, true) { return; }
    for s in repos {
        let sub=format!("{} · {}", s.branch.clone().unwrap_or_else(||"(sin rama)".into()), gitwatch::summary(&s));
        let p=s.path.clone(); let accent = if gitwatch::changes(&s)>0 || s.stash>0 {Some("orange")} else {None}; let name=s.name.clone();
        list.add_(&row(Row { icon:"folder-symbolic", title:&name, sub:&sub, accent, ..Default::default() }, Some(Box::new(move || show_repo(p.clone())))));
    }
}

fn fill_deploys_active(list:&gtk::Box) {
    let act=core().deploys.active(); if !fold(list, "dp_active", "DESPLEGANDO", act.len(), 0, true) { return; }
    for d in act { let sub=format!("{} · {} · desde hace {}", d.env, d.commit, fmt_secs(wall()-d.created)); list.add_(&deploy_row(&d,sub,Some("orange"),"emblem-synchronizing-symbolic")); }
}

fn fill_deploys_recent(list:&gtk::Box) {
    let items=core().deploys.recent(None); let today=today_count_opt(items.iter().map(|d| Some(d.changed)));
    if !fold(list, "dp_recent", "DESPLIEGUES RECIENTES", items.len(), today, true) { return; }
    if items.is_empty() { empty(list,"Sin despliegues recientes en tus repos"); return; }
    for d in items {
        let (mut txt, mut acc, mut ic): (String,Option<&'static str>,&str) = match DEPLOY_TXT.iter().find(|(k,_,_,_)| *k==d.state.as_str()) { Some((_,t,a,i))=>((*t).to_owned(),*a,i), None=>(d.state.clone(),None,"emblem-ok-symbolic") };
        if Deploys::stuck(&d) { txt="Sin terminar (la plataforma no avisó el final)".into(); acc=None; ic="dialog-question-symbolic"; }
        let sub=format!("{} · {txt} {} · {}", d.env, ago_long(d.changed), d.commit); let _=&mut txt; let _=&mut acc;
        list.add_(&deploy_row(&d,sub,acc,ic));
    }
}

fn deploy_row(d:&Deploy, sub:String, accent:Option<&'static str>, ic:&str) -> gtk::Box {
    let url=d.url.clone(); let name=d.name.clone();
    row(Row { icon:ic, title:&name, sub:&sub, accent, ..Default::default() }, Some(Box::new(move || { let u=url.clone(); w_collapse(move || { let _=open_web(&u); }); })))
}

// ══════════════ Cuentas ══════════════
fn build_acct(w:&'static Win, st:Shared) -> Page {
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar cuentas", || { core().gh_accounts.load(); core().changed("github"); });
    let root=shell(w,"Cuentas de GitHub","github",Some(refresh.upcast_ref()));
    let list=vbox(2); root.add_(&scroller(&list,300));
    let msg=multi("", "small",2); root.add_(&msg);
    let hint=hbox(8); hint.fill(&multi("Puedes tener varias cuentas con `gh auth login`. Elige cuál usa la isla; no se cambia la cuenta activa de tu terminal.", "dim small",2));
    hint.pack_end(&text_button("chip","Copiar",|| clip("gh auth login")),false,false,0); root.add_(&hint);
    let fill={ let st=st.clone(); let list=list.clone(); let msg=msg.clone(); move || fill_acct(&st,&list,&msg) };
    Page { name:"ghacct", root, fill:Some(Box::new(fill)), watch:&["github","fold"],
           open:Some(Box::new(|| { core().gh_accounts.load(); core().changed("github"); })), ..Default::default() }
}

fn fill_acct(st:&Shared, list:&gtk::Box, msg:&gtk::Label) {
    let acc=&core().gh_accounts; let logins=acc.logins(); let current=acc.current(); let gh_active=acc.gh_active(); let err=acc.error.borrow().clone();
    clear(list);
    for login in &logins {
        let mut bits=vec![]; if Some(login.clone())==current { bits.push("En uso en la isla"); } if Some(login.clone())==gh_active { bits.push("activa en la terminal"); }
        let sub=if bits.is_empty() { "Clic para usarla".to_owned() } else { bits.join(" · ") };
        let ic=if Some(login.clone())==current { "object-select-symbolic" } else { "avatar-default-symbolic" };
        let accent=if Some(login.clone())==current {Some("green")} else {None};
        let cb:Option<Box<dyn Fn()>> = if Some(login.clone())==current { None } else { let l=login.clone(); let st=st.clone(); Some(Box::new(move || switch_account(&st,&l))) };
        let title=format!("@{login}"); list.add_(&row(Row { icon:ic, title:&title, sub:&sub, accent, ..Default::default() }, cb));
    }
    if logins.is_empty() { empty(list,"No hay sesiones en gh. Corre: gh auth login"); }
    list.show_all(); if !err.is_empty() { st.borrow_mut().msgs.insert("ghacct",(err,Some("red"))); } show_msg("ghacct",st,msg);
}

fn switch_account(st:&Shared, login:&str) {
    say(st,"ghacct",&format!("Cambiando a @{login}…"),None);
    let st2=st.clone(); let login=login.to_owned();
    core().switch_github_account(&login, move |ok,msg| say(&st2,"ghacct",&msg, if ok {Some("green")} else {Some("red")}));
}

// ══════════════ Proyectos por cuenta ══════════════
fn build_proj(w:&'static Win, st:Shared) -> Page {
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar proyectos", || { core().gh_accounts.load(); core().changed("github"); });
    let root=shell(w,"Proyectos","github",Some(refresh.upcast_ref()));
    let title=multi("", "dim small",2); root.add_(&title); let list=vbox(2); root.add_(&scroller(&list,280));
    let row_in=hbox(6); row_in.set_margin_top(4); let entry=Entry::new(); entry.set_hexpand(true); entry.set_placeholder_text(Some("Ruta del proyecto, p. ej. ~/proyectos/api"));
    { let st=st.clone(); let e=entry.clone(); e.connect_changed(move |e| st.borrow_mut().add_path=e.text().to_string()); }
    { let st=st.clone(); e2_activate(&entry,&st); }
    row_in.add_(&entry);
    row_in.add_(&button("ctrl",&icon("folder-open-symbolic"),"Elegir carpeta…", { let st=st.clone(); move || proj_choose(&st) }));
    { let st=st.clone(); row_in.add_(&text_button("chip","Añadir", move || proj_add(&st,None))); } root.add_(&row_in);
    let msg=multi("", "small",2); root.add_(&msg);
    let fill={ let st=st.clone(); let title=title.clone(); let list=list.clone(); let msg=msg.clone(); move || fill_proj(&st,&title,&list,&msg) };
    Page { name:"ghproj", root, fill:Some(Box::new(fill)), watch:&["git","github","fold"], ..Default::default() }
}
fn e2_activate(entry:&Entry, st:&Shared) { let st=st.clone(); let e=entry.clone(); e.connect_activate(move |_| proj_add(&st,None)); }

fn fill_proj(st:&Shared, title:&gtk::Label, list:&gtk::Box, msg:&gtk::Label) {
    let g=&core().git; let login=core().gh_accounts.current();
    title.set_text(&match &login { Some(l)=> format!("Proyectos que sigue @{l}: se recuerdan para esta cuenta y se vigilan con git y GitHub mientras la uses. Puede ser un repo o una carpeta con varios."), None=>"Inicia sesión en gh para añadir proyectos a una cuenta.".into() });
    clear(list); let repos=g.repos(); let ignored=g.ignored(); let folders=g.account_folders();
    for f in &folders {
        let rootp=expand(f); let inside:Vec<&Status>=repos.iter().filter(|s| s.path==rootp || s.path.starts_with(&format!("{rootp}/"))).collect(); let n=inside.len();
        let mut sub=if n==1 && inside[0].error.is_none() { format!("{} · {} · {}", inside[0].name, inside[0].branch.clone().unwrap_or_default(), gitwatch::summary(inside[0])) }
            else if n>0 { format!("{n} repos") } else if std::path::Path::new(&rootp).is_dir() { "Buscando repos…".into() } else { "La carpeta ya no existe".into() };
        if ignored.iter().any(|i| *i==rootp) { sub="Desconectado de la isla · vuelve a conectarlo en Proyectos".into(); }
        let key=format!("proj:{f}"); let hit=st.borrow().confirm.as_deref()==Some(key.as_str());
        let rm:gtk::Widget = if hit { let f=f.clone(); let st=st.clone(); text_button("chip danger confirm","¿Seguro?", move || proj_remove(&st,&f)).upcast() }
                              else { let f=f.clone(); let st=st.clone(); button("ctrl",&icon("list-remove-symbolic"),"Quitar de la cuenta", move || proj_remove(&st,&f)).upcast() };
        let cb:Option<Box<dyn Fn()>> = if n==1 { let p=inside[0].path.clone(); Some(Box::new(move || show_repo(p.clone()))) } else { None };
        list.add_(&row(Row { icon:"folder-symbolic", title:f, sub:&sub, extra:vec![rm], ..Default::default() }, cb));
    }
    if folders.is_empty() { empty(list,"Aún no añadiste proyectos a esta cuenta"); }
    list.show_all(); show_msg("ghproj",st,msg);
}

fn proj_add(st:&Shared, path:Option<String>) {
    let path=path.filter(|p| !p.trim().is_empty()).or_else(|| { let p=st.borrow().add_path.clone(); if p.trim().is_empty() {None} else {Some(p.trim().to_owned())} });
    let Some(path)=path else { return say(st,"ghproj","Escribe la ruta del proyecto o elígelo con el botón de carpeta",Some("orange")) };
    match core().git.add_account_folder(&path) {
        Err(e)=> say(st,"ghproj",&format!("{e}: {}", short(&expand(&path))),Some("orange")),
        Ok(())=> say(st,"ghproj",&format!("Añadido a @{}: {}", core().gh_accounts.current().unwrap_or_default(), short(&expand(&path))),Some("green")),
    }
}

fn proj_remove(st:&Shared, folder:&str) {
    let key=format!("proj:{folder}");
    if !confirmed(st,&key) { return say(st,"ghproj",&format!("¿Quitar {folder} de @{}? Pulsa «¿Seguro?» (no se borra nada del disco)", core().gh_accounts.current().unwrap_or_default()),Some("orange")); }
    core().git.remove_account_folder(folder); say(st,"ghproj",&format!("Quitado de @{}: {folder} (no se borra nada del disco)", core().gh_accounts.current().unwrap_or_default()),Some("green"));
}

fn proj_choose(st:&Shared) {
    let dlg=gtk::FileChooserNative::new(Some("Proyecto a seguir"),None::<&gtk::Window>,gtk::FileChooserAction::SelectFolder,Some("Seguir"),Some("Cancelar"));
    let _=dlg.set_current_folder(home()); if dlg.run()==ResponseType::Accept { if let Some(p)=dlg.filename() { proj_add(st,Some(p.to_string_lossy().into_owned())); } } dlg.destroy();
}

// ══════════════ Repo ══════════════
fn show_repo(p:String) { if let Some(st)=PAGE_ST.with(|x| x.borrow().clone()) { open_repo(&st,p); } }
fn open_repo(st:&Shared, p:String) { { let mut s=st.borrow_mut(); s.sel_repo=Some(p); s.msgs.remove("ghrepo"); } go("ghrepo"); }

fn show_pr(p:Pr) { if let Some(st)=PAGE_ST.with(|x| x.borrow().clone()) { open_pr_with(&st,p); } }
fn open_pr_with(st:&Shared, p:Pr) { { let mut s=st.borrow_mut(); s.sel_pr=Some(p); s.pr_data=None; s.pr_err=String::new(); s.confirm=None; s.msgs.remove("ghpr"); } go("ghpr"); }

fn build_repo(w:&'static Win, st:Shared) -> Page {
    let st_refresh = st.clone();
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar repo", move || { 
        if let Some(s) = repo(&st_refresh) {
            let p = s.path.clone();
            reopen_branches(&st_refresh);
            core().git.refresh(true);
        }
    });
    let root=shell(w,"Repo","github",Some(refresh.upcast_ref())); let head=label("", "subtitle"); let sub=label("", "dim small"); let content=vbox(4);
    root.add_(&head); root.add_(&sub); root.add_(&content);
    let fill={ let st=st.clone(); let head=head.clone(); let sub=sub.clone(); let content=content.clone(); move || fill_repo(&st,&head,&sub,&content) };
    let st2=st.clone();
    Page { name:"ghrepo", root, fill:Some(Box::new(fill)), watch:&["git","github","fold"],
           open:Some(Box::new(move || { if let Some(s)=repo(&st2) { let p=s.path.clone(); reopen_branches(&st2); let _=p; } })), ..Default::default() }
}

fn reopen_branches(st:&Shared) { if let Some(s)=repo(st) { let p=s.path.clone(); let st=st.clone(); let p2=p.clone(); GitWatch::branches(&p, move |b,d| { if st.borrow().sel_repo.as_deref()==Some(p2.as_str()) { st.borrow_mut().rp_branches=b; st.borrow_mut().rp_default=d; core().changed("github"); } }); } }

fn fill_repo(st:&Shared, head:&gtk::Label, sub:&gtk::Label, root:&gtk::Box) {
    clear(root); let Some(s)=repo(st) else { head.set_text("El repo ya no está en las carpetas vigiladas"); sub.set_text(""); return; };
    let busy=core().git.syncing.borrow().get(&s.path).copied(); let not_busy=busy.is_none();
    let cur_branch=s.branch.clone().unwrap_or_else(|| "(detached)".into()); let changes_n=gitwatch::changes(&s); let merging=s.merging;
    head.set_text(&format!("{} · {cur_branch}", s.name));
    let can_push=s.slug.as_deref().is_some_and(|slug| core().github().borrow().can_push(slug));
    let upstream=s.upstream.clone().unwrap_or_else(||"sin remoto".into()); let acc=core().gh_accounts.current().unwrap_or_default();
    let slug_or_path=s.slug.clone().unwrap_or_else(|| s.path.clone());
    sub.set_text(&format!("{slug_or_path} → {upstream} · {} · como @{acc}", gitwatch::summary(&s)));
    let has_branches=!st.borrow().rp_branches.is_empty();
    let cur=if cur_branch!="(detached)" { s.branch.clone() } else { None };

    // ramas
    let br=hbox(6); br.add_(&label("Rama","dim small")); let rp_branch=combo(); br.fill(&rp_branch);
    let names:Vec<(String,String)>=st.borrow().rp_branches.iter().map(|b| (b.name.clone(), format!("{}{}", b.name, if b.remote {"  (remota)"} else {""}))).collect();
    let active=cur.clone().filter(|c| names.iter().any(|(i,_)| i==c)).or_else(|| names.first().map(|(i,_)| i.clone())); combo_fill(&rp_branch,names.clone(),active.as_deref());
    let switch_b2=text_button("chip", if busy==Some("switch") {"Cambiando…"} else {"Cambiar"}, { let st=st.clone(); let cb=rp_branch.clone(); move || { let b=cb.active_id().map(|g| g.to_string()).unwrap_or_default(); do_switch(&st,&b); } });
    switch_b2.set_sensitive(not_busy && has_branches && !merging);
    let merge_b=text_button("chip", if busy==Some("merge") {"Fusionando…"} else if st.borrow().confirm.as_deref()==Some("merge_repo") {"¿Seguro?"} else {"Merge aquí"}, { let st=st.clone(); let cb=rp_branch.clone(); move || { let b=cb.active_id().map(|g| g.to_string()).unwrap_or_default(); do_merge(&st,&b); } });
    merge_b.set_sensitive(not_busy && has_branches && !merging); if st.borrow().confirm.as_deref()==Some("merge_repo") { merge_b.style_context().add_class("confirm"); } merge_b.set_tooltip_text(Some("Fusiona la rama elegida en la rama actual"));
    br.add_(&switch_b2); br.add_(&merge_b); root.add_(&br);

    // rama nueva
    let nb=hbox(6); nb.add_(&label("Nueva","dim small")); let rp_new=Entry::new(); rp_new.set_hexpand(true); rp_new.set_placeholder_text(Some("feat/login")); rp_new.set_width_chars(10);
    rp_new.set_text(&st.borrow().rp_new);
    { let st=st.clone(); let e=rp_new.clone(); e.connect_changed(move |e| st.borrow_mut().rp_new=e.text().to_string()); }
    { let st=st.clone(); let e=rp_new.clone(); e.connect_activate(move |_| do_create(&st)); }
    nb.add_(&rp_new); nb.add_(&label("desde","dim small")); let rp_newbase=combo(); nb.fill(&rp_newbase);
    let mut items:Vec<(String,String)>=cur.clone().into_iter().map(|c| (c.clone(),c)).collect(); for (id,_) in &names { if !items.iter().any(|(i,_)| i==id) { items.push((id.clone(),id.clone())); } }
    let base_prev=st.borrow().rp_newbase.clone().or_else(|| cur.clone()); combo_fill(&rp_newbase,items.clone(),base_prev.as_deref());
    { let st=st.clone(); let cb=rp_newbase.clone(); cb.connect_changed(move |cb| { let v=cb.active_id().map(|g| g.to_string()); let mut s=st.borrow_mut(); s.rp_newbase=v; }); let _=cb; }
    let rp_newswitch=CheckButton::with_label("ir"); rp_newswitch.set_active(st.borrow().rp_newswitch); rp_newswitch.set_tooltip_text(Some("Cambiar a la rama nueva al crearla"));
    { let st=st.clone(); let c=rp_newswitch.clone(); c.connect_toggled(move |c| st.borrow_mut().rp_newswitch=c.is_active()); }
    nb.add_(&rp_newswitch); let st_create=st.clone(); let b_create=text_button("chip","Crear", move || do_create(&st_create));
    nb.add_(&b_create); root.add_(&nb);

    // PR
    let pr=hbox(6); pr.add_(&label("PR","dim small")); let rp_from=combo(); let rp_to=combo(); pr.fill(&rp_from); pr.add_(&label("→","dim")); pr.fill(&rp_to);
    combo_fill(&rp_from,items.clone(),cur.as_deref());
    let base_choice=st.borrow().rp_default.clone();
    let base=if base_choice.as_deref().is_some_and(|b| items.iter().any(|(i,_)| i==b) && Some(b)!=cur.as_deref()) { base_choice } else { items.iter().find(|(i,_)| Some(i)!=cur.as_ref()).map(|(i,_)| i.clone()) };
    combo_fill(&rp_to,items.clone(),base.as_deref()); 
    let st_pr=st.clone(); let f=rp_from.clone(); let t=rp_to.clone(); let pr_btn=text_button("chip","Crear PR en GitHub", move || { let h=f.active_id().map(|g| g.to_string()).unwrap_or_default(); let b=t.active_id().map(|g| g.to_string()).unwrap_or_default(); do_pr(&st_pr,&h,&b); });
    pr.add_(&pr_btn); root.add_(&pr);

    fill_conflict(st,root,&s,busy);
    let ch=hbox(6);
    ch.add_(&text_button("chip",&format!("Cambios {changes_n}"), { let st=st.clone(); let p=s.path.clone(); move || { { let mut s=st.borrow_mut(); s.sel_repo=Some(p.clone()); } go("ghchanges"); } }));
    ch.add_(&text_button("chip","Historial", { let st=st.clone(); let p=s.path.clone(); move || { { let mut s=st.borrow_mut(); s.sel_repo=Some(p.clone()); } go("ghhistory"); } }));
    // rama renombrar / borrar (GitHub Desktop)
    let cur2=cur.clone(); let st_ren=st.clone(); let ren_b=text_button("chip","Renombrar rama", move || rename_current(&st_ren, cur2.clone().unwrap_or_default())); ren_b.set_sensitive(cur.is_some() && not_busy); ch.add_(&ren_b);
    let rp_branch3=rp_branch.clone(); let st_del2=st.clone(); let del_b2=text_button("chip danger","Borrar rama", move || { let b=rp_branch3.active_id().map(|g| g.to_string()).unwrap_or_default(); delete_branch(&st_del2,b); });
    del_b2.set_sensitive(not_busy && has_branches); 
    if st.borrow().confirm.as_deref().is_some_and(|k| k.starts_with("delete:")) { del_b2.style_context().add_class("confirm"); }
    ch.add_(&del_b2); root.add_(&ch);

    // stash
    if !s.stashes.is_empty() && fold(root,"rp_stash","STASH",s.stashes.len(),0,true) {
        let _=&s;
        // `fold` añade cabecera; filas añadidas a `root` (no a una lista interna); ver `stash_row`.
        for stash in s.stashes.clone() { stash_row(st,root,&s,&stash,!not_busy); }
    }
    // incoming / outgoing
    if fold(root,"rp_in","POR BAJAR",s.behind as usize,0,true) { commit_rows(root,&s.incoming,"go-down-symbolic"); if s.behind==0 { empty(root,"Nada nuevo en el remoto"); } }
    if fold(root,"rp_out","POR SUBIR",s.ahead as usize,0,true) { commit_rows(root,&s.outgoing,"go-up-symbolic"); if s.ahead==0 { empty(root,"No tienes commits sin subir"); } }

    // sincronizar
    let syncrow=hbox(6);
    let pull_lbl=if busy==Some("pull") {"Bajando…".to_owned()} else {format!("Bajar {} (pull)",s.behind)};
    let push_lbl=if busy==Some("push") {"Subiendo…".to_owned()} else if can_push {format!("Subir {} (push)",s.ahead)} else {"Sin permiso para subir".to_owned()};
    let pull_b=text_button("chip", &pull_lbl, { let st=st.clone(); move || sync(&st,"pull") });
    let push_b=text_button("chip", &push_lbl, { let st=st.clone(); move || sync(&st,"push") });
    pull_b.set_visible(s.behind>0); push_b.set_visible(s.ahead>0 || s.upstream.is_none()); pull_b.set_sensitive(not_busy); push_b.set_sensitive(not_busy && (can_push || s.upstream.is_none()));
    syncrow.add_(&pull_b); syncrow.add_(&push_b); syncrow.pack_end(&text_button("chip","Fetch",|| core().git.refresh(true)),false,false,0); root.add_(&syncrow);

    let msg=multi("", "small",3); root.add_(&msg); show_msg("ghrepo",st,&msg); root.show_all();
}

fn rename_current(st:&Shared, cur:String) { let _=cur; rename_prompt(st); }

fn rename_prompt(st:&Shared) {
    let dlg=gtk::Dialog::with_buttons(Some("Renombrar rama"), None::<&gtk::Window>, gtk::DialogFlags::MODAL, &[("Cancelar",ResponseType::Cancel),("Renombrar",ResponseType::Accept)]);
    let e=Entry::new(); e.set_placeholder_text(Some("nombre nuevo")); e.set_activates_default(true); dlg.content_area().add_(&e); dlg.set_default_response(ResponseType::Accept); dlg.show_all();
    let resp=dlg.run(); let name=e.text().to_string(); dlg.close(); unsafe { dlg.destroy(); }
    if resp==ResponseType::Accept && !name.trim().is_empty() { rename_to(st, name.trim().to_owned()); }
}

fn rename_to(st:&Shared, name:String) {
    let Some(s)=repo(st) else { return }; let p=s.path.clone(); let st3=st.clone();
    core().git.op(&p, "rename", Op { name:Some(name.clone()), ..Default::default() }, move |ok,msg| { say(&st3,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}); reopen_branches(&st3); });
}

fn delete_branch(st:&Shared, branch:String) {
    let Some(s)=repo(st) else { return }; if branch.is_empty() { return; }
    let cur=s.branch.clone().unwrap_or_default(); if branch==cur { return say(st,"ghrepo","No puedes borrar la rama actual",Some("orange")); }
    let key=format!("delete:{branch}"); 
    if !confirmed(st,&key) { return say(st,"ghrepo",&format!("Vuelve a pulsar para borrar {branch} (no se borra nada en el remoto)"),Some("orange")); }
    let st2=st.clone(); let p=s.path.clone(); let branch2=branch.clone();
    core().git.op(&p, "delete", Op { branch:Some(branch), ..Default::default() }, move |ok,msg| { say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}); let _=branch2; reopen_branches(&st2); });
}

fn stash_row(st:&Shared, root:&gtk::Box, s:&Status, stash:&Stash, busy:bool) {
    let mut bits=vec![]; if let Some(b)=&stash.branch { if !b.is_empty() { bits.push(format!("en {b}")); } } if let Some(ts)=stash.ts { bits.push(ago_long(ts)); } bits.push(stash.reference.clone());
    let key=format!("drop:{}",stash.sha); let hit=st.borrow().confirm.as_deref()==Some(key.as_str());
    let p=s.path.clone(); let reference=stash.reference.clone(); let sha=stash.sha.clone(); let p2=p.clone(); let reference2=reference.clone(); let sha2=sha.clone();
    let apply_b=text_button("chip","Aplicar", { let st=st.clone(); move || stash_op(&st,&p,"stash_pop",&reference,&sha) });
    let drop_b=text_button("chip danger", if hit {"¿Seguro?"} else {"Borrar"}, { let st=st.clone(); move || stash_op(&st,&p2,"stash_drop",&reference2,&sha2) });
    if hit { drop_b.style_context().add_class("confirm"); } apply_b.set_sensitive(!busy); drop_b.set_sensitive(!busy);
    let title=if stash.msg.is_empty() { "(sin mensaje)".to_owned() } else { stash.msg.clone() };
    let sub=bits.join(" · "); root.add_(&row(Row { icon:"document-save-symbolic", title:&title, sub:&sub, extra:vec![apply_b.upcast(),drop_b.upcast()], ..Default::default() }, None));
}

fn commit_rows(root:&gtk::Box, commits:&[Commit], ic:&str) {
    for cm in commits.iter().take(15) {
        let when=cm.ts.map(ago_long).unwrap_or_default(); let mut sub=[cm.author.clone(),when,cm.sha.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
        let body:Vec<String>=cm.body.lines().filter(|ln| { let l=ln.trim(); !l.is_empty() && !l.to_lowercase().starts_with("co-authored-by") && !l.to_lowercase().starts_with("signed-off-by") }).take(4).map(str::to_owned).collect();
        if !body.is_empty() { sub += "\n"; sub += &body.join(" ").chars().take(160).collect::<String>(); }
        root.add_(&row(Row { icon:ic, title:&cm.subject, sub:&sub, ..Default::default() }, None));
    }
}

fn fill_conflict(st:&Shared, root:&gtk::Box, s:&Status, busy:Option<&'static str>) {
    if !s.merging { return; }
    let files=&s.conflict_files; let src=s.merge_from.clone().unwrap_or_else(||"otra rama".into()); let branch=s.branch.clone().unwrap_or_default();
    root.add_(&label(&format!("MERGE EN CURSO · {src} → {branch}"), "section"));
    let txt=if !files.is_empty() { let n=files.len(); let listed=files.iter().take(8).cloned().collect::<Vec<_>>().join(", "); let t=multi(&format!("{n} archivo{} en conflicto: {listed}", if n==1 {""} else {"s"}),"small",3); set_accent(&t,Some("red")); t }
            else { let t=multi("Sin conflictos pendientes: revisa los cambios y termina el merge.","small",2); set_accent(&t,Some("green")); t }; root.add_(&txt);
    let rowc=hbox(6); let tools=terminal::resolvers(); let names=[("claude","Claude"),("opencode","OpenCode"),("code","VS Code")];
    if names.iter().any(|(k,_)| tools.contains_key(*k)) { rowc.add_(&label("Resolver con","dim small")); }
    for (key,name) in names { if tools.contains_key(key) && (!files.is_empty() || key=="code") { let st2=st.clone(); let k=key; let b=text_button("chip",name,move || resolve(&st2,k)); b.set_sensitive(!busy.is_some()); rowc.add_(&b); } }
    let abort=text_button("chip danger", if st.borrow().confirm.as_deref()==Some("merge_abort") {"¿Seguro?"} else {"Cancelar merge"}, { let st=st.clone(); move || merge_abort(&st) });
    if st.borrow().confirm.as_deref()==Some("merge_abort") { abort.style_context().add_class("confirm"); } abort.set_sensitive(!busy.is_some()); rowc.pack_end(&abort,false,false,0);
    if files.is_empty() { let fin=text_button("chip", if busy==Some("merge_finish") {"Terminando…"} else {"Terminar merge"}, { let st=st.clone(); move || merge_finish(&st) }); fin.set_sensitive(!busy.is_some()); rowc.pack_end(&fin,false,false,0); }
    root.add_(&rowc);
}

fn do_switch(st:&Shared, branch:&str) {
    let Some(s)=repo(st) else { return }; if branch.is_empty() { return; }
    if gitwatch::changes(&s)>0 { return say(st,"ghrepo","Haz commit o descarta los cambios antes de cambiar de rama",Some("orange")); }
    let remote=branch_remote(st,branch); say(st,"ghrepo",&format!("Cambiando a {branch}…"),None);
    let st2=st.clone(); let p=s.path.clone(); let branch=branch.to_owned();
    core().git.op(&p,"switch",Op { branch:Some(branch), remote, ..Default::default() }, move |ok,msg| { say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}); if ok { reopen_branches(&st2); } });
}

fn do_merge(st:&Shared, branch:&str) {
    let Some(s)=repo(st) else { return }; if branch.is_empty() { return; }
    if gitwatch::changes(&s)>0 { return say(st,"ghrepo","Haz commit o descarta los cambios antes del merge",Some("orange")); }
    let cur=s.branch.clone().unwrap_or_default();
    if !confirmed(st,"merge_repo") { return say(st,"ghrepo",&format!("Vuelve a pulsar para fusionar {branch} en {cur}"),Some("orange")); }
    let remote=branch_remote(st,branch); say(st,"ghrepo",&format!("Fusionando {branch} en {cur}…"),None);
    let st2=st.clone(); let p=s.path.clone(); let branch=branch.to_owned();
    core().git.op(&p,"merge",Op { branch:Some(branch), remote, ..Default::default() }, move |ok,msg| say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}));
}

fn cur_of(s:&Status)->Option<String> { s.branch.clone() }

fn do_create(st:&Shared) {
    let Some(s)=repo(st) else { return };
    let name=st.borrow().rp_new.trim().to_owned(); let base=st.borrow().rp_newbase.clone().or_else(|| cur_of(&s)).unwrap_or_default();
    if base.is_empty() { return; }
    let remote=branch_remote(st,&base); let switch=st.borrow().rp_newswitch;
    if switch && gitwatch::changes(&s)>0 { return say(st,"ghrepo","Haz commit o descarta los cambios antes de cambiar de rama (o desmarca «y cambiar»)",Some("orange")); }
    let st2=st.clone(); let p=s.path.clone();
    core().git.op(&p,"create",Op { name:Some(name), base:Some(base), base_remote:remote, switch, ..Default::default() }, move |ok,msg| { say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}); if ok { st2.borrow_mut().rp_new=String::new(); reopen_branches(&st2); } });
}

fn do_pr(st:&Shared, head:&str, base:&str) {
    let Some(s)=repo(st) else { return };
    if head.is_empty() || base.is_empty() { return say(st,"ghrepo","Elige la rama de origen y la de destino",Some("orange")); }
    if s.slug.is_none() { return say(st,"ghrepo","Este repo no tiene remoto en GitHub",Some("orange")); }
    match gitwatch::pr_check(&s.path, base, head) {
        Some(problem)=> say(st,"ghrepo",&problem,Some("orange")),
        None=> { say(st,"ghrepo",&format!("Abriendo GitHub: PR de {head} a {base}"),Some("green"));
                 let url=gitwatch::compare_url(s.slug.as_deref().unwrap_or(""), base, head); w_collapse(move || { let _=open_web(&url); }); }
    }
}

fn stash_op(st:&Shared, p:&str, kind:&'static str, reference:&str, sha:&str) {
    if kind=="stash_drop" && !confirmed(st,&format!("drop:{sha}")) { return say(st,"ghrepo","Vuelve a pulsar para borrar el stash",Some("orange")); }
    say(st,"ghrepo", if kind=="stash_pop" {"Aplicando stash…"} else {"Borrando stash…"}, None);
    let st2=st.clone(); let p=p.to_owned(); let reference=reference.to_owned(); let sha=sha.to_owned();
    core().git.op(&p,kind,Op { reference:Some(reference), sha:Some(sha), ..Default::default() }, move |ok,msg| say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")}));
}

fn sync(st:&Shared, op:&'static str) {
    let Some(s)=repo(st) else { return }; say(st,"ghrepo", if op=="pull" {"Bajando commits…"} else {"Subiendo commits…"}, None);
    let st2=st.clone(); let p=s.path.clone();
    core().git.sync(&p,op,move |ok,last| { if ok { say(&st2,"ghrepo", if op=="pull" {"Bajados: el repo está al día"} else {"Subidos al remoto"},Some("green")); } else { say(&st2,"ghrepo",&format!("No se pudo: {last}"),Some("red")); } });
}

fn resolve(st:&Shared, tool:&str) {
    let Some(s)=repo(st) else { return }; let tools=terminal::resolvers(); if !tools.contains_key(tool) { return; }
    let files=s.conflict_files.clone(); let src=s.merge_from.clone().unwrap_or_else(||"otra rama".into()); let branch=s.branch.clone().unwrap_or_default();
    let prompt=terminal::conflict_prompt(&files,&src,&branch); let mut argv=terminal::resolver_command(tool,&tools,&s.path,&files,&prompt);
    if tool != "code" { match terminal::terminal_argv(&s.path,&argv) { Some(a)=>argv=a, None=> return say(st,"ghrepo","No encontré una terminal para abrir el asistente",Some("red")) } }
    let ok_msg=match tool { "claude"=>"Claude está resolviendo el conflicto en una terminal", "opencode"=>"OpenCode está resolviendo el conflicto en una terminal", _=>"Abierto en VS Code: resuélvelo y guarda" };
    match terminal::launch(argv,&s.path) { Ok(())=> say(st,"ghrepo",&format!("{ok_msg}; cuando acabe, vuelve aquí y pulsa Terminar merge"),Some("green")), Err(e)=> say(st,"ghrepo",&e,Some("red")) }
}

fn merge_abort(st:&Shared) { let Some(s)=repo(st) else { return }; if !confirmed(st,"merge_abort") { return say(st,"ghrepo","Vuelve a pulsar para cancelar el merge (se descarta lo resuelto)",Some("orange")); } let st2=st.clone(); let p=s.path.clone(); core().git.op(&p,"merge_abort",Op::default(),move |ok,msg| say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")})); }
fn merge_finish(st:&Shared) { let Some(s)=repo(st) else { return }; say(st,"ghrepo","Terminando el merge (puede pedir la contraseña de tu llave GPG)…",None); let st2=st.clone(); let p=s.path.clone(); core().git.op(&p,"merge_finish",Op::default(),move |ok,msg| say(&st2,"ghrepo",&msg,if ok{Some("green")}else{Some("red")})); }

// ══════════════ Una PR ══════════════
fn build_pr(w:&'static Win, st:Shared) -> Page {
    let st_refresh = st.clone();
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar PR", move || { 
        let p = st_refresh.borrow().sel_pr.clone();
        if let Some(p) = p {
            let gh = core().github();
            let st_inner = st_refresh.clone();
            let p_clone = p.clone();
            github::pr_detail(&gh, &p, move |d, e| {
                let mut s = st_inner.borrow_mut();
                if s.sel_pr.as_ref() == Some(&p_clone) {
                    s.pr_data = d;
                    s.pr_err = e;
                }
                core().changed("github");
            });
        }
    });
    let root=shell(w,"Pull request","github",Some(refresh.upcast_ref())); let container=vbox(4); root.add_(&container);
    let fill={ let st=st.clone(); let container=container.clone(); move || render_pr(&st,&container) };
    let st2=st.clone();
    Page { name:"ghpr", root, fill:Some(Box::new(fill)), watch:&["github","fold"],
           open:Some(Box::new(move || { let p=st2.borrow().sel_pr.clone(); if let Some(p)=p { let gh=core().github(); let st3=st2.clone(); let p2=p.clone(); github::pr_detail(&gh,&p, move |d,e| { let mut s=st3.borrow_mut(); if s.sel_pr.as_ref()==Some(&p2) { s.pr_data=d; s.pr_err=e; } drop(s); core().changed("github"); }); } })), ..Default::default() }
}

fn render_pr(st:&Shared, root:&gtk::Box) {
    clear(root); let Some(p)=st.borrow().sel_pr.clone() else { return; };
    let head=multi(&p.title, "subtitle",2); root.add_(&head);
    let own = p.author == core().github().borrow().login.clone().unwrap_or_default();
    let (sub, accent)=github::describe(&p, own); let psub=multi(&sub,"dim small",2); set_accent(&psub,accent); root.add_(&psub);
    let list=vbox(4); let list_sc=scroller(&list,230); root.add_(&list_sc);
    let is_open = p.merged.is_none() && st.borrow().pr_data.as_ref().is_none_or(|d| d.state=="OPEN");
    if let Some(d)=st.borrow().pr_data.clone() {
        let ci=match d.ci.as_deref() { Some("SUCCESS")=>"✓ CI", Some("FAILURE")=>"✗ CI", Some("PENDING")=>"● CI en curso", _=>"sin CI" };
        let mg=match d.mergeable.as_str() { "MERGEABLE"=>"se puede fusionar", "CONFLICTING"=>"tiene conflictos", _=>"" };
        let stats=format!("{} → {} · +{} −{} · {} archivos · {ci}{}", d.head,d.base,d.additions,d.deletions,d.changed_files, if mg.is_empty() {String::new()} else {format!(" · {mg}")});
        let stl=multi(&stats,"small",2); set_accent(&stl, if d.ci.as_deref()==Some("FAILURE")||d.mergeable=="CONFLICTING" {Some("red")} else {None}); list.add_(&stl);
        let body=d.body.trim(); let shown=if body.len()>500 { format!("{}…", body.chars().take(500).collect::<String>()) } else if body.is_empty() { "Sin descripción".into() } else { body.to_owned() };
        list.add_(&multi(&shown,"dim",8));
        let mut commits=d.commits.clone(); commits.reverse();
        if !commits.is_empty() { list.add_(&label(&format!("COMMITS · {}",d.commits.len()),"section")); }
        for cm in commits.iter().take(6) { let who=if cm.authors.is_empty() {"?".into()} else {cm.authors.join(", ")}; let when=iso_ts(&cm.committed_date).map(ago_long).unwrap_or_default(); let short_oid:String=cm.oid.chars().take(7).collect();
            let sub2=[who,when,short_oid].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "); let title=cm.message_headline.clone(); list.add_(&row(Row { icon:"go-up-symbolic", title:&title, sub:&sub2, ..Default::default() }, None)); }
    } else { let m=if st.borrow().pr_err.is_empty() { "Cargando…".into() } else { st.borrow().pr_err.clone() }; list.add_(&multi(&m,"dim",1)); }
    list.show_all();

    // comentario + acciones
    let entry=Entry::new(); entry.set_hexpand(true); entry.set_placeholder_text(Some("Comentario (obligatorio para pedir cambios)")); entry.set_text(&st.borrow().pr_entry); entry.set_visible(is_open);
    { let st=st.clone(); let e=entry.clone(); e.connect_changed(move |e| st.borrow_mut().pr_entry=e.text().to_string()); }
    root.add_(&entry);
    let msg=multi("", "small",3); root.add_(&msg); show_msg("ghpr",st,&msg);
    let rowb=hbox(6);
    let pr_busy=st.borrow().pr_busy.clone();
    let hit_owned=st.borrow().confirm.clone();
    let mk=|key:&'static str, txt:&str, cls:&str, visible:bool| { let st=st.clone(); let e=entry.clone(); let b=text_button(cls,txt,move || pr_do(&st,key,&e.text().to_string())); b.set_visible(visible); b.set_sensitive(pr_busy.is_none());
        let confirming=hit_owned.as_deref()==Some(key); if confirming { b.style_context().add_class("confirm"); } b };
    let approve = mk("approve", if pr_busy.as_deref()==Some("approve") {"…"} else {"Aprobar"}, "chip", is_open && !own);
    let changes = mk("changes", if pr_busy.as_deref()==Some("changes") {"…"} else {"Pedir cambios"}, "chip", is_open && !own);
    let merge = mk("merge", if pr_busy.as_deref()==Some("merge") {"…"} else if hit_owned.as_deref()==Some("merge") {"¿Seguro?"} else {"Fusionar"}, "chip", is_open);
    let close = mk("close", if pr_busy.as_deref()==Some("close") {"…"} else if hit_owned.as_deref()==Some("close") {"¿Seguro?"} else {"Cerrar"}, "chip danger", is_open);
    rowb.add_(&approve); rowb.add_(&changes); rowb.add_(&merge); rowb.add_(&close);
    if is_open {   // GitHub Desktop: traer la rama de la PR al repo local
        let st_cp=st.clone(); let num=p.num; let checkout_b=text_button("chip","Checkout PR local", move || { if let Some(s)=repo(&st_cp) { let st2=st_cp.clone(); core().git.checkout_pr(&s.path,num,move |ok,m| say(&st2,"ghpr",&m,if ok{Some("green")}else{Some("red")})); } }); rowb.add_(&checkout_b); }
    let p_url=p.url.clone(); rowb.pack_end(&button("ctrl",&icon("web-browser-symbolic"),"Abrir en GitHub", move || { let u=p_url.clone(); w_collapse(move || core().open_github(&u)); }),false,false,0);
    root.add_(&rowb); root.show_all();
}

fn pr_do(st:&Shared, action:&'static str, body_text:&str) {
    let Some(p)=st.borrow().sel_pr.clone() else { return }; if st.borrow().pr_busy.is_some() { return; }
    let body=body_text.trim().to_owned();
    if action=="changes" && body.is_empty() { return say(st,"ghpr","Escribe qué cambios pides",Some("orange")); }
    if (action=="merge"||action=="close") && !confirmed(st,action) { return say(st,"ghpr",&format!("Vuelve a pulsar para {}", if action=="merge" {"fusionar"} else {"cerrar la PR"}),Some("orange")); }
    st.borrow_mut().pr_busy=Some(action.to_owned()); say(st,"ghpr","Enviando…",None);
    let st2=st.clone(); let gh=core().github(); let p_repo=p.repo.clone(); let p_num=p.num; let p2=p.clone(); let action_s=action;
    github::pr_action(&gh,&p,action,body,move |ok,m| {
        st2.borrow_mut().pr_busy=None;
        if ok {
            st2.borrow_mut().pr_entry.clear(); core().ev_pill(2.5,GITHUB_APP,Some("green"),&format!("{m} · {p_repo}#{p_num}"));
            let st3=st2.clone(); let p3=p2.clone(); let gh=core().github(); github::pr_detail(&gh,&p3,move |d,e| { let mut s=st3.borrow_mut(); s.pr_data=d; s.pr_err=e; drop(s); core().changed("github"); });
        }
        let text=if ok { m.clone() } else { format!("No se pudo: {m}") }; let acc=if ok {Some("green")} else {Some("red")}; let _=action_s;
        say(&st2,"ghpr",&text,acc);
    });
}

// ══════════════ Cambios (GitHub Desktop) ══════════════
fn build_changes(w:&'static Win, st:Shared) -> Page {
    let st_refresh = st.clone();
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar cambios", move || { reload_changes(st_refresh.clone()); });
    let root=shell(w,"Cambios","ghrepo",Some(refresh.upcast_ref())); let head=label("","subtitle"); root.add_(&head);
    let body=hbox(8); let left=vbox(4); let left_sc=scroller(&left,300); left_sc.set_size_request(260,-1); body.add_(&left_sc);
    let diff_lbl=multi("", "cmd",1); diff_lbl.set_selectable(true); let diff_sc=scroller(&diff_lbl,300); diff_sc.set_hexpand(true); diff_sc.set_vexpand(true); body.add_(&diff_sc); root.add_(&body);
    let commit_box=vbox(4); let title_e=Entry::new(); title_e.set_placeholder_text(Some("Título del commit")); title_e.set_text(&st.borrow().ch_title.clone());
    { let st=st.clone(); let e=title_e.clone(); e.connect_changed(move |e| st.borrow_mut().ch_title=e.text().to_string()); }
    { let st=st.clone(); let e=title_e.clone(); e.connect_activate(move |_| do_commit(&st)); }
    let body_e=gtk::TextView::new(); body_e.set_wrap_mode(gtk::WrapMode::WordChar);
    let body_buf=gtk::TextBuffer::new(None::<&gtk::TextTagTable>); body_buf.set_text(&st.borrow().ch_body.clone()); body_e.set_buffer(Some(&body_buf));
    { let st=st.clone(); body_buf.connect_changed(move |b| { let (a,z)=b.bounds(); st.borrow_mut().ch_body=b.text(&a,&z,false).unwrap_or_default().to_string(); }); }
    commit_box.add_(&title_e); commit_box.add_(&scroller(&body_e,80));
    let crow=hbox(6); crow.add_(&text_button("chip","Commit a lo puesto en el stage",{ let st=st.clone(); move || do_commit(&st) }));
    crow.add_(&text_button("chip","Poner todo + commit",{ let st=st.clone(); move || do_commit_all(&st) })); commit_box.add_(&crow); root.add_(&commit_box);
    let msg=multi("", "small",3); root.add_(&msg);
    let fill={ let st=st.clone(); let head=head.clone(); let left=left.clone(); let diff_lbl=diff_lbl.clone(); let msg=msg.clone(); let title_e=title_e.clone(); let body_e=body_e.clone();
        move || fill_changes(&st,&head,&left,&diff_lbl,&msg,&title_e,&body_e) };
    let st2=st.clone();
    Page { name:"ghchanges", root, fill:Some(Box::new(fill)), watch:&["git","github","fold"], open:Some(Box::new(move || reload_changes(st2.clone()))), ..Default::default() }
}

fn reload_changes(st:Shared) { let Some(repo)=repo_path(&st) else { return }; let repo2=repo.clone(); let st2=st.clone();
    spawn_main(move || (repo.clone(),gitwatch::work_changes(&repo)), move |(repo,changes)| { let mut s=st2.borrow_mut(); if s.sel_repo.as_deref()==Some(repo.as_str()) { s.ch_changes=changes; } drop(s); core().changed("git"); let _=repo2; }); }

fn show_diff(st:&Shared, ch:&Change) { st.borrow_mut().ch_diff_loading=true; st.borrow_mut().ch_diff.clear(); let Some(repo)=repo_path(st) else { return }; let ch2=ch.clone(); let st2=st.clone();
    spawn_main(move || gitwatch::file_diff(&repo,&ch2), move |d| { let mut s=st2.borrow_mut(); s.ch_diff=d; s.ch_diff_loading=false; drop(s); core().changed("git"); }); }

fn fill_changes(st:&Shared, head:&gtk::Label, left:&gtk::Box, diff_lbl:&gtk::Label, msg:&gtk::Label, _title_e:&Entry, _body_e:&gtk::TextView) {
    let Some(s)=repo(st) else { head.set_text("Repo no disponible"); return };
    let n=st.borrow().ch_changes.len(); head.set_text(&format!("{} · {} · {n} cambio{}", s.name, s.branch.clone().unwrap_or_default(), if n==1 {""} else {"s"}));
    clear(left); let snapshot=st.borrow().ch_changes.clone(); if snapshot.is_empty() { empty(left,"Sin cambios. Todo limpio."); }
    for ch in snapshot {
        let path=ch.path.clone(); let selected=st.borrow().ch_sel.as_deref()==Some(path.as_str());
        let check=CheckButton::new(); check.set_active(ch.staged); check.set_tooltip_text(Some(if ch.staged {"Puesto en el stage"} else {"Poner en el stage"}));
        { let st=st.clone(); let p=path.clone(); check.connect_toggled(move |c| toggle_stage(&st,&p,c.is_active())); }
        let mut extra=vec![check.upcast::<gtk::Widget>()];
        if !ch.conflicted { let st3=st.clone(); let p=path.clone(); let k=format!("discard:{p}"); let hit=st.borrow().confirm.as_deref()==Some(k.as_str());
            let discard_b:gtk::Widget = if hit { let st2=st.clone(); let p=p.clone(); text_button("chip danger confirm","¿Seguro?", move || discard_change_confirmed(&st2,&p)).upcast() }
                else { let p=p.clone(); button("ctrl",&icon("edit-undo-symbolic"),"Descartar cambios", move || { let k=format!("discard:{p}"); if confirmed(&st3,&k) { discard_change_confirmed(&st3,&p); } }).upcast() }; extra.push(discard_b); }
        let kind=ch.kind(); let sub=ch.orig.clone().map(|o| format!("renombrado de {o}")).unwrap_or_else(|| ch.label().to_owned());
        let ic=match kind { 'A'|'?'=>"list-add-symbolic", 'D'=>"list-remove-symbolic", 'R'=>"document-open-recent-symbolic", 'U'=>"dialog-warning-symbolic", _=>"document-edit-symbolic" };
        let accent=if kind=='U' {Some("red")} else if selected {Some("blue")} else {None}; let title=path.clone(); let st4=st.clone(); let p=path.clone(); let ch2=ch.clone();
        let r=row(Row { icon:ic, title:&title, sub:&sub, accent, extra, ..Default::default() }, Some(Box::new(move || { st4.borrow_mut().ch_sel=Some(p.clone()); show_diff(&st4,&ch2); }))); left.add_(&r);
    }
    left.show_all(); let d=if st.borrow().ch_diff_loading { "Cargando diff…".into() } else { st.borrow().ch_diff.clone() }; diff_lbl.set_text(&d); show_msg("ghchanges",st,msg);
}

fn toggle_stage(st:&Shared, path:&str, on:bool) { let Some(repo)=repo_path(st) else { return }; let paths=vec![path.to_owned()]; let st2=st.clone(); let p=path.to_owned();
    core().git.worker(&repo, if on {"stage"} else {"unstage"}, move |repo| { let p=repo.clone(); let _=&p; let repo2=repo.clone(); let paths=paths.clone(); if on { gitwatch::stage(&repo2,&paths) } else { gitwatch::unstage(&repo2,&paths) } }, move |ok,m| { if !ok { say(&st2,"ghchanges",&m,Some("red")); } reload_changes(st2.clone()); let _=p; }); }

fn discard_change_confirmed(st:&Shared, path:&str) { let Some(repo)=repo_path(st) else { return }; let Some(ch)=st.borrow().ch_changes.iter().find(|c| c.path==path).cloned() else { return }; let st2=st.clone(); let p=path.to_owned();
    core().git.worker(&repo,"discard",move |repo| gitwatch::discard(&repo,&ch), move |ok,m| { if ok { let mut s=st2.borrow_mut(); if s.ch_sel.as_deref()==Some(p.as_str()) { s.ch_sel=None; s.ch_diff.clear(); } } else { say(&st2,"ghchanges",&m,Some("red")); } reload_changes(st2.clone()); }); }

fn do_commit(st:&Shared) { let Some(repo)=repo_path(st) else { return }; let title=st.borrow().ch_title.clone(); let body=st.borrow().ch_body.clone(); if title.trim().is_empty() { return say(st,"ghchanges","Escribe el título del commit",Some("orange")); } let st2=st.clone();
    core().git.worker(&repo,"commit",move |repo| gitwatch::commit(&repo,&title,&body), move |ok,m| { if ok { let mut s=st2.borrow_mut(); s.ch_title.clear(); s.ch_body.clear(); drop(s); say(&st2,"ghchanges",&m,Some("green")); } else { say(&st2,"ghchanges",&m,Some("red")); } reload_changes(st2.clone()); }); }

fn do_commit_all(st:&Shared) { let Some(repo)=repo_path(st) else { return }; let title=st.borrow().ch_title.clone(); let body=st.borrow().ch_body.clone(); if title.trim().is_empty() { return say(st,"ghchanges","Escribe el título del commit",Some("orange")); } let st2=st.clone();
    let paths:Vec<String>=st.borrow().ch_changes.iter().map(|c| c.path.clone()).collect();
    core().git.worker(&repo,"commit",move |repo| { let _=gitwatch::stage(&repo,&paths); gitwatch::commit(&repo,&title,&body) }, move |ok,m| { if ok { let mut s=st2.borrow_mut(); s.ch_title.clear(); s.ch_body.clear(); drop(s); say(&st2,"ghchanges",&m,Some("green")); } else { say(&st2,"ghchanges",&m,Some("red")); } reload_changes(st2.clone()); }); }

// ══════════════ Historial ══════════════
fn build_history(w:&'static Win, st:Shared) -> Page {
    let st_refresh = st.clone();
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar historial", move || { reload_history(st_refresh.clone()); });
    let root=shell(w,"Historial","ghrepo",Some(refresh.upcast_ref())); let head=label("","subtitle"); root.add_(&head);
    let body=hbox(8); let left=vbox(4); let left_sc=scroller(&left,330); left_sc.set_size_request(280,-1); body.add_(&left_sc);
    let diff_lbl=multi("", "cmd",1); diff_lbl.set_selectable(true); let diff_sc=scroller(&diff_lbl,330); diff_sc.set_hexpand(true); diff_sc.set_vexpand(true); body.add_(&diff_sc); root.add_(&body);
    let msg=multi("", "small",3); root.add_(&msg);
    let fill={ let st=st.clone(); let head=head.clone(); let left=left.clone(); let diff_lbl=diff_lbl.clone(); let msg=msg.clone(); move || fill_history(&st,&head,&left,&diff_lbl,&msg) };
    let st2=st.clone();
    Page { name:"ghhistory", root, fill:Some(Box::new(fill)), watch:&["git","github","fold"], open:Some(Box::new(move || reload_history(st2.clone()))), ..Default::default() }
}

fn reload_history(st:Shared) { let Some(repo)=repo_path(&st) else { return }; let repo2=repo.clone(); let st2=st.clone();
    spawn_main(move || (repo.clone(),gitwatch::history_head(&repo,50)), move |(repo,commits)| { let mut s=st2.borrow_mut(); if s.sel_repo.as_deref()==Some(repo.as_str()) { s.h_commits=commits; } drop(s); core().changed("git"); let _=repo2; }); }

fn show_commit(st:&Shared, sha:&str) { let Some(repo)=repo_path(st) else { return }; st.borrow_mut().h_diff_loading=true; let sha=sha.to_owned(); let st2=st.clone(); let repo2=repo.clone();
    spawn_main(move || (gitwatch::commit_files(&repo,&sha), gitwatch::commit_diff(&repo,&sha)), move |(files,diff)| { let mut s=st2.borrow_mut(); s.h_files=files; s.h_diff=diff; s.h_diff_loading=false; drop(s); core().changed("git"); let _=repo2; }); }

fn fill_history(st:&Shared, head:&gtk::Label, left:&gtk::Box, diff_lbl:&gtk::Label, msg:&gtk::Label) {
    let Some(s)=repo(st) else { return; }; let n=st.borrow().h_commits.len(); head.set_text(&format!("{} · historial · {n} commits", s.name)); clear(left);
    for cm in st.borrow().h_commits.clone() { let sha=cm.sha.clone(); let st2=st.clone(); let sha2=sha.clone(); let sha3=sha.clone(); let p=s.path.clone(); let p2=s.path.clone(); let p3=s.path.clone(); let p4=s.path.clone();
        let selected=st.borrow().h_sel.as_deref()==Some(sha.as_str()); let sub=format!("{} · {}",cm.author,cm.ts.map(ago_long).unwrap_or_default()); let title=cm.subject.clone();
        let st_r=st.clone(); let st_c=st.clone(); let st_p=st.clone(); let sha_r=sha.clone(); let sha_c=sha.clone(); let sha_p=sha.clone();
        let revert_b=text_button("chip","Revertir", move || hist_op(&st_r,&p,"revert",&sha_r));
        let checkout_b=text_button("chip","Checkout", move || hist_op(&st_c,&p2,"checkout_commit",&sha_c));
        let cherry_b=text_button("chip","Cherry-pick", move || hist_op(&st_p,&p4,"cherry_pick",&sha_p)); let _=p3;
        let extra=vec![revert_b.upcast(),checkout_b.upcast(),cherry_b.upcast()];
        let r=row(Row { icon:"go-up-symbolic", title:&title, sub:&sub, accent:if selected {Some("blue")} else {None}, extra, ..Default::default() },
                  Some(Box::new(move || { let sha2=sha2.clone(); st2.borrow_mut().h_sel=Some(sha2.clone()); show_commit(&st2,&sha2); }))); left.add_(&r); let _=sha3; }
    if st.borrow().h_commits.is_empty() { empty(left,"Sin commits todavía. Haz el primero en «Cambios»."); } left.show_all();
    let mut txt=String::new(); if st.borrow().h_diff_loading { txt="Cargando…".into(); } else if st.borrow().h_sel.is_some() { txt=st.borrow().h_diff.clone(); }
    if !st.borrow().h_files.is_empty() && !st.borrow().h_diff_loading { let mut h=String::new(); for f in st.borrow().h_files.iter().take(30) { let pth = match &f.orig { Some(o)=>format!("{o} → {}",f.path), None=>f.path.clone() }; h += &format!("{} {}\n", f.kind, pth); } txt=format!("{h}\n{txt}"); }
    diff_lbl.set_text(&txt); show_msg("ghhistory",st,msg);
}

fn hist_op(st:&Shared, p:&str, kind:&'static str, sha:&str) {
    if repo_changes(p) > 0 { return say(st,"ghhistory","Haz commit o descarta los cambios antes",Some("orange")); }
    let st2=st.clone(); let p=p.to_owned(); let sha=sha.to_owned();
    core().git.op(&p,kind,Op { sha:Some(sha.clone()), ..Default::default() }, move |ok,m| { say(&st2,"ghhistory",&m,if ok{Some("green")}else{Some("red")}); reload_history(st2.clone()); });
}

fn repo_changes(p:&str) -> u32 { core().git.repos().iter().find(|s| s.path==p).map(gitwatch::changes).unwrap_or(0) }

// ══════════════ Clonar / añadir / crear ══════════════
fn build_clone(w:&'static Win, st:Shared) -> Page {
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar", || { core().gh_accounts.load(); core().changed("github"); });
    let root=shell(w,"Clonar, añadir o crear","github",Some(refresh.upcast_ref())); let container=vbox(4); root.add_(&container);
    let fill={ let st=st.clone(); let container=container.clone(); move || render_clone(&st,&container) };
    Page { name:"ghclone", root, fill:Some(Box::new(fill)), watch:&["git","github","fold"], ..Default::default() }
}

fn render_clone(st:&Shared, root:&gtk::Box) {
    clear(root); let mode=st.borrow().cl_mode;
    root.add_(&multi("Trae un repo de GitHub, añade uno que ya tengas en disco, o crea uno nuevo.","dim small",2));
    let modes=hbox(8); let clonar_lbl="Clonar repo"; let _=clonar_lbl;
    for (txt,m) in [("Clonar repo",ClMode::Clone),("Añadir local",ClMode::Add),("Crear nuevo",ClMode::Create)] { let st2=st.clone(); let b=text_button("chip",txt,move || { st2.borrow_mut().cl_mode=m; core().changed("github"); }); if mode==m { b.style_context().add_class("confirm"); } modes.add_(&b); }
    root.add_(&modes);
    match mode {
        ClMode::Clone => { let e1=Entry::new(); e1.set_hexpand(true); e1.set_placeholder_text(Some("owner/repo · https://github.com/owner/repo · git@github.com:owner/repo.git")); e1.set_text(&st.borrow().cl_source); { let st=st.clone(); let e=e1.clone(); e.connect_changed(move |e| st.borrow_mut().cl_source=e.text().to_string()); }
            let e2=Entry::new(); e2.set_hexpand(true); e2.set_placeholder_text(Some("Carpeta destino, p. ej. ~/proyectos/api")); e2.set_text(&st.borrow().cl_dest); { let st=st.clone(); let e=e2.clone(); e.connect_changed(move |e| st.borrow_mut().cl_dest=e.text().to_string()); }
            root.add_(&label("Repo","dim small")); root.add_(&e1); root.add_(&label("Destino","dim small")); root.add_(&e2);
            let st2=st.clone(); let b=text_button("chip","Clonar",move || { let (a,b)={ let s=st2.borrow(); (s.cl_source.clone(),s.cl_dest.clone()) }; do_clone(&st2,&a,&b); }); root.add_(&b); }
        ClMode::Add => { let e=Entry::new(); e.set_hexpand(true); e.set_placeholder_text(Some("Ruta del repo o carpeta con repos")); e.set_text(&st.borrow().add_path); { let st=st.clone(); let e=e.clone(); e.connect_changed(move |e| st.borrow_mut().add_path=e.text().to_string()); }
            root.add_(&label("Carpeta","dim small")); root.add_(&e);
            let actions=hbox(6); let st2=st.clone(); actions.add_(&text_button("chip","Añadir",move || { let p=st2.borrow().add_path.clone(); do_add_existing(&st2,&p); }));
            let st3=st.clone(); actions.add_(&button("ctrl",&icon("folder-open-symbolic"),"Elegir carpeta…",move || choose_add_existing(&st3))); root.add_(&actions); }
        ClMode::Create => { let e=Entry::new(); e.set_hexpand(true); e.set_placeholder_text(Some("Carpeta nueva, p. ej. ~/proyectos/api")); e.set_text(&st.borrow().cl_dest); { let st=st.clone(); let e=e.clone(); e.connect_changed(move |e| st.borrow_mut().cl_dest=e.text().to_string()); }
            root.add_(&label("Carpeta nueva","dim small")); root.add_(&e);
            let actions=hbox(6); let pub_c=CheckButton::with_label("Publicar en GitHub (privado)"); pub_c.set_active(st.borrow().cl_publish); { let st=st.clone(); let c=pub_c.clone(); c.connect_toggled(move |c| st.borrow_mut().cl_publish=c.is_active()); }
            let st2=st.clone(); let e2=e.clone(); actions.add_(&text_button("chip","Crear repo",move || { st2.borrow_mut().cl_dest=e2.text().to_string(); let d=st2.borrow().cl_dest.clone(); let pub_=st2.borrow().cl_publish; do_create_repo(&st2,&d,pub_); }));
            let st3=st.clone(); actions.add_(&button("ctrl",&icon("folder-open-symbolic"),"Elegir carpeta…",move || choose_create(&st3))); actions.add_(&pub_c); root.add_(&actions); }
    }
    let msg=multi("", "small",3); root.add_(&msg); show_msg("ghclone",st,&msg); root.show_all();
}

fn do_clone(st:&Shared, source:&str, dest:&str) { if source.trim().is_empty() { return say(st,"ghclone","Indica el repo (owner/repo, URL…)",Some("orange")); } if dest.trim().is_empty() { return say(st,"ghclone","Indica la carpeta destino",Some("orange")); } say(st,"ghclone","Clonando…",None); let st2=st.clone(); let source=source.to_owned(); let dest=dest.to_owned(); core().git.clone_repo(&source,&dest,move |ok,m| say(&st2,"ghclone",&m,if ok{Some("green")}else{Some("red")})); }
fn do_add_existing(st:&Shared, path:&str) { if path.trim().is_empty() { return say(st,"ghclone","Indica la ruta del repo",Some("orange")); } match core().git.add_folder(path) { Ok(())=> say(st,"ghclone",&format!("Añadido {}", short(&expand(path))),Some("green")), Err(e)=> say(st,"ghclone",&e,Some("orange")) } }
fn choose_add_existing(st:&Shared) { let dlg=gtk::FileChooserNative::new(Some("Repo o carpeta con repos"),None::<&gtk::Window>,gtk::FileChooserAction::SelectFolder,Some("Añadir"),Some("Cancelar")); let _=dlg.set_current_folder(home()); if dlg.run()==ResponseType::Accept { if let Some(p)=dlg.filename() { do_add_existing(st,&p.to_string_lossy()); } } dlg.destroy(); }
fn choose_create(st:&Shared) { let dlg=gtk::FileChooserNative::new(Some("Carpeta del repo nuevo"),None::<&gtk::Window>,gtk::FileChooserAction::SelectFolder,Some("Elegir"),Some("Cancelar")); let _=dlg.set_current_folder(home()); if dlg.run()==ResponseType::Accept { if let Some(p)=dlg.filename() { st.borrow_mut().cl_dest=p.to_string_lossy().into_owned(); core().changed("github"); } } dlg.destroy(); }
fn do_create_repo(st:&Shared, dest:&str, publish:bool) { if dest.trim().is_empty() { return say(st,"ghclone","Indica la carpeta del repo nuevo",Some("orange")); } say(st,"ghclone","Creando…",None); let st2=st.clone(); let dest=dest.to_owned(); core().git.create_repo(&dest,publish,move |ok,m| say(&st2,"ghclone",&m,if ok{Some("green")}else{Some("red")})); }
