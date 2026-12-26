"""Draws icon.ico: a ring that runs smoothly and then has a hitch. python3 assets/icon.py (needs Pillow)"""
import math, os, struct
from PIL import Image, ImageDraw

BACK, FRONT, DOT = (15, 82, 87, 255), (255, 255, 255, 255), (255, 176, 59, 255)

def draw(size):
    k = 8
    n = size * k
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, n - 1, n - 1), n * 0.22, fill=BACK)
    c, r, w = n / 2, n * 0.29, n * (0.13 if size < 32 else 0.11)
    d.arc((c - r - w / 2, c - r - w / 2, c + r + w / 2, c + r + w / 2), -5, 275, fill=FRONT, width=round(w))
    a = math.radians(-45)
    x, y, s = c + r * math.cos(a), c + r * math.sin(a), w * 0.78
    d.ellipse((x - s, y - s, x + s, y + s), fill=DOT)
    return im.resize((size, size), Image.LANCZOS)

def bmp(im):  # 32-bit picture as icons want it: upside down, blue first, plus an empty mask
    n = im.width
    p = im.load()
    rows = b"".join(bytes((p[x, y][2], p[x, y][1], p[x, y][0], p[x, y][3])) for y in range(n - 1, -1, -1) for x in range(n))
    return struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0) + rows + bytes((n + 31) // 32 * 4 * n)

sizes = [16, 20, 24, 32, 48, 64]
data = [bmp(draw(s)) for s in sizes]
at = 6 + 16 * len(sizes)
head = struct.pack("<HHH", 0, 1, len(sizes))
for s, b in zip(sizes, data):
    head += struct.pack("<BBBBHHII", s, s, 0, 0, 1, 32, len(b), at)
    at += len(b)
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "icon.ico"), "wb").write(head + b"".join(data))
