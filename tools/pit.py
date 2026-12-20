"""Встроенная яма `pit_shade`: каменный борт, под ним кладка шахты уходит в темноту.

    pit.py папка_assets_builtin

Вид строго сверху, холст 3×3 клетки (512 точек на клетку), яма — во всю ширину без запаса
под тень: провал тени не даёт. Решётку поверх кладёт генератор, если она есть в паках.
"""
import sys
import numpy as np
from PIL import Image, ImageFilter

B = sys.argv[1]
N = 1536
rng = np.random.default_rng(7)


def noise(cell):
    """Плавный шум 0..1 с шагом `cell` точек."""
    k = N // cell + 2
    im = Image.fromarray((rng.random((k, k)) * 255).astype(np.uint8)).resize((N + cell, N + cell), Image.BICUBIC)
    return np.asarray(im, dtype=np.float32)[:N, :N] / 255.0


y, x = np.mgrid[0:N, 0:N].astype(np.float32)
dx, dy = (x + 0.5 - N / 2) / (N / 2), (y + 0.5 - N / 2) / (N / 2)
r, a = np.hypot(dx, dy), (np.arctan2(dy, dx) / (2 * np.pi)) % 1.0
grain = 0.5 * noise(64) + 0.3 * noise(16) + 0.2 * noise(6)
wob = (noise(48) - 0.5) * 0.012
rr = r + wob

light = np.full((N, N), 0.02, dtype=np.float32)
ink = np.zeros((N, N), dtype=bool)
# Ряды: наружный и внутренний радиус, камней в ряду, яркость.
rows = [(0.975, 0.865, 26, 0.37), (0.865, 0.755, 22, 0.27), (0.755, 0.665, 22, 0.19), (0.665, 0.590, 22, 0.13), (0.590, 0.530, 22, 0.085), (0.530, 0.482, 22, 0.05)]
for k, (out, inn, n, tone) in enumerate(rows):
    ring = (rr <= out) & (rr > inn)
    shift = rng.random(n) * 0.35
    pos = a * n + (k % 2) * 0.5
    i = np.floor(pos).astype(int) % n
    edge = pos - np.floor(pos)
    cut = shift[i] * 0.25
    stone = rng.random(n)[i]
    base = tone * (0.82 + 0.36 * stone) * (0.72 + 0.56 * grain)
    # Верхний край камня светлее, к низу ряда темнее.
    t = np.clip((rr - inn) / (out - inn), 0, 1)
    base *= 0.82 + 0.3 * t if k else 1.06 - 0.25 * np.abs(t - 0.5)
    light[ring] = base[ring]
    gap = 0.0075 if k == 0 else 0.0055
    side = np.minimum(np.abs(edge - cut), 1 - np.abs(edge - cut)) / n * 2 * np.pi * np.maximum(rr, 0.1)
    ink |= ring & ((side < gap) | (out - rr < gap) | (rr - inn < gap))
light[ink] *= 0.22
# К середине — чернота.
light *= np.clip((rr - 0.40) / 0.20, 0.0, 1.0) ** 0.7 * 0.97 + 0.03
rgb = np.stack([light * 1.0, light * 1.0, light * 1.015], -1)
rgb = np.clip(rgb * 255, 0, 255)
rgb[r < 0.48] = np.maximum(rgb[r < 0.48], (7, 7, 9))
alpha = np.clip((0.985 - rr) * N / 4, 0, 1) * 255
im = Image.fromarray(np.dstack([rgb, alpha]).astype(np.uint8), "RGBA")
im.save(f"{B}/objects/pit_shade.webp", quality=86, alpha_quality=90, method=6)
