"""Render assets/preview/preview.gif: a made-up desktop lit by Desktop Flashlight.

Everything is drawn offscreen with Pillow + NumPy. The icon visibility logic mirrors
the real tool: an item is lit while the cursor is within RADIUS px of its bounds
(icon + label), it fades in over 120 ms, fades out over 400 ms, and the lit icons
fade out after 1500 ms of cursor rest.

Usage:  python make_preview.py [--stills DIR]
"""

from __future__ import annotations

import argparse
import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
OUT_GIF = HERE / "preview.gif"
TOOL_ICON = REPO / "assets" / "icon" / "png" / "icon-48.png"

W, H = 960, 540
FPS = 25
DT_MS = 1000 // FPS  # 40 ms: exact in GIF centiseconds

# Real-tool behaviour.
RADIUS = 160.0
FADE_IN_MS = 120.0
FADE_OUT_MS = 400.0
IDLE_MS = 1500.0

# Desktop grid (Windows-like spacing).
CELL_W, CELL_H = 80, 96
GRID_X0, GRID_Y0, GRID_DX = 4, 6, 82
ICON = 48
SS = 4  # supersampling for hand-drawn shapes

# --------------------------------------------------------------------------- helpers


def lerp(a, b, t):
    return a + (b - a) * t


def hex_rgb(h: str) -> tuple[int, int, int]:
    h = h.lstrip("#")
    return tuple(int(h[i : i + 2], 16) for i in (0, 2, 4))


