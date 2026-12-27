//! Налитое в ямы: вода, лава, болото. Жидкость стоит в яме до своего уровня, и берег её — там, где
//! земля этот уровень пересекает. Сама она никуда не бежит: место считается заливкой от точки, куда
//! налили, и пересчитывается, когда землю вокруг копают или меняют её вид.
//!
//! Земля здесь та же, что на экране: высота повторяет шейдер ([`crate::dents_gl`]), только без
//! травинок и камешков, — иначе берег не совпал бы с нарисованной ямой.

use crate::dents::{Dents, LIMIT, Look, PER, ease};
use crate::dents_gl::{Area, coat, owners, part, thin};
use crate::map::{Live, Map, Material};
use crate::mask::{CHUNK, Mask, RES};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::{Arc, Mutex};

/// Точек расчёта на клетку и точек масок рельефа на одну такую.
const FINE: usize = 8;
const STEP: usize = PER / FINE;
/// Точек на сторону куска высот: кусок накрывает кусок масок.
const TILE: usize = CHUNK / STEP;
/// Полная яма налита чуть ниже края: у самого края земля почти ровная, и жидкость вышла бы за
/// яму, которую видно.
fn full(low: f32, brim: f32) -> f32 {
    brim - (0.03 + 0.05 * (brim - low))
}
/// Мельче этого (клетки) ямка воду не держит.
pub(crate) const HOLLOW: f32 = 0.06;
/// Перемычка выше такой доли глубины делит яму на две.
const RIDGE: f32 = 0.4;
/// Лужа меньше стольких точек — не лужа.
const DROP: usize = 6;
/// Больше стольких луж из одной после засыпки не выходит.
const PIECES: usize = 12;
/// Луж на этаже: номер лужи у видеокарты — один байт.
pub const MOST: usize = 255;
/// Байт берега: 128 — сам берег, дальше — столько на клетку, вглубь больше, наружу меньше.
const SHORE: f32 = 128.0;
const PER_CELL: f32 = 48.0;

/// Налитая жидкость.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pool {
    /// Самое глубокое место, клетки.
    pub at: [f32; 2],
    /// Высота поверхности, клетки.
    pub level: f32,
    /// Дно и самый низкий край: между ними ходит уровень.
    pub low: f32,
    pub brim: f32,
    /// Номер в `Map::materials`.
    pub material: u8,
    /// Картинка выбрана руками: болото тогда рисуется ею, а не само.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// Расстояние до берега (см. [`shore_of`]): внутри — от 128, дальше 2,6 клетки наружу — 0.
    pub shore: Mask,
}

/// Вид жидкости для видеокарты: 0 — вода, 1 — лава, 2 — болото; мутность и цвет дна сквозь неё.
fn look(m: &Material) -> ([f32; 2], [f32; 3]) {
    match m.live() {
        Live::Lava => ([1.0, 0.0], [1.0; 3]),
        Live::Swamp => ([2.0, 3.6], [0.72, 0.74, 0.42]),
        _ if m.murky() => ([0.0, 4.2], [0.60, 0.70, 0.62]),
        _ if m.deep() => ([0.0, 2.6], [0.52, 0.80, 0.82]),
        _ => ([0.0, 1.35], [0.62, 0.86, 0.84]),
    }
}

/// Байт берега — в клетки: внутри больше нуля.
pub fn shore_of(v: u8) -> f32 {
    (v as f32 - SHORE) / PER_CELL
}

impl Pool {
    pub fn covers(&self, p: [f32; 2]) -> bool {
        let [i, j] = p.map(|v| (v * PER as f32).floor() as isize);
        // Дно крошечной лужи — у самого берега, а маска — на четверть точки в стороне.
        self.shore.get(i, j) as f32 >= SHORE || (0..2).all(|a| (p[a] - self.at[a]).abs() < 0.5 / FINE as f32)
    }

    /// Накрыта ли точка или стоит у самого берега.
    fn near(&self, p: [f32; 2]) -> bool {
        let [i, j] = p.map(|v| (v * PER as f32).floor() as isize);
        shore_of(self.shore.get(i, j)) > -1.5 / FINE as f32
    }

    /// Насколько налито: 0 — дно, 1 — до краёв.
    pub fn part(&self) -> f32 {
        ((self.level - self.low) / (full(self.low, self.brim) - self.low).max(1e-3)).clamp(0.0, 1.0)
    }

    /// Та же жидкость, и стоят они уже в одном месте.
    fn meets(&self, o: &Pool) -> bool {
        self.material == o.material && (self.covers(o.at) || o.covers(self.at))
    }

    /// Залитые точки сетки `w × h` по `per` (не больше [`PER`]) на клетку.
    pub(crate) fn for_each_point(&self, per: usize, [w, h]: [usize; 2], mut f: impl FnMut(usize)) {
        // Точка сетки — по своей середине.
        let mid = |x: usize| (2 * x + 1) * PER / (2 * per);
        let mut bottom = Some(self.at.map(|v| (v * per as f32) as usize)).filter(|a| a[0] < w && a[1] < h);
        self.shore.for_each_nonzero(|i, j, v| {
            let (x, y) = (i * per / PER, j * per / PER);
            if v as f32 >= SHORE && mid(x) == i && mid(y) == j && x < w && y < h {
                bottom = bottom.filter(|b| *b != [x, y]);
                f(y * w + x);
            }
        });
        // Лужа меньше точки — хоть одна.
        if let Some([x, y]) = bottom {
            f(y * w + x);
        }
    }

    /// Сколько клеток занимает.
    pub fn area(&self) -> f32 {
        let mut n = 0usize;
        self.shore.for_each_nonzero(|_, _, v| n += (v as f32 >= SHORE) as usize);
        n as f32 / (PER * PER) as f32
    }
}

fn hash(i: i32, j: i32, s: u32) -> f32 {
    let mut v = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0xC2B2_AE3D);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    v = v.wrapping_mul(0x297A_2D39);
    v ^= v >> 15;
    (v & 0xFFFF) as f32 / 65535.0
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    ease((x - a) / (b - a))
}

/// Шум шейдера рельефа — тот же, до точки.
fn noise(x: f32, y: f32, s: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let q = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (f, g) = (q(x - i), q(y - j));
    let (i, j) = (i as i32, j as i32);
    mix(mix(hash(i, j, s), hash(i + 1, j, s), f), mix(hash(i, j + 1, s), hash(i + 1, j + 1, s), f), g) * 2.0 - 1.0
}

fn fbm(mut x: f32, mut y: f32, s: u32) -> f32 {
    let (mut r, mut a) = (0.0, 0.55);
    for k in 0..4 {
        r += a * noise(x, y, s + k);
        (x, y) = (1.6 * x - 1.2 * y + 7.3, 1.2 * x + 1.6 * y + 7.3);
        a *= 0.5;
    }
    r
}

/// Неровная земля: волны с вмятинками (`swell` шейдера).
fn swell(x: f32, y: f32) -> f32 {
    let dents = smoothstep(0.12, 0.62, fbm(x / 0.62, y / 0.62, 101)) * 0.16 + smoothstep(0.2, 0.6, fbm(x / 0.26, y / 0.26, 131)) * 0.05;
    fbm(x / 2.4, y / 2.4, 151) * 0.34 - dents
}

