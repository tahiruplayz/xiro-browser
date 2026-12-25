# Benchmarks: before and after

Both sides were produced by the same self-test case, on the same CI runner image,
with the same steps and the same load. Nothing here is estimated: every number is
copied out of a self-test report on the `ci-logs-selftest` branch or out of a
local command that can be re-run.

| | Baseline | After | After (final) |
|---|---|---|
| Commit | `178182a` (run #18) | `31542eb` (run #19, attempts 1 and 2) | `66d6b52` (run #21) |
| Runner | GitHub Windows, 4 vCPU, 16 378 MB, WebView2 158.0.4370.61 | the same |
| Self-test | 36 passed, 0 failed | 36 passed, 0 failed |

**Attempt 2 is included on purpose.** The first attempt of the after build
measured a slower toolbar query (1.89 ms vs 1.08 ms) and a slower tab switch
(27.76 ms vs 16.18 ms). Re-running the *identical* commit gave 1.14 ms and
17.28 ms, so those two figures move by ±60 % between runs on a shared CI machine
and the first attempt was noise, not a regression. Both are shown below rather
than the flattering one.

## Memory

| Measurement | Baseline #18 | After #19 (1) | After #19 (2) | Final #21 | Spread |
|---|---|---|---|---|---|
| Host process, private | 8.82 MB | 8.73 MB | 8.60 MB | 8.93 MB | ±0.2 MB, i.e. noise |
| WebView2, private, 2 tabs | 122.43 MB | 120.13 MB | 122.23 MB | 123.80 MB | ±1.4 MB, noise |
| WebView2, private, 5 tabs | 211.20 MB | 207.86 MB | 208.82 MB | 215.58 MB | 207.9 – 215.6 MB, **noise** |
| Added cost of one hidden tab | 22.19 MB | 21.93 MB | 21.65 MB | 22.95 MB | 21.7 – 23.0 MB, **noise** |
| After closing the four tabs | 125.41 MB | 119.99 MB | 124.60 MB | 125.50 MB | all of it comes back, every run |
| Search service RSS, 68 MB index open | 3.2 MB | — | 3.2 MB | 3.2 MB | unchanged locally |

**The honest reading: none of these memory differences is outside the noise of
this measurement.** Four runs of the same code differ by up to 3.5 % on the
five-tab figure, which is larger than the difference between the code before and
after. This round therefore does **not** claim "lower RAM" from this table — it
claims the specific things that were counted instead: work avoided per second, two
unbounded caches bounded, and memory given back sooner on battery or under
pressure (none of which the bench below can resolve).

What the table does establish is that the browser's own footprint is small
(≈9 MB of the ≈124 MB a two-tab window uses) and that **nothing regressed**: five
tabs cost the same as before, and closing them still returns every megabyte.

## CPU

| Measurement | Baseline #18 | After #19 (2) | Final #21 | Reading |
|---|---|---|---|---|
| Host CPU while idle, 3 s window | 0.00 % of one core | 0.00 % | 0.00 % | **below the counter's 0.5 % resolution in every run — not a measurable claim** |

Idle CPU was already at the floor this probe can resolve, so this round does not
claim a CPU percentage. What it can state as fact, because it is counted in the
code, is the work that used to happen per second and no longer does:

| Work per second in an idle window | Baseline | After |
|---|---|---|
| Search health probe (loopback TCP + HTTP request) | 1 per second, forever (1 200 in 20 minutes) | 1 per 15 s once stable (80 in 20 minutes); 30 s when the service is not our child |
| Settings snapshot cloned for the search plan | 1 per second | only when a probe is actually due |
| Housekeeping tick | every 1 s | every 2 s while idle, every 1 s while a tab loads or a download runs |
| System widget sample (IPC + 3 Win32 counters) | every 2 s, hidden or not | every 5 s, and **not at all** while the window is hidden |
| Clock redraw | 1 per second, hidden or not | stopped while hidden |
| Video wallpaper frames | continuous, minimised included | paused with the window |
| CSS animations in a hidden window | continuous | paused (`animation-play-state`) |
| Loopback question before every address-bar search | every time | remembered for 5 minutes per query |
| Suggestion query while typing | 1 per keystroke | 1 per typing pause (60 ms) — a 14-letter query goes from 14 to 2–4 |

## Latency

| Measurement | Baseline #18 | After #19 (1) | After #19 (2) | Final #21 | Reading |
|---|---|---|---|---|---|
| Toolbar → engine query (`browser_query`) | 1.08 ms mean / 1.20 p95 | 1.89 / 2.10 | 1.14 / 1.30 | 1.32 / 1.50 | unchanged within noise (1.08 – 1.89 ms across four runs) |
| Tab switch (engine round trip) | 16.18 ms mean / 20.83 p95 | 27.76 / 35.57 | 17.28 / 21.25 | 21.39 / 29.27 | unchanged within noise (16.2 – 27.8 ms across four runs) |

Search engine, measured locally on the release build over the shipped index
(3 763 pages, 68 MB) in the Linux sandbox:

| Measurement | Before | After |
|---|---|---|
| Ranking, 60 distinct queries (`bench`) | 2.11 ms mean | 2.18–2.74 ms mean (run-to-run noise; statement cache showed no gain here) |
| HTTP search request, 200 requests over 8 repeated queries | 3.11 ms mean, p50 2.74, p95 5.56 | **0.53 ms mean, p50 0.34, p95 0.54** |
| Slowest request of the run | 21.67 ms (cold) | 18.76 ms (cold) |

The 5.8× improvement is for **repeated** queries, which is what a browser actually
does: the address bar asks "does the index know this?", the results page asks the
same question again, going back re-asks it, and typing a word then finishing it
re-asks the prefix. A query the index has never seen still costs the old 2–3 ms.

## Caches that had no bound, now bounded

| Cache | Before | After | Why it mattered |
|---|---|---|---|
| Search service favicon cache | 2 000 entries, **no byte limit** (icons up to 512 KB each → up to ~1 GB) | **400 entries and 24 MB**, oldest dropped first, 24 h TTL | a long session could grow the sidecar's memory without limit |
| Search answers | none | 64 entries, 120 s | repeated queries: 3.11 → 0.53 ms |
| Address-bar "can XIRO answer this?" | none | 64 entries, 5 min | no socket on the UI thread for a repeated query |
| SQLite page cache | 64 MB | **8 MB** | 8 MB is several times this index's query working set |

## Verdict

| Claim | Evidence | Status |
|---|---|---|
| Repeated search queries are 5.8× faster | local HTTP loop over the shipped index, 200 requests: 3.11 → 0.53 ms mean | **measured, reproducible on one machine** |
| The search service no longer holds an unbounded icon cache | 2 000 entries / no byte limit → 400 entries / 24 MB, oldest dropped first | **code change, bound is a constant** |
| Fewer wake-ups per idle minute | counted in code: health probe 60/min → 4/min, tick 60/min → 30/min, suggestion queries 1 per keystroke → 1 per pause, no polling or animation while hidden | **counted, not timed** |
| Memory given back sooner on battery and under pressure | battery halves the limits; < 512 MB free drops one hidden tab per tick after 45 s | **implemented, the battery and pressure paths are not simulated on CI** |
| Lower idle RAM / idle CPU across the board | four runs differ by more than the change does | **not claimed — the measurement cannot see it** |
| No regression | 36/36 self-test cases, search engine 21 tests, `xiro-core` 108 tests, installer 17.1 MB, index 3 689 pages | **measured** |

## What is not in these tables, and why

* **Startup time** is reported per case by CI (`WebView2 environment and first
  window start` took 7.2 s at baseline inside the self-test, which also creates a
  controller for every tab), but it was not instrumented as its own measurement
  before the changes, so there is no honest before/after for it. Instrumenting it
  now would produce an "after" with no "before", which is worse than saying so.
* **Heavy websites and long soak tests** are not measured: the self-test's own
  loopback pages are the repeatable load, and GitHub's hosted runner is not a
  place for a six-hour session. The `leak` case covers repeated create/close
  (host memory trend 6 KB per cycle) and `real_sites` covers correctness on the
  open web.
* **The user's own hardware** (8–12 GB, older quad-core, Intel integrated
  graphics, HDD) has not been measured: this project has no access to it. The
  absolute figures above are from a 16 GB, 4-vCPU machine; the code paths and the
  direction of every change are the same, and the tab-suspension and pressure
  behaviour is worth *more* on a smaller machine, not less.

