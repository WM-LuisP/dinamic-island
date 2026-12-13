//! Estado y servicios compartidos por las islas de todas las pantallas, y los avisos que muestran.
use crate::config::Config;
use crate::services::{downloads, fx, netmon, presence, recorder, reminders, sysmon, tokens};
use crate::services::{audio, audio::AudioWatch, clip::Clip, media::Media, media::Track, media::Volume, modes::Drives, modes::Modes,
                      net::Bluetooth, net::Radios, net::Wifi, notify, notify::Notif, notify::Notifications, pomodoro::Phase,
                      pomodoro::Pomodoro, power, power::Battery, presence::Presence, servers::Servers, weather::Hour, weather::Weather};
use crate::services::deploys::{Deploy, Deploys};
use crate::services::ghaccounts::GhAccounts;
use crate::services::gitwatch::{GitWatch, Status};
use crate::services::github::{GitHub, InboxPayload, Pr};
use crate::util::*;
use crate::window::Win;
use gtk::gdk_pixbuf::{Pixbuf, PixbufLoader};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Kind {
    #[default]
    Pill,
    Card,
    Volume,
}

/// Lo que muestra la píldora un momento.
#[derive(Clone, Default)]
pub struct Event {
    pub kind: Kind,
    pub icon: String,
    pub accent: Option<&'static str>,
    pub text: String,
    pub right: String,
    pub right_accent: Option<&'static str>,
    pub app: String,
    pub title: String,
    pub body: String,
    pub pixbuf: Option<Pixbuf>,
    pub action: Option<Rc<dyn Fn()>>,
    pub value: f64,
    pub muted: bool,
    pub until: f64,
}

/// Lo que cambia cada segundo, para las páginas y la píldora.
pub struct Live {
    pub media: Option<Track>,
    pub playing: bool,
    pub timer_left: Option<f64>,
}

