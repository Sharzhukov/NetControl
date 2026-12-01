# Contributing

Thanks for considering a contribution. NetControl is experimental; please keep capability claims precise and document platform-specific behavior.

## Before opening a change

- Describe the user-visible behavior and the platforms affected.
- Keep the core safe Rust and avoid privileged behavior without a documented threat model and recovery path.
- Do not silently change system proxy, firewall, routing, or extension settings.
- Add or update focused tests when changing validation or protocol behavior.
- Clearly distinguish TCP stream behavior from IP packet behavior.

## Local checks

```sh
cargo fmt --all -- --check
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
```

The core checks run in CI. The desktop package requires network-fetched Tauri dependencies and platform-specific build verification; do not claim a desktop build until it has been built on the target OS.

## Issues and pull requests

Fork the repository, create a branch in your fork, and open a pull request against `Sharzhukov/NetControl:main`. The maintainer reviews the changes and merges after the Rust core and desktop checks pass.

Include OS version, Rust version, exact command, and relevant logs. Never attach private network captures, credentials, or personal data. Platform-specific changes should include the required entitlement/driver setup, install/uninstall behavior, and a recovery procedure.

## Reporting vulnerabilities

Do not open a public issue for a security vulnerability. Follow the private reporting guidance in [SECURITY.md](SECURITY.md). Please keep reports free of personal data and credentials.

Contributors are expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
