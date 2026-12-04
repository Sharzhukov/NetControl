//! Minimal WinDivert bindings.
//!
//! The library and its signed driver are loaded at runtime, so the core keeps
//! no build-time dependency on WinDivert and reports a clear error when the
//! DLL is missing instead of failing to start the whole application.
use std::{
    ffi::{c_char, c_void, CString},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const LAYER_NETWORK: i32 = 0;
pub const SHUTDOWN_BOTH: i32 = 3;
pub const INVALID_HANDLE: *mut c_void = usize::MAX as *mut c_void;
/// `WinDivertRecv` reports this once the handle has been shut down.
pub const ERROR_NO_DATA: u32 = 232;

/// Mirror of `WINDIVERT_ADDRESS` (80 bytes on both x86 and x64 builds).
///
/// The C definition packs `Layer`, `Event`, `Sniffed`, `Outbound`, `Loopback`,
/// `Impostor`, `IPv6` and the checksum flags into one 32-bit bitfield word that
/// follows `Timestamp`. Reading them as separate `u8`/`u16` fields would keep
/// the same total size but read the wrong bits, which silently disabled
/// inbound shaping.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Address {
    pub timestamp: i64,
    /// `Layer:8, Event:8, Sniffed:1, Outbound:1, Loopback:1, Impostor:1,
    /// IPv6:1, IPChecksum:1, TCPChecksum:1, UDPChecksum:1, Reserved1:16`.
    pub flags: u32,
    pub reserved2: u32,
    /// `WINDIVERT_DATA_NETWORK` / flow / socket / reflect union.
    pub data: [u8; 64],
}

const OUTBOUND_BIT: u32 = 1 << 17;
const LOOPBACK_BIT: u32 = 1 << 18;

impl Default for Address {
    fn default() -> Self {
        Self {
            timestamp: 0,
            flags: 0,
            reserved2: 0,
            data: [0; 64],
        }
    }
}

impl Address {
    pub fn is_outbound(&self) -> bool {
        self.flags & OUTBOUND_BIT != 0
    }

    /// WinDivert's own loopback flag; `packet::touches_loopback` is the
    /// address-based fallback used when the flag is absent.
    pub fn is_loopback(&self) -> bool {
        self.flags & LOOPBACK_BIT != 0
    }

    pub fn layer(&self) -> u8 {
        (self.flags & 0xFF) as u8
    }
}

type OpenFn = unsafe extern "C" fn(*const c_char, i32, i16, u64) -> *mut c_void;
type RecvFn = unsafe extern "C" fn(*mut c_void, *mut u8, u32, *mut u32, *mut Address) -> i32;
type SendFn = unsafe extern "C" fn(*mut c_void, *const u8, u32, *mut u32, *const Address) -> i32;
type ShutdownFn = unsafe extern "C" fn(*mut c_void, i32) -> i32;
type CloseFn = unsafe extern "C" fn(*mut c_void) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
    fn GetLastError() -> u32;
}

/// Loaded WinDivert library and its entry points.
pub struct Dll {
    module: *mut c_void,
    pub open: OpenFn,
    pub recv: RecvFn,
    pub send: SendFn,
    pub shutdown: ShutdownFn,
    pub close: CloseFn,
}

unsafe impl Send for Dll {}
unsafe impl Sync for Dll {}

impl Drop for Dll {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

pub fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// Human-readable description for the errors users actually hit.
pub fn describe(error: u32) -> String {
    match error {
        5 => "access denied (error 5): restart NetControl as administrator".into(),
        87 => "invalid parameter (error 87)".into(),
        1275 => {
            "the WinDivert driver could not be loaded (error 1275): check WinDivert64.sys".into()
        }
        1753 => "no more endpoints available (error 1753)".into(),
        232 => "the WinDivert handle was shut down".into(),
        other => format!("WinDivert error {other}"),
    }
}

/// Candidate directories that may contain `WinDivert.dll`.
fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(custom) = std::env::var_os("NETCONTROL_WINDIVERT_DIR") {
        dirs.push(PathBuf::from(custom));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.to_path_buf());
            dirs.push(parent.join("windivert"));
            dirs.push(parent.join("resources").join("windivert"));
            dirs.push(parent.join("binaries"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("windivert"));
        dirs.push(cwd.join("resources").join("windivert"));
        dirs.push(cwd.join("binaries"));
        dirs.push(cwd);
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let root = PathBuf::from(appdata).join("NetControl");
        dirs.push(root.join("windivert"));
        dirs.push(root);
    }
    dirs
}

