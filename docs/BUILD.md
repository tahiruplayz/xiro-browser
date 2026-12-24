# Building XIRO Browser for Windows

XIRO is a Tauri 2 program: a Rust engine (`src-tauri`), a React interface (`src/`)
and the XIRO Search engine (`search/`, its own Cargo workspace). A complete build
produces three files that must ship together:

| File | What it is | Where the installer puts it |
| --- | --- | --- |
| `xiro-browser.exe` | the browser | `{app}\xiro-browser.exe` |
| `xiro-search.exe` | the search engine, unchanged | `{app}\xiro-search.exe` |
| `xiro-search-index.db` | the crawled index | `{app}\xiro-search-index.db` |

The last two are declared as bundle resources in `src-tauri/tauri.conf.json`, so the
NSIS installer carries them. On first run the browser copies the index into
`%LOCALAPPDATA%\com.xiro.browser\` — `Program Files` is read-only for a running
program, and the search service needs to write to its index.

> **Status: nothing here has run yet.** No Windows executable has been produced since
> the engine changes of 2026-12-24, and no test result in `docs/` comes from a real
> Windows machine. This page describes the pipeline and how to use it; it is not a
> claim that the pipeline has succeeded.

## Why the development sandbox could not build it

`cargo build` has to compile the `windows` crate. Cargo's feature unification turns
on the whole Win32 surface (tauri, tao, wry and webview2-com each enable the umbrella
`Win32` feature), and one `rustc` process then needs about 1.3 GB of RAM. The sandbox
has 2 GB and no swap, so the kernel kills it:

* with `-C debuginfo=2` it dies after a few minutes;
* with `-C debuginfo=0`, `lto=false`, one job, it held a steady 1.09 GB for
  45 minutes and was still killed.

That is a hardware limit, not a code problem — the platform-independent crate
cross-compiles fine in the same sandbox (`cargo xwin build -p xiro-core` finishes in
1 m 22 s). The build needs a machine with **at least 4 GB**, ideally 8 GB.

## What the two scripts do

`tools/build-windows.ps1` (one command):

1. checks Node ≥ 20, Rust, `npm`, and the amount of memory (warns below 3.5 GB);
2. `npm ci` — in CI it is strict, locally it falls back to `npm install`;
3. builds `xiro-search.exe` from `search/` and copies it to `src-tauri/bin/`
   (the folder the bundle resources point at);
4. packs the index: it copies the index, folds its write-ahead log in with
   `xiro-search compact`, and writes `src-tauri/bin/xiro-search-index.db`. If no
   index exists it generates a valid empty one instead of failing — a browser with an
   empty index still works and can crawl;
5. `npx tauri build` — interface, browser, NSIS installer (or, with `-NoInstaller`,
   `npm run build` + `cargo build --release`);
6. copies the three files next to the built browser so it can be started straight
   from the build directory, and collects everything into `artifacts/windows/`;
7. prints sizes and SHA-256 hashes and writes the same to the GitHub step summary;
8. writes every line of output to `build-logs/build-windows.log`.

Cargo's output directory is resolved with `cargo metadata`, never assumed: the
browser is a member of the root workspace, so it builds into `<repo>/target/release`,
not `src-tauri/target/release`.

`tools/verify-windows.ps1` then checks the result, looking for the search files in
the same three places the engine looks (beside the browser, `resources/`, `bin/`):

* `xiro-browser.exe`, `xiro-search.exe`, the index — present, with sizes;
* the installed WebView2 version, and that no Microsoft DLLs were shipped;
* `-SearchSmoke`: starts `xiro-search.exe serve` on a free port with a throwaway
  index, waits for `GET /api/stats` to answer, prints the document count, and stops
  it. This is a real run of a real Windows binary and is the one runtime check CI
  performs;
* `-Run`: starts the browser, confirms it is still alive after eight seconds, and
  confirms the search service came up with it (or that something is already
  healthy on the port), then prints the manual checklist.

Both scripts were executed end-to-end during development under PowerShell 7.4 on
Linux with the compiler and CLI emulated, and the search smoke test ran against the
real `xiro-search` binary; the parse and failure paths (`exit 1` on a missing
executable) were exercised. Neither has run on Windows.

## Route A — GitHub Actions (recommended)

`.github/workflows/windows-build.yml`, job **build**, runs on `windows-latest`
(16 GB, free for public repositories): core tests, search tests, interface type
check, then the build, then verification, then uploads.

To trigger it, from a machine that has the repository and GitHub access:

The repository is `https://github.com/tahiruplayz/xiro-browser`. It exists and is
empty, and this workspace has no GitHub credentials, so the first push has to come
from a machine that is signed in. The quickest way carries the whole history in a
2.3 MB file:

