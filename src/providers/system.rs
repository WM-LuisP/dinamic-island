// Sistema: batería (UPower), volumen (PipeWire/Pulse), brillo (sysfs) y
// notificaciones (monitor D-Bus). Todo bloquea: solo desde hilos de fondo.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use zbus::{Connection, OwnedVariant, Proxy};

#[derive(Debug, Clone, PartialEq)]
pub enum SysEvent {
    Volume(u8, bool),
    Brightness(u8),
    Battery(Battery),
    Notification(String, String),
}

pub fn plugged_state(state: u32) -> bool {
    matches!(state, 1 | 4 | 5)
}

/// Salida de `wpctl get-volume`: "Volume: 0.45 [MUTED]" → (45, true).
pub fn parse_wpctl(out: &str) -> Option<(u8, bool)> {
    let rest = out.trim().strip_prefix("Volume: ")?;
    let v: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some(((v * 100.0).round().clamp(0.0, 255.0) as u8, rest.contains("[MUTED]")))
}

pub fn percent_of(cur: &str, max: &str) -> Option<u8> {
    let (c, m): (u64, u64) = (cur.trim().parse().ok()?, max.trim().parse().ok()?);
    (m > 0).then(|| (c * 100 / m).min(100) as u8)
}

/// Barra de 10 segmentos para el OSD.
pub fn bar(pct: u8) -> String {
    let n = (usize::from(pct.min(100)) + 5) / 10;
    "▮".repeat(n) + &"▯".repeat(10 - n)
}

pub fn volume() -> Option<(u8, bool)> {
    let out = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    parse_wpctl(&String::from_utf8_lossy(&out.stdout))
}

pub fn brightness() -> Option<u8> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    percent_of(
        &std::fs::read_to_string(dir.join("brightness")).ok()?,
        &std::fs::read_to_string(dir.join("max_brightness")).ok()?,
    )
}

pub fn battery(conn: &Connection) -> Option<Battery> {
    zbus::block_on(async {
        let p = Proxy::new(
            conn,
            "org.freedesktop.UPower",
            "/org/freedesktop/UPower/devices/DisplayDevice",
            "org.freedesktop.UPower.Device",
        )
        .await
        .ok()?;
        if !p.get_property::<bool>("IsPresent").await.ok()? {
            return None; // equipo sin batería
        }
        let pct: f64 = p.get_property("Percentage").await.ok()?;
        let state: u32 = p.get_property("State").await.ok()?;
        Some(Battery {
            percent: pct.round() as u8,
            plugged: plugged_state(state),
        })
    })
}

/// Volumen por eventos: `pactl subscribe` avisa cambios de sink y solo entonces
/// se consulta `wpctl` (sin polling). Termina si se cierra el canal.
pub fn watch_volume(tx: Sender<SysEvent>) -> Result<(), String> {
    let mut child = Command::new("pactl")
        .arg("subscribe")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("pactl subscribe: {e}"))?;
    let out = child.stdout.take().ok_or("pactl sin stdout")?;
    let mut last = volume();
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        if !line.contains("on sink") && !line.contains("on server") {
            continue;
        }
        let now = volume();
        if now != last {
            if let Some((v, m)) = now {
                if tx.send(SysEvent::Volume(v, m)).is_err() {
                    break;
                }
            }
            last = now;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

/// Notificaciones: monitor pasivo de llamadas `Notify` en el bus de sesión.
/// No las intercepta: el demonio del escritorio las sigue mostrando.
pub fn watch_notifications(tx: Sender<SysEvent>) -> Result<(), String> {
    use std::pin::Pin;
    use zbus::export::futures_core::Stream;
    zbus::block_on(async {
        let conn = Connection::session().await?;
        let rule = "type='method_call',interface='org.freedesktop.Notifications',member='Notify'";
        conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus.Monitoring"),
            "BecomeMonitor",
            &(vec![rule], 0u32),
        )
        .await?;
        let mut stream = zbus::MessageStream::from(&conn);
        while let Some(msg) =
            std::future::poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)).await
        {
            let Ok(msg) = msg else { continue };
            if msg.header().member().map(|m| m.as_str()) != Some("Notify") {
                continue;
            }
            type Notify = (
                String, u32, String, String, String, Vec<String>,
                HashMap<String, OwnedVariant>, i32,
            );
            if let Ok((app, _, _, summary, _, _, _, _)) = msg.body().deserialize::<Notify>() {
                if tx.send(SysEvent::Notification(app, summary)).is_err() {
                    break;
                }
            }
        }
        Ok::<_, zbus::Error>(())
    })
    .map_err(|e| format!("notificaciones: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test live_system -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_system() {
        let sys = zbus::block_on(Connection::system()).unwrap();
        println!("vol={:?} brillo={:?} bat={:?}", volume(), brightness(), battery(&sys));
    }

    /// `cargo test live_notify -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_notify() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || watch_notifications(tx));
        std::thread::sleep(std::time::Duration::from_millis(500));
        Command::new("notify-send").args(["-a", "isla-test", "Hola isla"]).status().unwrap();
        let ev = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        println!("recibido: {ev:?}");
        assert_eq!(ev, SysEvent::Notification("isla-test".into(), "Hola isla".into()));
    }

    #[test]
    fn parses_wpctl_volume() {
        assert_eq!(parse_wpctl("Volume: 0.45\n"), Some((45, false)));
        assert_eq!(parse_wpctl("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_wpctl("basura"), None);
    }

    #[test]
    fn brightness_percent() {
        assert_eq!(percent_of("9600\n", "19200\n"), Some(50));
        assert_eq!(percent_of("1", "0"), None);
    }

    #[test]
    fn upower_state_means_plugged() {
        // 1 cargando, 4 llena, 5 pendiente de carga → enchufada; 2/6 descargando
        assert!(plugged_state(1) && plugged_state(4) && plugged_state(5));
        assert!(!plugged_state(2) && !plugged_state(6));
    }

    #[test]
    fn osd_bar() {
        assert_eq!(bar(50), "▮▮▮▮▮▯▯▯▯▯");
        assert_eq!(bar(0), "▯▯▯▯▯▯▯▯▯▯");
    }
}
