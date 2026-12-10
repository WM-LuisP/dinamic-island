//! Batería, límite de carga, energía y bloqueo de sesión.
use super::bus;
use crate::core::core;
use crate::util::run;
use gtk::{gio, prelude::*};
use std::cell::{Cell, RefCell};

const UPOWER: &str = "org.freedesktop.UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const CHARGING: u32 = 1;
const DISCHARGING: u32 = 2;
const FULL: u32 = 4;
const PENDING: u32 = 5;

#[derive(Default)]
pub struct Battery {
    proxy: RefCell<Option<gio::DBusProxy>>,
    care: RefCell<Option<gio::DBusProxy>>,
    state: Cell<u32>,
    low_warned: Cell<bool>,
    full_warned: Cell<bool>,
}

impl Battery {
    pub fn start(&'static self) {
        let Some(sys) = &core().system else { return };
        let paths = sys.call_sync(Some(UPOWER), "/org/freedesktop/UPower", UPOWER, "EnumerateDevices", None, None,
                                  gio::DBusCallFlags::NONE, 2000, None::<&gio::Cancellable>);
        for p in paths.iter().flat_map(|v| v.child_value(0).iter().collect::<Vec<_>>()) {
            let p = bus::proxy(Some(sys), UPOWER, p.str().unwrap_or(""), DEVICE, || core().refresh());
            if bus::prop::<u32>(&p, "Type") == Some(2) && bus::prop(&p, "ChargeThresholdSupported") == Some(true) {
                *self.care.borrow_mut() = p;
                break;
            }
        }
        *self.proxy.borrow_mut() = bus::proxy(Some(sys), UPOWER, "/org/freedesktop/UPower/devices/DisplayDevice", DEVICE, || self.changed());
        self.state.set(self.get("State").unwrap_or(0));
        // si al arrancar ya está llena y enchufada, no se avisa de nuevo
        self.full_warned.set(self.state.get() != DISCHARGING && self.is_full(self.state.get(), self.percent()));
    }

    fn get<T: gtk::glib::FromVariant>(&self, k: &str) -> Option<T> {
        bus::prop(&self.proxy.borrow(), k)
    }

    pub fn present(&self) -> bool {
        self.get("IsPresent").unwrap_or(false)
    }

    pub fn percent(&self) -> f64 {
        self.get("Percentage").unwrap_or(0.0)
    }

    pub fn charging(&self) -> bool {
        matches!(self.state.get(), CHARGING | FULL)
    }

    // ── «Cuidar batería» ──
    pub fn care_supported(&self) -> bool {
        self.care.borrow().is_some()
    }

    pub fn care_on(&self) -> bool {
        bus::prop(&self.care.borrow(), "ChargeThresholdEnabled").unwrap_or(false)
    }

    pub fn care_end(&self) -> u32 {
        bus::prop(&self.care.borrow(), "ChargeEndThreshold").unwrap_or(80)
    }

    pub fn toggle_care(&self) {
        let path = self.care.borrow().as_ref().map(|p| p.object_path());
        if let (Some(sys), Some(p)) = (&core().system, path) {
            bus::call_flags(sys, UPOWER, &p, DEVICE, "EnableChargeThreshold", Some((!self.care_on(),).to_variant()), 30000,
                            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, |_| core().refresh());
        }
    }

    /// Tope al que la carga se da por completa.
    pub fn target(&self) -> u32 {
        if self.care_on() { self.care_end() } else { 100 }
    }

    fn is_full(&self, st: u32, pct: f64) -> bool {
        st == FULL || pct >= self.target() as f64 - 1.0
    }

    fn changed(&self) {
        let (st, pct, old) = (self.get("State").unwrap_or(0), self.percent(), self.state.get());
        let c = core();
        if st != old {
            if st == CHARGING && old != FULL && old != PENDING {
                c.ev_battery("charging", pct);
            } else if st == DISCHARGING && matches!(old, CHARGING | FULL | PENDING) {
                c.ev_battery("unplugged", pct);
            }
            self.state.set(st);
        }
        // baja: una vez al pasar del 20 %, se rearma al cargar o subir del 22 %
        if st == DISCHARGING && pct <= 20.0 && !self.low_warned.replace(true) {
            c.ev_battery("low", pct);
        }
        if st != DISCHARGING || pct > 22.0 {
            self.low_warned.set(false);
        }
        // llena: una vez por ciclo, se rearma al desenchufar o bajar del tope
        if st != DISCHARGING && self.is_full(st, pct) && !self.full_warned.replace(true) {
            c.ev_battery("full", pct);
        }
        if st == DISCHARGING || pct < self.target() as f64 - 3.0 {
            self.full_warned.set(false);
        }
        c.refresh();
    }
}

