# XIRO Browser

*Browse beyond ordinary.*

Milestone **M1**: a multi-WebView2 browser proof of concept for Windows, built
with Rust, Tauri 2 and a minimal React toolbar.

**Status:** builds, and passes its self-test under Wine. It has **not yet been
run on real Windows**; see [docs/WINDOWS_TEST_PROCEDURE.md](docs/WINDOWS_TEST_PROCEDURE.md).

![Three tabs, running under Wine](docs/screenshots/three-tabs.png)

## Run the prebuilt binary

`artifacts\xiro-browser.exe` (x64, unsigned, cross-compiled on Linux; SHA-256 in
the `.sha256` file). It needs the Microsoft Edge WebView2 Runtime 120.0.2210.55
or newer.

## Build from source (Windows)

Prerequisites: Rust with the MSVC toolchain (tested with 1.100.1), Visual Studio
Build Tools with "Desktop development with C++", and Node.js 20.19 or newer.

```powershell
npm ci
npm run build
cargo build --release -p xiro-browser --features tauri/custom-protocol
.\target\release\xiro-browser.exe
```

`--features tauri/custom-protocol` embeds the built UI; without it the app looks
for the Vite dev server. These steps were run as a cross-build on Linux
(`cargo xwin build`), not natively. `npm run tauri build`, which would also make
an NSIS installer, has not been tried.

## Command line

```
xiro-browser [URL]... [--url URL] [--data-dir DIR] [--runtime-dir DIR]
             [--self-test[=all|persist-verify]] [--report-dir DIR]
             [--browser-args ARGS]
```

Without a URL it opens `example.com` and `wikipedia.org`. Data lives in
`%LOCALAPPDATA%\com.xiro.browser` (web profile in `profiles\default`, log in
`xiro.log`). `--runtime-dir` selects a Fixed Version runtime.

The release build has no console: in PowerShell use `Start-Process -Wait` to wait
for it.

## Shortcuts

`Ctrl+T` new tab, `Ctrl+W` close, `Ctrl+L` address bar, `Ctrl+Tab` /
`Ctrl+Shift+Tab` next / previous.

## Tests

- `cargo test`: unit tests of the platform-independent core (any OS).
- `xiro-browser --self-test`: end-to-end checks inside the real app (Windows).

Results so far: [docs/TEST_RESULTS.md](docs/TEST_RESULTS.md).

## Layout

| Path | Contents |
|---|---|
| `crates/xiro-core/` | Tab strip, address resolution, navigation policy |
| `src-tauri/` | Host app, WebView2 engine, self-test |
| `src/` | React toolbar |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), results, Windows procedure |
| `tools/wine/` | How the sandbox testing was done |