/// Высота куска `tx, ty` по точкам расчёта.
fn tile(d: &Dents, tx: usize, ty: usize) -> Vec<f32> {
    // Рваный край берёт землю на четверть клетки в стороне.
    const PAD: usize = 4;
    let area = Area { x: (tx * TILE) as isize - PAD as isize, y: (ty * TILE) as isize - PAD as isize, w: TILE + 2 * PAD, h: TILE + 2 * PAD, step: STEP };
    let layers: Vec<[Vec<f32>; 2]> = d.layers().map(|l| coat(l, area)).collect();
    let rough = thin(&d.rough, area, part);
    let whose = d.whose.as_ref().map(|m| owners(d, m, area));
    let looks: Vec<Look> = std::iter::once(&d.look).chain(d.styles.iter().map(|s| &s.look)).map(|l| l.clamped()).collect();
    let all = looks[0].wave * mix(0.25, 1.1, looks[0].wave);
    let open = (all > 0.0).then(|| d.under.open(tx * TILE, ty * TILE)).flatten();
    let mut out = Vec::with_capacity(TILE * TILE);
    for j in 0..TILE {
        for i in 0..TILE {
            let (x, y) = ((tx * TILE + i) as f32 / FINE as f32 + 0.5 / FINE as f32, (ty * TILE + j) as f32 / FINE as f32 + 0.5 / FINE as f32);
            let k = (j + PAD) * area.w + i + PAD;
            let wave = all * open.as_ref().map_or(1.0, |o| o[j * TILE + i]);
            // Нетронутое и на четверть клетки вокруг: только общая неровность.
            let near = |v: &[f32]| [0, PAD - 1].iter().any(|a| [0, PAD - 1].iter().any(|b| v[k + a * area.w + b] > 0.0 || v[k - a * area.w - b] > 0.0 || v[k + a * area.w - b] > 0.0 || v[k - a * area.w + b] > 0.0));
            if rough[k] <= 0.0 && !layers.iter().any(|l| near(&l[0])) {
                out.push(if wave > 0.0 { wave * swell(x, y) } else { 0.0 });
                continue;
            }
            let look = whose.as_ref().and_then(|w| looks.get(w[k] as usize)).unwrap_or(&looks[0]);
            let jag = |a: u32, b: u32| fbm(x / 0.55, y / 0.55, a) * 0.17 + fbm(x / 0.2, y / 0.2, b) * 0.05;
            let (dx, dy) = if look.rag > 0.0 { (jag(11, 31) * look.rag, jag(23, 43) * look.rag) } else { (0.0, 0.0) };
            // Середина точки — в её середине, поэтому сдвиг прямо в точках.
            let (u, v) = (((i + PAD) as f32 + dx * FINE as f32).clamp(0.0, (area.w - 2) as f32), ((j + PAD) as f32 + dy * FINE as f32).clamp(0.0, (area.h - 2) as f32));
            let (iu, iv) = (u as usize, v as usize);
            let (fu, fv) = (u - iu as f32, v - iv as f32);
            let at = |a: &[f32]| {
                let o = iv * area.w + iu;
                mix(mix(a[o], a[o + 1], fu), mix(a[o + area.w], a[o + area.w + 1], fu), fv)
            };
            let side = noise(x / 1.1, y / 1.1, 71) * 0.5 + 0.5;
            let wide = mix(0.05, 0.5, look.slope) * mix(0.62, 1.3, smoothstep(0.15, 0.85, side));
            let (lo, hi) = ((0.5 - wide).max(0.015), (0.5 + wide).min(0.99));
            let (frayed, swelling) = if look.rag > 0.0 { (look.rag * fbm(x / 0.5, y / 0.5, 57) * 0.16, 1.0 + 0.22 * fbm(x / 0.8, y / 0.8, 83) * look.rag) } else { (0.0, 1.0) };
            let (mut h, mut lip) = (0.0, 0.0);
            for (n, l) in layers.iter().enumerate() {
                let (r, g) = (at(&l[0]), at(&l[1]));
                if r <= 0.0 {
                    continue;
                }
                let t = r + 4.0 * r * (1.0 - r) * frayed;
                let (mut lo, mut hi) = (lo, hi);
                if n > 0 && g > 0.0 {
                    (lo, hi) = (mix(lo, 0.5, 0.35), mix(hi, 0.5, 0.35));
                }
                let mut s = smoothstep(lo, hi, t);
                if g > 0.0 {
                    s = mix(s, smoothstep(0.02, 1.15, t) * 1.12, (0.35 + 0.65 * look.slope) * if n == 0 { 1.0 } else { 0.5 });
                } else if look.lip > 0.0 {
                    lip += look.lip * -g * 0.35 * smoothstep(0.06, 0.3, t) * (1.0 - smoothstep(0.3, 0.52, t)) * (0.6 + 0.6 * noise(x / 0.6, y / 0.6, 91));
                }
                h += g * s;
            }
            let h = h.clamp(-LIMIT, 1.12 * LIMIT) * swelling + lip;
            let amount = at(&rough) * 2.7 + wave;
            out.push(if amount > 0.0 { h + amount * swell(x, y) } else { h });
        }
    }
    out
}

/// Пол этажа, на котором лежит рельеф: общей неровности нет в домах и на досках, а на мостовой она
/// слабее, — и вода стоит по той земле, какая она есть. Без пола волнуется всё.
#[derive(Clone, Debug, Default)]
pub struct Under {
    map: Option<Arc<Map>>,
    print: u64,
}

/// Пол — не часть рельефа: тот же рельеф на другом полу — тот же.
impl PartialEq for Under {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Under {
    /// Доля открытой земли в точках куска высот от точки `x0, y0`.
    fn open(&self, x0: usize, y0: usize) -> Option<Vec<f32>> {
        self.share(x0, y0, 1)
    }

    /// Доля `n` земли ([`crate::dents::Ground::land`]) в точках куска высот от точки `x0, y0`.
    fn share(&self, x0: usize, y0: usize, part: usize) -> Option<Vec<f32>> {
        const K: usize = FINE / RES;
        let map = self.map.as_ref()?;
        // Точки пола крупнее; между ними — как на видеокарте, плавно.
        let (ox, oy) = ((x0 / K).saturating_sub(1), (y0 / K).saturating_sub(1));
        let n = TILE / K + 3;
        let g = crate::dents::ground(map, [ox, oy], [n, n], 1);
        let at = |x: usize, y: usize| g.land[(y.min(n - 1) * n + x.min(n - 1)) * 4 + part] as f32 / 255.0;
        let split = |v: usize, o: usize| {
            let t = ((v as f32 + 0.5) / K as f32 - 0.5 - o as f32).max(0.0);
            (t as usize, t.fract())
        };
        let mut out = Vec::with_capacity(TILE * TILE);
        for j in 0..TILE {
            let (y, fy) = split(y0 + j, oy);
            for i in 0..TILE {
                let (x, fx) = split(x0 + i, ox);
                out.push(mix(mix(at(x, y), at(x + 1, y), fx), mix(at(x, y + 1), at(x + 1, y + 1), fx), fy));
            }
        }
        Some(out)
    }
}

/// Посчитанные куски высот: мазок меняет один-два, а озеро лежит на десятке.
static TILES: Mutex<Option<HashMap<u64, Arc<Vec<f32>>>>> = Mutex::new(None);
const TILES_KEPT: usize = 2048;

/// Земля глазами воды.
struct Land<'a> {
    d: &'a Dents,
    w: usize,
    h: usize,
    nx: usize,
    looks: u64,
    tiles: Vec<Option<Arc<Vec<f32>>>>,
}

impl<'a> Land<'a> {
    fn new(d: &'a Dents) -> Self {
        use std::hash::{Hash, Hasher};
        let (w, h) = (d.rough.w / STEP, d.rough.h / STEP);
        let (nx, ny) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut s = std::collections::hash_map::DefaultHasher::new();
        for l in std::iter::once(&d.look).chain(d.styles.iter().map(|s| &s.look)) {
            [l.slope, l.rag, l.lip, l.wave].map(f32::to_bits).hash(&mut s);
        }
        if d.look.wave > 0.0 {
            d.under.print.hash(&mut s);
        }
        Self { d, w, h, nx, looks: s.finish(), tiles: vec![None; nx * ny] }
    }

    fn load(&mut self, tx: usize, ty: usize) -> Arc<Vec<f32>> {
        use std::hash::{Hash, Hasher};
        // Кусок зависит от своих точек и от каймы соседей: рваный край и чужой вид заходят из них.
        let mut s = std::collections::hash_map::DefaultHasher::new();
        (tx, ty, self.w, self.h, self.looks).hash(&mut s);
        let (nx, ny) = self.d.rough.chunks_wh();
        for (k, m) in self.d.masks().filter(|(k, _)| *k != 1) {
            k.hash(&mut s);
            for cy in ty.saturating_sub(1)..(ty + 2).min(ny) {
                for cx in tx.saturating_sub(1)..(tx + 2).min(nx) {
                    m.chunk_gen(cy * nx + cx).hash(&mut s);
                }
            }
        }
        let key = s.finish();
        if let Some(t) = TILES.lock().ok().and_then(|t| t.as_ref()?.get(&key).cloned()) {
            return t;
        }
        let t = Arc::new(tile(self.d, tx, ty));
        if let Ok(mut all) = TILES.lock() {
            let all = all.get_or_insert_with(HashMap::new);
            if all.len() >= TILES_KEPT {
                all.clear();
            }
            all.insert(key, t.clone());
        }
        t
    }

    /// Кусок и всё рядом с ним не тронуты, и земля не волнуется: высоты там — ноль.
    fn still(&self, tx: usize, ty: usize) -> bool {
        let (nx, ny) = self.d.rough.chunks_wh();
        self.d.look.wave <= 0.0
            && self.d.masks().all(|(_, m)| (ty.saturating_sub(1)..(ty + 2).min(ny)).all(|cy| (tx.saturating_sub(1)..(tx + 2).min(nx)).all(|cx| m.chunk_gen(cy * nx + cx) == Mask::EMPTY_GEN)))
    }

    fn at(&mut self, k: usize) -> f32 {
        let (x, y) = (k % self.w, k / self.w);
        let c = y / TILE * self.nx + x / TILE;
        if self.tiles[c].is_none() {
            self.tiles[c] = Some(self.load(x / TILE, y / TILE));
        }
        self.tiles[c].as_ref().map_or(0.0, |t| t[y % TILE * TILE + x % TILE])
    }

