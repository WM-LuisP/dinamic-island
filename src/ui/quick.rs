// Ajustes rápidos: tiles circulares de la página de inicio y subpáginas de
// Wi-Fi, Bluetooth y sonido/brillo (estilo GNOME Quick Settings).
use super::*;
use crate::providers::quick::{self, BtDevice, Net};
use gtk4::prelude::*;
use gtk4::Image;

/// Rejilla de 4 tiles circulares: Wi-Fi, Bluetooth, volumen y brillo.
pub(super) fn tiles(ui: &Rc<Ui>) -> GtkBox {
    let q = ui.state.borrow().quick.clone();

    let row = GtkBox::new(Orientation::Horizontal, 4);
    row.set_homogeneous(true);

    let wifi_on = q.wifi_on;
    row.append(&tile(
        ui,
        "network-wireless-symbolic",
        "Wi-Fi",
        if wifi_on { "on" } else { "off" },
        wifi_on,
        move |ui| {
            let on = !wifi_on;
            quick_action(ui, move || quick::wifi_set(on), "wifi");
        },
        Page::Wifi,
    ));

    let bt_on = q.bt_on;
    row.append(&tile(
        ui,
        "network-bluetooth-symbolic",
        "Bluetooth",
        if bt_on { "on" } else { "off" },
        bt_on,
        move |ui| {
            let on = !bt_on;
            quick_action(ui, move || quick::bt_power(on), "bluetooth");
        },
        Page::Bt,
    ));

    let (vol, muted) = q.volume.unwrap_or((0, false));
    let vol_on = !muted && vol > 0;
    row.append(&tile(
        ui,
        vol_icon(vol, muted),
        "Volumen",
        &if muted { "mute".to_string() } else { format!("{vol}%") },
        vol_on,
        move |ui| quick_action(ui, quick::toggle_mute, "mute"),
        Page::Sound,
    ));

    // Brillo sin on/off: el círculo abre la página de sonido y brillo.
    let bright_state = q
        .brightness
        .map(|b| format!("{b}%"))
        .unwrap_or_else(|| "sin sensor".into());
    row.append(&tile(
        ui,
        "display-brightness-symbolic",
        "Brillo",
        &bright_state,
        q.brightness.is_some() && brillo_escritable(ui),
        |ui| set_page(ui, Page::Sound),
        Page::Sound,
    ));
    row
}

/// Tile: círculo que enciende/apaga + nombre que abre su página + estado.
fn tile(
    ui: &Rc<Ui>,
    icon: &str,
    name: &str,
    state: &str,
    on: bool,
    toggle: impl Fn(&Rc<Ui>) + 'static,
    page: Page,
) -> GtkBox {
    let cell = GtkBox::new(Orientation::Vertical, 3);
    cell.set_halign(Align::Center);

    let circle = Button::new();
    circle.add_css_class("tile-circle");
    if on {
        circle.add_css_class("on");
    }
    let ic = Image::from_icon_name(icon);
    ic.set_pixel_size(20);
    circle.set_child(Some(&ic));
    circle.set_tooltip_text(Some(name));
    {
        let u = ui.clone();
        circle.connect_clicked(move |_| toggle(&u));
    }

    let link = Button::with_label(&format!("{name} ›"));
    link.add_css_class("tile-label");
    link.set_tooltip_text(Some("Abrir detalle"));
    {
        let u = ui.clone();
        link.connect_clicked(move |_| set_page(&u, page));
    }

    let sub = label(state);
    sub.add_css_class("tile-state");
    sub.set_xalign(0.5);

    cell.append(&circle);
    cell.append(&link);
    cell.append(&sub);
    cell
}

fn vol_icon(vol: u8, muted: bool) -> &'static str {
    if muted || vol == 0 {
        "audio-volume-muted-symbolic"
    } else if vol < 34 {
        "audio-volume-low-symbolic"
    } else if vol < 67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

/// Fila de volumen: botón de silencio + slider + porcentaje.
pub(super) fn volume(ui: &Rc<Ui>) -> GtkBox {
    let (vol, muted) = ui.state.borrow().quick.volume.unwrap_or((0, false));
    let row = GtkBox::new(Orientation::Horizontal, 8);

    let mute = Button::new();
    mute.add_css_class("flat");
    let ic = Image::from_icon_name(vol_icon(vol, muted));
    mute.set_child(Some(&ic));
    mute.set_tooltip_text(Some("Silenciar"));
    {
        let u = ui.clone();
        mute.connect_clicked(move |_| quick_action(&u, quick::toggle_mute, "mute"));
    }

    let u = ui.clone();
    let sl = slider(ui, vol, 150, move |v| {
        quick_action(&u, move || quick::set_volume(v), "volumen");
    });

    let pct = label(&format!("{vol}%"));
    pct.add_css_class("dim");
    pct.set_width_chars(4);
    pct.set_xalign(1.0);

    row.append(&mute);
    row.append(&sl);
    row.append(&pct);
    row
}

