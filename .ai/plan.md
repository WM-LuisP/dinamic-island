# Plan: Isla Dinámica para Linux (Rust)

Estado: EN EJECUCIÓN — aprobado por el usuario. Fecha: 2026-12-09.

## Objetivo
Píldora flotante arriba-centro de la pantalla (estilo Dynamic Island de iOS) que se expande al pasar el ratón/clic y muestra actividad en vivo del sistema. Foco en features para devs: puertos abiertos por proceso y seguimiento de repos git/GitHub.

## Hechos comprobados
- Directorio vacío, no es repo git.
- Entorno: KDE Plasma sobre Wayland. Disponibles: cargo, rustc, gh, ss, graphify, rtk.
- KDE (KWin) soporta `wlr-layer-shell` → se puede anclar una ventana arriba, sobre todo, sin decoraciones.

## Arquitectura propuesta
- UI: **GTK4 + gtk4-layer-shell** (crates `gtk4`, `gtk4-layer-shell`). Animaciones con CSS de GTK. Alternativa descartada: iced+layer-shell (menos maduro), Tauri (WebView pesado).
- Núcleo async: hilo de fondo (`std::thread` + canal `async-channel` hacia el main loop de GTK). Sin tokio salvo que D-Bus lo exija (zbus funciona sin tokio).
- Módulos (un "proveedor" por fuente, todos emiten `Activity` con prioridad):
  1. `media` — MPRIS por D-Bus (`zbus`): título, artista, play/pausa/siguiente.
  2. `notifications` — monitor de `org.freedesktop.Notifications` (eavesdrop/BecomeMonitor) para mostrar toast breve.
  3. `system` — batería (UPower), volumen/brillo (OSD al cambiar), red.
  4. `timer` — temporizador/cronómetro propio.
  5. **`ports` (dev)** — parsear `/proc/net/tcp{,6}` (LISTEN) + mapear inode→PID vía `/proc/<pid>/fd` → nombre (`/proc/<pid>/comm`, cmdline: node, python, etc.). Sin dependencias; procesos de otros usuarios solo visibles con root (se muestran como "?"). Acciones: abrir `http://localhost:PORT`, copiar, matar proceso (con confirmación).
     Control de procesos (respuesta 3): detener (SIGTERM), matar (SIGKILL tras confirmación), pausar/continuar (SIGSTOP/SIGCONT), reiniciar (SIGTERM + relanzar). Al ver un proceso se guarda su "receta": `cmdline`, `cwd` (`/proc/<pid>/cwd`), puerto, nombre editable, y env opcional. Recetas en `~/.local/share/isla-dinamica/procesos.toml`; aunque el proceso muera, sigue listado como "detenido" con botón iniciar. Relanzar con `setsid` en su cwd, salida a log en `~/.local/state/isla-dinamica/logs/`. Solo procesos del usuario (nunca root).
  6. **`repos` (dev)** — lista de repos locales configurados: rama, ahead/behind, cambios sin commit (vía `git` CLI, como GitHub Desktop). Remoto GitHub vía `gh api` (reutiliza auth del usuario, sin manejar tokens): PRs abiertos, estado CI del último commit, notificaciones. Fetch periódico configurable. Acciones: abrir en navegador/editor, `git pull`.
- Config: `~/.config/isla-dinamica/config.toml` (`serde` + `toml`): `repos = [rutas]` + `repo_roots = [carpetas a escanear]` con `scan_depth` (respuesta 2, ambos), intervalos, módulos activos.
- Backends de ventana (respuesta 1, cualquier DE), detectados al arrancar:
  - Wayland con layer-shell (KDE, Hyprland, Sway, wlroots, COSMIC): `gtk4-layer-shell`.
  - X11 (cualquier DE): ventana sin decoración tipo dock + `_NET_WM_STATE_ABOVE` y posición vía `x11rb`.
  - GNOME Wayland: sin layer-shell; se documenta extensión opcional, si no, ventana normal sin decoración (posición no garantizada). Limitación conocida.
- Prioridad de qué se muestra en reposo: notificación > OSD > timer > media > CI fallando > puertos nuevos.

## Alcance MVP (fase 1) y exclusiones
Incluye: ventana layer-shell, estados compacta/expandida, módulos `ports`, `repos` (local + gh), `media`, config TOML.
Incluye también: control de procesos con recetas, backend X11.
Excluye en MVP: notificaciones, OSD volumen/brillo, extensión GNOME, multi-monitor, empaquetado.

## Dependencias (requieren aprobación aparte)
- Rust: `gtk4`, `gtk4-layer-shell`, `zbus`, `serde`, `toml`, `async-channel`, `dirs`, `nix` (señales, setsid), `x11rb` (backend X11).
- Sistema: `gtk4-layer-shell` (lib C, paquete `gtk4-layer-shell`/`libgtk4-layer-shell-dev`), `libgtk-4-dev`.

## Archivos
```
Cargo.toml
src/main.rs        # arranque GTK, ventana layer-shell
src/ui.rs          # vista compacta/expandida, CSS
src/style.css
src/config.rs
src/providers/{mod,ports,repos,media}.rs
```

## Criterios de aceptación
- La píldora aparece arriba-centro sobre otras ventanas en KDE Wayland y no roba foco.
- Al expandir, `ports` lista puerto+proceso; abrir `python -m http.server 8000` aparece en ≤3 s.
- `repos` muestra rama, ahead/behind y dirty de cada repo configurado; PRs/CI si `gh auth status` ok; si no, se degrada sin romper.
- MPRIS: canción actual y play/pausa funcionan con Spotify/navegador.
- Uso CPU en reposo < 1%.

## Pruebas
- Unit: parser de `/proc/net/tcp` con fixtures; parser de `git status --porcelain=v2 --branch`; config.
- Manual: criterios de arriba. Comandos: `cargo test`, `cargo clippy`, `cargo run`.

## Riesgos
- gtk4-layer-shell no instalado en sistema → bloquea UI (comprobar paquete).
- Animaciones fluidas tipo iOS limitadas en GTK CSS (resize de layer surface puede parpadear).
- Relanzar puede fallar si el proceso dependía de env de una terminal (venv, nvm): se guarda PATH/VIRTUAL_ENV de `/proc/<pid>/environ`.
- Puertos de procesos root/docker sin PID visible.
- Rate limit de API GitHub → polling ≥60 s y cache.