## Coverage round: a bigger index, measured

This round grew the shipped index on purpose. Everything below was measured on
the development container (2 vCPU / 2 GB Xeon), on the two indexes built for
[XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md) — the "before" build uses the
four original seed lists with sitemap discovery off, the "after" build is what
`tools/build-windows.ps1` now produces.

| | Before | After | Change |
|---|---|---|---|
| Documents | 3 177 | 5 028 | +58 % |
| Sites | 194 | 231 | +19 % |
| Index size | 57.0 MB | 88.7 MB | +56 % |
| Words indexed | 5 086 164 | 7 026 951 | +38 % |
| Crawl wall time | 109 s | 294 s + 159 s sitemap pass | +3.2× |
| Crawler peak RSS | not recorded | 220 MB | — (capped by `--max-pages`, not by corpus size) |

### Search latency on the bigger index

Both daemons were freshly started for this measurement, served the same 120
distinct queries plus 200 repeated ones, and were read for RSS immediately
afterwards. Same binary, same machine, same query set.

| Path | Before (57.0 MB index) | After (88.7 MB index) |
|---|---|---|
| In-process eval, 39-query set | 3.03 ms mean | **2.87 ms** mean |
| In-process eval, 120-query set | — | 3.94 ms mean |
| `bench`, 50 queries | 2.44 ms mean | 3.16 ms mean |
| HTTP daemon, 200 repeated requests (answer cache) | 0.38 ms mean, p50 0.36, p95 0.58 | **0.35 ms** mean, p50 0.33, p95 0.49 |
| HTTP daemon, 120 distinct queries | 4.37 ms mean, p50 4.34, p95 6.64 | **4.48 ms** mean, p50 4.36, p95 8.03 |
| Daemon RSS after both runs | 3.1 MB | **3.1 MB** |

