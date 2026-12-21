# Holmbar logo: draws every icon file from one design, in code.
#
# The mark is an "H" made of two river banks (sand-coloured pillars) with a
# small amber island, the holm, floating in the channel between them. Water
# ripples sit under the island. No part of it comes from the old app icon.
#
#   python make_holmbar_logo.py --out holmbar-logo-pack
#
# Needs: pip install pillow numpy
# It only writes inside the folder you give it, never into your project.
import argparse
import io
import os
import struct
import zipfile

import numpy as np
from PIL import Image, ImageDraw, ImageFont

# Colours.
BG1 = (0x16, 0x5E, 0x59)      # deep water, top left
BG2 = (0x06, 0x1D, 0x1C)      # deep water, bottom right
SAND = (0xF5, 0xEB, 0xD6)     # the banks
AMBER = (0xFF, 0xB8, 0x4D)    # the island, left
CORAL = (0xFF, 0x74, 0x47)    # the island, right
DARK = (0x12, 0x3F, 0x3C)     # banks on a light taskbar
AMBER_D = (0xF2, 0x9A, 0x1F)  # island on a light taskbar
CORAL_D = (0xE4, 0x57, 0x2E)

# Shapes as fractions of the icon (0 to 1). Bigger sizes get the full
# design; 32 px and below get bolder, simpler shapes so they stay readable.
FULL = dict(banks=((0.24, 0.38), (0.62, 0.76)), y=(0.22, 0.78),
            isle=(0.41, 0.59, 0.435, 0.545))
SMALL = dict(banks=((0.20, 0.38), (0.62, 0.80)), y=(0.20, 0.80),
             isle=(0.41, 0.59, 0.42, 0.58))
RIPPLES = [(0.5, 0.07, 0.64, 0.02), (0.5, 0.04, 0.70, 0.02)]  # centre, half width, y, thickness


def lin(w, h, c1, c2, mode):
    xs = np.linspace(0, 1, w, dtype=np.float32)[None, :]
    ys = np.linspace(0, 1, h, dtype=np.float32)[:, None]
    t = (xs + ys) / 2 if mode == "diag" else xs + 0 * ys
    a, b = np.array(c1, np.float32), np.array(c2, np.float32)
    rgb = a + (b - a) * t[..., None]
    return np.dstack([rgb, np.full((h, w), 255, np.float32)]).astype(np.uint8)


def paint(img, box, radius, fill, alpha=1.0):
    x0, y0, x1, y1 = [int(round(v)) for v in box]
    w, h = max(1, x1 - x0), max(1, y1 - y0)
    mask = Image.new("L", (w, h), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, w - 1, h - 1), int(round(radius)), fill=int(255 * alpha))
    if fill[0] == "solid":
        layer = Image.new("RGBA", (w, h), fill[1] + (255,))
    else:
        layer = Image.fromarray(lin(w, h, fill[1], fill[2], fill[3]), "RGBA")
    layer.putalpha(mask)
    img.alpha_composite(layer, (x0, y0))


def glow(img, centre, radius, colour, strength):
    n = img.width
    ys, xs = np.mgrid[0:n, 0:n]
    d = np.sqrt((xs - centre[0]) ** 2 + (ys - centre[1]) ** 2) / radius
    a = np.clip(1 - d, 0, 1) ** 2 * strength * 255
    layer = np.zeros((n, n, 4), np.uint8)
    layer[..., :3] = colour
    layer[..., 3] = a.astype(np.uint8)
    img.alpha_composite(Image.fromarray(layer, "RGBA"))


def scale_for(size, kind):
    if kind == "tile":
        return 1.0
    return 1.25 if size <= 32 else 1.45


