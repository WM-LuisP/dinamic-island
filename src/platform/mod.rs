//! Capa de abstracción del escritorio: detección, diagnóstico (--doctor) y métodos por función.
//! Port de isla_dinamica/platform/ del original Python/GTK3.

pub mod desktop;
pub mod doctor;
pub mod features;
pub mod chain;
pub mod placement;
pub mod shell;

use crate::platform::desktop::Desktop;
use crate::platform::doctor::all_features;
use crate::platform::chain::Tools;
use crate::platform::placement::BACKENDS;

/// Ejecuta el diagnóstico --doctor y sale.
pub fn run_doctor() {
    let desktop = Desktop::detect();
    let backend = choose_backend(&desktop);
    let backend_name = if backend == "relaunch-x11" { "x11" } else { backend };
    let backends = BACKENDS();
    let report = doctor::report(&desktop, Tools::new(), all_features(), backends[backend_name].name());
    println!("{}", report);
    std::process::exit(0);
}

/// Elige el backend de ventana según el escritorio detectado.
/// Devuelve "relaunch-x11" si conviene relanzar con GDK_BACKEND=x11.
fn choose_backend(desktop: &Desktop) -> &'static str {
    use crate::platform::placement::layer_shell_supported;
    use crate::platform::shell::present;

    let layer = layer_shell_supported();
    let shell_present = present();

    // Lógica similar a Python: choose_backend en platform/placement.py
    if desktop.wayland() {
        if desktop.wlr() && layer {
            "layer-shell"
        } else if desktop.family == crate::platform::desktop::DesktopFamily::Gnome && !layer {
            // GNOME Wayland sin layer-shell -> XWayland
            "relaunch-x11"
        } else if layer {
            "layer-shell"
        } else {
            "x11"
        }
    } else {
        "x11"
    }
}

/// Inicializa GTK y elige backend; si es "relaunch-x11", relanza el proceso.
pub fn init_gtk_and_backend() -> &'static str {
    use gtk::prelude::*;
    use std::os::unix::process::CommandExt;
    gtk::init().expect("GTK init failed");

    let desktop = Desktop::detect();
    let backend = choose_backend(&desktop);

    if backend == "relaunch-x11" {
        let mut env: Vec<(String, String)> = std::env::vars().collect();
        env.push(("GDK_BACKEND".into(), "x11".into()));
        env.push(("ISLA_RELAUNCHED".into(), "1".into()));
        let exe = std::env::current_exe().expect("current exe");
        let args: Vec<String> = std::env::args().collect();
        let err = std::process::Command::new(&exe)
            .args(&args[1..])
            .envs(env)
            .exec();
        eprintln!("relaunch failed: {}", err);
        std::process::exit(1);
    }

    backend
}