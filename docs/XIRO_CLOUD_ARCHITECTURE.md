# XIRO Cloud Search — architecture and migration plan (round 8)

Status: **prototype running**, not shipped. The bundled local index and the
`xiro-search serve` daemon are untouched and remain the default; nothing in this
document deletes them.

Diagram: [`docs/diagrams/xiro-cloud-architecture.svg`](diagrams/xiro-cloud-architecture.svg).

---

## 1. What exists today (HEAD fc048b1), measured

Before changing anything, the current search path, so the cloud version has
something specific to be equal to.

| piece | file | what it does |
|---|---|---|
| index | `search/src/db.rs` | SQLite: `docs` (5 028 rows, 88 MB file), `docs_fts` (FTS5, `unicode61 remove_diacritics 2`), `links` (184 117), `hosts` (231), `frontier` (6 162), `queries`, `query_pairs`, `crawl_meta` |
| tokenizer / stemmer | `search/src/text.rs` | lowercase, split on non-alphanumerics, drop 1-char letters, 119-word stoplist, suffix stripper (`ies→y`, `es`, `ing`, `ed`, `ly`, `er`, `est`, plural `s`) |
| ranker | `search/src/search.rs` | `-bm25(title 8, headings 4, body 1, anchors 2, stems 3)` plus additive boosts: title coverage ×8, phrase ×7, all-title ×4, all-in-headline ×1.5, domain score ×2, navigational ×5, path ×0.8, news freshness ×2.5, then penalties (short page, long title, shouting title) and a depth bonus |
| diversity | `search/src/search.rs` | at most 3 rows per host, no repeated titles |
| HTTP | `search/src/server.rs` | `/search`, `/api/search`, `/api/web` (progressive HTML fragment), `/api/suggest`, `/api/stats`, `/healthz` |
| external layer | `search/src/hybrid.rs`, `search/src/providers/` | SearXNG provider, cache, circuit breaker (`providers/health.rs`), `diversify()` round-robin, separate labelled block |
| crawl | `search/src/crawl.rs` | robots-aware fetcher, sitemap reader, frontier in SQLite, single process |

Two properties the migration must not lose: **local answers are the primary
source**, and **external results are labelled as external**.

Sizes that decide the cloud budget: 5 028 pages, 11.8 MB of body text, 19 MB of
CSV export, 6 162 frontier URLs, 231 domains.

---

## 2. Target architecture

```
XIRO Browser (Tauri, Windows)  ──HTTPS──▶  Edge Function  xiro-search  ──REST──▶  Postgres
        query string only                  validate · limit · rate-limit          pages, domains,
                                           one RPC, compact payload                frontier, jobs
                                                                                        ▲
Crawler worker(s), anywhere  ────────── lease / upsert ─────────────────────────────────┘
        (existing Rust binary, --cloud)
                                            XIRO gateway + SearXNG  ──▶ provider_health
```

Read path and write path are separate on purpose:

* **Read** is stateless: an Edge Function with no disk, no long work, one indexed
  query, a bounded response. It can be scaled or killed at any moment.
* **Write** is a process you control. Crawling, sitemap refreshes, provider
  probing and backfills are long-running and belong on a machine that can hold a
  TCP connection for minutes — not on a 150-second Edge Function.

### Why these decisions

| question | decision | why |
|---|---|---|
| Where does ranking live? | SQL function `xiro_search()` | one round trip per search; the ranker is data-adjacent, so no rows cross the network to be ranked |
| Does the browser touch tables? | no, ever | RLS with zero policies plus functions returning a fixed shape; a leaked publishable key gets exactly "run a search" |
| Where does stemming run? | SQL (`xiro_stem`, `xiro_terms`, `xiro_tsquery`) | ingest and query must use one implementation; a TypeScript copy would drift |
| Full text or pre-stemmed? | `body_stems` + `search_vector` | `simple` dictionary on stemmed terms keeps Urdu / Roman-Urdu / romanised Hindi working, where Postgres has no dictionary |
| How is work distributed? | `crawl_frontier` + `SELECT … FOR UPDATE SKIP LOCKED` | no broker, no coordination service; workers can be added or killed mid-fetch |
| Where do provider calls happen? | the gateway, outside Supabase | as measured in round 7, the engines are reachable from ordinary hosts and block datacenter addresses; the edge runtime is the worst place to find out |

---

## 3. Schema

Eight tables, matching the brief, plus the two that carry provider state.

