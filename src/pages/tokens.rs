//! Página de tokens: consumo de asistentes de IA.
use super::{page_box, Page};
use crate::core::core;
use crate::services::tokens::{DayTotals, TokenReport};
use crate::ui::w::*;
use crate::window::Win;
use gtk::{prelude::*, Align};
use std::collections::BTreeSet;

fn fmt_num(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn provider_name(provider: &str) -> &str {
    match provider {
        "claude" => "Claude",
        "opencode" => "OpenCode",
        "codex" => "Codex",
        "vscode" => "VS Code",
        other => other,
    }
}

fn short_title(title: &str, max: usize) -> String {
    if title.chars().count() <= max {
        return title.to_string();
    }
    let mut s: String = title.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

/// Fila «Semana [barra] 958K / 5M» con una línea debajo: % usado, lo que queda y el reinicio.
fn quota_bar(periodo: &str, spent: u64, limit: u64, pct: f64, reinicio: &str) -> gtk::Box {
    let b = vbox(2);
    let row = hbox(8);
    let name = label_x(periodo, "small", 0.0);
    name.set_width_chars(7);
    row.add_(&name);
    let pb = gtk::ProgressBar::new();
    pb.set_valign(Align::Center);
    pb.set_fraction(if limit > 0 { (pct / 100.0).clamp(0.0, 1.0) } else { 0.0 });
    row.fill(&pb);
    let total = if limit > 0 { format!("{} / {}", fmt_num(spent), fmt_num(limit)) } else { fmt_num(spent) };
    row.end(&label(&total, "small"));
    b.add_(&row);
    let info = if limit > 0 {
        format!("{pct:.0}% usado · quedan {} · {reinicio}", fmt_num(limit.saturating_sub(spent)))
    } else {
        "sin límite configurado".into()
    };
    let cls = if pct >= 100.0 { "red small" } else if pct >= 80.0 { "orange small" } else { "dim small" };
    let l = label_x(&info, cls, 0.0);
    l.set_margin_start(68);
    b.add_(&l);
    b
}

pub fn tokens(w: &'static Win) -> Page {
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar consumo de tokens", || core().tokens.refresh());
    let root = page_box(w, "Tokens", Some(refresh.upcast_ref()), "home");

    // Cabecera
    let head = hbox(6);
    head.add_(&icon_px("cpu-symbolic", 24));
    head.add_(&label("Tokens", "title"));
    head.add_(&label("Uso de tus asistentes de IA", "dim"));
    root.add_(&head);

    // Contenido único en un scroller
    let contenido = vbox(12);
    root.add_(&scroller(&contenido, 420));

    // Errores al final
    let err = label("", "dim small");
    err.set_no_show_all(true);
    root.add_(&err);

    let fill = move || {
        let r: &TokenReport = &core().tokens.report.borrow();
        let today = crate::services::tokens::today_ymd();
        let qs = core().tokens_provider_quotas();

        // Limpiar contenido
        clear(&contenido);

        // ─── 1. HOY ───
        let hoy_section = vbox(4);
        let hoy_title = label("HOY", "section");
        hoy_section.add_(&hoy_title);

        let default_day = DayTotals::default();
        let t = r.by_day.get(&today).unwrap_or(&default_day);
        let today_total = t.input + t.output;

        if today_total == 0 && t.claude == 0 && t.opencode == 0 && t.codex == 0 {
            hoy_section.add_(&label("Aún no hay uso hoy", "dim"));
        } else {
            // Número grande (bigclock)
            let big = label(&fmt_num(today_total), "bigclock");
            big.set_halign(Align::Start);
            hoy_section.add_(&big);

            let sub = label("tokens hoy", "dim");
            sub.set_halign(Align::Start);
            hoy_section.add_(&sub);

            // Reparto por agente (solo >0)
            let mut parts = Vec::new();
            if t.claude > 0 {
                parts.push(format!("Claude {}", fmt_num(t.claude)));
            }
            if t.opencode > 0 {
                parts.push(format!("OpenCode {}", fmt_num(t.opencode)));
            }
            if t.codex > 0 {
                parts.push(format!("Codex {}", fmt_num(t.codex)));
            }
            if !parts.is_empty() {
                let agents_line = label(&parts.join(" · "), "small");
                agents_line.set_halign(Align::Start);
                hoy_section.add_(&agents_line);
            }

            // Línea de detalle: Enviados · Generados · Caché · Costo
            let cache_total = t.cache_read + t.cache_write;
            let mut detail = format!(
                "Enviados {} · Generados {} · Caché reutilizada {}",
                fmt_num(t.input),
                fmt_num(t.output),
                fmt_num(cache_total)
            );
            if t.cost > 0.0 {
                detail.push_str(&format!(" · ${:.2} estimado", t.cost));
            }
            let detail_label = label(&detail, "dim small");
            detail_label.set_halign(Align::Start);
            hoy_section.add_(&detail_label);

            // Nota fija sobre caché
            let cache_note = label("La caché son tokens que el modelo vuelve a leer; no cuentan para el total.", "dim small");
            cache_note.set_halign(Align::Start);
            hoy_section.add_(&cache_note);
        }

        contenido.add_(&hoy_section);

        // ─── 2. POR AGENTE ───
        let agente_section = vbox(8);
        let agente_title = label("POR AGENTE", "section");
        agente_section.add_(&agente_title);

        // Determinar qué proveedores tienen actividad
        let mut active_sources: BTreeSet<String> = BTreeSet::new();
        for q in &qs {
            if q.daily_spent > 0 || q.weekly_spent > 0 {
                active_sources.insert(q.provider.clone());
            }
        }
        for a in &r.by_agent {
            if a.sessions > 0 {
                active_sources.insert(a.source.clone());
            }
        }

        let mut showed_quotas_note = false;

        for q in &qs {
            if !active_sources.contains(&q.provider) {
                continue;
            }

            let block = vbox(4);

            // Nombre del agente y debajo una barra por periodo: semana y hoy.
            block.add_(&label_x(provider_name(&q.provider), "subtitle", 0.0));
            block.add_(&quota_bar("Semana", q.weekly_spent, q.weekly_limit, q.weekly_pct,
                &format!("se reinicia el lunes a las {}", q.reset_weekly)));
            block.add_(&quota_bar("Hoy", q.daily_spent, q.daily_limit, q.daily_pct,
                &format!("se reinicia a las {}", q.reset_daily)));
            // Nota de límites de ejemplo (una sola vez)
            if !showed_quotas_note && q.daily_limit == 1_000_000 && q.weekly_limit == 5_000_000 {
                let note = label(
                    "Límites de ejemplo: ajústalos en ~/.config/isla-dinamica/config.json (quotas)",
                    "dim small",
                );
                note.set_halign(Align::Start);
                block.add_(&note);
                showed_quotas_note = true;
            }

            // Sugerencia de cambio
            if q.suggest_switch {
                if let Some(alt) = &q.best_alternative {
                    let switch_lbl = label(
                        &format!("Cerca del límite: prueba con {}", provider_name(alt)),
                        "orange small",
                    );
                    switch_lbl.set_halign(Align::Start);
                    block.add_(&switch_lbl);
                }
            }

            // Modelos usados
            let mut models: BTreeSet<String> = BTreeSet::new();
            for a in &r.by_agent {
                if a.source == q.provider && a.sessions > 0 && !a.name.starts_with('<') {
                    models.insert(a.name.clone());
                }
            }
            if !models.is_empty() {
                let model_list: Vec<String> = models.into_iter().take(3).collect();
                let models_lbl = label(&format!("Modelos: {}", model_list.join(", ")), "dim small");
                models_lbl.set_halign(Align::Start);
                block.add_(&models_lbl);
            }

            agente_section.add_(&block);
        }

        // Agentes sin actividad
        let all_known = ["claude", "opencode", "codex", "vscode"];
        let mut inactive = Vec::new();
        for src in all_known {
            if !active_sources.contains(src) {
                inactive.push(provider_name(src));
            }
        }
        if !inactive.is_empty() {
            let inactive_lbl = label(&format!("Sin uso: {}", inactive.join(", ")), "dim small");
            inactive_lbl.set_halign(Align::Start);
            agente_section.add_(&inactive_lbl);
        }

        contenido.add_(&agente_section);

        // ─── 3. SESIONES RECIENTES ───
        let ses_section = vbox(8);
        let ses_title = label("SESIONES RECIENTES", "section");
        ses_section.add_(&ses_title);

        if r.sessions.is_empty() {
            ses_section.add_(&label("Sin sesiones recientes", "dim"));
        } else {
            let max_sess_tokens = r
                .sessions
                .iter()
                .map(|s| s.input + s.output)
                .max()
                .unwrap_or(1)
                .max(1);
            let now = crate::util::wall();

            for (i, s) in r.sessions.iter().enumerate() {
                let is_current = i == 0 && now - s.updated <= 900.0;
                let total = s.input + s.output;

                // Primera fila: título + total
                let row1 = hbox(8);
                let title_cls = if is_current { "subtitle" } else { "small" };
                let title_text = short_title(&s.title, 38);
                row1.add_(&label(&title_text, title_cls));
                if is_current {
                    row1.add_(&label("● ahora", "green small"));
                }
                row1.end(&label(&fmt_num(total), "small"));
                ses_section.add_(&row1);

                // Segunda fila: proveedor · modelo · hace X
                let mut sub_parts = Vec::new();
                sub_parts.push(provider_name(&s.source).to_string());
                if !s.model.is_empty() && s.model != s.source {
                    sub_parts.push(s.model.clone());
                }
                sub_parts.push(crate::util::ago_long(s.updated));
                let row2 = hbox(8);
                row2.add_(&label(&sub_parts.join(" · "), "dim small"));
                ses_section.add_(&row2);

                // Barra de progreso fina
                let pb = gtk::ProgressBar::new();
                pb.set_fraction((total as f64 / max_sess_tokens as f64).clamp(0.0, 1.0));
                pb.set_show_text(false);
                pb.set_margin_top(2);
                pb.set_margin_bottom(2);
                ses_section.add_(&pb);
            }
        }

        contenido.add_(&ses_section);

        // ─── 4. ÚLTIMOS 7 DÍAS ───
        let dias_section = vbox(6);
        let dias_title = label("ÚLTIMOS 7 DÍAS", "section");
        dias_section.add_(&dias_title);

        let days_vec: Vec<_> = r.by_day.iter().rev().take(7).collect();
        if days_vec.is_empty() {
            dias_section.add_(&label("Sin datos de los últimos 7 días", "dim"));
        } else {
            let max_day_tokens = days_vec
                .iter()
                .map(|(_, d)| d.input + d.output)
                .max()
                .unwrap_or(1)
                .max(1);

            for (day, d) in days_vec {
                let row = hbox(6);
                let day_name = if *day == today {
                    "Hoy".to_string()
                } else {
                    crate::services::tokens::day_label(day)
                };
                let day_lbl = label(&day_name, "small");
                day_lbl.set_width_chars(10);
                day_lbl.set_halign(Align::Start);
                row.add_(&day_lbl);

                let pb = gtk::ProgressBar::new();
                pb.set_hexpand(true);
                pb.set_fraction(((d.input + d.output) as f64 / max_day_tokens as f64).clamp(0.0, 1.0));
                pb.set_show_text(false);
                row.fill(&pb);

                row.end(&label(&fmt_num(d.input + d.output), "small"));
                dias_section.add_(&row);
            }
        }

        contenido.add_(&dias_section);

        // ─── ERRORES ───
        let mut msgs = Vec::new();
        if let Some(e) = &r.claude_error {
            msgs.push(format!("Claude: {e}"));
        }
        if let Some(e) = &r.opencode_error {
            msgs.push(format!("OpenCode: {e}"));
        }
        if msgs.is_empty() {
            err.set_no_show_all(true);
            err.set_visible(false);
        } else {
            err.set_text(&msgs.join(" · "));
            err.set_visible(true);
        }

        // Mostrar widgets nuevos (GTK3)
        contenido.show_all();
    };

    Page {
        name: "tokens",
        root,
        fill: Some(Box::new(fill)),
        watch: &["tokens"],
        ..Default::default()
    }
}
