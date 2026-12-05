"""Встроенные стены, двери, косяки и окна из текстур ambientCG (CC0 1.0, https://ambientcg.com).

Тринадцать исходных полос режет `walls.py` из подготовленных текстур (перекраска к прежним
цветам стен, поворот волокна поперёк стены); частокол, изгородь и фахверк собираются
здесь же из торцов брёвен, листьев и штукатурки. Из готовых полос, как и раньше:
гномья и дроу — `races.py`, зубцы — `crenels.py`, двери, косяки и окна — `portals.py`.
Полосы рельефа (`cliffs.py`) рисуются скриптом целиком и здесь не трогаются.

    python -I tools/walls_cc0.py [папка_кэша] [папка_вывода]

Кэш — тот же, что у `floors_cc0.py`. Вывод по умолчанию — assets/builtin
(стены в walls/, проёмы в portals/).
"""
import io, json, os, subprocess, sys, tempfile, urllib.request, zipfile
import numpy as np
from PIL import Image, ImageFilter

TOOLS = os.path.dirname(os.path.abspath(__file__))
CACHE = sys.argv[1] if len(sys.argv) > 1 else os.path.join(tempfile.gettempdir(), "kartograf-ambientcg")
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(TOOLS, "..", "assets", "builtin")
WALLS = os.path.join(OUT, "walls")
os.makedirs(WALLS, exist_ok=True)
sys.stdout.reconfigure(encoding="utf-8")
TMP = tempfile.mkdtemp(prefix="kartograf-walls-")
rng = np.random.default_rng(11)


def get(url):
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "kartograf-tools"}), timeout=300).read()


