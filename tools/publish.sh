#!/usr/bin/env bash
# Publishes this repository to GitHub and starts the Windows build.
#
#   tools/publish.sh --repo <owner>/<name>            # first time
#   tools/publish.sh                                  # re-run a build
#   tools/publish.sh --dry-run                        # show what it would do
#
# Requires: git, and the GitHub CLI (`gh`) logged in (`gh auth login`) to start the
# workflow and download the artifact without opening a browser. Without `gh` the
# script pushes and then prints the page to open.
set -euo pipefail

repo=""
remote_url=""
branch="master"
dry_run=0
watch=1

while [ $# -gt 0 ]; do
    case "$1" in
        --repo) repo="$2"; shift 2 ;;
        --remote-url) remote_url="$2"; shift 2 ;;
        --branch) branch="$2"; shift 2 ;;
        --dry-run) dry_run=1; shift ;;
        --no-watch) watch=0; shift ;;
        -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

run() {
    if [ "$dry_run" = 1 ]; then echo "would run: $*"; else echo "+ $*"; "$@"; fi
}

cd "$(dirname "$0")/.."

if [ -n "$(git status --porcelain)" ]; then
    echo "The working tree is not clean. Commit or stash first:" >&2
    git status --short >&2
    exit 1
fi

if [ -n "$repo" ] && [ -z "$remote_url" ]; then
    remote_url="https://github.com/$repo.git"
fi

if git remote get-url origin >/dev/null 2>&1; then
    echo "origin is already $(git remote get-url origin)"
else
    if [ -z "$remote_url" ]; then
        echo "No 'origin' remote yet. Create an empty repository on github.com" >&2
        echo "(no README, no .gitignore), then run:" >&2
        echo "  tools/publish.sh --repo <your-account>/xiro-browser" >&2
        exit 1
    fi
    run git remote add origin "$remote_url"
fi

run git push -u origin "$branch"

if ! command -v gh >/dev/null 2>&1; then
    cat <<'EOF'

Pushed. `gh` is not installed, so start the build by hand:
  1. open the repository on github.com
  2. Actions → "Windows build" → Run workflow → Run workflow (branch: master)
  3. when it is green, open the run and download the artifact "xiro-browser-windows"
  4. unpack it; the files are in artifacts/windows/
EOF
    exit 0
fi

if [ "$dry_run" = 1 ]; then
    echo "would run: gh workflow run windows-build.yml --ref $branch"
    exit 0
fi

gh workflow run windows-build.yml --ref "$branch"
sleep 5
if [ "$watch" = 1 ]; then
    gh run watch
fi

echo
echo "Downloading the artifact"
rm -rf from-ci
gh run download --name xiro-browser-windows --dir from-ci
ls -la from-ci/artifacts/windows/ 2>/dev/null || find from-ci -maxdepth 3 -type f
cat <<'EOF'

Installed nothing yet. To check and run the build on Windows:

  pwsh -File tools/verify-windows.ps1 -InstallDir "from-ci/artifacts/windows" -SearchSmoke
  # then either run from-ci/artifacts/windows/XIRO BROWSER_*.exe, or install it and:
  pwsh -File tools/verify-windows.ps1 -InstallDir "<install dir>" -Run -SearchSmoke
EOF
