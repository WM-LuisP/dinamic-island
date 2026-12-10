// Páginas de «Más opciones»: sistema, descargas, portapapeles, acciones,
// funciones y tareas en curso.
use super::*;
use crate::providers::{actions, tokens as token_data};
use gtk4::Switch;

/// CPU, RAM, micrófono/cámara y dólar.
pub(super) fn system(ui: &Rc<Ui>) {
    let (sys, trm) = {
        let st = ui.state.borrow();
        (st.sys.clone(), st.trm)
    };
    let card = section("RECURSOS");
    for (text, pct) in [
        (format!("CPU · {}%", sys.cpu_pct), sys.cpu_pct),
        (
            format!("RAM · {}% ({})", sys.ram_used_pct, sys.ram_text),
            sys.ram_used_pct,
        ),
    ] {
        card.append(&label(&text));
        let pb = ProgressBar::new();
        pb.set_fraction(f64::from(pct) / 100.0);
        card.append(&pb);
    }
    ui.detail.append(&card);

    let card = section("PRIVACIDAD");
    let uso = |on| if on { "en uso" } else { "libre" };
    card.append(&label(&format!("🎙 Micrófono: {}", uso(sys.mic_on))));
    card.append(&label(&format!("📷 Cámara: {}", uso(sys.cam_on))));
    ui.detail.append(&card);

    let card = section("DÓLAR (TRM)");
    card.append(&label(&match trm {
        Some(v) => format!("1 USD = {v:.2} COP"),
        None => "sin datos".into(),
    }));
    ui.detail.append(&card);
}

/// Última descarga y acceso a la carpeta.
pub(super) fn downloads(ui: &Rc<Ui>) {
    let card = section("RECIENTES");
    let list = downloads::recent(5);
    if list.is_empty() {
        card.append(&label("sin descargas"));
    }
    for (name, when) in list {
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let l = label(&name);
        l.set_hexpand(true);
        l.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        l.set_max_width_chars(22);
        l.set_tooltip_text(Some(&name));
        let t = label(&token_data::hace(when));
        t.add_css_class("dim");
        row.append(&l);
        row.append(&t);
        card.append(&row);
    }
    card.append(&button(ui, "Abrir carpeta", "Abrir Descargas", |ui| {
        let Some(dir) = dirs::download_dir() else {
            return flash(ui, "⚠ sin carpeta de descargas", 5);
        };
        if let Err(e) = open_url(&dir.to_string_lossy()) {
            flash(ui, format!("⚠ {e}"), 5);
        }
    }));
    ui.detail.append(&card);
}

/// Historial de texto copiado; clic → vuelve al portapapeles.
pub(super) fn clipboard(ui: &Rc<Ui>) {
    let list = ui.state.borrow().clip.clone();
    let card = section("HISTORIAL");
    if list.is_empty() {
        card.append(&label("vacío"));
    }
    for text in &list {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let t = text.clone();
        let b = button(ui, &line, "Copiar de nuevo", move |ui| {
            let t = t.clone();
            quick_action(ui, move || clipboard::write(&t), "copiado");
        });
        if let Some(l) = b.child().and_downcast::<Label>() {
            l.set_xalign(0.0);
            l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            l.set_max_width_chars(28);
        }
        card.append(&b);
    }
    if !list.is_empty() {
        card.append(&button(ui, "Vaciar", "Borrar el historial", |ui| {
            ui.state.borrow_mut().clip.clear();
        }));
    }
    ui.detail.append(&card);
}

pub(super) fn actions(ui: &Rc<Ui>) {
    let (recording, confirm) = {
        let st = ui.state.borrow();
        (st.rec.is_some(), st.confirm_logout)
    };
    let card = section("PANTALLA");
    card.append(&button(ui, "📸 Captura", "Elegir una región", |ui| {
        quick_action(ui, actions::screenshot, "captura guardada");
    }));
    if recording {
        let b = button(ui, "■ Detener grabación", "Guardar el video", |ui| {
            let Some((child, path)) = ui.state.borrow_mut().rec.take() else {
                return;
            };
            quick_action(
                ui,
                move || actions::stop_recording(child, &path),
                "video guardado",
            );
        });
        b.add_css_class("danger");
        card.append(&b);
    } else {
        card.append(&button(ui, "⏺ Grabar pantalla", "Grabar a Videos", record));
    }
    card.append(&button(ui, "🌙 Apagar pantalla", "Apagar el monitor", |ui| {
        quick_action(ui, actions::screen_off, "pantalla apagada");
    }));
    ui.detail.append(&card);

    let card = section("SESIÓN");
    card.append(&button(ui, "🔒 Bloquear", "Bloquear la sesión", |ui| {
        quick_action(ui, actions::lock, "bloqueada");
    }));
    let b = if confirm {
        let b = button(ui, "¿Cerrar sesión?", "Cierra todas las aplicaciones", |ui| {
            ui.state.borrow_mut().confirm_logout = false;
            quick_action(ui, actions::logout, "cerrando sesión");
        });
        b.add_css_class("danger");
        b
    } else {
        button(ui, "⏻ Cerrar sesión", "Pide confirmación", |ui| {
            ui.state.borrow_mut().confirm_logout = true;
        })
    };
    card.append(&b);
    ui.detail.append(&card);

    let card = section("MODO AVIÓN");
    let row = GtkBox::new(Orientation::Horizontal, 4);
    for (text, on) in [("Activar", true), ("Desactivar", false)] {
        row.append(&button(ui, text, "nmcli radio all", move |ui| {
            quick_action(ui, move || actions::airplane(on), "modo avión");
        }));
    }
    card.append(&row);
    ui.detail.append(&card);
}

