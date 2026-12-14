//! Supervisión de consumo de tokens: Claude Code y OpenCode.
//! Lee ~/.claude/projects/**/*.jsonl y ~/.local/share/opencode/opencode.db (vía python3 -m sqlite3).
//! Sin crates nuevos: todo vía std + comandos del sistema.

use crate::core::core;
use crate::util::{every, wall};
use gtk::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Totales de un día por fuente.
#[derive(Clone, Default, Debug)]
pub struct DayTotals {
    pub sessions: usize,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
    pub cost: f64,
    pub claude: u64,
    pub codex: u64,
    pub opencode: u64,
}

/// Estado de cuota de un proveedor.
#[derive(Clone, Debug)]
pub struct ProviderQuota {
    pub provider: String,
    pub daily_spent: u64,
    pub daily_limit: u64,
    pub weekly_spent: u64,
    pub weekly_limit: u64,
    pub reset_daily: String,
    pub reset_weekly: String,
    pub daily_pct: f64,
    pub weekly_pct: f64,
    pub suggest_switch: bool,
    pub best_alternative: Option<String>,
}

/// Una sesión individual.
#[derive(Clone, Debug)]
pub struct Session {
    pub title: String,
    pub model: String,
    pub source: String, // "claude", "codex", "opencode"
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
    pub cost: f64,
    pub updated: f64,
}

/// Totales agregados por agente/modelo (sin truncar).
#[derive(Clone, Default, Debug)]
pub struct AgentTotals {
    pub name: String,
    pub source: String,
    pub sessions: usize,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
    pub cost: f64,
}

/// Informe combinado de tokens.
#[derive(Clone, Default, Debug)]
pub struct TokenReport {
    pub by_day: BTreeMap<String, DayTotals>,
    pub sessions: Vec<Session>,
    /// Agregado por agente/modelo calculado antes de truncar sesiones.
    pub by_agent: Vec<AgentTotals>,
    pub claude_error: Option<String>,
    pub opencode_error: Option<String>,
}

impl TokenReport {
    pub fn total_input(&self) -> u64 {
        self.by_day.values().map(|d| d.input).sum()
    }
    pub fn total_output(&self) -> u64 {
        self.by_day.values().map(|d| d.output).sum()
    }
    pub fn total_cost(&self) -> f64 {
        self.by_day.values().map(|d| d.cost).sum()
    }
}

/// Servicio de tokens: sondea periódicamente y combina Claude + OpenCode.
#[derive(Default)]
pub struct Tokens {
    pub report: RefCell<TokenReport>,
    pub loading: Cell<bool>,
}

impl Tokens {
    pub fn start(&'static self) {
        self.refresh();
        every(60_000, || self.refresh()); // solo con pestaña visible (se controla desde la página)
    }

    pub fn refresh(&'static self) {
        if self.loading.replace(true) {
            return;
        }
        core().changed("tokens");
        std::thread::spawn(move || {
            let r = Self::report();
            glib::idle_add_once(move || core().tokens.done(r));
        });
    }

    fn done(&'static self, r: TokenReport) {
        self.loading.set(false);
        *self.report.borrow_mut() = r;
        core().changed("tokens");
    }

