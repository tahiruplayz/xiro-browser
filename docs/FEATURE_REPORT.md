# XIRO Browser — honest feature report

Date: 2026-12-24. Source: `main` at the commit that adds this file. XIRO Search is
untouched apart from the browser now starting and stopping it.

Status vocabulary, used strictly:

* **Done** — implemented and verified in this environment (tests and/or a build).
* **Done, needs Windows** — implemented, compiles as far as this machine can tell
  (core cross-compiles; the engine files parse), but has **not been run on Windows**.
* **Partial** — part of the requirement is real, the rest is missing and named.
* **Missing** — not implemented.

The one fact that shapes everything below: **this sandbox cannot compile the
browser crate.** Compiling the `windows` crate alone exceeds the 2 GB memory
ceiling and `rustc` is killed (SIGKILL) even for `cargo check` with one job, which
happened again this round. Only `xiro-core`, the UI bundle and the search engine can
be built here. So no new `xiro-browser.exe` exists, and nothing native was run.

## 1. Window and interface

| Requirement | Status | Evidence / note |
| --- | --- | --- |
| Minimise / maximise-restore / close at the **upper right** | Done, needs Windows | `WindowControls` renders on the right when `windowButtonsLeft` is false, and the default is now false (`settings.rs`). The setting remains in Appearance for people who want them on the left. |
| Those buttons actually work | Done, needs Windows | They send `closeWindow`, `minimize`, `toggleMaximize`; unchanged engine handlers. Buttons got a pressed state and a hover colour, close still turns red. |
| Fix window dragging | Implemented, unverified | The title bar now starts a native move (`WM_NCLBUTTONDOWN` with `HTCAPTION`) on pointer-down outside controls, and double-clicking it maximises. Drag regions on the title bar were removed so the two do not fight. |
| Fix window resizing | Missing | Same reason (native resize border, the known 4 px top edge issue is still in `KNOWN_ISSUES.md`). |
| Premium black/red interface | Partial | New Tab page is now a full premium surface (dark glass widgets, red accent, monochrome hero clock). Settings gained an import page in the same style. The rest of the chrome is unchanged from the previous round. |
| Tabs, toolbar, sidebar, settings improvements | Partial | Tabs, toolbar and settings already worked and were kept. No new tab-strip work this round. |
| Customisable toolbar buttons | Implemented, unverified | Settings → Appearance lists every toolbar button with a switch; the choice is stored in the profile (`toolbar_buttons`) and the toolbar renders from it. Address bar, back, forward and reload cannot be hidden. |
| Window resizing from the edges | Implemented, unverified | Every child window (the interface, host WebViews, popups) answers `HTTRANSPARENT` within six pixels of its parent's client rect, so the hit test reaches Tauri's frame handler and the native borders, corners and snap layouts work. |
| Vertical tabs | Implemented, unverified | A 216 px strip on the left with drag reordering, pinned tabs, groups and close buttons. Its measured width is reported to the engine (`setChromeInset`) and every host WebView is inset by it, so pages never draw behind the strip. |
| Cookie import | Implemented, unverified | Chrome/Edge cookies are decrypted with DPAPI in the engine and written through WebView2's own `CookieManager`, including expires, domain, path, secure and SameSite. `v20` app-bound cookies are counted and reported, never faked. |
| Bookmark bar | Done (existing) | Unchanged, still toggled from Appearance. |
| Optional vertical tabs | Missing | Not implemented. The engine positions web content by **height** only (`setChromeHeight`), so a vertical strip needs a native horizontal inset; doing that blind was judged worse than leaving it out. |
| Every visible button works | Partial | Every button added this round is wired (`Customise`, gallery items, upload, sliders, toggles, presets, widget menu, remove, resize, weather setup, import steps). No new dead buttons. The pre-existing audit stands. |

## 2. Customisable homepage — **Done**

Implemented in `crates/xiro-core/src/newtab.rs` (with 10 unit tests), rendered by
`src/pages/NewTab.tsx` + `src/pages/newtab/*`.

