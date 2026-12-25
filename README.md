# XIRO Browser

*Browse beyond ordinary.*

A Windows desktop browser built on Microsoft Edge WebView2, with a Rust/Tauri 2
host and a React interface.

> **Built and tested on Windows.** Every release is compiled, packaged and then
> run through the browser's own 34-case self-test on a real Windows runner
> ([results](docs/TEST_RESULTS.md)), and the installer from CI has been installed
> and used on a desktop. Earlier rounds were cross-compiled on Linux and tried under
> Wine; those results are not Windows results. The binaries are **unsigned**, so
> SmartScreen warns the first time. Known gaps are in
> [known issues](docs/KNOWN_ISSUES.md).

![The new tab page, running under Wine](docs/screenshots/new-tab.png)

[XIRO Search](docs/XIRO_SEARCH.md) is the browser's own search engine: crawler,
SQLite full-text index, ranking and API in `search/`, crawled during the build so
the installer ships a real index (about 3,700 pages from 250+ sites in the current
build). Screenshots: [homepage](docs/screenshots/search-home.png) ·
[results](docs/screenshots/search-results.png) ·
[suggestions](docs/screenshots/search-suggestions.png) ·
[spelling](docs/screenshots/search-spelling.png) ·
[about the index](docs/screenshots/search-about.png).

Performance is measured, not asserted: a self-test case on every Windows build
records memory, idle CPU, IPC latency and tab-switch latency, and the numbers are
published in [the baseline](docs/PERFORMANCE_BASELINE.md),
[the benchmarks](docs/PERFORMANCE_BENCHMARKS.md) and
[what changed](docs/PERFORMANCE_OPTIMIZATION.md).

More screenshots: [find in page](docs/screenshots/find-in-page.png) ·
[downloads](docs/screenshots/downloads-popup.png) ·
[privacy settings](docs/screenshots/privacy-settings.png) ·
[dark theme menu](docs/screenshots/dark-menu.png) ·
[private window](docs/screenshots/private-window.png) ·
[history](docs/screenshots/history.png) ·
[certificate warning](docs/screenshots/certificate-warning.png) ·
[print preview](docs/screenshots/print-preview.png)

## Get it

Both files are in `artifacts\`, x64, each with a `.sha256` file.

- **`XIRO BROWSER_0.1.0_x64-setup.exe`** installs for the current user, adds Start
  Menu and Desktop shortcuts, and is set up to download the WebView2 Runtime if it
  is missing (that download has not been tested).
- **`xiro-browser.exe`** runs without installing. It needs the WebView2 Runtime
  120.0.2210.55 or newer, which Windows 11 includes.

Windows will probably warn about an unknown publisher.

## Features

- **Tabs:** pin, group, drag to reorder, duplicate, mute, reopen closed; each tab
  is its own WebView2.
- **Windows:** several windows, private windows, separate profiles.
- **Address bar:** suggestions from history and bookmarks, searching **XIRO
  Search** — the browser's own crawler and index — by default, or Brave, Google,
  Bing, DuckDuckGo, Startpage, Ecosia or a custom engine if you ask for one.
- **Library:** bookmarks with folders, bookmarks bar and HTML import/export;
  history; downloads with pause and resume.
- **On pages:** find, per-site zoom, full screen, print, context menu, developer
  tools.
- **Privacy and security:** HTTPS-only mode (on by default), tracking prevention,
  Defender SmartScreen, site permissions, pop-up blocking, clear browsing data.
- **Memory saver:** suspends and later unloads tabs you have not looked at.
- **Look:** light and dark themes, window buttons on the left or right.
- **Session restore** after closing or a browser-process crash.

## Keyboard shortcuts

| Action | Keys |
|---|---|
| New tab / close tab / reopen closed | `Ctrl+T` / `Ctrl+W`, `Ctrl+F4` / `Ctrl+Shift+T` |
| Next / previous tab, tab 1–8, last tab | `Ctrl+Tab` / `Ctrl+Shift+Tab`, `Ctrl+1`–`8`, `Ctrl+9` |
| New window / private window / close window | `Ctrl+N` / `Ctrl+Shift+N` / `Ctrl+Shift+W` |
| Address bar / search | `Ctrl+L`, `Alt+D`, `F6` / `Ctrl+K`, `Ctrl+E` |
| Back / forward / home | `Alt+Left` / `Alt+Right` / `Alt+Home` |
| Reload / ignoring cache | `Ctrl+R`, `F5` / `Ctrl+Shift+R`, `Ctrl+F5` |
| Find / next / previous | `Ctrl+F` / `Ctrl+G`, `F3` / `Ctrl+Shift+G`, `Shift+F3` |
| Zoom in / out / reset | `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` |
| Full screen / print / mute tab | `F11` / `Ctrl+P` / `Ctrl+M` |
| Bookmark page / all tabs | `Ctrl+D` / `Ctrl+Shift+D` |
| Bookmarks bar / bookmarks / history / downloads | `Ctrl+Shift+B` / `Ctrl+Shift+O` / `Ctrl+H` / `Ctrl+J` |
| Settings / clear browsing data / developer tools | `Ctrl+,` / `Ctrl+Shift+Delete` / `F12`, `Ctrl+Shift+I` |

## Data and command line

Data is stored in `%LOCALAPPDATA%\com.xiro.browser`: `profiles.json`,
`profiles\<id>\xiro.db` (settings, history, bookmarks, downloads), `webview2\`
(cookies, cache and passwords of web pages), `ui\` and `xiro.log`. The log does
not record page addresses. Uninstalling keeps this folder.

```
xiro-browser [URL]... [--url URL]... [--data-dir DIR] [--runtime-dir DIR]
             [--self-test[=all|persist-verify]] [--report-dir DIR]
             [--browser-args ARGS]
```

A second start with the same data folder opens its URLs in the running XIRO.
`--runtime-dir` selects a Fixed Version runtime.

## Build from source (Windows)

Prerequisites: Rust 1.92 or newer with the MSVC toolchain, Visual Studio Build
Tools with "Desktop development with C++", and Node.js 20.19 or newer.

```powershell
npm ci
npm run tauri build
```

This produces the exe and the NSIS installer under `target\release\`, with
`xiro-search.exe` and its index packed beside them.

The same thing runs in CI: `.github/workflows/windows-build.yml` builds and packages
the browser on a Windows runner and uploads the installer as an artifact, and
`tools/build-windows.ps1` does it on any Windows machine with 4 GB of RAM or more.
The build now succeeds on Windows; installing the result and working through
[the test procedure](docs/WINDOWS_TEST_PROCEDURE.md) is what is still missing.

## Tests

- `cargo test`: 101 unit tests of the platform-independent core (any OS).
- `xiro-browser --self-test`: 33 end-to-end cases inside the real app.

Results: [test results](docs/TEST_RESULTS.md),
[performance](docs/PERFORMANCE.md).

## Layout

| Path | Contents |
|---|---|
| `crates/xiro-core/` | Tabs, address bar, navigation policy, settings, database |
| `src-tauri/` | Host app, WebView2 engine, self-test |
| `src/` | React interface |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), results, known issues |
| `tools/wine/` | How the Wine testing was done |
