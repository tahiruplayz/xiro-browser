# XIRO Browser: architecture

A Rust/Tauri 2 host draws the browser's interface with React and runs web pages
in WebView2 instances that it creates itself.

## One window

```
┌──────────────────────────── XIRO window (tao) ───────────────────────────┐
│  UI WebView "w1": tabs, address bar, bookmarks bar, XIRO pages (has IPC) │
│  ┌──────────── XiroTabHost child window (selected tab) ──────────────┐   │
│  │  ICoreWebView2Controller: web page, no IPC                        │   │
│  └───────────────────────────────────────────────────────────────────┘   │
│  (one hidden XiroTabHost per other loaded tab)                           │
│  popup WebView "w1-overlay": menus, suggestions, toasts (has IPC)        │
└──────────────────────────────────────────────────────────────────────────┘
```

| Part | Path | Role |
|---|---|---|
| Core | `crates/xiro-core/` | Platform-independent logic and data: tab strip, address resolution, navigation policy, shortcuts, settings, profiles, sessions, download names, bookmark HTML, SQLite store. Unit tested on any OS. |
| Engine | `src-tauri/src/engine/` | WebView2 environment, windows, tab controllers, events, popups, downloads, permissions, memory saver, crash recovery. |
| Host app | `src-tauri/src/{main,commands,cli,runtime,logging,instance}.rs` | Start-up, IPC entry points, command line, single instance. |
| Interface | `src/` | React. Shows the engine's snapshot and sends commands. |
| Self-test | `src-tauri/src/selftest/` | End-to-end checks inside the real app (`--self-test`). |

## Decisions

**Web tabs are raw WebView2 controllers, not Tauri WebViews.** Pages get no Tauri
IPC, no injected scripts, no web messages and no host objects.

**Two WebView2 environments.** Web content uses `<data>\webview2`; the trusted
interface uses `<data>\ui`. They share nothing. The price is a second browser,
GPU and utility process (see [performance](PERFORMANCE.md)).

**Profiles are WebView2 profiles.** A XIRO profile has its own database and the
WebView2 profile `xiro-<id>`. Private windows use `xiro-<id>-private` in
InPrivate mode, which stays in memory.

**XIRO pages are not web pages.** `xiro://newtab`, history, bookmarks,
downloads and settings are drawn by the UI WebView, so no web content can reach
them.

**Popups are a second WebView.** A native child window covers the UI WebView, so
menus, suggestions and toasts cannot be HTML inside it. Each window has one popup
WebView that is moved and resized to fit its content.

**Frameless window** with round window buttons drawn by the interface, on the
left or right.

## State and data flow

The engine owns all browser state; `TabStrip` (core) owns tab order, pinned tabs
and groups. After changes the engine sends one `browser://state` snapshot per
message-loop turn to each window. The interface sends actions back through two
IPC commands, `browser_command` and `browser_query`, which only the `w*`
WebViews may call.

## Threading and re-entrancy

WebView2 is single-threaded COM, so the engine lives on the UI thread.

- No `RefCell` borrow is held across a WebView2 call, which may call back.
- Event handlers do not create or close WebViews directly. They post to a
  message-only dispatcher window and act on a later turn.
- Event handlers and deferred tasks are wrapped so that a Rust panic cannot
  unwind into COM.

## Tab lifecycle

- **Open:** the tab appears at once; its controller is created asynchronously.
  Restored tabs, and extra pages opened at start-up, get one when first selected.
- **Switch:** the new tab is shown before the old one is hidden. Hidden tabs keep
  their page, scroll position and (throttled) timers.
- **Memory saver:** a hidden tab is asked to use less memory after 10 seconds.
  "Balanced" suspends it after 5 minutes and unloads it after 2 hours; "Maximum"
  after 1 and 15 minutes; "Off" does none of this. Tabs that play sound, are
  loading, downloading or asking for permission are never suspended or unloaded,
  and pinned tabs are never unloaded.
- **Close:** the next tab is shown first, then the controller is closed and its
  window destroyed. Closed tabs and windows can be reopened (up to 25).
- **Session:** windows and tabs are saved while running and on exit. After a
  crash, XIRO restores them or offers to, depending on the start-up setting.

## Security boundaries

- Top-level navigation policy (`policy.rs`): `http`, `https`, `about`, `blob`,
  `data`, `mailto`, `tel`, `sms`, `magnet` (WebView2 asks before starting another
  app). `file:`, `edge:`, `chrome:`, other protocols and the app's own origins are
  cancelled.
- Address bar (`address.rs`): refuses `javascript:`, `data:`, `file:` and similar.
- The address bar shows a page-initiated URL only once it commits, to avoid
  spoofing.
- HTTPS-only mode upgrades `http://` on public hosts and asks before falling back.
- Interface WebViews: restricted IPC capability, CSP, no navigation away from the
  app, no new windows.
- Permission prompts are XIRO's own; "remember" is per origin and never stored
  from a private window.
- Opening a downloaded program or script needs a confirmation.
- The log does not record page addresses.

## Failure handling

| Failure | Behaviour |
|---|---|
| WebView2 Runtime missing or older than 120.0.2210.55 | Message box with the download link, then exit. |
| Page renderer dies | That tab shows that it crashed; reloading restarts it. |
| Browser process dies | New environment; tabs reload. Back/forward history is lost. Gives up after 3 recoveries in a minute. |
| Profile database cannot be opened | An in-memory database is used and the error logged. |

## XIRO Search

The search engine is a second, independent Rust program (`search/`), not part of
the Tauri binary: a crawler writes an SQLite FTS5 index, and an HTTP server
answers queries from it. Keeping the two apart means the engine can be restarted,
moved to another machine or replaced without touching the browser, and that a
crawl never blocks the UI.

- `xiro-core` gained `SearchEngine::Xiro { base }`, which is the default engine;
  the address bar therefore resolves words to `http://127.0.0.1:8720/search?q=…`
  and leaves real URLs alone. `xiro-core` tests cover both cases.
- The New Tab page asks `/api/suggest` for a live suggestion list and
  `/api/stats` for the real page count. Both are plain HTTP to loopback, allowed
  by the app's CSP `connect-src http://127.0.0.1:*`.
- Nothing in the browser falls back to another engine when XIRO Search is down:
  the New Tab says it is offline and the settings section says why.
- The ranking and indexing details are in [XIRO Search](XIRO_SEARCH.md) and
  `search/README.md`.

## Limits

- Windows only: WebView2 has no Linux or macOS version.
- No extensions, sync or automatic updates.
- All testing so far ran under Wine; see [known issues](KNOWN_ISSUES.md).