    /// Construye el informe completo: Claude + OpenCode.
    fn report() -> TokenReport {
        let mut report = TokenReport::default();

        // Claude Code: camina los JSONL
        if let Ok(claude) = Self::claude_report() {
            Self::merge_days(&mut report.by_day, &claude.by_day);
            report.sessions.extend(claude.sessions);
            report.claude_error = None;
        } else {
            report.claude_error = Some("No se pudo leer ~/.claude/projects".into());
        }

        // OpenCode: subprocess python3 -c sobre opencode.db
        if let Ok(opencode) = Self::opencode_report() {
            Self::merge_days(&mut report.by_day, &opencode.by_day);
            report.sessions.extend(opencode.sessions);
            report.opencode_error = None;
        } else {
            report.opencode_error = Some("No se pudo leer ~/.local/share/opencode/opencode.db".into());
        }

        // Agregado por agente/modelo (antes de truncar) para que la UI muestre "cada uno".
        let mut agg: BTreeMap<String, AgentTotals> = BTreeMap::new();
        for s in &report.sessions {
            let key = if !s.model.is_empty() { format!("{}|{}", s.source, s.model) } else { format!("{}|{}", s.source, s.source) };
            let a = agg.entry(key).or_insert_with(|| AgentTotals {
                name: if !s.model.is_empty() { s.model.clone() } else { s.source.clone() },
                source: s.source.clone(),
                ..Default::default()
            });
            a.sessions += 1;
            a.input += s.input;
            a.output += s.output;
            a.cache_read += s.cache_read;
            a.cache_write += s.cache_write;
            a.reasoning += s.reasoning;
            a.cost += s.cost;
        }
        let mut by_agent: Vec<AgentTotals> = agg.into_values().collect();
        by_agent.sort_by(|a, b| (b.input + b.output + b.cache_read + b.cache_write)
            .cmp(&(a.input + a.output + a.cache_read + a.cache_write)));
        report.by_agent = by_agent;

        // Ordenar sesiones por updated descendente, top 10
        report.sessions.sort_by(|a, b| b.updated.partial_cmp(&a.updated).unwrap_or(std::cmp::Ordering::Equal));
        report.sessions.truncate(10);

        report
    }

    /// Fusiona los totales de un mapa de días en otro.
    fn merge_days(dst: &mut BTreeMap<String, DayTotals>, src: &BTreeMap<String, DayTotals>) {
        for (day, t) in src {
            dst.entry(day.clone()).or_default().sessions += t.sessions;
            dst.entry(day.clone()).or_default().input += t.input;
            dst.entry(day.clone()).or_default().output += t.output;
            dst.entry(day.clone()).or_default().cache_read += t.cache_read;
            dst.entry(day.clone()).or_default().cache_write += t.cache_write;
            dst.entry(day.clone()).or_default().reasoning += t.reasoning;
            dst.entry(day.clone()).or_default().cost += t.cost;
            dst.entry(day.clone()).or_default().claude += t.claude;
            dst.entry(day.clone()).or_default().codex += t.codex;
            dst.entry(day.clone()).or_default().opencode += t.opencode;
        }
    }

    /// Calcula el estado de cuota de cada proveedor a partir del informe y la config.
    pub fn provider_quotas(r: &TokenReport, cfg: &crate::config::Config) -> Vec<ProviderQuota> {
        let providers = ["claude", "codex", "opencode", "vscode"];
        let mut out: Vec<ProviderQuota> = Vec::new();

        let today = today_ymd();
        let week_start_opt = Self::week_start(&today);

        // Gastado por proveedor hoy y esta semana (suma input+output por fuente).
        let mut daily_spent: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        let mut weekly_spent: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for (day, d) in &r.by_day {
            let key = day.as_str();
            let is_today = key == today;
            let is_week = week_start_opt.as_ref().map_or(false, |ws| {
                let ws: &str = ws.as_str();
                key >= ws && key <= today.as_str()
            });
            for p in providers {
                let spent = match p {
                    "claude" => d.claude,
                    "codex" => d.codex,
                    "opencode" => d.opencode,
                    _ => 0,
                };
                if spent == 0 { continue; }
                if is_today { *daily_spent.entry(p.to_string()).or_default() += spent; }
                if is_week { *weekly_spent.entry(p.to_string()).or_default() += spent; }
            }
        }

        // Mejor alternativa: proveedor con más espacio diario restante.
        let mut best: Option<(String, f64)> = None;
        for p in providers {
            let limit = Self::quota_limit(cfg, p, "daily").unwrap_or(0);
            let spent = daily_spent.get(p).copied().unwrap_or(0);
            let remaining = limit.saturating_sub(spent);
            let pct = if limit > 0 { spent as f64 / limit as f64 * 100.0 } else { 0.0 };
            if pct < 80.0 {
                let score = remaining as f64;
                match best {
                    None => best = Some((p.to_string(), score)),
                    Some((_, s)) if score > s => best = Some((p.to_string(), score)),
                    _ => {}
                }
            }
        }

        for p in providers {
            let daily_limit = Self::quota_limit(cfg, p, "daily").unwrap_or(0);
            let weekly_limit = Self::quota_limit(cfg, p, "weekly").unwrap_or(0);
            let spent_d = daily_spent.get(p).copied().unwrap_or(0);
            let spent_w = weekly_spent.get(p).copied().unwrap_or(0);
            let daily_pct = if daily_limit > 0 { spent_d as f64 / daily_limit as f64 * 100.0 } else { 0.0 };
            let weekly_pct = if weekly_limit > 0 { spent_w as f64 / weekly_limit as f64 * 100.0 } else { 0.0 };
            let suggest_switch = daily_pct >= 80.0 && daily_pct <= 90.0;
            let reset_daily = Self::quota_reset(cfg, p, "reset_daily").unwrap_or_else(|| "00:00".into());
            let reset_weekly = Self::quota_reset(cfg, p, "reset_weekly").unwrap_or_else(|| "00:00".into());

            out.push(ProviderQuota {
                provider: p.to_string(),
                daily_spent: spent_d,
                daily_limit,
                weekly_spent: spent_w,
                weekly_limit,
                reset_daily,
                reset_weekly,
                daily_pct,
                weekly_pct,
                suggest_switch,
                best_alternative: if suggest_switch { best.clone().map(|(n, _)| n) } else { None },
            });
        }

        out
    }

