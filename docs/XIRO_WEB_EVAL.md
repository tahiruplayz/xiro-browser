# XIRO Search — web-layer evaluation (round 5)

165 held-out queries, seven categories, run through the real search path with the
web provider in every state it can be in. Every number below comes from
`xiro-search eval --file eval/web_queries.tsv`, against the 5 028-document /
231-site index in `/var/tmp/full/index.db`.

Reproduce:

```bash
python3 tools/mock_searxng.py --port 8899 &            # stand-in instance
cargo build --release
./target/release/xiro-search eval --file eval/web_queries.tsv \
    --db /path/to/index.db --searxng http://127.0.0.1:8899/ok
```

## 0. What these numbers do and do not mean

The external half was measured against **`tools/mock_searxng.py`**, a stand-in
that speaks SearXNG's documented JSON API and can be put into each failure mode.
Its URLs are hand-written from general knowledge of where each query should land.
It is deliberately *not* generated from the expected column of
`eval/web_queries.tsv`.

So: the **provider-state rows and the latency columns are real** — they measure
XIRO's own code. The **hit@k columns measure plumbing**, not how good a real
SearXNG instance is at ranking. A real instance queries Google/Bing/DuckDuckGo and
would behave differently, better on some queries and slower on all of them.
Nothing here was run against the open web, because a central free instance does
not exist to run it against (see [XIRO_SEARXNG.md](XIRO_SEARXNG.md) §4).

## 1. Headline

| provider state | hit@1 | hit@5 | hit@10 | MRR@10 | zero-result | mean | p50 | p95 | provider success |
|---|---|---|---|---|---|---|---|---|---|
| **not configured** (index only) | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 3.3 ms | — | — | — |
| **answering** (`/ok`) | **0.473** | **0.527** | **0.782** | **0.523** | **0 / 165** | 43.9 ms | 44.0 ms | 44.2 ms | 100 % |
| flaky (1 in 6 → 403, some slow) | 0.467 | 0.503 | 0.721 | 0.504 | 1 / 165 | 311 ms | 44.0 ms | 1 444 ms | 83 % |
| empty (200, no results) | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 43.7 ms | 44.0 ms | 47.9 ms | 100 % |
| 403 (JSON disabled) | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 3.2 ms | 2.0 ms | 8.8 ms | 0 % |
| 200 + HTML anti-bot page | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 3.1 ms | 2.1 ms | 8.4 ms | 0 % |
| unreachable (refused) | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 2.6 ms | 1.9 ms | 6.3 ms | 0 % |
| slow (10 s, 2.5 s budget) | 0.430 | 0.455 | 0.461 | 0.442 | 9 / 165 | 2 501 ms | 2 501 ms | 2 502 ms | 0 % |

Reading it:

* **A working provider is worth 32 points of hit@10** and removes every
  zero-result query, while leaving hit@1 almost untouched (0.430 → 0.473). The
  index still gets first refusal; the web block fills what it cannot reach. That
  is the intended shape: XIRO is not a metasearch front end that happens to have
  an index.
* **Every provider failure is exactly as good as having none.** 403, anti-bot
  HTML, refused connection, timeout: the ranking numbers are bit-identical to the
  index-only run, because a failure contributes nothing instead of contributing
  noise.
* **The flaky run is the realistic one** — a real instance misses sometimes — and
  it keeps 0.721 hit@10 at 83 % provider success.
* **The 2.5 s p95 in the "slow" row is the JSON API's behaviour, not the page's.**
  `/api/search` waits for the provider so a client gets one complete answer; the
  page does not, and that is measured separately in §3.

## 2. By category

