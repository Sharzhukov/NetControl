# Downloading NetControl CI builds

The **Desktop build artifacts** GitHub Actions workflow compiles the desktop
app on pull requests, pushes to `main`, and manual runs. The existing
**Rust core** and **Desktop frontend and shell** workflows remain separate:
they run tests/lints and verify integration. Artifact CI compiles production
binaries and checks the output exists; it does not launch a graphical session.

1. Open [Desktop build artifacts](https://github.com/Sharzhukov/NetControl/actions/workflows/desktop-build.yml).
2. Pick a successful run. Prefer a run on `main` for a repository build; a PR
   artifact runs the code proposed by that PR.
3. In **Artifacts**, download the entry for your OS and unpack the outer
   Actions ZIP. It contains the package below and `SHA256SUMS.txt`.

| Artifact | Inside | Requirements |
| --- | --- | --- |
| `netcontrol-linux-x86_64` | `tar.gz` with `netcontrol-desktop` | x86-64 Linux with compatible GTK/WebKitGTK 4.1 runtime libraries. Built on Ubuntu 24.04; older distributions are not guaranteed. |
| `netcontrol-macos-arm64` | `tar.gz` with `NetControl.app` | Apple Silicon only. No Developer ID signing or notarization is configured; macOS may block a downloaded CI build. |
| `netcontrol-windows-x86_64` | ZIP with `netcontrol-desktop.exe` | 64-bit Windows with Microsoft Edge WebView2 Runtime. Not an installer; no Authenticode signing. |

On Linux/macOS, compare the result of `shasum -a 256 <archive>` with
`SHA256SUMS.txt`. On Windows, use `Get-FileHash -Algorithm SHA256 <archive>`.
These checksums help detect a damaged download, not establish publisher identity.

Artifacts are retained for seven days. The workflow never publishes a GitHub
Release. These are development builds; no installer validation or GUI smoke
test is implied. See [Building](BUILDING.md) to build locally.
