"""Draws the icon of L2 Studio (needs Pillow): python3 tools/studio_icon.py"""
from pathlib import Path
from PIL import Image, ImageDraw

N = 1024  # drawn large and scaled down
OUT = Path(__file__).resolve().parent.parent / "game-editor" / "icon"


def draw(small):
    # small sizes: thicker letters, no details
    grad = Image.new("RGBA", (N, N))
    g = ImageDraw.Draw(grad)
    top, bottom = (58, 92, 190), (28, 34, 62)
    for y in range(N):
        t = y / N
        g.line([(0, y), (N, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)) + (255,))
    mask = Image.new("L", (N, N), 0)
    m = 24 if small else 56
    ImageDraw.Draw(mask).rounded_rectangle([m, m, N - m, N - m], radius=200, fill=255)
    im = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    im.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(im)
    w = 128 if small else 100

    def stroke(points, color):
        d.line(points, fill=color, width=w, joint="curve")
        for x, y in points:
            d.ellipse([x - w / 2, y - w / 2, x + w / 2, y + w / 2], fill=color)

    white, blue = (240, 244, 255, 255), (112, 214, 200, 255)
    y0, y1 = (260, 764) if small else (290, 700)
    stroke([(250, y0), (250, y1), (400, y1)], white)
    # the 2: an arc, a diagonal and a foot
    cx, r = 675, 118
    cy = y0 + r
    import math
    arc = [(cx + r * math.cos(math.radians(a)), cy + r * math.sin(math.radians(a))) for a in range(-170, 41, 6)]
    stroke(arc + [(cx - r, y1), (cx + r + 12, y1)], blue)
    if not small:
        # the line where the debugger stands, with its breakpoint
        d.rounded_rectangle([330, 822, 790, 850], radius=14, fill=(236, 188, 84, 255))
        d.ellipse([222, 800, 294, 872], fill=(238, 100, 100, 255))
    return im


OUT.mkdir(parents=True, exist_ok=True)
for size in (16, 24, 32, 48, 64, 128, 256, 512):
    draw(size <= 32).resize((size, size), Image.LANCZOS).save(OUT / f"l2-studio-{size}.png", optimize=True)
