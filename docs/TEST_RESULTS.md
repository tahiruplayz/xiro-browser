# Test results

## 2026-12-22 — hybrid web search milestone (round 6), local run

```
cd search && cargo test --release   → 65 passed, 0 failed   (2 new: page-order rules)
```

The two new tests pin the placement rule the live screenshots exposed: a
navigational query keeps the official card above the web block even when the
index is thin, and a thin informational query leads with the web block.

### Regression check on the preserved sets (baseline `8bca328`)

Same index, same machine; the baseline is a release build from a worktree at
`8bca328`, the current build is `a548bad` + this round's changes.

| set | cases | baseline hit@1 / @10 | current hit@1 / @10 | better | same | worse |
|---|---|---|---|---|---|---|
| `queries.tsv` | 39 | 0.462 / 0.769 | **0.513 / 0.795** | 2 | 37 | **0** |
| `navigational.tsv` | 186 | 0.269 / 0.306 | **1.000 / 1.000** | 136 | 50 | **0** |
| `coverage.tsv` | 120 | 0.450 / 0.675 | **0.467 / 0.675** | 2 | 118 | **0** |

`sqlite` #2 → #1, `electron documentation` miss → #1,
`postgresql select distinct` #3 → #1, `sqlite fts5 match` #5 → #1. Nothing
regressed; `rust programming language` still misses its Wikipedia label both
before and after (the pin changed which wrong answer is first). Details in
[XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md) §7.

### Hybrid web layer, 175 held-out queries (live instance + failure matrix)

Full report: [XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md). The live row is a self-hosted
SearXNG (upstream source, JSON enabled) answering with real engines.

| provider | hit@1 | hit@10 | zero-result | P50 | P95 | availability |
|---|---|---|---|---|---|---|
| none | 0.440 | 0.469 | 9 / 175 | 2.3 ms | — | — |
| **live SearXNG** | 0.463 | **0.714** | **0 / 175** | **143.5 ms** | **344.3 ms** | 175/175 |
| stand-in `/ok` | 0.480 | 0.789 | 0 / 175 | 44.0 ms | 44.2 ms | 175/175 |
| flaky (84 %) | 0.474 | 0.743 | 1 / 175 | 44.0 ms | 1 444 ms | 147/175 |
| 403 / anti-bot HTML / refused / 10 s slow | 0.440 | 0.469 | 9 / 175 | 1.7–2 501 ms | — | 0/175 |

Page latency is independent of the provider: **7–13 ms** with a dead, slow or
misconfigured instance, because the web block loads after the page is sent.

## 2026-12-22 — web search round (run 51832135997, commit c397fe9): 36 passed, 0 failed

The Windows job is green on the first attempt for this commit: **`Passed 36 ·
Failed 0`**, installer **20.80 MiB**, index **4 912 pages from 232 sites**
(81.4 MB packed). The 23 new search tests ran as part of step 9 (*Test the search
engine*) and passed under Windows as well.

| Check | Previous round (run 51818962423) | This round (run 51832135997) |
|---|---|---|
| Self-test | 36 passed, 0 failed | **36 passed, 0 failed** |
| Search tests (`cargo test`) | 40 | **63** |
| Pages fetched / indexed | 6 009 / 4 494 | 6 009 / 4 482 |
| Pages in the shipped index | 4 920 | **4 912** |
| Sites | 232 | 232 |
| NSIS installer | 20.78 MiB | **20.80 MiB** |
| Crawl time | 492.5 s | 541.6 s (1 219.6 MiB) |
| `real_sites` / `performance` cases | pass | **pass** |
| WebView2 runtime | 158.0.4370.61 | 158.0.4370.61 (Windows build 26100) |