fn login1(method: &'static str) {
    if let Some(sys) = &core().system {
        bus::call(sys, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", method,
                  Some((true,).to_variant()), 10000, move |r| {
            if r.is_none() {
                failed("El sistema rechazó la orden");
            }
        });
    }
}

fn failed(text: &str) {
    core().ev_pill(5.0, "dialog-error-symbolic", Some("red"), text);
}

pub fn suspend() {
    login1("Suspend");
}

pub fn reboot() {
    login1("Reboot");
}

pub fn poweroff() {
    login1("PowerOff");
}

/// Prueba cada (destino, ruta, interfaz, método) hasta que uno acepte; si ninguno, la orden final.
fn chain(mut tries: std::vec::IntoIter<[&'static str; 4]>, last: &'static [&'static str], err: &'static str) {
    match tries.next() {
        Some([d, p, i, m]) => bus::call(&core().session, d, p, i, m, None, 5000, move |r| {
            if r.is_none() {
                chain(tries, last, err);
            }
        }),
        None => run(last, None, move |ok, _, _| {
            if !ok {
                failed(err);
            }
        }),
    }
}

pub fn lock() {
    chain(vec![
        ["org.freedesktop.ScreenSaver", "/ScreenSaver", "org.freedesktop.ScreenSaver", "Lock"],
        ["org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver", "Lock"],
        ["org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver", "org.cinnamon.ScreenSaver", "Lock"],
        ["org.mate.ScreenSaver", "/org/mate/ScreenSaver", "org.mate.ScreenSaver", "Lock"],
    ].into_iter(), &["loginctl", "lock-session"], "No se pudo bloquear la sesión");
}

pub fn logout() {
    chain(vec![["org.kde.Shutdown", "/Shutdown", "org.kde.Shutdown", "logout"]].into_iter(),
          &["sh", "-c", "if command -v gnome-session-quit >/dev/null; then gnome-session-quit --logout --no-prompt; \
             else loginctl terminate-session \"$XDG_SESSION_ID\"; fi"], "No se pudo cerrar la sesión");
}

// ── sesión bloqueada ──
const LOGIN1: &str = "org.freedesktop.login1";

/// Avisa por `core().set_locked` cuando logind bloquea o desbloquea la sesión gráfica del usuario.
pub fn watch_lock() {
    let Some(sys) = &core().system else { return };
    let uid = std::fs::metadata("/proc/self").map_or(0, |m| std::os::unix::fs::MetadataExt::uid(&m));
    bus::call(sys, LOGIN1, "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "GetUser", Some((uid,).to_variant()), 3000, move |r| {
        let Some(user) = r.and_then(|v| v.child_value(0).str().map(str::to_owned)) else { return };
        bus::call(sys, LOGIN1, &user, bus::PROPS, "Get", Some(("org.freedesktop.login1.User", "Display").to_variant()), 3000, move |r| {
            // (v) con (so) dentro: la sesión gráfica
            let path = r.and_then(|v| v.child_value(0).as_variant()?.child_value(1).str().map(str::to_owned));
            let Some(path) = path.filter(|p| p.len() > 1) else { return };
            let s = "org.freedesktop.login1.Session";
            bus::on(sys, Some(LOGIN1), s, "Lock", Some(&path), |_, _| core().set_locked(true));
            bus::on(sys, Some(LOGIN1), s, "Unlock", Some(&path), |_, _| core().set_locked(false));
            bus::on(sys, Some(LOGIN1), bus::PROPS, "PropertiesChanged", Some(&path), |_, p| {
                if let Some(on) = bus::changed(p).and_then(|(_, ch)| ch.get("LockedHint")?.get::<bool>()) {
                    core().set_locked(on);
                }
            });
            // si la isla arranca con la sesión ya bloqueada
            bus::call(sys, LOGIN1, &path, bus::PROPS, "Get", Some((s, "LockedHint").to_variant()), 3000, |r| {
                if r.and_then(|v| v.child_value(0).as_variant()?.get::<bool>()) == Some(true) {
                    core().set_locked(true);
                }
            });
        });
    });
    bus::on(sys, Some(LOGIN1), "org.freedesktop.login1.Manager", "PrepareForSleep", Some("/org/freedesktop/login1"), |_, p| {
        if p.child_value(0).get::<bool>() == Some(false) {
            let c = core();
            c.wifi.refresh();
            c.bt.refresh();
            crate::util::after(1200, || core().welcome(true));
        }
    });
}
