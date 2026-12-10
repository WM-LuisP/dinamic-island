# Memoria del proyecto

- Entorno dev: Ubuntu 26.10, KDE Wayland. Libs sistema: `libgtk-4-dev` (4.24), `libgtk4-layer-shell-dev` (1.3).
- `gtk4` se importa como `gtk4` (opencode cambió el alias) y necesita feature `v4_12` (para `CssProvider::load_from_string`).
- cargo vive en `~/.cargo/bin`; zsh lo carga desde `~/.zshrc` (`. "$HOME/.cargo/env"`).
- Correr: `cargo run`. La ventana layer-shell funciona en KDE (validado T2).
- Trampa: `~/.local/share/isla-dinamica/` ya existe con una app Python previa del usuario (`isla_dinamica/`). Nuestro `procesos.toml` convive ahí; no borrar esa carpeta.
- Trampa: `pkill -f "<patrón>"` desde el shell del agente se mata a sí mismo; usar `pkill -f "http[.]server"`.
- opencode puede editar este repo en paralelo: revisar `git status`/archivos antes de editar.
- `cargo test`/`clippy` NO regeneran `target/debug/isla-dinamica`: hacer `cargo build` antes de probar el binario.
- GApplication es instancia única: si hay una isla abierta, otra ejecución solo la "activa" y sale. Para probar en paralelo: `dbus-run-session -- target/debug/isla-dinamica`.
- Probar X11 desde Wayland: `dbus-run-session -- env GDK_BACKEND=x11 target/debug/isla-dinamica`; inspeccionar con `xprop`/`xwininfo`.
- zbus 6 no tiene API blocking: usar `zbus::block_on` en hilos propios (nunca en el hilo GTK).
- Tests en vivo (ignorados): `cargo test live_ -- --ignored --nocapture` (MPRIS, sistema, notificaciones).
