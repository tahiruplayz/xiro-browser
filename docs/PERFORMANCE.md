# XIRO Browser: performance

**All figures are from Wine on a small Linux VM (2 logical processors, 2 GB RAM),
without the Chromium sandbox or GPU. They are not Windows figures and should not
be used to judge speed or memory use on Windows.** Measure again there with the
[Windows test procedure](WINDOWS_TEST_PROCEDURE.md).

## Size

| File | Size |
|---|---|
| `xiro-browser.exe` | 12.97 MiB |
| Installer | 3.53 MiB |
| Interface bundle (JavaScript / CSS, gzipped) | 91 KiB / 5 KiB |

The WebView2 Runtime is not included.

## Memory, whole application

Proportional set size (PSS) of all XIRO processes, fresh profile, measured about
45 seconds after start:

| State | Processes | Total | Host | Interface WebViews | Web pages |
|---|---|---|---|---|---|
| New-tab page only | 9 | 626 MiB | 39 MiB | 587 MiB | none |
| Three small local pages loaded | 16 | 1,127 MiB | 38 MiB | 508 MiB | 580 MiB |

The interface runs in its own WebView2 environment, so it costs a full browser,
GPU and utility process set of its own, on top of the one for web pages. That
keeps web content and the privileged interface apart. Sharing one environment
would probably save memory, at the price of that separation; it has not been
measured.

## Web content, from the self-test

These cover only the web-page environment.

| Measure | Value |
|---|---|
| Closing one tab | renderer exits; 7 → 6 processes; private memory 472 → 417 MiB |
| 30 create/close cycles | process count 6 → 6 |
| Host private memory trend | +45 KB per cycle (limit 256) |
| Host + WebView2 private memory trend | −11 KB per cycle (limit 1,024) |
| Start-up of the WebView2 environment and first window | 3.5 s (2.3–3.5 s across runs) |

Handle, GDI and USER object counts were **not** checked: Wine reports zero.

## Memory saver

Hidden tabs are asked to use less memory after 10 seconds, then suspended and
later unloaded ([details](ARCHITECTURE.md#tab-lifecycle)). The self-test checks
that unloading and reloading work; how much memory it saves has not been
measured.