    /// Lee el límite de cuota (daily/weekly) de config para un proveedor.
    fn quota_limit(cfg: &crate::config::Config, provider: &str, kind: &str) -> Option<u64> {
        cfg.data.get("quotas")?
            .get(provider)?
            .get(kind)?
            .as_u64()
    }

    /// Lee la hora de restauración de config para un proveedor.
    fn quota_reset(cfg: &crate::config::Config, provider: &str, kind: &str) -> Option<String> {
        cfg.data.get("quotas")?
            .get(provider)?
            .get(kind)?
            .as_str()
            .map(|s| s.to_string())
    }

    /// Lunes de la semana que contiene `today` (YYYY-MM-DD).
    fn week_start(today: &str) -> Option<String> {
        let parts: Vec<i64> = today.split('-').filter_map(|s| s.parse().ok()).collect();
        if parts.len() != 3 { return None; }
        let (y, m, d) = (parts[0], parts[1], parts[2]);
        let days = days_from_civil(y, m, d);
        let dow = (days + 3).rem_euclid(7); // 0=Mon..6=Sun
        Some(civil_from_days(days - dow))
    }

    /// Lee los JSONL de Claude Code y acumula por día y sesión.
    fn claude_report() -> Result<TokenReport, String> {
        let home = std::env::var("HOME").map_err(|_| "sin HOME")?;
        let projects = format!("{home}/.claude/projects");
        if !Path::new(&projects).is_dir() {
            return Err("directorio ~/.claude/projects no existe".into());
        }

        let mut by_day: BTreeMap<String, DayTotals> = BTreeMap::new();
        let mut sessions: Vec<Session> = Vec::new();

        Self::walk_jsonl(&projects, &mut |path| {
            let content = fs::read_to_string(path).unwrap_or_default();
            let session_title = claude_title(&content, path);
            let mut session_model = String::new();
            let mut session_input = 0u64;
            let mut session_output = 0u64;
            let mut session_cache_read = 0u64;
            let mut session_cache_write = 0u64;
            let mut session_reasoning = 0u64;
            let mut session_cost = 0.0;
            let mut session_updated = 0.0;
            let mut session_days: BTreeMap<String, DayTotals> = BTreeMap::new();

            for line in content.lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                // Los logs reales de Claude guardan usage en message.usage (type=assistant).
                let usage = if !v["message"]["usage"].is_null() { &v["message"]["usage"] } else { &v["usage"] };
                if usage.is_null() || !usage.is_object() { continue; }

                let ts = v["timestamp"].as_str().unwrap_or("");
                let day = parse_ts_secs(ts).map(local_ymd).unwrap_or_else(today_ymd);
                let input = usage["input_tokens"].as_u64().unwrap_or(0);
                let output = usage["output_tokens"].as_u64().unwrap_or(0);
                let cache_read = usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
                let cache_write = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                let reasoning = usage.get("output_tokens_details")
                    .and_then(|d| d.get("thinking_tokens"))
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0);
                let cost = 0.0; // Claude JSONL no trae costo en USD

                if let Some(m) = v["message"]["model"].as_str().or_else(|| v["model"].as_str()) {
                    if !m.is_empty() { session_model = m.to_string(); }
                }

                let e = session_days.entry(day).or_default();
                e.sessions += 1; // conteo de respuestas con uso
                e.input += input;
                e.output += output;
                e.cache_read += cache_read;
                e.cache_write += cache_write;
                e.reasoning += reasoning;
                e.cost += cost;
                e.claude += input + output;

                session_input += input;
                session_output += output;
                session_cache_read += cache_read;
                session_cache_write += cache_write;
                session_reasoning += reasoning;
                session_cost += cost;

                // updated: última timestamp del fichero
                if let Some(secs) = parse_ts_secs(ts) {
                    if secs as f64 > session_updated { session_updated = secs as f64; }
                }
            }

            if !session_days.is_empty() {
                Self::merge_days(&mut by_day, &session_days);
                sessions.push(Session {
                    title: session_title,
                    model: if session_model.is_empty() { "claude".into() } else { session_model },
                    source: "claude".into(),
                    input: session_input,
                    output: session_output,
                    cache_read: session_cache_read,
                    cache_write: session_cache_write,
                    reasoning: session_reasoning,
                    cost: session_cost,
                    updated: session_updated,
                });
            }
        });

        Ok(TokenReport { by_day, sessions, ..Default::default() })
    }

    /// Camina recursivamente un directorio buscando archivos .jsonl.
    fn walk_jsonl<F>(dir: &str, cb: &mut F)
    where
        F: FnMut(&str),
    {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                Self::walk_jsonl(path.to_str().unwrap_or(""), cb);
            } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                if let Some(p) = path.to_str() {
                    cb(p);
                }
            }
        }
    }

    /// Lee OpenCode opencode.db vía python3 -m sqlite3 (SQL de solo lectura).
    fn opencode_report() -> Result<TokenReport, String> {
        let home = std::env::var("HOME").map_err(|_| "sin HOME")?;
        let db = format!("{home}/.local/share/opencode/opencode.db");
        if !Path::new(&db).is_file() {
            return Err("opencode.db no existe".into());
        }

        // Consulta por sesión real (no agrega por día en SQL) para mostrar sesiones individuales.
        let sql = r#"
SELECT
  COALESCE(NULLIF(title,''), id) as title,
  COALESCE(model,'opencode') as model,
  COALESCE(cost,0),
  COALESCE(tokens_input,0),
  COALESCE(tokens_output,0),
  COALESCE(tokens_cache_read,0),
  COALESCE(tokens_cache_write,0),
  COALESCE(tokens_reasoning,0),
  COALESCE(time_updated, time_created, 0),
  COALESCE(time_created, time_updated, 0)
FROM session_v2
ORDER BY COALESCE(time_updated, time_created, 0) DESC
LIMIT 200;
"#;

        let py = format!(
            "import sqlite3,json; conn=sqlite3.connect({:?}); cur=conn.execute({:?}); rows=cur.fetchall(); print(json.dumps([[str(r[0]),str(r[1]),float(r[2]),int(r[3]),int(r[4]),int(r[5]),int(r[6]),int(r[7]),int(r[8]),int(r[9])] for r in rows]))",
            db, sql
        );
        let output = Command::new("python3")
            .args(["-c", &py])
            .output()
            .map_err(|e| format!("python3 no disponible: {e}"))?;

        if !output.status.success() {
            return Err(format!("python3 falló: {}", String::from_utf8_lossy(&output.stderr)));
        }

        let rows: Vec<Value> = serde_json::from_slice(&output.stdout).map_err(|e| format!("JSON inválido: {e}"))?;

        let mut by_day: BTreeMap<String, DayTotals> = BTreeMap::new();
        let mut sessions: Vec<Session> = Vec::new();

        for r in rows {
            let arr = r.as_array().ok_or("fila no es array")?;
            if arr.len() < 10 { continue; }
            let title = arr[0].as_str().unwrap_or("OpenCode").to_string();
            let model = pretty_model(arr[1].as_str().unwrap_or("opencode"));
            let cost = arr[2].as_f64().unwrap_or(0.0);
            let input = arr[3].as_u64().unwrap_or(0);
            let output_tok = arr[4].as_u64().unwrap_or(0);
            let cache_read = arr[5].as_u64().unwrap_or(0);
            let cache_write = arr[6].as_u64().unwrap_or(0);
            let reasoning = arr[7].as_u64().unwrap_or(0);
            let updated_ms = arr[8].as_i64().unwrap_or(0);
            let created_ms = arr[9].as_i64().unwrap_or(0);
            let day_ms = if updated_ms > 0 { updated_ms } else { created_ms };
            let day = local_ymd(day_ms / 1000);

            let e = by_day.entry(day.clone()).or_default();
            e.sessions += 1;
            e.input += input;
            e.output += output_tok;
            e.cache_read += cache_read;
            e.cache_write += cache_write;
            e.reasoning += reasoning;
            e.cost += cost;
            e.opencode += input + output_tok;

            // Incluir en agregado por agente aunque el consumo sea 0.
            sessions.push(Session {
                title,
                model,
                source: "opencode".into(),
                input,
                output: output_tok,
                cache_read,
                cache_write,
                reasoning,
                cost,
                updated: (day_ms / 1000) as f64,
            });
        }

        Ok(TokenReport { by_day, sessions, ..Default::default() })
    }
}

