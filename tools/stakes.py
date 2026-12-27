"""Частокол из кольев: заострённые брёвна сверху, 8 штук на повтор в 4 клетки.

    stakes.py [dst.webp]

Рисуется кодом, без чужих картинок: конус из затёсов топора, волокно от острия к коре,
сухое серое дерево, тёмный обвод. Свет почти ровный — брёвна вдоль стены стоят как попало.
"""
import os
import sys

import numpy as np
from PIL import Image
from scipy import ndimage

COUNT, SIZE, UP = 8, 128, 4
DST = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "assets", "builtin", "walls", "stakes.webp")
rng = np.random.default_rng(1227)


def ring_noise(turn, r, waves, rings, seed):
    """Шум по кругу и радиусу, без шва на обороте."""
    g = np.random.default_rng(seed).random((rings + 2, waves))
    a, b = (turn % 1.0) * waves, np.clip(r, 0, 1) * rings
    i, j = a.astype(int) % waves, b.astype(int)
    fa, fb = a - np.floor(a), b - j
    fa, fb = fa * fa * (3 - 2 * fa), fb * fb * (3 - 2 * fb)
    top = g[j, i] * (1 - fa) + g[j, (i + 1) % waves] * fa
    low = g[j + 1, i] * (1 - fa) + g[j + 1, (i + 1) % waves] * fa
    return top * (1 - fb) + low * fb


def stake(k):
    s = SIZE * UP
    y, x = (np.mgrid[0:s, 0:s] + 0.5) / (s / 2) - 1
    turn = np.arctan2(y, x) / (2 * np.pi) + 0.5
    # Бревно не циркульное.
    rim = 0.93 + 0.05 * (ring_noise(turn, 0 * x, 9, 1, k * 7 + 1) - 0.5) + 0.03 * (ring_noise(turn, 0 * x, 31, 1, k * 7 + 2) - 0.5)
    d = np.hypot(x, y) / rim
    # Затёсы: грани конуса сходятся чуть в стороне от середины.
    n = int(rng.integers(5, 7))
    tip = rng.uniform(-0.17, 0.17, 2)
    at = np.sort((np.arange(n) + rng.uniform(-0.22, 0.22, n)) / n * 2 * np.pi)
    slope = np.stack([((x - tip[0]) * np.cos(a) + (y - tip[1]) * np.sin(a)) * w for a, w in zip(at, rng.uniform(0.92, 1.1, n))])
    order = np.sort(slope, axis=0)
    face = np.argmax(slope, axis=0)
    height = order[-1]
    edge = np.clip((order[-1] - order[-2]) / 0.05, 0, 1)
    light = 0.5 + 0.5 * np.cos(at - np.radians(235))
    shade = (0.60 + 0.62 * light + rng.uniform(-0.07, 0.07, n))[face]
    # Волокно: тонкие штрихи от острия вниз, редкие трещины.
    t2 = np.arctan2(y - tip[1], x - tip[0]) / (2 * np.pi) + 0.5
    fine = ring_noise(t2, d, 90, 4, k * 7 + 3) * 0.5 + ring_noise(t2, d, 37, 3, k * 7 + 4) * 0.5
    crack = np.clip((ring_noise(t2, d, 47, 2, k * 7 + 5) - 0.86) / 0.1, 0, 1) * np.clip((d - 0.2) / 0.3, 0, 1)
    wood = np.array([158, 124, 88]) * rng.uniform(0.86, 1.06) + np.array([6, 2, -4]) * rng.uniform(-1, 1)
    grey = np.array([134, 112, 88])
    mix = np.clip(0.25 + 0.75 * d + 0.3 * (fine - 0.5), 0, 1)[..., None]
    col = (wood * 1.12 * (1 - mix) + grey * 0.86 * mix) * (shade * (0.87 + 0.26 * fine) * (1 - 0.5 * crack))[..., None]
    # Рёбра затёсов сбиты и светлее, остриё — свежий скол.
    col += (1 - edge)[..., None] * np.array([40, 33, 24]) * np.clip(1.1 - d, 0, 1)[..., None]
    col += np.clip(1 - height / 0.12, 0, 1)[..., None] * np.array([34, 27, 18])
    # Кора — рваное тёмное кольцо; снаружи тень самого бревна.
    bark = 0.80 + 0.07 * (ring_noise(turn, 0 * x, 23, 1, k * 7 + 6) - 0.5)
    b = np.clip((d - bark) / 0.035, 0, 1)[..., None]
    rough = 0.55 + 0.9 * ring_noise(turn, d, 90, 9, k * 7 + 7)
    col = col * (1 - b) + np.array([58, 45, 34]) * rough[..., None] * b
    col *= (1 - 0.25 * np.clip((d - 0.45) / 0.5, 0, 1))[..., None]
    line = np.clip((d - 0.945) / 0.02, 0, 1)[..., None]
    col = col * (1 - line) + np.array([16, 12, 9]) * line
    alpha = np.clip((1.0 - d) / 0.012 + 0.5, 0, 1)
    out = np.dstack([np.clip(col, 0, 255) * alpha[..., None], alpha * 255])
    out = out.reshape(SIZE, UP, SIZE, UP, 4).mean((1, 3))
    a = np.maximum(out[..., 3:], 1e-3) / 255
    return np.dstack([np.clip(out[..., :3] / a, 0, 255), out[..., 3]]).astype(np.uint8)


row = Image.fromarray(np.hstack([stake(k) for k in range(COUNT)]), "RGBA")
row.save(DST, lossless=True)
print(os.path.basename(DST), row.size, os.path.getsize(DST), "байт")
