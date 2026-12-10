//! Ciclo pomodoro (trabajo y descansos), sin interfaz.
use crate::util::mono;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Work,
    Short,
    Long,
}

impl Phase {
    pub fn key(self) -> &'static str {
        match self {
            Phase::Work => "work",
            Phase::Short => "short",
            Phase::Long => "long",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Phase::Work => "Enfoque",
            Phase::Short => "Descanso",
            Phase::Long => "Descanso largo",
        }
    }
    pub fn accent(self) -> &'static str {
        if self == Phase::Work { "red" } else { "green" }
    }
}

pub struct Pomodoro {
    pub phase: Phase,
    pub running: bool,
    pub active: bool,
    pub done: i64,
    end: f64,
    remaining: f64,
    /// minutos de cada fase, cada cuántas sesiones va el descanso largo, y si sigue sola
    pub work: i64,
    pub short: i64,
    pub long: i64,
    pub every: i64,
    pub auto: bool,
}

impl Pomodoro {
    pub fn new(c: &serde_json::Value) -> Self {
        let n = |k: &str, d| c[k].as_i64().unwrap_or(d).max(1);
        let work = n("work", 25);
        Self { phase: Phase::Work, running: false, active: false, done: 0, end: 0.0, remaining: work as f64 * 60.0, work,
               short: n("short", 5), long: n("long", 15), every: n("every", 4), auto: c["auto"].as_bool().unwrap_or(true) }
    }

    pub fn minutes(&self, p: Phase) -> i64 {
        match p {
            Phase::Work => self.work,
            Phase::Short => self.short,
            Phase::Long => self.long,
        }
    }

    pub fn length(&self, p: Phase) -> f64 {
        self.minutes(p) as f64 * 60.0
    }

    pub fn left(&self) -> f64 {
        if self.running { (self.end - mono()).max(0.0) } else { self.remaining }
    }

    pub fn start(&mut self) {
        if !self.running {
            self.end = mono() + self.remaining;
            self.running = true;
            self.active = true;
        }
    }

    pub fn toggle(&mut self) {
        if self.running {
            self.remaining = self.left();
            self.running = false;
        } else {
            self.start();
        }
    }

    pub fn reset(&mut self) {
        self.phase = Phase::Work;
        self.running = false;
        self.active = false;
        self.done = 0;
        self.remaining = self.length(Phase::Work);
    }

    pub fn skip(&mut self) {
        self.advance(false);
    }

    /// La fase que acaba de terminar, si terminó.
    pub fn tick(&mut self) -> Option<Phase> {
        let prev = self.phase;
        (self.running && mono() >= self.end).then(|| {
            self.advance(true);
            prev
        })
    }

    fn advance(&mut self, finished: bool) {
        let was = self.running;
        self.phase = match self.phase {
            Phase::Work => {
                self.done += 1;
                if self.done % self.every == 0 { Phase::Long } else { Phase::Short }
            }
            p => {
                if p == Phase::Long {
                    self.done = 0;
                }
                Phase::Work
            }
        };
        self.running = false;
        self.remaining = self.length(self.phase);
        if self.auto && (finished || was) {
            self.start();
        }
    }

    pub fn set(&mut self, key: &str, v: i64) {
        match key {
            "work" => self.work = v,
            "short" => self.short = v,
            "long" => self.long = v,
            _ => self.every = v,
        }
        if !self.running && key == self.phase.key() {
            self.remaining = self.length(self.phase);
        }
    }

    pub fn cycle_text(&self) -> String {
        let n = if self.phase == Phase::Long { self.every } else { self.done % self.every + (self.phase == Phase::Work) as i64 };
        format!("Sesión {n} de {}", self.every)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ciclo() {
        let mut p = Pomodoro::new(&serde_json::json!({"every": 2, "auto": false}));
        assert_eq!(p.cycle_text(), "Sesión 1 de 2");
        p.skip();
        assert_eq!((p.phase, p.running, p.left()), (Phase::Short, false, 300.0));
        p.skip();
        p.skip();
        assert_eq!((p.phase, p.cycle_text().as_str()), (Phase::Long, "Sesión 2 de 2"));
        p.skip();
        assert_eq!((p.phase, p.done), (Phase::Work, 0));
        p.set("work", 10);
        assert_eq!(p.left(), 600.0);
        p.auto = true;
        p.skip(); // en pausa: saltar no arranca sola
        assert!(!p.running);
        p.toggle();
        p.skip();
        assert!(p.running && p.active);
    }
}
