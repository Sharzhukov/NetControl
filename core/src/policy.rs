//! Per-application rules shared by the transparent shaper and the desktop UI.
//!
//! A rule matches an executable by file name (`Teams.exe`), by full path
//! (`C:\Program Files\...\Teams.exe`) or with `*`/`?` wildcards
//! (`C:\Program Files\Microsoft Teams\*`). Matching is case-insensitive and
//! path separators are normalised, so the same rule works on every platform.
//!
//! Rules are evaluated in order and the first enabled match wins.
use crate::Profile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    /// Apply the referenced profile to this application's traffic.
    #[default]
    Shape,
    /// Drop every packet from this application.
    Block,
    /// Explicitly leave this application alone (useful before a wildcard rule).
    Bypass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRule {
    /// Executable name, path or wildcard pattern.
    pub app: String,
    pub action: RuleAction,
    /// Profile applied when `action` is `shape`.
    pub profile: String,
    pub enabled: bool,
}

impl Default for AppRule {
    fn default() -> Self {
        Self {
            app: String::new(),
            action: RuleAction::Shape,
            profile: "Direct".into(),
            enabled: true,
        }
    }
}

impl AppRule {
    pub fn validate(&self, profiles: &[Profile]) -> Result<(), String> {
        if self.app.trim().is_empty() {
            return Err("rule.app cannot be empty".into());
        }
        if self.action == RuleAction::Shape && !profiles.iter().any(|p| p.name == self.profile) {
            return Err(format!(
                "rule for {} references unknown profile {}",
                self.app, self.profile
            ));
        }
        Ok(())
    }
}

/// Lowercase, trim and unify separators so patterns compare reliably.
pub fn normalize_app(value: &str) -> String {
    value.trim().replace('\\', "/").to_lowercase()
}

/// True when `pattern` selects the given executable.
pub fn app_matches(pattern: &str, executable_path: Option<&str>, executable_name: &str) -> bool {
    let pattern = normalize_app(pattern);
    if pattern.is_empty() {
        return false;
    }
    let name = normalize_app(executable_name);
    let path = executable_path.map(normalize_app);
    matches_normalized(&pattern, path.as_deref(), &name)
}

/// Matching against inputs that were already passed through [`normalize_app`].
fn matches_normalized(pattern: &str, executable_path: Option<&str>, executable_name: &str) -> bool {
    if !executable_name.is_empty() && glob_match(pattern, executable_name) {
        return true;
    }
    match executable_path {
        Some(path) => glob_match(pattern, path),
        None => false,
    }
}

/// Minimal `*`/`?` glob matcher (no character classes).
///
/// Works on `&str` byte offsets instead of collecting `char` vectors, because
/// this runs for every captured packet.
fn glob_match(pattern: &str, text: &str) -> bool {
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        let next = pattern[p..].chars().next();
        let current = text[t..].chars().next().expect("t is a char boundary");
        match next {
            Some('?') => {
                p += 1;
                t += current.len_utf8();
            }
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if c == current => {
                p += c.len_utf8();
                t += current.len_utf8();
            }
            _ => match star {
                // Backtrack: let the last `*` swallow one more character.
                Some((star_p, star_t)) => {
                    let swallowed = text[star_t..]
                        .chars()
                        .next()
                        .expect("star_t is a char boundary");
                    p = star_p + 1;
                    t = star_t + swallowed.len_utf8();
                    star = Some((star_p, t));
                }
                None => return false,
            },
        }
    }
    pattern[p..].chars().all(|c| c == '*')
}

/// What the engine should do with one application's packets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision<'a> {
    Pass,
    Block,
    Shape(&'a Profile),
}

/// One rule with its pattern pre-normalised, so the packet path never has to
/// lowercase or allocate.
#[derive(Debug, Clone)]
struct CompiledRule {
    pattern: String,
    action: RuleAction,
    profile: String,
}

/// Immutable snapshot of the rules and profiles used by the packet engine.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    rules: Vec<CompiledRule>,
    profiles: HashMap<String, Profile>,
}

impl EngineConfig {
    pub fn new(rules: &[AppRule], profiles: &[Profile]) -> Self {
        Self {
            rules: rules
                .iter()
                .filter(|rule| rule.enabled)
                .map(|rule| CompiledRule {
                    pattern: normalize_app(&rule.app),
                    action: rule.action,
                    profile: rule.profile.clone(),
                })
                .filter(|rule| !rule.pattern.is_empty())
                .collect(),
            profiles: profiles
                .iter()
                .map(|profile| (profile.name.clone(), profile.clone()))
                .collect(),
        }
    }

    pub fn from_settings(settings: &crate::Settings) -> Self {
        Self::new(&settings.rules, &settings.profiles)
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Resolve the decision for one executable.
    pub fn decide(&self, executable_path: Option<&str>, executable_name: &str) -> Decision<'_> {
        let name = normalize_app(executable_name);
        let path = executable_path.map(normalize_app);
        self.decide_normalized(path.as_deref(), &name)
    }

