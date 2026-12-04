<#
.SYNOPSIS
    Live end-to-end check of per-application shaping on this machine.

.DESCRIPTION
    Transparent shaping needs administrator rights, because WinDivert loads a
    kernel driver. The script asks for elevation, then:

      1. writes a temporary configuration with a 300 ms "Slow" profile and a
         rule for curl.exe;
      2. measures HTTPS latency for curl.exe without shaping;
      3. starts `netcontrol shape` with that configuration and measures again;
      4. reads the engine counters from its output;
      5. stops the engine and measures once more.

    It never changes the system proxy, firewall rules or driver state. The
    engine runs only while the script runs. Nothing is installed.

    Results are written to the console and to the report file so the run can be
    inspected after the window closes.

.PARAMETER Url
    HTTPS endpoint used for the measurement. Defaults to https://www.example.com

.PARAMETER LatencyMs
    Latency applied to curl.exe. Defaults to 300.

.PARAMETER Report
    Path of the report file. Defaults to %TEMP%\netcontrol-shaping-report.txt

.PARAMETER NoElevate
    Fail instead of asking for elevation (used when the caller is already
    elevated and does not want a second window).
#>
[CmdletBinding()]
param(
    [string]$Url = 'https://www.example.com',
    [int]$LatencyMs = 300,
    [string]$Report = (Join-Path $env:TEMP 'netcontrol-shaping-report.txt'),
    [switch]$NoElevate
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Test-Elevated {
    $identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    return $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-Elevated)) {
    if ($NoElevate) {
        throw "This check needs administrator rights: restart the shell as administrator and run it again."
    }
    Write-Host "Requesting administrator rights..."
    $arguments = @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-NoExit', '-File', "`"$PSCommandPath`"",
        '-Url', $Url, '-LatencyMs', $LatencyMs, '-Report', "`"$Report`"", '-NoElevate'
    )
    Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $arguments | Out-Null
    Write-Host "A new elevated window is running the check. The report will be written to:"
    Write-Host "  $Report"
    exit 0
}

$lines = New-Object System.Collections.Generic.List[string]
function Say {
    param([string]$Text)
    $lines.Add($Text)
    Write-Host $Text
}

$root = Split-Path -Parent $PSScriptRoot
try {
    # The workspace target directory lives at the repository root; a standalone
    # build of the core crate puts it under core\target.
    $binary = @(
        (Join-Path $root 'target\release\netcontrol.exe'),
        (Join-Path $root 'target\debug\netcontrol.exe'),
        (Join-Path $root 'core\target\release\netcontrol.exe'),
        (Join-Path $root 'core\target\debug\netcontrol.exe')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $binary) {
        throw "netcontrol.exe was not built. Run: cargo build -p netcontrol-core --release"
    }

    $driverDir = @(
        (Join-Path $root 'src-tauri\windivert'),
        (Join-Path $root 'src-tauri\resources\windivert'),
        (Join-Path $env:APPDATA 'NetControl\windivert')
    ) | Where-Object { Test-Path (Join-Path $_ 'WinDivert.dll') } | Select-Object -First 1
    if (-not $driverDir) {
        throw "WinDivert.dll was not found. Run scripts/fetch-windivert.ps1 first."
    }
    $env:NETCONTROL_WINDIVERT_DIR = $driverDir

    $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
    if (-not (Test-Path $curl)) {
        throw "curl.exe was not found in $env:SystemRoot\System32; this check needs the Windows curl."
    }

    $work = Join-Path $env:TEMP ("netcontrol-shaping-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    $config = Join-Path $work 'config.toml'
    $log = Join-Path $work 'shape.log'
} catch {
    Say "ERROR: $($_.Exception.Message)"
    $lines | Set-Content -Path $Report -Encoding utf8
    Write-Host ""
    Write-Host "Report written to $Report"
    exit 2
}

@"
listen = "127.0.0.1:1080"
active_profile = "Slow"
idle_timeout_secs = 300
max_connections = 512
interception_enabled = true

[[profiles]]
name = "Slow"
latency_ms = $LatencyMs
jitter_ms = 0
loss_percent = 0
duplicate_percent = 0
max_bytes_per_second = 0

[[rules]]
app = "curl.exe"
action = "shape"
profile = "Slow"
enabled = true
"@ | Set-Content -Path $config -Encoding ascii

$env:NETCONTROL_CONFIG = $config
# Explain per-process attribution in the engine log; the report shows it on
# failure.
$env:NETCONTROL_TRACE = '1'

function Measure-Curl {
    param([int]$Runs = 5)

    $samples = @()
    for ($i = 0; $i -lt $Runs; $i++) {
        $value = & $curl -s -S -o NUL --max-time 30 -w '%{time_total}' $Url 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $value) {
            throw "curl failed for $Url (exit $LASTEXITCODE). Check the network connection."
        }
        $samples += [double]::Parse($value, [Globalization.CultureInfo]::InvariantCulture)
    }
    $sorted = $samples | Sort-Object
    return [math]::Round($sorted[[int][math]::Floor($sorted.Count / 2)], 3)
}

function Stop-Engine {
    param($Process)
    if ($Process -and -not $Process.HasExited) {
        Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue
        $Process.WaitForExit(5000) | Out-Null
    }
}

$engine = $null
try {
    Say "NetControl shaping check"
    Say "  binary : $binary"
    Say "  driver : $driverDir"
    Say "  target : $Url"
    Say "  rule   : curl.exe -> ${LatencyMs} ms latency"
    Say ""

    Say "1/3 baseline latency without shaping"
    $baseline = Measure-Curl
    Say "    median $baseline s"
    Say ""

    Say "2/3 starting the packet engine"
    $stopFile = Join-Path $work 'stop'
    $engine = Start-Process -FilePath $binary -ArgumentList @('shape', '--stop-file', $stopFile) -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -WindowStyle Hidden
    Start-Sleep -Seconds 3
    if ($engine.HasExited) {
        $stderr = if (Test-Path "$log.err") { Get-Content "$log.err" -Raw } else { '' }
        throw "The engine exited immediately. Its output: $stderr"
    }

    $shaped = Measure-Curl
    Start-Sleep -Seconds 3
    $stats = ''
    if (Test-Path $log) {
        $stats = (Get-Content $log | Where-Object { $_ -match 'packets=' } | Select-Object -Last 1)
    }
    Say "    median $shaped s"
    if ($stats) { Say "    engine counters: $stats" }
    Say ""

    # Ask for a graceful stop: the engine delivers the packets it still holds.
    New-Item -ItemType File -Path $stopFile -Force | Out-Null
    if (-not $engine.WaitForExit(15000)) {
        Say "    the engine did not stop in 15 s; terminating it"
        Stop-Engine $engine
    }
    $engine = $null
    Start-Sleep -Seconds 1
    Say "3/3 latency after stopping the engine"
    $after = Measure-Curl -Runs 3
    Say "    median $after s"
    Say ""

    $shapedPackets = 0
    if ($stats -match 'shaped=(\d+)') {
        $shapedPackets = [int]$Matches[1]
    }

    $delta = [math]::Round($shaped - $baseline, 3)
    $recovered = [math]::Abs($after - $baseline)
    $expected = [math]::Round(2 * $LatencyMs / 1000.0, 3)

    Say "Result"
    Say "  baseline        : $baseline s"
    Say "  with shaping    : $shaped s"
    Say "  after stop      : $after s"
    Say "  added latency   : $delta s (at least about $expected s: the delay applies to every packet, so a TCP+TLS handshake costs several round trips)"
    Say "  back to normal  : $([math]::Round($recovered, 3)) s difference"
    Say "  packets shaped  : $shapedPackets"

    $ok = $delta -ge ($expected * 0.6) -and $recovered -le [math]::Max(0.15, $expected * 0.4) -and $shapedPackets -gt 0
    if ($ok) {
        Say "  VERDICT: PASS - per-application shaping works on this machine."
    } else {
        Say "  VERDICT: FAIL - see the notes below."
        Say ""
        if ($shapedPackets -eq 0) {
            Say "  The engine ran but shaped no curl.exe packets. Likely causes:"
            Say "    - another tool redirects this machine's traffic (a DPI bypass or a local proxy),"
            Say "      so the packets belong to that tool, not to curl.exe;"
            Say "    - curl.exe is not the process that owns the connection;"
            Say "    - another WinDivert user (for example a DPI bypass) holds the driver."
        }
        if ($delta -lt ($expected * 0.6)) {
            Say "  The added latency is smaller than expected: check the engine counters above."
        }
        if ($recovered -gt [math]::Max(0.15, $expected * 0.4)) {
            Say "  Latency did not return to the baseline: another shaper may still be running."
        }
        if (Test-Path $log) {
            Say ""
            Say "  Engine log (last 15 lines):"
            Get-Content $log -Tail 15 | ForEach-Object { Say "    $_" }
        }
        if (Test-Path "$log.err") {
            $errors = Get-Content "$log.err" -Tail 15
            if ($errors) {
                Say ""
                Say "  Engine stderr (last 15 lines):"
                $errors | ForEach-Object { Say "    $_" }
            }
        }
    }
    $script:exitCode = if ($ok) { 0 } else { 1 }
} catch {
    Say ""
    Say "ERROR: $($_.Exception.Message)"
    $script:exitCode = 2
} finally {
    Stop-Engine $engine
    Remove-Item Env:\NETCONTROL_CONFIG -ErrorAction SilentlyContinue
    Remove-Item Env:\NETCONTROL_TRACE -ErrorAction SilentlyContinue
    $lines | Set-Content -Path $Report -Encoding utf8
    Write-Host ""
    Write-Host "Report written to $Report"
    Write-Host "Temporary files: $work"
    if ($script:exitCode -ne 0) {
        Write-Host "The engine has been stopped. Nothing was installed or changed."
    }
    exit $script:exitCode
}
