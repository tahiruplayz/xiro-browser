# Builds XIRO Browser for Windows and packs XIRO Search next to it.
#
# Run from the repository root on Windows 10/11 x64:
#
#   pwsh -File tools/build-windows.ps1
#
# Needs: Node 20+, Rust (MSVC toolchain), 4 GB of RAM or more (8 GB comfortable —
# compiling the `windows` crate needs about 1.3 GB for a single rustc process).
#
# Switches:
#   -SkipSearch           reuse an existing src-tauri/bin/xiro-search.exe
#   -NoInstaller          build the executable only, skip the NSIS installer
#   -Index <path>         index database to ship (default: search/data/search.db)
#   -LogDirectory <path>  where the build logs go (default: build-logs)
#
# Everything it does is written to <LogDirectory>/build-windows.log, so a failed
# build on a CI runner still leaves useful evidence behind.

[CmdletBinding()]
param(
    [switch]$SkipSearch,
    [switch]$NoInstaller,
    [string]$Index = "search/data/search.db",
    [string]$LogDirectory = "build-logs"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
New-Item -ItemType Directory -Force -Path $LogDirectory | Out-Null
try { Start-Transcript -Path (Join-Path $LogDirectory "build-windows.log") -Force | Out-Null } catch { Write-Warning "cannot start the transcript: $_" }

$script:currentLog = $null

# A throw from any step lands here: say what failed, print the tail of the step's own
# log, close the transcript, and exit non-zero so CI marks the step failed.
trap {
    Write-Host "`nBUILD FAILED: $($_.Exception.Message)" -ForegroundColor Red
    if ($script:currentLog -and (Test-Path $script:currentLog)) {
        Write-Host "Tail of $($script:currentLog):" -ForegroundColor Red
        Get-Content $script:currentLog -Tail 60 | ForEach-Object { Write-Host "    $_" }
    }
    "BUILD FAILED: $($_.Exception.Message)" | Out-File -FilePath (Join-Path $LogDirectory "build-windows.log") -Append -Encoding utf8
    try { Stop-Transcript | Out-Null } catch { }
    exit 1
}

# --------------------------------------------------------------------- helpers

function Note($text) { Write-Host "`n=== $text" -ForegroundColor Cyan }

# Runs a native program and stops the build if it fails. Every line goes to the
# console and to its own file under <LogDirectory>/steps/, because a transcript can
# be cut short when a step throws — and the compiler's messages are the whole point
# of keeping a log.
$script:stepCount = 0
$stepDir = Join-Path $LogDirectory "steps"
New-Item -ItemType Directory -Force -Path $stepDir | Out-Null

function Native([string]$label, [string]$program, [string[]]$arguments) {
    $script:stepCount++
    $safe = ($label -replace "[^A-Za-z0-9]+", "-").Trim("-")
    $stepLog = Join-Path $stepDir ("{0:00}-{1}.log" -f $script:stepCount, $safe)
    $script:currentLog = $stepLog
    Write-Host "> $program $($arguments -join ' ')" -ForegroundColor DarkGray
    "> $program $($arguments -join ' ')" | Out-File -FilePath $stepLog -Encoding utf8
    & $program @arguments 2>&1 | Tee-Object -FilePath $stepLog -Append | Out-Host
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        Write-Host "`n$label failed with exit code $code. Last lines of ${stepLog}:" -ForegroundColor Red
        Get-Content $stepLog -Tail 40 | ForEach-Object { Write-Host "    $_" }
        throw "$label failed with exit code $code"
    }
    $script:currentLog = $null
}

# `cargo` may be redirected with CARGO_TARGET_DIR, so never guess the output path.
function Get-TargetDirectory([string]$manifest) {
    $json = & cargo metadata --format-version 1 --no-deps --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed for $manifest" }
    return ($json | ConvertFrom-Json).target_directory
}

function Format-Bytes([long]$bytes) {
    if ($bytes -ge 1MB) { return "{0:N1} MB" -f ($bytes / 1MB) }
    if ($bytes -ge 1KB) { return "{0:N0} KB" -f ($bytes / 1KB) }
    return "$bytes bytes"
}

$summary = [System.Collections.Generic.List[string]]::new()
$summary.Add("# XIRO Browser — Windows build")
$summary.Add("")

