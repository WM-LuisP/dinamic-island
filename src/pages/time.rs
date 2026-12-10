//! Temporizador y pomodoro.
use super::{page_box, Page};
use crate::core::{core, Live};
use crate::ui::w::*;
use crate::util::fmt_secs;
use crate::window::Win;
use gtk::{prelude::*, Align, IconSize};

pub fn timer(w: &'static Win) -> Page {
    let stop = text_button("chip danger", "Detener", || core().stop_timer());
    stop.set_no_show_all(true);
    if let Some(c) = stop.child() {
        c.show();
    }
    let root = page_box(w, "Temporizador", Some(stop.upcast_ref()), "home");
    let big = fixed("", "huge", 0.5);
    root.add_(&big);
    let chips = gtk::FlowBox::new();
    chips.set_selection_mode(gtk::SelectionMode::None);
    chips.set_max_children_per_line(5);
    chips.set_min_children_per_line(5);
    chips.set_homogeneous(true);
    chips.set_column_spacing(6);
    chips.set_row_spacing(6);
    for m in [1, 3, 5, 10, 15, 25, 30, 45, 60, 90] {
        chips.add(&text_button("chip", &format!("{m} min"), move || core().start_timer(m as f64 * 60.0)));
    }
    root.add_(&chips);
    let live = move |l: &Live| {
        big.set_text(&l.timer_left.map_or("—".into(), fmt_secs));
        set_accent(&big, l.timer_left.map(|_| "orange"));
        stop.set_visible(l.timer_left.is_some());
    };
    Page { name: "timer", root, live: Some(Box::new(live)), ..Default::default() }
}

fn save(key: &str, v: serde_json::Value) {
    let mut c = core().cfg.borrow_mut();
    if c.data["pomodoro"][key] != v {
        c.data["pomodoro"][key] = v;
        c.save();
    }
}

pub fn pomo(w: &'static Win) -> Page {
    let reset = text_button("chip", "Reiniciar", || core().pomo_do(|p| p.reset()));
    let root = page_box(w, "Pomodoro", Some(reset.upcast_ref()), "home");
    let (phase, time, cycle) = (label_x("", "subtitle", 0.5), fixed("", "huge", 0.5), label_x("", "dim", 0.5));
    for l in [&phase, &time, &cycle] {
        root.add_(l);
    }
    let ctr = hbox(16);
    ctr.set_halign(Align::Center);
    let play = icon_sized("media-playback-start-symbolic", IconSize::LargeToolbar);
    ctr.add_(&button("ctrl", &play, "Iniciar / pausar", || core().pomo_do(|p| p.toggle())));
    ctr.add_(&button("ctrl", &icon_sized("media-skip-forward-symbolic", IconSize::LargeToolbar), "Saltar a la siguiente fase",
                     || core().pomo_do(|p| p.skip())));
    root.add_(&ctr);

    let grid = gtk::Grid::new();
    grid.set_row_spacing(6);
    grid.set_column_spacing(10);
    let p = core().pomo.borrow();
    for (r, (key, text, lo, hi, val)) in [
        ("work", "Enfoque (min)", 1, 180, p.work), ("short", "Descanso corto (min)", 1, 60, p.short),
        ("long", "Descanso largo (min)", 1, 120, p.long), ("every", "Descanso largo cada (sesiones)", 2, 12, p.every),
    ].into_iter().enumerate() {
        let lb = label(text, "artist");
        lb.set_hexpand(true);
        let spin = gtk::SpinButton::with_range(lo as f64, hi as f64, 1.0);
        spin.set_value(val as f64);
        spin.connect_value_changed(move |s| {
            let v = s.value_as_int() as i64;
            save(key, v.into());
            core().pomo_do(|p| p.set(key, v));
        });
        grid.attach(&lb, 0, r as i32, 1, 1);
        grid.attach(&spin, 1, r as i32, 1, 1);
    }
    let auto = gtk::Switch::new();
    auto.set_active(p.auto);
    auto.set_halign(Align::End);
    auto.connect_active_notify(|s| {
        save("auto", s.is_active().into());
        core().pomo_do(|p| p.auto = s.is_active());
    });
    grid.attach(&label("Empezar la siguiente fase sola", "artist"), 0, 4, 1, 1);
    grid.attach(&auto, 1, 4, 1, 1);
    root.add_(&grid);

    let live = move |_: &Live| {
        let p = core().pomo.borrow();
        let acc = Some(p.phase.accent());
        phase.set_text(&format!("{}{}", p.phase.label(), if p.running || !p.active { "" } else { " · en pausa" }));
        set_accent(&phase, acc);
        time.set_text(&fmt_secs(p.left()));
        set_accent(&time, acc.filter(|_| p.active));
        cycle.set_text(&p.cycle_text());
        set_icon(&play, if p.running { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" }, IconSize::LargeToolbar);
    };
    Page { name: "pomo", root, live: Some(Box::new(live)), ..Default::default() }
}
