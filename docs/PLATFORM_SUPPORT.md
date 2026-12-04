# Platform support

NetControl has two conditioning paths: a transparent packet engine (Windows only) and an explicit SOCKS5 proxy (all three platforms). The UI and the CLI read the same capability report, so an unsupported path is always shown as unavailable instead of silently doing nothing.

## Windows — per-application shaping

Implemented in `core/src/divert/`.

- Capture: WinDivert at `WINDIVERT_LAYER_NETWORK` with the filter `tcp or udp`, loaded at runtime from `WinDivert.dll`. The DLL is not linked at build time, so a missing driver produces a clear error instead of a broken executable.
- Attribution: Windows does not attach a PID to captured packets. The engine keeps a socket table built from `GetExtendedTcpTable` / `GetExtendedUdpTable` (`iphlpapi`, in-process and locale independent): the TCP four-tuple and the UDP local port. The table is rebuilt on a background thread at most once per second. When a packet belongs to an unknown flow, the engine refreshes immediately (rate limited to once per 10 ms) and resolves a PID that is not cached yet with a direct `QueryFullProcessImageNameW` call, so a program started a moment ago is shaped from its first packet. `netstat -ano` is used only if the table calls fail.
- Policy: rules match the executable name, the full path, or a `*`/`?` pattern. The first enabled match wins; actions are `shape` (apply a profile), `block` (drop) and `bypass` (forward untouched).
- Effects: latency and jitter are added per packet; loss drops whole IP packets; duplication sends a copy; the bandwidth cap is a token bucket that delays rather than drops.
- Scheduling: delayed packets wait in a bounded binary heap (20 000 packets or 32 MiB) serviced by a dedicated thread, so a long delay never stalls capture. When the backlog is full the packet is dropped instead of buffering without limit. Stopping the engine (the Stop button, `--stop-file`, `--seconds` or Ctrl+C) delivers the queued packets before the handle closes, so a stop does not cost a burst of retransmissions.
- Diagnostics: `NETCONTROL_TRACE=1` prints per-flow attribution decisions on stderr.
- Verification: `scripts/verify-shaping.ps1` proves the path end to end for TCP. UDP attribution is covered by a test that opens a real UDP socket and resolves it through the socket table; the shaping code itself is protocol independent, which is why call media is shaped like any other UDP flow.
- Safety: loopback traffic, non-first fragments, unknown processes, PID 0–4 and NetControl itself are always forwarded untouched. The engine stops when the application exits; no service, driver install or firewall rule is created.

Requirements: administrator rights (WinDivert loads a signed kernel driver) and the WinDivert binaries. Run `scripts/fetch-windivert.ps1`; it downloads the official release, verifies the Authenticode signature and copies `WinDivert.dll` plus `WinDivert64.sys` into `src-tauri/windivert` (development) and `src-tauri/resources/windivert` (bundled). The engine also looks in `%APPDATA%\NetControl\windivert` and in `NETCONTROL_WINDIVERT_DIR`, so a local install can be pointed at an existing copy without touching the repository. Microsoft Defender flags the official WinDivert archive as `Misleading:Win32/Malgent` on some systems; see `docs/BUILDING.md` before working around it.

Limits: a rule is resolved per flow, so the very first packets of a brand-new connection can still be forwarded before the socket table reports it (the refresh happens within milliseconds). Traffic from processes that the socket table cannot attribute (for example kernel sockets owned by PID 4) is never shaped. Encrypted protocols are shaped as opaque packets, which is what makes this work for Teams media as well as HTTP.

## macOS — explicit SOCKS5 only

The current build lists processes, inspects established TCP connections with `lsof`, and runs the loopback SOCKS5 proxy. A target application must opt into the proxy.

Apple's Network Extension framework includes transparent proxy and content-filter providers. That path needs an app or system extension, the `com.apple.developer.networking.networkextension` entitlement, provisioning, notarization and explicit user approval. This repository contains no extension target, entitlement, provisioning profile or Swift glue, so transparent per-app shaping is not available here.

Sources: [Apple TN3134](https://developer.apple.com/documentation/technotes/tn3134-network-extension-provider-deployment), [Network Extensions entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.networking.networkextension), [NEAppProxyProvider](https://developer.apple.com/documentation/networkextension/neappproxyprovider).

## Linux — explicit SOCKS5 only

Per-application policy can be built with cgroups v2 plus nftables marking or eBPF, but it requires privileged setup, a helper that survives crashes without leaking rules, and careful cleanup. No such adapter is included; only the SOCKS5 proxy is available.

## Capability matrix

| Feature | Windows | macOS | Linux |
| --- | --- | --- | --- |
| SOCKS5 TCP `CONNECT` | Yes | Yes | Yes |
| SOCKS5 UDP ASSOCIATE | No | No | No |
| Transparent per-application capture | Yes (WinDivert, admin) | No | No |
| UDP / QUIC / WebRTC media shaping | Yes (packet engine) | No | No |
| IP packet loss and duplication | Yes (packet engine) | No | No |
| Stream-chunk discard | Yes (SOCKS5) | Yes (SOCKS5) | Yes (SOCKS5) |
| Per-direction bandwidth cap | Yes (both paths) | Yes (SOCKS5) | Yes (SOCKS5) |
| Rules by name / path / wildcard | Yes | Config only | Config only |
| Process listing | `tasklist` + Win32 path | `ps` | `/proc` |
| Established TCP snapshot | `iphlpapi` (`netstat -ano` fallback) | `lsof` | `ss` |
| System service / privileged helper | Not used | Not used | Not used |
| System proxy or firewall changes | Never | Never | Never |

## Shaping semantics by path

| Parameter | Packet engine | SOCKS5 proxy |
| --- | --- | --- |
| `latency_ms` | Added to every packet | Applied once to the first chunk per direction |
| `jitter_ms` | Uniform 0…N ms per packet | Uniform 0…N ms per chunk |
| `loss_percent` | Whole IP packets dropped (real loss) | TCP stream chunks discarded (can corrupt data) |
| `duplicate_percent` | Packet sent twice | Ignored |
| `max_bytes_per_second` | Token bucket, per direction | Token bucket, per direction |