# ---------------------------------------------------------------- requirements

Note "Checking the toolchain"
foreach ($tool in @("node", "npm", "cargo", "rustc")) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool is not on PATH. Install Node 20+ and Rust (https://rustup.rs) first."
    }
}
$nodeVersion = (node --version).Trim()
$nodeMajor = [int]($nodeVersion.TrimStart("v").Split(".")[0])
if ($nodeMajor -lt 20) { throw "Node 20 or newer is required, found $nodeVersion." }
$rustVersion = (rustc --version).Trim()

$ramGB = 0
try {
    $ramGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
} catch {
    Write-Warning "cannot read the amount of memory: $_"
}
Write-Host "Node $nodeVersion, $rustVersion, $ramGB GB RAM"
$summary.Add("- Node ``$nodeVersion``, ``$rustVersion``, $ramGB GB RAM")
if ($ramGB -gt 0 -and $ramGB -lt 3.5) {
    Write-Warning "$ramGB GB is not enough: compiling the windows crate can be killed by the system. Close other programs or build on another machine."
}

# ----------------------------------------------------------------- dependencies

Note "Installing JavaScript dependencies"
if (Test-Path "package-lock.json") {
    & npm ci
    if ($LASTEXITCODE -ne 0) {
        if ($env:CI) { throw "npm ci failed; the lockfile and package.json disagree." }
        Write-Warning "npm ci failed; falling back to npm install."
        Native "npm install" "npm" @("install")
    }
} else {
    Write-Warning "no package-lock.json; using npm install"
    Native "npm install" "npm" @("install")
}

# ------------------------------------------------------------------ search exe

$stage = "src-tauri/bin"
New-Item -ItemType Directory -Force -Path $stage | Out-Null
$stagedSearch = Join-Path $stage "xiro-search.exe"

if ($SkipSearch) {
    if (-not (Test-Path $stagedSearch)) {
        throw "-SkipSearch was given but $stagedSearch does not exist."
    }
    Write-Host "Reusing $stagedSearch (no rebuild requested)."
} else {
    Note "Building the XIRO Search engine"
    if (-not (Test-Path "search/Cargo.toml")) { throw "search/ is missing; XIRO Search cannot be built." }
    $searchTarget = Get-TargetDirectory "search/Cargo.toml"
    Native "the XIRO Search build" "cargo" @("build", "--release", "--manifest-path", "search/Cargo.toml")
    $searchExe = Join-Path $searchTarget "release/xiro-search.exe"
    if (-not (Test-Path $searchExe)) { throw "the search engine built but $searchExe is not there." }
    Copy-Item $searchExe $stagedSearch -Force
    Write-Host "Staged $stagedSearch ($(Format-Bytes (Get-Item $stagedSearch).Length))"
}

# ------------------------------------------------------------------- the index
#
# The installer ships an index beside the executable; on first run the browser
# copies it into its writable data folder. Without one the search service simply
# starts empty, so an empty-but-valid database is generated rather than failing.

$stagedIndex = Join-Path $stage "xiro-search-index.db"
if ($Index -and (Test-Path $Index)) {
    Note "Packing the search index"
    # An interrupted crawl leaves its newest pages in `<index>-wal`. Folding the log
    # into the file first means the installed browser ships everything that was
    # crawled; it is done on a copy so the developer's index is left alone.
    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("xiro-index-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    try {
        $workingIndex = Join-Path $work "index.db"
        Copy-Item $Index $workingIndex -Force
        foreach ($suffix in @("-wal", "-shm")) {
            if (Test-Path "$Index$suffix") { Copy-Item "$Index$suffix" "$workingIndex$suffix" -Force }
        }
        Native "folding the index" $stagedSearch @("compact", "--db", $workingIndex)
        Copy-Item $workingIndex $stagedIndex -Force
        Write-Host "Packed $Index ($(Format-Bytes (Get-Item $stagedIndex).Length)) as $stagedIndex"
    } finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }
} else {
    Note "Creating an empty search index"
    Write-Warning "No index at '$Index'; shipping an empty one. Crawl first to ship real results."
    Native "the empty index" $stagedSearch @("stats", "--db", $stagedIndex)
    if (-not (Test-Path $stagedIndex)) { throw "the search engine did not create $stagedIndex." }
    Write-Host "Created $stagedIndex ($(Format-Bytes (Get-Item $stagedIndex).Length))"
}
$indexSize = Format-Bytes (Get-Item $stagedIndex).Length
$summary.Add("- Search engine staged, index $indexSize")

