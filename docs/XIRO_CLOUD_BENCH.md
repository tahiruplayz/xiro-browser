# XIRO Cloud Search — benchmark report

Status: **round 8, parity reached.** Supabase Edge Function `xiro-search` v5, applied
migrations `0001`–`0019`. Every number below was produced on 2026-12-26 against the
unchanged 257-query set in `search/eval/web_queries.tsv`, with unchanged relevance
labels, by the same harness code for both engines.

---

## 1. Headline

| run | hit@1 | hit@5 | hit@10 | MRR | zero-result | p50 | p95 |
|---|---|---|---|---|---|---|---|
| **A — local index** | .393 | .416 | .420 | .404 | 11 | 2.5 ms | 8.1 ms |
| **B — cloud v3 (before this round)** | .385 | .416 | .424 | .398 | 5 | 376 ms | 1 125 ms |
| **C — cloud, this round** | **.393** | **.420** | **.428** | **.404** | **2** | 637 ms | 1 894 ms |

C matches A on hit@1 and MRR, exceeds it on hit@5 (+.004) and hit@10 (+.008), and
returns an empty page for 2 queries instead of 11. No query that the local engine
answers is unanswered by the cloud (**local-only 0, cloud-only 2**).

Two things about this table need to be said plainly.

**The B row is not the number reported last round.** Last round's report said
.358/.381/.385. That measurement was wrong, and the error was in the harness, not in
the engine: `bench_cloud.py` split the label column on commas while
`search/src/eval.rs` splits on whitespace, so the 11 queries carrying two acceptable
URLs ("`https://www.bbc.com/news https://www.bbc.co.uk/news`") were compared against
one unmatchable string. The cloud was scored against a stricter test than the local
build was. Fixing the parser raises B to .385/.416/.424 without a single change to
the engine, and the same fix is applied to every row above. Both harnesses now use
`search/src/eval.rs`'s `without_www` rule and whitespace split, and `bench_local.py`
reproduces the Rust evaluator's .393/.416/.420/.404/11 exactly, which is the check
that the two measurements are the same measurement.

**C is slower than B**, and that is a real regression: p50 637 ms against 376 ms,
p95 1 894 ms against 1 125 ms. Section 6 explains where the time goes. It is not
hidden and it is the first item for the next round.

---

## 2. What was measured, and how

Three harnesses, one metric implementation:

| file | what it measures |
|---|---|
| `cloud/bench/bench_local.py` | the local engine over its own HTTP API (`/api/search`) |
| `cloud/bench/bench_sql.py` | a SQL ranker directly, in rank order, page by page |
| `cloud/bench/bench_cloud.py` | the deployed Edge Function end to end, paced, retry-aware |

`bench_local.py` exists because comparing a Rust evaluator's output with a Python
harness is a comparison of two programs. It calls the local server the way a client
would and scores the results with the same code as the cloud runs; it reproduces the
Rust evaluator's numbers to three decimals, so the comparison below is engine to
engine.

Rank is taken from result order — a hit counted at rank 9 was the ninth result, not
"somewhere in a 30-row dump". Labels, matcher and cut-offs are identical across all
three runs.

Runs and artefacts (not in the repository — they are machine-local):

```
/var/tmp/cloud/local_http.json                 A, 257 queries
/var/tmp/cloud/bench_v5.json                   C, end to end through the API
/var/tmp/cloud/final_next.json                 C, SQL only (isolates DB from network)
/var/tmp/cloud/final_xiro_search*.json         component ablations (§3)
/var/tmp/cloud/bench_v5.log                    progress + cold start
```

---

## 3. Component ablation

Each row is the same 257 queries, the same labels, the same matcher; only the
component named is different. "B" is the v3 pipeline as it stood before this round.

| variant | hit@1 | hit@5 | hit@10 | MRR | zero |
|---|---|---|---|---|---|
| A — local | .393 | .416 | .420 | .404 | 11 |
| B — v3 | .385 | .416 | .424 | .398 | 5 |
| B + freshness as exp(−age/45), undated = 0 | .385 | .412 | .420 | .396 | 5 |
| B + freshness + bm25 base | .397 | .420 | .420 | .406 | 5 |
| full parity set, but ts_rank_cd base | .381 | .412 | .432 | .395 | 2 |
| **C — full parity set, bm25 base** | **.393** | **.420** | **.428** | **.404** | **2** |