/// Título legible de una sesión de Claude Code: el puesto por el usuario (`customTitle`),
/// el generado (`aiTitle`), el primer mensaje del usuario o, si no hay nada, carpeta + id corto.
fn claude_title(content: &str, path: &str) -> String {
    let (mut custom, mut ai, mut prompt) = (None, None, None);
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(t) = v["customTitle"].as_str().filter(|t| !t.trim().is_empty()) { custom = Some(t.to_string()); }
        if let Some(t) = v["aiTitle"].as_str().filter(|t| !t.trim().is_empty()) { ai = Some(t.to_string()); }
        if prompt.is_none() && v["type"] == "user" {
            let c = &v["message"]["content"];
            let text = c.as_str().or_else(|| c.as_array()?.iter().find_map(|p| p["text"].as_str()));
            // Se saltan comandos, avisos del sistema y resultados de herramientas.
            if let Some(t) = text.filter(|t| !t.trim_start().starts_with('<') && !t.trim().is_empty()) {
                prompt = Some(t.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
    }
    custom.or(ai).or(prompt).unwrap_or_else(|| {
        let p = Path::new(path);
        let id: String = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").chars().take(8).collect();
        let dir = p.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()).unwrap_or("");
        format!("{} · {id}", dir.rsplit('-').next().unwrap_or(dir))
    })
}

/// Normaliza el campo `model` de OpenCode: a veces guarda JSON (`{"id":…,"providerID":…}`).
/// Devuelve el `id` legible cuando existe; si no, el texto original.
fn pretty_model(raw: &str) -> String {
    let s = raw.trim();
    if s.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(s) {
            if let Some(id) = v.get("id").and_then(|x| x.as_str()) {
                if !id.is_empty() {
                    return id.to_string();
                }
            }
        }
    }
    if s.is_empty() { "opencode".into() } else { s.to_string() }
}

