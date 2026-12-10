//! Recordatorios: «llamar a Ana en 20 min», «daily a las 9:30», «mañana a las 8 pagar luz».
use crate::config::write_private;
use crate::core::core;
use crate::util::{hm_at, wall, DIAS};
use gtk::glib::{self, DateTime};
use serde_json::{json, Value};
use std::cell::RefCell;

#[derive(Clone)]
pub struct Reminder {
    pub id: String,
    pub text: String,
    pub at: f64,
}

#[derive(Default)]
pub struct Reminders {
    pub items: RefCell<Vec<Reminder>>,
}

fn unit(s: &str) -> Option<f64> {
    match s {
        "s" | "seg" | "segundo" | "segundos" => Some(1.0),
        "m" | "min" | "mins" | "minuto" | "minutos" => Some(60.0),
        "h" | "hr" | "hrs" | "hora" | "horas" => Some(3600.0),
        _ => None,
    }
}

/// «20», «20min», «1,5», «una», «media»… → (cuánto, unidad pegada)
fn amount(w: &str) -> Option<(f64, &str)> {
    match w {
        "un" | "una" => Some((1.0, "")),
        "media" => Some((0.5, "")),
        _ => {
            let cut = w.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(w.len());
            Some((w[..cut].replace(',', ".").parse().ok()?, &w[cut..]))
        }
    }
}

/// «9», «9:30», «9h30», «9:30pm» → (hora, minuto, am/pm)
fn clock(w: &str) -> Option<(i32, i32, &str)> {
    let cut = w.find(|c: char| !c.is_ascii_digit()).unwrap_or(w.len());
    let hh = w[..cut].parse().ok().filter(|_| cut <= 2)?;
    let mut rest = &w[cut..];
    let mut mm = 0;
    if rest.starts_with([':', '.', 'h']) {
        if let Some(m) = rest.get(1..3).and_then(|m| m.parse().ok()) {
            (mm, rest) = (m, &rest[3..]);
        }
    }
    let ap = match rest.replace('.', "").as_str() {
        "" => "",
        "am" => "am",
        "pm" => "pm",
        _ => return None,
    };
    Some((hh, mm, ap))
}

fn at_time(now: f64, days: i32, h: i32, m: i32) -> Option<f64> {
    let d = DateTime::from_unix_local(now as i64).ok()?;
    let d = DateTime::from_local(d.year(), d.month(), d.day_of_month(), h, m, 0.0).ok()?.add_days(days).ok()?;
    Some(d.to_unix() as f64)
}

pub fn tomorrow_at_9() -> Option<f64> {
    at_time(wall(), 1, 9, 0)
}

/// → (texto sin la hora, epoch)
pub fn parse(text: &str, now: f64) -> (String, Option<f64>) {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let lows: Vec<String> = words.iter().map(|w| w.to_lowercase().trim_matches([',', '.', ';']).to_owned()).collect();
    let low = |i: usize| lows.get(i).map_or("", String::as_str);
    let mut at = None;
    let mut used = vec![]; // palabras que forman la hora
    for i in 0..words.len() {
        let j = match (low(i), low(i + 1)) {
            ("en", _) => i + 1,
            ("dentro", "de") => i + 2,
            _ => continue,
        };
        let Some((n, tail)) = amount(low(j)) else { continue };
        let (u, end) = if tail.is_empty() { (low(j + 1), j + 2) } else { (tail, j + 1) };
        if let Some(u) = unit(u) {
            at = Some(now + n * u);
            used.extend(i..end);
            break;
        }
    }
    let tomorrow = lows.iter().position(|w| w == "mañana");
    if at.is_none() {
        for i in 0..words.len() {
            let (t, mut end) = match (low(i), low(i + 1)) {
                ("a", "las" | "la") => (low(i + 2), i + 3),
                ("@", t) => (t, i + 2),
                (w, _) if w.starts_with('@') => (&w[1..], i + 1),
                _ => continue,
            };
            let Some((hh, mm, mut ap)) = clock(t) else { continue };
            if ap.is_empty() {
                let one = low(end).replace('.', "");
                let two = one.clone() + low(end + 1);
                for x in ["am", "pm"] {
                    if one == x || two == x {
                        end += if one == x { 1 } else { 2 };
                        ap = x;
                        break;
                    }
                }
            }
            let h = match (ap, hh) {
                ("pm", h) if h < 12 => h + 12,
                ("am", 12) => 0,
                (_, h) => h,
            };
            if h >= 24 || mm >= 60 {
                continue;
            }
            at = if tomorrow.is_some() { at_time(now, 1, h, mm) } else {
                match at_time(now, 0, h, mm) {
                    Some(b) if b > now => Some(b),
                    // «a las 3» dicho después de las 3 a. m. → 15:00; otras horas ya pasadas → mañana
                    Some(b) if ap.is_empty() && (1..=6).contains(&h) && b + 43200.0 > now => Some(b + 43200.0),
                    _ => at_time(now, 1, h, mm),
                }
            };
            used.extend(i..end);
            break;
        }
    }
    if let Some(i) = tomorrow {
        at = at.or_else(|| at_time(now, 1, 9, 0));
        used.push(i);
    }
    let mut i = 0;
    words.retain(|_| {
        i += 1;
        !used.contains(&(i - 1))
    });
    (words.join(" ").trim_matches([' ', ',', '.', '-', '·']).to_owned(), at)
}

