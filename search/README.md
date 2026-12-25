# XIRO Search

XIRO Search is the search engine that ships with XIRO Browser. It is a complete,
self-hosted engine: its own crawler, its own HTML extraction, its own SQLite
full-text index, its own ranking, its own API and its own front end. The service
itself never forwards a query to another engine and no result on its pages comes
from one: what it cannot find, it says it cannot find.

The **browser** decides what happens next, and it is the browser that keeps a
search from ending on an empty page: when the local index holds no page for a
query, the same words go to a public engine instead (DuckDuckGo by default, and
any of Google, Bing, Brave, Startpage or Ecosia can be picked in
*Settings → Search engine*). That is a browser feature, not a crawler one, and it
can be switched off there. Every results page also carries a one-click "search the
web for the same words" line, because an index built on one machine covers what
has been crawled and nothing more.

```
crawl ──► extract ──► index (SQLite FTS5) ──► rank ──► API ──► pages
                          │
                          └── link graph, host scores, vocabulary (spelling,
                              suggestions, related searches)
```

## What is here

| Path | What it does |
|---|---|
| `src/main.rs` | CLI: `serve`, `crawl`, `index`, `compact`, `stats`, `eval`, `bench` |
| `src/crawl.rs` | breadth-first frontier, robots.txt (groups, wildcards, `Crawl-delay`), per-host politeness, duplicate detection |
| `src/extract.rs` | HTML → title, description, headings, body text, links + anchor text, language, author, publish date, OG image/video, favicon, `noindex`/`nofollow` |
| `src/db.rs` | SQLite schema: `docs`, `docs_fts` (FTS5), `links`, `hosts`, `frontier`, `queries` |
| `src/text.rs` | tokenising, light stemming, stop words, highlighted snippets, SimHash near-duplicates, edit distance |
| `src/search.rs` | query parsing (`site:`, `inurl:`, `intitle:`, `type:`, `-word`, `"phrase"`), retrieval, ranking, spelling, suggestions, related searches |
| `src/server.rs` | HTTP: pages, JSON API, favicon proxy, OpenSearch description |
| `src/pages.rs` | server-rendered homepage, results page, about page (all inline CSS/JS) |
| `src/eval.rs` | ranking evaluation against a labelled query set |
| `seeds.txt`, `seeds2.txt` | the exact seed lists used for the shipped index |
| `eval/queries.tsv` | labelled queries used for the numbers in the test report |

## Running it

```sh
cargo run --release -- crawl --db data/search.db --seeds seeds.txt \
      --max-pages 500 --per-host 25 --delay-ms 700 --depth 2
cargo run --release -- serve --db data/search.db --port 8720
# then open http://127.0.0.1:8720/
```

`serve` binds `127.0.0.1` only: the index is local, and so are the queries.

`compact` folds the write-ahead log into the database file and rebuilds it, so the
index can be shipped as a single file (`cargo run --release -- compact --db
data/search.db`). The Windows build does this before packing the index.
The browser points at it through *Settings → Search engine → XIRO Search*, whose
address defaults to `http://127.0.0.1:8720`.

On Windows the data directory defaults to `%LOCALAPPDATA%\XIRO\search`
(`XIRO_SEARCH_DATA` overrides it); elsewhere `~/.local/share/xiro-search`.

## Crawling policy

* `robots.txt` is fetched once per host and obeyed, including per-agent groups,
  `*` and `$` wildcards, `Allow` overrides and `Crawl-delay`.
* The user agent is `XiroSearchBot/0.1 (+http://127.0.0.1:8720/about)`.
* One request per second per host by default (`--delay-ms`), never more than
  `--per-host` pages from a single host in one run, `--max-pages` in total.
* Pages with `<meta name="robots" content="noindex">` are not stored; `nofollow`
  is respected; non-HTML responses and files larger than 4 MB are skipped.
* There is no JavaScript execution, no login and no form submission: the crawler
  only reads public HTML.
* Nothing that is crawled or searched is uploaded anywhere. There is no telemetry
  and no upstream API key.

## Index layout

```sql
docs(id, url, host, path, title, description, body, headings, anchors, lang,
     site, author, published_at, fetched_at, kind, image, video, favicon,
     simhash, words, status)
docs_fts(title, headings, body, anchors, stems)   -- FTS5, unicode61
links(src, dst, anchor)                            -- in-link graph
hosts(host, pages, inbound, score)                 -- host authority signal
frontier(url, host, depth, state)                  -- crawl queue that survives restarts
queries(q, n, last), query_pairs(a, b, n)          -- local query log (never leaves the machine)
```

