# XIRO Search — coverage

Measured, not claimed. Every number here was produced by the run described in §1 and
can be reproduced with the commands in §5. Nothing in this document counts a URL as
indexed because it appears in a seed list.

## 1. The run

| | |
|---|---|
| seed file | `search/seeds6.txt` — **708 domains** across 11 categories |
| crawler | `xiro-search crawl` (the same binary the browser ships) |
| policy | robots.txt + crawl-delay honoured, 500 ms per-host delay, 8 concurrent hosts, depth 2, 3 sitemap pages per host, 20 s timeout |
| stopping condition | OOM-killed by the sandbox at 1 GB RAM after ~1 500 documents, not by the page budget (9 000) |
| imported | `cloud/import/export_sqlite.py` → `cloud/import/0001_import.sql` |
| term index | `xiro_rebuild_term_index()` — 3 min 09 s, 968 682 → 1 203 477 terms |

## 2. What the crawl actually produced

| | |
|---|---|
| fetched and considered | 2 262 URLs |
| **indexed** | **1 480 pages from 256 domains** |
| skipped (robots / noindex / canonical duplicate / non-HTML) | 682 URLs from 493 domains |
| failed (DNS, TLS, timeout, HTTP error) | 62 URLs from 54 domains |
| new to the cloud index | **1 269 pages, 214 new domains** |

Pages per category, from the seed list's own labels (a page counts for the category
of the seed it descends from):

| category | seeded domains | domains with ≥1 page | pages |
|---|---|---|---|
| reference | 23 | 14 | 47 |
| search | 12 | 5 | 25 |
| technology / programming | 122 | 83 | 567 |
| news | 106 | 12 | 58 |
| Pakistan / South Asia | 86 | 29 | 178 |
| education / research | 87 | 21 | 110 |
| gaming | 77 | 24 | 131 |
| shopping | 60 | 8 | 20 |
| entertainment | 54 | 17 | 93 |
| community | 48 | 34 | 179 |
| tools / product | 33 | 11 | 86 |
| **total** | **708** | **258** | **1 494** |

The totals exceed 1 480 because a few pages sit on a host that is reachable from two
categories (`bbc.com/urdu`, `gsmarena.com/pakistan`).

## 3. Cloud index after the import

| | before | after |
|---|---|---|
| pages | 5 028 | **6 297** |
| domains | 231 | **445** |
| term postings | 968 682 | 1 203 477 |
| database | 222 MB | **276 MB** of the 500 MB free tier (55 %) |

## 4. What this means, plainly

* The 1 000-domain / 10 000-page milestones were **not** reached. 445 domains and
  6 297 pages are what exists. The seed list covers the requested categories, but a
  seed is not a page.
* The largest gaps are **news (12 of 106 domains)** and **shopping (8 of 60)**. Most
  news and retail sites answer the crawler with a redirect wall, a paywall or a
  robots rule that forbids the paths that carry articles. Nothing here tries to get
  around that; those categories need a legitimate search provider (the gateway the
  Edge Function already knows how to call), not a crawler.
* Programming, community and Pakistan did well: sitemaps on documentation sites,
  forums and Pakistani news sites are open and dense, which is exactly why 567 of
  the 1 480 pages came from 83 technology domains.
* The cloud index is 55 % full. At the measured ~20 KB of term tables per page there
  is room for roughly **11 000 more pages** before the free tier's 500 MB, and the
  room shrinks as pages grow longer.

## 5. Reproducing it

```bash
# 1. crawl (needs a machine with more than 1 GB RAM for a run this size)
xiro-search crawl --db out/index.db --seeds search/seeds6.txt \
  --max-pages 9000 --per-host 8 --sitemaps 3 --delay-ms 500 --depth 2 --concurrency 8

# 2. export and import
python3 cloud/import/export_sqlite.py --db out/index.db --out out/csv --skip-links
cd out/csv && psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f ../../cloud/import/0001_import.sql

# 3. rebuild the bm25 term index (3 min for 6 300 pages)
psql "$XIRO_CLOUD_DB_URL" -c "set statement_timeout='900s'; select xiro_rebuild_term_index();"

# 4. verify it is searchable
psql "$XIRO_CLOUD_DB_URL" -c "select host, title from xiro_search_next('minecraft mods',1,5,null);"
```

## 6. Honest next step for coverage

Run the same crawl on a machine that can hold the frontier (2–4 GB is enough),
scale the seed list with sitemap roots rather than home pages, and recrawl weekly.
The crawler code does not need to change; the sandbox was the limit.
