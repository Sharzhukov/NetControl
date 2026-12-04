use netcontrol_core::{adapters, divert, policy, process, proxy, AppRule, Profile, RuleAction, Settings};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};
use tauri::State;

struct AppState {
    settings_path: PathBuf,
    settings: Mutex<Settings>,
    proxy: Mutex<Option<proxy::ProxyServer>>,
    shaper: Mutex<Option<divert::ShaperHandle>>,
    config_error: Mutex<Option<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppSnapshot {
    settings: Settings,
    /// SOCKS5 listener state.
    running: bool,
    /// Transparent per-application shaping state.
    shaper: divert::InterceptionStatus,
    platform: adapters::PlatformStatus,
    /// Set when the configuration file could not be read; the UI offers a reset.
    config_error: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex
        .lock()
        .map_err(|_| "Application state is unavailable".to_owned())
}

fn settings_path() -> PathBuf {
    Settings::default_path()
}

/// Validate, then write atomically so a crash cannot truncate the config.
fn persist_settings(path: &Path, settings: &Settings) -> Result<(), String> {
    settings.validate()?;
    settings.save(path)
}

fn snapshot(state: &State<'_, AppState>) -> Result<AppSnapshot, String> {
    let settings = lock(&state.settings)?.clone();
    let running = lock(&state.proxy)?
        .as_ref()
        .is_some_and(proxy::ProxyServer::is_running);
    let shaper_guard = lock(&state.shaper)?;
    let shaper = divert::status(shaper_guard.as_ref());
    drop(shaper_guard);
    let config_error = lock(&state.config_error)?.clone();
    Ok(AppSnapshot {
        settings,
        running,
        shaper,
        platform: adapters::status(),
        config_error,
    })
}

fn profile_named(settings: &Settings, name: &str) -> Result<Profile, String> {
    settings
        .profiles
        .iter()
        .find(|profile| profile.name == name)
        .cloned()
        .ok_or_else(|| format!("Unknown profile: {name}"))
}

#[tauri::command]
fn get_app_snapshot(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    snapshot(&state)
}

#[tauri::command]
fn list_processes() -> Result<process::ProcessSnapshot, String> {
    process::list()
}

#[tauri::command]
fn start_proxy(profile_name: String, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let settings = lock(&state.settings)?;
    let profile = profile_named(&settings, &profile_name)?;
    let mut proxy_slot = lock(&state.proxy)?;
    if proxy_slot.as_ref().is_some_and(proxy::ProxyServer::is_running) {
        return Err("The SOCKS5 proxy is already running".into());
    }
    *proxy_slot = Some(proxy::start(
        &settings.listen,
        profile,
        proxy::ProxyOptions {
            idle_timeout: settings.idle_timeout(),
            max_connections: settings.max_connections,
        },
    )?);
    drop(proxy_slot);
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn stop_proxy(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    lock(&state.proxy)?.take();
    snapshot(&state)
}

#[tauri::command]
fn start_interception(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    let mut shaper_slot = lock(&state.shaper)?;
    if shaper_slot.is_some() {
        return Err("Interception is already running".into());
    }
    let handle = divert::start(&settings)?;
    *shaper_slot = Some(handle);
    settings.interception_enabled = true;
    let _ = persist_settings(&state.settings_path, &settings);
    drop(shaper_slot);
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn stop_interception(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    // Lock order is always settings -> shaper (see `start_interception`);
    // the handle is dropped only after both locks are released, because
    // stopping joins the engine threads and may take a moment.
    let mut settings = lock(&state.settings)?;
    settings.interception_enabled = false;
    let persisted = persist_settings(&state.settings_path, &settings);
    drop(settings);
    persisted?;
    let handle = {
        let mut slot = lock(&state.shaper)?;
        slot.take()
    };
    drop(handle);
    snapshot(&state)
}

#[tauri::command]
fn create_profile(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    if lock(&state.proxy)?.is_some() {
        return Err("Stop the SOCKS5 proxy before creating a profile".into());
    }
    let mut number = settings.profiles.len() + 1;
    let name = loop {
        let candidate = format!("Custom {number}");
        if !settings
            .profiles
            .iter()
            .any(|profile| profile.name == candidate)
        {
            break candidate;
        }
        number += 1;
    };
    settings.profiles.push(Profile {
        name: name.clone(),
        ..Profile::default()
    });
    settings.active_profile = name;
    persist_settings(&state.settings_path, &settings)?;
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn save_profile(profile: Profile, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    profile.validate()?;
    let mut settings = lock(&state.settings)?;
    if lock(&state.proxy)?.is_some() {
        return Err("Stop the SOCKS5 proxy before changing profile settings".into());
    }
    match settings
        .profiles
        .iter_mut()
        .find(|existing| existing.name == profile.name)
    {
        Some(existing) => *existing = profile,
        None => settings.profiles.push(profile),
    }
    persist_settings(&state.settings_path, &settings)?;
    // A running shaper picks up the new parameters without a restart.
    if let Some(shaper) = lock(&state.shaper)?.as_ref() {
        shaper.update(&settings);
    }
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn select_profile(profile_name: String, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    if lock(&state.proxy)?.is_some() {
        return Err("Stop the SOCKS5 proxy before switching profiles".into());
    }
    profile_named(&settings, &profile_name)?;
    settings.active_profile = profile_name;
    persist_settings(&state.settings_path, &settings)?;
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn rename_profile(
    from: String,
    to: String,
    state: State<'_, AppState>,
) -> Result<AppSnapshot, String> {
    let to = to.trim().to_owned();
    if to.is_empty() {
        return Err("Profile name cannot be empty".into());
    }
    if to.len() > 64 {
        return Err("Profile name must be 64 characters or fewer".into());
    }
    let mut settings = lock(&state.settings)?;
    if lock(&state.proxy)?.is_some() {
        return Err("Stop the SOCKS5 proxy before renaming a profile".into());
    }
    if from == to {
        return snapshot(&state);
    }
    if settings.profiles.iter().any(|profile| profile.name == to) {
        return Err(format!("A profile named {to} already exists"));
    }
    let profile = settings
        .profiles
        .iter_mut()
        .find(|profile| profile.name == from)
        .ok_or_else(|| format!("Unknown profile: {from}"))?;
    profile.name = to.clone();
    if settings.active_profile == from {
        settings.active_profile = to.clone();
    }
    for rule in &mut settings.rules {
        if rule.profile == from {
            rule.profile = to.clone();
        }
    }
    persist_settings(&state.settings_path, &settings)?;
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn delete_profile(profile_name: String, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    if lock(&state.proxy)?.is_some() {
        return Err("Stop the SOCKS5 proxy before deleting a profile".into());
    }
    if settings.profiles.len() <= 1 {
        return Err("At least one profile must remain".into());
    }
    if settings
        .rules
        .iter()
        .any(|rule| rule.action == RuleAction::Shape && rule.profile == profile_name)
    {
        return Err(format!(
            "Profile {profile_name} is used by an application rule; change or remove the rule first"
        ));
    }
    let before = settings.profiles.len();
    settings.profiles.retain(|profile| profile.name != profile_name);
    if settings.profiles.len() == before {
        return Err(format!("Unknown profile: {profile_name}"));
    }
    if settings.active_profile == profile_name {
        settings.active_profile = settings.profiles[0].name.clone();
    }
    persist_settings(&state.settings_path, &settings)?;
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn upsert_rule(rule: AppRule, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    rule.validate(&settings.profiles)?;
    let key = policy::normalize_app(&rule.app);
    if let Some(existing) = settings
        .rules
        .iter_mut()
        .find(|existing| policy::normalize_app(&existing.app) == key)
    {
        *existing = rule;
    } else {
        // New rules go first so a specific rule added later overrides an
        // older wildcard. Editing a rule keeps its position.
        settings.rules.insert(0, rule);
    }
    persist_settings(&state.settings_path, &settings)?;
    if let Some(shaper) = lock(&state.shaper)?.as_ref() {
        shaper.update(&settings);
    }
    drop(settings);
    snapshot(&state)
}

#[tauri::command]
fn delete_rule(app: String, state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    let mut settings = lock(&state.settings)?;
    let key = policy::normalize_app(&app);
    settings
        .rules
        .retain(|rule| policy::normalize_app(&rule.app) != key);
    persist_settings(&state.settings_path, &settings)?;
    if let Some(shaper) = lock(&state.shaper)?.as_ref() {
        shaper.update(&settings);
    }
    drop(settings);
    snapshot(&state)
}

/// Move an unreadable configuration aside and start from defaults.
#[tauri::command]
fn reset_config(state: State<'_, AppState>) -> Result<AppSnapshot, String> {
    // Take the handles without nesting locks: `start_interception` holds
    // settings while taking shaper, so taking settings while holding shaper
    // here could deadlock with it.
    let proxy = lock(&state.proxy)?.take();
    drop(proxy);
    let shaper = lock(&state.shaper)?.take();
    drop(shaper);
    let backup = Settings::reset(&state.settings_path)?;
    *lock(&state.settings)? = Settings::default();
    *lock(&state.config_error)? = None;
    let _ = backup;
    snapshot(&state)
}

#[tauri::command]
fn run_doctor() -> divert::DoctorReport {
    divert::doctor()
}

/// Ask Windows to relaunch the current executable with an elevated token.
/// The caller exits immediately after a successful request.
#[tauri::command]
fn relaunch_elevated() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                window: *mut std::ffi::c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show: i32,
            ) -> isize;
        }
        const SW_SHOWNORMAL: i32 = 1;

        fn wide(value: &OsStr) -> Vec<u16> {
            value.encode_wide().chain(Some(0)).collect()
        }

        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let operation = wide(OsStr::new("runas"));
        let file = wide(exe.as_os_str());
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW returns a value greater than 32 on success.
        if result <= 32 {
            return Err(format!(
                "Could not request administrator rights (code {result}); the UAC prompt may have been cancelled"
            ));
        }
        std::process::exit(0);
    }
    #[cfg(not(windows))]
    {
        Err("Restarting with elevated rights is only implemented on Windows".into())
    }
}

fn main() {
    let path = settings_path();
    let (settings, config_error) = Settings::load_or_default(&path);
    // Create the file on first launch so the CLI and the UI share one config.
    if config_error.is_none() && !path.exists() {
        let _ = Settings::init(&path, false);
    }
    let state = AppState {
        settings_path: path,
        settings: Mutex::new(settings),
        proxy: Mutex::new(None),
        shaper: Mutex::new(None),
        config_error: Mutex::new(config_error),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_app_snapshot,
            list_processes,
            start_proxy,
            stop_proxy,
            start_interception,
            stop_interception,
            create_profile,
            save_profile,
            select_profile,
            rename_profile,
            delete_profile,
            upsert_rule,
            delete_rule,
            reset_config,
            run_doctor,
            relaunch_elevated
        ])
        .run(tauri::generate_context!())
        .expect("NetControl desktop app failed to start");
}
