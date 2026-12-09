use gtk4::prelude::*;
use gtk4::{Application, Window};
use isla_dinamica::config;
use isla_dinamica::providers::backend;
use isla_dinamica::ui;

fn main() -> gtk4::glib::ExitCode {
    let app = Application::builder()
        .application_id("isla.dinamica.app")
        .build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &Application) {
    let cfg = config::load_config().unwrap_or_else(|e| {
        eprintln!("ERROR al cargar config: {}", e);
        config::Config::default()
    });

    let window = Window::builder()
        .application(app)
        .title("Isla Dinámica")
        .default_width(360)
        .default_height(56)
        .decorated(false)
        .resizable(false)
        .build();

    if backend::is_layer_shell_supported() {
        backend::attach_layer_shell(&window, cfg.monitor);
    } else if backend::is_x11() {
        backend::attach_x11(&window, cfg.monitor);
    } else {
        // shortcut: GNOME Wayland sin layer-shell; posición la decide el compositor.
        // Fallback documentado en README.md: GDK_BACKEND=x11 usa el backend X11.
        eprintln!("WARN: sin layer-shell ni X11 (¿GNOME Wayland?): ventana normal sin bordes");
    }

    if let Err(e) = config::sync_autostart(cfg.autostart, &std::env::current_exe().unwrap_or_default())
    {
        eprintln!("WARN autostart: {e}");
    }

    ui::setup(&window, &cfg);

    window.present();
}
