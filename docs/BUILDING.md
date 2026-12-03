# Building NetControl

NetControl is built locally for the operating system you are using. The project combines Rust, Tauri 2, React, TypeScript, and pnpm.

## Common setup

Install stable Rust with rustup, Node.js 24, and pnpm 11.25.0 (see the `packageManager` field in the root `package.json`). From the repository root, install the locked workspace dependencies, including the Tauri CLI:

    pnpm install --frozen-lockfile --strict-peer-dependencies

Run the desktop app during development:

    pnpm exec tauri dev

Build the Rust CLI and run its tests:

    cargo test --workspace --locked
    cargo build --release --locked

## macOS

Install Xcode Command Line Tools:

    xcode-select --install

Build the application bundle:

    pnpm exec tauri build --bundles app

The .app bundle is written under src-tauri/target/release/bundle/macos/. Signed or notarized distribution additionally requires Apple signing credentials and notarization setup. See the [Tauri prerequisites for macOS](https://v2.tauri.app/start/prerequisites/#macos).

## Windows

Install Microsoft C++ Build Tools with Desktop development with C++ selected. Install the Microsoft Edge WebView2 Runtime if it is not already present. In PowerShell at the repository root, run:

    pnpm install --frozen-lockfile --strict-peer-dependencies
    pnpm exec tauri dev

Build release bundles:

    pnpm exec tauri build

Installers are written under src-tauri/target/release/bundle/. MSI packaging may require the Windows VBSCRIPT optional feature; NSIS packaging can be selected with pnpm exec tauri build --bundles nsis. See the [Tauri prerequisites for Windows](https://v2.tauri.app/start/prerequisites/#windows) and [Windows installer guide](https://v2.tauri.app/distribute/windows-installer/).

## Linux (Debian / Ubuntu)

Install Tauri system libraries:

    sudo apt update
    sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev librsvg2-dev patchelf

Install Rust, Node.js, and pnpm using the common setup above, then run:

    pnpm install --frozen-lockfile --strict-peer-dependencies
    pnpm exec tauri dev

Build Linux packages:

    pnpm exec tauri build

Bundles are written under src-tauri/target/release/bundle/. Other distributions need equivalent WebKitGTK, GTK, OpenSSL, and icon dependencies; see [Tauri prerequisites for Linux](https://v2.tauri.app/start/prerequisites/#linux).

## Build output and limitations

Each OS must build its own desktop bundle; a macOS build does not produce Windows or Linux applications. CI checks the frontend and Tauri Rust shell on macOS, Windows, and Ubuntu. Transparent per-app interception is not included: the app currently conditions TCP connections only when an application explicitly uses its loopback SOCKS5 proxy.
