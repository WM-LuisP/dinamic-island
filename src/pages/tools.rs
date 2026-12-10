//! Herramientas: sistema, red, descargas, recordatorios, dólar, grabar y Teams/correo.
use super::{fold, page_box, Page};
use crate::core::core;
use crate::services::downloads::{self, fmt_size, safe_to_open};
use crate::services::fx::{cop, parse_num, thousands};
use crate::services::netmon::fmt_rate;
use crate::services::recorder::{self, AUDIO};
use crate::services::reminders::{parse, tomorrow_at_9, when};
use crate::services::bus;
use crate::ui::draw::{Rgb, Spark};
use crate::ui::w::*;
use crate::util::*;
use crate::window::Win;
use gtk::{gio, glib, prelude::*, Align, Entry, Label};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

const BLUE: Rgb = (0.04, 0.52, 1.0);
const GREEN: Rgb = (0.19, 0.82, 0.35);

fn tile(title: &str) -> (gtk::Box, Label) {
    let t = vbox(2);
    set_class(&t, "wtile", true);
    t.add_(&label(title, "dim small"));
    let v = label("—", "title");
    t.add_(&v);
    (t, v)
}

fn tiles_grid(tiles: &[&gtk::Box]) -> gtk::Grid {
    let g = gtk::Grid::new();
    g.set_column_spacing(6);
    g.set_column_homogeneous(true);
    for (i, t) in tiles.iter().enumerate() {
        g.attach(*t, i as i32, 0, 1, 1);
    }
    g
}

fn gb(b: f64) -> String {
    format!("{:.1} GB", b / 1073741824.0)
}

pub fn system(w: &'static Win) -> Page {
    let root = page_box(w, "Sistema", None, "home");
    let tiles = [("CPU", BLUE), ("Memoria", (0.75, 0.35, 0.95)), ("Temperatura", (1.0, 0.62, 0.04))].map(|(title, color)| {
        let (t, v) = tile(title);
        let (sub, sp) = (label("", "dim small"), Spark::new(color, 34));
        t.add_(&sub);
        t.add_(&sp.area);
        (t, v, sub, sp)
    });
    root.add_(&tiles_grid(&[&tiles[0].0, &tiles[1].0, &tiles[2].0]));
    root.add_(&label("LO QUE MÁS CONSUME", "section"));
    let top = vbox(4);
    root.add_(&top);
    let foot = hbox(0);
    foot.end(&text_button("chip", "Monitor del sistema", move || w.collapse_then(|| {
        let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains("kde"));
        let mut apps = ["gnome-system-monitor", "plasma-systemmonitor", "mate-system-monitor", "xfce4-taskmanager"];
        if kde {
            apps.swap(0, 1);
        }
        match apps.into_iter().find(|a| has(a)) {
            Some(a) => spawn(&[a]),
            None => spawn(&["x-terminal-emulator", "-e", "top"]),
        }
    })));
    root.add_(&foot);
    let fill = move || {
        let m = &core().sysmon;
        let [cpu, ram, temp] = &tiles;
        if let Some(c) = m.cpu.borrow().back() {
            cpu.1.set_text(&format!("{c:.0}%"));
            cpu.2.set_text(&format!("{} núcleos", std::thread::available_parallelism().map_or(1, |n| n.get())));
            cpu.3.set(m.cpu.borrow().iter(), 0.0, 100.0);
            set_accent(&cpu.1, (*c > 90.0).then_some("red"));
        }
        let (used, total) = m.mem.get();
        if total > 0.0 {
            ram.1.set_text(&format!("{:.0}%", 100.0 * used / total));
            ram.2.set_text(&format!("{} de {}", gb(used), gb(total)));
            ram.3.set(m.ram.borrow().iter(), 0.0, 100.0);
        }
        match m.temp.borrow().back() {
            Some(t) => {
                temp.1.set_text(&format!("{t:.0}°"));
                temp.2.set_text("CPU");
                temp.3.set(m.temp.borrow().iter(), 30.0, 100.0);
                set_accent(&temp.1, if *t >= 90.0 { Some("red") } else if *t >= 80.0 { Some("orange") } else { None });
            }
            None => temp.2.set_text("Sin sensor"),
        }
        clear(&top);
        for (name, pct, rss) in m.top.borrow().iter().take(5) {
            let row = hbox(8);
            row.fill(&label(name, "subtitle"));
            row.add_(&fixed(&gb(*rss), "dim", 0.0));
            let p = fixed(&format!("{pct:.0}%"), "subtitle", 1.0);
            p.set_size_request(48, -1);
            set_accent(&p, (*pct >= 50.0).then_some("orange"));
            row.add_(&p);
            top.add_(&row);
        }
        top.show_all();
    };
    Page { name: "system", root, fill: Some(Box::new(fill)), watch: &["sysmon"], ..Default::default() }
}

