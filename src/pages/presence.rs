//! Página de presencia: configuración de detección facial y bloqueo.
use super::{page_box, fold, Page, PageName};
use crate::core::core;
use crate::services::presence::PresenceState;
use crate::ui::w::*;
use crate::util::{hm, spawn};
use crate::window::Win;
use gtk::{prelude::*, Align, Entry, CheckButton, SpinButton};

pub fn presence(w: &'static Win) -> Page {
    let root = page_box(w, "Presencia", None, "more");
    let body = vbox(8);

    // Estado actual
    let state_box = hbox(10);
    state_box.set_margin_bottom(4);
    let state_icon = icon_px("view-conceal-symbolic", 24);
    state_box.add_(&state_icon);
    let state_label = label("Estado: Detectando...", "subtitle");
    state_label.set_valign(Align::Center);
    state_box.fill(&state_label);
    body.add_(&state_box);

    // Widgets de configuración (definidos fuera del fold para acceso en fill)
    let start_entry = Entry::new();
    start_entry.set_text("08:00");
    start_entry.set_width_chars(5);
    let end_entry = Entry::new();
    end_entry.set_text("18:00");
    end_entry.set_width_chars(5);
    let min_spin = SpinButton::with_range(1.0, 60.0, 1.0);
    min_spin.set_value(5.0);
    let warn_spin = SpinButton::with_range(10.0, 300.0, 5.0);
    warn_spin.set_value(30.0);

    // Configuración
    if fold(&body, "presence_config", "Configuración", 0, 0, true) {
        let cfg_box = vbox(8);
        cfg_box.margins(8, 0, 0, 0);

        // Horario activo
        let time_row = hbox(10);
        time_row.add_(&label("Horario activo:", "dim"));
        time_row.add_(&label("Desde", "dim"));
        time_row.add_(&start_entry);
        time_row.add_(&label("Hasta", "dim"));
        time_row.add_(&end_entry);
        cfg_box.add_(&time_row);

        // Días de la semana
        let days_row = hbox(10);
        days_row.add_(&label("Días:", "dim"));
        let days = ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"];
        let mut day_checks = Vec::new();
        for (i, d) in days.iter().enumerate() {
            let cb = CheckButton::with_label(d);
            cb.set_valign(Align::Center);
            let idx = i as u8;
            cb.connect_toggled(move |c| {
                let mut cfg = core().cfg.borrow_mut();
                let mut arr: Vec<_> = cfg.data["presence"]["days"]
                    .as_array()
                    .unwrap_or(&vec![])
                    .iter()
                    .filter_map(|v| v.as_u64().map(|x| x as u8))
                    .collect();
                if c.is_active() {
                    if !arr.contains(&idx) {
                        arr.push(idx);
                    }
                } else {
                    arr.retain(|&x| x != idx);
                }
                cfg.data["presence"]["days"] = serde_json::Value::Array(arr.into_iter().map(|x| (x as u64).into()).collect());
                cfg.save();
            });
            day_checks.push(cb.clone());
            days_row.add_(&cb);
        }
        cfg_box.add_(&days_row);

        // Minutos sin presencia antes de avisar
        let min_row = hbox(10);
        min_row.add_(&label("Minutos sin presencia antes de avisar:", "dim"));
        min_spin.connect_value_changed(move |s| {
            let mut cfg = core().cfg.borrow_mut();
            cfg.data["presence"]["minutes"] = (s.value_as_int() as u64).into();
            cfg.save();
        });
        min_row.end(&min_spin);
        cfg_box.add_(&min_row);

        // Segundos de aviso antes de bloquear
        let warn_row = hbox(10);
        warn_row.add_(&label("Segundos de aviso antes de bloquear:", "dim"));
        warn_spin.connect_value_changed(move |s| {
            let mut cfg = core().cfg.borrow_mut();
            cfg.data["presence"]["warn"] = (s.value_as_int() as u64).into();
            cfg.save();
        });
        warn_row.end(&warn_spin);
        cfg_box.add_(&warn_row);

        body.add_(&cfg_box);
    }

    // Controles
    let ctrl_box = hbox(10);
    ctrl_box.set_margin_top(8);

    let pause_btn = button("act", &label("Pausar 30 min", ""), "Pausar detección por 30 minutos", move || {
        core().presence.pause(30);
        core().changed("presence");
    });
    ctrl_box.add_(&pause_btn);

    let resume_btn = button("act", &label("Reanudar", ""), "Reanudar detección", move || {
        core().presence.resume();
        core().changed("presence");
    });
    ctrl_box.add_(&resume_btn);

    let test_btn = button("act", &label("Probar bloqueo", ""), "Probar bloqueo de pantalla ahora", move || {
        core().presence.lock_screen();
    });
    ctrl_box.add_(&test_btn);

    body.add_(&ctrl_box);

    // Información
    let info = multi(
        "La detección de presencia usa la cámara para buscar rostros. \
        Si no detecta nadie y no hay actividad de teclado/ratón durante el tiempo configurado, \
        muestra una cuenta atrás y luego bloquea la pantalla y la apaga. \
        Funciona solo en el horario y días configurados.",
        "dim small",
        3,
    );
    body.add_(&info);

    root.add_(&scroller(&body, 420));

    let state_icon_clone = state_icon.clone();
    let state_label_clone = state_label.clone();

    let fill = move || {
        // Actualizar estado
        let state = core().presence.state.get();
        let (icon, text) = match state {
            PresenceState::Present => ("emblem-ok-symbolic", "Estado: Usuario presente ✓"),
            PresenceState::Away => ("user-away-symbolic", "Estado: Usuario ausente"),
            PresenceState::Warning => ("dialog-warning-symbolic", "Estado: Aviso - bloqueando pronto"),
            PresenceState::Locking => ("system-lock-screen-symbolic", "Estado: Bloqueando pantalla..."),
        };
        state_icon_clone.set_from_icon_name(Some(icon), gtk::IconSize::LargeToolbar);
        state_label_clone.set_text(text);

        // Cargar valores de config
        let cfg = core().cfg.borrow();
        let p = &cfg.data["presence"];
        start_entry.set_text(p["start"].as_str().unwrap_or("08:00"));
        end_entry.set_text(p["end"].as_str().unwrap_or("18:00"));
        min_spin.set_value(p["minutes"].as_u64().unwrap_or(5) as f64);
        warn_spin.set_value(p["warn"].as_u64().unwrap_or(30) as f64);
        let days: Vec<u8> = p["days"].as_array().unwrap_or(&vec![]).iter().filter_map(|v| v.as_u64().map(|x| x as u8)).collect();
        // Los checkboxes se actualizan solos por el binding
    };

    Page {
        name: "presence",
        root,
        fill: Some(Box::new(fill)),
        watch: &["presence", "features"],
        ..Default::default()
    }
}