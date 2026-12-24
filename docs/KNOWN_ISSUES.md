# XIRO Browser: known issues

## Read this first

- **Never run on real Windows.** Everything known about its behaviour comes from
  testing under Wine on Linux.
- **The exe and installer are unsigned.** Windows will warn about an unknown
  publisher.
- The installer's download of a missing WebView2 Runtime has not been tested.

## Behaviour to know about

- Extra pages given on the command line, and start-up pages after the first, load
  only when first selected. Until then their tab shows the address.
- With Microsoft Defender SmartScreen on (the default), an `.exe` download never
  finished under Wine. SmartScreen probably cannot work there (inference), but
  check this on Windows. The switch is under Settings → Privacy and security.
- No extensions, sync or automatic updates.

## XIRO Search build status

- **The `xiro-browser.exe` and installer in `artifacts/` predate XIRO Search.**
  They are the build tested for the browser in [test results](TEST_RESULTS.md)
  (commit `fb6d020`). The XIRO Search integration is in the source (commit
  `4d16009` and later) but could not be compiled for Windows in this session:
  building the browser needs the `windows` crate, whose `rustc` run peaks above
  this 2 GB build sandbox and was OOM-killed twice (`signal: 9`).
- `artifacts/xiro-search.exe` **is** a fresh Windows build of the engine, and
  `artifacts/xiro-search-index.db` is the 854-page index it serves.
- The integration is verified by `xiro-core` unit tests (engine selection,
  address-bar resolution, moved service address), by `tsc --noEmit` and
  `vite build` for the New Tab and settings UI, but not by running a Windows
  build of the browser.

## XIRO Search

- **Coverage is 854 pages from 26 sites**, not the web. The seed lists are in
  `search/`; a larger index needs a longer crawl (one request per second per host).
- **The search service is a separate program.** Nothing starts
  `xiro-search serve` for you yet, and the New Tab page will say the engine is
  offline until you run it. It does not fall back to another engine.
- No JavaScript rendering, so client-rendered pages are thin or missing.
- Images/Videos/News only show pages whose metadata the crawler actually found.
- Spelling correction handles single words; multi-word correction is not attempted.
- The index is a single SQLite database (68 MB for 854 pages). Beyond roughly a
  million documents the storage plan in `search/README.md` has to be followed.
- The crawler has no scheduler: re-crawling is a manual command, and freshness
  only matters for pages that publish a date.

## Not checked

- Host handle, GDI and USER object leaks (Wine reports zero).
- The full list is in [test results](TEST_RESULTS.md#not-verified).

## Painting problems seen under Wine

These are probably due to how Wine draws windows (inference):

- The top 4 pixels of the window are often black (visible in the screenshots).
  That is where Tauri's invisible resize border lies, and it paints nothing.
  Setting the window's background colour did not cure it.
- After `F11` the page can take up to about 20 seconds to repaint at full width.
- Earlier builds occasionally showed black strips after a pop-up message, an XIRO
  page still displaying the previous web page, and a downloads popup with only its
  heading. None came back after the last fix, in one or two attempts each.

If any of these appear on Windows, treat them as real bugs.

## Cannot be verified in the build environment (December 2026)

- The browser crate (`xiro-browser`, `src-tauri`) cannot be compiled here: compiling
  the `windows` crate alone needs about 1.3 GB and the sandbox kills `rustc` at its
  2 GB ceiling, even for `cargo check` with one job. The new engine modules
  (`sysinfo.rs`, `search_service.rs`, `import_host.rs`) and the protocol wiring were
  therefore reviewed and syntax-checked with `rustfmt`, not type-checked. Build on a
  machine with at least 4 GB of RAM and run `cargo check -p xiro-browser` first.
- Because of that, the Windows features added this round (upper-right window buttons
  by default, system statistics, the XIRO Search supervisor, import) have **not been
  run on Windows**. The platform-independent halves have unit tests; the native
  halves have none yet.
- Cookies and passwords are decrypted by the importer but not applied: writing a
  cookie into XIRO needs `ICoreWebView2CookieManager` calls that could not be
  compiled or exercised here. The wizard says so plainly.
- No password vault exists yet, so imported passwords have nowhere to go.
- Vertical tabs and a customisable toolbar are not implemented yet; the window
  buttons, tab strip, toolbar, sidebar and settings have their existing behaviour.
