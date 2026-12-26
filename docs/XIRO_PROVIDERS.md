# XIRO Search — provider architecture

XIRO Search has one index of its own and one optional web provider. They are
separate all the way down: separate modules, separate time budgets, separate
labels in the page, and separate failure modes. This document describes the
contract so that a second provider — or a third — can be added without touching
the result page, the ranking code or the Windows app.

```
                    ┌──────────────────────────────────────────┐
  GET /search?q=…   │  server::search_page                     │
  ─────────────────▶│    hybrid::search_for_page               │
                    │      ├── local index  (spawn_blocking)   │──▶ SearchResponse
                    │      └── web cache hit?                  │
                    │                                          │
  GET /api/web?q=…  │  server::api_web                         │
  ─────────────────▶│    hybrid::fetch_web ──▶ Provider        │──▶ HTML fragment
                    │                         (searxng)        │    (web block)
                    └──────────────────────────────────────────┘
```

## 1. The provider trait, in effect

There is no `trait Provider` with a dozen methods. There is one async function
with a fixed signature, and everything else is data:

```rust
// providers/searxng.rs
impl Searxng {
    pub async fn search(&self, query: &str, page: usize, limit: usize)
        -> (Vec<WebResult>, ProviderReport);
}
```

A provider therefore has to answer four questions and nothing else:

| Question | Where it is answered |
|---|---|
| *What did you find?* | `Vec<WebResult>` — url, title, snippet, engine, rank |
| *Did it work?* | `ProviderReport.state` — `Ok`, `Empty`, `Timeout`, `Failed`, `NotConfigured`, `Pending` |
| *How long did it take?* | `ProviderReport.took_ms` |
| *What went wrong, in words?* | `ProviderReport.detail`, rendered in the page's status line |

`ProviderFailure` is the internal error type; `detail()` and `state()` turn it
into those last two fields. Because the public function returns data rather than
`Result`, a provider cannot make a page fail: the worst it can do is describe
itself as broken.

`WebResult` carries no `id`, no `score`, no `words`, no `published_at`, because a
provider cannot truthfully supply them. `hybrid::web_to_result` sets
`source: "web"`, `indexed: false`, `words: 0` and leaves `image`, `video` and
`published_at` empty. Nothing is estimated to make an external row look like a
crawled one.

## 2. Config, not assumption

```rust
Searxng::new(endpoint: Option<&str>, timeout_ms: u64) -> Option<Searxng>
```

`None` in, `None` out — nothing configured means no provider, not a default
endpoint. This is deliberate: no public instance is dependable (JSON disabled by
default, 403 by design, 200-with-anti-bot-HTML in the wild, 429 from the
limiter), so shipping a default would produce a product whose second half is
usually broken. With no provider, the page says *"These results come from the XIRO
index. Web results are not enabled on this installation."*

Endpoint resolution lives in `main.rs::provider_from` — flag, then environment,
then a one-line file next to the index. All three are one person's choice; none
requires a key, an account or money.

## 3. Time budget

| Layer | Budget | Enforced by |
|---|---|---|
| local index | none needed (2–12 ms measured) | SQLite + FTS |
| provider HTTP client | timeout + 250 ms | `reqwest::Client::builder().timeout` |
| provider call | `--searxng-timeout-ms` (default 2 500) | `tokio::time::timeout` |
| provider, from the page's point of view | zero | the page is sent first; `/api/web` fills in |

The client deadline has a little headroom so the outer one wins: a timeout is
reported as `Timeout`, not as an opaque transport error. This was found by test —
`a_slow_instance_times_out_instead_of_hanging_the_page` failed until the inner
deadline was pushed out.

## 4. What a provider may not do

* **Invent anything.** An empty snippet stays empty; an empty title falls back to
  the URL; a result without a usable `http(s)` URL is dropped rather than patched.
* **Claim to be indexed.** `source: "web"`, `indexed: false`, `words: 0`, and the
  block is headed *"From the web"* with a `not from XIRO's index` tag.
* **Scrape an engine or defeat a challenge.** SearXNG's JSON API only. A 403, a
  429 or an HTML anti-bot body is reported, not worked around.
* **Take the page down with it.** Every provider path ends in a `ProviderReport`.
* **Silence itself.** Whatever happened is one sentence under the results.

## 5. Merging and de-duplication

`hybrid::canonical_key` strips scheme, `www.`, trailing slash, fragment, and
`utm_*`/`fbclid`/`gclid`/`ref`/`source` parameters, then lowercases host. Keys
that match a local result are dropped; repeats inside the provider's own list are
dropped too. `duplicates_removed` is shown to the reader — *"3 duplicate(s)
already in the index were removed"* — because a silent drop looks like a bug.

The web block is never interleaved with crawled results. It sits after them,
except when the index has little to say (< 3 results) or only matched by relaxing
the query, in which case it leads. The rule is about how weak the local answer
is, not about which provider answered.

**One exception, and it is absolute:** for a navigational query
(`response.intent == "navigational"` — the person typed a destination) the official
card stays first and the web block never leads, however thin the index is. A live
run caught this: `roblox` had two index results, so the block moved above the
official card and the page answered the wrong question. Both halves of the rule are
now tests (`a_navigational_query_keeps_the_official_card_above_the_web_block`,
`a_thin_informational_query_leads_with_the_web_block`).

## 6. Caching

`WebCache`: 90 s TTL, 128 queries, 12 results per query, keyed by query + page.
Long enough that paging and going back are free; short enough that a result set
never feels stale; small enough that the memory ceiling is a few megabytes. The
local index is not cached — it does not need to be.

## 7. Failure matrix, as tested

`cargo test` covers these without a network, against an in-process HTTP server:

| Case | Test |
|---|---|
| JSON parsed, engine attribution kept, `engines: []` merged, URL-less rows dropped | `json_results_are_parsed_with_their_engine` |
| 403 with JSON disabled | `json_turned_off_is_reported_as_403_with_the_reason` |
| 200 + HTML anti-bot page | `an_html_body_with_status_200_is_not_treated_as_results` |
| limiter 429 | `a_limiter_429_is_a_failure_with_a_detail` |
| slow instance | `a_slow_instance_times_out_instead_of_hanging_the_page` |
| empty result set | `an_empty_json_result_set_is_empty_not_ok` |
| refused connection | `a_refused_connection_is_a_failure_not_a_panic` |
| no endpoint | `nothing_is_configured_by_default`, `no_provider_means_no_configured_section_not_a_failure` |
| dedupe against the index | `section_for_drops_what_the_index_already_answered` |
| page never blocks on a provider | `the_page_path_starts_as_pending_when_a_provider_is_configured` |
| web block honesty (`Pending`, `NotConfigured`, timeout, escaping, no invented snippet) | `pages::tests` |

## 8. Adding a provider

1. Write `providers/<name>.rs` exposing `async fn search(&self, query, page, limit)
   -> (Vec<WebResult>, ProviderReport)` and honouring the timeout.
2. Map every failure onto `ProviderFailure`, so it reaches the page as a sentence.
3. Wire one `Option<Arc<…>>` into `App`, and one arm where the web section is
   built. `fetch_web` takes the provider; nothing else in `hybrid` knows which
   one it is.
4. Add tests in the same style as §7 — a mocked server per failure mode.

If a second provider is added, the merge step needs a ranking rule between
providers (today there is only one, so `WebSection` preserves order). That is a
`hybrid` change, not a page change, and not an architecture change.
