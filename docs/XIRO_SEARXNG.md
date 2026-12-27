# SearXNG as XIRO's web provider

XIRO Search is two things at once, and the difference is visible on every result
page:

* **the XIRO index** — pages XIRO's own crawler fetched, indexed and can show
  with word counts and dates;
* **the web layer** — results from a SearXNG metasearch instance, labelled
  `web · <engine>`, never mixed into the crawled list, never given invented
  snippets.

SearXNG is a metasearch engine: it queries other engines and returns their
results without tracking the reader. XIRO talks to one SearXNG instance over its
documented JSON API. It does not scrape Google or Bing, does not solve CAPTCHAs,
and does not pretend external results were crawled.

Nothing below is needed to run XIRO. With no endpoint configured, search works
from the local index and says so in one line under the results.

---

## 1. Quick start

```bash
# 1. Run a SearXNG instance with the JSON API enabled (see §2).
docker compose -f deploy/searxng/docker-compose.yml up -d

# 2. Point XIRO at it, any of three ways.
xiro-search serve --db index.db --searxng http://127.0.0.1:8080
XIRO_SEARXNG_URL=http://127.0.0.1:8080 xiro-search serve --db index.db
echo http://127.0.0.1:8080 > searxng.txt      # next to index.db
```

Optional: `--searxng-timeout-ms 2500` (default 2 500 ms, floor 250 ms).

At startup the service prints which provider it is using, or that none is
configured. That line is the truth the result pages report.

### Verified against a live instance

Everything in this document was exercised against a **real** SearXNG built from
upstream source (`b034a41`) on 2026-12-22, not only against the stand-in used by
the tests: 175 queries, 175 answers, real web results, `web · bing` attribution in
the page. Numbers and screenshots: [XIRO_WEB_EVAL.md](XIRO_WEB_EVAL.md).

Two things that run taught us, both documented rather than smoothed over:

* the instance's own JSON reported
  `unresponsive_engines: [["duckduckgo", "Suspended: access denied"], ["google", "Suspended: access denied"]]`
  — from a datacenter IP, two of the four configured engines refuse to answer, and
  every result came from Bing and Wikipedia. The software was free and worked; the
  *engines* decided what "working" meant.
* with one general engine instead of three, some informational queries get a
  mediocre web answer (a dictionary entry for "how to use github actions"). XIRO
  labels it honestly instead of hiding it, but the fix is more engines, not more
  code.

### Without Docker

Docker is the supported route, but the source tree runs fine for a trial:

```bash
git clone --depth 1 https://github.com/searxng/searxng.git && cd searxng
pip install -r requirements.txt
SEARXNG_SETTINGS_PATH=/path/to/settings.yml SEARXNG_SECRET=$(openssl rand -hex 32) \
  python -m searx.webapp          # binds per server.bind_address / server.port
```

That is the Flask development server — fine for one person on localhost, not for
anything public.

---

## 2. A SearXNG that answers JSON

Stock SearXNG ships `search.formats: [html]`. The JSON API is **off by default**
and asking for it anyway returns **403** — by design, because operators use that
switch to stop API abuse. Two things follow, and both are why this project does
not ship a hard-coded public instance:

* an instance that serves the web UI happily will refuse `format=json`;
* some public instances answer **200 with an HTML anti-bot page** instead of an
  error, so a client that only checks the status code parses an HTML page as if
  it were results.

`deploy/searxng/settings.yml` in this repository enables JSON and disables the
rate limiter for a LAN/single-user deployment:

```yaml
search:
  formats:
    - html
    - json
server:
  secret_key: "change-me"     # generate: openssl rand -hex 32
  limiter: false              # true if the instance is public
```

`docker-compose.yml` mounts that file, keeps the container on
`127.0.0.1:8080`, and gives it a small memory limit — a SearXNG that answers one
user does not need more.

Check it before wiring XIRO to it:

```bash
curl -s 'http://127.0.0.1:8080/search?q=rust&format=json' | head -c 200
# {"query": "rust", "number_of_results": ...}   → good
# 403 / <html>…                                  → formats not enabled
```

---

## 3. What XIRO does with it

Every provider call has a hard deadline (2 500 ms default). The result page does
not wait for it: the index answers in a few milliseconds, the page is sent, and
the web block is filled in behind it by one request to `/api/web`. A dead,
slow or misconfigured instance therefore costs the reader nothing — the block
turns into one plain sentence:

| Situation | What the page says |
|---|---|
| answered | results labelled `web · bing`, plus how many duplicates were dropped |
| answered, nothing found | "The web provider answered with no results for this query." |
| timed out | "The web provider did not answer in time; showing XIRO's own results only." |
| refused / 403 / 429 / anti-bot page | "The web provider could not be used; showing XIRO's own results only." + the HTTP status and content type in small text |
| not configured | "These results come from the XIRO index. Web results are not enabled on this installation." |