/// Fecha de hoy en formato YYYY-MM-DD (calendario civil UTC), sin depender de chrono.
pub fn today_ymd() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    local_ymd(now)
}

/// Fecha local (zona del sistema) de un timestamp unix: los días se cortan a medianoche local.
pub fn local_ymd(secs: i64) -> String {
    let off = glib::DateTime::now_local().map(|d| d.utc_offset().as_seconds()).unwrap_or(0);
    ymd_from_unix(secs + off)
}

/// Convierte un timestamp unix (segundos) a YYYY-MM-DD (UTC).
pub fn ymd_from_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    civil_from_days(days)
}

/// Algoritmo de Howard Hinnant: días desde epoch Unix -> fecha civil gregoriana.
fn civil_from_days(z: i64) -> String {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = ((5 * doy + 2) / 153) as i64; // mes contando desde marzo [0, 11]
    let d = doy as i64 - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}")
}

/// Parseo mínimo de timestamp ISO/RFC3339 a segundos unix (UTC). Soporta `YYYY-MM-DDTHH:MM:SSZ`.
fn parse_ts_secs(ts: &str) -> Option<i64> {
    if ts.len() < 19 { return None; }
    let y: i64 = ts.get(0..4)?.parse().ok()?;
    let mo: i64 = ts.get(5..7)?.parse().ok()?;
    let d: i64 = ts.get(8..10)?.parse().ok()?;
    let h: i64 = ts.get(11..13)?.parse().ok()?;
    let mi: i64 = ts.get(14..16)?.parse().ok()?;
    let s: i64 = ts.get(17..19)?.parse().ok()?;
    let days = days_from_civil(y, mo, d);
    Some(days * 86_400 + h * 3_600 + mi * 60 + s)
}

