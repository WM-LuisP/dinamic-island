// Consumo de tokens de Claude Code: lee los .jsonl de ~/.claude/projects y
// suma usage (output + cache_read). Parseo por substring, sin crates nuevos.
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, Clone)]
pub struct TokenReport {
    pub today_tokens: u64,
    pub seven_days_tokens: u64,
    pub recent_sessions: Vec<SessionSummary>,
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    /// Nombre del archivo .jsonl (sesión).
    pub label: String,
    pub tokens_consumed: u64,
    /// Última modificación del archivo (para "hace X").
    pub modified: SystemTime,
}

fn json_num(s: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\":");
    let i = s.find(&pat)? + pat.len();
    let rest = &s[i..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn json_str(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let i = s.find(&pat)? + pat.len();
    let rest = &s[i..];
    let end = rest.find('"').unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

/// Días desde 1970-01-01 (algoritmo civil de H. Hinnant).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Edad en días de un timestamp ISO ("2026-12-10T...") respecto a hoy.
fn days_since(ts: &str, now: SystemTime) -> Option<i64> {
    let date = ts.get(..10)?;
    let y: i64 = date.get(0..4)?.parse().ok()?;
    let m: u32 = date.get(5..7)?.parse().ok()?;
    let d: u32 = date.get(8..10)?.parse().ok()?;
    let today = now.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64 / 86_400;
    Some(today - days_from_civil(y, m, d))
}

pub fn fetch_token_report() -> TokenReport {
    let mut rep = TokenReport::default();
    let Some(home) = dirs::home_dir() else {
        return rep;
    };
    let root = home.join(".claude/projects");
    let now = SystemTime::now();
    let Ok(projects) = std::fs::read_dir(&root) else {
        return rep;
    };
    for proj in projects.flatten() {
        let Ok(files) = std::fs::read_dir(proj.path()) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().map(|e| e != "jsonl").unwrap_or(true) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&p) else {
                continue;
            };
            let mut sess = 0u64;
            for line in content.lines() {
                let Some(ts) = json_str(line, "timestamp") else {
                    continue;
                };
                let toks = json_num(line, "output_tokens").unwrap_or(0.0) as u64
                    + json_num(line, "cache_read_input_tokens").unwrap_or(0.0) as u64;
                if toks == 0 {
                    continue;
                }
                sess += toks;
                match days_since(&ts, now) {
                    Some(0) => {
                        rep.today_tokens += toks;
                        rep.seven_days_tokens += toks;
                    }
                    Some(d) if (1..7).contains(&d) => rep.seven_days_tokens += toks,
                    _ => {}
                }
            }
            if sess > 0 {
                let modified = f
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(now);
                rep.recent_sessions.push(SessionSummary {
                    label: p
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    tokens_consumed: sess,
                    modified,
                });
            }
        }
    }
    rep.recent_sessions
        .sort_by_key(|s| std::cmp::Reverse(s.tokens_consumed));
    rep.recent_sessions.truncate(8);
    rep
}

/// Token count legible: 950 → "950", 12_300 → "12.3K", 2_400_000 → "2.4M".
pub fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// "hace 5 min" / "hace 3 h" / "ayer" a partir de SystemTime.
pub fn hace(t: SystemTime) -> String {
    let Ok(d) = SystemTime::now().duration_since(t) else {
        return "hoy".into();
    };
    let s = d.as_secs();
    if s < 60 {
        "ahora".into()
    } else if s < 3600 {
        format!("hace {} min", s / 60)
    } else if s < 86_400 {
        format!("hace {} h", s / 3600)
    } else {
        format!("hace {} d", s / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_from_civil_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 10), 20797);
    }

    #[test]
    fn fmt_tokens_human() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(12_300), "12.3K");
        assert_eq!(fmt_tokens(2_400_000), "2.4M");
    }

    #[test]
    fn token_line_parsing() {
        let line = r#"{"timestamp":"2026-12-10T10:00:00Z","usage":{"output_tokens":120,"cache_read_input_tokens":30}}"#;
        let toks = json_num(line, "output_tokens").unwrap() as u64
            + json_num(line, "cache_read_input_tokens").unwrap() as u64;
        assert_eq!(toks, 150);
        assert!(json_str(line, "timestamp").is_some());
    }
}
