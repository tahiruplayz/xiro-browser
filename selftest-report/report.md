# XIRO self-test (all)

Passed 36 · Failed 0 · Skipped 0

## Environment

- WebView2 runtime: 158.0.4370.61
- Windows build reported: 26100
- debug build: false
- host: Windows
- logical processors: 4
- physical memory (MB): 16378

## Results

| Case | Result | Time |
|---|---|---|
| WebView2 environment and first window start | PASS | 6.9 s |
| Independent WebView2 instances in one window | PASS | 2.5 s |
| Different sites get different renderer processes | PASS | 0.0 s |
| Switching tabs preserves page state | PASS | 2.8 s |
| Navigation and history are per tab | PASS | 0.3 s |
| Cookies and storage are shared by normal tabs | PASS | 0.4 s |
| Redirects, errors, reload and stop | PASS | 1.4 s |
| Web content cannot reach local files or app origins | PASS | 2.1 s |
| Web content has no IPC or host access | PASS | 0.0 s |
| window.open opens a connected tab | PASS | 0.3 s |
| target=_blank link click opens a tab | PASS | 0.4 s |
| Popups without a user gesture are blocked | PASS | 1.1 s |
| Keyboard shortcuts while web content has focus | PASS | 5.7 s |
| Toolbar UI drives the engine end to end | PASS | 0.7 s |
| XIRO pages share a tab's history with web pages | PASS | 0.8 s |
| Duplicate, pin, mute, groups, closed tabs, moving tabs | PASS | 2.5 s |
| Private windows are isolated and leave no trace | PASS | 3.7 s |
| Bookmarks | PASS | 0.4 s |
| History and address bar suggestions | PASS | 0.6 s |
| Find in page | PASS | 0.5 s |
| Zoom is remembered per site | PASS | 0.7 s |
| Downloads | PASS | 9.6 s |
| Site permission prompts | PASS | 8.4 s |
| HTTPS-only mode | PASS | 1.0 s |
| Settings | PASS | 0.4 s |
| Widgets can be put anywhere on the page | PASS | 0.0 s |
| Video wallpapers are allowed by the content policy | PASS | 0.6 s |
| Profiles are separate | PASS | 3.5 s |
| Memory saver discards and restores hidden tabs | PASS | 0.9 s |
| Closing a tab releases its resources | PASS | 0.3 s |
| Repeated create/close does not leak | PASS | 31.1 s |
| Renderer crash is contained and recoverable | PASS | 0.6 s |
| Browser process crash is recovered | PASS | 1.2 s |
| Real websites in separate tabs | PASS | 1.8 s |
| CPU, memory and latency measurements | PASS | 6.6 s |
| Write data for the restart test | PASS | 0.7 s |

## WebView2 environment and first window start — PASS

- ✅ WebView2 environment created: runtime 158.0.4370.61
- ✅ the window's toolbar UI loaded: tab strip rendered
- ✅ starts with the new tab page: ["xiro://newtab"]
- ✅ a XIRO page needs no web WebView: 0
- ✅ the new tab page is drawn by the UI: XIRO

## Independent WebView2 instances in one window — PASS

- ✅ WebView2 controllers: 2
- ✅ tab windows inside the one XIRO window: 2
- ✅ the active tab is stacked above the toolbar WebView: positions from the top: tab Some(0), toolbar Some(3)
- ✅ the toolbar WebView cannot paint over tabs (WS_CLIPSIBLINGS): toolbar style Some("0x56000000")
- ✅ each tab has its own native window: Some(131660) and Some(131680)
- ✅ document in tab A: "alpha @ 127.0.0.1:47813"
- ✅ document in tab B: "bravo @ localhost:47813"
- ✅ tab model tracks each title: alpha, bravo
- ✅ B opened in the background, A stays active: Some(TabId(2))
- ✅ the window is titled after the selected tab: alpha — XIRO
- ℹ️ both tabs share one browser process: true

## Different sites get different renderer processes — PASS

