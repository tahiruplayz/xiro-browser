# Release candidate — round 9

**Commit:** `9e8732a4e634f77917498b6aef259f493e748534` (`Round 9: cloud search in the
browser, latency measured (failed), docs`), tree clean, parent `9516308`.

**Pushed:** no. `git push origin master` fails with `could not read Username for
'https://github.com'` — this environment has no credential of any kind. Remote
`origin/master` is still `fc048b1`. To publish:

```bash
git remote set-url origin https://<user>:<PAT>@github.com/tahiruplayz/xiro-browser.git
git push origin master && git remote set-url origin https://github.com/tahiruplayz/xiro-browser.git
```

**CI:** not triggered, so there is no run URL or status to report. Windows builds
and the installer can only come from CI.

**Installer:** not built. No filename, no SHA256 — a Linux sandbox cannot produce a
signed Windows MSI/NSIS bundle, and inventing one would be worse than the gap.

---

## What is in this commit

| area | change |
|---|---|
| Browser | `xiro://search?q=` results page (`src/pages/Search.tsx`, `search.css`); routed in `src/chrome/App.tsx`; `parseInternal` understands `search` and carries `q` |
| Settings | `Search → XIRO Cloud Search`: backend, endpoint, real-search connection test, fallback switch, local autostart switch — all write through the settings patch path |
| Rust core | `XiroBackend {Local, Cloud, Auto}`, cloud fields + defaults + sanitising, `SearchEngine::XiroCloud`, `InternalPage::Search`, 4 new/updated tests |
| CSP | `connect-src` allows `https://*.supabase.co` alongside loopback |
| Cloud | `0020_perf.sql`: shortlist tunable, covering index recorded as tried-and-rejected; `0009` shortlist 600 → 400 |
| Benchmark | `bench_v6.json` (run D), parity loader fixed to read both report shapes |
| Docs | `XIRO_CLOUD_BENCH.md` §11, new `KNOWN_ISSUES.md`, `cloud/README.md` |

## Quality — unchanged, as required

| run | hit@1 | hit@5 | hit@10 | MRR@10 | zero | p50 | p95 |
|---|---|---|---|---|---|---|---|
| A local | .393 | .416 | .420 | .404 | 11 | 2 ms | 8 ms |
| C round 8 | .393 | .420 | .428 | .404 | 2 | 637 ms | 1 894 ms |
| D round 9 | .393 | .420 | .428 | .404 | 2 | 1 049 ms | 2 405 ms |

257 queries, identical queries/labels/categories/scoring, whitespace split,
`without_www`. Top-1 agreement with local .626, mean Jaccard@10 .537, local-only
hits 0, cloud-only 2.

**Latency did not improve.** Phase 2 is a negative result, documented rather than
dressed up: the covering index made things no faster and bigger; the shortlist cut
is kept because it is strictly less work; the variance of the free instance
(637 vs 1 049 ms for identical output) is larger than any query rewrite achieved.
The remaining levers are an edge response cache, a paid instance, or shrinking the
term tables — round-10 work, not claimed here.

## Tests that actually ran

* `cargo test -p xiro-core` — **110 passed**, rustc 1.92.0 (installed for this).
* `cargo test --manifest-path search/Cargo.toml` — **76 passed**.
* `npx tsc --noEmit` — clean.
* `npx vite build` — succeeded (383 kB js / 114 kB gzip).
* `cloud/bench/bench_cloud.py` — 257/257 answered, 0 rate-limit retries.
* Live SQL: `EXPLAIN (ANALYZE, BUFFERS)` on the relaxed-query path; warm/cold split
  measured.

Not run: the 18-scenario failure matrix end to end, the Windows install test on a
second PC, resource measurements on the real build, Tauri bundle, CI.

## Migration status

`0001`–`0019` applied to the live project; **`0020_perf.sql` applied** (adds
`xiro_settings.shortlist = 400`) and `0009_bm25.sql` re-applied with the parameterised
shortlist. `xiro_rebuild_term_index()` was **not** needed — no term table changed.

## Install / verify

```bash
git checkout 9e8732a
export PATH=/var/tmp/rust192/bin:$PATH      # or any rustc ≥ 1.92
cargo test -p xiro-core && cargo test --manifest-path search/Cargo.toml
npm ci && npx tsc --noEmit && npx vite build
npm run tauri build                          # Windows only
```

Then in the browser: Settings → Search → XIRO Cloud Search → **Test connection**
(expect a result count and a latency), search `rust programming` from the address
bar (badge must read *XIRO Cloud*), switch the backend to *Local only* and search
again (badge must read *Local index*), then point the endpoint at a dead host with
fallback on (expect the local results plus the "Cloud search unavailable" note,
never a blank page).

## Blocked, and named as blocked

1. Push, CI run, Windows installer, installer SHA256 — no credential, no Windows.
2. Idle RAM/CPU, startup, search CPU, installer size, index size on the real build.
3. Sitemap/RSS/Atom discovery and a recrawl of the corpus.
4. The 18-scenario failure matrix on a real installation.
