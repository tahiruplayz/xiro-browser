#!/usr/bin/env python3
"""Build the XIRO icon set from the supplied brand render.

The master is the user's own image: a glossy crimson X inside a rounded black
tile. This script does not redraw anything -- it crops the tile out of the
render, replaces the flat black surround with a rounded-corner alpha mask, and
writes the sizes Tauri, Windows and the web need.

    python3 tools/brand/make-icons.py <master.png>

Outputs (all from the same crop, no per-size retouching):
  src-tauri/icons/icon.png            512, what Windows shows in the taskbar
  src-tauri/icons/128x128@2x.png      256
  src-tauri/icons/128x128.png         128
  src-tauri/icons/32x32.png            32
  src-tauri/icons/icon.ico            16/24/32/48/64/128/256
  src/assets/xiro-mark.png            256, used by the React <Logo/>
  src/assets/xiro-mark.svg            the same raster, embedded (no redraw)
  search/assets/xiro-mark-128.png     128, embedded in the search page
"""
import sys, base64
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]


def find_tile(img: Image.Image) -> tuple[int, int, int, int]:
    """Bounding box of the bright-red border that outlines the tile."""
    rgb = img.convert("RGB")
    w, h = rgb.size
    px = rgb.load()
    minx, miny, maxx, maxy = w, h, -1, -1
    step = max(1, min(w, h) // 900)
    for y in range(0, h, step):
        for x in range(0, w, step):
            r, g, b = px[x, y]
            # The border is saturated red and bright; the glow around it is dim.
            if r > 150 and g < 90 and b < 90 and r - max(g, b) > 90:
                minx, miny = min(minx, x), min(miny, y)
                maxx, maxy = max(maxx, x), max(maxy, y)
    if maxx <= minx:
        raise SystemExit("no red border found; is this the brand render?")
    return minx, miny, maxx, maxy


def rounded_mask(size: int, radius: int) -> Image.Image:
    """Anti-aliased rounded-square alpha, drawn 4x and shrunk."""
    scale = 4
    big = Image.new("L", (size * scale, size * scale), 0)
    ImageDraw.Draw(big).rounded_rectangle(
        (0, 0, size * scale - 1, size * scale - 1), radius=radius * scale, fill=255
    )
    return big.resize((size, size), Image.LANCZOS)


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    master = Image.open(sys.argv[1]).convert("RGB")
    x0, y0, x1, y1 = find_tile(master)
    # The tile is square; take the same extent on both axes from the border box.
    side = max(x1 - x0, y1 - y0) + 1
    cx, cy = (x0 + x1) // 2, (y0 + y1) // 2
    half = side // 2
    box = (cx - half, cy - half, cx + half, cy + half)
    tile = master.crop(box).resize((1024, 1024), Image.LANCZOS)

    # Corner radius measured from the render: the tile's corners round over about
    # a fifth of its side.
    master_rgba = tile.convert("RGBA")
    master_rgba.putalpha(rounded_mask(1024, 213))

    out = {
        ROOT / "src-tauri/icons/icon.png": 512,
        ROOT / "src-tauri/icons/128x128@2x.png": 256,
        ROOT / "src-tauri/icons/128x128.png": 128,
        ROOT / "src-tauri/icons/32x32.png": 32,
        ROOT / "src/assets/xiro-mark.png": 256,
        ROOT / "search/assets/xiro-mark-128.png": 128,
    }
    for path, size in out.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        master_rgba.resize((size, size), Image.LANCZOS).save(path)

    ico_path = ROOT / "src-tauri/icons/icon.ico"
    master_rgba.save(ico_path, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])

    # An SVG wrapper around the raster mark: identical pixels, scalable container,
    # and honest about being derived from the render rather than redrawn.
    small = master_rgba.resize((256, 256), Image.LANCZOS)
    tmp = ROOT / "src/assets/.xiro-mark-256.png"
    small.save(tmp)
    b64 = base64.b64encode(tmp.read_bytes()).decode()
    tmp.unlink()
    (ROOT / "src/assets/xiro-mark.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">\n'
        "  <!-- XIRO mark: the supplied brand render, cropped and masked. Not redrawn. -->\n"
        f'  <image width="256" height="256" href="data:image/png;base64,{b64}"/>\n'
        "</svg>\n"
    )
    print(f"tile {box} -> icon set written")


if __name__ == "__main__":
    main()