Readings:

* **bm25 is worth about +0.012 hit@1 on its own** (.385 → .397) and +0.008 MRR.
* **The registry/correction/relaxation work is worth the zero-result collapse**
  (5 → 2) and a large gain at hit@10 (.424 → .432 with the old base score) — but it
  *loses* hit@1 relative to bm25-alone, because the ported registry now abstains
  where v3 guessed (see §5, `reditt`).
* **The two together are the best row**: bm25 supplies the ordering quality, the
  parity work stops the confident wrong answers.
* Neither a boost weight nor a threshold was adjusted at any point to move a
  hit-rate. The one number that did move is `bm25_scale`, and §4 explains how it was
  derived — from score distributions, with no labels involved.

---

## 4. Ranking: bm25 on Postgres, and why the scale is 0.92

The local engine ranks with FTS5's `bm25(title 8, headings 4, body 1, anchors 2,
stems 3)`. Postgres has no `bm25()`; v3 used `ts_rank_cd` with weights
`{0.05,0.1,0.2,1.0}` as a stand-in. Those two disagree in ways that matter: bm25
weights a term by rarity and saturates term frequency, `ts_rank_cd` grows with
coverage and proximity and has no notion of rarity at all.

Migration `0008` builds what bm25 needs, once per rebuild (2 min 7 s for the current
corpus, run as a maintenance task, never per search):

* `page_terms(page_id, term, w_tf)` — 968 682 rows, one per unique stem per page,
  `w_tf` carrying the field weights (`title×8 + headings×4 + anchors×2 + body×3 + body×1`).
* `term_stats(term, df, idf, idf_fts5)` — document frequency, plus both the Lucene
  idf and FTS5's own `log((N−df+0.5)/(df+0.5))` so the two can be compared instead of
  argued about.
* `term_surface(term, df)` — words as spelled, for the corrector (§5.2).
* `pages.doc_tok` — unweighted token count, which is the length FTS5 normalises by.

`0009` then scores with

```
score(d,q) = Σ_t idf(t) · (w_tf·(k1+1)) / (w_tf + k1·(1 − b + b·doc_tok/avgdl))
```

k1 = 1.2, b = 0.75 — FTS5's constants — over a two-stage pipeline: the GIN index
finds matches and orders a 600-document shortlist by `ts_rank_cd` (cheap, no side
lookups), those 600 are re-scored exactly, and only then are the additive boosts
applied.

**The scale factor was the whole problem, and the first attempt at it was wrong.**
bm25 is unbounded, so it has to be put in the range the additive boosts occupy. The
first attempt multiplied raw bm25 by 3.0 ("bm25 lands around 1–9"); that drowned the
boosts and lost .030 hit@1. The second attempt calibrated against `ts_rank_cd`
(0.141); that reproduced v3's ordering and gained nothing, which makes sense in
hindsight — the local engine does not use `ts_rank_cd` anywhere, so matching its
magnitude was matching the wrong thing. The value in use is

```
scale = median(local FTS5 bm25 top-1) / median(cloud bm25 top-1)
      = 11.73 / 12.72 = 0.92
