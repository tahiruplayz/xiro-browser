# Builds XIRO Browser for Windows and packs XIRO Search next to it.
#
# Run from a machine with at least 4 GB of RAM (the `windows` crate needs about
# 1.3 GB for one rustc process; 8 GB is comfortable). On Windows 10/11 x64:
#
#   pwsh -File tools/build-windows.ps1
#
# Optional switches:
#   -SkipSearch      do not rebuild xiro-search.exe (use one already in src-tauri/bin)
#   -NoInstaller     build the executable only, skip the NSIS installer
#   -Index <path>    index database to ship (default: search/data/search.db)

[CmdletBinding()]
param(
    [switch]$SkipSearch,
    [switch]$NoInstaller,
    [string]$Index = "search/data/search.db"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Step($text) { Write-Host "`n=== $text" -ForegroundColor Cyan }

# ---------------------------------------------------------------- requirements
Step "Checking the toolchain"
if (-not (Get-Command node -ErrorAction SilentlyContinue)) { throw "Node.js 20+ is required." }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw "Rust 1.92+ is required (https://rustup.rs)." }
$nodeMajor = [int]((node --version).TrimStart("v").Split(".")[0])
if ($nodeMajor -lt 20) { throw "Node.js 20 or newer is required, found $(node --version)." }
$ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB
Write-Host ("Node {0}, Rust {1}, {2:N1} GB RAM" -f (node --version), (rustc --version), $ram)
if ($ram -lt 3.5) {
    Write-Warning "Less than 3.5 GB of RAM: compiling the windows crate can be killed. Close everything, or build on another machine."
}

# ----------------------------------------------------------------- dependencies
Step "Installing JavaScript dependencies"
npm ci
if ($LASTEXITCODE -ne 0) { npm install }

# --------------------------------------------------------------- search engine
New-Item -ItemType Directory -Force -Path "src-tauri/bin" | Out-Null
if ($SkipSearch) {
    Write-Host "Skipping the XIRO Search build (using $((Resolve-Path src-tauri/bin).Path))."
    if (-not (Test-Path "src-tauri/bin/xiro-search.exe")) {
        throw "-SkipSearch was given but src-tauri/bin/xiro-search.exe does not exist."
    }
} else {
    Step "Building the XIRO Search engine (its own workspace)"
    if (-not (Test-Path "search/Cargo.toml")) { throw "search/ is missing; XIRO Search cannot be built." }
    Push-Location search
    cargo build --release
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "the search engine did not build." }
    Pop-Location
    Copy-Item "search/target/release/xiro-search.exe" "src-tauri/bin/xiro-search.exe" -Force
}

if ($Index -and (Test-Path $Index)) {
    Step "Packing the search index"
    Copy-Item $Index "src-tauri/bin/xiro-search-index.db" -Force
    $size = "{0:N0} MB" -f ((Get-Item "src-tauri/bin/xiro-search-index.db").Length / 1MB)
    Write-Host "Index copied ($size). It is unpacked into the browser's data folder on first run."
} else {
    Write-Warning "No index at '$Index'. The browser will start XIRO Search with an empty index that can be crawled."
}

# --------------------------------------------------------------------- browser
Step "Building XIRO Browser and the installer"
if ($NoInstaller) {
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "the interface did not build." }
    Push-Location src-tauri
    cargo build --release
    $code = $LASTEXITCODE
    Pop-Location
    if ($code -ne 0) { throw "the browser did not build." }
    $exe = "src-tauri/target/release/xiro-browser.exe"
} else {
    # `tauri build` runs the interface build itself and then the NSIS bundler.
    npx tauri build
    if ($LASTEXITCODE -ne 0) { throw "the browser or the installer did not build." }
    $exe = "src-tauri/target/release/xiro-browser.exe"
}

if (-not (Test-Path $exe)) { throw "expected $exe but it is not there." }

# ---------------------------------------------------------------- the artifacts
Step "Artifacts"
Get-Item $exe | ForEach-Object { Write-Host ("  {0}  {1:N0} bytes" -f $_.FullName, $_.Length) }
$searchExe = "src-tauri/target/release/xiro-search.exe"
if (Test-Path "src-tauri/bin/xiro-search.exe") {
    Get-Item "src-tauri/bin/xiro-search.exe" | ForEach-Object { Write-Host ("  {0}  {1:N0} bytes" -f $_.FullName, $_.Length) }
}
if (Test-Path "src-tauri/target/release/bundle/nsis") {
    Get-ChildItem "src-tauri/target/release/bundle/nsis/*.exe" | ForEach-Object {
        Write-Host ("  {0}  {1:N0} bytes" -f $_.FullName, $_.Length)
    }
}

Write-Host "`nNext: run tools/verify-windows.ps1 to check the packaged files and start the browser." -ForegroundColor Green
