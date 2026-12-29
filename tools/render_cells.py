"""Turn a screen saved by `nifty-terminal show VIEW demo --cells out.json` into a PNG.

    python3 tools/render_cells.py out.json docs/images/glance.png

Needs Pillow and fontTools (pip install pillow fonttools) and the fonts that come with macOS.
"""
import json
import sys
import os
from PIL import Image, ImageDraw, ImageFont
from fontTools.ttLib import TTFont, TTCollection

CW, CH = 12, 24

DEF_FG, DEF_BG = (208, 212, 220), (13, 17, 23)
GOLD, GREEN, RED, DIM, WHITE = (240, 200, 80), (80, 210, 120), (235, 90, 90), (110, 116, 128), (240, 240, 240)
NAMED = {
    "Black": (0, 0, 0), "Red": (220, 80, 80), "Green": (80, 200, 110), "Yellow": (230, 200, 90),
    "Blue": (90, 140, 230), "Magenta": (210, 110, 210), "Cyan": (80, 200, 220), "Gray": (170, 175, 185),
    "DarkGray": DIM, "LightRed": (255, 120, 120), "LightGreen": (120, 230, 150),
    "LightYellow": (255, 230, 120), "LightBlue": (130, 170, 255), "LightMagenta": (240, 150, 240),
    "LightCyan": (130, 230, 240), "White": WHITE,
}
MENLO = "/System/Library/Fonts/Menlo.ttc"
FALLBACKS = ["/System/Library/Fonts/Apple Symbols.ttf", "/System/Library/Fonts/SFNSMono.ttf",
             "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"]
EMOJI = "/System/Library/Fonts/Apple Color Emoji.ttc"
F = {}

def cmap_of(path, idx=0):
    f = TTCollection(path).fonts[idx] if path.endswith(".ttc") else TTFont(path)
    return set(f.getBestCmap().keys())

def init():
    if "reg" in F:
        return
    F["reg"] = ImageFont.truetype(MENLO, 20, index=0)
    F["bold"] = ImageFont.truetype(MENLO, 20, index=1)
    F["menlo_cmap"] = cmap_of(MENLO)
    F["fb"] = [(ImageFont.truetype(p, 20), cmap_of(p)) for p in FALLBACKS if os.path.exists(p)]
    F["emoji"] = ImageFont.truetype(EMOJI, 40)
    F["emoji_cache"] = {}

def col(c, default):
    if c.startswith("#"):
        return tuple(int(c[i:i + 2], 16) for i in (1, 3, 5))
    return NAMED.get(c, default)

def blend(a, b, t):
    return tuple(int(a[i] * (1 - t) + b[i] * t) for i in range(3))

def wide(ch):
    return ord(ch) >= 0x1F000

def draw_box(d, ch, x, y, fg):
    cx, cy = x + CW // 2, y + CH // 2
    o = ord(ch)
    if ch == "█":
        d.rectangle([x, y, x + CW - 1, y + CH - 1], fill=fg); return True
    if ch in "░▒▓":
        t = {"░": .25, "▒": .5, "▓": .75}[ch]
        d.rectangle([x, y + 2, x + CW - 1, y + CH - 3], fill=blend(DEF_BG, fg, t)); return True
    if ch == "▌":
        d.rectangle([x, y, x + CW // 2 - 1, y + CH - 1], fill=fg); return True
    if ch == "▐":
        d.rectangle([x + CW // 2, y, x + CW - 1, y + CH - 1], fill=fg); return True
    if ch == "▀":
        d.rectangle([x, y, x + CW - 1, y + CH // 2 - 1], fill=fg); return True
    if ch == "▄":
        d.rectangle([x, y + CH // 2, x + CW - 1, y + CH - 1], fill=fg); return True
    if 0x2581 <= o <= 0x2587:
        hgt = CH * (o - 0x2580) // 8
        d.rectangle([x, y + CH - hgt, x + CW - 1, y + CH - 1], fill=fg); return True
    if 0x2800 <= o <= 0x28FF:
        bits = o - 0x2800
        pos = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)]
        for i, (dx, dy) in enumerate(pos):
            if bits & (1 << i):
                px, py = x + 2 + dx * 6, y + 2 + dy * 6
                d.rectangle([px, py, px + 3, py + 3], fill=fg)
        return True
    lines = {
        "─": (1, 1, 0, 0), "│": (0, 0, 1, 1), "┌": (0, 1, 0, 1), "┐": (1, 0, 0, 1), "└": (0, 1, 1, 0),
        "┘": (1, 0, 1, 0), "├": (0, 1, 1, 1), "┤": (1, 0, 1, 1), "┬": (1, 1, 0, 1), "┴": (1, 1, 1, 0),
        "┼": (1, 1, 1, 1), "━": (2, 2, 0, 0), "┃": (0, 0, 2, 2), "┏": (0, 2, 0, 2), "┓": (2, 0, 0, 2),
        "┗": (0, 2, 2, 0), "┛": (2, 0, 2, 0),
    }
    if ch in lines:
        l, r, u, dn = lines[ch]
        def th(v): return 2 if v == 1 else 4
        if l: d.rectangle([x, cy - th(l) // 2, cx, cy + th(l) // 2], fill=fg)
        if r: d.rectangle([cx, cy - th(r) // 2, x + CW - 1, cy + th(r) // 2], fill=fg)
        if u: d.rectangle([cx - th(u) // 2, y, cx + th(u) // 2, cy], fill=fg)
        if dn: d.rectangle([cx - th(dn) // 2, cy, cx + th(dn) // 2, y + CH - 1], fill=fg)
        return True
    return False

def emoji(img, ch, x, y):
    cache = F["emoji_cache"]
    if ch not in cache:
        e = Image.new("RGBA", (64, 64), (0, 0, 0, 0))
        ImageDraw.Draw(e).text((2, 2), ch, font=F["emoji"], embedded_color=True)
        bb = e.getbbox() or (0, 0, 64, 64)
        cache[ch] = e.crop(bb).resize((20, 20), Image.LANCZOS)
    img.paste(cache[ch], (x + 2, y + 2), cache[ch])

def term_image(cols, rows):
    init()
    img = Image.new("RGB", (CW * cols, CH * len(rows)), DEF_BG)
    d = ImageDraw.Draw(img)
    for r, runs in enumerate(rows):
        x, y = 0, r * CH
        for fg, bg, bold, text in runs:
            fgc, bgc = col(fg, DEF_FG), col(bg, DEF_BG)
            for ch in text:
                w2 = wide(ch)
                cw = CW * (2 if w2 else 1)
                if bgc != DEF_BG:
                    d.rectangle([x, y, x + cw - 1, y + CH - 1], fill=bgc)
                if ch != " ":
                    if w2:
                        emoji(img, ch, x, y)
                    elif not draw_box(d, ch, x, y, fgc):
                        o = ord(ch)
                        f = F["bold" if bold else "reg"]
                        if o not in F["menlo_cmap"]:
                            f = next((ff for ff, cm in F["fb"] if o in cm), f)
                        d.text((x, y + 18), ch, font=f, fill=fgc, anchor="ls")
                x += cw
    return img


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    data = json.load(open(sys.argv[1]))
    term_image(data["cols"], data["rows"]).quantize(128).save(sys.argv[2], optimize=True)