def render(size, kind="tile"):
    """kind: tile (on a plate), mark (no plate, for dark), marklight (for light)."""
    ss = 8 if size <= 256 else 2
    n = size * ss
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    g = SMALL if size <= 32 else FULL
    k = scale_for(size, kind)

    def T(u):
        return (0.5 + (u - 0.5) * k) * n

    light = kind == "marklight"
    bank = DARK if light else SAND
    isle = (AMBER_D, CORAL_D) if light else (AMBER, CORAL)
    if kind == "tile":
        pad = size * 0.04 * ss
        paint(img, (pad, pad, n - pad, n - pad), 0.22 * (n - 2 * pad), ("grad", BG1, BG2, "diag"))
        if size >= 64:
            glow(img, (0.5 * n, 0.49 * n), 0.24 * n, AMBER, 0.26)
    for x0, x1 in g["banks"]:
        paint(img, (T(x0), T(g["y"][0]), T(x1), T(g["y"][1])), (T(x1) - T(x0)) / 2, ("solid", bank))
    a, b, c, d = g["isle"]
    paint(img, (T(a), T(c), T(b), T(d)), (T(d) - T(c)) / 2, ("grad", isle[0], isle[1], "h"))
    if size >= 64:
        for cx, hw, y, th in RIPPLES:
            paint(img, (T(cx - hw), T(y), T(cx + hw), T(y + th)), (T(y + th) - T(y)) / 2, ("solid", bank), 0.45)
    return img.resize((size, size), Image.LANCZOS)


def write_ico(path, sizes):
    """An .ico with each size drawn on its own, stored as PNG."""
    blobs = []
    for s in sizes:
        buf = io.BytesIO()
        render(s).save(buf, "PNG", optimize=True)
        blobs.append((s, buf.getvalue()))
    head = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries, data = b"", b""
    for s, blob in blobs:
        w = 0 if s >= 256 else s
        entries += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(blob), offset + len(data))
        data += blob
    with open(path, "wb") as f:
        f.write(head + entries + data)


def hexc(c):
    return "#%02X%02X%02X" % c


def svg(kind):
    """The same design as a vector file."""
    g, k = FULL, scale_for(1024, kind)
    S = 1024

    def T(u):
        return (0.5 + (u - 0.5) * k) * S

    light = kind == "marklight"
    bank = DARK if light else SAND
    isle = (AMBER_D, CORAL_D) if light else (AMBER, CORAL)
    o = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">',
         '<title>Holmbar</title><defs>',
         f'<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{hexc(BG1)}"/><stop offset="1" stop-color="{hexc(BG2)}"/></linearGradient>',
         f'<linearGradient id="isle" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="{hexc(isle[0])}"/><stop offset="1" stop-color="{hexc(isle[1])}"/></linearGradient>',
         f'<radialGradient id="glow"><stop offset="0" stop-color="{hexc(AMBER)}" stop-opacity=".26"/><stop offset="1" stop-color="{hexc(AMBER)}" stop-opacity="0"/></radialGradient>',
         '</defs>']
    if kind == "tile":
        pad = S * 0.04
        o.append(f'<rect x="{pad:.1f}" y="{pad:.1f}" width="{S - 2 * pad:.1f}" height="{S - 2 * pad:.1f}" rx="{0.22 * (S - 2 * pad):.1f}" fill="url(#bg)"/>')
        o.append(f'<circle cx="{0.5 * S:.1f}" cy="{0.49 * S:.1f}" r="{0.24 * S:.1f}" fill="url(#glow)"/>')
    for x0, x1 in g["banks"]:
        w = T(x1) - T(x0)
        o.append(f'<rect x="{T(x0):.1f}" y="{T(g["y"][0]):.1f}" width="{w:.1f}" height="{T(g["y"][1]) - T(g["y"][0]):.1f}" rx="{w / 2:.1f}" fill="{hexc(bank)}"/>')
    a, b, c, d = g["isle"]
    o.append(f'<rect x="{T(a):.1f}" y="{T(c):.1f}" width="{T(b) - T(a):.1f}" height="{T(d) - T(c):.1f}" rx="{(T(d) - T(c)) / 2:.1f}" fill="url(#isle)"/>')
    for cx, hw, y, th in RIPPLES:
        o.append(f'<rect x="{T(cx - hw):.1f}" y="{T(y):.1f}" width="{T(cx + hw) - T(cx - hw):.1f}" height="{T(y + th) - T(y):.1f}" rx="{(T(y + th) - T(y)) / 2:.1f}" fill="{hexc(bank)}" fill-opacity=".45"/>')
    o.append("</svg>")
    return "\n".join(o)


FONT = "/usr/share/fonts/truetype/google-fonts/ofl/dmsans/DMSans[opsz,wght].ttf"


def font(px, weight=700):
    try:
        f = ImageFont.truetype(FONT, px)
        f.set_variation_by_axes([min(40, max(9, px / 4)), weight])
        return f
    except Exception:
        return ImageFont.truetype("DejaVuSans-Bold.ttf", px)


