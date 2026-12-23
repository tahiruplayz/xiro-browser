# XIRO Browser: Windows test procedure

All results so far come from Wine. This procedure turns them into Windows
results.

## 0. Setup

- Windows 10 22H2 or Windows 11 (x64), with internet access.
- WebView2 Runtime 120.0.2210.55 or newer (included in Windows 11).
- The two files in `artifacts\`. Check them against the `.sha256` files with
  `Get-FileHash`. They are unsigned: if SmartScreen appears, choose *More info →
  Run anyway*.
- Make sure `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` is **not** set, so the
  Chromium sandbox stays on.

## 1. Automated self-test

In PowerShell, in the folder with `xiro-browser.exe`. Do not use the keyboard or
mouse while it runs: it sends real keystrokes. It takes a few minutes and uses its
own data folder.

```powershell
$a = '--data-dir=C:\xiro-test\data', '--report-dir=C:\xiro-test\report'

$p = Start-Process .\xiro-browser.exe -ArgumentList (@('--self-test') + $a) -Wait -PassThru
$p.ExitCode

$p = Start-Process .\xiro-browser.exe -ArgumentList (@('--self-test=persist-verify') + $a) -Wait -PassThru
$p.ExitCode

notepad C:\xiro-test\report\report.md
```

Exit codes: `0` all passed, `1` a check failed, `2` WebView2 Runtime missing,
`3` stopped by the 25-minute watchdog.

**Expected:** 33/33, then 2/2, nothing skipped, and:

- the `host:` line does not mention Wine;
- no "NOT checked" notes for handles, GDI objects and USER objects (this is their
  first real check).

## 2. Installer

- [ ] Run the setup file. XIRO appears in the Start Menu and on the desktop and
      starts.
- [ ] On a machine without the WebView2 Runtime (if you have one), the installer
      downloads it.
- [ ] Uninstall from *Settings → Apps*: program and shortcuts are gone;
      `%LOCALAPPDATA%\com.xiro.browser` remains.

## 3. Painting and layout (highest priority)

Wine had several painting faults. **Fail** on any blank, black or stale area, or
content covering the toolbar.

- [ ] Open five or more sites, close XIRO, reopen it, then click each restored
      tab: the toolbar stays fully drawn.
- [ ] Switch tabs by mouse and `Ctrl+Tab`, including between web pages and
      History, Bookmarks and Settings.
- [ ] Open the menu, downloads popup, site information and address suggestions,
      including while a download is running.
- [ ] No black line along the top edge of the window, in either theme.
- [ ] `F11` in and out, and full screen from a video: no strip along any edge.
- [ ] Minimise and restore, maximise and restore, drag-resize quickly.
- [ ] Display scale 150 %, and a second monitor with another scale.
- [ ] Windows in light mode with XIRO's colour scheme on "System": no dark edges
      while resizing. Then switch Windows to dark mode.

## 4. Features by hand

- [ ] Sign in to a site, select the Settings tab, and restart XIRO, so that no web
      page is loaded. Choose *Clear data* with cookies ticked: a confirmation
      appears and the site is signed out afterwards.
- [ ] A sign-in popup ("Sign in with Google" or similar) completes.
- [ ] Download a file, including an `.exe` with SmartScreen on; upload a file.
- [ ] Allow and block camera or microphone prompts.
- [ ] Print to a printer and to PDF.
- [ ] Import bookmarks exported from Chrome or Edge; export XIRO's.
- [ ] Drag a tab to reorder it, and drag one down out of the tab strip into a new
      window.
- [ ] Shortcuts still work right after `Alt+Tab` and after closing a file dialog.
- [ ] `F12` opens developer tools for a page.

## 5. Processes and crashes

In Task Manager, *Details* tab, add the *Command line* column.

- [ ] Renderer command lines do **not** contain `--no-sandbox`.
- [ ] End a web page's `--type=renderer` process: that tab shows it crashed, and
      reload brings it back.
- [ ] End the web **browser** process (no `--type=`, command line contains
      `\webview2\`): tabs reload within a few seconds.
- [ ] After closing XIRO, none of its `msedgewebview2.exe` processes remain.

## 6. What to send back

- `C:\xiro-test\report\` (the `.md` and `.json` reports)
- `C:\xiro-test\data\xiro.log` (self-test) and
  `%LOCALAPPDATA%\com.xiro.browser\xiro.log` (normal use)
- Failed boxes, with screenshots for painting problems
- Windows version, WebView2 version, GPU and display scale
