# Checks a built XIRO installation and starts it, printing what it finds.
#
#   pwsh -File tools/verify-windows.ps1                      # checks ./src-tauri/target/release
#   pwsh -File tools/verify-windows.ps1 -InstallDir "C:\Program Files\XIRO BROWSER"
#   pwsh -File tools/verify-windows.ps1 -Run -OpenClassic        # also starts it
#
# This is the checklist from docs/WINDOWS_TEST_PROCEDURE.md in script form: it
# reports facts, it does not assume anything.

[CmdletBinding()]
param(
    [string]$InstallDir = "src-tauri/target/release",
    [switch]$Run,
    [switch]$OpenClassic
)

$ErrorActionPreference = "Continue"
$problems = 0

function Check($name, $ok, $detail) {
    if ($ok) {
        Write-Host ("  [ ok ] {0} — {1}" -f $name, $detail) -ForegroundColor Green
    } else {
        Write-Host ("  [FAIL] {0} — {1}" -f $name, $detail) -ForegroundColor Red
        $script:problems++
    }
}

Write-Host "`nWindows $([System.Environment]::OSVersion.Version) on $env:PROCESSOR_ARCHITECTURE" -ForegroundColor Cyan
Write-Host "Physical memory: $([math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)) GB"

$exe = Join-Path $InstallDir "xiro-browser.exe"
$search = Join-Path $InstallDir "xiro-search.exe"
$index = Join-Path $InstallDir "xiro-search-index.db"

Write-Host "`nFiles in $InstallDir" -ForegroundColor Cyan
Check "xiro-browser.exe" (Test-Path $exe) $(if (Test-Path $exe) { "{0:N0} bytes" -f (Get-Item $exe).Length } else { "missing" })
Check "xiro-search.exe beside it" (Test-Path $search) $(if (Test-Path $search) { "{0:N0} bytes" -f (Get-Item $search).Length } else { "missing — search will not start" })
Check "search index" (Test-Path $index) $(if (Test-Path $index) { "{0:N0} MB" -f ((Get-Item $index).Length / 1MB) } else { "missing — index starts empty" })

Write-Host "`nWebView2 runtime" -ForegroundColor Cyan
$runtime = Get-ItemProperty "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" -ErrorAction SilentlyContinue
if (-not $runtime) {
    $runtime = Get-ItemProperty "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" -ErrorAction SilentlyContinue
}
Check "WebView2 runtime" ($null -ne $runtime) $(if ($runtime) { "version $($runtime.pv)" } else { "not installed — the installer downloads the bootstrapper" })

Write-Host "`nAuthentic engine files (no modified Microsoft DLLs)" -ForegroundColor Cyan
$dlls = @(Get-ChildItem -Path $InstallDir -Filter "*.dll" -ErrorAction SilentlyContinue)
Check "no WebView2 DLLs shippped" ($dlls.Count -eq 0) "$($dlls.Count) DLL(s) beside the executable"

if ($Run) {
    Write-Host "`nStarting XIRO Browser" -ForegroundColor Cyan
    $argumentList = @()
    if ($OpenClassic) { $argumentList += "https://example.com" }
    $process = Start-Process -FilePath $exe -ArgumentList $argumentList -PassThru
    Start-Sleep -Seconds 6
    Write-Host "  process id $($process.Id), running: $(-not $process.HasExited)"
    $searchProcess = Get-Process -Name "xiro-search" -ErrorAction SilentlyContinue
    Check "XIRO Search started with the browser" ($null -ne $searchProcess) $(if ($searchProcess) { "pid $($searchProcess.Id)" } else { "not running — check the log in %LOCALAPPDATA%\XIRO" })
    Write-Host "`nNow check, by hand:" -ForegroundColor Yellow
    Write-Host "  1. minimise / maximise / close at the top right"
    Write-Host "  2. drag the title bar; drag the window edges to resize; double-click the title bar"
    Write-Host "  3. open a site, Ctrl+T, switch tabs, Ctrl+W"
    Write-Host "  4. type in the address bar: results must come from XIRO Search only"
    Write-Host "  5. right-click the taskbar icon and close XIRO, then check 'xiro-search' is gone from Task Manager"
    Write-Host "  6. start XIRO again; tab, then search again ('Start XIRO Search with the browser' is on by default)"
    Write-Host "  7. Appearance → Vertical tabs; the page must not hide behind the strip"
    Write-Host "  8. Customise on the New Tab page: set a wallpaper, add a widget, restart, check it is still there"
    Write-Host "  9. Settings → Import browser data with Chrome closed"
}

if ($problems -gt 0) {
    Write-Host "`n$problems problem(s) found." -ForegroundColor Red
    exit 1
}
Write-Host "`nAll checks passed." -ForegroundColor Green
