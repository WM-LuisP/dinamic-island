// Píldora compacta/expandida: resumen en reposo, detalle con controles al pasar el ratón.
use gtk4::prelude::*;
use gtk4::{
    glib, Align, Box as GtkBox, Button, EventControllerMotion, Label, Orientation,
    ScrolledWindow, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;

use crate::config::{self, Config};
use crate::providers::recipes::{self, Recipe};
use crate::providers::system::{self, SysEvent};
use crate::providers::{media, ports, repos};
use std::time::{Duration, Instant};

const REFRESH_PORTS_SECS: u32 = 3;
const REFRESH_REPOS_SECS: u32 = 30;
/// API de GitHub: polling lento para no gastar rate limit.
const REFRESH_GH_SECS: u64 = 120;
const W: i32 = 360;
const H_COLLAPSED: i32 = 56;
const H_EXPANDED: i32 = 420;

#[derive(Default)]
struct State {
    ports: Vec<ports::ProcessRecipe>,
    repos: Vec<repos::RepoState>,
    recipes: Vec<Recipe>,
    /// Estado GitHub por ruta de repo (lo llena un hilo de fondo).
    gh: HashMap<String, repos::GhStatus>,
    track: Option<media::Track>,
    expanded: bool,
    /// Para detectar el paso compacta→expandida y hacer fade-in una sola vez.
    prev_expanded: bool,
    /// PID con "matar" pendiente de confirmar (segundo clic).
    confirm_kill: Option<u32>,
    /// Aviso temporal (notificación, OSD, batería): (texto, hasta cuándo).
    alert: Option<(String, Instant)>,
    battery: Option<system::Battery>,
    timer_end: Option<Instant>,
}

struct Ui {
    window: Window,
    ignorar: Vec<String>,
    summary: Label,
    detail: GtkBox,
    scroll: ScrolledWindow,
    state: RefCell<State>,
    /// Config viva: la guarda el toggle de autostart.
    cfg: RefCell<Config>,
    /// Altura pedida actual / objetivo, y generación de la rampa (la cancela).
    h_target: Cell<i32>,
    h_gen: Cell<u32>,
}

pub fn setup(window: &Window, cfg: &Config) {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    gtk4::style_context_add_provider_for_display(
        &WidgetExt::display(window),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let vbox = GtkBox::new(Orientation::Vertical, 6);
    vbox.add_css_class("pill");

    let summary = Label::new(None);
    summary.set_xalign(0.0);
    summary.set_tooltip_text(Some("Isla Dinámica: actividad en vivo del sistema"));

    let detail = GtkBox::new(Orientation::Vertical, 4);
    // Lista con scroll: sin él, muchos puertos desbordan la píldora
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .child(&detail)
        .build();
    scroll.set_size_request(-1, H_EXPANDED - 100);
    scroll.set_visible(false);

    vbox.append(&summary);
    vbox.append(&scroll);
    window.set_child(Some(&vbox));

    let ui = Rc::new(Ui {
        window: window.clone(),
        ignorar: cfg.ignorar.clone(),
        summary,
        detail,
        scroll,
        cfg: RefCell::new(cfg.clone()),
        h_target: Cell::new(H_COLLAPSED),
        h_gen: Cell::new(0),
        state: RefCell::new(State {
            recipes: recipes::load_recipes().unwrap_or_else(|e| {
                eprintln!("ERROR recetas: {e}");
                Vec::new()
            }),
            ..Default::default()
        }),
    });

    // shortcut: el escaneo de carpetas se hace una vez al arrancar; repos nuevos requieren reiniciar.
    let repo_paths = repos::collect_repo_paths(&cfg.repos, &cfg.repo_roots, cfg.scan_depth);
    ui.state.borrow_mut().repos = repos::list_local_repos_from(&repo_paths).unwrap_or_default();
    refresh_ports(&ui);

    // Puertos: criterio de aceptación "aparece en ≤3 s"
    let u = ui.clone();
    glib::timeout_add_seconds_local(REFRESH_PORTS_SECS, move || {
        refresh_ports(&u);
        glib::ControlFlow::Continue
    });

    // Sistema: volumen y notificaciones por eventos; brillo y batería por sondeo barato
    let (stx, srx) = mpsc::channel();
    let tx = stx.clone();
    std::thread::spawn(move || {
        if let Err(e) = system::watch_volume(tx) {
            eprintln!("WARN {e}");
        }
    });
    let tx = stx.clone();
    std::thread::spawn(move || {
        if let Err(e) = system::watch_notifications(tx) {
            eprintln!("WARN {e}");
        }
    });
    std::thread::spawn(move || {
        let sys = zbus::block_on(zbus::Connection::system()).ok();
        let (mut last_b, mut last_bat, mut tick) = (system::brightness(), None, 0u32);
        loop {
            let b = system::brightness();
            if b != last_b {
                if let Some(v) = b {
                    if stx.send(SysEvent::Brightness(v)).is_err() {
                        return;
                    }
                }
                last_b = b;
            }
            // Batería cada 30 s (cada 60 vueltas de 500 ms)
            if tick % 60 == 0 {
                let bat = sys.as_ref().and_then(system::battery);
                if bat != last_bat {
                    if let Some(v) = bat {
                        if stx.send(SysEvent::Battery(v)).is_err() {
                            return;
                        }
                    }
                    last_bat = bat;
                }
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let u = ui.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        for ev in srx.try_iter() {
            on_sys_event(&u, ev);
        }
        glib::ControlFlow::Continue
    });

    // Temporizador: repinta cada segundo solo mientras corre
    let u = ui.clone();
    glib::timeout_add_seconds_local(1, move || {
        let end = u.state.borrow().timer_end;
        if let Some(end) = end {
            if Instant::now() >= end {
                u.state.borrow_mut().timer_end = None;
                flash(&u, "⏱ ¡Tiempo!".into(), 10);
            } else {
                render(&u);
            }
        }
        glib::ControlFlow::Continue
    });

    // Música: hilo de fondo con su propia conexión D-Bus; envía solo cambios
    let (mtx, mrx) = mpsc::channel();
    std::thread::spawn(move || {
        let conn = match media::session() {
            Ok(c) => c,
            Err(e) => return eprintln!("WARN {e}: sin módulo de música"),
        };
        let mut last = None;
        loop {
            let now = media::now_playing(&conn).unwrap_or(None);
            if now != last {
                if mtx.send(now.clone()).is_err() {
                    return;
                }
                last = now;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
    let u = ui.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        if let Some(t) = mrx.try_iter().last() {
            u.state.borrow_mut().track = t;
            render(&u);
        }
        glib::ControlFlow::Continue
    });

    // GitHub: hilo de fondo (red) → canal → UI
    let (tx, rx) = mpsc::channel();
    let gh_paths = repo_paths.clone();
    std::thread::spawn(move || loop {
        for r in repos::list_local_repos_from(&gh_paths).unwrap_or_default() {
            let Some(slug) = r.remote_url.as_deref().and_then(repos::github_slug) else {
                continue;
            };
            match repos::gh_status(&slug, &r.branch) {
                Ok(st) => {
                    if tx.send((r.path, st)).is_err() {
                        return;
                    }
                }
                // Sin `gh auth` o sin red: se degrada a solo estado local
                Err(e) => eprintln!("WARN gh {slug}: {e}"),
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(REFRESH_GH_SECS));
    });
    let u = ui.clone();
    glib::timeout_add_seconds_local(1, move || {
        let mut got = false;
        while let Ok((path, st)) = rx.try_recv() {
            u.state.borrow_mut().gh.insert(path, st);
            got = true;
        }
        if got {
            render(&u);
        }
        glib::ControlFlow::Continue
    });

    // Repos: `git status` por repo, menos frecuente para no quemar CPU
    let u = ui.clone();
    glib::timeout_add_seconds_local(REFRESH_REPOS_SECS, move || {
        u.state.borrow_mut().repos = repos::list_local_repos_from(&repo_paths).unwrap_or_default();
        render(&u);
        glib::ControlFlow::Continue
    });

    let motion = EventControllerMotion::new();
    let u = ui.clone();
    motion.connect_enter(move |_, _, _| {
        u.state.borrow_mut().expanded = true;
        render(&u);
    });
    let u = ui.clone();
    motion.connect_leave(move |_| {
        let mut st = u.state.borrow_mut();
        st.expanded = false;
        st.confirm_kill = None;
        drop(st);
        render(&u);
    });
    window.add_controller(motion);
}

/// Lee puertos y actualiza el pid de las recetas ya recordadas.
/// Solo se recuerdan procesos sobre los que el usuario actuó: si no, cada
/// puerto efímero (editores, agentes) llenaría la lista de detenidos.
fn refresh_ports(ui: &Rc<Ui>) {
    let mut list = ports::list_listening_ports().unwrap_or_default();
    list.retain(|p| !ui.ignorar.contains(&p.name));
    let mut st = ui.state.borrow_mut();
    let before = st.recipes.clone();
    for p in &list {
        if st.recipes.iter().any(|r| r.argv == p.argv && r.cwd == p.cwd) {
            recipes::upsert(&mut st.recipes, recipes::recipe_from(p));
        }
    }
    if st.recipes != before {
        save(&st.recipes);
    }
    st.ports = list;
    drop(st);
    render(ui);
}

fn render(ui: &Rc<Ui>) {
    let mut st = ui.state.borrow_mut();
    let just_expanded = st.expanded && !st.prev_expanded;
    st.prev_expanded = st.expanded;
    let stopped: Vec<&Recipe> = st
        .recipes
        .iter()
        .filter(|r| !st.ports.iter().any(|p| p.argv == r.argv && p.cwd == r.cwd))
        .collect();

    // Prioridad en reposo: aviso > temporizador > música > CI fallando > resumen dev
    let ci_failed = st.gh.values().filter(|g| g.ci == repos::Ci::Failed).count();
    let alert = st.alert.as_ref().filter(|(_, until)| Instant::now() < *until);
    let summary = if let Some((text, _)) = alert {
        text.clone()
    } else if let Some(end) = st.timer_end {
        format!("⏱ {}", mmss(end.saturating_duration_since(Instant::now())))
    } else {
        match &st.track {
            Some(t) if t.playing => format!("♪ {}", t.title),
            _ if ci_failed > 0 => format!("CI✗ en {ci_failed} repo(s)"),
            _ => format!("{} puertos · {} repos", st.ports.len(), st.repos.len()),
        }
    };
    ui.summary.set_text(&summary);
    ui.summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    ui.summary.set_max_width_chars(40);

    while let Some(child) = ui.detail.first_child() {
        ui.detail.remove(&child);
    }

    if st.expanded {
        if let Some(t) = &st.track {
            ui.detail.append(&media_row(ui, t));
        }
        ui.detail.append(&status_row(ui, st.battery, st.timer_end));
        if st.ports.is_empty() {
            ui.detail.append(&label("sin puertos abiertos"));
        }
        for p in &st.ports {
            ui.detail.append(&port_row(ui, p, st.confirm_kill == Some(p.pid)));
        }
        if !stopped.is_empty() {
            ui.detail.append(&label("— detenidos —"));
        }
        for r in stopped {
            ui.detail.append(&stopped_row(ui, r));
        }
        if !st.repos.is_empty() {
            ui.detail.append(&label("— repos —"));
        }
        for r in &st.repos {
            ui.detail.append(&repo_row(ui, r, st.gh.get(&r.path)));
        }
    }

    ui.scroll.set_visible(st.expanded);
    // Expandida, el detalle ya muestra todo: el resumen solo repetiría la canción
    ui.summary.set_visible(!st.expanded);
    if let Some(p) = ui.window.child() {
        if st.expanded {
            p.add_css_class("expanded");
        } else {
            p.remove_css_class("expanded");
        }
    }
    animate_height(
        ui,
        if st.expanded { H_EXPANDED } else { H_COLLAPSED },
    );
    crate::providers::backend::recenter_x11(); // no-op fuera de X11

    // Fade-in del detalle al expandir (~130 ms). Colapso instantáneo:
    // animar el resize de la layer surface parpadea (riesgo conocido del plan).
    if just_expanded && animations_enabled() {
        ui.scroll.set_opacity(0.0);
        let s = ui.scroll.clone();
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let next = s.opacity() + 0.15;
            s.set_opacity(next.min(1.0));
            if next >= 1.0 {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

/// Respeta gtk-enable-animations (accesibilidad; el CSS ya cubre prefers-reduced-motion).
fn animations_enabled() -> bool {
    gtk4::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

fn step_toward(cur: i32, target: i32, step: i32) -> i32 {
    if cur < target {
        (cur + step).min(target)
    } else {
        (cur - step).max(target)
    }
}

/// Rampa de altura (~150 ms, pasos de 16 ms) al expandir/colapsar.
/// shortcut: animar el resize de la layer surface puede parpadear en algunos
/// compis; si molesta, subir el paso o desactivar con gtk-enable-animations.
fn animate_height(ui: &Rc<Ui>, target: i32) {
    if ui.h_target.get() == target {
        return;
    }
    ui.h_target.set(target);
    if !animations_enabled() {
        ui.window.set_size_request(W, target);
        return;
    }
    ui.h_gen.set(ui.h_gen.get() + 1);
    let gen = ui.h_gen.get();
    let ui2 = ui.clone();
    glib::timeout_add_local(Duration::from_millis(16), move || {
        if ui2.h_gen.get() != gen {
            return glib::ControlFlow::Break; // otra rampa la sustituyó
        }
        let cur = ui2.window.size_request().1;
        let next = step_toward(cur, ui2.h_target.get(), 40);
        ui2.window.set_size_request(W, next);
        if next == ui2.h_target.get() {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn port_row(ui: &Rc<Ui>, p: &ports::ProcessRecipe, confirming: bool) -> GtkBox {
    let paused = recipes::proc_state(p.pid) == Some('T');
    let row = GtkBox::new(Orientation::Horizontal, 4);
    let text = label(&format!(
        ":{}  {}{}",
        p.port,
        p.name,
        if paused { " (pausado)" } else { "" }
    ));
    text.set_hexpand(true);
    text.set_tooltip_text(Some(&format!("pid {}\n{}\n{}", p.pid, p.cmdline, p.cwd)));
    row.append(&text);

    let pid = p.pid;
    // Receta leída antes de actuar: después de matar, /proc/<pid> ya no existe.
    let recipe = recipes::recipe_from(p);
    let r = recipe.clone();
    if paused {
        row.append(&button(ui, "▶", "Continuar", move |ui| {
            remember(ui, &r);
            signal(pid, "resume")
        }));
    } else {
        row.append(&button(ui, "⏸", "Pausar", move |ui| {
            remember(ui, &r);
            signal(pid, "pause")
        }));
    }
    let r = recipe.clone();
    row.append(&button(ui, "■", "Detener (SIGTERM)", move |ui| {
        remember(ui, &r);
        signal(pid, "stop")
    }));
    let r = recipe.clone();
    row.append(&button(ui, "↻", "Reiniciar", move |ui| {
        remember(ui, &r);
        let r = r.clone();
        in_background(move || recipes::restart(&r, &recipes::log_dir()).map(|_| ()))
    }));

    let kill = if confirming {
        let r = recipe.clone();
        let b = button(ui, "¿matar?", "Confirmar SIGKILL", move |ui| {
            ui.state.borrow_mut().confirm_kill = None;
            remember(ui, &r);
            signal(pid, "kill");
        });
        b.add_css_class("danger");
        b
    } else {
        button(ui, "✕", "Matar (SIGKILL), pide confirmación", move |ui| {
            ui.state.borrow_mut().confirm_kill = Some(pid);
        })
    };
    row.append(&kill);
    row
}

fn on_sys_event(ui: &Rc<Ui>, ev: SysEvent) {
    match ev {
        SysEvent::Volume(v, muted) => {
            let icon = if muted { "🔇" } else { "🔊" };
            flash(ui, format!("{icon} {} {v}%", system::bar(v)), 2);
        }
        SysEvent::Brightness(v) => flash(ui, format!("☀ {} {v}%", system::bar(v)), 2),
        SysEvent::Notification(app, summary) => {
            flash(ui, format!("🔔 {app}: {summary}"), 4)
        }
        SysEvent::Battery(b) => {
            let prev = ui.state.borrow_mut().battery.replace(b);
            match prev {
                Some(p) if p.plugged != b.plugged => {
                    let t = if b.plugged { "enchufada" } else { "desenchufada" };
                    flash(ui, format!("🔋 {t} · {}%", b.percent), 3);
                }
                // Batería baja: avisar al cruzar el 15 % descargando
                Some(p) if !b.plugged && p.percent > 15 && b.percent <= 15 => {
                    flash(ui, format!("🪫 batería baja · {}%", b.percent), 6);
                }
                _ => render(ui),
            }
        }
    }
}

/// Muestra `text` en la píldora `secs` segundos y luego vuelve a lo anterior.
fn flash(ui: &Rc<Ui>, text: String, secs: u64) {
    let d = Duration::from_secs(secs);
    ui.state.borrow_mut().alert = Some((text, Instant::now() + d));
    render(ui);
    let u = ui.clone();
    glib::timeout_add_local_once(d + Duration::from_millis(50), move || render(&u));
}

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn status_row(ui: &Rc<Ui>, bat: Option<system::Battery>, timer: Option<Instant>) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 4);
    let bat_text = bat.map_or(String::new(), |b| {
        format!("{} {}%", if b.plugged { "🔌" } else { "🔋" }, b.percent)
    });
    let timer_text = timer.map_or("⏱".into(), |end| {
        format!("⏱ {}", mmss(end.saturating_duration_since(Instant::now())))
    });
    let text = label(&format!("{bat_text}   {timer_text}"));
    text.set_hexpand(true);
    row.append(&text);
    for (txt, mins) in [("+1m", 1u64), ("+5m", 5), ("+25m", 25)] {
        row.append(&button(ui, txt, "Sumar al temporizador", move |ui| {
            let mut st = ui.state.borrow_mut();
            let base = st.timer_end.unwrap_or_else(Instant::now).max(Instant::now());
            st.timer_end = Some(base + Duration::from_secs(mins * 60));
        }));
    }
    if timer.is_some() {
        row.append(&button(ui, "✕", "Cancelar temporizador", |ui| {
            ui.state.borrow_mut().timer_end = None;
        }));
    }
    let on = ui.cfg.borrow().autostart;
    row.append(&button(
        ui,
        "⚡",
        if on {
            "Autostart activado (se apaga al arrancar la app si lo desactivas)"
        } else {
            "Autostart desactivado: pulsa para arrancar con la sesión"
        },
        move |ui| {
            let mut cfg = ui.cfg.borrow_mut();
            cfg.autostart = !cfg.autostart;
            let exe = std::env::current_exe().unwrap_or_default();
            if let Err(e) = config::sync_autostart(cfg.autostart, &exe) {
                eprintln!("WARN autostart: {e}");
            }
            if let Err(e) = config::save(&cfg) {
                eprintln!("WARN config: {e}");
            }
        },
    ));
    row
}

fn media_row(ui: &Rc<Ui>, t: &media::Track) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 4);
    let text = label(&if t.artist.is_empty() {
        format!("♪ {}", t.title)
    } else {
        format!("♪ {} — {}", t.title, t.artist)
    });
    text.set_hexpand(true);
    text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    text.set_tooltip_text(Some(&t.player));
    row.append(&text);
    for (icon, tip, method) in [
        ("⏮", "Anterior", "Previous"),
        (if t.playing { "⏸" } else { "▶" }, "Reproducir/pausar", "PlayPause"),
        ("⏭", "Siguiente", "Next"),
    ] {
        let player = t.player.clone();
        row.append(&button(ui, icon, tip, move |_| {
            let player = player.clone();
            in_background(move || media::command(&player, method))
        }));
    }
    row
}

fn repo_row(ui: &Rc<Ui>, r: &repos::RepoState, gh: Option<&repos::GhStatus>) -> GtkBox {
    let mut marks = String::new();
    if r.is_dirty {
        marks.push_str("●dirty ");
    }
    if r.ahead > 0 {
        marks.push_str(&format!("↑{} ", r.ahead));
    }
    if r.behind > 0 {
        marks.push_str(&format!("↓{} ", r.behind));
    }
    let mut tip = r.path.clone();
    if let Some(g) = gh {
        marks.push_str(match g.ci {
            repos::Ci::Ok => "CI✓ ",
            repos::Ci::Failed => "CI✗ ",
            repos::Ci::Running => "CI… ",
            repos::Ci::None => "",
        });
        if !g.prs.is_empty() {
            marks.push_str(&format!("PR:{} ", g.prs.len()));
            for (n, t) in &g.prs {
                tip.push_str(&format!("\n#{n} {t}"));
            }
        }
    }
    let row = GtkBox::new(Orientation::Horizontal, 4);
    let text = label(&format!("{}  {}  {}", r.name, r.branch, marks.trim_end()));
    text.set_hexpand(true);
    text.set_tooltip_text(Some(&tip));
    if gh.is_some_and(|g| g.ci == repos::Ci::Failed) {
        text.add_css_class("warn");
    }
    row.append(&text);

    if let Some(slug) = r.remote_url.as_deref().and_then(repos::github_slug) {
        row.append(&button(ui, "↗", "Abrir en GitHub", move |_| {
            let url = format!("https://github.com/{slug}");
            in_background(move || open_url(&url))
        }));
    }
    if r.behind > 0 {
        let path = r.path.clone();
        row.append(&button(ui, "⇣", "git pull --ff-only", move |_| {
            let path = path.clone();
            in_background(move || repos::pull(&path))
        }));
    }
    row
}

fn open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|mut c| {
            std::thread::spawn(move || c.wait());
        })
        .map_err(|e| format!("xdg-open: {e}"))
}

fn stopped_row(ui: &Rc<Ui>, r: &Recipe) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 4);
    let text = label(&format!(":{}  {}", r.port, r.name));
    text.set_hexpand(true);
    text.add_css_class("dim");
    text.set_tooltip_text(Some(&format!("{}\n{}", r.argv.join(" "), r.cwd)));
    row.append(&text);

    let start = r.clone();
    row.append(&button(ui, "▶", "Iniciar", move |_| {
        let start = start.clone();
        in_background(move || recipes::relaunch(&start, &recipes::log_dir()).map(|_| ()))
    }));
    let (argv, cwd) = (r.argv.clone(), r.cwd.clone());
    row.append(&button(ui, "olvidar", "Quitar de la lista", move |ui| {
        let mut st = ui.state.borrow_mut();
        st.recipes.retain(|x| !(x.argv == argv && x.cwd == cwd));
        save(&st.recipes);
    }));
    row
}

/// Botón que ejecuta la acción y repinta.
fn button(ui: &Rc<Ui>, text: &str, tip: &str, action: impl Fn(&Rc<Ui>) + 'static) -> Button {
    let b = Button::with_label(text);
    b.set_tooltip_text(Some(tip));
    b.set_valign(Align::Center);
    b.add_css_class("flat");
    let ui = ui.clone();
    b.connect_clicked(move |_| {
        action(&ui);
        // El estado del proceso cambia en ms: releer puertos después de la acción
        let u = ui.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            refresh_ports(&u)
        });
    });
    b
}

fn remember(ui: &Rc<Ui>, r: &Recipe) {
    let mut st = ui.state.borrow_mut();
    recipes::upsert(&mut st.recipes, r.clone());
    save(&st.recipes);
}

fn save(list: &[Recipe]) {
    if let Err(e) = recipes::save_recipes(list) {
        eprintln!("ERROR guardando recetas: {e}");
    }
}

fn signal(pid: u32, action: &str) {
    if let Err(e) = ports::control_process(pid, action) {
        eprintln!("ERROR {e}");
    }
}

/// Reiniciar/iniciar bloquean (esperan al proceso): fuera del hilo de UI.
fn in_background(f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = f() {
            eprintln!("ERROR {e}");
        }
    });
}

fn label(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_steps_and_clamps() {
        assert_eq!(step_toward(56, 420, 40), 96);
        assert_eq!(step_toward(400, 420, 40), 420);
        assert_eq!(step_toward(420, 56, 40), 380);
        assert_eq!(step_toward(76, 56, 40), 56);
        assert_eq!(step_toward(420, 420, 40), 420);
    }
}
