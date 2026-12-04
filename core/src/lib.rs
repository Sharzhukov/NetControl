//! NetControl's portable core.
//!
//! Two conditioning paths are implemented:
//!
//! * an explicit SOCKS5 TCP proxy that works on macOS, Windows and Linux;
//! * transparent per-application packet shaping through WinDivert on Windows,
//!   which also covers UDP traffic (for example call media in Microsoft Teams).
//!
//! Nothing here silently rewrites system settings, installs a service or
//! touches firewall rules. The transparent engine only runs while it is
//! explicitly started and stops as soon as the process exits.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env, fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::Duration,
};

pub mod adapters;
pub mod divert;
pub mod policy;
pub mod process;
pub mod proxy;
pub mod shape;

pub use policy::{AppRule, RuleAction};

/// Default loopback listener for the explicit SOCKS5 proxy.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:1080";
/// Close a proxied connection after this many seconds without traffic.
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;
/// Upper bound on concurrent proxied connections.
pub const DEFAULT_MAX_CONNECTIONS: usize = 512;
/// Highest accepted latency or jitter value, in milliseconds.
pub const MAX_DELAY_MS: u64 = 60_000;
/// Highest accepted throughput limit, in bytes per second.
pub const MAX_BYTES_PER_SECOND: u64 = 100_000_000_000;
/// Highest accepted idle timeout, in seconds.
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 86_400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Loopback address the SOCKS5 listener binds to.
    pub listen: String,
    pub profiles: Vec<Profile>,
    pub active_profile: String,
    /// Per-application rules used by the transparent packet shaper.
    pub rules: Vec<AppRule>,
    /// Idle timeout for proxied connections; zero disables the timeout.
    pub idle_timeout_secs: u64,
    /// Maximum number of concurrent proxied connections.
    pub max_connections: usize,
    /// Remember whether the user asked for transparent interception.
    pub interception_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// One-time startup delay per direction, applied to the first stream chunk
    /// in proxy mode. In packet mode it is added to every packet.
    pub latency_ms: u64,
    /// Per-chunk delay variation, uniformly selected from 0..=jitter_ms.
    pub jitter_ms: u64,
    /// Probability (0..=100) of dropping a read chunk in proxy mode. In packet
    /// mode it drops whole IP packets, which is real loss.
    pub loss_percent: u8,
    /// Probability (0..=100) of duplicating a packet in packet mode.
    pub duplicate_percent: u8,
    /// Maximum bytes per second in each direction; zero means unlimited.
    pub max_bytes_per_second: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            listen: DEFAULT_LISTEN.into(),
            active_profile: "Direct".into(),
            profiles: vec![Profile::default()],
            rules: Vec::new(),
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            max_connections: DEFAULT_MAX_CONNECTIONS,
            interception_enabled: false,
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
            duplicate_percent: 0,
            max_bytes_per_second: 0,
        }
    }
}

