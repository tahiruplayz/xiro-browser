# Performance work: what was changed and what it is worth

Two rules shaped this round:

1. **Nothing was optimised that could not be measured.** The baseline is in
   [PERFORMANCE_BASELINE.md](PERFORMANCE_BASELINE.md) and the same probe runs on
   every CI build; the numbers are in
   [PERFORMANCE_BENCHMARKS.md](PERFORMANCE_BENCHMARKS.md).
2. **No feature was removed to make a number look better.** Tab suspension,
   the search sidecar, the widgets, the wallpapers and the fallback are all still
   there and all still tested; what changed is how often and how eagerly they do
   work.

The short version: XIRO's own process was never the memory problem (8.8 MB of
the 122 MB a two-tab window uses), so the work went into *not doing things* —
fewer wake-ups, fewer repeated requests, nothing rendering in a hidden window,
and memory that is given back sooner when the machine needs it.

---

## 1. Wake-ups: less work per second, everywhere

| Change | Before | After | File |
|---|---|---|---|
| Housekeeping tick | 1 s always | 1 s while loading/downloading/suspending, **2 s when idle** | `engine/mod.rs`, `engine/dispatcher.rs` |
| Search service health probe | loopback request **every second, forever** | 1 s while starting → **15 s** when stable → **30 s** when the service is not our child | `engine/search_service.rs` |
| Search plan settings clone | every second | only when the tick actually needs it (`wants_fast_tick`) | `engine/mod.rs`, `engine/search_service.rs` |
| System widget poll | every 2 s, hidden or not | **every 5 s, only while visible**, immediate refresh on return | `pages/newtab/Widgets.tsx`, `shared/visibility.ts` |
| Clock | 1 s interval, hidden or not | stopped while hidden, resynchronised on return | `pages/newtab/Widgets.tsx` |
| Animations in a hidden window | kept running | `animation-play-state: paused` via `:root[data-hidden]` | `motion.css`, `src/main.tsx` |
| Video wallpaper | decoded while minimised | paused with the window, resumed where it was | `pages/NewTab.tsx` |
| Address-bar suggestions | one IPC call **and one SQLite query per keystroke** (a 14-letter query = 14 queries, 13 answers thrown away) | one query once typing pauses for 60 ms | `chrome/AddressBar.tsx` |

The probe cadence matters more than it looks: at baseline the browser and the
search sidecar each woke up once a second for the lifetime of the window, and
every one of those was a TCP connection plus an HTTP request through axum. Twenty
minutes of an idle browser meant 1 200 requests; it now means about 80.

## 2. Memory: budgets, and giving memory back sooner

* **The favicon cache in the search sidecar is bounded by bytes as well as count**
  (`search/src/server.rs`): 400 icons and 24 MB, oldest dropped first. It used to
  hold up to 2 000 icons of up to 512 KB each with no byte limit — a long session
  could have held most of a gigabyte.
* **The search sidecar's SQLite page cache is bounded to 8 MB**, down from
  64 MB (`search/src/db.rs`). The index is read through a memory map, and the
  measured resident set of the service with the shipped 68 MB index open is
  **3.2 MB** — the 64 MB limit was headroom for a machine XIRO does not target.
* **Battery halves the memory saver's time limits**
  (`engine/memory.rs`): a hidden tab is asked to lower its memory target after
  5 s instead of 10 s and is suspended at half the profile's limit. Reloading a
  tab costs less than keeping a laptop's working set hot.
* **Memory pressure drops a tab early.** When Windows reports under 512 MB free
  or under a tenth of physical RAM, one hidden, non-audio, non-pinned tab that
  has been out of sight for 45 s is discarded on that tick — instead of waiting
  for the profile's two-hour limit. One per tick, so the UI thread never tears
  down four renderers at once.
* Untouched by design: audio-playing, loading, pinned, downloading, prompting and
  XIRO-internal tabs are never suspended or discarded (`busy` / `droppable` in
  `engine/memory.rs`), and the selected tab of a window never is either.

## 3. Latency: the same answers without the round trip

| Change | Effect |
|---|---|
| Search answers cached in the sidecar (64 entries, 120 s) | repeated queries **3.11 ms → 0.53 ms** per HTTP request, measured over the 8 queries the browser actually repeats |
| The ranking statement is compiled once (`prepare_cached`) | no per-query compile for the common shape |
| Address-bar fallback question memoised in the engine (64 entries, 5 min) | pressing Enter twice costs **no socket on the UI thread** |
| `ensure_vocab` no longer looked up on every request | one `sqlite_master` query less per search |