```

i.e. a unit conversion between two implementations of the same score, measured over
17 probe queries, using no relevance labels. With it, a document that the local
engine would rank first on term evidence is generally ranked first here too: same
top-1 agreement rose from 59.5 % to **62.6 %**, Jaccard@10 from .303 to **.538**.

Both idf variants (Lucene and FTS5's) were benchmarked; they produce identical
top-10 results on this corpus (.393/.420/.428), so the Lucene one stays and
`idf_fts5` remains available for inspection.

---

## 5. What actually closed the gap

### 5.1 Registry intent, ported rule for rule (`0012`)

The two engines disagreed on almost every fuzzy-match rule:

| rule | local (`search/src/registry.rs`) | cloud v3 |
|---|---|---|
| shortest fuzzy input | ≥ 5 chars | ≥ 4 chars |
| shortest alias | ≥ 5 chars | ≥ 4 chars |
| edit budget | 1, or 2 from 10 chars | 2 from 6 chars |
| metric | Damerau-OSA (transposition = 1) | plain Levenshtein |
| multi-word input | phrase head must match | rejected outright |
| two sites equally close | **abstain** | length-gap tie-break |

Damerau-OSA is implemented in SQL (`xiro_edit_osa`) because `levenshtein_less_equal`
counts a transposition as two edits, so a budget of 1 could never match `reditt` →
`reddit`. The intent gate from `search/src/intent.rs` is ported too: at most four
words, no question word, trailing " website" / " official site" stripped, `site:`
untouched, 64-character ceiling. Without it the registry answered "facebook login"
with facebook.com and pre-empted the index.

The abstention rule is kept even though it costs a benchmark point: v3's length-gap
tie-break happened to pick reddit.com over redis.io for `reditt`, and last round that
was counted as a win. It was not a rule, it was a coincidence — the same tie-break
sent other queries to the wrong site. Two sites one edit away is genuinely ambiguous,
and the local engine's answer (show results, redirect nowhere) is the defensible one.

### 5.2 Misspelling correction for ordinary words (`0013`)

`pyhton tutorial` is a conjunction of one term that exists and one that does not; a
strict tsquery on a term absent from the corpus matches nothing. Ported from
`search/src/search.rs::correct`: skip words with document frequency ≥ 3, shorter than
4 characters, or all digits; candidates from a two-character prefix bucket (never a
full scan); reject length gaps > 2, distances > 2, and exactly-2-edit candidates under
6 characters; prefer closer, then more frequent; accept only if the candidate is at
least twice as frequent as what was typed.

Distances are measured against `term_surface` (words as spelled) rather than
`term_stats` (stems). Stem-based distance is distorted: `hooks` stems to `hook`, one
edit from `hood`, and `reakt hooks` was being "corrected" to `react hood`. The
corrector now agrees with the local engine on every case in the parity suite.

Correction runs only when the strict search comes back thin — the local engine
corrects first and pays an edit-distance pass on every query, including the ones that
were already fine.

### 5.3 Freshness (`0019`, `0009`)

Local rule: `exp(−age_days/45)`, and **0.0 when there is no publication date**. v3
used a linear 30-day decay and gave an undated news page full marks, i.e. it treated
"no date" as "brand new". No date is ever invented anywhere in this code path; a page
with no `published_at` simply earns nothing. Named as `xiro_freshness()` so it can be
asserted directly rather than inferred from a result list — which is how the float4
underflow bug (exp(−large) → 1e−71 → *out of range for type real*) was found, and it
was failing whole relaxed queries, not just one score.

### 5.4 Relaxation and the registry card's tail (`0017`)

Two behaviours were missing, both visible in the local code and neither in v3:

* **Relax when thin, not only when empty.** `search.rs` relaxes when the strict set
  is smaller than a page and the query has more than one word. v3 relaxed only on an
  empty set, so `best online courses for programming` — two strict matches in the
  whole corpus — never got to the coursera page that answers it.
* **The card brings the site's own pages with it.** The local engine pins the official
  card first and *keeps* indexed pages from that site below it. Returning the card
  alone cost real hits: `bbc news` wants `bbc.com/news`, the card offers `bbc.com/`,
  and the matching page was not in the response. The card still holds rank 1 at its
  pinned score.

One parser bug found by the parity suite (`xiro_site_pages` filtered on a parameter
named `host` that was shadowed by the `r.host` column, making the filter
`r.host = r.host` and letting a geo.tv page list under a bbc.com card) is fixed and
covered by a test.

### 5.5 Crawl scheduling (`0018`)

Not a ranking change; it is the other half of gap 2 and it does not affect the
numbers above (this corpus was crawled before it existed).

The old claim was `order by priority desc` over the whole frontier: one busy news
domain could take every lease, nothing aged, and a queued URL from a quiet domain
could wait forever. `xiro_claim_urls_fair()` adds a per-host cap per batch, orders
hosts by priority × waiting time (so a quiet domain eventually outranks a busy one),
gives URL-shaped news a decaying bonus, and bounds recrawl (an already-tried URL is
retried at most daily and never ahead of a URL never fetched). `xiro_news_priority()`
returns 0 when it knows nothing — it reads a publication date if one exists and
otherwise only the URL's own shape; it never assumes a page is new.

Measured behaviour (parity suite): 10 queued URLs on one domain at priority 9 and 5
on quiet domains at priority 1 that have waited 48 h → the busy domain gets 2 leases,
four quiet domains get 1 each. Before, the busy domain took all six.

---

## 6. Latency, and the honest regression

| | p50 | p95 | max | mean | cold start |
|---|---|---|---|---|---|
| B — v3 (last round) | 376 ms | 1 125 ms | 3 198 ms | — | 855 ms |
| C — this round | 637 ms | 1 894 ms | 3 966 ms | 858 ms | 1 974 ms |
| RPC only, c4 (last round) | 317 ms | 1 096 ms | — | — | — |

The database work is the same order as before; the API adds ~60–70 ms on top of it.
What grew:

1. **A second ranker pass when the strict set is thin.** Relaxation is now the common
   path for multi-word queries (it is what the local engine does), and the relaxed
   query matches far more rows.
2. **Correction** adds an edit-distance pass for those queries (~50 ms warm).
3. **The card's tail** is a second ranked query for every navigational hit.
4. Ranker cost is superlinear in candidate count: the 600-document shortlist is
   re-scored per document, and a relaxed query has ~1 500–2 000 candidates to order.

`rate_limited_retries 0` on the full 257-query run at `--pace 0.9`: no 429s, no
retries, so none of the latencies above are retry artefacts. p50 rose during the run
(428 ms at query 50, 637 ms at 257), consistent with the free-plan instance's CPU
allowance rather than with the rate limiter.

Next round, in order of expected value per hour: trim the shortlist for relaxed
queries, cache `xiro_correct` results per term, and skip the card tail when the strict
search already filled the page.

---

## 7. Semantic differences that remain

These are not bugs to be fixed later; they are places where two engines and two
storage formats cannot be made identical. They are listed so the numbers are not read
as more than they are.

| difference | effect |
|---|---|
| Local is FTS5 over a SQLite file on the same machine; cloud is Postgres over a network. | Latency differs by two orders of magnitude; latency is not compared as a quality measure. |
| `body_stems` is a de-duplicated term list, so the cloud's `w_tf` is a field-weighted *presence*, not a raw count. | Term frequency inside a body cannot be reproduced without storing the body, which the cloud deliberately does not do (body never leaves Postgres, and is not stored twice). Saturation therefore matters less in the cloud than in FTS5. |
| Stemmers differ: Snowball via `xiro_stem()` in SQL, FTS5's `porter` in the local index. | A handful of query/document pairs match in one and not the other. Nothing in the 257-query set turned on it. |
| The local registry (`data/sites.tsv`) and `official_sites` are different tables with different alias lists. | Some navigational queries resolve in one engine and not the other for data reasons, not logic reasons. `bbc news` carries an alias in the cloud registry and not locally, which is why the card answers there and the index answers here. |
| `xiro_navigational_v2` abstains on equidistant candidates; v3 guessed. | `reditt` is a miss for C that v3 was credited for. One query, by choice. |
| Cloud keeps a 600-document shortlist before exact bm25 scoring. | A document outside the shortlist cannot be returned however good it is. With ~1 900 relaxed candidates this can in principle drop a result; no case in the 257-query set was observed to change. |

---

## 8. Tests

**`cloud/bench/parity_tests.py` — 36 assertions, all passing** (run against the
deployed database with the local server as reference):

* edit metric: transposition costs 1, bounded distance, empty string;
* freshness: undated = 0.0, just-published = 1.0, 45 days = 1/e, 15 months ≈ 0,
  future clamped;
* registry: exact alias, typed address, one-edit typo, **ambiguous typo must
  abstain**, question-word and sentence gates, phrase-head rule, unknown brand;
* correction: five corrected cases and three "leave it alone" cases, each checked
  against the local engine's own correction when the reference server is up;
* relaxation: a thin multi-word query relaxes, a single-word query never does;
* card tail: card first, index pages after it, and only from the same site;
* crawl fairness: per-host cap, waiting domains get a turn, batch size honoured.

Where the local server is not running the cross-checks are reported as **skipped**,
never as passed.

**Rust tests: not re-run in this environment.** This sandbox has rustc 1.85.1 and the
locked dependency set (`icu_normalizer 2.4.0` and friends) requires 1.88+; installing
a newer toolchain failed here (the runtime killed the download). No Rust file was
touched this round — `git status` shows changes only under `cloud/` and `docs/` — and
the local engine is byte-identical to `083f015`. The 76 tests run in CI
(`cargo test --manifest-path search/Cargo.toml`) on every push.

**Commit: the HEAD of `master` when this report was written** (`git log -1`; it sits
directly on top of `083f015`, the round-7 commit). **Not pushed, no CI run URL.** The
sandbox has no GitHub credential (`~/.git-credentials` absent, no `gh_token` in the
environment, no token in `.git/config`), and `git push` fails authentication. To
trigger CI and get the run URL:

```
cd xiro-browser
git push https://<token>@github.com/tahiruplayz/xiro-browser.git master
```

The workflow is `.github/workflows/windows-build.yml`; the `cargo test` steps are the
ones that matter here, and nothing outside `cloud/` and `docs/` changed.

Rate limiting and concurrency: the 257-query API run recorded `rate_limited_retries
0` at `--pace 0.9`; the RPC-level concurrency numbers from last round (c4: p50 317 ms
/ p95 1 096 ms, 6.9 rps; c8: p50 310 ms / p95 1 044 ms, 16.0 rps, no errors) still
describe the transport, and are not re-claimed here as a measurement of the new
ranker.

---

## 9. Storage and quota

| | before this round | now |
|---|---|---|
| database | 93 MB | **222 MB** (44 % of the 500 MB free-plan quota) |
| pages | 5 028 | 5 028 |
| `page_terms` | — | 968 682 rows, 100 MB |
| `term_stats` / `term_surface` | — | 73 758 / 34 630 rows, 7.8 MB / 2.8 MB |

The term index costs ~25 KB per page (rows + both indexes). At the measured average
that leaves room for roughly **11 000 more pages** before the quota, which is the
number that matters for the next crawl round. `xiro_rebuild_term_index()` truncates
and rebuilds both term tables, so the space is reclaimable and the migration stays
additive and reversible: dropping `page_terms`, `term_stats`, `term_surface`,
`crawl_host_state` and `xiro_settings` returns the database to its round-7 shape and
nothing else consults them except the ranker that would then need to be pointed back
at `xiro_search`.

Rebuild cost: 2 min 7 s, run with `set statement_timeout='900s'` (the project default
is 2 min and the rebuild exceeds it).

---

## 10. Verdict

Parity against the stated success criteria — *cloud matches or exceeds local
hit@1/@5/@10 on the unchanged set, no significant category regression, no fabricated
improvements, local search untouched*:

* hit@1 **.393 = .393** (equal), hit@5 **.420 vs .416**, hit@10 **.428 vs .420**;
* per category (hit@1 / hit@10, local → cloud):
  education .18/.18 → .18/.18; fresh .07/.07 → .00/.07; gaming .33/.33 → .33/.33;
  informational .26/.37 → .32/.37; international .35/.40 → .35/.40; brand .81/.81 →
  .81/.81; typo .86/.86 → .86/.86; news .40/.50 → .40/.50; pakistan .42/.42 →
  .42/.42; programming .23/.31 → .26/.34; topic .06/.06 → .00/.12;
* one query of one category moves down at hit@1 (fresh, 1 → 0) and one moves down in
  topic (1 → 0) while topic gains at hit@10; both are single-query moves in
  categories of 15–17 queries, and no category loses at hit@10;
* no weight, threshold or label was touched to produce any of it;
* the local engine is unchanged and remains the default; **browser cloud-mode
  integration was not started**, per instruction.

**Not done, and not claimed:** the crawl-fairness work is deployed and tested but the
corpus has not been recrawled, so it has no effect on any number in this report. The
latency regression is real (§6). And `reditt` is now a miss by design, on the same
reasoning that says a search engine should not redirect an ambiguous typo
(§5.1).

---

## 11. Round 9 — finalisation: browser integration and a latency attempt that failed

### 11.1 Browser integration (what changed in the app)

Cloud search is now a mode of the browser, not a separate prototype:

* `Settings → Search → XIRO Cloud Search` — backend (`automatic` / `cloud only` /
  `local only`), cloud endpoint, a **Test connection** button that performs a real
  search (an expired key or a 500 shows up as a failure, a ping would not), the
  fallback switch, and the local-service autostart switch. Every control writes
  through the existing settings patch path; none of them are decorative.
* `xiro://search?q=…` — XIRO's own results page (`src/pages/Search.tsx`), rendered
  by the trusted chrome WebView in the existing black/red language. It shows which
  engine answered (`XIRO Cloud` or `Local index`), result count, elapsed ms, the
  corrected query when there was one, a `relaxed match` marker, official-site and
  web tags, and pagination.
