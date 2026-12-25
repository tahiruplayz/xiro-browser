# XIRO Search: the browser's own search engine

XIRO Browser no longer sends your searches to someone else's engine by default.
The address bar, the New Tab page and the search settings all point at **XIRO
Search**, a self-hosted engine that lives in this repository under
[`search/`](../search/README.md): crawler, extractor, SQLite FTS5 index, ranking,
JSON API and front end.

Nothing about it is a façade. There is no upstream search API, no API key and no
redirect: `xiro-search` answers from a database of pages it fetched itself. When
the index has nothing to show, the results page says so rather than falling back
to another engine.

## What the shipped index contains

Built by the crawler in this repository with `search/seeds.txt` and
`search/seeds2.txt` (the seed lists are committed):

| Measure | Value |
|---|---|
| Pages indexed | **854** |
| Sites | **26** |
| Words indexed | **1,573,736** |
| Links mapped (in-link graph) | **113,341** |
| Pages with a publish date (article/news) | **110** |
| Vocabulary (distinct indexed terms) | **58,523** |
| Second crawl pass | 488 pages fetched, 321 new, 113 refreshed, 17 near-duplicates dropped, 2 `noindex` skipped, 6 blocked by robots.txt, 79 HTTP errors, 96.4 MiB downloaded in 682 s |

Sites in the index include `en.wikipedia.org`, `developer.mozilla.org`,
`doc.rust-lang.org`, `docs.python.org`, `go.dev`, `nodejs.org`, `react.dev`,
`sqlite.org`, `www.postgresql.org`, `kubernetes.io`, `vite.dev`, `git-scm.com`,
`www.kernel.org`, `www.gnu.org`, `httpd.apache.org`, `science.nasa.gov`,
`web.dev`, `developer.chrome.com`, `blog.rust-lang.org`, `www.electronjs.org`,
`redis.io`, `www.typescriptlang.org`, `www.w3.org`, `tauri.app`,
`www.rust-lang.org` and `www.python.org`. The About page of the running service
lists the exact page count per host.

This is a **small, focused index**, not a copy of the web: it is the evidence that
the engine works end to end, and the seed lists show exactly how to grow it.

## How it fits into the browser

| Place | Behaviour |
|---|---|
| Address bar | Typing words resolves to `http://127.0.0.1:8720/search?q=…`. Typing a real address still opens the site (checked in `xiro-core` tests). |
| New Tab | Search box uses the XIRO engine; a live suggestion list comes from `/api/suggest`, and a status line shows the real number of indexed pages. If the service is not running the New Tab says so and typing still works. |
| Settings → Search engine | "XIRO Search (built in)" is the default entry, with the service address (default `http://127.0.0.1:8720`), a live *online / offline* check and the indexed page count. |
| Brave / Google / Bing / DuckDuckGo / Startpage / Ecosia | Still available, but only if you choose one explicitly. |

The browser only uses `http://127.0.0.1:*` for this (added to the app's CSP
`connect-src`); the service itself binds loopback only.

## Running the service

```sh
cd search
cargo run --release -- serve --db data/search.db --port 8720
```

On Windows, run `xiro-search.exe serve` next to the browser; the data directory
defaults to `%LOCALAPPDATA%\XIRO\search`. Rebuild or extend the index with:

```sh
xiro-search crawl --seeds seeds.txt --max-pages 2500 --per-host 30 --delay-ms 500
xiro-search stats
xiro-search eval --file eval/queries.tsv
```

### Sizing the shipped index

The build crawls on every release, so the index has a budget rather than a target:

| Lever | Value | Why |
|---|---|---|
| `--max-pages` | 2400 | a topology-friendly ceiling; the frontier usually runs dry first |
| `--per-host` | 40 | the default allowance for one site in one crawl |
| `--host-caps` | e.g. `en.wikipedia.org=500,docs.python.org=100` | big reference sites get their own ceiling instead of starving the crawl on one global number |
| `--depth` | 2 | depth 3 triples the crawl time for pages the index does not need |
| `--delay-ms` | 120 | per host, so the whole crawl stays polite while many hosts run in parallel |

