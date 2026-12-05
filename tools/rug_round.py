"""Узор круглого ковра `rug_round`: приглушённо-красное поле, кольцо лозы, розетка, волна по кайме.

Два цвета и линии, как у ковров FA. Пишет картинку узора в папку из первого аргумента
(по умолчанию — текущую); ковёр из неё снят в Blender с плетением Fabric019 (ambientCG)
и доведён обводкой и тенью. Предметы 32e46ec.

    python tools/rug_round.py <папка>
"""
import math, os
from PIL import Image, ImageDraw, ImageFilter
import sys
TMP = sys.argv[1] if len(sys.argv) > 1 else '.'
N = 4096; c = N // 2
field, line, band = (104, 36, 30), (208, 190, 152), (52, 22, 20)
im = Image.new("RGB", (N, N), field); d = ImageDraw.Draw(im)
def ring(r, w, col=line): d.ellipse([c-r, c-r, c+r, c+r], outline=col, width=w)
def P(r, a): return (c + r*math.cos(a), c + r*math.sin(a))
# тёмная кайма с двойной линией
d.ellipse([0,0,N,N], fill=band); d.ellipse([c-1880,c-1880,c+1880,c+1880], fill=field)
ring(2030, 14); ring(1890, 14)
# в кайме — бегущая волна-завиток
for i in range(48):
    a0 = i*math.tau/48; pts=[]
    for s in range(25):
        a = a0 + s/24*math.tau/48
        rr = 1960 + 45*math.sin(s/24*math.pi*2)
        pts.append(P(rr, a))
    d.line(pts, fill=line, width=12)
    x,y = P(1960 + 45, a0 + math.tau/48*0.25); d.ellipse([x-14,y-14,x+14,y+14], fill=line)
# поле: кольцо листьев на лозе
ring(1500, 10)
def leaf(bx, by, ang, L, W):
    ca, sa = math.cos(ang), math.sin(ang); pts=[]
    for t in range(21):
        u=t/20; w=W*math.sin(u*math.pi)
        pts.append((bx+ca*L*u - sa*w, by+sa*L*u + ca*w))
    for t in range(20,-1,-1):
        u=t/20; w=W*math.sin(u*math.pi)
        pts.append((bx+ca*L*u + sa*w, by+sa*L*u - ca*w))
    d.polygon(pts, fill=line)
    d.line([(bx,by),(bx+ca*L*0.8, by+sa*L*0.8)], fill=field, width=5)
for i in range(40):
    a = i*math.tau/40; side = 1 if i%2 else -1
    bx, by = P(1500, a)
    tang = a + math.pi/2
    leaf(bx, by, tang + side*0.9, 190, 48)
# точки-звёзды по полю
import random; random.seed(4)
for i in range(70):
    a = random.uniform(0, math.tau); r = random.choice([random.uniform(1000, 1280), random.uniform(1720, 1840)])
    x, y = P(r, a); s = random.choice([10, 14, 18])
    d.polygon([(x, y-s*2), (x+s*0.5, y), (x, y+s*2), (x-s*0.5, y)], fill=line)
    d.polygon([(x-s*2, y), (x, y+s*0.5), (x+s*2, y), (x, y-s*0.5)], fill=line)
# медальон: восьмилепестковая розетка линиями
ring(900, 12); ring(860, 6)
for i in range(16):
    a = i*math.tau/16; w = math.tau/32
    pts = [P(380, a-w)] + [P(380 + 440*math.sin(t/20*math.pi)**0.8, a - w + 2*w*t/20) for t in range(21)] + [P(380, a+w)]
    d.line(pts, fill=line, width=12, joint="curve")
    d.line([P(420, a), P(720, a)], fill=line, width=6)
ring(380, 12); ring(330, 6)
for i in range(8):
    a = i*math.tau/8
    d.polygon([P(0, 0), P(300, a-0.12), P(330, a), P(300, a+0.12)], outline=line, width=10)
d.ellipse([c-60,c-60,c+60,c+60], fill=line)
im = im.resize((2048, 2048), Image.LANCZOS)
im.save(os.path.join(TMP, "rug_round.png")); print("ok")
