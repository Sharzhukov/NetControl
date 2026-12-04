//! Read-only process discovery. Platform capture is handled by `divert`.
use serde::Serialize;
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub executable_path: Option<String>,
    pub has_active_tcp_connection: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessSnapshot {
    pub processes: Vec<ProcessInfo>,
    pub tcp_inspection_available: bool,
    pub tcp_inspection_note: Option<String>,
}

pub fn list() -> Result<ProcessSnapshot, String> {
    let mut processes = list_processes()?;
    let (active_pids, note) = match active_tcp_pids() {
        Ok(pids) => (pids, None),
        Err(error) => (HashSet::new(), Some(error)),
    };
    for process in &mut processes {
        process.has_active_tcp_connection = active_pids.contains(&process.pid);
    }
    Ok(ProcessSnapshot {
        processes,
        tcp_inspection_available: note.is_none(),
        tcp_inspection_note: note,
    })
}

/// PID to executable path/name, used by the packet shaper to apply rules.
pub fn executable_index() -> std::collections::HashMap<u32, (Option<String>, String)> {
    match list_processes() {
        Ok(processes) => processes
            .into_iter()
            .map(|process| (process.pid, (process.executable_path, process.name)))
            .collect(),
        Err(_) => std::collections::HashMap::new(),
    }
}

/// Executable path and file name of one process.
///
/// The packet engine calls this for a PID it has not seen before. On Windows it
/// is a direct `QueryFullProcessImageNameW` call rather than a `tasklist`
/// subprocess, so a program started a moment ago is attributed on its first
/// packet instead of after the next periodic refresh.
pub fn identity(pid: u32) -> Option<(Option<String>, String)> {
    #[cfg(windows)]
    {
        let path = win32::image_path(pid)?;
        let name = file_name(&path);
        (!name.is_empty()).then_some((Some(path), name))
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Last path component, accepting both separators.
///
/// Only the Windows identity lookup needs it; the packet engine is Windows
/// only, so other targets would otherwise carry dead code.
#[cfg(windows)]
fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    /// Do not flash a console window for a short-lived helper process.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = std::process::Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Split one `tasklist /FO CSV` line, honouring doubled quotes.
#[cfg(windows)]
fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                current.push('"');
                characters.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut current)),
            _ => current.push(character),
        }
    }
    fields.push(current);
    fields
        .into_iter()
        .map(|field| field.trim().to_string())
        .collect()
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn OpenProcess(
            desired_access: u32,
            inherit_handle: i32,
            process_id: u32,
        ) -> *mut c_void;
        pub fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            exe_name: *mut u16,
            size: *mut u32,
        ) -> i32;
        pub fn CloseHandle(object: *mut c_void) -> i32;
        pub fn GetCurrentProcess() -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        pub fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        pub fn GetTokenInformation(
            token: *mut c_void,
            class: u32,
            information: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }

    /// Resolve the full image path of a process.
    pub fn image_path(pid: u32) -> Option<String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buffer = vec![0u16; 2048];
            let mut size = buffer.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
            CloseHandle(process);
            if ok == 0 || size == 0 {
                return None;
            }
            buffer.truncate(size as usize);
            Some(String::from_utf16_lossy(&buffer))
        }
    }

    /// True when the current process holds an elevated token.
    pub fn is_elevated() -> bool {
        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_ELEVATION: u32 = 20;
        unsafe {
            let mut token: *mut c_void = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation: u32 = 0;
            let mut returned: u32 = 0;
            let ok = GetTokenInformation(
                token,
                TOKEN_ELEVATION,
                &mut elevation as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
                &mut returned,
            );
            CloseHandle(token);
            ok != 0 && elevation != 0
        }
    }
}

