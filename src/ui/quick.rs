// Pestaña ⚡: rejilla 2×2 de tiles estilo iOS — clic en el tile enciende/apaga,
// el chevron › abre el detalle (redes, dispositivos, sliders) debajo.
use super::*;
use crate::providers::quick::{self, BtDevice, Net};
use gtk4::prelude::*;
use gtk4::Grid;

/// Detalle abierto bajo la rejilla de tiles (vive en State para sobrevivir
/// al refresco de 3 s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Detail {
    Wifi,
    Bt,
    Sound,
}

pub(super) fn build(ui: &Rc<Ui>) {
    let q = ui.state.borrow().quick.clone();
    let detail = ui.state.borrow().quick_detail;
    let (bat, timer) = {
        let st = ui.state.borrow();
        (st.battery, st.timer_end)
    };

    // Rejilla 2×2 de tiles
    let grid = Grid::new();
    grid.set_row_homogeneous(true);
    grid.set_column_homogeneous(true);
    grid.set_row_spacing(8);
    grid.set_column_spacing(8);

    let wifi_on = q.wifi_on;
    grid.attach(
        &tile(
            ui,
            "📶",
            if wifi_on { "on" } else { "off" },
            wifi_on,
            move |ui| {
                let on = !wifi_on;
                quick_action(ui, move || quick::wifi_set(on), "wifi");
            },
            Detail::Wifi,
        ),
        0,
        0,
        1,
        1,
    );

    let bt_on = q.bt_on;
    grid.attach(
        &tile(
            ui,
            "◉",
            if bt_on { "on" } else { "off" },
            bt_on,
            move |ui| {
                let on = !bt_on;
                quick_action(ui, move || quick::bt_power(on), "bluetooth");
            },
            Detail::Bt,
        ),
        1,
        0,
        1,
        1,
    );

    let (vol, muted) = q.volume.unwrap_or((0, false));
    let vol_state = if muted {
        "mute".to_string()
    } else {
        format!("{vol}%")
    };
    grid.attach(
        &tile(
            ui,
            "🔊",
            &vol_state,
            !muted,
            move |ui| quick_action(ui, quick::toggle_mute, "mute"),
            Detail::Sound,
        ),
        0,
        1,
        1,
        1,
    );

    // Brillo sin on/off: el tile abre el detalle (slider / activación 🔑)
    let bright_state = q
        .brightness
        .map(|b| format!("{b}%"))
        .unwrap_or_else(|| "sin sensor".into());
    let bright_on = q.brightness.is_some() && brillo_escritable(ui);
    grid.attach(
        &tile(
            ui,
            "☀",
            &bright_state,
            bright_on,
            move |ui| {
                ui.state.borrow_mut().quick_detail = Some(Detail::Sound);
                render(ui);
            },
            Detail::Sound,
        ),
        1,
        1,
        1,
        1,
    );
    ui.detail.append(&grid);

    // Detalle abierto (persiste en State entre refrescos de 3 s)
    match detail {
        Some(Detail::Wifi) => {
            let card = detail_card(ui, "📶 REDES");
            if q.wifi_on {
                for n in q.networks.iter().take(6) {
                    card.append(&net_row(ui, n));
                }
            } else {
                card.append(&label("wifi apagado"));
            }
            ui.detail.append(&card);
        }
        Some(Detail::Bt) => {
            let card = detail_card(ui, "◉ DISPOSITIVOS");
            if q.bt_on {
                for d in &q.bt_devices {
                    card.append(&bt_row(ui, d));
                }
            } else {
                card.append(&label("bluetooth apagado"));
            }
            ui.detail.append(&card);
        }
        Some(Detail::Sound) => {
            let card = detail_card(ui, "🔊 SONIDO Y BRILLO");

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
        None => {}
    }

    // Batería, temporizador y autostart
    let card = section("⚡ ESTADO");
    card.append(&status_row(ui, bat, timer));
    ui.detail.append(&card);
}

/// Tile estilo iOS: botón grande (icono + estado, azul si está encendido)
/// + chevron › que abre/cierra el detalle.
fn tile(
    ui: &Rc<Ui>,
    icon: &str,
    state: &str,
    on: bool,
    toggle: impl Fn(&Rc<Ui>) + 'static,
    detail: Detail,
) -> GtkBox {
    let cell = GtkBox::new(Orientation::Horizontal, 2);
    cell.add_css_class("tile");
    cell.set_hexpand(true);

    let main = Button::new();
    main.add_css_class("tile-main");
    if on {
        main.add_css_class("on");
    }
    main.set_hexpand(true);
    let inner = GtkBox::new(Orientation::Vertical, 2);
    inner.set_halign(Align::Center);
    inner.set_valign(Align::Center);
    let ic = Label::new(Some(icon));
    ic.add_css_class("tile-icon");
    let st = Label::new(Some(state));
    st.add_css_class("tile-state");
    inner.append(&ic);
    inner.append(&st);
    main.set_child(Some(&inner));
    {
        let u = ui.clone();
        main.connect_clicked(move |_| toggle(&u));
    }

    let chev = Button::with_label("›");
    chev.add_css_class("tile-chev");
    chev.set_tooltip_text(Some("Ver detalles"));
    {
        let u = ui.clone();
        chev.connect_clicked(move |_| {
            {
                let mut st = u.state.borrow_mut();
                st.quick_detail = if st.quick_detail == Some(detail) {
                    None
                } else {
                    Some(detail)
                };
            }
            render(&u);
        });
    }

    cell.append(&main);
    cell.append(&chev);
    cell
}

/// Tarjeta de detalle con ✕ que vuelve a la rejilla.
fn detail_card(ui: &Rc<Ui>, title: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("card");
    let head = GtkBox::new(Orientation::Horizontal, 6);
    let t = label(title);
    t.add_css_class("sec-title");
    t.set_hexpand(true);
    head.append(&t);
    let x = Button::with_label("✕");
    x.add_css_class("tile-chev");
    x.set_tooltip_text(Some("Cerrar detalle"));
    {
        let u = ui.clone();
        x.connect_clicked(move |_| {
            u.state.borrow_mut().quick_detail = None;
            render(&u);
        });
    }
    head.append(&x);
    card.append(&head);
    card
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
