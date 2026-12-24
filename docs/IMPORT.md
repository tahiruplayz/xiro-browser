# Importing data from another browser

XIRO can read Chrome, Edge, Brave, Vivaldi, Chromium and Firefox profiles on the
same Windows account and copy parts of them into the current XIRO profile.
Settings → **Import browser data** runs the wizard: detect → browser → profile →
categories → import → report.

The reading code lives in `crates/xiro-core/src/import.rs` (platform-independent,
unit-tested against synthetic profiles), the Windows-specific parts — DPAPI and
the profile locations — in `src-tauri/src/engine/import_host.rs`.

## What actually moves

| Category | Chromium (Chrome, Edge, Brave, Vivaldi) | Firefox | Applied by XIRO today |
| --- | --- | --- | --- |
| Bookmarks and folders | `Bookmarks` JSON (`roots.bookmark_bar`, `other`, `synced`) | `places.sqlite` (`moz_bookmarks`) | **Yes** — into a new folder named for the source |
| History with visit times | `History` → `urls.last_visit_time` | `places.sqlite` → `moz_places.last_visit_date` | **Yes** — original timestamps kept |
| Saved passwords | `Login Data` → `logins.password_value` (`v10`/`v20`) | `logins.json` sealed by NSS (`key4.db`) | **Read and decrypted, not stored** — XIRO has no credential vault in this build |
| Cookies (and therefore sessions) | `Network/Cookies` → `encrypted_value` (`v10`/`v20`) | `cookies.sqlite` (plain text) | **Read and decrypted, not applied** — needs the WebView2 cookie API (see below) |
| Autofill entries, saved addresses | `Web Data` | — | Read and counted; not applied |
| Open tabs | Binary `Current Session` / `Sessions/*` | `sessionstore-backups/*.jsonlz4` | Not readable; reported as such |
| Default search engine | `Preferences` → `default_search_provider_data` | `prefs.js` | Shown for information; XIRO keeps its own |

Nothing is uploaded. The profile files are copied to the temporary folder, opened
read-only, and the copy is deleted immediately afterwards, so the other browser's
own database is never locked or modified. No password, cookie value or session
blob is ever written to the log.

## Session migration: what is possible and what is not

A website keeps you signed in with a cookie. Moving that cookie is the only
legitimate way for a browser to carry a session across, and it depends entirely on
how the source browser sealed it.

**Chromium `v10` (Chrome/Edge/Brave up to the versions that still use it).**
The cookie is AES-256-GCM encrypted. The AES key lives in `Local State`, itself
sealed with Windows DPAPI for *your* Windows account. While you are logged in,
that key can be unwrapped by any process running as you — including XIRO, and
including any malware on the machine. XIRO implements this scheme exactly
(`open_sealed` in `import.rs`, tested against real AES-GCM vectors) and can
therefore decrypt those cookies and passwords. This is as secure as the Windows
account itself: if the account is compromised, the browser's own saved logins are
too.

**Chromium `v20` (Chrome 127+, Edge and Brave since 2024).** App-bound encryption.
The key is held by a service that validates the *signature of the calling
executable*, so only that browser can decrypt its own cookies. There is no
supported or unsupported trick around it — the protection is enforced by Windows,
not by obscurity. XIRO counts these cookies, names them in the wizard, and never
pretends they moved. The legitimate alternatives are:

1. Sign in again on the affected sites. With the password imported (or typed), this
   takes seconds and produces a *fresh* session bound to XIRO's own storage.
2. Use the site's "remember me" / device-pairing flow on the new browser.
3. Keep using the other browser for accounts you cannot re-authenticate.

**Firefox.** Cookies are stored unencrypted and are importable. Passwords are
sealed with NSS (`key4.db`), which needs the NSS library and the profile's primary
password; XIRO reports them as unreadable rather than attempting a half-measure.
The supported route is Firefox → `about:logins` → **Export passwords** (CSV), and
keep that file somewhere safe.

### Why cookies are read but not applied in this build

Writing a cookie into XIRO means calling `ICoreWebView2CookieManager` on the live
web profile. The decryption half is finished and tested; the injection half needs
native WebView2 code that could not be compiled or exercised in the environment
this build was produced in (see `KNOWN_ISSUES.md`). Shipping an untested call that
silently drops cookies would be worse than saying plainly that it is missing, so
the wizard states it instead: cookies are read, counted, and *not* applied.

## Report accuracy

The report counts rows that were written to the profile database, not rows that
were found. Its wording is fixed in `Report::explain` and always includes:

* the number of bookmarks, folders and history entries copied;
* how many app-bound cookies stayed behind and why;
* one sentence that says XIRO does not claim any site stays signed in until the
  user sees it.

Tests (`crates/xiro-core/src/import/tests.rs`) cover detection, bookmark trees with
nested folders, history ordering and timestamp conversion, `v10` decryption with
the correct key, refusal with a wrong key, `v20` counting, Firefox plaintext
cookies, NSS password handling, partial imports, double imports, and the wording of
the report.
