"""Узор прямоугольного ковра `rug`: тёмно-синее поле, ромб с лозой, розетка, волна по кайме.

Два цвета и линии, как у ковров FA. Пишет картинку узора в папку из первого аргумента
(по умолчанию — текущую); ковёр из неё снят в Blender с плетением Fabric019 (ambientCG)
и доведён обводкой и тенью. Предметы 32e46ec.

    python tools/rug_rect.py <папка>
"""
import math, os, random
from PIL import Image, ImageDraw
import sys
TMP = sys.argv[1] if len(sys.argv) > 1 else '.'
W, H = 4000, 2550; cx, cy = W // 2, H // 2
field, line, band = (44, 50, 78), (204, 188, 152), (26, 28, 46)
im = Image.new("RGB", (W, H), band); d = ImageDraw.Draw(im)
B = 300  # ширина каймы
d.rectangle([B, B, W - B, H - B], fill=field)
def leaf(bx, by, ang, L, Wd, col=line):
    ca, sa = math.cos(ang), math.sin(ang); pts = []
    for t in range(21):
        u = t / 20; w = Wd * math.sin(u * math.pi); pts.append((bx + ca * L * u - sa * w, by + sa * L * u + ca * w))
    for t in range(20, -1, -1):
        u = t / 20; w = Wd * math.sin(u * math.pi); pts.append((bx + ca * L * u + sa * w, by + sa * L * u - ca * w))
    d.polygon(pts, fill=col); d.line([(bx, by), (bx + ca * L * 0.8, by + sa * L * 0.8)], fill=field, width=5)
# центральный медальон: ромб линиями с лозой по контуру
rx, ry = 1150, 760
rh = [(cx, cy - ry), (cx + rx, cy), (cx, cy + ry), (cx - rx, cy)]
d.polygon(rh, outline=line, width=12)
rh2 = [(cx, cy - ry + 90), (cx + rx - 140, cy), (cx, cy + ry - 90), (cx - rx + 140, cy)]
d.polygon(rh2, outline=line, width=6)
for (x0, y0), (x1, y1) in zip(rh, rh[1:] + rh[:1]):
    n = 9; ang = math.atan2(y1 - y0, x1 - x0)
    for k in range(n):
        t = (k + 0.5) / n; bx, by = x0 + (x1 - x0) * t, y0 + (y1 - y0) * t
        leaf(bx, by, ang + (0.8 if k % 2 else -0.8) - math.pi / 2 * 0 , 150, 40)
# розетка в центре
for i in range(12):
    a = i * math.tau / 12; w = math.tau / 24
    pts = [(cx + (150 + 380 * math.sin(t / 20 * math.pi) ** 0.8) * math.cos(a - w + 2 * w * t / 20),
            cy + (150 + 380 * math.sin(t / 20 * math.pi) ** 0.8) * math.sin(a - w + 2 * w * t / 20)) for t in range(21)]
    d.line(pts, fill=line, width=12, joint="curve")
d.ellipse([cx - 150, cy - 150, cx + 150, cy + 150], outline=line, width=12)
d.ellipse([cx - 50, cy - 50, cx + 50, cy + 50], fill=line)
# угловые четверть-розетки поля
for sx, sy in ((B, B), (W - B, B), (B, H - B), (W - B, H - B)):
    for r in (260, 200):
        d.ellipse([sx - r, sy - r, sx + r, sy + r], outline=line, width=10 if r == 260 else 6)
    for i in range(16):
        a = i * math.tau / 16; x, y = sx + 320 * math.cos(a), sy + 320 * math.sin(a)
        if B + 20 < x < W - B - 20 and B + 20 < y < H - B - 20:
            d.ellipse([x - 16, y - 16, x + 16, y + 16], fill=line)
# звёздочки по полю
random.seed(9)
for i in range(90):
    x, y = random.uniform(B + 80, W - B - 80), random.uniform(B + 80, H - B - 80)
    if abs(x - cx) / rx + abs(y - cy) / ry < 1.12: continue
    if min(math.hypot(x - sx, y - sy) for sx in (B, W - B) for sy in (B, H - B)) < 380: continue
    s = random.choice([10, 14, 18])
    d.polygon([(x, y - s * 2), (x + s * 0.5, y), (x, y + s * 2), (x - s * 0.5, y)], fill=line)
    d.polygon([(x - s * 2, y), (x, y + s * 0.5), (x + s * 2, y), (x, y - s * 0.5)], fill=line)
for r_ in [(0,0,W,B),(0,H-B,W,H),(0,0,B,H),(W-B,0,W,H)]:
    d.rectangle(r_, fill=band)
for m, w in [(40, 14), (B - 24, 14), (B + 26, 6)]:
    d.rectangle([m, m, W - m, H - m], outline=line, width=w)
# кайма: бегущая волна с точками
def wave(x0, y0, x1, y1, n):
    L = math.hypot(x1 - x0, y1 - y0); ux, uy = (x1 - x0) / L, (y1 - y0) / L; px, py = -uy, ux
    pts = []
    for s in range(n * 24 + 1):
        t = s / (n * 24); a = 55 * math.sin(t * n * math.tau)
        pts.append((x0 + ux * L * t + px * a, y0 + uy * L * t + py * a))
    d.line(pts, fill=line, width=12)
    for k in range(n):
        t = (k + 0.25) / n; x, y = x0 + ux * L * t + px * 85, y0 + uy * L * t + py * 85
        d.ellipse([x - 14, y - 14, x + 14, y + 14], fill=line)
        t = (k + 0.75) / n; x, y = x0 + ux * L * t - px * 85, y0 + uy * L * t - py * 85
        d.ellipse([x - 14, y - 14, x + 14, y + 14], fill=line)
mb = (40 + B - 24) / 2
wave(mb + 60, mb, W - mb - 60, mb, 22); wave(mb + 60, H - mb, W - mb - 60, H - mb, 22)
wave(mb, mb + 60, mb, H - mb - 60, 13); wave(W - mb, mb + 60, W - mb, H - mb - 60, 13)

im.resize((W // 2, H // 2), Image.LANCZOS).save(os.path.join(TMP, "rug.png")); print("ok")