* Fallback policy — cloud → local → error card with a retry. The fallback path
  always labels its results *local* and states why; it never presents local
  results as cloud results. A blank page is impossible by construction: every
  branch ends in results, a labelled note, or a retry button.
* The cloud key used in the client is the **publishable (anon) key**, shipped in
  `address::DEFAULT_CLOUD_KEY`. It cannot read the crawl tables (RLS; the RPCs are
  service-role only) and is only accepted by the Edge Function, which enforces its
  own validation and rate limits. The service-role key is not in the app, the
  installer, or the repository.
* CSP: `connect-src` now allows `https://*.supabase.co` and keeps loopback, so the
  page can reach both the cloud endpoint and the local service
  (`access-control-allow-origin: *` was already sent by `xiro-search`).
* Default backend is `auto`: cloud when reachable, local otherwise, always
  labelled. `local only` restores the previous behaviour exactly.

Rust: `xiro-core` gained `XiroBackend`, the cloud settings fields (with defaults and
sanitising), `SearchEngine::XiroCloud`, and `InternalPage::Search`. New tests cover
the default (`auto` → `xiro://search?q=`), `local only` still producing
`http://127.0.0.1:8720/search?q=`, endpoint normalisation, and the shipped key being
a publishable one.

### 11.2 Latency: measured, attempted, and honest

