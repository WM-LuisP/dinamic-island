//! Procesos sin bloquear, apertura de apps y URLs, y formato de fechas y tamaños.
use gtk::{gio, glib, prelude::*};
use std::ffi::OsStr;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const TEAMS_APP: &str = "chrome-ompifgpmddkgmclendfeacglnodjjndh-Default";
pub const GITHUB_APP: &str = "chrome-mjoklplbddabcmpepnokjaffbmgbkkgg-Default";
pub const OUTLOOK_URL: &str = "https://outlook.office.com/mail/";

/// Lo actualiza la función «clock24» de la página «Más».
pub static H24: AtomicBool = AtomicBool::new(true);

pub fn mono() -> f64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    // +100: los «hace cuánto» con valor inicial 0 no deben parecer recientes al arrancar
    T0.get_or_init(Instant::now).elapsed().as_secs_f64() + 100.0
}

pub fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Corre `job` en un hilo auxiliar y `done` con su resultado en el hilo de GTK (sin exigir `Send` a `done`).
pub fn spawn_main<R, J, D>(job: J, done: D)
where R: Send + 'static, J: FnOnce() -> R + Send + 'static, D: FnOnce(R) + 'static {
    let (tx, rx) = glib::MainContext::channel::<R>(glib::Priority::DEFAULT_IDLE);
    let mut done = Some(done);
    rx.attach(None, move |r| { if let Some(d) = done.take() { d(r); } glib::ControlFlow::Break });
    std::thread::spawn(move || { let _ = tx.send(job()); });
}

/// Como `glib::idle_add_once`, pero para cierres no-`Send` que SÓLO corren en el hilo de GTK
/// (se lanza desde hilos auxiliares). Seguro porque el destino del cierre es siempre el hilo principal.
pub fn idle_once<F: FnOnce() + 'static>(f: F) {
    // el puntero viaja como `usize` (Send); el callback corre siempre una vez en el hilo principal
    let p = Box::into_raw(Box::new(f)) as usize;
    glib::idle_add_once(move || unsafe { let f = Box::from_raw(p as *mut F); f(); });
}

pub fn after(ms: u64, f: impl FnOnce() + 'static) {
    glib::timeout_add_local_once(Duration::from_millis(ms), f);
}

pub fn every(ms: u64, f: impl Fn() + 'static) {
    glib::timeout_add_local(Duration::from_millis(ms), move || {
        f();
        glib::ControlFlow::Continue
    });
}

pub fn has(cmd: &str) -> bool {
    glib::find_program_in_path(cmd).is_some()
}

/// Lanza un proceso sin bloquear: cb(ok, stdout, stderr). Los secretos van por `stdin`, nunca en argv.
pub fn run(argv: &[&str], stdin: Option<String>, cb: impl FnOnce(bool, &str, &str) + 'static) {
    let mut flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    if stdin.is_some() {
        flags |= gio::SubprocessFlags::STDIN_PIPE;
    }
    let launcher = gio::SubprocessLauncher::new(flags);
    launcher.setenv("LC_ALL", "C", true);
    let args: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
    match launcher.spawn(&args) {
        Err(e) => cb(false, "", &e.to_string()),
        Ok(p) => {
            let p2 = p.clone();
            p.communicate_utf8_async(stdin, None::<&gio::Cancellable>, move |r| match r {
                Ok((o, e)) => cb(p2.is_successful(), o.as_deref().unwrap_or(""), e.as_deref().unwrap_or("")),
                Err(e) => cb(false, "", &e.to_string()),
            });
        }
    }
}

/// Lanza y olvida (un hilo lo recoge para no dejar zombis).
pub fn spawn(argv: &[&str]) {
    if let Some((cmd, args)) = argv.split_first() {
        let child = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Ok(mut c) = child {
            std::thread::spawn(move || c.wait());
        }
    }
}

/// Ejecuta y espera (para llamar dentro de un hilo): entorno extra, tope de tiempo y salida capturada.
/// `None` si ni siquiera se pudo lanzar; si se agota el tiempo, mata el proceso.
pub fn exec(argv: &[&str], env: &[(&str, &str)], secs: u64) -> Option<(bool, String, String)> {
    exec_in(None, argv, env, secs)
}

