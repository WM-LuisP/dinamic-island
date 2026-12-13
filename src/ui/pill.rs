//! Qué muestra la píldora cerrada: el primero activo según prioridad (espejo de `ui/pill.py`).


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PillState {
    pub alert: bool,
    pub card_hold: bool,
    pub hover: bool,
    pub presence_warning: bool,
    pub event: bool,
    pub activities: Vec<&'static str>,
    pub playing: bool,
    pub pomodoro: bool,
    pub recording: bool,
    pub timer: bool,
    /// hay consumo de tokens registrado (agentes activos)
    pub tokens_activity: bool,
}

macro_rules! tiene {
    ($act:literal) => {
        |s: &PillState| s.activities.contains(&$act)
    };
}

pub type PillRule = (&'static str, fn(&PillState) -> bool);

/// (clave, condición) en orden de prioridad; gana la primera que se cumple.
pub const PILL_ORDER: &[PillRule] = &[
    ("alert", |s| s.alert),
    ("card_hold", |s| s.card_hold),
    ("expanded", |s| s.hover),
    ("presence", |s| s.presence_warning),
    ("event", |s| s.event),
    ("call", tiene!("call")),
    ("tokens", |s| s.tokens_activity),
    ("media", |s| s.playing),
    ("pomodoro", |s| s.pomodoro),
    ("recording", |s| s.recording),
    ("reminder", tiene!("reminder")),
    ("deploy", tiene!("deploy")),
    ("download", tiene!("download")),
    ("audio", tiene!("audio")),
    ("timer", |s| s.timer),
    ("idle", |_| true),
];

/// Clave de lo que toca mostrar; siempre devuelve algo («idle» al final).
pub fn pick_pill(state: &PillState) -> &'static str {
    PILL_ORDER
        .iter()
        .find_map(|(key, cond)| cond(state).then_some(*key))
        .expect("la última condición siempre es cierta")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prioridad() {
        let mut s = PillState::default();
        assert_eq!(pick_pill(&s), "idle");
        s.timer = true;
        s.activities = vec!["download", "deploy"];
        assert_eq!(pick_pill(&s), "deploy");
        s.playing = true;
        s.activities.push("call");
        assert_eq!(pick_pill(&s), "call");
        s.event = true;
        assert_eq!(pick_pill(&s), "event");
        s.hover = true;
        assert_eq!(pick_pill(&s), "expanded");
        s.alert = true;
        assert_eq!(pick_pill(&s), "alert");
    }
}