| run | hit@1 | hit@5 | hit@10 | MRR | zero | p50 | p95 | cold start |
|---|---|---|---|---|---|---|---|---|
| A — local | .393 | .416 | .420 | .404 | 11 | 2 ms | 8 ms | — |
| C — round 8 | .393 | .420 | .428 | .404 | 2 | 637 ms | 1 894 ms | 1 974 ms |
| D — round 9 attempt | .393 | .420 | .428 | .404 | 2 | **1 049 ms** | **2 405 ms** | 1 611 ms |

**Quality is unchanged and latency did not improve.** The two things tried:

1. **Covering index on `page_terms (page_id, term) include (w_tf)`** — the textbook
   fix for the rescorer's random heap fetches. Measured: no gain (warm in-session
   queries stayed at 180–355 ms) while the table grew 100 MB → 137 MB. On a 0.5 GB
   instance the larger index loses more to eviction than the heap visits it saves.
   **Dropped**, and the reason is recorded in `0020_perf.sql` so it is not retried.
2. **Shortlist 600 → 400 documents** (now `xiro_settings.shortlist`, tunable without
   a migration). Fewer exact rescores per search, identical top-10 on the 257-query
   set. Kept, because it is strictly less work for the same answer.

The failed experiment is informative rather than wasted: the cost is not in the
rescorer's I/O but in the cache. `page_terms` is 100 MB of a 222 MB database on a
~0.5 GB instance, so `EXPLAIN (ANALYZE, BUFFERS)` shows the same query at 181 ms
warm and 6.9 s cold — the variance between runs (p50 637 ms vs 1 049 ms for byte-
identical results) is larger than anything a query rewrite could win. The levers
that would actually move it are an Edge Function response cache (same query,
short TTL, no personalisation to leak), a paid instance with real memory, or
shipping the term tables smaller — all of them round-10 work, none of them done
here. **Phase 2 is not a success; it is a measured negative result.**

