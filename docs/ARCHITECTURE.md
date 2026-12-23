# XIRO Browser: architecture (milestone M1)

M1 is a proof of concept for the engine: several independent WebView2 instances
in one Windows window, driven by a Rust/Tauri host, with a deliberately minimal
React toolbar. The premium interface is milestone M3.

## Layers

```
┌──────────────────────── main window (Tauri / tao) ───────────────────────┐
│  chrome WebView (wry): React toolbar + tab strip, has IPC                │
│  ┌──────────────── XiroTabHost child window (active tab) ─────────────┐  │
│  │  ICoreWebView2Controller: web content, no IPC                      │  │
│  └────────────────────────────────────────────────────────────────────┘  │
│  (one more XiroTabHost per tab, hidden)                                  │
└──────────────────────────────────────────────────────────────────────────┘
```

| Part | Path | Role |
|---|---|---|
| `xiro-core` | `crates/xiro-core/` | Platform-independent logic: tab strip, address-bar resolution, navigation policy. Unit tested on any OS. |
| Engine | `src-tauri/src/engine/` | Owns the WebView2 environment, one controller and one host window per tab, events, crash recovery. |
| Host app | `src-tauri/src/{main,commands,cli,runtime,logging}.rs` | Window, IPC commands, start-up checks, log file. |
| Toolbar UI | `src/` | React. Shows the engine's state and sends commands. Holds no browser state of its own. |
| Self-test | `src-tauri/src/selftest/` | End-to-end checks that run inside the real app (`--self-test`). |

## Key decisions

**Tabs are raw WebView2 controllers, not Tauri WebViews.** Web content therefore
has no Tauri IPC and no injected scripts. `IsWebMessageEnabled` and
`AreHostObjectsAllowed` are both off.

**One environment for all normal tabs.** They share one user data folder
(`<data>\profiles\default`), so cookies and storage behave like any browser,
while each tab keeps its own document, history and (with site isolation) renderer
process.

**The toolbar runs in a separate WebView2 environment** (Tauri's default data
folder). Web content shares nothing with the privileged UI. The cost is a second
WebView2 process tree.

**One native child window per tab**, stacked above the chrome WebView and placed
below the toolbar, whose height the UI reports with `set_chrome_height`. wry
creates the chrome WebView's container without `WS_CLIPSIBLINGS`; the engine adds
it at start-up, otherwise toolbar repaints can draw over the tabs.

**Private tabs** use `IsInPrivateModeEnabled` with their own in-memory profile.
This exists in the engine and self-test only; **M1 has no button or shortcut for
it.**

## State and data flow

`TabStrip` in `xiro-core` is the single source of truth. WebView2 events update
it, and the engine emits one `browser://state` snapshot per message-loop turn to
the toolbar. The toolbar calls 12 commands (`new_tab`, `close_tab`,
`activate_tab`, `cycle_tab`, `navigate`, `go_back`, `go_forward`, `reload`,
`stop`, `focus_content`, `set_chrome_height`, `get_state`), each validated in
Rust and run on the UI thread.

## Threading and re-entrancy

WebView2 is single-threaded COM, so the engine lives on the UI thread.

- No `RefCell` borrow is held across a WebView2 call, which may call back.
- Event handlers never create or close a WebView directly. They post to a
  message-only "dispatcher" window and act on a later turn.
- Tab event handlers and deferred tasks are wrapped so a Rust panic cannot
  unwind into COM.

## Tab lifecycle

- **Open:** the tab appears at once; the controller is created asynchronously.
- **Switch:** the new tab is shown before the old one is hidden. Hidden tabs get
  `IsVisible = false` but keep their page, scroll position and (throttled) timers.
- **Close:** the next tab is shown first (opener, then right, then left), then
  the controller is closed and the window destroyed. Closing the last tab opens a
  blank one.
- **Popups:** `window.open` and `target=_blank` from a user gesture become tabs,
  keeping `window.opener` where Chromium would. Others are blocked and counted.

## Security boundaries

- Top-level navigation policy (`xiro-core/src/policy.rs`): `http`, `https`, `about`,
  `blob` and `data` are allowed. `file:`, `edge:`, `chrome:`, external protocols
  and the app's own origins are cancelled.
- Address bar (`address.rs`): refuses `javascript:`, `data:`, `file:` and similar;
  bare public hosts get `https`, local addresses `http`, anything else is a
  Brave search.
- The address bar only changes to a page-initiated URL once it commits, to avoid
  spoofing.
- Toolbar WebView: IPC limited by the `chrome-ui` capability, a CSP, no
  navigation away from the app, no new windows.
- The app does not write page URLs to its log.

## Failure handling

| Failure | Behaviour |
|---|---|
| WebView2 Runtime missing or older than 120.0.2210.55 | Message box with the download link, then exit. |
| Renderer process dies | That tab shows "This tab crashed"; reload restarts it. |
| Browser process dies | New environment; tabs reopen at their last URL. Back/forward history is lost. Gives up after 3 recoveries in a minute. |
| Toolbar renderer dies | The toolbar is reloaded. |

## Not in M1

Tab restore after an app restart (cookies and storage do persist), private-tab
UI, history, bookmarks, a download manager, settings, search-engine choice,
permission UI (WebView2's own prompts apply), tab reordering, updates, and a
tested installer.

## Known limits and open questions

- **Windows only.** WebView2 has no Linux or macOS version.
- **All testing so far ran under Wine**, not Windows. See
  [TEST_RESULTS.md](TEST_RESULTS.md) and
  [WINDOWS_TEST_PROCEDURE.md](WINDOWS_TEST_PROCEDURE.md).
- **Memory:** every tab is a live WebView. A real browser will need to discard
  background tabs; M1 does not.
