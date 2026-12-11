//! Más: herramientas extra y los interruptores de cada función.
use super::{page_box, Page, PageName};
use crate::core::core;
use crate::ui::w::*;
use crate::window::Win;
use gtk::{prelude::*, Align};

/// (clave, título, descripción, ya portada)
const FEATURES: [(&str, &str, &str, bool); 18] = [
    ("clock24", "Hora en formato 24 h", "Apágalo para ver la hora en 12 h (3:58 pm)", true),
    ("audio", "Audio en vivo", "Barras que siguen el sonido real, brillo al ritmo y aviso de llamadas o de apps que reproducen audio", true),
    ("privacy", "Cámara y micrófono", "Punto verde (cámara) o naranja (micrófono) en la píldora mientras una app los usa", true),
    ("bt_bubble", "Burbuja Bluetooth", "Muestra el dispositivo Bluetooth conectado y su batería como burbuja junto a la píldora", true),
    ("weather", "Clima", "Temperatura en la píldora, página de clima y avisos de lluvia", true),
    ("github", "GitHub", "PR, revisiones, CI, commits por subir/bajar y cuentas de gh (consulta cada 5 min)", true),
    ("deploys", "Despliegues en vivo", "Despliegues de tus repos (Railway) en la pestaña GitHub: progreso en la píldora y aviso al terminar", true),
    ("ms", "Teams y correo", "Mensajes de Teams y Outlook a partir de sus notificaciones", true),
    ("servers", "Servidores locales", "Servidores de desarrollo en este equipo: abrirlos, detenerlos, relanzarlos y aviso si se caen", true),
    ("sysmon", "Monitor del sistema", "CPU, RAM y temperatura; aviso si un proceso se come la CPU, falta memoria o se calienta", true),
    ("netmon", "Red y VPN", "Velocidad de bajada y subida, VPN activa y aviso si se cae Internet o la VPN", true),
    ("downloads", "Descargas", "Progreso de las descargas de Chrome en la píldora y aviso al terminar", true),
    ("reminders", "Recordatorios", "Avisos a la hora que digas: «llamar a Ana en 20 min», «daily a las 9:30»", true),
    ("fx", "Dólar (TRM)", "TRM del día, su variación y un conversor USD ⇄ COP", true),
    ("git", "Proyectos (git)", "Rama, cambios sin commit, commits por subir o bajar y stashes de tus repos", true),
    ("presence", "Presencia (cámara)", "Si no hay nadie frente a la cámara ni usas el teclado o el ratón, bloquea y apaga la pantalla", true),
    ("tokens", "Tokens", "Consumo de Claude Code y OpenCode: entrada, salida, caché y costo estimado", true),
    ("bub_more", "Burbuja de tareas", "Si hay más actividades de las que caben, muestra una burbuja «+N» que abre la lista de tareas en curso", true),
];

/// (icono, texto, ayuda, página, función de la que depende)
const TOOLS: [(&str, &str, &str, PageName, &str); 9] = [
    ("view-reveal-symbolic", "Presencia", "Bloquear la pantalla cuando no estás", "presence", ""),
    ("folder-symbolic", "Proyectos", "Repos que vigilas: ramas, pull y push", "projects", "git"),
    ("media-record-symbolic", "Grabar", "Grabar la pantalla en video", "record", "record"),
    ("money-symbolic", "Dólar", "TRM y conversor USD ⇄ COP", "fx", "fx"),
    ("alarm-symbolic", "Recordar", "Recordatorios", "reminders", "reminders"),
    ("folder-download-symbolic", "Descargas", "Descargas en curso y recientes", "downloads", "downloads"),
    ("network-transmit-receive-symbolic", "Red", "Velocidad, VPN e Internet", "network", "netmon"),
    ("utilities-system-monitor-symbolic", "Sistema", "CPU, RAM y temperatura", "system", "sysmon"),
    ("network-server-symbolic", "Servidores", "Servidores locales y Docker", "servers", "servers"),
];

pub fn more(w: &'static Win) -> Page {
    let root = page_box(w, "Más", None, "home");
    let body = vbox(8);
    body.add_(&label("HERRAMIENTAS", "section"));
    let grid = gtk::Grid::new();
    grid.set_column_spacing(5);
    grid.set_row_spacing(5);
    grid.set_column_homogeneous(true);
    grid.set_halign(Align::Start);
    let tools: Vec<_> = TOOLS.iter().enumerate().map(|(i, (ic, txt, tip, page, feat))| {
        let inner = vbox(3);
        inner.set_valign(Align::Center);
        inner.add_(&icon_px(ic, 18));
        inner.add_(&fixed(txt, "time-small", 0.5));
        let b = button("act", &inner, tip, move || w.go(page));
        b.set_size_request(76, -1);
        grid.attach(&b, i as i32 % 5, i as i32 / 5, 1, 1);
        (b, *feat)
    }).collect();
    body.add_(&grid);
    let head = label("FUNCIONES", "section");
    head.set_margin_top(6);
    body.add_(&head);
    let switches: Vec<_> = FEATURES.iter().map(|(key, title, desc, ready)| {
        let row = hbox(10);
        let txt = vbox(0);
        txt.set_valign(Align::Center);
        txt.add_(&label(title, "subtitle"));
        txt.add_(&multi(desc, "dim small", 2));
        row.fill(&txt);
        let sw = Switch::new(move |on| core().set_feature(key, on));
        sw.w.set_valign(Align::Center);
        sw.w.set_sensitive(*ready);
        row.end(&sw.w);
        body.add_(&row);
        (*key, sw)
    }).collect();
    root.add_(&scroller(&body, 420));
    let fill = move || {
        for (k, sw) in &switches {
            sw.set(core().feature(k));
        }
        for (b, f) in &tools {
            b.set_visible(match *f {
                "" => true,
                "record" => core().recorder.available(),
                f => core().feature(f),
            });
        }
    };
    Page { name: "more", root, fill: Some(Box::new(fill)), watch: &["features"], ..Default::default() }
}