## Tareas
- [x] T1 Aprobar plan y dependencias
- [x] T2 Ventana layer-shell arriba-centro + detección Wayland/GNOME/X11 (dep: T1) — compila y corre; validado
- [x] T3 Proveedor `ports` + tests (dep: T1) — parser real de /proc, 3 tests, verificado con `python3 -m http.server 8000` → `:8000 → python3 (pid …)`
- [x] T4 Proveedor `repos` local + tests (dep: T1) — vía CLI `git` (no git2), 4 tests con repo temporal real
- [x] T8 Config TOML (dep: T4) — `src/config.rs`, 2 tests, crea `~/.config/isla-dinamica/config.toml` por defecto
- [x] T5 `repos` remoto vía `gh` — hilo de fondo cada 120 s: PRs abiertos (tooltip con títulos) y CI del último run de la rama (CI✓/✗/…); botones ↗ abrir en GitHub, ⇣ `git pull --ff-only` si va atrás. Sin `gh auth` se degrada a local. Comandos `gh` verificados contra cli/cli.
- [x] T3b Control de procesos + recetas (dep: T3) — UI: ⏸/▶ pausar-continuar, ■ detener, ↻ reiniciar, ✕ matar (2º clic confirma); detenidos con ▶ iniciar / olvidar. Receta se guarda al actuar sobre el proceso (no todo puerto: evita ruido de puertos efímeros). Env guardado: PATH, VIRTUAL_ENV, CONDA_PREFIX, NVM_BIN, NODE_ENV (lista cerrada, sin secretos). Reinicio: SIGCONT+SIGTERM, espera 5 s, SIGKILL, relanza en hilo. Hijos recogidos (sin zombis). 18 tests. Validado por el usuario.
- [x] T2b Backend X11 — x11rb: tipo DOCK, ABOVE, SKIP_TASKBAR/PAGER, centrado arriba (y=6), re-centrado al expandir. Verificado en XWayland (`dbus-run-session -- env GDK_BACKEND=x11 target/debug/isla-dinamica`): x=1740 en pantalla 3840 ✓. No probado en sesión X11 real ni GNOME Wayland (queda ventana normal sin bordes).
- [x] T6 UI compacta/expandida con datos (dep: T2,T3,T4) — `src/ui.rs`: resumen "N puertos · N repos" en reposo, detalle al hover, scroll, CSS con `prefers-reduced-motion`, refresh puertos 3 s / repos 30 s. validado
- [x] T7 `media` MPRIS (zbus 6, async + `zbus::block_on` en hilo propio) — canción en reposo, ⏮ ⏯ ⏭ expandida. Verificado en vivo (Chromium/YouTube): `cargo test live_mpris -- --ignored --nocapture`.
- [x] T9 Fase 2 (`src/providers/system.rs`) — avisos temporales en la píldora: 🔔 notificaciones (monitor D-Bus pasivo `BecomeMonitor`, no las intercepta), 🔊 volumen (`pactl subscribe` + `wpctl`, por eventos), ☀ brillo (sysfs, sondeo 500 ms), 🔋 batería UPower (30 s; aviso al enchufar/desenchufar y al bajar de 15 %). Temporizador +1m/+5m/+25m con cuenta atrás en reposo y "¡Tiempo!". Prioridad en reposo: aviso > temporizador > música > CI✗ > resumen. Verificado en vivo: `live_system`, `live_notify` (ignorados). Validado por el usuario.
- [x] Extra: `ignorar` en config (por defecto code, claude, opencode-cli) oculta puertos ruidosos. Título de música sin contador "(645)". Resumen oculto al expandir.

Estado (2026-12-09): opencode adelantó T3/T3b/T4/T6/T8; Claude revisó y corrigió (dedupe IPv4/IPv6, escaneo repos+roots con scan_depth, clase CSS .pill, layer-shell con is_supported() y centrado por compositor). 14 tests ok.
Estado (2026-12-09, tarde): MVP completo (T1–T8), 22 tests + 1 live ignorado, clippy limpio. Prioridad en reposo: música sonando > CI fallando > "N puertos · N repos".
Commit MVP: `faa6554` (2026-12-09). Siguiente: T10–T13 (aprobados por usuario: "haz commit, y sigue con las demas implementaciones").

## Tareas fase 3 (aprobadas 2026-12-09)
- [x] T10 Commit inicial — `faa6554`, 15 archivos, 3520 líneas (identidad repo: BitBro404)
- [x] T10b Autostart — config `autostart = false`; al arrancar sincroniza `~/.config/autostart/isla-dinamica.desktop` (Exec = exe actual; si false, borra solo si es nuestro). Test con dir temporal.
- [x] T11 Multi-monitor — config `monitor = 0` (índice); layer-shell `set_monitor()` en Wayland. X11 se mantiene centrado en pantalla raíz (shortcut anotado).
- [x] T12 GNOME — sin code posible (sin layer-shell): `README.md` con limitación + fallback `GDK_BACKEND=x11` (funciona vía backend X11).
- [x] T13 Animaciones — fade-in del detalle al expandir (rampa de opacidad ~130 ms en `ui.rs`), respeta `gtk-enable-animations`; colapso instantáneo. Sin animación de resize de ventana (flicker de layer surface, riesgo conocido).
Dependencias: ninguna nueva (no toca manifiestos).

## Hechos fase 3
- `cargo test` tras commit: 27 passed, 3 ignored.
- Fase 3: build ok, **28 passed** (+test autostart), clippy limpio. Smoke: `timeout 4 dbus-run-session -- target/debug/isla-dinamica` → sin WARN/ERROR, exit 0.
- API GTK 4.24: `Display::monitor(i)` eliminado → `display.monitors().item(i)`; `Settings::is_gtk_enable_animations()`; `LayerShell::set_monitor(Option<&Monitor>)`.
- Pendiente: commit fase 3 (esperando "sí"). Verificación manual del fade al hover: usuario.

## Tareas fase 4 (aprobadas 2026-12-09, elección del usuario: las 4)
- [x] T14 Autostart desde UI — botón ⚡ en fila de estado; alterna `config.autostart`, llama `sync_autostart` y guarda config.toml (nueva `config::save`).
- [x] T15 Empaquetado — `install.sh [--uninstall]`: `cargo build --release`, binario a `~/.local/bin/`, launcher a `~/.local/share/applications/`, autostart solo si config dice `autostart = true`.
- [x] T16 Monitor en X11 — geometría del monitor elegido vía GDK `monitors()` (índice de `config.monitor`), sin feature `randr` de x11rb (evita cambio de manifiesto); fallback a pantalla raíz.
- [x] T17 Animación de resize — rampa de altura 40px/16ms (~145 ms) con generación para cancelar ramps previas; salto directo si `gtk-enable-animations` off. Riesgo de flicker aceptado por el usuario.
Dependencias: ninguna nueva (no se tocó Cargo.toml).

## Hechos fase 4
- `cargo test` → **29 passed** (+`step_toward`), clippy limpio, build ok.
- X11 verificado en XWayland dual-monitor (eDP 1920+0, HDMI 1920+1920): `monitor = 0` → x=780; `monitor = 1` → x=2700 (=1920+780). Config restaurada a `monitor` ausente (default 0).
- `./install.sh` ok: release 40 s, binario en `~/.local/bin/`, launcher en `~/.local/share/applications/`, autostart omitido (config false).
- Sin probar en vivo: botón ⚡ (toggle real), rampa de resize y fade al hover — usuario en Wayland; `set_monitor` en layer-shell (Wayland) — usuario.
- Trampa: `sed -i 's/patrón//' archivo` sale 0 aunque no haya coincidencias; no usar como test de éxito.

