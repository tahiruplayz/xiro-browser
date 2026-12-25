# XIRO Search — Coverage Report

This document records **what XIRO Search actually indexes**, what it is blocked
from indexing, and how the index performs on a labelled query set. Every number
here comes from a crawl that was run for this document; nothing is estimated
from the seed lists. A domain appearing in a seed list means only that the
crawler asked for its front page — the tables below are what came back.

Two rules were followed throughout:

- **A seed is a request, not a permission.** Every host is crawled only as far
  as its `robots.txt`, its `Crawl-delay`, its sitemaps and its own responses
  allow.
- **No anti-bot, paywall, CAPTCHA or login is bypassed.** When a host answers
  `403`, refuses the crawler in `robots.txt`, or serves an empty JavaScript
  shell, that is recorded as a limitation, not worked around.

## Building the index

```bash
xiro-search crawl --db index.db --seeds seeds-all.txt \
  --max-pages 6000 --per-host 25 --host-caps "en.wikipedia.org=700,..." \
  --sitemaps 40 --sitemap-seconds 150 --delay-ms 60 --depth 2 --concurrency 14
xiro-search compact --db index.db
```

`tools/build-windows.ps1` runs the same command shape during the Windows build,
so the shipped index is produced by the code path measured here.

The measurements in this document were taken on the Linux build container used
for development (2 vCPU / 2 GB Xeon), not on Windows; the crawl is I/O bound,
so the numbers describe the crawler's behaviour rather than a specific machine.

## The index this round ships

| Measure | Value |
|---|---|
| Documents | **5 028** |
| Sites (distinct hosts) | **231** |
| Words indexed | **7 026 951** |
| Links mapped | **184 117** |
| News pages (dated) | 720 |
| Pages with images | 4 766 |
| Pages with video | 25 |
| Vocabulary | 84 717 terms |
| Index file on disk | **88.7 MB** (91.5 MB before `compact`) |
| Shipped inside the installer (Windows CI, packed) | **81.4 MB**, 4 912 documents from 230 sites |

The table above is the local build used for the measurements below. The Windows
CI build of the same commit crawled the same seed set and packed **4 912
documents from 230 sites into 81.4 MB** (self-test 36/36, installer 20.7 MB);
the difference from the local run is network behaviour, not code.

The crawl that produced it:

| Measure | Value |
|---|---|
| Pages fetched | 6 012 |
| Pages indexed | 4 598 |
| Near-duplicate pages dropped | 986 |
| `noindex` pages respected | 61 |
| URL fetch errors | 227 |
| Non-HTML responses | 132 |
| Downloads | 1 185.6 MiB |
| Crawl wall time | 294 s (4 min 54 s) |
| Sitemap pass | 2 030 URLs queued in 159 s |
| Total build step | ~8 minutes |

The ratio to keep in mind: **of every four pages fetched, roughly three become
index entries**, and about one in six is dropped as a near-duplicate. That is
the duplicate-content filter doing its job — sitemaps on documentation sites
routinely list the same page in three language variants.

## Seed lists

| File | Seed lines | Purpose |
|---|---|---|
| `search/seeds.txt` | 34 | original reference/docs set |
| `search/seeds2.txt` | 55 | programming and tooling |
| `search/seeds3.txt` | 249 | broad reference, science, education |
| `search/seeds4.txt` | 280 | news, Pakistan, sports, shopping, food |
| `search/seeds5.txt` | 48 | **new this round**: the domains from the coverage brief that were missing |

643 seed lines, 631 of them unique, covering **379 distinct hosts**.

### Seed audit against the brief

The brief listed 66 named domains. Before this round, **19** of them were in a
seed list. `seeds5.txt` added the other **47**, so all 66 are now seeded — which
still says nothing about whether they are indexable. Read on.

## Domain-by-domain result

Generated from `xiro-search coverage` on the shipped index; the same rows are
committed as `search/eval/crawl-coverage.json` (231 hosts with pages, 148 hosts
that produced nothing and why). `Pages indexed` is
the number of documents stored for that domain (including sub-domains such as
`doc.rust-lang.org`); `Outcome` is the dominant response recorded for the
domain when nothing could be stored. A domain with a page count is not
necessarily well covered — `gitlab.com` at 1 page is indexed, not covered.

