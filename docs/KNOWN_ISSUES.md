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

- **Coverage is about 3,700 pages from 250+ sites**, not the web. The seed lists are
  in `search/` (`seeds.txt`, `seeds2.txt`, topic seeds in `seeds3.txt`, and
  `seeds4.txt`, hosts harvested from the links of a finished crawl); a larger index
  needs more seeds and a longer crawl, and it is still one machine's crawl.
- **The search service is a separate program.** Nothing starts
  `xiro-search serve` for you yet, and the New Tab page will say the engine is
  offline until you run it. It does not fall back to another engine.
- No JavaScript rendering, so client-rendered pages are thin or missing.
- Images/Videos/News only show pages whose metadata the crawler actually found.
- Spelling correction handles single words; multi-word correction is not attempted.
- The index is a single SQLite database: **62.6 MB for 3,687 pages** (17 KB a
  page, mostly page text stored in both the row and the full-text index). The
  installer compresses it solidly, so the download grew from 10.5 MB to 17.0 MB,
  and the build spends about five more minutes crawling. Beyond roughly a million
  documents the storage plan in `search/README.md` has to be followed.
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
- **The installer built by CI ships an empty search index.** `search/data/` is
  git-ignored, so the Windows job generates an empty 100 KB index and XIRO Search
  starts with no results until a crawl runs. A release from a machine that has
  crawled (`tools/build-windows.ps1 -Index search/data/search.db`) carries the real
  index — the script folds its write-ahead log in first.
- **The build now works; the browser has still not been used on Windows.** CI run #3
  compiled `xiro-browser.exe`, built the NSIS installer and passed the search-engine
  smoke test on a Windows runner (see [TEST_RESULTS.md](TEST_RESULTS.md)). Installing
  it, and the checklist in [WINDOWS_TEST_PROCEDURE.md](WINDOWS_TEST_PROCEDURE.md), are
  still outstanding — and the browser's own self-test reported failures on the runner.
- **The Windows build pipeline has never run.** `.github/workflows/windows-build.yml`,
  `tools/build-windows.ps1` and `tools/verify-windows.ps1` were audited and exercised
  with the compiler emulated (see [CI_AUDIT.md](CI_AUDIT.md), ten defects fixed), but
  no job has executed on GitHub and no `xiro-browser.exe` newer than the stale one in
  `artifacts/` exists.
- The blocker was retested properly on 2026-12-24: with `-C debuginfo=0`,
  `CARGO_PROFILE_DEV_DEBUG=0`, `lto=false` and one job, `rustc` compiling the
  `windows` crate held a stable 1.09 GB RSS for 45 minutes and was still killed.
  Cargo's feature unification is the cause — tauri, tao, wry and webview2-com each
  enable the umbrella `windows` feature `Win32`, which turns on every Win32 module.
  A machine with 4 GB or more, or the bundled GitHub Actions workflow, is required.
- Cookies and passwords are decrypted by the importer but not applied: writing a
  cookie into XIRO needs `ICoreWebView2CookieManager` calls that could not be
  compiled or exercised here. The wizard says so plainly.
- No password vault exists yet, so imported passwords have nowhere to go.
- The native window work of this round is **unverified on Windows**: dragging now
  goes through `WM_NCLBUTTONDOWN`/`HTCAPTION`, and the resize frame is implemented
  by answering `HTTRANSPARENT` for a six-pixel band in every child window so the hit
  test reaches Tauri's frame handler. If a window still cannot be resized by its
  edge, the remaining cause is that Tauri does not answer `WM_NCHITTEST` for
  undecorated windows, and the fix is a `WM_NCHITTEST` subclass on the top-level
  window returning `HTLEFT`/`HTBOTTOMRIGHT`/… directly.
- Cookie import writes into WebView2's own jar through
  `ICoreWebView2_2::CookieManager`, which compiled-signature-checked but was never
  executed. Whether a site opens already signed in must be checked by hand, site by
  site; `v20` app-bound cookies cannot move and the wizard says so.

## XIRO Search coverage round

- **Navigational queries lost their first result when the index grew.** Adding
  58 % more documents (3 177 → 5 028) moved some previously-correct first results
  down: `rust programming language` (now an `internals.rust-lang.org` welcome
  thread), `rust blog` (a `rustfoundation.org` guest post), `sqlite`
  (`sqlite.org/tclsqlite.html`), `chrome developer blog` (`web.dev/blog`). The
  39-query set went from Hit@1 0.641 to 0.462 while the 120-query coverage set
  went from 0.250 to 0.450. Two candidate rules — a browse-page penalty and a
  root-of-matching-host bonus — were measured and both were reverted; see the
  table in [XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md). The next attempt
  needs a real authority signal (per-host inbound links already exist in the
  `hosts` table but are not used per-URL), not another hand-tuned constant.
- **`c#`, `c++` and `f#` queries match too broadly.** The FTS tokenizer drops the
  `#`/`+`, so `c#` becomes `c`. Fixing it means writing alias tokens
  (`csharp`, `cpp`, `fsharp`) into the `stems` column at index time plus
  query-side expansion, which requires a full re-crawl; it is not done yet.