The reading: a 56 % larger index costs **+2.5 % on the mean of a distinct-query
HTTP loop** and nothing measurable anywhere else. The daemon does not load the
index into memory: SQLite's page cache stays capped at 8 MB and the resident
size is the same 3.1 MB with either index open.

One earlier measurement on this round's bigger index showed 6.05 ms and 41 MB
RSS; it was taken against a daemon that had also served rendered HTML pages, and
re-running both servers from a cold start under identical load produced the
table above. The higher figures are not a second result, they are a sloppier
one, which is why they are retracted here rather than quoted.

No optimisation claim is made from any of this: it is a size/latency ledger for
the new index, with the before column produced by the same binary. The wins
measured last round (repeated queries 3.11 → 0.53 ms) are unaffected: this
round's repeated-query figure of 0.35 ms is the same cached path on a bigger
index.

### The shipped index after this round (Windows CI)

Run 51790806629, commit `d2acde5`, the same runner image as every table above.
The self-test case is unchanged, so these are directly comparable to the final
column of the memory table.

| Measurement | Final #22 (`20e0ddb`) | This round (`d2acde5`) |
|---|---|---|
| Shipped index | 3 689 pages, 62.8 MB packed | **4 912 pages, 81.4 MB packed** |
| Host process, private | 8.93 MB | 8.68 MB |
| WebView2, private, 2 tabs | 123.80 MB | 123.57 MB |
| WebView2, private, 5 tabs | 215.58 MB | 206.37 MB |
| Added cost of one hidden tab | 22.95 MB | 20.70 MB |
| After closing the four tabs | 125.50 MB | 125.09 MB |
| IPC round trip, mean / p95 | 1.32 / 1.50 ms | 1.05 / 1.20 ms |
| Tab switch, mean / p95 | 21.39 / 29.27 ms | 16.54 / 19.84 ms |
| Idle CPU, % of one core | 0.00 | 0.52 |
| NSIS installer | 17.1 MB | 20.7 MB |

Every row here is inside the run-to-run spread documented at the top of this
file (±25–60 % on the timing rows across four runs of identical code), so **no
improvement is claimed from this table** — the numbers are printed because the
build changed and the result has to be on the record. The idle-CPU figure
moving from 0.00 to 0.52 % is the clearest illustration: it is a sampling
artefact of a 60-second window on a shared runner, not new work per second.
The one number that did change on purpose is the index: +1 223 pages, +18.6 MB,
and the installer follows it.
