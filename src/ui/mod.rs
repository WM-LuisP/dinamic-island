// Isla con una página de inicio (reloj, música, volumen, ajustes rápidos,
// accesos y DEV) y subpáginas con flecha de volver. Resumen en reposo.
mod dev;
mod home;
mod misc;
mod quick;
mod tokens;

use gtk4::prelude::*;
use gtk4::{
    glib, Align, Box as GtkBox, Button, Entry, EventControllerMotion, Label, Orientation,
    ProgressBar, Scale, ScrolledWindow, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;

use crate::config::{self, Config};
use crate::providers::quick::{QuickMsg, QuickState};
use crate::providers::recipes::{self, Recipe};
use crate::providers::system::{self, SysEvent};
use crate::providers::{clipboard, downloads, forex, media, ports, repos, sysmon, weather};
use std::time::{Duration, Instant};

const REFRESH_PORTS_SECS: u32 = 3;
const REFRESH_REPOS_SECS: u32 = 30;
/// API de GitHub: polling lento para no gastar rate limit.
const REFRESH_GH_SECS: u64 = 120;
/// Notificaciones gh mientras la pestaña dev está visible.
const REFRESH_NOTIFS_SECS: u64 = 300;
const W: i32 = 360;
const H_COLLAPSED: i32 = 48;
const H_EXPANDED: i32 = 520;
/// Margen + padding + spacings alrededor del contenido (sin pestañas).
const EXPANDED_CHROME: i32 = 44;

#[derive(Default, PartialEq, Clone, Copy)]
pub enum Page {
    #[default]
    Home,
    Wifi,
    Bt,
    Sound,
    Media,
    Dev,
    Github,
    Ports,
    Tokens,
    Weather,
    System,
    Downloads,
    Clipboard,
    Actions,
    Functions,
    Tasks,
    More,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Home => "",
            Page::Wifi => "Wi-Fi",
            Page::Bt => "Bluetooth",
            Page::Sound => "Sonido y brillo",
            Page::Media => "Música",
            Page::Dev => "Desarrollo",
            Page::Github => "GitHub",
            Page::Ports => "Puertos",
            Page::Tokens => "Tokens",
            Page::Weather => "Clima",
            Page::System => "Sistema",
            Page::Downloads => "Descargas",
            Page::Clipboard => "Portapapeles",
            Page::Actions => "Acciones",
            Page::Functions => "Funciones",
            Page::Tasks => "Tareas en curso",
            Page::More => "Más",
        }
    }
}

#[derive(Default)]
struct State {
    ports: Vec<ports::ProcessRecipe>,
    repos: Vec<repos::RepoState>,
    recipes: Vec<Recipe>,
    /// Estado GitHub por ruta de repo (lo llena un hilo de fondo).
    gh: HashMap<String, repos::GhStatus>,
    track: Option<media::Track>,
    /// Todos los reproductores MPRIS (nombre, estado).
    players: Vec<(String, String)>,
    expanded: bool,
    /// Para detectar el paso compacta→expandida y hacer fade-in una sola vez.
    prev_expanded: bool,
    /// PID con "matar" pendiente de confirmar (segundo clic).
    confirm_kill: Option<u32>,
    /// Aviso temporal (notificación, OSD, batería): (texto, hasta cuándo).
    alert: Option<(String, Instant)>,
    battery: Option<system::Battery>,
    timer_end: Option<Instant>,
    page: Page,
    quick: QuickState,
    dev: dev::DevState,
    /// Token report: datos de consumo de Claude Code.
    token_report: crate::providers::tokens::TokenReport,
    /// Clima actual de Open-Meteo (sondeo en hilo de fondo).
    weather: Option<weather::Weather>,
    /// CPU/RAM/mic/cam (sondeo cada 2 s).
    sys: sysmon::SysMon,
    /// Última descarga detectada (nombre, mtime).
    last_dl: Option<(String, std::time::SystemTime)>,
    /// TRM dólar→COP.
    trm: Option<f64>,
    /// Historial del portapapeles (el hilo solo avisa; aquí vive la lista).
    clip: Vec<String>,
    /// Grabación de pantalla en curso y su archivo.
    rec: Option<(std::process::Child, std::path::PathBuf)>,
    /// "Cerrar sesión" pendiente de confirmar (segundo clic).
    confirm_logout: bool,
    /// Paso del ciclo Pomodoro (None = temporizador normal).
    pomodoro: Option<u32>,
}

/// Mensajes de los sondeos de fondo hacia la UI.
pub(super) enum AuxMsg {
    Weather(Option<weather::Weather>),
    Tokens(crate::providers::tokens::TokenReport),
    Sys(sysmon::SysMon),
    Down(Option<(String, std::time::SystemTime)>),
    Forex(Option<f64>),
    Clip(Option<String>),
}

