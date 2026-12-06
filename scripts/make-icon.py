"""Draw the rekordcraft app icon and write assets/rekordcraft.icns (needs Pillow and macOS iconutil).

A dark rounded square with a record: grooves, a blue arc and a white label.
"""
import math
import os
import shutil
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def draw(size: int) -> Image.Image:
    s = 1024
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    # The tile: macOS icon grid (824 px square, 185 px radius) with a soft shadow.
    m = (s - 824) // 2
    shadow = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((m, m + 12, s - m, s - m + 12), 185, fill=(0, 0, 0, 140))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(14)))
    tile = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    td = ImageDraw.Draw(tile)
    for y in range(m, s - m):
        k = (y - m) / 824
        c = int(0x2a - 0x1a * k)
        td.line((m, y, s - m, y), fill=(c, c, c + 2, 255))
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle((m, m, s - m, s - m), 185, fill=255)
    img.paste(tile, (0, 0), mask)
    d = ImageDraw.Draw(img)
    cx = cy = s // 2
    # The record and its grooves.
    r = 330
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(12, 12, 14, 255))
    for g in range(r - 18, 120, -14):
        d.ellipse((cx - g, cy - g, cx + g, cy + g), outline=(34, 34, 38, 255), width=2)
    # A blue arc around the edge, like a playing position ring.
    w = 26
    d.arc((cx - r - 4, cy - r - 4, cx + r + 4, cy + r + 4), start=-90, end=150, fill=(20, 115, 233, 255), width=w)
    # The label: white with a dark spindle hole.
    lr = 105
    d.ellipse((cx - lr, cy - lr, cx + lr, cy + lr), fill=(236, 236, 240, 255))
    d.ellipse((cx - 18, cy - 18, cx + 18, cy + 18), fill=(20, 20, 22, 255))
    # A highlight sweeping across the grooves.
    hl = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    hd = ImageDraw.Draw(hl)
    hd.pieslice((cx - r + 30, cy - r + 30, cx + r - 30, cy + r - 30), 200, 235, fill=(255, 255, 255, 22))
    img.alpha_composite(hl)
    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    out = os.path.join(ROOT, "assets", "rekordcraft.icns")
    tmp = tempfile.mkdtemp()
    iconset = os.path.join(tmp, "rekordcraft.iconset")
    os.makedirs(iconset)
    for base in (16, 32, 128, 256, 512):
        draw(base).save(os.path.join(iconset, f"icon_{base}x{base}.png"))
        draw(base * 2).save(os.path.join(iconset, f"icon_{base}x{base}@2x.png"))
    draw(1024).save(os.path.join(ROOT, "assets", "rekordcraft.png"))
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", out], check=True)
    shutil.rmtree(tmp)
    print(out)


if __name__ == "__main__":
    sys.exit(main())