/// Como [`exec`], pero lanzado dentro de `cwd` si se da.
pub fn exec_in(cwd: Option<&str>, argv: &[&str], env: &[(&str, &str)], secs: u64) -> Option<(bool, String, String)> {
    let mut cmd = Command::new(argv.first()?);
    cmd.args(&argv[1..]).envs(env.iter().copied()).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = cwd { cmd.current_dir(d); }
    let mut child = cmd.spawn().ok()?;
    fn pipe<T: std::io::Read + Send + 'static>(mut r: Option<T>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(ref mut r) = r {
                let _ = r.read_to_end(&mut b);
            }
            b
        })
    }
    let (t_out, t_err) = (pipe(child.stdout.take()), pipe(child.stderr.take()));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() >= Duration::from_secs(secs) => {
                let _ = child.kill();
                break child.wait().ok()?;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    };
    let text = |t: std::thread::JoinHandle<Vec<u8>>| t.join().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    Some((status.success(), text(t_out), text(t_err)))
}

/// Entrega `text` por la entrada estándar (portapapeles): no aparece en la línea de comandos.
pub fn spawn_stdin(argv: &[&str], text: &str) {
    let child = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut c) = child {
        let text = text.to_owned();
        std::thread::spawn(move || {
            if let Some(mut i) = c.stdin.take() {
                let _ = i.write_all(text.as_bytes());
            }
            let _ = c.wait();
        });
    }
}

/// Vigilantes que viven tanto como la isla: mueren con ella aunque la maten a la fuerza.
pub fn tied<'a>(argv: &[&'a str]) -> Vec<&'a str> {
    let mut v = if has("setpriv") { vec!["setpriv", "--pdeathsig", "TERM", "--"] } else { vec![] };
    v.extend_from_slice(argv);
    v
}

pub fn launch_desktop(entry: &str) -> bool {
    [entry.to_owned(), entry.to_lowercase()].iter().filter(|n| !n.is_empty()).any(|n| {
        let id = if n.ends_with(".desktop") { n.clone() } else { format!("{n}.desktop") };
        gio::DesktopAppInfo::new(&id).is_some_and(|i| i.launch(&[], gio::AppLaunchContext::NONE).is_ok())
    })
}

pub fn open_uri(uri: &str) {
    if gio::AppInfo::launch_default_for_uri(uri, gio::AppLaunchContext::NONE).is_err() {
        spawn(&["xdg-open", uri]);
    }
}

pub fn open_path(path: &std::path::Path) {
    open_uri(&gio::File::for_path(path).uri());
}

/// Solo https (o http a este equipo) y sin usuario:contraseña@; algunas URLs las escriben terceros.
pub fn safe_web_url(url: &str) -> bool {
    if url != url.trim() || url.chars().any(|c| c.is_control() || c == '\\') {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.contains('@') {
        return false;
    }
    let host = match auth.strip_prefix('[').and_then(|a| a.split_once(']')) {
        Some((h, _)) => h,
        None => auth.split(':').next().unwrap_or(""),
    }.to_lowercase();
    match scheme.to_lowercase().as_str() {
        "https" => !host.is_empty(),
        "http" => ["localhost", "127.0.0.1", "::1"].contains(&host.as_str()),
        _ => false,
    }
}

pub fn open_web(url: &str) -> bool {
    let ok = safe_web_url(url);
    if ok {
        open_uri(url);
    }
    ok
}

/// ¿El `desktop-entry` de un aviso es de la app que lo envió? Ese dato lo puede falsear cualquiera.
pub fn desktop_matches_app(desktop: &str, app: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    let d = desktop.strip_suffix(".desktop").unwrap_or(desktop);
    let (e, n) = (norm(d.rsplit('.').next().unwrap_or("")), norm(app));
    !e.is_empty() && !n.is_empty() && (n.contains(&e) || e.contains(&n))
}

pub fn play_sound(names: &[&str]) {
    for n in names {
        let snd = format!("/usr/share/sounds/freedesktop/stereo/{n}");
        if std::path::Path::new(&snd).exists() {
            match ["pw-play", "paplay"].into_iter().find(|c| has(c)) {
                Some(c) => spawn(&[c, &snd]),
                None => spawn(&["canberra-gtk-play", "-f", &snd]),
            }
            return;
        }
    }
}

// ── formato ──
pub fn fmt_secs(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn local(ts: f64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ts as i64).ok()
}

pub fn hm_at(ts: f64) -> String {
    let Some(t) = local(ts) else { return String::new() };
    let (h, m) = (t.hour(), t.minute());
    if H24.load(Ordering::Relaxed) {
        format!("{h:02}:{m:02}")
    } else {
        format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "am" } else { "pm" })
    }
}

pub fn hm() -> String {
    hm_at(wall())
}

/// «2026-12-10», en hora local.
pub fn today() -> String {
    day_of(wall())
}

fn day_of(ts: f64) -> String {
    local(ts).and_then(|t| t.format("%Y-%m-%d").ok()).map(Into::into).unwrap_or_default()
}