| table | purpose | key columns / indexes |
|---|---|---|
| `domains` | one row per host; reputation the ranker uses | `host` unique, `pages`, `inbound`, `score`, `last_ok` |
| `pages` | one row per URL: the document and its index | `url` unique, `domain_id`, `title`, `description`, `body`, `body_stems`, `search_vector`; GIN on `search_vector`, GIN trigram on `title`, btree on `domain_id`, `kind`, `published_at` |
| `page_versions` | content history; lets change frequency be computed later | `(page_id, version)` unique, `content_hash` |
| `crawl_frontier` | the URL queue | `state` ∈ queued/leased/done/failed/skipped; **partial** index `(priority desc, next_attempt_at, id) where state='queued'` |
| `crawl_jobs` | one lease per fetch attempt | `worker`, `leased_until`, `http_status`, `bytes`, `error`; partial index on running leases |
| `sitemap_sources` | sitemap bookkeeping | `url` unique, `etag`, `last_modified`, `next_fetch_at` |
| `search_metadata` | popularity, latency, zero-result rate | `query_hash` unique (sha256), trigram index on `query_text` for suggestions |
| `provider_health` | breaker state for SearXNG | `state` ∈ closed/open/half-open, `consecutive_failures`, `retry_after`, `p50_ms`/`p95_ms` |

Deliberate choices:

* **`body` is stored but never returned.** It is needed to rebuild the index and
  to re-run a ranker change offline; it is not part of any API response.
* **`content_hash` is not unique.** The first import failed on it: mirrors and
  print views repeat a title and body under different URLs. Near-duplicates are
  a `simhash` problem, not a uniqueness constraint.
* **Nothing is `jsonb` that is queried.** The ranker reads typed columns; a JSON
  blob would move the work into every query.
* **No table has a policy.** `alter table … enable row level security` with no
  `create policy` means "nobody reads this through the API", which is exactly the
  intent. The functions are `SECURITY DEFINER` with `search_path` pinned.

Migrations live in `cloud/migrations/` and are applied in filename order:

```
0001_init.sql        extensions, 8 tables, indexes
0002_search.sql      xiro_search, xiro_match_count, xiro_suggest,
                     xiro_record_search, xiro_upsert_page, queue functions
0003_rls.sql         RLS, grants, revokes (browser vs service_role)
0004_stem.sql        xiro_stem, xiro_tokens, xiro_terms, xiro_tsquery
0005_content_hash.sql  drop the uniqueness that the import disproved
```

---

## 4. Search API

`GET /functions/v1/xiro-search?q=…&page=1&per_page=10&kind=news&web=0`

Headers: `apikey: <publishable key>` (and `authorization: Bearer <jwt>` when the
caller is signed in).

```json
{
  "query": "roblox",
  "page": 1, "per_page": 10, "pages": 2, "total": 5,
  "took_ms": 41.2, "index_took_ms": 39.8,
  "results": [
    { "title": "Roblox: Play Free Online Games", "url": "https://www.roblox.com/",
      "snippet": "Roblox is the ultimate virtual universe …", "host": "www.roblox.com",
      "kind": "web", "published_at": null, "score": 31.63, "source": "xiro-index" }
  ],
  "web": { "state": "not_configured", "took_ms": 0, "engines": [], "results": [] },
  "provider": { "name": "searxng", "state": "closed", "retry_in_ms": 0, "total_ok": 0, "total_failed": 0 }
}
```

Properties:

* **Compact**: ~1.6 KB for ten results. No `body`, no `headings`, no `anchors`,
  no `simhash`. The browser never downloads an indexed document.
* **Paginated**: `page` (≤ 50) and `per_page` (≤ 25), with `total` and `pages`
  from a window count so the client can build pagination without a second call.
* **Bounded work**: `q` ≤ 200 chars, one `xiro_search()` call, `LIMIT` applied
  inside the function before the payload is built.
* **Cacheable**: `cache-control: public, max-age=15, stale-while-revalidate=30`
  and an identical shape for identical queries, so a CDN can absorb repeats.
* **Separate sources**: `results[].source = "xiro-index"`, `web.results[].source
  = "web"`. The rule from round 6 survives the migration.
* **Degradable**: the web block is optional and budgeted at 900 ms; if the
  gateway is down the answer is the index, plus a state the UI can explain.

Protection against abuse, in order of strength: the token bucket (20 burst, 60
per minute per IP, best-effort per instance), the hard input caps, `LIMIT`
inside the function, RLS + function-only access (nothing to scan), and — the real
one — the platform invocation quota, which turns a flood into a 429 from Supabase
rather than a bill. For production, a shared limiter (Upstash/Postgres advisory)
belongs in front of the function; the in-memory one is explicitly a speed bump.

---

## 5. Crawler workers

Same binary, new mode. `xiro-search cloud-worker` loops:

```
claim  →  xiro_claim_urls(worker, 5, '2 minutes')      -- SKIP LOCKED
fetch  →  robots.txt respected, conditional GET, 1 host per second
index  →  xiro_upsert_page(...)  (stems + tsvector computed in SQL)
finish →  xiro_finish_job(job_id, ok, status, bytes, error)
```

