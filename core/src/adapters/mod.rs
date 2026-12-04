//! Platform capability reporting.
//!
//! None of these adapters claims system capture unless the engine below is
//! actually available on the host.
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct InterceptionCapability {
    /// True when a working transparent engine exists for this platform.
    pub supported: bool,
    pub engine: &'static str,
    pub detail: &'static str,
    pub detail_en: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlatformStatus {
    pub platform: &'static str,
    pub mode: &'static str,
    pub detail: &'static str,
    pub detail_en: &'static str,
    pub interception: InterceptionCapability,
}

pub fn status() -> PlatformStatus {
    #[cfg(target_os = "macos")]
    {
        PlatformStatus {
            platform: "macOS",
            mode: "socks5+packet-shaping",
            detail: "Прозрачное управление по приложениям на macOS требует подписанной системной Network Extension и разрешений Apple; в этой сборке её нет. Доступен явный SOCKS5.",
            detail_en: "Transparent per-app control on macOS requires a signed Network Extension and Apple entitlements; this build does not include one. Explicit SOCKS5 is available.",
            interception: InterceptionCapability {
                supported: false,
                engine: "network-extension",
                detail: "Нужна подписанная системная Network Extension и одобрение Apple.",
                detail_en: "Requires a signed Network Extension and Apple approval.",
            },
        }
    }
    #[cfg(target_os = "windows")]
    {
        PlatformStatus {
            platform: "Windows",
            mode: "socks5+packet-shaping",
            detail: "Перехват по приложениям работает через WinDivert: нужны права администратора и WinDivert.dll рядом с программой. Покрывает TCP и UDP, включая медиа-трафик Teams.",
            detail_en: "Per-app interception runs through WinDivert: it needs administrator rights and WinDivert.dll next to the executable. It covers TCP and UDP, including Teams media.",
            interception: InterceptionCapability {
                supported: true,
                engine: "windivert",
                detail: "WinDivert, уровень NETWORK. Требуются права администратора.",
                detail_en: "WinDivert at the NETWORK layer. Requires administrator rights.",
            },
        }
    }
    #[cfg(target_os = "linux")]
    {
        PlatformStatus {
            platform: "Linux",
            mode: "socks5",
            detail: "Прозрачное управление по приложениям на Linux требует привилегированной интеграции с cgroups и nftables/eBPF; в этой сборке её нет. Доступен явный SOCKS5.",
            detail_en: "Transparent per-app control on Linux requires privileged cgroups and nftables/eBPF integration; this build does not include it. Explicit SOCKS5 is available.",
            interception: InterceptionCapability {
                supported: false,
                engine: "cgroup-nftables",
                detail: "Нужна привилегированная интеграция с cgroups и nftables/eBPF.",
                detail_en: "Requires privileged cgroups and nftables/eBPF integration.",
            },
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        PlatformStatus {
            platform: "other",
            mode: "unsupported",
            detail: "Эта операционная система не поддерживается.",
            detail_en: "This operating system is not supported.",
            interception: InterceptionCapability {
                supported: false,
                engine: "none",
                detail: "Перехват недоступен.",
                detail_en: "Interception is unavailable.",
            },
        }
    }
}