### 11.3 Phase 4–8 status

| phase | state |
|---|---|
| 4 crawler | fairness/recrawl/news priority deployed in `0018` and tested (per-host cap, waiting domains served, batch honoured). Discovery beyond seed lists (sitemaps/feeds) is **not** implemented; the corpus was not recrawled, so no quality number moves. |
| 5 security | RLS on every table, `revoke all` from anon/authenticated on term/crawl tables, RPCs service-role only, `SECURITY DEFINER` with pinned `search_path`, CORS `*` on a read-only API, per-instance rate limit (burst 20, 60/min), input clamped (200 chars, per_page ≤ 25, page ≤ 50). No secret in the app, installer, repo or logs. Audit notes in §12 below. |
| 6 browser | implemented and type-checked/built (see 11.1). Resource measurements on a real Windows install are **not** available from this Linux sandbox. |
| 7 failure tests | cloud-failure and fallback paths are exercised by construction and by the parity suite; the full 18-scenario matrix was not run end to end on Windows. |
| 8 CI / installer | Rust: `cargo test -p xiro-core` **110 passed**, `cargo test --manifest-path search/Cargo.toml` **76 passed** on rustc 1.92.0 (installed here specifically for this). Frontend: `tsc --noEmit` clean, `vite build` succeeded. Windows installer: **not built** — needs Windows, and `git push` has no credential in this environment, so CI could not be triggered. |

