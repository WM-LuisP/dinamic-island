// Clima con Open-Meteo (sin API key) vía curl; el JSON se parsea por
// substring para no añadir dependencias de HTTP/JSON.
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct Weather {
    pub city: String,
    pub temp_c: f64,
    pub code: i32,
    pub humidity: i32,
    pub wind_kmh: f64,
}

/// WMO weather interpretation code → emoji.
pub fn emoji(code: i32) -> &'static str {
    match code {
        0 => "☀️",
        1 => "🌤️",
        2 => "⛅",
        3 => "☁️",
        45 | 48 => "🌫️",
        51..=57 => "🌦️",
        61..=67 => "🌧️",
        71..=77 => "❄️",
        80..=82 => "🌧️",
        95..=99 => "⛈️",
        _ => "🌡️",
    }
}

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

fn json_str(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let i = s.find(&pat)? + pat.len();
    let rest = &s[i..];
    let end = rest.find('"').unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Ciudad por defecto según la zona horaria del sistema.
fn city_from_timezone() -> Option<String> {
    let out = Command::new("timedatectl")
        .args(["show", "-p", "Timezone", "--value"])
        .output()
        .ok()?;
    let tz = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(match tz.as_str() {
        "America/Bogota" => "Bogota".into(),
        "America/Mexico_City" => "Mexico City".into(),
        "America/Lima" => "Lima".into(),
        "America/Santiago" => "Santiago".into(),
        "America/Buenos_Aires" => "Buenos Aires".into(),
        "America/New_York" => "New York".into(),
        "Europe/Madrid" => "Madrid".into(),
        other => other.rsplit('/').next()?.replace('_', " "),
    })
}

/// Consulta geocoding + clima actual. Devuelve None si no hay red o curl falla.
pub fn fetch(city: Option<&str>) -> Option<Weather> {
    let city = city
        .map(str::to_string)
        .or_else(city_from_timezone)
        .unwrap_or_else(|| "Bogota".into());
    let geo = curl(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1",
        urlencode(&city)
    ))?;
    let lat = json_num(&geo, "latitude")?;
    let lon = json_num(&geo, "longitude")?;
    let name = json_str(&geo, "name").unwrap_or(city);
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m"
    );
    let all = curl(&url)?;
    let start = all.find("\"current\":{")? + "\"current\":".len();
    let end = all[start..]
        .find('}')
        .map(|e| start + e)
        .unwrap_or(all.len());
    let cur = &all[start..end];
    Some(Weather {
        city: name,
        temp_c: json_num(cur, "temperature_2m").unwrap_or(0.0),
        code: json_num(cur, "weather_code").unwrap_or(0.0) as i32,
        humidity: json_num(cur, "relative_humidity_2m").unwrap_or(0.0) as i32,
        wind_kmh: json_num(cur, "wind_speed_10m").unwrap_or(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_nums_and_strs() {
        let s = r#"{"name":"Bogota","latitude":4.71,"longitude":-74.07}"#;
        assert_eq!(json_num(s, "latitude"), Some(4.71));
        assert_eq!(json_num(s, "longitude"), Some(-74.07));
        assert_eq!(json_str(s, "name").as_deref(), Some("Bogota"));
        assert_eq!(json_num(s, "missing"), None);
    }

    #[test]
    fn emoji_known_codes() {
        assert_eq!(emoji(0), "☀️");
        assert_eq!(emoji(3), "☁️");
        assert_eq!(emoji(61), "🌧️");
    }
}