- ✅ tab A has a renderer process: Some(1784)
- ✅ tab B has a renderer process: Some(9720)
- ✅ different sites use different renderer processes: A=Some(1784) B=Some(9720)

```json
{
  "processes": [
    {
      "frames": [
        "http://localhost:47813/page?name=bravo"
      ],
      "kind": "renderer",
      "pid": 9720
    },
    {
      "frames": [
        "http://127.0.0.1:47813/page?name=alpha"
      ],
      "kind": "renderer",
      "pid": 1784
    },
    {
      "frames": [],
      "kind": "browser",
      "pid": 1688
    },
    {
      "frames": [],
      "kind": "utility",
      "pid": 9044
    },
    {
      "frames": [],
      "kind": "gpu",
      "pid": 9060
    },
    {
      "frames": [],
      "kind": "utility",
      "pid": 9068
    }
  ]
}
```

## Switching tabs preserves page state — PASS

- ✅ switches where only the active tab was visible (native and page): 6
- ✅ a hidden tab keeps running: timer ticks 7 → 10 in 2.5 s (background timers are throttled)
- ✅ tab A: same document, JS state, form input, sessionStorage, scroll: "4puzfodiot8|alpha-state|typed in alpha|alpha-session|700"
- ✅ tab B: same document, form input, scroll: "44zmkq6frwm|typed in bravo|300"

## Navigation and history are per tab — PASS

- ✅ a fresh tab has no history: canGoBack=false canGoForward=false
- ✅ after two navigations A can go back: canGoBack=true canGoForward=false
- ✅ back once: canGoBack=true canGoForward=true
- ✅ back twice reaches the first page: canGoBack=false canGoForward=true
- ✅ forward once: canGoBack=true canGoForward=true
- ✅ tab A shows page 2: "alpha-2"
- ✅ tab B URL unchanged: "http://localhost:47813/page?name=bravo"
- ✅ tab B title unchanged: "bravo"
- ✅ tab B was not reloaded: "44zmkq6frwm"
- ✅ tab B history unaffected: canGoBack=false canGoForward=false

## Cookies and storage are shared by normal tabs — PASS

- ✅ a new tab sends tab A's HttpOnly session cookie: session=alice; pref=dark
- ✅ persistent cookie is shared too: session=alice; pref=dark
- ✅ localStorage is shared (same origin): "v1"
- ✅ cookies are not sent to a different site: localhost received ""
- ✅ localStorage is not visible to a different origin: "null"

## Redirects, errors, reload and stop — PASS

- ✅ a redirect ends on the final URL: http://127.0.0.1:47813/page?name=redirected
- ✅ an unreachable server is reported as an error: Error { code: "unknown" }
- ✅ HTTP 404 shows the server's page, not a browser error: Ok
- ✅ reload loads a new document: new document
- ✅ stop ends loading without an error: loading=false status=Ok url=http://127.0.0.1:47813/page?name=reload-me

## Web content cannot reach local files or app origins — PASS

- ✅ a page cannot navigate to the app origin: url=http://127.0.0.1:47813/page?name=locked status=Ok
- ✅ the address bar refuses local files: Err("XIRO does not open file: addresses")
- ✅ no local file was opened: url=http://127.0.0.1:47813/page?name=locked status=Ok

## Web content has no IPC or host access — PASS

- ✅ no Tauri IPC objects in web content: "undefined,undefined,undefined"
- ✅ (web messages, host objects) are disabled: Some((false, false))
- ✅ the app's IPC protocol is unreachable from web content: "unreachable"

## window.open opens a connected tab — PASS

- ✅ window.open returns a window handle: Bool(true)
- ✅ the popup tab is active: Some(TabId(5))
- ✅ the popup can script its opener: "opener"
- ✅ sessionStorage is copied to the popup: "yes"
- ✅ the popup can postMessage its opener: received
- ✅ the opener sees the popup as open: "false"
- ✅ the popup has no host access either: "undefined"
- ✅ window.close() closes the popup tab: closed
- ✅ the opener tab becomes active again: Some(TabId(2))
- ✅ the opener sees the popup as closed: closed

