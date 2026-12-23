# XIRO Browser M1: test results

**These are Wine results, not Windows results.** WebView2 only exists for
Windows; the tests ran it under Wine with the changes listed in
[tools/wine/README.md](../tools/wine/README.md). Run the
[Windows test procedure](WINDOWS_TEST_PROCEDURE.md) before relying on them.

Date: 2026-12-22. Binary: `artifacts/xiro-browser.exe` (x64, cross-compiled with
cargo-xwin, Rust 1.100.1). Host: Debian 13, Wine 10.0, 2 logical processors, 2 GB
RAM, virtual display at 100 % scale. WebView2 Runtime 135.0.3179.98.

## Summary

| Check | Result |
|---|---|
| In-app self-test (21 cases, 30 create/close cycles) | **21 passed, 0 failed** |
| Profile persistence after restart | **2 passed, 0 failed** |
| `xiro-core` unit tests | **17 passed** |
| Clippy, `-D warnings`, Windows MSVC target and core | **clean** |
| 16 tab switches by mouse, checking painting | **0 blank** (9 and 11 of 16 in two runs before the fix) |

## What the self-test showed

- Separate controllers and native windows per tab; different sites in different
  renderer processes.
- Switching tabs keeps each page's JavaScript state, form input, scroll and
  history; hidden tabs keep running (throttled).
- Cookies and storage are shared between normal tabs and isolated for private
  tabs; private data is gone after the last private tab closes.
- `window.open` and `target=_blank` open tabs; popups without a user gesture are
  blocked.
- Web content has no IPC or host objects, and cannot open `file:` or app origins.
- Shortcuts work with focus inside a page; the React toolbar drives the engine.
- A crashed renderer is contained; after a browser process crash, tabs return in
  the same order with the same active tab. The persistent cookie survived, the
  session cookie did not.
- `example.com` and `wikipedia.org` load.

By real mouse and keyboard input, outside the self-test: tab click, `Ctrl+T`,
typing an address and the close button.

## Resource figures (Wine; not representative of Windows)

| Measure | Value |
|---|---|
| Processes across 30 create/close cycles | 6 → 6 |
| Host private memory trend | +8 KB per cycle (limit 256) |
| Host + WebView2 private memory trend | +120 KB per cycle (limit 1024) |
| Closing a tab | renderer exits; 7 → 6 processes; WebView2 468 → 412 MiB |
| Host process private memory | about 35 MiB |

Process and memory figures cover the web-content environment, not the toolbar's
separate WebView2 processes.

## Defects found and fixed during testing

| Symptom | Cause and fix | Expected on Windows too? (inference) |
|---|---|---|
| Crash at start-up | Fault in Wine's `RevokeDragDrop` via wry's drag-drop handler. Handler disabled, which also leaves HTML5 drag and drop to WebView2. | Probably not |
| Crash when listing processes | A temporary COM frame collection was dropped while being iterated. | Likely |
| Stop showed an error | Wine's WebView2 reports a stopped load as "connection aborted". Now suppressed for stopped navigations. | Unknown |
| Typed address could be lost | The toolbar dropped the draft when the page URL changed. A focused draft is now kept. | Possibly |
| Pages blank after switching tabs | wry's toolbar window lacks `WS_CLIPSIBLINGS` and painted over the tab. Style added; the self-test now checks it. | Unknown; GPU compositing may hide it |
| Toolbar exposed for a moment on close | The old tab was destroyed before the next was shown. Order swapped. | Possibly, as a flicker |

## Not verified

- **Anything on real Windows.**
- **Host handle, GDI and USER object leaks:** Wine reports zero, so the self-test
  marks them "NOT checked".
- Running with the Chromium sandbox and GPU compositing.
- Display scaling other than 100 %, multiple monitors.
- Painting after minimise, maximise or resize.
- Downloads, file dialogs, permission prompts, sign-in popups on real sites.
- The missing-runtime message box.
- The installer (`npm run tauri build`): never built.

Also noted: Wine reports a refused connection as error "unknown"; Windows should
give a more specific reason.