/// Subpágina Wi-Fi: redes visibles y conexión.
pub(super) fn wifi_page(ui: &Rc<Ui>) {
    let q = ui.state.borrow().quick.clone();
    let card = section("REDES");
    if q.wifi_on {
        for n in q.networks.iter().take(6) {
            card.append(&net_row(ui, n));
        }
        if q.networks.is_empty() {
            card.append(&label("sin redes visibles"));
        }
    } else {
        card.append(&label("wifi apagado"));
    }
    ui.detail.append(&card);
}

/// Subpágina Bluetooth: dispositivos y conexión.
pub(super) fn bt_page(ui: &Rc<Ui>) {
    let q = ui.state.borrow().quick.clone();
    let card = section("DISPOSITIVOS");
    if q.bt_on {
        for d in &q.bt_devices {
            card.append(&bt_row(ui, d));
        }
        if q.bt_devices.is_empty() {
            card.append(&label("sin dispositivos"));
        }
    } else {
        card.append(&label("bluetooth apagado"));
    }
    ui.detail.append(&card);
}

/// Subpágina Sonido y brillo: los dos sliders.
pub(super) fn sound_page(ui: &Rc<Ui>) {
    let q = ui.state.borrow().quick.clone();
    let card = section("SONIDO Y BRILLO");
    card.append(&volume(ui));

    let row = GtkBox::new(Orientation::Horizontal, 6);
    if let Some(b) = q.brightness {
        row.append(&label(&format!("☀ {b}%")));
        if brillo_escritable(ui) {
            let u = ui.clone();
            let sl = slider(ui, b, 100, move |v| {
                quick_action(&u, move || quick::set_brightness(v), "brillo");
            });
            row.append(&sl);
        } else {
            row.append(&label("sin permiso de escritura"));
            row.append(&button(ui, "🔑", "Activar brillo (pide contraseña UNA vez)", |ui| {
                quick_action(ui, quick::install_udev_rule, "brillo activado");
                ui.bright_w.set(None); // re-comprobar tras la regla udev
            }));
        }
    } else {
        row.append(&label("☀ sin sensor"));
    }
    card.append(&row);
    ui.detail.append(&card);
}

/// Cached: ¿se puede escribir el brillo? (abre el fichero una sola vez).
fn brillo_escritable(ui: &Rc<Ui>) -> bool {
    if let Some(v) = ui.bright_w.get() {
        return v;
    }
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .open("/sys/class/backlight")
        .is_ok()
        && std::fs::read_dir("/sys/class/backlight")
            .ok()
            .and_then(|mut d| d.next().and_then(Result::ok))
            .map(|e| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(e.path().join("brightness"))
                    .is_ok()
            })
            .unwrap_or(false);
    ui.bright_w.set(Some(ok));
    ok
}

fn net_row(ui: &Rc<Ui>, n: &Net) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let mark = if n.active { "✓" } else { "  " };
    row.append(&label(&format!("{mark} {} ({}%)", n.ssid, n.signal)));
    if !n.active {
        let ssid = n.ssid.clone();
        row.append(&button(ui, "→", "Conectar", move |ui| {
            let ssid = ssid.clone();
            quick_action(ui, move || quick::wifi_connect(&ssid), "conectado");
        }));
    }
    row
}

fn bt_row(ui: &Rc<Ui>, d: &BtDevice) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let mark = if d.connected { "✓" } else { "○" };
    row.append(&label(&format!("{mark} {}", d.name)));
    let mac = d.mac.clone();
    let conn = d.connected;
    row.append(&button(
        ui,
        if conn { " desconectar" } else { " conectar" },
        "bluetoothctl",
        move |ui| {
            let (mac, conn) = (mac.clone(), !conn);
            quick_action(
                ui,
                move || quick::bt_set_connected(&mac, conn),
                if conn { "conectado" } else { "desconectado" },
            );
        },
    ));
    row
}
