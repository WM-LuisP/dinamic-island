//! Página de tokens: consumo de Claude Code y OpenCode.
use super::{Page, PageName};
use crate::core::core;
use crate::services::tokens::{DayTotals, ProviderQuota, Session, TokenReport};
use crate::ui::w::*;
use crate::window::Win;
use gtk::{prelude::*, Align};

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

pub fn tokens(w: &'static Win) -> Page {
    let root = vbox(8);
    root.margins(16, 12, 16, 14);

    let head = hbox(6);
    head.add_(&icon_px("cpu-symbolic", 24));
    head.add_(&label("Tokens", "title"));
    head.add_(&label("Consumo de Claude Code y OpenCode", "dim"));
    root.add_(&head);

    // ── hoy ──
    let hoy = label("HOY", "section");
    hoy.set_margin_top(8);
    root.add_(&hoy);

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
    root.add_(&hoy_row);

    // ── últimos 7 días ──
    let dias = label("ÚLTIMOS 7 DÍAS", "section");
    dias.set_margin_top(8);
    root.add_(&dias);

    let dias_list = vbox(4);
    root.add_(&scroller(&dias_list, 200));

    // ── cuotas por proveedor ──
    let cuotas = label("CUOTAS POR PROVEEDOR", "section");
    cuotas.set_margin_top(8);
    root.add_(&cuotas);

    let cuotas_list = vbox(4);
    root.add_(&scroller(&cuotas_list, 160));

    // ── sesiones recientes ──
    let ses = label("SESIONES RECIENTES", "section");
    ses.set_margin_top(8);
    root.add_(&ses);

    let ses_list = vbox(4);
    root.add_(&scroller(&ses_list, 200));

    // errores
    let err = label("", "dim small");
    err.set_no_show_all(true);
    root.add_(&err);

    let hoy_in_lb = hoy_in.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_out_lb = hoy_out.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_cache_lb = hoy_cache.children()[1].clone().downcast::<gtk::Label>().unwrap();
    let hoy_cost_lb = hoy_cost.children()[1].clone().downcast::<gtk::Label>().unwrap();

    let fill = move || {
        let r: &TokenReport = &core().tokens.report.borrow();
        let today = chrono_hack_today();
        let default_day = DayTotals::default();
        let t = r.by_day.get(&today).unwrap_or(&default_day);

        hoy_in_lb.set_text(&fmt_num(t.input));
        hoy_out_lb.set_text(&fmt_num(t.output));
        hoy_cache_lb.set_text(&format!("{} / {}", fmt_num(t.cache_read), fmt_num(t.cache_write)));
        hoy_cost_lb.set_text(&if t.cost > 0.0 { format!("${:.4}", t.cost) } else { "gratis".into() });

        // últimos 7 días
        for child in dias_list.children() {
            dias_list.remove(&child);
        }
        let mut count = 0;
        for (day, d) in r.by_day.iter().rev().take(7) {
            let row = hbox(8);
            row.add_(&label(day, "dim"));
            row.add_(&label(&format!("{} sesiones", d.sessions), "small"));
            row.end(&label(&format!("in {} · out {}", fmt_num(d.input), fmt_num(d.output)), "small"));
            dias_list.add_(&row);
            count += 1;
        }
        if count == 0 {
            dias_list.add_(&label("Sin datos", "dim"));
        }

        // cuotas por proveedor
        for child in cuotas_list.children() {
            cuotas_list.remove(&child);
        }
        let qs = core().tokens_provider_quotas();
        if qs.is_empty() {
            cuotas_list.add_(&label("Sin cuotas configuradas", "dim"));
        } else {
            for q in &qs {
                let row = vbox(2);
                let top = hbox(8);
                top.add_(&label(&q.provider, "small"));
                top.end(&label(&format!("{:.0}% diario", q.daily_pct), "dim small"));
                row.add_(&top);
                let pb = gtk::ProgressBar::new();
                pb.set_fraction(q.daily_pct.clamp(0.0, 100.0) / 100.0);
                pb.set_show_text(true);
                pb.set_text(Some(&format!(
                    "{}/{} diario · {}/{} semanal · restaura {}",
                    fmt_num(q.daily_spent), fmt_num(q.daily_limit),
                    fmt_num(q.weekly_spent), fmt_num(q.weekly_limit),
                    q.reset_daily
                )));
                row.add_(&pb);
                if q.suggest_switch {
                    if let Some(alt) = &q.best_alternative {
                        let sug = label(&format!("→ sugerido: cambiar a {} (más tokens disponibles)", alt), "orange small");
                        row.add_(&sug);
                    }
                }
                cuotas_list.add_(&row);
            }
        }

        // sesiones recientes
        for child in ses_list.children() {
            ses_list.remove(&child);
        }
        if r.sessions.is_empty() {
            ses_list.add_(&label("Sin sesiones", "dim"));
        } else {
            for s in &r.sessions {
                let row = hbox(8);
                row.add_(&label(&s.title, "small"));
                row.add_(&label(&s.model, "dim"));
                row.add_(&label(&s.source, "dim small"));
                row.end(&label(&format!("in {} · out {}", fmt_num(s.input), fmt_num(s.output)), "small"));
                ses_list.add_(&row);
            }
        }

        // errores
        let mut msgs = Vec::new();
        if let Some(e) = &r.claude_error { msgs.push(format!("Claude: {e}")); }
        if let Some(e) = &r.opencode_error { msgs.push(format!("OpenCode: {e}")); }
        if msgs.is_empty() {
            err.set_no_show_all(true);
        } else {
            err.set_text(&msgs.join(" · "));
            err.show();
        }
    };

    Page {
        name: "tokens",
        root,
        fill: Some(Box::new(fill)),
        watch: &["tokens"],
        ..Default::default()
    }
}

/// Fecha de hoy en formato YYYY-MM-DD.
fn chrono_hack_today() -> String {
    let now = std::time::SystemTime::now();
    let dur = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = dur.as_secs();
    let days = secs / 86400;
    let year = 1970 + (days / 365) as u32;
    let day_of_year = (days % 365) as u32;
    let month = 1 + (day_of_year / 30) as u8;
    let day = 1 + (day_of_year % 30) as u8;
    format!("{year:04}-{month:02}-{day:02}")
}