//! Clima de Open-Meteo (gratis, sin cuenta). Se actualiza cada 20 minutos.
use crate::core::core;
use crate::util::{after, every, fetch_json, today, tz_city, url_quote, wall};
use gtk::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};

fn wmo(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("Despejado", "clear"),
        1 => ("Mayormente despejado", "clear"),
        2 => ("Parcialmente nublado", "partly"),
        3 => ("Nublado", "cloudy"),
        45 | 48 => ("Niebla", "fog"),
        51 => ("Llovizna ligera", "drizzle"),
        53 => ("Llovizna", "drizzle"),
        55 => ("Llovizna intensa", "drizzle"),
        56 | 57 => ("Llovizna helada", "drizzle"),
        61 => ("Lluvia ligera", "rain"),
        63 => ("Lluvia", "rain"),
        65 => ("Lluvia fuerte", "heavy-rain"),
        66 => ("Lluvia helada", "rain"),
        67 => ("Lluvia helada", "heavy-rain"),
        71 => ("Nieve ligera", "snow"),
        73 => ("Nieve", "snow"),
        75 => ("Nieve intensa", "snow"),
        77 => ("Granizo", "snow"),
        80 | 81 => ("Chubascos", "rain"),
        82 => ("Chubascos fuertes", "heavy-rain"),
        85 | 86 => ("Chubascos de nieve", "snow"),
        95 => ("Tormenta", "storm"),
        96 | 99 => ("Tormenta con granizo", "storm"),
        _ => ("—", "cloudy"),
    }
}

fn kind(code: i64, day: bool) -> String {
    let k = wmo(code).1;
    if !day && (k == "clear" || k == "partly") { format!("{k}-night") } else { k.into() }
}

fn rainy(k: &str) -> bool {
    ["drizzle", "rain", "heavy-rain", "storm"].contains(&k)
}

#[derive(Clone)]
pub struct Place {
    query: String,
    pub name: String,
    lat: f64,
    lon: f64,
}

#[derive(Clone, Debug)]
pub struct Hour {
    pub hour: String,
    pub temp: f64,
    pub kind: String,
    pub pop: i64,
}

pub struct Day {
    pub name: &'static str,
    pub kind: String,
    pub max: f64,
    pub min: f64,
    pub pop: i64,
}

pub struct Data {
    pub temp: f64,
    pub feels: f64,
    pub humidity: i64,
    pub wind: f64,
    pub wind_dir: Option<f64>,
    pub gusts: Option<f64>,
    pub clouds: Option<i64>,
    pub desc: &'static str,
    pub kind: String,
    pub max: f64,
    pub min: f64,
    pub rain: Option<i64>,
    pub rain_mm: f64,
    pub uv_max: f64,
    pub sunrise: String,
    pub sunset: String,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    pub soon: Option<Hour>,
    pub updated: f64,
}

fn parse(w: &Value) -> Option<Data> {
    let (cur, daily, hourly) = (&w["current"], &w["daily"], &w["hourly"]);
    let now_h = cur["time"].as_str()?.get(..13)?;
    let times = hourly["time"].as_array()?;
    let idx = times.iter().position(|t| t.as_str().and_then(|t| t.get(..13)).is_some_and(|t| t > now_h)).unwrap_or(0);
    let hhmm = |v: &Value| v.as_str().and_then(|t| t.get(11..16)).unwrap_or("—").to_owned();
    let day_of = |v: &Value| v.as_i64() != Some(0);
    let hours: Vec<Hour> = (idx..times.len().min(idx + 24)).map(|i| Hour {
        hour: hhmm(&times[i]),
        temp: hourly["temperature_2m"][i].as_f64().unwrap_or(0.0),
        kind: kind(hourly["weather_code"][i].as_i64().unwrap_or(-1), day_of(&hourly["is_day"][i])),
        pop: hourly["precipitation_probability"][i].as_i64().unwrap_or(0),
    }).collect();
    const NAMES: [&str; 7] = ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"];
    let num = |k: &str, i: usize| daily[k][i].as_f64().unwrap_or(0.0);
    let days = daily["time"].as_array()?.iter().enumerate().map(|(i, t)| {
        let wd = glib::DateTime::from_iso8601(&format!("{}T12:00:00Z", t.as_str().unwrap_or("")), None).map_or(1, |d| d.day_of_week());
        Day {
            name: match i { 0 => "Hoy", 1 => "Mañana", _ => NAMES[wd as usize - 1] },
            kind: kind(daily["weather_code"][i].as_i64().unwrap_or(-1), true),
            max: num("temperature_2m_max", i), min: num("temperature_2m_min", i),
            pop: daily["precipitation_probability_max"][i].as_i64().unwrap_or(0),
        }
    }).collect();
    let code = cur["weather_code"].as_i64()?;
    let k = kind(code, day_of(&cur["is_day"]));
    // ¿lluvia o tormenta en las próximas 3 horas?
    let soon = if rainy(&k) { None } else { hours.iter().take(3).find(|h| rainy(&h.kind) && h.pop >= 50).cloned() };
    Some(Data {
        temp: cur["temperature_2m"].as_f64()?, feels: cur["apparent_temperature"].as_f64()?,
        humidity: cur["relative_humidity_2m"].as_i64().unwrap_or(0), wind: cur["wind_speed_10m"].as_f64().unwrap_or(0.0),
        wind_dir: cur["wind_direction_10m"].as_f64(), gusts: cur["wind_gusts_10m"].as_f64(), clouds: cur["cloud_cover"].as_i64(),
        desc: wmo(code).0, kind: k, max: num("temperature_2m_max", 0), min: num("temperature_2m_min", 0),
        rain: daily["precipitation_probability_max"][0].as_i64(), rain_mm: num("precipitation_sum", 0), uv_max: num("uv_index_max", 0),
        sunrise: hhmm(&daily["sunrise"][0]), sunset: hhmm(&daily["sunset"][0]), hours, days, soon, updated: wall(),
    })
}

