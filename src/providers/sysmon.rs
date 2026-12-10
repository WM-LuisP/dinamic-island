// src/providers/sysmon.rs

use std::fs;
use std::process::Command;
use crate::activity::{Activity, ActivitySource};

/// Estructura para datos del sistema (solo para lectura interna)
pub struct SystemMetrics {
    pub cpu_usage_percent: f64,
    pub ram_used_mb: u64,
    pub total_ram_mb: u64,
    pub mic_active: bool,
    pub camera_active: bool,
}

/// Obtiene las métricas del sistema leyendo /proc
fn get_system_metrics() -> Result<SystemMetrics, String> {
    // *** PLACEHOLDERS ***
    let cpu_usage = 15.0; 

    // 2. RAM Usage
    let (total, used) = get_ram_usage()?;

    // 3. Audio/Video Activity
    let mic_active = is_mic_active()?;
    let camera_active = is_camera_active()?;

    Ok(SystemMetrics {
        cpu_usage_percent: cpu_usage,
        ram_used_mb: used,
        total_ram_mb: total,
        mic_active,
        camera_active,
    })
}

fn get_ram_usage() -> Result<(u64, u64), String> {
    let content = fs::read_to_string("/proc/meminfo")
        .map_err(|e| format!("Error reading /proc/meminfo: {}", e))?;

    let mut total: u64 = 0;
    let mut available: u64 = 0;

    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let value = parts[1].parse::<u64>().unwrap_or(0);
            if line.starts_with("MemTotal:") {
                total = value;
            } else if line.starts_with("MemAvailable:") {
                available = value;
            }
        }
    }
    // RAM Usada = Total - Available
    Ok((total, total.saturating_sub(available)))
}

fn is_mic_active() -> Result<bool, String> {
    let output = Command::new("pactl").args(&["list", "short", "sources"]).output()
        .map_err(|e| format!("Error running pactl: {}", e))?;

    Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("RUNNING"))
}

fn is_camera_active() -> Result<bool, String> {
    let output = Command::new("fuser").args(&["/dev/video0"]).output()
        .map_err(|e| format!("Error running fuser: {}", e))?;

    Ok(output.status.success())
}

/// Reporta las actividades detectadas por el sistema.
pub fn report_system_activities() -> Result<Vec<Activity>, String> {
    match get_system_metrics() {
        Ok(metrics) => {
            let mut activities = Vec::new();
            
            // Alertas de uso
            if metrics.mic_active {
                activities.push(Activity::new(ActivitySource::System, 1, "Mic Activo".to_string(), "Grabación activa detectada".to_string()));
            }
            if metrics.camera_active {
                activities.push(Activity::new(ActivitySource::System, 1, "Cámara Activa".to_string(), "Videocámara en uso detectada".to_string()));
            }

            // Alerta de RAM > 90% (Límite seguro)
            if metrics.total_ram_mb > 0 {
                let usage_percent = (metrics.ram_used_mb as f64 / metrics.total_ram_mb as f64) * 100.0;
                if usage_percent > 90.0 {
                    activities.push(Activity::new(ActivitySource::System, 2, "RAM Crítica (>90%)".to_string(), format!("Uso actual: {:.1}% de {}MB", usage_percent, metrics.total_ram_mb)));
                }
            }

            Ok(activities)
        }
        Err(e) => Err(e),
    }
}