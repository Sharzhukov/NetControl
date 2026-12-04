<#
.SYNOPSIS
    Places WinDivert.dll plus the signed driver next to the NetControl desktop
    executable.

.DESCRIPTION
    Transparent per-application shaping on Windows needs WinDivert.dll and
    WinDivert64.sys (or WinDivert32.sys on 32-bit Windows). This script either
    downloads the official release or takes an existing local copy, verifies the
    signatures and copies the files into:

      src-tauri\windivert\            (used by `tauri dev` / `cargo run`)
      src-tauri\resources\windivert\  (bundled by `tauri build`)

    WinDivert is licensed under the LGPL-3.0 or GPL-2.0; see the LICENSE file
    that ships with the archive. NetControl loads it at runtime and does not
    redistribute it in the source tree.

    Antivirus note: Windows Defender has been observed to flag the WinDivert
    archive as "Misleading:Win32/Malgent" and delete it on download. That is a
    known false positive for packet-capture drivers. This script never disables
    real-time protection; it stops and explains how to add an exclusion
    yourself if the archive is blocked.

.PARAMETER Version
    WinDivert release to download. Defaults to 2.2.2.

.PARAMETER Force
    Overwrite files that are already present.

.PARAMETER From
    Copy WinDivert from an existing directory (or from a path to WinDivert.dll)
    instead of downloading. Useful when the download is blocked or the machine
    is offline. The driver signature must be valid; an unsigned DLL is accepted
    with a warning because you are pointing at a copy you already have.
#>
[CmdletBinding()]
param(
    [string]$Version = '2.2.2',
    [switch]$Force,
    [string]$From
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$root = Split-Path -Parent $PSScriptRoot
$targets = @(
    (Join-Path $root 'src-tauri\windivert'),
    (Join-Path $root 'src-tauri\resources\windivert')
)

function Install-Files {
    param([string]$Source)

    foreach ($target in $targets) {
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        foreach ($name in @('WinDivert.dll', 'WinDivert64.sys', 'WinDivert32.sys', 'LICENSE', 'LICENSE.txt')) {
            $file = Join-Path $Source $name
            if (Test-Path $file) {
                Copy-Item $file $target -Force
            }
        }
        Write-Host "Installed into $target"
    }
}

function Test-Signatures {
    param(
        [string]$Source,
        [switch]$AllowUnsignedDll
    )

    $drivers = @('WinDivert64.sys', 'WinDivert32.sys') |
        Where-Object { Test-Path (Join-Path $Source $_) }
    if (-not $drivers) {
        throw "Neither WinDivert64.sys nor WinDivert32.sys was found in $Source."
    }
    foreach ($name in $drivers) {
        $signature = Get-AuthenticodeSignature (Join-Path $Source $name)
        if ($signature.Status -ne 'Valid') {
            throw "$name signature is not valid ($($signature.Status)). Refusing to install it."
        }
        Write-Host "Signature OK: $name -> $($signature.SignerCertificate.Subject)"
    }

    $dll = Join-Path $Source 'WinDivert.dll'
    $signature = Get-AuthenticodeSignature $dll
    if ($signature.Status -eq 'Valid') {
        Write-Host "Signature OK: WinDivert.dll -> $($signature.SignerCertificate.Subject)"
    } elseif ($AllowUnsignedDll) {
        Write-Warning "WinDivert.dll is not signed ($($signature.Status)); keeping the local copy you pointed at."
    } else {
        throw "WinDivert.dll signature is not valid ($($signature.Status)). Refusing to install it."
    }
}

function Show-NextSteps {
    Write-Host ""
    Write-Host "Next steps:"
    Write-Host "  1. Build the desktop app: pnpm tauri build"
    Write-Host "  2. Run it as administrator (WinDivert loads a kernel driver)."
    Write-Host "  3. Add a rule for the application you want to slow down, then start interception."
}

if (-not $Force -and (Test-Path (Join-Path $targets[0] 'WinDivert.dll'))) {
    Write-Host "WinDivert.dll is already present in $($targets[0]). Use -Force to replace it."
    exit 0
}

if ($From) {
    if (-not (Test-Path $From)) {
        throw "The path given to -From does not exist: $From"
    }
    $source = $From
    if (Test-Path $source -PathType Leaf) {
        $source = Split-Path -Parent $source
    }
    if (-not (Test-Path (Join-Path $source 'WinDivert.dll'))) {
        throw "WinDivert.dll was not found in $source."
    }
    Write-Host "Using existing WinDivert files from $source"
    Test-Signatures -Source $source -AllowUnsignedDll
    Install-Files -Source $source
    Show-NextSteps
    exit 0
}

$cache = Join-Path $env:TEMP "netcontrol-windivert-$Version"
$archive = Join-Path $cache "WinDivert-$Version-A.zip"
$url = "https://github.com/basil00/WinDivert/releases/download/v$Version/WinDivert-$Version-A.zip"

New-Item -ItemType Directory -Force -Path $cache | Out-Null

function Test-ArchiveReadable {
    param([string]$Path)
    if (-not (Test-Path $Path)) { return $false }
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            $magic = New-Object byte[] 4
            $read = $stream.Read($magic, 0, 4)
            return $read -eq 4 -and $magic[0] -eq 0x50 -and $magic[1] -eq 0x4B
        } finally {
            $stream.Dispose()
        }
    } catch {
        return $false
    }
}

if (-not $Force -and (Test-ArchiveReadable $archive)) {
    Write-Host "Using the cached archive at $archive"
} else {
    if (Test-Path $archive) { Remove-Item $archive -Force }
    Write-Host "Downloading $url"
    try {
        Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing
    } catch {
        throw "Could not download WinDivert: $($_.Exception.Message)"
    }
}

if (-not (Test-ArchiveReadable $archive)) {
    Write-Host ""
    Write-Warning "The downloaded archive cannot be opened. Antivirus protection is the usual cause:"
    Write-Host "  Defender detection: Misleading:Win32/Malgent (false positive on packet-capture drivers)."
    Write-Host ""
    Write-Host "Either add an exclusion for the download folder yourself, for example:"
    Write-Host "  (administrator PowerShell)"
    Write-Host "  Add-MpPreference -ExclusionPath '$cache'"
    Write-Host "or reuse a copy you already trust:"
    Write-Host "  powershell -ExecutionPolicy Bypass -File scripts/fetch-windivert.ps1 -From 'C:\path\to\windivert\bin'"
    Write-Host ""
    Write-Host "Without these files NetControl still runs; only per-application interception is disabled."
    exit 1
}

$extracted = Join-Path $cache "WinDivert-$Version-A"
if (Test-Path $extracted) {
    Remove-Item -Recurse -Force $extracted
}
New-Item -ItemType Directory -Force -Path $extracted | Out-Null

try {
    [System.IO.Compression.ZipFile]::ExtractToDirectory($archive, $extracted)
} catch {
    throw "Could not extract $archive. If antivirus removed the file while it was being read, add an exclusion for $cache and run the script again. Details: $($_.Exception.Message)"
}

if (-not (Test-Path (Join-Path $extracted 'WinDivert.dll'))) {
    throw "WinDivert.dll was not found in the downloaded archive."
}

Test-Signatures -Source $extracted
Install-Files -Source $extracted
Show-NextSteps
