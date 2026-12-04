use netcontrol_core::{adapters, divert, policy, process, proxy, Settings};
use std::env;

fn usage() {
    eprintln!(
        "NetControl {version}\n\
         \n\
         Usage:\n\
         \x20 netcontrol init [--force]     create the configuration file\n\
         \x20 netcontrol status            platform, configuration and rule summary\n\
         \x20 netcontrol processes         list running processes\n\
         \x20 netcontrol rules             list per-application rules\n\
         \x20 netcontrol serve [profile]   run the SOCKS5 proxy in the foreground\n\
         \x20 netcontrol shape [--seconds N]  run transparent packet shaping (Windows, admin)\n\
         \x20 netcontrol doctor            diagnose the packet-shaping engine\n\
         \n\
         The SOCKS5 proxy conditions TCP connections only when an application is\n\
         configured to use it. Transparent per-application shaping needs Windows,\n\
         administrator rights and WinDivert.",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1)
    }
}

/// Ctrl+C handling.
///
/// Without it, the console terminates the process immediately and the delayed
/// packets still in the engine's queue are lost, which shows up as a burst of
/// retransmissions right after interception is stopped.
#[cfg(windows)]
mod console {
    use std::sync::atomic::{AtomicBool, Ordering};

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    extern "system" fn handler(_control: u32) -> i32 {
        INTERRUPTED.store(true, Ordering::SeqCst);
        // Handled: the main loop exits on its own and drains the queue.
        1
    }

    pub fn install() {
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }

    pub fn interrupted() -> bool {
        INTERRUPTED.load(Ordering::SeqCst)
    }
}

#[cfg(not(windows))]
mod console {
    use std::sync::atomic::{AtomicBool, Ordering};

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    pub fn install() {}

    pub fn interrupted() -> bool {
        INTERRUPTED.load(Ordering::SeqCst)
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("init") => {
            let force = args.any(|argument| argument == "--force");
            let path = Settings::default_path();
            if Settings::init(&path, force)? {
                println!("Created {}", path.display());
            } else {
                println!(
                    "Configuration already exists at {} (use --force to reset it)",
                    path.display()
                );
            }
        }
        Some("status") => {
            let path = Settings::default_path();
            println!(
                "{}",
                serde_json::to_string_pretty(&adapters::status()).map_err(|e| e.to_string())?
            );
            let (settings, error) = Settings::load_or_default(&path);
            println!("config: {}", path.display());
            if let Some(error) = error {
                println!("config error: {error}");
            } else {
                println!("profiles: {}", settings.profiles.len());
                println!("rules: {}", settings.rules.len());
            }
            let interception = divert::status(None);
            println!(
                "interception: {}",
                if interception.supported {
                    &interception.message
                } else {
                    "unsupported on this platform"
                }
            );
        }
        Some("processes") => {
            let snapshot = process::list()?;
            for item in snapshot.processes {
                println!("{}\t{}", item.pid, item.name);
            }
            if let Some(note) = snapshot.tcp_inspection_note {
                eprintln!("note: {note}");
            }
        }
        Some("rules") => {
            let (settings, error) = Settings::load_or_default(&Settings::default_path());
            if let Some(error) = error {
                return Err(error);
            }
            if settings.rules.is_empty() {
                println!("No rules configured.");
            }
            for rule in &settings.rules {
                println!(
                    "{:<10} {:<40} {}",
                    format!("{:?}", rule.action).to_lowercase(),
                    rule.app,
                    if rule.action == netcontrol_core::RuleAction::Shape {
                        rule.profile.as_str()
                    } else {
                        "-"
                    }
                );
            }
        }
        Some("serve") => {
            let mut settings = Settings::load(&Settings::default_path())?;
            if let Some(name) = args.next() {
                settings.active_profile = name;
            }
            let profile = settings
                .profiles
                .iter()
                .find(|profile| profile.name == settings.active_profile)
                .cloned()
                .ok_or_else(|| format!("unknown profile {}", settings.active_profile))?;
            proxy::serve(
                &settings.listen,
                profile,
                proxy::ProxyOptions {
                    idle_timeout: settings.idle_timeout(),
                    max_connections: settings.max_connections,
                },
            )?;
        }
        Some("shape") => {
            let settings = Settings::load(&Settings::default_path())?;
            // `--seconds N` makes the engine stop on its own; used by the live
            // verification script and handy for a timed experiment.
            // `--stop-file PATH` stops it as soon as the file exists, which lets
            // a script ask for a graceful stop (with the queue drained) instead
            // of killing the process.
            let mut seconds = None;
            let mut stop_file: Option<std::path::PathBuf> = None;
            while let Some(argument) = args.next() {
                match argument.as_str() {
                    "--seconds" => {
                        seconds = args
                            .next()
                            .and_then(|value| value.parse::<u64>().ok())
                            .filter(|value| *value > 0);
                        if seconds.is_none() {
                            return Err("--seconds needs a positive number".into());
                        }
                    }
                    "--stop-file" => {
                        let path = args
                            .next()
                            .ok_or_else(|| "--stop-file needs a path".to_string())?;
                        stop_file = Some(std::path::PathBuf::from(path));
                    }
                    other => return Err(format!("unknown option {other}")),
                }
            }
            console::install();
            let mut handle = divert::start(&settings)?;
            eprintln!(
                "Transparent shaping is running for {} rule(s). Press Ctrl+C to stop.",
                settings.rules.len()
            );
            let deadline = seconds
                .map(|seconds| std::time::Instant::now() + std::time::Duration::from_secs(seconds));
            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let stats = handle.stats();
                println!(
                    "packets={} shaped={} dropped={} delayed={} duplicated={} unknown-pid={}",
                    stats.inspected,
                    stats.shaped,
                    stats.dropped,
                    stats.delayed,
                    stats.duplicated,
                    stats.unknown_process
                );
                if console::interrupted() {
                    break;
                }
                if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                    break;
                }
                if stop_file.as_ref().is_some_and(|path| path.exists()) {
                    break;
                }
            }
            // Deliver whatever is still delayed instead of dropping it.
            handle.stop();
            eprintln!("Transparent shaping stopped.");
        }
        Some("doctor") => {
            let report = divert::doctor();
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            if !report.supported {
                return Err("packet shaping is not supported on this platform".into());
            }
            if !report.can_open {
                return Err(report.message);
            }
        }
        Some("policy-check") => {
            // Small helper used by packaging scripts: validate the rule set.
            let settings = Settings::load(&Settings::default_path())?;
            let config = policy::EngineConfig::from_settings(&settings);
            println!("{} enabled rule(s)", config.rule_count());
        }
        _ => usage(),
    }
    Ok(())
}