    /// Точка масок в середине точки расчёта.
    fn mask_point(&self, k: usize) -> (isize, isize) {
        ((k % self.w * STEP + STEP / 2) as isize, (k / self.w * STEP + STEP / 2) as isize)
    }

    fn dug(&self, k: usize) -> bool {
        let (i, j) = self.mask_point(k);
        self.d.layers().any(|l| l.power.get(i, j) > 0)
    }

    fn point(&self, p: [f32; 2]) -> Option<usize> {
        let [x, y] = p.map(|v| (v * FINE as f32).floor());
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h).then(|| y as usize * self.w + x as usize)
    }

    fn cells(&self, k: usize) -> [f32; 2] {
        [(k % self.w) as f32 + 0.5, (k / self.w) as f32 + 0.5].map(|v| v / FINE as f32)
    }

    fn near(&self, k: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y, w, h) = (k % self.w, k / self.w, self.w, self.h);
        [(x > 0).then(|| k - 1), (x + 1 < w).then(|| k + 1), (y > 0).then(|| k - w), (y + 1 < h).then(|| k + w)].into_iter().flatten()
    }

    /// Путь воды из точки наружу, до нетронутой земли: места, глубже которых до них не было, их
    /// высота и как высоко пришлось подняться оттуда, прежде чем нашлось глубже. `wall` — чужая
    /// жидкость: сквозь неё не течёт. Второе — что вокруг нет ни нетронутой земли, ни чужого:
    /// карту выкопали всю или вырезали из середины озера.
    fn climb(&mut self, from: usize, wall: &dyn Fn(usize) -> bool) -> (Vec<(usize, f32, f32)>, bool) {
        let order = |h: f32| ((h + 16.0) * 1e6) as u64;
        let mut seen = Bits::new(self.w * self.h);
        let mut heap = BinaryHeap::from([Reverse((order(self.at(from)), from))]);
        seen.set(from);
        let mut dips: Vec<(usize, f32, f32)> = Vec::new();
        let mut closed = true;
        while let Some(Reverse((_, k))) = heap.pop() {
            let h = self.at(k);
            let out = !self.dug(k);
            match dips.last_mut() {
                Some(dip) if out || h >= dip.1 => dip.2 = dip.2.max(h),
                _ => dips.push((k, h, h)),
            }
            if out {
                closed = false;
                break;
            }
            for n in self.near(k) {
                if seen.get(n) {
                    continue;
                }
                if wall(n) {
                    closed = false;
                    continue;
                }
                seen.set(n);
                heap.push(Reverse((order(self.at(n)), n)));
            }
        }
        (dips, closed)
    }

    /// Дно ямы, в которой стоит точка. На склоне и на ровном его нет. Низкая перемычка на пути к
    /// глубокому — неровность дна, высокая — край своей ямы: соседняя за ней — другая.
    fn bottom(dips: &[(usize, f32, f32)]) -> Option<usize> {
        let mut own = None;
        let mut brim = f32::MIN;
        for &(k, h, rise) in dips.iter().rev() {
            brim = brim.max(rise);
            if brim - h > HOLLOW && rise - h > RIDGE * (brim - h) {
                own = Some(k);
            }
        }
        own
    }

    /// Дно ямы для того, что уже налито до уровня: не дальше, чем достаёт сама вода.
    fn deeper(dips: &[(usize, f32, f32)], level: f32) -> usize {
        let end = dips.iter().position(|d| d.2 >= level).unwrap_or(dips.len() - 1);
        let own = Self::bottom(dips).and_then(|k| dips.iter().position(|d| d.0 == k)).unwrap_or(0);
        dips[own.min(end)].0
    }

    /// Связное место ниже уровня вокруг точки.
    fn flood(&mut self, from: usize, level: f32, wall: &dyn Fn(usize) -> bool) -> Vec<usize> {
        let mut seen = Bits::new(self.w * self.h);
        let mut out = Vec::new();
        if self.at(from) < level {
            seen.set(from);
            out.push(from);
        }
        let mut next = 0;
        while next < out.len() {
            for n in self.near(out[next]) {
                if !seen.get(n) && self.at(n) < level && !wall(n) {
                    seen.set(n);
                    out.push(n);
                }
            }
            next += 1;
        }
        out
    }

    /// Лужа, что налита от точки: `None` — воде там не удержаться.
    fn fill(&mut self, mut at: usize, how: How, material: u8, own: bool, least: usize, wall: &dyn Fn(usize) -> bool) -> Option<Pool> {
        let (mut dips, closed) = self.climb(at, wall);
        // Дно своей ямы могли углубить.
        if let How::Level(level) = how {
            let k = Self::deeper(&dips, level);
            if k != at {
                at = k;
                dips = self.climb(at, wall).0;
            }
        }
        // Край: выше него вода из точки перельётся на нетронутую землю. Нет её — держит рамка карты.
        let low = self.at(at);
        let mut brim = dips.iter().fold(f32::MIN, |b, dip| b.max(dip.2));
        if closed {
            brim = brim.max(match how {
                How::Part(_) => 0.0,
                How::Level(level) | How::Moved(level) => level + 0.06,
            });
        }
        if brim - low <= HOLLOW {
            return None;
        }
        let top = full(low, brim);
        let mut level = match how {
            How::Part(part) => low + part.clamp(0.02, 1.0) * (top - low),
            // Пока край выше воды, она стоит где стояла.
            How::Level(level) | How::Moved(level) => if level < brim - 0.03 { level } else { top },
        };
        let mut wet = self.flood(at, level, wall);
        // Дно у́же капли — нальётся самая маленькая лужа, какую видно.
        while !matches!(how, How::Level(_)) && wet.len() < least && level < top {
            level = (level + 0.04 * (top - low)).min(top);
            wet = self.flood(at, level, wall);
        }
        (wet.len() >= least).then(|| Pool { at: self.cells(at), level, low, brim, material, own, shore: self.shore(&wet, level) })
    }

    /// Расстояние до берега — маской.
    fn shore(&mut self, wet: &[usize], level: f32) -> Mask {
        let mut out = self.d.rough.blank_like();
        if wet.is_empty() {
            return out;
        }
        let far = (SHORE / PER_CELL * FINE as f32).ceil() as usize + 1;
        let (mut lo, mut hi) = ([usize::MAX; 2], [0usize; 2]);
        for k in wet {
            let p = [k % self.w, k / self.w];
            (lo, hi) = ([0, 1].map(|a| lo[a].min(p[a])), [0, 1].map(|a| hi[a].max(p[a])));
        }
        let lo = lo.map(|v| v.saturating_sub(far));
        let hi = [(hi[0] + far + 1).min(self.w), (hi[1] + far + 1).min(self.h)];
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        let row = self.w;
        let spot = move |k: usize| (k / row - lo[1]) * w + k % row - lo[0];
        let mut inside = vec![false; w * h];
        wet.iter().for_each(|&k| inside[spot(k)] = true);
        // Берег проходит между точками — там, где высота между ними равна уровню.
        const NONE: f32 = 1e6;
        let mut dist = vec![NONE; w * h];
        for &k in wet {
            let (q, here) = (spot(k), self.at(k));
            for n in self.near(k) {
                let r = spot(n);
                if inside[r] {
                    continue;
                }
                let t = ((level - here) / (self.at(n) - here).max(1e-5)).clamp(0.0, 1.0);
                dist[q] = dist[q].min(t);
                dist[r] = dist[r].min(1.0 - t);
            }
        }
        for back in [false, true] {
            for q in 0..w * h {
                let q = if back { w * h - 1 - q } else { q };
                let (x, y) = (q % w, q / w);
                let mut v = dist[q];
                let mut try_ = |ok: bool, o: usize, d: f32| {
                    if ok {
                        v = v.min(dist[o] + d);
                    }
                };
                if back {
                    try_(x + 1 < w, q + 1, 0.955);
                    try_(y + 1 < h, q + w, 0.955);
                    try_(x + 1 < w && y + 1 < h, q + w + 1, 1.369);
                    try_(x > 0 && y + 1 < h, q + w - 1, 1.369);
                } else {
                    try_(x > 0, q.wrapping_sub(1), 0.955);
                    try_(y > 0, q.wrapping_sub(w), 0.955);
                    try_(x > 0 && y > 0, q.wrapping_sub(w + 1), 1.369);
                    try_(x + 1 < w && y > 0, q.wrapping_sub(w - 1), 1.369);
                }
                dist[q] = v;
            }
        }
        let signed: Vec<f32> = dist.iter().zip(&inside).map(|(d, i)| if *i { *d } else { -*d }).collect();
        // Маска вдвое чаще расчёта.
        let (ow, oh) = (out.w, out.h);
        for y in (lo[1] * STEP)..(hi[1] * STEP).min(oh) {
            for x in (lo[0] * STEP)..(hi[0] * STEP).min(ow) {
                let at = |v: usize, lo: usize, n: usize| {
                    let t = ((v as f32 + 0.5) / STEP as f32 - 0.5 - lo as f32).clamp(0.0, (n - 1) as f32);
                    (t as usize, (t as usize + 1).min(n - 1), t.fract())
                };
                let ((x0, x1, fx), (y0, y1, fy)) = (at(x, lo[0], w), at(y, lo[1], h));
                let d = mix(mix(signed[y0 * w + x0], signed[y0 * w + x1], fx), mix(signed[y1 * w + x0], signed[y1 * w + x1], fx), fy);
                let v = (SHORE + d / FINE as f32 * PER_CELL).round().clamp(0.0, 255.0) as u8;
                if v > 0 {
                    out.set(x, y, v);
                }
            }
        }
        out.compact();
        out
    }
}

