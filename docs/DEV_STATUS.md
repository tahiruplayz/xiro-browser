# Development status (working notes)

## Design decisions (full browser, after M1)

- Data layer in `crates/xiro-core` (pure Rust, SQLite via rusqlite "bundled"),
  unit-tested natively. Engine and UI stay in `src-tauri` / `src`.
- One WebView2 environment for web content; XIRO profiles map to WebView2
  profile names (`default`, `p<N>`), private windows to `private-<id>` InPrivate.
- Multiple windows: labels `w<N>`; each has a chrome webview (same label) and an
  overlay child webview `w<N>-overlay` (Tauri `unstable`) for menus/popovers.
- Z-order in each window, bottom to top: chrome (full window), active tab host,
  overlay, Tauri drag-resize strip.
- Frameless window, macOS-style window buttons; native side/bottom resize frame.
- Internal pages (`xiro://newtab|history|bookmarks|downloads|settings`) are drawn
  by the chrome UI; no WebView2 is created for them.
- IPC: `browser_command(Action)` and `browser_query(Query)` (serde enums), only
  for `w*` webviews. Web content has no IPC.
- Tab ids are global; `TabStrip` (core) owns order, pinned zone and groups.
- Memory saver: hidden tabs get low memory target, `TrySuspend`, then discard.

## Feature checklist

See `KNOWN_ISSUES.md` for gaps once written.

- [x] Tabs, independent WebViews, navigation, popups, crash recovery (M1)
- [ ] Core: settings, store, history, bookmarks, downloads, permissions, zoom,
      sessions, profiles, suggestions, shortcuts, bookmark HTML import/export
- [ ] Engine: multi-window, profiles, private windows, internal pages,
      downloads, permissions, find, zoom, context menu, favicons, audio/mute,
      fullscreen, print, memory saver, session restore, HTTPS-only, clear data
- [ ] UI: theme, tab strip (pinned, groups, drag), omnibox, bookmarks bar,
      find bar, infobars, overlay menus, internal pages
- [ ] Self-test for new features, Wine run, screenshots
- [ ] NSIS installer, performance report, docs