def maps(asset, kinds=("Color",)):
    """Карты 2K из архива ambientCG (архив — в кэш): Color, Opacity…"""
    os.makedirs(CACHE, exist_ok=True)
    z = os.path.join(CACHE, f"{asset}_2K-JPG.zip")
    if not os.path.exists(z):
        d = json.loads(get(f"https://ambientcg.com/api/v2/full_json?id={asset}&include=downloadData"))["foundAssets"][0]
        files = d["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]
        open(z, "wb").write(get(next(f for f in files if f["attribute"] == "2K-JPG")["fullDownloadPath"]))
    with zipfile.ZipFile(z) as zf:
        return [Image.open(io.BytesIO(zf.read(next(n for n in zf.namelist() if n.endswith(f"_{k}.jpg"))))) for k in kinds]


def color(asset):
    return np.asarray(maps(asset)[0].convert("RGB"), dtype=np.float32)


def tint(arr, mean, contrast=1.0):
    """Сдвиг к среднему цвету прежней стены; рисунок текстуры остаётся своим."""
    m = arr.reshape(-1, 3).mean(0)
    return ((arr - m) * contrast + np.array(mean, dtype=np.float32)).clip(0, 255)


def joints(arr, percent=250):
    """Швы раствора резче: у фото они тонкие и на полосе в пол-клетки теряются."""
    im = Image.fromarray(arr.clip(0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(2.5))
    return np.asarray(im.filter(ImageFilter.UnsharpMask(radius=14, percent=percent, threshold=3)), dtype=np.float32)


def save_src(name, arr):
    p = os.path.join(TMP, name + ".png")
    Image.fromarray(np.asarray(arr).clip(0, 255).astype(np.uint8)).save(p)
    return p


def strip(src, name, thick, *args):
    """Полоса стены через walls.py."""
    out = os.path.join(WALLS, name + ".webp")
    r = subprocess.run([sys.executable, "-I", "-X", "utf8", os.path.join(TOOLS, "walls.py"), src, out, str(thick), *map(str, args)],
                       capture_output=True, text=True, encoding="utf-8")
    if r.returncode:
        sys.exit(r.stderr)
    print(name, r.stdout.strip())


# --- кладка, доски, металл, солома, скала ---
# Полосы режутся по швам рядов (`--y` — строки исходника 2048 px): кирпич — 2,5 ряда,
# блоки — один ряд, песчаник — один ряд, бут — два камня.
blocks = save_src("blocks", joints(tint(color("Bricks064"), (63, 67, 66), 1.4), 180))
strip(blocks, "stone_blocks", 0.45, "--y", 905, 1140)
strip(blocks, "ruined_blocks", 0.45, "--y", 905, 1140, "--ragged", 0.55)
strip(save_src("sandstone", joints(tint(color("Bricks068"), (199, 181, 144), 1.2), 150)), "sandstone", 0.45, "--y", 1025, 1370)
strip(save_src("brick", tint(color("Bricks101"), (112, 54, 39))), "brick", 0.35, "--y", 1000, 1215)
rubble = save_src("rubble", tint(color("Bricks078"), (97, 96, 90), 1.2))
strip(rubble, "fieldstone", 0.4, "--y", 400, 600)
strip(rubble, "ruined", 0.45, "--y", 400, 625, "--ragged", 0.55)
strip(save_src("wood", tint(color("Planks033A"), (118, 76, 45), 0.9)), "wood", 0.3, "--rows", 2)
strip(save_src("metal", tint(color("MetalPlates004"), (51, 58, 59), 1.4)), "metal", 0.3, "--y", 880, 1170)
# Солома: волокна поперёк стены, как у снопов на гребне.
strip(save_src("thatch", tint(color("ThatchedRoof001A"), (166, 122, 54), 1.6)), "thatch", 0.45, "--y", 700, 1100)
strip(save_src("cave", tint(color("Rock028"), (53, 55, 52), 1.0)), "cave", 0.6, "--y", 800, 1200,
      "--ragged", 0.6, "--edge", "rough")

# --- фахверк: полоса штукатурки, поперёк — тёмные балки из досок Planks036A ---
strip(save_src("plaster", tint(color("Plaster001"), (196, 194, 188), 1.3)), "timber", 0.35, "--y", 900, 1180)
path = os.path.join(WALLS, "timber.webp")
im = np.asarray(Image.open(path).convert("RGBA"), dtype=np.float32).copy()
h, L = im.shape[:2]
wood = tint(np.rot90(color("Planks036A")), (62, 44, 30), 0.9)
bw, edge = 30, max(2, round(h * 0.05))
for k in range(2):
    x0 = round(L * (0.25 + 0.5 * k)) - bw // 2
    im[edge:h - edge, x0:x0 + bw, :3] = wood[200:200 + h - 2 * edge, 300 * k:300 * k + bw]
    im[edge:h - edge, [x0, x0 + bw - 1], :3] = (24, 20, 18)
Image.fromarray(im.clip(0, 255).astype(np.uint8), "RGBA").save(path)


# --- живая изгородь: плотная листва из листьев Leaf001, замкнута по обеим осям ---
def cutouts(asset, size, largest=False):
    """Вырезки из карты с прозрачностью (Opacity): каждый связный кусок отдельно
    (`largest` — только самый крупный: торец бревна без отлетевших щепок)."""
    col, op = maps(asset, ("Color", "Opacity"))
    col = np.asarray(col.convert("RGB"))
    op = np.asarray(op.convert("L"))
    from scipy import ndimage as ni
    lab, n = ni.label(op > 128)
    out = []
    objs = ni.find_objects(lab)
    if largest:
        objs = [max(objs, key=lambda sl: (sl[0].stop - sl[0].start) * (sl[1].stop - sl[1].start))]
    for sl in objs:
        rgba = np.dstack([col[sl], op[sl]])
        im = Image.fromarray(rgba, "RGBA")
        s = size / max(im.size)
        out.append(im.resize((max(1, round(im.width * s)), max(1, round(im.height * s))), Image.LANCZOS))
    return out


N = 1024
leaves = cutouts("Leaf001", 80)
hedge = Image.new("RGBA", (N, N), (22, 40, 18, 255))
for layer in range(4):
    dark = 0.45 + 0.18 * layer
    for _ in range(420):
        lf = leaves[rng.integers(len(leaves))]
        k = rng.uniform(0.6, 1.0)
        lf = lf.resize((round(lf.width * k), round(lf.height * k)))
        lf = lf.rotate(rng.uniform(0, 360), expand=True, resample=Image.BICUBIC)
        a = np.asarray(lf, dtype=np.float32).copy()
        a[..., :3] *= dark * rng.uniform(0.85, 1.1)
        lf = Image.fromarray(a.clip(0, 255).astype(np.uint8), "RGBA")
        x, y = (int(v) for v in rng.integers(0, N, 2))
        # копии со сдвигом на N — лист, вышедший за край, входит с другой стороны
        for dx in (-N, 0, N):
            for dy in (-N, 0, N):
                px, py = x + dx - lf.width // 2, y + dy - lf.height // 2
                if -lf.width < px < N and -lf.height < py < N:
                    hedge.paste(lf, (px, py), lf)
hedge = tint(np.asarray(hedge.convert("RGB"), dtype=np.float32), (43, 73, 35), 1.0)
strip(save_src("hedge", np.tile(hedge, (1, 2, 1))), "hedge", 0.5, "--y", 384, 640, "--ragged", 0.5, "--edge", "rough")

# --- частокол: торцы брёвен TreeEnd001–003 в ряд, 8 на повтор в 4 клетки ---
ends = []
for asset in ("TreeEnd002", "TreeEnd003", "TreeEnd001"):
    ends += cutouts(asset, 124, largest=True)
row = Image.new("RGBA", (1024, 128))
for i in range(8):
    e = ends[i % len(ends)].transpose(Image.FLIP_LEFT_RIGHT) if i % 2 else ends[i % len(ends)]
    e = e.rotate(rng.uniform(0, 360), resample=Image.BICUBIC)
    k = rng.uniform(0.94, 1.0)
    e = e.resize((round(e.width * k), round(e.height * k)), Image.LANCZOS)
    a = np.asarray(e, dtype=np.float32).copy()
    solid = a[..., 3] > 128
    a[..., :3] += np.array([151, 108, 69]) - a[solid][:, :3].mean(0)
    e = Image.fromarray(a.clip(0, 255).astype(np.uint8), "RGBA")
    # тёмная обводка, как у полос
    al = e.getchannel("A").filter(ImageFilter.MaxFilter(7))
    ring = Image.new("RGBA", e.size, (24, 20, 18, 255))
    ring.putalpha(al)
    ring.alpha_composite(e)
    row.alpha_composite(ring, (64 + i * 128 - ring.width // 2, 64 - ring.height // 2))
row.save(os.path.join(WALLS, "palisade.webp"), lossless=True)
print("palisade 1024×128")

# --- из готовых полос ---
for cmd in (["races.py", os.path.join(WALLS, "stone_blocks.webp"), WALLS],
            ["crenels.py", os.path.join(WALLS, "stone_blocks.webp"), os.path.join(WALLS, "crenels.webp")],
            ["portals.py", OUT]):
    subprocess.run([sys.executable, "-I", "-X", "utf8", os.path.join(TOOLS, cmd[0]), *cmd[1:]], check=True)
print("готово:", WALLS)