pub fn network(w: &'static Win) -> Page {
    let root = page_box(w, "Red", None, "home");
    let tiles = [("↓ Bajada", GREEN), ("↑ Subida", BLUE)].map(|(title, color)| {
        let (t, v) = tile(title);
        let sp = Spark::new(color, 34);
        t.add_(&sp.area);
        (t, v, sp)
    });
    root.add_(&tiles_grid(&[&tiles[0].0, &tiles[1].0]));
    let rows = vbox(4);
    root.add_(&rows);
    let fill = move || {
        let n = &core().netmon;
        let (down, up) = (n.down.borrow(), n.up.borrow());
        let peak = down.iter().chain(up.iter()).copied().fold(65536.0, f64::max);
        for (t, s) in tiles.iter().zip([&down, &up]) {
            t.1.set_text(&s.back().map_or("—".into(), |v| fmt_rate(*v)));
            t.2.set(s.iter(), 0.0, peak);
        }
        clear(&rows);
        let wifi = core().wifi.active.borrow().as_ref().map_or(String::new(), |w| format!("Wi-Fi {w} · "));
        let iface = n.iface.borrow().clone().unwrap_or("ninguna".into());
        let (ip, vpns) = (n.ip.borrow(), n.vpns.borrow());
        let (net, acc) = match n.online.get() {
            Some(true) => ("Conectado", Some("green")),
            Some(false) => ("Sin Internet", Some("red")),
            None => ("…", None),
        };
        for (title, value, acc) in [
            ("Internet", net.to_owned(), acc), ("Conexión", wifi + &iface, None),
            ("IP local", if ip.is_empty() { "—".into() } else { ip.clone() }, None),
            ("VPN", if vpns.is_empty() { "Sin VPN".into() } else { vpns.join(", ") }, (!vpns.is_empty()).then_some("blue")),
        ] {
            let r = hbox(8);
            r.add_(&label(title, "dim"));
            let v = label_x(&value, "subtitle", 1.0);
            set_accent(&v, acc);
            r.pack_end(&v, true, true, 0);
            rows.add_(&r);
        }
        rows.show_all();
    };
    Page { name: "network", root, fill: Some(Box::new(fill)), watch: &["netmon", "wifi"], ..Default::default() }
}

fn show_in_folder(path: &Path) {
    let p = path.to_path_buf();
    let args = (vec![gio::File::for_path(path).uri().to_string()], "").to_variant();
    bus::call(&core().session, "org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1", "ShowItems",
              Some(args), 3000, move |r| {
        if r.is_none() {
            open_path(p.parent().unwrap_or(&p));
        }
    });
}