```bash
# download handoff/xiro-browser.bundle from this workspace, then:
git clone xiro-browser.bundle xiro-browser
cd xiro-browser
git remote set-url origin https://github.com/tahiruplayz/xiro-browser.git
git push -u origin master
```

`handoff/xiro-browser-src.zip` holds the same tree without the history, if that is
preferred (create the repository's first commit from it in the same way).

The push itself starts the build, so nothing else is needed. To re-run it later:

```bash
gh workflow run windows-build.yml && gh run watch
gh run download --name xiro-browser-windows --dir from-ci
```

The workflow triggers on `push` to `master` or `main`, on pull requests, on `v*`
tags, and on demand.

then either open the repository on github.com → **Actions** → **Windows build** →
**Run workflow**, or with the GitHub CLI:

```bash
gh workflow run windows-build.yml
gh run watch                      # follow it
gh run download --name xiro-browser-windows --dir from-ci
```

`from-ci/artifacts/windows/` then contains `xiro-browser.exe`, `xiro-search.exe`,
`xiro-search-index.db` and `XIRO BROWSER_0.1.0_x64-setup.exe`. Run the installer, or
`tools/verify-windows.ps1 -InstallDir "<install dir>" -Run -SearchSmoke` against it.

Every run also uploads `build-logs/` (the build and verification transcripts) and,
on failure, prints the last 200 lines of each log inside a collapsed group, so a
failed build explains itself. The second job, **selftest**, runs
`xiro-browser.exe --self-test all --report-dir …` and uploads `report.md`. It is
marked `continue-on-error` because a hosted runner has no interactive desktop, so it
may not be able to create a window; when it does pass it is genuine Windows evidence.

## Route B — a Windows machine

Requirements: Windows 10/11 x64, Node 20+, Rust 1.92+ with the MSVC toolchain, the
WebView2 runtime (the installer can bootstrap it), 4 GB+ RAM.

```powershell
git clone <this repository> xiro-browser
cd xiro-browser
pwsh -File tools/build-windows.ps1
pwsh -File tools/verify-windows.ps1 -Run -SearchSmoke
```

Switches: `-SkipSearch`, `-NoInstaller`, `-Index <path>`, `-LogDirectory <path>`.

## Checks that pass without Windows

```bash
cargo test -p xiro-core                            # 100 tests
cargo test --manifest-path search/Cargo.toml       # 21 tests
cargo clippy -p xiro-core --all-targets            # no warnings
npx tsc --noEmit && npx vite build                 # interface types and bundle
python3 -c "import jsonschema,json; ..."           # tauri.conf.json against the v2 schema
cargo xwin build -p xiro-core --release --target x86_64-pc-windows-msvc
```

The browser crate itself has never been compiled since the 2026-12-24 changes, so the
first real build may report errors in `engine/`. They will be in the small set of
files that round touched — `frame.rs`, `sysinfo.rs`, `search_service.rs`,
`import_host.rs`, and the `window.rs`/`commands.rs`/`mod.rs` wiring. Every Win32 and
WebView2 call in them was checked against the exact signatures in the shipped
`windows 0.62.2` and `webview2-com-sys 0.39.1` bindings, so the remaining risk is
small but not zero. If the build fails, the log names the file and line.
