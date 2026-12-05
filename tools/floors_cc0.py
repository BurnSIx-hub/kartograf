"""Встроенные полы из текстур ambientCG (CC0 1.0, https://ambientcg.com) — без картинок от генераторов.

Цвет (Color) каждой текстуры ужимается до масштаба карты: 256 px на клетку, сколько клеток
занимает исходник — во второй колонке таблицы (подобрано по величине камней, досок и т. п.
у прежних полов). Мрамор режется на плитки из Marble012, плиты со мхом — прежние плиты
и мох Moss002, лава — корка из скалы Rock050 с трещинами, вода — целиком скриптом.

    python -I tools/floors_cc0.py [папка_кэша]

Качает архивы 2K-JPG в кэш (по умолчанию %TEMP%/kartograf-ambientcg, ~0,6 ГБ), пишет
assets/builtin/<имя>.webp. Права: CC0 — указывать авторство не обязательно, список
источников — в assets/builtin/SOURCES.md.
"""
import io, json, os, sys, tempfile, urllib.request, zipfile
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
CACHE = sys.argv[1] if len(sys.argv) > 1 else os.path.join(tempfile.gettempdir(), 'kartograf-ambientcg')
OUT = os.path.join(ROOT, 'assets', 'builtin')
# имя пола: (текстура ambientCG, клеток на ширину исходника)
PLAIN = {
    "ash": ("Ground036", 3),
    "brick_floor": ("Bricks097", 8),
    "cave_floor": ("Rock050", 4),
    "cobblestone": ("PavingStones119", 4.2),
    "dirt": ("Ground067", 3),
    "dungeon_flagstones": ("PavingStones077", 4),
    "flagstones": ("PavingStones149", 6),
    "forest_floor": ("ScatteredLeaves009", 4),
    "grass_dry": ("Ground074", 2.5),
    "grass_frost": ("Snow015", 3),
    "grass_green": ("Grass004", 3),
    "gravel": ("Gravel022", 2.5),
    "ice": ("Ice001", 4),
    "moss": ("Moss002", 3),
    "mud": ("Ground044", 4),
    "rocky_ground": ("Ground063", 3),
    "sand": ("Ground097", 4),
    "sandstone": ("Tiles143", 4),
    "snow": ("Snow006", 3.3),
    "stone_tiles": ("Tiles140", 3),
    "swamp": ("Ground047", 4),
    "wood_planks": ("Planks037A", 4),
}
EXTRA = ["Marble012", "Rock050", "Moss002"]


def get(url):
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "kartograf-tools"}), timeout=300).read()


def color(asset):
    """Цветовая карта 2K из архива ambientCG (архив — в кэш)."""
    os.makedirs(CACHE, exist_ok=True)
    z = os.path.join(CACHE, f"{asset}_2K-JPG.zip")
    if not os.path.exists(z):
        d = json.loads(get(f"https://ambientcg.com/api/v2/full_json?id={asset}&include=downloadData"))["foundAssets"][0]
        files = d["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]
        open(z, "wb").write(get(next(f for f in files if f["attribute"] == "2K-JPG")["fullDownloadPath"]))
    with zipfile.ZipFile(z) as zf:
        return Image.open(io.BytesIO(zf.read(next(n for n in zf.namelist() if n.endswith("_Color.jpg"))))).convert("RGB")


tiles = {}
for name, (asset, cells) in PLAIN.items():
    im = color(asset)
    w = round(cells * 256)
    tiles[name] = im.resize((w, round(w * im.height / im.width)), Image.LANCZOS)

rng = np.random.default_rng(5)
N = 1024

def noise(n, scale, seed):
    """Замкнутый шум: белый шум, сглаженный в частотах (плитка стыкуется сама с собой)."""
    r = np.random.default_rng(seed).standard_normal((n, n))
    f = np.fft.fftfreq(n)
    k = np.sqrt(f[:, None] ** 2 + f[None, :] ** 2)
    out = np.real(np.fft.ifft2(np.fft.fft2(r) * np.exp(-(k * n / scale) ** 2)))
    return (out - out.mean()) / out.std()

def fbm(n, seed, octaves=((4, 1), (10, .5), (24, .25), (60, .12))):
    return sum(w * noise(n, s, seed + i) for i, (s, w) in enumerate(octaves))

# Мрамор: плитки 6×6 на 4 клетки, каждая — свой кусок мрамора, тёмный шов.
src = color('Marble012')
img = Image.new('RGB', (N, N)); d = ImageDraw.Draw(img)
step = N / 6
for gy in range(6):
    for gx in range(6):
        s = int(rng.integers(380, 560)); x, y = rng.integers(0, src.width - s, 2)
        t = src.crop((x, y, x + s, y + s)).rotate(90 * int(rng.integers(4)))
        t = Image.fromarray(np.clip(np.asarray(t, float).mean(2, keepdims=True) * np.array([1.08, 1.07, 1.04]) + 10, 0, 255).astype(np.uint8))
        a, b = round(gx * step), round(gy * step)
        img.paste(t.resize((round((gx + 1) * step) - a, round((gy + 1) * step) - b), Image.LANCZOS), (a, b))
for k in range(7):
    p = round(k * step)
    for o, c in ((-3, 70), (-2, 55), (-1, 45), (0, 45), (1, 55), (2, 85)):
        d.line([(p + o, 0), (p + o, N)], fill=(c, c, c + 3)); d.line([(0, p + o), (N, p + o)], fill=(c, c, c + 3))
tiles['marble'] = img

# Глубокая вода: тёмно-синяя, вытянутая рябь и крупные пятна глубины.
yy, xx = np.mgrid[0:N, 0:N] / N
ripple = noise(N, 40, 11) * 0.6 + noise(N, 90, 12) * 0.4
ripple = np.sin(2 * np.pi * (xx * 6 + yy * 22) + 2.2 * ripple) * 0.5 + 0.5  # волны поперёк
depth = fbm(N, 20, ((3, 1), (8, .5)))
v = 0.5 * ripple ** 3 + 0.12 * depth
base = np.array([18, 58, 104], float); hi = np.array([60, 115, 165], float)
a = base + np.clip(v, -0.6, 1.2)[..., None] * (hi - base) * 0.6
tiles['water_deep'] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

# Мелководье: бирюза, сквозь неё дно светлее и темнее, сверху сетка бликов (каустика).
P = rng.random((60, 2))
warp = np.stack([fbm(N, 30, ((6, 1), (14, .4))), fbm(N, 40, ((6, 1), (14, .4)))]) * 0.012
px = (xx + warp[0])[..., None]; py = (yy + warp[1])[..., None]
dx = np.abs(px - P[:, 0]); dx = np.minimum(dx, 1 - dx)
dy = np.abs(py - P[:, 1]); dy = np.minimum(dy, 1 - dy)
dist = np.sort(np.sqrt(dx * dx + dy * dy), axis=2)
edge = np.exp(-(dist[..., 1] - dist[..., 0]) * 260)
bed = fbm(N, 50)
base = np.array([62, 178, 190], float)
a = base + bed[..., None] * np.array([10, 14, 12]) + edge[..., None] * np.array([150, 75, 60]) * 0.75
img = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1.2))
tiles['water_shallow'] = img

