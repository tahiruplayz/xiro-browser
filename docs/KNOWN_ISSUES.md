# Known issues

Ordered by what a reader will hit first. Nothing here is aspirational; each item
is a measured or observed limitation as of commit `HEAD` (round 9).

## Search

1. **Cloud p50 is ~1 s, and run-to-run variance exceeds any tuning done so far.**
   Identical results were measured at p50 637 ms (round 8) and 1 049 ms (round 9,
   `bench_v6.json`) on the same free-plan instance. `page_terms` is 100 MB of a
   222 MB database on ~0.5 GB of RAM, so the same query is 181 ms warm and 6.9 s
   cold. A covering index was tried and made it worse (see
   `cloud/migrations/0020_perf.sql`). Fixes that would work — response caching at
   the edge, a paid instance — are not in this build.
2. **`reditt` is a miss by design.** Two sites are one edit away (`reddit.com`,
   `redis.io`); the registry abstains, as the local engine does, instead of
   guessing. v3 guessed and happened to be right once.
3. **Two queries differ from the local engine on a single document each**
   (`best online courses for programming`, `postgres 18 features`): the cloud puts
   a different page of the same site first. Aggregate hit-rates are unaffected.
4. **Relaxation and the registry card's tail each cost an extra ranker pass**, which
   is where most of the latency went. They are kept because they are what the local
   engine does and they measurably close the gap.
5. **Freshness depends on publication dates the crawler does not always have.** A
   page with no date earns nothing rather than being assumed new — correct, but it
   means `fresh` queries stay hard until the corpus carries dates.

### 1a. Coverage is 445 domains / 6 297 pages, not 1 000 / 10 000

`docs/XIRO_SEARCH_COVERAGE.md` has the numbers and the per-category breakdown. News
and shopping are the weak categories (12 of 106 and 8 of 60 seeded domains produce
pages) because those sites block crawlers; they need a legitimate search provider,
not a workaround. The crawl itself was also OOM-killed at 1 GB in the sandbox — a
larger machine will index more from the same seed list without code changes.

## Crawler

6. **Discovery is still seed-driven in practice.** Fair claiming, bounded recrawl and
   news priority are deployed (`0018`); sitemap/RSS discovery beyond the seed list is
   not implemented, and the corpus has not been recrawled since those rules landed,
   so no coverage number in the docs moves because of them.
7. **The cloud frontier and the local crawler are separate.** `crawl_frontier` in
   Postgres has ~6 k entries; the local SQLite crawler has its own state. There is
   no live bridge; imports are batch jobs.

## Browser

8. **Windows resource measurements are missing.** Idle RAM/CPU, startup time,
   package size and installer SHA256 require a Windows build; this environment is
   Linux with no signing/install credentials. Nothing in this repository should be
   read as claiming those numbers.
9. **The Windows installer has not been built for this commit**, and CI has not run
   it: `git push` needs a credential that is not present here (see
   docs/XIRO_CLOUD_BENCH.md §8 for the one-line command).
10. **Cloud-only mode does not yet stop the local service from starting** if
    `Start XIRO Search with the browser` is left on. The settings section exposes the
    switch and explains the trade-off; the autostart decision still reads that
    switch alone. Wiring it to the backend mode is a small change that needs a
    Windows test to be honest about.
11. **Web results (`searchWebFallback`, the gateway) are not merged into the cloud
    results page.** The page requests `web=0` deliberately so a slow provider cannot
    delay it. The cloud API can return web results when a gateway is configured;
    showing them needs the attribution design finished.

## Platform / quotas

12a. **Performance modes affect the interface only.** `Performance` stops wallpaper
animations, video decoding and blur; it does not change tab sleeping (that is the
separate Memory saver setting), and no RAM comparison between modes is published,
because measuring it needs a Windows build.

12b. **The Edge response cache is in the source but not deployed.** See
`docs/XIRO_CLOUD_BENCH.md` §12.2.

12. **Free-plan ceiling:** 500 MB database (currently 222 MB, ~25 k pages at the
    measured ~25 KB/page for term tables), 500 k Edge invocations/month, project
    paused after 7 days idle, no free backups, over-quota answers HTTP 402.
13. **The project pauses after a week of no traffic.** A paused project is not a
    failure mode the browser can fix; the fallback to the local index is what keeps
    search working, and the settings section says so.
