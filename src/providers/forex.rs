// src/providers/forex.rs

use crate::activity::{Activity, ActivitySource};
use crate::core::Core; // Para reportar actividades

/// Servicio para obtener tasas de cambio (TRM).
pub struct Forex;

impl Forex {
    /// Obtiene la tasa actual de TRM.
    /// NOTA: La obtención real debe ser contra una API de datos.gov.co
    pub fn today() -> Option<(f64, f64)> {
        // Placeholder: Simula un cambio positivo y un valor actual
        Some((4000.0, 4015.5))
    }

    /// Obtiene la tasa de cambio para un día específico (ej. ayer).
    pub fn change() -> Option<(f64, f64)> {
        // Placeholder: Simula un cambio (ej. +0.5%)
        Some((0.005, 0.005))
    }
}