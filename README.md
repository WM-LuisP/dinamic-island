# Isla Dinámica

Píldora flotante arriba-centro de la pantalla (estilo Dynamic Island) con 3 pestañas:

- **⚡ Ajustes rápidos**: wifi (nmcli: lista de redes + conectar), Bluetooth (bluetoothctl: potencia + dispositivos emparejados), volumen (wpctl) y brillo (sysfs), más batería, temporizador y autostart.
- **♪ Música**: MPRIS (navegadores incluidos) con controles, barra de progreso y lista de reproductores.
- **</> Desarrollo** (estilo GitHub Desktop): estado del repo, commit, push/pull/fetch, descartar cambios (2 clics), ramas (cambiar/crear), últimos 20 commits con diff al pulsar, PR de tu rama + PRs abiertos + CI, notificaciones gh (marcar leído), cuentas gh (el cambio pide tu contraseña del sistema vía polkit) y clonar repos. Al final, puertos y recetas.

## Compilar y ejecutar

```sh
cargo build          # cargo test/clippy NO regeneran el binario
cargo run
```

Requisitos: GTK4 (`libgtk4-layer-shell-dev` + `libgtk-4-dev`), `git`, `gh` (opcional, para PRs/CI/cuentas), `nmcli`/`bluetoothctl`/`wpctl` (ajustes rápidos), `pkexec` (polkit, solo para cambiar de cuenta gh y activar el brillo).

### Brillo

El sysfs de brillo no es escribible por usuario. La primera vez que mueves el slider, el botón 🔑 pide tu contraseña **una vez** y crea `/etc/udev/rules.d/90-isla-backlight.rules` (chmod a+w permanente); después el slider funciona siempre. Sin la regla, el slider muestra "sin permiso".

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
cargo test                  # unit (41)
cargo test live_ -- --ignored --nocapture   # en vivo: MPRIS, sistema, notificaciones
```
