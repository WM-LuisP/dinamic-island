// Pestaña ⚡: wifi, Bluetooth, volumen y brillo con control real.
use super::*;
use crate::providers::quick::{self, BtDevice, Net};
use gtk4::prelude::*;

pub(super) fn build(ui: &Rc<Ui>) {
    let q = ui.state.borrow().quick.clone();
    let (bat, timer) = {
        let st = ui.state.borrow();
        (st.battery, st.timer_end)
    };

    // Estado: batería, temporizador y autostart
    let card = section("⚡ ESTADO");
    card.append(&status_row(ui, bat, timer));
    ui.detail.append(&card);

    // --- Wifi ---
    let card = section("📶 WIFI");
    let wifi = button(
        ui,
        if q.wifi_on { "📶 on" } else { "📶 off" },
        "nmcli radio wifi",
        move |ui| {
            let on = !q.wifi_on;
            quick_action(ui, move || quick::wifi_set(on), "wifi");
        },
    );
    let row = GtkBox::new(Orientation::Horizontal, 6);
    row.append(&wifi);
    row.append(&label(q.ssid.as_deref().unwrap_or("sin conexión")));
    card.append(&row);

    if q.wifi_on {
        for n in q.networks.iter().take(6) {
            card.append(&net_row(ui, n));
        }
    }
    ui.detail.append(&card);

    // --- Bluetooth ---
    let card = section("◉ BLUETOOTH");
    let bt_on = q.bt_on;
    let bt = button(
        ui,
        if bt_on { "◉ bt on" } else { "◉ bt off" },
        "bluetoothctl power",
        move |ui| {
            let on = !bt_on;
            quick_action(ui, move || quick::bt_power(on), "bluetooth");
        },
    );
    let row = GtkBox::new(Orientation::Horizontal, 6);
    row.append(&bt);
    row.append(&label(&format!("{} emparejados", q.bt_devices.len())));
    card.append(&row);

    if q.bt_on {
        for d in &q.bt_devices {
            card.append(&bt_row(ui, d));
        }
    }
    ui.detail.append(&card);

    // --- Volumen y brillo (los dos sliders, juntos) ---
    let card = section("🔊 SONIDO Y BRILLO");
    let (vol, muted) = q.volume.unwrap_or((0, false));
    let row = GtkBox::new(Orientation::Horizontal, 6);
    row.append(&label(&format!("🔊 {}%", vol)));
    let u = ui.clone();
    let sl = slider(ui, vol, move |v| {
        quick_action(&u, move || quick::set_volume(v), "volumen");
    });
    row.append(&sl);
    row.append(&button(ui, if muted { "🔇" } else { "🔈" }, "wpctl toggle mute", |ui| {
        quick_action(ui, quick::toggle_mute, "mute");
    }));
    card.append(&row);

    let row = GtkBox::new(Orientation::Horizontal, 6);
    if let Some(b) = q.brightness {
        row.append(&label(&format!("☀ {b}%")));
        if brillo_escritable(ui) {
            let u = ui.clone();
            let sl = slider(ui, b, move |v| {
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