pub fn downloads(w: &'static Win) -> Page {
    let open = text_button("chip", "Abrir carpeta", move || w.collapse_then(|| open_path(&downloads::dir())));
    let root = page_box(w, "Descargas", Some(open.upcast_ref()), "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 400));
    let folder_btn = move |path: &Path| {
        let p = path.to_path_buf();
        vec![button("ctrl", &icon("folder-open-symbolic"), "Mostrar en la carpeta", move || w.collapse_then(|| show_in_folder(&p))).upcast()]
    };
    let fill = move || {
        let d = &core().downloads;
        clear(&list);
        let head = |text: &str, gap: bool| {
            let l = label(text, "section");
            l.set_margin_top(if gap { 6 } else { 0 });
            list.add_(&l);
        };
        let mut active = d.active.borrow().clone();
        active.sort_by(|a, b| b.started.total_cmp(&a.started));
        if !active.is_empty() {
            head(&format!("EN CURSO · {}", active.len()), false);
        }
        for f in &active {
            let mut sub = fmt_size(f.size);
            if f.speed > 0.0 {
                sub += &format!(" · {}/s", fmt_size(f.speed as u64));
            }
            list.add_(&row(Row { icon: "folder-download-symbolic", title: &f.name, sub: &sub, accent: Some("blue"), ..Default::default() }, None));
        }
        let stalled = d.stalled.borrow();
        if !stalled.is_empty() {
            head("DETENIDAS", !active.is_empty());
        }
        for f in stalled.iter() {
            list.add_(&row(Row { icon: "folder-download-symbolic", title: &f.name, extra: folder_btn(&f.path),
                                 sub: &format!("{} · sin avanzar desde {}", fmt_size(f.size), ago_long(f.mtime)), ..Default::default() }, None));
        }
        head("RECIENTES", !active.is_empty() || !stalled.is_empty());
        let recent = d.recent.borrow();
        for f in recent.iter() {
            let (kind, _) = gio::content_type_guess(Some(&f.name), &[]);
            let names = gio::content_type_get_symbolic_icon(&kind).downcast::<gio::ThemedIcon>().map(|i| i.names()).unwrap_or_default();
            let f2 = f.clone();
            // lo ejecutable o desconocido solo se muestra en su carpeta
            let open = move || if safe_to_open(&f2.name) { open_path(&f2.path) } else { show_in_folder(&f2.path) };
            list.add_(&row(Row { icon: names.first().map_or("text-x-generic-symbolic", |n| n.as_str()), title: &f.name, extra: folder_btn(&f.path),
                                 sub: &format!("{} · {}", fmt_size(f.size), ago_long(f.mtime)), ..Default::default() },
                           Some(Box::new(move || w.collapse_then(&open)))));
        }
        if recent.is_empty() {
            empty(&list, "La carpeta de descargas está vacía");
        }
        list.show_all();
    };
    Page { name: "downloads", root, fill: Some(Box::new(fill)), watch: &["downloads"], ..Default::default() }
}

pub fn reminders(w: &'static Win) -> Page {
    let root = page_box(w, "Recordatorios", None, "home");
    let entry = Entry::new();
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some("¿Qué te recuerdo? «llamar a Ana en 20 min»"));
    root.add_(&entry);
    const IDLE: &str = "Escribe la hora en la frase o elige una abajo";
    let hint = label(IDLE, "dim small");
    root.add_(&hint);
    let h = hint.clone();
    entry.connect_changed(move |e| {
        let text = e.text();
        let t = text.trim();
        let at = parse(t, wall()).1;
        set_accent(&h, at.map(|_| "blue"));
        h.set_text(&match at {
            Some(at) => format!("Te aviso {}", when(at)),
            None if t.is_empty() => IDLE.into(),
            None => "Sin hora: elige una abajo o Enter para dentro de 30 min".into(),
        });
    });
    let (e, h) = (entry.clone(), hint.clone());
    let add = move |at: Option<f64>| {
        let text = e.text();
        if text.trim().is_empty() {
            set_accent(&h, Some("orange"));
            h.set_text("Primero escribe qué te recuerdo");
            return e.grab_focus();
        }
        if let Some(r) = core().reminders.add(text.trim(), at) {
            e.set_text("");
            set_accent(&h, Some("green"));
            h.set_text(&format!("Listo: «{}» {}", r.text, when(r.at)));
        }
    };
    let a = add.clone();
    entry.connect_activate(move |_| a(None));
    let chips = gtk::FlowBox::new();
    chips.set_selection_mode(gtk::SelectionMode::None);
    chips.set_max_children_per_line(6);
    chips.set_min_children_per_line(6);
    chips.set_homogeneous(true);
    chips.set_column_spacing(6);
    chips.set_row_spacing(6);
    for (text, mins) in [("5 min", 5.0), ("15 min", 15.0), ("30 min", 30.0), ("1 h", 60.0), ("2 h", 120.0), ("Mañana", 0.0)] {
        let a = add.clone();
        chips.add(&text_button("chip", text, move || a(if mins > 0.0 { Some(wall() + mins * 60.0) } else { tomorrow_at_9() })));
    }
    root.add_(&chips);
    let list = vbox(2);
    root.add_(&scroller(&list, 300));
    let fill = move || {
        clear(&list);
        let items = core().reminders.items.borrow();
        if !items.is_empty() {
            list.add_(&label(&format!("PENDIENTES · {}", items.len()), "section"));
        }
        for r in items.iter() {
            let id = r.id.clone();
            let del = button("ctrl", &icon("edit-delete-symbolic"), "Borrar", move || core().reminders.remove(&id));
            list.add_(&row(Row { icon: "alarm-symbolic", title: &r.text, sub: &when(r.at), extra: vec![del.upcast()],
                                 accent: (r.at - wall() < 600.0).then_some("orange"), ..Default::default() }, None));
        }
        if items.is_empty() {
            empty(&list, "No tienes recordatorios");
        }
        list.show_all();
    };
    let (e, e2) = (entry.clone(), entry.clone());
    Page {
        name: "reminders", root, fill: Some(Box::new(fill)), watch: &["reminders"],
        open: Some(Box::new(move || {
            let e = e.clone();
            glib::idle_add_local_once(move || e.grab_focus());
        })),
        typing: Some(Box::new(move || e2.has_focus())), ..Default::default()
    }
}

