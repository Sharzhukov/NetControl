# NetControl

NetControl is a local-first network-conditioning tool for testing how applications behave on a bad connection. It offers two independent paths:

- **Per-application packet shaping (Windows).** Selected programs are captured with [WinDivert](https://github.com/basil00/WinDivert) and their packets are delayed, dropped, duplicated or rate-limited in place. Because it works at the IP layer it covers TCP **and UDP**, including call media in Microsoft Teams, Discord and games.
- **Explicit SOCKS5 proxy (Windows, macOS, Linux).** A loopback `SOCKS5 CONNECT` listener with stream-level conditioning for clients that are configured to use it.

Nothing is redirected, no system proxy settings are changed, no service is installed and no firewall rules are created. Both engines run only while the application is open.

## What works today

- Per-application rules on Windows: match an executable by name (`Teams.exe`), by path, or with `*`/`?` wildcards; first matching rule wins; actions are `shape`, `block` and `bypass`.
- Real packet-level effects for shaped applications: added latency, jitter, loss, duplication and a per-direction bandwidth cap, applied to TCP and UDP.
- A SOCKS5 `CONNECT` proxy bound to loopback only (`127.0.0.1:1080` by default), with desktop and CLI lifecycle controls, idle timeout and a connection cap.
- TOML profiles with validation, plus desktop screens for rules, profiles, quick conditioning, advanced parameters and diagnostics.
- Read-only process discovery with an application view and an established-TCP snapshot.
- A desktop UI in Russian and English with persistent light/dark themes: an overview with live packet counters, an applications screen with a per-process rule dropdown, profile cards with inline editing, and a settings screen with driver diagnostics.
- Windows installers (NSIS setup and MSI, per-machine, Russian and English) with the WinDivert files bundled as resources.

## Per-application control on Windows

Requirements:

1. Windows 10 or newer, x64 or x86.
2. Administrator rights — WinDivert loads a signed kernel driver.
3. `WinDivert.dll` and `WinDivert64.sys` next to the executable, or in a directory named `windivert`, `resources/windivert`, or pointed to by `NETCONTROL_WINDIVERT_DIR`.

Fetch the official release (the script verifies the Authenticode signature):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-windivert.ps1
```

Then build and start the desktop app as administrator. The **Applications** screen shows the driver status, lets you pick a profile for each running program and exposes a manual rule field for programs that are not running yet.

To prove the engine works on this machine, run the live check. It asks for elevation, measures `curl.exe` latency without and with a 300 ms rule, prints the engine counters and stops the engine gracefully afterwards:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/verify-shaping.ps1
```

A passing run on a test machine reported 0.20 s baseline, 2.07 s with the rule and 0.23 s after the stop. The added time is much larger than 2 × 300 ms because the delay applies to every packet, so the TCP and TLS handshakes cost several delayed round trips. The same script is useful after changing the engine: a regression shows up as "packets shaped" staying at zero or as latency not returning to the baseline.

The engine also accepts `--seconds N` and `--stop-file PATH` on the `shape` command, which makes it stop on its own and still deliver the packets it holds.

How packets are matched:

- The engine keeps a socket table from `iphlpapi` (with `netstat -ano` as a fallback) and refreshes it at most once per second, or at once when a flow is unknown.
- Packets whose owning process cannot be determined are forwarded untouched; they are never shaped at random.
- Non-first IP fragments and loopback traffic are forwarded untouched.
- Rules are evaluated in order, so a `bypass` rule placed before a wildcard can exclude an application.

The engine stops as soon as the application exits or interception is stopped. It never installs itself.

## SOCKS5

The proxy supports TCP `CONNECT` only: no UDP ASSOCIATE, no authentication. It refuses to bind to anything other than a loopback address.

```sh
curl --socks5-hostname 127.0.0.1:1080 https://example.com
```

Applications that ignore proxy settings (Teams, most Electron apps, games) are **not** affected by SOCKS5; use the Windows packet engine for those.

## Requirements

- Rust stable toolchain.
- Desktop UI: Node.js 22+, pnpm 11, and the platform prerequisites for Tauri 2.
- Windows packet shaping: administrator rights and WinDivert (see above).

## Build and run

```sh
pnpm install --frozen-lockfile
pnpm --dir frontend build          # type-check and bundle the UI
cargo test --workspace             # core unit and integration tests
cargo build --release              # CLI
cargo tauri build                  # desktop bundles
```

The CLI is a thin front end over the same core:

```sh
netcontrol init                    # create the config; refuses to overwrite
netcontrol status                  # platform, config and rule summary
netcontrol processes               # list running processes
netcontrol rules                   # list per-application rules
netcontrol serve 'Unstable call'   # SOCKS5 in the foreground
netcontrol shape                   # packet shaping in the foreground (Windows, admin)
netcontrol doctor                  # diagnose WinDivert and elevation
```

Config path: `%APPDATA%\NetControl\config.toml` on Windows, `~/.config/netcontrol/config.toml` elsewhere. `NETCONTROL_CONFIG` overrides it.

## Shaping semantics

Packet engine (Windows):

- `latency_ms` is added to every packet, netem-style; round-trip time grows by roughly twice the value.
- `jitter_ms` adds a uniformly distributed 0…N ms on top.
- `loss_percent` drops whole IP packets; TCP retransmits, so this is real loss.
- `duplicate_percent` sends a copy of the packet.
- `max_bytes_per_second` is enforced per direction with a token bucket that delays packets instead of dropping them, which keeps TCP usable.

SOCKS5 proxy:

- `latency_ms` is applied once to the first chunk in each direction; `jitter_ms` is applied per chunk. This is a stream-level approximation, not packet scheduling.
- `loss_percent` discards TCP stream chunks and can corrupt application protocols. Keep it at 0 unless you are deliberately testing corruption.
- The listener rejects non-loopback addresses; the proxy is unauthenticated.

## Platform status

| Platform | Per-application shaping | Explicit SOCKS5 | Notes |
| --- | --- | --- | --- |
| Windows | Implemented (WinDivert, administrator rights) | Implemented | Covers TCP and UDP, including Teams media |
| macOS | Not implemented | Implemented | Transparent capture needs a signed Network Extension and Apple entitlements |
| Linux | Not implemented | Implemented | Needs privileged cgroups plus nftables/eBPF integration |

The UI reads these capabilities from the core and disables controls that the host cannot support. It never pretends that a missing engine is running.

## Repository layout

```text
core/                Rust core: proxy, packet engine, policy, process discovery, CLI
core/tests/          End-to-end proxy tests against loopback echo servers
frontend/            React + TypeScript desktop UI
src-tauri/           Tauri desktop shell and IPC commands
scripts/             WinDivert fetch helper
docs/                Platform notes, build guide, ADRs
```

## Author

Created by **Alexander Sharzhukov**.

- GitHub: [github.com/sharzhukov](https://github.com/sharzhukov)
- Telegram: [@sharzhukov](https://t.me/sharzhukov)
- Portfolio: [sharzhukov.com](https://sharzhukov.com)

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md), our [Code of Conduct](CODE_OF_CONDUCT.md), and [SECURITY.md](SECURITY.md) before participating. See [CHANGELOG.md](CHANGELOG.md) and [docs/](docs/) for platform details and architecture decisions.

## License

Apache-2.0. See [LICENSE](LICENSE). WinDivert is a separate project under the LGPL-3.0/GPL-2.0; it is downloaded at setup time and is not part of this source tree.
