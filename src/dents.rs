//! Мелкий рельеф: ямы, кочки, колеи и неровная земля — до двух клеток (10 футов) вниз и вверх.
//!
//! Это не ярусы ([`crate::relief`]): там земля поднимается ступенями по 5 футов, с обрывами и
//! стенами. Здесь поверхность остаётся одной, а меняется сама земля: просел грунт, вытоптана
//! трава, на дне сырость и камешки. На ходьбу и обзор в Foundry мелкий рельеф не влияет.
//!
//! Кисть кладёт гладкое поле — насколько сильно и насколько глубоко — в маски мелкой сетки
//! ([`PER`] точек на клетку). Рваный край, голую землю, свет и тени из этого поля считает
//! видеокарта ([`crate::dents_gl`]), поэтому вид ([`Look`]) меняется ползунком и у готового: у
//! этажа он общий, а мазок с другим видом помечает свои точки ([`Dents::whose`]).
//!
//! Мазок «слоями» прибавляет к тому, что есть. Ляг он в то же поле, ступень внутри ямы
//! размылась бы: сила там уже полная. Поэтому на занятом месте у него своё поле ([`Layer`]),
//! а высота земли — сумма всех.

use crate::map::{Map, Material, Segment};
use crate::mask::{self, Mask};
use serde::{Deserialize, Serialize};

/// Точек поля на клетку: самая мелкая ямка (0,3 клетки) — пять точек.
pub const PER: usize = 16;
/// Во сколько раз сетка поля мельче сетки масок пола.
pub const FINE: usize = PER / mask::RES;
/// Футов в клетке.
pub const FT: f32 = 5.0;
/// Пределы кисти: размер — клетки, глубина — футы.
pub const SIZE: std::ops::RangeInclusive<f32> = 0.3..=5.0;
pub const DEPTH: std::ops::RangeInclusive<f32> = 0.3..=10.0;
/// Ниже и выше этого (клетки) земля не уходит, сколько слоёв ни клади.
pub const LIMIT: f32 = 2.0;
/// Сколько слоёв ложится поверх основы в одном месте; дальше мазки вливаются в готовые.
pub const LAYERS: usize = 8;
/// Насколько стена уходит в землю, клетки (2 фута). Яма мельче её не подмывает, под глубокой —
/// пустота: на картинке она темнеет, в 3D сквозь неё видно.
pub const FOOTING: f32 = 0.4;
/// Ямы и кочки, что в среднем по клетке мельче этого (клетки), в 3D не выдавливаются: их
/// видно в картинке пола.
pub const RISE_3D: f32 = 0.05;

/// Вид мелкого рельефа, доли 0–1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Склоны: 0 — крутые, 1 — пологие.
    pub slope: f32,
    /// Рваный край.
    pub rag: f32,
    /// Голая земля.
    pub bare: f32,
    /// Камешки на дне.
    pub stones: f32,
    /// Валик выброшенной земли по краю ямы.
    pub lip: f32,
    /// Неровность всей земли — и там, где кисти не было.
    pub wave: f32,
    /// Сила теней.
    pub shade: f32,
}

impl Default for Look {
    /// «Обычный», но без общей неровности: первая ямка не должна менять всю карту.
    fn default() -> Self {
        Self { wave: 0.0, ..PRESETS[0].1 }
    }
}

const fn look(slope: f32, rag: f32, bare: f32, stones: f32, lip: f32, wave: f32, shade: f32) -> Look {
    Look { slope, rag, bare, stones, lip, wave, shade }
}

/// Готовые виды.
pub const PRESETS: [(&str, Look); 5] = [
    ("Обычный", look(0.74, 0.55, 0.42, 0.3, 0.0, 0.3, 0.5)),
    ("Мягкий луг", look(0.85, 0.5, 0.12, 0.1, 0.0, 0.45, 0.45)),
    ("Промоины", look(0.55, 0.8, 0.55, 0.45, 0.0, 0.35, 0.55)),
    ("Свежая яма", look(0.2, 0.4, 0.85, 0.35, 0.35, 0.15, 0.6)),
    ("Едва заметно", look(0.95, 0.45, 0.0, 0.0, 0.0, 0.3, 0.28)),
];

impl Look {
    /// Все доли — в пределах 0–1: файл или команда могли прислать что угодно.
    pub fn clamped(self) -> Self {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        Self { slope: c(self.slope), rag: c(self.rag), bare: c(self.bare), stones: c(self.stones), lip: c(self.lip), wave: c(self.wave), shade: c(self.shade) }
    }

    /// Тот же вид ям, без оглядки на общую неровность.
    pub fn same_pits(&self, o: &Look) -> bool {
        [(self.slope, o.slope), (self.rag, o.rag), (self.bare, o.bare), (self.stones, o.stones), (self.lip, o.lip), (self.shade, o.shade)].iter().all(|(a, b)| (a - b).abs() < 0.006)
    }

    /// Этот вид с переменой `was` → `now`: что не трогали, остаётся своим.
    pub fn tuned(&self, was: &Look, now: &Look) -> Self {
        let f = |own: f32, was: f32, now: f32| if was == now { own } else { now };
        Self {
            slope: f(self.slope, was.slope, now.slope),
            rag: f(self.rag, was.rag, now.rag),
            bare: f(self.bare, was.bare, now.bare),
            stones: f(self.stones, was.stones, now.stones),
            lip: f(self.lip, was.lip, now.lip),
            wave: f(self.wave, was.wave, now.wave),
            shade: f(self.shade, was.shade, now.shade),
        }
    }
}

/// Вид мазка, не такой, как у всего этажа, и голая земля в нём (пусто — под пол карты).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub look: Look,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub soil: String,
}

impl Style {
    /// Неровность всей земли — дело этажа, а не мазка.
    pub fn new(look: Look, soil: String) -> Self {
        Self { look: Look { wave: 0.0, ..look.clamped() }, soil }
    }
}

/// Что делает кисть мелкого рельефа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dig {
    Pit,
    Hump,
    Ruts,
    Rough,
    Level,
}

impl Dig {
    pub const ALL: [Dig; 5] = [Dig::Pit, Dig::Hump, Dig::Ruts, Dig::Rough, Dig::Level];

    pub fn label(self) -> &'static str {
        match self {
            Dig::Pit => "Яма",
            Dig::Hump => "Кочка",
            Dig::Ruts => "Колеи",
            Dig::Rough => "Неровность",
            Dig::Level => "Разровнять",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Dig::Pit => "Яма или выбоина. Alt — кочка",
            Dig::Hump => "Кочка или бугор. Alt — яма",
            Dig::Ruts => "Две колеи по ходу мазка. Alt — разровнять",
            Dig::Rough => "Мелкие вмятины без одной большой ямы. Alt — разровнять",
            Dig::Level => "Убирает ямы, кочки, колеи и неровность",
        }
    }

    /// Ложится ли слоями: колеи и неровность — нет.
    pub fn stacks(self) -> bool {
        matches!(self, Dig::Pit | Dig::Hump)
    }

    /// Пределы глубины или силы, футы.
    pub fn depths(self) -> std::ops::RangeInclusive<f32> {
        if self.stacks() { DEPTH } else { *DEPTH.start()..=FT }
    }

    /// Что делает кисть с зажатой Alt.
    pub fn alt(self) -> Self {
        match self {
            Dig::Pit => Dig::Hump,
            Dig::Hump => Dig::Pit,
            _ => Dig::Level,
        }
    }
}

/// Кисть мелкого рельефа: размер — поперечник ямы или расстояние между колеями, клетки;
/// глубина или высота — футы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub dig: Dig,
    pub size: f32,
    pub depth: f32,
    /// Слоями: мазок прибавляет глубину к той, что есть. Иначе доводит до своей и не дальше.
    pub add: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self { dig: Dig::Pit, size: 1.6, depth: 1.5, add: true }
    }
}

/// Поле одного слоя: гладкие сила и глубина, край из них делает видеокарта.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Сила: 0 — земля нетронута, 255 — самое дно ямы или верх кочки.
    pub power: Mask,
    /// Высота дна или верха со знаком, 127-е доли клетки (байт — как `i8`).
    pub depth: Mask,
    /// Что не влезло в клетку: добавка к `depth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<Mask>,
}

impl Layer {
    fn blank(like: &Mask) -> Self {
        Self { power: like.blank_like(), depth: like.blank_like(), more: None }
    }

    /// Высота дна или верха в клетках.
    #[inline]
    pub fn cells(&self, i: isize, j: isize) -> f32 {
        cells_of(self.depth.get(i, j)) + self.more.as_ref().map_or(0.0, |m| cells_of(m.get(i, j)))
    }

    /// Насколько слой поднимает (или опускает) землю в точке, клетки.
    #[inline]
    pub fn lift(&self, i: isize, j: isize) -> f32 {
        match self.power.get(i, j) {
            0 => 0.0,
            p => self.cells(i, j) * ease(p as f32 / 255.0),
        }
    }

    fn set(&mut self, i: usize, j: usize, power: u8, cells: f32) {
        self.power.set(i, j, power);
        let main = byte_of(cells);
        self.depth.set(i, j, main);
        let rest = byte_of(cells - cells_of(main));
        if rest != 0 && self.more.is_none() {
            self.more = Some(self.depth.blank_like());
        }
        if let Some(m) = &mut self.more {
            m.set(i, j, rest);
        }
    }

    /// То, что было в точке до мазка, стёртое мазком силы `v`.
    fn set_faded(&mut self, was: &Layer, i: usize, j: usize, v: f32) {
        let (ii, jj) = (i as isize, j as isize);
        let power = faded(was.power.get(ii, jj), v);
        self.set(i, j, power, if power == 0 { 0.0 } else { was.cells(ii, jj) });
    }

    fn masks(&self) -> impl Iterator<Item = &Mask> {
        [&self.power, &self.depth].into_iter().chain(&self.more)
    }

    fn compact(&mut self) {
        self.power.compact();
        self.depth.compact();
        self.more.iter_mut().for_each(Mask::compact);
        self.more.take_if(|m| m.is_empty());
    }

    fn resized(&self, f: &impl Fn(&Mask) -> Mask) -> Self {
        Self { power: f(&self.power), depth: f(&self.depth), more: self.more.as_ref().map(f) }
    }
}

/// Мелкий рельеф этажа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dents {
    #[serde(flatten)]
    pub base: Layer,
    /// Слои поверх основы: мазки, лёгшие на уже тронутое. Высота земли — сумма, порядок слоёв
    /// ничего не значит.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub over: Vec<Layer>,
    /// Неровность: мелкие вмятины.
    pub rough: Mask,
    /// Вытоптано: земля голая и без глубины.
    pub worn: Mask,
    /// Вид этажа: общая неровность и все мазки, у которых нет своего.
    #[serde(default)]
    pub look: Look,
    /// Картинка голой земли; пусто — подбирается под пол карты.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub soil: String,
    /// Виды мазков, не таких, как у этажа.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<Style>,
    /// Чей вид у тронутой точки: 0 — этажа, `n` — `styles[n - 1]`. Нет маски — у всего вид этажа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whose: Option<Mask>,
    /// Что налито в ямы.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<crate::pools::Pool>,
    /// Пол, на котором всё это лежит, — для уровня воды (см. [`Dents::lay_on`]); в файл не идёт.
    #[serde(skip)]
    pub under: crate::pools::Under,
}

