// Música vía MPRIS (D-Bus de sesión): Spotify, navegadores, VLC, mpv...
// Todo bloquea: llamar solo desde hilos de fondo, nunca desde el hilo de GTK.
use std::collections::HashMap;
use zbus::{Connection, OwnedVariant, Proxy};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const IFACE: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub player: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// Prioridad: el que suena; si ninguno, el pausado. (nombre, PlaybackStatus)
pub fn pick_player(players: &[(String, String)]) -> Option<&(String, String)> {
    players
        .iter()
        .find(|(_, s)| s == "Playing")
        .or_else(|| players.iter().find(|(_, s)| s == "Paused"))
}

async fn player_proxy<'a>(conn: &'a Connection, name: &str) -> zbus::Result<Proxy<'a>> {
    Proxy::new(conn, name.to_string(), PATH, IFACE).await
}

async fn now_playing_async(conn: &Connection) -> zbus::Result<Option<Track>> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    let mut players = Vec::new();
    for name in dbus.list_names().await? {
        if !name.starts_with(PREFIX) {
            continue;
        }
        let p = player_proxy(conn, &name).await?;
        let status: String = p.get_property("PlaybackStatus").await.unwrap_or_default();
        players.push((name.to_string(), status));
    }
    let Some((name, status)) = pick_player(&players) else {
        return Ok(None);
    };
    let p = player_proxy(conn, name).await?;
    let meta: HashMap<String, OwnedVariant> = p.get_property("Metadata").await.unwrap_or_default();
    let title = meta
        .get("xesam:title")
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    Ok(Some(Track {
        player: name.clone(),
        title: clean_title(&title).to_string(),
        artist,
        playing: status == "Playing",
    }))
}

/// Quita el contador de notificaciones que los navegadores anteponen: "(645) Canción".
pub fn clean_title(t: &str) -> &str {
    if let Some(rest) = t.strip_prefix('(') {
        if let Some((n, after)) = rest.split_once(") ") {
            if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
                return after;
            }
        }
    }
    t
}

pub fn session() -> Result<Connection, String> {
    zbus::block_on(Connection::session()).map_err(|e| format!("D-Bus sesión: {e}"))
}

pub fn now_playing(conn: &Connection) -> Result<Option<Track>, String> {
    zbus::block_on(now_playing_async(conn)).map_err(|e| format!("MPRIS: {e}"))
}

/// `method`: "PlayPause", "Next" o "Previous".
pub fn command(player: &str, method: &str) -> Result<(), String> {
    let conn = session()?;
    zbus::block_on(async {
        player_proxy(&conn, player).await?.call_method(method, &()).await?;
        Ok::<_, zbus::Error>(())
    })
    .map_err(|e| format!("MPRIS {method}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str, s: &str) -> (String, String) {
        (n.to_string(), s.to_string())
    }

    /// Requiere sesión gráfica: `cargo test live_mpris -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_mpris() {
        let conn = session().unwrap();
        println!("ahora suena: {:?}", now_playing(&conn).unwrap());
    }

    #[test]
    fn strips_notification_counter() {
        assert_eq!(clean_title("(645) Britney Spears - Gimme More"), "Britney Spears - Gimme More");
        assert_eq!(clean_title("(Live) Canción"), "(Live) Canción");
        assert_eq!(clean_title("Canción"), "Canción");
    }

    #[test]
    fn prefers_playing_then_paused() {
        let list = vec![p("a", "Paused"), p("b", "Playing"), p("c", "Stopped")];
        assert_eq!(pick_player(&list).unwrap().0, "b");
        let list = vec![p("a", "Stopped"), p("c", "Paused")];
        assert_eq!(pick_player(&list).unwrap().0, "c");
        assert!(pick_player(&[p("a", "Stopped")]).is_none());
    }
}