Stems are indexed alongside the original words, so "browsers" finds "browser"
without a custom FTS tokenizer. Near-duplicates are found by comparing 64-bit
SimHash fingerprints of 3-word shingles (Hamming distance ≤ 3): the crawler
counts them and keeps the first copy.

## Ranking

1. **Retrieval.** Every content word becomes `("word" OR "stem")`; all words must
   match (AND). If that leaves fewer than a page of results the query is relaxed
   to *any* word and the page says "relaxed match". `site:`, `inurl:`, `intitle:`,
   `type:` and `-word` are applied as filters.
2. **BM25** over the five fields with weights `title 8 · headings 4 · body 1 ·
   anchors 2 · stems 3`.
3. **Field and phrase boosts.** Title coverage (+8 × fraction of query words in
   the title), every word in the title (+4), exact phrase in the title (+7),
   all words in title+description (+1.5), path match (+0.8).
4. **Host authority.** `score = ln(1 + inbound links) / ln(200)` from the link
   graph, worth up to +2.
5. **Navigational intent.** A single word that starts the host name gets +5.
6. **Freshness.** Pages with a publish date get up to +2.5 decaying with a 45-day
   half-life, and `type:news` prefers dated pages.
7. **Quality penalties.** Under 60 words (−1.2), shouting titles (−0.7), very long
   titles (−0.5).
8. **Diversity.** At most three results per host on the first page, and no two
   results with the same title.

## Spelling, suggestions and related searches

* **Spelling.** A query word with no occurrences in the vocabulary (or with a
  near-zero count) is matched against vocabulary terms of the same first two
  letters within Damerau–Levenshtein distance 2, preferring common terms. A
  correction is offered when the corrected query matches more of the index, or
  when the typed word is absent from the vocabulary and the correction is not,
  and the results page never silently replaces what was typed.
* **Suggestions** blend the local query log (prefix match, most used first) with
  frequent index vocabulary. The user's own text is always first.
* **Related searches** are counted from words in the titles of the pages that
  actually match (a word must occur in at least two of them), plus earlier
  follow-up queries recorded locally. They are never invented.

## API

| Endpoint | Purpose |
|---|---|
| `GET /api/search?q=&page=&type=all\|images\|videos\|news&site=&from=&to=` | results as JSON (`total`, `elapsed_ms`, `results[]`, `related[]`, `corrected`) |
| `GET /api/suggest?q=` | up to 8 suggestions |
| `GET /api/stats` | documents, sites, words, links, articles, vocabulary, last crawl |
| `GET /search?q=` | the HTML results page |
| `GET /about` | coverage, crawl policy, pages per host |
| `GET /favicon?u=<url>` | cached favicon proxy, letter-avatar fallback |
| `GET /opensearch.xml`, `/robots.txt`, `/healthz` | engine description, crawl rules, readiness |

`Content-Type: application/json`, `Access-Control-Allow-Origin: *` on the API so
the browser's own pages (new tab, settings) can use it.

## Tests

```sh
cargo test                 # 21 unit tests: robots rules, extraction, ranking,
                           # stemming, spelling, dedup, suggestions, dates
cargo run --release -- eval --file eval/queries.tsv --json eval/results.json
cargo run --release -- bench --queries 100
```

`eval` reports hit@1/@3/@10, MRR@10, nDCG@10 and mean latency for a labelled
query set, so a ranking change can be measured instead of guessed.

## Scaling plan

The architecture is deliberately boring so it can grow:

* **Now:** one SQLite file, a few thousand documents, one process.
* **10⁶ pages:** keep SQLite but move the body text out of the FTS table
  (`content=''` + external storage), partition the crawl by host, run the
  crawler and the server as separate processes on separate machines, add an
  `robots.txt` refresh cache and a sitemap-driven frontier.
* **10⁸ pages and beyond:** shard the index by document id across machines
  (the query path already speaks "match, score, merge"), move to a proper
  inverted-index store (Tantivy/Lucene family or a columnar index), stream the
  link graph into a batch PageRank job instead of the per-crawl `ln(1+inbound)`
  approximation, and cache the top queries at the edge.

Nothing in the query path assumes a single machine: candidates come back as
`(doc id, score)` and the merge step is a sort.

## Known limitations (measured, not estimated)

* Coverage is small on purpose: see *Coverage* below and `docs/XIRO_SEARCH.md`
  in the browser repository for the exact numbers and the seed list.
* No JavaScript rendering, so pages whose text is client-rendered contribute
  little or nothing.
* No sitemap ingestion, no incremental re-crawl scheduling, no per-language
  index shards.
* Images/videos/news tabs filter on metadata the crawler actually extracted
  (OG image/video, publish date); they cannot invent thumbnails a page does not
  declare.
* Spelling correction works on single words only.
* The favicon proxy caches in memory (2 000 entries) and is lost on restart.
