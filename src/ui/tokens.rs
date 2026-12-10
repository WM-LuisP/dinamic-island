// Página Tokens: consumo de Claude Code (hoy, 7 días y sesiones recientes).
use super::*;
use crate::providers::tokens::{fmt_tokens, hace};

pub(super) fn build(ui: &Rc<Ui>) {
    let rep = ui.state.borrow().token_report.clone();

    let today = section("HOY");
    let l = label(&fmt_tokens(rep.today_tokens));
    l.add_css_class("bigclock");
    today.append(&l);
    today.append(&label("tokens consumidos hoy"));
    ui.detail.append(&today);

    let week = section("ÚLTIMOS 7 DÍAS");
    week.append(&label(&format!("{} tokens", fmt_tokens(rep.seven_days_tokens))));
    ui.detail.append(&week);

    let sess = section("SESIONES RECIENTES");
    if rep.recent_sessions.is_empty() {
        sess.append(&label("sin datos en ~/.claude/projects"));
    }
    for s in &rep.recent_sessions {
        let row = GtkBox::new(Orientation::Horizontal, 4);
        let name = label(&short_name(&s.label));
        name.set_hexpand(true);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        name.set_tooltip_text(Some(&s.label));
        let t = label(&format!("{} · {}", fmt_tokens(s.tokens_consumed), hace(s.modified)));
        t.add_css_class("dim");
        row.append(&name);
        row.append(&t);
        sess.append(&row);
    }
    ui.detail.append(&sess);
}

/// Recorta el UUID de la sesión para que quepa en la fila.
fn short_name(label: &str) -> String {
    let stem = label.strip_suffix(".jsonl").unwrap_or(label);
    if stem.len() > 12 {
        format!("…{}", &stem[stem.len() - 11..])
    } else {
        stem.to_string()
    }
}
