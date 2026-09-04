"""Regenerates the Tauri app icons from frontend/res/taskitty-cat-logo.png.

The PNGs and .ico under src-tauri/icons/ are listed in tauri.conf.json
(`bundle.icon`): they drive the window/taskbar icon (Windows exe resource)
and the installers. Re-run after swapping the logo:  npm run icons
"""
import os
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "frontend", "res", "taskitty-cat-logo.png")
OUT_DIR = os.path.join(ROOT, "src-tauri", "icons")


def main() -> None:
    img = Image.open(SRC).convert("RGBA")

    # PNGs referenced by tauri.conf.json `bundle.icon`.
    for name, size in (("32x32.png", 32), ("128x128.png", 128)):
        out = os.path.join(OUT_DIR, name)
        img.resize((size, size), Image.Resampling.LANCZOS).save(out)
        print(f"make-icons: {name} ({size}x{size})")

    # Multi-resolution .ico for the Windows exe resource + installers.
    ico = os.path.join(OUT_DIR, "icon.ico")
    img.save(ico, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128)])
    print("make-icons: icon.ico (16/24/32/48/64/128)")


if __name__ == "__main__":
    main()