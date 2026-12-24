# Development status (working notes)

## Design decisions

See [ARCHITECTURE.md](ARCHITECTURE.md).

## Feature checklist

Gaps and untested areas are in [KNOWN_ISSUES.md](KNOWN_ISSUES.md) and
[TEST_RESULTS.md](TEST_RESULTS.md).

- [x] Tabs, independent WebViews, navigation, popups, crash recovery (M1)
- [x] Core: settings, store, history, bookmarks, downloads, permissions, zoom,
      sessions, profiles, suggestions, shortcuts, bookmark HTML import/export
- [x] Engine: multi-window, profiles, private windows, internal pages,
      downloads, permissions, find, zoom, context menu, favicons, audio/mute,
      fullscreen, print, memory saver, session restore, HTTPS-only, clear data
- [x] UI: theme, tab strip (pinned, groups, drag), omnibox, bookmarks bar,
      find bar, infobars, overlay menus, internal pages
- [x] Self-test for new features, Wine run, screenshots
- [x] NSIS installer, performance report, docs
- [x] XIRO Search: crawler, extraction, FTS5 index, ranking, spelling,
      suggestions, JSON API, UI, 854-page real index, 39-query evaluation
- [x] XIRO Search wired into the address bar (default engine), New Tab page and
      settings
- [x] XIRO Search start and stop managed by the browser (`search_service.rs`)
- [x] Vertical tabs, customisable toolbar, native inset for vertical tabs
- [x] Native window dragging and edge resizing (source complete, not yet run)
- [x] Cookie import through WebView2's `CookieManager`
- [ ] Compile the browser on a machine with 4 GB+ of RAM
- [ ] Run the browser on real Windows

## Building the Windows binaries

Two supported routes, both documented in [BUILD.md](BUILD.md): the GitHub Actions
workflow in `.github/workflows/windows-build.yml`, or `tools/build-windows.ps1` on
a Windows machine. After building, `tools/verify-windows.ps1 -Run -SearchSmoke`
checks the packaged files, runs the search engine and starts the browser. The audit
of all three files, and the ten defects it fixed, is in [CI_AUDIT.md](CI_AUDIT.md).
Neither route has been executed yet.

### The old cross-compilation notes

This sandbox is ephemeral, so this is the setup that is needed from scratch
(`/var/tmp` is not part of the workspace):

```sh
curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
cargo install cargo-xwin --locked && rustup component add clippy

apt-get -o Dir::State::lists=/var/tmp/apt/lists -o Dir::Cache=/var/tmp/apt/cache update
apt-get -o Dir::State::lists=/var/tmp/apt/lists download \
    clang-19 clang-tools-19 llvm-19 libclang-cpp19 libllvm19 lld-19 \
    llvm-19-linker-tools libz3-4 libzstd1 zlib1g libffi8 libedit2 libxml2 libtinfo6 nsis nsis-common
for f in *.deb; do dpkg-deb -x "$f" /var/tmp/root; done
export PATH=/var/tmp/root/usr/bin:/var/tmp/root/usr/lib/llvm-19/bin:$PATH
```

`clang-cl` (in `clang-tools-19`) and `llvm-ar` (in `llvm-19`) are required: the
first builds the bundled SQLite, the second archives it.

**Memory:** the `windows` crate needs about 1.3 GB for `rustc` alone. On this
2 GB / 2 vCPU sandbox that is where a full browser build dies (`SIGKILL`), even
with `CARGO_BUILD_JOBS=1`, `lto=false` and `codegen-units=256`. Use a machine
with 4 GB or more for browser builds; `xiro-search.exe` builds fine here.

## Small follow-ups

- The search index is not bundled with the installer; `xiro-search.exe` and the
  database have to be shipped alongside the browser.
- Omnibox suggestions still come from history and bookmarks only; the XIRO Search
  suggestions are wired into the New Tab page and the results page.

- The site-information popup shows nothing if its query fails.
- Self-test has no checks for full screen, print or bookmark import/export.
- Decide whether extra start-up pages should load at once.

## New Tab page, widgets, import and the search service (December 2026)

Added on top of commit `db42000`:

- **New Tab page** (`crates/xiro-core/src/newtab.rs`, `src/pages/NewTab.tsx`,
  `src/pages/newtab/*`). Wallpaper gallery (12 built-in CSS wallpapers), gradients
  with an angle, your own picture or video, three moving backgrounds, blur,
  brightness, shade, spacing, text size, accent colour, alignment, stacked/grid
  layout, greeting, and per-element switches for the logo, clock, date, search box
  and most-visited row. Everything is stored in the profile's settings file, so it
  survives a restart, and every change is validated by core before it is saved.
- **Widgets** (`src/pages/newtab/Widgets.tsx`). Twelve kinds — clock, date, world
  clock, weather, notes, to-do, calendar, bookmarks, quick links, recently visited,
  CPU/memory and battery. Dragged and resized on a 12-column grid, each with its
  own options menu, all persisted. The data is real: the clock is the system clock,
  weather comes from Open-Meteo for a place you pick (no key, no account), notes and
  to-dos are what you typed, bookmarks and recent sites come from the profile
  database, memory and CPU from `engine/sysinfo.rs`, battery from the platform.
  A widget with nothing to show says so instead of inventing numbers.
- **`systemStats` query** (`engine/sysinfo.rs`, `xiro_core::sysinfo`). Win32 counters
  read through hand-declared `kernel32` calls; the percentage arithmetic is in core
  and unit-tested.
- **XIRO Search supervisor** (`engine/search_service.rs`, `xiro_core::searchsvc`).
  Starts `xiro-search.exe` with the browser, adopts a service that is already
  answering, restarts it after a crash (three times a minute, then it stops trying),
  and kills it on exit. The index lives in the browser's data folder and a copy
  shipped next to the executable is moved there on first run. Only loopback
  addresses are managed; a remote address is left alone.
- **Import wizard** (`crates/xiro-core/src/import.rs`, `engine/import_host.rs`,
  `src/pages/settings/Import.tsx`). See [IMPORT.md](IMPORT.md).

Build status: `xiro-core` cross-compiles to `x86_64-pc-windows-msvc` in release
(verified, 1 m 22 s). The browser crate cannot be compiled in this sandbox — see
[KNOWN_ISSUES.md](KNOWN_ISSUES.md).