pub struct Core {
    pub app: gtk::Application,
    pub layer: bool,
    pub wayland: bool,
    pub session: gio::DBusConnection,
    pub system: Option<gio::DBusConnection>,
    pub cfg: RefCell<Config>,
    pub dock: Cell<(&'static str, f64)>,
    pub windows: RefCell<Vec<&'static Win>>,
    ver: RefCell<HashMap<&'static str, u64>>,
    dirty: Cell<bool>,
    minute: Cell<u64>,
    pub media: RefCell<Option<Track>>,
    pub art: RefCell<Option<Pixbuf>>,
    art_url: RefCell<String>,
    art_cache: RefCell<HashMap<String, Option<Pixbuf>>>,
    pub event: RefCell<Option<Event>>,
    pub timer_end: Cell<Option<f64>>,
    pub timer_total: Cell<f64>,
    pub alert_until: Cell<f64>,
    pub notifs: RefCell<Vec<Rc<Notif>>>,
    pub unread: Cell<usize>,
    pub ms_unread: Cell<usize>,
    pub locked: Cell<bool>,
    pub mpris: Media,
    pub volume: Volume,
    pub battery: Battery,
    pub notif: Notifications,
    pub clip: Clip,
    pub bt: Bluetooth,
    pub wifi: Wifi,
    pub radios: Radios,
    pub modes: Modes,
    pub drives: Drives,
    pub weather: Weather,
    pub pomo: RefCell<Pomodoro>,
    pub audio: AudioWatch,
    pub sysmon: sysmon::SysMon,
    pub netmon: netmon::NetMon,
    pub downloads: downloads::Downloads,
    pub reminders: reminders::Reminders,
    pub fx: fx::Fx,
    pub recorder: recorder::Recorder,
    pub servers: Servers,
    pub git: GitWatch,
    pub gh_accounts: GhAccounts,
    pub gh_services: RefCell<HashMap<String, Rc<RefCell<GitHub>>>>,
    pub deploys: Deploys,
    pub presence: Presence,
    pub tokens: tokens::Tokens,
}

thread_local!(static CORE: OnceCell<&'static Core> = const { OnceCell::new() });

/// El núcleo, único y solo desde el hilo de GTK.
pub fn core() -> &'static Core {
    CORE.with(|c| *c.get().expect("núcleo sin arrancar"))
}

impl Core {
    pub fn start(app: &gtk::Application, layer: bool, wayland: bool) -> Result<(), glib::Error> {
        let session = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)?;
        let cfg = Config::load();
        let pomo = Pomodoro::new(&cfg.data["pomodoro"]);
        let c: &'static Core = Box::leak(Box::new(Core {
            app: app.clone(), layer, wayland, session, system: gio::bus_get_sync(gio::BusType::System, None::<&gio::Cancellable>).ok(),
            cfg: RefCell::new(cfg), dock: Cell::new(("top", 0.5)), windows: RefCell::default(), ver: RefCell::default(),
            dirty: Cell::default(), minute: Cell::default(), media: RefCell::default(), art: RefCell::default(), art_url: RefCell::default(),
            art_cache: RefCell::default(), event: RefCell::default(), timer_end: Cell::default(), timer_total: Cell::default(),
            alert_until: Cell::default(), notifs: RefCell::default(), unread: Cell::default(), ms_unread: Cell::default(),
            locked: Cell::default(), mpris: Media::default(), volume: Volume::default(), battery: Battery::default(),
            notif: Notifications::default(), clip: Clip::default(), bt: Bluetooth::default(), wifi: Wifi::default(),
            radios: Radios::default(), modes: Modes::default(), drives: Drives::new(), weather: Weather::default(),
            pomo: RefCell::new(pomo), audio: AudioWatch::default(),
            sysmon: sysmon::SysMon::default(), netmon: netmon::NetMon::default(), downloads: downloads::Downloads::default(), reminders: reminders::Reminders::default(), fx: fx::Fx::default(), recorder: recorder::Recorder::default(),
            servers: Servers::default(),
            git: GitWatch::default(),
            gh_accounts: GhAccounts::default(),
            gh_services: RefCell::default(),
            deploys: Deploys::default(),
            presence: Presence::default(),
            tokens: tokens::Tokens::default(),
        }));
        CORE.with(|k| k.set(c).ok().expect("el núcleo arranca una sola vez"));
        c.sync_features();
        // lo que decide qué casillas lleva Inicio va antes de crear las ventanas
        c.battery.start();
        c.modes.start();
        c.notif.detect(&c.session);

        let display = gdk::Display::default().expect("sin pantalla");
        display.connect_monitor_added(|_, m| core().add_window(m));
        display.connect_monitor_removed(|_, m| core().remove_window(m));
        for m in (0..display.n_monitors()).filter_map(|i| display.monitor(i)) {
            c.add_window(&m);
        }
        c.volume.start();
        c.wifi.start();
        c.bt.start();
        c.radios.refresh();
        c.drives.start();
        c.notif.start();
        c.clip.start();
        c.weather.start();
        c.audio.start();
        c.sysmon.start();
        c.netmon.start();
        c.downloads.start();
        c.servers.start();
        c.git.start();
        c.gh_accounts.load();
        c.deploys.start();
        crate::util::every(crate::services::github::EVERY_MS, || {
            if core().feature("github") { let g = core().github(); crate::services::github::refresh(&g); }
        });
        c.reminders.load();
        c.fx.start();
        c.presence.start();
        c.tokens.start();
        power::watch_lock();
        c.tick();
        every(1000, || core().tick());
        if std::env::var("ISLA_NO_WELCOME").as_deref() != Ok("1") {
            after(900, || core().welcome(false));
        }
        Ok(())
    }

    // ── ventanas ──
    fn add_window(&self, m: &gdk::Monitor) {
        if !self.windows.borrow().iter().any(|w| w.monitor == *m) {
            let w = Win::create(m);
            if self.locked.get() {
                w.gtk.hide();
            }
            self.windows.borrow_mut().push(w);
        }
    }

    fn remove_window(&self, m: &gdk::Monitor) {
        self.windows.borrow_mut().retain(|w| {
            let gone = w.monitor == *m;
            if gone {
                w.close();
            }
            !gone
        });
    }

    /// Copia: refrescar puede abrir o cerrar ventanas.
    pub fn wins(&self) -> Vec<&'static Win> {
        self.windows.borrow().clone()
    }

    pub fn set_dock(&self, edge: &'static str, pos: f64) {
        self.dock.set((edge, pos.clamp(0.0, 1.0)));
        for w in self.wins() {
            w.dock_changed();
        }
    }

    // ── funciones activables ──
    pub fn feature(&self, name: &str) -> bool {
        self.cfg.borrow().feature(name)
    }

    /// Copia a los hilos y al formato de hora las funciones que consultan.
    fn sync_features(&self) {
        H24.store(self.feature("clock24"), Ordering::Relaxed);
        audio::AUDIO_ON.store(self.feature("audio"), Ordering::Relaxed);
        sysmon::ON.store(self.feature("sysmon"), Ordering::Relaxed);
        audio::PRIVACY_ON.store(self.feature("privacy"), Ordering::Relaxed);
    }

    pub fn set_feature(&'static self, name: &str, on: bool) {
        self.cfg.borrow_mut().set_feature(name, on);
        self.sync_features();
        if on && name == "weather" {
            self.weather.refresh();
        } else if on && name == "fx" {
            self.fx.refresh();
        } else if on && name == "github" {
            let g = self.github(); crate::services::github::refresh(&g);
        } else if on && name == "deploys" {
            self.deploys.refresh();
        }
        self.changed("features");
    }

    // ── GitHub por cuenta ──
    /// Servicio GitHub de la cuenta elegida; cada cuenta guarda sus propias PR, bandeja y avisos.
    pub fn github(&'static self) -> Rc<RefCell<GitHub>> {
        let login = self.gh_accounts.current();
        let key = login.clone().unwrap_or_default();
        if let Some(g) = self.gh_services.borrow().get(&key) { return g.clone(); }
        // se registra ANTES de la primera consulta: esa consulta redibuja la ventana, que vuelve a pedir
        let gh = Rc::new(RefCell::new(GitHub::new(login)));
        self.gh_services.borrow_mut().insert(key, gh.clone());
        crate::services::github::refresh(&gh);
        gh
    }

    pub fn switch_github_account(&'static self, login: &str, done: impl FnOnce(bool, String) + 'static) {
        match self.gh_accounts.set_current(login) {
            Err(e) => done(false, e),
            Ok(()) => {
                let gh = self.github(); crate::services::github::refresh(&gh);
                self.deploys.reset(); self.git.refresh(true);
                done(true, format!("Ahora usas @{login}"));
            }
        }
    }

    /// Token de la cuenta elegida para los repos suyos; los demás usan las credenciales de git de siempre.
    pub fn git_token(&self, s: &Status) -> Option<String> {
        let slug = s.slug.as_deref()?;
        let login = self.gh_accounts.current()?;
        let gh = self.gh_services.borrow().get(&login).cloned();
        let has_access = gh.is_some_and(|g| g.borrow().has_access(slug));
        if has_access { self.gh_accounts.token(Some(login.as_str())) } else { None }
    }

    pub fn open_github(&self, url: &str) {
        if url.is_empty() {
            if !launch_desktop(GITHUB_APP) { open_web("https://github.com/pulls"); }
        } else { open_web(url); }
    }

    /// Se llama tras re-escanear los repos: ¿hay repos nuevos de los que aún no sabemos si son de esta cuenta?
    pub fn git_changed(&'static self) {
        let slugs: Vec<String> = self.git.repos().iter().filter(|s| s.error.is_none()).filter_map(|s| s.slug.clone()).collect();
        if self.feature("github") {
            match self.gh_accounts.current() {
                None => { let _ = self.github(); }
                Some(login) => {
                    let existing = self.gh_services.borrow().get(&login).cloned();
                    match existing {
                        None => { let _ = self.github(); }
                        Some(g) => {
                            let fresh = g.borrow().unchecked(&slugs);
                            if !fresh.is_empty() {
                                if g.borrow().loading { g.borrow_mut().recheck = true; }
                                else { drop(fresh); crate::services::github::refresh(&g); }
                            }
                        }
                    }
                }
            }
        }
        self.changed("git");
    }

    /// Novedades de GitHub: cada una queda como alerta en la lista de notificaciones de la isla.
    pub fn ev_github(&self, login: &str, kind: &str, p: &Pr) {
        if !self.feature("github") || self.gh_accounts.current().as_deref() != Some(login) { return; }
        let reff = format!("{}#{}", p.repo, p.num);
        let url = p.url.clone();
        let go: Rc<dyn Fn()> = Rc::new(move || core().open_github(&url));
        match kind {
            "new_pr" => self.alert("GitHub · PR nueva", GITHUB_APP, &p.title, &format!("{reff} · {}", p.author), Some(go)),
            "review" => self.alert("GitHub · Revisión pedida", GITHUB_APP, &p.title, &format!("{reff} · {}", p.author), Some(go)),
            "merged" => self.alert("GitHub · PR fusionada", GITHUB_APP, &p.title, &reff, Some(go)),
            "ci" => {
                let good = p.ci.as_deref() == Some("SUCCESS");
                self.alert("GitHub · CI", if good { "emblem-ok-symbolic" } else { "dialog-error-symbolic" },
                           &format!("CI {} · {reff}", if good { "pasó" } else { "falló" }), &p.title, Some(go));
            }
            "decision" => {
                let good = p.review.as_deref() == Some("APPROVED");
                self.alert("GitHub · Revisión", if good { "emblem-ok-symbolic" } else { "document-edit-symbolic" },
                           &format!("{} · {reff}", if good { "Aprobada" } else { "Piden cambios" }), &p.title, Some(go));
            }
            _ => {}
        }
    }

    pub fn ev_github_inbox(&self, login: &str, kind: &str, payload: InboxPayload) {
        if !self.feature("github") || self.gh_accounts.current().as_deref() != Some(login) { return; }
        match kind {
            "inbox" => {
                let InboxPayload::Item(p) = payload else { return };
                let url = p.url.clone();
                let app = format!("GitHub · {}", p.kind).trim_end_matches(" ·").trim().to_owned();
                let body = format!("{} · {}", p.repo, p.reason).trim_matches([' ', '·']).trim().to_owned();
                self.alert(&app, GITHUB_APP, &p.title, &body, Some(Rc::new(move || core().open_github(&url))));
            }
            "inbox_summary" => {
                let InboxPayload::Summary { count, items } = payload else { return };
                let mut repos: Vec<String> = items.iter().map(|i| i.repo.clone()).filter(|r| !r.is_empty()).collect();
                repos.sort(); repos.dedup();
                let more = if repos.len() > 3 { format!(" y {} más", repos.len() - 3) } else { String::new() };
                let listed = repos.iter().take(3).cloned().collect::<Vec<_>>().join(", ") + &more;
                let n = count;
                self.alert("GitHub", GITHUB_APP, &format!("{n} novedad{} sin leer", if n == 1 { "" } else { "es" }), &listed,
                           Some(Rc::new(|| core().open_github("https://github.com/notifications"))));
            }
            _ => {}
        }
    }

    /// Despliegue empezado/terminado (Railway u otras plataformas que informan a GitHub).
    pub fn ev_deploy(&self, kind: &str, d: &Deploy) {
        let where_ = format!("{} · {}", d.name, d.env);
        if kind == "start" {
            self.ev_pill(3.0, "emblem-synchronizing-symbolic", Some("orange"), &format!("Desplegando {where_}"));
        } else if d.state == "SUCCESS" {
            self.ev_pill(5.0, "emblem-ok-symbolic", Some("green"), &format!("Desplegado · {where_}"));
        } else {   // FAILURE | ERROR
            let body = if d.commit.is_empty() { d.repo.clone() } else { d.commit.clone() };
            let url = d.url.clone();
            self.show_event(12.0, Event { kind: Kind::Card, icon: "dialog-error-symbolic".into(), app: "Despliegue fallido".into(),
                title: where_, body, action: Some(Rc::new(move || { let _ = open_web(&url); })), ..Default::default() });
        }
    }

    // ── refresco ──
    pub fn ver(&self, kind: &str) -> u64 {
        self.ver.borrow().get(kind).copied().unwrap_or(0)
    }

    pub fn changed(&self, kind: &'static str) {
        *self.ver.borrow_mut().entry(kind).or_default() += 1;
        self.refresh();
    }

    /// Varios cambios seguidos se dibujan una sola vez, y nunca a mitad de un cambio de estado.
    pub fn refresh(&self) {
        if !self.dirty.replace(true) {
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, || {
                let c = core();
                c.dirty.set(false);
                for w in c.wins() {
                    w.refresh();
                }
                glib::ControlFlow::Break
            });
        }
    }

    fn tick(&'static self) {
        let now = mono();
        if self.timer_end.get().is_some_and(|t| now >= t) {
            self.timer_end.set(None);
            self.alert_until.set(now + 10.0);
            play_sound(&["alarm-clock-elapsed.oga", "complete.oga"]);
        }
        let done = self.pomo.borrow_mut().tick();
        if let Some(prev) = done {
            self.ev_pomo_end(prev);
        }
        self.reminders.tick();
        if self.recorder.active() {
            self.changed("rec");
        }
        // «en 12 min» se actualiza cada minuto
        let minute = (wall() / 60.0) as u64;
        if self.minute.replace(minute) != minute {
            self.changed("reminders");
        }
        self.mpris.poll();
        self.refresh();
    }

    pub fn live(&self) -> Live {
        let media = self.media.borrow().clone();
        Live { playing: media.as_ref().is_some_and(|m| m.playing), media, timer_left: self.timer_end.get().map(|t| t - mono()) }
    }

    pub fn set_media(&self, t: Option<Track>) {
        let url = t.as_ref().map(|t| t.art.clone()).unwrap_or_default();
        if self.media.replace(t.clone()) != t {
            self.refresh();
        }
        if *self.art_url.borrow() == url {
            return;
        }
        *self.art_url.borrow_mut() = url.clone();
        let hit = self.art_cache.borrow().get(&url).cloned();
        if url.is_empty() || hit.is_some() {
            *self.art.borrow_mut() = hit.flatten();
            return self.refresh();
        }
        gio::File::for_uri(&url).load_contents_async(None::<&gio::Cancellable>, move |r| {
            let pb = r.ok().and_then(|(data, _)| {
                let l = PixbufLoader::new();
                let ok = l.write(&data).is_ok();
                (l.close().is_ok() && ok).then(|| l.pixbuf()).flatten()
            });
            let c = core();
            let mut cache = c.art_cache.borrow_mut();
            if cache.len() > 50 {
                cache.clear();
            }
            cache.insert(url.clone(), pb.clone());
            if *c.art_url.borrow() == url {
                *c.art.borrow_mut() = pb;
                c.refresh();
            }
        });
    }

    // ── temporizador ──
    pub fn start_timer(&self, secs: f64) {
        self.timer_total.set(secs);
        self.timer_end.set(Some(mono() + secs));
        self.refresh();
    }

    pub fn stop_timer(&self) {
        self.timer_end.set(None);
        self.refresh();
    }

    pub fn dismiss_alert(&self) {
        self.alert_until.set(0.0);
        self.refresh();
    }

    pub fn pomo_do(&self, f: impl FnOnce(&mut Pomodoro)) {
        f(&mut self.pomo.borrow_mut());
        self.refresh();
    }

    // ── bloqueo: la isla se oculta y el portapapeles se vacía ──
    pub fn set_locked(&'static self, on: bool) {
        if self.locked.replace(on) == on {
            return;
        }
        for w in self.wins() {
            if on {
                w.set_hover(false, None);
            }
            w.gtk.set_visible(!on);
        }
        if on {
            self.clip.clear();
        } else {
            self.welcome(true);
        }
    }

    /// Ocultar un momento (capturas). Nunca vuelve a mostrar la isla con la sesión bloqueada.
    pub fn set_hidden(&self, hidden: bool) {
        for w in self.wins() {
            w.gtk.set_visible(!hidden && !self.locked.get());
        }
    }

    // ── avisos ──
    pub fn show_event(&self, secs: f64, ev: Event) {
        *self.event.borrow_mut() = Some(Event { until: mono() + secs, ..ev });
        self.refresh();
        after((secs * 1000.0) as u64 + 60, || core().refresh());
    }

    pub fn ev_pill(&self, secs: f64, icon: &str, accent: Option<&'static str>, text: &str) {
        self.show_event(secs, Event { icon: icon.into(), accent, text: text.into(), ..Default::default() });
    }

    pub fn welcome(&self, back: bool) {
        let real = glib::real_name().to_string_lossy().into_owned();
        let first = real.split(' ').next().unwrap_or("");
        let name = if first.is_empty() || first == "Unknown" { glib::user_name().to_string_lossy().into_owned() } else { first.into() };
        let right = if back && self.battery.present() { format!("{:.0}%", self.battery.percent()) } else { String::new() };
        let (icon, text) = if back {
            ("weather-clear-symbolic", format!("Bienvenido de vuelta, {name}"))
        } else {
            ("face-smile-symbolic", format!("Hola, {name}"))
        };
        self.show_event(3.5, Event { icon: icon.into(), text, right, ..Default::default() });
    }

    pub fn ev_volume(&self, value: f64, muted: bool) {
        self.show_event(1.8, Event { kind: Kind::Volume, value, muted, ..Default::default() });
    }

    pub fn ev_battery(&self, kind: &str, pct: f64) {
        let card = |icon: &str, title: String, body: String| Event { kind: Kind::Card, icon: icon.into(), app: "Batería".into(), title, body, ..Default::default() };
        match kind {
            "low" => {
                play_sound(&["dialog-warning.oga", "bell.oga"]);
                self.show_event(12.0, card("battery-caution-symbolic", format!("Batería baja · {pct:.0} %"),
                                           "Conecta el cargador para no perder tu trabajo.".into()));
            }
            "full" => {
                play_sound(&["complete.oga"]);
                let t = self.battery.target();
                let (title, body) = if t < 100 {
                    (format!("Batería al {t} % · tope de cuidado"), format!("Se detuvo la carga en {t} % para cuidar la batería. Si necesitas el 100 %, apaga «Cuidar batería»."))
                } else {
                    ("Carga completa · 100 %".into(), "Ya puedes desconectar el cargador.".into())
                };
                self.show_event(10.0, card("battery-full-charged-symbolic", title, body));
            }
            _ => {
                let on = kind == "charging";
                let accent = on.then_some("green");
                let mut right = format!("{pct:.0}%");
                if on && self.battery.care_on() {
                    right += &format!(" · hasta {}%", self.battery.care_end());
                }
                self.show_event(4.5, Event { icon: bat_icon(pct, on), accent, text: if on { "Cargando" } else { "Con batería" }.into(),
                                             right, right_accent: accent, ..Default::default() });
            }
        }
    }

    pub fn ev_rain(&self, h: &Hour) {
        let storm = h.kind == "storm";
        self.show_event(4.0, Event {
            icon: if storm { "weather-storm-symbolic" } else { "weather-showers-symbolic" }.into(), accent: Some("blue"),
            text: format!("{} hacia las {}", if storm { "Tormenta" } else { "Lluvia" }, h.hour),
            right: format!("{}%", h.pop), right_accent: Some("blue"), ..Default::default()
        });
    }

    pub fn ev_privacy(&self, cam: bool, apps: &[String]) {
        let who = apps.join(", ");
        if cam {
            self.ev_pill(3.5, "camera-web-symbolic", Some("green"), &format!("{who} está usando la cámara"));
        } else {
            self.ev_pill(3.5, "audio-input-microphone-symbolic", Some("orange"), &format!("{who} está usando el micrófono"));
        }
    }

    pub fn ev_bluetooth(&self, name: &str, on: bool, icon: &str) {
        let accent = on.then_some("blue");
        self.show_event(4.0, Event { icon: icon.into(), accent, text: name.into(), right: if on { "Conectado" } else { "Desconectado" }.into(),
                                     right_accent: accent, ..Default::default() });
    }

    pub fn ev_drive_added(&self, v: &gio::Volume) {
        let v = v.clone();
        self.show_event(7.0, Event { kind: Kind::Card, icon: "media-removable-symbolic".into(), app: "Medio extraíble".into(),
                                     title: v.name().into(), body: "Haz clic para abrirlo".into(),
                                     action: Some(Rc::new(move || Drives::open(&v))), ..Default::default() });
    }

    fn ev_pomo_end(&self, prev: Phase) {
        play_sound(&["complete.oga", "alarm-clock-elapsed.oga"]);
        let p = self.pomo.borrow();
        let (next, auto) = (p.phase, p.running);
        let title = if prev == Phase::Work { "¡Buen trabajo! Toca descansar" } else { "¡Fin del descanso! A enfocarse" };
        let hint = if auto { "" } else { " · haz clic para empezar" };
        let action: Option<Rc<dyn Fn()>> = if auto { None } else { Some(Rc::new(|| core().pomo_do(Pomodoro::start))) };
        self.show_event(10.0, Event { kind: Kind::Card, icon: "timer-symbolic".into(), app: "Pomodoro".into(), title: title.into(),
                                      body: format!("Siguiente: {} de {} min{hint}", next.label().to_lowercase(), p.minutes(next)),
                                      action, ..Default::default() });
    }

    pub fn on_notify(&self, mut n: Notif) {
        n.ms = notify::ms_kind(&n);
        if let Some(k) = n.ms {
            n.body = notify::clean_body(&n.body);
            (n.app, n.icon) = if k == "teams" { ("Microsoft Teams".into(), TEAMS_APP.into()) } else { ("Outlook".into(), "mail-unread-symbolic".into()) };
            self.ms_unread.set(self.ms_unread.get() + 1);
        }
        let n = Rc::new(n);
        let mut l = self.notifs.borrow_mut();
        l.insert(0, n.clone());
        l.truncate(60);
        self.unread.set(self.unread.get() + 1);
        self.changed("notifs");
        if !self.notif.dnd.get() || n.urgent {
            let n2 = n.clone();
            self.show_event(9.0, Event { kind: Kind::Card, pixbuf: n.pixbuf.clone(), icon: n.icon.clone(), app: n.app.clone(),
                                         title: n.summary.clone(), body: n.body.clone(),
                                         action: Some(Rc::new(move || core().open_notif(&n2))), ..Default::default() });
        }
    }

    pub fn open_teams(&self) {
        if !launch_desktop(TEAMS_APP) {
            open_web("https://teams.microsoft.com/");
        }
    }

    pub fn ev_sysmon(&self, kind: &str, name: &str, value: f64) {
        let (icon, acc, text, right) = match kind {
            "cpu" => ("utilities-system-monitor-symbolic", "orange", format!("{name} usa mucha CPU"), format!("{value:.0}%")),
            "ram" if name.is_empty() => ("dialog-warning-symbolic", "red", "Queda poca memoria".into(), format!("{value:.0}% libre")),
            "ram" => ("dialog-warning-symbolic", "red", format!("Queda poca memoria · {name}"), format!("{value:.0}% libre")),
            _ => ("dialog-warning-symbolic", "red", "La CPU está muy caliente".into(), format!("{value:.0}°")),
        };
        self.show_event(6.0, Event { icon: icon.into(), accent: Some(acc), text, right, right_accent: Some(acc), ..Default::default() });
    }

    pub fn ev_server(&self, kind: &str, name: &str, port: Option<u16>) {
        let at = port.map_or_else(|| name.to_owned(), |p| format!("{name} · :{p}"));
        match kind {
            "up" => self.ev_pill(3.0, "network-server-symbolic", Some("green"), &format!("Listo · {at}")),
            "stopped" => self.ev_pill(2.5, "process-stop-symbolic", None, &format!("Detenido · {at}")),
            "restarting" => self.ev_pill(3.0, "view-refresh-symbolic", Some("orange"), &format!("Relanzando · {at}")),
            "failed" => self.ev_pill(6.0, "dialog-error-symbolic", Some("red"), &format!("No se pudo relanzar · {at}")),
            _ => self.ev_pill(6.0, "dialog-error-symbolic", Some("red"), &format!("Se cayó · {at}")),
        }
    }

    /// Aviso propio de la isla (Git, GitHub…): tarjeta visible y queda en la lista de notificaciones.
    pub fn alert(&self, app: &str, icon: &str, title: &str, body: &str, action: Option<Rc<dyn Fn()>>) {
        let n = Rc::new(Notif { app: app.into(), icon: icon.into(), pixbuf: None, summary: title.into(),
                                body: body.into(), desktop: String::new(), time: wall(), urgent: false,
                                ms: None, action });
        {
            let mut l = self.notifs.borrow_mut();
            l.insert(0, n.clone());
            l.truncate(60);
        }
        self.unread.set(self.unread.get() + 1);
        self.changed("notifs");
        if !self.notif.dnd.get() {
            let n2 = n.clone();
            self.show_event(10.0, Event { kind: Kind::Card, icon: icon.into(), app: app.into(), title: title.into(),
                                          body: body.into(), action: Some(Rc::new(move || core().open_notif(&n2))),
                                          ..Default::default() });
        }
    }

    pub fn ev_git(&self, kind: &str, s: &Status) {
        let action: Rc<dyn Fn()> = { let p = s.path.clone(); Rc::new(move || open_path(std::path::Path::new(&p))) };
        if kind == "ahead" {
            self.alert(&format!("Git · {}", s.name), "go-up-symbolic",
                       &format!("{} commit{} sin subir", s.ahead, if s.ahead == 1 { "" } else { "s" }),
                       &format!("{} → {} · haz push para sincronizar", s.branch.as_deref().unwrap_or(""),
                                s.upstream.as_deref().unwrap_or("")), Some(action));
        } else {
            self.alert(&format!("Git · {}", s.name), "emblem-synchronizing-symbolic",
                       &format!("{} commit{} nuevo{} en {}", s.behind, if s.behind == 1 { "" } else { "s" },
                                if s.behind == 1 { "" } else { "s" }, s.upstream.as_deref().unwrap_or("")),
                       "Haz pull para sincronizar", Some(action));
        }
    }

    pub fn ev_net(&self, kind: &str, name: &str) {
        match kind {
            "vpn_on" => self.ev_pill(3.0, "network-vpn-symbolic", Some("blue"), &format!("VPN conectada · {name}")),
            "vpn_off" => self.ev_pill(4.0, "network-vpn-symbolic", Some("orange"), &format!("VPN desconectada · {name}")),
            "offline" => self.ev_pill(6.0, "network-offline-symbolic", Some("red"), "Sin Internet"),
            _ => self.ev_pill(3.0, "network-transmit-receive-symbolic", Some("green"), "Internet de vuelta"),
        }
    }

    pub fn ev_download(&self, f: &downloads::File, done: bool) {
        if !done {
            return self.ev_pill(3.0, "folder-download-symbolic", None, &format!("Descarga cancelada · {}", f.name));
        }
        // lo ejecutable o desconocido no se abre con un clic: se abre su carpeta
        let safe = downloads::safe_to_open(&f.name);
        let target = if safe { f.path.clone() } else { downloads::dir() };
        self.show_event(7.0, Event { kind: Kind::Card, icon: "folder-download-symbolic".into(), app: "Descarga terminada".into(), title: f.name.clone(),
                                     body: format!("{} · clic para {}", downloads::fmt_size(f.size), if safe { "abrir" } else { "ver en la carpeta" }),
                                     action: Some(Rc::new(move || open_path(&target))), ..Default::default() });
    }

    pub fn ev_recorded(&self, path: &std::path::Path, secs: f64, size: u64) {
        let p = path.to_path_buf();
        self.show_event(8.0, Event { kind: Kind::Card, icon: "media-record-symbolic".into(), app: "Grabación guardada".into(),
                                     title: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                                     body: format!("{} · {} · clic para abrir", fmt_secs(secs), downloads::fmt_size(size)),
                                     action: Some(Rc::new(move || open_path(&p))), ..Default::default() });
    }

    pub fn ev_reminder(&self, r: &reminders::Reminder, late: bool) {
        if !self.feature("reminders") {
            return;
        }
        play_sound(&["alarm-clock-elapsed.oga", "complete.oga"]);
        let t = hm_at(r.at);
        let text = r.text.clone();
        self.show_event(20.0, Event {
            kind: Kind::Card, icon: "alarm-symbolic".into(), title: r.text.clone(), body: "Clic para posponer 10 min".into(),
            app: if late { format!("Recordatorio · pendiente desde las {t}") } else { format!("Recordatorio · {t}") },
            action: Some(Rc::new(move || {
                core().reminders.add(&text, Some(wall() + 600.0));
                core().ev_pill(2.0, "alarm-symbolic", Some("blue"), "Pospuesto 10 min");
            })), ..Default::default()
        });
    }

    pub fn ev_fx_day(&self) {
        let Some((_, trm)) = self.fx.today() else { return };
        let ch = self.fx.change().map(|c| c.0);
        let right = ch.map_or(String::new(), |c| format!("{} {:.1}%", if c > 0.0 { "▲" } else { "▼" }, c.abs()).replace('.', ","));
        self.show_event(5.0, Event { icon: "money-symbolic".into(), text: format!("TRM hoy {}", fx::cop(trm, 2)), right,
                                     right_accent: ch.map(|c| if c > 0.0 { "red" } else { "green" }), ..Default::default() });
    }

    pub fn open_notif(&self, n: &Notif) {
        if let Some(f) = &n.action {
            f();
        } else if n.ms == Some("teams") {
            self.open_teams();
        } else if n.ms == Some("outlook") {
            open_web(OUTLOOK_URL);
        } else if !(desktop_matches_app(&n.desktop, &n.app) && launch_desktop(&n.desktop)) {
            launch_desktop(&n.app);
        }
    }

    /// Captura: `full` = la pantalla de esa isla; si no, se elige un área.
    pub fn screenshot(&'static self, monitor: Option<&gdk::Monitor>) {
        crate::pages::capture::screenshot(monitor);
    }

    // ── Presencia ──
    /// Tick periódico del servicio de presencia (llamado cada segundo desde tick()).
    pub fn presence_tick(&'static self) {
        self.presence.tick();
    }

    /// Se detectó un rostro o hubo actividad del usuario.
    pub fn presence_face_detected(&'static self) {
        self.presence.state.set(crate::services::presence::PresenceState::Present);
        self.presence.warning_started.set(None);
        self.refresh();
    }

    /// Se completó el bloqueo de pantalla.
    pub fn presence_locked(&'static self) {
        self.presence.state.set(crate::services::presence::PresenceState::Away);
        self.refresh();
    }

    /// Establece el modo de validación de presencia (any/specific).
    pub fn presence_set_mode(&'static self, mode: crate::services::presence::PresenceMode) {
        self.presence.set_mode(mode);
        self.refresh();
    }

    /// Retorna el modo de validación actual.
    pub fn presence_get_mode(&'static self) -> crate::services::presence::PresenceMode {
        self.presence.get_mode()
    }

    /// Verifica si está en modo fantasma.
    pub fn presence_is_ghost(&'static self) -> bool {
        self.presence.is_ghost()
    }

    /// Retorna el progreso del modo fantasma (0.0 - 1.0).
    pub fn presence_ghost_progress(&'static self) -> f64 {
        self.presence.ghost_progress()
    }

    /// Establece el rostro de referencia para el modo specific.
    pub fn presence_set_reference_face(&'static self, mat: opencv::core::Mat) {
        self.presence.set_reference_face(mat);
    }

    /// Captura y registra el rostro de referencia desde la cámara.
    pub fn presence_capture_reference_face(&'static self) -> Result<(), String> {
        self.presence.capture_reference_face()
    }

    /// Prueba la detección facial ahora y devuelve un mensaje.
    pub fn presence_test_detection(&'static self) -> String {
        self.presence.test_detection()
    }

    /// ¿Hay rostro de referencia registrado?
    pub fn presence_has_reference_face(&'static self) -> bool {
        self.presence.has_reference_face()
    }

    /// Borra el rostro de referencia.
    pub fn presence_clear_reference_face(&'static self) {
        self.presence.clear_reference_face();
    }

    /// Devuelve el estado de cuota de cada proveedor de tokens.
    pub fn tokens_provider_quotas(&'static self) -> Vec<crate::services::tokens::ProviderQuota> {
        let r = &self.tokens.report.borrow();
        crate::services::tokens::Tokens::provider_quotas(r, &self.cfg.borrow())
    }
}
