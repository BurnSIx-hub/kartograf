"""Встроенные тюремные решётки: полоса стены `wall_bars` и створка `door_bars`.

    bars.py папка_assets_builtin

Сверху решётка — две полосы железа и торцы прутьев между ними. Полоса бесшовная: прутья
идут с шагом, кратным её длине; высота — толщина × 256, как у прочих встроенных стен.
"""
import sys
from PIL import Image, ImageDraw

B = sys.argv[1]
K = 4
INK = (18, 18, 21, 255)
IRON = (96, 98, 104, 255)
DARK = (58, 59, 65, 255)
LIGHT = (158, 161, 168, 255)


def bars(length, thick, pitch, scale):
    """Решётка `length`×`thick` точек, прут через каждые `pitch`; `scale` — точек на 1/256 клетки."""
    s = K * scale
    im = Image.new("RGBA", (int(length * K), int(thick * K)), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    w, h = im.size
    mid = h / 2
    rail = 9 * s
    d.rectangle((0, mid - rail - 2.5 * s, w, mid + rail + 2.5 * s), fill=INK)
    d.rectangle((0, mid - rail, w, mid + rail), fill=DARK)
    d.rectangle((0, mid - rail, w, mid - rail + 4 * s), fill=IRON)
    r = 11 * s
    n = round(length / pitch)
    for i in range(n):
        x = (i + 0.5) * w / n
        d.ellipse((x - r - 3 * s, mid - r - 3 * s, x + r + 3 * s, mid + r + 3 * s), fill=INK)
        d.ellipse((x - r, mid - r, x + r, mid + r), fill=IRON)
        d.ellipse((x - r * 0.62, mid - r * 0.72, x + r * 0.2, mid + r * 0.1), fill=LIGHT)
    return im.resize((int(length), int(thick)), Image.LANCZOS)


bars(512, 36, 51.2, 1.0).save(f"{B}/walls/bars.webp", lossless=True)
C = 512
leaf = Image.new("RGBA", (C, C), (0, 0, 0, 0))
t = 80
leaf.alpha_composite(bars(C - 24, t, (C - 24) / 5, 2.0), (12, (C - t) // 2))
d = ImageDraw.Draw(leaf)
# Торцы рамы: у петли скоба, у замка — коробка.
d.rectangle((C - 42, C // 2 - 46, C - 12, C // 2 + 46), fill=INK)
d.rectangle((C - 37, C // 2 - 41, C - 17, C // 2 + 41), fill=IRON)
d.rectangle((12, C // 2 - 52, 74, C // 2 + 52), fill=INK)
d.rectangle((18, C // 2 - 46, 68, C // 2 + 46), fill=DARK)
d.rectangle((18, C // 2 - 46, 68, C // 2 - 34), fill=IRON)
d.ellipse((34, C // 2 - 14, 52, C // 2 + 4), fill=INK)
d.rectangle((39, C // 2 - 4, 47, C // 2 + 20), fill=INK)
leaf.save(f"{B}/portals/door_bars.webp", lossless=True)