#[cfg(windows)]
pub use win32::is_elevated;

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    // On Unix the equivalent question is "am I root?".
    #[cfg(unix)]
    {
        unsafe { libc_geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

#[cfg(all(unix, not(windows)))]
extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}

#[cfg(windows)]
fn list_processes() -> Result<Vec<ProcessInfo>, String> {
    let output = hidden_command("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()
        .map_err(|error| format!("process listing failed: {error}"))?;
    if !output.status.success() {
        return Err("process listing command failed".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut processes: Vec<ProcessInfo> = text
        .lines()
        .filter_map(|line| {
            let fields = split_csv_line(line);
            let pid: u32 = fields.get(1)?.parse().ok()?;
            let listed_name = fields.first()?.clone();
            if listed_name.is_empty() {
                return None;
            }
            // `tasklist` writes the OEM code page, so prefer the Unicode path
            // returned by the Win32 API whenever the process is readable.
            let executable_path = win32::image_path(pid);
            let name = executable_path
                .as_deref()
                .and_then(|path| path.rsplit(['\\', '/']).next())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or(listed_name);
            Some(ProcessInfo {
                pid,
                name,
                executable_path,
                has_active_tcp_connection: false,
            })
        })
        .collect();
    processes.sort_by_key(|process| process.name.to_lowercase());
    Ok(processes)
}

#[cfg(target_os = "macos")]
fn list_processes() -> Result<Vec<ProcessInfo>, String> {
    use std::process::Command;

    let output = Command::new("ps")
        .args(["-axo", "pid=,comm="])
        .output()
        .map_err(|error| format!("process listing failed: {error}"))?;
    if !output.status.success() {
        return Err("process listing command failed".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let command = fields.collect::<Vec<_>>().join(" ");
            if command.is_empty() {
                return None;
            }
            let executable_path = command.starts_with('/').then(|| command.clone());
            let name = executable_path
                .as_deref()
                .and_then(|path| path.rsplit('/').next())
                .unwrap_or(&command)
                .to_owned();
            Some(ProcessInfo {
                pid,
                name,
                executable_path,
                has_active_tcp_connection: false,
            })
        })
        .collect())
}

#[cfg(target_os = "linux")]
fn list_processes() -> Result<Vec<ProcessInfo>, String> {
    let entries = std::fs::read_dir("/proc").map_err(|error| format!("read /proc: {error}"))?;
    let mut rows = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let Ok(path) = std::fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        let path = path.to_string_lossy().into_owned();
        let name = path
            .trim_end_matches(" (deleted)")
            .rsplit('/')
            .next()
            .unwrap_or(&path)
            .to_owned();
        if !name.is_empty() {
            rows.push(ProcessInfo {
                pid,
                name,
                executable_path: Some(path),
                has_active_tcp_connection: false,
            });
        }
    }
    rows.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(rows)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn list_processes() -> Result<Vec<ProcessInfo>, String> {
    Err("Process discovery is not implemented for this operating system".into())
}

#[cfg(target_os = "macos")]
fn active_tcp_pids() -> Result<HashSet<u32>, String> {
    use std::process::Command;

    let output = Command::new("lsof")
        .args(["-nP", "-iTCP", "-sTCP:ESTABLISHED", "-t"])
        .output()
        .map_err(|error| format!("TCP connection inspection requires lsof: {error}"))?;
    // `lsof` exits with 1 when nothing matches, which is not an error for us.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err("lsof could not inspect TCP connections".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect())
}

#[cfg(target_os = "windows")]
fn active_tcp_pids() -> Result<HashSet<u32>, String> {
    let output = hidden_command("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .map_err(|error| format!("TCP connection inspection requires netstat: {error}"))?;
    if !output.status.success() {
        return Err("netstat could not inspect TCP connections".into());
    }
    // State names are localised, so only the structure and the numeric PID are
    // used: `TCP  local  remote  STATE  pid`.
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 || !fields[0].eq_ignore_ascii_case("TCP") {
                return None;
            }
            if fields[2] == "*:*" {
                return None;
            }
            fields[4].parse().ok()
        })
        .collect())
}

#[cfg(target_os = "linux")]
fn active_tcp_pids() -> Result<HashSet<u32>, String> {
    use std::process::Command;

    let output = Command::new("ss")
        .args(["-Htnp", "state", "established"])
        .output()
        .map_err(|error| format!("TCP connection inspection requires ss: {error}"))?;
    if !output.status.success() {
        return Err("ss could not inspect TCP connections".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let pid = line.split("pid=").nth(1)?;
            pid.chars()
                .take_while(|character| character.is_ascii_digit())
                .collect::<String>()
                .parse()
                .ok()
        })
        .collect())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn active_tcp_pids() -> Result<HashSet<u32>, String> {
    Err("TCP connection inspection is not implemented for this operating system".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn csv_parser_handles_quotes_and_commas() {
        let fields =
            split_csv_line("\"name, with comma.exe\",\"4242\",\"Console\",\"1\",\"1,234 K\"");
        assert_eq!(fields[0], "name, with comma.exe");
        assert_eq!(fields[1], "4242");
    }

    #[test]
    fn csv_parser_handles_plain_lines() {
        let fields = split_csv_line("\"chrome.exe\",\"1234\",\"Console\",\"1\",\"100 K\"");
        assert_eq!(fields, vec!["chrome.exe", "1234", "Console", "1", "100 K"]);
    }

    #[test]
    fn image_path_resolves_the_current_process() {
        let path = win32::image_path(std::process::id());
        assert!(path.is_some(), "current process path must resolve");
    }

    #[test]
    fn identity_resolves_the_current_executable() {
        let (path, name) = identity(std::process::id()).expect("identity of the test binary");
        assert!(name.ends_with(".exe"), "unexpected name {name}");
        assert!(
            path.as_deref().is_some_and(|path| path.ends_with(&name)),
            "path {path:?} must end with {name}"
        );
        assert_eq!(identity(0), None, "PID 0 has no executable");
    }

    #[test]
    fn file_name_accepts_both_separators() {
        assert_eq!(file_name(r"C:\Program Files\App\app.exe"), "app.exe");
        assert_eq!(file_name("/usr/bin/curl"), "curl");
        assert_eq!(file_name("bare.exe"), "bare.exe");
    }

    #[test]
    fn process_list_is_not_empty() {
        let snapshot = list().expect("process listing must succeed");
        assert!(!snapshot.processes.is_empty());
        assert!(snapshot
            .processes
            .iter()
            .any(|process| process.pid == std::process::id()));
    }
}
