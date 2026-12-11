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

/// Informe combinado de tokens.
#[derive(Clone, Default, Debug)]
pub struct TokenReport {
    pub by_day: BTreeMap<String, DayTotals>,
    pub sessions: Vec<Session>,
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

        let today = chrono_hack_today();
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

    /// Lunes de la semana que contiene `today` (YYYY-MM-DD), aproximado.
    fn week_start(today: &str) -> Option<String> {
        let parts: Vec<u32> = today.split('-').filter_map(|s| s.parse().ok()).collect();
        if parts.len() != 3 { return None; }
        let (y, m, d) = (parts[0], parts[1], parts[2]);
        // Día de la semana aproximado (Zeller simplificado, suficiente para agrupar).
        let mut a = (14 - m) / 12;
        let yy = y - a;
        let mm = m + 12 * a - 2;
        let dow = (d + yy + yy / 4 - yy / 100 + yy / 400 + (31 * mm) / 12) % 7;
        let dias_rest = if dow == 0 { 6 } else { dow - 1 }; // lunes=0
        let total = (y * 365 + y / 4 - y / 100 + y / 400 + (367 * m) / 12 + d) - dias_rest;
        let ny = 1970 + (total / 365) as u32;
        let ndoy = (total % 365) as u32;
        let nm = 1 + (ndoy / 30) as u8;
        let nd = 1 + (ndoy % 30) as u8;
        Some(format!("{ny:04}-{nm:02}-{nd:02}"))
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
            let mut day_input = 0u64;
            let mut day_output = 0u64;
            let mut day_cache_read = 0u64;
            let mut day_cache_write = 0u64;
            let mut day_reasoning = 0u64;
            let mut day_cost = 0.0;
            let mut day_sessions = 0usize;
            let mut session_title = Path::new(&path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let mut session_model = String::new();
            let mut session_input = 0u64;
            let mut session_output = 0u64;
            let mut session_cache_read = 0u64;
            let mut session_cache_write = 0u64;
            let mut session_reasoning = 0u64;
            let mut session_cost = 0.0;
            let mut session_updated = 0.0;

            for line in content.lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                let usage = &v["usage"];
                if usage.is_null() {
                    continue;
                }
                let ts = v["timestamp"].as_str().unwrap_or("");
                let day = ts.get(..10).unwrap_or("").to_string();
                let input = usage["input_tokens"].as_u64().unwrap_or(0);
                let output = usage["output_tokens"].as_u64().unwrap_or(0);
                let cache_read = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0)
                    + usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
                let cache_write = 0u64; // Claude no separa cache_write
                let reasoning = 0u64; // Claude no separa reasoning en usage
                let cost = 0.0; // sin datos de costo en JSONL

                day_input += input;
                day_output += output;
                day_cache_read += cache_read;
                day_cache_write += cache_write;
                day_reasoning += reasoning;
                day_cost += cost;
                day_sessions += 1;

                session_input += input;
                session_output += output;
                session_cache_read += cache_read;
                session_cache_write += cache_write;
                session_reasoning += reasoning;
                session_cost += cost;

                // updated: última timestamp del fichero
                if let Ok(dt) = glib::DateTime::from_iso8601(ts, None) {
                    session_updated = dt.to_unix() as f64;
                }
            }

            if day_sessions > 0 {
                let today = chrono_hack_today();
                let entry = by_day.entry(today.clone()).or_default();
                entry.sessions += day_sessions;
                entry.input += day_input;
                entry.output += day_output;
                entry.cache_read += day_cache_read;
                entry.cache_write += day_cache_write;
                entry.reasoning += day_reasoning;
                entry.cost += day_cost;
                entry.claude += day_input + day_output;
            }

            if session_input > 0 || session_output > 0 {
                sessions.push(Session {
                    title: session_title,
                    model: session_model,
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

        let sql = r#"
SELECT
  date(datetime(time_created / 1000, 'unixepoch')) as day,
  COUNT(*) as sessions,
  COALESCE(SUM(tokens_input), 0) as input,
  COALESCE(SUM(tokens_output), 0) as output,
  COALESCE(SUM(tokens_cache_read), 0) as cache_read,
  COALESCE(SUM(tokens_cache_write), 0) as cache_write,
  COALESCE(SUM(tokens_reasoning), 0) as reasoning,
  COALESCE(SUM(cost), 0) as cost
FROM session_v2
GROUP BY day
ORDER BY day;
"#;

        let py = format!(
            "import sqlite3,json,sys; conn=sqlite3.connect('{}'); cur=conn.execute({}); rows=cur.fetchall(); print(json.dumps([[str(r[0]), int(r[1]), int(r[2]), int(r[3]), int(r[4]), int(r[5]), int(r[6]), float(r[7])] for r in rows]))",
            db.replace("'", "\\'"),
            sql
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
            if arr.len() < 8 {
                continue;
            }
            let day = arr[0].as_str().unwrap_or("").to_string();
            let s_count = arr[1].as_u64().unwrap_or(0) as usize;
            let input = arr[2].as_u64().unwrap_or(0);
            let output = arr[3].as_u64().unwrap_or(0);
            let cache_read = arr[4].as_u64().unwrap_or(0);
            let cache_write = arr[5].as_u64().unwrap_or(0);
            let reasoning = arr[6].as_u64().unwrap_or(0);
            let cost = arr[7].as_f64().unwrap_or(0.0);

            by_day.entry(day.clone()).or_default().sessions += s_count;
            by_day.entry(day.clone()).or_default().input += input;
            by_day.entry(day.clone()).or_default().output += output;
            by_day.entry(day.clone()).or_default().cache_read += cache_read;
            by_day.entry(day.clone()).or_default().cache_write += cache_write;
            by_day.entry(day.clone()).or_default().reasoning += reasoning;
            by_day.entry(day.clone()).or_default().cost += cost;
            by_day.entry(day.clone()).or_default().opencode += input + output;

            sessions.push(Session {
                title: format!("OpenCode ({day})"),
                model: "opencode".into(),
                source: "opencode".into(),
                input,
                output,
                cache_read,
                cache_write,
                reasoning,
                cost,
                updated: wall(),
            });
        }

        Ok(TokenReport { by_day, sessions, ..Default::default() })
    }
}

/// Hack: devuelve la fecha de hoy en formato YYYY-MM-DD sin depender de chrono.
fn chrono_hack_today() -> String {
    // Usamos el timestamp del sistema para obtener la fecha real
    let now = std::time::SystemTime::now();
    let dur = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = dur.as_secs();
    // Días desde epoch (aproximado, suficiente para agrupar por día)
    let days = secs / 86400;
    let year = 1970 + (days / 365) as u32;
    let day_of_year = (days % 365) as u32;
    let month = 1 + (day_of_year / 30) as u8;
    let day = 1 + (day_of_year % 30) as u8;
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let today = chrono_hack_today();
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
        let today = chrono_hack_today();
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
        let today = chrono_hack_today();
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