* A worker that dies leaves a lease behind; `xiro_reap_jobs()` returns those URLs
  to the queue after the lease expires. No coordination process, no locks held
  across the fetch.
* Retries are capped at four attempts with a growing delay
  (`next_attempt_at = now() + interval × (1 + attempts)`), so a dead host does not
  spin.
* Sitemaps are their own table with `etag` / `last_modified`, so a refresh is a
  conditional request rather than a re-parse.
* Horizontally scalable: ten workers and one worker run the same code; the queue
  is the only shared state.

---

## 6. Secrets

| secret | where it lives | who can read it |
|---|---|---|
| `service_role` key | injected into Edge Functions by the platform | the function only |
| database password | operator's machine / CI secret, used by `psql` for migrations | the operator |
| `XIRO_GATEWAY_URL`, `XIRO_GATEWAY_TOKEN` | Supabase project secrets | the function only |
| publishable/anon key | ships in clients by design | everyone (it can only call the search functions) |
| query text | `search_metadata`, hashed for identity, plain for suggestions | service role |

This prototype's credentials were kept in `~/.xiro-cloud.env` (mode 600, outside
the repo) and **no secret was written into the workspace**. `.gitignore` covers
`cloud/.env*`. If this ships, the database password belongs in a password
manager, and the `psql` path is only for migrations — workers use the service key
or a dedicated role with `EXECUTE` on the five write functions and nothing else.

---

## 7. Free plan: what it really allows

Checked against Supabase's own pricing and pausing docs (2026-12-15):

| limit | free | consequence here |
|---|---|---|
| database | 500 MB, on a 2 GB disk | measured 95 MB for 5 028 pages → **≈ 25 000 pages** fit |
| egress | 5 GB + 5 GB cached | 1.6 KB per search → ~3 M searches, not the binding limit |
| Edge invocations | 500 000 / month | **≈ 16 600 searches/day** — this is the real ceiling |
| compute | Nano, 0.5 GB RAM, shared | one indexed query is fine; no analytics queries on the public path |
| projects | 2 active | enough for prod + staging |
| backups | none | schedule `pg_dump` off-platform, or accept that a bad migration is unrecoverable |
| inactivity | paused after 7 days | an uptime check every 3 days (or real traffic) is mandatory, or the API returns 503 |
| logs | 1 day | ship error logs somewhere if they matter |

Pro ($25/mo) raises the database to 8 GB (~400 000 pages), egress to 250 GB and
invocations to 2 M, and removes pausing. That is the honest step-up if this
replaces the bundled index for real users.

---

## 8. Migration plan (non-destructive)

1. **Export** — `cloud/import/export_sqlite.py` reads `index.db`, writes
   `pages.csv` (19 MB), `domains.csv`, `frontier.csv`, `crawl_meta.csv`.
2. **Import** — `cloud/import/0001_import.sql` copies into unlogged staging
   tables and does one set-based insert; stems and `search_vector` are computed
   by `xiro_terms()`. Measured: **1 m 50 s** for 5 028 pages, 231 domains,
   6 162 frontier rows, 5 028 versions.
3. **Compare** — `cloud/bench/bench_cloud.py` runs the 257 held-out queries
   through the public API and against the local build: hit@1/3/5/10, MRR@10,
   same-top-1 %, mean Jaccard@10, and which cases each side wins.
4. **Failure tests** — gateway down, project paused, empty result set, rate limit
   exceeded; the cloud answer must degrade exactly like the local one.
5. **Only then** — a build flag. The bundled index stays the default; the cloud
   layer is opt-in, and the comparison is published before anyone is asked to
   trust it.

Rollback is trivial while the local index exists: turn the flag off. That is the
whole reason for not deleting anything in this round.

---

## 9. Open questions for the next round

1. **Ranking parity is approximate.** `ts_rank_cd` is not `bm25`; the additive
   boosts are transcribed exactly, the base score is not. The comparison
   quantifies the gap — see `docs/XIRO_CLOUD_BENCH.md`.
2. **`pg_trgm` at scale.** Trigram GIN is comfortable at 5 000 pages; at 100 000+
   the index grows faster than the table. Measure before enabling it as the
   primary navigational path.
3. **`pgvector`** is not needed until there is an embedding model worth running;
   the column would double the disk cost of the corpus. Reserved for a later
   round, behind a measured win.
4. **Freshness.** The local ranker boosts news by `published_at`; the cloud needs
   a `kind='news'` recrawl schedule, which is a queue-priority decision, not a
   schema one.
5. **Pausing.** A free project that pauses breaks every client at once. Either an
   uptime monitor or Pro; there is no third option.