Deduplication is by canonical URL (`www.`, fragment, `utm_*`, `fbclid`, `gclid`,
`ref`, `source` stripped). Answers are cached for 90 seconds, capped at 128
queries and 12 results each — enough to make a page of "next page / back" free,
small enough to stay under a few megabytes.

---

## 4. Hosting it yourself, honestly

There is no free, always-on, card-free host for a central instance, and XIRO
does not pretend otherwise. What the options actually cost in 2026:

| Option | Reality |
|---|---|
| **Own machine / LAN** | Free, always on, JSON enabled, private. The best option, and what XIRO assumes. |
| **Oracle Cloud Always Free** (ARM Ampere) | 2 OCPU / 12 GB (halved from 4/24 in June 2026) + 2× AMD micro, 200 GB block, 10 TB egress. Free, no card for the free tier, but home-region-only and idle instances get reclaimed (~20 % p95 CPU/network/memory over 7 days). Works if something else keeps it warm. |
| **Render Free** | 750 h/month, sleeps after 15 min idle; a cold start is 30–60 s — longer than XIRO's timeout, so the first search after a nap has no web results. |
| **Railway / Fly.io / Koyeb** | Credit-card required (Fly: $5/month credit) or 512 MB with an hour-long sleep. Not a "free forever" endpoint. |
| **Cloud Run** | Always-free quota exists but needs a Google Cloud project and a card on file. |
| **A public instance** | Free and instant, but JSON is usually disabled (403), some answer anti-bot HTML, and the ones that do work enforce a limiter (429) for non-browser clients. Using someone's instance as XIRO's default would be both unreliable and rude. |

**Conclusion shipped in the product:** XIRO has no default endpoint. It runs
beautifully on the local index, and web results appear when the person running
it points XIRO at an instance they control — one line in a config file, no key,
no account, no subscription, nothing added to the Windows installer. If a free
central endpoint ever becomes dependable, only `searxng.txt` has to change:
the UI, the merge logic and the architecture stay exactly as they are.

---

## 5. Endpoint reference

| Setting | Where | Default |
|---|---|---|
| `--searxng <url>` | command line | unset |
| `XIRO_SEARXNG_URL` | environment | unset |
| `searxng.txt` | next to the index database | unset |
| `--searxng-timeout-ms` | command line | `2500` (floor `250`) |

Priority: flag, then environment, then file. A bare host gets `https://`.

Request XIRO makes:

```
GET {base}/search?q=<query>&format=json&pageno=1&safesearch=0
```

Only page 1 is requested — providers paginate differently, and page 2 of someone
else's engine is not worth a second round trip. XIRO's own pagination applies to
the index; the web block is deliberately one page.

Tests that pin this behaviour (no network needed) live beside the code:

```bash
cd search && cargo test          # 63 tests, includes the provider failure matrix
```

## Round 11 — re-probed, still not usable as a programmatic upstream

Re-tested from the build sandbox on 2026-12-26, because a stale "it is blocked" note is
as bad as a stale "it works" note:

| endpoint | response | what it means |
|---|---|---|
| `searx.be/search?q=rust&format=json` | `200`, `content-type: text/html`, 11 354 bytes of HTML | the instance answers, but its JSON API is **disabled**; `format=json` is silently ignored and you get the HTML page |
| `searx.tiekoetter.com/search?q=rust&format=json` | `429` | rate limited before authentication even matters |
| `localhost:8090/yacysearch.json` | connection refused | no YaCy instance runs in this environment |

So the conclusion from round 7 holds and is now re-measured: **a public SearXNG instance
cannot be used as XIRO's programmatic upstream**, and nothing in the browser depends on
one being reachable. The integration points stay where they are — the local service's
provider stack behind `/api/web`, and the Edge Function's `XIRO_GATEWAY_URL` — so that a
self-hosted instance can be dropped in without touching the browser:

```bash
# on a machine you control (2 GB RAM is enough for a personal instance)
docker run -d --name searxng -p 8080:8080 \
  -v "$PWD/searxng:/etc/searxng" -e "BASE_URL=http://localhost:8080/" searxng/searxng
# then set in searxng/settings.yml:  search: { formats: [html, json] }
```

`formats: [json]` is the part people forget; without it the instance is HTML-only and
every JSON client silently gets a web page, exactly as measured above. Until such an
instance exists, XIRO's generator (`/api/web`) reports `not_configured` and the results
page simply has no "Web" cards — it does not fake them, and it does not break.

## YaCy — not deployed, and why

Java 21 is present in the sandbox, so YaCy *could* start, but it wants several hundred
MB of heap on a machine with 1 GB total and no way to survive alongside the browser and
the search service. Starting it would have produced a number nobody could trust and a
service that dies. So: investigated, not enabled. When it is enabled it goes behind the
same `/api/web` boundary — the aggregator already treats an external source as one list
among several and does not care which one it is.