---

## 12. Round 10 — coverage, caching, performance modes, and the installer that is not here

### 12.1 Coverage grew 25 % and latency did not move

`docs/XIRO_SEARCH_COVERAGE.md` has the run in full. Summary: 708 seeded domains,
1 480 pages indexed from 256 domains, 1 269 new pages and 214 new domains imported,
cloud index 5 028 → 6 297 pages, 231 → 445 domains, 276 MB of 500 MB.

Warm latency measured immediately after the import and the 3-minute term-index
rebuild, same queries as run D:

```
pass 1: 1017 1480 1128 1061 1135 1400 ms
pass 2: 1052 1154  369 1065  984 1296 ms
```

p50 ≈ 1.1 s, unchanged from D (1 049 ms) within this instance's noise, with 25 % more
pages and 24 % more term postings behind it. First queries after the rebuild were
2.5–6.3 s (cold buffers); that is the same cache effect documented in §11.2, not a
regression from the import.

Parity suite on the expanded corpus: **36 passed, 0 failed**.

### 12.2 Response caching — written, not deployed

`cloud/functions/xiro-search/index.ts` now has a per-isolate response cache: 200
entries, 60 s TTL, keyed on `(q, page, per_page, kind, web)`. A search is a pure
function of those inputs — there is no user identity in the answer — so sharing a
response cannot leak anything personal. Empty answers, failures, rate-limited calls
and relaxed answers are never stored, because a corpus gap or a provider outage must
not be frozen in for a minute.

It bundles cleanly with esbuild. **It is not deployed**: this sandbox has no Supabase
access token, and the deployed function is still v5. So no cache-hit rate is claimed
and no latency win is claimed. Deploy it with:

```bash
supabase functions deploy xiro-search --project-ref <ref>
```

and expect the win to be confined to repeated popular queries — a 257-query
benchmark with distinct queries would show a ~0 % hit rate by construction.

### 12.3 Browser performance modes — implemented

`Settings → Performance → Performance mode` (Performance / Balanced / Quality) is a
real switch, persisted like any other setting and enforced in three places:

* `data-perf` on the document root; CSS stops the wallpaper animations
  (`.nt-anim-flow`, `.nt-anim-pulse`, `.nt-anim-drift`), removes `backdrop-filter`
  from the toolbar, tab strip and settings sidebar, and drops page-transition
  animations. Loading spinners are deliberately exempt — a frozen spinner reads as a
  hang.
* A video wallpaper stops decoding in performance mode (`WallpaperVideo` gets
  `still`), because a looping video is a decoded frame every 16 ms.
