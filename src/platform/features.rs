//! Funciones dependientes del escritorio (port de platform/features.py).
//! Cada módulo declara FEATURE = (título, [Method…]).

use crate::platform::chain::Method;
use crate::platform::desktop::Desktop;
use std::sync::OnceLock;

/// Una función que depende del escritorio.
#[derive(Debug, Clone)]
pub struct Feature {
    pub title: String,
    pub methods: Vec<Method>,
}

impl Feature {
    pub fn new(title: &str, methods: Vec<Method>) -> Self {
        Self { title: title.into(), methods }
    }
}

pub mod notify;
pub mod dnd;
pub mod lock;
pub mod screen;
pub mod idle;
pub mod clipboard;
pub mod capture;
pub mod record;
pub mod appearance;
pub mod session;
pub mod audio;