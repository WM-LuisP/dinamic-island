# Mapa de dependencias — dinamic-island (rama budgie)

Generado con sustituto de Graphify (no disponible): `git ls-files` + `rg "^use "`.
Fecha: 2026-12-10. Alcance: `src/**/*.rs`. Relaciones marcadas `[import]` (comprobadas) o `[inferida]`.

## Módulo → depende de

- `src/main.rs` → `src/core::Core` [import]
- `src/core.rs` → `src/services::{tokens, presence, ...}`, `src/config::Config`, `src/ui::*`, `src/window::Win` [import]
- `src/services/tokens.rs` → `src/core::core`, `src/util::{every, wall}`, `gtk::glib`, `serde_json`, `std::process::Command` (python3 sqlite3) [import]
- `src/pages/tokens.rs` → `src/core::core`, `src/services::tokens::{DayTotals, Session, TokenReport}`, `src/ui::w::*`, `src/window::Win`, `gtk` [import]
- `src/services/presence.rs` → `opencv`, `std::fs` (escaneo /proc), `chrono` (vía util) [import]
- `src/pages/presence.rs` → `src/core::core`, `src/services::presence::{Presence, PresenceMode, PresenceState}` [import]
- `src/config.rs` → `serde_json`, `gtk::glib` [import]
- `src/pages/*` → `src/core::core`, `src/ui::w::*`, `src/window::Win` [import]
- `src/ui/w.rs` → `gtk` [import]
- `src/services/mod.rs` → todos los `src/services/*.rs` [import]

## Puntos de entrada
- `src/main.rs` → `Core::start(app, layer, wayland)`
- `Core::start` arranca `presence.start()` y `tokens.start()`

## Dependencias de manifiesto (Cargo.toml)
- `gtk 0.18.2` (v3_24), `gtk-layer-shell 0.8.2` (v0_6), `serde_json 1` (preserve_order), `ureq 2` (tls, gzip), `opencv 0.102` (highgui, imgproc, objdetect, videoio)

## Nodos críticos (más referenciados)
- `src/core.rs` — núcleo, expone todo a la UI
- `src/services/tokens.rs` — reporte de tokens por fuente
- `src/pages/tokens.rs` — UI de tokens
- `src/services/presence.rs` — lógica de presencia
- `src/pages/presence.rs` — UI de presencia

## Exclusiones / incertidumbres
- No hay `AGENTS.md` ni `CLASE.md` en el repo.
- No hay lockfile (`Cargo.lock` no rastreado o no presente en git ls-files).
- Las cuotas semanales/diarias y horas de restauración de cada proveedor aún no existen en código: son nueva funcionalidad solicitada.
- Graphify, rtk, caveman, mwg, ponytail no instalados; se usan sus sustitutos (ver herramientas.md).