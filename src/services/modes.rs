//! Modo oscuro, luz nocturna, ahorro, despierto y medios extraíbles.
use super::bus;
use crate::core::core;
use crate::util::{has, open_uri, tied};
use gtk::{gio, prelude::*};
use std::cell::{OnceCell, RefCell};
use std::process::{Child, Command, Stdio};

#[derive(Default)]
pub struct Modes {
    iface: OnceCell<Option<gio::Settings>>,
    color: OnceCell<Option<gio::Settings>>,
    pp: RefCell<Option<gio::DBusProxy>>,
    awake: RefCell<Option<Child>>,
}

/// `gio::Settings::new` aborta el programa si el esquema no está instalado.
pub fn settings(schema: &str, key: &str) -> Option<gio::Settings> {
    let s = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    s.has_key(key).then(|| gio::Settings::new(schema))
}

impl Modes {
    pub fn start(&'static self) {
        *self.pp.borrow_mut() = bus::proxy(core().system.as_ref(), "net.hadess.PowerProfiles", "/net/hadess/PowerProfiles",
                                           "net.hadess.PowerProfiles", || core().refresh());
        for (s, key) in [(self.iface(), "color-scheme"), (self.color(), "night-light-enabled")] {
            if let Some(s) = s {
                s.connect_changed(Some(key), |_, _| core().refresh());
            }
        }
    }

    fn iface(&self) -> Option<&gio::Settings> {
        self.iface.get_or_init(|| settings("org.gnome.desktop.interface", "color-scheme")).as_ref()
    }

    fn color(&self) -> Option<&gio::Settings> {
        self.color.get_or_init(|| settings("org.gnome.settings-daemon.plugins.color", "night-light-enabled")).as_ref()
    }

    pub fn dark_available(&self) -> bool {
        self.iface().is_some()
    }

    pub fn dark(&self) -> bool {
        self.iface().is_some_and(|s| s.string("color-scheme") == "prefer-dark")
    }

    pub fn toggle_dark(&self) {
        let Some(s) = self.iface() else { return };
        let on = !self.dark();
        let _ = s.set_string("color-scheme", if on { "prefer-dark" } else { "default" });
        // los temas GTK suelen tener una variante -dark
        let theme = s.string("gtk-theme");
        let base = ["-dark", "-darkest", "-light"].iter().find_map(|x| theme.strip_suffix(x)).unwrap_or(&theme);
        let cand = if on { format!("{base}-dark") } else { base.to_owned() };
        let home = gtk::glib::home_dir();
        let dirs = ["/usr/share/themes".into(), home.join(".themes"), home.join(".local/share/themes")];
        if cand != theme.as_str() && dirs.iter().any(|d| d.join(&cand).is_dir()) {
            let _ = s.set_string("gtk-theme", &cand);
        }
    }

    pub fn night_available(&self) -> bool {
        self.color().is_some()
    }

    pub fn night(&self) -> bool {
        self.color().is_some_and(|s| s.boolean("night-light-enabled"))
    }

    pub fn toggle_night(&self) {
        if let Some(s) = self.color() {
            let _ = s.set_boolean("night-light-enabled", !self.night());
        }
    }

    pub fn profile(&self) -> String {
        bus::prop(&self.pp.borrow(), "ActiveProfile").unwrap_or_default()
    }

    pub fn toggle_saver(&self) {
        if let (Some(sys), true) = (&core().system, self.pp.borrow().is_some()) {
            let new = if self.profile() == "power-saver" { "balanced" } else { "power-saver" };
            bus::set_prop(sys, "net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles", "ActiveProfile",
                          new.to_variant(), || core().refresh());
        }
    }

    pub fn awake_available(&self) -> bool {
        has("systemd-inhibit")
    }

    pub fn awake(&self) -> bool {
        self.awake.borrow_mut().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    pub fn toggle_awake(&self) {
        if self.awake() {
            if let Some(mut c) = self.awake.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        } else {
            let a = tied(&["systemd-inhibit", "--what=idle", "--why=Isla dinámica", "sleep", "infinity"]);
            *self.awake.borrow_mut() = Command::new(a[0]).args(&a[1..]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        }
        core().refresh();
    }
}

/// USB, tarjetas SD, teléfonos.
pub struct Drives(gio::VolumeMonitor);

fn removable(v: &gio::Volume) -> bool {
    v.can_eject() || v.drive().is_some_and(|d| d.is_removable() || d.can_eject())
}

impl Drives {
    pub fn new() -> Self {
        Self(gio::VolumeMonitor::get())
    }

    pub fn start(&self) {
        self.0.connect_volume_removed(|_, _| core().changed("usb"));
        self.0.connect_mount_added(|_, _| core().changed("usb"));
        self.0.connect_mount_removed(|_, _| core().changed("usb"));
        self.0.connect_volume_changed(|_, _| core().changed("usb"));
        self.0.connect_volume_added(|_, v| {
            core().changed("usb");
            if removable(v) {
                core().ev_drive_added(v);
            }
        });
    }

    pub fn items(&self) -> Vec<gio::Volume> {
        self.0.volumes().into_iter().filter(removable).collect()
    }

    pub fn open(v: &gio::Volume) {
        if let Some(m) = v.get_mount() {
            return open_uri(&m.root().uri());
        }
        let v2 = v.clone();
        v.mount(gio::MountMountFlags::NONE, Some(&gio::MountOperation::new()), None::<&gio::Cancellable>, move |r| {
            if let (Ok(()), Some(m)) = (r, v2.get_mount()) {
                open_uri(&m.root().uri());
            }
            core().changed("usb");
        });
    }

    pub fn eject(v: &gio::Volume) {
        let name = v.name().to_string();
        let done = move |r: Result<(), gtk::glib::Error>| {
            match r {
                Ok(()) => core().ev_pill(3.0, "media-eject-symbolic", Some("green"), &format!("Ya puedes retirar {name}")),
                Err(e) => core().ev_pill(3.5, "dialog-warning-symbolic", Some("red"), &format!("{name}: {}", e.message())),
            }
            core().changed("usb");
        };
        let (flags, op, can) = (gio::MountUnmountFlags::NONE, None::<&gio::MountOperation>, None::<&gio::Cancellable>);
        if v.can_eject() {
            v.eject_with_operation(flags, op, can, done);
        } else if let Some(m) = v.get_mount() {
            m.unmount_with_operation(flags, op, can, done);
        }
    }
}