/// До чего наливать: до доли глубины или до уровня, пока край его держит.
enum How {
    Part(f32),
    Level(f32),
    /// То же, но земля сдвинулась под водой: пересохнуть от этого лужа не должна.
    Moved(f32),
}

/// Чужая жидкость: сквозь неё `material` не течёт.
fn walls(pools: &[Pool], material: u8) -> impl Fn(usize) -> bool + use<> {
    let other: Vec<Mask> = pools.iter().filter(|o| o.material != material).map(|o| o.shore.clone()).collect();
    let w = other.first().map_or(1, |m| m.w / STEP);
    move |k| other.iter().any(|m| m.get((k % w * STEP + STEP / 2) as isize, (k / w * STEP + STEP / 2) as isize) as f32 >= SHORE)
}

/// Отметки по точкам карты.
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Self(vec![0; n.div_ceil(64)])
    }
    fn get(&self, k: usize) -> bool {
        self.0[k / 64] >> (k % 64) & 1 == 1
    }
    fn set(&mut self, k: usize) {
        self.0[k / 64] |= 1 << (k % 64);
    }
}

impl Dents {
    /// Что налито в точке: верхнее — налитое позже.
    pub fn pool_at(&self, p: [f32; 2]) -> Option<usize> {
        self.pools.iter().rposition(|o| o.covers(p))
    }

    /// Высота земли без налитого (клетки) и доля, в какой рельеф там видно, — по `per` точек на
    /// клетку, не больше восьми. Пол под рельефом — из [`Dents::lay_on`].
    pub(crate) fn heights(&self, map: &Map, per: usize) -> (Vec<f32>, Vec<f32>) {
        let (w, h) = (map.width as usize * per, map.height as usize * per);
        let (mut raw, mut seen) = (vec![0.0; w * h], vec![1.0; w * h]);
        // Точка сетки — по своей середине; какие из них в куске `t` высот.
        let mid = |x: usize| (2 * x + 1) * FINE / (2 * per);
        let span = |t: usize, n: usize| (t * TILE * per / FINE..((t + 1) * TILE * per).div_ceil(FINE).min(n)).filter(move |&x| mid(x) / TILE == t);
        let mut land = Land::new(self);
        for ty in 0..land.h.div_ceil(TILE) {
            for tx in 0..land.nx {
                if land.still(tx, ty) {
                    continue;
                }
                let tall = land.load(tx, ty);
                let share = self.under.share(tx * TILE, ty * TILE, 0);
                for y in span(ty, h) {
                    for x in span(tx, w) {
                        let k = mid(y) % TILE * TILE + mid(x) % TILE;
                        raw[y * w + x] = tall[k];
                        seen[y * w + x] = share.as_ref().map_or(1.0, |s| s[k]);
                    }
                }
            }
        }
        (raw, seen)
    }

    /// Высота с налитым: где вода — её поверхность.
    pub fn wet_height(&self, p: [f32; 2], ground: f32) -> f32 {
        self.pools.iter().filter(|o| o.covers(p)).fold(ground, |h, o| h.max(o.level))
    }

    /// Налитое для шейдера (см. `LIQUID` в [`crate::dents_gl`]): `slots` — материалы по порядку
    /// их картинок. Сперва первые строки всех луж, потом вторые.
    pub fn pool_table(&self, materials: &[Material], slots: &[u8]) -> Vec<[f32; 4]> {
        let of = |p: &Pool| materials.get(p.material as usize).map_or(([0.0; 2], [1.0; 3]), look);
        let slot = |p: &Pool| slots.iter().position(|m| *m == p.material).map_or(-1.0, |k| k as f32);
        let first = self.pools.iter().map(|p| {
            let ([style, fog], _) = of(p);
            [p.level, style, slot(p), fog]
        });
        first.chain(self.pools.iter().map(|p| {
            let (_, [r, g, b]) = of(p);
            [r, g, b, p.own as u8 as f32]
        }))
        .collect()
    }

