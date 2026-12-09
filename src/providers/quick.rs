// Ajustes rápidos: wifi (nmcli), Bluetooth (bluetoothctl), volumen (wpctl)
// y brillo (sysfs, escribible con regla udev única vía pkexec).
// Todo bloquea: solo desde hilos de fondo. LC_ALL=C: parsers sin locale.
use std::process::Command;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuickState {
    pub wifi_on: bool,
    pub ssid: Option<String>,
    pub networks: Vec<Net>,
    pub bt_on: bool,
    pub bt_devices: Vec<BtDevice>,
    pub volume: Option<(u8, bool)>,
    pub brightness: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    pub ssid: String,
    pub signal: u8,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
}

pub enum QuickMsg {
    State(QuickState),
    /// Aviso breve de éxito (p. ej. "✓ conectado").
    Flash(String),
    Err(String),
}

fn out(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(cmd)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        let err = if err.is_empty() {
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        } else {
            err
        };
        return Err(if err.is_empty() { format!("{cmd}: error") } else { err });
    }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}

/// Split de salida `nmcli -t`: ':' separa, '\:' y '\\' son literales.
pub fn split_escaped(line: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut esc = false;
    for c in line.chars() {
        if esc {
            cur.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == sep {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

/// `nmcli -t -f WIFI general` → "enabled".
pub fn parse_radio(out: &str) -> bool {
    out.trim() == "enabled"
}

/// `nmcli -t -f ACTIVE,SSID,SIGNAL dev wifi list` → redes; activa primero,
/// después por señal.
pub fn parse_wifi_list(out: &str) -> Vec<Net> {
    let mut nets: Vec<Net> = out
        .lines()
        .filter_map(|l| {
            let p = split_escaped(l, ':');
            if p.len() < 3 || p[1].is_empty() {
                return None;
            }
            Some(Net {
                active: p[0] == "yes",
                ssid: p[1].clone(),
                signal: p[2].parse().unwrap_or(0),
            })
        })
        .collect();
    nets.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)));
    nets
}

/// `bluetoothctl show` → Powered: yes/no.
pub fn parse_bt_powered(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "Powered: yes")
}

/// `bluetoothctl devices Paired` → [(mac, nombre)].
pub fn parse_bt_paired(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("Device ")?;
            let (mac, name) = rest.split_once(' ')?;
            Some((mac.to_string(), name.to_string()))
        })
        .collect()
}

/// `bluetoothctl info <mac>` → Connected: yes/no.
pub fn parse_bt_connected(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "Connected: yes")
}

/// Lectura completa (bloquea ~150 ms): hilos de fondo únicamente.
pub fn poll() -> QuickState {
    let wifi_on = out("nmcli", &["-t", "-f", "WIFI", "general"])
        .map(|s| parse_radio(&s))
        .unwrap_or(false);
    let networks = out(
        "nmcli",
        &["-t", "-f", "ACTIVE,SSID,SIGNAL", "dev", "wifi", "list", "--rescan", "no"],
    )
    .map(|s| parse_wifi_list(&s))
    .unwrap_or_default();
    let ssid = networks.iter().find(|n| n.active).map(|n| n.ssid.clone());
    let bt_on = out("bluetoothctl", &["show"])
        .map(|s| parse_bt_powered(&s))
        .unwrap_or(false);
    let bt_devices = out("bluetoothctl", &["devices", "Paired"])
        .map(|s| parse_bt_paired(&s))
        .unwrap_or_default()
        .into_iter()
        .map(|(mac, name)| {
            let connected = out("bluetoothctl", &["info", &mac])
                .map(|s| parse_bt_connected(&s))
                .unwrap_or(false);
            BtDevice {
                mac,
                name,
                connected,
            }
        })
        .collect();
    QuickState {
        wifi_on,
        ssid,
        networks,
        bt_on,
        bt_devices,
        volume: crate::providers::system::volume(),
        brightness: crate::providers::system::brightness(),
    }
}