/// «en 12 min · 15:30», «mañana · 09:00», «lun 24 · 09:00»
pub fn when(ts: f64) -> String {
    let (now, t) = (wall(), hm_at(ts));
    let d = ts - now;
    if d < 60.0 {
        return format!("ahora · {t}");
    }
    if d < 3600.0 {
        return format!("en {} min · {t}", (d / 60.0).ceil());
    }
    let midnight = |days| at_time(now, days, 0, 0).unwrap_or(0.0);
    if ts < midnight(1) {
        let (h, m) = ((d / 3600.0) as u32, (d % 3600.0 / 60.0) as u32);
        return if m > 0 { format!("en {h} h {m:02} min · {t}") } else { format!("en {h} h · {t}") };
    }
    if ts < midnight(2) {
        return format!("mañana · {t}");
    }
    DateTime::from_unix_local(ts as i64).map_or(t.clone(), |l| {
        let day: String = DIAS[l.day_of_week() as usize - 1].to_lowercase().chars().take(3).collect();
        format!("{day} {} · {t}", l.day_of_month())
    })
}

fn path() -> std::path::PathBuf {
    glib::user_config_dir().join("isla-dinamica/reminders.json")
}

impl Reminders {
    pub fn load(&self) {
        let v: Value = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        *self.items.borrow_mut() = v.as_array().into_iter().flatten().filter_map(|r| {
            let (text, at) = (r["text"].as_str().filter(|t| !t.is_empty())?, r["at"].as_f64()?);
            Some(Reminder { id: r["id"].as_str().unwrap_or(text).into(), text: text.into(), at })
        }).collect();
        self.sort();
    }

    fn sort(&self) {
        self.items.borrow_mut().sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    fn save(&self) {
        let v: Vec<Value> = self.items.borrow().iter().map(|r| json!({"id": r.id, "text": r.text, "at": r.at})).collect();
        if let Err(e) = write_private(&path(), &format!("{:#}", Value::from(v))) {
            eprintln!("No se pudieron guardar los recordatorios: {e}");
        }
        core().changed("reminders");
    }

    pub fn add(&self, text: &str, at: Option<f64>) -> Option<Reminder> {
        let (clean, parsed) = parse(text, wall());
        let clean = if clean.is_empty() { text.trim().to_owned() } else { clean };
        if clean.is_empty() {
            return None;
        }
        let r = Reminder { id: format!("{:.6}", wall()), text: clean.chars().take(200).collect(), at: at.or(parsed).unwrap_or(wall() + 1800.0) };
        self.items.borrow_mut().push(r.clone());
        self.sort();
        self.save();
        Some(r)
    }

    pub fn remove(&self, id: &str) {
        self.items.borrow_mut().retain(|r| r.id != id);
        self.save();
    }

    pub fn next(&self) -> Option<Reminder> {
        self.items.borrow().first().cloned()
    }

    pub fn tick(&self) {
        let now = wall();
        let (due, rest): (Vec<_>, Vec<_>) = self.items.take().into_iter().partition(|r| r.at <= now);
        *self.items.borrow_mut() = rest;
        if !due.is_empty() {
            self.save();
            for r in &due {
                core().ev_reminder(r, now - r.at > 90.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frases() {
        let now = at_time(wall(), 0, 10, 0).unwrap(); // hoy a las 10:00
        let p = |t: &str| {
            let (s, at) = parse(t, now);
            (s, at.map(|a| ((a - now) / 60.0).round() as i64))
        };
        let want = |t: &str, m: i64| (t.to_owned(), Some(m));
        assert_eq!(p("llamar a Ana en 20 min"), want("llamar a Ana", 20));
        assert_eq!(p("en 1,5 horas salir"), want("salir", 90));
        assert_eq!(p("pan dentro de media hora"), want("pan", 30));
        assert_eq!(p("té en 5min."), want("té", 5));
        assert_eq!(p("daily a las 9:30"), want("daily", 1410));
        assert_eq!(p("cita a las 3"), want("cita", 300));
        assert_eq!(p("cine a las 8:15 p. m."), want("cine", 615));
        assert_eq!(p("mañana a las 8 pagar luz"), want("pagar luz", 1320));
        assert_eq!(p("pagar mañana"), want("pagar", 1380));
        assert_eq!(p("comprar 3 panes en la tienda"), ("comprar 3 panes en la tienda".into(), None));
        assert_eq!(p("x a las 25"), ("x a las 25".into(), None));
    }
}
