// Página de inicio inspirada en GNOME Shell: cabecera con reloj, música,
// volumen, ajustes rápidos, accesos, sección DEV y «Más opciones».
use super::*;
use crate::providers::weather;
use gtk4::Image;

pub(super) fn build(ui: &Rc<Ui>) {
    header(ui);
    media(ui);
    ui.detail.append(&quick::volume(ui));
    ui.detail.append(&quick::tiles(ui));
    accesses(ui);
    dev(ui);
    more(ui);
}

/// Reloj grande, fecha, batería y temporizador.
fn header(ui: &Rc<Ui>) {
    let (bat, timer, wthr) = {
        let st = ui.state.borrow();
        (st.battery, st.timer_end, st.weather.clone())
    };
    let top = GtkBox::new(Orientation::Horizontal, 8);
    top.append(&ui.clock);

    let side = GtkBox::new(Orientation::Vertical, 1);
    side.set_hexpand(true);
    side.set_halign(Align::End);
    side.set_valign(Align::Center);
    side.append(&ui.date);
    if let Some(b) = bat {
        let l = label(&format!(
            "{} {}%",
            if b.plugged { "🔌" } else { "🔋" },
            b.percent
        ));
        l.add_css_class("dim");
        l.set_halign(Align::End);
        side.append(&l);
    }
    if let Some(w) = &wthr {
        let l = label(&format!(
            "{} {:.0}°C {}",
            weather::emoji(w.code),
            w.temp_c,
            w.city
        ));
        l.add_css_class("dim");
        l.set_halign(Align::End);
        side.append(&l);
    }
    if let Some(end) = timer {
        let l = label(&format!(
            "⏱ {}",
            mmss(end.saturating_duration_since(Instant::now()))
        ));
        l.add_css_class("dim");
        l.set_halign(Align::End);
        side.append(&l);
    }
    top.append(&side);
    ui.detail.append(&top);
}

/// Reproductor en curso (se oculta si no hay música).
fn media(ui: &Rc<Ui>) {
    let track = ui.state.borrow().track.clone();
    let Some(t) = track else {
        return;
    };
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("card");
    card.append(&media_row(ui, &t));
    ui.detail.append(&card);
}

/// Fila de accesos directos (icono + nombre).
fn accesses(ui: &Rc<Ui>) {
    let row = GtkBox::new(Orientation::Horizontal, 4);
    row.set_homogeneous(true);
    for (icon, text, page) in [
        ("multimedia-player-symbolic", "Música", Page::Media),
        ("audio-volume-high-symbolic", "Sonido", Page::Sound),
        ("weather-clear-symbolic", "Clima", Page::Weather),
        ("utilities-terminal-symbolic", "Dev", Page::Dev),
        ("view-list-symbolic", "Tokens", Page::Tokens),
    ] {
        row.append(&nav(ui, icon, text, page));
    }
    ui.detail.append(&row);
}

/// Sección DEV con contadores y «Más opciones».
fn dev(ui: &Rc<Ui>) {
    let (ports, repos, prs) = {
        let st = ui.state.borrow();
        (
            st.ports.len(),
            st.repos.len(),
            st.gh.values().map(|g| g.prs.len()).sum::<usize>(),
        )
    };
    let head = label("DEV");
    head.add_css_class("sec-title");
    ui.detail.append(&head);

    let row = GtkBox::new(Orientation::Horizontal, 4);
    row.set_homogeneous(true);
    row.append(&nav(ui, "folder-symbolic", &with_count("Repos", repos), Page::Dev));
    row.append(&nav(
        ui,
        "dialog-information-symbolic",
        &with_count("GitHub", prs),
        Page::Github,
    ));
    row.append(&nav(
        ui,
        "network-server-symbolic",
        &with_count("Puertos", ports),
        Page::Ports,
    ));
    row.append(&nav(
        ui,
        "utilities-system-monitor-symbolic",
        "Sistema",
        Page::System,
    ));
    ui.detail.append(&row);
}

fn with_count(text: &str, n: usize) -> String {
    if n == 0 {
        text.to_string()
    } else {
        format!("{text} {n}")
    }
}

fn more(ui: &Rc<Ui>) {
    let b = Button::new();
    b.add_css_class("more");
    let inner = GtkBox::new(Orientation::Horizontal, 6);
    inner.set_halign(Align::Center);
    let ic = Image::from_icon_name("view-more-symbolic");
    ic.set_pixel_size(16);
    inner.append(&ic);
    inner.append(&label("Más opciones"));
    b.set_child(Some(&inner));
    b.set_tooltip_text(Some("Batería, temporizador y autostart"));
    {
        let u = ui.clone();
        b.connect_clicked(move |_| set_page(&u, Page::More));
    }
    ui.detail.append(&b);
}

/// Botón de navegación: icono arriba, texto debajo.
fn nav(ui: &Rc<Ui>, icon: &str, text: &str, page: Page) -> Button {
    let b = Button::new();
    b.add_css_class("access");
    let inner = GtkBox::new(Orientation::Vertical, 3);
    inner.set_valign(Align::Center);
    let ic = Image::from_icon_name(icon);
    ic.set_pixel_size(18);
    inner.append(&ic);
    let l = label(text);
    l.add_css_class("tile-state");
    l.set_xalign(0.5);
    inner.append(&l);
    b.set_child(Some(&inner));
    {
        let u = ui.clone();
        b.connect_clicked(move |_| set_page(&u, page));
    }
    b
}
