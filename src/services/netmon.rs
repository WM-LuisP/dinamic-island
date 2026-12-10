//! Red: velocidad de bajada y subida, VPN activa y si hay Internet.
use super::sysmon::push;
use crate::core::core;
use crate::util::{every, mono, nm_split, run};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

#[derive(Default)]
pub struct NetMon {
    pub down: RefCell<VecDeque<f64>>,
    pub up: RefCell<VecDeque<f64>>,
    pub iface: RefCell<Option<String>>,
    pub ip: RefCell<String>,
    pub vpns: RefCell<Vec<String>>,
    pub online: Cell<Option<bool>>,
    known: Cell<bool>,
    /// (cuándo, bajados, subidos)
    prev: Cell<Option<(f64, f64, f64)>>,
}

pub fn default_iface(route: &str) -> Option<String> {
    route.lines().skip(1).find_map(|l| {
        let mut c = l.split_whitespace();
        let name = c.next()?;
        (c.next()? == "00000000").then(|| name.to_owned())
    })
}

pub fn fmt_rate(bps: f64) -> String {
    if bps >= 1048576.0 {
        format!("{:.1} MB/s", bps / 1048576.0)
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{bps:.0} B/s")
    }
}

fn pretty_vpn(name: &str) -> String {
    let low = name.to_lowercase();
    if low.contains("tailscale") {
        "Tailscale".into()
    } else if low.starts_with("wg") {
        format!("WireGuard ({name})")
    } else {
        name.into()
    }
}

impl NetMon {
    pub fn start(&'static self) {
        every(2000, || self.sample());
        self.status();
        every(10_000, || self.status());
    }

    fn sample(&'static self) {
        if !core().feature("netmon") {
            return self.prev.set(None);
        }
        let iface = default_iface(&std::fs::read_to_string("/proc/net/route").unwrap_or_default());
        if *self.iface.borrow() != iface {
            *self.iface.borrow_mut() = iface.clone();
            self.prev.set(None);
            self.read_ip();
        }
        let bytes = |k: &str| std::fs::read_to_string(format!("/sys/class/net/{}/statistics/{k}", iface.as_deref()?)).ok()?.trim().parse::<f64>().ok();
        let now = bytes("rx_bytes").zip(bytes("tx_bytes")).map(|(rx, tx)| (mono(), rx, tx));
        if let (Some(a), Some(b)) = (self.prev.replace(now), now) {
            let dt = (b.0 - a.0).max(0.1);
            push(&self.down, (b.1 - a.1).max(0.0) / dt);
            push(&self.up, (b.2 - a.2).max(0.0) / dt);
            core().changed("netmon");
        }
    }

    fn read_ip(&'static self) {
        let Some(i) = self.iface.borrow().clone() else { return self.ip.borrow_mut().clear() };
        run(&["ip", "-4", "-o", "addr", "show", "dev", &i], None, |_, out, _| {
            *self.ip.borrow_mut() = out.split_whitespace().nth(3).and_then(|a| a.split('/').next()).unwrap_or("").into();
        });
    }

    fn status(&'static self) {
        if !core().feature("netmon") {
            return;
        }
        run(&["nmcli", "-t", "-f", "TYPE,NAME", "con", "show", "--active"], None, |ok, out, _| {
            if !ok {
                return;
            }
            let mut vpns: Vec<String> = out.lines().map(nm_split).filter(|f| f.len() > 1 && ["vpn", "wireguard", "tun"].contains(&f[0].as_str()))
                .map(|f| pretty_vpn(&f[1])).collect();
            vpns.sort();
            let old = self.vpns.replace(vpns.clone());
            if self.known.replace(true) {
                for v in vpns.iter().filter(|v| !old.contains(v)) {
                    core().ev_net("vpn_on", v);
                }
                for v in old.iter().filter(|v| !vpns.contains(v)) {
                    core().ev_net("vpn_off", v);
                }
            }
            if old != vpns {
                core().changed("netmon");
            }
        });
        run(&["nmcli", "networking", "connectivity"], None, |ok, out, _| {
            let on = out.trim() == "full";
            if !ok || self.online.get() == Some(on) {
                return;
            }
            if self.online.replace(Some(on)).is_some() {
                core().ev_net(if on { "online" } else { "offline" }, "");
            }
            self.read_ip();
            core().changed("netmon");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red() {
        let r = "Iface Destination Gateway\nwlan0 0001A8C0 00000000\neth0 00000000 0101A8C0\n";
        assert_eq!(default_iface(r).as_deref(), Some("eth0"));
        assert_eq!(default_iface(""), None);
        assert_eq!((fmt_rate(500.0), fmt_rate(2048.0), fmt_rate(3.0 * 1048576.0)), ("500 B/s".into(), "2 KB/s".into(), "3.0 MB/s".into()));
        assert_eq!(pretty_vpn("wg0"), "WireGuard (wg0)");
    }
}
