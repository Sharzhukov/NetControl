# Roadmap

## Done

- [x] Rust core, TOML profile validation, foreground SOCKS5 TCP proxy.
- [x] Loopback-only bind guard, SOCKS5 error replies, handshake and connect timeouts.
- [x] Idle timeout, connection cap, and shutdown of live tunnels when the proxy stops.
- [x] React UI wired to Tauri commands for proxy lifecycle, profiles, rules and process discovery.
- [x] Per-application rules (name, path, wildcards; shape / block / bypass).
- [x] Windows transparent packet engine (WinDivert) covering TCP and UDP, including Teams media.
- [x] End-to-end proxy tests against loopback echo servers.
- [x] Atomic config writes, non-destructive `init`, config reset from the UI.
- [x] Windows installer packaging verified on a host with the full toolchain: NSIS setup and two WiX MSI languages, each carrying `resources/windivert/WinDivert.dll` and `WinDivert64.sys` next to the executable.
- [x] Desktop UI redesigned as one design system: overview, applications, profiles, settings and about, with live counters and hash-based navigation.

## Next

- [ ] Verify proxy start/stop and interception from the desktop UI on an isolated port.
- [ ] Add integration tests for desktop commands.
- [ ] Replace stream-chunk discard in SOCKS5 mode with an explicit "not supported" state once the packet engine is available on every platform.
- [x] Proxy connection counters (`ProxyServer::stats`) and SOCKS5 integration tests over loopback echo servers.
- [ ] Per-rule byte counters in the packet engine.
- [ ] Signed Windows build so the elevated relaunch and the bundled driver pass SmartScreen.

## Native per-application control on other platforms

- [ ] macOS Network Extension system extension: entitlement request, signing, user approval, app identity matching, uninstall and recovery.
- [ ] Linux cgroup/nftables or eBPF adapter with least privilege and deterministic cleanup.

Each adapter must have its own capability detection and integration tests. UI controls must remain unavailable when the host capability is absent.