## 4. What was deliberately *not* done

* **No WebView2 process count or feature flags were disabled.** Site isolation,
  the GPU process and the sandbox are why the renderers cost what they cost; a
  `--renderer-process-limit` or a disabled GPU would trade security and
  compatibility for a number, which this task forbids.
* **`mmap_size` was left as it was.** A memory map makes the index *look* bigger
  in RSS while touching no more of it; the measured service RSS is 3.2 MB, so
  there is nothing to gain and a misleading number to lose.
* **The sidecar is not unloaded when idle.** Restarting it costs more than the
  idle probe it saves, and search would then be cold exactly when it is used.
* **The crawler is not throttled by "active browsing".** Crawling happens at
  build time, never in the running browser (see `tools/build-windows.ps1`); a
  runtime pause switch would be dead code that looks like a feature. The
  concurrency, delay and page budgets are the documented knobs, and they are
  covered in [XIRO_SEARCH.md](XIRO_SEARCH.md).
* **No React tree was rewritten on a hunch.** The measured toolbar→engine path is
  1.08 ms; without a profile showing React on the critical path, a rewrite would
  be risk without evidence.

## 5. Status of each change

| Change | Verified how | Status |
|---|---|---|
| Adaptive tick | compiles, shipped in the CI build; wake-up count is code-level | **implemented, not isolated by a benchmark** (idle CPU is under the 0.5 % resolution of the counter) |
| Health-probe backoff | self-test's `memory_saver` and search cases still pass with the service starting and being probed | **implemented and exercised** |
| Battery / pressure memory saver | self-test `memory_saver` case (discard + restore) passes | **implemented, exercised; battery and pressure paths are not simulated on CI** |
| 8 MB page cache | local `bench` over the shipped index; service RSS 3.2 MB | **measured** |
| Answer cache | local HTTP loop, 200 requests | **measured: 3.11 → 0.53 ms** |
| Statement cache | included in the same local runs (bench 2.11 → 2.18–2.74 ms, i.e. within noise) | **measured, no visible change** |
| Fallback memo | compiles and the fallback behaviour is unchanged in the self-test | **implemented, not isolated** |
| Visibility-aware widgets, paused wallpaper, paused animations | `npm run typecheck`, `vite build`, and a headless render of the New Tab page | **implemented; effect on a hidden window is not directly measurable from CI** |
| New `performance` self-test case | runs on every build, 36/36 cases pass | **measured, baseline and after** |
| Favicon cache bound | `cargo test` in `search/` 21 passed; the bound is a byte count in one function | **implemented, not isolated by a benchmark** |

The measured results are in [PERFORMANCE_BENCHMARKS.md](PERFORMANCE_BENCHMARKS.md),
and the honest summary is:

* **Measured and reproducible:** repeated search queries went from 3.11 ms to
  0.53 ms per request on the same machine and index.
* **Counted, not timed:** the work the browser does per idle minute — health
  probes 60 → 4, housekeeping ticks 60 → 30, suggestion queries one per keystroke
  → one per typing pause, and nothing at all polled, animated or decoded while
  the window is hidden.
* **Bounded, not measured:** two caches that could grow without limit (favicons
  up to ~1 GB, and the fallback question per search) are now fixed budgets.
* **Not claimed:** "lower idle RAM" and "lower idle CPU" as percentages. Four runs
  of the same build differ by more than the change does (five tabs: 207.9 –
  215.6 MB), so the numbers cannot support the claim. The tables show that plainly
  instead of picking the flattering run.
* **Unverified on the target hardware:** the battery and memory-pressure rules are
  the changes most likely to matter on an 8 GB laptop, and CI cannot simulate a
  battery or an exhausted machine.

### Known limits of these measurements

* The runner is a 4-vCPU, 16 GB GitHub Windows machine, not an 8–12 GB laptop
  with Intel integrated graphics. Absolute numbers will differ on the target
  hardware; the *direction* and the code paths are the same.
* The load is XIRO's own loopback pages. Heavy sites (video, long feeds) are
  covered by the `real_sites` case for correctness, not for memory measurement.
* A three-second idle window cannot resolve CPU below 0.5 % of a core, so "idle
  CPU went down" is deliberately **not** claimed. The claim is about work
  avoided: probes, polls and timers, each counted above.
* Long-session memory growth is covered by the `leak` case ("Repeated
  create/close does not leak", host trend 6 KB per cycle at baseline) rather than
  by a multi-hour soak test, which CI cannot run.
