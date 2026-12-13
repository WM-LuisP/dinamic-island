# Plan — Cuotas de tokens por proveedor con barras de progreso

## Objetivo
Agregar al servicio y UI de tokens: barras de progreso por proveedor (claude, codex, opencode, vscode), cuánto de la cuota diaria/semanal se ha gastado, cuánto falta, hora de restauración de cada cuota, y sugerencia de cambio al proveedor con más tokens disponibles cuando se alcance el 80–90% de una cuota.

## Alcance y exclusiones
- **Incluye:** config (`quotas` por proveedor: daily, weekly, reset_hour), servicio de tokens (cálculo de gastado/falta/restauración/umbral 80-90%/sugerencia), UI (barras de progreso por proveedor, texto de cuota, sugerencia de cambio).
- **Excluye:** lectura real de cuotas desde APIs de proveedores (las cuotas se configuran manualmente en config.json), presencia, otras páginas.

## Hechos comprobados
- Rama `budgie`, árbol limpio, commit `716e1e8`. Build y 60 tests pasan.
- `src/services/tokens.rs` ya tiene `DayTotals` con `claude/codex/opencode` y `Session.source`.
- `src/pages/tokens.rs` ya muestra tarjetas hoy, últimos 7 días y sesiones recientes.
- `src/config.rs` ya tiene `presence` como ejemplo de sub-objeto anidado en config.json.
- No hay `AGENTS.md`/`CLAUDE.md`. No hay `Cargo.lock` rastreado.

## Riesgos
- `chrono_hack_today()` es una aproximación de fecha. No afecta el nuevo cálculo salvo agrupamiento por día.
- Las cuotas y horas de restauración son configurables por el usuario; no se leen de APIs externas.
- El proveedor "vscode" no existe aún en `source`; se tratará como proveedor separado según config.

## Archivos y módulos
- `src/config.rs` — agregar `quotas` por proveedor (daily, weekly, reset_hour).
- `src/services/tokens.rs` — agregar `ProviderQuota` y métodos de cálculo, umbral 80-90%.
- `src/core.rs` — exponer métodos de cuota a la UI si es necesario.
- `src/pages/tokens.rs` — barras de progreso por proveedor, texto de cuota faltante, hora de restauración, sugerencia de cambio.

## Criterios de aceptación
1. `cargo build` sin errores nuevos.
2. `cargo test` — todos pasan (incluir tests nuevos de cuota).
3. UI muestra una barra de progreso por proveedor con % gastado de la cuota diaria.
4. Se muestra cuánto falta para el tope diario y semanal.
5. Se muestra la hora de restauración de cada cuota.
6. Cuando un proveedor está entre 80% y 90% de su cuota, se sugiere cambiar al proveedor con más tokens disponibles.
7. Commit en rama `budgie`.

## Estrategia de pruebas
- Test unitario en `src/services/tokens.rs` para cálculo de cuota diaria/semanal y umbral 80-90%.
- Test unitario para hora de restauración.
- Build + suite completa de 60+ tests.

## Tareas atómicas
- [ ] 1. Agregar `quotas` a config.rs (cuotas diaria/semanal + reset_hour por proveedor)
- [ ] 2. Agregar cálculo de cuota y sugerencia de cambio en tokens.rs
- [ ] 3. Agregar tests unitarios de cuota en tokens.rs
- [ ] 4. Actualizar UI en pages/tokens.rs con barras de progreso y sugerencia
- [ ] 5. Exponer métodos en core.rs si la UI los necesita
- [ ] 6. cargo build + cargo test
- [ ] 7. Commit en budgie

## Siguiente paso
Esperar aprobación del plan antes de implementar la tarea 1.

---
**Herramientas:** graphify ✗ (sustituto: `rg`+`git ls-files`, ver DEPENDENCY_MAP.md) · rtk ✗ (salida filtrada) · caveman ✗ (estilo breve manual) · mwg ✗ (no aplica, app Rust/GTK) · ponytail ✗ (cambio mínimo manual).