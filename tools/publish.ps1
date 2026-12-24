# Publishes this repository to GitHub and starts the Windows build.
#
#   pwsh -File tools/publish.ps1 -Repo <owner>/<name>     # first time
#   pwsh -File tools/publish.ps1                          # re-run a build
#   pwsh -File tools/publish.ps1 -DryRun                  # show what it would do
#
# Needs git, and the GitHub CLI (`gh auth login`) to start the workflow and fetch the
# artifact without a browser. Without `gh` it pushes and prints the page to open.

[CmdletBinding()]
param(
    [string]$Repo = "",
    [string]$RemoteUrl = "",
    [string]$Branch = "master",
    [switch]$DryRun,
    [switch]$NoWatch
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

function Run([string]$program, [string[]]$arguments) {
    if ($DryRun) { Write-Host "would run: $program $($arguments -join ' ')"; return }
    Write-Host "+ $program $($arguments -join ' ')" -ForegroundColor DarkGray
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program $($arguments[0]) failed with exit code $LASTEXITCODE" }
}

if ((git status --porcelain)) { throw "The working tree is not clean. Commit or stash first." }

if ($Repo -and -not $RemoteUrl) { $RemoteUrl = "https://github.com/$Repo.git" }

$existing = git remote get-url origin 2>$null
if ($LASTEXITCODE -eq 0 -and $existing) {
    Write-Host "origin is already $existing"
} else {
    if (-not $RemoteUrl) {
        Write-Host "No 'origin' remote yet. Create an empty repository on github.com" -ForegroundColor Yellow
        Write-Host "(no README, no .gitignore), then run:" -ForegroundColor Yellow
        Write-Host "  pwsh -File tools/publish.ps1 -Repo <your-account>/xiro-browser"
        exit 1
    }
    Run "git" @("remote", "add", "origin", $RemoteUrl)
}

Run "git" @("push", "-u", "origin", $Branch)

if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    Write-Host "`nPushed. The GitHub CLI is not installed, so start the build by hand:" -ForegroundColor Cyan
    Write-Host "  1. open the repository on github.com"
    Write-Host "  2. Actions → 'Windows build' → Run workflow → branch: $Branch"
    Write-Host "  3. when it is green, download the artifact 'xiro-browser-windows'"
    Write-Host "  4. unpack it; the files are in artifacts/windows/"
    exit 0
}

if ($DryRun) { Write-Host "would run: gh workflow run windows-build.yml --ref $Branch"; exit 0 }

Run "gh" @("workflow", "run", "windows-build.yml", "--ref", $Branch)
Start-Sleep -Seconds 5
if (-not $NoWatch) { Run "gh" @("run", "watch") }

Write-Host "`nDownloading the artifact" -ForegroundColor Cyan
if (Test-Path "from-ci") { Remove-Item "from-ci" -Recurse -Force }
Run "gh" @("run", "download", "--name", "xiro-browser-windows", "--dir", "from-ci")

$built = "from-ci/artifacts/windows"
if (Test-Path $built) {
    Get-ChildItem $built | ForEach-Object { "  {0,-44} {1,12:N0} bytes" -f $_.Name, $_.Length }
}

Write-Host "`nNext:" -ForegroundColor Green
Write-Host "  pwsh -File tools/verify-windows.ps1 -InstallDir `"$built`" -SearchSmoke"
Write-Host "  # then run 'XIRO BROWSER_*.exe' to install, and:"
Write-Host "  pwsh -File tools/verify-windows.ps1 -InstallDir `<install dir`> -Run -SearchSmoke"