Storage is capped per page in `search/src/db.rs`: 3,000 characters of body text,
900 of anchor text, 400 of headings and of meta description, 40 outbound links.
Page text is stored twice (the row and the FTS5 table) and stemmed copies are kept
only for the short fields, so a page costs about 18 KB instead of 46 KB. That is
what makes a few thousand pages fit in a ~68 MB database that compresses to ~22 MB
in the installer.

The seed lists are four files: `seeds.txt` and `seeds2.txt` (the original rounds),
`seeds3.txt` (topic seeds — cooking, cricket, physics, Islam, programming — plus
science and news hosts) and `seeds4.txt` (hosts harvested from the outbound links of
a finished crawl). The last list is regenerable: take `links.dst` from any index,
keep the most-linked hosts, drop social/aggregator domains, and write them with an
explicit `https://` scheme — the crawler only accepts absolute URLs.

## What was tested

All of this ran in the Linux build sandbox (2 vCPU, 2 GB RAM), not on Windows.

| Check | Result |
|---|---|
| Unit tests (`cargo test` in `search/`) | **21 passed** — robots.txt groups/wildcards/crawl-delay, URL normalisation, date parsing, tokenising/stemming, snippets, SimHash duplicates, query operators, ranking, plural stemming, spelling correction, suggestions |
| Unit tests (`cargo test -p xiro-core`) | **108 passed** |
| Ranking evaluation, 39 labelled queries | hit@1 **0.744**, hit@3 **0.846**, hit@10 **0.949**, MRR@10 **0.812**, nDCG@10 **0.882**, 0 zero-result queries |
| Query latency (warm, this machine) | mean **15–25 ms** per search (`bench`, 60 queries; `eval` mean over the labelled set) |
| API | `/api/search`, `/api/suggest`, `/api/stats`, `/search`, `/about`, `/favicon`, `/opensearch.xml`, `/robots.txt`, `/healthz` all return live data |
| Pages | homepage, results, images/videos/news filters, pagination (24 pages for "browser"), spelling ("Did you mean…"), related searches, suggestion dropdown, favicon proxy — captured in `docs/screenshots/search-*.png` |
| Crawling | real HTTP crawl in CI: 4,006 pages fetched, **3,687 indexed from 258 hosts**, 381 near-duplicates dropped, 61 noindex, 82 robots-blocked, 255 errors, 758 MiB in 284 s |
| Browser integration | `xiro-core` tests for engine selection, URL building and moved service address; New Tab and Settings type-check and build (`tsc --noEmit`, `vite build`) |

Two of the 39 labelled queries miss because the pages they expect are not in the
index (`gnu.org/philosophy/free-sw.html` and the Bash manual), not because
ranking failed: the crawler never reached them. The full per-query output is in
`search/eval/results.json`.

## Limits (honest list)

- Coverage is 5,028 pages from 231 sites (the build crawls five seed lists and
  takes URLs from each host's advertised sitemaps). It is not a web index, and it
  never will be from one machine; it is a working engine with an index big enough
  for ordinary lookups. [XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md) lists
  exactly which domains came back and which were blocked.
- Navigational queries (a whole query that names a site, like `youtube` or
  `github.com`) are answered from a curated registry of official addresses, not
  from the crawl; see [XIRO_NAVIGATIONAL.md](XIRO_NAVIGATIONAL.md). Anything
  longer than a site name goes through the normal ranking.
- No JavaScript rendering: pages whose text is drawn by scripts contribute little,
  and about one in three of the popular domains in the coverage brief cannot be
  crawled from a plain HTML client at all (see the coverage report).
- Images/Videos/News tabs filter on metadata the crawler really extracted
  (OG image/video, publish date, article paths). A site that declares none shows
  nothing there, and no thumbnail is invented.
- Spelling correction works on single words.
- The service is a separate process. The Windows installer does not start it for
  you yet: run `xiro-search.exe serve` (see `artifacts/`). Until then the New Tab
  and the address bar report that XIRO Search is offline instead of silently
  searching with someone else.
- `Crawl-delay` is honoured and the default is one request per second per host;
  a big index therefore takes hours, by design.

## Shipping the index

A crawl that was interrupted keeps its newest pages in `search.db-wal`. Before the
index is packed into the installer, `xiro-search compact --db <path>` folds that log
into the file and rebuilds it, so the installed browser gets everything that was
crawled as one self-contained file. `tools/build-windows.ps1` does this on a copy of
the index; the browser then copies it into its writable data folder on first run.
