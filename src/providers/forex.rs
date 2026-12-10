// TRM del dólar (COP) desde datos.gov.co (Socrata, sin key) vía curl;
// respaldo open.er-api.com. Parseo por substring, sin crates nuevos.
use std::process::Command;

fn curl(url: &str) -> Option<String> {
    let out = Command::new("curl").args(["-s", "-m", "8", url]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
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

/// TRM vigente en pesos colombianos por dólar.
pub fn usd_cop() -> Option<f64> {
    // datos.gov.co: recurso público de la TRM (Socrata)
    if let Some(body) = curl(
        "https://www.datos.gov.co/resource/ceyp-9c7c.json?$limit=1&$order=vigenciadesde%20DESC",
    ) {
        if let Some(v) = json_num(&body, "valor") {
            if v > 1000.0 {
                return Some(v);
            }
        }
    }
    // respaldo: open.er-api.com (sin key)
    if let Some(body) = curl("https://open.er-api.com/v6/latest/USD") {
        if let Some(v) = json_num(&body, "COP") {
            if v > 1000.0 {
                return Some(v);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valor() {
        let s = r#"[{"valor":4532.75,"vigenciadesde":"2026-12-10"}]"#;
        assert_eq!(json_num(s, "valor"), Some(4532.75));
    }

    #[test]
    fn parse_cop() {
        let s = r#"{"rates":{"COP":4501.2}}"#;
        assert_eq!(json_num(s, "COP"), Some(4501.2));
    }
}
