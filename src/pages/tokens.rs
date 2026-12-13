//! Página de tokens: consumo de Claude Code y OpenCode.
use super::{page_box, Page};
use crate::core::core;
use crate::services::tokens::{DayTotals, TokenReport};
use crate::ui::w::*;
use crate::window::Win;
use gtk::{prelude::*, Align};
use std::collections::BTreeMap;

fn fmt_num(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn card(title: &str, value: &str, subtitle: &str) -> gtk::Box {
    let c = vbox(4);
    c.set_hexpand(true);
    c.set_valign(Align::Center);
    c.style_context().add_class("card");
    let t = label(title, "section");
    t.set_halign(Align::Start);
    c.add_(&t);
    let v = label(value, "big");
    v.set_halign(Align::Start);
    c.add_(&v);
    let s = label(subtitle, "dim small");
    s.set_halign(Align::Start);
    c.add_(&s);
    c
}

fn total_tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> u64 {
    input + output + cache_read + cache_write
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
    if title.chars().count() <= max { return title.to_string(); }
    let mut s: String = title.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

pub fn tokens(w: &'static Win) -> Page {
    let refresh = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar consumo de tokens", || core().tokens.refresh());
    let root = page_box(w, "Tokens", Some(refresh.upcast_ref()), "home");

    let head = hbox(6);
    head.add_(&icon_px("cpu-symbolic", 24));
    head.add_(&label("Tokens", "title"));
    head.add_(&label("Consumo de Claude Code y OpenCode", "dim"));
    root.add_(&head);

    // Las sesiones recientes van siempre arriba y a la vista.
    let ses = label("SESIONES / AGENTES RECIENTES", "section");
    ses.set_margin_top(8);
    root.add_(&ses);
    let ses_list = vbox(6);
    root.add_(&scroller(&ses_list, 140));

    // Todo lo demás en un único scroller: las sesiones quedan fijas arriba y
    // el resto no se sale del alto máximo del panel.
    let resto = vbox(8);

    let hoy = label("HOY", "section");
    hoy.set_margin_top(8);
    resto.add_(&hoy);

    let hoy_row = hbox(8);
    hoy_row.set_hexpand(true);
    let hoy_in = card("Entrada", "—", "tokens input");
    let hoy_out = card("Salida", "—", "tokens output");
    let hoy_cache = card("Caché", "—", "lectura + escritura");
    let hoy_cost = card("Costo", "—", "USD estimado");
    hoy_row.fill(&hoy_in);
    hoy_row.fill(&hoy_out);
    hoy_row.fill(&hoy_cache);
    hoy_row.fill(&hoy_cost);
    resto.add_(&hoy_row);

    let agentes = label("CONSUMO POR AGENTE · DIARIO / SEMANAL / TOTAL", "section");
    agentes.set_margin_top(8);
    resto.add_(&agentes);
    let nota = multi("Pulsa un agente para desplegar su detalle · Barras: entrada + salida; «total» incluye caché.", "dim small", 2);
    nota.set_margin_bottom(2);
    resto.add_(&nota);
    let agentes_list = vbox(2);
    resto.add_(&agentes_list);

    let dias = label("ÚLTIMOS 7 DÍAS", "section");
    dias.set_margin_top(8);
    resto.add_(&dias);
    let dias_list = vbox(4);
    resto.add_(&dias_list);

    root.add_(&scroller(&resto, 300));

    let err = label("", "dim small");
    err.set_no_show_all(true);
    root.add_(&err);

    // Qué agente está desplegado (se conserva entre refrescos de tokens).
    let open_agent: std::rc::Rc<std::cell::RefCell<Option<String>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));

    let hoy_in_lb = hoy_in.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_out_lb = hoy_out.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_cache_lb = hoy_cache.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_cost_lb = hoy_cost.children()[1].clone().downcast::<gtk::Label>().unwrap();

    let fill = move || {
        let r: &TokenReport = &core().tokens.report.borrow();
        let today = crate::services::tokens::today_ymd();
        let default_day = DayTotals::default();
        let t = r.by_day.get(&today).unwrap_or(&default_day);

        hoy_in_lb.set_text(&fmt_num(t.input));
        hoy_out_lb.set_text(&fmt_num(t.output));
        hoy_cache_lb.set_text(&format!("{} / {}", fmt_num(t.cache_read), fmt_num(t.cache_write)));
        hoy_cost_lb.set_text(&if t.cost > 0.0 { format!("${:.4}", t.cost) } else { "—".into() });

        for child in agentes_list.children() { agentes_list.remove(&child); }

        // Agrupar por proveedor/agente: cada bloque incluye su consumo diario,
        // semanal y total, más el desglose de modelos que lo componen.
        let qs = core().tokens_provider_quotas();
        let mut by_source: BTreeMap<String, Vec<&crate::services::tokens::AgentTotals>> = BTreeMap::new();
        for a in &r.by_agent {
            by_source.entry(a.source.clone()).or_default().push(a);
        }

        let mut grupos: Vec<(usize, &crate::services::tokens::ProviderQuota, u64, usize)> = qs
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let models = by_source.get(&q.provider).map(|v| v.as_slice()).unwrap_or(&[]);
                let total: u64 = models.iter().map(|a| total_tokens(a.input, a.output, a.cache_read, a.cache_write)).sum();
                let sessions: usize = models.iter().map(|a| a.sessions).sum();
                (i, q, total, sessions)
            })
            .collect();
        // Primero los agentes con actividad, luego por consumo total.
        grupos.sort_by(|a, b| {
            let act_a = (a.3 > 0 || a.2 > 0 || a.1.daily_spent > 0 || a.1.weekly_spent > 0) as u8;
            let act_b = (b.3 > 0 || b.2 > 0 || b.1.daily_spent > 0 || b.1.weekly_spent > 0) as u8;
            act_b.cmp(&act_a).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0))
        });

        let registry: std::rc::Rc<std::cell::RefCell<Vec<(String, gtk::Revealer, gtk::Image)>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

        let mut sin_actividad: Vec<&str> = Vec::new();
        for (_, q, total, sessions) in grupos {
            let activo = sessions > 0 || total > 0 || q.daily_spent > 0 || q.weekly_spent > 0;
            if !activo {
                sin_actividad.push(provider_name(&q.provider));
                continue;
            }

            let key = q.provider.clone();
            let is_open = open_agent.borrow().as_deref() == Some(key.as_str());

            // Cabecera clicable: hace de desplegable. Resume día/semana/total
            // incluso plegada, para no tener que abrirla solo para ver cifras.
            let head = hbox(8);
            head.set_hexpand(true);
            let ico = icon_sized(if is_open { "pan-down-symbolic" } else { "pan-end-symbolic" }, gtk::IconSize::Menu);
            ico.set_pixel_size(12);
            head.add_(&ico);
            head.add_(&label(provider_name(&q.provider), "subtitle"));
            head.add_(&label(&format!("{sessions} ses."), "dim small"));
            head.end(&label(&format!(
                "día {} · sem {} · tot {}",
                fmt_num(q.daily_spent), fmt_num(q.weekly_spent), fmt_num(total)
            ), "dim small"));

            let reg = registry.clone();
            let open2 = open_agent.clone();
            let key2 = key.clone();
            let btn = button("sechead", &head, "Mostrar u ocultar el detalle", move || {
                let nuevo = {
                    let cur = open2.borrow();
                    if cur.as_deref() == Some(key2.as_str()) { None } else { Some(key2.clone()) }
                };
                *open2.borrow_mut() = nuevo.clone();
                for (k, rev, ic) in reg.borrow().iter() {
                    let on = nuevo.as_deref() == Some(k.as_str());
                    rev.set_reveal_child(on);
                    set_icon(ic, if on { "pan-down-symbolic" } else { "pan-end-symbolic" }, gtk::IconSize::Menu);
                    ic.set_pixel_size(12);
                }
            });
            btn.set_hexpand(true);

            // Contenido desplegable.
            let detalle = vbox(4);

            let drow = hbox(8);
            drow.add_(&label("Diario", "dim small"));
            if q.daily_limit > 0 {
                drow.end(&label(&format!(
                    "{} / {} · queda {} · restaura {}",
                    fmt_num(q.daily_spent), fmt_num(q.daily_limit),
                    fmt_num(q.daily_limit.saturating_sub(q.daily_spent)), q.reset_daily
                ), "dim small"));
            } else {
                drow.end(&label(&format!("{} consumidos · sin límite configurado", fmt_num(q.daily_spent)), "dim small"));
            }
            detalle.add_(&drow);
            let dpb = gtk::ProgressBar::new();
            dpb.set_fraction((q.daily_pct.clamp(0.0, 100.0) / 100.0) as f64);
            dpb.set_show_text(true);
            dpb.set_text(Some(&format!(" {} usado de {} ", fmt_num(q.daily_spent), fmt_num(q.daily_limit))));
            detalle.add_(&dpb);

            let wrow = hbox(8);
            wrow.add_(&label("Semanal", "dim small"));
            if q.weekly_limit > 0 {
                wrow.end(&label(&format!(
                    "{} / {} · queda {} · restaura {}",
                    fmt_num(q.weekly_spent), fmt_num(q.weekly_limit),
                    fmt_num(q.weekly_limit.saturating_sub(q.weekly_spent)), q.reset_weekly
                ), "dim small"));
            } else {
                wrow.end(&label(&format!("{} consumidos · sin límite configurado", fmt_num(q.weekly_spent)), "dim small"));
            }
            detalle.add_(&wrow);
            let wpb = gtk::ProgressBar::new();
            wpb.set_fraction((q.weekly_pct.clamp(0.0, 100.0) / 100.0) as f64);
            wpb.set_show_text(true);
            wpb.set_text(Some(&format!(" queda {} esta semana ", fmt_num(q.weekly_limit.saturating_sub(q.weekly_spent)))));
            detalle.add_(&wpb);

            let models = by_source.get(&q.provider).map(|v| v.as_slice()).unwrap_or(&[]);
            if !models.is_empty() {
                let detalle_modelos: Vec<String> = models.iter().map(|a| {
                    let t = total_tokens(a.input, a.output, a.cache_read, a.cache_write);
                    format!("{} ({} ses., {})", a.name, a.sessions, fmt_num(t))
                }).collect();
                detalle.add_(&multi(&format!("Modelos: {}", detalle_modelos.join(" · ")), "dim small", 3));
            }

            if q.suggest_switch {
                if let Some(alt) = &q.best_alternative {
                    detalle.add_(&label(&format!("→ sugerido: cambiar a {} (más tokens disponibles)", alt), "orange small"));
                }
            }

            let rev = gtk::Revealer::new();
            rev.set_transition_type(gtk::RevealerTransitionType::SlideDown);
            rev.set_transition_duration(120);
            rev.add(&detalle);
            rev.set_reveal_child(is_open);

            registry.borrow_mut().push((key, rev.clone(), ico));

            let bloque = vbox(2);
            bloque.add_(&btn);
            bloque.add_(&rev);
            agentes_list.add_(&bloque);

            let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
            sep.set_margin_top(1);
            sep.set_margin_bottom(1);
            agentes_list.add_(&sep);
        }

        if !sin_actividad.is_empty() {
            agentes_list.add_(&label(&format!("Sin actividad registrada: {}", sin_actividad.join(", ")), "dim small"));
        }
        if r.by_agent.is_empty() && r.sessions.is_empty() {
            agentes_list.add_(&label("Sin datos de agentes (aún no hay sesiones con uso)", "dim"));
            agentes_list.add_(&label("Tip: Claude lee ~/.claude/projects/**/*.jsonl y OpenCode ~/.local/share/opencode/opencode.db", "dim small"));
        }

        for child in dias_list.children() { dias_list.remove(&child); }
        let mut count = 0;
        let max_day = r.by_day.values().rev().take(7).map(|d| d.input + d.output).max().unwrap_or(0).max(1);
        for (day, d) in r.by_day.iter().rev().take(7) {
            let row = vbox(2);
            let top = hbox(8);
            top.add_(&label(day, "dim"));
            top.add_(&label(&format!("{} eventos", d.sessions), "small"));
            top.end(&label(&format!("in {} · out {} · caché {}", fmt_num(d.input), fmt_num(d.output), fmt_num(d.cache_read + d.cache_write)), "small"));
            row.add_(&top);
            let pb = gtk::ProgressBar::new();
            pb.set_fraction(((d.input + d.output) as f64 / max_day as f64).clamp(0.0, 1.0));
            pb.set_show_text(false);
            row.add_(&pb);
            dias_list.add_(&row);
            count += 1;
        }
        if count == 0 { dias_list.add_(&label("Sin datos (aún no se registraron tokens)", "dim")); }

        for child in ses_list.children() { ses_list.remove(&child); }
        if r.sessions.is_empty() {
            ses_list.add_(&label("Sin sesiones con uso registrado", "dim"));
            ses_list.add_(&label("Claude: se lee de ~/.claude/projects/**/*.jsonl · OpenCode: de ~/.local/share/opencode/opencode.db", "dim small"));
        } else {
            let max_s = r.sessions.iter().map(|s| total_tokens(s.input,s.output,s.cache_read,s.cache_write)).max().unwrap_or(1).max(1);
            let avg_s = {
                let sum: u64 = r.sessions.iter().map(|s| total_tokens(s.input,s.output,s.cache_read,s.cache_write)).sum();
                sum / (r.sessions.len() as u64).max(1)
            };
            ses_list.add_(&label(&format!("Promedio por sesión: {} tokens · {} sesiones mostradas", fmt_num(avg_s), r.sessions.len()), "dim small"));
            let ahora = crate::util::wall();
            for (i, s) in r.sessions.iter().enumerate() {
                // La sesión más reciente es la que está consumiendo ahora si se actualizó hace poco.
                // «Ahora» = se actualizó en los últimos 15 minutos.
                let es_actual = i == 0 && ahora - s.updated <= 900.0;
                let tot = total_tokens(s.input, s.output, s.cache_read, s.cache_write);
                let row = vbox(2);
                let top = hbox(8);
                let name = format!("[{}] {}", s.source, short_title(&s.title, 42));
                top.add_(&label(&name, if es_actual { "subtitle" } else { "small" }));
                if es_actual {
                    top.add_(&label("● Sesión actual", "green small"));
                } else if i == 0 {
                    top.add_(&label("última", "dim small"));
                }
                if !s.model.is_empty() && s.model != s.source {
                    top.add_(&label(&s.model, "dim small"));
                }
                top.end(&label(&format!("total {}", fmt_num(tot)), "dim small"));
                row.add_(&top);
                let pb = gtk::ProgressBar::new();
                pb.set_fraction((tot as f64 / max_s as f64).clamp(0.0, 1.0));
                pb.set_show_text(true);
                pb.set_text(Some(&format!("in {} · out {} · caché r/w {}/{}{}",
                    fmt_num(s.input), fmt_num(s.output), fmt_num(s.cache_read), fmt_num(s.cache_write),
                    if s.cost > 0.0 { format!(" · ${:.4}", s.cost) } else { String::new() }
                )));
                row.add_(&pb);
                ses_list.add_(&row);
            }
        }

        let mut msgs = Vec::new();
        if let Some(e) = &r.claude_error { msgs.push(format!("Claude: {e}")); }
        if let Some(e) = &r.opencode_error { msgs.push(format!("OpenCode: {e}")); }
        if msgs.is_empty() {
            err.set_no_show_all(true);
            err.set_visible(false);
        } else {
            err.set_text(&msgs.join(" · "));
            err.set_visible(true);
        }

        // Las filas se crean después de que la ventana ya se haya mostrado; en GTK3
        // los widgets nuevos nacen ocultos, así que hay que mostrarlos explícitamente.
        agentes_list.show_all();
        dias_list.show_all();
        ses_list.show_all();
    };

    Page {
        name: "tokens",
        root,
        fill: Some(Box::new(fill)),
        watch: &["tokens"],
        ..Default::default()
    }
}