def social(path):
    W, H = 1280, 640
    bg = Image.fromarray(lin(W, H, (0x0E, 0x13, 0x13), (0x04, 0x07, 0x07), "diag"), "RGBA")
    bg.alpha_composite(render(400), (100, 120))
    dr = ImageDraw.Draw(bg)
    dr.text((570, 195), "Holmbar", font=font(150), fill=SAND + (255,))
    tag = font(42, 500)
    dr.text((576, 372), "A tiny island for your", font=tag, fill=SAND + (210,))
    dr.text((576, 424), "Windows 11 screen.", font=tag, fill=SAND + (210,))
    pill = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    paint(pill, (576, 500, 696, 520), 10, ("grad", AMBER, CORAL, "h"))
    bg.alpha_composite(pill)
    bg.convert("RGB").save(path)


def sheet(path):
    W, H = 1500, 940
    im = Image.new("RGBA", (W, H), (0x0F, 0x17, 0x16, 255))
    dr = ImageDraw.Draw(im)
    dr.rectangle((0, 560, W, H), fill=(0xF4, 0xF1, 0xEA, 255))
    lab = font(22, 500)
    dr.text((60, 24), "Holmbar logo pack", font=font(30), fill=SAND)
    im.alpha_composite(render(340), (60, 90))
    dr.text((60, 440), "tile (main icon)", font=lab, fill=(200, 200, 190))
    im.alpha_composite(render(340, "mark"), (460, 90))
    dr.text((460, 440), "mark only, dark taskbar", font=lab, fill=(200, 200, 190))
    x = 860
    for s in (128, 64, 48, 32, 24, 16):
        im.alpha_composite(render(s), (x, 90 + 128 - s))
        x += s + 28
    dr.text((860, 240), "actual sizes: 128 / 64 / 48 / 32 / 24 / 16", font=lab, fill=(200, 200, 190))
    zx = 860
    for s in (16, 32):
        z = render(s).resize((s * 6, s * 6), Image.NEAREST)
        im.alpha_composite(z, (zx, 290))
        zx += s * 6 + 40
    dr.text((860, 500), "16 and 32 px, zoomed 6x", font=lab, fill=(200, 200, 190))
    im.alpha_composite(render(300, "marklight"), (60, 600))
    dr.text((60, 910), "mark only, light taskbar", font=lab, fill=(60, 60, 55))
    im.alpha_composite(render(300), (440, 600))
    dr.text((440, 910), "tile on light", font=lab, fill=(60, 60, 55))
    for i, s in enumerate((48, 32, 24, 16)):
        im.alpha_composite(render(s, "marklight"), (860 + i * 90, 640))
    dr.text((860, 720), "light-taskbar sizes", font=lab, fill=(60, 60, 55))
    im.convert("RGB").save(path)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="holmbar-logo-pack")
    out = ap.parse_args().out

    def at(*p):
        path = os.path.join(out, *p)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        return path

    write_ico(at("res", "holmbar.ico"), [16, 20, 24, 32, 40, 48, 64, 96, 128, 256])
    render(150).save(at("package", "content", "Assets", "logo.png"))
    render(256).save(at("package", "content", "Assets", "logo44.png"))
    store = ("package", "store", "Assets")
    for name, size in (("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)):
        for scale in (100, 200):
            render(size * scale // 100).save(at(*store, f"{name}.scale-{scale}.png"))
    for size in (16, 20, 24, 32, 40, 48, 64, 256):
        render(size).save(at(*store, f"Square44x44Logo.targetsize-{size}.png"))
        render(size, "mark").save(at(*store, f"Square44x44Logo.targetsize-{size}_altform-unplated.png"))
        render(size, "marklight").save(at(*store, f"Square44x44Logo.targetsize-{size}_altform-lightunplated.png"))
    render(1024).save(at("source", "logo-master.png"))
    render(1024, "mark").save(at("source", "logo-mark.png"))
    render(256, "marklight").save(at("source", "logo-mark-light.png"))
    render(30).resize((256, 256), Image.NEAREST).save(at("source", "logo-small-preview.png"))
    for kind, name in (("tile", "logo.svg"), ("mark", "logo-mark.svg"), ("marklight", "logo-mark-light.svg")):
        with open(at("source", name), "w", encoding="utf-8") as f:
            f.write(svg(kind))
    social(at("social", "social-preview.png"))
    sheet(at("preview-sheet.png"))
    print("done:", out)


if __name__ == "__main__":
    main()