- **One in three of the popular domains in the coverage brief cannot be crawled
  at all.** `stackoverflow.com`, `britannica.com`, `medium.com`, `apnews.com`,
  `science.org`, `cricbuzz.com`, `ebay.com`, `etsy.com`, `allrecipes.com`,
  `seriouseats.com`, `nature.com` and the `noaa.gov` apex answer 403/503 to a
  plain HTML client; `reddit.com`, `quora.com` and `reuters.com` disallow
  crawling in `robots.txt`; `youtube.com`, `twitch.tv`, `khanacademy.org`,
  `openstax.org`, `roblox.com`, `fifa.com`, `aliexpress.com`, `vimeo.com` and
  `espn.com` are JavaScript shells. None of these is bypassed on purpose. The
  full table is in [XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md).
- **`npr.org` and `minecraft.net` did not connect** from the build host at all
  (no HTTP status, a transport failure). They need a re-run from a different
  network before they are called blocked or crawlable.

## Navigational search round

- **The address bar still searches instead of navigating.** Typing `youtube` and
  pressing Enter opens the XIRO results page (which now leads with the official
  site) rather than going to youtube.com immediately the way Chrome does. Doing
  that means a change in `src-tauri/src/engine/`, which this container cannot
  compile, so it was not attempted blind. The registry is already reachable from
  that code through the search service; the change is small but needs a Windows
  build to verify.
- **The registry is hand-curated** (`search/data/sites.tsv`, 235 sites). A brand
  that is not in it keeps the old behaviour. That is deliberate — a wrong
  "official" answer would be worse than no card — and
  `search/eval/navigational.tsv` is the check to run after adding a line.
- **Two labels in `queries.tsv` now describe a second-best answer.** `sqlite` and
  `rust programming language` expect a page from the index; the official address
  now ranks above it. The score is unchanged, the labelled file was not edited to
  suit the code, and the change is listed in
  [XIRO_NAVIGATIONAL.md](XIRO_NAVIGATIONAL.md).
- **The brand icons are derived from the supplied render.** `tools/brand/make-icons.py`
  crops the tile out of the 1536×1024 PNG, masks the corners and writes the icon
  set; it does not redraw the mark. A transparent master (PNG or SVG) would give
  a cleaner edge at 16–32 px and should replace it when it exists.

## Web search round (SearXNG provider)

- **No web provider is configured out of the box, and there cannot honestly be
  one.** Public SearXNG instances disable the JSON API by default (a request for
  `format=json` is answered with **403** on purpose), several answer **200 with
  an HTML anti-bot page**, and the ones that do answer enforce a limiter (**429**
  for non-browser clients). Every free hosting option either needs a credit card,
  sleeps (Render 15 min, Koyeb 1 h) or reclaims idle instances (Oracle). So the
  shipped build answers from its own index and says so in one line under the
  results; a web provider is one line of configuration for whoever wants one. See
  [XIRO_SEARXNG.md](XIRO_SEARXNG.md).
- **The 165-query web set is scored against a mock instance, not the open web.**
  `search/tools/mock_searxng.py` returns hand-written canonical URLs; it exists to
  exercise the code path and the failure modes, and its numbers prove the
  plumbing, not ranking quality against a real engine. The evaluation report says
  this in the same words: [XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md).
- **Only page 1 of an external search is ever requested.** Providers paginate
  differently, so XIRO's pager applies to the index; the web block is one page by
  design. A query whose answer is on page 2 of someone else's engine will not get
  there through XIRO.
- **The web block is not part of `/api/search` ranking.** The JSON API appends
  external results after the index results and reports the provider in a `web`
  object; it does not re-rank across sources. That is deliberate (a crawled result
  and an external one are not comparable), but it does mean a very good external
  answer can never outrank a weak index answer inside the same page — except for
  the "thin index" rule, which moves the whole block to the top.
- **Two labels in `search/eval/web_queries.tsv` name one form of an address.**
  `gmail` is labelled `mail.google.com` and `spotify` `open.spotify.com`; the
  registry card and the index answer `gmail.com` and `www.spotify.com`, which
  redirect to the same places. Both count as misses in the numbers, and the file
  was *not* edited afterwards to turn misses into hits.
- **The mock's ~44 ms provider latency is an artefact.** Python's
  `BaseHTTPRequestHandler` writes headers and body separately, which interacts
  with delayed ACKs; a real instance's latency is dominated by its engines.
- **Which engines answer depends on the host, not on XIRO.** The live round ran
  against a self-hosted instance from a datacenter IP; SearXNG reported
  `duckduckgo` and `google` as *"Suspended: access denied"* and every result came
  from Bing and Wikipedia. A home connection usually keeps all of them. The 175
  live numbers in [XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md) are a floor for that reason.
- **With one working engine, informational web answers can be poor.** "how to use
  github actions" surfaced a dictionary entry for "use" in the web block on the
  live run. It is labelled external and does not displace the index results, which
  is the honest behaviour available; better engines fix it, not more code.
- **The web block never leads a navigational query.** This was found in a live
  screenshot (`roblox` had two index results, so the block jumped above the
  official card) and fixed with a rule plus two tests. It is listed here because
  it is a class of bug worth watching: anything that reorders results must be
  checked against `response.intent`.
- **No live provider test runs on Windows CI.** The workflow builds, runs 65
  search tests and the 36-case self-test, but it has no SearXNG instance, so the
  provider is only exercised by the in-process tests there. The page's web half on
  Windows is unverified against a live instance.
