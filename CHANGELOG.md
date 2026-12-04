# Changelog

This project is in an early MVP stage. User-facing changes are recorded here.

## Unreleased

- Add per-application traffic control: rules by executable name, path or wildcard, with `shape`, `block` and `bypass` actions.
- Add a Windows packet engine (WinDivert) that shapes TCP and UDP in place, including Microsoft Teams call media.
- Fix the `WINDIVERT_ADDRESS` layout: the direction flag was read from the wrong offset, so inbound packets were never shaped.
- Attribute packets through `GetExtendedTcpTable`/`GetExtendedUdpTable` instead of parsing `netstat`, and rebuild the table on a background thread so capture never waits on it (`netstat` remains a fallback).
- Stop the packet path from allocating: pre-normalised rule patterns, a normalised process cache, borrowed profile references and an allocation-free glob matcher.
- Bound the delay queue by bytes as well as by packet count.
- Refresh the socket table on the first unknown packet and resolve uncached PIDs in-process, so a program that just started is shaped from its first packet instead of after the next refresh.
- Deliver the delayed backlog when interception stops, and handle Ctrl+C in the CLI instead of terminating with packets still queued.
- Fix a lock-order inversion between stopping interception and resetting the configuration that could deadlock the desktop app.
- Add a live `scripts/verify-shaping.ps1` check (measured 0.20 s → 2.07 s → 0.23 s on a Windows 10 machine) and a `-From` option to `scripts/fetch-windivert.ps1` for machines where the download is blocked.
- Add desktop controls for starting and stopping interception, driver diagnostics and an elevated relaunch.
- Add profile rename and delete, and refuse to delete a profile that a rule still uses.
- Add SOCKS5 error replies, handshake/connect timeouts, an idle timeout, a connection cap and clean tunnel shutdown.
- Fix accepted Windows sockets inheriting the listener's non-blocking mode.
- Fix the quick-quality slider overwriting jitter, and the numeric field limit that clamped latency and bandwidth.
- Make `init` refuse to overwrite an existing configuration and write config files atomically.
- Keep the UI usable when the configuration file is invalid; add a reset action that backs up the old file.
- Add per-instance proxy connection and byte counters (`ProxyServer::stats`) and end-to-end SOCKS5 tests against loopback echo servers (echo relay, method and command rejection, refused destination).
- Add process, grouped application, and established TCP connection filters.
- Redesign the desktop interface: one design system, a sticky sidebar and top bar, live packet counters on the overview, editable profile cards, and a dedicated settings page replacing the old debug page.
- Configure Windows packaging in `tauri.conf.json`: NSIS and MSI targets, application icons, publisher and license metadata, Russian and English installer languages, and the WinDivert files as bundled resources.
- Add English and Russian UI, persistent light/dark themes, and a burgundy visual theme.
- Document SOCKS5 versus native interception limits and OS-specific build steps.
