//! Fallback used on platforms without a transparent engine.
use super::{DoctorReport, Probe, ShaperStats};
use crate::Settings;

const MESSAGE: &str =
    "Transparent packet shaping is only implemented for Windows (WinDivert). Use the explicit SOCKS5 proxy on this platform.";

pub struct ShaperHandle {
    stats: ShaperStats,
}

impl ShaperHandle {
    pub fn stop(&mut self) {}

    pub fn stats(&self) -> ShaperStats {
        self.stats
    }

    pub fn update(&self, _settings: &Settings) {}
}

pub fn start(_settings: &Settings) -> Result<ShaperHandle, String> {
    Err(MESSAGE.into())
}

pub fn probe() -> Probe {
    Probe {
        elevated: crate::process::is_elevated(),
        driver_path: None,
        error: Some(MESSAGE.into()),
    }
}

pub fn doctor() -> DoctorReport {
    DoctorReport {
        supported: false,
        elevated: crate::process::is_elevated(),
        driver_path: None,
        driver_loaded: false,
        driver_sys_found: false,
        can_open: false,
        message: MESSAGE.into(),
    }
}
