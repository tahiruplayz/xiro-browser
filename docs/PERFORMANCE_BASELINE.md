# Performance baseline

Everything here was measured before any optimisation was written, with the same
program, on the same machine, in the same state. It exists so that the work in
[PERFORMANCE_OPTIMIZATION.md](PERFORMANCE_OPTIMIZATION.md) can be checked instead
of believed.

## How it was measured

The measurement is part of the product: a self-test case called **"CPU, memory and
latency measurements"** (`performance` in `src-tauri/src/selftest/cases.rs`). It
runs on every Windows CI build, after 35 other cases have exercised the browser,
and it records:

| What | How |
|---|---|
| Host memory | `GetProcessMemoryInfo` → private bytes of `xiro-browser.exe` |
| WebView2 memory | `ICoreWebView2Environment8::GetProcessInfos` → the private bytes of every process in the browser, summed |
| Cost of a hidden tab | the same total with two tabs open and again with five, divided by the three tabs added |
| Idle CPU | `GetProcessTimes` on our own process, sampled at both ends of a three-second window |
| Toolbar → engine latency | the *real* path: 40 sequential `browser_query` calls timed with `performance.now()` inside the toolbar's own JavaScript, so serialisation and the IPC hop are included |
| Tab switch | 20 `activateTab` round trips through the engine |

The runner is GitHub's hosted Windows image: **4 logical processors, 16 378 MB
RAM, WebView2 158.0.4370.61, Windows build 26100**. It is neither the target
8–12 GB laptop nor the target desktop; it is simply a fixed machine that both
runs share, which is what makes the comparison meaningful. The tabs are XIRO's
own loopback test pages, not a heavy site: they are a *repeatable* load, not a
*punishing* one.

Search-engine numbers come from the release build in the Linux sandbox, over the
shipped 68 MB index (3 763 pages / 259 hosts):

| Check | Command | Result |
|---|---|---|
| Ranking latency, 60 distinct queries | `xiro-search bench --queries 60` | **2.11 ms** mean, 7 results per query |
| HTTP latency, 200 requests over 8 repeated queries | `curl`-equivalent loop against `serve` | **3.11 ms** mean, p50 2.74 ms, p95 5.56 ms |
| Service memory with the index open | `/proc/<pid>/status` | **3.2 MB** resident (the index is *not* read into RAM) |

## Baseline, run #18 (commit 178182a, 2026-12-25)

Recorded by the case above, quoted from the self-test report:

| Measurement | Value |
|---|---|
| Host process, private | **8.82 MB** |
| WebView2 processes, private (2 tabs open) | **122.43 MB** |
| WebView2 processes, private (5 tabs open) | **211.20 MB** |
| Added cost of one hidden tab | **22.19 MB** |
| Process count (2 → 5 tabs) | 6 → 10 |
| Host idle CPU, 3 s window | **0.00 %** of one core (below the 0.5 % resolution of the counter) |
| Toolbar → engine query | **1.08 ms** mean, 1.20 ms p95 |
| Tab switch | **16.18 ms** mean, 20.83 ms p95 |
| Closed tabs give the memory back | 211.20 MB → 125.41 MB |

The full report is on the `ci-logs-selftest` branch as `selftest-report/report.md`.

### What the baseline says

* **Memory is dominated by WebView2, not by XIRO.** The host is under 9 MB; each
  renderer is 20–40 MB. Nothing done to the Rust side will move the multi-tab
  figure much, so tab suspension and discard thresholds are where the wins are —
  both already existed in 0.1.0 and are tuned further, not invented here.
* **Idle CPU is already at the floor this counter can resolve.** Optimising it
  further is not measurable with a three-second window; what *is* measurable is
  the amount of work that causes wake-ups (probes, polls, timers), which is
  recorded below as a count, not as a percentage.
* **Latency was already good** (1 ms per query, 16 ms per switch), so the work
  there is to keep it there while adding features, not to chase it.

### Work that was being done per second at baseline

| Source | Rate | Where |
|---|---|---|
| Engine housekeeping tick (`run_memory_saver`, session flush, search tick) | 1 /s, whether or not anything changed | `engine/mod.rs::tick` |
| XIRO Search health probe — a loopback HTTP request **and** a settings clone | 1 /s, forever, even when the service had been stable for hours | `engine/search_service.rs::tick` |
| Settings snapshot for the search plan | 1 /s | `engine/mod.rs::search_plan` |
| System widget sample (IPC + 3 Windows counters) | 1 / 2 s while the New Tab was open, **including while the window was hidden** | `pages/newtab/Widgets.tsx` |
| Clock redraw | 1 /s while the New Tab was open, hidden or not | `pages/newtab/Widgets.tsx::useNow` |
| Video wallpaper decode | continuous, even when minimised | `pages/NewTab.tsx` |
| CSS animations | continuous in a hidden window | `motion.css` |
| Address-bar search fallback question (loopback request on the UI thread) | once per query, every time, never remembered | `engine/mod.rs::resolve_in` |
| SQLite page cache in the search sidecar | up to **64 MB** | `search/src/db.rs` |
| Search statement compilation | once per query (not cached) | `search/src/search.rs` |
