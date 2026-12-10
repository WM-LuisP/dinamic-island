# Handoff — Fase 3 (GitHub + multicuenta + GitHub Desktop)

## Objetivo
Portar fase 3 de `/tmp/opencode/dinamic-island-ref` (`github`, `ghaccounts`, `deploys`, `gitwatch`, `terminal`,
`pages/github`) a Rust/GTK3. El usuario amplió alcance: **todo lo que haría GitHub Desktop + soporte
multicuenta**. Condiciones: no tocar `Cargo.toml`, sin crates nuevos, todo por `git`/`gh`, mínimo, `.ai/` sin
commit, rama `replica-gtk3`.

## Estado
Fase 3 implementada; `cargo build` + `cargo test` (54) + smoke en repos temporales verdes; screenshots de
`github`, `ghacct`, `ghclone`, `ghrepo`, `ghchanges`, `ghhistory`, `ghpr`, `ghproj` sin panics; app rebuild y
relanzada. **No committed.** Verificación visual + funcional del usuario pendiente. Dos cuentas reales:
`WM-LuisP` (activa en terminal), `BitBro404`; herramientas `gh`, `git`, `pkexec`, `claude`, `opencode`, `code`.

## Decisiones
- Cambio de cuenta sin `pkexec`; per-call `GH_TOKEN`. `access[slug]=Some(push)`, `None`, ausente.
- `idle_once`, `spawn_main`, `exec`, `exec_in`, `iso_ts`, `today_count_opt` en `util`. `GitWatch::worker`,
  `clone_repo`, `create_repo`, `checkout_pr`, ops `rename`, `delete`, `revert`, `checkout_commit`,
  `cherry_pick`, push publica con `-u`. `work_changes`, `file_diff`, `stage`, `unstage`, `discard`, `commit`,
  `history_head`, `commit_files`, `commit_diff`. `history` llamado `history_head`.
- Páginas `ghchanges`, `ghhistory`, `ghclone`. Confirm `merge_repo`, `merge_abort`, `drop:{sha}`,
  `delete:{branch}`, `proj:`, `merge`, `close`, `approve`, `changes`, `discard`. `rename` diálogo modal.

## Archivos
- Nuevos: `src/services/{ghaccounts,github,deploys,terminal}.rs`, `src/pages/github.rs`.
- Tocados: `src/services/gitwatch.rs`, `src/services/mod.rs`, `src/core.rs`, `src/util.rs`, `src/pages/mod.rs`,
  `src/pages/more.rs`, `src/main.rs`, `.ai/plan.md`.
- No tocado: `Cargo.toml`, `Cargo.lock`, `.gitignore`, fase Presencia.

## Verificaciones reales
- `cargo test` → 54 passed. `cargo build` OK. `cargo clippy` sólo lints no bloqueantes + `fx.rs`
  preexistente; `deprecated MainContext::channel`. `work_changes`, `commit/discard/revert/rename/delete`,
  `history/diff`, `stage`, `checkout` probados en repo temporal. `gh auth token --user X`. `gh api graphql`
  query válida. Screenshots `/tmp/opencode/shots*/`. `git status` sólo cambios fase 3 + `.ai/` untracked.

## Bloqueos
Ninguno. App relanzada pid ver app. `Gtk::Dialog::destroy` unsafe usado. `Gtk::TextView::buffer` Option en
GTK3. `every(30000)` Deploys tick. `GitWatch::apply`→`core().git_changed`. `GhAccounts` `RefCell`/`Cell`.

## No repetir
No reintentar `idle_add_local_once` desde hilo. No `glib::idle_add_once` con `Rc`. No `GitWatch::history`
(es `history_head`). No `Changes` type (es `Change`). No `clone_source` (es `clone_blocking`). No `run_op`
kind `stage/commit`. Cambios renombrar usa `rename`, no `rename_current`. `render_clone`. `render_pr`. Tests:
`cargo test`. `repo_changes`. 

## Siguiente
1. Usuario verifica app: ambas cuentas, repo con cambios, commit, stage, discard, rama rename/delete, merge,
   stash, PR, clonar, crear, historial, deploys; `gh auth login` cuenta nueva. Fase 3 commit por usuario /
   tras validación. Fase 4 Presencia + rostro + bloqueo.

## Faltó (skipped / not checked)
- Verificación visual real del usuario; screenshots no revisados por agente.
- GitHub Desktop restante (ver Exclusiones en plan): amend/undo, squash/rebase, cherry-pick múltiple, rebase,
  stash parcial, rename remoto, clonar elegir cuenta, repo-level account binding, etc. 
- `render` reconstrucción puede resetear combos si hay `core().changed` durante selección; confirmar.
- Fase 4 pendiente. `rtk`/graphify checkpoint histórico no repetido.