# --------------------------------------------------------------------- browser

Note "Building XIRO Browser"
$targetDir = Get-TargetDirectory "src-tauri/Cargo.toml"
if ($NoInstaller) {
    Native "the interface build" "npm" @("run", "build")
    Native "the browser build" "cargo" @("build", "--release", "--manifest-path", "src-tauri/Cargo.toml")
} else {
    # `tauri build` runs `npm run build` itself, then the NSIS bundler.
    Native "the bundle (interface, browser, installer)" "npx" @("tauri", "build")
}
$browserExe = Join-Path $targetDir "release/xiro-browser.exe"
if (-not (Test-Path $browserExe)) { throw "the browser built but $browserExe is not there." }

# Put the search files beside the browser so it can be started straight from the
# build directory: `tools/verify-windows.ps1 -Run` does exactly that.
$runDir = Join-Path $targetDir "release"
foreach ($file in @("xiro-search.exe", "xiro-search-index.db")) {
    Copy-Item (Join-Path $stage $file) (Join-Path $runDir $file) -Force
}

# ------------------------------------------------------------------- artifacts

Note "Collecting the artifacts"
# Cargo's target directory depends on the workspace layout and on CARGO_TARGET_DIR,
# so everything worth shipping is copied into one predictable folder instead.
$outDir = "artifacts/windows"
if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$artifactPaths = @($browserExe, (Join-Path $runDir "xiro-search.exe"), (Join-Path $runDir "xiro-search-index.db"))
if (Test-Path (Join-Path $targetDir "release/bundle/nsis")) {
    $artifactPaths += @(Get-ChildItem (Join-Path $targetDir "release/bundle/nsis") -Filter "*.exe" | ForEach-Object { $_.FullName })
}
$collected = [System.Collections.Generic.List[object]]::new()
foreach ($path in $artifactPaths) {
    if (-not (Test-Path $path)) { Write-Warning "not found: $path"; continue }
    Copy-Item $path (Join-Path $outDir (Split-Path -Leaf $path)) -Force
    $collected.Add((Join-Path $outDir (Split-Path -Leaf $path)))
}
$artifactPaths = $collected
$artifacts = [System.Collections.Generic.List[object]]::new()
$installers = @($artifactPaths | Where-Object { $_ -like "*setup.exe" })
foreach ($path in $artifactPaths) {
    if (-not (Test-Path $path)) { continue }
    $item = Get-Item $path
    $hash = (Get-FileHash $item.FullName -Algorithm SHA256).Hash
    $artifacts.Add([pscustomobject]@{
            Name   = $item.Name
            Path   = $item.FullName
            Size   = Format-Bytes $item.Length
            Sha256 = $hash
        })
    Write-Host ("  {0,-42} {1,10}  {2}" -f $item.Name, (Format-Bytes $item.Length), $hash.Substring(0, 16))
}

if ($installers.Count -eq 0 -and -not $NoInstaller) {
    Write-Warning "No NSIS installer was produced: look for the bundler's message in the log above."
}

$summary.Add("")
$summary.Add("| File | Size | SHA-256 |")
$summary.Add("| --- | --- | --- |")
foreach ($artifact in $artifacts) { $summary.Add("| ``$($artifact.Name)`` | $($artifact.Size) | ``$($artifact.Sha256)`` |") }
$summary.Add("")
$summary.Add("Collected in ``$outDir``. Next: ``pwsh -File tools/verify-windows.ps1 -Run -SearchSmoke``")

if ($env:GITHUB_STEP_SUMMARY) {
    $summary -join "`n" | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
}
if ($env:GITHUB_OUTPUT) {
    "artifact_dir=$outDir" | Out-File -FilePath $env:GITHUB_OUTPUT -Append -Encoding utf8
}

Write-Host "`nBuild finished. Artifacts above; log in $(Join-Path $LogDirectory 'build-windows.log')." -ForegroundColor Green
Write-Host "Next: pwsh -File tools/verify-windows.ps1 -Run -SearchSmoke" -ForegroundColor Green
try { Stop-Transcript | Out-Null } catch { }