/// Байт маски глубины — в клетки.
#[inline]
pub fn cells_of(v: u8) -> f32 {
    v as i8 as f32 / 127.0
}

#[inline]
fn byte_of(cells: f32) -> u8 {
    ((cells.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8
}

pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Что остаётся от силы под мазком силы `v`: внутри круга под курсором — ничего.
fn faded(m: u8, v: f32) -> u8 {
    (m as f32 * (1.0 - (v * 2.0).min(1.0))).floor() as u8
}

/// С этой силы (из 255) слой заметен, и земля под ним — его вида.
const OWN: u8 = 48;
/// Мазок мельче этого (клетки) — крохи у самого предела: слоя ради них не заводится.
const CRUMB: f32 = 0.05;
/// Насколько могут разойтись силы двух мазков, чтобы считаться одним и тем же.
const ALIKE: u8 = 10;

/// Неровность очертаний мазка: шум по карте, один и тот же, сколько ни води по месту.
/// Склонный (градиентный): у простого по значениям мелкие ямки выходили квадратными.
#[derive(Default)]
struct Wob {
    at: Option<(i32, i32)>,
    pull: [[f32; 2]; 4],
}

impl Wob {
    fn pull(i: i32, j: i32) -> [f32; 2] {
        let mut v = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
        v ^= v >> 15;
        v = v.wrapping_mul(0x2C1B_3C6D);
        v ^= v >> 12;
        v = v.wrapping_mul(0x297A_2D39);
        v ^= v >> 15;
        let a = ((v & 0xFFFF) as f32 / 32767.5 - 1.0) * std::f32::consts::PI;
        [a.cos(), a.sin()]
    }

    fn at(&mut self, u: f32, v: f32) -> f32 {
        // Решётка повёрнута: её оси не совпадают с осями карты.
        let (x, y) = (u * 0.82 - v * 0.57 + 3.7, u * 0.57 + v * 0.82 + 8.1);
        let (fi, fj) = (x.floor(), y.floor());
        let (i, j) = (fi as i32, fj as i32);
        if self.at != Some((i, j)) {
            self.at = Some((i, j));
            self.pull = [Self::pull(i, j), Self::pull(i + 1, j), Self::pull(i, j + 1), Self::pull(i + 1, j + 1)];
        }
        let (p, q) = (x - fi, y - fj);
        let (a, b) = (ease(p), ease(q));
        let d = |k: usize, x: f32, y: f32| self.pull[k][0] * x + self.pull[k][1] * y;
        1.7 * ((d(0, p, q) * (1.0 - a) + d(1, p - 1.0, q) * a) * (1.0 - b) + (d(2, p, q - 1.0) * (1.0 - a) + d(3, p - 1.0, q - 1.0) * a) * b)
    }
}

/// Что оставляет один след: глубина со знаком (клетки), неровность, вытоптанность, стирание.
#[derive(Clone, Copy)]
enum Mark {
    Dig { depth: f32, worn: bool },
    Rough(f32),
    Level,
}

/// След: поперечник в клетках, что он оставляет и чей у него вид ([`Dents::whose`]).
#[derive(Clone, Copy)]
struct Trace {
    size: f32,
    mark: Mark,
    whose: u8,
    /// В который слой ложится ([`Dents::layer`]) и прибавляет ли к тому, что есть.
    layer: usize,
    add: bool,
}

/// Какие слои уже заняты там, где прошёл мазок.
type Busy = [bool; LAYERS + 1];

impl Dents {
    pub fn for_cells(w: u32, h: u32, look: Look, soil: String) -> Self {
        let m = || Mask::new(w as usize * PER, h as usize * PER);
        Self { base: Layer { power: m(), depth: m(), more: None }, over: Vec::new(), rough: m(), worn: m(), look, soil, styles: Vec::new(), whose: None, pools: Vec::new(), under: Default::default() }
    }

    pub fn fits(&self, w: u32, h: u32) -> bool {
        self.over.len() <= LAYERS && self.masks().map(|(_, m)| m).chain(self.pools.iter().map(|p| &p.shore)).all(|m| m.w == w as usize * PER && m.h == h as usize * PER)
    }

    /// Все маски, каждая со своим номером: номер не меняется, когда прибавляется другая.
    pub fn masks(&self) -> impl Iterator<Item = (usize, &Mask)> {
        let own = [(0, &self.rough), (1, &self.worn)].into_iter().chain(self.whose.iter().map(|m| (2, m)));
        own.chain(self.layers().enumerate().flat_map(|(k, l)| l.masks().enumerate().map(move |(n, m)| (4 + k * 4 + n, m))))
    }

    /// Основа и слои поверх неё.
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        std::iter::once(&self.base).chain(&self.over)
    }

    /// Слой по номеру: 0 — основа.
    fn layer(&self, k: usize) -> &Layer {
        if k == 0 { &self.base } else { &self.over[k - 1] }
    }

    fn layer_mut(&mut self, k: usize) -> &mut Layer {
        if k == 0 { &mut self.base } else { &mut self.over[k - 1] }
    }

    /// Бывает ли перепад больше прежних пяти футов: тени длиннее, высоте нужен запас.
    pub fn tall(&self) -> bool {
        !self.over.is_empty() || self.base.more.is_some()
    }

    /// Высота земли в точке поля, клетки: без рваного края и волн.
    #[inline]
    pub fn lift(&self, i: isize, j: isize) -> f32 {
        self.layers().map(|l| l.lift(i, j)).sum()
    }

    /// То же в точке карты.
    pub fn lift_at(&self, p: [f32; 2]) -> f32 {
        let [i, j] = p.map(|v| (v * PER as f32).floor() as isize);
        self.lift(i, j)
    }

    /// Могут ли в прямоугольнике карты быть ямы или кочки: по кускам масок, с запасом.
    pub fn touched(&self, r: crate::grid::Rect) -> bool {
        let (w, h) = (self.base.power.w, self.base.power.h);
        let span = |lo: f32, hi: f32, n: usize| {
            let at = |v: f32| ((v * PER as f32).max(0.0) as usize).min(n.saturating_sub(1)) / mask::CHUNK;
            at(lo)..=at(hi)
        };
        span(r[1], r[3], h).any(|cy| span(r[0], r[2], w).any(|cx| self.layers().any(|l| l.power.uniform_at(cx * mask::CHUNK, cy * mask::CHUNK) != Some(0))))
    }

    /// Какие из стен (отрезок и половина толщины) стоят на дне. Стена висит над ямой, пока ей
    /// есть на чём держаться: хоть одним концом, своим или соседней стены, она на земле. Дом,
    /// что весь в широкой яме, держаться не на чем — он стоит в ней.
    pub fn sunken(&self, walls: &[(Segment, f32)]) -> Vec<bool> {
        let deep = |&((a, b), _): &(Segment, f32)| {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 0.2).ceil().max(1.0) as usize;
            (0..=n).map(|k| k as f32 / n as f32).all(|t| self.lift_at([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]) < -FOOTING)
        };
        let mut sunk: Vec<bool> = walls.iter().map(deep).collect();
        if !sunk.contains(&true) {
            return sunk;
        }
        let boxes: Vec<crate::grid::Rect> = walls.iter().map(|&((a, b), half)| crate::grid::grow(crate::grid::bounds(&[a, b]), half + 0.01)).collect();
        let grid = crate::grid::Grid::new(&boxes, 4.0);
        let mut held: Vec<usize> = (0..walls.len()).filter(|&i| !sunk[i]).collect();
        while let Some(i) = held.pop() {
            for j in grid.near(boxes[i]).into_iter().map(|j| j as usize) {
                if sunk[j] && crate::map::walls_meet(walls[i], walls[j]) {
                    sunk[j] = false;
                    held.push(j);
                }
            }
        }
        sunk
    }

    /// Куски стен над ямами глубже [`FOOTING`]: под ними пусто. Стена — отрезок и половина её
    /// толщины. Кусок берётся с запасом: у края пустота сходит на нет сама, по глубине.
    pub fn undermined(&self, walls: impl IntoIterator<Item = (Segment, f32)>) -> Vec<(Segment, f32)> {
        const PIECE: f32 = 0.4;
        let mut out = Vec::new();
        for ((a, b), half) in walls {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len < 1e-3 || half <= 0.0 {
                continue;
            }
            let n = (len / PIECE).ceil() as usize;
            let at = |t: f32, side: f32| [a[0] + dx * t - dy / len * side, a[1] + dy * t + dx / len * side];
            let deep: Vec<bool> = (0..=2 * n).map(|k| [-half, 0.0, half].iter().any(|&o| self.lift_at(at(k as f32 / (2 * n) as f32, o)) < -FOOTING)).collect();
            let near = |k: usize| deep[(2 * k).saturating_sub(2)..=(2 * k + 4).min(2 * n)].contains(&true);
            let mut from = None;
            for k in 0..=n {
                match (from, k < n && near(k)) {
                    (None, true) => from = Some(k),
                    (Some(f), false) => {
                        out.push(((at(f as f32 / n as f32, 0.0), at(k as f32 / n as f32, 0.0)), half));
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Кистью ничего не тронуто.
    pub fn untouched(&self) -> bool {
        self.layers().all(|l| l.power.is_empty()) && self.rough.is_empty() && self.worn.is_empty()
    }

    /// Рельефа нет: ни мазков, ни общей неровности.
    pub fn is_empty(&self) -> bool {
        self.look.wave <= 0.0 && self.untouched()
    }

    pub fn compact(&mut self) {
        self.base.compact();
        self.over.iter_mut().for_each(Layer::compact);
        self.over.retain(|l| !l.power.is_empty());
        [&mut self.rough, &mut self.worn].into_iter().chain(&mut self.whose).for_each(Mask::compact);
    }

    /// Насколько точка тронута, чем бы ни было.
    #[inline]
    pub fn touch(&self, i: isize, j: isize) -> u8 {
        let power = self.layers().map(|l| l.power.get(i, j)).max().unwrap_or(0);
        power.max(self.rough.get(i, j)).max(self.worn.get(i, j))
    }

    /// Номер вида для нового мазка: 0 — вид этажа. Готового это не меняет.
    fn style(&mut self, s: &Style) -> u8 {
        if *s == Style::new(self.look, self.soil.clone()) {
            return 0;
        }
        if let Some(k) = self.styles.iter().position(|o| o == s) {
            return k as u8 + 1;
        }
        if self.styles.len() >= u8::MAX as usize {
            self.tidy();
        }
        if self.styles.len() >= u8::MAX as usize {
            // Больше 255 разных видов на этаже: берётся самый похожий.
            let far = |o: &Look| [(o.slope, s.look.slope), (o.rag, s.look.rag), (o.bare, s.look.bare), (o.stones, s.look.stones), (o.lip, s.look.lip), (o.shade, s.look.shade)].iter().map(|(a, b)| (a - b).abs()).sum::<f32>();
            return (0..self.styles.len()).min_by(|&a, &b| far(&self.styles[a].look).total_cmp(&far(&self.styles[b].look))).map_or(0, |k| k as u8 + 1);
        }
        self.styles.push(s.clone());
        self.styles.len() as u8
    }

    /// Перемена ползунком у всего, что есть: где мазки различались в другом, различие остаётся.
    pub fn tune(&mut self, was: &Look, now: &Look) {
        self.look = self.look.tuned(was, now);
        for s in &mut self.styles {
            s.look = Look { wave: 0.0, ..s.look.tuned(was, now) };
        }
        self.refill(None);
    }

    /// Один вид у всего; земля в ямах у каждого своя.
    pub fn dress(&mut self, look: Look) {
        self.look = look;
        self.styles.iter_mut().for_each(|s| s.look = Look { wave: 0.0, ..look });
        self.tidy();
        self.refill(None);
    }

    /// Одна голая земля во всех ямах.
    pub fn soil_all(&mut self, soil: &str) {
        self.soil = soil.to_owned();
        self.styles.iter_mut().for_each(|s| s.soil = soil.to_owned());
        self.tidy();
    }

    /// Убрать виды, которых на карте не осталось, и слить одинаковые; числа вида — в пределы:
    /// чужой файл бывает и с запредельными, а бесконечность в него уже не записать.
    pub fn tidy(&mut self) {
        self.look = self.look.clamped();
        self.pools.retain(|p| [p.level, p.low, p.brim].iter().all(|v| v.abs() < 2.0 * LIMIT) && p.at.iter().all(|v| v.is_finite()));
        self.pools.truncate(crate::pools::MOST);
        self.styles.iter_mut().for_each(|s| s.look = s.look.clamped());
        let Some(whose) = &self.whose else { return self.styles.clear() };
        let mut used = [false; 256];
        whose.for_each_nonzero(|i, j, k| used[k as usize] |= self.touch(i as isize, j as isize) > 0);
        let base = Style::new(self.look, self.soil.clone());
        let mut to = [0u8; 256];
        let mut left: Vec<Style> = Vec::new();
        for (k, s) in self.styles.iter().enumerate().take(255).filter(|(k, s)| used[k + 1] && **s != base) {
            to[k + 1] = 1 + left.iter().position(|o| o == s).unwrap_or_else(|| {
                left.push(s.clone());
                left.len() - 1
            }) as u8;
        }
        if left.is_empty() {
            (self.styles, self.whose) = (left, None);
            return;
        }
        let mut fresh: Vec<(usize, usize, u8)> = Vec::new();
        whose.for_each_nonzero(|i, j, k| {
            let n = if self.touch(i as isize, j as isize) > 0 { to[k as usize] } else { 0 };
            if n != k {
                fresh.push((i, j, n));
            }
        });
        self.styles = left;
        if let Some(m) = &mut self.whose {
            fresh.into_iter().for_each(|(i, j, k)| m.set(i, j, k));
            m.compact();
        }
    }

    pub fn bytes(&self) -> usize {
        self.masks().map(|(_, m)| m).chain(self.pools.iter().map(|p| &p.shore)).map(|m| m.bytes()).sum()
    }

    fn resized(&self, f: impl Fn(&Mask) -> Mask) -> Self {
        Self {
            base: self.base.resized(&f),
            over: self.over.iter().map(|l| l.resized(&f)).filter(|l| !l.power.is_empty()).collect(),
            rough: f(&self.rough),
            worn: f(&self.worn),
            look: self.look,
            soil: self.soil.clone(),
            styles: self.styles.clone(),
            whose: self.whose.as_ref().map(&f),
            pools: self.pools.iter().map(|p| crate::pools::Pool { shore: f(&p.shore), ..p.clone() }).collect(),
            under: Default::default(),
        }
    }

    /// Тот же рельеф на карте шире (как [`Mask::padded`]).
    pub fn padded(&self, w: u32, h: u32, dx: u32, dy: u32) -> Self {
        let k = FINE as u32;
        let mut out = self.resized(|m| m.padded(w * k, h * k, dx * k, dy * k));
        out.pools.iter_mut().for_each(|p| p.at = [p.at[0] + dx as f32, p.at[1] + dy as f32]);
        out
    }

    /// Кусок рельефа от клетки `x0, y0` (как [`Mask::cropped`]).
    pub fn cropped(&self, w: u32, h: u32, x0: u32, y0: u32) -> Self {
        let k = FINE as u32;
        let mut out = self.resized(|m| m.cropped(w * k, h * k, x0 * k, y0 * k));
        out.pools.iter_mut().for_each(|p| p.at = [p.at[0] - x0 as f32, p.at[1] - y0 as f32]);
        // От лужи за краем куска остался разве что сырой берег.
        out.pools.retain(|p| p.area() > 0.0);
        out
    }

    /// След вдоль отрезка. Сила точки — по расстоянию до следа, от того, что было до мазка
    /// (`base`), и по самой большой силе за мазок (`peak`): сколько ни води по месту и как
    /// быстро ни веди, выходит одно и то же. Слои, на которые след наступил, отмечает в `busy`.
    fn track(&mut self, base: &Dents, peak: &mut Mask, busy: &mut Busy, a: [f32; 2], b: [f32; 2], trace: Trace) {
        let Trace { size, mark, whose, layer, add } = trace;
        let per = PER as f32;
        // Поле тает плавно, и глазу край ямы — там, где сила половинная: на этом радиусе.
        let r = (size / 2.0 / 0.575).max(2.0 / per);
        let turn = if matches!(mark, Mark::Dig { worn: true, .. }) { 0.12 } else { 0.34 };
        let f = 1.0 / (size * 0.55).max(0.3);
        let reach = r * 1.5;
        let span = |lo: f32, hi: f32, n: usize| {
            let at = |v: f32| (v * per).floor().clamp(0.0, n as f32) as usize;
            at(lo - reach)..at(hi + reach + 1.0 / per)
        };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let (mut big, mut small) = (Wob::default(), Wob::default());
        for j in span(a[1].min(b[1]), a[1].max(b[1]), self.rough.h) {
            let y = (j as f32 + 0.5) / per;
            for i in span(a[0].min(b[0]), a[0].max(b[0]), self.rough.w) {
                let x = (i as f32 + 0.5) / per;
                let t = if len2 > 1e-9 { (((x - a[0]) * dx + (y - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let q = (x - a[0] - dx * t).hypot(y - a[1] - dy * t) / r;
                if q >= 1.5 {
                    continue;
                }
                let q = q * (1.0 + turn * (big.at(x * f, y * f) + 0.55 * small.at(y * f * 2.1 + 9.0, 4.0 - x * f * 2.1)));
                if q >= 1.0 {
                    continue;
                }
                let v = 1.0 - ease((q - 0.15) / 0.85);
                let top = (v * 255.0).round() as u8;
                let (ii, jj) = (i as isize, j as isize);
                if top <= peak.get(ii, jj) {
                    continue;
                }
                peak.set(i, j, top);
                // Где мазки легли друг на друга, вид — у того, кто сильнее.
                let new = match mark {
                    Mark::Dig { .. } => top,
                    Mark::Rough(k) => (v * k.clamp(0.0, 1.0) * 255.0).round() as u8,
                    Mark::Level => 0,
                };
                if let Some(m) = self.whose.as_mut().filter(|_| new > 0 && (new >= base.touch(ii, jj) || add && new >= OWN)) {
                    m.set(i, j, whose);
                }
                match mark {
                    Mark::Dig { depth, .. } if add => {
                        for (l, busy) in base.layers().zip(busy.iter_mut()) {
                            *busy |= l.power.get(ii, jj) > 0;
                        }
                        let (power, cells) = base.stacked(layer, i, j, top, depth);
                        self.layer_mut(layer).set(i, j, power, cells);
                    }
                    // Колесо продавливает ту землю, по которой катится: дно ямы и макушку бугра тоже.
                    // Второй проезд по готовой колее её не углубляет.
                    Mark::Dig { depth, worn: true } => {
                        let e = |p: u8| ease(p as f32 / 255.0);
                        let (old, was) = (base.base.power.get(ii, jj), base.worn.get(ii, jj));
                        let ground = base.base.cells(ii, jj) * e(old);
                        let mut more = depth * (e(top.max(was)) - e(was));
                        if ground <= 0.0 {
                            more = more.min(depth * e(top) - ground);
                        }
                        let now = base.lift(ii, jj);
                        let to = ground + (now + more).clamp(-LIMIT, LIMIT) - now;
                        let power = top.max(old);
                        self.base.set(i, j, power, (to / e(power).max(1e-6)).clamp(-LIMIT, LIMIT));
                        self.worn.set(i, j, top.max(was));
                    }
                    Mark::Dig { depth, .. } => {
                        // Глубина задана точно: все слои под мазком сходят, и сходят вровень —
                        // иначе между краем мазка и прежней землёй встало бы кольцо.
                        let e = |p: u8| ease(p as f32 / 255.0);
                        let most = base.layers().map(|l| l.power.get(ii, jj)).max().unwrap_or(0) as f32 / 255.0;
                        let part = v / v.max(most).max(1e-4);
                        let old = base.base.power.get(ii, jj);
                        let power = top.max(old);
                        let left = base.base.cells(ii, jj) * (1.0 - part) * if old == 0 { 0.0 } else { e(old) / e(power) };
                        self.base.set(i, j, power, left + depth * part);
                        for (l, was) in self.over.iter_mut().zip(&base.over) {
                            let (power, cells) = (was.power.get(ii, jj), was.cells(ii, jj) * (1.0 - part));
                            if power > 0 {
                                let gone = part >= 1.0 || cells.abs() < 0.004;
                                l.set(i, j, if gone { 0 } else { power }, if gone { 0.0 } else { cells });
                            }
                        }
                    }
                    Mark::Rough(_) => self.rough.set(i, j, new.max(base.rough.get(ii, jj))),
                    Mark::Level => {
                        self.base.set_faded(&base.base, i, j, v);
                        for (l, was) in self.over.iter_mut().zip(&base.over) {
                            if was.power.get(ii, jj) > 0 {
                                l.set_faded(was, i, j, v);
                            }
                        }
                        self.rough.set(i, j, faded(base.rough.get(ii, jj), v));
                        self.worn.set(i, j, faded(base.worn.get(ii, jj), v));
                    }
                }
            }
        }
    }

    /// Сила и высота слоя `layer`, если на эту землю ляжет мазок силы `top`: прибавка — не
    /// дальше предела.
    fn stacked(&self, layer: usize, i: usize, j: usize, top: u8, depth: f32) -> (u8, f32) {
        let (ii, jj) = (i as isize, j as isize);
        let now = self.lift(ii, jj);
        let more = (now + depth).clamp(-LIMIT, LIMIT) - now;
        // Места в чистом слое не нашлось — глубина вливается в ту, что там есть.
        let (old, from) = self.layers().nth(layer).map_or((0, 0.0), |l| (l.power.get(ii, jj), l.cells(ii, jj)));
        let power = top.max(old);
        let e = |p: u8| ease(p as f32 / 255.0);
        let cells = if old == 0 { more } else { (from * e(old) + more * e(top)) / e(power).max(1e-6) };
        (power, cells.clamp(-LIMIT, LIMIT))
    }

    /// Мазок целиком, как его провела бы рука, — для команд MCP. `own` — свой вид мазка; без
    /// него мазок такой, как весь этаж.
    pub fn draw(&mut self, brush: Brush, own: Option<&Style>, points: &[[f32; 2]]) {
        let Some((&first, rest)) = points.split_first() else { return };
        let mut s = Stroke::begin(self, brush, own, first);
        for &p in rest {
            s.to(self, p);
        }
        s.end(self);
    }

    /// Высота земли в клетках в точке карты — для 3D: без мелких зазубрин, которые рисует
    /// шейдер. Мелочь в счёт не идёт: берётся среднее по клетке.
    pub fn height(&self, p: [f32; 2]) -> f32 {
        const N: isize = 4;
        let step = PER as f32 / N as f32;
        let mut sum = 0.0;
        for dj in 0..N {
            for di in 0..N {
                let at = |v: f32, k: isize| (v * PER as f32 + (k as f32 - (N - 1) as f32 / 2.0) * step).floor() as isize;
                let (i, j) = (at(p[0], di), at(p[1], dj));
                sum += self.lift(i.clamp(0, self.rough.w as isize - 1), j.clamp(0, self.rough.h as isize - 1));
            }
        }
        sum / (N * N) as f32
    }
}

/// Мазок от нажатия до отпускания.
pub struct Stroke {
    base: Dents,
    peak: Mask,
    brush: Brush,
    whose: u8,
    points: Vec<[f32; 2]>,
    /// Слоями: в который слой ложится мазок и на какие уже наступил. `Some` у `into` — чистого
    /// слоя не нашлось, и мазок вливается в этот.
    layer: usize,
    busy: Busy,
    into: Option<usize>,
}

impl Stroke {
    pub fn begin(d: &mut Dents, brush: Brush, own: Option<&Style>, p: [f32; 2]) -> Self {
        let whose = own.filter(|_| brush.dig != Dig::Level).map_or(0, |s| d.style(s));
        if whose > 0 && d.whose.is_none() {
            d.whose = Some(d.rough.blank_like());
        }
        let deep = brush.dig.depths();
        let brush = Brush { size: brush.size.clamp(*SIZE.start(), *SIZE.end()), depth: brush.depth.clamp(*deep.start(), *deep.end()), add: brush.add && brush.dig.stacks(), ..brush };
        let mut s = Self { base: d.clone(), peak: d.rough.blank_like(), brush, whose, points: vec![p], layer: 0, busy: [false; LAYERS + 1], into: None };
        // Колее нужен ход: из одной точки её нет.
        if brush.dig != Dig::Ruts {
            s.mark(d, p, p);
        }
        s
    }

    fn mark(&mut self, d: &mut Dents, a: [f32; 2], b: [f32; 2]) {
        self.trace(d, a, b);
        // Наступил на занятое — мазок целиком переходит в слой, где под ним чисто: порезанный
        // между слоями, он показал бы шов. Чистого не осталось — вливается в самый похожий.
        if self.brush.add && self.into.is_none() && self.busy[self.layer] {
            let to = self.busy.iter().position(|b| !b).unwrap_or_else(|| {
                let k = self.nearest_layer();
                self.into = Some(k);
                k
            });
            self.shift(d, to);
        }
    }

    /// Перенести мазок в слой `k`; прежнему вернуть то, что было до мазка.
    fn shift(&mut self, d: &mut Dents, k: usize) {
        while d.over.len() < k {
            d.over.push(Layer::blank(&d.rough));
        }
        *d.layer_mut(self.layer) = self.base.layers().nth(self.layer).cloned().unwrap_or_else(|| Layer::blank(&d.rough));
        self.layer = k;
        let depth = self.brush.depth / FT * if self.brush.dig == Dig::Pit { -1.0 } else { 1.0 };
        let (base, to) = (&self.base, d.layer_mut(k));
        self.peak.for_each_nonzero(|i, j, top| {
            let (power, cells) = base.stacked(k, i, j, top, depth);
            to.set(i, j, power, cells);
        });
    }

    fn trace(&mut self, d: &mut Dents, a: [f32; 2], b: [f32; 2]) {
        let depth = self.brush.depth / FT;
        let mark = match self.brush.dig {
            Dig::Pit => Mark::Dig { depth: -depth, worn: false },
            Dig::Hump => Mark::Dig { depth, worn: false },
            Dig::Rough => Mark::Rough(depth),
            Dig::Level => Mark::Level,
            Dig::Ruts => return self.ruts(d, &[a, b]),
        };
        while d.over.len() < self.layer {
            d.over.push(Layer::blank(&d.rough));
        }
        d.track(&self.base, &mut self.peak, &mut self.busy, a, b, Trace { size: self.brush.size, mark, whose: self.whose, layer: self.layer, add: self.brush.add });
    }

    /// Слой, чьи очертания под мазком ближе всего к нему: влить в него — потерять меньше всего.
    fn nearest_layer(&self) -> usize {
        let mut far = [0u64; LAYERS + 1];
        self.peak.for_each_nonzero(|i, j, v| {
            for (l, far) in self.base.layers().zip(&mut far) {
                *far += l.power.get(i as isize, j as isize).abs_diff(v) as u64;
            }
        });
        (0..=self.base.over.len()).min_by_key(|&k| far[k]).unwrap_or(0)
    }

    /// Две колеи по сторонам от хода: повозка держит ширину, колесо — ширину следа.
    fn ruts(&mut self, d: &mut Dents, line: &[[f32; 2]]) {
        let (wheel, half) = ((self.brush.size * 0.36).max(0.26), self.brush.size * 0.5);
        let mark = Mark::Dig { depth: -self.brush.depth / FT * 0.5, worn: true };
        for side in [-half, half] {
            let at: Vec<[f32; 2]> = (0..line.len())
                .map(|k| {
                    let n = crate::relief::normal_at(line, k, false);
                    [line[k][0] + n[0] * side, line[k][1] + n[1] * side]
                })
                .collect();
            for (w, k) in at.windows(2).zip(taper(line, d)) {
                d.track(&self.base, &mut self.peak, &mut self.busy, w[0], w[1], Trace { size: wheel * k, mark, whose: self.whose, layer: 0, add: false });
            }
        }
    }

    /// Тот ли это рельеф, по которому начат мазок: размер и слой мазка на месте.
    pub fn fits(&self, d: &Dents) -> bool {
        self.peak.w == d.rough.w && self.peak.h == d.rough.h && self.layer <= d.over.len()
    }

    /// Довести мазок до точки.
    pub fn to(&mut self, d: &mut Dents, p: [f32; 2]) {
        let last = self.points[self.points.len() - 1];
        let gap = if self.brush.dig == Dig::Ruts { 0.12 } else { 0.03 };
        if (p[0] - last[0]).hypot(p[1] - last[1]) < gap {
            return;
        }
        self.points.push(p);
        self.mark(d, last, p);
    }

    /// Кнопку отпустили. Колеи — заново по сглаженному ходу: у дрожащей руки след рвётся.
    /// Ответ — поменялась ли земля: у предела и на готовой глубине мазок впустую.
    pub fn end(mut self, d: &mut Dents) -> bool {
        if self.brush.dig == Dig::Ruts && self.points.len() > 1 {
            *d = self.base.clone();
            self.peak = d.rough.blank_like();
            let line = steady(std::mem::take(&mut self.points));
            self.ruts(d, &line);
        }
        if self.brush.add {
            self.settle(d);
        }
        // Свой вид мазка заведён в начале, до первой точки: он тоже ещё не правка.
        for d in [&mut *d, &mut self.base] {
            d.compact();
            d.tidy();
        }
        let changed = *d != self.base;
        if changed {
            d.refill(Some(&self.peak));
        }
        changed
    }

    /// Мазок слоями лёг. Упёрся в предел — земля прежняя. Повторил готовый слой точка в точку
    /// (щёлкали, не сдвигая мышь) — это тот же слой, только глубже: места он не занимает.
    fn settle(&self, d: &mut Dents) {
        let mut marked: Vec<(usize, usize, u8)> = Vec::new();
        self.peak.for_each_nonzero(|i, j, v| marked.push((i, j, v)));
        let at = |&(i, j, _): &(usize, usize, u8)| (i as isize, j as isize);
        if self.into.is_some() {
            return;
        }
        if marked.iter().all(|p| d.layer(self.layer).lift(at(p).0, at(p).1).abs() < CRUMB) {
            *d = self.base.clone();
            return;
        }
        let same = |l: &Layer| {
            marked.iter().all(|p| {
                let (i, j) = at(p);
                let edge = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().all(|(x, y)| self.peak.get(i + x, j + y) > 0 || l.power.get(i + x, j + y) <= ALIKE);
                edge && l.power.get(i, j).abs_diff(p.2) <= ALIKE
            })
        };
        // Предел — у высоты земли, а слой глубже предела не бывает: щёлкая сквозь бугор, на дне
        // мазка в одном слое его не удержать — тогда у мазка остаётся свой.
        let top = marked.iter().map(|p| p.2).max().unwrap_or(0);
        let both = |k: usize| marked.iter().map(|p| d.layer(k).cells(at(p).0, at(p).1) + d.layer(self.layer).cells(at(p).0, at(p).1)).collect::<Vec<f32>>();
        let holds = |k: usize| both(k).iter().zip(&marked).all(|(c, p)| p.2 < top.saturating_sub(5) || c.abs() < LIMIT + CRUMB);
        let Some(k) = (0..=self.base.over.len()).find(|&k| self.busy[k] && same(self.base.layer(k)) && holds(k)) else { return };
        let both: Vec<f32> = both(k).into_iter().map(|c| c.clamp(-LIMIT, LIMIT)).collect();
        // Кочка ровно по яме засыпает её начисто.
        let gone = both.iter().all(|c| c.abs() < 0.01);
        for (&(i, j, _), &cells) in marked.iter().zip(&both) {
            let power = d.layer(k).power.get(i as isize, j as isize);
            d.layer_mut(self.layer).set(i, j, 0, 0.0);
            if gone { d.layer_mut(k).set(i, j, 0, 0.0) } else { d.layer_mut(k).set(i, j, power, cells) }
        }
    }
}

/// Доля ширины колеи на каждом звене хода: к концам след сходит на нет, а не обрывается
/// ступенькой. У края карты колея уходит дальше — там полная ширина.
fn taper(line: &[[f32; 2]], d: &Dents) -> Vec<f32> {
    const RUN: f32 = 1.4;
    let long: Vec<f32> = line.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).collect();
    let all: f32 = long.iter().sum();
    let (w, h) = (d.rough.w as f32 / PER as f32, d.rough.h as f32 / PER as f32);
    let leaves = |p: [f32; 2]| p[0] < 0.7 || p[1] < 0.7 || p[0] > w - 0.7 || p[1] > h - 0.7;
    // Пока мазок ведут, звено одно: сужать его нечем.
    let (from, to) = (long.len() < 3 || leaves(line[0]), long.len() < 3 || leaves(line[line.len() - 1]));
    let mut at = 0.0;
    long.iter()
        .map(|l| {
            let mid = at + l / 2.0;
            at += l;
            let near = (if from { f32::MAX } else { mid }).min(if to { f32::MAX } else { all - mid });
            0.3 + 0.7 * ease(near / RUN.min(all / 3.0).max(1e-3))
        })
        .collect()
}

/// Ход без дрожи руки, ровными короткими звеньями.
fn steady(p: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut p = crate::map::smooth_line(&p);
    for _ in 0..6 {
        let old = p.clone();
        for i in 1..old.len().saturating_sub(1) {
            p[i] = [0, 1].map(|k| (old[i - 1][k] + 2.0 * old[i][k] + old[i + 1][k]) / 4.0);
        }
    }
    p
}

/// Какая земля: от этого зависит, что под ней, как темнеет сырое дно и идёт ли край по рисунку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grass,
    Dirt,
    Stone,
    Snow,
    Sand,
}

/// Вид земли у материала и насколько к нему относится «неровность всей земли»; `None` — вода,
/// лава и топь: рельефа на них нет.
pub fn kind(m: &Material) -> Option<(Kind, f32)> {
    if m.live().effect().is_some() {
        return None;
    }
    Some(match m.surface() {
        Some('n') => (Kind::Snow, 1.0),
        Some('a') => (Kind::Sand, 1.0),
        Some('d' | 'm') => (Kind::Dirt, 1.0),
        Some('g') => (Kind::Stone, 1.0),
        // Мостовая волнуется слабее луга, а доски и железо ровные.
        Some('s') => (Kind::Stone, 0.6),
        Some('o' | 'k' | 'e') => (Kind::Stone, 0.0),
        Some('w') => return None,
        _ => (Kind::Grass, 1.0),
    })
}

/// Земля под рельефом по сетке масок пола: где он вообще бывает и какая она.
pub struct Ground {
    pub w: usize,
    pub h: usize,
    /// По четыре байта на точку: есть земля; есть земля под открытым небом — для общей
    /// неровности (в домах её нет); закрашена ли точка целиком — у пустоты рисунок земли не
    /// в счёт; доля воды и лавы, положенных кистью.
    pub land: Vec<u8>,
    /// Доли земли, камня, снега и песка; остальное — трава.
    pub kinds: Vec<u8>,
}

/// Отпечаток всего, от чего зависит, какая земля под рельефом: пол, комнаты, дороги.
pub fn ground_print(m: &Map) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (m.width, m.height, m.rooms.stamp()).hash(&mut h);
    for c in m.terrain.iter().chain(&m.room_floor) {
        (c.material, c.mask.stamp()).hash(&mut h);
    }
    // Точек у дорог города сотни тысяч, а отпечаток нужен каждый кадр: их — простым перемножением.
    let mut roads = m.paths.len() as u64;
    let mut add = |v: u64| roads = (roads.rotate_left(23) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for p in &m.paths {
        add((p.material as u64) << 32 | p.width.to_bits() as u64);
        add(p.points.len() as u64);
        p.points.iter().for_each(|p| add((p[0].to_bits() as u64) << 32 | p[1].to_bits() as u64));
    }
    roads.hash(&mut h);
    for x in &m.materials {
        x.name.hash(&mut h);
        (x.live as u8).hash(&mut h);
        if let crate::map::Paint::Texture(k) = &x.paint {
            k.hash(&mut h);
        }
    }
    h.finish()
}

/// Видно ли рельеф в точке карты: на воде, лаве и пустоте его нет.
pub fn on_ground(map: &Map, p: [f32; 2]) -> bool {
    let inside = p[0] >= 0.0 && p[1] >= 0.0 && p[0] < map.width as f32 && p[1] < map.height as f32;
    inside && ground(map, p.map(|v| (v * crate::mask::RES as f32) as usize), [1, 1], 1).land[0] > 127
}

/// Земля куска карты: `w × h` точек от точки `x0, y0` сетки масок, каждая `step`-я.
pub fn ground(map: &Map, [x0, y0]: [usize; 2], [w, h]: [usize; 2], step: usize) -> Ground {
    let kinds: Vec<Option<(Kind, f32)>> = map.materials.iter().map(kind).collect();
    let of = |m: usize| kinds.get(m).copied().flatten();
    // Доли точки: по видам земли, под открытым небом и «не земля».
    let mut parts = vec![[0f32; 7]; w * h];
    let slot = |k: Kind| match k {
        Kind::Grass => 0,
        Kind::Dirt => 1,
        Kind::Stone => 2,
        Kind::Snow => 3,
        Kind::Sand => 4,
    };
    let (mw, mh) = (map.rooms.w as isize, map.rooms.h as isize);
    for y in 0..h {
        for x in 0..w {
            // За краем карты земля продолжается: у рамки не должно быть ложного склона.
            let i = ((x0 + x * step + step / 2) as isize).min(mw - 1);
            let j = ((y0 + y * step + step / 2) as isize).min(mh - 1);
            let part = &mut parts[y * w + x];
            let inside = map.rooms.get(i, j) as f32 / 255.0;
            let mut lay = |coats: &[crate::map::Coat], share: f32, open: bool| -> f32 {
                let mut rest = 1.0f32;
                for c in coats.iter().rev() {
                    let v = (c.mask.get(i, j) as f32 / 255.0).min(rest);
                    if v <= 0.0 {
                        continue;
                    }
                    rest -= v;
                    match of(c.material as usize) {
                        Some((k, wave)) => {
                            part[slot(k)] += v * share;
                            if open {
                                part[5] += v * share * wave;
                            }
                        }
                        None => part[6] += v * share,
                    }
                }
                1.0 - rest
            };
            let roofed = if inside > 0.0 { lay(&map.room_floor, inside, false) * inside } else { 0.0 };
            if roofed < 1.0 {
                lay(&map.terrain, 1.0 - roofed, true);
            }
        }
    }
    // Дороги и реки — поверх пола.
    let res = mask::RES as f32;
    for p in &map.paths {
        let what = of(p.material);
        let hw = p.width / 2.0;
        // Далёкая дорога: гладкую линию по ней и строить незачем. Дальше длины отрезка между
        // точками линия от них не уходит.
        let long = p.points.windows(2).map(|s| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1])).fold(0.0, f32::max) + hw + 0.5;
        let span = |a: usize, o: usize, n: usize| {
            let (lo, hi) = p.points.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[a]), h.max(p[a])));
            lo - long < (o + n * step) as f32 / res && hi + long > o as f32 / res
        };
        if !span(0, x0, w) || !span(1, y0, h) {
            continue;
        }
        for s in p.curve().windows(2) {
            let cl = |v: f32, o: usize, n: usize| (((v * res - o as f32) / step as f32).floor().max(0.0) as usize).min(n);
            let (lo, hi) = ([s[0][0].min(s[1][0]) - hw - 0.3, s[0][1].min(s[1][1]) - hw - 0.3], [s[0][0].max(s[1][0]) + hw + 0.3, s[0][1].max(s[1][1]) + hw + 0.3]);
            for y in cl(lo[1], y0, h)..cl(hi[1] + step as f32 / res, y0, h) {
                for x in cl(lo[0], x0, w)..cl(hi[0] + step as f32 / res, x0, w) {
                    let at = mask::sample_pos((x0 + x * step + step / 2) as isize, (y0 + y * step + step / 2) as isize);
                    let cover = ((hw - crate::map::segment_distance(at, s[0], s[1])) * res + 0.5).clamp(0.0, 1.0);
                    if cover <= 0.0 {
                        continue;
                    }
                    let part = &mut parts[y * w + x];
                    // Соседние звенья одной дороги перекрываются: доля дороги не складывается.
                    let (to, open) = match what {
                        Some((k, wave)) => (slot(k), wave),
                        None => (6, 0.0),
                    };
                    let k = ((cover - part[to]) / (1.0 - part[to]).max(1e-3)).clamp(0.0, 1.0);
                    for (n, v) in part.iter_mut().enumerate() {
                        let goal = if n == to { 1.0 } else if n == 5 { open * *v } else { 0.0 };
                        *v += (goal - *v) * k;
                    }
                }
            }
        }
    }
    let (mut land, mut shares) = (vec![0u8; w * h * 4], vec![0u8; w * h * 4]);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for (k, p) in parts.iter().enumerate() {
        let all: f32 = p[..5].iter().sum();
        // Вода поверх берега гасит рельеф целиком, а мягкий край пола — нет.
        land[k * 4] = byte((all * 2.0).min(1.0) - p[6]);
        land[k * 4 + 1] = byte(p[5]);
        land[k * 4 + 2] = byte(all + p[6]);
        land[k * 4 + 3] = byte(p[6]);
        for n in 0..4 {
            shares[k * 4 + n] = byte(p[n + 1] / all.max(1e-3));
        }
    }
    Ground { w, h, land, kinds: shares }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pit(size: f32) -> Brush {
        Brush { dig: Dig::Pit, size, depth: 2.0, add: false }
    }

    /// Вид и земля в точке карты.
    fn style_at(d: &Dents, x: f32, y: f32) -> Style {
        let k = d.whose.as_ref().map_or(0, |m| m.get((x * PER as f32) as isize, (y * PER as f32) as isize));
        if k == 0 { Style::new(d.look, d.soil.clone()) } else { d.styles[k as usize - 1].clone() }
    }

    #[test]
    fn a_road_counts_the_same_in_a_spot_as_on_the_whole_map() {
        // Дороги, до которых от места далеко, не считаются вовсе — и это не должно быть видно.
        let mut m = Map::new(24, 24);
        let stone = m.materials.iter().position(|x| matches!(&x.paint, crate::map::Paint::Texture(t) if t.contains("cobble"))).unwrap_or(1);
        for (k, points) in [vec![[2.0, 2.0], [20.0, 3.0], [21.0, 20.0]], vec![[1.0, 22.0], [2.0, 6.0], [3.0, 22.0], [23.0, 21.0]], vec![[12.0, 0.0], [12.0, 24.0]]].into_iter().enumerate() {
            m.paths.push(crate::map::Path { points, width: 0.6 + k as f32, ..crate::map::Path::template(stone) });
        }
        let (w, h) = (m.rooms.w, m.rooms.h);
        let all = ground(&m, [0, 0], [w, h], 1);
        for y in (0..h).step_by(3) {
            for x in 0..w {
                assert_eq!(ground(&m, [x, y], [1, 1], 1).land[..], all.land[(y * w + x) * 4..][..4], "точка {x}, {y}");
            }
        }
        let was = ground_print(&m);
        m.paths[1].points[2][0] += 0.01;
        assert_ne!(was, ground_print(&m), "дорогу подвинули");
    }

    #[test]
    fn only_a_deep_pit_leaves_a_wall_hanging() {
        let wall = |x0: f32, x1: f32| (([x0, 5.0], [x1, 5.0]), 0.25);
        let mut d = Dents::for_cells(40, 10, Look::default(), String::new());
        d.draw(Brush { depth: 5.0, ..pit(3.0) }, None, &[[10.0, 5.0]]);
        d.draw(Brush { depth: 1.5, ..pit(3.0) }, None, &[[25.0, 5.0]]);
        let hung = d.undermined([wall(0.0, 40.0), wall(30.0, 38.0)]);
        assert_eq!(hung.len(), 1, "мелкая яма стену не подмывает: {hung:?}");
        let ((a, b), half) = hung[0];
        assert!(a[0] > 7.5 && a[0] < 9.6 && b[0] > 10.4 && b[0] < 12.5 && half == 0.25, "{a:?} {b:?}");
        // Проём над ямой — не стена, точка вместо стены — тоже.
        assert!(d.undermined([wall(0.0, 7.0), wall(13.0, 40.0), wall(10.0, 10.0)]).is_empty());
        // Засыпали — стена снова на земле.
        d.draw(Brush { dig: Dig::Level, size: 5.0, depth: 1.0, add: false }, None, &[[8.0, 5.0], [12.0, 5.0]]);
        assert!(d.undermined([wall(0.0, 40.0)]).is_empty());
    }

    /// Замер: стены над ямами собираются на каждый кадр мазка — город домов рядом не тормозит.
    #[test]
    #[ignore]
    fn hung_walls_of_a_town_cost() {
        let mut m = Map::new(330, 330);
        for k in 0..3000 {
            let (x, y) = ((k % 55) as f32 * 6.0 + 1.0, (k / 55) as f32 * 6.0 + 1.0);
            let points = vec![[x, y], [x + 4.0, y], [x + 4.0, y + 4.0], [x, y + 4.0]];
            m.walls.push(crate::map::Wall { points, closed: true, bends: Vec::new(), low: false, style: None });
        }
        for whole in [false, true] {
            let mut d = Dents::for_cells(330, 330, Look::default(), String::new());
            let rows: Vec<[f32; 2]> = if whole { (0..66).flat_map(|k| [[2.0, 5.0 * k as f32], [328.0, 5.0 * k as f32]]).collect() } else { vec![[20.0, 21.0], [60.0, 21.0]] };
            d.draw(Brush { depth: 5.0, ..pit(4.0) }, None, &rows);
            m.dents = Some(d);
            let t = std::time::Instant::now();
            let walls = m.walls_by_dents(&[]);
            let near = t.elapsed();
            let d = m.dents.as_ref().unwrap();
            let all: Vec<_> = walls.iter().map(|w| w.0).collect();
            let sunk = d.sunken(&all);
            let hung = d.undermined(all.iter().zip(&sunk).filter(|w| !w.1).map(|w| *w.0));
            println!("ямы на весь город: {whole}: возле ям {} стен за {near:?}, висит кусков {}, всего {:?}", walls.len(), hung.len(), t.elapsed());
        }
    }

    #[test]
    fn a_house_on_the_bottom_of_a_wide_pit_does_not_hang() {
        let mut d = Dents::for_cells(40, 30, Look::default(), String::new());
        // Котлован 16×16 змейкой самой широкой кисти.
        let rows: Vec<[f32; 2]> = (0..7).flat_map(|k| [[6.0, 9.0 + 2.0 * k as f32], [18.0, 9.0 + 2.0 * k as f32]]).collect();
        d.draw(Brush { depth: 6.0, ..pit(5.0) }, None, &rows);
        let ring = |x: f32, y: f32, s: f32| {
            let p = [[x, y], [x + s, y], [x + s, y + s], [x, y + s], [x, y]];
            p.windows(2).map(|w| ((w[0], w[1]), 0.125)).collect::<Vec<(Segment, f32)>>()
        };
        let house = ring(10.0, 13.0, 4.0);
        assert_eq!(d.sunken(&house), [true; 4]);
        // Забор от его угла до берега: теперь всё держится.
        let mut with = house.clone();
        with.push((([14.1, 15.0], [30.0, 15.0]), 0.125));
        assert_eq!(d.sunken(&with), [false; 5]);
        // Дом на краю ямы держится той стеной, что на земле; дом в стороне ни при чём.
        let mut edge = ring(16.0, 13.0, 8.0);
        edge.extend(house);
        assert_eq!(d.sunken(&edge), [false, false, false, false, true, true, true, true]);
        assert!(d.touched([10.0, 10.0, 11.0, 11.0]) && !d.touched([33.0, 1.0, 39.0, 20.0]));
    }

    #[test]
    fn a_stroke_with_a_look_of_its_own_leaves_the_rest_as_it_was() {
        let (base, fresh) = (Look::default(), Style::new(PRESETS[3].1, "builtin:mud".into()));
        let mut d = Dents::for_cells(20, 10, base, String::new());
        d.draw(pit(2.0), None, &[[4.0, 5.0]]);
        assert!(d.whose.is_none() && d.styles.is_empty(), "у обычных карт в файле ничего нового");
        let before = d.clone();
        d.draw(pit(2.0), Some(&fresh), &[[14.0, 5.0]]);
        assert_eq!((d.look, &d.soil), (before.look, &before.soil));
        assert_eq!((style_at(&d, 4.0, 5.0), style_at(&d, 14.0, 5.0)), (Style::new(base, String::new()), fresh.clone()));
        // Такой же вид второй раз места не занимает, а вид этажа своим не считается.
        d.draw(pit(1.0), Some(&fresh), &[[10.0, 2.0]]);
        d.draw(pit(1.0), Some(&Style::new(Look { wave: 0.4, ..base }, String::new())), &[[10.0, 8.0]]);
        assert_eq!(d.styles, [fresh]);
        assert_eq!(style_at(&d, 10.0, 8.0), Style::new(base, String::new()));
    }

    #[test]
    fn where_strokes_overlap_the_stronger_one_gives_the_look() {
        let own = Style::new(PRESETS[3].1, String::new());
        let mut d = Dents::for_cells(20, 10, Look::default(), String::new());
        d.draw(pit(3.0), None, &[[8.0, 5.0]]);
        d.draw(pit(3.0), Some(&own), &[[10.0, 5.0]]);
        assert_eq!(style_at(&d, 10.5, 5.0), own);
        assert_eq!(style_at(&d, 7.5, 5.0).look, Style::new(d.look, String::new()).look, "дно старой ямы осталось своим");
        // Та же яма сверху — вид новый целиком, а ровнять вид не меняет.
        d.draw(pit(3.4), Some(&own), &[[8.0, 5.0]]);
        assert_eq!(style_at(&d, 7.5, 5.0), own);
        for y in [2.0, 5.0, 8.0] {
            d.draw(Brush { dig: Dig::Level, size: 5.0, depth: 1.0, add: false }, Some(&own), &[[2.0, y], [18.0, y]]);
        }
        assert!(d.untouched() && d.styles.is_empty() && d.whose.is_none(), "ровная земля чужих видов не помнит");
    }

    #[test]
    fn a_change_for_everything_reaches_every_look_and_keeps_other_differences() {
        let own = Style::new(PRESETS[3].1, "builtin:mud".into());
        let mut d = Dents::for_cells(20, 10, Look::default(), String::new());
        d.draw(pit(2.0), None, &[[4.0, 5.0]]);
        d.draw(pit(2.0), Some(&own), &[[14.0, 5.0]]);
        let was = d.look;
        d.tune(&was, &Look { bare: 0.9, wave: 0.2, ..was });
        assert_eq!((d.look.bare, d.look.wave, d.look.slope), (0.9, 0.2, was.slope));
        assert_eq!(style_at(&d, 14.0, 5.0).look, Look { bare: 0.9, ..own.look }, "склоны свои, неровность — дело этажа");
        // Готовый вид для всего — один на всех, но земля в ямах у каждого своя.
        d.dress(PRESETS[1].1);
        assert_eq!(style_at(&d, 4.0, 5.0).look, style_at(&d, 14.0, 5.0).look);
        assert_eq!((style_at(&d, 4.0, 5.0).soil.as_str(), style_at(&d, 14.0, 5.0).soil.as_str()), ("", "builtin:mud"));
        d.soil_all("builtin:sand");
        assert!(d.styles.is_empty() && d.whose.is_none() && d.soil == "builtin:sand", "разницы не осталось — и помнить нечего");
    }

    #[test]
    fn looks_of_strokes_survive_the_file_the_crop_and_a_covered_pit() {
        let (a, b) = (Style::new(PRESETS[3].1, String::new()), Style::new(PRESETS[2].1, "builtin:mud".into()));
        let mut m = Map::new(20, 10);
        let mut d = Dents::for_cells(20, 10, Look::default(), String::new());
        d.draw(pit(1.0), Some(&a), &[[14.0, 5.0]]);
        // Первый вид закрыт целиком, номера сдвинулись — у второй ямы того же мазка вид верный.
        for p in [[14.0, 5.0], [6.0, 5.0]] {
            d.draw(pit(3.0), Some(&b), &[p]);
        }
        assert_eq!(d.styles, [b.clone()]);
        m.dents = Some(d);
        assert!(m.used_assets().contains("builtin:mud"));
        let back = Map::from_json(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back.dents, m.dents);
        let cut = m.dents.as_ref().unwrap().cropped(10, 10, 2, 0);
        assert_eq!(style_at(&cut, 4.0, 5.0), b);
        assert!(cut.fits(10, 10));
        // Испорченный номер вида читается как вид этажа.
        let d = m.dents.as_mut().unwrap();
        d.whose.as_mut().unwrap().set(6 * PER, 5 * PER, 77);
        let back = Map::from_json(&serde_json::to_string(&m).unwrap()).unwrap().dents.unwrap();
        assert_eq!(back.whose.unwrap().get(6 * PER as isize, 5 * PER as isize), 0);
    }

    #[test]
    fn more_looks_than_fit_a_byte_take_the_nearest() {
        let mut d = Dents::for_cells(40, 40, Look::default(), String::new());
        for k in 0..300 {
            let s = Style::new(Look { bare: k as f32 / 300.0, ..PRESETS[3].1 }, String::new());
            d.draw(pit(0.3), Some(&s), &[[1.0 + (k % 20) as f32 * 1.9, 1.0 + (k / 20) as f32 * 2.0]]);
        }
        assert_eq!(d.styles.len(), 255);
        let last = style_at(&d, 1.0 + 19.0 * 1.9, 1.0 + 14.0 * 2.0).look.bare;
        assert!((last - 299.0 / 300.0).abs() < 0.16, "{last}");
    }

    fn layer(dig: Dig, size: f32, depth: f32) -> Brush {
        Brush { dig, size, depth, add: true }
    }

    fn ft(d: &Dents, p: [f32; 2]) -> f32 {
        d.lift_at(p) * FT
    }

    #[test]
    fn strokes_in_layers_add_up_to_the_limit_and_a_mound_fills_a_pit() {
        let (mut d, c) = (fresh(), [6.0, 6.0]);
        for (n, deep) in [(1, -1.5), (2, -3.0), (3, -4.5), (4, -6.0), (5, -7.5), (6, -9.0), (7, -10.0)] {
            d.draw(layer(Dig::Pit, 2.0, 1.5), None, &[c]);
            assert!((ft(&d, c) - deep).abs() < 0.06, "мазок {n}: {}", ft(&d, c));
        }
        assert!(d.over.is_empty(), "щелчки в одно место — один слой, только глубже");
        // Дальше предела — ничего, и лишнего слоя не остаётся.
        let full = d.clone();
        d.draw(layer(Dig::Pit, 2.0, 1.5), None, &[c]);
        d.draw(layer(Dig::Pit, 0.6, 5.0), None, &[c]);
        assert_eq!(d, full);
        // И обратно: из предела кочка поднимает сразу, а не «съедает» лишнее.
        d.draw(layer(Dig::Hump, 2.0, 4.0), None, &[c]);
        assert!((ft(&d, c) + 6.0).abs() < 0.06, "{}", ft(&d, c));
        d.draw(layer(Dig::Hump, 2.0, 6.0), None, &[c]);
        assert!(d.untouched() && d.over.is_empty(), "ровно засыпали — земля нетронута");
        for _ in 0..3 {
            d.draw(layer(Dig::Hump, 2.0, 5.0), None, &[c]);
        }
        assert!((ft(&d, c) - 10.0).abs() < 0.06, "вверх тоже до десяти: {}", ft(&d, c));
    }

    #[test]
    fn taps_go_through_a_mound_and_out_of_a_pit_to_the_limit() {
        // Готовая земля, чем щёлкают и до чего доходят: предел — у суммы, а не у одного слоя.
        for (first, up, tap, to) in [(Dig::Hump, 10.0, layer(Dig::Pit, 1.6, 10.0), -10.0f32), (Dig::Hump, 6.0, layer(Dig::Pit, 1.6, 5.0), -10.0), (Dig::Pit, 10.0, layer(Dig::Hump, 1.6, 4.0), 10.0)] {
            let (mut d, c) = (fresh(), [8.0, 6.0]);
            d.draw(layer(first, 5.0, up), None, &[c]);
            let mut last = ft(&d, c);
            for n in 0..8 {
                d.draw(tap, None, &[c]);
                let now = ft(&d, c);
                assert!((now - last) * to >= -0.1 && ((now - last).abs() > 1.0 || (now - to).abs() < 0.1), "щелчок {n}: было {last}, стало {now}");
                last = now;
            }
            assert!((last - to).abs() < 0.1, "{first:?} {up}: {last} вместо {to}");
            assert!(d.over.len() <= 3, "слоёв {}", d.over.len() + 1);
        }
    }

    #[test]
    fn a_stroke_to_a_depth_leaves_no_ring_around_itself() {
        // Земля под мазком — между прежней, заданной и ровной: дальше них не проскакивает.
        let digs = |list: &[(Dig, f32, f32)]| {
            let mut d = fresh();
            list.iter().for_each(|&(dig, size, depth)| d.draw(layer(dig, size, depth), None, &[[8.0, 6.0]]));
            d
        };
        for (d, dig, depth) in [
            (digs(&[(Dig::Pit, 5.0, 10.0), (Dig::Hump, 4.0, 10.0)]), Dig::Pit, 1.5f32),
            (digs(&[(Dig::Hump, 5.0, 5.0), (Dig::Pit, 4.0, 5.0)]), Dig::Hump, 1.0),
            (digs(&[(Dig::Pit, 5.0, 4.0), (Dig::Pit, 3.0, 4.0), (Dig::Hump, 1.6, 6.0)]), Dig::Pit, 3.0),
            (digs(&[(Dig::Hump, 3.0, 8.0), (Dig::Hump, 2.0, 2.0)]), Dig::Pit, 5.0),
        ] {
            let to = if dig == Dig::Pit { -depth } else { depth };
            for size in [1.6, 3.0, 5.0] {
                let mut now = d.clone();
                now.draw(Brush { dig, size, depth, add: false }, None, &[[8.0, 6.0]]);
                for p in (0..200).flat_map(|i| (0..120).map(move |j| [i as f32 * 0.1, j as f32 * 0.1])) {
                    let (was, is) = (ft(&d, p), ft(&now, p));
                    assert!(is > was.min(to).min(0.0) - 0.15 && is < was.max(to).max(0.0) + 0.15, "{dig:?} {depth} размером {size} в {p:?}: было {was}, стало {is}");
                }
            }
        }
    }

    #[test]
    fn a_stroke_knows_the_ground_it_was_begun_on() {
        let mut d = fresh();
        d.draw(layer(Dig::Pit, 2.0, 2.0), None, &[[5.0, 5.0]]);
        let was = d.clone();
        let s = Stroke::begin(&mut d, layer(Dig::Pit, 2.0, 2.0), None, [5.2, 5.0]);
        assert!(s.fits(&d) && !s.fits(&was), "слоя мазка в прежней земле нет");
    }

    #[test]
    fn a_stroke_tells_whether_it_changed_anything() {
        let c = [5.0, 5.0];
        let draw = |d: &mut Dents, b: Brush| Stroke::begin(d, b, None, c).end(d);
        let mut d = fresh();
        assert!(!draw(&mut d, Brush { dig: Dig::Ruts, ..Brush::default() }), "колеи из одной точки");
        assert!(draw(&mut d, layer(Dig::Pit, 2.0, 10.0)));
        assert!(!draw(&mut d, layer(Dig::Pit, 2.0, 2.0)), "глубже предела некуда");
        assert!(!draw(&mut d, Brush { dig: Dig::Pit, size: 1.0, depth: 10.0, add: false }), "и так ровно столько");
        assert!(draw(&mut d, Brush { dig: Dig::Level, size: 3.0, depth: 1.0, add: false }));
    }

    #[test]
    fn a_look_out_of_bounds_in_a_file_is_healed() {
        let mut m = Map::new(20, 12);
        let mut d = fresh();
        d.draw(Brush::default(), Some(&Style::new(PRESETS[3].1, "builtin:mud".into())), &[[4.0, 4.0]]);
        d.look.rag = 0.123;
        d.styles[0].look.bare = 0.456;
        m.dents = Some(d);
        let text = m.to_json().replace("0.123", "1e39").replace("0.456", "-3");
        let d = Map::from_json(&text).unwrap().dents.unwrap();
        assert_eq!((d.look.rag, d.styles[0].look.bare), (0.0, 0.0), "бесконечность — как не заданное");
        m.dents = Some(d);
        assert!(Map::from_json(&m.to_json()).is_ok(), "сохранённая карта открывается");
    }

    #[test]
    fn ruts_press_the_floor_of_a_pit_and_the_top_of_a_mound() {
        let rut = Brush { dig: Dig::Ruts, size: 1.4, depth: 2.0, add: false };
        let line = [[2.0, 6.0], [6.0, 6.0], [12.0, 6.0], [18.0, 6.0]];
        let wheel = [9.0, 6.7];
        let pressed = |digs: &[(Dig, f32)]| {
            let mut d = Dents::for_cells(20, 12, Look::default(), String::new());
            for &(dig, depth) in digs {
                d.draw(Brush { dig, size: 6.0, depth, add: true }, None, &[[8.8, 6.0], [9.2, 6.0]]);
            }
            let was = d.lift_at(wheel);
            d.draw(rut, None, &line);
            let now = d.lift_at(wheel);
            d.draw(rut, None, &line);
            assert!((d.lift_at(wheel) - now).abs() < 0.02, "второй проезд не углубляет: {} и {now}", d.lift_at(wheel));
            now - was
        };
        let flat = pressed(&[]);
        assert!((-0.21..-0.17).contains(&flat), "на ровном — половина ползунка: {flat}");
        for digs in [&[(Dig::Pit, 3.0)][..], &[(Dig::Pit, 3.0), (Dig::Pit, 3.0)], &[(Dig::Hump, 4.0)], &[(Dig::Hump, 2.0), (Dig::Pit, 5.0)]] {
            let p = pressed(digs);
            assert!((p - flat).abs() < 0.03, "{digs:?}: {p}, на ровном {flat}");
        }
        assert!(pressed(&[(Dig::Pit, 10.0)]).abs() < 0.02, "ниже предела не уйти");
    }

    #[test]
    fn a_layer_leaves_the_one_below_as_it_was_and_is_never_cut() {
        let mut d = fresh();
        d.draw(layer(Dig::Pit, 3.0, 2.0), None, &[[6.0, 6.0]]);
        let below = d.base.clone();
        // Начат на чистом месте, въехал на яму: весь мазок — в новом слое, без шва.
        let line = [[13.0, 6.0], [10.0, 6.0], [6.0, 6.0]];
        d.draw(layer(Dig::Pit, 1.2, 1.0), None, &line);
        assert_eq!((d.over.len(), &d.base), (1, &below));
        let mut alone = fresh();
        alone.draw(layer(Dig::Pit, 1.2, 1.0), None, &line);
        assert_eq!(d.over[0].power, alone.base.power, "мазок такой же, как на чистой земле");
        assert!((ft(&d, [6.0, 6.0]) + 3.0).abs() < 0.06 && (ft(&d, [10.0, 6.0]) + 1.0).abs() < 0.06);
        // Рядом, где слои не мешают, новых не заводится.
        d.draw(layer(Dig::Pit, 1.2, 1.0), None, &[[16.0, 3.0]]);
        assert_eq!(d.over.len(), 1);
    }

    #[test]
    fn a_long_ditch_dug_piece_by_piece_needs_few_layers() {
        let mut d = Dents::for_cells(40, 8, Look::default(), String::new());
        for k in 0..16 {
            let x = 2.0 + k as f32 * 2.2;
            d.draw(layer(Dig::Pit, 1.4, 1.0), None, &[[x, 4.0], [x + 2.4, 4.0]]);
        }
        assert!(d.over.len() <= 2, "слоёв {}", d.over.len() + 1);
    }

    #[test]
    fn layers_come_out_the_same_at_any_speed_and_however_often_rubbed() {
        let mut under = fresh();
        under.draw(layer(Dig::Hump, 2.0, 2.0), None, &[[8.0, 5.0]]);
        let steps: Vec<[f32; 2]> = (0..=80).map(|k| [3.0 + k as f32 * 0.1, 4.0 + k as f32 * 0.025]).collect();
        let mut back = steps.clone();
        back.extend(steps.iter().rev());
        let [quick, slow, rubbed] = [vec![[3.0, 4.0], [11.0, 6.0]], steps, back].map(|line| {
            let mut d = under.clone();
            d.draw(layer(Dig::Pit, 1.2, 2.0), None, &line);
            d
        });
        for d in [&slow, &rubbed] {
            let worst = (0..12 * PER as isize).flat_map(|j| (0..20 * PER as isize).map(move |i| (i, j))).map(|(i, j)| (quick.lift(i, j) - d.lift(i, j)).abs()).fold(0.0, f32::max);
            assert!(worst < 0.02, "разница высоты {worst}");
        }
    }

    #[test]
    fn when_layers_run_out_the_ground_still_goes_down() {
        let (mut d, mut last) = (fresh(), 0.0);
        for k in 0..14 {
            let a = k as f32 * 0.9;
            d.draw(layer(Dig::Pit, 3.0, 0.6), None, &[[8.0 + (0.3 + 0.03 * k as f32) * a.cos(), 6.0 + (0.3 + 0.03 * k as f32) * a.sin()]]);
            let now = ft(&d, [8.0, 6.0]);
            assert!(now < last - 0.3, "мазок {k}: было {last}, стало {now}");
            last = now;
        }
        assert_eq!(d.over.len(), LAYERS);
        assert!((last + 14.0 * 0.6).abs() < 0.6, "{last}");
    }

    #[test]
    fn a_stroke_to_a_depth_is_exact_over_any_layers() {
        let (mut d, c) = (fresh(), [8.0, 6.0]);
        for size in [4.0, 2.5, 1.2] {
            d.draw(layer(Dig::Pit, size, 2.0), None, &[c]);
        }
        assert_eq!(d.over.len(), 2);
        for (dig, deep) in [(Dig::Pit, -8.0f32), (Dig::Pit, -3.0), (Dig::Hump, 7.0)] {
            let mut to = d.clone();
            to.draw(Brush { dig, size: 5.0, depth: deep.abs(), add: false }, None, &[c]);
            assert!((ft(&to, c) - deep).abs() < 0.06, "{deep}: {}", ft(&to, c));
        }
        for y in [2.0, 5.0, 8.0, 11.0] {
            d.draw(Brush { dig: Dig::Level, size: 5.0, depth: 1.0, add: true }, None, &[[3.0, y], [13.0, y]]);
        }
        assert!(d.untouched() && d.over.is_empty(), "разровняли все слои");
    }

    #[test]
    fn layers_survive_the_file_and_the_crop() {
        let mut m = Map::new(20, 12);
        let mut d = fresh();
        d.draw(layer(Dig::Pit, 4.0, 8.0), None, &[[8.0, 6.0]]);
        let one = serde_json::to_string(&d).unwrap();
        assert!(!one.contains("over") && one.starts_with("{\"power\""), "пока слой один, файл прежнего вида");
        d.draw(layer(Dig::Hump, 1.6, 3.0), Some(&Style::new(PRESETS[3].1, "builtin:mud".into())), &[[8.0, 6.0]]);
        assert_eq!(style_at(&d, 8.0, 6.0).soil, "builtin:mud", "земля — у того, кто копал последним");
        assert_eq!(style_at(&d, 9.7, 6.0).soil, "");
        m.dents = Some(d.clone());
        let back = Map::from_json(&m.to_json()).unwrap().dents.unwrap();
        assert_eq!(back, d);
        assert!((ft(&back, [8.0, 6.0]) + 5.0).abs() < 0.06);
        let cut = back.cropped(8, 8, 4, 2);
        assert!(cut.fits(8, 8) && (ft(&cut, [4.0, 4.0]) + 5.0).abs() < 0.06);
        assert!(back.cropped(4, 4, 0, 0).over.is_empty(), "слоя, которого в куске нет, не остаётся");
        // Слой чужого размера — ошибка, а не падение при рисовании.
        m.dents.as_mut().unwrap().over[0].power = Mask::new(8, 8);
        assert!(Map::from_json(&m.to_json()).is_err());
    }

    fn fresh() -> Dents {
        Dents::for_cells(20, 12, Look::default(), String::new())
    }

    fn at(m: &Mask, p: [f32; 2]) -> u8 {
        m.get((p[0] * PER as f32) as isize, (p[1] * PER as f32) as isize)
    }

    #[test]
    fn a_pit_goes_down_a_hump_goes_up_and_levelling_leaves_nothing() {
        let mut d = fresh();
        d.draw(Brush { dig: Dig::Pit, size: 1.6, depth: 2.5, add: false }, None, &[[5.0, 5.0]]);
        d.draw(Brush { dig: Dig::Hump, size: 1.6, depth: 2.5, add: false }, None, &[[12.0, 5.0]]);
        assert!((cells_of(at(&d.base.depth, [5.0, 5.0])) + 0.5).abs() < 0.01 && at(&d.base.power, [5.0, 5.0]) > 240);
        assert!((cells_of(at(&d.base.depth, [12.0, 5.0])) - 0.5).abs() < 0.01);
        assert!(d.height([5.0, 5.0]) < -0.3 && d.height([12.0, 5.0]) > 0.3 && d.height([8.5, 9.0]) == 0.0);
        assert_eq!(at(&d.base.power, [8.5, 5.0]), 0, "между ними земля нетронута");
        assert!(!d.is_empty());
        d.draw(Brush { dig: Dig::Level, size: 5.0, depth: 1.0, add: false }, None, &[[3.0, 5.0], [14.0, 5.0]]);
        assert!(d.untouched() && d.is_empty(), "разровняли всё");
        assert_eq!(d.bytes(), 0, "и памяти под поле не осталось");
    }

    #[test]
    fn the_same_stroke_comes_out_the_same_at_any_speed_and_however_often_rubbed() {
        let (mut quick, mut slow, mut rubbed) = (fresh(), fresh(), fresh());
        let b = Brush { dig: Dig::Pit, size: 1.2, depth: 2.0, add: false };
        quick.draw(b, None, &[[3.0, 4.0], [11.0, 6.0]]);
        let steps: Vec<[f32; 2]> = (0..=80).map(|k| [3.0 + k as f32 * 0.1, 4.0 + k as f32 * 0.025]).collect();
        slow.draw(b, None, &steps);
        let mut there_and_back = steps.clone();
        there_and_back.extend(steps.iter().rev());
        rubbed.draw(b, None, &there_and_back);
        for d in [&slow, &rubbed] {
            let worst = quick.base.power.values().zip(d.base.power.values()).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(worst <= 2, "разница силы {worst}");
        }
    }

    #[test]
    fn a_small_pit_is_neither_square_nor_a_perfect_circle() {
        let mut d = fresh();
        d.draw(Brush { dig: Dig::Pit, size: 1.0, depth: 1.5, add: false }, None, &[[6.0, 6.0]]);
        // Радиус по половине силы в разные стороны.
        let radius: Vec<f32> = (0..24)
            .map(|k| {
                let (s, c) = (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                (0..200).map(|n| n as f32 * 0.01).find(|r| at(&d.base.power, [6.0 + c * r, 6.0 + s * r]) < 128).unwrap()
            })
            .collect();
        let (lo, hi) = radius.iter().fold((f32::MAX, 0f32), |(lo, hi), &r| (lo.min(r), hi.max(r)));
        assert!(lo > 0.25 && hi < 0.9, "{lo}–{hi}");
        assert!(hi - lo > 0.06, "ровный круг: {lo}–{hi}");
    }

    #[test]
    fn ruts_are_two_bare_tracks_with_ground_between_them() {
        let mut d = fresh();
        d.draw(Brush { dig: Dig::Ruts, size: 1.4, depth: 1.5, add: false }, None, &[[2.0, 6.0], [6.0, 6.0], [12.0, 6.0], [18.0, 6.0]]);
        for y in [5.3, 6.7] {
            assert!(at(&d.worn, [10.0, y]) > 200 && cells_of(at(&d.base.depth, [10.0, y])) < -0.1, "колея y={y}");
        }
        assert_eq!(at(&d.worn, [10.0, 6.0]), 0, "между колеями трава");
        let mut one = fresh();
        one.draw(Brush { dig: Dig::Ruts, size: 1.4, depth: 1.5, add: false }, None, &[[5.0, 5.0]]);
        assert!(one.untouched(), "из одного щелчка колеи нет");
    }

    #[test]
    fn a_file_keeps_the_relief_and_an_old_file_opens_without_it() {
        let mut m = Map::new(20, 12);
        let old = m.to_json();
        assert!(!old.contains("dents"), "ровная карта пишется как прежде");
        assert!(Map::from_json(&old).unwrap().dents.is_none());
        let mut d = fresh();
        d.draw(Brush::default(), None, &[[4.0, 4.0], [7.0, 5.0]]);
        d.look.rag = 0.9;
        d.soil = "builtin:mud".into();
        m.dents = Some(d.clone());
        assert_eq!(Map::from_json(&m.to_json()).unwrap().dents, Some(d.clone()));
        // Поле чужого размера — ошибка, а не падение при рисовании.
        m.dents = Some(Dents::for_cells(4, 4, Look::default(), String::new()));
        assert!(Map::from_json(&m.to_json()).is_err());
        // Настройки за пределами возвращаются в них.
        assert_eq!(Look { rag: 7.0, wave: f32::NAN, ..Look::default() }.clamped(), Look { rag: 1.0, wave: 0.0, ..Look::default() });
    }

    #[test]
    fn growing_and_cropping_the_map_move_the_relief_along() {
        let mut m = Map::new(20, 12);
        let mut d = fresh();
        d.draw(Brush { dig: Dig::Pit, size: 1.6, depth: 2.0, add: false }, None, &[[5.0, 5.0]]);
        m.dents = Some(d);
        let part = m.crop(3, 4, 6, 6);
        assert!(part.dents.as_ref().unwrap().fits(6, 6) && at(&part.dents.unwrap().base.power, [2.0, 1.0]) > 240);
        m.grow(2, 1, 0, 3);
        let d = m.dents.as_ref().unwrap();
        assert!(d.fits(m.width, m.height) && at(&d.base.power, [7.0, 6.0]) > 240 && at(&d.base.power, [5.0, 5.0]) == 0);
    }

    #[test]
    fn an_untouched_relief_is_dropped_but_a_wavy_ground_stays() {
        let mut m = Map::new(8, 8);
        m.dents = Some(Dents::for_cells(8, 8, Look::default(), String::new()));
        m.prune();
        assert!(m.dents.is_none());
        m.dents = Some(Dents::for_cells(8, 8, Look { wave: 0.3, ..Look::default() }, String::new()));
        m.prune();
        assert!(m.dents.is_some(), "неровная вся земля — тоже рельеф");
    }

    #[test]
    fn ground_knows_water_rooms_and_what_the_land_is() {
        use crate::map::{Layer, Paint};
        let mut m = Map::new(16, 8);
        let index = |m: &Map, id: &str| m.materials.iter().position(|x| matches!(&x.paint, Paint::Texture(t) if t == &format!("builtin:{id}"))).unwrap();
        let (grass, water, snow, planks) = (index(&m, "grass_green"), index(&m, "water_deep"), index(&m, "snow"), index(&m, "wood_planks"));
        m.paint_rect(Layer::Floor, (0, 0), (3, 7), Some(grass));
        m.paint_rect(Layer::Floor, (4, 0), (7, 7), Some(water));
        m.paint_rect(Layer::Floor, (8, 0), (11, 7), Some(snow));
        m.paint_rect(Layer::Rooms, (8, 0), (9, 7), Some(planks));
        let g = ground(&m, [0, 0], [m.rooms.w, m.rooms.h], 1);
        let look = |x: usize| {
            let k = (4 * mask::RES * g.w + x * mask::RES + 2) * 4;
            (g.land[k], g.land[k + 1], [g.kinds[k], g.kinds[k + 1], g.kinds[k + 2], g.kinds[k + 3]])
        };
        assert_eq!(look(1), (255, 255, [0, 0, 0, 0]), "луг");
        assert_eq!((look(5).0, look(5).1), (0, 0), "вода");
        assert_eq!(look(10), (255, 255, [0, 0, 255, 0]), "снег");
        let (land, open, kinds) = look(8);
        assert_eq!((land, open, kinds), (255, 0, [0, 255, 0, 0]), "пол дома: яму вырыть можно, сам не волнуется");
        assert_eq!((look(14).0, look(14).1), (0, 0), "пустота");
        // Река дорогой: под ней рельефа нет.
        m.paths.push(crate::map::Path { points: vec![[1.0, 0.0], [1.0, 8.0]], width: 1.5, ..crate::map::Path::template(water) });
        let g = ground(&m, [0, 0], [m.rooms.w, m.rooms.h], 1);
        let k = (4 * mask::RES * g.w + mask::RES) * 4;
        assert_eq!((g.land[k], g.land[k + 1]), (0, 0));
    }
}
