# Windows pipeline audit — 2026-12-24

The workflow, both PowerShell scripts and the installer configuration were inspected
line by line. Ten problems were found and fixed. Nothing was executed on Windows:
this page records what was verified and how, and what remains untested.

## Verified without Windows

| Check | Result |
| --- | --- |
| `tools/build-windows.ps1` parses | PowerShell 7.4.6 parser, no errors |
| `tools/verify-windows.ps1` parses | PowerShell 7.4.6 parser, no errors |
| Full build flow (toolchain check → npm → search build → index pack → browser build → collection → hashes → transcript) | executed on Linux with `cargo`/`npm`/`npx`/`node` emulated by stubs; artefacts collected, hashes printed |
| `-NoInstaller` flow | same, without a bundler step; no installer expected, none reported |
| Index packing | `xiro-search compact` ran against a copy of the real 69 MB index: WAL folded, 854 documents preserved, file still 69.0 MB (already dense) |
| `verify-windows.ps1 -SearchSmoke` | started the real `xiro-search` binary on a free port, `GET /api/stats` answered in 0.3 s |
| `verify-windows.ps1` failure path | search executable removed → two `[FAIL]` lines, exit code 1 |
| `src-tauri/tauri.conf.json` | validates against the official `https://schema.tauri.app/config/2` schema (jsonschema) |
| `cargo test -p xiro-core` | 100 passed |
| `cargo test --manifest-path search/Cargo.toml` | 21 passed (after adding `compact`) |
| Workflow YAML | parses; `actionlint 1.7.7` reports no findings |
| Workflow structure | jobs `build` (16 steps) and `selftest`; every step's failure is caught |

## Problems found and fixed

1. **Artifact paths were wrong.** The browser is a member of the root workspace, so
   `cargo build` writes to `<repo>/target/release`, not `src-tauri/target/release`.
   The upload step pointed at the latter and would have failed with
   `if-no-files-found: error`. The build now collects everything into
   `artifacts/windows/` and the workflow uploads that.
2. **The search engine was never where the verifier looked.** `build-windows.ps1`
   staged it into `src-tauri/bin/`, but `verify-windows.ps1` looked only in
   `target/release`. Verification now searches the same three locations the engine
   searches (beside the browser, `resources/`, `bin/`), and the build copies the
   staged files next to the browser so a build-directory run works.
3. **A missing index would have failed the build.** The bundle resources are
   mandatory, but a fresh clone has no `search/data/search.db` (it is git-ignored).
   The build now generates a valid empty index with `xiro-search stats --db`, and
   warns that results will be empty until a crawl runs.
4. **An interrupted crawl's pages were left behind.** The index's write-ahead log
   (`search.db-wal`) is written next to the database, and only the main file was
   copied — potentially shipping an index without its newest pages. Added
   `xiro-search compact`, which folds the log in and rebuilds the file; the build
   runs it on a copy so the developer's index is untouched.
5. **Rust was pinned to 1.92.** The repository declares `rust-version = "1.92"`, but
   the lockfile was resolved with a much newer compiler; pinning the older release
   risks resolution failures. The workflow now uses `stable` and prints the version.
6. **The Docker-style cache mapping was wrong**, for the same reason as (1):
   `src-tauri -> target` now reads `. -> target`, and `cache-on-failure` is enabled so
   a cancelled run still saves progress.
7. **Failures produced no evidence.** Both scripts now write transcripts to
   `build-logs/`, the workflow uploads them on every run (including failures) and
   prints the last 200 lines of each inside a collapsed log group. A missing
   installer or an empty artifact folder now throws with an explicit message.
8. **`-SkipSearch` was broken**: it called `Resolve-Path` on a folder that may not
   exist. It now checks for the staged executable and fails with a clear message.
9. **PowerShell would not notice a failed native command on its own.** Every
   `npm`/`cargo`/`npx` call is wrapped so a non-zero exit stops the build with the
   programme's name and exit code; `npm ci` is strict in CI and only falls back to
   `npm install` on a developer's machine.
10. **The verifier's DLL check could fail a good build.** It is now informational
    (WebView2 is a system runtime; the browser ships no DLLs of its own), and the
    WebView2 lookup reads three registry locations and reports instead of failing.

## Run #1 on GitHub (2026-12-24)

