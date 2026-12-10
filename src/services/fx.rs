//! Dólar en Colombia: TRM oficial (datos.gov.co) con historial; respaldo en open.er-api.com.
use crate::core::core;
use crate::util::{after, every, fetch_json, today, wall};
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const TRM: &str = "https://www.datos.gov.co/resource/32sa-8pi3.json?$select=valor,vigenciadesde&$order=vigenciadesde%20DESC&$limit=45";
const SPOT: &str = "https://open.er-api.com/v6/latest/USD";

#[derive(Default)]
pub struct Fx {
    /// (fecha, valor), del más viejo al más nuevo; el último es el de hoy
    pub history: RefCell<Vec<(String, f64)>>,
    pub source: Cell<&'static str>,
    pub error: Cell<bool>,
    pub updated: Cell<f64>,
    busy: Cell<bool>,
    retrying: Cell<bool>,
}

type Rates = (Vec<(String, f64)>, &'static str);

/// 3461.92 → «$3.461,92»
pub fn cop(v: f64, dec: usize) -> String {
    let s = thousands(v, dec);
    format!("${}", s.replace(',', "_").replace('.', ",").replace('_', "."))
}

/// 3461.92 → «3,461.92»
pub fn thousands(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let (int, frac) = s.split_once('.').map_or((s.as_str(), ""), |x| x);
    let (sign, int) = int.strip_prefix('-').map_or(("", int), |i| ("-", i));
    let groups: Vec<&str> = int.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    format!("{sign}{}{}{frac}", groups.join(","), if frac.is_empty() { "" } else { "." })
}

fn fetch() -> Option<Rates> {
    let days = fetch_json(TRM).ok().map(|v| {
        let mut h = BTreeMap::new();
        for r in v.as_array().into_iter().flatten() {
            let val = r["valor"].as_str().and_then(|s| s.parse().ok()).or_else(|| r["valor"].as_f64());
            if let (Some(d), Some(v)) = (r["vigenciadesde"].as_str().and_then(|d| d.get(..10)), val) {
                h.entry(d.to_owned()).or_insert(v);
            }
        }
        h.into_iter().collect::<Vec<_>>()
    });
    match days.filter(|d| !d.is_empty()) {
        Some(d) => Some((d, "TRM · Banco de la República")),
        None => Some((vec![(today(), fetch_json(SPOT).ok()?["rates"]["COP"].as_f64()?)], "open.er-api.com")),
    }
}

impl Fx {
    pub fn start(&'static self) {
        after(5000, || self.refresh());
        every(3 * 3600 * 1000, || self.refresh());
    }

    pub fn today(&self) -> Option<(String, f64)> {
        self.history.borrow().last().cloned()
    }

    /// (variación en %, en pesos) frente al día hábil anterior
    pub fn change(&self) -> Option<(f64, f64)> {
        match self.history.borrow().as_slice() {
            [.., (_, a), (_, b)] => Some(((b - a) / a * 100.0, b - a)),
            _ => None,
        }
    }

    pub fn refresh(&'static self) {
        if core().feature("fx") && !self.busy.replace(true) {
            std::thread::spawn(|| {
                let r = fetch();
                glib::idle_add_once(move || core().fx.apply(r));
            });
        }
    }

    fn apply(&'static self, r: Option<Rates>) {
        self.busy.set(false);
        self.error.set(r.is_none());
        match r {
            None => {
                if !self.retrying.replace(true) {
                    after(120_000, || {
                        self.retrying.set(false);
                        self.refresh();
                    });
                }
            }
            Some((mut h, source)) => {
                h.drain(..h.len().saturating_sub(30));
                let old = self.today();
                *self.history.borrow_mut() = h;
                self.source.set(source);
                self.updated.set(wall());
                if old.is_some() && old.map(|o| o.0) != self.today().map(|t| t.0) {
                    core().ev_fx_day();
                }
            }
        }
        core().changed("fx");
    }
}

/// «1.234,5» / «1,234.5» / «1234.5» → número
pub fn parse_num(text: &str) -> Option<f64> {
    let t: String = text.chars().filter(|c| !c.is_whitespace() && *c != '$').collect();
    let dots = t.matches('.').count();
    let t = match (t.rfind(','), t.rfind('.')) {
        (Some(c), Some(d)) if c > d => t.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => t.replace(',', ""),
        (Some(c), None) if t.len() - c != 4 => t.replace(',', "."),
        (Some(_), None) => t.replace(',', ""),
        (None, Some(d)) if dots == 1 && t.len() - d == 4 && t.len() > 4 => t.replace('.', ""),
        _ if dots > 1 => t.replacen('.', "", dots - 1),
        _ => t,
    };
    t.parse().ok().filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros() {
        assert_eq!(cop(3461.92, 2), "$3.461,92");
        assert_eq!(cop(1234567.0, 0), "$1.234.567");
        assert_eq!(thousands(12.5, 2), "12.50");
        for (t, v) in [("1.234,5", 1234.5), ("1,234.5", 1234.5), ("1234.5", 1234.5), ("1.234", 1234.0), ("0,5", 0.5), ("1,234", 1234.0), ("$ 20", 20.0)] {
            assert_eq!(parse_num(t), Some(v), "{t}");
        }
        assert_eq!(parse_num("hola"), None);
        assert_eq!(parse_num(""), None);
    }
}
