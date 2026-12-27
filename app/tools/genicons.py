#!/usr/bin/env python3
"""Render Mail's line icons into the coverage pictures app/ui/icons/<name>-<size>.png.

  app/tools/genicons.py [chrome]

The shapes are the design's (tasks/mail/design/mail.py and the design kit): SVG paths on a 12 x 12 grid with a
1.4 stroke. Like MeoOS's own tools/design/genicons.py, each icon is rendered by headless Chrome at the size it is
shown in, never scaled, so it looks as it does on the design boards and in the system apps. The pictures are white
with the coverage in alpha; the UI colours them (Image.colorize). Run it after changing ICONS and commit the
pictures. Needs Google Chrome or Chromium, and Pillow.
"""
import os, subprocess, sys, tempfile
from PIL import Image

ICONS = {
    "compose": "M9 1.5L10.5 3 5.5 8 3.5 8.5 4 6.5z M9.5 7v3.5h-8v-8H5",
    "reply": "M5 3L2 6l3 3 M2 6h5a3 3 0 0 1 3 3v1",
    "replyall": "M4 3L1 6l3 3M7 3L4 6l3 3 M4 6h4a3 3 0 0 1 3 3v1",
    "forward": "M7 3l3 3-3 3 M10 6H5a3 3 0 0 0-3 3v1",
    "archive": "M1.5 2.5h9v2.5h-9zM2.5 5v5h7V5M4.5 7h3",
    "junk": "M1.5 6a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0 -9 0z M2.8 2.8l6.4 6.4",
    "star": "M6 1.5l1.4 2.9 3.1.4-2.3 2.2.6 3.1L6 8.6l-2.8 1.5.6-3.1-2.3-2.2 3.1-.4z",
    "clip": "M8.5 3.5L4.5 7.5a1 1 0 0 0 1.5 1.5l4-4a2.2 2.2 0 0 0-3-3l-4.5 4.5a3.2 3.2 0 0 0 4.5 4.5L10 8",
    "inbox": "M1.5 6.5L3 2h6l1.5 4.5V10h-9zM1.5 6.5h2.8l.7 1.5h2l.7-1.5h2.8",
    "sent": "M1.5 6l9-4.5L8 10.5 5.8 7zM5.8 7l4.7-5.5",
    "draft": "M2.5 1.5h5l2 2v7h-7z M4.5 6h3M4.5 8h3",
    "bin": "M1.8 3.5h8.4M4.5 3.5V1.8h3v1.7M2.8 3.5l.6 6.8h5.2l.6-6.8M6 5.6v2.8",
    "close": "M3 3l6 6M9 3L3 9",
    "chevron": "M3 4.5L6 7.5l3-3",
}
# The sizes each icon is shown at.
SIZES = {name: (10,) for name in ICONS} | {"close": (8, 10), "chevron": (12,)}
CHROMES = ("google-chrome", "chromium", "chromium-browser",
           "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")


def render(chrome, names, size):
    svgs = "".join(f'<svg width="{size}" height="{size}" viewBox="0 0 12 12" fill="none" stroke="#fff" '
                   f'stroke-width="1.4" style="display:block;float:left"><path d="{ICONS[n]}"/></svg>' for n in names)
    w = size * len(names)
    with tempfile.TemporaryDirectory() as tmp:
        page, png = os.path.join(tmp, "icons.html"), os.path.join(tmp, "icons.png")
        with open(page, "w", encoding="utf-8") as f:
            f.write(f'<!DOCTYPE html><html><body style="margin:0;background:#000;width:{w}px">{svgs}</body></html>')
        subprocess.run([chrome, "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
                        "--force-device-scale-factor=1", f"--window-size={max(w, 500)},{size * 4}",
                        f"--screenshot={png}", "file://" + page], check=True, capture_output=True, timeout=120)
        return Image.open(png).convert("L").crop((0, 0, w, size))


def main():
    chrome = next((c for c in sys.argv[1:] + list(CHROMES)
                   if os.path.exists(c) or subprocess.run(["which", c], capture_output=True).returncode == 0), None)
    if not chrome:
        sys.exit("genicons: no Chrome found; pass its path")
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ui", "icons")
    for size in sorted({s for sizes in SIZES.values() for s in sizes}):
        names = [n for n in ICONS if size in SIZES[n]]
        row = render(chrome, names, size)
        for i, name in enumerate(names):
            alpha = row.crop((i * size, 0, (i + 1) * size, size))
            icon = Image.new("RGBA", (size, size), (255, 255, 255, 0))
            icon.putalpha(alpha)
            icon.save(os.path.join(out, f"{name}-{size}.png"), optimize=True)
    print("icons written to", os.path.normpath(out))


main()
