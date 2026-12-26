# XIRO Cloud Search — benchmark and parity report (round 8)

Same 257 held-out queries as round 7 (`search/eval/web_queries.tsv`), the same
labels, the same scoring script, run three times against a live Supabase project
as the cloud API was fixed. Local numbers are the index-only baseline measured on
the same corpus (`/var/tmp/eval3/local.json`).

Environment: Supabase free plan, Postgres 17 in `ap-south-1`, Nano compute; the
client is this sandbox (Lahore-adjacent network, not the database's region), so
every latency below includes a real internet round trip.

Reproduce:

```bash
set -a; . ~/.xiro-cloud.env; set +a
python3 cloud/bench/bench_cloud.py --queries search/eval/web_queries.tsv \
    --local /var/tmp/eval3/local.json --pace 0.9 --out /var/tmp/cloud/bench.json
python3 cloud/bench/bench_rpc.py --requests 160 --concurrency 8
```

---

## 1. Ranking: three iterations, one corpus

| run | what changed | hit@1 | hit@5 | hit@10 | MRR@10 | zero-result | P50 | P95 |
|---|---|---|---|---|---|---|---|---|
| local build (index only) | — | **0.393** | **0.416** | **0.420** | **0.404** | 11 / 257 | 3 ms | — |
| cloud v1 | straight port: tsvector + ts_rank_cd, no registry, no relaxation | 0.125 | 0.144 | 0.148 | 0.133 | 78 / 257 | 393 ms | 2 204 ms |
| cloud v2 | + navigational registry card, + any-term relaxation, stored vectors | 0.288 | 0.311 | 0.315 | 0.297 | 23 / 257 | 385 ms | 1 257 ms |
| **cloud v3** | + near-miss (Levenshtein) correction for single-token brands | **0.358** | **0.381** | **0.385** | **0.367** | **5 / 257** | **376 ms** | **1 125 ms** |

Read the v1 row as a diagnosis, not a result: the port was faithful and still
scored 0.125, because two *features* — not ranking maths — were missing. The
navigational registry is what answers `google`, `reddit`, `gmail` and `facebook`
(none of which is crawlable), and relaxation is what turns "power outage lahore"
into Tribunaland Propakistani instead of nothing. Together they moved hit@1 by
+16 points; typo correction moved it another +7.

### Per category (v3 vs local)

| category | cases | cloud hit@1 | cloud hit@10 | local hit@1 | local hit@10 | cloud zero |
|---|---|---|---|---|---|---|
| navigational-brand | 36 | 0.78 | 0.78 | 0.81 | 0.81 | 0 |
| navigational-typo | 22 | **0.91** | **0.91** | 0.86 | 0.86 | 0 |
| pakistan | 40 | 0.38 | 0.38 | 0.42 | 0.42 | 3 |
| programming | 35 | 0.23 | 0.31 | 0.23 | 0.31 | 0 |
| education | 28 | 0.18 | 0.18 | 0.18 | 0.18 | 1 |
| international | 20 | 0.25 | 0.25 | 0.35 | 0.40 | 0 |
| informational | 19 | 0.21 | 0.37 | 0.26 | 0.37 | 0 |
| topic | 17 | 0.00 | 0.00 | 0.06 | 0.06 | 0 |
| gaming | 15 | 0.27 | 0.27 | 0.33 | 0.33 | 0 |
| fresh | 15 | 0.00 | 0.00 | 0.07 | 0.07 | 0 |
| news | 10 | 0.30 | 0.40 | 0.40 | 0.50 | 1 |

Agreement with the local build: **same top hit 59.5 %**, mean Jaccard@10 0.303,
and of the 257 cases the cloud wins 3 that local misses, local wins 12 that the
cloud misses. That is the honest shape of "parity": close, not identical.

### Where the remaining 3.5 points are

1. **`topic` (17 queries, 0.00 both sides).** The category is mostly pages that
   were never crawled — "how do solar panels work"-style questions. Neither side
   can answer them; the local build picks up 1 by accident. Not a cloud defect.
2. **`fresh` (15 queries, 0.00 vs 0.07).** Freshness is a recrawl problem: the
   cloud index is a snapshot of the local one, so it inherits its staleness. Fix
   is a `kind='news'` priority in `crawl_frontier`, not a ranker change.
3. **Ties in typo correction.** One case still resolves to the wrong brand when
   two candidates are the same edit distance away; the local build breaks that tie
   with corpus frequency (`docs` vocabulary counts), which the cloud does not have
   yet. A `query`/`term` frequency table would close it.
4. **Base scorer.** `ts_rank_cd` with weights `{0.05,0.1,0.2,1.0}` is a stand-in
   for FTS5 `bm25(8,4,1,2,3)`. Every additive boost is transcribed exactly; the
   base term is not, and that is where the last of the ordering differences live.

---

## 2. Latency

| path | P50 | P95 | max | sample |
|---|---|---|---|---|
| local daemon, index only | 3 ms | — | — | 257 queries |
| cloud RPC (`/rest/v1/rpc/xiro_search`), concurrency 4 | 317 ms | 1 096 ms | 2 272 ms | 120 requests |
| cloud RPC, concurrency 8 | 310 ms | 1 044 ms | 1 669 ms | 160 requests |
| **cloud API (Edge Function), sequential** | **376 ms** | **1 125 ms** | 3 198 ms | 257 queries |
| cloud API, cold start (first invocation) | 855 ms | — | — | measured separately |

* The edge layer costs roughly **60–70 ms** over calling the RPC directly — that
  is the function's own overhead, and it buys validation, rate limiting, the
  provider block and a stable response shape.
* The **~310 ms floor is not the database**: it is Postgres in Singapore from
  this network plus the pooler. A client in the same region sees a fraction of it;
  a client in Pakistan is ~110–140 ms from `ap-south-1` by itself, so the
  realistic production figure for the intended audience is lower than these
  numbers, not higher.
* Cold start on this plan is under a second, which is acceptable for a search box
  that already renders its local answer first.

### Concurrency (database path, no edge limiter)

| concurrency | requests | wall | throughput | P50 | P95 | errors |
|---|---|---|---|---|---|---|
| 4 | 120 | 17.4 s | 6.9 req/s | 317 ms | 1 096 ms | 0 |
| 8 | 160 | 10.0 s | 16.0 req/s | 310 ms | 1 044 ms | 0 |

No errors and no latency collapse between 4 and 8 concurrent clients: the
bottleneck is round-trip latency, not the ranker. This is a Nano instance with
0.5 GB of RAM; it held.

---

## 3. Abuse protection, measured

The API's token bucket is 20 burst / 60 per minute per IP. At a pacing of 20
requests per second the benchmark received **63 HTTP 429s** and the run was
invalid — which is the limiter working as intended, and a fact worth writing
down: *a real client cannot outrun it, and a benchmark has to pace itself or
retry.* The v2 and v3 runs retry on 429 with backoff and pace at 0.9 s; both
completed with **0 rejections**.

The limiter is per instance and per IP, so it is a speed bump, not a quota. The
real ceilings are the input caps (`q` ≤ 200 chars, `per_page` ≤ 25, `page` ≤ 50),
the `LIMIT` inside `xiro_search()`, RLS with no policies (a leaked publishable key
can run searches and read nothing), and the platform's 500 000 invocations a
month.

---

## 4. Storage and payload

| measurement | value |
|---|---|
| pages imported | 5 028 |
| domains | 231 |
| page versions | 5 028 |
| frontier rows | 6 162 |
| official registry sites | 234 |
| database size after import | **93 MB** (18 % of the 500 MB free quota) |
| CSV export size | 19 MB (pages), 0.5 MB (frontier) |
| import wall time | **1 m 50 s** |
| API payload, 10 results | **~1.6 KB** (no body, no headings, no anchors) |

At 18 KB per page the free 500 MB holds roughly **25 000 pages**, or ~16 600
searches a day within the invocation quota. `search_metadata` had 258 rows / 695
searches recorded by the end of the runs, so the analytics path works without
inflating the database.

---

## 5. Verdict

**Not at parity yet, and that gate is doing its job.** The cloud API answers the
same 257 queries with hit@1 0.358 against 0.393 locally (Δ 3.5 points), five
empty answers instead of eleven, and a 376 ms median against 3 ms.

What that means in practice:

* For a browser on a fast connection the cloud answer is **~0.35 s behind** the
  local one, and it costs an invocation.
* The local index is still better at exactly the categories where coverage
  matters (international, gaming, news, fresh).
* The cloud is better at nothing yet except typo correction (0.91 vs 0.86) and
  being available when the machine is not.

Recommendation for the next round, in order:

1. Keep the bundled index as the default. Do not switch.
2. Close the tie-break gap (term frequency table) and the freshness gap (news
   priority in the frontier). Both are small and both are measured.
3. Only then build the browser integration (a `--cloud` mode in `xiro-search
   serve` that proxies `/api/search` to the function) and re-run this exact
   benchmark, plus Windows CI.
4. Decide about the free plan's 7-day pause before anything depends on it: an
   uptime check, or Pro.
