//! Clima: ahora, próximas horas y días, y búsqueda de ciudad.
use super::{page_box, Page};
use crate::core::core;
use crate::ui::draw::{temp_bar, WeatherIcon};
use crate::ui::w::*;
use crate::util::{hm_at, wall};
use crate::window::Win;
use gtk::{prelude::*, Align};

const TILES: [&str; 8] = ["Sensación", "Humedad", "Viento", "Nubes", "Lluvia hoy", "Índice UV", "Amanecer", "Atardecer"];

pub fn weather(w: &'static Win) -> Page {
    let re = button("ctrl", &icon("view-refresh-symbolic"), "Actualizar", || core().weather.refresh());
    let root = page_box(w, "Clima", Some(re.upcast_ref()), "home");
    let body = vbox(10);
    let now = hbox(14);
    let big = WeatherIcon::new(64, true);
    now.add_(&big.area);
    let temp = fixed("—", "huge", 0.0);
    now.add_(&temp);
    let info = vbox(2);
    info.set_valign(Align::Center);
    let (desc, place, range) = (label("", "subtitle"), label("", "dim"), label("", "dim"));
    for l in [&desc, &place, &range] {
        info.add_(l);
    }
    now.fill(&info);
    body.add_(&now);

    let grid = gtk::Grid::new();
    grid.set_column_spacing(6);
    grid.set_row_spacing(6);
    grid.set_column_homogeneous(true);
    let tiles = TILES.map(|title| {
        let t = vbox(1);
        set_class(&t, "wtile", true);
        t.add_(&label(title, "dim small"));
        let v = label("—", "wtile-v");
        t.add_(&v);
        (t, v)
    });
    for (i, t) in tiles.iter().enumerate() {
        grid.attach(&t.0, i as i32 % 4, i as i32 / 4, 1, 1);
    }
    body.add_(&grid);

    body.add_(&label("PRÓXIMAS 24 HORAS", "section"));
    let hours = hbox(2);
    let hsw = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    hsw.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    hsw.set_propagate_natural_height(true);
    hsw.add(&hours);
    body.add_(&hsw);
    body.add_(&label("PRÓXIMOS 7 DÍAS", "section"));
    let days = vbox(2);
    body.add_(&days);

    let row = hbox(8);
    row.set_margin_top(4);
    let entry = gtk::Entry::new();
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some("Ciudad (p. ej. Medellín)"));
    let e = entry.clone();
    let set_city = move || {
        let text = e.text().trim().to_owned();
        w.gtk.set_focus(None::<&gtk::Widget>);
        if !text.is_empty() {
            core().weather.set_city(&text);
        }
    };
    let s2 = set_city.clone();
    entry.connect_activate(move |_| s2());
    row.add_(&icon("find-location-symbolic"));
    row.fill(&entry);
    row.add_(&text_button("chip", "Cambiar", set_city));
    body.add_(&row);
    let status = label("", "dim small");
    body.add_(&status);
    root.add_(&scroller(&body, 470));

    let fill = move || {
        let we = &core().weather;
        let data = we.data.borrow();
        if let Some(d) = &*data {
            big.set_kind(&d.kind);
            temp.set_text(&format!("{:.0}°", d.temp));
            desc.set_text(d.desc);
            place.set_text(&we.place.borrow().as_ref().map_or_else(|| we.city(), |p| p.name.clone()));
            range.set_text(&format!("Máx {:.0}° · Mín {:.0}°", d.max, d.min));
            const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SO", "O", "NO"];
            let dir = d.wind_dir.map_or(String::new(), |g| format!(" {}", DIRS[(g / 45.0).round_ties_even() as usize % 8]));
            let wind = format!("{:.0} km/h{dir}", d.wind);
            let uv = d.uv_max;
            let uv_txt = if uv < 3.0 { "Bajo" } else if uv < 6.0 { "Moderado" } else if uv < 8.0 { "Alto" } else if uv < 11.0 { "Muy alto" } else { "Extremo" };
            let mm = if d.rain_mm > 0.0 { format!(" · {:.1} mm", d.rain_mm) } else { String::new() };
            let opt = |v: Option<i64>| v.map_or("—".into(), |v| format!("{v}%"));
            let vals = [format!("{:.0}°", d.feels), format!("{}%", d.humidity), wind.clone(), opt(d.clouds), opt(d.rain) + &mm,
                        format!("{uv:.0} {uv_txt}"), d.sunrise.clone(), d.sunset.clone()];
            for ((_, l), v) in tiles.iter().zip(&vals) {
                l.set_text(v);
                l.set_tooltip_text(Some(v));
            }
            if let Some(g) = d.gusts.filter(|g| *g > 0.0) {
                tiles[2].1.set_tooltip_text(Some(&format!("{wind} · ráfagas de {g:.0} km/h")));
            }
            clear(&hours);
            for h in &d.hours {
                let col = vbox(3);
                col.set_margin_bottom(2);
                col.set_size_request(44, -1);
                col.add_(&fixed(&format!("{} h", h.hour.get(..2).unwrap_or("")), "hour", 0.5));
                let ic = WeatherIcon::new(24, false);
                ic.set_kind(&h.kind);
                col.add_(&ic.area);
                col.add_(&fixed(&format!("{:.0}°", h.temp), "subtitle", 0.5));
                col.add_(&fixed(&if h.pop >= 20 { format!("{}%", h.pop) } else { " ".into() }, "pop", 0.5));
                hours.add_(&col);
            }
            hours.show_all();
            clear(&days);
            let lo = d.days.iter().map(|x| x.min).fold(f64::MAX, f64::min);
            let hi = d.days.iter().map(|x| x.max).fold(f64::MIN, f64::max);
            for x in &d.days {
                let row = hbox(10);
                let wide = |l: gtk::Label, px| {
                    l.set_size_request(px, -1);
                    row.add_(&l);
                };
                wide(fixed(x.name, "subtitle", 0.0), 62);
                let ic = WeatherIcon::new(22, false);
                ic.set_kind(&x.kind);
                row.add_(&ic.area);
                wide(fixed(&if x.pop >= 20 { format!("{}%", x.pop) } else { String::new() }, "pop", 0.0), 34);
                wide(fixed(&format!("{:.0}°", x.min), "dim", 1.0), 30);
                row.fill(&temp_bar(x.min, x.max, lo, hi));
                wide(fixed(&format!("{:.0}°", x.max), "subtitle", 0.0), 30);
                days.add_(&row);
            }
            days.show_all();
        }
        let err = we.error.borrow().clone().filter(|_| !we.loading.get());
        set_accent(&status, err.as_ref().map(|_| "red"));
        status.set_text(&if we.loading.get() { "Actualizando…".into() } else {
            err.unwrap_or_else(|| data.as_ref().map_or(String::new(), |d| format!("Actualizado a las {} · Open-Meteo", hm_at(d.updated))))
        });
    };
    let e = entry.clone();
    let open = move || {
        e.set_text("");
        let we = &core().weather;
        let old = we.data.borrow().as_ref().is_none_or(|d| wall() - d.updated > 600.0);
        if old {
            we.refresh();
        }
    };
    Page { name: "weather", root, fill: Some(Box::new(fill)), watch: &["weather"], open: Some(Box::new(open)),
           typing: Some(Box::new(move || entry.has_focus())), ..Default::default() }
}