## target=_blank link click opens a tab — PASS

- ✅ clicking a target=_blank link opens a tab: http://127.0.0.1:47813/page?name=links-blank
- ✅ link tabs get no window.opener (Chromium's noopener default): "null"
- ✅ the opener tab did not navigate: "http://127.0.0.1:47813/page?name=links"

## Popups without a user gesture are blocked — PASS

- ✅ window.open without a user gesture returns null: "null"
- ✅ no tab was opened: 2
- ✅ the blocked popup is counted on the tab: 1

## Keyboard shortcuts while web content has focus — PASS

- ✅ Ctrl+T in web content opens a tab: opened
- ✅ Ctrl+T moves focus to the address bar: focused
- ✅ Ctrl+W in the toolbar closes the tab: closed
- ✅ Ctrl+Tab in web content switches tab: switched
- ✅ Ctrl+Shift+Tab switches back: switched back
- ✅ Ctrl+L in web content focuses the address bar: focused
- ✅ shortcuts work after the window itself had the focus: opened
- ✅ Ctrl+= zooms the page: 110%
- ✅ Ctrl+0 resets the zoom: 100%
- ✅ Ctrl+H opens History: xiro://history
- ✅ Ctrl+W closes it: closed
- ✅ Ctrl+Shift+T reopens the closed tab: xiro://history
- ℹ️ window in foreground: true

## Toolbar UI drives the engine end to end — PASS

- ✅ the tab strip shows every tab: Ok(["links", "no-gesture"])
- ✅ the New tab button opens a tab (React → IPC → engine): tab 11
- ✅ ... with the address bar focused: focused
- ✅ the address bar loads an address typed without scheme: http://127.0.0.1:47813/page?name=typed
- ✅ the address bar shows the current URL: http://127.0.0.1:47813/page?name=typed-2
- ✅ Back button: http://127.0.0.1:47813/page?name=typed
- ✅ Forward button: http://127.0.0.1:47813/page?name=typed-2
- ✅ clicking a tab activates it: activated
- ✅ the × button closes a tab: closed
- ✅ web content sits exactly below the toolbar (x, y, w, h): Ok((0, 115, 1028, 664))
- ✅ the toolbar UI may not call plugin:window|close: "denied"
- ✅ the toolbar UI may not call plugin:webview|create_webview_window: "denied"

## XIRO pages share a tab's history with web pages — PASS

- ✅ a new tab shows the new tab page: "xiro://newtab"
- ✅ with the address bar focused: focused
- ✅ a page opened from the new tab page can go back to it: canGoBack=true canGoForward=false
- ✅ Back returns to the new tab page: canGoBack=false canGoForward=true
- ✅ the web page is hidden but kept: invisible controller, hidden window
- ✅ Forward returns to the same document: "1jpzvoiussr"
- ✅ History opened over a page can go back: canGoBack=true canGoForward=false
- ✅ the History page lists the visit: listed
- ✅ Back from History returns to the same document: "1jpzvoiussr"
- ✅ xiro://bookmarks is drawn by the UI: Bookmarks
- ✅ xiro://downloads is drawn by the UI: Downloads
- ✅ xiro://settings is drawn by the UI: Settings

## Duplicate, pin, mute, groups, closed tabs, moving tabs — PASS

- ✅ a duplicate sits next to the original: Some(3)
- ✅ and loads the same page: http://127.0.0.1:47813/page?name=one
- ✅ a pinned tab moves to the front: Some((TabId(17), true))
- ✅ pinned tabs have no close button: none
- ✅ muting a tab mutes its WebView: Some(true)
- ✅ and marks the tab: 
- ✅ two tabs share a new group: (Number(1), Number(1))
- ✅ the group shows its name: Work
- ✅ a collapsed group hides its tabs: 2 hidden
- ✅ ungrouping removes the group: 
- ✅ a closed tab is listed first: String("http://127.0.0.1:47813/page?name=two")
- ✅ and can be reopened: http://127.0.0.1:47813/page?name=two
- ✅ the tab moved to a new window: [TabId(19)]
- ✅ and left the first: 
- ✅ its page moved without reloading: "kept|jxurrtu44nq"
- ✅ and is on screen there: visible
- ✅ closing a window releases its tabs: 
- ✅ tabs open in the requested window: [TabId(20), TabId(21), TabId(22), TabId(23)]
- ✅ close tabs to the right: [TabId(20), TabId(21)]
- ✅ close other tabs: [TabId(21)]
- ✅ the first window kept its own tabs: [TabId(2), TabId(3)]

## Private windows are isolated and leave no trace — PASS

- ✅ a private window opens: 
- ✅ and looks different: private style
- ✅ its tabs are private: 
- ✅ using an InPrivate WebView2 profile: Some(("xiro-default-private", true))
- ✅ it sees no normal cookies or storage:  | storage: null, null
- ✅ normal tabs see no private cookies or storage: session=alice; pref=dark | storage: v1, null
- ✅ private pages are not in history: Array []
- ✅ closed private tabs cannot be reopened: [{"favicon":null,"index":0,"title":"cookies","url":"http://127.0.0.1:47813/cookies"},{"favicon":null,"index":1,"title":"one","url":"http://127.0.0.1:47813/page?name=one"},{"index":2,"tabs":1},{"favicon":null,"index":3,"title":"","url":"http://127.0.0.1:47813/page?name=z"},{"favicon":null,"index":4,"title":"","url":"http://127.0.0.1:47813/page?name=y"},{"index":5,"tabs":1},{"favicon":null,"index":6,"title":"one","url":"http://127.0.0.1:47813/page?name=one"},{"favicon":null,"index":7,"title":"Settings","url":"xiro://settings"},{"favicon":null,"index":8,"title":"Downloads","url":"xiro://downloads"},{"favicon":null,"index":9,"title":"Bookmarks","url":"xiro://bookmarks"},{"favicon":null,"index":10,"title":"from-newtab","url":"http://127.0.0.1:47813/page?name=from-newtab"},{"favicon":null,"index":11,"title":"typed-2","url":"http://127.0.0.1:47813/page?name=typed-2"},{"favicon":null,"index":12,"title":"History","url":"xiro://history"},{"favicon":null,"index":13,"title":"links-blank","url":"http://127.0.0.1:47813/page?name=links-blank"},{"favicon":null,"index":14,"title":"popup","url":"http://127.0.0.1:47813/page?name=popup"},{"favicon":null,"index":15,"title":"cookies","url":"http://127.0.0.1:47813/cookies"}]
- ✅ private data is gone after the private window closed:  | storage: null, null

## Bookmarks — PASS

- ✅ bookmarking a page: Bool(true)
- ✅ lights up the star: 
- ✅ and puts it on the bookmarks bar: shown
- ✅ bookmarking twice keeps one bookmark: (Bool(false), Number(3))
- ✅ a typed address is completed: String("https://example.com/a")
- ✅ bookmarks can be moved: Some(Number(2))
- ✅ edited and moved back: (String("Renamed"), String("https://example.org/"), Number(4))
- ✅ deleting a folder deletes what is in it: 
- ✅ removing the page's bookmark clears the star: 

## History and address bar suggestions — PASS

- ✅ visits are listed newest first: [String("http://127.0.0.1:47813/page?name=history-two"), String("http://127.0.0.1:47813/page?name=history-one")]
- ✅ with page titles: String("history-two")
- ✅ the address bar suggests visited pages: [Object {"kind": String("search"), "score": Number(1.7976931348623157e+308), "title": String("history-tw"), "url": String("http://127.0.0.1:8720/search?q=history-tw")}, Object {"kind": String("history"), "score": Number(16.0), "title": String("history-two"), "url": String("http://127.0.0.1:47813/page?name=history-two")}]
- ✅ and shows them in a popup over the page: shown
- ✅ single visits can be deleted: [String("http://127.0.0.1:47813/page?name=history-two")]
- ✅ so can every visit of a page: 0
- ✅ clearing browsing data empties history: 0

## Find in page — PASS

- ✅ Ctrl+F finds every match, ignoring case: 1 of 3
- ✅ the find bar shows the count: 1 of 3
- ✅ Next moves to the following match: 2 of 3
- ✅ match case: 1 of 2
- ✅ no matches: 0
- ✅ closing the find bar ends the search: closed

## Zoom is remembered per site — PASS

- ✅ zoom in draws the page at 110%: 110%
- ✅ the zoom stays on the same site: 110%
- ✅ a new tab of the site starts at 110%: 110%
- ✅ other sites stay at 100%: 100%
- ✅ zoom reset: 100%
- ✅ zoom out: 90%

## Downloads — PASS

- ✅ a download is saved in the chosen folder: Some("D:\\a\\xiro-browser\\xiro-browser\\selftest-report\\downloads")
- ✅ with the server's content: "XIRO self-test download\nline two\nline three\n"
- ✅ the tab stays on its page: ("http://127.0.0.1:47813/page?name=downloads", Ok, false)
- ✅ an existing file is not overwritten: selftest (1).txt
- ✅ a running download can be paused: paused
- ✅ nothing more arrives while it is paused: Some((String("paused"), Number(98304)))
- ✅ resuming completes the file: 1048576
- ✅ programs are marked as potentially harmful: Bool(true)
- ✅ opening one asks first: Err("confirm")
- ✅ removing a list entry keeps the file: 
- ✅ a tab opened only to download closes itself: closed
- ✅ the Downloads page lists them: listed
- ✅ the list can be cleared: 0
- ✅ the default is the Downloads folder: String("C:\\Users\\runneradmin\\Downloads")

## Site permission prompts — PASS

- ✅ XIRO asks before a site gets the location: (Location, "http://perm.localhost:47813")
- ✅ in a bar under the toolbar: shown
- ✅ Block denies it: "error 1"
- ✅ and is remembered for the site: [{"allow":false,"kind":"location","origin":"http://perm.localhost:47813"}]
- ✅ a remembered Block needs no prompt: ("error 1", true)
- ✅ a Block default needs no prompt: ("error 1", true)
- ✅ Allow lets the request through: error 3

## HTTPS-only mode — PASS

- ✅ an HTTP address is upgraded, and failure warns first: Insecure { url: "http://page.xirotest:47813/page?name=plain" }
- ✅ with a page offering to continue: shown
- ✅ the WebView is hidden behind it: 
- ✅ continuing loads the HTTP page: http://page.xirotest:47813/page?name=plain
- ✅ a name that does not exist shows an error, not the warning: Error { code: "host not found" }
- ✅ a page that did not load gets no padlock: none
- ✅ a download from it leaves it marked as failed: Error { code: "host not found" }
- ✅ so does coming back to it from History: Error { code: "host not found" }

## Settings — PASS

- ✅ hiding the bookmarks bar gives the page its room: moved up
- ✅ showing it again moves the page back: moved back
- ✅ dark mode: pages are told: dark
- ✅ dark mode: the UI follows: dark
- ✅ light mode: pages are told: light
- ✅ light mode: the UI follows: light
- ✅ system mode follows Windows: system
- ✅ pinned shortcuts are accepted: accepted
- ✅ a bare host becomes an https address: String("https://youtube.com")
- ✅ the name given is kept: String("YouTube")
- ✅ a blank name is filled from the host: String("example.com")
- ✅ addresses that are not addresses are dropped, and so are repeats: 2
- ✅ no more than twelve are kept: 12
- ✅ the row can be emptied again: 0
- ✅ the chosen search engine is used: {"kind":"search","score":1.7976931348623157e+308,"title":"two words","url":"https://duckduckgo.com/?q=two+words"}
- ✅ XIRO Search is used when chosen: {"kind":"search","score":1.7976931348623157e+308,"title":"rust memory","url":"http://127.0.0.1:8720/search?q=rust+memory"}
- ✅ so is a bad XIRO Search address: Err("The XIRO Search address must be an http(s) address such as http://127.0.0.1:8720")
- ✅ unknown settings are refused: 
- ✅ so is a search address without %s: Err("A custom search URL must be an http(s) address containing %s")
- ✅ leaving settings unchanged: "Brave"

## Widgets can be put anywhere on the page — PASS

- ✅ a widget can be given a pixel position: saved
- ✅ the layout is remembered: String("free")
- ✅ the dropped position is kept exactly: Object {"h": Number(180.0), "w": Number(360.0), "x": Number(640.0), "y": Number(210.0)}
- ✅ an impossible position is pulled back onto the page: {"h":90.0,"w":140.0,"x":0.0,"y":20.0}
- ✅ the layout is restored afterwards: restored

## Video wallpapers are allowed by the content policy — PASS

- ✅ a muted data: video is accepted by the page: accepted
- ✅ the content policy lets a video wallpaper play (media-src): no violations reported
- ✅ the check cleans up after itself: cleaned
- ✅ a chosen video wallpaper survives being saved: String("video")

## Profiles are separate — PASS

- ✅ a new profile opens its own window: (String("p1"), "Selftest")
- ✅ the app knows two profiles: 2
- ✅ its toolbar names the profile: Selftest
- ✅ it has its own cookies: 
- ✅ in a separate WebView2 profile: Some(("xiro-default", false)) vs Some(("xiro-p1", false))
- ✅ a cookie to clear is there: <!doctype html><title>cookies</title><pre id="c">clear_marker=1</pre>
- ✅ clearing with no page loaded is confirmed: toast shown
- ✅ and removes the cookie: 
- ✅ clearing the last hour with a page loaded is confirmed: toast shown
- ✅ and removes a new cookie: gone
- ✅ deleting it closes its windows and removes it: 1
- ✅ the first profile cannot be deleted: 

## Memory saver discards and restores hidden tabs — PASS

- ✅ Balanced keeps a tab hidden for 10 minutes loaded: 
- ✅ Maximum puts a tab hidden for 16 minutes to sleep: asleep
- ✅ releasing its WebView: 
- ✅ the visible tab is never put to sleep: 
- ✅ sleeping tabs look different: dimmed
- ✅ selecting it loads it again: loaded

## Closing a tab releases its resources — PASS

- ✅ WebView2 controllers: 2
- ✅ tab windows: 2
- ✅ tab removed from the strip: 
- ✅ the tab's native window is destroyed: Some(721592)
- ✅ the tab's renderer process exits: pid 10900 exited

```json
{
  "after closing": {
    "host": {
      "gdiObjects": 16,
      "handles": 432,
      "privateBytes": 8687616,
      "userObjects": 39
    },
    "processes": 6,
    "processes_by_kind": {
      "browser": 1,
      "gpu": 1,
      "renderer": 2,
      "utility": 2
    },
    "views": 2,
    "webview_private_bytes": 157184000,
    "windows": 2
  },
  "with the tab open": {
    "host": {
      "gdiObjects": 16,
      "handles": 433,
      "privateBytes": 8687616,
      "userObjects": 40
    },
    "processes": 7,
    "processes_by_kind": {
      "browser": 1,
      "gpu": 1,
      "renderer": 3,
      "utility": 2
    },
    "views": 3,
    "webview_private_bytes": 177868800,
    "windows": 3
  }
}
```

## Repeated create/close does not leak — PASS

- ✅ WebView2 controllers: 2
- ✅ tab windows: 2
- ✅ WebView2 process count does not grow: 6 → 6
- ✅ host process handles: 435 → 470 (limit +50)
- ✅ host GDI objects: 16 → 16 (limit +20)
- ✅ host USER objects: 37 → 37 (limit +20)
- ✅ host memory trend below 256 KB per cycle: 4 KB/cycle
- ✅ total memory trend below 1 MB per cycle: -147 KB/cycle

```json
{
  "cycles": 30,
  "host private memory trend (KB per cycle)": 4.0,
  "series (cycle, counts)": [
    [
      0,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 435,
          "privateBytes": 8622080,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 149086208,
        "windows": 2
      }
    ],
    [
      5,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 445,
          "privateBytes": 8683520,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 142782464,
        "windows": 2
      }
    ],
    [
      10,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 450,
          "privateBytes": 8683520,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 142352384,
        "windows": 2
      }
    ],
    [
      15,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 455,
          "privateBytes": 8683520,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 141189120,
        "windows": 2
      }
    ],
    [
      20,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 460,
          "privateBytes": 8683520,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 141549568,
        "windows": 2
      }
    ],
    [
      25,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 465,
          "privateBytes": 8769536,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 142409728,
        "windows": 2
      }
    ],
    [
      30,
      {
        "host": {
          "gdiObjects": 16,
          "handles": 470,
          "privateBytes": 8769536,
          "userObjects": 37
        },
        "processes": 6,
        "processes_by_kind": {
          "browser": 1,
          "gpu": 1,
          "renderer": 2,
          "utility": 2
        },
        "views": 2,
        "webview_private_bytes": 142385152,
        "windows": 2
      }
    ]
  ],
  "total private memory trend (KB per cycle)": -147.0
}
```

## Renderer crash is contained and recoverable — PASS

- ✅ the crash is detected and shown on that tab: Crashed { reason: "renderer exited (code -2147483645)" }
- ✅ XIRO shows its crash page instead of the dead WebView: shown
- ✅ other tabs keep their document: "w24uh7a2xvn"
- ✅ reload brings the crashed tab back on screen: reloaded

## Browser process crash is recovered — PASS

- ✅ browser process exit is detected and the engine restarts: restarted
- ✅ the visible tab reloads by itself: http://127.0.0.1:47813/page?name=links
- ✅ tab 3 waits until it is selected: asleep
- ✅ tab 3 restored: http://localhost:47813/page?name=no-gesture
- ✅ same tabs in the same order: [2, 3]
- ✅ a new browser process is running: 1688 → Some(7000)
- ✅ the toolbar UI keeps working: Some(2)

```json
{
  "persistent cookie survived the crash": true,
  "session cookie survived the crash": false
}
```

## Real websites in separate tabs — PASS

- ✅ https://example.com/ loads: title "Example Domain", status Ok
- ✅ https://www.wikipedia.org/ loads: title "Wikipedia", status Ok

## CPU, memory and latency measurements — PASS

- ✅ a hidden tab costs less than 80 MB: 21.5 MB per tab
- ✅ the idle browser uses less than 5% of one core: 0.00%
- ✅ a toolbar query answers in under 25 ms: 2.09 ms mean of 40
- ✅ switching tabs takes under 40 ms: 33.52 ms mean of 20
- ✅ the tabs opened for the measurement are gone: 6 -> 2

```json
{
  "hostMegabytes": 8.66,
  "idleCpuPercentOfOneCore": 0.0,
  "ipcMeanMilliseconds": 2.09,
  "ipcP95Milliseconds": 2.4,
  "perHiddenTabMegabytes": 21.54,
  "processes": 6,
  "processesWithFiveTabs": 10,
  "tabSwitchMeanMilliseconds": 33.52,
  "tabSwitchP95Milliseconds": 45.81,
  "tabsBefore": 2,
  "webviewMegabytes": 119.67,
  "webviewMegabytesAfterClosing": 121.23,
  "webviewMegabytesWithFiveTabs": 205.82
}
```

## Write data for the restart test — PASS

- ✅ cookie, storage, bookmark, setting and tabs written: {"active":"http://127.0.0.1:47813/page?name=last","marker":"m1798275423832","tabs":[["http://127.0.0.1:47813/page?name=pinned",true,false],["http://127.0.0.1:47813/page?name=grouped",false,true],["http://127.0.0.1:47813/page?name=last",false,false]]}
- ℹ️ run again with --self-test=persist-verify and the same --data-dir to verify
