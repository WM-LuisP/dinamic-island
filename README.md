# Isla Dinámica

Píldora flotante arriba-centro de la pantalla (estilo Dynamic Island) con actividad en vivo del sistema: puertos abiertos con control de procesos, repos git con PRs/CI de GitHub, música MPRIS, notificaciones, volumen/brillo/batería y temporizador.

## Compilar y ejecutar

```sh
cargo build          # cargo test/clippy NO regeneran el binario
cargo run
```

Requisitos: GTK4 (`libgtk4-layer-shell-dev` + `libgtk-4-dev`), `git`, `gh` (opcional, para PRs/CI), `wpctl`/`pactl` (volumen).

## Configuración

`~/.config/isla-dinamica/config.toml` (se crea solo al arrancar):

```toml
repos = []            # rutas manuales de repos
repo_roots = []       # carpetas a escanear
scan_depth = 1        # profundidad del escaneo
modules_active = ["ports"]
ignorar = ["code", "claude", "opencode-cli"]  # procesos cuyo puerto no se muestra
autostart = false     # true: escribe ~/.config/autostart/isla-dinamica.desktop
monitor = 0           # índice de monitor (Wayland layer-shell)
```

## Backends de ventana

- **Wayland con layer-shell** (KDE, Hyprland, Sway, wlroots, COSMIC): posición arriba-centro garantizada.
- **X11** (o XWayland): ventana dock sin decoraciones, centrada arriba vía x11rb.
- **GNOME Wayland**: sin layer-shell → ventana normal sin bordes, posición sin garantizar. Fallback: arrancar con `GDK_BACKEND=x11` para usar el backend X11 (XWayland) y recuperar el centrado.

## Recetas de procesos

Al actuar sobre un proceso (pausar/detener/matar/reiniciar) se guarda su receta en `~/.local/share/isla-dinamica/procesos.toml`: cmdline, cwd, puerto, env (PATH, VIRTUAL_ENV, etc. — lista cerrada, sin secretos). Procesos detenidos siguen listados con botón ▶. Logs en `~/.local/state/isla-dinamica/logs/`.

## Tests

```sh
cargo test                  # unit (28)
cargo test live_ -- --ignored --nocapture   # en vivo: MPRIS, sistema, notificaciones
```
