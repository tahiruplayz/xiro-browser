# Building XIRO Browser for Windows

The application is a Tauri 2 program: a Rust engine (`src-tauri`), a React
interface (`src/`) and the XIRO Search engine (`search/`, its own workspace). A
complete build produces three things that must ship together:

| File | What it is | Where the installer puts it |
| --- | --- | --- |
| `xiro-browser.exe` | the browser | `{app}\xiro-browser.exe` |
| `xiro-search.exe` | the search engine, unchanged | `{app}\xiro-search.exe` |
| `xiro-search-index.db` | the crawled index (optional, large) | `{app}\xiro-search-index.db` |

`src-tauri/tauri.conf.json` now lists the last two as bundle resources, so an
installer built with `tauri build` contains them. On first run the browser copies
the index into its own data folder (`%LOCALAPPDATA%\XIRO\profiles\…`), because
`Program Files` is read-only for a running program.

## Why the development sandbox could not do it

`cargo build` needs to compile the `windows` crate. Cargo's feature unification
turns on the whole `Win32` surface (tauri, tao, wry and webview2-com each enable
the umbrella `Win32` feature), and one `rustc` process then needs about 1.3 GB.
The sandbox has 2 GB and no swap, so the OOM killer stops `rustc`:

* with `-C debuginfo=2` it dies after a few minutes;
* with `-C debuginfo=0`, `lto=false`, one job, it survived 45 minutes at a stable
  1.09 GB RSS and was still killed before finishing.

That is a hardware limit, not a code problem: `cargo xwin build -p xiro-core`
(the whole platform-independent crate, including the importer with AES-GCM and
bundled SQLite) *does* cross-compile here in 1 m 22 s. Everything else needs a
machine with **at least 4 GB RAM**, ideally 8 GB.

## Route A — GitHub Actions (recommended, no local setup)

`.github/workflows/windows-build.yml` builds on `windows-latest` (16 GB), runs the
core and search tests, builds the engine, the browser and the NSIS installer, runs
the verification script and uploads everything as the artifact
`xiro-browser-windows`. Push the repository to GitHub, open **Actions → Windows
build → Run workflow**, and download the artifact when it finishes. No secrets and
no paid minutes are needed for a public repository.

## Route B — a Windows machine

Requirements: Windows 10/11 x64, Node 20+, Rust 1.92+ (`rustup`, MSVC toolchain),
the WebView2 runtime (the installer can bootstrap it), and 4 GB+ RAM.

```powershell
git clone <this repository> xiro-browser
cd xiro-browser
pwsh -File tools/build-windows.ps1
```

The script checks the toolchain, warns when memory is tight, installs the npm
dependencies, builds `xiro-search.exe` from `search/`, copies it and the index into
`src-tauri/bin/` (git-ignored), builds the interface, the browser and the NSIS
installer, and prints the paths and sizes of everything it produced.

Useful switches: `-SkipSearch` (reuse an existing `src-tauri/bin/xiro-search.exe`),
`-NoInstaller` (executable only), `-Index <path>` (ship a different index).

## After building: check it, then run the checklist

```powershell
pwsh -File tools/verify-windows.ps1 -Run
```

This reports the OS and memory, the presence and size of the three files, the
installed WebView2 version, that no Microsoft DLLs were shipped, and — with `-Run`
— starts the browser and confirms that `xiro-search.exe` came up with it. It then
prints the manual checklist: window controls, dragging and resizing, navigation,
XIRO Search results, search-service shutdown on exit, vertical tabs, New Tab
customisation surviving a restart, and the import wizard.

## Known-good checks that do not need Windows

```bash
cargo test -p xiro-core                    # 100 tests: tabs, address bar, settings,
                                           # new tab page, widgets, importer, sysinfo
cargo clippy -p xiro-core --all-targets    # no warnings
cd search && cargo test                    # 21 tests, engine untouched
npx tsc --noEmit && npx vite build         # interface types and bundle
cargo xwin build -p xiro-core --release --target x86_64-pc-windows-msvc
```

The browser crate itself has never been compiled since these changes, so the first
`cargo build` may report errors in `engine/`. They will be in the small set of files
this round touched: `sysinfo.rs`, `search_service.rs`, `import_host.rs`, `frame.rs`,
and the `window.rs`/`commands.rs`/`mod.rs` wiring. Every Win32 and WebView2 call in
them was checked against the exact signatures in the shipped `windows 0.62.2` and
`webview2-com-sys 0.39.1` bindings, so the remaining risk is small but not zero.
