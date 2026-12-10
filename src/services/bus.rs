//! Atajos de D-Bus. Todo asíncrono salvo los proxies, que se crean una vez al arrancar.
use gtk::{gio, glib, prelude::*};
use std::collections::HashMap;

pub const PROPS: &str = "org.freedesktop.DBus.Properties";
pub type Dict = HashMap<String, glib::Variant>;

#[allow(clippy::too_many_arguments)]
pub fn call(bus: &gio::DBusConnection, dest: &str, path: &str, iface: &str, method: &str, params: Option<glib::Variant>,
            timeout: i32, cb: impl FnOnce(Option<glib::Variant>) + 'static) {
    call_flags(bus, dest, path, iface, method, params, timeout, gio::DBusCallFlags::NONE, cb);
}

#[allow(clippy::too_many_arguments)]
pub fn call_flags(bus: &gio::DBusConnection, dest: &str, path: &str, iface: &str, method: &str, params: Option<glib::Variant>,
                  timeout: i32, flags: gio::DBusCallFlags, cb: impl FnOnce(Option<glib::Variant>) + 'static) {
    bus.call(Some(dest), path, iface, method, params.as_ref(), None, flags, timeout, None::<&gio::Cancellable>,
             move |r| cb(r.ok()));
}

pub fn set_prop(bus: &gio::DBusConnection, dest: &str, path: &str, iface: &str, prop: &str, value: glib::Variant,
                cb: impl FnOnce() + 'static) {
    call(bus, dest, path, PROPS, "Set", Some((iface, prop, value).to_variant()), 3000, move |_| cb());
}

/// cb(ruta, parámetros)
pub fn on(bus: &gio::DBusConnection, sender: Option<&str>, iface: &str, member: &str, path: Option<&str>,
          cb: impl Fn(&str, &glib::Variant) + 'static) {
    // sin guardar el id: las suscripciones duran lo que dura la isla
    bus.signal_subscribe(sender, Some(iface), Some(member), path, None, gio::DBusSignalFlags::NONE,
                         move |_, _, path, _, _, params| cb(path, params));
}

pub fn proxy(bus: Option<&gio::DBusConnection>, name: &str, path: &str, iface: &str, on_change: impl Fn() + 'static) -> Option<gio::DBusProxy> {
    let p = gio::DBusProxy::new_sync(bus?, gio::DBusProxyFlags::NONE, None, Some(name), path, iface, None::<&gio::Cancellable>).ok()?;
    p.connect_local("g-properties-changed", false, move |_| {
        on_change();
        None
    });
    Some(p)
}

pub fn prop<T: glib::FromVariant>(p: &Option<gio::DBusProxy>, name: &str) -> Option<T> {
    p.as_ref()?.cached_property(name)?.get()
}

/// (interfaz, cambios) de PropertiesChanged.
pub fn changed(params: &glib::Variant) -> Option<(String, Dict)> {
    Some((params.child_value(0).get()?, params.child_value(1).get()?))
}