## Plan fase 5 (2026-12-09) — REQUIERE APROBACIÓN DEL USUARIO

Objetivo: píldora con 3 pestañas — ⚡ Ajustes rápidos (principal), ♪ Música, </> Dev — con control real de sistema y panel git/GitHub tipo GitHub Desktop con multicuenta.

Hechos: `nmcli`, `bluetoothctl`, `wpctl`, `pactl`, `gh` OK; `gh` ya con 2 cuentas (WM-LuisP activa, BitBro404); MPRIS de navegadores ya funciona (T7); brillo por sysfs ya leído (T9). Sin crates nuevas: todo CLI + gtk4/zbus ya usados. **No se toca Cargo.toml.**

### Archivos
- `src/ui.rs` → `src/ui/mod.rs` (Ui, State, setup, render, tabs, filas de puertos/repos existentes) + `src/ui/quick.rs` + `src/ui/dev.rs` (mismo path de import `isla_dinamica::ui`).
- `src/providers/quick.rs` — nmcli/bluetoothctl/wpctl/sysfs: parse + acciones.
- `src/providers/gitops.rs` — git CLI: status/log/branch/commit/push/pull/fetch/checkout/discard/clone.
- `src/providers/repos.rs` — ampliar: notificaciones gh, PR por rama, checks, cuentas gh (`gh auth status`, `gh auth switch`), todo con `--jq` de gh (sin serde_json).
- `src/style.css` — tab bar, sliders, filas monospace (diff/log), ancho fijo 360px (decisión: sin rampa de ancho).

### Diseño
- **Tabs**: cabecera con 3 botones planos ⚡ ♪ </>; `State.tab` (default ⚡). Ancho fijo 360 (decisión: la rampa de ancho chocaba con min-width CSS; diff/log con wrap + monoespaciado).
- **Ajustes rápidos**: wifi (SSID actual + toggle + lista de redes, click conecta red guardada/abierta), BT (toggle power + conectar/desconectar dispositivo emparejado), slider volumen (wpctl) + mute, slider brillo (sysfs). Poll 5 s solo visible. Acciones vía `in_background` + flash de resultado.
- **Música**: controles existentes + barra de progreso (mpsr:length + Position de MPRIS, poll 1 s visible) + lista de reproductores si hay varios. Sin descarga de cartera (sin cliente HTTP → limitación).
- **Dev**: cabecera con selector de cuenta + botón ⊕ clonar (URL+destino). Lista de repos (existentes) → al seleccionar: status, acción commit (Entry mensaje), push/pull/fetch, descartar (2º clic confirma), ramas local/remota (clic = checkout, crear rama), últimos 20 commits (clic = diff `git show` en scroll monoespaciado), PRs/CI existentes + notificaciones gh (lista + marcar leído) + PR por rama. Poll notificaciones 300 s visible.
- **Multicuenta**: selector cuenta → gate de seguridad: `pkexec /bin/true` (diálogo de contraseña de KDE/polkit; la app nunca ve ni almacena contraseñas; contraseña de GitHub NO se pide, gh maneja tokens) → `gh auth switch -u <login>` en hilo de fondo antes de llamadas gh. ⚠ `gh auth switch` cambia la cuenta activa de gh para TODOS los usos del usuario (no solo la isla) — documentado. Si polkit falla, el cambio se cancela (fail secure).
- **Inputs (Entry)**: `render()` reconstruye filas cada 3 s → mientras un Entry tiene foco, no se reconstruye la pestaña activa; texto en State para preservarlo tras blur.

### Criterios de aceptación
1. Pestañas cambian sin perder scroll ni foco de Entry al escribir.
2. Wifi on/off y slider volumen/brillo actúan en ≤1 s (flash de confirmación).
3. Commit desde la UI deja el repo limpio (`git status` posterior); push/pull/fetch reportan error sin romper UI.
4. Cambiar de rama y crear rama funcionan desde el panel; diff de commit visible con scroll.
5. Notificaciones gh se listan y marcar leído las quita.
6. Selector de cuenta cambia cuenta gh (verificable con `gh auth status`).
7. `cargo test`, `clippy` limpios; CPU reposo < 1 % (polls solo con pestaña visible).

### Estrategia de pruebas
- Unit: parsers de `nmcli -t`, `bluetoothctl` (devices/info), `wpctl get-volume`, `git log --pretty`, `git branch -vv`, `git status --porcelain=v2` (ya hay), salidas `gh --jq`.
- Repo temporal real para gitops (commit/branch/log) como en T4.
- Manual: criterios 1–6.

### Riesgos
- `gh auth switch` global (arriba). nmcli con red nueva sin contraseña → error visible, limitación documentada. BT: solo conectar ya emparejado (sin pairing). Locale: todos los CLI con `LC_ALL=C`. `render()` con Entry: riesgo de perder foco → guardia de foco. Battería CPU: nmcli/bluetoothctl cada 5 s solo en pestaña visible.

### Decisiones añadidas (aprobación del usuario,2026-12-09)
1. **Brillo**: regla udev única (`/etc/udev/rules.d/90-isla-backlight.rules` vía `pkexec`, `allow_active=yes` en polkit para setbrightness) → slider libre tras UNA contraseña. Si no hay permiso → botón 🔑 "activar con contraseña".
2. **Cambio de cuenta gh**: gate `pkexec /bin/true` (contraseña de sistema KDE; nunca la de GitHub).
3. **Ancho**: se mantiene 360px (rampa de ancho chocaría con min-width CSS); diff/log con `wrap` + monoespaciado.
4. **Puertos + recetas**: pasan a la pestaña Dev (sección al final); Quick queda limpio solo con ajustes.

### Tareas
- [x] T18 Estructura de pestañas + split `src/ui/` (dep: ninguna)
- [x] T19 `providers/quick.rs` + tests parse (dep: T18)
- [x] T20 UI ajustes rápidos: wifi/BT/volumen/brillo (dep: T19)
- [x] T21 Pestaña música con progreso (dep: T18)
- [x] T22 `providers/gitops.rs` + tests repo temporal (dep: ninguna)
- [x] T23 UI dev: status/commit/push/pull/fetch/discard + ramas (dep: T18, T22)
- [x] T24 Historial + diff (dep: T23)
- [x] T25 GitHub: notificaciones, PR por rama, checks (dep: T23)
- [x] T26 Multicuenta gh (dep: T25)
- [x] T27 Clonar repo (dep: T23)
- [ ] T28 Verificación manual con usuario + README + commit
Estado (2026-12-09, fase 5): T18–T27 implementados. 41 tests, clippy limpio, build ok, app arranca sin errores. Pendiente: T28 (verificación manual del usuario + udev de brillo + README + commit).

## Fase 8: pestaña 🤖 supervisión de tokens (2026-12-09) — PLAN, pendiente de aprobación

