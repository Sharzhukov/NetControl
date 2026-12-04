# ADR 0002: Keep explicit proxy and native interception as separate modes

- Status: Superseded in part by ADR 0003 (Windows packet engine); the SOCKS5-only rule still applies to macOS and Linux
- Date: 2026-12-01

## Context

The SOCKS5 proxy conditions TCP connections only after a client explicitly routes them through the local listener. Many desktop apps have no configurable proxy or ignore system proxy preferences. Process enumeration and established-connection snapshots cannot redirect their traffic. Transparent interception has different privileged APIs, distribution requirements, and recovery risks on each supported OS.

## Decision

Expose SOCKS5 as the only available connection method in the MVP. In the UI, describe its per-app configuration requirement and show native system interception as unavailable. Never claim interception, process-based traffic selection, UDP shaping, or system-wide control until a platform adapter is implemented and tested.

Implement future interception as distinct platform adapters with documented install/uninstall, permissions, signing, identity matching, failure recovery, and integration tests. Do not silently change system settings.

## Consequences

Users can test compatible clients today. Unsupported apps cannot be conditioned in this release. Future adapters may enable no-proxy configuration for applications, but require independent OS-specific design, review, and validation.
