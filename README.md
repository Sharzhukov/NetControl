# NetControl

NetControl is an experimental, local-first network conditioning tool. This repository contains a Rust CLI and TCP SOCKS5 proxy that can add delay, jitter, per-direction throughput limits, and stream-chunk discard for applications that explicitly connect through it.

**This is an MVP, not a transparent per-application network controller.** It does not capture traffic from running applications, change system proxy settings, install a service, or alter firewall rules. The React screen is wired to the Tauri command bridge for profile selection, editing, process listing, and starting/stopping the local proxy. A macOS `.app` bundle was built and the window/process-list flow were checked on the development Mac.

## What works today

- A SOCKS5 `CONNECT` proxy bound to loopback only (`127.0.0.1:1080` by default), with both CLI and desktop lifecycle controls.
- TOML profiles with added delay, jitter, throughput cap, and stream-chunk discard.
- Read-only process listing through the host OS process utility.
- A process view, an application view grouped by executable/app bundle, and a best-effort filter for processes with established TCP connections.
- Desktop screens for process discovery/filtering, profiles, quick conditioning, advanced parameters, and platform limitations.
- Profile validation and persistent user configuration.
- Rust core unit tests, runnable offline when dependencies are cached.

The proxy supports TCP `CONNECT` only. It does not support UDP, transparent capture, application launching, process-to-rule binding, domain/IP allowlists, traffic counters, a privileged service, or emergency reset. The active-connection list is a snapshot of established TCP sockets gathered with `lsof` (macOS), `netstat` (Windows), or `ss` (Linux); permissions can hide processes, UDP is not included, and an established socket does not mean bytes are currently being transferred. The process filter is a name/path heuristic for display only; selecting or filtering a process does not affect its network traffic. A SOCKS5-aware client must be configured explicitly. An app that ignores proxy settings will continue to connect directly.

## Choose a connection method

NetControl currently supports **explicit SOCKS5 only**: a compatible application must be configured to use `127.0.0.1:1080`. This does not work for applications that do not offer proxy settings, and it does not capture traffic from existing applications automatically. The Applications screen shows system interception as unavailable; it is a future mode and cannot be enabled in this release.

Transparent per-application interception is a separate implementation path, not a toggle over the current proxy. It needs native privileged components and install, signing or approval, and cleanup work on each OS: Apple's Network Extension on macOS, a Windows Filtering Platform callout driver/service on Windows, and privileged cgroup/firewall or eBPF integration on Linux. Process discovery and the disabled UI card do not control traffic.

## Requirements

- Rust stable toolchain.
- Desktop UI: Node.js 24 (the version used in CI), pnpm 11.25.0 (pinned in `package.json`), and the platform prerequisites for Tauri 2. Dependencies are not vendored.

## Build and run the Rust CLI core

```sh
cargo test --workspace --locked
cargo build --release --locked
./target/release/netcontrol init
./target/release/netcontrol status
./target/release/netcontrol processes
./target/release/netcontrol serve 'Unstable call'
```

For a first build, Cargo may need to download dependencies. Add `--offline` only after all dependencies are cached. On Windows, run `.\target\release\netcontrol.exe` instead of `./target/release/netcontrol`.

`init` creates the user config file. On macOS/Linux its default path is `~/.config/netcontrol/config.toml`; on Windows it is `%APPDATA%\NetControl\config.toml`. Edit it to add profiles. `serve` stays in the foreground until stopped. To use the proxy, configure a compatible client to use SOCKS5 at `127.0.0.1:1080` (for curl: `curl --socks5-hostname 127.0.0.1:1080 https://example.com`). DNS behavior depends on the client; `--socks5-hostname` sends host names through SOCKS.

`NETCONTROL_CONFIG=/path/to/config.toml` overrides the config path.

## Run the desktop application

From the repository root, run `pnpm install --frozen-lockfile --strict-peer-dependencies`, then `pnpm exec tauri dev`. The workspace already depends on the Tauri CLI; no separate global install is needed. To create a macOS app bundle, run `pnpm exec tauri build --bundles app`. The desktop window uses Tauri commands to load/save profiles, list processes, and start/stop the proxy. The interface is available for macOS, Windows, and Linux, while native per-app interception remains unavailable. A `.dmg` was not validated because `hdiutil` cannot create disk images in the build environment.

For the OS-specific build steps and packaging notes, see [docs/BUILDING.md](docs/BUILDING.md).

## Author

Created by **Alexander Sharzhukov**.

- GitHub: [github.com/sharzhukov](https://github.com/sharzhukov)
- Telegram: [@sharzhukov](https://t.me/sharzhukov)
- Portfolio: [sharzhukov.com](https://sharzhukov.com)
- Work: [clashcloud.dev](https://clashcloud.dev)

## Shaping semantics and safety

- Base latency is applied once to the first stream chunk in each direction. Jitter adds a time-derived delay from 0 to the configured maximum on each chunk; it is not a cryptographically random source. This is a stream-level approximation, not packet scheduling.
- Rate limit is enforced independently in each direction.
- `loss_percent` discards data chunks in the proxied TCP byte stream. This is **not IP packet loss** and can corrupt application protocols or terminate connections. Keep it at zero unless deliberately testing stream corruption. Real packet loss requires a packet-level network extension/driver.
- The listener rejects non-loopback addresses to avoid exposing an unauthenticated proxy on the network.
- The server is intentionally foreground-only. There is no background daemon or privileged helper.

## Platform status

| Platform | Current support | Missing system component for transparent per-app control |
| --- | --- | --- |
| macOS | Explicit SOCKS5 client configuration; process listing | Signed Network Extension system extension, Apple-approved entitlement/profile, host integration and user authorization |
| Windows | Explicit SOCKS5 client configuration; process listing | Privileged Windows Filtering Platform callout driver/service and installer |
| Linux | Explicit SOCKS5 client configuration; process listing | Privileged cgroup plus nftables/eBPF integration and safe rule cleanup |

The adapters report these limits; they do not claim that native capture is implemented. macOS transparent proxying is possible with Apple's Network Extension APIs, but it requires the system-extension packaging and entitlement path. This source tree does not contain that extension or a signed Developer ID provisioning profile.

## Repository layout

```text
core/                Portable Rust core and CLI
frontend/            React + TypeScript desktop UI
src-tauri/           Tauri desktop shell and IPC commands (separate Cargo project)
docs/adr/            Architecture decisions
.github/workflows/   Core CI
```

## Roadmap

See [docs/ROADMAP.md](docs/ROADMAP.md) and [docs/PLATFORM_SUPPORT.md](docs/PLATFORM_SUPPORT.md). Next: test desktop proxy lifecycle on a separate local port and add connection counters. Native per-app adapters should be separate, auditable platform projects with dedicated signing and cleanup plans.

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md), our [Code of Conduct](CODE_OF_CONDUCT.md), and [SECURITY.md](SECURITY.md) before participating. See [CHANGELOG.md](CHANGELOG.md) for project updates and [docs/adr/](docs/adr/) for architecture decisions.

## License

Apache-2.0. See [LICENSE](LICENSE).