# Пепел темнее и холоднее; плиты подземелья — темнее, как прежние.
def tone(name, mul, add=(0, 0, 0)):
    a = np.asarray(tiles[name].convert('RGB'), float)
    g = a.mean(2, keepdims=True)
    a = (g + (a - g) * 0.35) * mul + np.array(add)
    tiles[name] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
tone('ash', 0.62, (0, 0, 4))
a = np.asarray(tiles['dungeon_flagstones'].convert('RGB'), float) * 0.62
tiles['dungeon_flagstones'] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

# Плиты подземелья со мхом: те же плиты вдвое шире (2×2, 8 клеток — пятна мха не повторяются
# так часто), мох Moss002 — в швах и редкими мелкими пятнами.
fl = np.asarray(tiles['dungeon_flagstones'].convert('RGB'), float)
fl = np.tile(fl, (2, 2, 1))
h, w, _ = fl.shape
moss = np.asarray(color('Moss002').resize((w // 2, h // 2), Image.LANCZOS), float)
moss = np.tile(moss, (2, 2, 1))
lum = fl.mean(2)
joint = np.clip((lum.mean() - lum) / 18, 0, 1)                      # тёмные швы
joint = np.asarray(Image.fromarray((joint * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(2)), float) / 255
patch = np.clip(fbm(w, 70, ((6, 1), (16, .6), (40, .3))) * 0.8 - 0.55, 0, 1)
m = np.clip(joint * (0.15 + 1.6 * patch) + patch * 0.35, 0, 1)[..., None]
tiles['dungeon_flagstones_moss'] = Image.fromarray(np.clip(fl * (1 - m) + moss * 0.8 * m, 0, 255).astype(np.uint8))

# Лёд: тот же Ice001, переложенный в светлую голубую гамму.
a = np.asarray(tiles['ice'].convert('RGB'), float).mean(2, keepdims=True) / 255
lo, hi = np.array([150, 195, 222]), np.array([236, 248, 255])
tiles['ice'] = Image.fromarray(np.clip(lo + a * (hi - lo), 0, 255).astype(np.uint8))

# Лава: тёмная корка из скалы Rock050 и светящиеся трещины между плитами корки.
rock = np.asarray(color('Rock050').convert('L').resize((N, N), Image.LANCZOS), float) / 255
P = rng.random((170, 2))
warp = np.stack([fbm(N, 60, ((8, 1), (20, .4))), fbm(N, 70, ((8, 1), (20, .4)))]) * 0.01
px = (xx + warp[0])[..., None]; py = (yy + warp[1])[..., None]
dx = np.abs(px - P[:, 0]); dx = np.minimum(dx, 1 - dx)
dy = np.abs(py - P[:, 1]); dy = np.minimum(dy, 1 - dy)
dd = np.sort(np.sqrt(dx * dx + dy * dy), axis=2)
gap = dd[..., 1] - dd[..., 0]
heat = np.exp(-gap * 260) + 0.18 * np.exp(-gap * 70)
heat *= 0.75 + 0.25 * np.clip(fbm(N, 80, ((5, 1), (12, .5))), -1, 1)
crust = (0.12 + 0.22 * rock)[..., None] * np.array([255, 240, 235])
glow = np.stack([np.clip(heat * 2.2, 0, 1) * 255, np.clip(heat * 1.4 - 0.25, 0, 1) * 200, np.clip(heat * 1.2 - 0.8, 0, 1) * 120], -1)
a = crust * (1 - np.clip(heat * 1.5, 0, 1))[..., None] + glow
tiles['lava'] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

# Доски светлее и теплее: в исходнике они почти чёрные и на карте сливаются в пятно.
a = np.asarray(tiles['wood_planks'], float) * np.array([1.55, 1.38, 1.2]) + np.array([12, 6, 0])
tiles['wood_planks'] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

for name, im in sorted(tiles.items()):
    im.convert("RGB").save(os.path.join(OUT, name + ".webp"), quality=90, method=6)
    print(name, im.size)