pub fn fx(w: &'static Win) -> Page {
    let re = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar", || core().fx.refresh());
    let root = page_box(w, "Dólar hoy", Some(re.upcast_ref()), "home");
    let top = hbox(10);
    let big = label("—", "huge");
    top.add_(&big);
    let side = vbox(0);
    side.set_valign(Align::Center);
    let (change, day) = (label("", "subtitle"), label("", "dim small"));
    side.add_(&change);
    side.add_(&day);
    top.fill(&side);
    root.add_(&top);

    let t = vbox(4);
    set_class(&t, "wtile", true);
    let head = hbox(0);
    head.fill(&label("Últimos 30 días", "dim small"));
    let range = label_x("", "dim small", 1.0);
    head.end(&range);
    t.add_(&head);
    let spark = Spark::new(GREEN, 48);
    t.add_(&spark.area);
    root.add_(&t);

    root.add_(&label("CONVERTIR", "section"));
    let grid = gtk::Grid::new();
    grid.set_column_spacing(8);
    grid.set_row_spacing(6);
    let entry = |hint: &str| {
        let e = Entry::new();
        e.set_hexpand(true);
        e.set_placeholder_text(Some(hint));
        e.set_input_purpose(gtk::InputPurpose::Number);
        e
    };
    let (usd, pesos) = (entry("1"), entry(""));
    for (i, (name, e)) in [("USD", &usd), ("COP", &pesos)].into_iter().enumerate() {
        grid.attach(&label(name, "subtitle"), 0, i as i32, 1, 1);
        grid.attach(e, 1, i as i32, 1, 1);
    }
    root.add_(&grid);
    let src = label("", "dim small");
    root.add_(&src);

    let lock = Rc::new(Cell::new(false)); // escribir en un campo cambia el otro, y no al revés
    let convert = {
        let (usd, pesos) = (usd.clone(), pesos.clone());
        move |from_usd: bool| {
            let Some((_, trm)) = core().fx.today() else { return };
            if lock.replace(true) {
                return;
            }
            let (a, b) = if from_usd { (&usd, &pesos) } else { (&pesos, &usd) };
            b.set_text(&match parse_num(&a.text()) {
                None => String::new(),
                Some(v) if from_usd => cop(v * trm, 2)[1..].to_owned(),
                Some(v) => thousands(v / trm, 2),
            });
            lock.set(false);
        }
    };
    let (c1, c2) = (convert.clone(), convert.clone());
    usd.connect_changed(move |_| c1(true));
    pesos.connect_changed(move |_| c2(false));

    let (p2, u2) = (pesos.clone(), usd.clone());
    let fill = move || {
        let f = &core().fx;
        let Some((date, trm)) = f.today() else {
            return day.set_text(if f.error.get() { "No se pudo consultar" } else { "Consultando…" });
        };
        big.set_text(&cop(trm, 2));
        match f.change() {
            None => change.set_text(""),
            Some((pct, diff)) => {
                let arrow = if pct > 0.0 { "▲" } else if pct < 0.0 { "▼" } else { "=" };
                change.set_text(&format!("{arrow} {} % · {}", format!("{:.2}", pct.abs()).replace('.', ","), cop(diff.abs(), 2)));
                set_accent(&change, if pct > 0.0 { Some("red") } else if pct < 0.0 { Some("green") } else { None });
            }
        }
        let mut n = date.splitn(3, '-').skip(1).map(|x| x.parse::<usize>().unwrap_or(1));
        let (mo, d) = (n.next().unwrap_or(1), n.next().unwrap_or(1));
        day.set_text(&format!("TRM vigente · {d} de {}", MESES[(mo - 1).min(11)]));
        let h = f.history.borrow();
        let lo = h.iter().map(|x| x.1).fold(f64::MAX, f64::min);
        let hi = h.iter().map(|x| x.1).fold(f64::MIN, f64::max);
        let pad = ((hi - lo) * 0.15).max(1.0);
        spark.set(h.iter().map(|x| &x.1), lo - pad, hi + pad);
        range.set_text(&format!("mín {} · máx {}", cop(lo, 0), cop(hi, 0)));
        pesos.set_placeholder_text(Some(&cop(trm, 2)[1..]));
        convert(true);
        src.set_text(&format!("{} · actualizado {}{}", f.source.get(), ago_long(f.updated.get()), if f.error.get() { " · sin conexión ahora" } else { "" }));
    };
    Page { name: "fx", root, fill: Some(Box::new(fill)), watch: &["fx"], typing: Some(Box::new(move || p2.has_focus() || u2.has_focus())),
           ..Default::default() }
}