/// Lunes de la semana que contiene `today` (YYYY-MM-DD).
fn week_start(today: &str) -> Option<String> {
    let parts: Vec<i64> = today.split('-').filter_map(|s| s.parse().ok()).collect();
    if parts.len() != 3 { return None; }
    let (y, m, d) = (parts[0], parts[1], parts[2]);
    // days since epoch for the date
    let days = days_from_civil(y, m, d);
    // 1970-01-01 was a Thursday (dow=4, Mon=0)
    let dow = (days + 3).rem_euclid(7); // 0=Mon..6=Sun
    Some(civil_from_days(days - dow))
}

/// «lun 14 dic» a partir de YYYY-MM-DD; si no se puede leer, devuelve el texto tal cual.
pub fn day_label(ymd: &str) -> String {
    let p: Vec<i64> = ymd.split('-').filter_map(|s| s.parse().ok()).collect();
    if p.len() != 3 || !(1..=12).contains(&p[1]) { return ymd.to_string(); }
    const DIAS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];
    const MESES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let dow = (days_from_civil(p[0], p[1], p[2]) + 3).rem_euclid(7) as usize;
    format!("{} {} {}", DIAS[dow], p[2], MESES[p[1] as usize - 1])
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) as u32 + 2) / 5 + d as u32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_model_extrae_id_de_json() {
        assert_eq!(pretty_model(r#"{"id":"deepseek-v4.1-flash-free","providerID":"opencode"}"#), "deepseek-v4.1-flash-free");
        assert_eq!(pretty_model("claude-sonnet-4"), "claude-sonnet-4");
        assert_eq!(pretty_model(""), "opencode");
    }

    #[test]
    fn ymd_from_unix_da_fecha_civil() {
        for (secs, ymd) in [
            (0, "1970-01-01"), (1797206400, "2026-12-14"), (1709164800, "2024-02-29"),
            (1772323200, "2026-03-01"), (1769817600, "2026-01-31"), (978220800, "2000-12-31"),
        ] {
            assert_eq!(ymd_from_unix(secs), ymd);
            assert_eq!(parse_ts_secs(&format!("{ymd}T00:00:00Z")), Some(secs));
        }
        assert_eq!(Tokens::week_start("2026-12-17").as_deref(), Some("2026-12-14"));
        assert_eq!(Tokens::week_start("2026-12-14").as_deref(), Some("2026-12-14"));
    }

    #[test]
    fn claude_title_prioriza_custom_ai_prompt_carpeta() {
        let p = "/h/.claude/projects/-home-luis-Documentos-WM-Service/877408f3.jsonl";
        let prompt = r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>"}}
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"arregla   la página\nde tokens"}]}}"#;
        let ai = format!("{prompt}\n{}", r#"{"type":"ai-title","aiTitle":"Página de tokens"}"#);
        let custom = format!("{ai}\n{}", r#"{"type":"custom-title","customTitle":"Mi sesión"}"#);
        assert_eq!(claude_title(&custom, p), "Mi sesión");
        assert_eq!(claude_title(&ai, p), "Página de tokens");
        assert_eq!(claude_title(prompt, p), "arregla la página de tokens");
        assert_eq!(claude_title("", p), "Service · 877408f3");
    }

    #[test]
    fn day_label_en_espanol() {
        assert_eq!(day_label("2026-12-14"), "lun 14 dic");
        assert_eq!(day_label("2026-12-20"), "dom 20 dic");
        assert_eq!(day_label("raro"), "raro");
    }

    #[test]
    fn merge_days_suma_totales() {
        let mut dst: BTreeMap<String, DayTotals> = BTreeMap::new();
        dst.insert("2026-12-10".into(), DayTotals { sessions: 1, input: 100, output: 50, ..Default::default() });
        let src: BTreeMap<String, DayTotals> = BTreeMap::from([(
            "2026-12-10".into(),
            DayTotals { sessions: 2, input: 200, output: 100, cost: 0.05, ..Default::default() },
        )]);
        Tokens::merge_days(&mut dst, &src);
        let t = dst.get("2026-12-10").unwrap();
        assert_eq!(t.sessions, 3);
        assert_eq!(t.input, 300);
        assert_eq!(t.output, 150);
        assert_eq!(t.cost, 0.05);
    }

    #[test]
    fn total_input_output_cost() {
        let mut report = TokenReport::default();
        report.by_day.insert("d1".into(), DayTotals { input: 100, output: 50, cost: 0.01, ..Default::default() });
        report.by_day.insert("d2".into(), DayTotals { input: 200, output: 100, cost: 0.02, ..Default::default() });
        assert_eq!(report.total_input(), 300);
        assert_eq!(report.total_output(), 150);
        assert_eq!(report.total_cost(), 0.03);
    }

    #[test]
    fn provider_quotas_calcula_gastado_y_pct() {
        let today = today_ymd();
        let mut report = TokenReport::default();
        report.by_day.insert(today.clone(), DayTotals {
            sessions: 1, input: 800_000, output: 100_000, claude: 900_000, ..Default::default()
        });

        let mut cfg = crate::config::Config { data: Default::default(), path: PathBuf::new() };
        cfg.data.insert("quotas".into(), serde_json::json!({
            "claude": {"daily": 1_000_000, "weekly": 5_000_000,
                "reset_daily": "00:00", "reset_weekly": "00:00"}
        }));

        let qs = Tokens::provider_quotas(&report, &cfg);
        let claude = qs.iter().find(|q| q.provider == "claude").unwrap();
        assert_eq!(claude.daily_spent, 900_000);
        assert_eq!(claude.daily_limit, 1_000_000);
        assert!((claude.daily_pct - 90.0).abs() < 0.01);
        assert!(claude.suggest_switch);
    }

    #[test]
    fn provider_quotas_no_sugiere_bajo_80() {
        let today = today_ymd();
        let mut report = TokenReport::default();
        report.by_day.insert(today.clone(), DayTotals {
            sessions: 1, input: 500_000, output: 100_000, claude: 600_000, ..Default::default()
        });

        let mut cfg = crate::config::Config { data: Default::default(), path: PathBuf::new() };
        cfg.data.insert("quotas".into(), serde_json::json!({
            "claude": {"daily": 1_000_000, "weekly": 5_000_000,
                "reset_daily": "00:00", "reset_weekly": "00:00"}
        }));

        let qs = Tokens::provider_quotas(&report, &cfg);
        let claude = qs.iter().find(|q| q.provider == "claude").unwrap();
        assert!((claude.daily_pct - 60.0).abs() < 0.01);
        assert!(!claude.suggest_switch);
    }

    #[test]
    fn provider_quotas_mejor_alternativa() {
        let today = today_ymd();
        let mut report = TokenReport::default();
        report.by_day.insert(today.clone(), DayTotals {
            sessions: 1, input: 850_000, output: 50_000, claude: 900_000, ..Default::default()
        });
        report.by_day.insert(format!("{} (ayer)", today), DayTotals {
            sessions: 1, input: 100_000, output: 50_000, codex: 150_000, ..Default::default()
        });

        let mut cfg = crate::config::Config { data: Default::default(), path: PathBuf::new() };
        cfg.data.insert("quotas".into(), serde_json::json!({
            "claude": {"daily": 1_000_000, "weekly": 5_000_000,
                "reset_daily": "00:00", "reset_weekly": "00:00"},
            "codex": {"daily": 1_000_000, "weekly": 5_000_000,
                "reset_daily": "00:00", "reset_weekly": "00:00"}
        }));

        let qs = Tokens::provider_quotas(&report, &cfg);
        let claude = qs.iter().find(|q| q.provider == "claude").unwrap();
        assert!(claude.suggest_switch);
        assert_eq!(claude.best_alternative.as_deref(), Some("codex"));
    }
}