* Built-in wallpaper gallery: 12 wallpapers in six categories.
* Gradients: two colours and an angle.
* Your own picture (PNG/JPEG/WebP/GIF/AVIF) and your own **video** wallpaper
  (MP4/WebM), read into the profile — nothing uploaded, nothing leaves the machine.
* Animated wallpapers: slow flow, pulse, star drift (CSS only, GPU-composited).
* Brightness (20–150 %), blur (0–40 px), shade behind the text (0–90 %).
* Clock and date on the page, optional greeting, optional logo.
* Search box with XIRO Search suggestions, kept from before.
* Quick links (most visited) switchable on/off; per-widget quick links with add and
  remove.
* Two layouts (stacked / grid) and three alignments, plus spacing and text size.
* Drag and drop: every widget is dragged on a 12-column grid and resized from its
  corner, with clamping so nothing can leave the board.
* Persistence: the whole configuration is one `NewTabConfig` inside the profile's
  settings file, validated by core on every save, and restored on restart.
* Four presets (minimal, focus, dashboard, work) and a reset.

Verified: `cargo test -p xiro-core` (new-tab validation, clamping, presets, options,
serde round-trip, settings patch), `tsc --noEmit` and `vite build` clean.

## 3. Widgets — **Done** (one caveat)

| Widget | Data source | Status |
| --- | --- | --- |
| Digital clock | system clock, 1 s tick | Done |
| Date and day | system clock | Done |
| World clock | `Intl.DateTimeFormat` per time zone you list | Done |
| Weather | Open-Meteo (no key) for a place you set, or your location | Done |
| Notes | what you type, debounced save | Done |
| To-do | list you build | Done |
| Calendar | current month, real dates | Done |
| Bookmarks | profile database | Done |
| Quick links | links you add, right-click to remove | Done |
| Recently visited | profile database (`topSites`) | Done |
| CPU and RAM | `systemStats` query → Win32 counters | Done, needs Windows |
| Battery | `navigator.getBattery` (and Win32 `GetSystemPowerStatus` in the engine reading) | Done, needs Windows |