/// Directory holding `WinDivert.dll`, if any candidate matches.
pub fn locate() -> Option<PathBuf> {
    candidate_dirs()
        .into_iter()
        .find(|dir| dir.join("WinDivert.dll").is_file())
}

pub fn driver_sys_found(dir: &Path) -> bool {
    dir.join("WinDivert64.sys").is_file() || dir.join("WinDivert32.sys").is_file()
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

macro_rules! symbol {
    ($module:expr, $path:expr, $name:literal, $ty:ty) => {{
        let raw = GetProcAddress($module, concat!($name, "\0").as_ptr() as *const u8);
        if raw.is_null() {
            FreeLibrary($module);
            return Err(format!("{} is missing from {}", $name, $path.display()));
        }
        std::mem::transmute::<*mut c_void, $ty>(raw)
    }};
}

/// Load `WinDivert.dll` from the first candidate directory that has it.
pub fn load() -> Result<Arc<Dll>, String> {
    let dir = locate().ok_or_else(|| {
        "WinDivert.dll was not found; run scripts/fetch-windivert.ps1 or set NETCONTROL_WINDIVERT_DIR"
            .to_string()
    })?;
    let path = dir.join("WinDivert.dll");
    unsafe {
        let module = LoadLibraryW(wide(&path).as_ptr());
        if module.is_null() {
            return Err(format!(
                "LoadLibraryW({}) failed: {}",
                path.display(),
                describe(last_error())
            ));
        }
        let dll = Dll {
            module,
            open: symbol!(module, path, "WinDivertOpen", OpenFn),
            recv: symbol!(module, path, "WinDivertRecv", RecvFn),
            send: symbol!(module, path, "WinDivertSend", SendFn),
            shutdown: symbol!(module, path, "WinDivertShutdown", ShutdownFn),
            close: symbol!(module, path, "WinDivertClose", CloseFn),
        };
        Ok(Arc::new(dll))
    }
}

/// Open a capture handle for the given filter.
pub fn open(dll: &Dll, filter: &str, layer: i32) -> Result<*mut c_void, String> {
    let filter = CString::new(filter).map_err(|_| "filter contains a NUL byte".to_string())?;
    let handle = unsafe { (dll.open)(filter.as_ptr(), layer, 0, 0) };
    if handle == INVALID_HANDLE || handle.is_null() {
        return Err(describe(last_error()));
    }
    Ok(handle)
}

pub fn close(dll: &Dll, handle: *mut c_void) {
    unsafe {
        (dll.close)(handle);
    }
}

pub fn shutdown(dll: &Dll, handle: *mut c_void) {
    unsafe {
        (dll.shutdown)(handle, SHUTDOWN_BOTH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, size_of};

    #[test]
    fn address_matches_the_native_layout() {
        assert_eq!(size_of::<Address>(), 80);
        assert_eq!(align_of::<Address>(), 8);
    }

    #[test]
    fn decodes_the_direction_bit() {
        let address = Address {
            flags: OUTBOUND_BIT,
            ..Address::default()
        };
        assert!(address.is_outbound());
        assert!(!address.is_loopback());

        let address = Address {
            flags: OUTBOUND_BIT | LOOPBACK_BIT,
            ..Address::default()
        };
        assert!(address.is_outbound());
        assert!(address.is_loopback());

        assert!(!Address::default().is_outbound());
    }

    #[test]
    fn decodes_the_layer_without_touching_other_bits() {
        let address = Address {
            flags: 0x03 | OUTBOUND_BIT,
            ..Address::default()
        };
        assert_eq!(address.layer(), 3);
        assert!(
            address.is_outbound(),
            "layer bits must not leak into the direction bit"
        );
    }

    #[test]
    fn describes_the_errors_users_hit() {
        assert!(describe(5).contains("administrator"));
        assert!(describe(1275).contains("WinDivert64.sys"));
        assert_eq!(describe(9999), "WinDivert error 9999");
    }
}