| Domain | Pages indexed | Outcome |
|---|---|---|
| **TECHNOLOGY & PROGRAMMING** | | |
| github.com | 25 | indexed |
| gitlab.com | 1 | indexed (front page only) |
| stackoverflow.com | 0 | **http 403 Forbidden** |
| developer.mozilla.org | 109 | indexed |
| www.w3schools.com | 35 | indexed |
| docs.python.org | 88 | indexed |
| rust-lang.org | 165 | indexed |
| docs.rs | 25 | indexed |
| learn.microsoft.com | 108 | indexed |
| developer.android.com | 1 | indexed (front page only) |
| **REFERENCE** | | |
| en.wikipedia.org | 550 | indexed (host cap) |
| en.wiktionary.org | 64 | indexed |
| www.britannica.com | 0 | **http 403 Forbidden** |
| archive.org | 2 | thin — front page plus `web.archive.org`; the rest is non-HTML |
| www.gutenberg.org | 75 | indexed |
| openlibrary.org | 47 | indexed |
| **COMMUNITIES** | | |
| www.reddit.com | 0 | **robots.txt disallow** |
| news.ycombinator.com | 7 | partial — later requests got 429/503 |
| www.quora.com | 0 | **robots.txt disallow** |
| medium.com | 0 | **http 403 Forbidden** |
| **VIDEO** | | |
| www.youtube.com | 4 | JS-only — no transcript in HTML |
| vimeo.com | 0 | front page fetched, no indexable text (video player shell) |
| www.twitch.tv | 1 | JS-only app shell |
| **NEWS** | | |
| www.bbc.com | 25 | indexed |
| www.bbc.co.uk | 25 | indexed |
| www.cnn.com | 1 | indexed (8.2 MB front page, then JS links) |
| www.reuters.com | 0 | **robots.txt disallow** |
| apnews.com | 0 | **http 403 Forbidden** |
| www.npr.org | 0 | connection refused from build host |
| www.aljazeera.com | 25 | indexed |
| www.theguardian.com | 25 | indexed |
| **EDUCATION** | | |
| www.khanacademy.org | 1 | JS-only app shell |
| www.coursera.org | 19 | indexed |
| www.edx.org | 25 | indexed |
| ocw.mit.edu | 16 | indexed |
| openstax.org | 1 | JS-only app shell |
| **SCIENCE** | | |
| www.nasa.gov | 106 | indexed |
| www.esa.int | 25 | indexed |
| www.noaa.gov | 0 | **http 403 Forbidden** on the apex; see note |
| pubmed.ncbi.nlm.nih.gov | 14 | partial — most requests throttled |
| arxiv.org | 125 | indexed |
| www.nature.com | 0 | **http 503** (rate limited) |
| www.science.org | 0 | **http 403 Forbidden** |
| **GAMING** | | |
| www.minecraft.net | 0 | connection refused from build host |
| www.roblox.com | 1 | JS-only app shell |
| store.steampowered.com | 17 | indexed |
| www.ign.com | 25 | indexed |
| www.pcgamer.com | 21 | indexed |
| minecraft.wiki | 50 | indexed |
| **PAKISTAN** | | |
| www.dawn.com | 23 | indexed |
| www.geo.tv | 49 | indexed |
| arynews.tv | 25 | indexed |
| tribune.com.pk | 50 | indexed |
| propakistani.pk | 24 | indexed |
| www.thenews.com.pk | 25 | indexed |
| **SPORTS** | | |
| www.espn.com | 0 | **http 202 challenge page** — JS wall |
| www.cricbuzz.com | 0 | **http 403 Forbidden** |
| www.fifa.com | 1 | JS-only app shell |
| www.icc-cricket.com | 23 | indexed |
| **SHOPPING** | | |
| www.ebay.com | 0 | **http 403 Forbidden** |
| www.etsy.com | 0 | **http 403 Forbidden** |
| www.walmart.com | 13 | indexed |
| www.aliexpress.com | 1 | JS-only app shell |
| **FOOD** | | |
| www.allrecipes.com | 0 | **http 403 Forbidden** |
| www.bbcgoodfood.com | 58 | indexed |
| www.seriouseats.com | 0 | **http 403 Forbidden** |

Note on `noaa.gov`: the apex host answers `403`, but the agency's content lives
on sub-domains, and this build indexed **101 pages across `cpc.ncep.noaa.gov`,
`gml.noaa.gov`, `mag.ncep.noaa.gov` and `digital.weather.gov`**.

