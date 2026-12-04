//! Transparent per-application packet shaping.
//!
//! The Windows implementation captures packets with WinDivert, resolves the
//! owning process for every flow and applies the matching rule. Because it
//! works at the IP layer it also covers UDP, which is what call media in
//! Microsoft Teams, Discord or games uses. Nothing is redirected: packets are
//! delayed, dropped, duplicated or paced in place.
//!
//! Other platforms report the engine as unsupported and keep the explicit
//! SOCKS5 proxy as the only conditioning path.
use serde::Serialize;

#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod flows;
#[cfg(windows)]
mod packet;
#[cfg(windows)]
mod windivert;

#[cfg(windows)]
use engine as imp;

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
use stub as imp;

/// Counters collected by the packet engine since it was started.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ShaperStats {
    pub inspected: u64,
    pub shaped: u64,
    pub dropped: u64,
    pub delayed: u64,
    pub duplicated: u64,
    pub unknown_process: u64,
}

/// Result of probing the host without starting the engine.
#[derive(Debug, Clone, Serialize)]
pub struct Probe {
    pub elevated: bool,
    /// Directory that contains `WinDivert.dll`, when it was found.
    pub driver_path: Option<String>,
    pub error: Option<String>,
}

/// What the desktop UI needs to render the interception panel.
#[derive(Debug, Clone, Serialize)]
pub struct InterceptionStatus {
    pub supported: bool,
    pub running: bool,
    pub engine: String,
    pub elevated: bool,
    pub requires_admin: bool,
    pub driver_found: bool,
    pub driver_path: Option<String>,
    pub message: String,
    pub message_en: String,
    pub stats: ShaperStats,
}

/// Diagnostics for the `netcontrol doctor` command.
#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub supported: bool,
    pub elevated: bool,
    pub driver_path: Option<String>,
    pub driver_loaded: bool,
    pub driver_sys_found: bool,
    pub can_open: bool,
    pub message: String,
}

/// A running interception session.
pub struct ShaperHandle(imp::ShaperHandle);

impl ShaperHandle {
    pub fn stop(&mut self) {
        self.0.stop();
    }

    pub fn stats(&self) -> ShaperStats {
        self.0.stats()
    }

    /// Apply new rules without restarting the engine.
    pub fn update(&self, settings: &crate::Settings) {
        self.0.update(settings);
    }
}

pub fn start(settings: &crate::Settings) -> Result<ShaperHandle, String> {
    imp::start(settings).map(ShaperHandle)
}

pub fn probe() -> Probe {
    imp::probe()
}

pub fn doctor() -> DoctorReport {
    imp::doctor()
}

/// Build the status object shown in the UI.
pub fn status(running: Option<&ShaperHandle>) -> InterceptionStatus {
    let probe = probe();
    let stats = running.map(ShaperHandle::stats).unwrap_or_default();
    let running_now = running.is_some();
    let driver_found = probe.driver_path.is_some();
    let (message, message_en) = if !cfg!(windows) {
        (
            "Прозрачный перехват реализован только для Windows (WinDivert). Используйте явный SOCKS5.".into(),
            "Transparent interception is implemented for Windows only (WinDivert). Use the explicit SOCKS5 proxy.".into(),
        )
    } else {
        match (&probe.error, driver_found, probe.elevated) {
            (Some(error), _, _) => (error.clone(), error.clone()),
            (None, false, _) => (
                "WinDivert.dll не найден. Запустите scripts/fetch-windivert.ps1 или положите WinDivert.dll и WinDivert64.sys рядом с приложением.".into(),
                "WinDivert.dll was not found. Run scripts/fetch-windivert.ps1 or place WinDivert.dll and WinDivert64.sys next to the app.".into(),
            ),
            (None, true, false) => (
                "Нужны права администратора: без них драйвер WinDivert не загрузится.".into(),
                "Administrator rights are required: the WinDivert driver cannot load without them.".into(),
            ),
            (None, true, true) => (
                "Готово: перехват можно запускать.".into(),
                "Ready: interception can be started.".into(),
            ),
        }
    };
    InterceptionStatus {
        supported: cfg!(windows),
        running: running_now,
        engine: if cfg!(windows) {
            "windivert".into()
        } else {
            "unavailable".into()
        },
        elevated: probe.elevated,
        requires_admin: cfg!(windows),
        driver_found,
        driver_path: probe.driver_path,
        message,
        message_en,
        stats,
    }
}
