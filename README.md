# Isla Dinámica

Píldora flotante arriba-centro de la pantalla (estilo Dynamic Island). En reposo muestra la hora y lo que esté en curso (micrófono/cámara, descarga, temporizador, música, CI), un punto azul si hay PRs o commits pendientes y burbujas laterales (`+N` tareas, Bluetooth). Al pasar el ratón se abre Inicio:

- **Ajustes rápidos**: Wi-Fi (nmcli), Bluetooth (bluetoothctl), volumen (wpctl) y brillo (sysfs).
- **Música**: MPRIS con controles, progreso y lista de reproductores.
- **Clima** (Open-Meteo) y **Tokens** (consumo de Claude Code).
- **Dev / GitHub / Puertos**: repos (commit, push/pull, ramas, diff), PRs, CI, notificaciones y cuentas gh, puertos y recetas.
- **Sistema**: CPU, RAM, micrófono/cámara en uso y dólar (TRM).
- **Más opciones**: descargas, portapapeles, acciones, funciones, batería, temporizador, Pomodoro, autostart y **Presencia** (detección facial con cámara y bloqueo de pantalla).

El historial del portapapeles (máx. 20, solo texto) vive en memoria; descarta lo que parece un secreto, pero la heurística no detecta contraseñas sueltas. Se apaga en Más → Funciones.

Acciones: captura con `grim`+`slurp`, `spectacle`, `maim` o `scrot`; grabación con `wf-recorder` (Wayland wlroots, no KDE) o `ffmpeg` (X11).

## Presencia (detección facial)

Desde **Más → Presencia** puedes configurar:
- **Horario activo** (desde/hasta, días de la semana)
- **Minutos sin presencia** antes de avisar
- **Segundos de aviso** antes de bloquear la pantalla
- Botones: Pausar 30 min, Reanudar, Probar bloqueo

Usa OpenCV (Haar cascades) para detectar rostros frente a la cámara a 5 FPS. Si no hay nadie y no hay actividad de teclado/ratón durante el tiempo configurado, muestra cuenta atrás y luego bloquea y apaga la pantalla.

Requiere: `libopencv-dev` y `/usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml`.

## Compilar y ejecutar

```sh
cargo build          # cargo test/clippy NO regeneran el binario
cargo run
```

Requisitos: GTK4 (`libgtk4-layer-shell-dev` + `libgtk-4-dev`), `git`, `gh` (opcional, para PRs/CI/cuentas), `nmcli`/`bluetoothctl`/`wpctl` (ajustes rápidos), `pkexec` (polkit, solo para cambiar de cuenta gh y activar el brillo), `libopencv-dev` (solo para Presencia).

### Brillo

El sysfs de brillo no es escribible por usuario. La primera vez que mueves el slider, el botón 🔑 pide tu contraseña **una vez** y crea `/etc/udev/rules.d/90-isla-backlight.rules` (chmod a+w permanente); después el slider funciona siempre. Sin la regla, el slider muestra "sin permiso".

## Configuración

`~/.config/isla-dinamica/config.toml` (se crea solo al arrancar):

```toml
repos = []            # rutas manuales de repos
repo_roots = []       # carpetas a escanear
scan_depth = 1        # profundidad del escaneo
modules_active = ["ports"]  # lo escribe Más → Funciones
ignorar = ["code", "claude", "opencode-cli"]  # procesos cuyo puerto no se muestra
autostart = false     # true: escribe ~/.config/autostart/isla-dinamica.desktop
monitor = 0           # índice de monitor (Wayland layer-shell)
# city = "Bogotá"     # clima; sin valor: según la zona horaria
hour24 = true         # false: reloj de 12 h
```

## Backends de ventana

- **Wayland con layer-shell** (KDE, Hyprland, Sway, wlroots, COSMIC): posición arriba-centro garantizada.
- **X11** (o XWayland): ventana dock sin decoraciones, centrada arriba vía x11rb.
- **GNOME Wayland**: sin layer-shell → ventana normal sin bordes, posición sin garantizar. Fallback: arrancar con `GDK_BACKEND=x11` para usar el backend X11 (XWayland) y recuperar el centrado.

## Diagnóstico (--doctor)

Ejecuta `isla-dinamica --doctor` para ver un informe del escritorio detectado, backend de ventana elegido y estado de cada función (notificaciones, bloqueo, captura, grabación, volumen, etc.) con las herramientas disponibles en el sistema.

## Recetas de procesos

Al actuar sobre un proceso (pausar/detener/matar/reiniciar) se guarda su receta en `~/.local/share/isla-dinamica/procesos.toml`: cmdline, cwd, puerto, env (PATH, VIRTUAL_ENV, etc. — lista cerrada, sin secretos). Procesos detenidos siguen listados con botón ▶. Logs en `~/.local/state/isla-dinamica/logs/`.

## Tests

```sh
cargo test                  # unit
cargo test live_ -- --ignored --nocapture   # en vivo: MPRIS, sistema, notificaciones
```