The repository was pushed and the workflow ran for the first time — job **build**,
run [#1](https://github.com/tahiruplayz/xiro-browser/actions/runs/51606020682).

| Step | Result |
| --- | --- |
| Set up, checkout, Node, Rust, cache | ok |
| Test the platform-independent core | ok |
| Test the search engine | ok |
| Install JavaScript dependencies, type check | ok |
| **Build the browser, the search engine and the installer** | **failed after ~18 minutes** |
| Verify, list, upload | not reached |
| Self-test job | skipped (needs the build) |

So the pipeline itself works up to the point where the browser crate is compiled — the
part that has never been compiled before. The failure is in the Rust build of
`src-tauri`, not in the workflow, the installer configuration or the packaging.

The logs could not be read back: GitHub requires a login for job logs (the API answers
`403`) and for artifact downloads (`401`), and this environment has no GitHub
credentials. Two things follow from that:

* `build-logs` was only 1 KB — the transcript did not capture the compiler output.
  Both scripts now write one file per native step under `build-logs/steps/`, tee the
  combined stdout and stderr into it, print the last 40 lines when a step fails, and a
  `trap` writes `BUILD FAILED: …` plus the tail of the current step log.
* a failed run now publishes `build-logs/` to an orphan branch `ci-logs`, which
  `raw.githubusercontent.com` serves without a login, so a failure can be read without
  anyone copying a log by hand.

### Run #2 (2026-12-24, commit 5e94962) — the log worked

The logging fix paid off: the run published `build-logs/` to the `ci-logs` branch and
the compiler's messages were readable without a login. The build failed in **2 m 16 s**
(the dependency cache was warm, so it reached our own code immediately) with six
errors, all in the engine — code that had never been through rustc:

| Error | Where | Cause |
| --- | --- | --- |
| `E0433` ×4 | `engine/mod.rs:380,481,484,487` | `mod search_service;` was never declared, though the file existed and was used |
| `E0599` | `engine/commands.rs:223` | `Command::RunImport` was missing from the protocol enum — the *interface* already sent `runImport` |
| `E0308` | `engine/commands.rs:249` | `&str` pushed into `Vec<String>`: needs `.to_string()` |
| warning | `engine/import_host.rs:36` | needless `mut` |

All six are fixed, and the wire format of the new command is now pinned by a test
(`run_import_uses_the_wire_format_the_interface_sends`, 101 core tests passing).

### Run #3 (2026-12-24, commit a09277d) — the build passed

Every step of **Build, package and verify** succeeded: core tests, search tests,
type check, `tools/build-windows.ps1`, `tools/verify-windows.ps1 -SearchSmoke`,
the artifact listing and the upload. Artifact `xiro-browser-windows` is 13,014,855
bytes and contains the browser, the search engine, the index and the NSIS installer.

That is the first Windows executable this project has ever produced by compilation on
Windows. It has still not been **installed and used** on a Windows desktop by a person.

Two things were wrong and are fixed in the commit after a09277d:

* the log publish step reported success but pushed nothing: `GITHUB_TOKEN` is not an
  environment variable in a workflow unless the step declares it. The step now takes
  `env: GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}` and throws if the push fails, so a
  silent no-op cannot happen again.
* the self-test job's report and the browser's own log stayed inside an artifact that
  needs a login. The job now publishes them to `ci-logs-selftest`.

**Self-test on Windows: failed (exit code 1).** The job is `continue-on-error`, so the
build is unaffected. The browser started, produced a report and reported failing
cases; which cases, and why, is not yet known — the report is inside an artifact this
environment cannot download. It is the next thing to read.

### Run #4 (2026-12-25, commit 5e69131) — build green, self-test 32/33

Both log branches published correctly this time (`ci-logs` and `ci-logs-selftest`),
which is how the compiler output and the self-test report below were read without a
login. Build artifacts, with the hashes the build printed:

| File | Size | SHA-256 (first 16) |
| --- | --- | --- |
| `xiro-browser.exe` | 14,051,328 | `4A9DEED05C2C23B3` |
| `xiro-search.exe` | 6,107,136 | `A0C78208836F5A62` |
| `xiro-search-index.db` | 100 KB (empty) | `34AB78DB5B048A44` |
| `XIRO BROWSER_0.1.0_x64-setup.exe` | 5.0 MB | `600A44EC7ADDF0EF` |

`verify-windows.ps1 -SearchSmoke` passed against those files: search engine answered
`/api/stats` in 0.5 s on a free port. The self-test job again exited 1 — see
[TEST_RESULTS.md](TEST_RESULTS.md) for the one failing case, now fixed.

## What only a Windows run can confirm

* That the browser crate compiles at all — it has not been built since 2026-12-24.
* That `xiro-browser.exe` starts, that its windows drag and resize, and that
  `xiro-search.exe` is found and started from an installed copy.
* That the NSIS installer places all three files and that the first run copies the
  index into `%LOCALAPPDATA%\com.xiro.browser\`.
* Cookie import and the sign-in claim, which must be checked site by site.

Until a run of this workflow or of `tools/build-windows.ps1` on Windows has finished
green, no document in this repository may say the Windows build passed.
