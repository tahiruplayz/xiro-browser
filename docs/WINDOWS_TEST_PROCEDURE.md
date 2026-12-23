# XIRO Browser M1: Windows test procedure

All results so far come from Wine. This procedure is what turns them into Windows
results. It takes roughly 20 to 30 minutes.

## 0. Setup

- Windows 10 22H2 or Windows 11 (x64), with internet access.
- **WebView2 Runtime** 120.0.2210.55 or newer (preinstalled on Windows 11; see
  *Settings → Apps* for "Microsoft Edge WebView2 Runtime").
- `xiro-browser.exe`, either from `artifacts\` or built from source
  ([README](../README.md)). The artifact is unsigned: if SmartScreen appears,
  choose *More info → Run anyway*.
- Make sure `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` is **not** set, so the
  Chromium sandbox stays on.

## 1. Automated self-test

In PowerShell, in the folder that holds the exe. Do not touch the keyboard or
mouse while it runs: it sends real keystrokes.

```powershell
$a = '--data-dir=C:\xiro-m1\data', '--report-dir=C:\xiro-m1\report'

$p = Start-Process .\xiro-browser.exe -ArgumentList (@('--self-test') + $a) -Wait -PassThru
$p.ExitCode

$p = Start-Process .\xiro-browser.exe -ArgumentList (@('--self-test=persist-verify') + $a) -Wait -PassThru
$p.ExitCode

notepad C:\xiro-m1\report\report.md
```

Exit codes: `0` all passed, `1` a check failed, `2` WebView2 Runtime missing,
`3` stopped by the 15-minute watchdog.

**Expected:** 21/21 and 2/2 passed, nothing skipped, and:

- the `host:` line does not mention Wine;
- **no "NOT checked" notes** for handles, GDI objects and USER objects (Wine
  does not report these, so this is their first real check);
- "private data gone after all private tabs closed": `true`.

## 2. Painting and layout (highest priority)

A painting fault showed up under Wine and was fixed. Confirm on real hardware.

Run `.\xiro-browser.exe`, open a third site with `Ctrl+T`, then check each item.
**Fail** on any blank, black or stale area, or content overlapping the toolbar.

- [ ] Switch between the three tabs about 20 times, by mouse and `Ctrl+Tab`.
- [ ] Close the active tab with `×`, then with `Ctrl+W`.
- [ ] Minimise and restore; maximise and restore; drag-resize quickly.
- [ ] Set display scale to 150 % (or move to a monitor with another scale): the
      page still starts exactly under the toolbar and stays sharp.

## 3. Real-world behaviour

- [ ] Click into a page, then use `Ctrl+T`, `Ctrl+L`, `Ctrl+W`, `Ctrl+Tab`.
- [ ] Press the stop button on a slow-loading page: no error message appears.
- [ ] Enter `https://nonexistent.invalid`: an error page and a "Couldn't load
      page" note appear.
- [ ] A sign-in popup ("Sign in with Google" or similar) opens as a tab and
      completes.
- [ ] Download a file; upload a file through a file dialog.
- [ ] Drag a file onto an upload drop zone. Drop a file onto an ordinary page:
      it must **not** open the local file.
- [ ] Allow and deny a camera or microphone prompt.
- [ ] Sign in to a site, close XIRO, reopen it: still signed in. (Tabs are not
      restored in M1.)

## 4. Processes and crashes

In Task Manager, *Details* tab, add the *Command line* column and look at the
`msedgewebview2.exe` processes.

- [ ] Renderer command lines do **not** contain `--no-sandbox`.
- [ ] End one `--type=renderer` process of a web tab: that tab shows "This tab
      crashed", and reload brings it back. Other tabs are unaffected.
- [ ] End the content **browser** process (no `--type=`, command line contains
      `profiles\default`): all tabs reload within a few seconds.
- [ ] After closing XIRO, no `msedgewebview2.exe` of XIRO is left running.

## 5. What to send back

- `C:\xiro-m1\report\report.md`, `report.json`, `report-persist-verify.md`
- `C:\xiro-m1\data\xiro.log`
- The unchecked or failed boxes above, with a screenshot for painting problems
- Windows version, WebView2 version, GPU, and display scale
