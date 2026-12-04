# ADR 0003: Per-application packet shaping with WinDivert on Windows

- Status: Accepted
- Date: 2026-12-02
- Supersedes the "SOCKS5 only" decision in ADR 0002 for Windows

## Context

The SOCKS5 proxy only affects applications that can be pointed at `127.0.0.1:1080`. Microsoft Teams, most Electron apps and games either have no proxy setting or ignore it, and Teams call media is UDP, which SOCKS5 `CONNECT` cannot carry. Conditioning those applications requires operating below the socket API.

Three options were considered:

1. **Windows Filtering Platform callout driver.** The canonical solution, but it needs a signed kernel driver, an installer, a service, and a recovery path. That is a separate product, not a change to this repository.
2. **A TUN adapter.** Also a kernel driver, and it redirects traffic instead of shaping it in place, which changes routing and DNS behaviour for the whole machine.
3. **WinDivert at the NETWORK layer.** A signed, widely used user-mode-callable driver that hands packets to a normal process. Packets can be delayed, dropped, duplicated or paced and then re-injected in place, so no routing, DNS or firewall state changes.

## Decision

Use WinDivert on Windows as the first transparent adapter:

- Load `WinDivert.dll` at runtime, never at link time, so a missing driver degrades to a clear message instead of a broken executable.
- Capture `tcp or udp` at `WINDIVERT_LAYER_NETWORK`, which covers TCP and UDP including Teams media.
- Attribute packets to processes through a socket table built from `GetExtendedTcpTable` / `GetExtendedUdpTable` (`iphlpapi`), refreshed on a background thread at most once per second and immediately for an unknown flow; `netstat -ano` remains a fallback. A PID that is not cached yet is resolved in-process, so a newly started program is shaped from its first packet.
- Evaluate ordered rules against the executable name, full path or a `*`/`?` pattern; the first enabled match wins; actions are `shape`, `block` and `bypass`.
- Delay packets in a bounded queue serviced by its own thread, so long delays never stall capture; drop when the queue is full instead of buffering without limit.
- Forward loopback traffic, non-first fragments, unattributable flows and NetControl's own traffic untouched.

WinDivert is downloaded by `scripts/fetch-windivert.ps1`, which verifies the Authenticode signature. It is not vendored, so the repository stays Apache-2.0 while the driver remains under its own LGPL-3.0/GPL-2.0 terms.

## Consequences

- Per-application shaping now works for applications that ignore proxy settings, on TCP and UDP.
- The feature requires administrator rights and a visible UAC prompt; the UI reports this instead of failing silently.
- Attribution is per flow, so the first packets of a brand-new connection may be forwarded before the socket table reports it.
- Stopping the engine delivers the packets it still holds, so a stop does not break active connections.
- The engine lives only as long as the application process; no service, driver installation or firewall rule is created.
- macOS and Linux still have only the explicit SOCKS5 proxy. Their adapters (Network Extension, cgroups/nftables/eBPF) remain separate projects with their own signing and recovery requirements.
