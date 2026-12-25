# XIRO Search — navigational answers

Typing a website's name into XIRO Search used to return pages that merely
*mention* it. `youtube` returned W3C accessibility video pages; `github`
returned the Rust blog and Tauri docs. The cause was not a ranking bug: those
sites cannot be crawled (robots.txt, `403`, JavaScript shells — see
[XIRO_SEARCH_COVERAGE.md](XIRO_SEARCH_COVERAGE.md)), so the index had nothing
relevant to rank and bm25 filled the page with whatever contained the word.

This round adds a **navigational layer**: a curated registry of official
addresses, a narrow intent test, and a pinned "official site" result that is
labelled as an address rather than a crawled page.

## What the reader sees

| Before | After |
|---|---|
| ![youtube before](screenshots/search-youtube-BEFORE.png) | ![youtube after](screenshots/search-youtube.png) |
| ![github before](screenshots/search-github-BEFORE.png) | ![github after](screenshots/search-github.png) |

Both pairs are real screenshots of the results page served by `xiro-search
serve` over the shipped 5 028-page index, captured with Chromium at 1280×900
(`docs/screenshots/`, reproducible with the commands at the end of this file).
The "before" pictures are the previous build on the same index.

The informational path is unchanged — `how does github actions work` still goes
through the normal ranking with no card at all:
![informational query](screenshots/search-informational.png)

## How it works

1. **`search/data/sites.tsv` — the registry.** 235 sites, one per line:
   `url ⇥ title ⇥ aliases ⇥ category ⇥ blurb`. Adding a site is adding a line;
   no ranking code changes. It holds addresses and one-line descriptions only.
2. **`search/src/registry.rs`** parses that table into alias and domain maps and
   adds a small typo matcher (optimal-string-alignment distance, budget 1 below
   ten characters and 2 above, ties are rejected).
3. **`search/src/intent.rs`** decides whether a query is a destination. It is
   deliberately strict:
   - strips `open`, `go to`, `visit`, `launch`, `www.`, stray spaces and a
     trailing `website`/`site`/`homepage`/`app`;
   - the **whole** remaining query must be a registry alias, a registry domain,
     or a near miss for one;
   - any question word (`how`, `what`, `best`, `download`, `tutorial`, `vs`, …)
     or more than four words means informational;
   - `site:` queries are left to the existing filter;
   - an unknown domain is never treated as navigational.
4. **`search/src/search.rs`** ranks normally, then, for a navigational query,
   drops every candidate that is not on the official domain (or one of its
   sub-domains) and pins the official address at rank 1. `SearchResponse` gains
   `intent: "navigational" | "informational"`, and every result carries
   `source: "index" | "registry"` plus `indexed: bool`.
5. **`search/src/pages.rs`** renders the registry result as an "official site"
   card: title, address, one-line description, and either
   *"official address · XIRO also has pages from this site"* or
   *"official address · XIRO has no crawled pages for this site"*.

### Nothing is fabricated

A registry result has no snippet, no word count, no publish date and no crawl
status — `words` is 0, and the UI shows none of it. The description is the
curated one-liner from the table. The card states plainly whether XIRO holds
pages for that site. A site that refuses crawling is *reachable* from XIRO but
is never described as indexed.

## Measured effect

Same index (`/var/tmp/full/index.db`, 5 028 pages from 231 sites), same machine,
same eval harness for both sides — the "before" binary is the previous commit
built from a clean worktree. The only harness change is in the comparison
itself: `https://www.example.com/` and `https://example.com/` now count as the
same answer, and that change is applied to both sides.

| Set | Cases | Hit@1 before | Hit@1 after | Hit@5 before | Hit@5 after | MRR@10 before | MRR@10 after | Expected answer missed before | missed after |
|---|---|---|---|---|---|---|---|---|---|
| `navigational.tsv` (new) | 186 | 0.290 | **1.000** | 0.306 | **1.000** | 0.300 | **1.000** | 127 | **0** |
| `queries.tsv` (existing) | 39 | 0.513 | 0.513 | 0.795 | 0.795 | 0.637 | 0.637 | 8 | 8 |
| `coverage.tsv` (existing) | 120 | 0.467 | 0.467 | 0.642 | 0.642 | 0.539 | 0.539 | 39 | 39 |