* Rust: `PerformanceMode` in `xiro-core`, defaulting to `balanced`, rejecting unknown
  values rather than guessing, with tests.

### 12.4 Cloud-only mode no longer starts the local stack

`Settings::start_local_service()`: the master autostart switch still wins; beyond it,
`cloud` + `fallback off` does not launch `xiro-search.exe` at all, because nothing in
the interface can reach it and it would load a several-hundred-megabyte index beside
the browser for nothing. `cloud` + fallback on still starts it — a fallback that is
not running is not a fallback — as do `auto` and `local`. Wired at the single
decision point in `src-tauri/src/engine/mod.rs`; covered by a test.

### 12.5 The installer

Not built, and not faked. This environment is Linux with 1 GB of RAM, no Windows, no
wine, no container runtime and no repository credential; the release build of the
search engine was OOM-killed by the kernel at 1 GB, which is the same wall a Tauri
Windows bundle would hit. `docs/RELEASE_CANDIDATE.md` states the exact one manual
step: push the branch with a token and let `.github/workflows/windows-build.yml`
produce `XIRO BROWSER_<version>_x64-setup.exe` as a run artifact.

---

## 13. Round 11 — one results page over several sources

### 13.1 What was built

* `src/search/aggregate.ts` — the only place that knows a result can come from more than
  one place. URL canonicalisation (strip `www`, trailing slash, `utm_*`/`fbclid`/`gclid`
  and friends), duplicate collapse across providers, **reciprocal-rank fusion** (k=60)
  so ranking is blind to which provider supplied a document, plus three small
  content-based terms: title coverage of the query (0.30), verified publication freshness
  (0.05), and a −0.01 penalty for a bare host root. Host diversity keeps at most two
  results per host in the head of the list and defers the rest to the tail — nothing is
  dropped, so a page that is genuinely the only answer stays reachable.
* The results page fetches the index and the web provider **in parallel with separate
  deadlines** (7 s index, 5 s web), merges what arrived, and pages over the merged list
  so pagination spans providers instead of repeating each one's own paging.
* A two-strike circuit breaker per source in `localStorage`: two consecutive failures
  skip that source for two minutes, one success clears it. A provider that is down costs
  its own results and nothing else.
* `npm run test:aggregate` — 11 assertions, executed in CI and locally: canonicalisation
  (www / trailing slash / tracking params / http-vs-https), cross-provider dedupe,
  longest-snippet wins, agreement counting, **score equality when the same document
  arrives from a different source**, host diversity in the head, and "nothing is lost".
  It is the one test that would catch a future change quietly making ranking
  provider-dependent.

### 13.2 Branding

Cards show the site's own identity only: favicon (hidden if absent, so the layout cannot
jump), host, title, snippet, URL, a date when one was verified, and a single neutral
`Web` chip on results that came from an external provider — because claiming a web
result was locally indexed would be a lie. No engine name, logo or badge appears
anywhere in the results interface. Provider names, result counts and latencies are
behind the collapsed **Sources** disclosure at the bottom, and in Settings.

### 13.3 Cloud endpoint

`Settings → Search → Cloud endpoint` no longer shows a bare `<project>` template: the
placeholder is XIRO's real endpoint, the field always holds the effective value, and a
**Use XIRO's endpoint** button restores the shipped default in one click and immediately
runs the real-search connection test. No key is exposed by any of it — the publishable
key is the only credential involved.

### 13.4 Measured this round

| | |
|---|---|
| aggregator tests | **11 passed, 0 failed** (`npm run test:aggregate`) |
| `tsc --noEmit` | clean |
| `vite build` | succeeded, 385 kB / 115 kB gzip |
| live SearXNG probes | searx.be `200 text/html` (JSON disabled), tiekoetter `429` |
| YaCy | not deployed (no instance; 1 GB RAM) |

Not measured, and therefore not claimed: external-provider latency, diversity or
duplicate rate against a *working* upstream, because none is reachable from here. The
aggregator's behaviour under a failing provider is covered by the breaker and the
"provider that fails costs only its own results" path, not by a live outage test.
