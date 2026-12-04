# Building NetControl

NetControl is built locally for the operating system you are using. The project combines Rust, Tauri 2, React, TypeScript, and pnpm.

## Common setup

Install stable Rust with rustup, Node.js 22 or newer, and pnpm 11. From the repository root, install dependencies and the Tauri CLI:

    pnpm install --frozen-lockfile
    cargo install tauri-cli --locked

Run the desktop app during development:

    cargo tauri dev

Build the Rust CLI and run its tests:

    cargo test --workspace --locked
    cargo build --release --locked

## macOS

Install Xcode Command Line Tools:

    xcode-select --install

Build the application bundle:

    cargo tauri build --bundles app

The .app bundle is written under src-tauri/target/release/bundle/macos/. Signed or notarized distribution additionally requires Apple signing credentials and notarization setup. See the [Tauri prerequisites for macOS](https://v2.tauri.app/start/prerequisites/#macos).

## Windows

Install Microsoft C++ Build Tools with Desktop development with C++ selected. Install the Microsoft Edge WebView2 Runtime if it is not already present. In PowerShell at the repository root, run:

    pnpm install --frozen-lockfile
    cargo install tauri-cli --locked
    powershell -ExecutionPolicy Bypass -File scripts/fetch-windivert.ps1
    cargo tauri dev

`fetch-windivert.ps1` downloads the official WinDivert release, verifies its Authenticode signature and copies `WinDivert.dll` and `WinDivert64.sys` into `src-tauri/windivert` (used by `tauri dev` and `cargo run`) and `src-tauri/resources/windivert` (bundled by `tauri build`). Per-application interception additionally needs the application to run as administrator; the UI offers a relaunch button when it is not elevated.

The engine also searches `%APPDATA%\NetControl\windivert` and the directory in `NETCONTROL_WINDIVERT_DIR`, so a copy of `WinDivert.dll` + `WinDivert64.sys` that already exists on the machine (for example from another tool that ships WinDivert) can be used without touching the repository:

    powershell -ExecutionPolicy Bypass -File scripts/fetch-windivert.ps1 -From "C:\path\to\windivert\bin"

After installing the files, `scripts/verify-shaping.ps1` checks the engine end to end: it asks for elevation, applies a temporary 300 ms rule to `curl.exe`, measures latency before, during and after, and reports PASS or FAIL with the engine log. It writes a temporary configuration under `%TEMP%`, so your own configuration is not touched.

Microsoft Defender classifies the official WinDivert archive as `Misleading:Win32/Malgent` on some systems. That is a known false positive caused by other software misusing the driver, but Defender will quarantine the file. NetControl never disables Defender and never asks for an exclusion on its own; if the download is blocked, either add a folder exclusion yourself (`Add-MpPreference -ExclusionPath <folder>`, needs an elevated PowerShell) or supply the two signed files manually.

Build release installers:

    pnpm tauri build

`src-tauri/tauri.conf.json` requests both Windows formats, so the run produces three files:

    src-tauri/target/release/bundle/nsis/NetControl_0.1.0_x64-setup.exe   (~2.2 MB)
    src-tauri/target/release/bundle/msi/NetControl_0.1.0_x64_ru-RU.msi    (~3.2 MB)
    src-tauri/target/release/bundle/msi/NetControl_0.1.0_x64_en-US.msi    (~3.2 MB)

The NSIS installer is per-machine (`installMode: perMachine`), which matches the driver requirement, and ships Russian and English UI languages. The MSI is built through WiX, which may need the Windows VBSCRIPT optional feature enabled. Both installers place `resources/windivert/WinDivert.dll` and `WinDivert64.sys` next to the executable, where the engine looks for them; that payload can be checked without installing:

    7z l src-tauri\target\release\bundle\nsis\NetControl_0.1.0_x64-setup.exe
    msiexec /a src-tauri\target\release\bundle\msi\NetControl_0.1.0_x64_ru-RU.msi /qn TARGETDIR=%TEMP%\netcontrol-msi

The bundle cannot be signed in this repository: without a code-signing certificate Windows SmartScreen will warn about an unknown publisher. Signing is a separate step with your own certificate. See the [Tauri prerequisites for Windows](https://v2.tauri.app/start/prerequisites/#windows) and [Windows installer guide](https://v2.tauri.app/distribute/windows-installer/).

## Linux (Debian / Ubuntu)

Install Tauri system libraries:

    sudo apt update
    sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev librsvg2-dev patchelf

Install Rust, Node.js, and pnpm using the common setup above, then run:

    pnpm install --frozen-lockfile
    cargo install tauri-cli --locked
    cargo tauri dev

Build Linux packages:

    cargo tauri build

Bundles are written under src-tauri/target/release/bundle/. Other distributions need equivalent WebKitGTK, GTK, OpenSSL, and icon dependencies; see [Tauri prerequisites for Linux](https://v2.tauri.app/start/prerequisites/#linux).

## Build output and limitations

Each OS must build its own desktop bundle; a macOS build does not produce Windows or Linux applications. CI checks the frontend and Tauri Rust shell on macOS, Windows, and Ubuntu. Transparent per-application interception is implemented for Windows only; macOS and Linux condition TCP connections only when an application explicitly uses the loopback SOCKS5 proxy.
