use gtk4::Window;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

/// Consulta real al compositor (KDE, Hyprland, Sway, COSMIC: sí; GNOME Wayland y X11: no).
pub fn is_layer_shell_supported() -> bool {
    // is_supported() en un display no-Wayland lanza un CRITICAL de GTK
    display_type() == "GdkWaylandDisplay" && gtk4_layer_shell::is_supported()
}

fn display_type() -> String {
    use gtk4::prelude::*;
    gtk4::gdk::Display::default()
        .map(|d| d.type_().name().to_string())
        .unwrap_or_default()
}

/// Píldora fija arriba-centro: anclada solo arriba, el compositor la centra.
/// `monitor`: índice del monitor (0 = principal) para setups multi-monitor.
pub fn attach_layer_shell(window: &Window, monitor: u8) {
    window.init_layer_shell();
    window.set_namespace(Some("isla-dinamica"));
    window.set_layer(Layer::Overlay);
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, 6);
    window.set_exclusive_zone(0);
    window.set_keyboard_mode(KeyboardMode::None);
    use gtk4::prelude::*;
    if let Some(display) = gtk4::gdk::Display::default() {
        // GTK 4.24: Display::monitor() eliminado; usar el modelo de monitores
        if let Some(m) = display
            .monitors()
            .item(u32::from(monitor))
            .and_then(|o| o.downcast::<gtk4::gdk::Monitor>().ok())
        {
            window.set_monitor(Some(&m));
        }
    }
}

/// Sesión X11 (o XWayland forzado con GDK_BACKEND=x11).
pub fn is_x11() -> bool {
    display_type() == "GdkX11Display"
}

/// X arriba-centro para una ventana de `win_w` en una pantalla de `screen_w`.
pub fn centered_x(screen_w: i32, win_w: i32) -> i32 {
    ((screen_w - win_w) / 2).max(0)
}

/// X11: GTK4 no posiciona ventanas, así que se hace con x11rb sobre la ventana
/// ya mapeada: tipo dock, siempre encima, en todos los escritorios, fuera de la
/// barra de tareas, centrada arriba. Se re-centra en cada cambio de tamaño.
/// El monitor sale de GDK (mismo índice que config.monitor en Wayland).
pub fn attach_x11(window: &Window, monitor: u8) {
    use gtk4::prelude::*;
    x11::MONITOR.with(|m| m.set(u32::from(monitor)));
    window.connect_map(|_| {
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(100), || {
            if let Err(e) = x11::setup() {
                eprintln!("WARN X11: {e}");
            }
        });
    });
}

pub fn recenter_x11() {
    gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(50), || {
        let _ = x11::center(monitor_geometry());
    });
}

/// Geometría (x, y, ancho, alto) del monitor elegido vía GDK; None si no hay.
fn monitor_geometry() -> Option<(i32, i32, i32, i32)> {
    use gtk4::prelude::*;
    let display = gtk4::gdk::Display::default()?;
    let idx = x11::MONITOR.with(|m| m.get());
    let m = display
        .monitors()
        .item(idx)?
        .downcast::<gtk4::gdk::Monitor>()
        .ok()?;
    let g = m.geometry();
    Some((g.x(), g.y(), g.width(), g.height()))
}

mod x11 {
    use std::cell::Cell;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, PropMode,
    };
    use x11rb::wrapper::ConnectionExt as _;

    type E = Box<dyn std::error::Error>;

    thread_local! {
        static XID: Cell<Option<u32>> = const { Cell::new(None) };
        pub static MONITOR: Cell<u32> = const { Cell::new(0) };
    }

    fn atom(conn: &impl Connection, name: &str) -> Result<u32, E> {
        Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    /// Nuestra ventana = la de _NET_CLIENT_LIST cuyo _NET_WM_PID es este proceso.
    fn find_own(conn: &impl Connection, root: u32) -> Result<Option<u32>, E> {
        let list = conn
            .get_property(false, root, atom(conn, "_NET_CLIENT_LIST")?, AtomEnum::WINDOW, 0, 1024)?
            .reply()?;
        let pid_atom = atom(conn, "_NET_WM_PID")?;
        let me = std::process::id();
        for w in list.value32().into_iter().flatten() {
            let pid = conn.get_property(false, w, pid_atom, AtomEnum::CARDINAL, 0, 1)?.reply()?;
            if pid.value32().and_then(|mut v| v.next()) == Some(me) {
                return Ok(Some(w));
            }
        }
        Ok(None)
    }

    pub fn setup() -> Result<(), E> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let win = find_own(&conn, root)?.ok_or("ventana propia no encontrada")?;
        XID.with(|x| x.set(Some(win)));

        let dock = atom(&conn, "_NET_WM_WINDOW_TYPE_DOCK")?;
        conn.change_property32(
            PropMode::REPLACE,
            win,
            atom(&conn, "_NET_WM_WINDOW_TYPE")?,
            AtomEnum::ATOM,
            &[dock],
        )?;
        // _NET_WM_STATE add (1) ABOVE + STICKY, y luego SKIP_TASKBAR + SKIP_PAGER
        let state = atom(&conn, "_NET_WM_STATE")?;
        for (a, b) in [
            ("_NET_WM_STATE_ABOVE", "_NET_WM_STATE_STICKY"),
            ("_NET_WM_STATE_SKIP_TASKBAR", "_NET_WM_STATE_SKIP_PAGER"),
        ] {
            let ev = ClientMessageEvent::new(32, win, state, [1, atom(&conn, a)?, atom(&conn, b)?, 1, 0]);
            conn.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            )?;
        }
        conn.flush()?;
        center(super::monitor_geometry())
    }

    /// `geo` = (x, y, ancho, _) del monitor elegido; sin él, pantalla raíz.
    pub fn center(geo: Option<(i32, i32, i32, i32)>) -> Result<(), E> {
        let Some(win) = XID.with(|x| x.get()) else { return Ok(()) };
        let (conn, screen) = x11rb::connect(None)?;
        let (x0, y0, area_w) = match geo {
            Some((mx, my, mw, _)) => (mx, my, mw),
            None => (0, 0, i32::from(conn.setup().roots[screen].width_in_pixels)),
        };
        let geo = conn.get_geometry(win)?.reply()?;
        let x = x0 + super::centered_x(area_w, i32::from(geo.width));
        conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y0 + 6))?;
        conn.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_and_clamps() {
        assert_eq!(centered_x(1920, 360), 780);
        assert_eq!(centered_x(300, 360), 0);
    }
}
