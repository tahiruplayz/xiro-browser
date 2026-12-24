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
- [ ] Run the browser on real Windows
- [ ] Start the search service automatically (sidecar) and crawl at larger scale

## Building the Windows binaries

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