| category | cases | index-only hit@1 / hit@5 / hit@10 | with provider hit@1 / hit@5 / hit@10 | zero → zero |
|---|---|---|---|---|
| navigational-brand | 32 | 0.81 / 0.81 / 0.81 | 0.81 / 0.91 / **1.00** | 6 → 0 |
| navigational-typo | 20 | 0.85 / 0.85 / 0.85 | 0.85 / 0.85 / 0.85 | 3 → 3 |
| pakistan | 26 | 0.38 / 0.38 / 0.38 | 0.62 / 0.65 / **1.00** | 16 → 0 |
| programming | 34 | 0.21 / 0.26 / 0.29 | 0.21 / 0.26 / **0.85** | 24 → 5 |
| education | 20 | 0.25 / 0.25 / 0.25 | 0.30 / 0.35 / **0.70** | 15 → 6 |
| informational | 19 | 0.26 / 0.37 / 0.37 | 0.26 / 0.37 / 0.47 | 12 → 10 |
| topic | 14 | 0.07 / 0.07 / 0.07 | 0.07 / 0.07 / 0.14 | 13 → 12 |

Honest notes on the weak columns:

* **hit@1 barely moves, by design.** External results are appended, and only lead
  the page when the index answered with fewer than three results or only by
  relaxing the query. A crawled result and an external one are not ranked against
  each other.
* **navigational-typo is unchanged.** The registry's fuzzy match already pins
  `youtub`, `githb`, `googel`… to the official homepage at #1; the provider adds
  nothing because there is nothing to add. Its 3 zero-results are typos whose
  registry entry the mock does not know either — a real engine would fix those.
* **informational and topic stay low** because the labels are specific articles
  (`en.wikipedia.org/wiki/Photosynthesis`) while both the index and the mock
  return the topic's general page. This is a label-precision problem as much as a
  ranking one, and it is left visible rather than papered over by widening labels.
* **programming 0.29 → 0.85 at hit@10** is the clearest win: docs pages the
  crawler never fetched arrive from the provider, just below the index results.

## 3. What the page costs (the number that matters to a reader)

Measured with `curl` against a freshly started service, one query each, the page
and the fragment requested separately:

| provider state | result page | web fragment |
|---|---|---|
| answering | 45 ms | 7 ms |
| slow (10 s) | **7 ms** | 2 510 ms |
| 403 | 13 ms | 7 ms |
| unreachable | 8 ms | 6 ms |
| not configured | 8 ms | — (never requested) |

The page never waits for the provider: index results are sent immediately, and
the web block arrives behind them through `/api/web`. With a 10-second instance
the reader sees their results in 7 ms and a web block 2.5 s later that says the
provider did not answer in time. No spinner, no blank page, no lie.

## 4. Deduplication

45 of the provider's results in the "answering" run were pages the index already
had (`www.`, fragment and `utm_*` variants included) and were dropped; 35 in the
flaky run. The page says so: *"1 duplicate(s) already in the index were
removed."*

## 5. Windows check

See [TEST_RESULTS.md](TEST_RESULTS.md) and
[XIRO_SEARXNG.md](XIRO_SEARXNG.md). The Windows installer ships with no provider
configured — by design — so on Windows the web layer is exercised through
`--searxng` against a local instance, exactly as documented, and the shipped
default is the index-only row above.

## 6. The query set

`search/eval/web_queries.tsv`, 165 queries in seven categories, written before
any run and not edited afterwards:

| category | what it covers |
|---|---|
| navigational-brand (32) | bare brand names: `youtube`, `github`, `google`, `reddit`, `wikipedia`, `chatgpt`, `easypaisa`… |
| navigational-typo (20) | the same names as people type them: `youtub`, `githb`, `googel`, `wikipeda`, `linkdin`… |
| pakistan (26) | sites someone in Pakistan actually looks for: `daraz`, `jazz`, `nadra`, `bise lahore`, `fbr`, `pakistan railways`… |
| programming (34) | docs and reference: `rust documentation`, `mdn javascript`, `github actions`, `tailwind css docs`, `regex tester`… |
| education (20) | `matric past papers`, `css exam pakistan`, `mit opencourseware`, `nts test result`… |
| informational (19) | questions: `how does wifi work`, `what is inflation`, `why is the sky blue`… |
| topic (14) | exploratory: `best minecraft pvp clients`, `best laptops under 100000 in pakistan`… |

Two labels name one form of an address (`gmail` → `mail.google.com`, `spotify` →
`open.spotify.com`) where the index answers the other form that redirects to it.
They count as misses and the file was not edited afterwards.