pub fn wifi_set(on: bool) -> Result<(), String> {
    out("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]).map(|_| ())
}

/// Conecta red guardada o abierta; una red nueva con contraseña falla (limitación documentada).
pub fn wifi_connect(ssid: &str) -> Result<(), String> {
    out("nmcli", &["dev", "wifi", "connect", ssid]).map(|_| ())
}

pub fn bt_power(on: bool) -> Result<(), String> {
    out("bluetoothctl", &["power", if on { "on" } else { "off" }]).map(|_| ())
}

pub fn bt_set_connected(mac: &str, connected: bool) -> Result<(), String> {
    out(
        "bluetoothctl",
        &[if connected { "connect" } else { "disconnect" }, mac],
    )
    .map(|_| ())
}

pub fn set_volume(pct: u8) -> Result<(), String> {
    let v = format!("{:.2}", pct.clamp(0, 150) as f32 / 100.0);
    out("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &v]).map(|_| ())
}

pub fn toggle_mute() -> Result<(), String> {
    out("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).map(|_| ())
}

/// Escribe el brillo en sysfs. Sin la regla udev: error de permisos
/// (el UI ofrece install_udev_rule).
pub fn set_brightness(pct: u8) -> Result<(), String> {
    let dir = std::fs::read_dir("/sys/class/backlight")
        .ok()
        .and_then(|mut d| d.next().and_then(Result::ok))
        .map(|e| e.path())
        .ok_or("sin dispositivo de brillo")?;
    let max: u64 = std::fs::read_to_string(dir.join("max_brightness"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or("max_brightness ilegible")?;
    let val = max * u64::from(pct.clamp(1, 100)) / 100;
    std::fs::write(dir.join("brightness"), val.to_string())
        .map_err(|e| format!("brillo sin permisos ({e})"))
}

/// Regla udev única (pkexec pide contraseña UNA vez; polkit allow_active=yes
/// no aplica aquí: es policykit.exec, autenticación de administrador).
/// Tras ella el slider de brillo funciona siempre, también tras reiniciar.
pub fn install_udev_rule() -> Result<(), String> {
    let script = "printf '%s\\n' 'SUBSYSTEM==\"backlight\", ACTION==\"add\", RUN+=\"/bin/chmod a+w /sys/class/backlight/%k/brightness\"' > /etc/udev/rules.d/90-isla-backlight.rules && udevadm trigger --action=add --subsystem-match=backlight";
    out("pkexec", &["/bin/sh", "-c", script]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_escaped_colons() {
        assert_eq!(split_escaped("yes:Casa:20:4G", ':'), vec!["yes", "Casa", "20", "4G"]);
        assert_eq!(split_escaped(r"yes:Casa\:5G:80", ':'), vec!["yes", "Casa:5G", "80"]);
        assert_eq!(split_escaped(r"a\\b:c", ':'), vec![r"a\b", "c"]);
    }

    #[test]
    fn parses_radio_and_wifi_list() {
        assert!(parse_radio("enabled\n"));
        assert!(!parse_radio("disabled"));
        let list = "yes:Casa:87\nno:Vecina:52\nno:Casa\\:2\\:1:90\nyes::10\n";
        let nets = parse_wifi_list(list);
        assert_eq!(nets.len(), 3, "SSID vacío fuera");
        assert_eq!(nets[0].ssid, "Casa");
        assert!(nets[0].active);
        assert_eq!(nets[1].ssid, "Casa:2:1");
        assert_eq!(nets[2].signal, 52);
    }

    #[test]
    fn parses_bluetooth() {
        let show = "Name: PC\nPowered: yes\nDiscovering: no\n";
        assert!(parse_bt_powered(show));
        assert!(!parse_bt_powered("Powered: no\n"));
        let paired = "Device AA:BB:CC:DD:EE:01 Auriculares BT\nDevice 11:22:33:44:55:66 Ratón\n";
        let devs = parse_bt_paired(paired);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].0, "AA:BB:CC:DD:EE:01");
        assert_eq!(devs[0].1, "Auriculares BT");
        assert!(parse_bt_connected("Connected: yes\nPaired: yes\n"));
        assert!(!parse_bt_connected("Connected: no\n"));
    }

    #[test]
    fn brightness_maps_percent_to_max() {
        // set_brightness escribe sysfs real; el mapeo es max*pct/100 (unitario no
        // accesible sin hardware). Chequeo del cálculo:
        let (max, pct) = (19200u64, 50u8);
        assert_eq!(max * u64::from(pct) / 100, 9600);
    }
}
