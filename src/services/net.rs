//! Wi-Fi (nmcli + NetworkManager), Bluetooth (BlueZ) y modo avión (rfkill).
use super::bus::{self, Dict};
use crate::core::core;
use crate::util::{after, nm_split, run};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    pub ssid: String,
    pub signal: u32,
    pub secure: bool,
    pub inuse: bool,
}

/// Una entrada por SSID (la de mejor señal), primero la conectada; como mucho 15.
pub fn parse_nets(out: &str) -> Vec<Net> {
    let mut nets: Vec<Net> = vec![];
    for f in out.lines().map(nm_split).filter(|f| f.len() >= 4 && !f[1].is_empty()) {
        let n = Net { ssid: f[1].clone(), signal: f[2].parse().unwrap_or(0), secure: !f[3].is_empty() && f[3] != "--", inuse: f[0] == "*" };
        match nets.iter_mut().find(|x| x.ssid == n.ssid) {
            None => nets.push(n),
            Some(x) if n.signal > x.signal || n.inuse => *x = Net { inuse: n.inuse || x.inuse, ..n },
            _ => {}
        }
    }
    nets.sort_by_key(|n| (!n.inuse, u32::MAX - n.signal));
    nets.truncate(15);
    nets
}

#[derive(Default)]
pub struct Wifi {
    pub enabled: Cell<bool>,
    pub active: RefCell<Option<String>>,
    pub wired: Cell<bool>,
    pub nets: RefCell<Vec<Net>>,
    pub known: RefCell<HashSet<String>>,
    pub busy: RefCell<Option<String>>,
    pub error: RefCell<Option<String>>,
    pub scanning: Cell<bool>,
    nm: RefCell<Option<gio::DBusProxy>>,
}

impl Wifi {
    pub fn start(&'static self) {
        *self.nm.borrow_mut() = bus::proxy(core().system.as_ref(), "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager",
                                           "org.freedesktop.NetworkManager", || self.refresh());
        self.refresh();
    }

    pub fn refresh(&'static self) {
        self.enabled.set(bus::prop(&self.nm.borrow(), "WirelessEnabled").unwrap_or(false));
        run(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show", "--active"], None, |_, out, _| {
            let rows: Vec<_> = out.lines().map(nm_split).filter(|f| f.len() >= 2).collect();
            *self.active.borrow_mut() = rows.iter().find(|f| f[1] == "802-11-wireless").map(|f| f[0].clone());
            self.wired.set(rows.iter().any(|f| f[1] == "802-3-ethernet"));
            core().changed("wifi");
        });
        run(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"], None, |_, out, _| {
            *self.known.borrow_mut() = out.lines().map(nm_split).filter(|f| f.len() > 1 && f[1] == "802-11-wireless").map(|f| f[0].clone()).collect();
        });
    }

    pub fn scan(&'static self) {
        if !self.enabled.get() || self.scanning.replace(true) {
            return;
        }
        core().changed("wifi");
        run(&["nmcli", "-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", "auto"], None, |_, out, _| {
            self.scanning.set(false);
            *self.nets.borrow_mut() = parse_nets(out);
            core().changed("wifi");
        });
    }

    pub fn set_enabled(&'static self, on: bool) {
        run(&["nmcli", "radio", "wifi", if on { "on" } else { "off" }], None, |_, _, _| {
            after(800, || {
                self.refresh();
                after(300, || self.scan());
            });
        });
    }

    /// Devuelve false si hace falta pedir la contraseña. Esta va por stdin (--ask): argv lo ve cualquiera con `ps`.
    pub fn connect(&'static self, net: &Net, password: Option<&str>) -> bool {
        let ssid = net.ssid.clone();
        let known = self.known.borrow().contains(&ssid) && password.is_none();
        let pass = password.filter(|p| !p.is_empty());
        if net.secure && !known && password.is_none() {
            return false;
        }
        *self.busy.borrow_mut() = Some(ssid.clone());
        *self.error.borrow_mut() = None;
        core().changed("wifi");
        let argv: Vec<&str> = match pass {
            _ if known => vec!["nmcli", "connection", "up", "id", &ssid],
            Some(_) => vec!["nmcli", "--ask", "device", "wifi", "connect", &ssid],
            None => vec!["nmcli", "device", "wifi", "connect", &ssid],
        };
        run(&argv, pass.map(|p| format!("{p}\n")), |ok, _, err| {
            *self.busy.borrow_mut() = None;
            if !ok {
                let low = err.to_lowercase();
                let hint = if low.contains("secret") || low.contains("password") { " (¿contraseña?)" } else { "" };
                *self.error.borrow_mut() = Some(format!("No se pudo conectar{hint}"));
            }
            self.refresh();
            self.scan();
        });
        true
    }
}

#[derive(Clone)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub icon: String,
    pub battery: Option<u8>,
}

#[derive(Default)]
pub struct Bluetooth {
    adapter: RefCell<Option<String>>,
    pub powered: Cell<bool>,
    pub devices: RefCell<Vec<Device>>,
    pub busy: RefCell<HashSet<String>>,
}

