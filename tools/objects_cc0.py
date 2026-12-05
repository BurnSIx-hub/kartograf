"""СПРАВОЧНЫЙ, не рабочий путь. Безголовая сборка предметов этим скриптом отброшена
(вышло плохо); встроенные предметы 32e46ec сделаны вручную в живом Blender через MCP.
Оставлен как образец: раскладка частей и материалов, прежние (отвергнутые) узоры ковров.

Встроенные предметы из 3D-моделей Poly Haven и текстур ambientCG (обе — CC0 1.0) — снимки сверху.

Предмет собирается из частей: модели Poly Haven (gltf, текстуры 2K) и простые формы
Blender (ящик, цилиндр, шар, конус, тор) с текстурами ambientCG. Узоры ковров, полосы
тентов, монеты и торец пня рисуются здесь же скриптом. Blender снимает сцену строго
сверху с тенью (`objects_render.py`) на видеокарте, по одному предмету на запуск.
Тень спуска (stairs_shade) — простой градиент, её здесь нет. Холст — как у прежних картинок, место предмета на холсте — прежние границы
(`src/prop_bounds.rs`). 512 точек на клетку.

    python -I tools/objects_cc0.py [кэш_моделей] [кэш_текстур] [папка_вывода] [имя ...]

Кэш текстур — тот же, что у `floors_cc0.py`. После смены картинок — `python tools/bounds.py`.
"""
import io, json, math, os, re, subprocess, sys, tempfile, urllib.request, zipfile
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

sys.stdout.reconfigure(encoding="utf-8")
TOOLS = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(TOOLS, "..")
arg = sys.argv[1:] + [None] * 3
MODELS = arg[0] or os.path.join(tempfile.gettempdir(), "kartograf-polyhaven")
TEXTURES = arg[1] or os.path.join(tempfile.gettempdir(), "kartograf-ambientcg")
OUT = arg[2] or os.path.join(ROOT, "assets", "builtin", "objects")
ONLY = set(sys.argv[4:])
BLENDER = os.environ.get("BLENDER") or r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe"
TMP = tempfile.mkdtemp(prefix="kartograf-objects-")
rng = np.random.default_rng(7)

# Холст каждого предмета в клетках — из таблицы BUILTIN_OBJECTS; прежние границы предмета
# на холсте (лево, верх, право, низ от центра, в клетках) — из prop_bounds.rs.
lib = open(os.path.join(ROOT, "src", "library.rs"), encoding="utf-8").read()
CANVAS = {n: (float(w), float(h)) for n, w, h in re.findall(r'\("(\w+)", "[^"]+", \[([\d.]+), ([\d.]+)\], include_bytes!\("\.\./assets/builtin/objects', lib)}
BOX = {n: [float(v) for v in b.split(",")] for n, b in re.findall(r'\("(\w+)", \[([-\d., ]+)\]\)', open(os.path.join(ROOT, "src", "prop_bounds.rs"), encoding="utf-8").read())}


def get(url):
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "kartograf-tools"}), timeout=300).read()