**Petición**: opción para supervisar el consumo de tokens. Decidido con el usuario: **Claude Code + OpenCode**, en **pestaña nueva 🤖**.

**Datos (inspeccionado)**:
- OpenCode: `~/.local/share/opencode/opencode.db` (SQLite, WAL). Tabla `session_v2` con columnas agregadas: `tokens_input, tokens_output, tokens_reasoning, tokens_cache_read, tokens_cache_write, cost, time_created/time_updated (ms epoch), title, model`. Hoy: 3 sesiones, 4.129.732 in / 399.813 out, cost 0.0. **No existe `sqlite3` CLI y sudo no funciona desde el agente** → se lee con `python3 -m sqlite3` (módulo ya instalado, verificado). Alternativa: crate `rusqlite` (requiere aprobación + libsqlite3-dev).
- Claude Code: `~/.claude/projects/**/*.jsonl` (32 MB, 9 ficheros). Por línea: `"usage":{input_tokens, cache_creation_input_tokens, cache_read_input_tokens, output_tokens}` + `"timestamp":"YYYY-MM-DD..."` → parseo de strings en Rust (serde_json no está en deps; sin crates nuevos).

**Alcance**:
1. `src/providers/tokens.rs` nuevo:
   - `opencode_report()`: subprocess `python3 -c` (SQL de solo lectura sobre session_v2, `LC_ALL=C`) → TSV: día, sesiones, in/out/cache/reasoning, cost + top sesiones (título, modelo, totales).
   - `claude_report()`: camina los JSONL, acumula por día y por sesión (fichero).
   - `report() -> TokenReport` combinado (BTreeMap día → totales por fuente + sesiones). Si una fuente falla, la otra sigue (aviso en la UI).
   - Tests con fixtures: línea JSON real de Claude + TSV de python.
2. `src/ui/mod.rs`: `Tab::Tokens` (orden ⚡ ♪ 🤖 </>), 4º botón en la barra, `sync_tab_buttons`/`sync_visibility` a 4, canal `tokens_ctl` + hilo de sondeo solo-visible (60 s), campo `State.tokens`.
3. `src/ui/tokens.rs`: panel con cards — **HOY** (Claude y OpenCode con desglose in/out/cache), **ÚLTIMOS 7 DÍAS**, **SESIONES RECIENTES** (top 5, modelo y tokens).
4. README + este plan.

**Exclusiones**: sin tocar otras pestañas ni providers existentes, sin crates nuevos, sin tocar Cargo.toml. Requisito de sistema: `python3` (si falta → solo Claude Code con aviso).

**Criterios**: build/test/clippy limpios; arranque sin errores; en vivo muestra totales > 0 y cuadra con los números inspeccionados; polls solo con la pestaña visible.

**Riesgo**: el esquema de opencode.db puede cambiar entre versiones de OpenCode → consulta tolerante (si falla, se muestra aviso y Claude sigue). `cost` hoy es 0.0 (modelos gratis) → se muestra solo si > 0.

**Tareas**:
- [ ] T36 `providers/tokens.rs` + tests con fixtures
- [ ] T37 `Tab::Tokens` + canal/hilo de sondeo + `State.tokens`
- [ ] T38 panel 🤖 (cards hoy/7 días/sesiones)
- [ ] T39 verificación en vivo con totales reales + README + commit

Siguiente paso: aprobación (mecanismo de lectura de OpenCode) → T36–T39.

## Fase 7: tiles estilo iPhone en ⚡ (2026-12-09)

**Estado: IMPLEMENTADO y aprobado por el usuario.** 41 tests, clippy 0 avisos, arranque sin errores CSS.

**Petición**: cada opción de ⚡ debe ser un botón grande tipo iOS Control Center: clic = encender/apagar; otro clic (chevron ›) = ver detalles. Que parezca el iPhone, no una lista.

**Diseño**:
- Rejilla 2×2 de tiles en `quick.rs` (GtkGrid, 2 columnas, gap 8):
  - 📶 Wifi: clic = on/off (nmcli) · › = lista de redes para conectar
  - ◉ Bluetooth: clic = on/off (bluetoothctl) · › = dispositivos emparejados
  - 🔊 Volumen: clic = mute/unmute (wpctl) · › = slider + botón mute
  - ☀ Brillo: no tiene on/off → clic = › abre slider (y 🔑 si falta permiso)
- Tile = botón grande (icono 18px + estado pequeño) + botón › al lado, dentro de caja `.tile`. Clase `.tile.on` en azul cuando está encendido.
- Detalle: tarjeta `.card` debajo de la rejilla con ✕ para cerrar. Nuevo campo `State.quick_detail: Option<Detail>` (Wifi/Bt/Sound) para que el refresco de 3 s no pierda el detalle abierto.
- status_row (batería/temporizador/autostart) se queda, compacto, debajo.
- CSS: `.tile`, `.tile-main`, `.tile.on`, `.tile-chev`.

**Alcance**: solo `src/ui/quick.rs`, `src/ui/mod.rs` (campo de State), `src/style.css`. Música y Dev no cambian.

**Exclusiones**: sin providers nuevos, sin crates, sin tocar Cargo.toml, sin cambiar polls/focus guard/canales.

**Criterios**: build/test(41)/clippy limpios; arranque sin errores; clic en tile dispara la acción real; detalle persiste entre refrescos de 3 s.

**Riesgo**: solo visual (propiedades GTK CSS). Verificación final manual del usuario.

**Tareas**:
- [x] T33 `State.quick_detail` + helper tile en quick.rs + CSS `.tile`
- [x] T34 rejilla 2×2 + detalle Wifi/Bt/Volumen/Brillo con ✕
- [x] T35 build/test/clippy + arranque en vivo + commit

Siguiente paso: verificación visual del usuario (T28).

## Fase 6: mejora visual (2026-12-09) — PLAN, pendiente de aprobación

**Estado (2026-12-09): IMPLEMENTADO.** 41 tests, clippy limpio, arranque sin errores CSS.

**Problema**: todo se monta como filas planas en `ui.detail` (spacing 4) con separadores de texto `— título —` → parece una lista, sin jerarquía ni agrupación.

**Objetivo**: dar profundidad y agrupación sin tocar lógica ni añadir crates. Cambio casi todo de CSS + 1 helper.