Installer: `XIRO-BROWSER_0.1.0_x64-setup-r5.exe`, 21 811 525 B, sha256
`9c3512f7d1738ff7be6af73aa368fc5bc399f1f6e1f2549b0c92514d9693ef4a`
(`/home/user/downloads/`; the build log's hash prefix `9C3512F7D1738FF7` matches).

The Windows build ships with **no web provider configured** — there is no
dependable free central instance, so the default is the index-only row of the
evaluation below and the page says so in one sentence. The web layer is
exercised on Windows by pointing `--searxng` at a local instance, as in
[XIRO_SEARXNG.md](XIRO_SEARXNG.md).

## 2026-12-22 — web search round (SearXNG provider), local run

```
cd search && cargo test --release   → 63 passed, 0 failed   (23 new this round)
```

The 23 new tests, all runnable with no network:

| Area | Tests |
|---|---|
| Provider failure matrix (in-process HTTP server) | JSON parsed with engine attribution (`engines: []` merged, URL-less rows dropped), 403 when JSON is disabled, **200 + HTML anti-bot page**, limiter 429, slow instance → `Timeout` inside the budget, empty set → `Empty`, refused connection → `Failed` not a panic |
| Provider config | nothing configured by default, bare host gets a scheme, timeout floor of 250 ms |
| Hybrid merge | `canonical_key` agreement across `www.`/scheme/fragment/`utm_*`, real query parameters preserved, cache bounded at 128 entries, index duplicates dropped (`section_for`), pending ≠ result, no provider ≠ failure |
| Page rendering | pending block promises nothing, unconfigured says so plainly, external rows carry `web · <engine>` and the external tag, empty snippet stays empty, titles/URLs escaped, timeout explained |

### Search quality with the web layer (165 held-out queries)

Full report: [XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md). Index `/var/tmp/full/index.db`
(5 028 docs / 231 sites), stand-in instance from `tools/mock_searxng.py`.

| provider state | hit@1 | hit@10 | zero-result | p50 | p95 |
|---|---|---|---|---|---|
| not configured | 0.430 | 0.461 | 9 / 165 | — | — |
| answering | 0.473 | **0.782** | 0 / 165 | 44 ms | 44 ms |
| flaky (83 % success) | 0.467 | 0.721 | 1 / 165 | 44 ms | 1 444 ms |
| 403 / anti-bot HTML / refused / 10 s slow | 0.430 | 0.461 | 9 / 165 | 2–2 501 ms | — |

Page latency is independent of the provider: **7–13 ms** with a dead, slow or
misconfigured instance, because the web block loads after the page is sent.

## 2026-12-22 — navigational search round (run 51816618610, commit 970b61a): 36 passed, 0 failed

The Windows job is green on the first attempt for this commit: **`Passed 36 ·
Failed 0 · Skipped 0`**, installer **20.78 MiB**, index **4 920 pages from 232
sites** (81.4 MB packed), crawl 492.5 s inside the build.

| Check | Previous round (run 51792878513) | This round (run 51816618610) |
|---|---|---|
| Self-test | 36 passed, 0 failed | **36 passed, 0 failed** |
| Pages fetched / indexed | 6 008 / 4 491 | 6 009 / 4 494 |
| Pages in the shipped index | 4 912 | **4 920** |
| Sites | 230 | 232 |
| NSIS installer | 20.7 MB | **20.78 MiB** |
| `real_sites` case | pass | **pass** |
| `performance` case | pass | **pass** (`idleCpu 0.00`, 5 tabs 206 MB, `ipcMean 1.19 ms`) |

### Search engine, local

```
cd search && cargo test --release   → 40 passed, 0 failed   (13 new this round)
cargo test -p xiro-core             → 108 passed, 0 failed
npm run typecheck                   → clean
npm run build                       → built in 475 ms
```

The 13 new tests cover the registry (table parses, brands resolve, domains and
`open` prefixes resolve, misspellings resolve while rubbish does not, a site
covers its own sub-domains) and the intent test (bare brands, the forms people
type, questions that must stay informational, unknown domains, and the recorded
match type). Three more in `search.rs` assert the pinned card, the dropped
mention-pages and that questions keep the old ranking.

### Search quality, before and after

Same index, same machine, same harness; the "before" binary is commit `8bca328`
built from a clean worktree.

| Set | Cases | Hit@1 | Hit@5 | MRR@10 | Empty result pages |
|---|---|---|---|---|---|
| `navigational.tsv` before | 186 | 0.290 | 0.306 | 0.300 | 22 |
| `navigational.tsv` after | 186 | **1.000** | **1.000** | **1.000** | **0** |
| `queries.tsv` before → after | 39 | 0.513 → 0.513 | 0.795 → 0.795 | 0.637 → 0.637 | 0 → 0 |
| `coverage.tsv` before → after | 120 | 0.467 → 0.467 | 0.642 → 0.642 | 0.539 → 0.539 | 0 → 0 |

Rendered results were checked in a real browser, not only in the harness: the
results page served by `xiro-search serve` over the shipped index was captured
with Chromium for `youtube` and `github`, before and after, in
`docs/screenshots/` and reproduced in
[XIRO_NAVIGATIONAL.md](XIRO_NAVIGATIONAL.md). Before the change `youtube`
returned four W3C accessibility pages and an empty page for several other
brands; after it, the official site is the first result with an "official site"
badge and the indexed pages of that same site below it.

### Not verified

- The address bar's behaviour when a page is opened from the card: CI exercises
  the search service and the browser separately, and no automated case drives a
  click from the results page into a new tab.
- A registry answer on a machine with no network: the card is local, but the
  favicon request is not, so the icon falls back to a letter tile.

## 2026-12-22 — coverage round (run 51790806629, commit d2acde5): 36 passed, 0 failed · index 4 912 pages from 230 sites

The Windows job for this round is green on the first attempt:

`## XIRO self-test (all)` → **`Passed 36 · Failed 0 · Skipped 0`** on GitHub
Windows (4 vCPU, 16 378 MB, WebView2 158.0.4370.61, Windows build 26100).

The build now crawls five seed lists and takes URLs from each host's advertised
sitemaps. From the CI build log:

```
643 seed(s) from search/seeds.txt to seeds5.txt
crawling 631 seed(s): max 6000 pages, 25 per host, 60 ms delay, depth 2,
                     40 sitemap page(s) per host
fetched 6008 pages, indexed 4491, refreshed 0, near-duplicates 926, noindex 91,
robots-blocked 110, errors 275, non-HTML 239, 1231.7 MiB in 571.3s
documents        4912
sites            230
words indexed    6412447
compacted ... (87.4 MB to 85.3 MB)
Crawled and packed 4912 pages (81.4 MB) as src-tauri\bin\xiro-search-index.db
```

| Check | Previous round (run 51778036914) | This round (run 51790806629) |
|---|---|---|
| Self-test | 36 passed, 0 failed | **36 passed, 0 failed** |
| Pages in the shipped index | 3 689 | **4 912** |
| Sites they came from | 258 | 230 |
| Words indexed | — | 6 412 447 |
| Packed index | 62.8 MB | **81.4 MB** (85.3 MB before packing) |
| Crawl time inside the build | ~5 min | **9 min 31 s** |
| NSIS installer | 17.1 MB | **20.7 MB** |
| Browser exe | 13.4 MB | 13.5 MB |
| Search exe | 6.0 MB | 6.0 MB |

Two honest notes:

* The CI crawl indexed **4 912** documents against the **5 028** the same code
  produced locally, from 230 sites against 231. Hosts behave differently from
  GitHub's network than from this container (throttling, geo-redirects), so the
  shipped number is the CI one and the local number is only used for the
  before/after comparison in [XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md).
* The installer grew 3.6 MB because the index grew 18.6 MB before packing; the
  compressed index accounts for most of that difference.

### Local runs for the same commit

Run before the push, on the development container:

```
cd search && cargo test --release      → 27 passed, 0 failed
cargo test -p xiro-core --release      → 108 passed, 0 failed
npm run typecheck                      → clean
npm run build                          → built in 425 ms
```

Six of the 27 search tests are new this round: robots `Sitemap:` parsing, the
trap filter (7 URLs that must be skipped, 5 that must not), `rel=canonical`
resolution, a canonical case built from a 120× repeated `▶` (the byte-boundary
panic this round fixed), and a robots pattern match on a multi-byte path.

## 2026-12-25 — run #16 (commit 550d3cd): 35 passed, 0 failed · the index is 10× bigger

The request: "I want all the websites Chrome shows me." The answer this round is
not a third-party API — it is XIRO's own crawl, enlarged from ~370 pages to a few
thousand. Build and self-test both green on a real Windows runner.

`## XIRO self-test (all)` → **`Passed 35 · Failed 0 · Skipped 0`** (same 35 cases as
run #11; the search, widget, motion and page-scoping fixes are untouched).

| Check | Before (run #11) | Now (run #16) |
|---|---|---|
| Pages in the shipped index | 371 | **3,687** |
| Sites they came from | 26 | **258** |
| Shipped index | 23.6 MB | 62.6 MB |
| NSIS installer | 10.5 MB | **17.0 MB** |
| Build artifact | 25.5 MB | 46.8 MB |

The crawl also takes about five minutes of the build now (4,006 pages fetched,
283.7 s) instead of under one; 5.18 M words are indexed. From the CI log:

```
crawling 583 seed(s): max 4000 pages, 40 per host, 120 ms delay, depth 2
fetched 4006 pages, indexed 3306, refreshed 0, near-duplicates 381, noindex 61,
        robots-blocked 82, errors 255, non-HTML 10, 758.0 MiB in 283.7s
documents        3687      sites 258      words indexed 5183559
Crawled and packed 3687 pages (62.6 MB) as src-tauri\bin\xiro-search-index.db
  XIRO BROWSER_0.1.0_x64-setup.exe   17.0 MB
```

### What changed

* **Four seed lists** instead of two. `seeds3.txt` adds 209 topic seeds (cooking,
  cricket, physics, Islam, basic programming) plus science and news hosts
  (NASA, NOAA, NIH, CDC, FDA, BBC, NPR, AP, Al Jazeera, Gutenberg, arXiv).
  `seeds4.txt` adds 272 hosts harvested from the outbound links of a finished
  crawl — the sites Wikipedia, NASA, the BBC and the reference pages actually
  point at. 583 unique seeds in total.
* **`--host-caps`**: a big reference site can carry far more of the index than a
  news front page, so `en.wikipedia.org=500`, `docs.python.org=100` and friends get
  their own page allowance instead of one global `--per-host` number capping the
  whole crawl on its richest site.
* **A per-page storage budget** in `search/src/db.rs`: 3,000 characters of body,
  900 of anchor text, 400 of headings and of meta description, 40 outbound links,
  and stemmed copies kept only for the short fields. That is 17 KB a page instead
  of the 46 KB the first uncapped measurement produced — the same few thousand
  pages in 62 MB instead of 130 MB.
* `tools/build-windows.ps1` crawls 4,000 pages by default and reads all four seed
  lists.

### Measured here before the build

* Local crawl of the same seeds: **3,763 pages / 259 hosts / 5.59 M words /
  68 MB / 1 min 47 s** (`--max-pages 4000 --per-host 25`).
* Coverage spot-check on that index, 13 natural queries, all non-zero:
  `how to cook rice` 35 · `football rules` 365 · `climate change` 185 ·
  `what is inflation` 64 · `best pizza dough` 464 · `python tutorial` 54 ·
  `mars rover` 20 · `diabetes symptoms` 10 · `chess openings` 96 ·
  `electric car battery` 100 · `inflation rate pakistan` 174 ·
  `how do vaccines work` 33 · `cricket world cup` 1082.
* `cargo test` in `search/` 21 passed, `cargo test -p xiro-core` 108 passed.
* `gzip -6` of the 68 MB index is 21.8 MB, which is why a 62.6 MB index still
  produces a 17 MB installer.

### Honest limits of this round

* **It is still one machine's crawl.** 3,687 pages from 258 sites is a broad
  starter index for a browser that ships offline search; it is not the web, and no
  single-machine crawl ever will be. Pages outside the index still fall through to
  the web fallback (or the "search the web for these words" line), unchanged.
* Ranking on the popular queries is good but not perfect: `cricket world cup`
  returns 1,082 pages with a football article first, because the phrase is matched
  across too many columns. It is a ranking-weight question, not a coverage one.
* The build now spends about five minutes crawling on every release, and the
  download is 6.5 MB bigger. That is the trade the user chose.
* A crawl of this shape still cannot render JavaScript, so client-rendered pages
  stay thin.

## 2026-12-25 — run #11 (commit 739c87d): 35 passed, 0 failed

Second round of fixes from the desktop: search that reaches the whole web, widgets
placed anywhere, macOS-like motion, and a wallpaper that stopped recolouring the
browser. Build and self-test both green on a real Windows runner.

`## XIRO self-test (all)` → **`Passed 35 · Failed 0 · Skipped 0`**, including the new
free-placement case:

```
✅ a widget can be given a pixel position: saved
✅ the dropped position is kept exactly: {"h":180.0,"w":360.0,"x":640.0,"y":210.0}
✅ an impossible position is pulled back onto the page: {"h":90.0,"w":140.0,"x":0.0,"y":20.0}
```

The shipped index and its query path are unchanged and still verified:
`371 pages indexed`, `'browser' returned 10 result(s)`.

### What changed

| Report | Cause | Fix |
|---|---|---|
| "Search should show every website" | The index is one machine's crawl (371 pages); a query outside it ended on an empty page | The browser asks the index first (250 ms, localhost) and sends the same words to a public engine only when the answer is "nothing" or "cannot ask". Engine is chosen in Settings, and the fallback can be switched off. Every results page also carries a one-click "search the web for the same words" line |
| "Let me drag widgets anywhere" | Widgets were grid children of the content column | Free placement in pixels on a page-sized layer: pick a widget up by its title bar (no Customise needed), drop it anywhere, position kept. The grid is still selectable in Customise |
| "Animations like a Mac" | Feedback was 120-150 ms linear on two elements | One motion layer: decelerating curves, 110-360 ms, press feedback, 0.965 pop-in for menus, springing tabs, pages fading up, a three-beat New Tab entrance. Written with `:where()` so no component loses its own transition, and reduce-motion still stops everything |
| "Changing the look changes the whole browser" | Wallpaper, scrim and the blur/brightness overlay were `position: fixed`, so the `backdrop-filter` sat over the toolbar and tab strip | The New Tab page is its own stage (`position: relative; isolation: isolate`) and those layers are `absolute` inside it. Measured in a headless browser: the blur layer starts at the top of the page area (y = 81 px with an 81 px chrome), not at the top of the window |

### Honest limits of this round

* The web fallback hands the query to the engine the user picked; from that point the
  query is no longer private to the machine, which is the point of it. The engine
  itself (`search/`) still forwards nothing — the decision is the browser's.
* A query the index *can* answer stays on the XIRO results page. Widening it is one
  click, not automatic, so local results are never buried under a public engine's.
* Motion is CSS; there is no animation on window move/resize, which is the compositor's
  job and the next window-management round's work.

Before the build: `cargo test -p xiro-core` 108 passed, `cargo test` in `search/` 21
passed, `npm run typecheck`, `npm run build`, the probe checked against a live local
index (`rust` → 10, `how to cook rice` → 0, dead port → no answer, non-loopback base
refused), and a headless render of the new layer confirming widget positions and that
the toolbar is outside every wallpaper layer.

## 2026-12-25 — run #8 (commit 1498813): 34 passed, 0 failed

First run of the four fixes reported from an installed 0.1.0 build. Build 3m51s,
self-test 1m34s, both green on a real Windows runner (WebView2 158.0.4370.61,
Windows build 26100).

`## XIRO self-test (all)` → **`Passed 34 · Failed 0 · Skipped 0`**. The new case
reports `the content policy lets a video wallpaper play (media-src): no
violations reported`, and the settings case reports every pinned-shortcut check.

What the build now proves before it packages anything:

| Check | Result |
|---|---|
| Content policy | `media-src 'self' data: blob:` present (CI step fails if it goes missing) |
| Starter crawl | 402 pages fetched, 361 indexed, 10 near-duplicates, 13 noindex, 1 robots-blocked, 18 errors, 64.5 MiB in 41.7 s |
| Shipped index | 23.7 MB, **371 pages / 26 hosts** (previously: 100 KB, 0 pages) |
| Smoke test on the shipped index | `371 documents`, and `'browser' returned 10 result(s)` |
| Installer | `XIRO BROWSER_0.1.0_x64-setup.exe`, 10.46 MiB |

The fixes themselves:

* **Search** — the installer had been shipping the empty placeholder index because
  `search/data/` is ignored by git. The build now crawls `search/seeds.txt` and
  `search/seeds2.txt` when no real index exists and packages the result; the engine
  replaces an empty bundled index with the shipped one, so an existing install heals
  itself without touching a crawl of the user's own; and an empty answer offers the
  same query to public engines instead of a dead end.
* **Video wallpapers** — two causes. The CSP had no `media-src`, so a `data:` video was
  blocked before playback, and the wallpaper validator refused any `data:` URL longer
  than 4000 characters, so a chosen video could never be saved and the page went black
  after a restart. `media-src`/`img-src` now allow `data:` and `blob:`, the stored limit
  is 24 MB, and the self-test asks the page whether its own policy objected.
* **Widget dragging** — drag now starts from a widget's header, follows the pointer in
  pixels inside a frame callback, and snaps to the grid once, on release.
* **Pinned shortcuts** — a name and an address per tile, drawn before the suggested
  sites in the order they were added, up to twelve, with unpin.

The earlier run in this round (#7, commit 54ae8a4) failed the build on one type error in
the new self-test case (`h.chrome` returns a `Result`, not an `Option`); it is fixed in
1498813. The crawl and index packing had already worked in run #7, which is how the
25.5 MB index was measured before the case broke the build.

## 2026-12-25 — run #5 (commit f597d30): 31 passed, 2 failed

The 403 filter added in a65ef67 compiled and ran, but the IPC case still failed. The
reason is in the case itself: it issues `fetch(url, {mode: 'no-cors'})`, and a
`no-cors` fetch resolves for *any* answer, including a 403 — so answering politely
could never satisfy it, and there is no sign the request ever reached our filter.
Fixed in two layers:

* an injected script refuses `fetch`, `XMLHttpRequest`, `sendBeacon` and `WebSocket`
  to `ipc.localhost` / `tauri.localhost`, which is the layer a page can read from and
  the layer the case measures;
* the network filter stays, so requests without script (`<img>`, forms) are answered
  403 as well.

Both mechanisms log when they act, so the next run's `xiro.log` says which fired.

The second failure, **Profiles are separate → "and removes a new cookie"**, is a real
off-by-one: "clear the last hour" passed the current instant as the end of the range,
and WebView2 compares whole seconds, so a cookie written in that same second survived.
The range now rounds up by one second, and the self-test waits for the jar to settle
instead of reading once.

## 2026-12-25 — the browser's own self-test ran on Windows (run #4, commit 5e69131)

`xiro-browser.exe --self-test all` executed inside the Windows runner: **32 of 33
cases passed**, 0 skipped. The runner reported WebView2 158.0.4370.61, Windows build
26100 and 16 GB of RAM. Release build, real windows, real WebView2.

Passing cases include: independent WebView2 instances in one window, different sites
in different renderer processes, tab state preserved on switching, per-tab history,
shared cookies in normal tabs, blocked popups without a gesture, keyboard shortcuts
with page focus, the toolbar driving the engine end to end, private-window isolation,
bookmarks, history and suggestions, find in page, per-site zoom, downloads, permission
prompts, HTTPS-only, settings, profiles, memory saver, resource release, a
30-second create/close loop, renderer crash recovery, browser crash recovery, and
real websites in separate tabs.

The one failure was security-relevant and is fixed in the commit after 5e69131:

| Case | Check | Result |
| --- | --- | --- |
| Web content has no IPC or host access | no Tauri objects in a page | pass |
| | web messages and host objects disabled | pass |
| | **the app's IPC protocol is unreachable** | **fail** — `http://ipc.localhost` answered a page's `fetch` |

Pages and the app share one WebView2 environment, so Tauri's IPC host was reachable
from content. Every content WebView now filters `http://ipc.localhost/*` and
`http://tauri.localhost/*` and answers 403 before the request leaves the page
(`engine/view.rs::block_internal_origins`). The same self-test case is what proves it.

## 2026-12-24 — Windows build succeeded (run #3, commit a09277d)

| Step | Result |
| --- | --- |
| Core tests, search tests, type check on windows-latest | passed |
| `cargo build` of `src-tauri` on Windows | **passed** (first time ever) |
| NSIS installer built by `tauri build` | **passed** |
| `verify-windows.ps1 -SearchSmoke` (starts `xiro-search.exe`, asks `/api/stats`) | passed |
| Self-test job | failed, exit code 1 — cases unknown until the report is read |

What this does **not** show: that the browser installs, opens, draws, navigates or
handles cookies on a real desktop. Nobody has run it there yet.

## 2026-12-24 — first two Windows runs

| | Run #1 (358bfbc) | Run #2 (5e94962) |
| --- | --- | --- |
| Core tests on Windows | passed | passed |
| Search tests on Windows | passed | passed |
| Interface type check | passed | passed |
| Browser build | failed after 18 min | failed after 2 min 16 s — 6 compiler errors, all fixed |

The six errors are listed in [CI_AUDIT.md](CI_AUDIT.md). They are the first real
compiler feedback the engine has ever had; the browser still has not been built.

## 2026-12-24 — pipeline audit (no Windows run)

Nothing in this round was executed on Windows. What was run:

| Check | Result |
| --- | --- |
| `cargo test -p xiro-core` | 100 passed |
| `cargo test --manifest-path search/Cargo.toml` | 21 passed |
| `cargo clippy -p xiro-core --all-targets` | no warnings |
| `npx tsc --noEmit`, `npx vite build` | clean, 365 kB |
| PowerShell scripts (parse + emulated full run) | pass, including the failure path |
| `xiro-search serve` smoke test (real binary, Linux) | `/api/stats` answered in 0.3 s |
| `tauri.conf.json` against the v2 schema | valid |

The results below are from earlier rounds; read the header of each section for what
produced them. Wine is not Windows.

# XIRO Browser: test results

**These are Wine results, not Windows results.** WebView2 exists only for
Windows; the tests ran it under Wine with the changes listed in
[tools/wine/README.md](../tools/wine/README.md). Run the
[Windows test procedure](WINDOWS_TEST_PROCEDURE.md) before relying on them.

Date: December 2026. Browser source: commit `fb6d020`; XIRO Search: commit `4d16009`. Binaries, cross-compiled with
cargo-xwin and Rust 1.100.1:

| File | SHA-256 |
|---|---|
| `artifacts/xiro-browser.exe` | `c6abdbd9fa0c5b03674a82377d2b280f30aa9dede35d84e0505aae8836fb8fc6` |
| `artifacts/XIRO BROWSER_0.1.0_x64-setup.exe` | `8642a838895e90479938bd77bc42f8307ddde851d5330061f6d0132ccf84a6cd` |

Host: Debian 13, Wine 10.0, 2 logical processors, 2 GB RAM, virtual display at
100 % scale. WebView2 Runtime 135.0.3179.98, without the Chromium sandbox or GPU.

## Summary

| Check | Result |
|---|---|
| In-app self-test of the shipped exe (33 cases, 240 checks, 30 create/close cycles) | **33 passed, 0 failed, 0 skipped** |
| Restart test (tabs and profile data) | **2 passed, 0 failed** |
| `xiro-core` unit tests | **57 passed** |
| Clippy, `-D warnings`, Windows MSVC target and core | **clean** |
| Installer: silent install, start, silent uninstall | **worked**; user data kept |

## Self-test cases (all passed)

- **Engine:** start-up; independent WebViews; separate renderer per site; tab
  switching keeps page state; per-tab history; shared cookies and storage;
  redirects, errors, reload and stop.
- **Security:** no access to local files or app origins; no IPC or host objects
  for pages; user-gesture popups open as tabs, others are blocked; HTTPS-only
  mode.
- **Features:** keyboard shortcuts inside a page; interface drives the engine;
  XIRO pages in tab history; duplicate, pin, mute, groups, closed tabs, moving
  tabs; private windows; bookmarks; history and suggestions; find; per-site zoom;
  downloads, including pause and resume; permission prompts; settings; separate profiles and clearing their
  data; memory saver.
- **Robustness:** closing a tab releases it; no leak over 30 create/close cycles;
  renderer and browser-process crash recovery.
- **Real websites:** `example.com` and `wikipedia.org` loaded.

The self-test does **not** cover full screen, printing, bookmark import/export or
the light/dark backgrounds; those were only checked by hand.

## Checked by hand (mouse and keyboard input)

Address bar selects all on click and is focused in new windows; tab close button
and drag to reorder; `target=_blank` link; find bar with its arrows; downloads
popup and page; bookmarks, history and settings pages; light and dark themes;
suggestions popup; zoom message; `F11` and page-requested full screen, then
`Escape`; `Ctrl+P` preview with "Save as PDF"; `Ctrl+D`; bookmark delete, HTML
export and import; clear browsing data; certificate error ("Not secure");
unreachable host; shortcuts after cancelling a file dialog; all processes exit
after the last window closes. Many of these were done on builds from before the
last fixes. The context menu and a website's own 404 page were never checked by
hand, so they are not claimed here.


## XIRO Search (own engine)

These ran in the **Linux build sandbox** (2 vCPU, 2 GB RAM) against the engine in
`search/`; they are not Wine or Windows results, because the engine is a plain
Rust program that does not need WebView2.

| Check | Result |
|---|---|
| `cargo test` in `search/` | **21 passed, 0 failed** |
| `cargo test -p xiro-core` | **60 passed, 0 failed** (3 new: default engine, moved address, address-bar resolution) |
| `tsc --noEmit` and `vite build` of the UI | clean |
| Crawl of the seed lists (two passes, 26 hosts) | 854 pages, 1,573,736 words, 113,341 links; robots.txt obeyed; 17 near-duplicates dropped |
| Ranking evaluation, 39 labelled queries (`eval/queries.tsv`) | hit@1 0.744 · hit@3 0.846 · hit@10 0.949 · MRR@10 0.812 · nDCG@10 0.882 · 0 zero-result queries; 2 misses are pages that are not in the index |
| Query latency | 15–25 ms mean (`bench` 60 queries, `eval` over the labelled set) |
| Pages and API | homepage, results, image/video/news filters, pagination, spelling correction, suggestions, related searches and the favicon proxy all verified through the running service; screenshots in `docs/screenshots/search-*.png` |
| Politeneess/robots | per-agent groups, wildcards, `Allow` overrides and `Crawl-delay` covered by unit tests; a real crawl honoured them |

What is **not** tested: the engine on Windows, a crawl at a scale where SQLite
stops being the right store, and any site that needs JavaScript to render.

## Defects found by hand and fixed in the last round

| Symptom | Cause and fix | On Windows too? (inference) |
|---|---|---|
| "Clear data" left cookies and cache in place when no page of the profile was open | A temporary WebView was closed before clearing finished | Likely |
| A page that failed to load still showed a padlock | The previous page's status was kept | Likely |
| Window title did not follow the tab | It was never set | Yes |
| Shortcuts stopped working after a file dialog or `Alt+Tab` | Keyboard focus stayed on the window; it is now passed on | Likely |
| A strip along the top of full-screen pages | Tauri's resize strip; the window is now not resizable while full screen | Likely |
| Loading tabs showed dark in the light theme | Background colours did not follow the theme | Likely |
| Toolbar went blank after selecting a tab that had not loaded | Caused by the new window title; the window is now repainted after it | Probably not |

The self-test now checks the clear-data, padlock, title and focus fixes.

## Not verified

- **Anything on real Windows.**
- Host handle, GDI and USER object leaks: Wine does not report them.
- The Chromium sandbox, GPU compositing, display scaling other than 100 %,
  multiple monitors, minimise/maximise/resize.
- Camera, microphone and location with real devices; sign-in popups and file
  uploads on real sites; printing to a printer; developer tools.
- Dragging a tab out into a new window.
- The installer downloading the WebView2 Runtime; the missing-runtime message.
- SmartScreen: with it on, an `.exe` download never finished under Wine.

## Round of 2026-12-24 (New Tab page, widgets, import, search supervisor)

These were run in the build sandbox (Debian, Rust 1.100.1). They are **not** Windows
results, and the browser binary itself was not rebuilt (see `KNOWN_ISSUES.md`).

| Check | Command | Result |
| --- | --- | --- |
| Core unit tests | `cargo test -p xiro-core` | 98 passed, 0 failed (60 before this round) |
| Core lints | `cargo clippy -p xiro-core --all-targets` | 0 warnings |
| Search engine tests | `cargo test` in `search/` | 21 passed, engine untouched |
| UI types | `npx tsc -p tsconfig.json --noEmit` | clean |
| UI bundle | `npx vite build` | clean, 357.6 kB JS |
| Windows target, core | `cargo xwin build -p xiro-core --release --target x86_64-pc-windows-msvc` | succeeded in 1 m 22 s |
| Windows target, browser | `cargo xwin check -p xiro-browser --target x86_64-pc-windows-msvc` | **failed** — `windows` crate compile killed at 2 GB |
| Engine files parse | `rustfmt --emit stdout` | `mod.rs`, `commands.rs`, `sysinfo.rs`, `search_service.rs`, `import_host.rs` all parse |

The 38 new tests cover: the New Tab configuration (validation, clamping, presets,
widget options, serde round-trip, settings patch), the system-statistics arithmetic,
the search-service address rules, and the importer (detection, bookmark trees,
history order and timestamps, `v10` AES-256-GCM decryption with a real key, refusal
with a wrong key, `v20` counting, Firefox plaintext cookies, NSS passwords, partial
and repeated imports, apply-to-store, and the wording of the report).

**Not tested here:** anything that needs Windows — window buttons, dragging,
resizing, CPU/RAM/battery readings, the search-service process supervision,
DPAPI unwrapping, and reading real Chrome/Edge/Brave profiles.

## 2026-12-22 — coverage round: the local runs behind the numbers above

This round expands what XIRO Search crawls. Everything below was run locally in
the development container; the Windows CI job for this commit is recorded in the
section above it once it completes.

### Search engine tests

```
cd search && cargo test --release
test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

Six of those are new this round: robots `Sitemap:` parsing, the trap filter
(7 URLs that must be skipped, 5 that must not), `rel=canonical` resolution, a
`rel=canonical` case built from a 120× repeated `▶` (the byte-boundary panic this
round fixed), and a robots pattern match on a multi-byte path.

### Crawl

| Measurement | Value |
|---|---|
| Pages fetched | 6 012 |
| Pages indexed | 4 598 |
| Near-duplicates dropped | 986 |
| `noindex` respected | 61 |
| `robots.txt` blocked | 127 |
| Fetch errors | 227 |
| Non-HTML responses | 132 |
| Downloads | 1 185.6 MiB in 294 s, plus a 159 s sitemap pass |
| Documents in the index | 5 028 across 231 sites, 7.03 M words, 88.7 MB |

### Evaluation

| Query set | Cases | Zero-result | Hit@1 | Hit@5 | Hit@10 | MRR | nDCG |
|---|---|---|---|---|---|---|---|
| `coverage.tsv` (new, 120 queries, 10 categories) | 120 | 0 | 0.450 | 0.642 | 0.675 | 0.527 | 0.606 |
| `queries.tsv` (39 queries, older set) | 39 | 0 | 0.462 | 0.769 | 0.769 | 0.598 | 0.731 |

The same 120-query file on a "before" index built from the previous four seed
lists with sitemap discovery off: hit@1 0.250, hit@5 0.317, hit@10 0.342. The
comparison, the per-category table, the domain-by-domain results and the two
ranking rules that were measured and reverted are in
[XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md).

### Not tested locally

- The Windows build, the installer and the browser self-test: this container has
  2 GB of RAM and cannot compile the `windows` crate. Those come from GitHub
  Actions only, and no result is claimed for them until the job is green.
- `npr.org` and `minecraft.net` could not be reached from this network at all,
  so they are "unreachable from here", not "blocked".
