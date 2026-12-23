# Testing under Wine (development sandbox only)

XIRO was developed on Linux, where the Windows build was run under Wine 10.0.
**None of this is needed on Windows, and none of it ships with the app.** Each
item below is a difference from a real Windows machine, so results obtained this
way are not Windows results.

| Change | Why it was needed |
|---|---|
| Fixed Version runtime 135.0.3179.98, taken from the NuGet package `webview2.runtime.x64` | No installer. The package's publisher and the signature were **not** verified. |
| `msedge.dll` rewritten with `align_pe.py` | Wine otherwise copies its ~230 MB code section into every process (out of memory). **Breaks Microsoft's signature.** |
| `LD_PRELOAD=lazyzero.so` | Without it each renderer used ~420 MB instead of ~80 MB (likely Wine zero-filling tables for Chromium's huge address reservations). |
| `--no-sandbox --disable-gpu` | The sandbox and GPU paths were not usable in this setup. |
| Wine `Direct3D renderer = no3d` | Cuts GPU process memory from ~200 MB to ~80 MB. |
| Wine `win7` version for `msedgewebview2.exe` only | Without it, web pages load but are never painted. |
| Font replacements | Chromium measured Arial, Segoe UI, Times New Roman and Courier New as zero width. |
| Wine X11 driver `Decorated = N` | Shows XIRO's frameless window without window-manager decorations. |
| `fonts-wine` installed | Without Wine's fonts, WebView2 controller creation never completed. |

## Setup

```bash
gcc -O2 -shared -fPIC -fno-builtin -o lazyzero.so lazyzero.c

# Copy the runtime with hard links, then replace msedge.dll with an aligned copy.
cp -al rt135 rt135a && rm rt135a/msedge.dll
python3 align_pe.py rt135/msedge.dll rt135a/msedge.dll

wine reg add 'HKCU\Software\Wine\Direct3D' /v renderer /d no3d /f
wine reg add 'HKCU\Software\Wine\X11 Driver' /v Decorated /d N /f
wine reg add 'HKCU\Software\Wine\AppDefaults\msedgewebview2.exe' /v Version /d win7 /f
for pair in 'Arial=Liberation Sans' 'Segoe UI=Liberation Sans' \
            'Times New Roman=Liberation Serif' 'Courier New=Liberation Mono'; do
  wine reg add 'HKCU\Software\Wine\Fonts\Replacements' /v "${pair%=*}" /d "${pair#*=}" /f
done
```

## Running

```bash
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--no-sandbox --disable-gpu" \
LD_PRELOAD=$PWD/lazyzero.so \
wine xiro-browser.exe --runtime-dir 'Z:\path\to\rt135a' \
  --self-test --data-dir 'C:\xiro-data' --report-dir 'C:\xiro-report'
```