impl Profile {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Profile name cannot be empty".into());
        }
        if self.name.len() > 64 {
            return Err("Profile name must be 64 characters or fewer".into());
        }
        if self.loss_percent > 100 {
            return Err("loss_percent must be between 0 and 100".into());
        }
        if self.duplicate_percent > 100 {
            return Err("duplicate_percent must be between 0 and 100".into());
        }
        if self.latency_ms > MAX_DELAY_MS || self.jitter_ms > MAX_DELAY_MS {
            return Err(format!(
                "latency and jitter must not exceed {MAX_DELAY_MS} ms"
            ));
        }
        if self.max_bytes_per_second > MAX_BYTES_PER_SECOND {
            return Err(format!(
                "max_bytes_per_second must not exceed {MAX_BYTES_PER_SECOND}"
            ));
        }
        Ok(())
    }

    /// Startup delay for the first stream chunk in proxy mode.
    pub fn delay(&self) -> Duration {
        Duration::from_millis(self.latency_ms)
    }

    /// True when the profile does not change traffic at all.
    pub fn is_transparent(&self) -> bool {
        self.latency_ms == 0
            && self.jitter_ms == 0
            && self.loss_percent == 0
            && self.duplicate_percent == 0
            && self.max_bytes_per_second == 0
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

    /// Load the configuration, falling back to defaults while reporting the
    /// problem. The desktop UI stays usable and can repair the file.
    pub fn load_or_default(path: &Path) -> (Self, Option<String>) {
        if !path.exists() {
            return (Self::default(), None);
        }
        match Self::load(path) {
            Ok(settings) => (settings, None),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    /// Write the configuration atomically: a sibling temporary file is
    /// replaced into place so a crash cannot leave a truncated config behind.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let temporary = path.with_extension("toml.tmp");
        fs::write(&temporary, text).map_err(|e| format!("write {}: {e}", temporary.display()))?;
        fs::rename(&temporary, path).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Create the default configuration without clobbering an existing file.
    /// Returns `true` when a new file was written.
    pub fn init(path: &Path, force: bool) -> Result<bool, String> {
        if path.exists() && !force {
            return Ok(false);
        }
        if force && path.exists() {
            let backup = path.with_extension("toml.bak");
            let _ = fs::copy(path, &backup);
        }
        Self::default().save(path)?;
        Ok(true)
    }

    /// Move an unreadable configuration aside and write defaults.
    pub fn reset(path: &Path) -> Result<PathBuf, String> {
        let backup = path.with_extension("toml.bak");
        if path.exists() {
            fs::rename(path, &backup).map_err(|e| format!("backup {}: {e}", backup.display()))?;
        }
        Self::default().save(path)?;
        Ok(backup)
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.name == name)
    }

    pub fn active_profile_value(&self) -> &Profile {
        self.profile(&self.active_profile)
            .unwrap_or(&self.profiles[0])
    }

    pub fn idle_timeout(&self) -> Option<Duration> {
        if self.idle_timeout_secs == 0 {
            None
        } else {
            Some(Duration::from_secs(self.idle_timeout_secs))
        }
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
        let mut names = HashSet::new();
        for profile in &self.profiles {
            profile.validate()?;
            if !names.insert(profile.name.as_str()) {
                return Err(format!("duplicate profile name: {}", profile.name));
            }
        }
        if !names.contains(self.active_profile.as_str()) {
            return Err("active_profile must match a configured profile".into());
        }
        if self.idle_timeout_secs > MAX_IDLE_TIMEOUT_SECS {
            return Err(format!(
                "idle_timeout_secs must not exceed {MAX_IDLE_TIMEOUT_SECS}"
            ));
        }
        if self.max_connections == 0 || self.max_connections > 65_535 {
            return Err("max_connections must be between 1 and 65535".into());
        }
        let mut apps = HashSet::new();
        for rule in &self.rules {
            rule.validate(&self.profiles)?;
            if !apps.insert(policy::normalize_app(&rule.app)) {
                return Err(format!("duplicate application rule: {}", rule.app));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_loopback_listener() {
        let settings = Settings {
            listen: "0.0.0.0:1080".into(),
            ..Settings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn validates_loss_range() {
        let profile = Profile {
            loss_percent: 101,
            ..Profile::default()
        };
        assert!(profile.validate().is_err());
    }

    #[test]
    fn validates_duplicate_range() {
        let profile = Profile {
            duplicate_percent: 101,
            ..Profile::default()
        };
        assert!(profile.validate().is_err());
    }

    #[test]
    fn default_configuration_is_valid() {
        assert!(Settings::default().validate().is_ok());
    }

    #[test]
    fn rejects_duplicate_profile_names() {
        let mut settings = Settings::default();
        settings.profiles.push(Profile::default());
        assert!(settings.validate().is_err());
    }

    #[test]
    fn rejects_rule_with_unknown_profile() {
        let mut settings = Settings::default();
        settings.rules.push(AppRule {
            app: "Teams.exe".into(),
            action: RuleAction::Shape,
            profile: "Missing".into(),
            enabled: true,
        });
        assert!(settings.validate().is_err());
    }

    #[test]
    fn rule_targeting_existing_profile_is_valid() {
        let mut settings = Settings::default();
        settings.rules.push(AppRule {
            app: "Teams.exe".into(),
            action: RuleAction::Shape,
            profile: "Direct".into(),
            enabled: true,
        });
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn old_configuration_without_new_fields_still_parses() {
        let settings: Settings = toml::from_str(
            r#"
            listen = "127.0.0.1:1080"
            active_profile = "Direct"

            [[profiles]]
            name = "Direct"
            latency_ms = 0
            jitter_ms = 0
            loss_percent = 0
            max_bytes_per_second = 0
            "#,
        )
        .expect("legacy config must parse");
        assert_eq!(settings.idle_timeout_secs, DEFAULT_IDLE_TIMEOUT_SECS);
        assert!(settings.rules.is_empty());
        assert_eq!(settings.profiles[0].duplicate_percent, 0);
    }

    #[test]
    fn init_does_not_overwrite_existing_file() {
        let directory =
            std::env::temp_dir().join(format!("netcontrol-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");
        std::fs::write(
            &path,
            "listen = \"127.0.0.1:1090\"\nactive_profile = \"Direct\"\n",
        )
        .unwrap();
        assert!(!Settings::init(&path, false).unwrap());
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains("1090"));
        std::fs::remove_dir_all(&directory).ok();
    }
}
