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
#   -NoCrawl              never crawl; ship only an index that already exists
#   -CrawlPages <n>       page budget for the starter crawl (default: 6000)
#   -HostCaps <spec>      per-host page caps for the crawl, "host=n,host=n"
#   -LogDirectory <path>  where the build logs go (default: build-logs)
#
# Everything it does is written to <LogDirectory>/build-windows.log, so a failed
# build on a CI runner still leaves useful evidence behind.

[CmdletBinding()]
param(
    [switch]$SkipSearch,
    [switch]$NoInstaller,
    [string]$Index = "search/data/search.db",
    [switch]$NoCrawl,
    [int]$CrawlPages = 6000,
    # Big reference sites can carry far more of the index than a news front page,
    # so their allowance is set per host instead of by the single global number.
    [string]$HostCaps = "en.wikipedia.org=700,en.wiktionary.org=150,gutenberg.org=150,developer.mozilla.org=120,docs.python.org=100,go.dev=80,nodejs.org=80,sqlite.org=80,doc.rust-lang.org=80,arxiv.org=80,nasa.gov=120,openlibrary.org=80,learn.microsoft.com=120,w3schools.com=100,khanacademy.org=60,allrecipes.com=60,bbcgoodfood.com=60,seriouseats.com=60,espn.com=60,cricbuzz.com=60,dawn.com=60,geo.tv=50,tribune.com.pk=50,minecraft.wiki=60,stackoverflow.com=80",
    # Sitemaps: how many URLs may come from each seeded site's own sitemap, and
    # how long the whole sitemap pass may take.
    [int]$SitemapPages = 40,
    [int]$SitemapSeconds = 150,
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
$packed = $false

function Get-PackedIndex([string]$source, [string]$destination) {
    # An interrupted crawl leaves its newest pages in `<index>-wal`. Folding the log
    # into the file first means the installed browser ships everything that was
    # crawled; it is done on a copy so the source index is left alone.
    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("xiro-index-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    try {
        $workingIndex = Join-Path $work "index.db"
        Copy-Item $source $workingIndex -Force
        foreach ($suffix in @("-wal", "-shm")) {
            if (Test-Path "$source$suffix") { Copy-Item "$source$suffix" "$workingIndex$suffix" -Force }
        }
        Native "folding the index" $stagedSearch @("compact", "--db", $workingIndex)
        $report = & $stagedSearch stats --db $workingIndex 2>&1
        $pages = 0
        foreach ($line in $report) {
            if ($line -match '^documents\s+(\d+)') { $pages = [int]$Matches[1] }
        }
        if ($pages -le 0) { return 0 }
        Copy-Item $workingIndex $destination -Force
        return $pages
    } finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if ($Index -and (Test-Path $Index)) {
    Note "Packing the search index"
    $pages = Get-PackedIndex $Index $stagedIndex
    if ($pages -gt 0) {
        $packed = $true
        Write-Host "Packed $Index ($(Format-Bytes (Get-Item $stagedIndex).Length)) with $pages pages as $stagedIndex"
    } else {
        Write-Warning "'$Index' holds no pages; crawling instead."
    }
}

# ------------------------------------------------------------------- the crawl
#
# A browser whose index holds nothing answers every query with "no results",
# which reads as broken search. Unless an index was packed above, crawl the seed
# lists here so the installer ships real pages. A crawl that cannot reach the
# network is a warning, never a build failure.

if (-not $packed -and -not $NoCrawl) {
    Note "Crawling a starter index ($CrawlPages pages)"
    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("xiro-crawl-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    try {
        $seedFile = Join-Path $work "seeds.txt"
        $seedLines = [System.Collections.Generic.List[string]]::new()
        foreach ($list in @("search/seeds.txt", "search/seeds2.txt", "search/seeds3.txt", "search/seeds4.txt", "search/seeds5.txt")) {
            if (Test-Path $list) {
                foreach ($line in Get-Content $list) {
                    if ($line.Trim() -and -not $line.Trim().StartsWith("#")) { $seedLines.Add($line.Trim()) }
                }
            }
        }
        $seedLines | Sort-Object -Unique | Set-Content -Path $seedFile -Encoding utf8
        Write-Host "  $($seedLines.Count) seed(s) from search/seeds.txt to seeds5.txt"
        $crawlLog = Join-Path $stepDir ("{0:00}-{1}.log" -f ($script:stepCount + 1), "crawling-the-starter-index")
        $crawlDb = Join-Path $work "index.db"
        Write-Host "> xiro-search crawl --db $crawlDb --seeds $seedFile --max-pages $CrawlPages" -ForegroundColor DarkGray
        & $stagedSearch crawl --db $crawlDb --seeds $seedFile --max-pages "$CrawlPages" --per-host 25 --host-caps "$HostCaps" --sitemaps "$SitemapPages" --sitemap-seconds "$SitemapSeconds" --delay-ms 60 --depth 2 --concurrency 14 2>&1 |
            Tee-Object -FilePath $crawlLog | Out-Host
        $crawlCode = $LASTEXITCODE
        if ($crawlCode -ne 0) {
            Write-Warning "the crawl exited with $crawlCode; see $crawlLog"
        }
        if (Test-Path $crawlDb) {
            $pages = Get-PackedIndex $crawlDb $stagedIndex
            if ($pages -gt 0) {
                $packed = $true
                Write-Host "Crawled and packed $pages pages ($(Format-Bytes (Get-Item $stagedIndex).Length)) as $stagedIndex"
            }
        }
    } catch {
        Write-Warning "the starter crawl failed ($_); falling back to an empty index"
    } finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if (-not $packed) {
    Note "Creating an empty search index"
    Write-Warning "No pages were crawled; shipping an empty index. Search will answer 'no results' until one is crawled."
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