On top of the misses, **22 of the 186 navigational queries returned an entirely
empty results page before this change** (`zero-result 22` in the harness); after
it, none do. An empty page for `youtube` was the worst version of this problem:
not a wrong answer, no answer.

The two existing sets are **bit-identical before and after**, which is the
regression test that matters: the layer only fires on whole-query brand matches.

Per category of the new set (before → after, Hit@1):

| Category | Cases | Before | After | Missed before |
|---|---|---|---|---|
| Popular international | 31 | 0.23 | 1.00 | 24 |
| Developer platforms | 25 | 0.40 | 1.00 | 13 |
| Social media | 5 | 0.20 | 1.00 | 4 |
| Gaming | 11 | 0.09 | 1.00 | 10 |
| Education | 11 | 0.45 | 1.00 | 6 |
| Reference | 13 | 0.38 | 1.00 | 8 |
| Pakistani | 18 | 0.33 | 1.00 | 12 |
| News & sport | 16 | 0.31 | 1.00 | 9 |
| Shopping | 9 | 0.22 | 1.00 | 7 |
| Food | 6 | 0.17 | 1.00 | 5 |
| Forms (`open reddit`, `youtube website`) | 9 | 0.33 | 1.00 | 5 |
| Typed domains (`github.com`) | 16 | 0.50 | 1.00 | 8 |
| Misspellings (`yotube`, `discrod`) | 16 | 0.00 | 1.00 | 16 |

The ten the brief named first — youtube, github, google, reddit, wikipedia,
roblox, twitch, discord, minecraft, steam — are all `found@1` and are asserted
in `registry::tests::brands_resolve_from_their_name`.

Latency of a navigational query on this index: 1.4 ms mean (the registry hit
short-circuits candidate retrieval for most of them), against 2.9 ms for the
informational set.

## Two labelled-answer changes in the old set

`queries.tsv` scores identically, but two of its 39 queries changed *which* page
wins, both as designed:

| Query | Before | After |
|---|---|---|
| `sqlite` | `sqlite.org/tclsqlite.html` first | official `sqlite.org/` card first, then the indexed pages |
| `rust programming language` | an `internals.rust-lang.org` forum thread first | official `rust-lang.org` card first, then the forum thread and the book |

The labels in that file were written when the best available answer was a page
in the index. With an official address available, the official address is the
answer; the previously-first page is still on the page, one line below.

## What this does not do

- **The address bar still searches.** Typing `youtube` and pressing Enter opens
  the XIRO results page, which now leads with the official site, rather than
  navigating straight to youtube.com the way Chrome does. That behaviour lives in
  `src-tauri/src/engine/`, which cannot be compiled in this container; it is
  recorded in [KNOWN_ISSUES.md](KNOWN_ISSUES.md) rather than changed blind.
- **The registry is curated, not learned.** 235 sites today. A brand that is not
  in `sites.tsv` gets the old behaviour — and that is exactly what
  `search/eval/navigational.tsv` is for: add the site, run the eval, see the
  change.
- **No content for blocked sites.** The card is an address. The snippet, the word
  count and the favicon-scale claims of the indexed results do not apply to it,
  and the UI says so.

## Reproducing

```bash
cd search && cargo test --release            # 40 tests, 13 of them new
cargo build --release
xiro-search eval --db index.db --file eval/navigational.tsv
xiro-search eval --db index.db --file eval/queries.tsv        # regression
xiro-search eval --db index.db --file eval/coverage.tsv       # regression
xiro-search serve --db index.db --port 8720   # then open /search?q=youtube
```

Adding a site:

```bash
printf 'https://www.example.org/\tExample\texample,example org\ttools\tOne line about it.\n' \
  >> search/data/sites.tsv
```