fn fetch(city: &str, place: Option<Place>) -> Result<(Place, Data), String> {
    const OFF: &str = "Sin conexión con el servicio del clima";
    let pl = match place.filter(|p| p.query == city) {
        Some(p) => p,
        None => {
            let g = fetch_json(&format!("https://geocoding-api.open-meteo.com/v1/search?count=1&language=es&name={}", url_quote(city))).map_err(|_| OFF)?;
            let r = &g["results"][0];
            let (Some(lat), Some(lon)) = (r["latitude"].as_f64(), r["longitude"].as_f64()) else {
                return Err(format!("No encontré «{city}»"));
            };
            Place { query: city.into(), name: r["name"].as_str().unwrap_or(city).into(), lat, lon }
        }
    };
    let w = fetch_json(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m,wind_direction_10m,\
wind_gusts_10m,cloud_cover,precipitation,uv_index\
         &hourly=temperature_2m,weather_code,is_day,precipitation_probability\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum,sunrise,sunset,uv_index_max\
         &timezone=auto&forecast_days=7", pl.lat, pl.lon)).map_err(|_| OFF)?;
    parse(&w).map(|d| (pl, d)).ok_or_else(|| OFF.into())
}

#[derive(Default)]
pub struct Weather {
    pub data: RefCell<Option<Data>>,
    pub place: RefCell<Option<Place>>,
    pub error: RefCell<Option<String>>,
    pub loading: Cell<bool>,
    retrying: Cell<bool>,
    warned: RefCell<String>,
}

impl Weather {
    pub fn start(&'static self) {
        self.refresh();
        every(1_200_000, || self.refresh());
    }

    pub fn city(&self) -> String {
        core().cfg.borrow().data["city"].as_str().map_or_else(tz_city, str::to_owned)
    }

    pub fn set_city(&'static self, name: &str) {
        {
            let mut c = core().cfg.borrow_mut();
            c.data["city"] = name.into();
            c.save();
        }
        *self.place.borrow_mut() = None;
        self.refresh();
    }

    pub fn refresh(&'static self) {
        if !core().feature("weather") || self.loading.replace(true) {
            return;
        }
        core().changed("weather");
        let (city, place) = (self.city(), self.place.borrow().clone());
        std::thread::spawn(move || {
            let r = fetch(&city, place);
            glib::idle_add_once(move || core().weather.done(r));
        });
    }

    fn done(&'static self, r: Result<(Place, Data), String>) {
        self.loading.set(false);
        match r {
            Ok((p, d)) => {
                *self.error.borrow_mut() = None;
                *self.place.borrow_mut() = Some(p);
                if let Some(h) = &d.soon {
                    let key = format!("{} {}", today(), h.hour);
                    if self.warned.replace(key.clone()) != key {
                        core().ev_rain(h);
                    }
                }
                *self.data.borrow_mut() = Some(d);
            }
            Err(e) => {
                *self.error.borrow_mut() = Some(e);
                // la red falla a ratos: se reintenta en un minuto, no en veinte
                if !self.retrying.replace(true) {
                    after(60_000, || {
                        self.retrying.set(false);
                        self.refresh();
                    });
                }
            }
        }
        core().changed("weather");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pronostico() {
        let w = json!({
            "current": {"time": "2026-12-10T21:15", "temperature_2m": 18.4, "apparent_temperature": 18, "weather_code": 2, "is_day": 0,
                        "relative_humidity_2m": 70, "wind_speed_10m": 5.0},
            "hourly": {"time": ["2026-12-10T21:00", "2026-12-10T22:00", "2026-12-10T23:00"], "temperature_2m": [18, 17, 16],
                       "weather_code": [2, 61, 95], "is_day": [0, 0, 0], "precipitation_probability": [0, 40, 80]},
            "daily": {"time": ["2026-12-10", "2026-12-11", "2026-12-12"], "weather_code": [2, 3, 0], "temperature_2m_max": [20, 21, 22],
                      "temperature_2m_min": [10, 11, 12], "precipitation_probability_max": [80, null, 0], "precipitation_sum": [1.2, 0, 0],
                      "uv_index_max": [5, 5, 5], "sunrise": ["2026-12-10T05:50"], "sunset": ["2026-12-10T17:40"]}});
        let d = parse(&w).unwrap();
        assert_eq!((d.kind.as_str(), d.desc, d.sunset.as_str()), ("partly-night", "Parcialmente nublado", "17:40"));
        assert_eq!(d.hours.iter().map(|h| h.hour.as_str()).collect::<Vec<_>>(), ["22:00", "23:00"]);
        assert_eq!(d.soon.unwrap().hour, "23:00"); // la de las 22 no llega al 50 %
        assert_eq!(d.days.iter().map(|d| d.name).collect::<Vec<_>>(), ["Hoy", "Mañana", "Sáb"]);
        assert!(parse(&json!({})).is_none());
    }
}
