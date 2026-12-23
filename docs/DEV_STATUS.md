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
- [ ] Run on real Windows

## Small follow-ups

- The site-information popup shows nothing if its query fails.
- Self-test has no checks for full screen, print or bookmark import/export.
- Decide whether extra start-up pages should load at once.
