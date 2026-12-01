//! NetControl's portable core. Traffic conditioning currently applies only to
//! TCP connections routed explicitly through the local SOCKS5 proxy.
use serde::{Deserialize, Serialize};
use std::{env, fs, net::SocketAddr, path::Path, path::PathBuf, time::Duration};

pub mod adapters;
pub mod process;
pub mod proxy;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub listen: String,
    pub profiles: Vec<Profile>,
    pub active_profile: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// One-time startup delay per direction, applied to the first stream chunk.
    pub latency_ms: u64,
    /// Per-chunk delay variation, uniformly selected from 0..=jitter_ms.
    pub jitter_ms: u64,
    /// Probability (0..=100) of dropping a read chunk. TCP retransmits; this is
    /// not equivalent to dropping IP packets.
    pub loss_percent: u8,
    /// Maximum bytes per second in each direction; zero means unlimited.
    pub max_bytes_per_second: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:1080".into(),
            active_profile: "Direct".into(),
            profiles: vec![Profile::default()],
        }
    }
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "Direct".into(),
            latency_ms: 0,
            jitter_ms: 0,
            loss_percent: 0,
            max_bytes_per_second: 0,
        }
    }
}
impl Profile {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Profile name cannot be empty".into());
        }
        if self.loss_percent > 100 {
            return Err("loss_percent must be between 0 and 100".into());
        }
        if self.latency_ms > 60_000 || self.jitter_ms > 60_000 {
            return Err("latency and jitter must not exceed 60000 ms".into());
        }
        Ok(())
    }
    pub fn delay(&self) -> Duration {
        Duration::from_millis(self.latency_ms)
    }
}
impl Settings {
    pub fn default_path() -> PathBuf {
        if let Some(path) = env::var_os("NETCONTROL_CONFIG") {
            return PathBuf::from(path);
        }
        #[cfg(windows)]
        {
            env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("NetControl")
                .join("config.toml")
        }
        #[cfg(not(windows))]
        {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config/netcontrol/config.toml")
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let content =
            fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let settings: Self =
            toml::from_str(&content).map_err(|e| format!("parse {}: {e}", path.display()))?;
        settings.validate()?;
        Ok(settings)
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
    }
    pub fn validate(&self) -> Result<(), String> {
        let addr: SocketAddr = self
            .listen
            .parse()
            .map_err(|_| "listen must be a valid socket address".to_owned())?;
        if !addr.ip().is_loopback() {
            return Err("SOCKS proxy must bind to a loopback address".into());
        }
        if self.profiles.is_empty() {
            return Err("at least one profile is required".into());
        }
        for p in &self.profiles {
            p.validate()?;
        }
        if !self.profiles.iter().any(|p| p.name == self.active_profile) {
            return Err("active_profile must match a configured profile".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_non_loopback_listener() {
        let s = Settings {
            listen: "0.0.0.0:1080".into(),
            ..Settings::default()
        };
        assert!(s.validate().is_err());
    }
    #[test]
    fn validates_loss_range() {
        let p = Profile {
            loss_percent: 101,
            ..Profile::default()
        };
        assert!(p.validate().is_err());
    }
    #[test]
    fn default_configuration_is_valid() {
        assert!(Settings::default().validate().is_ok());
    }
}