pub const DIAS: [&str; 7] = ["Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado", "Domingo"];
pub const MESES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

pub fn fecha() -> String {
    local(wall()).map_or(String::new(), |t| {
        format!("{} {} de {}", DIAS[t.day_of_week() as usize - 1], t.day_of_month(), MESES[t.month() as usize - 1])
    })
}

pub fn ago(ts: f64) -> String {
    match wall() - ts {
        d if d < 60.0 => "ahora".into(),
        d if d < 3600.0 => format!("hace {} min", (d / 60.0) as u32),
        _ => hm_at(ts),
    }
}

/// «2026-12-10T12:00:00Z» → segundos; `None` si no es una fecha ISO válida.
pub fn iso_ts(text: &str) -> Option<f64> {
    glib::DateTime::from_iso8601(text.trim(), None).ok().map(|d| d.to_unix() as f64)
}

/// «hace 5 min», «hace 3 h», «ayer», «hace 4 días», «13 nov»
pub fn ago_long(ts: f64) -> String {
    let d = wall() - ts;
    match (d / 86400.0) as i64 {
        _ if d < 60.0 => "ahora".into(),
        _ if d < 3600.0 => format!("hace {} min", (d / 60.0) as u32),
        0 => format!("hace {} h", (d / 3600.0) as u32),
        1 => "ayer".into(),
        n @ 2..7 => format!("hace {n} días"),
        _ => local(ts).map_or(String::new(), |t| format!("{} {}", t.day_of_month(), &MESES[t.month() as usize - 1][..3])),
    }
}

/// Cuántas marcas de tiempo son de hoy.
pub fn today_count(stamps: impl Iterator<Item = f64>) -> usize {
    let day = today();
    stamps.filter(|t| day_of(*t) == day).count()
}

/// Como [`today_count`] pero con marcas opcionales (sólo cuenta las que hay).
pub fn today_count_opt(stamps: impl Iterator<Item = Option<f64>>) -> usize { today_count(stamps.flatten()) }

pub fn bat_icon(pct: f64, charging: bool) -> String {
    let lvl = if pct > 85.0 { "full" } else if pct > 50.0 { "good" } else if pct > 20.0 { "low" } else { "caution" };
    format!("battery-{lvl}{}-symbolic", if charging { "-charging" } else { "" })
}

/// Campos de `nmcli -t`: separa por «:» sin escapar.
pub fn nm_split(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut it) = (vec![], String::new(), line.chars());
    while let Some(c) = it.next() {
        match c {
            '\\' => cur.extend(it.next()),
            ':' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

pub fn strip_markup(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        match rest[i..].find('>') {
            Some(j) if j > 1 => rest = &rest[i + j + 1..],
            _ => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    for (a, b) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&nbsp;", "\u{a0}"), ("&amp;", "&")] {
        out = out.replace(a, b);
    }
    out.trim().to_owned()
}

pub fn tz_city() -> String {
    std::fs::canonicalize("/etc/localtime").ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().replace('_', " ")))
        .unwrap_or_else(|| "Bogota".into())
}

/// Como el `round()` de Python (mitades al par), para que los porcentajes coincidan con el original.
pub fn pct(v: f64) -> i64 {
    (v * 100.0).round_ties_even() as i64
}

pub fn fetch_json(url: &str) -> Result<serde_json::Value, String> {
    let r = ureq::get(url).set("User-Agent", "isla-dinamica").timeout(Duration::from_secs(12)).call().map_err(|e| e.to_string())?;
    serde_json::from_str(&r.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub fn url_quote(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert!(safe_web_url("https://github.com/a/b"));
        assert!(safe_web_url("http://localhost:3000/"));
        for u in ["http://github.com", "file:///etc/passwd", "javascript:alert(1)", "https://u:p@x.com", "http://localhost@x.com", "http://localhost.x.com", "https://", " https://x.com"] {
            assert!(!safe_web_url(u), "{u}");
        }
    }

    #[test]
    fn textos() {
        assert_eq!(nm_split(r"Casa\:5G:802-11-wireless"), ["Casa:5G", "802-11-wireless"]);
        assert_eq!(strip_markup("<b>Hola</b> 1 &lt; 2 &amp;amp;"), "Hola 1 < 2 &amp;");
        assert_eq!(fmt_secs(3661.0), "1:01:01");
        assert!(!desktop_matches_app("org.telegram.desktop", "x"));
        assert!(desktop_matches_app("firefox.desktop", "Firefox"));
        assert!(!desktop_matches_app("konsole", "Correo"));
    }
}