pub fn record(w: &'static Win) -> Page {
    let root = page_box(w, "Grabar pantalla", None, "home");
    let state = label("", "dim");
    root.add_(&state);
    let opts = vbox(8);
    opts.add_(&label("AUDIO", "section"));
    let row = hbox(6);
    row.set_homogeneous(true);
    let audio = AUDIO.map(|(key, text)| {
        let b = text_button("chip", text, move || {
            core().recorder.audio.set(key);
            core().changed("rec");
        });
        row.fill(&b);
        (key, b)
    });
    opts.add_(&row);
    opts.add_(&label("QUÉ GRABAR", "section"));
    let acts = hbox(6);
    acts.set_homogeneous(true);
    let big = |ic: &str, title: &str, sub: &str, cb: Box<dyn Fn()>| {
        let inner = hbox(10);
        inner.add_(&icon_px(ic, 24));
        let t = vbox(0);
        t.set_valign(Align::Center);
        t.add_(&label(title, "subtitle"));
        t.add_(&label(sub, "dim small"));
        inner.fill(&t);
        acts.fill(&button("act", &inner, "", cb));
    };
    big("view-fullscreen-symbolic", "Esta pantalla", "Toda la pantalla", Box::new(move || w.collapse_then(|| core().recorder.record(Some(&w.monitor)))));
    big("applets-screenshooter-symbolic", "Un área", "Arrastra un rectángulo", Box::new(move || w.collapse_then(|| core().recorder.record(None))));
    opts.add_(&acts);
    root.add_(&opts);
    let stop = text_button("chip danger", "Detener y guardar", || core().recorder.stop());
    root.add_(&stop);
    let foot = hbox(6);
    foot.fill(&label("Para detener: pasa el ratón por la isla", "dim small"));
    foot.end(&text_button("chip", "Abrir carpeta", move || w.collapse_then(|| open_path(&recorder::folder()))));
    root.add_(&foot);
    let fill = move || {
        let r = &core().recorder;
        for (k, b) in &audio {
            set_class(b, "on", *k == r.audio.get());
        }
        opts.show_all();
        opts.set_visible(r.available() && !r.active());
        opts.set_no_show_all(true); // que el show_all de la ventana no los vuelva a mostrar
        stop.set_visible(r.active());
        stop.set_no_show_all(true);
        let (text, acc) = if !r.available() {
            ("Sin método de grabación en este escritorio".into(), Some("orange"))
        } else if r.active() {
            (format!("Grabando · {}", fmt_secs(r.elapsed())), Some("red"))
        } else if let Some(e) = &*r.error.borrow() {
            (format!("No se pudo grabar: {e}"), Some("red"))
        } else {
            ("Se guarda en Vídeos/Grabaciones (MP4)".into(), None)
        };
        state.set_text(&text);
        set_accent(&state, acc);
    };
    Page { name: "record", root, fill: Some(Box::new(fill)), watch: &["rec"], ..Default::default() }
}