### Summary of the domain list

Counted over the 66 named domains:

| Result | Domains |
|---|---|
| Indexed with real depth (>20 pages) | **30** |
| Indexed thinly (1–20 pages) | **17** — gitlab 1, developer.android 1, archive.org 2, youtube 4, hacker news 7, twitch 1, cnn 1, khanacademy 1, coursera 19, ocw.mit 16, openstax 1, pubmed 14, roblox 1, steampowered 17, fifa 1, walmart 13, aliexpress 1 |
| Blocked by `robots.txt` | **3** — reddit, quora, reuters |
| Refused with `403`/`503` (site policy or anti-bot) | **12** — stackoverflow, britannica, medium, apnews, noaa (apex), nature, science.org, cricbuzz, ebay, etsy, allrecipes, seriouseats |
| JavaScript-only / empty shell | **2** — espn (202 challenge), vimeo (player shell) |
| Network unreachable from the build host | **2** — npr.org, minecraft.net |

That table is the honest headline of this round: **roughly one in three of the
popular domains the brief named cannot be indexed by an HTML crawler at all.**
The next two sections explain each group.

## Why some sites are not indexed

### `robots.txt` says no
`reddit.com`, `quora.com` and `reuters.com` disallow the paths a crawler would
need. XIRO Search honours the file and stops. The `coverage`
command lists these hosts with the `robots` outcome, and the frontier keeps the
blocked URL so a later run does not hammer it.

### The site refuses the request
Ten of the named hosts answer `403 Forbidden` to a plain HTML client, and
`nature.com` answers `503`. These are content-delivery/anti-bot policies:
Cloudflare-style challenges, bot fences, or a blanket "no automated clients".
Faking a browser user agent and solving a challenge is exactly the kind of
bypass this project does not do — the sites would be back in the index the day
their operators publish a crawlable sitemap or permit a declared crawler.

### JavaScript-first sites
`youtube.com`, `twitch.tv`, `khanacademy.org`, `openstax.org`, `roblox.com`,
`fifa.com`, `aliexpress.com`, `vimeo.com` and `espn.com` serve a shell whose text
is created by script — the front page is fetched, and there is nothing in the
HTML to index beyond a title. XIRO Search's crawler reads HTML; it does not run a browser. YouTube
in particular yields four pages (the shell) and no video text, because video
transcripts are fetched by the page's own JavaScript.

**Consequence for the product:** a query whose best answer lives only inside
such a site falls back to the existing web-fallback setting
(`searchWebFallback`), and the in-product messaging says "search the web" rather
than pretending the local index has an answer. Nothing in the UI claims these
domains are covered.

### Sites that need a different crawl policy
`cnn.com`'s front page is 8.2 MB of HTML; it used to be rejected as "too large"
and now gets indexed (the body reader stops at 10 MB and parses the first 3 MB),
but its article links are injected by script, so only one page lands. `npr.org`
and `minecraft.net` did not complete a TCP connection from the build host at
all — a network-path problem, not a policy problem, and it would need a re-run
from a different network to confirm.

## What changed in the crawler this round

| Change | Why it matters (measured) |
|---|---|
| **Sitemap discovery** from `robots.txt` (`Sitemap:` lines only) | the single biggest lever: 2 030 extra URLs queued in 159 s, which is how `learn.microsoft.com`, `arxiv.org` and `w3schools` reached 100+ pages |
| **Trap filter** — 22 path patterns (`/login`, `/cart`, `/account`, `/search`…) and 10 query patterns (`?q=`, `?page=` beyond 3, `replytocom`, calendar paging) | stops the crawler spending its budget on infinite calendars and search-result pages |
| **`rel=canonical` handling** | 986 near-duplicate pages collapsed into 4 598 indexed documents instead of being stored twice |
| **Bounded body read (10 MB cap, 3 MB parsed)** | news front pages are indexed instead of skipped as "too large" |
| **`refresh_hosts` rewritten** | host inbound scores were computed with one `LIKE '%host%'` scan of the link table *per host*; a full crawl spent longer in that final step than in the crawl. It is now a single pass and takes well under a second |
| **6 new unit tests** (traps, canonical resolution, multibyte safety, robots sitemap parsing) | the multibyte one is a real bug fix: a `rel=canonical` scan used a fixed byte window and panicked on pages containing `▶`, killing crawl workers |