def model(asset):
    """gltf модели Poly Haven в кэше (с текстурами); путь к .gltf."""
    d = os.path.join(MODELS, asset)
    path = os.path.join(d, f"{asset}_2k.gltf")
    if os.path.exists(path):
        return path
    files = json.loads(get(f"https://api.polyhaven.com/files/{asset}"))["gltf"]["2k"]["gltf"]
    for rel, f in [(os.path.basename(path), files)] + list(files["include"].items()):
        p = os.path.join(d, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        if not os.path.exists(p):
            open(p, "wb").write(get(f["url"]))
    return path


def acg(asset, kind="Color"):
    """Карта 2K текстуры ambientCG (архив — в кэш)."""
    os.makedirs(TEXTURES, exist_ok=True)
    z = os.path.join(TEXTURES, f"{asset}_2K-JPG.zip")
    if not os.path.exists(z):
        d = json.loads(get(f"https://ambientcg.com/api/v2/full_json?id={asset}&include=downloadData"))["foundAssets"][0]
        files = d["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]
        open(z, "wb").write(get(next(f for f in files if f["attribute"] == "2K-JPG")["fullDownloadPath"]))
    with zipfile.ZipFile(z) as zf:
        return Image.open(io.BytesIO(zf.read(next(n for n in zf.namelist() if n.endswith(f"_{kind}.jpg"))))).convert("RGB")


def tex(asset):
    p = os.path.join(TMP, asset + ".png")
    if not os.path.exists(p):
        acg(asset).save(p)
    return p


def save(name, im):
    p = os.path.join(TMP, name + ".png")
    im.save(p)
    return p


def weave(w, h, pitch=512):
    """Плетение ткани (Fabric019) — множитель яркости около 1 для нарисованных узоров."""
    g = np.asarray(acg("Fabric019").convert("L").resize((pitch, pitch), Image.LANCZOS), dtype=np.float32)
    g = 1 + (g / g.mean() - 1) * 0.7
    return np.tile(g, (h // pitch + 1, w // pitch + 1))[:h, :w, None]


def cloth(im, pitch=512):
    a = np.asarray(im.convert("RGB"), dtype=np.float32) * weave(im.width, im.height, pitch)
    return Image.fromarray(a.clip(0, 255).astype(np.uint8))


def awning(c1, c2, n=11):
    """Полосатый тент: полосы вдоль ската (по y), ткань — Fabric019."""
    im = Image.new("RGB", (2048, 1536), c2)
    d = ImageDraw.Draw(im)
    w = 2048 / n
    for i in range(0, n, 2):
        d.rectangle([round(i * w), 0, round((i + 1) * w), 1536], fill=c1)
    if c1 == c2:  # однотонный — с заплатами
        for _ in range(5):
            x, y = int(rng.integers(100, 1800)), int(rng.integers(100, 1300))
            s = int(rng.integers(120, 220))
            d.rectangle([x, y, x + s, y + s * 0.8], fill=tuple(int(c * 0.86) for c in c1), outline=tuple(int(c * 0.6) for c in c1), width=6)
    return save(f"awning_{c1[0]}_{c2[0]}", cloth(im))


def rug():
    W, H = 2048, 1220
    im = Image.new("RGB", (W, H), (128, 32, 28))
    d = ImageDraw.Draw(im)
    navy, gold, cream = (30, 44, 82), (196, 150, 62), (222, 206, 170)
    for k, c in enumerate([navy, gold, navy, cream, navy]):
        m = [0, 60, 80, 170, 190][k]
        d.rectangle([m, m, W - m, H - m], outline=c, width=[60, 20, 90, 20, 12][k])
    for x in range(110, W - 100, 60):  # орнамент каймы
        for y in (124, H - 124):
            d.polygon([(x, y - 22), (x + 22, y), (x, y + 22), (x - 22, y)], fill=gold)
    for y in range(184, H - 180, 60):
        for x in (124, W - 124):
            d.polygon([(x, y - 22), (x + 22, y), (x, y + 22), (x - 22, y)], fill=gold)
    cx, cy = W // 2, H // 2
    for r, c in [(420, navy), (360, gold), (330, (128, 32, 28)), (250, navy), (190, cream), (120, gold), (60, navy)]:
        d.polygon([(cx, cy - r * 0.9), (cx + r * 1.4, cy), (cx, cy + r * 0.9), (cx - r * 1.4, cy)], fill=c)
    for sx in (-1, 1):  # уголки поля
        for sy in (-1, 1):
            x, y = cx + sx * (W // 2 - 300), cy + sy * (H // 2 - 300)
            d.polygon([(x, y - 70), (x + 90, y), (x, y + 70), (x - 90, y)], fill=navy)
            d.polygon([(x, y - 35), (x + 45, y), (x, y + 35), (x - 45, y)], fill=gold)
    # бахрома по коротким краям не нужна — край ровный
    return save("rug", cloth(im.filter(ImageFilter.GaussianBlur(1.5)), 384))


def rug_round():
    N = 2048
    im = Image.new("RGB", (N, N), (30, 44, 82))
    d = ImageDraw.Draw(im)
    c = N // 2
    for r, col in [(1024, (30, 44, 82)), (960, (196, 150, 62)), (930, (222, 206, 170)), (800, (30, 44, 82)),
                   (770, (196, 150, 62)), (740, (222, 206, 170)), (420, (30, 44, 82)), (380, (196, 150, 62)), (340, (222, 206, 170))]:
        d.ellipse([c - r, c - r, c + r, c + r], fill=col)
    for i in range(24):  # лепестки на светлом поле
        a = i * math.pi / 12
        x, y = c + 580 * math.cos(a), c + 580 * math.sin(a)
        d.ellipse([x - 60, y - 60, x + 60, y + 60], fill=(30, 44, 82))
        d.ellipse([x - 28, y - 28, x + 28, y + 28], fill=(196, 150, 62))
    star = [(c + (300 if i % 2 == 0 else 140) * math.cos(i * math.pi / 8), c + (300 if i % 2 == 0 else 140) * math.sin(i * math.pi / 8)) for i in range(16)]
    d.polygon(star, fill=(30, 44, 82))
    d.ellipse([c - 70, c - 70, c + 70, c + 70], fill=(196, 150, 62))
    return save("rug_round", cloth(im.filter(ImageFilter.GaussianBlur(1.5)), 384))


def fbm(n, octaves=5, seed=0):
    """Плавный шум 0..1 (сумма растянутых случайных сеток)."""
    r = np.random.default_rng(seed)
    out = np.zeros((n, n), np.float32)
    for o in range(octaves):
        k = 4 * 2 ** o
        g = Image.fromarray((r.random((k, k)) * 255).astype(np.uint8)).resize((n, n), Image.BICUBIC)
        out += np.asarray(g, np.float32) / 255 / 2 ** o
    return (out - out.min()) / (out.max() - out.min())


def fire_tex():
    """Пламя сверху: белёсое ядро, рыжие языки наружу, по краю — красное и прозрачное."""
    N = 1024
    y, x = np.mgrid[:N, :N] / N * 2 - 1
    r = np.hypot(x, y)
    ang = np.arctan2(y, x)
    tongues = sum(rng.uniform(0.04, 0.09) * np.sin(ang * k + rng.uniform(0, 6.3)) for k in (5, 7, 9, 13, 17, 23))
    R = 0.62 + tongues + (fbm(N, seed=3) - 0.5) * 0.35
    t = (r / R).clip(0, 2)
    stops = [(0.0, (255, 214, 120)), (0.25, (255, 176, 60)), (0.55, (255, 128, 22)), (0.85, (205, 46, 8)), (1.0, (120, 20, 4))]
    rgb = np.zeros((N, N, 3), np.float32)
    for (t0, c0), (t1, c1) in zip(stops, stops[1:]):
        m = (t >= t0) & (t < t1)
        k = ((t - t0) / (t1 - t0))[..., None]
        rgb = np.where(m[..., None], np.array(c0) * (1 - k) + np.array(c1) * k, rgb)
    rgb = np.where((t >= 1)[..., None], np.array(stops[-1][1], np.float32), rgb)
    alpha = ((1.08 - t) * 4).clip(0, 1) * 255
    im = Image.fromarray(np.dstack([rgb, alpha]).clip(0, 255).astype(np.uint8), "RGBA").filter(ImageFilter.GaussianBlur(3))
    return save("fire", im)


def water_tex(rings):
    """Вода: тёмная синева, светлые блики ряби; `rings` — круги от струи в середине."""
    N = 1024
    y, x = np.mgrid[:N, :N] / N * 2 - 1
    n = fbm(N, seed=5)
    v = 0.5 + 0.5 * np.sin(np.hypot(x, y) * 70 + n * 6) if rings else 0.5 + 0.5 * np.sin(n * 40)
    hi = (v ** 6) * 0.55 + n * 0.3
    base = np.array([18, 48, 70], np.float32)
    rgb = base * (0.8 + 0.4 * n[..., None]) + np.array([90, 130, 150], np.float32) * hi[..., None] * 0.6
    return save("water_rings" if rings else "water", Image.fromarray(rgb.clip(0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1.5)))


def coins():
    """Россыпь монет для открытого сундука."""
    N = 1024
    im = Image.new("RGB", (N, N), (120, 82, 20))
    d = ImageDraw.Draw(im)
    for _ in range(2600):
        x, y = rng.integers(0, N, 2)
        r = int(rng.integers(20, 30))
        k = rng.uniform(0.75, 1.15)
        d.ellipse([x - r, y - r * 0.8, x + r, y + r * 0.8], fill=tuple(int(min(255, c * k)) for c in (214, 168, 52)), outline=(130, 92, 24), width=3)
    return save("coins", im)


def end_grain():
    """Торец пня: годовые кольца, середина темнее, по краю кора (Bark004)."""
    N = 1024
    y, x = np.mgrid[:N, :N] / N - 0.5
    r = np.hypot(x, y) * 2
    ang = np.arctan2(y, x)
    wob = r + 0.015 * np.sin(ang * 5) + 0.01 * np.sin(ang * 13 + 1)
    rings = 0.5 + 0.5 * np.sin(wob * 2 * math.pi * 16)
    base = np.array([168, 146, 116], dtype=np.float32)
    a = base * (0.82 + 0.18 * rings[..., None]) * (0.85 + 0.15 * r[..., None])
    bark = np.asarray(acg("Bark004").resize((N, N)), dtype=np.float32) * 0.7
    a = np.where((r > 0.93)[..., None], bark, a)
    return save("end_grain", Image.fromarray(a.clip(0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1)))


def notices():
    """Доска объявлений: доски Planks037A и приколотые листки."""
    im = acg("Planks037A").resize((2048, 900)).rotate(0)
    a = np.asarray(im, dtype=np.float32) * np.array([0.8, 0.68, 0.56])
    im = Image.fromarray(a.clip(0, 255).astype(np.uint8))
    d = ImageDraw.Draw(im)
    for i, (x, y, w, h, t) in enumerate([(140, 120, 300, 380, -4), (520, 90, 260, 300, 3), (860, 160, 340, 440, -2),
                                          (1280, 110, 280, 360, 5), (1640, 150, 300, 330, -3), (560, 470, 240, 300, 2)]):
        sheet = Image.new("RGBA", (w, h), (226, 214, 184, 255))
        sd = ImageDraw.Draw(sheet)
        for ly in range(50, h - 30, 34):
            sd.line([(30, ly), (w - 30 - int(rng.integers(0, 80)), ly)], fill=(90, 80, 70, 255), width=6)
        sheet = sheet.rotate(t, expand=True, resample=Image.BICUBIC)
        im.paste(sheet, (x, y), sheet)
        d.ellipse([x + sheet.width // 2 - 14, y + 16, x + sheet.width // 2 + 14, y + 44], fill=(150, 30, 26))
    return save("notices", im)


def foliage(tone):
    """Листва: листья Leaf001 внахлёст в четыре слоя, замкнуто по обеим осям (как изгородь)."""
    from scipy import ndimage as ni
    col = np.asarray(acg("Leaf001"))
    op = np.asarray(acg("Leaf001", "Opacity").convert("L"))
    lab, _ = ni.label(op > 128)
    leaves = []
    for sl in ni.find_objects(lab):
        im = Image.fromarray(np.dstack([col[sl], op[sl]]), "RGBA")
        k = 70 / max(im.size)
        leaves.append(im.resize((max(1, round(im.width * k)), max(1, round(im.height * k))), Image.LANCZOS))
    N = 1024
    out = Image.new("RGBA", (N, N), tuple(int(c * 0.35) for c in tone) + (255,))
    for layer in range(4):
        dark = 0.5 + 0.17 * layer
        for _ in range(520):
            lf = leaves[rng.integers(len(leaves))].rotate(rng.uniform(0, 360), expand=True, resample=Image.BICUBIC)
            a = np.asarray(lf, dtype=np.float32).copy()
            a[..., :3] *= dark * rng.uniform(0.85, 1.1)
            lf = Image.fromarray(a.clip(0, 255).astype(np.uint8), "RGBA")
            x, y = (int(v) for v in rng.integers(0, N, 2))
            for dx in (-N, 0, N):
                for dy in (-N, 0, N):
                    out.paste(lf, (x + dx - lf.width // 2, y + dy - lf.height // 2), lf)
    a = np.asarray(out.convert("RGB"), dtype=np.float32)
    a = (a - a.reshape(-1, 3).mean(0)) + np.array(tone, dtype=np.float32)
    return save(f"foliage_{tone[1]}", Image.fromarray(a.clip(0, 255).astype(np.uint8)))


def crown(r, lumps, tone, h):
    """Крона из шаров с листвой: середина выше, края ниже."""
    t = foliage(tone)
    out = [P("sphere", [r * 1.3, r * 1.3, h], z=h * 0.25, tex=t, uv=1.6, rough=0.9, mul=1.3)]
    for i in range(lumps):
        a = i * 2 * math.pi / lumps + rng.uniform(-0.2, 0.2)
        d = r * rng.uniform(0.45, 0.6)
        k = rng.uniform(0.75, 0.95)
        out.append(P("sphere", [r * k, r * k, h * 0.7], at=[d * math.cos(a), d * math.sin(a)], z=h * 0.1, tex=t, uv=1.6, rough=0.9,
                     mul=rng.uniform(1.1, 1.35)))
    return out


def stump():
    """Пень: ствол с торцом и восемь корней конусами в стороны."""
    out = [P("cyl", [0.95, 0.95, 0.55], tex="Bark004", uv=0.4, color=[0.75, 0.55, 0.38]), P("cyl", [0.94, 0.94, 0.005], z=0.55, tex=end_grain(), stretch=True)]
    for i in range(7):
        a = i * 2 * math.pi / 7 + rng.uniform(-0.35, 0.35)
        L = rng.uniform(0.45, 0.8)
        bend = rng.uniform(-0.35, 0.35)
        pts = []
        for k in range(6):
            t = k / 5
            aa = a + bend * t * t
            rr = 0.25 + L * t
            pts.append([rr * math.cos(aa), rr * math.sin(aa), 0.45 * (1 - t) ** 1.8 + 0.03])
        out.append(P("root", [float(rng.uniform(0.3, 0.38))] * 3, points=pts, abs=True, tex="Bark004", uv=0.3, color=[0.62, 0.5, 0.4]))
    return out


# --- части ---
def M(asset, **k):
    return {"file": model(asset), **k}


def P(kind, size, **k):
    return {"prim": kind, "size": size, **k}


WOOD = dict(tex="Planks037A", uv=0.8, color=[0.9, 0.78, 0.66])
CRATE = dict(tex="Planks033A", uv=0.45, color=[1.15, 0.95, 0.75])
CHAIRWOOD = dict(tex="Planks033A", uv=0.4, color=[1.0, 0.62, 0.42])
DARKWOOD = dict(tex="Planks037A", uv=0.8, color=[0.55, 0.42, 0.33])
IRON = dict(color=[0.07, 0.07, 0.08], metal=0.85, rough=0.45)
STEEL = dict(color=[0.62, 0.63, 0.66], metal=0.9, rough=0.3)
STONE = dict(tex="Rock050", uv=1.0, color=[0.85, 0.85, 0.85])
MARBLE = dict(tex="Marble012", uv=1.5, color=[0.85, 0.85, 0.82])
BRICK = dict(tex="Bricks064", uv=1.0, color=[1.0, 1.0, 1.0])
SACK = dict(tex="Fabric031", uv=0.35, color=[1.5, 1.05, 0.55], rough=0.95, wrinkle=0.012, wscale=0.07)
WATER = dict(color=[0.03, 0.1, 0.16], rough=0.25)
FIRE = dict(tex="Gravel022", uv=0.2, color=[1.0, 0.22, 0.02], emit=3.0)
EMBERS = dict(tex="Gravel022", uv=0.25, color=[0.9, 0.25, 0.03], emit=1.0)
BLACK = dict(color=[0.04, 0.04, 0.045], metal=0.3, rough=0.6)


def fit(name, k=1.0):
    l, t, r, b = BOX[name]
    return [(r - l) * k, (b - t) * k]


def at(name):
    l, t, r, b = BOX[name]
    return [(l + r) / 2, (t + b) / 2]


def board(name, *weapons):
    """Оружейная стойка: доска с железными полосами, на ней лежит оружие."""
    w, h = fit(name)
    parts = [P("box", [w, h * 0.7, 0.08], **DARKWOOD)]
    for y in (-0.25, 0.25):
        parts.append(P("box", [w, 0.06, 0.01], at=[0, y * h], z=0.08, **IRON))
    for x in (-w / 2 + 0.06, w / 2 - 0.06):
        parts.append(P("box", [0.1, h * 0.75, 0.12], at=[x, 0], **WOOD))
    n = len(weapons)
    for i, wp in enumerate(weapons):
        x = (i - (n - 1) / 2) * (w - 0.4) / max(n - 1, 1)
        parts += wp(x, h)
    return parts


def blade(asset, **k):
    return lambda x, h: [M(asset, lay=True, fit=[0.32, h * 0.92], at=[x, 0], z=0.09, **k)]


def spear(x, h):
    return [P("cyl", [0.04, 0.04, h * 0.8], tilt=[90, 0], at=[x, 0.07 * h], z=0.09, color=[0.62, 0.45, 0.3], rough=0.6),
            P("cone", [0.09, 0.03, h * 0.16], tilt=[90, 0], at=[x, -0.4 * h], z=0.09, **STEEL)]


def bow(x, h):
    return [P("torus", [0.3, h * 0.85, 0.04], thick=0.07, cut="left", at=[x, 0], z=0.09, color=[0.2, 0.11, 0.05], rough=0.5),
            P("box", [0.016, h * 0.84, 0.01], at=[x - 0.075, 0], z=0.1, color=[0.8, 0.76, 0.66])]


def quiver(x, h):
    """Колчан со стрелами: кожаный цилиндр, из горловины — оперение."""
    return [P("cyl", [0.15, 0.15, h * 0.55], tilt=[90, 0], at=[x, 0.12 * h], z=0.09, color=[0.3, 0.16, 0.07], rough=0.7)] + [
        P("cone", [0.05, 0.05, 0.12], tilt=[-90, 0], at=[x + dx, -0.2 * h], z=0.11, color=[0.75, 0.7, 0.62]) for dx in (-0.04, 0, 0.04)]


def books(cx, width, y):
    """Корешки книг у переднего края полки: цветные бруски разной толщины."""
    out, x = [], cx - width / 2
    palette = [(0.45, 0.1, 0.08), (0.12, 0.2, 0.38), (0.15, 0.3, 0.14), (0.5, 0.36, 0.15), (0.3, 0.12, 0.25), (0.6, 0.5, 0.35)]
    while x < cx + width / 2 - 0.05:
        w = float(rng.uniform(0.035, 0.07))
        c = palette[int(rng.integers(len(palette)))]
        out.append(P("box", [w * 0.92, 0.1, float(rng.uniform(1.15, 1.42))], at=[x + w / 2, y], color=list(c), rough=0.7))
        x += w
    return out


def flowers(r, n):
    """Цветы на клумбе: плоские венчики трёх цветов с жёлтой серединкой."""
    out = []
    for _ in range(n):
        x, y = (float(v) for v in rng.uniform(-r, r, 2))
        c = [[0.75, 0.08, 0.06], [0.95, 0.75, 0.1], [0.95, 0.95, 0.9]][int(rng.integers(3))]
        d = float(rng.uniform(0.045, 0.07))
        out.append(P("cyl", [d, d, 0.01], at=[x, y], z=0.4 + float(rng.uniform(0, 0.02)), color=c, rough=0.7))
        out.append(P("sphere", [d * 0.35, d * 0.35, 0.01], at=[x, y], z=0.412, color=[0.9, 0.6, 0.05] if c[2] > 0.5 else [0.15, 0.1, 0.03]))
    return out


def flame(x, y, d, z):
    """Огонь сверху — плоское пламя с прозрачными краями над поленьями."""
    return [P("cyl", [d, d, 0.003], at=[x, y], z=z, tex=fire_tex(), stretch=True, alpha=True, color=[1, 1, 1], emit=1.6, spec=0)]


def sack(x, y, neck, z=0.0, size=(0.36, 0.22, 0.16)):
    """Мешок лёжа: плотное тело, к горловине уже; горловина перехвачена бечёвкой,
    над ней — раструб завязки. `neck` — куда смотрит горловина, градусы (0 — восток, 90 — юг)."""
    L, W, H = size
    b = math.radians(neck)
    c, s_ = math.cos(b), math.sin(b)
    rot = neck + 180
    out = [P("pillow", [L, W, H], round=0.45, taper=0.5, at=[x, y], rot=rot, z=z, tilt=[float(rng.uniform(-5, 5)), 0], **SACK)]
    for d, part in ((L / 2 + 0.03, P("cone", [W * 0.55, W * 0.55, 0.1], tilt=[0, -90], rot=rot, z=z + H * 0.3, mul=0.9, **SACK)),
                    (L / 2 + 0.075, P("torus", [0.04, W * 0.32, W * 0.32], thick=0.35, tilt=[0, 90], rot=rot, z=z + H * 0.36,
                                      color=[0.32, 0.22, 0.12], rough=0.9)),
                    (L / 2 + 0.115, P("cone", [W * 0.62, W * 0.62, 0.075], tilt=[0, 90], rot=rot, z=z + H * 0.3, mul=0.95,
                                      wrinkle=0.012, wscale=0.03, **{k: v for k, v in SACK.items() if k not in ("wrinkle", "wscale")}))):
        part["at"] = [x + d * c, y + d * s_]
        out.append(part)
    return out


def sacks_pile():
    """Груда: три мешка в ряд горловинами на север, два сверху наискось."""
    out = []
    for x, n in ((-0.2, -95), (0.0, -88), (0.2, -82)):
        out += sack(x, 0.12, n)
    for x, n in ((-0.1, -125), (0.11, -55)):
        out += sack(x, -0.02, n, z=0.12)
    return out


def rubble():
    out = []
    for _ in range(80):
        d = rng.uniform(0, 1) ** 0.6
        a = rng.uniform(0, 2 * math.pi)
        s = rng.uniform(0.05, 0.15) * (1.1 - 0.5 * d)
        out.append(P("box", [s, s * rng.uniform(0.6, 1), s * rng.uniform(0.4, 0.8)], at=[0.42 * d * math.cos(a), 0.3 * d * math.sin(a)],
                     z=(1 - d) * 0.18 * rng.uniform(0.5, 1), rot=rng.uniform(0, 180), tilt=[rng.uniform(-25, 25), rng.uniform(-25, 25)],
                     tex="Bricks078", uv=0.5, color=[1.1, 1.08, 1.0], mul=rng.uniform(0.75, 1.1)))
    return out


def stall(c1, c2, goods):
    parts = [P("box", [2.8, 2.05, 0.03], at=[0, -0.25], z=1.5, tilt=[9, 0], tex=awning(c1, c2), stretch=True, rough=0.9),
             P("box", [2.7, 0.5, 0.6], at=[0, 1.0], **WOOD)]
    for i, g in enumerate(goods):
        parts.append(M(g, fit=[0.4, 0.34], at=[-1.12 + i * 0.45, 1.0], on=1))
    for x in (-1.36, 1.36):
        parts.append(P("cyl", [0.07, 0.07, 1.5], at=[x, 0.72], **DARKWOOD))
    return parts


PLAN = {
    "chair": [P("box", [0.05, 0.05, 0.45], at=[x, y], **CHAIRWOOD) for x in (-0.19, 0.19) for y in (-0.17, 0.17)]
             + [P("box", [0.46, 0.42, 0.05], z=0.45, **CHAIRWOOD), P("box", [0.46, 0.06, 0.45], at=[0, -0.19], z=0.5, **CHAIRWOOD),
                P("box", [0.4, 0.36, 0.04], at=[0, 0.02], z=0.5, tex="Fabric031", uv=0.3, color=[0.75, 0.18, 0.12])],
    "stool": [M("wooden_stool_01", fit=fit("stool"), at=at("stool"))],
    "table": [M("WoodenTable_01", fit=fit("table"), at=at("table"))],
    "table_round": [M("round_wooden_table_01", fit=fit("table_round"), at=at("table_round"))],
    "desk": [M("wooden_table_02", fit=fit("desk"), at=at("desk")),
             M("wooden_candlestick", fit=[0.09, 0.09], at=[-0.38, -0.16], on=0),
             *[P("box", [0.17, 0.22, 0.003], at=[x, y], rot=r, on=0, color=[0.92, 0.88, 0.76], rough=0.9) for x, y, r in ((0.0, 0.0, -8), (0.18, 0.04, 6), (0.33, -0.05, -3))],
             M("book_encyclopedia_set_01", only=["book01"], lay=True, fit=[0.14, 0.2], at=[-0.3, 0.1], on=0)],
    "sofa": [M("sofa_03", fit=fit("sofa"), at=at("sofa"))],
    "armchair": [M("ArmChair_01", fit=fit("armchair"), at=at("armchair"))],
    "bench": [P("box", [0.08, 0.28, 0.3], at=[x, 0], **DARKWOOD) for x in (-0.6, 0.6)] + [P("box", [1.58, 0.32, 0.05], z=0.3, **WOOD)],
    "bed": [M("vintage_day_bed", rot=90, fit=fit("bed"), at=at("bed"))],
    "bed_double": [M("GothicBed_01", fit=fit("bed_double"), at=at("bed_double")),
                   P("pillow", [1.3, 1.05, 0.05], round=0.3, at=[at("bed_double")[0], at("bed_double")[1] + 0.3], on=0, z=-0.06,
                     tex="Fabric031", uv=0.3, color=[0.62, 0.12, 0.1], wrinkle=0.012, wscale=0.08)],
    "wardrobe": [M("GothicCabinet_01", fit=fit("wardrobe"), at=at("wardrobe"))],
    "bookshelf": [P("box", [2.3, 0.42, 1.5], at=[at("bookshelf")[0], -0.06], **DARKWOOD)] + books(at("bookshelf")[0], 2.2, 0.17),
    "chest": [M("treasure_chest", fit=fit("chest"), at=at("chest"))],
    "chest_open": [M("treasure_chest", hide=["lid"], fit=fit("chest_open"), at=at("chest_open")),
                   P("box", [0.56, 0.3, 0.01], at=at("chest_open"), on=0, z=-0.05, tex=coins(), stretch=True, metal=0.3, rough=0.5)]
                  + [P("cyl", [0.05, 0.05, 0.008], at=[at("chest_open")[0] + float(rng.uniform(-0.25, 0.25)), at("chest_open")[1] + float(rng.uniform(-0.13, 0.13))],
                       on=0, z=-0.04 + float(rng.uniform(0, 0.03)), tilt=[float(rng.uniform(-30, 30)), float(rng.uniform(-30, 30))],
                       color=[1.0, 0.72, 0.25], metal=0.7, rough=0.35) for _ in range(70)],
    "chest_empty": [M("treasure_chest", hide=["lid"], fit=fit("chest_open"), at=at("chest_open"))],
    "barrel": [M("wine_barrel_01", fit=fit("barrel"), at=at("barrel"))],
    "crate": [P("box", [0.7, 0.7, 0.55], **CRATE)]
             + [P("box", [0.7, 0.09, 0.03], at=[0, y], z=0.55, mul=0.7, **CRATE) for y in (-0.305, 0.305)]
             + [P("box", [0.09, 0.52, 0.03], at=[x, 0], z=0.55, mul=0.7, **CRATE) for x in (-0.305, 0.305)]
             + [P("cyl", [0.025, 0.025, 0.005], at=[x, y], z=0.58, **IRON) for x in (-0.305, 0.305) for y in (-0.305, -0.12, 0.12, 0.305)],
    "sacks": sacks_pile(),
    "rug": [P("box", [*fit("rug", 0.99), 0.01], at=at("rug"), tex=rug(), stretch=True, rough=0.95)],
    "rug_round": [P("cyl", [*fit("rug_round", 0.99), 0.01], at=at("rug_round"), tex=rug_round(), stretch=True, rough=0.95)],
    "fireplace": [P("box", [2.3, 1.05, 1.8], at=[-0.2, -0.55], **BRICK),
                  P("box", [0.32, 0.85, 0.9], at=[-0.76, 0.35], **STONE), P("box", [0.32, 0.85, 0.9], at=[0.36, 0.35], **STONE),
                  P("box", [1.44, 0.3, 0.14], at=[-0.2, 0.62], z=0.9, **STONE),
                  P("box", [0.8, 0.8, 0.03], at=[-0.2, 0.35], color=[0.05, 0.045, 0.04]),
                  P("box", [1.7, 0.42, 0.04], at=[-0.2, 0.95], **MARBLE),
                  P("cyl", [0.1, 0.1, 0.55], tilt=[0, 90], at=[-0.2, 0.28], z=0.03, tex="Bark004", uv=0.3),
                  P("cyl", [0.1, 0.1, 0.55], tilt=[0, 90], at=[-0.2, 0.42], z=0.03, tex="Bark004", uv=0.3),
                  *flame(-0.2, 0.35, 0.5, 0.15)],
    "cauldron": [P("cyl", [0.5, 0.5, 0.3], **BLACK),
                 P("cyl", [0.42, 0.42, 0.01], z=0.3, tex="Gravel022", uv=0.3, color=[0.15, 0.7, 0.25], emit=0.6, rough=0.15),
                 P("torus", [0.5, 0.5, 0.05], thick=0.14, z=0.28, **BLACK),
                 P("torus", [0.12, 0.04, 0.12], thick=0.3, tilt=[90, 0], at=[-0.28, 0], z=0.15, **BLACK),
                 P("torus", [0.12, 0.04, 0.12], thick=0.3, tilt=[90, 0], at=[0.28, 0], z=0.15, **BLACK)],
    "anvil": [P("cyl", [0.6, 0.6, 0.42], tex="Bark004", uv=0.4),
              P("cyl", [0.59, 0.59, 0.005], z=0.42, tex=end_grain(), stretch=True),
              P("box", [0.24, 0.16, 0.07], z=0.425, **IRON), P("box", [0.14, 0.1, 0.07], z=0.49, **IRON),
              P("box", [0.36, 0.15, 0.07], at=[0.04, 0], z=0.56, **IRON),
              P("cone", [0.13, 0.13, 0.17], tilt=[0, -90], at=[-0.21, 0], z=0.565, **IRON)],
    "campfire": [M("stone_fire_pit", fit=fit("campfire"), at=at("campfire")),
                 P("cyl", [0.38, 0.38, 0.01], z=0.01, **EMBERS)]
                + [P("cyl", [0.07, 0.07, 0.42], tilt=[90, 0], rot=r, z=0.02, tex="Bark004", uv=0.3, mul=0.5) for r in (0, 60, 120)]
                + flame(0, 0, 0.34, 0.1),
    "brazier": [P("box", [0.03, 0.03, 0.55], at=[0.17 * math.cos(a), 0.17 * math.sin(a)], **IRON) for a in (0.5, 2.6, 4.7)]
               + [P("cyl", [0.4, 0.4, 0.1], z=0.5, **IRON), P("torus", [0.44, 0.44, 0.04], thick=0.12, z=0.58, **IRON),
                  P("cyl", [0.34, 0.34, 0.01], z=0.6, **EMBERS), *flame(0, 0, 0.3, 0.62)],
    "weapon_rack": board("weapon_rack", blade("antique_estoc"), blade("antique_katana_01"), blade("ornate_medieval_dagger"),
                         blade("antique_estoc"), blade("antique_katana_01")),
    "weapon_rack_spears": board("weapon_rack_spears", spear, spear, spear, spear, spear),
    "weapon_rack_axes": board("weapon_rack_axes", blade("wooden_axe"), blade("wooden_axe_02"), blade("ornate_war_hammer"),
                              blade("wooden_axe_03"), blade("wooden_axe")),
    "weapon_rack_maces": board("weapon_rack_maces", blade("ornate_medieval_mace"), blade("ornate_war_hammer"),
                               blade("ornate_medieval_mace"), blade("ornate_war_hammer")),
    "weapon_rack_bows": board("weapon_rack_bows", quiver, bow, bow, bow, quiver),
    "weapon_rack_mixed": board("weapon_rack_mixed", blade("antique_estoc"), spear, blade("wooden_axe_02"), bow,
                               blade("ornate_medieval_mace"), spear),
    "altar": [P("cyl", [0.8, 0.8, 0.5], tex="Rock050", uv=1.0, color=[1.3, 1.3, 1.28])]
             + [M("wooden_candlestick", fit=[0.08, 0.08], at=[0.26 * math.cos(a), 0.26 * math.sin(a)], on=0) for a in (-2.6, -2.1, -1.57, -1.05, -0.55)]
             + [P("sphere", [0.035, 0.035, 0.06], at=[0.26 * math.cos(a), 0.26 * math.sin(a)], on=1 + i, color=[1, 0.75, 0.35], emit=12)
                for i, a in enumerate((-2.6, -2.1, -1.57, -1.05, -0.55))],
    "statue": [P("box", [0.88, 0.88, 0.25], **MARBLE), M("gothic_statue", fit=[0.66, 0.66], on=0)],
    "pillar": [P("cyl", [0.78, 0.78, 0.12], **MARBLE), P("cyl", [0.6, 0.6, 0.8], **MARBLE), P("cyl", [0.74, 0.74, 0.1], z=0.8, **MARBLE)],
    "rubble": rubble(),
    "boulder": [M("boulder_01", rot=90, sat=0.25, val=1.9, fit=fit("boulder"), at=at("boulder"))],
    "well": [P("cyl", [1.5, 1.5, 0.6], tex="Bricks078", uv=0.8), P("cyl", [1.12, 1.12, 0.01], z=0.6, tex=water_tex(False), stretch=True, rough=0.2),
             P("box", [0.12, 0.12, 1.3], at=[-0.7, 0], **DARKWOOD), P("box", [0.12, 0.12, 1.3], at=[0.7, 0], **DARKWOOD),
             P("cyl", [0.1, 0.1, 1.6], tilt=[0, 90], z=1.2, **DARKWOOD),
             M("wooden_bucket_01", fit=[0.24, 0.24], at=[0.42, 0.42], on=0)],
    "plant_pot": [M("potted_plant_02", fit=fit("plant_pot"), at=at("plant_pot"))],
    "bush": crown(0.42, 11, (78, 112, 40), 0.45),
    "tree": [P("cyl", [0.3, 0.3, 1.5], tex="Bark004", uv=0.4)] + [dict(p, z=p["z"] + 1.2) for p in crown(1.3, 8, (50, 84, 36), 1.2)],
    "fountain": [P("cyl", [3.78, 3.78, 0.5], **MARBLE), P("cyl", [3.36, 3.36, 0.01], z=0.5, tex=water_tex(True), stretch=True, rough=0.2),
                 P("cyl", [0.45, 0.45, 1.2], **MARBLE), P("cyl", [1.2, 1.2, 0.15], z=1.2, **MARBLE),
                 P("cyl", [1.04, 1.04, 0.01], z=1.35, tex=water_tex(True), stretch=True, rough=0.2), P("cyl", [0.22, 0.22, 0.35], z=1.35, **MARBLE)],
    "market_stall": stall((165, 40, 35), (226, 212, 182), ["food_apple_01", "food_pears_asian_01", "bananas", "wicker_basket_01", "food_lime_01", "wooden_bowl_01"]),
    "market_stall_blue": stall((40, 70, 132), (226, 212, 182), ["wine_bottles_01", "wooden_bowl_01", "brass_goblets", "wooden_bucket_01", "wooden_candlestick", "wicker_basket_01"]),
    "market_stall_ochre": stall((205, 158, 60), (205, 158, 60), ["food_lime_01", "food_apple_01", "wicker_basket_01", "bananas", "food_pears_asian_01", "wooden_bowl_01"]),
    "cart": [P("cyl", [0.85, 0.85, 0.07], tilt=[0, 90], at=[x, 0.35], **DARKWOOD) for x in (-0.72, 0.72)]
            + [P("box", [1.25, 1.5, 0.06], at=[0, 0.3], z=0.42, **WOOD)]
            + [P("box", [0.06, 1.5, 0.22], at=[x, 0.3], z=0.48, **DARKWOOD) for x in (-0.6, 0.6)]
            + [P("box", [0.06, 1.0, 0.06], at=[x, -0.7], z=0.4, **DARKWOOD) for x in (-0.36, 0.36)]
            + sack(-0.25, 0.45, -100, 0.48, (0.5, 0.3, 0.22)) + sack(0.22, 0.4, -80, 0.48, (0.5, 0.3, 0.22))
            + sack(0.0, 0.0, 170, 0.6, (0.5, 0.3, 0.22)),
    "street_lamp": [M("street_lamp_01", fit=fit("street_lamp"), at=at("street_lamp"))],
    "notice_board": [P("cyl", [0.1, 0.1, 1.5], at=[x, 0.05], **DARKWOOD) for x in (-1.2, 1.2)]
                    + [P("box", [2.5, 1.1, 0.05], tilt=[38, 0], z=0.35, tex=notices(), stretch=True)],
    "stocks": [P("box", [1.4, 1.28, 0.06], **WOOD), P("box", [0.12, 0.12, 0.7], at=[-0.58, 0], **DARKWOOD),
               P("box", [0.12, 0.12, 0.7], at=[0.58, 0], **DARKWOOD), P("box", [1.3, 0.22, 0.12], z=0.5, **DARKWOOD)]
              + [P("cyl", [d, d, 0.005], at=[x, 0], z=0.62, color=[0.03, 0.03, 0.03]) for x, d in ((-0.36, 0.09), (0, 0.15), (0.36, 0.09))],
    "planter": [P("box", [0.9, 0.9, 0.35], **DARKWOOD), P("box", [0.78, 0.78, 0.04], z=0.35, tex=foliage((52, 86, 38)), uv=0.6)]
               + flowers(0.36, 130),
    "bar_counter": [P("box", [6.4, 0.32, 1.3], at=[0, -0.45], **DARKWOOD), P("box", [6.4, 0.62, 0.72], at=[0, 0.28], **WOOD),
                    P("box", [6.46, 0.7, 0.05], at=[0, 0.28], z=0.72, **DARKWOOD)]
                   + [M(m, fit=f, at=[x, y], on=o) for m, f, x, y, o in (
                       ("wine_bottles_01", [0.5, 0.2], -2.4, -0.45, 0), ("wine_bottles_01", [0.5, 0.2], 0.6, -0.45, 0),
                       ("wooden_bowl_01", [0.32, 0.32], 0.0, 0.3, 2), ("wooden_bucket_01", [0.34, 0.34], 2.7, 0.3, 2),
                       ("wine_bottles_01", [0.5, 0.2], 2.4, -0.45, 0))]
                   + [q for x, y in ((-2.7, 0.2), (-1.9, 0.38), (-1.5, 0.22), (-0.7, 0.34), (0.7, 0.2), (1.2, 0.4), (2.0, 0.26)) for q in (
                       P("cyl", [0.2, 0.2, 0.18], at=[x, y], z=0.77, tex="Planks033A", uv=0.3, color=[0.8, 0.6, 0.4]),
                       P("cyl", [0.16, 0.16, 0.005], at=[x, y], z=0.95, color=[0.35, 0.2, 0.06], rough=0.2))]
                   + [P("box", [0.4, 0.32, 0.01], at=[-0.25, 0.3], z=0.77, rot=12, tex="Fabric031", uv=0.3, color=[1.4, 1.1, 0.6]),
                      M("wine_barrel_01", lay=True, fit=[0.4, 0.55], at=[-3.0, 0.3], on=2)],
    "bridge": [P("box", [5.1, 0.16, 0.16], at=[0, y], **DARKWOOD) for y in (-1.3, 1.3)]
              + [P("box", [0.32, 2.9, 0.07], at=[-2.38 + i * 0.34, 0], z=0.16, mul=float(rng.uniform(0.8, 1.1)), **WOOD) for i in range(15)]
              + [P("box", [0.12, 0.12, 1.0], at=[x, y], z=0.16, **DARKWOOD) for x in (-2.48, -1.24, 0, 1.24, 2.48) for y in (-1.5, 1.5)]
              + [P("box", [5.1, 0.1, 0.1], at=[0, y], z=1.1, **DARKWOOD) for y in (-1.5, 1.5)],
    "stump": stump(),
}
# Высокие предметы: солнце круче, чтобы тень не уходила за холст.
JOB = {"street_lamp": {"tilt": 12}, "tree": {"tilt": 18}, "stairs": {"tilt": 0}, "rug": {"tilt": 0}, "rug_round": {"tilt": 0}}


def stairs():
    """Спуск: ступени из Rock050, к низу темнее, по бокам тёмные бортики — рисуется прямо, без Blender."""
    W = 1536
    im = Image.new("RGBA", (W, W))
    l, t, r, b = (round((v + 1.5) * 512) for v in BOX["stairs"])
    rock = np.asarray(acg("Rock050").resize((r - l, 2048 * (r - l) // 2048)), dtype=np.float32)
    rock = (rock - rock.mean((0, 1))) * 0.8 + 170
    n = 10
    h = (b - t) / n
    for i in range(n):
        y0, y1 = round(t + i * h), round(t + (i + 1) * h)
        k = (1 - i / n * 0.9) ** 1.6
        band = rock[(i * 97) % (rock.shape[0] - (y1 - y0)):][: y1 - y0] * k
        band[:4] *= 1.25  # кромка ступени на свету
        band[-6:] *= 0.55  # тень под кромкой
        a = np.dstack([band.clip(0, 255), np.full(band.shape[:2], 255.0)]).astype(np.uint8)
        im.paste(Image.fromarray(a, "RGBA"), (l, y0))
    d = ImageDraw.Draw(im)
    for x in (l, r - 22):
        d.rectangle([x, t, x + 22, b], fill=(30, 30, 30, 255))
    im.save(os.path.join(OUT, "stairs.webp"), quality=92, method=6)
    print("готово: stairs")


def fa_look(im):
    """Вид как у ассетов Forgotten Adventures: тёмная обводка по силуэту, цвет насыщеннее,
    короткая мягкая тень вправо-вниз (своя, а не длинная от солнца)."""
    from PIL import ImageEnhance
    a = im.getchannel("A")
    rgb = ImageEnhance.Contrast(ImageEnhance.Color(im.convert("RGB")).enhance(1.25)).enhance(1.08)
    obj = Image.merge("RGBA", (*rgb.split(), a))
    solid = a.point(lambda v: 255 if v > 100 else 0)
    ink = solid.filter(ImageFilter.MaxFilter(9)).filter(ImageFilter.GaussianBlur(1.2))
    shadow = solid.filter(ImageFilter.MaxFilter(9)).filter(ImageFilter.GaussianBlur(12)).point(lambda v: v * 0.5)
    out = Image.new("RGBA", im.size)
    sh = Image.new("RGBA", im.size, (8, 6, 4, 0))
    sh.putalpha(shadow)
    out.alpha_composite(sh, (10, 14))
    line = Image.new("RGBA", im.size, (14, 11, 8, 0))
    line.putalpha(ink)
    out.alpha_composite(line)
    out.alpha_composite(obj)
    return out


jobs = []
for name, parts in PLAN.items():
    if ONLY and name not in ONLY:
        continue
    for p in parts:
        if p.get("tex") and not os.path.isabs(p["tex"]):
            p["tex"] = tex(p["tex"])
    jobs.append({"name": name, "out": os.path.join(TMP, name + ".png"), "canvas": CANVAS[name], "fit": fit(name), "parts": parts, **JOB.get(name, {})})
# По одному предмету на запуск Blender: нагрузка короткими кусками, вывод — в журнал.
log = open(os.path.join(TMP, "blender.log"), "w", encoding="utf-8")
print("журнал Blender:", log.name, flush=True)
os.makedirs(OUT, exist_ok=True)
if not ONLY or "stairs" in ONLY:
    stairs()
for j in jobs:
    job_file = os.path.join(TMP, j["name"] + ".json")
    json.dump([j], open(job_file, "w", encoding="utf-8"), ensure_ascii=False)
    subprocess.run([BLENDER, "-b", "--factory-startup", "--python-exit-code", "1", "-P", os.path.join(TOOLS, "objects_render.py"), "--", job_file],
                   check=True, stdout=log, stderr=subprocess.STDOUT)
    log.flush()
    fa_look(Image.open(j["out"]).convert("RGBA")).save(os.path.join(OUT, j["name"] + ".webp"), quality=92, method=6)
    print("готово:", j["name"], flush=True)
