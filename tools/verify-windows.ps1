# Checks a built or installed XIRO and, optionally, starts it.
#
#   pwsh -File tools/verify-windows.ps1                        # files only
#   pwsh -File tools/verify-windows.ps1 -SearchSmoke            # + run xiro-search
#   pwsh -File tools/verify-windows.ps1 -Run -SearchSmoke       # + start the browser
#   pwsh -File tools/verify-windows.ps1 -InstallDir "C:\Program Files\XIRO BROWSER"
#
# -SearchSmoke starts the search engine on a free port with a throwaway index,
# asks it /api/stats and stops it again. That is a real run of a real Windows
# binary, so it is the one runtime check CI performs.
#
# -Run starts the browser, confirms it stays up for a few seconds and that the
# search service is answering, then leaves it running for the manual checklist in
# docs/WINDOWS_TEST_PROCEDURE.md. It is not run in CI: the runner has no desktop.

[CmdletBinding()]
param(
    [string]$InstallDir = "",
    [string]$StageDir = "src-tauri/bin",
    [switch]$Run,
    [switch]$SearchSmoke,
    [switch]$OpenClassic,
    [string]$LogDirectory = "build-logs"
)

$ErrorActionPreference = "Continue"
$ProgressPreference = "SilentlyContinue"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
New-Item -ItemType Directory -Force -Path $LogDirectory | Out-Null
$report = Join-Path $LogDirectory "verify-windows.log"
$lines = [System.Collections.Generic.List[string]]::new()
$failures = 0

function Say($text) { Write-Host $text; $script:lines.Add([string]$text) }

function Check([string]$name, [bool]$ok, [string]$detail) {
    if ($ok) {
        Write-Host ("  [ ok ] {0} — {1}" -f $name, $detail) -ForegroundColor Green
        $script:lines.Add("- ok: $name — $detail")
    } else {
        Write-Host ("  [FAIL] {0} — {1}" -f $name, $detail) -ForegroundColor Red
        $script:lines.Add("- FAIL: $name — $detail")
        $script:failures++
    }
}

function Inform([string]$name, [string]$detail) {
    Write-Host ("  [info] {0} — {1}" -f $name, $detail) -ForegroundColor DarkGray
    $script:lines.Add("- info: $name — $detail")
}

function First-Existing([string[]]$paths) {
    foreach ($path in $paths) {
        if ($path -and (Test-Path $path)) { return $path }
    }
    return $null
}

# Where the browser looks for the engine: beside it, in resources/, in bin/.
function Find-Beside([string]$directory, [string]$file) {
    return First-Existing @(
        (Join-Path $directory $file),
        (Join-Path $directory "resources/$file"),
        (Join-Path $directory "bin/$file")
    )
}

# ------------------------------------------------------------------- where to look

if (-not $InstallDir) {
    $targetDir = $null
    if (Test-Path "src-tauri/Cargo.toml") {
        $json = & cargo metadata --format-version 1 --no-deps --manifest-path "src-tauri/Cargo.toml" 2>$null
        if ($LASTEXITCODE -eq 0 -and $json) { $targetDir = ($json | ConvertFrom-Json).target_directory }
    }
    $InstallDir = if ($targetDir) { Join-Path $targetDir "release" } else { "src-tauri/target/release" }
}

Say "XIRO Browser — installation check"
Say ""
Say ("OS:        Windows {0} ({1})" -f [System.Environment]::OSVersion.Version, $env:PROCESSOR_ARCHITECTURE)
try {
    $ram = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
    Say "Memory:    $ram GB"
} catch { Say "Memory:    unknown" }
Say "Directory: $InstallDir"
Say ""

# ------------------------------------------------------------------------- files

Say "Files"
$browserExe = First-Existing @((Join-Path $InstallDir "xiro-browser.exe"))
if (-not $browserExe) { $browserExe = First-Existing @((Join-Path $InstallDir "XIRO BROWSER.exe")) }
$searchExe = Find-Beside $InstallDir "xiro-search.exe"
$index = Find-Beside $InstallDir "xiro-search-index.db"

