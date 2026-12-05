# Desktop Flashlight icon

## Design

A near-black rounded "desktop" tile with a warm pool of light around the mouse
cursor. Inside the pool three desktop icons are revealed (folder, document,
picture); the rest of the desktop stays dark, with a faint hint of the hidden
icons. This is what the app does: on an OLED screen everything stays dark
except the icons near the cursor.

There is a single piece of artwork, `icon.svg`. Sizes of 40 px and up are rendered from
it directly. 16, 20, 24 and 32 px use the same artwork, downscaled: it is rendered at 8×
the target size, reduced with a Lanczos filter and lightly sharpened (unsharp mask on the
colour channels; alpha is left as is). The small sizes therefore keep the exact
composition and proportions of the large icon.

A faint light rim keeps the tile edge visible on dark taskbars; the dark tile gives
contrast on light ones.

## Files

| File | What it is |
| --- | --- |
| `icon.svg` | The artwork (256×256 viewBox): rendered directly for 40 px and up, rendered at 8× and downscaled for 16–32 px |
| `png/icon-<size>.png` | Rendered RGBA PNGs: 16, 20, 24, 32, 40, 48, 64, 128, 256 |
| `flashlight.ico` | Windows icon with all nine sizes, 32-bit with alpha. 16–128 are stored as BMP/DIB with an AND mask; 256 is stored as PNG |
| `preview.png` | All sizes at 1:1 on a dark and a light strip, plus 16/24/32 px enlarged 4× |

## Regenerating

`icon.svg` is the source of truth. Rendering uses [resvg](https://github.com/linebender/resvg)
through `resvg-py`. The ICO container is written by hand, so you only need a throwaway
virtualenv outside the repo (no admin rights required). From PowerShell, in the
repository root:

```powershell
py -m venv $env:TEMP\iconvenv
& $env:TEMP\iconvenv\Scripts\python.exe -m pip install resvg-py==0.5.0 pillow==13.0.0
# save the script below as $env:TEMP\build_icon.py, then:
& $env:TEMP\iconvenv\Scripts\python.exe $env:TEMP\build_icon.py assets\icon
```

`build_icon.py`:

```python
"""Render assets/icon/icon.svg to PNGs, pack flashlight.ico, draw preview.png."""
import io, struct, sys
from pathlib import Path
import resvg_py
from PIL import Image, ImageFilter

ICON = Path(sys.argv[1])
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
DOWNSCALE_MAX = 32  # sizes up to this are supersampled 8x and downscaled
SVG = (ICON / "icon.svg").read_text()

def rasterize(size):
    png = bytes(resvg_py.svg_to_bytes(svg_string=SVG, width=size, height=size))
    return Image.open(io.BytesIO(png)).convert("RGBA")

def render(size):
    if size > DOWNSCALE_MAX:
        return rasterize(size)
    im = rasterize(size * 8).resize((size, size), Image.LANCZOS)
    alpha = im.getchannel("A")
    im = im.convert("RGB").filter(ImageFilter.UnsharpMask(radius=0.6, percent=60, threshold=0))
    im.putalpha(alpha)
    return im

def dib(im):
    """32-bit BGRA DIB (BITMAPINFOHEADER + bottom-up XOR pixels + 1bpp AND mask)."""
    w, h = im.size
    hdr = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    px = im.tobytes("raw", "BGRA", 0, -1)  # bottom-up rows
    stride = ((w + 31) // 32) * 4
    alpha = im.getchannel("A").transpose(Image.FLIP_TOP_BOTTOM).tobytes()
    mask = bytearray()
    for y in range(h):
        row = bytearray(stride)
        for x in range(w):
            if alpha[y * w + x] == 0:
                row[x // 8] |= 0x80 >> (x % 8)
        mask += row
    return hdr + px + bytes(mask)

out_png = ICON / "png"
out_png.mkdir(exist_ok=True)
images, blobs = {}, []
for s in SIZES:
    im = render(s)
    images[s] = im
    buf = io.BytesIO(); im.save(buf, "PNG", optimize=True)
    (out_png / f"icon-{s}.png").write_bytes(buf.getvalue())
    blobs.append(buf.getvalue() if s >= 256 else dib(im))  # PNG entry for 256, BMP below

# ICO: ICONDIR + ICONDIRENTRY[n] + image data
n = len(SIZES)
ico = bytearray(struct.pack("<HHH", 0, 1, n))
offset = 6 + 16 * n
for s, blob in zip(SIZES, blobs):
    b = 0 if s >= 256 else s
    ico += struct.pack("<BBBBHHII", b, b, 0, 0, 1, 32, len(blob), offset)
    offset += len(blob)
for blob in blobs:
    ico += blob
(ICON / "flashlight.ico").write_bytes(bytes(ico))

# preview: all sizes at 1:1 on a dark and a light strip, plus 16/24/32 enlarged (nearest)
pad, zoom = 16, 4
small = [16, 24, 32]
row_w = pad + sum(s + pad for s in SIZES) + sum(s * zoom + pad for s in small)
row_h = 256 + 2 * pad
sheet = Image.new("RGBA", (row_w, row_h * 2))
for i, bg in enumerate(((28, 28, 28, 255), (243, 243, 243, 255))):
    strip = Image.new("RGBA", (row_w, row_h), bg)
    x = pad
    for s in SIZES:
        strip.alpha_composite(images[s], (x, row_h - pad - s)); x += s + pad
    for s in small:
        big = images[s].resize((s * zoom, s * zoom), Image.NEAREST)
        strip.alpha_composite(big, (x, row_h - pad - s * zoom)); x += s * zoom + pad
    sheet.alpha_composite(strip, (0, i * row_h))
sheet.save(ICON / "preview.png", optimize=True)
print("ok", len(ico), "bytes")
```

Afterwards, delete `$env:TEMP\iconvenv` and `$env:TEMP\build_icon.py`.