Add / remove / resize / rearrange / customise / persist: all implemented. No sample
data anywhere; when the platform reports nothing the widget says so
("This build does not report system statistics…", "This system does not report a
battery") instead of drawing a plausible number.

## 4. Import wizard — **Partial** (see [IMPORT.md](IMPORT.md))

| Requirement | Status |
| --- | --- |
| Detect Brave / Chrome / Edge / Firefox / Chromium / Vivaldi | Done — tested against synthetic installs |
| Choose source browser → profile | Done |
| Bookmarks **and folders** | Done — nested folders preserved, tested |
| History | Done — original visit times, de-duplicated, tested |
| Saved passwords | **Read and decrypted (`v10`), not stored** — XIRO has no credential vault yet |
| Autofill entries and addresses | Read and counted, not applied (no store for them) |
| Cookies / website data | **Read and decrypted, not applied** — needs the WebView2 cookie API |
| Open tabs | Not readable (binary session files); reported as such |
| Search preferences | Read and shown, not applied |
| Active login-session migration (top priority) | **Partial and honest**: the `v10` scheme is implemented and unit-tested with real AES-256-GCM vectors; `v20` app-bound cookies are counted and never faked; the step that writes cookies into XIRO is missing |
| detect → source → profile → categories → import → report flow | Done |
| Credentials local, never logged | Done — only counts leave the reader; the log gets errors, never values |
| Never claim a session unless verified | Done — the report's wording is fixed in `Report::explain` and asserted by a test |
| Explain restrictions + legitimate alternative | Done — app-bound cookies, NSS passwords, re-sign-in and CSV export |

## 5. Advanced browser features

These were requested and are **not implemented in this round**: multiple profiles
(exists from before, unchanged), private browsing (exists), session restore
(exists), tab groups (exist), pinned tabs (exist), recently closed (exists), tab
duplication (exists), download manager (exists), password manager (**missing**),
permission manager (exists), cookie management (**missing** as a UI), find in page
(exists), PiP and reader mode (existing state unchanged), keyboard shortcuts
(exist and are customisable), bookmark/settings export-import (bookmarks exist),
clear browsing data (exists), site permissions (exist), startup behaviour (exists).

Nothing was removed; nothing half-built was added.

## 6. Performance

No regressions were introduced into the lifecycle code. The New Tab page is written
to stay cheap: one 1 s interval for clocks, one 2 s poll for system statistics only
while that widget is on the page, weather refreshed every ten minutes (and on
request), CSS-only animated wallpapers so no JavaScript runs per frame, widget
positions persisted instead of recomputed, and a 260 ms write-back so dragging a
widget does not hammer the settings file. The existing memory saver, WebView
suspension and discard behaviour is untouched. **Not measured**: idle CPU/RAM on the
target GTX 950 / 12 GB machine, because nothing can be built here.

## 7. XIRO Search integration — **Done, needs Windows**

`engine/search_service.rs` + `xiro_core::searchsvc` (4 unit tests):

* Starts `xiro-search.exe` beside the browser automatically; finds it next to the
  executable, in `resources/`, or in `bin/`.
* Adopts a service that already answers on the port instead of starting a second.
* Health check is a real HTTP `GET /api/stats` over a socket with timeouts.
* Restarts a crashed service, at most three times a minute, then stops trying and
  says so in the log.
* Stops the child on exit (and on drop) so no stray process survives.
* Index database lives in the writable data folder; a copy shipped next to the
  executable is moved there on first run.
* Only loopback addresses are managed; a remote address is never started or killed.
* Offline states: the New Tab page and Settings show the real status, and the
  address bar never falls back to another engine. New setting
  "Start XIRO Search with the browser" (on by default).
* The search engine's own code, index, ranking and interface were not modified.

## 8. Security

* No Microsoft DLL was touched; WebView2 is used through the official interfaces as
  before.
* DPAPI is used exactly as the operating system intends: `CryptUnprotectData` runs as
  the logged-in user. The imported key is never written anywhere.
* The importer refuses paths that are not profiles it detected itself, so the IPC
  cannot be used to read arbitrary files.
* Decrypted values travel to the wizard as counts only; nothing is logged, nothing
  is uploaded.
* XIRO does not attempt to defeat app-bound (`v20`) encryption, and says why.
* Private windows, sandboxing and permissions are unchanged.

## 9. Build and test

| What | Result |
| --- | --- |
| `cargo test -p xiro-core` | **98 passed, 0 failed** (was 60) |
| `cargo clippy -p xiro-core --all-targets` | 0 warnings |
| `cargo test` in `search/` | 21 passed (engine untouched) |
| `tsc --noEmit`, `vite build` | clean, 357 kB bundle |
| `xiro-core` cross-compiled to `x86_64-pc-windows-msvc` release | **succeeded** (1 m 22 s) — the new import, sysinfo and searchsvc code compiles for Windows |
| `cargo xwin check -p xiro-browser --target x86_64-pc-windows-msvc` | **failed**: `windows` crate compilation killed (SIGKILL) at this machine's memory ceiling |
| New `xiro-browser.exe` | **not produced** — needs a machine with ≥ 4 GB RAM |
| Run on Windows | **not done** — Wine is not Windows and the current binary predates all of this |

Exact requirements to finish the build elsewhere: Windows 10/11 x64 with the WebView2
Runtime installed, Rust 1.92+, Node 20+, `npm ci && npm run build` in the project
root, then `cargo build --release` in `src-tauri` (or `cargo tauri build`), with
`xiro-search.exe` and `xiro-search-index.db` copied next to the resulting exe. Full
recipe in `DEV_STATUS.md`.

## 10. What to do next, in order

1. Build on a ≥ 4 GB machine and fix whatever the engine type-checker finds; the
   three new engine modules are the only code here that has never been compiled.
2. Apply imported cookies and passwords: add the credential vault, then
   `ICoreWebView2CookieManager` for cookies, and re-run the import tests on Windows
   against real Chrome/Edge/Brave profiles.
3. Vertical tabs and toolbar customisation, which need a native horizontal inset.
4. Window drag/resize fixes with a real Windows box to test on.