Check "xiro-browser.exe" ($null -ne $browserExe) $(if ($browserExe) { "{0:N0} bytes at {1}" -f (Get-Item $browserExe).Length, $browserExe } else { "missing in $InstallDir" })
Check "xiro-search.exe" ($null -ne $searchExe) $(if ($searchExe) { "{0:N0} bytes at {1}" -f (Get-Item $searchExe).Length, $searchExe } else { "missing beside the browser, in resources/ or in bin/ — search cannot start" })
# An index that ships but holds no pages is the reason "search returns nothing"
# looked like a bug: check the page count, not just the file.
$documents = -1
if ($index) {
    Inform "search index" ("{0:N1} MB at {1}" -f ((Get-Item $index).Length / 1MB), $index)
    if ($searchExe) {
        $indexStats = & $searchExe stats --db $index 2>&1
        foreach ($line in $indexStats) {
            if ($line -match '^documents\s+(\d+)') { $documents = [int]$Matches[1] }
        }
        if ($documents -ge 0) {
            Check "search index is not empty" ($documents -gt 0) ("{0} pages indexed" -f $documents)
        } else {
            Inform "search index" "could not read the page count from xiro-search stats"
        }
    }
} else {
    Check "search index ships with the browser" $false "no xiro-search-index.db beside the browser, in resources/ or in bin/ — every query would answer 'no results'"
}

# A build that was never staged (no installer step) still has the files here.
$stagedSearch = First-Existing @((Join-Path $StageDir "xiro-search.exe"))
if (-not $searchExe -and $stagedSearch) {
    Say "  (the staged copy at $stagedSearch exists; the installer did not include it)"
}

Say ""
Say "Runtime"
try {
    $runtime = Get-ItemProperty "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" -ErrorAction SilentlyContinue
    if (-not $runtime) {
        $runtime = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" -ErrorAction SilentlyContinue
    }
    if (-not $runtime) {
        $runtime = Get-ItemProperty "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" -ErrorAction SilentlyContinue
    }
    if ($runtime) { Inform "WebView2 runtime" $runtime.pv } else { Inform "WebView2 runtime" "not found in the registry; the installer can download it" }
} catch { Inform "WebView2 runtime" "could not be read: $_" }

$dlls = @(Get-ChildItem -Path $InstallDir -Filter "*.dll" -ErrorAction SilentlyContinue)
Inform "DLLs beside the browser" $(if ($dlls.Count -eq 0) { "none, as expected (WebView2 is the system runtime)" } else { ($dlls.Name -join ", ") })
Inform "log file" "%LOCALAPPDATA%\com.xiro.browser\xiro.log"

# ------------------------------------------------------------- the search engine

if ($SearchSmoke) {
    Say ""
    Say "Starting the search engine on a free port"
    if (-not $searchExe) {
        Check "search engine runs" $false "no xiro-search.exe to run"
    } else {
        $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
        $listener.Start()
        $port = $listener.LocalEndpoint.Port
        $listener.Stop()
        $smokeDb = Join-Path ([System.IO.Path]::GetTempPath()) ("xiro-smoke-{0}.db" -f $port)
        # Smoke-test the index that actually ships, on a copy so the shipped file is
        # never opened for writing: an empty throwaway database proved only that the
        # service starts, never that search answers anything.
        if ($index) {
            Copy-Item $index $smokeDb -Force
            Say "  (serving a copy of the shipped index: $index)"
        }
        $started = Get-Date
        $startArgs = @{
            FilePath     = $searchExe
            ArgumentList = @("serve", "--db", $smokeDb, "--port", "$port")
            PassThru     = $true
        }
        if ($IsWindows) { $startArgs.WindowStyle = "Hidden" }
        $process = Start-Process @startArgs
        $stats = $null
        try {
            for ($attempt = 0; $attempt -lt 40; $attempt++) {
                Start-Sleep -Milliseconds 250
                if ($process.HasExited) { break }
                try {
                    $stats = Invoke-RestMethod -Uri "http://127.0.0.1:$port/api/stats" -TimeoutSec 2 -ErrorAction Stop
                    break
                } catch { }
            }
            $elapsed = [math]::Round(((Get-Date) - $started).TotalSeconds, 1)
            if ($stats) {
                Check "search engine answers /api/stats" $true ("port {0}, {1}s, {2} documents, {3} hosts" -f $port, $elapsed, $stats.documents, $stats.hosts)
                # A real query against the shipped index: the point of the whole engine.
                if ($index -and $stats.documents -gt 0) {
                    $query = "browser"
                    $answer = $null
                    try {
                        $answer = Invoke-RestMethod -Uri ("http://127.0.0.1:{0}/api/search?q={1}" -f $port, $query) -TimeoutSec 10 -ErrorAction Stop
                    } catch { }
                    $hits = if ($answer -and $answer.results) { @($answer.results).Count } else { 0 }
                    Check "the shipped index answers a query" ($hits -gt 0) ("'{0}' returned {1} result(s)" -f $query, $hits)
                }
            } else {
                Check "search engine answers /api/stats" $false ("no answer on port {0}; exited: {1}" -f $port, $process.HasExited)
            }
        } finally {
            if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
            Remove-Item $smokeDb -Force -ErrorAction SilentlyContinue
            Remove-Item "$smokeDb-shm" -Force -ErrorAction SilentlyContinue
            Remove-Item "$smokeDb-wal" -Force -ErrorAction SilentlyContinue
        }
    }
}

