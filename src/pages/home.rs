//! Inicio: reloj, música, volumen, ajustes rápidos, accesos, sección DEV y «Más opciones».
use super::{Page, PageName};
use crate::core::core;
use crate::services::{audio, media::Volume};
use crate::ui::draw::{Art, Bars, WeatherIcon};
use crate::ui::w::*;
use crate::util::*;
use crate::window::{level_bar, Win};
use gtk::{prelude::*, Align, IconSize, Label, Orientation};
use std::cell::Cell;
use std::rc::Rc;

fn act_btn(ics: &[&str], txt: &str, tip: &str, cb: impl Fn() + 'static) -> gtk::Button {
    let inner = vbox(3);
    inner.set_valign(Align::Center);
    if let [ic] = ics {
        inner.add_(&icon_px(ic, 18));
    } else {
        let b = hbox(3);
        b.set_halign(Align::Center);
        for ic in ics {
            b.add_(&icon_px(ic, 18));
        }
        inner.add_(&b);
    }
    inner.add_(&fixed(txt, "time-small", 0.5));
    button("act", &inner, tip, cb)
}

/// Botón con un contador rojo en la esquina.
fn badged(btn: &gtk::Button) -> (gtk::Overlay, Label) {
    let (ov, badge) = (gtk::Overlay::new(), fixed("", "badge", 0.5));
    ov.add(btn);
    badge.set_halign(Align::End);
    badge.set_valign(Align::Start);
    badge.set_no_show_all(true);
    ov.add_overlay(&badge);
    (ov, badge)
}

fn count(l: &Label, n: usize) {
    l.set_text(&n.min(99).to_string());
    l.set_visible(n > 0);
}