def load_font(size: int) -> ImageFont.FreeTypeFont:
    for name in ("segoeui.ttf", "C:/Windows/Fonts/segoeui.ttf", "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default(size=size)


def vgrad(size: tuple[int, int], top, bottom) -> Image.Image:
    """Vertical RGB(A) gradient image."""
    w, h = size
    t = np.linspace(0.0, 1.0, h, dtype=np.float32)[:, None, None]
    a = np.array(top, np.float32)[None, None, :]
    b = np.array(bottom, np.float32)[None, None, :]
    arr = np.broadcast_to(a + (b - a) * t, (h, w, len(top)))
    mode = "RGBA" if len(top) == 4 else "RGB"
    return Image.fromarray(np.ascontiguousarray(arr).round().astype(np.uint8), mode)


def rounded_mask(size, box, radius) -> Image.Image:
    m = Image.new("L", size, 0)
    ImageDraw.Draw(m).rounded_rectangle(box, radius=radius, fill=255)
    return m


def paste_grad(canvas: Image.Image, box, radius, top, bottom):
    """Paste a vertically graded rounded rectangle onto an RGBA canvas."""
    x0, y0, x1, y1 = (int(round(v)) for v in box)
    g = vgrad((x1 - x0, y1 - y0), top, bottom)
    m = rounded_mask((x1 - x0, y1 - y0), (0, 0, x1 - x0 - 1, y1 - y0 - 1), radius)
    if g.mode == "RGBA":
        m = Image.fromarray((np.asarray(m, np.float32) * np.asarray(g, np.float32)[..., 3] / 255).astype(np.uint8))
        g = g.convert("RGB")
    layer = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    layer.paste(g, (x0, y0), m)
    canvas.alpha_composite(layer)


# --------------------------------------------------------------------------- icons
# Each drawer paints on a (ICON*SS)^2 RGBA canvas; coordinates below are in
# 48-px units and scaled by `s`.


def new_canvas():
    return Image.new("RGBA", (ICON * SS, ICON * SS), (0, 0, 0, 0))


def finish(c: Image.Image) -> Image.Image:
    return c.resize((ICON, ICON), Image.Resampling.LANCZOS)


def s(*v):
    return [x * SS for x in v]


def folder(extra=None) -> Image.Image:
    c = new_canvas()
    d = ImageDraw.Draw(c)
    # back panel with tab
    d.rounded_rectangle(s(4, 9, 20, 18), radius=2 * SS, fill=hex_rgb("#E0A021"))
    d.polygon(s(16, 9, 21, 13, 21, 15, 16, 15), fill=hex_rgb("#E0A021"))
    d.rounded_rectangle(s(4, 12, 44, 40), radius=3 * SS, fill=hex_rgb("#E6A82A"))
    if extra == "picture":  # a photo sticking out of the folder
        d.rounded_rectangle(s(9, 4, 39, 26), radius=1.5 * SS, fill=hex_rgb("#F4F6FA"))
        paste_grad(c, s(11, 6, 37, 24), 1 * SS, hex_rgb("#6FB8FF"), hex_rgb("#B9E0FF"))
        d.ellipse(s(29.5, 7.5, 34, 12), fill=hex_rgb("#FFD45E"))
        d.polygon(s(11, 24, 19, 12, 27, 24), fill=hex_rgb("#3E9C6A"))
        d.polygon(s(20, 24, 28, 14, 37, 24), fill=hex_rgb("#58B97F"))
    # front panel
    paste_grad(c, s(4, 17, 44, 40), 3 * SS, hex_rgb("#FFD66B"), hex_rgb("#F7B93A"))
    d = ImageDraw.Draw(c)
    d.line(s(6, 17.5, 42, 17.5), fill=(255, 236, 170, 255), width=SS)
    if extra == "download":
        cx, cy = 24, 29
        d.line(s(cx, cy - 7, cx, cy + 3), fill=hex_rgb("#1F6FD6"), width=int(2.6 * SS))
        d.polygon(s(cx - 5, cy, cx + 5, cy, cx, cy + 6), fill=hex_rgb("#1F6FD6"))
        d.line(s(cx - 7, cy + 8, cx + 7, cy + 8), fill=hex_rgb("#1F6FD6"), width=int(2.2 * SS))
    if extra == "docs":
        d.rounded_rectangle(s(17, 22, 31, 37), radius=1.2 * SS, fill=hex_rgb("#2F6FE0"))
        for y in (26, 29.5, 33):
            d.line(s(20, y, 28, y), fill=(255, 255, 255, 255), width=int(1.4 * SS))
    if extra == "capture":
        col = hex_rgb("#2B6CD8")
        w = int(2.2 * SS)
        for (x, y, dx, dy) in ((16, 23, 1, 1), (32, 23, -1, 1), (16, 36, 1, -1), (32, 36, -1, -1)):
            d.line(s(x, y, x + 4 * dx, y), fill=col, width=w)
            d.line(s(x, y, x, y + 4 * dy), fill=col, width=w)
        d.ellipse(s(21.5, 27, 26.5, 32), fill=col)
    if extra == "zip":
        d.rectangle(s(21, 17.5, 27, 40), fill=hex_rgb("#5A6270"))
        for i, y in enumerate(range(19, 33, 3)):
            x0 = 21.5 if i % 2 else 24
            d.rectangle(s(x0, y, x0 + 2.5, y + 1.5), fill=hex_rgb("#C9CED6"))
        d.rounded_rectangle(s(20.5, 32, 27.5, 38), radius=1.2 * SS, fill=hex_rgb("#C9CED6"))
        d.rectangle(s(23, 34, 25, 36.5), fill=hex_rgb("#5A6270"))
    return finish(c)


def document(kind: str) -> Image.Image:
    c = new_canvas()
    d = ImageDraw.Draw(c)
    # page with folded corner
    d.polygon(s(10, 3, 30, 3, 39, 12, 39, 45, 10, 45), fill=hex_rgb("#C7CDD8"))
    d.polygon(s(10.6, 3.6, 29.6, 3.6, 38.4, 12.4, 38.4, 44.4, 10.6, 44.4), fill=hex_rgb("#FBFCFE"))
    d.polygon(s(30, 3, 30, 12, 39, 12), fill=hex_rgb("#D9DEE7"))
    if kind == "text":
        for i, y in enumerate((17, 22, 27, 32, 37)):
            x1 = 33 if i % 3 != 2 else 26
            d.line(s(15, y, x1, y), fill=hex_rgb("#8B95A7"), width=int(1.6 * SS))
    else:  # sheet
        d.rectangle(s(14, 17, 35, 39), fill=hex_rgb("#E7F4EC"))
        d.rectangle(s(14, 17, 35, 21), fill=hex_rgb("#1E8F55"))
        for x in (21, 28):
            d.line(s(x, 17, x, 39), fill=hex_rgb("#7CC39B"), width=int(0.8 * SS))
        for y in (25.5, 30, 34.5):
            d.line(s(14, y, 35, y), fill=hex_rgb("#7CC39B"), width=int(0.8 * SS))
        d.rectangle(s(14, 17, 35, 39), outline=hex_rgb("#1E8F55"), width=int(0.9 * SS))
    return finish(c)


def picture() -> Image.Image:
    c = new_canvas()
    d = ImageDraw.Draw(c)
    d.rounded_rectangle(s(3, 7, 45, 41), radius=4 * SS, fill=hex_rgb("#F4F6FA"))
    paste_grad(c, s(5.5, 9.5, 42.5, 38.5), 2.5 * SS, hex_rgb("#4C9DF5"), hex_rgb("#BFE3FF"))
    d = ImageDraw.Draw(c)
    d.ellipse(s(31, 13, 38, 20), fill=hex_rgb("#FFD45E"))
    m = rounded_mask(c.size, s(5.5, 9.5, 42.5, 38.5), 2.5 * SS)
    hills = new_canvas()
    hd = ImageDraw.Draw(hills)
    hd.polygon(s(4, 39, 18, 21, 32, 39), fill=hex_rgb("#2F8F5B"))
    hd.polygon(s(17, 39, 30, 25, 45, 39), fill=hex_rgb("#4DB37A"))
    clipped = Image.new("RGBA", c.size, (0, 0, 0, 0))
    clipped.paste(hills, (0, 0), Image.fromarray(np.minimum(np.asarray(m), np.asarray(hills)[..., 3])))
    c.alpha_composite(clipped)
    return finish(c)


def tile(top, bottom, glyph: str, shortcut=True) -> Image.Image:
    c = new_canvas()
    paste_grad(c, s(5, 5, 43, 43), 8 * SS, hex_rgb(top), hex_rgb(bottom))
    d = ImageDraw.Draw(c)
    white = (255, 255, 255, 255)
    if glyph == "note":
        d.ellipse(s(13, 28, 21.5, 35), fill=white)
        d.ellipse(s(25.5, 25, 34, 32), fill=white)
        d.line(s(20, 31, 20, 14), fill=white, width=int(2.6 * SS))
        d.line(s(32.6, 28, 32.6, 11), fill=white, width=int(2.6 * SS))
        d.polygon(s(18.7, 13, 33.9, 9.5, 33.9, 15, 18.7, 18.5), fill=white)
    elif glyph == "code":
        w = int(3 * SS)
        d.line(s(18, 16, 11, 24, 18, 32), fill=white, width=w, joint="curve")
        d.line(s(30, 16, 37, 24, 30, 32), fill=white, width=w, joint="curve")
        d.line(s(26.5, 13.5, 21.5, 34.5), fill=(255, 255, 255, 210), width=int(2.4 * SS))
    elif glyph == "prompt":
        d.line(s(12, 17, 19, 23, 12, 29), fill=hex_rgb("#7CF2B0"), width=int(2.8 * SS), joint="curve")
        d.line(s(22, 31, 34, 31), fill=white, width=int(2.8 * SS))
    elif glyph == "pad":
        d.rounded_rectangle(s(10, 17, 38, 33), radius=7 * SS, fill=white)
        acc = hex_rgb(bottom)
        d.line(s(14.5, 25, 21.5, 25), fill=acc, width=int(2.2 * SS))
        d.line(s(18, 21.5, 18, 28.5), fill=acc, width=int(2.2 * SS))
        d.ellipse(s(28, 20.5, 31.5, 24), fill=acc)
        d.ellipse(s(31.5, 25, 35, 28.5), fill=acc)
    if shortcut:
        d.rounded_rectangle(s(2, 31, 16, 45), radius=2.5 * SS, fill=(250, 250, 252, 255), outline=(170, 176, 188, 255), width=SS // 2)
        blue = hex_rgb("#1F6FD6")
        d.line(s(6, 41, 6.5, 37, 9, 35, 12.5, 35), fill=blue, width=int(1.8 * SS), joint="curve")
        d.polygon(s(11, 32.2, 14.4, 35, 11, 37.8), fill=blue)
    return finish(c)


def recycle_bin() -> Image.Image:
    c = new_canvas()
    paste_grad(c, s(11, 13, 37, 44), 3 * SS, (222, 236, 250, 235), (150, 176, 206, 235))
    d = ImageDraw.Draw(c)
    for x in (18, 24, 30):
        d.line(s(x, 18, x, 39), fill=(110, 140, 175, 200), width=int(1.4 * SS))
    d.rounded_rectangle(s(8, 8, 40, 14), radius=2 * SS, fill=(236, 244, 252, 255), outline=(140, 165, 195, 255), width=SS // 2)
    d.rounded_rectangle(s(19, 4.5, 29, 9), radius=1.5 * SS, fill=(205, 220, 238, 255))
    return finish(c)


def tool_icon() -> Image.Image:
    return Image.open(TOOL_ICON).convert("RGBA").resize((ICON, ICON), Image.Resampling.LANCZOS)


# --------------------------------------------------------------------------- desktop items

ITEMS = [
    # (label, grid col, grid row, icon factory); col -1 = rightmost column
    ("Recycle Bin", 0, 0, recycle_bin),
    ("Documents", 0, 1, lambda: folder("docs")),
    ("Downloads", 0, 2, lambda: folder("download")),
    ("Photos", 0, 3, picture),
    ("Music", 0, 4, lambda: tile("#F062A8", "#7B4DE0", "note", shortcut=False)),
    ("Projects", 1, 0, folder),
    ("Wallpapers", 1, 1, lambda: folder("picture")),
    ("Screenshots", 1, 2, lambda: folder("capture")),
    ("Notes.txt", 1, 3, lambda: document("text")),
    ("Editor", 2, 0, lambda: tile("#3AA0FF", "#2B4FD8", "code")),
    ("Terminal", 2, 1, lambda: tile("#3A4150", "#151922", "prompt")),
    ("Game", 2, 2, lambda: tile("#FF9A4A", "#E2405A", "pad")),
    ("Archive.zip", 3, 4, lambda: folder("zip")),
    ("Desktop Flashlight", -1, 0, tool_icon),
    ("Budget.xlsx", -1, 1, lambda: document("sheet")),
]

FONT = load_font(12)
LINE_H = 15


def wrap_label(text: str, max_w: int) -> list[str]:
    lines, cur = [], ""
    for word in text.split(" "):
        trial = f"{cur} {word}".strip()
        if FONT.getlength(trial) <= max_w or not cur:
            cur = trial
        else:
            lines.append(cur)
            cur = word
    lines.append(cur)
    return lines[:2]


class Item:
    def __init__(self, label, col, row, factory):
        self.label = label
        cx0 = W - GRID_X0 - CELL_W if col < 0 else GRID_X0 + col * GRID_DX
        cy0 = GRID_Y0 + row * CELL_H
        lines = wrap_label(label, CELL_W - 6)
        icon_y = cy0 + 5
        text_y = icon_y + ICON + 4
        bottom = text_y + LINE_H * len(lines) + 3
        # Item bounds (icon + label), as the real tool measures them.
        self.rect = (cx0 + 2, cy0 + 1, cx0 + CELL_W - 2, bottom)
        # Sprite = icon + shadowed label, positioned in a padded box.
        pad = 4
        bx0, by0 = cx0 - pad, cy0 - pad
        bw, bh = CELL_W + 2 * pad, bottom - cy0 + 2 * pad
        self.box = (bx0, by0, bx0 + bw, by0 + bh)
        spr = Image.new("RGBA", (bw, bh), (0, 0, 0, 0))
        icon = factory()
        icon_shadow = Image.new("RGBA", (bw, bh), (0, 0, 0, 0))
        ia = icon.getchannel("A").point(lambda v: v * 0.45)
        icon_shadow.paste(Image.new("RGBA", icon.size, (0, 0, 0, 255)), ((bw - ICON) // 2, icon_y - by0 + 2), ia)
        spr.alpha_composite(icon_shadow.filter(ImageFilter.GaussianBlur(2)))
        spr.alpha_composite(icon, ((bw - ICON) // 2, icon_y - by0))
        text_mask = Image.new("L", (bw, bh), 0)
        td = ImageDraw.Draw(text_mask)
        for i, line in enumerate(lines):
            tw = FONT.getlength(line)
            td.text(((bw - tw) / 2, text_y - by0 + i * LINE_H), line, font=FONT, fill=255)
        shadow = Image.new("L", (bw, bh), 0)
        shadow.paste(text_mask, (0, 1))
        shadow = shadow.filter(ImageFilter.GaussianBlur(1.3)).point(lambda v: min(255, int(v * 1.9)))
        spr.alpha_composite(Image.merge("RGBA", (*[Image.new("L", (bw, bh), 0)] * 3, shadow)))
        spr.alpha_composite(Image.merge("RGBA", (*[Image.new("L", (bw, bh), 255)] * 3, text_mask)))
        arr = np.asarray(spr, np.float32) / 255.0
        self.a = arr[..., 3:4]
        self.rgb_pm = arr[..., :3] * self.a * 255.0  # premultiplied, 0..255
        # Windows 11 hover highlight (shown while the cursor is over the item).
        hl = Image.new("RGBA", (bw, bh), (0, 0, 0, 0))
        r = self.rect
        ImageDraw.Draw(hl).rounded_rectangle(
            (r[0] - bx0, r[1] - by0, r[2] - bx0 - 1, r[3] - by0 - 1), radius=4,
            fill=(255, 255, 255, 30), outline=(255, 255, 255, 60),
        )
        harr = np.asarray(hl, np.float32) / 255.0
        self.ha = harr[..., 3:4]
        self.hrgb_pm = harr[..., :3] * self.ha * 255.0
        self.alpha = 0.0  # 0..255, the tool's per-item alpha

    def distance(self, x, y) -> float:
        x0, y0, x1, y1 = self.rect
        dx = max(x0 - x, 0.0, x - x1)
        dy = max(y0 - y, 0.0, y - y1)
        return math.hypot(dx, dy)

    def contains(self, x, y) -> bool:
        x0, y0, x1, y1 = self.rect
        return x0 <= x < x1 and y0 <= y < y1


# --------------------------------------------------------------------------- wallpaper


def smooth_noise(rng, shape, scale) -> np.ndarray:
    h, w = shape
    small = rng.standard_normal((max(2, h // scale + 2), max(2, w // scale + 2))).astype(np.float32)
    img = Image.fromarray(small, "F").resize((w, h), Image.Resampling.BICUBIC)
    return np.asarray(img, np.float32)


def wallpaper() -> np.ndarray:
    rng = np.random.default_rng(7)
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    u, v = xx / W, yy / H
    # base diagonal gradient: near-black navy -> deep indigo -> plum
    t = np.clip(0.55 * u + 0.6 * v, 0, 1)[..., None]
    c0, c1, c2 = (np.array(hex_rgb(h), np.float32) for h in ("#04050F", "#0E0C2E", "#1F0F3A"))
    img = np.where(t < 0.55, c0 + (c1 - c0) * (t / 0.55), c1 + (c2 - c1) * ((t - 0.55) / 0.45))

    def glow(cx, cy, rx, ry, color, strength):
        g = np.exp(-(((xx - cx) / rx) ** 2 + ((yy - cy) / ry) ** 2))
        return g[..., None] * np.array(hex_rgb(color), np.float32) * strength

    img += glow(W * 0.78, H * 0.95, 360, 220, "#6A2BC2", 0.30)
    img += glow(W * 0.30, H * 1.05, 300, 160, "#2A2F9E", 0.25)
    img += glow(W * 0.95, H * 0.15, 260, 200, "#1B3C8F", 0.22)

    # aurora ribbons with vertical curtain streaks
    streak = 0.65 + 0.35 * np.sin(xx * 0.045 + 2.0 * smooth_noise(rng, (H, W), 90)) ** 2
    streak *= 0.8 + 0.2 * smooth_noise(rng, (H, W), 40)
    for (y0, amp, freq, phase, width, rise, c_low, c_high, k) in (
        (0.42, 0.10, 4.2, 0.4, 0.045, 0.22, "#19C9B4", "#4A6CF0", 0.85),
        (0.30, 0.08, 3.1, 2.2, 0.035, 0.16, "#7A5CFF", "#D04FD8", 0.55),
    ):
        center = y0 + amp * np.sin(u * freq + phase) + 0.03 * np.sin(u * 11 + phase * 3)
        center = center - 0.18 * (u - 0.65)  # ribbon climbs to the right
        d = v - center
        # sharp lower edge, long soft tail upward (like real curtains)
        prof = np.where(d > 0, np.exp(-(d / width) ** 2), np.exp(-(np.abs(d) / rise) ** 1.4))
        fade_x = np.clip((u - 0.18) / 0.35, 0, 1) ** 1.5  # keep icon column area calm
        col = np.where((d > -0.05)[..., None], np.array(hex_rgb(c_low), np.float32),
                       np.array(hex_rgb(c_low), np.float32) * 0.4 + np.array(hex_rgb(c_high), np.float32) * 0.6)
        img += (prof * streak * fade_x * k)[..., None] * col * 0.42

    # faint stars in the dark upper area
    for _ in range(90):
        x, y = rng.integers(0, W), rng.integers(0, int(H * 0.6))
        b = rng.uniform(25, 90) * (1 - y / (H * 0.6))
        r = rng.uniform(0.5, 1.1)
        img += (np.exp(-(((xx - x) ** 2 + (yy - y) ** 2) / (2 * r * r))) * b)[..., None] * np.array([0.9, 0.92, 1.0], np.float32)

    # vignette
    vig = 1.0 - 0.45 * np.clip(((u - 0.55) ** 2 * 1.3 + (v - 0.45) ** 2 * 1.6), 0, 1)
    img *= vig[..., None]
    return np.clip(img, 0, 255).astype(np.float32)


# --------------------------------------------------------------------------- cursor


def cursor_sprite():
    """Windows-style white arrow with dark outline; hotspot at (pad, pad)."""
    pad, k = 3, 4
    pts = [(0, 0), (0, 16.6), (3.9, 13.0), (6.6, 19.2), (9.0, 18.2), (6.4, 12.2), (11.6, 12.2)]
    size = (20 * k, 26 * k)
    big = Image.new("RGBA", size, (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    poly = [((x + pad) * k, (y + pad) * k) for x, y in pts]
    d.polygon(poly, fill=(0, 0, 0, 255), outline=(0, 0, 0, 255), width=int(2.2 * k))
    shadow = big.getchannel("A").filter(ImageFilter.GaussianBlur(1.6 * k)).point(lambda a: a * 0.4)
    out = Image.new("RGBA", size, (0, 0, 0, 0))
    out.paste((0, 0, 0, 255), (int(1 * k), int(1.5 * k)), shadow)
    out.alpha_composite(big)
    ImageDraw.Draw(out).polygon(poly, fill=(255, 255, 255, 255))
    small = out.resize((size[0] // k, size[1] // k), Image.Resampling.BOX)
    arr = np.asarray(small, np.float32) / 255.0
    return arr[..., :3] * arr[..., 3:4] * 255.0, arr[..., 3:4], pad


# --------------------------------------------------------------------------- cursor path


def catmull_rom(points, samples_per_seg=200):
    """Centripetal Catmull-Rom through `points`, endpoints via reflected ghosts."""
    p = [np.array(q, np.float64) for q in points]
    p = [2 * p[0] - p[1]] + p + [2 * p[-1] - p[-2]]
    out = []
    for i in range(1, len(p) - 2):
        p0, p1, p2, p3 = p[i - 1], p[i], p[i + 1], p[i + 2]
        t0 = 0.0
        t1 = t0 + np.linalg.norm(p1 - p0) ** 0.5
        t2 = t1 + np.linalg.norm(p2 - p1) ** 0.5
        t3 = t2 + np.linalg.norm(p3 - p2) ** 0.5
        for t in np.linspace(t1, t2, samples_per_seg, endpoint=False):
            a1 = (t1 - t) / (t1 - t0) * p0 + (t - t0) / (t1 - t0) * p1
            a2 = (t2 - t) / (t2 - t1) * p1 + (t - t1) / (t2 - t1) * p2
            a3 = (t3 - t) / (t3 - t2) * p2 + (t - t2) / (t3 - t2) * p3
            b1 = (t2 - t) / (t2 - t0) * a1 + (t - t0) / (t2 - t0) * a2
            b2 = (t3 - t) / (t3 - t1) * a2 + (t - t1) / (t3 - t1) * a3
            out.append((t2 - t) / (t2 - t1) * b1 + (t - t1) / (t2 - t1) * b2)
    out.append(p[-2])
    return np.array(out)


class Leg:
    def __init__(self, points, duration_s):
        self.curve = catmull_rom(points)
        seg = np.linalg.norm(np.diff(self.curve, axis=0), axis=1)
        self.arc = np.concatenate([[0.0], np.cumsum(seg)])
        self.duration = duration_s

    def at(self, t):
        f = min(max(t / self.duration, 0.0), 1.0)
        e = 0.5 - 0.5 * math.cos(math.pi * f)  # ease in/out
        target = e * self.arc[-1]
        i = int(np.searchsorted(self.arc, target, side="right")) - 1
        i = min(max(i, 0), len(self.arc) - 2)
        span = self.arc[i + 1] - self.arc[i]
        w = 0.0 if span == 0 else (target - self.arc[i]) / span
        return tuple(self.curve[i] + (self.curve[i + 1] - self.curve[i]) * w)


REST = (800, 420)  # far from every icon: the "all hidden" spot where the loop starts/ends
# Timeline: ("rest", seconds) or ("move", Leg). The pause over the left icon group
# outlasts the 1.5 s idle timeout so the lit icons fade out, then reappear on move.
TIMELINE = [
    ("rest", 0.6),
    ("move", Leg([REST, (560, 330), (330, 300), (215, 250), (176, 190)], 2.0)),
    ("rest", 2.3),
    ("move", Leg([(176, 190), (110, 120), (60, 250), (110, 380), (240, 440), (420, 400), (640, 250), (912, 50)], 2.6)),
    ("rest", 0.7),
    ("move", Leg([(912, 50), (860, 250), REST], 1.2)),
    ("rest", 0.6),
]


def cursor_positions():
    frames = []
    pos = REST
    for kind, arg in TIMELINE:
        n = round((arg if kind == "rest" else arg.duration) * FPS)
        for i in range(n):
            if kind == "move":
                pos = arg.at((i + 1) / FPS)
            frames.append(pos)
    return frames


# --------------------------------------------------------------------------- simulation + render


def simulate(items, path):
    """Run the tool's fade logic; returns per-frame (cursor, alphas, hovered)."""
    in_step = 255.0 * DT_MS / FADE_IN_MS
    out_step = 255.0 * DT_MS / FADE_OUT_MS
    states = []
    last, still_ms = None, 0.0
    for lap in range(2):  # first lap warms up the state so the loop is seamless
        for x, y in path:
            ip = (int(round(x)), int(round(y)))
            if ip != last:
                still_ms = 0.0
            else:
                still_ms += DT_MS
            last = ip
            idle = still_ms >= IDLE_MS
            for it in items:
                lit = it.distance(*ip) <= RADIUS and not idle
                tgt = 255.0 if lit else 0.0
                if it.alpha < tgt:
                    it.alpha = min(tgt, it.alpha + in_step)
                elif it.alpha > tgt:
                    it.alpha = max(tgt, it.alpha - out_step)
            if lap == 1:
                states.append((ip, [it.alpha for it in items]))
    return states


BAYER8 = (np.array([
    [0, 32, 8, 40, 2, 34, 10, 42], [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38], [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41], [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37], [63, 31, 55, 23, 61, 29, 53, 21],
], np.float32) + 0.5) / 64.0 - 0.5


def compose(bg, items, cur, state):
    (cx, cy), alphas = state
    img = bg.copy()
    for it, a in zip(items, alphas):
        if a <= 0:
            continue
        f = a / 255.0
        x0, y0, x1, y1 = it.box
        reg = img[y0:y1, x0:x1]
        if it.contains(cx, cy):
            reg[:] = reg * (1 - it.ha * f) + it.hrgb_pm * f
        reg[:] = reg * (1 - it.a * f) + it.rgb_pm * f
    rgb_pm, ca, pad = cur
    h, w = ca.shape[:2]
    x0, y0 = cx - pad, cy - pad
    sx0, sy0 = max(0, -x0), max(0, -y0)
    sx1, sy1 = min(w, W - x0), min(h, H - y0)
    if sx1 > sx0 and sy1 > sy0:
        reg = img[y0 + sy0 : y0 + sy1, x0 + sx0 : x0 + sx1]
        reg[:] = reg * (1 - ca[sy0:sy1, sx0:sx1]) + rgb_pm[sy0:sy1, sx0:sx1]
    return img


def build_palette(bg, items) -> Image.Image:
    """Global palette: a few entries per desktop item, black/white, the rest for the wallpaper."""
    # Each item gets its own small palette from its fully lit, mostly opaque pixels plus
    # its hover highlight, so small saturated icons keep their colours instead of losing
    # them to the gradient. The tool's own icon has a soft glow and gets more entries.
    counts = [14 if it.label == "Desktop Flashlight" else 8 for it in items]
    item_pal = []
    for it, n in zip(items, counts):
        x0, y0, x1, y1 = it.box
        base = bg[y0:y1, x0:x1]
        lit = base * (1 - it.a) + it.rgb_pm
        hover = base * (1 - it.ha) + it.hrgb_pm
        px = np.concatenate([lit[it.a[..., 0] > 0.35], hover[(it.ha[..., 0] > 0) & (it.a[..., 0] < 0.05)][::4]])
        q = Image.fromarray(px.round().astype(np.uint8)[None]).quantize(n, method=Image.Quantize.MEDIANCUT, kmeans=2)
        item_pal += (q.getpalette()[: n * 3] + [0, 0, 0] * n)[: n * 3]
    n_bg = 256 - 2 - sum(counts)
    bg_img = Image.fromarray(bg.round().astype(np.uint8))
    pal = bg_img.quantize(n_bg, method=Image.Quantize.MEDIANCUT, kmeans=2).getpalette()[: n_bg * 3]
    p = Image.new("P", (1, 1))
    p.putpalette(pal + item_pal + [0, 0, 0, 255, 255, 255])
    return p


def to_indexed(img, pal_img, dither) -> Image.Image:
    rgb = np.clip(img + dither, 0, 255).round().astype(np.uint8)
    return Image.fromarray(rgb).quantize(palette=pal_img, dither=Image.Dither.NONE)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--stills", type=Path, help="also write a few PNG stills (full colour) here")
    ap.add_argument("--out", type=Path, default=OUT_GIF)
    args = ap.parse_args()

    bg = wallpaper()
    items = [Item(*spec) for spec in ITEMS]
    cur = cursor_sprite()
    states = simulate(items, cursor_positions())
    pal = build_palette(bg, items)
    dither = np.tile(BAYER8, (H // 8 + 1, W // 8 + 1))[:H, :W, None] * 7.0

    frames = []
    for i, st in enumerate(states):
        img = compose(bg, items, cur, st)
        frames.append(to_indexed(img, pal, dither))
        if args.stills and i % 25 == 0:
            args.stills.mkdir(parents=True, exist_ok=True)
            Image.fromarray(img.round().astype(np.uint8)).save(args.stills / f"rgb_{i:03d}.png")
            frames[-1].convert("RGB").save(args.stills / f"gif_{i:03d}.png")

    frames[0].save(
        args.out, save_all=True, append_images=frames[1:], duration=DT_MS, loop=0,
        optimize=False, disposal=1,
    )
    kb = args.out.stat().st_size / 1024
    print(f"{args.out.name}: {W}x{H}, {len(frames)} frames @ {FPS} fps "
          f"({len(frames) / FPS:.1f} s), {kb:.0f} KiB")


if __name__ == "__main__":
    main()
