//! Página de presencia: configuración de detección facial y bloqueo.
use super::{page_box, fold, Page};
use crate::core::core;
use crate::services::presence::{PresenceMode, PresenceState};
use crate::ui::w::*;
use crate::util::spawn;
use crate::window::Win;
use gtk::{glib, prelude::*, Align, CheckButton, Entry, SpinButton};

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

    // Indicador de modo fantasma
    let ghost_box = hbox(10);
    ghost_box.set_margin_bottom(4);
    ghost_box.set_no_show_all(true);
    let ghost_icon = icon_px("emblem-unreadable-symbolic", 20);
    ghost_box.add_(&ghost_icon);
    let ghost_label = label("Modo fantasma: verificando presencia...", "dim small");
    ghost_label.set_valign(Align::Center);
    ghost_box.fill(&ghost_label);
    body.add_(&ghost_box);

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

    // Selector de modo de validación
    let mode_any = CheckButton::with_label("Cualquier persona (modo a)");
    let mode_specific = CheckButton::with_label("Solo mi rostro (modo b)");
    mode_any.set_active(true);
    mode_specific.set_active(false);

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

        // Modo de validación
        let mode_row = hbox(10);
        mode_row.add_(&label("Modo de validación:", "dim"));
        let mode_any_toggle = mode_any.clone();
        let mode_specific_toggle = mode_specific.clone();
        mode_any.connect_toggled(move |c| {
            if c.is_active() {
                let _ = mode_specific_toggle.set_active(false);
                core().presence_set_mode(PresenceMode::Any);
                core().changed("presence");
            }
        });
        mode_specific.connect_toggled(move |c| {
            if c.is_active() {
                let _ = mode_any_toggle.set_active(false);
                core().presence_set_mode(PresenceMode::Specific);
                core().changed("presence");
            }
        });
        mode_row.add_(&mode_any);
        mode_row.add_(&mode_specific);
        cfg_box.add_(&mode_row);

        body.add_(&cfg_box);
    }

    // Rostro de referencia (modo specific)
    let face_box = vbox(6);
    face_box.set_margin_top(8);
    let face_status = label("Rostro de referencia: comprobando...", "dim small");
    face_status.set_halign(Align::Start);
    face_box.add_(&face_status);
    let face_row = hbox(8);
    let face_status_reg = face_status.clone();
    let register_btn = button("act", &label("Registrar mi rostro", ""), "Captura un frame de la cámara y lo guarda como referencia", move || {
        let st = face_status_reg.clone();
        st.set_text("Capturando rostro... mira a la cámara");
        crate::util::spawn_main(
            || core().presence_capture_reference_face(),
            move |res| {
                match res {
                    Ok(()) => st.set_text("Rostro de referencia: registrado ✓"),
                    Err(e) => st.set_text(&format!("No se pudo registrar: {e}")),
                }
                core().changed("presence");
            },
        );
    });
    face_row.add_(&register_btn);

    let face_status_test = face_status.clone();
    let test_face_btn = button("act", &label("Probar detección", ""), "Hace una captura y te dice si detecta rostro", move || {
        let st = face_status_test.clone();
        st.set_text("Probando detección...");
        crate::util::spawn_main(
            || core().presence_test_detection(),
            move |msg: String| {
                st.set_text(&msg);
            },
        );
    });
    face_row.add_(&test_face_btn);

    let face_status_clear = face_status.clone();
    let clear_face_btn = button("act flat", &label("Borrar rostro", ""), "Elimina el rostro de referencia guardado", move || {
        core().presence_clear_reference_face();
        face_status_clear.set_text("Rostro de referencia: no registrado");
        core().changed("presence");
    });
    face_row.add_(&clear_face_btn);
    face_box.add_(&face_row);
    body.add_(&face_box);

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

    let test_btn = button("act flat", &label("Probar bloqueo", ""), "Probar bloqueo de pantalla ahora", move || {
        core().presence.lock_screen();
    });
    ctrl_box.add_(&test_btn);

    body.add_(&ctrl_box);

    // Información
    let info = multi(
        "La detección de presencia usa la cámara para buscar rostros.         Si no detecta nadie y no hay actividad de teclado/ratón durante el tiempo configurado,         muestra una cuenta atrás y luego entra en modo fantasma (capturas periódicas).         Si tras eso aún no hay nadie, bloquea la pantalla.         Movimiento de mouse o rostro detectado evitan el bloqueo.         Videollamadas activas no cuentan como inactividad.         Funciona solo en el horario y días configurados.         Para el modo 'solo mi rostro' primero registra tu rostro con buena luz.",
        "dim small",
        4,
    );
    body.add_(&info);

    root.add_(&scroller(&body, 420));

    let state_icon_clone = state_icon.clone();
    let state_label_clone = state_label.clone();
    let ghost_box_clone = ghost_box.clone();
    let ghost_label_clone = ghost_label.clone();
    let mode_any_clone = mode_any.clone();
    let mode_specific_clone = mode_specific.clone();

    let fill = move || {
        // Actualizar estado
        let state = core().presence.state.get();
        let (icon, text) = match state {
            PresenceState::Present => ("emblem-ok-symbolic", "Estado: Usuario presente ✓"),
            PresenceState::Away => ("user-away-symbolic", "Estado: Usuario ausente"),
            PresenceState::Warning => ("dialog-warning-symbolic", "Estado: Aviso - bloqueando pronto"),
            PresenceState::Ghost => ("emblem-unreadable-symbolic", "Estado: Modo fantasma - verificando..."),
            PresenceState::Locking => ("system-lock-screen-symbolic", "Estado: Bloqueando pantalla..."),
        };
        state_icon_clone.set_from_icon_name(Some(icon), gtk::IconSize::LargeToolbar);
        state_label_clone.set_text(text);

        // Mostrar/ocultar indicador fantasma
        let is_ghost = core().presence_is_ghost();
        ghost_box_clone.set_visible(is_ghost);
        if is_ghost {
            let progress = core().presence_ghost_progress();
            ghost_label_clone.set_text(&format!("Modo fantasma: verificando presencia... ({:.0}%)", progress * 100.0));
        }

        // Cargar valores de config
        let cfg = core().cfg.borrow();
        let p = &cfg.data["presence"];
        start_entry.set_text(p["start"].as_str().unwrap_or("08:00"));
        end_entry.set_text(p["end"].as_str().unwrap_or("18:00"));
        min_spin.set_value(p["minutes"].as_u64().unwrap_or(5) as f64);
        warn_spin.set_value(p["warn"].as_u64().unwrap_or(30) as f64);
        let days: Vec<u8> = p["days"].as_array().unwrap_or(&vec![]).iter().filter_map(|v| v.as_u64().map(|x| x as u8)).collect();
        // Los checkboxes se actualizan solos por el binding

        // Actualizar modo de validación
        let mode = core().presence_get_mode();
        mode_any_clone.set_active(mode == PresenceMode::Any);
        mode_specific_clone.set_active(mode == PresenceMode::Specific);

        // Estado del rostro de referencia
        let has_face = core().presence_has_reference_face();
        face_status.set_text(if has_face {
            "Rostro de referencia: registrado ✓"
        } else {
            "Rostro de referencia: no registrado (necesario para modo 'solo mi rostro')"
        });
    };

    Page {
        name: "presence",
        root,
        fill: Some(Box::new(fill)),
        watch: &["presence", "features"],
        ..Default::default()
    }
}