    /// Прямоугольник карты, где есть жидкость `material`, с запасом на жар и мокрый берег.
    pub fn pool_rect(&self, material: u8) -> Option<[f32; 4]> {
        const FAR: f32 = 1.0;
        let side = (CHUNK / PER) as f32;
        let mut out: Option<[f32; 4]> = None;
        for p in self.pools.iter().filter(|p| p.material == material) {
            let (nx, ny) = p.shore.chunks_wh();
            for c in (0..nx * ny).filter(|&c| p.shore.chunk_gen(c) != Mask::EMPTY_GEN) {
                let (x, y) = ((c % nx) as f32 * side, (c / nx) as f32 * side);
                let r = [x - FAR, y - FAR, x + side + FAR, y + side + FAR];
                out = Some(out.map_or(r, |o| [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])]));
            }
        }
        out
    }

    /// Где налито `material`, точками масок карты: край — там, где сила переходит половину. Край
    /// чуть уже налитого: пену «Wild Canvas» кладёт по нему и наружу, а за урезом здесь не пляж,
    /// а крутой склон — на траве ей не место.
    pub fn pool_mask(&self, material: u8, blank: Mask) -> Mask {
        const SURF: f32 = 0.11;
        let mut out = blank;
        let k = PER / crate::mask::RES;
        for p in self.pools.iter().filter(|p| p.material == material) {
            let (nx, ny) = p.shore.chunks_wh();
            let side = CHUNK / k;
            for c in (0..nx * ny).filter(|&c| p.shore.chunk_gen(c) != Mask::EMPTY_GEN) {
                let (x0, y0) = (c % nx * side, c / nx * side);
                for y in y0..(y0 + side).min(out.h) {
                    for x in x0..(x0 + side).min(out.w) {
                        // Середина точки карты — между четырьмя точками берега.
                        let (i, j) = ((x * k + k / 2) as isize, (y * k + k / 2) as isize);
                        let s = [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)].iter().map(|&(i, j)| shore_of(p.shore.get(i, j))).sum::<f32>() / 4.0;
                        let v = (127.5 + (s - SURF) * crate::mask::RES as f32 * 127.5).clamp(0.0, 255.0) as u8;
                        if v > out.get_u(x, y) {
                            out.set(x, y, v);
                        }
                    }
                }
            }
        }
        out
    }

    /// Запомнить пол под рельефом: от него — где земля неровная.
    pub fn lay_on(&mut self, map: &Map) {
        let print = crate::dents::ground_print(map);
        if self.under.map.is_none() || self.under.print != print {
            let floor = Map { materials: map.materials.clone(), rooms: map.rooms.clone(), terrain: map.terrain.clone(), room_floor: map.room_floor.clone(), paths: map.paths.clone(), width: map.width, height: map.height, ..Map::new(1, 1) };
            self.under = Under { map: Some(Arc::new(floor)), print };
        }
    }

    /// Налить в яму у точки до доли `part` её глубины. Ответ — номер налитого; `None` — там не
    /// яма или луж уже [`MOST`]. Что там уже стояло, сменится новым; своё, что рядом, сольётся,
    /// чужое не пустит.
    pub fn pour(&mut self, p: [f32; 2], material: u8, own: bool, part: f32) -> Option<usize> {
        if let Some(k) = self.pool_at(p) {
            return self.fill_to(k, material, own, part);
        }
        if self.pools.len() >= MOST {
            return None;
        }
        let new = {
            let wall = walls(&self.pools, material);
            let mut land = Land::new(self);
            let from = land.point(p)?;
            if !land.dug(from) || wall(from) {
                return None;
            }
            let at = Land::bottom(&land.climb(from, &wall).0)?;
            land.fill(at, How::Part(part), material, own, DROP, &wall)?
        };
        let k = self.pools.len();
        Some(self.put(k, new))
    }

    /// Налить в яму у точки до высоты `level`, клетки: рекам нужен берег, а не доля самого
    /// глубокого омута.
    pub fn pour_to(&mut self, p: [f32; 2], material: u8, own: bool, level: f32) -> Option<usize> {
        let k = self.pour(p, material, own, 1.0)?;
        let q = &self.pools[k];
        self.set_level(k, (level - q.low) / (full(q.low, q.brim) - q.low).max(1e-3))
    }

    /// Поменять уровень налитого `k`. Ответ — его новый номер.
    pub fn set_level(&mut self, k: usize, part: f32) -> Option<usize> {
        let p = self.pools.get(k)?;
        self.fill_to(k, p.material, p.own, part)
    }

    /// Налитое `k` — той же или другой жидкостью до доли глубины. Опустилось ниже перемычки —
    /// за ней остаётся своя лужа того же уровня.
    fn fill_to(&mut self, k: usize, material: u8, own: bool, part: f32) -> Option<usize> {
        let old = self.pools.get(k)?.clone();
        let mut rest = self.pools.clone();
        rest.remove(k);
        let new = {
            let wall = walls(&rest, material);
            let mut land = Land::new(self);
            let at = land.point(old.at)?;
            land.fill(at, How::Part(part), material, own, DROP, &wall)?
        };
        let level = new.level;
        self.pools = rest;
        let k = self.put(k, new);
        let was = self.pools[k].at;
        let old = Pool { level, material, own, ..old };
        let mut left = self.wet_points(&old);
        left.retain(|p| !self.pools[k].near(*p));
        let mut all = std::mem::take(&mut self.pools);
        self.pieces(&old, left, &mut all);
        self.pools = all;
        self.pool_at(was)
    }

    /// Поставить лужу на место `k`: одинаковые, что с ней сошлись, — уже она.
    fn put(&mut self, k: usize, new: Pool) -> usize {
        let before = self.pools[..k.min(self.pools.len())].iter().filter(|o| !o.meets(&new)).count();
        self.pools.retain(|o| !o.meets(&new));
        self.pools.insert(before, new);
        before
    }

    /// Где под лужей земля ниже её уровня; самое глубокое — в конце.
    fn wet_points(&self, pool: &Pool) -> Vec<[f32; 2]> {
        let mut land = Land::new(self);
        let mut out: Vec<(f32, usize)> = Vec::new();
        pool.shore.for_each_nonzero(|i, j, v| {
            if v as f32 >= SHORE && i % STEP == STEP / 2 && j % STEP == STEP / 2 {
                let k = j / STEP * land.w + i / STEP;
                let h = land.at(k);
                if h < pool.level {
                    out.push((h, k));
                }
            }
        });
        out.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        out.into_iter().map(|(_, k)| land.cells(k)).collect()
    }

    /// Лужи на местах `left` (глубокое — в конце), что остались от `pool`, — к остальным в `rest`.
    /// Первая — та, где было её дно: иначе уровень считался бы от чужого.
    fn pieces(&self, pool: &Pool, mut left: Vec<[f32; 2]>, rest: &mut Vec<Pool>) {
        // Брызги у насыпи — не лужи.
        let least = ((pool.area() * (FINE * FINE) as f32 / 40.0) as usize).clamp(DROP, FINE * FINE);
        let same = |p: &[f32; 2]| (0..2).all(|a| (p[a] - pool.at[a]).abs() < 0.5 / FINE as f32);
        if let Some(k) = left.iter().position(same) {
            let p = left.remove(k);
            left.push(p);
        }
        for _ in 0..PIECES {
            let Some(p) = left.pop().filter(|_| rest.len() < MOST) else { return };
            let new = {
                let wall = walls(rest, pool.material);
                let mut land = Land::new(self);
                land.point(p).filter(|k| !wall(*k)).and_then(|k| land.fill(k, How::Level(pool.level), pool.material, pool.own, least, &wall))
            };
            match new {
                Some(new) => {
                    // Точки у самого берега — тоже она.
                    left.retain(|p| !new.near(*p));
                    rest.push(new);
                }
                // Капля: и соседние точки — она же.
                None => left.retain(|q| (q[0] - p[0]).hypot(q[1] - p[1]) > 0.5),
            }
        }
    }

    /// Землю под налитым и вокруг поменяли: жидкость остаётся на своём уровне, а берег — новый.
    /// Засыпали середину — стало две лужи, прокопали канаву — жидкость зашла и туда, срыли край —
    /// ушла до него. `touched` — где меняли (`None` — везде).
    pub fn refill(&mut self, touched: Option<&Mask>) {
        if self.pools.is_empty() {
            return;
        }
        let (nx, ny) = self.rough.chunks_wh();
        let near = |shore: &Mask| {
            touched.is_none_or(|t| {
                let full = |m: &Mask, x: usize, y: usize| m.chunk_gen(y * nx + x) != Mask::EMPTY_GEN;
                (0..nx * ny).any(|c| full(t, c % nx, c / nx) && ((c / nx).saturating_sub(1)..(c / nx + 2).min(ny)).any(|y| ((c % nx).saturating_sub(1)..(c % nx + 2).min(nx)).any(|x| full(shore, x, y))))
            })
        };
        // Чужое держит и то, что ещё не пересчитано: иначе первое заняло бы место второго.
        let mut rest = std::mem::take(&mut self.pools);
        // Сколько занимала вода до правки: разошлась она уже по всему месту, что ей открылось.
        let mut areas: Vec<Option<f32>> = vec![None; rest.len()];
        for _ in 0..rest.len() {
            let (pool, area) = (rest.remove(0), areas.remove(0));
            if !near(&pool.shore) {
                rest.push(pool);
                areas.push(area);
                continue;
            }
            let (n, area) = (rest.len(), pool.area());
            self.pieces(&pool, self.wet_points(&pool), &mut rest);
            areas.extend(rest[n..].iter().map(|p| Some(p.area().min(area))));
        }
        self.pools = rest;
        self.join(areas);
    }

    /// Карта сдвинулась, и рваный край с волнами легли на землю иначе: лужи той же глубины, а
    /// берег — по новому дну.
    pub fn resettle(&mut self) {
        let mut rest = std::mem::take(&mut self.pools);
        for _ in 0..rest.len() {
            let mut pool = rest.remove(0);
            let left = {
                let wall = walls(&rest, pool.material);
                let mut land = Land::new(self);
                let new = land.point(pool.at).filter(|k| !wall(*k)).and_then(|k| {
                    let level = land.at(k) + pool.level - pool.low;
                    let k = Land::deeper(&land.climb(k, &wall).0, level);
                    let level = land.at(k) + pool.level - pool.low;
                    land.fill(k, How::Moved(level), pool.material, pool.own, DROP, &wall)
                });
                pool.level = new.as_ref().map_or(pool.level, |n| n.level);
                let mut left = self.wet_points(&pool);
                if let Some(new) = new {
                    left.retain(|p| !new.near(*p));
                    rest.push(new);
                }
                left
            };
            self.pieces(&pool, left, &mut rest);
        }
        let n = rest.len();
        self.pools = rest;
        self.join(vec![None; n]);
    }

    /// Лужи одной жидкости, что сошлись, — одна: уровень у них общий. `areas` — сколько каждая
    /// занимала раньше.
    fn join(&mut self, mut areas: Vec<Option<f32>>) {
        for _ in 0..self.pools.len() {
            let n = self.pools.len();
            let Some((a, b)) = (0..n).flat_map(|a| (a + 1..n).map(move |b| (a, b))).find(|&(a, b)| self.pools[a].meets(&self.pools[b])) else { return };
            let (second, first) = (self.pools.remove(b), self.pools.remove(a));
            let (sb, sa) = (areas.remove(b), areas.remove(a));
            let (sa, sb) = (sa.unwrap_or_else(|| first.area()), sb.unwrap_or_else(|| second.area()));
            let level = (first.level * sa + second.level * sb) / (sa + sb).max(1e-3);
            let mut rest = std::mem::take(&mut self.pools);
            let had = rest.len();
            for p in [&first, &second] {
                let one = Pool { level, ..p.clone() };
                let mut left = self.wet_points(&one);
                left.retain(|q| !rest[had..].iter().any(|o| o.near(*q)));
                self.pieces(&one, left, &mut rest);
            }
            if rest.len() == had {
                rest.push(if sa > sb { first } else { second });
            }
            areas.extend(rest[had..].iter().map(|p| Some(p.area().min(sa + sb))));
            self.pools = rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dents::{Brush, Dig, FT};

    fn fresh() -> Dents {
        Dents::for_cells(32, 20, Look::default(), String::new())
    }

    fn dig(d: &mut Dents, dig: Dig, size: f32, depth: f32, line: &[[f32; 2]]) {
        d.draw(Brush { dig, size, depth, add: true }, None, line);
    }

    #[test]
    fn a_pit_holds_water_up_to_its_brim_and_not_a_drop_more() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 5.0, 5.0, &[[8.0, 8.0], [11.0, 8.0]]);
        assert_eq!(d.pour([20.0, 8.0], 0, false, 0.5), None, "на ровном месте воде негде стоять");
        let mut last = 0.0;
        for part in [0.1, 0.3, 0.6, 1.0] {
            d.pools.clear();
            assert_eq!(d.pour([7.2, 8.0], 3, false, part), Some(0));
            let p = &d.pools[0];
            assert!((p.part() - part).abs() < 0.02 && p.material == 3, "{part}: {}", p.part());
            assert!(p.area() > last, "{part}: {} клеток после {last}", p.area());
            last = p.area();
        }
        assert!(d.pools[0].level > -0.1 && d.pools[0].level < 0.0, "до краёв — вровень с лугом: {}", d.pools[0].level);
        assert!((20.0..60.0).contains(&last), "{last}");
        // Берег: внутри яма, снаружи луг.
        assert!(d.pools[0].covers([9.5, 8.0]) && !d.pools[0].covers([9.5, 12.0]) && !d.pools[0].covers([16.0, 8.0]));
        assert_eq!(d.pool_at([9.5, 8.0]), Some(0));
    }

    #[test]
    fn a_mound_holds_nothing_but_a_crater_on_it_does() {
        let mut d = fresh();
        dig(&mut d, Dig::Hump, 9.0, 8.0, &[[11.0, 9.0], [14.0, 9.0], [14.0, 11.0], [11.0, 11.0]]);
        assert_eq!(d.pour([17.5, 10.0], 0, false, 1.0), None);
        dig(&mut d, Dig::Pit, 3.0, 5.0, &[[12.0, 10.0]]);
        d.pour([12.0, 10.0], 0, false, 0.8).expect("кратер держит воду");
        assert!(d.pools[0].level > 0.5, "озеро на холме стоит выше луга: {} фт", d.pools[0].level * FT);
    }

    #[test]
    fn water_follows_a_ditch_and_stays_level() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 5.0, 6.0, &[[8.0, 10.0]]);
        d.pour([8.0, 10.0], 0, false, 0.8).unwrap();
        let (level, was) = (d.pools[0].level, d.pools[0].area());
        // Мелкая канава выше воды — воде в неё не зайти.
        let mut shallow = d.clone();
        dig(&mut shallow, Dig::Pit, 1.2, 0.4, &[[8.0, 10.0], [20.0, 10.0]]);
        assert!(!shallow.pools[0].covers([16.0, 10.0]));
        dig(&mut d, Dig::Pit, 1.4, 4.0, &[[8.0, 10.0], [20.0, 10.0]]);
        assert_eq!(d.pools.len(), 1);
        assert!((d.pools[0].level - level).abs() < 1e-3, "уровень прежний");
        assert!(d.pools[0].covers([18.0, 10.0]) && d.pools[0].area() > was + 6.0, "вода зашла в канаву: {} после {was}", d.pools[0].area());
    }

    #[test]
    fn a_dam_makes_two_ponds_and_filling_the_pit_drains_it() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[6.0, 10.0], [22.0, 10.0]]);
        d.pour([14.0, 10.0], 0, false, 0.7).unwrap();
        let level = d.pools[0].level;
        dig(&mut d, Dig::Hump, 3.0, 8.0, &[[14.0, 6.0], [14.0, 14.0]]);
        assert_eq!(d.pools.len(), 2, "насыпь поделила пруд");
        assert!(d.pools.iter().all(|p| (p.level - level).abs() < 1e-3) && d.pool_at([14.0, 10.0]).is_none());
        assert!(d.pool_at([8.0, 10.0]).is_some() && d.pool_at([20.0, 10.0]).is_some());
        d.draw(Brush { dig: Dig::Level, size: 6.0, depth: 1.0, add: false }, None, &[[2.0, 8.0], [30.0, 8.0], [30.0, 12.0], [2.0, 12.0]]);
        assert!(d.pools.is_empty(), "разровняли — воды нет");
    }

    #[test]
    fn ponds_of_one_kind_merge_and_of_two_do_not() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[7.0, 10.0]]);
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[17.0, 10.0]]);
        d.pour([7.0, 10.0], 0, false, 0.9).unwrap();
        d.pour([17.0, 10.0], 0, false, 0.5).unwrap();
        let (a, b) = (d.pools[0].level, d.pools[1].level);
        let mut other = d.clone();
        other.pools[1].material = 1;
        for d in [&mut d, &mut other] {
            dig(d, Dig::Pit, 1.6, 6.0, &[[7.0, 10.0], [17.0, 10.0]]);
        }
        assert_eq!(d.pools.len(), 1, "канава соединила");
        assert!(d.pools[0].level < a && d.pools[0].level > b, "уровень общий: {} между {b} и {a}", d.pools[0].level);
        assert_eq!(other.pools.len(), 2, "лава с водой не смешиваются");
        assert!(other.pools[0].covers([7.0, 10.0]) && other.pools[1].covers([17.0, 10.0]) && !other.pools[0].covers([17.0, 10.0]));
    }

    #[test]
    fn the_pit_clicked_is_the_one_filled() {
        // Соседняя глубже, и края у них почти встретились.
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 5.0, &[[4.0, 6.0], [9.0, 7.0]]);
        dig(&mut d, Dig::Pit, 4.0, 7.0, &[[15.5, 6.0]]);
        for part in [0.1, 0.5, 1.0] {
            for (p, other) in [([6.0, 6.4], [15.5, 6.0]), ([15.5, 6.0], [6.0, 6.4])] {
                d.pools.clear();
                let k = d.pour(p, 0, false, part).unwrap();
                assert!(d.pools[k].covers(p) || part < 0.5, "{part}: в {p:?} сухо, вода у {:?}", d.pools[k].at);
                assert!((d.pools[k].at[0] - p[0]).abs() < 4.5 && !d.pools[k].covers(other), "{part}: щёлкнули {p:?}, налилось у {:?}", d.pools[k].at);
            }
        }
        // Перемычка пониже: мало воды — в своей, много — в обеих.
        dig(&mut d, Dig::Pit, 2.0, 2.0, &[[9.0, 7.0], [15.5, 6.0]]);
        d.pools.clear();
        let k = d.pour([6.0, 6.4], 0, false, 0.3).unwrap();
        assert!(!d.pools[k].covers([15.5, 6.0]));
        let k = d.set_level(k, 1.0).unwrap();
        assert!(d.pools[k].covers([15.5, 6.0]) && d.pools[k].covers([6.0, 6.4]));
        let k = d.set_level(k, 0.3).unwrap();
        assert!(!d.pools[k].covers([15.5, 6.0]) && d.pools[k].at[0] < 11.0, "убавили — вода снова в своей");
    }

    #[test]
    fn a_low_dam_and_a_shallow_ditch_leave_both_waters_where_they_were() {
        // Насыпь выше воды, но ниже луга: по обе стороны — своя вода.
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[6.0, 10.0], [22.0, 10.0]]);
        d.pour([14.0, 10.0], 0, false, 0.4).unwrap();
        let (level, area) = (d.pools[0].level, d.pools[0].area());
        dig(&mut d, Dig::Hump, 3.0, 4.5, &[[14.0, 6.0], [14.0, 14.0]]);
        assert_eq!(d.pools.len(), 2, "{:?}", d.pools.iter().map(|p| (p.at, p.level)).collect::<Vec<_>>());
        assert!(d.pool_at([8.0, 10.0]).is_some() && d.pool_at([20.0, 10.0]).is_some() && d.pools.iter().all(|p| (p.level - level).abs() < 1e-3));
        assert!(d.pools.iter().map(Pool::area).sum::<f32>() < area);
        // Канава выше воды между прудами разной глубины их не трогает.
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 3.0, &[[7.0, 10.0]]);
        dig(&mut d, Dig::Pit, 4.0, 8.0, &[[17.0, 10.0]]);
        d.pour([7.0, 10.0], 0, false, 0.4).unwrap();
        d.pour([17.0, 10.0], 0, false, 0.5).unwrap();
        let was = d.pools.iter().map(|p| p.level).collect::<Vec<_>>();
        dig(&mut d, Dig::Pit, 1.4, 1.0, &[[7.0, 10.0], [17.0, 10.0]]);
        let now = d.pools.iter().map(|p| p.level).collect::<Vec<_>>();
        assert!(now.len() == 2 && was.iter().zip(&now).all(|(a, b)| (a - b).abs() < 1e-3), "{was:?} → {now:?}");
    }

    #[test]
    fn a_level_below_the_ridge_leaves_water_on_both_sides() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[7.0, 10.0]]);
        dig(&mut d, Dig::Pit, 4.0, 6.0, &[[15.0, 10.0]]);
        dig(&mut d, Dig::Pit, 2.0, 2.5, &[[7.0, 10.0], [15.0, 10.0]]);
        let k = d.pour([7.0, 10.0], 0, false, 0.95).unwrap();
        assert!(d.pools.len() == 1 && d.pools[0].covers([15.0, 10.0]));
        let k = d.set_level(k, 0.3).unwrap();
        assert!(d.pools.len() == 2 && d.pool_at([15.0, 10.0]).is_some() && d.pools[k].covers([7.0, 10.0]));
        assert!((d.pools[0].level - d.pools[1].level).abs() < 1e-3);
        // Подняли одну выше перемычки — она забирает и вторую, и уровень тот, что просили.
        let k = d.set_level(k, 0.95).unwrap();
        assert!(d.pools.len() == 1 && (d.pools[k].part() - 0.95).abs() < 0.01, "{}", d.pools[k].part());
    }

    #[test]
    fn another_liquid_stands_exactly_where_the_old_one_did() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 5.0, 6.0, &[[8.0, 8.0], [12.0, 9.0]]);
        let k = d.pour([8.0, 8.0], 0, false, 0.6).unwrap();
        let was = d.pools[k].clone();
        let k = d.pour([11.0, 9.0], 4, true, was.part()).unwrap();
        assert!(d.pools.len() == 1 && d.pools[k].material == 4 && d.pools[k].own);
        assert!((d.pools[k].level - was.level).abs() < 1e-3 && (d.pools[k].area() - was.area()).abs() < 0.1);
    }

    #[test]
    fn indoors_the_ground_does_not_wave_and_water_knows_it() {
        let mut m = crate::map::Map::new(32, 20);
        let grass = m.material_index(Material { name: "Трава".into(), paint: crate::map::Paint::Texture("builtin:grass_green".into()), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap();
        m.paint_rect(crate::map::Layer::Floor, (0, 0), (31, 19), Some(grass));
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 5.0, 3.0, &[[8.0, 8.0], [12.0, 9.0]]);
        let area = |d: &Dents, m: &Map, wave: f32| {
            let mut d = d.clone();
            d.look.wave = wave;
            d.lay_on(m);
            d.pour([8.0, 8.0], 0, false, 0.8).map_or(0.0, |k| d.pools[k].area())
        };
        let (flat, wavy) = (area(&d, &m, 0.0), area(&d, &m, 1.0));
        assert!((flat - wavy).abs() > 0.5, "на лугу волны меняют берег: {flat} и {wavy}");
        m.paint_rect(crate::map::Layer::Rooms, (0, 0), (31, 19), Some(grass));
        assert!((area(&d, &m, 1.0) - flat).abs() < 1e-3, "в доме волн нет: {flat} и {}", area(&d, &m, 1.0));
    }

    #[test]
    fn a_broken_file_and_too_many_ponds_are_harmless() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 5.0, &[[8.0, 8.0]]);
        d.pour([8.0, 8.0], 0, false, 0.8).unwrap();
        let good = d.pools[0].clone();
        d.pools.extend([Pool { level: 1e9, ..good.clone() }, Pool { low: f32::NAN, ..good.clone() }]);
        d.tidy();
        assert_eq!(d.pools, [good.clone()]);
        d.pools = vec![good; 400];
        d.tidy();
        assert_eq!(d.pools.len(), MOST);
        dig(&mut d, Dig::Pit, 3.0, 5.0, &[[20.0, 8.0]]);
        d.pools = (0..MOST).map(|_| Pool { shore: d.rough.blank_like(), at: [1.0, 1.0], ..d.pools[0].clone() }).collect();
        assert_eq!(d.pour([20.0, 8.0], 0, false, 0.8), None, "место кончилось");
    }

    #[test]
    #[ignore = "замер"]
    fn a_huge_map_does_not_slow_a_stroke() {
        let mut d = Dents::for_cells(1000, 1000, Look::default(), String::new());
        dig(&mut d, Dig::Pit, 8.0, 6.0, &[[500.0, 500.0], [510.0, 500.0]]);
        d.pour([500.0, 500.0], 0, false, 0.8).unwrap();
        let t = std::time::Instant::now();
        dig(&mut d, Dig::Hump, 2.0, 3.0, &[[505.0, 500.0]]);
        println!("мазок у пруда на карте 1000×1000: {:?}", t.elapsed());
        d.pools.clear();
        let t = std::time::Instant::now();
        dig(&mut d, Dig::Hump, 2.0, 3.0, &[[505.0, 500.5]]);
        println!("он же без воды: {:?}", t.elapsed());
        let mut d = Dents::for_cells(64, 64, Look::default(), String::new());
        dig(&mut d, Dig::Pit, 12.0, 6.0, &[[16.0, 16.0], [44.0, 16.0], [44.0, 26.0], [16.0, 26.0], [16.0, 36.0], [44.0, 36.0]]);
        let k = d.pour([16.0, 16.0], 0, false, 0.8).unwrap();
        let t = std::time::Instant::now();
        let k = d.set_level(k, 0.5).unwrap();
        println!("ползунок у озера на {} клеток: {:?}", d.pools[k].area(), t.elapsed());
    }

    #[test]
    fn lowering_the_rim_lets_water_down_to_it() {
        let mut d = fresh();
        dig(&mut d, Dig::Hump, 9.0, 8.0, &[[11.0, 9.0], [14.0, 9.0], [14.0, 11.0], [11.0, 11.0]]);
        dig(&mut d, Dig::Pit, 3.0, 6.0, &[[12.0, 10.0]]);
        d.pour([12.0, 10.0], 0, false, 1.0).unwrap();
        let level = d.pools[0].level;
        // Прокопали край холма.
        dig(&mut d, Dig::Pit, 1.4, 6.5, &[[12.0, 10.0], [21.0, 10.0]]);
        assert!(d.pools.iter().all(|p| p.level < level - 0.2), "ушла до пролома: {:?} после {level}", d.pools.iter().map(|p| p.level).collect::<Vec<_>>());
        assert!(!d.pools.iter().any(|p| p.covers([25.0, 10.0])), "по лугу не разлилась");
    }

    #[test]
    fn the_shore_is_a_distance_and_survives_the_file_and_the_crop() {
        let mut d = fresh();
        d.look.rag = 0.0;
        dig(&mut d, Dig::Pit, 8.0, 6.0, &[[12.0, 10.0]]);
        d.pour([12.0, 10.0], 0, false, 0.5).unwrap();
        let p = &d.pools[0];
        let at = |x: f32| shore_of(p.shore.get((x * PER as f32) as isize, 10 * PER as isize));
        // От середины вправо расстояние падает клетка за клеткой, у берега проходит через ноль.
        let edge = (0..200).map(|k| 12.0 + k as f32 * 0.05).find(|&x| at(x) < 0.0).unwrap();
        for off in [0.5, 1.0, 1.5] {
            assert!((at(edge - off) - off).abs() < 0.25 && (at(edge + off) + off).abs() < 0.25, "{off}: {} и {}", at(edge - off), at(edge + off));
        }
        let mut m = crate::map::Map::new(32, 20);
        m.dents = Some(d.clone());
        let back = crate::map::Map::from_json(&m.to_json()).unwrap().dents.unwrap();
        assert_eq!(back, d);
        let cut = m.crop(6, 4, 14, 12).dents.unwrap();
        assert!(cut.pools[0].covers([6.0, 6.0]) && (cut.pools[0].level - d.pools[0].level).abs() < 1e-3);
    }

    #[test]
    fn heights_are_the_ones_the_picture_shows() {
        // Дно ровной ямы — её глубина, луг — ноль, бугор — выше, волны — у всей земли.
        let mut d = fresh();
        d.look = Look { rag: 0.0, lip: 0.0, wave: 0.0, ..d.look };
        dig(&mut d, Dig::Pit, 5.0, 5.0, &[[8.0, 10.0]]);
        dig(&mut d, Dig::Hump, 5.0, 5.0, &[[20.0, 10.0]]);
        let at = |d: &Dents, p: [f32; 2]| {
            let mut l = Land::new(d);
            let k = l.point(p).unwrap();
            l.at(k)
        };
        assert!((at(&d, [8.0, 10.0]) + 1.0).abs() < 0.02 && at(&d, [20.0, 10.0]) > 0.9 && at(&d, [14.0, 3.0]) == 0.0);
        d.look.wave = 1.0;
        assert!(at(&d, [14.0, 3.0]).abs() > 0.0);
    }

    #[test]
    fn a_big_lake_is_not_lifted_by_a_puddle() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 7.0, 9.5, &[[8.0, 8.0], [14.0, 8.0], [14.0, 12.0], [8.0, 12.0]]);
        dig(&mut d, Dig::Pit, 2.6, 9.0, &[[26.0, 10.0]]);
        d.pour([10.0, 10.0], 0, false, 0.3).unwrap();
        d.pour([26.0, 10.0], 0, false, 0.95).unwrap();
        let (lake, puddle) = (d.pools[0].clone(), d.pools[1].clone());
        assert!(lake.area() > 8.0 * puddle.area(), "{} и {}", lake.area(), puddle.area());
        dig(&mut d, Dig::Pit, 1.6, 9.5, &[[14.0, 10.0], [26.0, 10.0]]);
        assert_eq!(d.pools.len(), 1);
        let up = (d.pools[0].level - lake.level) / (puddle.level - lake.level);
        assert!((0.0..0.3).contains(&up), "озеро поднялось на {up} разницы");
    }

    #[test]
    fn the_slider_at_zero_leaves_the_smallest_puddle() {
        for size in [0.5, 0.6, 0.8, 1.2] {
            let mut d = fresh();
            dig(&mut d, Dig::Pit, size, 3.0, &[[8.0, 8.0]]);
            let k = d.pour([8.0, 8.0], 0, false, 0.8).unwrap_or_else(|| panic!("{size}: не налилось"));
            let was = d.pools[k].level;
            let k = d.set_level(k, 0.0).unwrap_or_else(|| panic!("{size}: ползунок у нуля ничего не сделал"));
            assert!(d.pools[k].level < was, "{size}: {} после {was}", d.pools[k].level);
            d.pools.clear();
            assert!(d.pour([8.0, 8.0], 0, false, 0.0).is_some(), "{size}: пустая яма — тоже яма");
        }
    }

    #[test]
    fn a_change_that_moves_no_ground_moves_no_water() {
        // Мелкая яма соединена с глубокой, налито из мелкой.
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 4.0, 3.0, &[[7.0, 10.0]]);
        dig(&mut d, Dig::Pit, 4.0, 9.5, &[[16.0, 10.0]]);
        dig(&mut d, Dig::Pit, 1.6, 1.4, &[[7.0, 10.0], [16.0, 10.0]]);
        for part in [0.35, 1.0] {
            d.pools.clear();
            d.pour([7.0, 10.0], 0, false, part).unwrap();
            let was = d.pools.clone();
            d.tune(&d.look.clone(), &Look { shade: 0.1, ..d.look });
            assert_eq!(d.pools.len(), was.len());
            for (a, b) in was.iter().zip(&d.pools) {
                assert!((a.level - b.level).abs() < 1e-4 && (a.part() - b.part()).abs() < 1e-3 && a.at == b.at, "{part}: уровень {} → {}, доля {} → {}, {:?} → {:?}", a.level, b.level, a.part(), b.part(), a.at, b.at);
            }
        }
    }

    #[test]
    fn deepening_a_full_lake_leaves_its_surface() {
        let mut d = fresh();
        dig(&mut d, Dig::Pit, 6.0, 4.0, &[[8.0, 10.0], [16.0, 10.0]]);
        d.pour([8.0, 10.0], 0, false, 1.0).unwrap();
        let was = d.pools[0].clone();
        dig(&mut d, Dig::Pit, 3.0, 5.0, &[[14.0, 10.0]]);
        let now = &d.pools[0];
        assert!(d.pools.len() == 1 && (now.level - was.level).abs() < 1e-4 && now.low < was.low - 0.5, "{} → {}, дно {} → {}", was.level, now.level, was.low, now.low);
    }

    #[test]
    fn a_map_cut_out_of_a_lake_is_still_a_lake() {
        let mut m = Map::new(32, 20);
        let mut d = Dents::for_cells(32, 20, Look::default(), String::new());
        dig(&mut d, Dig::Pit, 9.0, 6.0, &[[8.0, 8.0], [18.0, 8.0], [18.0, 12.0], [8.0, 12.0]]);
        d.pour([12.0, 10.0], 0, false, 0.6).unwrap();
        m.dents = Some(d);
        let d = m.dents.as_ref().unwrap();
        let cut = m.crop_all(10, 7, 6, 6).dents.unwrap();
        assert!(cut.pools.len() == 1 && cut.pools[0].area() > 35.5, "{:?}", cut.pools.iter().map(|p| (p.level, p.area())).collect::<Vec<_>>());
        assert!((cut.pools[0].level - d.pools[0].level).abs() < 0.12, "{} → {}", d.pools[0].level, cut.pools[0].level);
        // Выкопанную целиком карту тоже можно налить.
        let mut all = Dents::for_cells(8, 8, Look::default(), String::new());
        dig(&mut all, Dig::Pit, 5.0, 5.0, &[[0.0, 1.0], [8.0, 1.0], [8.0, 4.0], [0.0, 4.0], [0.0, 7.0], [8.0, 7.0]]);
        let k = all.pour([4.0, 4.0], 0, false, 0.8).expect("яма во всю карту");
        assert!(all.pools[k].area() > 60.0 && all.pools[k].level < 0.0);
    }

    #[test]
    fn layers_side_by_side_do_not_dig_past_the_limit() {
        for look in [Look { slope: 0.2, rag: 0.0, lip: 0.0, wave: 0.0, ..Look::default() }, Look { rag: 0.0, lip: 0.0, wave: 0.0, ..Look::default() }] {
            let mut d = Dents::for_cells(20, 14, look, String::new());
            for x in [8.0, 9.0, 10.0] {
                dig(&mut d, Dig::Pit, 3.0, 10.0, &[[x, 6.0]]);
            }
            let mut l = Land::new(&d);
            let low = (0..l.w * l.h).map(|k| l.at(k)).fold(0.0, f32::min);
            assert!(low > -crate::dents::LIMIT - 0.06, "склон {}: дно на {} фт", look.slope, low * FT);
        }
    }

    #[test]
    fn a_puddle_covers_its_own_bottom() {
        for (n, look) in crate::dents::PRESETS.iter().enumerate() {
            for k in 0..60 {
                let mut d = Dents::for_cells(16, 16, look.1, String::new());
                let p = [6.0 + (k % 8) as f32 * 0.37, 6.0 + (k / 8) as f32 * 0.41];
                dig(&mut d, Dig::Pit, 1.0 + (k % 5) as f32 * 0.5, 4.0, &[p]);
                let Some(i) = d.pour(p, 0, false, 0.8) else { continue };
                for part in [0.05, 0.02, 0.0] {
                    d.set_level(i, part);
                    assert!(d.pools.iter().all(|p| p.covers(p.at)), "вид {n}, яма {k}, уровень {part}: лужа не накрывает своё дно");
                }
            }
        }
    }

    #[test]
    fn a_district_and_a_wider_map_keep_the_water() {
        let mut m = Map::new(32, 20);
        let mut d = Dents::for_cells(32, 20, Look::default(), String::new());
        dig(&mut d, Dig::Pit, 9.0, 6.0, &[[8.0, 8.0], [18.0, 8.0], [18.0, 12.0], [8.0, 12.0]]);
        dig(&mut d, Dig::Pit, 3.0, 4.0, &[[28.0, 4.0]]);
        d.lay_on(&m);
        d.pour([12.0, 10.0], 0, false, 0.6).unwrap();
        d.pour([28.0, 4.0], 0, false, 0.05).unwrap();
        m.dents = Some(d);
        let all = m.dents.as_ref().unwrap();
        // Район внутри озера — вода вся.
        let inner = m.crop(10, 7, 6, 6).dents.unwrap();
        assert!(inner.pools.len() == 1 && (inner.pools[0].level - all.pools[0].level).abs() < 1e-3 && inner.pools[0].area() > 35.5, "{:?}", inner.pools.iter().map(|p| (p.level, p.area())).collect::<Vec<_>>());
        // Район с берегом: берег тот же, что на картинке целой карты.
        let part = m.crop(3, 2, 14, 9).dents.unwrap();
        const K: u32 = (PER / RES) as u32;
        let whole = all.pools[0].shore.cropped(14 * K, 9 * K, 3 * K, 2 * K);
        let mut far = 0;
        for y in 0..9 * PER as isize {
            for x in 0..14 * PER as isize {
                far = far.max((whole.get(x, y) as i32 - part.pools[0].shore.get(x, y) as i32).abs());
            }
        }
        assert_eq!(far, 0, "берег района ушёл на {} кл.", far as f32 / PER_CELL);
        // Карта шире: лужи все на месте и налиты так же.
        for grow in [(3, 0, 0, 0), (1, 5, 2, 2), (0, 0, 4, 4)] {
            let mut wide = m.clone();
            wide.dents.as_mut().unwrap().look.wave = 0.6;
            wide.settle_pools();
            let was = wide.dents.clone().unwrap().pools;
            wide.grow(grow.0, grow.1, grow.2, grow.3);
            let now = wide.dents.unwrap().pools;
            // Озеро и лужа в своей яме; осколки озера за гребнями волн могут и слиться с ним.
            for right in [false, true] {
                let pick = |all: &[Pool], x: f32| all.iter().filter(|p| (p.at[0] > x) == right).max_by(|a, b| a.area().total_cmp(&b.area())).cloned();
                let (a, b) = (pick(&was, 26.0).unwrap(), pick(&now, 26.0 + grow.0 as f32).unwrap_or_else(|| panic!("{grow:?}: высохла")));
                let deep = |p: &Pool| p.level - p.low;
                assert!((deep(&a) - deep(&b)).abs() < 0.03, "{grow:?}: глубина {} → {}", deep(&a), deep(&b));
            }
        }
    }
}
