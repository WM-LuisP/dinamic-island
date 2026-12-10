// Historial del portapapeles: poll de `wl-paste -n -t text` (Wayland) o
// `xclip -o -selection clipboard` (X11). Solo texto, máx 20 entradas en
// memoria, con filtro básico de secretos (tokens/contraseñas comunes).
use std::process::Command;

pub const MAX_HISTORY: usize = 20;

/// Lee el portapapeles actual como texto (None si está vacío o falla).
pub fn read() -> Option<String> {
    let out = Command::new("wl-paste")
        .args(["-n", "-t", "text"])
        .output();
    let s = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => {
            let o = Command::new("xclip")
                .args(["-o", "-selection", "clipboard"])
                .output()
                .ok()?;
            if !o.status.success() {
                return None;
            }
            String::from_utf8_lossy(&o.stdout).into_owned()
        }
    };
    let t = s.trim_end_matches('\n');
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(2000).collect())
    }
}

/// Copia `text` al portapapeles.
pub fn write(text: &str) -> Result<(), String> {
    let mut cmd = if Command::new("wl-copy").arg("--help").output().is_ok() {
        Command::new("wl-copy")
    } else {
        let mut c = Command::new("xclip");
        c.args(["-selection", "clipboard"]);
        c
    };
    let mut c = cmd
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{e}"))?;
    use std::io::Write;
    c.stdin
        .as_mut()
        .ok_or("sin stdin")?
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())?;
    c.wait().map_err(|e| e.to_string())?;
    Ok(())
}

/// Heurística anti-secretos: tokens obvios o pares clave=valor sensibles.
pub fn looks_secret(s: &str) -> bool {
    let lower = s.to_lowercase();
    const PREFIXES: [&str; 6] = ["sk-", "ghp_", "gho_", "xox", "akia", "-----begin"];
    PREFIXES.iter().any(|p| lower.contains(p))
        || (lower.contains("password=") || lower.contains("passwd="))
}

/// Pone `text` de primero en el historial, sin repetidos; true si cambió.
pub fn push_history(hist: &mut Vec<String>, text: String) -> bool {
    if hist.first().map(|h| h.as_str()) == Some(text.as_str()) {
        return false;
    }
    hist.retain(|h| *h != text);
    hist.insert(0, text);
    if hist.len() > MAX_HISTORY {
        hist.truncate(MAX_HISTORY);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_filter() {
        assert!(looks_secret("sk-abc123"));
        assert!(looks_secret("ghp_xxxxxxxx"));
        assert!(looks_secret("password=hunter2"));
        assert!(!looks_secret("hola mundo"));
    }

    #[test]
    fn history_dedup_and_cap() {
        let mut h = Vec::new();
        assert!(push_history(&mut h, "a".into()));
        assert!(!push_history(&mut h, "a".into()));
        assert!(push_history(&mut h, "b".into()));
        assert_eq!(h[0], "b");
        assert!(push_history(&mut h, "a".into()));
        assert_eq!(h, ["a", "b"]);
        for i in 0..30 {
            push_history(&mut h, format!("x{i}"));
        }
        assert_eq!(h.len(), MAX_HISTORY);
    }
}