## Search quality on a 120-query coverage set

`search/eval/coverage.tsv` holds 120 queries across ten categories, each with
the URL prefix a good answer should live under. It was written before the crawl
and has not been edited since, so the numbers below are held-out.

| Metric | Result |
|---|---|
| Queries | 120 |
| Zero-result queries | **0** |
| Hit@1 | 0.450 |
| Hit@3 | 0.575 |
| Hit@5 | **0.642** |
| Hit@10 | 0.675 |
| MRR@10 | 0.527 |
| nDCG@10 | 0.606 |
| Mean latency (in-process) | 3.94 ms |

| Category | Cases | No result | Hit@1 | Hit@5 | Hit@10 |
|---|---|---|---|---|---|
| Technology | 20 | 8 | 0.40 | 0.55 | 0.60 |
| Programming | 10 | 3 | 0.30 | 0.70 | 0.70 |
| Education | 10 | 1 | 0.60 | 0.90 | 0.90 |
| Gaming | 10 | 2 | 0.50 | 0.80 | 0.80 |
| News | 10 | 3 | 0.60 | 0.70 | 0.70 |
| Pakistan | 10 | 4 | 0.50 | 0.60 | 0.60 |
| Cricket | 10 | 2 | 0.50 | 0.70 | 0.80 |
| Science | 10 | 3 | 0.50 | 0.70 | 0.70 |
| Food | 10 | 3 | 0.60 | 0.70 | 0.70 |
| General | 20 | 10 | 0.25 | 0.40 | 0.50 |

The older, smaller `queries.tsv` set (39 cases) scores higher on the same
index — hit@1 0.462, hit@5 0.769, MRR 0.598, zero-result 0, 2.92 ms — because it
targets domains that are fully crawlable. The coverage set deliberately includes
queries whose expected answer sits on a blocked or JavaScript-only site.

### Before and after this round

Both indexes were built on the same machine with the same crawler binary; the
"before" build used the four original seed lists with sitemap discovery disabled
and a 3 700-page budget, which is the shape of the previously shipped index. The
"after" build is the one described above. The 120-query set is the same file in
both cases.

| | Before (4 seed lists, no sitemaps) | After (5 seed lists + sitemaps) |
|---|---|---|
| Documents | 3 177 | **5 028** |
| Sites | 194 | **231** |
| Words indexed | 5 086 164 | **7 026 951** |
| Links mapped | 118 383 | **184 117** |
| Index size | 57.0 MB | 88.7 MB |
| Crawl: fetched / indexed / duplicates | 3 709 / 2 891 / 616 | 6 012 / 4 598 / 986 |
| **Coverage set, Hit@1** | 0.250 | **0.450** |
| **Coverage set, Hit@5** | 0.317 | **0.642** |
| Coverage set, Hit@10 | 0.342 | **0.675** |
| Coverage set, MRR@10 | 0.280 | **0.527** |
| Coverage set, nDCG@10 | 0.311 | **0.606** |
| Coverage set, zero-result | 0 | **0** |
| **Original 39-query set, Hit@1** | 0.641 | **0.462** |
| Original 39-query set, Hit@5 | 0.795 | 0.769 |

The coverage set roughly doubles on every metric, which is the point of the
round: the same 120 questions are now answerable from XIRO's own index. The
older 39-query set, which was written against the small index and targetted
crawlable documentation sites, **drops at Hit@1 from 0.641 to 0.462**. That is
not hidden here: adding 58 % more documents puts new competitors above some
previously-correct first results, and that set is small enough that six queries
moving from position 1 to position 2 costs 15 points. The positions lost are
mostly navigational:

| Query | Still correct answer | What now ranks first |
|---|---|---|
| `rust programming language` | `en.wikipedia.org/wiki/Rust_(programming_language)` | an `internals.rust-lang.org` forum welcome thread whose title repeats every query word |
| `rust blog` | `blog.rust-lang.org/` | a `rustfoundation.org` guest post |
| `sqlite` | `en.wikipedia.org/wiki/SQLite` | `www.sqlite.org/tclsqlite.html` |
| `chrome developer blog` | `developer.chrome.com/blog` | `web.dev/blog` |

Two ranking rules were implemented, measured on both indexes and **reverted**
because they made this worse:

| Candidate rule | Measured effect | Decision |
|---|---|---|
| Penalty for browse pages (`/category/`, `/tag/`, `/slideshows`, `/epaper`, `/lists/` …) | Hit@1 0.450 → 0.450, Hit@5 0.642 → 0.642 on the coverage set: no change at all | reverted, no evidence |
| Bonus for a page near the root of a host whose name contains the query words | 39-query Hit@1 0.462 → **0.410**, Hit@5 0.769 → **0.718** | reverted, it loses more than it wins |

The navigational losses are recorded in `docs/KNOWN_ISSUES.md` with the
measurement above so the next attempt starts from evidence instead of a guess.

### Where the misses come from

Of the 39 misses at Hit@10:

| Cause | Count |
|---|---|
| Expected domain has **no pages** in the index (403 / robots / JS / unreachable) | 26 |
| Expected domain has pages, but the page that answers the query is not among them | 13 |

The first group is a coverage problem and cannot be fixed by ranking. The
second group is where ranking still has room:

| Query | Expected | What ranked first |
|---|---|---|
| `c# async await` | learn.microsoft.com | users.rust-lang.org — `#` is stripped by the FTS tokenizer, so `c#` degrades to `c` and matches everything |
| `esports world cup` | espn.com | a page of Discord server listings, which repeat the words |
| `karachi weather forecast` | dawn.com | tribune.com.pk slide-show index, which repeats the words |
| `internet archive search` | archive.org | a dev.to post that mentions all three words in passing |

A browse-page penalty was implemented for the last two classes, measured on this
exact index, and found **neutral** (Hit@1 unchanged at 0.450, Hit@5 unchanged at
0.642), so it was reverted rather than shipped on a hunch. The `c#` miss is a
tokenizer limitation and needs an index-time alias (`c#` → `csharp`, `c++` →
`cpp`, `f#` → `fsharp`) plus a re-crawl; it is recorded as a known issue.

### Latency

Measured on the shipped index (88.7 MB) with a freshly started daemon, and on the
smaller "before" index with an identical run for comparison:

| Path | Before (57.0 MB) | After (88.7 MB) |
|---|---|---|
| In-process eval, 120 distinct queries | — | 3.94 ms mean |
| In-process bench (`bench`, 50 queries) | 2.44 ms mean | 3.16 ms mean, ~7 results/query |
| HTTP daemon, repeated queries (answer cache, n = 200) | 0.38 ms mean | **0.35 ms** mean, p50 0.33, p95 0.49 |
| HTTP daemon, 120 distinct queries | 4.37 ms mean | **4.48 ms** mean, p50 4.36, p95 8.03 |
| Daemon RSS with the index open | 3.1 MB | **3.1 MB** |

A 56 % larger index costs about 2.5 % on distinct-query latency and nothing on
the repeated path, and it does not raise the daemon's resident size — the index
is never loaded into memory, only paged through an 8 MB SQLite cache.

## Limitations, stated plainly

1. **HTML only.** No JavaScript is executed. Any site whose text arrives by
   script is at best partially indexed; the domain table marks those cases.
2. **No bypassing of any kind.** 403/202/503 responses, `robots.txt` disallows,
   paywalls, CAPTCHAs and login walls are all terminal for the crawler.
3. **Per-host caps are real.** `en.wikipedia.org` stops at 550 pages, `arxiv.org`
   at 125; a broader index needs a bigger page budget, not a different crawler.
4. **Sitemap budget.** The sitemap pass is capped at 150 s so a build cannot hang
   on one slow host; hosts that were not reached in that window contribute only
   what link-following found.
5. **Freshness.** News pages carry a publication date and are scored with a
   45-day half-life, but nothing re-crawls them on a schedule yet — a new build
   is what refreshes the index.
6. **`c#`/`c++`/`f#` queries** match too broadly (see above).
7. **PDFs and video are not parsed.** Pages that link to a PDF index the link
   text, not the document.

## Reproducing this document

```bash
xiro-search crawl ...                # as shown at the top
xiro-search compact --db index.db
xiro-search stats   --db index.db
xiro-search coverage --db index.db   # per-host pages / robots / errors / notes
xiro-search coverage --db index.db --json search/eval/crawl-coverage.json
xiro-search eval    --db index.db --file search/eval/coverage.tsv
xiro-search eval    --db index.db --file search/eval/coverage.tsv --json r.json
xiro-search bench   --db index.db --file search/eval/coverage.tsv
```