pub fn home(w: &'static Win) -> Page {
    let c = core();
    let root = vbox(12);
    root.margins(14, 12, 14, 14);

    // ── reloj ──
    let top = hbox(12);
    let clock = fixed("", "bigclock", 0.0);
    top.add_(&clock);
    let side = vbox(2);
    side.set_valign(Align::Center);
    let date = label_x("", "artist", 1.0);
    let bat = hbox(5);
    bat.set_halign(Align::End);
    let (bat_img, bat_lb) = (gtk::Image::new(), fixed("", "dim", 1.0));
    bat.add_(&bat_img);
    bat.add_(&bat_lb);
    side.add_(&date);
    side.add_(&bat);
    let priv_lb = fixed("", "small", 1.0);
    priv_lb.set_no_show_all(true);
    side.add_(&priv_lb);
    let wbox = hbox(5);
    let (w_icon, w_lb) = (WeatherIcon::new(18, false), fixed("Clima", "dim", 0.0));
    wbox.add_(&w_icon.area);
    wbox.add_(&w_lb);
    let w_btn = button("wlink", &wbox, "Ver el clima", move || w.go("weather"));
    w_btn.set_halign(Align::End);
    side.add_(&w_btn);
    top.pack_end(&side, true, true, 0);
    root.add_(&top);

    // ── reproductor ──
    let media = vbox(6);
    let row = hbox(10);
    let art = Art::new(44, 10.0);
    row.add_(&art.area);
    let txt = vbox(1);
    txt.set_valign(Align::Center);
    let (m_title, m_artist) = (label("", "subtitle"), label("", "artist"));
    txt.add_(&m_title);
    txt.add_(&m_artist);
    row.fill(&txt);
    row.add_(&button("ctrl", &icon("media-skip-backward-symbolic"), "", || core().mpris.command("Previous")));
    let m_play = icon_sized("media-playback-pause-symbolic", IconSize::LargeToolbar);
    row.add_(&button("ctrl", &m_play, "", || core().mpris.command("PlayPause")));
    row.add_(&button("ctrl", &icon("media-skip-forward-symbolic"), "", || core().mpris.command("Next")));
    let prog = hbox(8);
    let (m_pos, m_len, m_bar) = (fixed("0:00", "time-small", 0.0), fixed("0:00", "time-small", 0.0), level_bar());
    m_bar.set_hexpand(true);
    prog.add_(&m_pos);
    prog.fill(&m_bar);
    prog.add_(&m_len);
    let spec = Bars::spectrum(38, audio::levels);
    let spec_btn = button("spec", &spec.area, "Clic para pausar o reanudar", || core().mpris.command("PlayPause"));
    media.add_(&row);
    media.add_(&prog);
    media.add_(&spec_btn);
    media.show_all();
    media.hide();
    media.set_no_show_all(true);
    root.add_(&media);

    // ── volumen ──
    let vol = hbox(8);
    let v_img = icon("audio-volume-high-symbolic");
    vol.add_(&button("ctrl", &v_img, "Silenciar", Volume::toggle_mute));
    let scale = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    let lock = Rc::new(Cell::new(false)); // al reflejar el volumen real no se vuelve a fijar
    let l2 = lock.clone();
    scale.connect_value_changed(move |s| {
        if !l2.get() {
            Volume::set(s.value() / 100.0);
        }
    });
    vol.fill(&scale);
    let v_pct = fixed("", "time-small", 0.0);
    v_pct.set_width_chars(4);
    vol.add_(&v_pct);
    root.add_(&vol);

    // ── ajustes rápidos ──
    let go = |p: PageName| -> Option<Box<dyn Fn()>> { Some(Box::new(move || w.go(p))) };
    let m = &c.modes;
    let t_wifi = Tile::new("network-wireless-symbolic", "Wi-Fi", || core().wifi.set_enabled(!core().wifi.enabled.get()), go("wifi"));
    let t_bt = Tile::new("bluetooth-active-symbolic", "Bluetooth", || core().bt.set_powered(!core().bt.powered.get()), go("bt"));
    let t_air = Tile::new("airplane-mode-symbolic", "Avión", || core().radios.toggle(), None);
    let t_dnd = Tile::new("notifications-disabled-symbolic", "No molestar", || core().notif.toggle_dnd(), None);
    let t_dark = Tile::new("dark-mode-symbolic", "Oscuro", || core().modes.toggle_dark(), None);
    let t_night = Tile::new("night-light-symbolic", "Luz nocturna", || core().modes.toggle_night(), None);
    let t_saver = Tile::new("power-profile-power-saver-symbolic", "Ahorro", || core().modes.toggle_saver(), None);
    let t_awake = Tile::new("caffeine-cup-full-symbolic", "Despierto", || core().modes.toggle_awake(), None);
    let t_pres = Tile::new("view-conceal-symbolic", "Presencia", move || w.go("presence"), go("presence"));
    let t_tok = Tile::new("cpu-symbolic", "Tokens", move || w.go("tokens"), go("tokens"));
    let t_care = Tile::new("battery-level-80-symbolic", "Cuidar batería", || core().battery.toggle_care(), None);
    let tiles: Vec<&Tile> = [
        (&t_wifi, true), (&t_bt, true), (&t_air, true), (&t_dnd, c.notif.supported()), (&t_dark, m.dark_available()),
        (&t_night, m.night_available()), (&t_saver, true), (&t_awake, m.awake_available()), (&t_pres, true), (&t_tok, true), (&t_care, c.battery.care_supported()),
    ].into_iter().filter(|t| t.1).map(|t| t.0).collect();
    let grid = gtk::Grid::new();
    grid.set_column_homogeneous(true);
    grid.set_row_spacing(8);
    grid.set_column_spacing(4);
    let cols = if tiles.len() > 8 { 5 } else { 4 };
    for (i, t) in tiles.iter().enumerate() {
        grid.attach(&t.w, i as i32 % cols, i as i32 / cols, 1, 1);
    }
    root.add_(&grid);

    // ── accesos ──
    let acts = hbox(5);
    acts.set_halign(Align::Center);
    let act = |ic: &str, txt: &str, tip: &str, p: PageName| acts.add_(&act_btn(&[ic], txt, tip, move || w.go(p)));
    acts.add_(&act_btn(&["applets-screenshooter-symbolic"], "Recorte", "Capturar un área (arrastra un rectángulo)",
                       move || w.collapse_then(|| core().screenshot(None))));
    acts.add_(&act_btn(&["view-fullscreen-symbolic"], "Pantalla", "Capturar esta pantalla completa",
                       move || w.collapse_then(|| core().screenshot(Some(&w.monitor)))));
    act("edit-paste-symbolic", "Copias", "Historial del portapapeles", "clip");
    let (ov, badge) = badged(&act_btn(&["preferences-system-notifications-symbolic"], "Avisos", "Notificaciones", move || w.go("notifs")));
    acts.add_(&ov);
    act("media-removable-symbolic", "USB", "Medios extraíbles", "usb");
    act("timer-symbolic", "Pomodoro", "Pomodoro", "pomo");
    act("alarm-symbolic", "Alarma", "Temporizador", "timer");
    act("system-shutdown-symbolic", "Energía", "Bloquear, suspender, reiniciar, apagar", "power");
    root.add_(&acts);

    // ── DEV ──
    let dev_box = vbox(6);
    dev_box.add_(&label("DEV", "section"));
    let dev = hbox(5);
    dev.set_homogeneous(true);
    let work: [(&str, &[&str], &str, &str, PageName); 4] = [
        ("github", &[GITHUB_APP], "GitHub", "Pull requests, commits por sincronizar y despliegues", "github"),
        ("servers", &["network-server-symbolic"], "Servidores", "Servidores locales y Docker", "servers"),
        ("git", &["folder-symbolic"], "Proyectos", "Repos que vigilas: ramas, pull y push", "projects"),
        ("ms", &[TEAMS_APP, "mail-unread-symbolic"], "Teams y correo", "Mensajes de Teams y correo de Outlook", "ms"),
    ];
    let work: Vec<_> = work.into_iter().map(|(key, ics, txt, tip, p)| {
        let (ov, cnt) = badged(&act_btn(ics, txt, tip, move || w.go(p)));
        dev.fill(&ov);
        (key, ov, cnt)
    }).collect();
    dev_box.add_(&dev);
    root.add_(&dev_box);

    let more = hbox(7);
    more.set_halign(Align::Center);
    more.add_(&icon_px("view-more-symbolic", 18));
    more.add_(&fixed("Más opciones", "small", 0.0));
    root.add_(&button("work", &more, "Herramientas, funciones y ajustes", move || w.go("more")));

    let live = move |l: &crate::core::Live| {
        let c = core();
        clock.set_text(&hm());
        date.set_text(&fecha());
        let b = &c.battery;
        if b.present() {
            let (p, ch) = (b.percent(), b.charging());
            let lim = if b.care_on() { format!(" · límite {}%", b.care_end()) } else { String::new() };
            bat_lb.set_text(&format!("{p:.0}%{}{lim}", if ch { " · cargando" } else { "" }));
            set_icon(&bat_img, &bat_icon(p, ch), IconSize::Menu);
            set_accent(&bat_img, if ch { Some("green") } else if p <= 15.0 { Some("red") } else { None });
        }
        bat_lb.set_visible(b.present());
        bat_img.set_visible(b.present());

        media.set_visible(l.media.is_some());
        art.set_pixbuf(c.art.borrow().as_ref());
        spec.color.set(w.art_color.get());
        spec.set_playing(l.playing && w.hover.get() && w.page.get() == "home");
        if let Some(m) = &l.media {
            m_title.set_text(&m.title);
            m_artist.set_text(if m.artist.is_empty() { &m.album } else { &m.artist });
            set_icon(&m_play, if l.playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" }, IconSize::LargeToolbar);
            m_pos.set_text(&fmt_secs(m.position));
            m_len.set_text(&if m.length > 0.0 { fmt_secs(m.length) } else { "--:--".into() });
            m_bar.set_value(if m.length > 0.0 { (m.position / m.length).min(1.0) } else { 0.0 });
        }

        let (v, muted) = (c.volume.value.get(), c.volume.muted.get());
        if !scale.has_grab() {
            lock.set(true);
            scale.set_value(pct(v) as f64);
            lock.set(false);
        }
        v_pct.set_text(&if muted { "—".into() } else { format!("{}%", pct(v)) });
        set_icon(&v_img, if muted { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" }, IconSize::Menu);

        let on = c.wifi.enabled.get();
        let net = c.wifi.active.borrow().clone().unwrap_or_else(|| if c.wifi.wired.get() { "Cable" } else { "Sin red" }.into());
        t_wifi.set(on, if on { &net } else { "Apagado" }, Some(if on { "network-wireless-symbolic" } else { "network-wireless-disabled-symbolic" }));
        let on = c.bt.powered.get();
        let dev = c.bt.devices.borrow().iter().find(|d| d.connected).map_or("Encendido".into(), |d| d.name.clone());
        t_bt.set(on, if on { &dev } else { "Apagado" }, Some(if on { "bluetooth-active-symbolic" } else { "bluetooth-disabled-symbolic" }));
        let flag = |t: &Tile, on: bool, txt: &str| t.set(on, if on { txt } else { "" }, None);
        flag(&t_air, c.radios.airplane.get(), "Activado");
        flag(&t_dnd, c.notif.dnd.get(), "Activado");
        flag(&t_dark, c.modes.dark(), "Activado");
        flag(&t_night, c.modes.night(), "Activada");
        let prof = c.modes.profile();
        t_saver.set(prof == "power-saver", match prof.as_str() { "power-saver" => "Activado", "performance" => "Rendimiento", _ => "" }, None);
        flag(&t_awake, c.modes.awake(), "Activado");
        t_care.set(b.care_on(), &format!("Hasta {}%", if b.care_on() { b.care_end() } else { 100 }), None);
        t_pres.set(false, "Apagado", None);

        count(&badge, c.unread.get());
        for (key, ov, cnt) in &work {
            ov.set_visible(c.feature(key));
            count(cnt, if *key == "ms" { c.ms_unread.get() } else { 0 });
        }
        dev_box.set_visible(work.iter().any(|x| c.feature(x.0)));
        priv_lb.set_text(&c.audio.privacy_summary());
        let p = c.audio.privacy.borrow();
        priv_lb.set_visible(!p.0.is_empty() || !p.1.is_empty());
        set_accent(&priv_lb, Some(if p.0.is_empty() { "orange" } else { "green" }));
        w_btn.set_visible(c.feature("weather"));
        match &*c.weather.data.borrow() {
            Some(d) => {
                w_lb.set_text(&format!("{:.0}° · {}", d.temp, d.desc));
                w_icon.set_kind(&d.kind);
            }
            None => w_lb.set_text(if c.weather.loading.get() { "Cargando clima…" } else { "Clima" }),
        }
    };
    Page { name: "home", root, live: Some(Box::new(live)), open: Some(Box::new(|| core().radios.refresh())), ..Default::default() }
}