**Alcance**:
1. `src/ui/mod.rs`: helper `section(titulo) -> GtkBox` — caja vertical con clase `.card` + cabecera `.sec-title`; devuelve el cuerpo para meter filas. Se sustituyen los `— títulos —` por secciones reales.
2. `src/ui/quick.rs`: secciones ⚡ (estado, wifi, bluetooth, volumen, brillo).
3. `src/ui/dev.rs`: secciones </> (repo lista/panel: estado+acciones, ramas, prs, commits, avisos, cuenta, puertos).
4. `src/ui/mod.rs` (`media_tab`, `status_row`): secciones ♪ y fila de estado.
5. `src/style.css`: `.card` (fondo #15161c, radio 14, padding, borde sutil), `.sec-title` (10px, gris, letter-spacing), botones pastilla con hover/focus, `.scale` (trough/highlight/slider), tabbar tipo segmented control, `entry` oscuro, `.detail` spacing 8.

**Exclusiones**: sin cambios en providers/, sin nuevos crates, sin tocar Cargo.toml, sin cambios de comportamiento (polls, focus guard, canales intactos).

**Criterios**: `cargo build`/`test` (41)/`clippy` limpios; app arranca sin ERROR/WARN; filas con Entry/Slider siguen con la guarda de foco.

**Riesgo**: propiedades GTK CSS no soportadas → se ven sin estilo (visual, no funcional). Sin tests de UI: la verificación visual es manual del usuario.

**Tareas**:
- [x] T29 helper `section()` + CSS nuevo (cards, botones, sliders, tabbar, entry)
- [x] T30 secciones en quick.rs
- [x] T31 secciones en dev.rs + media_tab
- [x] T32 build/test/clippy + arranque en vivo + commit

Siguiente paso: verificación visual del usuario (T28 sigue pendiente).

## MWG (Modern Web Guidance) aplicado a T6
- Su CLI `npx search/retrieve` es para web (HTML/CSS/JS en navegador); **no se ejecutó**: esta UI es GTK4, y don-dependencio exige aprobación para `npx`. Se aplicaron sus principios equivalentes: contraste (blanco sobre negro), `prefers-reduced-motion` (media query GTK), texto accesible en labels, CSS sin efectos que bloqueen.

## Correcciones a hechos (2026-12-09, tras primer build)
- Crates reales: `gtk4 = "0.11"` (no 4.12), `gtk4-layer-shell = "0.9"` (1.3 es la lib C), `gtk4-layer-shell` exige `gtk4 ^0.11`.
- pkg-config del paquete del sistema se llama **`gtk4-layer-shell-0`** (no `gtk4-layer-shell`). Ya instalado: `libgtk4-layer-shell-dev 1.3.0-1`.
- `sudo` no funciona sin terminal interactiva desde el agente; el usuario instaló el paquete.
- API de la crate: trait `LayerShell` (`init_layer_shell()`, `set_anchor()`, …), **no hay `WidthMode`** → centrado con margen izquierdo calculado desde el monitor (shortcut anotado en `backend.rs`).
- `GApplication` con `app_id` duplicado redirige a la instancia viva y `connect_activate` no corre: matar instancias huérfanas antes de probar (`pkill -x isla-dinamica`).

## Decisiones
1. Cualquier DE: layer-shell + X11; GNOME Wayland con limitación.
2. Repos: lista manual y carpetas escaneadas, ambos configurables.
3. Detener/matar/pausar/reiniciar/iniciar con recetas recordadas.

## Fase 8: aspecto Dynamic Island de iPhone (2026-12-10) — PLAN, pendiente de aprobación

**Problema**: la píldora ocupa los 360px de ancho con el texto alineado a la izquierda; parece una barra de estado, no la isla del iPhone (píldora negra pequeña y centrada que se expande a una tarjeta redondeada).

**Objetivo**: acercar el aspecto al Dynamic Island sin tocar providers ni lógica: píldora compacta centrada de ~150px, contenido centrado, negro puro, esquinas de píldora; al expandir, tarjeta negra de 360px con radio ~26. Animación de ancho dentro de la ventana fija (no redimensiona la layer surface).

**Alcance**:
1. `src/ui/mod.rs`: la caja `.pill` se centra (halign/valign Center) en reposo y pasa a Fill al expandir; resumen centrado; `H_COLLAPSED` 56→48.
2. `src/style.css`: negro puro + sombra suave, radios tipo iOS, resumen 13px semibold centrado, tabs circulares translúcidas (sin barra azul), tarjetas `#1c1c1e` radio 16, acento iOS `#0a84ff`, sliders y botones circulares. En reposo la `.pill` se centra y se encoge a su texto; al expandir pasa a llenar el ancho (sin animar la layer surface, que parpadea).
3. Sin cambios en `quick.rs`/`dev.rs`/`media`/CSS classes existentes.

**Exclusiones**: sin crates, sin manifiestos, sin providers, sin cambiar polls/foco/canales, sin tocar la pestaña Tokens en curso.

**Criterios**: `cargo build`/`cargo test` (41)/`cargo clippy` limpios; arranque sin WARN/ERROR; reposo = píldora centrada y estrecha; expandido = tarjeta negra redondeada; sin perder foco de Entry/Slider.

**Pruebas**: build/test/clippy + capturas X11 (`GDK_BACKEND=x11` + `import`/`xwd`) de reposo y expandido. Verificación visual final del usuario.

**Riesgo**: propiedades CSS no soportadas por GTK (sombra) → se ve plano, no rompe. Solo visual.

**Tareas**:
- [x] T36 layout compacto centrado + altura 48
- [x] T37 restyling CSS (píldora, tabs, tarjetas, controles)
- [x] T38 build/test/clippy + capturas antes/después

**Estado (2026-12-10)**: implementado. Medido en X11: reposo 360x48 de ventana con píldora negra centrada ~155x32 (texto 13px, radio píldora, sombra); expandido 390x420 por el ancho natural del contenido, radio 26, tabs circulares. `cargo test`: 41 passed, 3 ignored. `cargo clippy --all-targets`: 0 warnings. El árbol tenía trabajo en curso de la pestaña Tokens que no compilaba: para poder verificar se añadieron `pub mod tokens;`, `..Default::default()` en el init de `State`, el brazo `Tab::Tokens => {}` y `#[allow(dead_code)]` en `token_report`; la pestaña sigue sin botón ni UI.

**Siguiente paso**: verificación visual del usuario. Opción para otra fase: altura expandida dinámica (hoy 420 fija y el contenido corto deja hueco abajo); no se hizo porque el usuario no eligió esa opción.

## Fase 9: estética GNOME / Adwaita (2026-12-10) — IMPLEMENTADO

**Petición**: la estética iPhone no gusta; inspirarse en GNOME.

**Dirección**: GNOME Shell Quick Settings + Adwaita dark. Superficie `#1e1e1e` con borde translúcido y sombra de popover, esquinas 12/18, tarjetas `#2d2d2d`, acento GNOME `#3584e4`, rojo `#e01b24`. Tabs = segmented control Adwaita. Tiles = toggles de GNOME con icono simbólico en círculo (azul al encender), no el tile entero azul. Botones planos Adwaita. Sliders/progreso con tirador blanco y acento azul. Títulos de sección sin emojis.

**Iconos**: se sustituyen emojis por iconos simbólicos (Adwaita): `network-wireless-symbolic`, `bluetooth[-disabled]-symbolic`, `audio-volume-{muted,low,medium,high}-symbolic`, `display-brightness-symbolic`; tabs con `preferences-system-symbolic`, `audio-x-generic-symbolic`, `utilities-terminal-symbolic`.

**Altura**: ahora es dinámica como un menú GNOME: se mide el contenido (`detail.measure`), el scroll se ajusta y la ventana crece entre 108 y 420 px. Quick ≈ 319, Media ≈ 124 sin reproducción, Dev con repos llena hasta 420 y hace scroll.

**Archivos**: `src/style.css`, `src/ui/mod.rs`, `src/ui/quick.rs`, `src/ui/dev.rs` (solo strings de títulos). Sin providers, crates ni lógica.

**Verificado**: `cargo test` 41 passed/3 ignored; `cargo clippy --all-targets` 0 warnings; capturas X11 con fondo gris temporal (ya retirado): reposo ~360x48 con píldora centrada, quick 392x319, media 360x124, dev 360x264 (sin repos). Falta verificación visual del usuario.

**Riesgo**: medir el contenido en cada render cuesta poco (sin I/O); si un detalle cambia de alto, la ventana rampa 150 ms. Si el contenido cambia de ancho, la ventana puede superar W=360 (el contenido manda), como antes.

## Fase 10: distribución tipo repo dinamic-island (2026-12-10) — IMPLEMENTADO

**Petición**: copiar la distribución de opciones de github.com/BitBro404/dinamic-island (isla Python/GTK3): cabecera con reloj, música, volumen, fila de tiles redondos, accesos, sección DEV y «Más opciones», con subpáginas y flecha de volver.

**Dirección**: se eliminan las pestañas. La página de inicio (estilo GNOME Shell) lleva:
- cabecera: reloj grande + fecha + batería + temporizador;
- tarjeta de reproducción (solo si hay reproductor);
- fila de volumen (icono de mute + slider + %);
- 4 tiles circulares (Wi-Fi, Bluetooth, Volumen, Brillo): círculo = encender/apagar, «nombre ›» = abrir su página;
- accesos: Música, Sonido, Dev, Tokens;
- sección DEV con contadores: Repos, GitHub, Puertos;
- botón «Más opciones».

Subpáginas con flecha ‹: Wi-Fi (redes), Bluetooth (dispositivos), Sonido y brillo, Música (+ reproductores), Desarrollo (repos/clonar/panel), GitHub (CI/PR por repo, avisos y cuenta), Puertos (procesos y recetas) y Más (batería/temporizador/autostart). Tokens se conecta al WIP existente.

**Altura**: tope 520 px (`H_EXPANDED`) y `EXPANDED_CHROME = 44` (sin barra de pestañas). Inicio mide ~408 px con volumen real; subpáginas crecen con el contenido.

**Iconos**: el tema del sistema es Breeze (`breeze-dark`), que no tiene algunos nombres Adwaita. Se comprobó con `IconTheme::has_icon` y se eligieron nombres presentes: `network-bluetooth-symbolic`, `multimedia-player-symbolic`, `view-list-symbolic`, etc. No cambiar a `bluetooth-symbolic` (sale el icono rojo de «imagen rota»). Reproductor con iconos simbólicos (`media-skip-*-symbolic`).

**Archivos**: `src/ui/mod.rs` (páginas, cabecera, reloj, sondeos por página), `src/ui/home.rs` (nuevo), `src/ui/quick.rs` (tiles y subpáginas), `src/ui/dev.rs` (GitHub y Puertos separados), `src/ui/tokens.rs` (se declara el módulo WIP), `src/style.css`. Sin providers, crates ni lógica de fondo.

**Verificado**: `cargo test` 41 passed/3 ignored; `cargo clippy --all-targets` 0 warnings; capturas X11 en `/tmp/opencode/shots/`: inicio 360x408 con estado real (wifi on, volumen 120 %, brillo 100 %), reposo 360x48, subpáginas sonido 360x175, dev 360x258, github 360x216, puertos 360x143, más 392x145. Menú `Más` supera 360 px por el ancho de sus botones.

**Riesgo**: el refresco de música solo repinta la posición en la página Música (en Inicio se actualiza con cambios) para no reconstruir la página cada segundo. El reloj se actualiza por timeout de 1 s; las capturas X11 pueden mostrar un frame viejo mientras la ventana está tapada.

---

## Fase 11 — Migración de features desde BitBro404/dinamic-island (Python/GTK3)

Estado: IMPLEMENTADO (falta prueba manual del usuario) — pedido explícito del usuario ("migrar la de la repo a rust completa con sus features"). Fecha: 2026-12-10.
Restricción dura: **sin crates nuevos** (Cargo.toml intocable) → todo vía std + comandos del sistema (curl, nmcli, loginctl, wl-paste/xclip, grim/spectacle, pactl) + /proc + zbus existente.

### Ya migrado (esta isla ya lo tiene)
Píldora colapsada con hora+actividad, expandir al hover, música MPRIS, temporizador, batería, notificaciones (flash), volumen/brillo, Wi-Fi, Bluetooth, GitHub (PR/CI/notifs), repos git, servidores locales (puertos+recetas), clima Open-Meteo, tokens Claude Code, autostart, subpáginas con flecha ‹.

### A implementar (bloque A — datos del sistema)
- [x] `providers/sysmon.rs`: CPU% y RAM usada de /proc/stat + /proc/meminfo (poll 2 s); mic/cámara en uso vía `pactl list short sources` RUNNING y `fuser /dev/video0`.
- [x] `providers/downloads.rs`: vigila ~/Downloads (poll 3 s, último archivo por mtime); si es reciente (<60 s) aparece en la píldora `⬇ nombre`.
- [x] `providers/forex.rs`: TRM dólar desde datos.gov.co (Socrata, curl, sin key), poll 1 h.
- [x] Página **Sistema** (CPU/RAM/monitor + mic/cam + TRM) y acceso desde Inicio.
- [x] Icono mic/cam en la píldora cuando están activos.

### Bloque B — portapapeles
- [x] `providers/clipboard.rs`: poll 2 s de `wl-paste -n -t text` (fallback `xclip -o -selection clipboard`); historial en memoria (máx 20), filtro de secretos (sk-, ghp_, password=…); página Portapapeles, clic → copia de nuevo.

### Bloque C — acciones y funciones (sin UI nueva grande)
- [x] Página **Acciones** (dentro de Más): captura (grim+slurp → spectacle → maim → scrot, el primero disponible), grabar pantalla (wf-recorder → ffmpeg x11grab), bloquear (loginctl lock-session), apagar pantalla (loginctl + xset dpms), cerrar sesión (loginctl terminate-session), modo avión (nmcli radio all off/on).
- [x] **Pomodoro**: fases work/25, short/5, long/15 en la página del temporizador (Más); reutiliza timer_end.
- [x] **Funciones**: switches que escriben `modules_active` en config y activan/desactivan sondeos (clima, tokens, descargas, portapapeles).
- [x] **24h/12h**: `hour24 = true` en config; reloj y píldora respetan el formato.

### Bloque D — burbujas y avisos visuales
- [x] Burbuja derecha junto a la píldora: primer dispositivo BT conectado (nombre corto); clic → página Bt. Burbuja izquierda: `+N` si hay >1 actividad (música+timer+descarga+mic…); clic → lista.
- [x] Punto azul en la píldora cuando hay PR nueva o commits por bajar (gh/repos ya lo dan).

### Excluido (requiere aprobación aparte / nuevos crates)
- Presencia con cámara (OpenCV): fuera sin crate nuevo o script externo.
- Arrastrar la píldora a otros bordes (dock drag): fuera de esta fase.
- Extensión GNOME provisional, multi-monitor avanzado.

### Criterios de aceptación
- `cargo build`, `cargo test`, `cargo clippy` limpios.
- La píldora en reposo muestra hora siempre; mic/cam/⬇ cuando aplican; punto azul con PRs pendientes.
- Cada página nueva navega con ‹ y vuelve a Inicio.

### Estado y handoff (2026-12-10)
- **Hecho**: bloques A–D. Nuevos `src/ui/misc.rs` (páginas) y `src/providers/actions.rs`. `activities()` en `ui/mod.rs` es la fuente única de píldora, burbuja +N y página Tareas.
- **Verificado**: `cargo test` 58 passed/3 ignored, clippy y build limpios; capturas X11 de las páginas nuevas.
- **Sin probar**: acciones reales (captura, grabar, bloquear, apagar pantalla, cerrar sesión, modo avión), clic en burbujas, layer-shell KDE, escritura de config desde Funciones.
- **Límites**: KWin sin `spectacle` no captura; `wf-recorder` pide wlr-screencopy (KWin no lo tiene). `module_on`: la marca `funciones` en `modules_active` significa "el usuario ya eligió".
- **Cambio de sondeo**: ajustes rápidos sondea cada 60 s en reposo (antes 0) para la burbuja BT.
- **Siguiente paso**: prueba manual del usuario → commit si lo pide.

## Fase 12 — Réplica exacta de dinamic-island en Rust (2026-12-10) — APROBADA, EN EJECUCIÓN (rama replica-gtk3, sin commit ni push nuevos)

**Petición**: misma estética, botones, pantallas y funciones que el original; solo cambia el lenguaje. Sustituye el aspecto GNOME/Adwaita (fases 9–11).

**Hechos**
- Original: `~/apps/dinamic-island/isla_dinamica` (GTK3/Python, idéntico al instalado en `~/.local/share/isla-dinamica`). 27 páginas, 17 funciones activables.
- Nuestra isla es GTK4 y solo cubre parte. Faltan o difieren: píldora negra de 34 px con resorte y arrastre a los bordes, tarjetas de aviso, 10 tiles, 8 accesos, DEV con 4 botones, y las páginas usb, projects, ms, record, notifs, network, presence, power, reminders, servers, ghacct/ghproj/ghrepo/ghpr.
- `~/Documentos/dinamic-island` tiene un port Rust GTK3 sin terminar: servicios, estados y dibujo de píldora portados; panel solo Inicio de lectura. **Compila hoy** (probado en copia).

**Propuesta**: base GTK3 = copiar ese port a este repo, y construir las 27 páginas widget a widget desde el Python. Mismo toolkit → mismo CSS y mismo Cairo, sin traducir. Lo actual queda en git.
- Dependencias: salen gtk4, gtk4-layer-shell, zbus, x11rb, toml, dirs, nix; entran gtk 0.18, gtk-layer-shell 0.8, serde_json, ureq 2 y opencv 0.102 (solo Presencia).
- Coste: gtk-rs GTK3 ya no recibe mantenimiento. Alternativa: seguir en GTK4 (hay que traducir CSS/layout; parecido, no idéntico).

**Tareas**
- [x] R0 commit/rama de lo actual (pedir permiso); traer el port; capturas de referencia del Python por página
- [x] R1 píldora, burbujas, tarjetas, animación, arrastre
- [x] R2 Inicio completo + Más + MPRIS/audio/radios/modos
- [x] R3 wifi, bt, usb, timer, pomo, power, notifs, clip, weather, tasks
- [ ] R4 system, network, downloads, reminders, fx, record, ms
- [ ] R5 github, ghacct, ghproj, ghrepo, ghpr, projects, servers
- [ ] R6 presence (OpenCV)

**Aceptación**: por página, captura Rust vs. Python lado a lado con los mismos textos, iconos, tamaños y colores; cada botón hace lo mismo; build/test/clippy limpios.
**Extras propios** que el original no tiene (Tokens, recetas de procesos): fuera salvo que el usuario los pida.

---

# Paridad con upstream BitBro404/dinamic-island (rama replica-gtk3)

Estado: EN EJECUCIÓN — aprobado por el usuario (fases, empezar Servidores). Fecha: 2026-12-10.

## Objetivo
Reproducir en Rust/GTK3 el comportamiento del original Python/GTK3 (commit `a7be15b`), página por página.

## Fases
- [x] Fase 0 (hecha): arreglar build y borrar huérfanos (`488f6a9`).
- [x] Fase 1: Servidores (`servers.py` + `pages/servers.py`) — hecha, pendiente de prueba visual del usuario.
- [x] Fase 2: Proyectos (`gitwatch.py` + `pages/projects.py`) — hecha, pendiente de prueba visual del usuario.
- [x] Fase 3a+3b: GitHub + cuentas gh + despliegues + paridad GitHub Desktop + multi-cuenta — implementada, pendiente verificación visual del usuario.
  *(el usuario amplió: «todo lo que haría GitHub Desktop» + multicuenta; fusiona 3a/3b)*

- [ ] Fase 4: Presencia + rostro + bloqueo (`presence.py`, `identity.py`, `lockguard.py`).
- [ ] Extra: capa `platform/` y `--doctor` (solo si el usuario lo pide).

## Fase 1 — Servidores (alcance)
- Servicio nuevo `src/services/servers.rs`: escaneo `ss -ltnpH`, grupos Docker (`docker ps`), detección de
  framework, recordar/relanzar comandos (config `servers_recent`), detener/reiniciar, avisos en la píldora.
- Página `src/pages/servers.rs`: lista corriendo/detenidos, abrir, detener/reiniciar con confirmación,
  escaneo manual con aviso.
- Integración: `services/mod.rs`, `core.rs` (campo, arranque, `ev_server`), `pages/mod.rs`
  (quitar stub), `pages/more.rs` (interruptor activo).
- Exclusiones: nada de plataforma/doctor, ni cambios de dependencias.

## Fase 2 — Proyectos (alcance)
- Servicio nuevo `src/services/gitwatch.rs`: busca repos (hasta 4 niveles, salta `node_modules`, `target`…),
  lee `git status --porcelain=v2 --branch` (rama, upstream, ahead/behind, staged, modificados, sin seguimiento,
  conflictos), stashes y último commit; carpetas vigiladas (`git_folders`) y desconectados (`git_ignored`);
  refresco cada 60 s y `git fetch` cada 5 min solo con remotos de red y entorno seguro
  (`core.fsmonitor=false`, `core.hooksPath=/dev/null`, protocolo ext/file desactivado); avisos al quedar
  atrás y al llevar 15 min con commits sin subir.
- Página `src/pages/projects.rs`: lista de repos con resumen y último commit, abrir carpeta/editor,
  desconectar con confirmación, carpetas con su número de repos, reconectar, agregar carpeta (entrada o
  selector).
- Integración: `services/mod.rs`, `core.rs` (campo, arranque, `alert`/`ev_git`), `pages/mod.rs`,
  `pages/more.rs` (interruptor activo), `main.rs`.
- Exclusiones: operaciones git de la página GitHub (ramas, merge, stash, PR) quedan para la fase 3.

## Fase 3 (ampliada por el usuario): GitHub + multicuenta + paridad GitHub Desktop (alcance)
- `src/services/ghaccounts.rs`: `gh auth status` con TODAS las cuentas con sesión en `github.com`; token por
  cuenta vía `gh auth token` (env `GH_TOKEN`, nunca en argv); cuenta elegida (`github_account`, si sigue con
  sesión; si no, la activa de `gh`); `parse_status` test; cambio de cuenta sin tocar la cuenta activa de la
  terminal (el upstream original usa `pkexec`, aquí no hace falta contraseña); proyectos por cuenta
  (`account_folders` por login).
- `src/services/github.rs`: por cuenta (`GitHub` por login; `GH_TOKEN` por llamada); `gh api graphql` para
  acceso/permisos por repo (viewerPermission, mergeCommitAllowed/squash/rebase), PR pedidas, PR en tus repos,
  tus PR abiertas y fusionadas (7 días); `gh api notifications`; avisos new_pr/review/merged/ci/decision e
  inbox/inbox_summary; `merge_flag`; `ci_state`; `describe`; `pr_detail` (`gh pr view`, PR_VIEW) y `pr_action`
  approve/changes/merge/close; `html_url`; `inbox_item`. Tests.
- `src/services/deploys.rs`: despliegues de repos con actividad (3 semanas) vía GraphQL; en curso/recientes,
  `STUCK_AFTER` 45 min, evento start/done; `deploy_url` (URL segura); `reset` por cuenta; `active`/`recent`.
- `src/services/gitwatch.rs` (ampliación): remoto/slug (`github_slug`, `network_remote`), `mine`, ahead/behind
  + incoming/outgoing, stash list/pop/drop (con sha check) + stash_pop/stash_drop, merge en curso + archivos en
  conflicto + merge_from, ramas locales/remotas + `default_branch`, `pr_check`/`compare_url`, switch/create/
  merge/merge_abort/merge_finish + rename/delete + revert + checkout_commit + cherry_pick; pull (ff-only) +
  push + publicar rama (`push -u origin`); pull/push con token de la cuenta para repos propios; carpetas por
  cuenta; `syncing`.
  *GitHub Desktop:* `work_changes` (porcelain v2 -z: staged/unstaged/untracked/conflicted/renamed/deleted +
  orig), `file_diff` (work/staged/head, untracked, conflict, cap), `stage`, `unstage`, `discard`
  (`git restore`, `git clean -fd`, conflicted no), `commit` (título + descripción, GPG), `history_head`,
  `commit_files`, `commit_diff`, `clone_repo` (`gh repo clone`, URL/owner-repo/ssh + dest + GH_TOKEN),
  `create_repo` (`git init`, opcional `gh repo create --private --source --remote`, publish), `add_folder`
  (añadir repo local), `checkout_pr` (`gh pr checkout`, limpio).
- `src/services/terminal.rs`: Claude/OpenCode/VS Code para resolver conflictos; `terminal_argv` (xfce4/gnome/
  kgx/konsole/mate/tilix/kitty/alacritty/foot + x-terminal-emulator + shlex quoting); `resolver_command`;
  `conflict_prompt`; `launch` (sesión nueva, sin shell si hay terminal conocida); tests.
- `src/pages/github.rs`: subpáginas `github`, `ghacct`, `ghproj`, `ghrepo`, `ghpr`, `ghchanges`, `ghhistory`,
  `ghclone`; PR secciones; sync; stash; conflictos; deploys; cuentas; proyectos; rename/delete rama; repo
  cambios stage/unstage/discard + diff + commit (+poner todo); historial con diff de commit + revert/checkout/
  cherry-pick; clonar/añadir/crear repo; confirmaciones; mensajes.
- Integración: `services/mod.rs`, `core.rs` (`gh_accounts`, servicio por cuenta, `deploys`, `open_github`,
  `ev_github`, `ev_github_inbox`, `ev_deploy`, `git_token`, `git_changed`, `switch_github_account`, `github()`,
  features `github`/`deploys`), `pages/mod.rs`, `pages/more.rs`, `util.rs` (`exec`, `exec_in`, `iso_ts`,
  `today_count_opt`, `spawn_main`, `idle_once`, `GITHUB_APP`), página `github` en `shots`.
- `Cargo.toml` sin cambios (todo por CLI `git`/`gh`, sin crates nuevos).
- Exclusiones (no implementadas): `dev.mark/seen`, `platform/doctor`, hooks/runners de CI, PR reviews inline
  diferenciales, squash/rebase merge (flag squash/merge/rebase por repo sí), stash staged/untracked por
  separado, rename remoto de rama, borrado remoto, cherry-pick múltiple, historial por ruta, blame,
  amend/undo, submódulos, LFS, worktrees, shelve. `pkexec` no usado.
- Verificación: `cargo test` 54; smoke temp repos (work_changes, commit/discard/revert/rename/delete,
  history/diff); screenshots debug `github`, `ghacct`, `ghclone`, `ghrepo`, `ghchanges`, `ghhistory`, `ghpr`,
  `ghproj`; cuentas reales `gh auth status` con WM-LuisP + BitBro404; app relanzada. Verificación visual y
  funcional final: usuario. No committed aún.

## Criterios de aceptación
- `cargo build --release` sin errores ni warnings.
- `cargo test` pasa (parsers puros con fixtures).
- Con la función activa, `python3 -m http.server 8000` aparece en ≤5 s; detener con doble clic emite
  «Detenido»; relanzar desde la lista vuelve a levantarlo.
- Con la función apagada, la lista se vacía y no se escanea.
- Docker (si existe) se agrupa por proyecto de compose y no duplica puertos.
- Proyectos: un repo real con cambios muestra «N cambios» y el último commit; agregar su carpeta lo lista;
  desconectar lo quita y deja el botón «Volver a conectar»; con la función apagada no se escanea ni se hace fetch.

## Verificación
`cargo test` y `cargo build --release`; prueba manual del usuario.

## Riesgos / notas
- Tics de reloj y páginas de memoria se asumen 100 Hz / 4 KiB (`shortcut:` en el código).
- Las señales se envían con `/bin/kill` (sin añadir `libc` a `Cargo.toml`).