    /// Resolve the decision for an executable whose path and name are already
    /// lowercased and separator-normalised (see [`normalize_app`]).
    ///
    /// The packet engine keeps such a cache so that deciding does not allocate.
    pub fn decide_normalized<'a>(
        &'a self,
        executable_path: Option<&str>,
        executable_name: &str,
    ) -> Decision<'a> {
        for rule in &self.rules {
            if !matches_normalized(&rule.pattern, executable_path, executable_name) {
                continue;
            }
            return match rule.action {
                RuleAction::Bypass => Decision::Pass,
                RuleAction::Block => Decision::Block,
                RuleAction::Shape => match self.profiles.get(&rule.profile) {
                    Some(profile) => Decision::Shape(profile),
                    None => Decision::Pass,
                },
            };
        }
        Decision::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, latency: u64) -> Profile {
        Profile {
            name: name.into(),
            latency_ms: latency,
            ..Profile::default()
        }
    }

    #[test]
    fn matches_bare_file_name_case_insensitively() {
        assert!(app_matches("Teams.exe", None, "TEAMS.EXE"));
        assert!(app_matches("teams.exe", None, "Teams.exe"));
        assert!(!app_matches("Teams.exe", None, "TeamsUpdate.exe"));
    }

    #[test]
    fn matches_full_windows_path_with_either_separator() {
        let path = r"C:\Program Files\Microsoft Teams\current\Teams.exe";
        assert!(app_matches(
            "c:/program files/microsoft teams/current/teams.exe",
            Some(path),
            "Teams.exe"
        ));
    }

    #[test]
    fn supports_wildcards() {
        assert!(app_matches("*.exe", None, "anything.exe"));
        assert!(app_matches("*teams*", None, "MSTeams_Helper.exe"));
        assert!(app_matches(
            r"C:\Games\*\game.exe",
            Some(r"C:\Games\A\game.exe"),
            "game.exe"
        ));
        assert!(!app_matches(
            r"C:\Games\*\game.exe",
            Some(r"C:\Other\A\game.exe"),
            "game.exe"
        ));
        assert!(app_matches("teams?.exe", None, "teams1.exe"));
    }

    #[test]
    fn wildcards_handle_multibyte_characters() {
        // Cyrillic paths are common on Windows and must not be split mid-char.
        assert!(app_matches(
            r"C:\Игры\*\game.exe",
            Some(r"C:\Игры\Шутер\game.exe"),
            "game.exe"
        ));
        assert!(app_matches("игр?.*", None, "Игры.exe"));
        assert!(!app_matches("игр?.*", None, "Игрушки.exe"));
    }

    #[test]
    fn first_matching_rule_wins() {
        let config = EngineConfig::new(
            &[
                AppRule {
                    app: "Teams.exe".into(),
                    action: RuleAction::Bypass,
                    profile: "Bad".into(),
                    enabled: true,
                },
                AppRule {
                    app: "*.exe".into(),
                    action: RuleAction::Shape,
                    profile: "Bad".into(),
                    enabled: true,
                },
            ],
            &[profile("Bad", 500)],
        );
        assert_eq!(config.decide(None, "Teams.exe"), Decision::Pass);
        assert_eq!(
            config.decide(None, "chrome.exe"),
            Decision::Shape(&profile("Bad", 500))
        );
    }

    #[test]
    fn block_action_wins_over_profile_lookup() {
        let config = EngineConfig::new(
            &[AppRule {
                app: "game.exe".into(),
                action: RuleAction::Block,
                profile: String::new(),
                enabled: true,
            }],
            &[],
        );
        assert_eq!(config.decide(None, "game.exe"), Decision::Block);
    }

    #[test]
    fn disabled_rules_are_ignored() {
        let config = EngineConfig::new(
            &[AppRule {
                app: "Teams.exe".into(),
                action: RuleAction::Block,
                profile: String::new(),
                enabled: false,
            }],
            &[],
        );
        assert!(config.is_empty());
        assert_eq!(config.decide(None, "Teams.exe"), Decision::Pass);
    }

    #[test]
    fn unconfigured_applications_pass_through() {
        let config = EngineConfig::new(&[], &[]);
        assert_eq!(config.decide(Some("/usr/bin/curl"), "curl"), Decision::Pass);
    }

    #[test]
    fn normalised_lookups_agree_with_the_slow_path() {
        let config = EngineConfig::new(
            &[AppRule {
                app: r"C:\Program Files\*\Teams.exe".into(),
                action: RuleAction::Shape,
                profile: "Bad".into(),
                enabled: true,
            }],
            &[profile("Bad", 250)],
        );
        let path = normalize_app(r"C:\Program Files\Microsoft Teams\Teams.exe");
        assert_eq!(
            config.decide_normalized(Some(&path), "teams.exe"),
            config.decide(
                Some(r"C:\Program Files\Microsoft Teams\Teams.exe"),
                "Teams.exe"
            )
        );
    }

    #[test]
    fn a_missing_profile_passes_instead_of_blocking() {
        let config = EngineConfig::new(
            &[AppRule {
                app: "Teams.exe".into(),
                action: RuleAction::Shape,
                profile: "Deleted".into(),
                enabled: true,
            }],
            &[],
        );
        assert_eq!(config.decide(None, "Teams.exe"), Decision::Pass);
    }
}