# ------------------------------------------------------------ starting the browser

if ($Run) {
    Say ""
    Say "Starting the browser"
    if (-not $browserExe) {
        Check "browser stays up" $false "nothing to start"
    } else {
        $arguments = @()
        if ($OpenClassic) { $arguments += "https://example.com" }
        $process = Start-Process -FilePath $browserExe -ArgumentList $arguments -PassThru
        Start-Sleep -Seconds 8
        $alive = -not $process.HasExited
        Check "browser stays up for 8 seconds" $alive $(if ($alive) { "pid $($process.Id)" } else { "exited with code $($process.ExitCode)" })
        if ($alive) {
            $children = @(Get-Process -Name "xiro-search" -ErrorAction SilentlyContinue)
            $healthy = $false
            try {
                Invoke-RestMethod -Uri "http://127.0.0.1:8720/api/stats" -TimeoutSec 2 -ErrorAction Stop | Out-Null
                $healthy = $true
            } catch { }
            if ($children.Count -gt 0) {
                Check "XIRO Search came up with the browser" $true ("pid " + (($children | ForEach-Object { $_.Id }) -join ", "))
            } elseif ($healthy) {
                Inform "XIRO Search" "no child process, but port 8720 answers — an instance was already running and is being used"
            } else {
                Check "XIRO Search came up with the browser" $false "no process and nothing on port 8720; see %LOCALAPPDATA%\com.xiro.browser\xiro.log"
            }
        }
    }
    Say ""
    Say "Now check by hand (the full list is in docs/WINDOWS_TEST_PROCEDURE.md):"
    Say "  1. minimise, maximise and close from the top right"
    Say "  2. drag the title bar; resize from every edge and corner; double-click the title bar"
    Say "  3. open a site, Ctrl+T, switch tabs, Ctrl+W"
    Say "  4. type in the address bar: results must come from XIRO Search and say so"
    Say "  5. close XIRO, then confirm xiro-search is gone from Task Manager"
    Say "  6. start XIRO again and search again (start with the browser is on by default)"
    Say "  7. Settings → Appearance → Vertical tabs; pages must not hide behind the strip"
    Say "  8. customise the New Tab page, restart, confirm the wallpaper and widgets stayed"
    Say "  9. Settings → Import browser data, with Chrome closed"
}

Say ""
if ($failures -gt 0) {
    Say "$failures check(s) failed."
    $lines -join "`n" | Out-File -FilePath $report -Encoding utf8
    if ($env:GITHUB_STEP_SUMMARY) { ("## Verification`n`n" + (($lines | Where-Object { $_ -like "*FAIL*" }) -join "`n")) | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8 }
    exit 1
}
Say "All checks passed."
$lines -join "`n" | Out-File -FilePath $report -Encoding utf8
if ($env:GITHUB_STEP_SUMMARY) { ("## Verification`n`nAll checks passed.`n") | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8 }
exit 0
