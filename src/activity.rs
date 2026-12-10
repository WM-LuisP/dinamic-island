// src/activity.rs

#[derive(Debug, Clone)]
pub enum ActivitySource {
    System,
    Media,
    Notification,
    Timer,
    Repo,
    Port,
    Token,
}

#[derive(Debug, Clone)]
pub struct Activity {
    pub source: ActivitySource,
    pub priority: u8, // 1 es más alta prioridad que 5
    pub title: String,
    pub detail: String,
    // Aquí irían métricas específicas si es necesario (ej: cpu_percent)
}

impl Activity {
    pub fn new(source: ActivitySource, priority: u8, title: String, detail: String) -> Self {
        Activity { source, priority, title, detail }
    }
}