pub(super) struct Ui {
    window: Window,
    ignorar: Vec<String>,
    summary: Label,
    detail: GtkBox,
    scroll: ScrolledWindow,
    /// Caja raíz con clase `.pill` (se encoje/expande según el estado).
    pill: GtkBox,
    state: RefCell<State>,
    /// Config viva: la guarda el toggle de autostart.
    cfg: RefCell<Config>,
    /// Altura pedida actual / objetivo, y generación de la rampa (la cancela).
    h_target: Cell<i32>,
    h_gen: Cell<u32>,
    /// Reloj y fecha de la cabecera (los actualiza un timeout de 1 s).
    clock: Label,
    date: Label,
    /// Un Entry/Slider tiene el foco: congelar refresco de filas.
    input_focused: Cell<bool>,
    pending_render: Cell<bool>,
    /// Resultados de acciones y sondeos de ajustes rápidos.
    quick_out: mpsc::Sender<QuickMsg>,
    /// Visibilidad de la pestaña (activa el sondeo del hilo).
    quick_ctl: mpsc::Sender<bool>,
    media_ctl: mpsc::Sender<bool>,
    dev_out: mpsc::Sender<dev::DevMsg>,
    dev_ctl: mpsc::Sender<bool>,
    quick_rx: RefCell<mpsc::Receiver<QuickMsg>>,
    dev_rx: RefCell<mpsc::Receiver<dev::DevMsg>>,
    aux_out: mpsc::Sender<AuxMsg>,
    /// Burbujas laterales de la píldora colapsada (izquierda +N, derecha BT).
    bubble_l: Button,
    bubble_r: Button,
    /// Punto azul de novedades (PR/commits pendientes).
    dot: Label,
    /// Sondeo de permisos de brillo: None = pendiente.
    bright_w: Cell<Option<bool>>,
}

