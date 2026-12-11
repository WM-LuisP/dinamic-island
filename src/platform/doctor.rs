//! Diagnóstico --doctor (port de platform/doctor.py).
use crate::platform::desktop::Desktop;
use crate::platform::chain::{Method, Tools};
use crate::platform::features::Feature;

/// Genera el informe de diagnóstico.
pub fn report(desktop: &Desktop, tools: Tools, features: Vec<Feature>, backend: &str) -> String {
    let mut lines = vec![
        "Isla dinámica — diagnóstico".into(),
        "".into(),
        format!("Escritorio: {}{}", desktop.family.label(), if desktop.wlr() { " (protocolos wlroots)" } else { "" }),
        format!("Ventana: {}", backend),
        "".into(),
    ];

    let width = features.iter().map(|f| f.title.len()).max().unwrap_or(10) + 3;

    for feature in features {
        let method = pick_method(&tools, &feature.methods, desktop);
        let state = if let Some(m) = method {
            m.name.clone()
        } else {
            let mut hints = Vec::new();
            for m in &feature.methods {
                if let Some(h) = &m.hint {
                    if !hints.contains(h) {
                        hints.push(h.clone());
                    }
                }
            }
            let mut s = "no disponible".to_string();
            if !hints.is_empty() {
                s.push_str(&format!(" — instala uno de: {}", hints.iter().take(4).cloned().collect::<Vec<_>>().join(", ")));
            }
            s
        };
        lines.push(format!("  {:.<width$} {}", feature.title, state));
    }

    lines.join("\n") + "\n"
}

/// Elige el mejor método disponible para una función.
fn pick_method<'a>(tools: &Tools, methods: &'a [Method], desktop: &Desktop) -> Option<&'a Method> {
    for m in methods {
        if m.available(tools, desktop) {
            return Some(m);
        }
    }
    None
}

/// Todas las funciones dependientes del escritorio (se llenan en platform/*).
pub fn all_features() -> Vec<Feature> {
    use crate::platform::features::*;
    vec![
        notify::FEATURE(),
        dnd::FEATURE(),
        dnd::CENTER_FEATURE(),
        lock::FEATURE(),
        screen::FEATURE(),
        idle::FEATURE(),
        clipboard::FEATURE(),
        capture::FEATURE(),
        record::FEATURE(),
        appearance::DARK_FEATURE(),
        appearance::NIGHT_FEATURE(),
        session::LOGOUT_FEATURE(),
        session::INHIBIT_FEATURE(),
        audio::VOLUME_FEATURE(),
        audio::SOUND_FEATURE(),
    ]
}