pub fn ms(w: &'static Win) -> Page {
    let root = page_box(w, "Teams y correo", None, "home");
    let list = vbox(2);
    root.add_(&scroller(&list, 400));
    let foot = hbox(6);
    foot.set_halign(Align::End);
    foot.add_(&text_button("chip", "Abrir Teams", move || w.collapse_then(|| core().open_teams())));
    foot.add_(&text_button("chip", "Abrir Outlook", move || w.collapse_then(|| {
        open_web(OUTLOOK_URL);
    })));
    root.add_(&foot);
    let fill = move || {
        clear(&list);
        for (kind, key, title, none) in [
            ("teams", "ms_teams", "TEAMS", "Sin mensajes. Aparecen aquí cuando Teams (abierto) te envía una notificación."),
            ("outlook", "ms_outlook", "CORREO · OUTLOOK", "Sin correos. Aparecen aquí cuando Outlook web (abierto en Chrome) avisa de un correo nuevo."),
        ] {
            let items: Vec<_> = core().notifs.borrow().iter().filter(|n| n.ms == Some(kind)).take(8).cloned().collect();
            if !fold(&list, key, title, items.len(), today_count(items.iter().map(|n| n.time)), kind != "teams") {
                continue;
            }
            for n in &items {
                let sub = if n.body.is_empty() { ago(n.time) } else { format!("{} · {}", n.body, ago(n.time)) };
                let n2 = n.clone();
                list.add_(&row(Row { icon: &n.icon, title: if n.summary.is_empty() { &n.app } else { &n.summary }, sub: &sub, pixbuf: n.pixbuf.as_ref(),
                                     ..Default::default() }, Some(Box::new(move || w.collapse_then(|| core().open_notif(&n2))))));
            }
            if items.is_empty() {
                empty(&list, none);
            }
        }
        list.show_all();
    };
    let open = || {
        core().ms_unread.set(0);
        core().refresh();
    };
    Page { name: "ms", root, fill: Some(Box::new(fill)), watch: &["notifs", "fold"], open: Some(Box::new(open)), ..Default::default() }
}