fn record(ui: &Rc<Ui>) {
    match actions::start_recording() {
        Ok(rec) => ui.state.borrow_mut().rec = Some(rec),
        Err(e) => return flash(ui, format!("⚠ {e}"), 5),
    }
    flash(ui, "⏺ grabando", 3);
    // Si el compositor no lo soporta, el grabador sale enseguida.
    let u = ui.clone();
    glib::timeout_add_local_once(Duration::from_millis(1500), move || {
        let died = {
            let mut st = u.state.borrow_mut();
            let died = st
                .rec
                .as_mut()
                .is_some_and(|(c, _)| matches!(c.try_wait(), Ok(Some(_))));
            if died {
                st.rec = None;
            }
            died
        };
        if died {
            flash(&u, "⚠ no se pudo grabar en este escritorio", 5);
        }
    });
}

pub(super) fn functions(ui: &Rc<Ui>) {
    let cfg = ui.cfg.borrow().clone();
    let card = section("MÓDULOS");
    for (name, text) in [
        ("weather", "Clima"),
        ("tokens", "Tokens"),
        ("forex", "Dólar"),
        ("clipboard", "Portapapeles"),
        ("downloads", "Descargas"),
    ] {
        card.append(&switch_row(ui, text, module_on(&cfg, name), move |ui, on| {
            set_module(&mut ui.cfg.borrow_mut(), name, on);
            module_changed(ui, name, on);
        }));
    }
    ui.detail.append(&card);

    let card = section("RELOJ");
    card.append(&switch_row(ui, "Formato 24 horas", cfg.hour24, |ui, on| {
        ui.cfg.borrow_mut().hour24 = on;
        update_clock(ui);
    }));
    ui.detail.append(&card);
}

/// Al apagar se descartan los datos; al encender, los sondeos lentos se adelantan.
fn module_changed(ui: &Rc<Ui>, name: &'static str, on: bool) {
    if !on {
        let mut st = ui.state.borrow_mut();
        match name {
            "weather" => st.weather = None,
            "tokens" => st.token_report = Default::default(),
            "forex" => st.trm = None,
            "clipboard" => st.clip.clear(),
            _ => st.last_dl = None,
        }
        return;
    }
    let tx = ui.aux_out.clone();
    let city = ui.cfg.borrow().city.clone();
    std::thread::spawn(move || {
        let msg = match name {
            "weather" => AuxMsg::Weather(weather::fetch(city.as_deref())),
            "tokens" => AuxMsg::Tokens(token_data::fetch_token_report()),
            "forex" => AuxMsg::Forex(forex::usd_cop()),
            _ => return, // portapapeles y descargas ya sondean cada 2 s
        };
        let _ = tx.send(msg);
    });
}

fn switch_row(
    ui: &Rc<Ui>,
    text: &str,
    on: bool,
    set: impl Fn(&Rc<Ui>, bool) + 'static,
) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let l = label(text);
    l.set_hexpand(true);
    let s = Switch::new();
    s.set_active(on);
    s.set_valign(Align::Center);
    s.update_property(&[gtk4::accessible::Property::Label(text)]);
    let u = ui.clone();
    s.connect_active_notify(move |s| {
        set(&u, s.is_active());
        let saved = config::save(&u.cfg.borrow());
        if let Err(e) = saved {
            flash(&u, format!("⚠ config: {e}"), 5);
        }
    });
    row.append(&l);
    row.append(&s);
    row
}

/// Lista de lo que resume la burbuja «+N».
pub(super) fn tasks(ui: &Rc<Ui>) {
    let list = activities(&ui.state.borrow());
    let card = section("EN CURSO");
    if list.is_empty() {
        card.append(&label("nada en curso"));
    }
    for (text, page) in list {
        let b = button(ui, &text, "Abrir", move |ui| set_page(ui, page));
        if let Some(l) = b.child().and_downcast::<Label>() {
            l.set_xalign(0.0);
            l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            l.set_max_width_chars(28);
        }
        card.append(&b);
    }
    ui.detail.append(&card);
}
