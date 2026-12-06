"""Render assets/rekordcraft.svg into assets/rekordcraft.png and assets/rekordcraft.icns.

Needs rsvg-convert (brew install librsvg) and macOS iconutil.
"""
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SVG = os.path.join(ROOT, "assets", "rekordcraft.svg")


def render(size: int, out: str) -> None:
    subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), SVG, "-o", out], check=True)


def main() -> None:
    out = os.path.join(ROOT, "assets", "rekordcraft.icns")
    tmp = tempfile.mkdtemp()
    iconset = os.path.join(tmp, "rekordcraft.iconset")
    os.makedirs(iconset)
    for base in (16, 32, 128, 256, 512):
        render(base, os.path.join(iconset, f"icon_{base}x{base}.png"))
        render(base * 2, os.path.join(iconset, f"icon_{base}x{base}@2x.png"))
    render(1024, os.path.join(ROOT, "assets", "rekordcraft.png"))
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", out], check=True)
    shutil.rmtree(tmp)
    print(out)


if __name__ == "__main__":
    sys.exit(main())