pub fn setup(window: &Window, cfg: &Config) {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(include_str!("../style.css"));
    gtk4::style_context_add_provider_for_display(
        &WidgetExt::display(window),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let vbox = GtkBox::new(Orientation::Vertical, 6);
    vbox.add_css_class("pill");

    let summary = Label::new(None);
    summary.set_xalign(0.5);
    summary.set_justify(gtk4::Justification::Center);
    summary.add_css_class("summary");
    summary.set_hexpand(true);
    summary.set_tooltip_text(Some("Isla Dinámica: actividad en vivo del sistema"));

    // Punto azul de novedades (PR nuevas / commits por bajar o subir).
    let dot = Label::new(Some("●"));
    dot.add_css_class("dot");
    dot.set_visible(false);
    let sumrow = GtkBox::new(Orientation::Horizontal, 4);
    sumrow.set_halign(Align::Center);
    sumrow.append(&dot);
    sumrow.append(&summary);

    let detail = GtkBox::new(Orientation::Vertical, 8);
    // Lista con scroll: sin él, muchos puertos desbordan la píldora
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .child(&detail)
        .build();
    scroll.set_size_request(-1, 0);
    scroll.set_visible(false);

    // Reloj y fecha de la cabecera (los reutiliza cada render de la página).
    let clock = Label::new(Some("--:--"));
    clock.add_css_class("bigclock");
    let date = Label::new(None);
    date.add_css_class("home-date");
    date.set_halign(Align::End);

    vbox.append(&sumrow);
    vbox.append(&scroll);

    // Burbujas laterales (estilo Dynamic Island): izquierda "+N" tareas,
    // derecha primer dispositivo Bluetooth conectado.
    let bubble_l = Button::new();
    bubble_l.add_css_class("bubble");
    bubble_l.set_visible(false);
    bubble_l.set_tooltip_text(Some("Tareas en curso"));
    let bubble_r = Button::new();
    bubble_r.add_css_class("bubble");
    bubble_r.set_visible(false);
    let br_ic = gtk4::Image::from_icon_name("network-bluetooth-symbolic");
    br_ic.set_pixel_size(16);
    bubble_r.set_child(Some(&br_ic));

    // GtkWindow asigna todo el área a su hijo: una caja raíz permite que la
    // píldora se encoja y se centre cuando está colapsada.
    for b in [&bubble_l, &bubble_r] {
        b.set_valign(Align::Center);
    }
    let root = GtkBox::new(Orientation::Horizontal, 6);
    root.set_halign(Align::Center);
    root.append(&bubble_l);
    root.append(&vbox);
    root.append(&bubble_r);
    window.set_child(Some(&root));

    let (quick_out, quick_rx) = mpsc::channel::<QuickMsg>();
    let (quick_ctl, quick_ctl_rx) = mpsc::channel::<bool>();
    let (media_ctl, media_ctl_rx) = mpsc::channel::<bool>();
    let (dev_out, dev_rx) = mpsc::channel::<dev::DevMsg>();
    let (dev_ctl, dev_ctl_rx) = mpsc::channel::<bool>();
    let (aux_tx, aux_rx) = mpsc::channel::<AuxMsg>();

    // shortcut: el escaneo de carpetas se hace una vez al arrancar; repos nuevos requieren reiniciar.
    let repo_paths = repos::collect_repo_paths(&cfg.repos, &cfg.repo_roots, cfg.scan_depth);
    let initial_repos = repos::list_local_repos_from(&repo_paths).unwrap_or_default();

    let ui = Rc::new(Ui {
        window: window.clone(),
        ignorar: cfg.ignorar.clone(),
        summary,
        detail,
        scroll,
        pill: vbox.clone(),
        cfg: RefCell::new(cfg.clone()),
        h_target: Cell::new(H_COLLAPSED),
        h_gen: Cell::new(0),
        clock,
        date,
        input_focused: Cell::new(false),
        pending_render: Cell::new(false),
        quick_out,
        quick_ctl,
        media_ctl,
        dev_out,
        dev_ctl,
        quick_rx: RefCell::new(quick_rx),
        dev_rx: RefCell::new(dev_rx),
        aux_out: aux_tx.clone(),
        bubble_l,
        bubble_r,
        dot,
        bright_w: Cell::new(None),
        state: RefCell::new(State {
            repos: initial_repos,
            recipes: recipes::load_recipes().unwrap_or_else(|e| {
                eprintln!("ERROR recetas: {e}");
                Vec::new()
            }),
            token_report: crate::providers::tokens::TokenReport::default(),
            ..Default::default()
        }),
    });
    {
        let u = ui.clone();
        ui.bubble_l.connect_clicked(move |_| open_page(&u, Page::Tasks));
        let u = ui.clone();
        ui.bubble_r.connect_clicked(move |_| open_page(&u, Page::Bt));
    }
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

    // Reloj de la cabecera + temporizador (repinta cada segundo solo si corre)
    let u = ui.clone();
    glib::timeout_add_seconds_local(1, move || {
        update_clock(&u);
        let end = u.state.borrow().timer_end;
        if let Some(end) = end {
            if Instant::now() >= end {
                let text = {
                    let mut st = u.state.borrow_mut();
                    st.timer_end = None;
                    match st.pomodoro {
                        Some(step) => start_pomodoro(&mut st, step + 1),
                        None => "⏱ ¡Tiempo!".into(),
                    }
                };
                flash(&u, text, 10);
            } else {
                render(&u);
            }
        }
        glib::ControlFlow::Continue
    });

    // Música: hilo de fondo con su propia conexión D-Bus; envía cambios y,
    // con la isla abierta, posición cada segundo.
    let (mtx, mrx) = mpsc::channel();
    std::thread::spawn(move || {
        let conn = match media::session() {
            Ok(c) => c,
            Err(e) => return eprintln!("WARN {e}: sin módulo de música"),
        };
        let mut last_key = None;
        let mut active = false;
        loop {
            let tick = if active { 1 } else { 2 };
            match media_ctl_rx.recv_timeout(Duration::from_secs(tick)) {
                Ok(a) => active = a,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let now = media::now_playing(&conn, active).unwrap_or(None);
            let key = now.as_ref().map(|t| {
                (t.player.clone(), t.title.clone(), t.artist.clone(), t.playing)
            });
            if key != last_key || (active && now.is_some()) {
                let players = media::players(&conn).unwrap_or_default();
                if mtx.send((now.clone(), players)).is_err() {
                    return;
                }
                last_key = key;
            }
        }
    });
    let u = ui.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        if let Some((t, players)) = mrx.try_iter().last() {
            let changed = {
                let mut st = u.state.borrow_mut();
                let changed = match (&st.track, &t) {
                    (Some(a), Some(b)) => {
                        a.player != b.player
                            || a.title != b.title
                            || a.artist != b.artist
                            || a.playing != b.playing
                            || a.len_us != b.len_us
                    }
                    (None, None) => false,
                    _ => true,
                };
                st.track = t;
                st.players = players;
                changed
            };
            // La posición solo se repinta en Música; en Inicio basta con los cambios.
            if changed || u.state.borrow().page == Page::Media {
                render(&u);
            }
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

    // Ajustes rápidos: sondeo 5 s con sus páginas visibles y 60 s en reposo
    // (la burbuja Bluetooth necesita saber si hay algo conectado); acciones
    // (toggles/sliders) envían por el mismo canal resultados y errores.
    {
        let tx = ui.quick_out.clone();
        std::thread::spawn(move || {
            let mut active = false;
            loop {
                if tx.send(QuickMsg::State(crate::providers::quick::poll())).is_err() {
                    return;
                }
                let secs = if active { 5 } else { 60 };
                match quick_ctl_rx.recv_timeout(Duration::from_secs(secs)) {
                    Ok(a) => active = a,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
    }

    // Notificaciones gh: al abrir la pestaña </> y luego cada5 min.
    {
        let tx = ui.dev_out.clone();
        std::thread::spawn(move || {
            let mut active = false;
            loop {
                if !active {
                    match dev_ctl_rx.recv() {
                        Ok(a) => {
                            active = a;
                            continue;
                        }
                        Err(_) => return,
                    }
                }
                match repos::gh_notifications() {
                    Ok(n) => {
                        if tx.send(dev::DevMsg::Notifs(n)).is_err() {
                            return;
                        }
                    }
                    Err(e) => eprintln!("WARN notifs: {e}"),
                }
                match dev_ctl_rx.recv_timeout(Duration::from_secs(REFRESH_NOTIFS_SECS)) {
                    Ok(a) => active = a,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
    }

    // Cuentas gh una vez al arrancar (y el selector las refresca tras cambiar).
    {
        let tx = ui.dev_out.clone();
        std::thread::spawn(move || {
            let accs = repos::gh_accounts().unwrap_or_default();
            let _ = tx.send(dev::DevMsg::Accounts(accs));
        });
    }

    // Clima (Open-Meteo, cada 10 min) y tokens (cada 60 s): hilos de fondo → canal.
    // Cada uno respeta el gate de «Funciones» (modules_active en config).
    {
        let tx = aux_tx.clone();
        std::thread::spawn(move || loop {
            let cfg = config::load_config().ok();
            let city = cfg.as_ref().and_then(|c| c.city.clone());
            if cfg.map(|c| module_on(&c, "weather")).unwrap_or(true)
                && tx.send(AuxMsg::Weather(weather::fetch(city.as_deref()))).is_err()
            {
                return;
            }
            std::thread::sleep(Duration::from_secs(600));
        });
    }
    {
        let tx = aux_tx.clone();
        std::thread::spawn(move || loop {
            let on = config::load_config()
                .map(|c| module_on(&c, "tokens"))
                .unwrap_or(true);
            if on {
                let rep = crate::providers::tokens::fetch_token_report();
                if tx.send(AuxMsg::Tokens(rep)).is_err() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(60));
        });
    }
    // Sysmon (CPU/RAM/mic/cam) y descargas cada 2 s: sondeo barato de /proc.
    {
        let tx = aux_tx.clone();
        std::thread::spawn(move || {
            let mut last_cpu = None;
            loop {
                let s = sysmon::sample(&mut last_cpu);
                let on = config::load_config()
                    .map(|c| module_on(&c, "downloads"))
                    .unwrap_or(true);
                if tx.send(AuxMsg::Sys(s)).is_err() {
                    return;
                }
                if on && tx.send(AuxMsg::Down(downloads::newest())).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    // TRM dólar cada hora.
    {
        let tx = aux_tx.clone();
        std::thread::spawn(move || loop {
            let on = config::load_config()
                .map(|c| module_on(&c, "forex"))
                .unwrap_or(true);
            if on && tx.send(AuxMsg::Forex(forex::usd_cop())).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(3600));
        });
    }
    // Portapapeles cada 2 s (solo texto, filtra secretos).
    {
        let tx = aux_tx.clone();
        std::thread::spawn(move || {
            let mut last: Option<String> = None;
            loop {
                let on = config::load_config()
                    .map(|c| module_on(&c, "clipboard"))
                    .unwrap_or(true);
                if on {
                    if let Some(t) = clipboard::read() {
                        if last.as_deref() != Some(t.as_str()) {
                            last = Some(t.clone());
                            if !clipboard::looks_secret(&t)
                                && tx.send(AuxMsg::Clip(Some(t))).is_err()
                            {
                                return;
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    let u = ui.clone();
    glib::timeout_add_seconds_local(1, move || {
        let mut dirty = false;
        while let Ok(m) = aux_rx.try_recv() {
            match m {
                AuxMsg::Weather(w) => {
                    u.state.borrow_mut().weather = w;
                    dirty = true;
                }
                AuxMsg::Tokens(t) => {
                    u.state.borrow_mut().token_report = t;
                    dirty = true;
                }
                AuxMsg::Sys(s) => {
                    let mut st = u.state.borrow_mut();
                    dirty |= st.page == Page::System
                        || (st.sys.mic_on, st.sys.cam_on) != (s.mic_on, s.cam_on);
                    st.sys = s;
                }
                AuxMsg::Down(d) => {
                    let mut st = u.state.borrow_mut();
                    if st.last_dl != d {
                        st.last_dl = d;
                        dirty = true;
                    }
                }
                AuxMsg::Forex(v) => {
                    u.state.borrow_mut().trm = v;
                    dirty = true;
                }
                AuxMsg::Clip(Some(t)) => {
                    let mut st = u.state.borrow_mut();
                    if clipboard::push_history(&mut st.clip, t) {
                        dirty = true;
                    }
                }
                AuxMsg::Clip(None) => {}
            }
        }
        if dirty {
            render(&u);
        }
        glib::ControlFlow::Continue
    });

    // Drenado de resultados de acciones rápidas y dev (400 ms).
    let u = ui.clone();
    glib::timeout_add_local(Duration::from_millis(400), move || {
        let dev_msgs: Vec<dev::DevMsg> = u.dev_rx.borrow().try_iter().collect();
        for m in dev_msgs {
            dev::apply(&u, m);
        }
        let quick_msgs: Vec<QuickMsg> = u.quick_rx.borrow().try_iter().collect();
        for m in quick_msgs {
            match m {
                QuickMsg::State(s) => {
                    u.state.borrow_mut().quick = s;
                    render(&u);
                }
                QuickMsg::Flash(t) => flash(&u, t, 3),
                QuickMsg::Err(e) => flash(&u, format!("⚠ {e}"), 5),
            }
        }
        glib::ControlFlow::Continue
    });

    let motion = EventControllerMotion::new();
    let u = ui.clone();
    motion.connect_leave(move |_| {
        let mut st = u.state.borrow_mut();
        st.expanded = false;
        st.confirm_kill = None;
        st.confirm_logout = false;
        drop(st);
        render(&u);
    });
    window.add_controller(motion);
    // Solo la píldora expande: si lo hiciera toda la ventana, las burbujas
    // desaparecerían antes de poder pulsarlas.
    let motion = EventControllerMotion::new();
    let u = ui.clone();
    motion.connect_enter(move |_, _, _| {
        u.state.borrow_mut().expanded = true;
        render(&u);
    });
    ui.pill.add_controller(motion);

    render(&ui);
}

/// Un Entry con foco protegido: el texto vive en `on_change` (State) y el
/// refresco de filas se pospone hasta perder el foco.
pub(super) fn entry(
    ui: &Rc<Ui>,
    text: &str,
    placeholder: &str,
    on_change: impl Fn(&str) + 'static,
) -> Entry {
    let e = Entry::new();
    e.set_text(text);
    e.set_placeholder_text(Some(placeholder));
    e.set_hexpand(true);
    let f = gtk4::EventControllerFocus::new();
    {
        let u = ui.clone();
        f.connect_enter(move |_| u.input_focused.set(true));
    }
    {
        let u = ui.clone();
        f.connect_leave(move |_| {
            u.input_focused.set(false);
            if u.pending_render.take() {
                render(&u);
            }
        });
    }
    e.add_controller(f);
    e.connect_changed(move |e| on_change(&e.text()));
    e
}

/// Slider con throttle (150 ms) y guardia de refresco durante el arrastre.
pub(super) fn slider(ui: &Rc<Ui>, value: u8, max: u8, set: impl Fn(u8) + 'static) -> Scale {
    let s = Scale::with_range(Orientation::Horizontal, 0.0, f64::from(max), 1.0);
    s.set_hexpand(true);
    s.set_draw_value(false);
    let set = Rc::new(set);
    let last = Rc::new(Cell::new(Instant::now()));
    let updating = Rc::new(Cell::new(false));
    {
        let set = set.clone();
        let last = last.clone();
        let upd = updating.clone();
        s.connect_value_changed(move |sc| {
            if upd.get() {
                return;
            }
            if last.get().elapsed() >= Duration::from_millis(150) {
                last.set(Instant::now());
                set(sc.value().round().clamp(0.0, f64::from(max)) as u8);
            }
        });
    }
    let g = gtk4::GestureClick::new();
    {
        let u = ui.clone();
        g.connect_pressed(move |_, _, _, _| u.input_focused.set(true));
    }
    {
        let u = ui.clone();
        let set = set.clone();
        g.connect_released(move |gest, _, _, _| {
            u.input_focused.set(false);
            if let Some(w) = gest.widget() {
                if let Ok(sc) = w.downcast::<Scale>() {
                    set(sc.value().round().clamp(0.0, f64::from(max)) as u8);
                }
            }
            if u.pending_render.take() {
                render(&u);
            }
        });
    }
    s.add_controller(g);
    updating.set(true);
    s.set_value(f64::from(value));
    updating.set(false);
    s
}

/// Acción de ajustes rápidos en hilo de fondo: flash ✓ o ⚠ por el canal,
/// y sondeo inmediato del estado si la pestaña sigue visible.
pub(super) fn quick_action(
    ui: &Rc<Ui>,
    f: impl FnOnce() -> Result<(), String> + Send + 'static,
    ok: &str,
) {
    let tx = ui.quick_out.clone();
    let ok = ok.to_string();
    std::thread::spawn(move || {
        let msg = match f() {
            Ok(()) => QuickMsg::Flash(format!("✓ {ok}")),
            Err(e) => QuickMsg::Err(e),
        };
        let _ = tx.send(msg);
    });
    let visible = {
        let st = ui.state.borrow();
        st.expanded && quick_visible(st.page)
    };
    let _ = ui.quick_ctl.send(visible);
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

/// Actividades en curso (texto corto, página que la detalla).
fn activities(st: &State) -> Vec<(String, Page)> {
    let mut acts = Vec::new();
    if st.sys.mic_on {
        acts.push(("🎙".into(), Page::System));
    }
    if st.sys.cam_on {
        acts.push(("📷".into(), Page::System));
    }
    if st.rec.is_some() {
        acts.push(("⏺".into(), Page::Actions));
    }
    if let Some((name, t)) = &st.last_dl {
        if t.elapsed().is_ok_and(|d| d.as_secs() < 60) {
            acts.push((format!("⬇ {name}"), Page::Downloads));
        }
    }
    if let Some(end) = st.timer_end {
        let left = mmss(end.saturating_duration_since(Instant::now()));
        acts.push((format!("⏱ {left}"), Page::More));
    }
    if let Some(t) = st.track.as_ref().filter(|t| t.playing) {
        acts.push((format!("♪ {}", t.title), Page::Media));
    }
    let ci_failed = st.gh.values().filter(|g| g.ci == repos::Ci::Failed).count();
    if ci_failed > 0 {
        acts.push((format!("CI✗ {ci_failed}"), Page::Github));
    }
    acts
}

fn render(ui: &Rc<Ui>) {
    // Hora para el resumen en reposo (siempre visible, como la barra de GNOME).
    let hhmm = hhmm_now(ui);
    // Fase1: resumen, visibilidad y animaciones (borrow corto).
    let (just_expanded, just_collapsed, expanded, page, dot_on, bubble_l, bubble_r) = {
        let mut st = ui.state.borrow_mut();
        let just_expanded = st.expanded && !st.prev_expanded;
        let just_collapsed = !st.expanded && st.prev_expanded;
        st.prev_expanded = st.expanded;

        // Prioridad en reposo: aviso > mic/cam > descarga > timer > música > CI > base
        let alert = st.alert.as_ref().filter(|(_, until)| Instant::now() < *until);
        let acts = activities(&st);
        let summary = if let Some((text, _)) = alert {
            text.clone()
        } else if acts.is_empty() {
            format!("{hhmm} · {} puertos · {} repos", st.ports.len(), st.repos.len())
        } else {
            let parts: Vec<_> = acts.iter().map(|(t, _)| t.as_str()).collect();
            format!("{hhmm} · {}", parts.join(" · "))
        };
        ui.summary.set_text(&summary);
        ui.summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        ui.summary.set_max_width_chars(28);
        // Punto azul: PR abiertas o commits por bajar/subir
        let prs = st.gh.values().map(|g| g.prs.len()).sum::<usize>();
        let dot_on = prs > 0 || st.repos.iter().any(|r| r.ahead > 0 || r.behind > 0);
        // Burbujas laterales
        let bubble_r = st
            .quick
            .bt_devices
            .iter()
            .find(|d| d.connected)
            .map(|d| d.name.clone());
        let bubble_l = (acts.len() > 1).then(|| format!("+{}", acts.len()));
        (
            just_expanded,
            just_collapsed,
            st.expanded,
            st.page,
            dot_on,
            bubble_l,
            bubble_r,
        )
    };

    ui.dot.set_visible(dot_on && !expanded);
    ui.bubble_l.set_visible(!expanded && bubble_l.is_some());
    if let Some(t) = &bubble_l {
        ui.bubble_l.set_label(t);
    }
    ui.bubble_r.set_visible(!expanded && bubble_r.is_some());
    if let Some(n) = &bubble_r {
        ui.bubble_r
            .set_tooltip_text(Some(&format!("{n} · abrir Bluetooth")));
    }

    if just_expanded || just_collapsed {
        sync_visibility(ui);
    }

    ui.scroll.set_visible(expanded);
    // Expandida, el detalle ya muestra todo: el resumen solo repetiría la canción
    ui.summary.set_visible(!expanded);
    if expanded {
        ui.pill.add_css_class("expanded");
        // Tarjeta a todo el ancho; en reposo la píldora se encoge a su texto.
        ui.pill.set_halign(Align::Fill);
        ui.pill.set_valign(Align::Fill);
        ui.pill.set_size_request(W - 8, -1); // menos el margen CSS
    } else {
        ui.pill.remove_css_class("expanded");
        ui.pill.set_halign(Align::Center);
        ui.pill.set_valign(Align::Center);
        ui.pill.set_size_request(-1, -1);
    }
    if !expanded {
        animate_height(ui, H_COLLAPSED);
        crate::providers::backend::recenter_x11(); // no-op fuera de X11
        return;
    }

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

    // Un Entry/Slider tiene el foco: no reconstruir (se pierde la selección);
    // el texto vive en State y el refresco se hace al salir del foco.
    if ui.input_focused.get() {
        ui.pending_render.set(true);
        return;
    }

    while let Some(child) = ui.detail.first_child() {
        ui.detail.remove(&child);
    }
    if page != Page::Home {
        page_head(ui, page);
    }
    match page {
        Page::Home => home::build(ui),
        Page::Wifi => quick::wifi_page(ui),
        Page::Bt => quick::bt_page(ui),
        Page::Sound => quick::sound_page(ui),
        Page::Media => media_page(ui),
        Page::Dev => dev::build(ui),
        Page::Github => dev::github(ui),
        Page::Ports => dev::ports(ui),
        Page::Tokens => tokens::build(ui),
        Page::Weather => weather_page(ui),
        Page::System => misc::system(ui),
        Page::Downloads => misc::downloads(ui),
        Page::Clipboard => misc::clipboard(ui),
        Page::Actions => misc::actions(ui),
        Page::Functions => misc::functions(ui),
        Page::Tasks => misc::tasks(ui),
        Page::More => more_page(ui),
    }

    // Como un menú de GNOME: la tarjeta crece justo lo que pide el contenido
    // (con tope H_EXPANDED; lo que sobra pasa a scroll).
    let (_, natural, _, _) = ui.detail.measure(Orientation::Vertical, W - 60);
    let scroll_h = natural.min(H_EXPANDED - EXPANDED_CHROME);
    ui.scroll.set_size_request(-1, scroll_h);
    let target = (scroll_h + EXPANDED_CHROME).clamp(H_COLLAPSED + 60, H_EXPANDED);
    animate_height(ui, target);
    crate::providers::backend::recenter_x11(); // no-op fuera de X11
}

/// Sondeos activos según la página visible (ahorro de CPU en reposo).
fn sync_visibility(ui: &Rc<Ui>) {
    let (expanded, page) = {
        let st = ui.state.borrow();
        (st.expanded, st.page)
    };
    let _ = ui.quick_ctl.send(expanded && quick_visible(page));
    let _ = ui.media_ctl.send(expanded && media_visible(page));
    let _ = ui.dev_ctl.send(expanded && matches!(page, Page::Dev | Page::Github));
}

/// La página de inicio y las de ajustes rápidos usan el sondeo de quick.
fn quick_visible(page: Page) -> bool {
    matches!(page, Page::Home | Page::Wifi | Page::Bt | Page::Sound)
}

/// Solo la página Música necesita la posición cada segundo; Inicio se
/// actualiza con los cambios que llegan del sondeo lento.
fn media_visible(page: Page) -> bool {
    page == Page::Media
}

/// Módulos que se pueden apagar en «Funciones».
const NEW_MODS: [&str; 5] = ["weather", "tokens", "forex", "clipboard", "downloads"];
/// Marca en modules_active: el usuario ya eligió, aunque los apagara todos.
const MODS_CHOSEN: &str = "funciones";

/// Gate de «Funciones»: una config sin módulos nuevos (weather/tokens/forex/
/// clipboard/downloads) significa "todo activo" para no romper configs viejas.
fn module_on(cfg: &Config, name: &str) -> bool {
    let has = |m: &str| cfg.modules_active.iter().any(|x| x == m);
    if !has(MODS_CHOSEN) && !NEW_MODS.iter().any(|m| has(m)) {
        return true;
    }
    has(name)
}

fn set_module(cfg: &mut Config, name: &str, on: bool) {
    let active: Vec<&str> = NEW_MODS
        .into_iter()
        .filter(|m| if *m == name { on } else { module_on(cfg, m) })
        .collect();
    cfg.modules_active
        .retain(|x| x != MODS_CHOSEN && !NEW_MODS.contains(&x.as_str()));
    cfg.modules_active.push(MODS_CHOSEN.into());
    cfg.modules_active.extend(active.into_iter().map(String::from));
}

/// Fase del ciclo: 4 bloques de trabajo con descansos cortos y uno largo.
fn pomodoro_phase(step: u32) -> (&'static str, u64) {
    match step % 8 {
        7 => ("☕ Descanso largo", 15),
        s if s % 2 == 1 => ("☕ Descanso", 5),
        _ => ("🍅 Trabajo", 25),
    }
}

/// Arranca la fase `step` y devuelve el aviso.
fn start_pomodoro(st: &mut State, step: u32) -> String {
    let (name, mins) = pomodoro_phase(step);
    st.pomodoro = Some(step);
    st.timer_end = Some(Instant::now() + Duration::from_secs(mins * 60));
    format!("{name} · {mins} min")
}

/// Hora actual respetando el formato 24/12 h de la config.
fn hhmm_now(ui: &Rc<Ui>) -> String {
    let fmt = if ui.cfg.borrow().hour24 { "%H:%M" } else { "%I:%M %p" };
    glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format(fmt).ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Abre una página desde la píldora colapsada.
fn open_page(ui: &Rc<Ui>, page: Page) {
    {
        let mut st = ui.state.borrow_mut();
        st.page = page;
        st.expanded = true;
    }
    render(ui);
}

pub(super) fn set_page(ui: &Rc<Ui>, page: Page) {
    if ui.state.borrow().page == page {
        return;
    }
    ui.state.borrow_mut().page = page;
    sync_visibility(ui);
    render(ui);
}

/// Cabecera de una subpágina: flecha de volver + título.
fn page_head(ui: &Rc<Ui>, page: Page) {
    let head = GtkBox::new(Orientation::Horizontal, 6);
    head.add_css_class("page-head");
    let back = Button::new();
    back.add_css_class("flat");
    back.set_tooltip_text(Some("Volver al inicio"));
    back.set_child(Some(&gtk4::Image::from_icon_name("go-previous-symbolic")));
    let u = ui.clone();
    back.connect_clicked(move |_| set_page(&u, Page::Home));
    let title = label(page.title());
    title.add_css_class("page-title");
    head.append(&back);
    head.append(&title);
    ui.detail.append(&head);
}

/// Página Clima: datos actuales de Open-Meteo y cambio de ciudad.
fn weather_page(ui: &Rc<Ui>) {
    let w = ui.state.borrow().weather.clone();
    let card = section("CLIMA");
    match &w {
        Some(w) => {
            let big = label(&format!("{} {:.0}°C", weather::emoji(w.code), w.temp_c));
            big.add_css_class("bigclock");
            card.append(&big);
            card.append(&label(&format!("📍 {}", w.city)));
            card.append(&label(&format!(
                "💧 {}% humedad · 💨 {:.0} km/h",
                w.humidity, w.wind_kmh
            )));
        }
        None => card.append(&label("sin datos (revisa red/curl)")),
    }
    ui.detail.append(&card);

    let card2 = section("CIUDAD");
    let current = ui.cfg.borrow().city.clone().unwrap_or_default();
    let u = ui.clone();
    let e = entry(ui, &current, "ej. Bogotá", move |txt| {
        let txt = txt.trim();
        let mut cfg = u.cfg.borrow_mut();
        cfg.city = if txt.is_empty() { None } else { Some(txt.to_string()) };
        drop(cfg);
        if let Some(c) = u.cfg.borrow().clone().city {
            let tx = u.aux_out.clone();
            std::thread::spawn(move || {
                let _ = tx.send(AuxMsg::Weather(weather::fetch(Some(&c))));
            });
        }
        let _ = config::save(&u.cfg.borrow());
    });
    card2.append(&e);
    let u = ui.clone();
    card2.append(&button(&u, "↻ Actualizar ahora", "Consultar Open-Meteo", move |ui| {
        let city = ui.cfg.borrow().city.clone();
        let tx = ui.aux_out.clone();
        std::thread::spawn(move || {
            let _ = tx.send(AuxMsg::Weather(weather::fetch(city.as_deref())));
        });
    }));
    ui.detail.append(&card2);
}

/// Página «Más»: herramientas (sistema, descargas, portapapeles, acciones,
/// funciones) y estado (batería, temporizador, autostart).
fn more_page(ui: &Rc<Ui>) {
    let card = section("HERRAMIENTAS");
    for (text, tip, page) in [
        ("🖥 Sistema", "CPU, RAM, mic/cámara y dólar", Page::System),
        ("⬇ Descargas", "Últimas descargas", Page::Downloads),
        ("📋 Portapapeles", "Historial de copiado", Page::Clipboard),
        ("🎬 Acciones", "Captura, grabación, bloqueo, modo avión", Page::Actions),
        ("⚙ Funciones", "Activar/desactivar módulos y formato 24 h", Page::Functions),
    ] {
        card.append(&button(ui, text, tip, move |ui| set_page(ui, page)));
    }
    ui.detail.append(&card);

    let (bat, timer) = {
        let st = ui.state.borrow();
        (st.battery, st.timer_end)
    };
    let card = section("ESTADO");
    card.append(&status_row(ui, bat, timer));
    let pomodoro = ui.state.borrow().pomodoro;
    let text = match pomodoro {
        Some(step) => format!("{} · saltar", pomodoro_phase(step).0),
        None => "🍅 Iniciar Pomodoro".into(),
    };
    card.append(&button(ui, &text, "25 min de trabajo, 5 de descanso", move |ui| {
        let text = start_pomodoro(&mut ui.state.borrow_mut(), pomodoro.map_or(0, |s| s + 1));
        flash(ui, text, 3);
    }));
    ui.detail.append(&card);
}

/// Página ♪: controles + progreso + otros reproductores.
fn media_page(ui: &Rc<Ui>) {
    let (track, players) = {
        let st = ui.state.borrow();
        (st.track.clone(), st.players.clone())
    };
    match &track {
        Some(t) => {
            let card = section("REPRODUCIENDO");
            card.append(&media_row(ui, t));
            if let Some(pb) = track_progress(t) {
                card.append(&pb);
            }
            ui.detail.append(&card);
        }
        None => ui.detail.append(&label("sin reproducción")),
    }
    if players.len() > 1 {
        let card = section("REPRODUCTORES");
        for (name, status) in &players {
            let short = name
                .strip_prefix("org.mpris.MediaPlayer2.")
                .unwrap_or(name);
            card.append(&label(&format!("{short} · {status}")));
        }
        ui.detail.append(&card);
    }
}

/// Barra de progreso de la canción actual (si el reproductor informa duración).
pub(super) fn track_progress(t: &media::Track) -> Option<ProgressBar> {
    if t.len_us == 0 {
        return None;
    }
    let pb = ProgressBar::new();
    pb.set_fraction((t.pos_us as f64 / t.len_us as f64).clamp(0.0, 1.0));
    let fmt = |us: u64| mmss(Duration::from_secs(us / 1_000_000));
    pb.set_tooltip_text(Some(&format!(
        "{} / {}",
        fmt(t.pos_us),
        fmt(t.len_us)
    )));
    Some(pb)
}

/// Reloj y fecha en español (sin depender del locale del sistema).
fn update_clock(ui: &Rc<Ui>) {
    let Ok(now) = glib::DateTime::now_local() else {
        return;
    };
    let fmt = if ui.cfg.borrow().hour24 { "%H:%M" } else { "%I:%M %p" };
    let hhmm = now.format(fmt).map(|s| s.to_string()).unwrap_or_default();
    ui.clock.set_text(&hhmm);
    const DIAS: [&str; 7] = [
        "Lunes",
        "Martes",
        "Miércoles",
        "Jueves",
        "Viernes",
        "Sábado",
        "Domingo",
    ];
    const MESES: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    let wd = (now.day_of_week().clamp(1, 7) - 1) as usize;
    let mes = (now.month().clamp(1, 12) - 1) as usize;
    ui.date.set_text(&format!(
        "{} {} de {}",
        DIAS[wd],
        now.day_of_month(),
        MESES[mes]
    ));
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

pub(super) fn port_row(ui: &Rc<Ui>, p: &ports::ProcessRecipe, confirming: bool) -> GtkBox {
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
pub(super) fn flash(ui: &Rc<Ui>, text: impl Into<String>, secs: u64) {
    let text = text.into();
    let d = Duration::from_secs(secs);
    ui.state.borrow_mut().alert = Some((text, Instant::now() + d));
    render(ui);
    let u = ui.clone();
    glib::timeout_add_local_once(d + Duration::from_millis(50), move || render(&u));
}

pub(super) fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub(super) fn status_row(ui: &Rc<Ui>, bat: Option<system::Battery>, timer: Option<Instant>) -> GtkBox {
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
            let mut st = ui.state.borrow_mut();
            st.timer_end = None;
            st.pomodoro = None;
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

pub(super) fn media_row(ui: &Rc<Ui>, t: &media::Track) -> GtkBox {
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
        ("media-skip-backward-symbolic", "Anterior", "Previous"),
        (
            if t.playing {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            },
            "Reproducir/pausar",
            "PlayPause",
        ),
        ("media-skip-forward-symbolic", "Siguiente", "Next"),
    ] {
        let player = t.player.clone();
        row.append(&icon_button(ui, icon, tip, move |_| {
            let player = player.clone();
            in_background(move || media::command(&player, method))
        }));
    }
    row
}

pub(super) fn open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|mut c| {
            std::thread::spawn(move || c.wait());
        })
        .map_err(|e| format!("xdg-open: {e}"))
}

pub(super) fn stopped_row(ui: &Rc<Ui>, r: &Recipe) -> GtkBox {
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
pub(super) fn button(ui: &Rc<Ui>, text: &str, tip: &str, action: impl Fn(&Rc<Ui>) + 'static) -> Button {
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

/// Igual que `button` pero con un icono simbólico.
pub(super) fn icon_button(
    ui: &Rc<Ui>,
    icon: &str,
    tip: &str,
    action: impl Fn(&Rc<Ui>) + 'static,
) -> Button {
    let b = Button::new();
    b.set_tooltip_text(Some(tip));
    b.set_valign(Align::Center);
    b.add_css_class("flat");
    let ic = gtk4::Image::from_icon_name(icon);
    ic.set_pixel_size(16);
    b.set_child(Some(&ic));
    let ui = ui.clone();
    b.connect_clicked(move |_| {
        action(&ui);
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
pub(super) fn in_background(f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = f() {
            eprintln!("ERROR {e}");
        }
    });
}

pub(super) fn label(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l
}

/// Sección con cabecera: tarjeta `.card` + título `.sec-title`.
/// Se le añaden las filas y luego se agrega a `detail`.
pub(super) fn section(title: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("card");
    let head = label(title);
    head.add_css_class("sec-title");
    card.append(&head);
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_toggle() {
        let mut cfg = Config {
            modules_active: vec!["ports".into()],
            ..Default::default()
        };
        assert!(module_on(&cfg, "weather"));
        set_module(&mut cfg, "weather", false);
        assert!(!module_on(&cfg, "weather"));
        assert!(module_on(&cfg, "tokens"));
        for m in NEW_MODS {
            set_module(&mut cfg, m, false);
        }
        // apagarlos todos no equivale a "config vieja"
        assert!(NEW_MODS.iter().all(|m| !module_on(&cfg, m)));
        assert!(cfg.modules_active.contains(&"ports".to_string()));
        set_module(&mut cfg, "forex", true);
        assert!(module_on(&cfg, "forex"));
    }

    #[test]
    fn pomodoro_cycle() {
        let mins: Vec<u64> = (0..9).map(|s| pomodoro_phase(s).1).collect();
        assert_eq!(mins, [25, 5, 25, 5, 25, 5, 25, 15, 25]);
    }

    #[test]
    fn ramp_steps_and_clamps() {
        assert_eq!(step_toward(56, 420, 40), 96);
        assert_eq!(step_toward(400, 420, 40), 420);
        assert_eq!(step_toward(420, 56, 40), 380);
        assert_eq!(step_toward(76, 56, 40), 56);
        assert_eq!(step_toward(420, 420, 40), 420);
    }
}