const BLUEZ: &str = "org.bluez";

impl Bluetooth {
    pub fn start(&'static self) {
        let Some(sys) = &core().system else { return };
        bus::on(sys, Some(BLUEZ), bus::PROPS, "PropertiesChanged", None, |path, params| {
            let Some((iface, ch)) = bus::changed(params) else { return };
            if iface == "org.bluez.Device1" {
                if let Some(on) = ch.get("Connected").and_then(|v| v.get::<bool>()) {
                    let d = self.devices.borrow().iter().find(|d| d.path == path).cloned();
                    if let Some(d) = d {
                        core().ev_bluetooth(&d.name, on, &d.icon);
                    }
                }
            }
            if ["org.bluez.Adapter1", "org.bluez.Device1", "org.bluez.Battery1"].contains(&iface.as_str()) {
                self.refresh();
            }
        });
        for s in ["InterfacesAdded", "InterfacesRemoved"] {
            bus::on(sys, Some(BLUEZ), "org.freedesktop.DBus.ObjectManager", s, None, |_, _| self.refresh());
        }
        self.refresh();
    }

    pub fn available(&self) -> bool {
        self.adapter.borrow().is_some()
    }

    pub fn refresh(&'static self) {
        let Some(sys) = &core().system else { return };
        bus::call(sys, BLUEZ, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None, 2000, |r| {
            *self.adapter.borrow_mut() = None;
            let mut devs = vec![];
            for e in r.iter().flat_map(|v| v.child_value(0).iter().collect::<Vec<_>>()) {
                let path = e.child_value(0).str().unwrap_or("").to_owned();
                let Some(ifaces) = e.child_value(1).get::<HashMap<String, Dict>>() else { continue };
                if let Some(a) = ifaces.get("org.bluez.Adapter1").filter(|_| !self.available()) {
                    *self.adapter.borrow_mut() = Some(path.clone());
                    self.powered.set(a.get("Powered").and_then(|v| v.get()).unwrap_or(false));
                }
                let Some(d) = ifaces.get("org.bluez.Device1") else { continue };
                let flag = |k: &str| d.get(k).and_then(|v| v.get::<bool>()).unwrap_or(false);
                let text = |k: &str| d.get(k).and_then(|v| v.get::<String>()).filter(|s| !s.is_empty());
                if flag("Paired") || flag("Connected") {
                    devs.push(Device {
                        name: text("Alias").or_else(|| text("Name")).unwrap_or_else(|| "Dispositivo".into()),
                        connected: flag("Connected"),
                        icon: format!("{}-symbolic", text("Icon").unwrap_or_else(|| "bluetooth-active".into())),
                        battery: ifaces.get("org.bluez.Battery1").and_then(|b| b.get("Percentage")?.get::<u8>()).filter(|p| *p <= 100),
                        path,
                    });
                }
            }
            devs.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
            *self.devices.borrow_mut() = devs;
            core().changed("bt");
        });
    }

    pub fn set_powered(&'static self, on: bool) {
        let a = self.adapter.borrow().clone();
        if let (Some(sys), Some(a)) = (&core().system, a) {
            bus::set_prop(sys, BLUEZ, &a, "org.bluez.Adapter1", "Powered", on.to_variant(), || self.refresh());
        }
    }

    pub fn toggle_device(&'static self, path: &str) {
        let on = self.devices.borrow().iter().find(|d| d.path == path).map(|d| d.connected);
        let (Some(sys), Some(on)) = (&core().system, on) else { return };
        if !self.busy.borrow_mut().insert(path.into()) {
            return;
        }
        core().changed("bt");
        let p = path.to_owned();
        bus::call(sys, BLUEZ, path, "org.bluez.Device1", if on { "Disconnect" } else { "Connect" }, None, 30000, move |_: Option<glib::Variant>| {
            self.busy.borrow_mut().remove(&p);
            self.refresh();
        });
    }
}

#[derive(Default)]
pub struct Radios {
    pub airplane: Cell<bool>,
}

impl Radios {
    pub fn refresh(&'static self) {
        run(&["rfkill", "-n", "-o", "SOFT"], None, |_, out, _| {
            let mut st = out.split_whitespace().peekable();
            let on = st.peek().is_some() && st.all(|s| s == "blocked");
            if self.airplane.replace(on) != on {
                core().refresh();
            }
        });
    }

    pub fn toggle(&'static self) {
        run(&["rfkill", if self.airplane.get() { "unblock" } else { "block" }, "all"], None, |_, _, _| after(400, || self.refresh()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redes() {
        let n = parse_nets(" :Casa:40:WPA2\n*:Casa:30:WPA2\n :Bar:90:\n :Casa:80:WPA2\n ::10:WPA2\nmal");
        assert_eq!(n.iter().map(|n| (n.ssid.as_str(), n.signal, n.inuse, n.secure)).collect::<Vec<_>>(),
                   [("Casa", 80, true, true), ("Bar", 90, false, false)]);
    }
}
