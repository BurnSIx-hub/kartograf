//! Руины под открытым небом: на лугу, в снегу, в пустыне. Не подземелье с битой
//! плиткой, а целая постройка, которую разобрали время, осада и ветер.
//!
//! - Сперва план бывшего здания целиком (`ruins_plans.rs`): монастырь, застава, храм —
//!   стены ломаными, дверные проёмы, полы, колонны, вещи на своих местах.
//! - Потом обвал: очаги, от которых высота стены падает до нуля, и мелкий шум. Высота —
//!   одно число на каждую точку стены, из неё всё остальное: где стоит кладка в два ряда,
//!   где низкий остаток, где только след и осыпь, какой длины тень.
//! - Кладка — камень к камню, поверх ленты настоящей стены: по ней в Foundry встают
//!   стены. Нет в библиотеке отдельных камней — та же лента во всю толщину.
//! - Земля (`ruins_land.rs`): где стена упала, пол съеден; ветер один на всю карту, с
//!   него намёты снега и песка; в песках угол здания засыпан целиком.
//! - Кто был после (`ruins_people.rs`): костёр путников в уцелевшем углу, пролом и
//!   камнемёт осады, раскоп искателей.
//!
//! Вариантов обвала пробуется много, остаётся лучший: чтобы и стояло, и лежало.
//! Случайность — отдельным потоком на каждый шаг: добавка травы не двигает стен.

use super::*;
use crate::map::Glow;
use crate::plan::{RuinKind, RuinPlace};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;

#[path = "ruins_land.rs"]
mod land;
#[path = "ruins_people.rs"]
mod people;
#[path = "ruins_plans.rs"]
mod plans;

use plans::{Building, Floor, Form, Item};

type P = [f32; 2];

/// Выше — стена стоит в полный рост, до [`LOW`] — низкий остаток, ниже — след и осыпь.
const TALL: f32 = 0.5;
const LOW: f32 = 0.22;
/// Зазор, на который стена в плане не доходит до той, к которой примыкает, — не больше.
const JOINT: f32 = 0.65;
/// То же у обрыва и косяка: линия короче камней, и пока зазор такой, камни касаются соседа.
const TOUCH: f32 = 0.45;
/// Тоньше — ограда или парапет: один ряд камня, без середины.
const THIN: f32 = 0.5;
/// Куда ложится тень от стены полной высоты.
const SUN: P = [0.62, 0.78];
/// Сколько вариантов обвала примеряется.
const TRIES: usize = 28;

pub(super) fn add(a: P, b: P, k: f32) -> P {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

pub(super) fn gap(a: P, b: P) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(super) fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

pub(super) fn mix(a: P, b: P, t: f32) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Поворот картинки, у которой перёд внизу (или длинная сторона вдоль высоты), к `d`.
fn facing(d: P) -> f32 {
    (-d[0]).atan2(d[1]).to_degrees()
}

pub(super) fn ray(a: f32) -> P {
    [a.cos(), a.sin()]
}

/// Свой поток случайности на шаг постройки.
pub(super) struct Dice(pub(super) Rng);

impl Dice {
    pub(super) fn new(seed: &str, stage: &str) -> Self {
        Self(Rng::new(&format!("{seed}/руины/{stage}")))
    }

    pub(super) fn f(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.0.random() as f32
    }

    pub(super) fn int(&mut self, a: i32, b: i32) -> i32 {
        self.0.int(a, b)
    }

    pub(super) fn chance(&mut self, p: f32) -> bool {
        self.0.chance(p as f64)
    }

    pub(super) fn sign(&mut self) -> f32 {
        if self.chance(0.5) { 1.0 } else { -1.0 }
    }

    pub(super) fn turn(&mut self) -> f32 {
        self.f(0.0, 360.0)
    }

    /// Нормальное отклонение с разбросом `s`.
    pub(super) fn gauss(&mut self, s: f32) -> f32 {
        let u = (1.0 - self.0.random()).max(1e-9);
        let v = self.0.random();
        ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32 * s
    }

    pub(super) fn of<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.int(0, v.len() as i32 - 1) as usize]
    }

    /// Точка в прямоугольнике.
    fn within(&mut self, r: [f32; 4]) -> P {
        [self.f(r[0], r[2]), self.f(r[1], r[3])]
    }

    /// Рядом с точкой.
    fn by(&mut self, c: P, s: f32) -> P {
        [c[0] + self.gauss(s), c[1] + self.gauss(s)]
    }
}

/// Стена: ломаная, длины до вершин, исходная высота (0…1) и толщина.
struct Run {
    p: Vec<P>,
    c: Vec<f32>,
    base: f32,
    th: f32,
}

impl Run {
    fn new(p: Vec<P>, base: f32, th: f32) -> Self {
        let mut c = vec![0.0];
        for w in p.windows(2) {
            c.push(c[c.len() - 1] + gap(w[0], w[1]));
        }
        Self { p, c, base, th }
    }

    fn len(&self) -> f32 {
        self.c[self.c.len() - 1]
    }

    fn thick(&self) -> bool {
        self.th > THIN
    }

    /// Точка на расстоянии `t` от начала и направление хода.
    fn at(&self, t: f32) -> (P, P) {
        let t = t.clamp(0.0, self.len());
        let i = (1..self.p.len() - 1).find(|&i| t <= self.c[i]).unwrap_or(self.p.len() - 1) - 1;
        let l = (self.c[i + 1] - self.c[i]).max(1e-4);
        let (a, b) = (self.p[i], self.p[i + 1]);
        (mix(a, b, (t - self.c[i]) / l), [(b[0] - a[0]) / l, (b[1] - a[1]) / l])
    }

    fn cut(&self, a: f32, b: f32) -> Vec<P> {
        let mut out = vec![self.at(a).0];
        out.extend((0..self.p.len()).filter(|&i| a + 0.03 < self.c[i] && self.c[i] < b - 0.03).map(|i| self.p[i]));
        out.push(self.at(b).0);
        out
    }
}

/// Точка стены: место, ход, исходная высота, толщина.
#[derive(Clone, Copy)]
struct Spot {
    at: P,
    way: P,
    base: f32,
    th: f32,
}

/// Очаг обвала: где, как широко и сильно, куда падало.
#[derive(Clone)]
struct Hit {
    at: P,
    rad: f32,
    force: f32,
    to: P,
}

/// Картинка с видимой частью: ширина, длина и середина рисунка от середины холста.
#[derive(Clone)]
struct Piece {
    pick: Pick,
    w: f32,
    l: f32,
    c: P,
}

/// Чем место отличается от места: тон камня, ветер, полы.
struct Look {
    tone: &'static str,
    /// Куда дует: намёты — с наветренной стороны стен.
    wind: P,
    /// Стена, когда камней по одному нет.
    wall: &'static str,
    /// Подкраска камня: яркость и сколько на нём мха (пыли).
    tint: fn(i32, i32) -> [u8; 3],
    /// Пол по роли: слот и тон.
    floor: fn(Floor) -> (&'static str, &'static str),
}

fn shade_of(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn look(place: RuinPlace) -> Look {
    match place {
        RuinPlace::Meadow => Look {
            tone: "earthy",
            wind: [0.66, 0.75],
            wall: "wall_stone_blocks",
            tint: |l, m| [l - m, l, l - m - 6].map(shade_of),
            floor: |f| match f {
                Floor::Yard => ("ruin_cobble", "earthy"),
                Floor::Garth => ("ruin_grass", ""),
                Floor::Basin => ("ruin_water", ""),
                _ => ("ruin_flags", "earthy"),
            },
        },
        RuinPlace::Snow => Look {
            tone: "slate",
            wind: [0.66, 0.75],
            wall: "wall_stone_blocks",
            tint: |l, _| [l, l, l + 6].map(shade_of),
            floor: |f| match f {
                Floor::Yard => ("ruin_cobble", "snowy"),
                Floor::Open => ("ruin_flags", "snowy"),
                Floor::Garth => ("ruin_snow_fresh", ""),
                Floor::Basin => ("ruin_ice", ""),
                Floor::Hall | Floor::Inner => ("ruin_flags", "slate"),
            },
        },
        RuinPlace::Desert => Look {
            tone: "sandstone",
            wind: [-0.7, -0.7],
            wall: "wall_sandstone",
            tint: |l, m| [l, l - m / 4, l - m / 2].map(shade_of),
            floor: |f| match f {
                Floor::Hall => ("ruin_tiles_hall", "sandstone"),
                Floor::Inner => ("ruin_tiles_inner", "sandstone"),
                Floor::Yard | Floor::Open => ("ruin_flags", "sandstone"),
                Floor::Garth => ("ruin_sand_b", ""),
                Floor::Basin => ("ruin_cracked", ""),
            },
        },
    }
}

/// Постройка на карте: стены, обвал, что где уже занято.
struct Site<'a> {
    m: &'a mut Map,
    place: RuinPlace,
    look: Look,
    /// Кусок для чужой карты: окрестностей — земли, рощи, ручья, дороги — нет, они её.
    guest: bool,
    /// Сторона карты.
    w: f32,
    h: f32,
    plan: Building,
    /// Рамка здания на карте.
    frame: [f32; 4],
    runs: Vec<Run>,
    spots: Vec<Spot>,
    hits: Vec<Hit>,
    /// Засыпанные круги и раскоп в них.
    bury: Vec<(P, f32)>,
    pit: Vec<P>,
    phase: [f32; 4],
    /// Где осада пробила стену и с какой стороны пришла.
    siege: Option<(P, P)>,
    /// Угол, где останавливались путники.
    home: Option<people::Home>,
    /// Дорога от входа до края карты, тропы, ручей и пруд.
    road: Vec<P>,
    trails: Vec<Vec<P>>,
    /// Их номера в `Map::paths` — среди наносов и берегов.
    tracks: Vec<usize>,
    stream: Vec<P>,
    pond: Option<(P, f32)>,
    /// Вещи не из плана, которые помнят другие шаги.
    extra: Vec<Item>,
    busy: Vec<(P, f32)>,
    /// Дороги и вода: отрезок и сколько держаться от его середины.
    lanes: Vec<(P, P, f32)>,
    /// Насколько разрушено, 0…1.
    ruin: f32,
    fams: HashMap<&'static str, Rc<Vec<Pick>>>,
    mats: HashMap<(&'static str, &'static str), usize>,
}

/// Расстояние до отрезка.
fn seg(p: P, a: P, b: P) -> f32 {
    map::segment_distance(p, a, b)
}

impl Site<'_> {
    // ----- картинки -----

    /// Все варианты слота в тоне камня этого места; нет своих — пусто.
    fn fam(&mut self, slot: &'static str) -> Rc<Vec<Pick>> {
        let tone = self.look.tone;
        self.fams.entry(slot).or_insert_with(|| Rc::new(PALETTE.with(|p| p.borrow().as_ref().map_or_else(Vec::new, |p| p.family(slot, tone))))).clone()
    }

    /// Варианты слота с видимой частью — кому важно лечь ровно.
    fn pieces(&mut self, slot: &'static str) -> Vec<Piece> {
        self.fam(slot)
            .iter()
            .filter_map(|p| {
                let [l, t, r, b] = PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.seen(&p.key))).unwrap_or([-0.5, -0.5, 0.5, 0.5]);
                let (w, h) = ((r - l) * p.size[0], (b - t) * p.size[1]);
                (w > 0.01 && h > 0.01).then(|| Piece { pick: p.clone(), w, l: h, c: [(l + r) / 2.0 * p.size[0], (t + b) / 2.0 * p.size[1]] })
            })
            .collect()
    }

    /// Один вариант слота: свой, а нет — встроенный близкого слота; нет и его — ничего.
    fn one(&mut self, d: &mut Dice, slot: &'static str) -> Option<Pick> {
        let f = self.fam(slot);
        if !f.is_empty() {
            return Some(d.of(&f).clone());
        }
        let b = Palette::builtin_pick(slot);
        library::is_builtin_key(&b.key).then_some(b)
    }

    /// Материал пола: один и тот же вариант на всю постройку.
    fn mat(&mut self, slot: &'static str, tone: &'static str) -> usize {
        if let Some(&k) = self.mats.get(&(slot, tone)) {
            return k;
        }
        let key = PALETTE.with(|p| p.borrow().as_ref().map_or_else(|| Palette::builtin_pick(slot).key, |p| p.ground_toned(slot, tone)));
        let k = self.m.material_index(Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap_or(0);
        self.mats.insert((slot, tone), k);
        k
    }

    fn put(&mut self, p: &Pick, at: P, rot: f32, scale: f32, f: impl FnOnce(&mut Prop)) {
        let reach = p.size[0].max(p.size[1]) * scale / 2.0;
        // Мелочь, улетевшая за край карты, никому не видна.
        if at[0] < -reach || at[1] < -reach || at[0] > self.w + reach || at[1] > self.h + reach {
            return;
        }
        let r3 = |v: f32| (v * 1000.0).round() / 1000.0;
        let mut q = Prop { asset: p.key.clone(), pos: [r3(at[0]), r3(at[1])], size: p.size, rot: (rot.rem_euclid(360.0) * 10.0).round() / 10.0, scale: r3(scale), shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false };
        f(&mut q);
        self.m.props.push(q);
    }

    /// Вещь слота: место занято кругом `claim`, `f` правит предмет. Нет картинки — нет и вещи.
    #[allow(clippy::too_many_arguments)]
    fn set(&mut self, d: &mut Dice, slot: &'static str, at: P, rot: f32, scale: f32, claim: f32, f: impl FnOnce(&mut Prop)) -> bool {
        let Some(p) = self.one(d, slot) else { return false };
        self.put(&p, at, rot, scale, |q| {
            // Холодный костёр и пустая жаровня встроенными картинками горели бы.
            if !p.own && matches!(slot, "ruin_fire_cold" | "ruin_brazier") {
                q.light = Some(Glow::Off);
            }
            f(q);
        });
        if claim > 0.0 {
            self.busy.push((at, claim));
        }
        true
    }

    /// Дерево: крона над фишками, занято место ствола и часть кроны.
    fn tree(&mut self, d: &mut Dice, slot: &'static str, at: P, scale: f32) -> bool {
        let Some(p) = self.one(d, slot) else { return false };
        let turn = d.turn();
        let tint = match self.place {
            RuinPlace::Snow => season_tint("tree_winter"),
            RuinPlace::Desert => Some([205, 225, 130]),
            RuinPlace::Meadow => None,
        };
        self.put(&p, at, turn, scale, |q| {
            if !map::canopy_by_name(&q.asset) {
                q.canopy = Some(true);
            }
            if !p.own {
                q.tint = tint;
            }
        });
        self.busy.push((at, p.size[0].max(p.size[1]) * scale * 0.38));
        true
    }

    // ----- земля -----

    fn paint(&mut self, material: usize, form: &Form, feather: f32) {
        let (w, h) = (self.m.rooms.w, self.m.rooms.h);
        let mut weights = match form {
            Form::Rect(r) => mask::rect_f(w, h, *r),
            Form::Oval(r) => mask::oval_f(w, h, *r),
            Form::Poly(p) => mask::poly(w, h, p),
        };
        mask::soften(w, h, &mut weights, feather);
        self.m.paint(Layer::Floor, material, &weights);
    }

    fn blob(&mut self, d: &mut Dice, material: usize, at: P, rad: f32, stretch: f32, feather: f32) {
        let form = Form::Poly(blob(d, at, [rad * stretch, rad], 11, 0.3));
        self.paint(material, &form, feather);
    }

    fn shade(&mut self, pts: &[P], level: f32, feather: f32) {
        let (w, h) = (self.m.rooms.w, self.m.rooms.h);
        let mut weights = mask::poly(w, h, pts);
        mask::soften(w, h, &mut weights, feather);
        self.m.shade_paint(&weights, level);
    }

    /// Полоса по земле: дорога, ручей, язык песка.
    fn strip(&mut self, points: Vec<P>, material: usize, width: f32, soft: f32, rough: f32) {
        self.m.paths.push(Path { points, material, width, soft, rough, along: false });
    }

    /// Дорога или тропа: по ней ездят и ходят, земля там ровная.
    fn track(&mut self, points: Vec<P>, material: usize, width: f32, soft: f32, rough: f32) {
        self.tracks.push(self.m.paths.len());
        self.strip(points, material, width, soft, rough);
    }

    /// Язык снега или песка: полоса с рваным краем. Кистью мельче клетки вышли бы ступени.
    fn tongue(&mut self, d: &mut Dice, material: usize, at: P, len: f32, width: f32, angle: f32) {
        let (mut a, mut q) = (angle, vec![at]);
        for _ in 0..3 {
            a += d.gauss(0.45);
            q.push(add(q[q.len() - 1], ray(a), len / 3.0));
        }
        self.strip(q, material, width, 0.7, 0.8);
    }

    // ----- стены: высота и места -----

    fn noise(&self, [x, y]: P) -> f32 {
        let p = &self.phase;
        ((x * 0.9 + p[0]).sin() * (y * 1.1 + p[1]).sin() + 0.6 * (x * 2.3 + y * 1.7 + p[2]).sin() + 0.4 * (x * 4.1 - y * 3.7 + p[3]).sin()) / 2.0
    }

    /// Высота стены в точке: 0…1; −1 — стены тут нет и не было (дверь, засыпано).
    fn height(&self, q: P, base: f32) -> f32 {
        let mut h = base + 0.16 * self.noise(q);
        for hit in &self.hits {
            let d = gap(q, hit.at) / hit.rad;
            if d < 1.6 {
                h -= hit.force * (1.0 - (d / 1.6).powi(2));
            }
        }
        if self.plan.gaps.iter().any(|g| gap(q, g.0) < g.1 / 2.0) {
            return -1.0;
        }
        // Под песком стена не рухнула, а скрылась; в раскопе видна снова.
        if !self.bury.is_empty() && !self.dug(q) {
            for &(c, rad) in &self.bury {
                let d = gap(q, c) / rad + 0.12 * self.noise([q[0] * 0.6, q[1] * 0.6]);
                if d < 1.0 {
                    return -1.0;
                }
                h = h.min(0.24 + (d - 1.0) * 2.2);
            }
        }
        h.clamp(0.0, 1.0)
    }

    fn rise(&self, s: &Spot) -> f32 {
        self.height(s.at, s.base)
    }

    fn dug(&self, q: P) -> bool {
        !self.pit.is_empty() && in_poly(q, &self.pit)
    }

    /// Под песком и не в раскопе.
    fn buried(&self, q: P) -> bool {
        !self.dug(q) && self.bury.iter().any(|b| gap(q, b.0) < b.1)
    }

    /// Ближайшая стена: расстояние до её середины и высота там.
    fn near(&self, q: P) -> (f32, f32) {
        self.spots.iter().map(|s| (gap(q, s.at), s)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or((99.0, 0.0), |(d, s)| (d, self.rise(s)))
    }

    /// Точка в помещении или во дворе бывшего здания.
    fn indoors(&self, q: P) -> bool {
        self.plan.areas.iter().any(|(f, _)| f.has(q))
    }

    fn on_map(&self, q: P, edge: f32) -> bool {
        q[0] > edge && q[1] > edge && q[0] < self.w - edge && q[1] < self.h - edge
    }

    /// Свободно ли для круга: вещи, дороги с водой, дверные проёмы.
    fn free(&self, q: P, rad: f32) -> bool {
        self.busy.iter().all(|b| gap(q, b.0) >= rad + b.1) && self.lanes.iter().all(|l| seg(q, l.0, l.1) >= rad * 0.8 + l.2) && self.plan.gaps.iter().all(|g| gap(q, g.0) >= rad * 0.7 + g.1 * 0.6)
    }

    /// Рядом не лежит ни одной вещи и ни одного камня: места под шатёр хватает.
    fn clear(&self, q: P, rad: f32) -> bool {
        self.m.props.iter().all(|p| gap(p.pos, q) > rad + 0.5 * p.size[0].min(p.size[1]) * p.scale)
    }

    /// Вещь радиуса `rad` заткнула бы проход: вокруг неё свободное место не одной дугой, а кусками.
    fn corks(&self, q: P, rad: f32) -> bool {
        const N: usize = 24;
        let open: Vec<bool> = (0..N)
            .map(|i| {
                let p = add(q, ray(TAU * i as f32 / N as f32), rad + 0.6);
                self.near(p).0 > 0.95 && self.m.props.iter().all(|o| o.ground || gap(o.pos, p) > 0.4 + 0.5 * o.size[0].min(o.size[1]) * o.scale)
            })
            .collect();
        (0..N).filter(|&i| open[i] && !open[(i + 1) % N]).count() > 1
    }

    /// Напоследок — своими же правилами окна «Проверка»: что заперло проход, налезло на соседа
    /// или свесилось за край, то убрать. Святыня и колодец уходят последними, просьбы не уходят вовсе.
    fn tidy(&mut self, asked: &[String]) {
        let dear: Vec<String> = ["ruin_goddess", "ruin_statue", "ruin_well", "ruin_sarcophagus"].iter().flat_map(|s| self.fam(s).iter().map(|p| p.key.clone()).collect::<Vec<_>>()).collect();
        for round in 0..6 {
            let (issues, mut out) = (super::dungeon::audit(self.m, &[]), Vec::<usize>::new());
            if issues.is_empty() {
                break;
            }
            for i in issues {
                // Лежащее поверх — моложе: из пары уходит оно.
                let it = i.objects.iter().rev().filter(|k| !asked.contains(&self.m.props[**k].asset)).find(|k| round > 1 || !dear.contains(&self.m.props[**k].asset));
                out.extend(it);
            }
            if out.is_empty() && round > 1 {
                break;
            }
            let mut k = 0;
            self.m.props.retain(|_| {
                k += 1;
                !out.contains(&(k - 1))
            });
        }
    }

    /// Не в проёме и не на дороге — для осыпи: она ложится и под вещи.
    fn aside(&self, q: P, rad: f32) -> bool {
        !self.at_home(q, rad * 0.6) && self.plan.gaps.iter().all(|g| gap(q, g.0) >= rad + g.1 * 0.45) && self.lanes.iter().all(|l| seg(q, l.0, l.1) >= rad * 0.8 + l.2 * 0.6)
    }

    /// Свободное место по вкусу: `like` — насколько точка годится, 0…1.
    fn seek(&self, d: &mut Dice, rad: f32, within: [f32; 4], tries: usize, like: impl Fn(&Self, P) -> f32) -> Option<P> {
        (0..tries).find_map(|_| {
            let q = d.within(within);
            let p = like(self, q);
            (p > 0.0 && d.chance(p) && self.free(q, rad)).then_some(q)
        })
    }

    fn whole(&self) -> [f32; 4] {
        [0.0, 0.0, self.w, self.h]
    }

    // ----- кладка -----

    /// Тень: чем выше стена, тем длиннее. Ложится до камней.
    fn shadows(&mut self) {
        for r in 0..self.runs.len() {
            let mut t = 0.0;
            while t < self.runs[r].len() {
                let run = &self.runs[r];
                let h = self.height(run.at(t + 0.25).0, run.base);
                if h > LOW {
                    let k = 0.35 + h;
                    let (a, b) = (run.at(t).0, run.at(t + 0.6).0);
                    let q = [a, b, add(b, SUN, k), add(a, SUN, k)];
                    let area: f32 = (0..4).map(|i| q[i][0] * q[(i + 1) % 4][1] - q[(i + 1) % 4][0] * q[i][1]).sum::<f32>() / 2.0;
                    if area.abs() > 0.06 {
                        self.shade(&q, 0.42, 0.12);
                    }
                }
                t += 0.5;
            }
        }
    }

    /// Лента стены: по ней в Foundry встают стены, под камнями её почти не видно. До обрыва
    /// не доходит — там край из камней. Камней нет (`bare`) — она и есть кладка.
    fn bands(&mut self, bare: bool) {
        let tone = self.look.tone;
        let key = if bare { wall(self.look.wall).paint } else { wall_toned("ruin_wall", tone).paint };
        // Обглоданная кладка встроенного набора — тёмная: среди песчаника она чужая.
        let low = if bare && self.place != RuinPlace::Desert { wall("wall_ruined_blocks").paint } else { key.clone() };
        // Стена, чей это ход и целы ли её концы — начало и конец самого хода, а не обрыв.
        let mut made: Vec<(Wall, usize, [bool; 2])> = Vec::new();
        for (r, run) in self.runs.iter().enumerate() {
            let n = ((run.len() / 0.25) as usize).max(1);
            let at = |i: usize| run.len() * i as f32 / n as f32;
            let state: Vec<u8> = (0..=n)
                .map(|i| {
                    let h = self.height(run.at(at(i)).0, run.base);
                    if h >= TALL {
                        2
                    } else if h >= LOW {
                        1
                    } else {
                        0
                    }
                })
                .collect();
            for (a, b, short) in strips(&state, run.len() / n as f32, run.thick()) {
                let width = if bare { if short { run.th * 0.85 } else { run.th } } else { run.th * 0.6 };
                made.push((Wall { points: run.cut(a, b), closed: false, bends: Vec::new(), low: short, style: Some(WallStyle { paint: if short { low.clone() } else { key.clone() }, width }) }, r, [a < 1e-3, b > run.len() - 1e-3]));
            }
        }
        // В плане стена не доходит до той, к которой примыкает: камни встают рядом, а не друг на
        // друга. Линии же нужно дойти, иначе в углу остался бы просвет.
        let mut joined = vec![false; made.len()];
        // Дважды: сосед мог дотянуться уже после того, как эта стена до него дошла.
        for i in (0..made.len()).chain(0..made.len()) {
            let others: Vec<(P, P)> = made.iter().filter(|o| o.1 != made[i].1).flat_map(|o| o.0.points.windows(2).map(|s| (s[0], s[1]))).collect();
            // Тот же ход продолжается другим куском встык — это не конец стены.
            let own: Vec<P> = made.iter().enumerate().filter(|(j, o)| *j != i && o.1 == made[i].1).flat_map(|(_, o)| [o.0.points[0], o.0.points[o.0.points.len() - 1]]).collect();
            let whole = made[i].2;
            let points = &mut made[i].0.points;
            // Оба конца по очереди — последней точкой списка: два разворота вернут порядок.
            for whole in whole {
                points.reverse();
                let n = points.len();
                let (end, prev) = (points[n - 1], points[n - 2]);
                if own.iter().any(|p| gap(*p, end) < 0.002) {
                    continue;
                }
                let Some(q) = abut(end, prev, if whole { JOINT } else { TOUCH }, &others) else { continue };
                // По ходу стены сдвигается сам конец, вбок — ещё один узел.
                if seg(end, prev, q) < 0.04 {
                    points.pop();
                }
                points.push(q);
                joined[i] = true;
            }
        }
        // Дотянутые — первыми: их конец ложится под стену соседа.
        let (mut under, mut over) = (Vec::new(), Vec::new());
        for ((w, ..), joined) in made.into_iter().zip(joined) {
            if joined { under.push(w) } else { over.push(w) }
        }
        self.m.walls.append(&mut under);
        self.m.walls.append(&mut over);
        self.m.wall_style = WallStyle { paint: key, width: 0.35 };
    }

    /// Кладка: два ряда камней по краям стены, между ними щебень; ниже — реже и вразнобой.
    fn masonry(&mut self, d: &mut Dice) {
        let blocks: Vec<Piece> = self.pieces("ruin_block").into_iter().filter(|p| p.w > 0.24 && p.w < 0.36 && p.l > 0.2 && p.l < 0.8).collect();
        self.bands(blocks.is_empty());
        if blocks.is_empty() {
            return;
        }
        let bits: Vec<Piece> = self.pieces("ruin_bit").into_iter().filter(|p| p.w.max(p.l) <= 0.5).collect();
        for r in 0..self.runs.len() {
            let (len, base, th) = (self.runs[r].len(), self.runs[r].base, self.runs[r].th);
            let sides: &[f32] = if self.runs[r].thick() { &[1.0, -1.0] } else { &[0.0] };
            for &side in sides {
                let mut t = d.f(0.0, 0.3);
                while t < len - 0.08 {
                    let mut b = d.of(&blocks);
                    if t + b.l > len + 0.12 {
                        // У конца — камень по остатку, а нет такого — самый короткий.
                        let fit: Vec<&Piece> = blocks.iter().filter(|p| p.l <= len - t + 0.12).collect();
                        b = if fit.is_empty() { blocks.iter().min_by(|a, b| a.l.total_cmp(&b.l)).unwrap_or(b) } else { *d.of(&fit) };
                    }
                    let (at, way) = self.runs[r].at(t + b.l / 2.0);
                    let h = self.height(at, base);
                    let n = [-way[1] * side, way[0] * side];
                    let turn = if d.chance(0.5) { 180.0 } else { 0.0 };
                    if h >= LOW || h > 0.08 && d.chance(0.55) {
                        let loose = if h > TALL { 0.0 } else { TALL - h };
                        let lum = 178 + (77.0 * (h / 0.75).min(1.0)) as i32 - d.int(0, 22);
                        let moss = if h > TALL { 0 } else { (26.0 * (1.0 - h)) as i32 };
                        let q = add([at[0] + d.gauss(0.06) * loose, at[1] + d.gauss(0.06) * loose], n, if side == 0.0 { 0.0 } else { th / 2.0 - b.w / 2.0 });
                        let (rot, tint) = (facing(way) + turn + d.gauss(1.2 + 16.0 * loose), (self.look.tint)(lum, moss));
                        self.put(&b.pick, q, rot, 1.0, |p| {
                            p.layer = Some(map::ABOVE_WALLS);
                            p.tint = Some(tint);
                        });
                    }
                    t += b.l + 0.012;
                }
            }
            if !self.runs[r].thick() || bits.is_empty() {
                continue;
            }
            let mut t = 0.0;
            while t < len {
                let at = self.runs[r].at(t).0;
                let h = self.height(at, base);
                if h > 0.12 {
                    let b = d.of(&bits);
                    let big = b.w.max(b.l);
                    let lum = (140.0 + 60.0 * h) as u8;
                    let q = [at[0] + d.f(-0.06, 0.06), at[1] + d.f(-0.06, 0.06)];
                    let turn = d.turn();
                    self.put(&b.pick, q, turn, if big > 0.34 { 0.3 / big } else { 1.0 }, |p| {
                        p.layer = Some(map::ABOVE_WALLS);
                        p.tint = Some([lum, lum, lum - 10]);
                    });
                }
                t += 0.2;
            }
        }
    }

    /// Куча камня нужного поперечника (в клетках); из встроенных — обломки по размеру.
    fn pile(&mut self, d: &mut Dice, want: f32, at: P, rot: Option<f32>) {
        let all = self.fam("ruin_pile");
        let fit: Vec<&Pick> = all.iter().filter(|p| { let s = p.size[0].max(p.size[1]); s >= want * 0.72 && s <= want * 1.2 }).collect();
        let turn = d.turn();
        if !fit.is_empty() {
            let p = (*d.of(&fit)).clone();
            // Вытянутая куча лежит вдоль стены, круглая — как упала.
            let rot = rot.filter(|_| p.size[0] <= 0.6 * p.size[1]).map_or(turn, |r| r + d.gauss(12.0));
            self.put(&p, at, rot, 1.0, |q| q.ground = true);
        } else if let Some(p) = self.one(d, "ruin_pile") {
            let s = want * 0.8 / p.size[0].max(p.size[1]);
            self.put(&p, at, turn, s, |q| q.ground = true);
        }
    }

    /// След стены, от которой ничего не осталось: россыпь по линии.
    fn footing(&mut self, d: &mut Dice) {
        let blocks = self.fam("ruin_block");
        for r in 0..self.runs.len() {
            let (len, base, thick) = (self.runs[r].len(), self.runs[r].base, self.runs[r].thick());
            let mut t = d.f(0.0, 0.5);
            while t < len {
                let (at, way) = self.runs[r].at(t);
                let h = self.height(at, base);
                if !(0.0..LOW).contains(&h) || !self.aside(at, 0.2) {
                    t += 0.3;
                    continue;
                }
                let along = facing(way);
                if d.chance(0.34) || blocks.is_empty() && d.chance(0.4) {
                    let want = if thick && d.chance(0.5) { d.f(1.8, 2.8) } else { d.f(1.0, 1.4) };
                    let q = d.by(at, 0.25);
                    self.pile(d, want, q, Some(along));
                    t += 0.9;
                    continue;
                }
                if !blocks.is_empty() {
                    for _ in 0..if thick { 2 } else { 1 } {
                        let (b, q) = (d.of(&blocks).clone(), d.by(at, 0.22));
                        let (rot, tint) = (along + d.gauss(28.0), (self.look.tint)(d.int(165, 225), 18));
                        self.put(&b, q, rot, 1.0, |p| {
                            p.tint = Some(tint);
                            p.ground = true;
                        });
                    }
                }
                t += 0.45;
            }
        }
    }

    /// Осыпь от очагов: у стены куча, дальше камни всё реже.
    fn rubble(&mut self, d: &mut Dice) {
        let (blocks, broken, bits) = (self.fam("ruin_block"), self.fam("ruin_block_broken"), self.fam("ruin_bit"));
        let mut done: Vec<(P, f32)> = Vec::new();
        for hit in self.hits.clone() {
            if self.buried(hit.at) {
                continue;
            }
            let a0 = hit.to[1].atan2(hit.to[0]);
            for (want, count, near, far) in [(3.2, 1, 0.0, 0.35), (2.2, (hit.rad * 0.8) as i32, 0.3, 0.8), (1.2, (hit.rad * 1.6) as i32, 0.4, 1.25)] {
                if hit.rad < 1.6 && want > 2.5 {
                    continue;
                }
                for _ in 0..count.max(1) {
                    let q = add(hit.at, ray(a0 + d.gauss(0.55)), d.f(near, far) * hit.rad);
                    if done.iter().any(|&(p, w)| gap(q, p) < (want + w) * 0.33) || !self.aside(q, want * 0.36) || !self.on_map(q, 0.0) {
                        continue;
                    }
                    done.push((q, want));
                    self.pile(d, want, q, None);
                }
            }
            for _ in 0..(hit.rad * 9.0) as i32 {
                let q = add(hit.at, ray(a0 + d.gauss(0.8)), d.gauss(0.85).abs() * hit.rad + 0.3);
                let from = if d.chance(0.5) { &blocks } else if d.chance(0.5) { &broken } else { &bits };
                if from.is_empty() || !self.on_map(q, 0.0) {
                    continue;
                }
                let (b, rot, tint) = (d.of(from).clone(), d.turn(), (self.look.tint)(d.int(185, 250), 10));
                self.put(&b, q, rot, 1.0, |p| {
                    p.tint = Some(tint);
                    p.ground = true;
                });
            }
        }
    }

    // ----- что ложится вдоль стен -----

    /// Поросль у подножия, гуще у низких стен. `of` — слоты с размером.
    fn feet(&mut self, d: &mut Dice, of: &[(&'static str, f32)], density: f32) {
        for r in 0..self.runs.len() {
            let (len, base, th) = (self.runs[r].len(), self.runs[r].base, self.runs[r].th);
            let mut t = d.f(0.0, 0.6);
            while t < len {
                let (at, way) = self.runs[r].at(t);
                t += d.f(0.25, 0.7);
                let patch = 0.5 + 0.5 * (at[0] * 1.3 + at[1] * 0.9).sin().powi(2);
                if self.height(at, base) < 0.0 || !d.chance(density * patch) {
                    continue;
                }
                let &(slot, scale) = d.of(of);
                let side = d.sign();
                let q = add(at, [-way[1] * side, way[0] * side], th / 2.0 + (0.12 + d.gauss(0.3)).abs());
                let f = self.fam(slot);
                if f.is_empty() || self.plan.areas.iter().any(|(f, r)| *r == Floor::Basin && f.has(q)) || self.plan.gaps.iter().any(|g| gap(q, g.0) < g.1 * 0.8) || self.busy.iter().any(|b| b.1 > 0.85 && gap(q, b.0) < b.1 * 0.85) || self.lanes.iter().any(|l| seg(q, l.0, l.1) < l.2 * 0.6) {
                    continue;
                }
                let (p, turn, k) = (d.of(&f).clone(), d.turn(), scale * d.f(0.8, 1.15));
                self.put(&p, q, turn, k, |p| p.ground = true);
            }
        }
    }

    /// Плющ по гребню: полосы вдоль стены, поверх кладки.
    fn climb(&mut self, d: &mut Dice, slot: &'static str, count: i32) {
        let f = self.fam(slot);
        let tall: Vec<Spot> = self.spots.iter().filter(|s| s.th > THIN && self.rise(s) > 0.35 && self.plan.gaps.iter().all(|g| gap(s.at, g.0) > g.1 * 0.9 + 0.3)).copied().collect();
        if f.is_empty() || tall.is_empty() {
            return;
        }
        for _ in 0..count {
            let p = d.of(&f).clone();
            let long = p.size[1] > p.size[0] * 1.3;
            // Проём плющ не занавешивает: закрытый зеленью вход читается глухой стеной.
            let bare = |s: &Spot| {
                let along: &[f32] = if long { &[-0.5, -0.25, 0.0, 0.25, 0.5] } else { &[0.0] };
                let wide = if long { 0.3 } else { p.size[0].max(p.size[1]) * 0.4 };
                along.iter().all(|t| self.plan.gaps.iter().all(|g| gap(add(s.at, s.way, p.size[1] * t), g.0) > g.1 / 2.0 + wide))
            };
            let Some(s) = (0..8).map(|_| *d.of(&tall)).find(|s| bare(s)) else { continue };
            let side = d.sign();
            let q = add(s.at, [-s.way[1] * side, s.way[0] * side], 0.22);
            let rot = if long { facing(s.way) + if d.chance(0.5) { 180.0 } else { 0.0 } + d.gauss(6.0) } else { d.turn() };
            self.put(&p, q, rot, 1.0, |q| q.layer = Some(map::ABOVE_WALLS));
        }
    }

    /// Намёт вдоль стены: кромки прямой стороной к кладке, гуще с наветренной стороны.
    fn skirt(&mut self, d: &mut Dice, slot: &'static str, density: f32) {
        let edges = self.pieces(slot);
        for r in 0..self.runs.len() {
            let (len, base, th) = (self.runs[r].len(), self.runs[r].base, self.runs[r].th);
            for side in [1.0, -1.0] {
                let mut t = d.f(0.0, 0.5);
                while t < len - 0.3 {
                    let run = &self.runs[r];
                    // На повороте прямая кромка торчала бы хордой.
                    let straight: Vec<&Piece> = edges.iter().filter(|p| p.l <= len - t + 0.25 && dot(run.at(t).1, run.at(t + p.l).1) > 0.93).collect();
                    if straight.is_empty() {
                        t += 0.5;
                        continue;
                    }
                    let p = (*d.of(&straight)).clone();
                    let (at, way) = run.at(t + p.l / 2.0);
                    let n = [-way[1] * side, way[0] * side];
                    let stands = [0.1, 0.5, 0.9].iter().all(|f| self.height(run.at(t + p.l * f).0, base) >= LOW);
                    let (keep, k) = (d.chance(density * (0.6 - 0.4 * dot(n, self.look.wind))), d.f(0.8, 1.1));
                    if stands && keep {
                        let off = th / 2.0 - 0.12 - (p.c[0] - p.w / 2.0) * k;
                        self.put(&p.pick, add(at, n, off), n[1].atan2(n[0]).to_degrees(), k, |q| {
                            q.shadow = Some(false);
                            q.ground = true;
                        });
                    }
                    t += p.l * d.f(0.65, 1.0);
                }
            }
        }
    }

    /// Куда занесло снега на гребни: пятнами, а не по всей стене.
    fn drifted([x, y]: P) -> f32 {
        (x * 0.7 + y * 0.5 + 1.0).sin() + 0.55 * (x * 1.9 - y * 1.6).sin()
    }

    /// Шапки на гребне: мелкие сугробы внахлёст, к концам полосы мельче.
    fn caps(&mut self, d: &mut Dice, slot: &'static str, from: f32, wide: f32, round: bool) {
        let caps = self.pieces(slot);
        if caps.is_empty() {
            return;
        }
        for r in 0..self.runs.len() {
            // Дуги и круглые башни — только шапками: прямые кромки на них не ложатся.
            if (self.runs[r].p.len() > 8) != round {
                continue;
            }
            let (len, base, th) = (self.runs[r].len(), self.runs[r].base, self.runs[r].th);
            let mut t = d.f(0.0, 0.2);
            while t < len {
                let at = self.runs[r].at(t).0;
                let q = Self::drifted(at) + 0.3 * (at[0] * 4.3 + at[1] * 3.9).sin() - from;
                if q > 0.0 && self.height(at, base) >= LOW {
                    let p = d.of(&caps).clone();
                    let k = (wide * th * (0.45 + 0.55 * (q * 1.6).min(1.0)) * d.f(0.85, 1.15) / p.w.max(p.l)).min(1.0);
                    let (at, turn) = (d.by(at, 0.035), d.turn());
                    self.put(&p.pick, at, turn, k, |q| {
                        q.layer = Some(map::ABOVE_WALLS);
                        q.shadow = Some(false);
                    });
                }
                t += 0.17;
            }
        }
    }

    /// Снег на гребне: кромки спина к спине, рваные края свисают на обе стороны; концы
    /// полос прикрыты шапками.
    fn crest(&mut self, d: &mut Dice, slot: &'static str, ends: &'static str) {
        let (edges, ends) = (self.pieces(slot), self.pieces(ends));
        let k = 0.9;
        for r in 0..self.runs.len() {
            let (len, base) = (self.runs[r].len(), self.runs[r].base);
            for side in [1.0, -1.0] {
                let mut t = d.f(0.0, 0.3);
                while t < len - 0.4 {
                    let run = &self.runs[r];
                    let fit: Vec<&Piece> = edges.iter().filter(|p| p.l * k <= len - t && dot(run.at(t).1, run.at(t + p.l * k).1) > 0.97).collect();
                    if fit.is_empty() {
                        t += 0.4;
                        continue;
                    }
                    let p = (*d.of(&fit)).clone();
                    let l = p.l * k;
                    let (at, way) = run.at(t + l / 2.0);
                    let n = [-way[1] * side, way[0] * side];
                    let stands = [0.05, 0.5, 0.95].iter().all(|f| self.height(run.at(t + l * f).0, base) >= LOW);
                    if stands && Self::drifted(at) > -0.45 {
                        self.put(&p.pick, add(at, n, -0.03 - (p.c[0] - p.w / 2.0) * k), n[1].atan2(n[0]).to_degrees(), k, |q| {
                            q.layer = Some(map::ABOVE_WALLS);
                            q.shadow = Some(false);
                        });
                        for g in [0.08, 0.2, 0.34, 0.5, 0.66, 0.8, 0.92] {
                            if ends.is_empty() {
                                break;
                            }
                            let e = d.of(&ends).clone();
                            let q = add(self.runs[r].at(t + l * (g + d.gauss(0.03))).0, n, 0.04);
                            let z = ((0.14 + 0.24 * (PI * g).sin()) * d.f(0.8, 1.25) / e.w.max(e.l)).min(1.0);
                            let turn = d.turn();
                            self.put(&e.pick, q, turn, z, |q| {
                                q.layer = Some(map::ABOVE_WALLS);
                                q.shadow = Some(false);
                            });
                        }
                    }
                    t += l * d.f(0.7, 0.95);
                }
            }
        }
    }

    /// Гряда у стены: кучи внахлёст вдоль неё, к концам ниже.
    fn ridge(&mut self, d: &mut Dice, slot: &'static str, a: P, b: P, size: (f32, f32), step: f32) {
        let heaps = self.pieces(slot);
        if heaps.is_empty() {
            return;
        }
        let run = Run::new(vec![a, b], 1.0, 1.0);
        let mut t = 0.0;
        while t <= run.len() {
            let (at, way) = run.at(t);
            let e = 0.45 + 0.55 * (PI * (t + 0.4) / (run.len() + 0.8)).sin();
            let p = d.of(&heaps).clone();
            let (q, rot, k) = (d.by(at, 0.08), facing(way) + if p.l >= p.w { 0.0 } else { 90.0 } + d.gauss(10.0), d.f(size.0, size.1) * e);
            self.put(&p.pick, q, rot, k, |q| q.ground = true);
            t += step * e;
        }
    }

    /// Гряды у наветренных стен, по одной на `per` клеток стены.
    fn ridges(&mut self, d: &mut Dice, slot: &'static str, per: f32, size: (f32, f32)) {
        let len: f32 = self.runs.iter().filter(|r| r.thick()).map(Run::len).sum();
        for _ in 0..(len / per) as i32 {
            for _ in 0..20 {
                let r = d.int(0, self.runs.len() as i32 - 1) as usize;
                let run = &self.runs[r];
                let l = d.f(1.8, 3.4);
                if !run.thick() || run.len() < l + 1.0 {
                    continue;
                }
                let t = d.f(0.5, run.len() - l - 0.5);
                let ((a, wa), (b, wb)) = (run.at(t), run.at(t + l));
                let side = if dot([-wa[1], wa[0]], self.look.wind) < 0.0 { 1.0 } else { -1.0 };
                let off = run.th / 2.0 + 0.3;
                let q = [add(a, [-wa[1] * side, wa[0] * side], off), add(b, [-wb[1] * side, wb[0] * side], off)];
                let base = run.base;
                if dot(wa, wb) < 0.97 || [a, b, mix(a, b, 0.5)].iter().any(|&p| self.height(p, base) < 0.3) || !q.iter().chain(&[mix(q[0], q[1], 0.5)]).all(|&p| self.free(p, 0.55)) {
                    continue;
                }
                self.ridge(d, slot, q[0], q[1], size, 0.6);
                break;
            }
        }
    }

    /// Бархан или намёт: вложенные полумесяцы тени, к вершине всё слабее.
    fn barkhan(&mut self, d: &mut Dice, at: P, rad: f32, angle: f32, level: f32) {
        let ph = d.f(0.0, 6.0);
        for i in 0..8 {
            let f = i as f32 / 7.0;
            let w = 0.14 + 0.52 * f;
            let (mut out, mut back) = (Vec::new(), Vec::new());
            for u in (-80..=80).step_by(8) {
                let u = u as f32;
                let r = rad * (1.0 + 0.05 * (u / 21.0 + ph).sin() + 0.03 * (u / 9.0 + ph * 2.0).sin());
                let v = ray(angle + u.to_radians());
                out.push(add(at, v, r));
                back.push(add(at, v, r * (1.0 - w * (u * 1.1).to_radians().cos())));
            }
            out.extend(back.into_iter().rev());
            self.shade(&out, level * (1.0 - 0.75 * f), 0.3);
        }
    }

    // ----- обвал -----

    /// Сколько стен стоит, держится низом, упало — доли без дверей и засыпанного.
    fn shares(&self) -> [f32; 3] {
        let mut n = [0usize; 3];
        for s in self.spots.iter().filter(|s| s.th > THIN && s.base > TALL) {
            let h = self.rise(s);
            if h >= 0.0 {
                n[if h >= TALL { 0 } else if h >= LOW { 1 } else { 2 }] += 1;
            }
        }
        let all = (n[0] + n[1] + n[2]).max(1) as f32;
        n.map(|v| v as f32 / all)
    }

    /// Укрытие: помещение и его угол, где стены по обе стороны стоят лучше всего.
    fn shelter(&self) -> Option<([f32; 4], P, f32)> {
        let mut best: Option<([f32; 4], P, f32)> = None;
        for r in self.plan.rooms.iter().filter(|r| r.shelter) {
            let a = r.area;
            for (x, y, sx, sy) in [(a[0], a[1], 1.0, 1.0), (a[2], a[1], -1.0, 1.0), (a[2], a[3], -1.0, -1.0), (a[0], a[3], 1.0, -1.0)] {
                let near: Vec<f32> = self.spots.iter().filter(|s| s.th > THIN && gap(s.at, [x, y]) < 4.2 && (s.at[0] - x) * sx > -0.7 && (s.at[1] - y) * sy > -0.7).map(|s| self.rise(s)).filter(|h| *h >= 0.0).collect();
                let sandy = [[1.0, 1.0], [2.5, 2.5], [4.4, 1.2], [1.2, 4.4], [4.4, 4.4]].iter().any(|k| self.bury.iter().any(|b| gap(b.0, [x + sx * k[0], y + sy * k[1]]) < b.1 * 1.1));
                if near.len() < 12 || sandy {
                    continue;
                }
                let h = near.iter().sum::<f32>() / near.len() as f32;
                if best.is_none_or(|b| h > b.2 + 0.02) {
                    best = Some((a, [sx, sy], h));
                }
            }
        }
        best
    }

    /// Обвал: много вариантов, остаётся тот, где и стоит, и лежит в меру, дверь не
    /// завалена и есть угол, где укрыться.
    fn collapse(&mut self, d: &mut Dice) {
        let thick: Vec<Spot> = self.spots.iter().filter(|s| s.th > THIN && s.base > 0.3).copied().collect();
        if thick.is_empty() {
            return;
        }
        let len = thick.len() as f32 * 0.25;
        let want = [0.80 - 0.42 * self.ruin, 0.06 + 0.32 * self.ruin];
        let count = ((len / 22.0 * (0.45 + 1.2 * self.ruin)).round() as i32).max(1);
        let fixed = self.hits.clone();
        let mut best: Option<(f32, Vec<Hit>)> = None;
        for _ in 0..TRIES {
            let mut hits = fixed.clone();
            for _ in 0..count {
                let s = *d.of(&thick);
                let rad = d.f(1.4, 3.4) * (0.8 + 0.4 * self.ruin);
                let n = [-s.way[1], s.way[0]];
                // Чаще стена валится наружу: изнутри её подпирали полы и своды.
                let out = if self.indoors(add(s.at, n, 0.9)) { [-n[0], -n[1]] } else { n };
                let to = if d.chance(0.75) { out } else { [-out[0], -out[1]] };
                let skew = d.gauss(0.35);
                let to = [to[0] * skew.cos() - to[1] * skew.sin(), to[0] * skew.sin() + to[1] * skew.cos()];
                hits.push(Hit { at: s.at, rad, force: d.f(1.1, 1.6), to });
            }
            self.hits = hits;
            let [tall, _, gone] = self.shares();
            let mut score = -(tall - want[0]).abs() * 3.0 - (gone - want[1]).abs() * 2.0;
            for (i, h) in self.hits.iter().enumerate() {
                // Очаги врозь: два рядом — одна большая дыра, остальное целёхонько.
                score -= self.hits[..i].iter().map(|o| (1.0 - gap(h.at, o.at) / (h.rad + o.rad)).max(0.0)).sum::<f32>() * 0.25;
            }
            // Парадный вход узнаётся: по бокам от него стоит кладка.
            if let Some(&(door, _)) = self.plan.entries.first() {
                let by: Vec<f32> = self.spots.iter().filter(|s| gap(s.at, door) < 3.4).map(|s| self.rise(s)).filter(|h| *h >= 0.0).collect();
                score += if by.is_empty() { 0.0 } else { by.iter().sum::<f32>() / by.len() as f32 * 0.6 };
            }
            score += self.shelter().map_or(-0.4, |s| s.2.min(0.85));
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, self.hits.clone()));
            }
        }
        self.hits = best.map_or(fixed, |b| b.1);
    }
}

/// Неровное пятно: круг с тремя волнами по краю.
fn blob(d: &mut Dice, at: P, rad: P, n: usize, rough: f32) -> Vec<P> {
    let ph = [0; 3].map(|_| d.f(0.0, TAU));
    (0..n)
        .map(|i| {
            let a = TAU * i as f32 / n as f32;
            let k = 1.0 + rough * (0.6 * (2.0 * a + ph[0]).sin() + 0.4 * (3.0 * a + ph[1]).sin() + 0.4 * (5.0 * a + ph[2]).sin());
            [at[0] + a.cos() * rad[0] * k, at[1] + a.sin() * rad[1] * k]
        })
        .collect()
}

fn in_poly(p: P, pts: &[P]) -> bool {
    let mut inside = false;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    inside
}

/// Поместится ли постройка по этому плану на карту `size`; нет — почему.
pub(super) fn fits(p: &Plan, size: [u32; 2]) -> Result<(), String> {
    choose(p, size, &mut Dice::new(&p.seed, "план")).map(|_| ())
}

/// Чем быть руинам на карте `size`: постройка, её рамка и поле вокруг. Не встаёт ни одна — отказ
/// с размером, которого хватит при любом зерне.
fn choose(p: &Plan, size: [u32; 2], d: &mut Dice) -> Result<(Building, [f32; 4], plans::Spare), String> {
    let place = p.options.ruin_place;
    let [w, h] = size.map(|v| v as f32);
    let kind = match p.options.ruin {
        RuinKind::Auto => {
            // Кто где строил: на лугу — монахи, на снежном рубеже — гарнизон, в песках — жрецы.
            let [monastery, outpost] = match place {
                RuinPlace::Meadow => [0.5, 0.8],
                RuinPlace::Snow => [0.3, 0.85],
                RuinPlace::Desert => [0.15, 0.5],
            };
            let roll = d.f(0.0, 1.0);
            if roll < monastery { RuinKind::Monastery } else if roll < outpost { RuinKind::Outpost } else { RuinKind::Temple }
        }
        k => k,
    };
    // Любой постройке на крохотной карте быть заставой: одинокая башня меньше всех.
    let small = |d: &mut Dice| (p.options.ruin == RuinKind::Auto).then(|| plans::choose(RuinKind::Outpost, place, [w, h], d)).flatten();
    plans::choose(kind, place, [w, h], d).or_else(|| small(d)).ok_or_else(|| {
        let least = match p.options.ruin {
            RuinKind::Temple => 10,
            RuinKind::Monastery => 9,
            RuinKind::Outpost | RuinKind::Auto => 8,
        };
        format!("руины не помещаются на карту {w}×{h}: нужно хотя бы {least}×{least}")
    })
}

/// Руины по плану: место и чем были — из настроек, `density` — насколько разрушено.
/// Возвращает, сколько в постройке было помещений.
pub(super) fn ruins(m: &mut Map, p: &Plan, marks: &mut super::wear::Marks, warn: &mut Vec<String>) -> usize {
    raise(m, p, marks, warn, false).0
}

/// Руины куском, без окрестностей: их вклеят в местность. Где вход и куда он смотрит.
pub(super) fn piece(m: &mut Map, p: &Plan, marks: &mut super::wear::Marks) -> Option<(P, P)> {
    raise(m, p, marks, &mut Vec::new(), true).1
}

fn raise(m: &mut Map, p: &Plan, marks: &mut super::wear::Marks, warn: &mut Vec<String>, guest: bool) -> (usize, Option<(P, P)>) {
    let place = p.options.ruin_place;
    let (w, h) = (m.width as f32, m.height as f32);
    m.shadows = Shadows { on: true, ..Shadows::default() };
    if m.scene_light.is_empty() {
        m.scene_light = "day".into();
        m.built_light = true;
    }
    let mut d = Dice::new(&p.seed, "план");
    let (plan, frame, spare) = match choose(p, [m.width, m.height], &mut d) {
        Ok(found) => found,
        Err(why) => {
            warn.push(why);
            let ground = match place {
                RuinPlace::Meadow => "ruin_meadow",
                RuinPlace::Snow => "ruin_snow",
                RuinPlace::Desert => "ruin_sand",
            };
            super::ground(m, ground);
            return (0, None);
        }
    };
    let runs: Vec<Run> = plan.walls.iter().map(|(p, base, th)| Run::new(p.clone(), *base, *th)).collect();
    let spots = runs.iter().flat_map(|r| (0..=(r.len() / 0.25) as usize).map(|i| { let (at, way) = r.at(i as f32 * 0.25); Spot { at, way, base: r.base, th: r.th } })).collect();
    let rooms = plan.rooms.len();
    let phase = [0; 4].map(|_| d.f(0.0, 9.0));
    let entry = plan.entries.first().copied();
    let mut s = Site { m, place, look: look(place), guest, w, h, plan, frame, runs, spots, hits: Vec::new(), bury: Vec::new(), pit: Vec::new(), phase, siege: None, home: None, road: Vec::new(), trails: Vec::new(), tracks: Vec::new(), stream: Vec::new(), pond: None, extra: Vec::new(), busy: Vec::new(), lanes: Vec::new(), ruin: p.options.density.clamp(0.0, 1.0), fams: HashMap::new(), mats: HashMap::new() };

    let mut d = Dice::new(&p.seed, "обвал");
    s.siege = s.breach(&mut d, spare);
    if place == RuinPlace::Desert {
        s.sandfall(&mut d, spare);
    }
    s.collapse(&mut d);
    s.settle();

    s.land(&mut Dice::new(&p.seed, "земля"), spare);
    s.shadows();
    s.footing(&mut Dice::new(&p.seed, "след"));
    s.masonry(&mut Dice::new(&p.seed, "кладка"));
    s.rubble(&mut Dice::new(&p.seed, "осыпь"));
    s.furnish(&mut Dice::new(&p.seed, "вещи"));
    s.people(&mut Dice::new(&p.seed, "люди"), spare);
    if !p.objects.is_empty() {
        s.asked(&mut Dice::new(&p.seed, "просьбы"), &p.objects, warn);
    }
    s.nature(&mut Dice::new(&p.seed, "природа"), spare);
    s.tidy(&p.objects.iter().filter_map(|n| plan::object_id(n).map(key)).collect::<Vec<_>>());
    s.m.prune();
    *marks = super::wear::Marks { gaps: s.plan.gaps, roads: Some(s.tracks), ..Default::default() };
    (rooms, entry)
}

/// Отрезки пересеклись. Лежащие вдоль одной прямой — нет, даже когда касаются.
fn crosses((a, b): (P, P), (c, d): (P, P)) -> bool {
    let side = |o: P, p: P, q: P| (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0]);
    let (p, q) = (side(a, b, c), side(a, b, d));
    (p - q).abs() > 1e-5 && p * q <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0
}

/// Куда дотянуть конец стены `end` (перед ним — `prev`), чтобы он сошёлся с соседней: прямо, а
/// когда сосед чуть в стороне (стена переходит в полукруг) — до ближайшей его точки. Зазор
/// не больше `reach`. Уже сошлись или впереди пусто — никуда.
///
/// Линия заходит за соседа на волосок ([`PAST`]): стык встык Foundry округлил бы до щёлки, и взгляд
/// прошёл бы сквозь угол.
fn abut(end: P, prev: P, reach: f32, others: &[(P, P)]) -> Option<P> {
    const PAST: f32 = 0.02;
    let l = gap(end, prev).max(1e-3);
    let way = [(end[0] - prev[0]) / l, (end[1] - prev[1]) / l];
    let ahead = |t: f32| add(end, way, t);
    let meets = |from: f32, to: f32| others.iter().any(|&o| crosses((ahead(from), ahead(to)), o));
    let tips = others.iter().any(|o| gap(o.0, end).min(gap(o.1, end)) < 0.002);
    if tips || meets(-l.min(0.3), -0.5 * PAST) {
        return None;
    }
    let straight = (1..).map(|i| i as f32 * PAST).take_while(|t| *t <= reach).find(|t| meets(-0.5 * PAST, *t)).map(|t| ahead(t + PAST));
    straight.or_else(|| {
        // Ближайшая точка соседа; `true` — конец его отрезка: там линии сойдутся точка в точку.
        let foot = |&(a, b): &(P, P)| {
            let v = [b[0] - a[0], b[1] - a[1]];
            let t = dot([end[0] - a[0], end[1] - a[1]], v) / dot(v, v).max(1e-6);
            (add(a, v, t.clamp(0.0, 1.0)), !(0.0..=1.0).contains(&t))
        };
        let near = |q: P| {
            let d = gap(q, end);
            1e-4 < d && d <= reach && (d < 2.0 * PAST || dot([q[0] - end[0], q[1] - end[1]], way) >= 0.5 * d)
        };
        let (q, corner) = others.iter().map(foot).filter(|(q, _)| near(*q)).min_by(|p, q| gap(p.0, end).total_cmp(&gap(q.0, end)))?;
        Some(if corner { q } else { add(q, [q[0] - end[0], q[1] - end[1]], PAST / gap(q, end)) })
    })
}

/// Куски стены по замерам её высоты через `step` (0 — пролом, 1 — низкая, 2 — высокая): откуда,
/// докуда и низкая ли. Высокий и низкий кусок стоят встык, огрызок достаётся соседу: щель между
/// ними пропустила бы фишку сквозь целую кладку. До обрыва кусок не доходит — там край из камней.
/// Парапет (`thick` — нет) низкий, как бы цел он ни был: через него видно.
fn strips(state: &[u8], step: f32, thick: bool) -> Vec<(f32, f32, bool)> {
    const EDGE: f32 = 0.22;
    const STUB: f32 = 0.3;
    let (n, at) = (state.len(), |i: usize| step * i as f32);
    let mut out: Vec<(f32, f32, bool)> = Vec::new();
    let mut i = 0;
    while i < n {
        let end = i + state[i..].iter().take_while(|s| **s > 0).count();
        if end == i {
            i += 1;
            continue;
        }
        let (a, b) = (at(i) + if i > 0 { EDGE } else { 0.0 }, at(end - 1) - if end < n { EDGE } else { 0.0 });
        if b - a > STUB {
            let first = out.len();
            let mut k = i;
            while k < end {
                let low = |k: usize| state[k] == 1 || !thick;
                let next = k + (k..end).take_while(|&q| low(q) == low(k)).count();
                let (p, q) = (at(k).max(a), if next < end { at(next).min(b) } else { b });
                match out[first..].last_mut() {
                    _ if q <= p => {}
                    // Начали с огрызка — он становится таким же, как сосед.
                    Some(l) if l.1 - l.0 <= STUB => *l = (l.0, q, low(k)),
                    Some(l) if l.2 == low(k) || q - p <= STUB => l.1 = q,
                    _ => out.push((p, q, low(k))),
                }
                k = next;
            }
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Kind, Options};

    fn each(sizes: &[[u32; 2]], seeds: &[&str], mut f: impl FnMut(&str, &Map, &Report)) {
        for place in RuinPlace::ALL {
            for ruin in RuinKind::ALL {
                for &size in sizes {
                    for (k, seed) in seeds.iter().enumerate() {
                        let o = Options { kind: Kind::Ruins, ruin_place: place, ruin, seed: (*seed).into(), density: [0.5, 0.0, 1.0][k % 3], ..Default::default() };
                        let mut m = Map::new(size[0], size[1]);
                        let r = build(&mut m, &Plan::random(&o, size), 0, Palette::builtin()).unwrap();
                        f(&format!("{place:?}/{ruin:?} {size:?} {seed}"), &m, &r);
                    }
                }
            }
        }
    }

    /// День остаётся при руинах: подземелье на той же карте снова тёмное. Выбранное человеком — его.
    #[test]
    fn daylight_goes_away_with_the_ruins() {
        let lit = |m: &mut Map, kind| {
            let p = Plan::random(&Options { kind, seed: "свет".into(), ..Default::default() }, [30, 24]);
            build(m, &p, 0, Palette::builtin()).unwrap();
            m.scene_light.clone()
        };
        let mut m = Map::new(30, 24);
        assert_eq!([Kind::Ruins, Kind::Ruins, Kind::Dungeon].map(|k| lit(&mut m, k)), ["day", "day", ""]);
        m.scene_light = "dark".into();
        assert_eq!([Kind::Ruins, Kind::Dungeon].map(|k| lit(&mut m, k)), ["dark", "dark"]);
    }

    /// Готовая карта проходит свою же «Проверку»: ничего не свисает, не слиплось и не заткнуло проход.
    #[test]
    fn ruins_pass_the_map_check() {
        each(&[[42, 32], [24, 24], [80, 20], [12, 10]], &["а", "б", "в"], |name, m, r| {
            assert!(r.warnings.is_empty() && r.count > 0, "{name}: {:?}", r.warnings);
            assert!(!m.walls.is_empty(), "{name}: ни одной стены");
            let bad: Vec<String> = super::super::dungeon::audit(m, &[]).into_iter().map(|i| i.text).collect();
            assert!(bad.is_empty(), "{name}:\n{}", bad.join("\n"));
        });
    }

    /// Глухих комнат нет: с поля можно войти в каждый закуток за стенами.
    #[test]
    fn every_room_of_ruins_opens_to_the_field() {
        const STEP: f32 = 0.25;
        each(&[[42, 32], [28, 30]], &["г", "д", "е"], |name, m, _| {
            let (w, h) = ((m.width as f32 / STEP) as usize, (m.height as f32 / STEP) as usize);
            let at = |i: usize| [(i % w) as f32 * STEP + STEP / 2.0, (i / w) as f32 * STEP + STEP / 2.0];
            let mut shut = vec![false; w * h];
            for (a, b) in m.walls.iter().flat_map(|l| l.points.windows(2).map(|p| (p[0], p[1]))) {
                let cell = |v: f32, n: usize| ((v / STEP).max(0.0) as usize).min(n - 1);
                for y in cell(a[1].min(b[1]) - 0.5, h)..=cell(a[1].max(b[1]) + 0.5, h) {
                    for x in cell(a[0].min(b[0]) - 0.5, w)..=cell(a[0].max(b[0]) + 0.5, w) {
                        shut[y * w + x] |= seg(at(y * w + x), a, b) < 0.4;
                    }
                }
            }
            let mut queue: Vec<usize> = (0..w * h).filter(|i| !shut[*i] && (i % w == 0 || i / w == 0 || i % w == w - 1 || i / w == h - 1)).collect();
            queue.iter().for_each(|&i| shut[i] = true);
            while let Some(i) = queue.pop() {
                let near = [(i % w > 0).then(|| i - 1), (i % w + 1 < w).then_some(i + 1), i.checked_sub(w), (i + w < w * h).then_some(i + w)];
                for k in near.into_iter().flatten() {
                    if !shut[k] {
                        shut[k] = true;
                        queue.push(k);
                    }
                }
            }
            let left: Vec<P> = (0..w * h).filter(|i| !shut[*i]).map(at).collect();
            assert!((left.len() as f32) * STEP * STEP < 1.0, "{name}: заперто {} точек, например {:?}", left.len(), left[0]);
        });
    }

    /// Места и постройки не похожи друг на друга, а карте теснее девяти клеток — честный отказ.
    #[test]
    fn places_and_buildings_differ_and_a_tiny_map_is_refused() {
        let mut seen: Vec<(String, String)> = Vec::new();
        each(&[[42, 32]], &["ж"], |name, m, _| {
            let json = m.to_json();
            if !name.contains("Auto") {
                assert!(seen.iter().all(|s| s.1 != json), "{name} как {:?}", seen.iter().map(|s| &s.0).collect::<Vec<_>>());
                seen.push((name.to_owned(), json));
            }
        });
        assert_eq!(seen.len(), 9);
        each(&[[4, 4]], &["з"], |name, m, r| {
            assert!(r.count == 0 && r.warnings.len() == 1 && !m.terrain.is_empty(), "{name}: {} {:?}", r.count, r.warnings);
        });
        // Спросить о месте до сборки — то же, что построить: программа по ответу не стирает карту.
        for ruin in RuinKind::ALL {
            for size in [[4, 4], [7, 20], [8, 8], [9, 9], [20, 20]] {
                for seed in ["1", "2", "3"] {
                    let p = Plan::random(&Options { kind: Kind::Ruins, ruin, seed: seed.into(), ..Default::default() }, size);
                    let mut m = Map::new(size[0], size[1]);
                    let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
                    assert_eq!(super::super::has_room(&p, size).err(), r.warnings.first().filter(|_| r.count == 0).cloned(), "{ruin:?} {size:?} {seed}");
                }
            }
        }
        // Отказ называет размер, которого хватит при любом зерне: храму 10×10, монастырю 9×9, прочим 8×8.
        each(&[[8, 8], [9, 9], [10, 10]], &["и", "к", "л", "м", "н", "о", "п", "р", "с", "т", "у", "ф"], |name, m, r| {
            let least = if name.contains("Temple") { 10 } else if name.contains("Monastery") { 9 } else { 8 };
            assert!(m.width < least || r.count > 0 && r.warnings.is_empty(), "{name}: {:?}", r.warnings);
            if r.count == 0 {
                assert!(r.warnings[0].ends_with(&format!("{least}×{least}")), "{name}: {:?}", r.warnings);
            }
        });
    }

    /// Стена, которая примыкает к другой, доходит до неё и линией: в углу нет просвета.
    #[test]
    fn walls_that_abut_leave_no_slit_in_the_corner() {
        each(&[[42, 32], [44, 34], [28, 30], [14, 14]], &["х", "ц", "ч", "ш"], |name, m, _| {
            for (i, w) in m.walls.iter().enumerate() {
                let others: Vec<(P, P)> = m.walls.iter().enumerate().filter(|o| o.0 != i).flat_map(|o| o.1.points.windows(2).map(|s| (s[0], s[1]))).collect();
                let p = &w.points;
                for (end, prev) in [(p[0], p[1]), (p[p.len() - 1], p[p.len() - 2])] {
                    assert!(abut(end, prev, TOUCH, &others).is_none(), "{name}: просвет у {end:?}");
                }
            }
        });
        let wall = [([0.0, 0.0], [4.0, 0.0])];
        assert_eq!(abut([2.0, 0.4], [2.0, 3.0], JOINT, &wall).map(|q| q[1] < 0.0 && q[1] > -0.1), Some(true));
        assert_eq!(abut([2.0, -0.03], [2.0, 3.0], JOINT, &wall), None, "уже сошлись");
        let row = [([0.0, 0.0], [0.5, 0.0]), ([0.5, 0.0], [3.0, 0.0])];
        assert_eq!(abut([0.0, 0.0], [-2.0, 0.0], JOINT, &row), None, "торец к торцу — не ложится поверх соседа");
        for d in [0.0, 0.02] {
            assert_eq!(abut([2.0, d], [2.0, 3.0], JOINT, &wall).map(|q| q[1] < -0.01), Some(true), "щёлка в волос: {d}");
        }
        assert_eq!(abut([-0.02, 0.2], [-0.02, 3.0], JOINT, &wall), Some([0.0, 0.0]), "мимо торца соседа — в его угол");
        assert_eq!(abut([2.0, 0.9], [2.0, 3.0], JOINT, &wall), None, "обрушенный конец не дотягивается");
        assert_eq!(abut([2.0, 0.4], [0.0, 0.4], JOINT, &wall), None, "сосед сбоку");
        assert_eq!(abut([-0.4, 0.3], [-2.0, 0.6], JOINT, &wall), Some([0.0, 0.0]), "стена переходит в соседа под углом");
    }

    /// Устоявшая стена — без щелей, где бы ни менялась её высота: между обрывами куски идут встык.
    /// Все сочетания девяти замеров подряд.
    #[test]
    fn a_standing_wall_has_no_slits_where_its_height_changes() {
        for code in 0..3usize.pow(9) {
            let state: Vec<u8> = (0..9).map(|i| (code / 3usize.pow(i) % 3) as u8).collect();
            for thick in [true, false] {
                let got = strips(&state, 0.25, thick);
                // Участки без единого пролома: от края до края, у обрыва — отступ на камни.
                let mut want: Vec<(f32, f32)> = Vec::new();
                let mut i = 0;
                while i < 9 {
                    let j = (i..9).take_while(|&k| state[k] > 0).last();
                    if let Some(j) = j {
                        let (a, b) = (i as f32 * 0.25 + if i > 0 { 0.22 } else { 0.0 }, j as f32 * 0.25 - if j < 8 { 0.22 } else { 0.0 });
                        if b - a > 0.3 {
                            want.push((a, b));
                        }
                    }
                    i = j.map_or(i, |j| j) + 1;
                }
                let mut whole: Vec<(f32, f32)> = Vec::new();
                for &(a, b, low) in &got {
                    assert!(b - a > 0.3 && (low || thick), "{state:?} {thick}: {got:?}");
                    match whole.last_mut() {
                        Some(l) if l.1 == a => l.1 = b,
                        _ => whole.push((a, b)),
                    }
                }
                assert_eq!(whole, want, "{state:?} {thick}: {got:?}");
                assert!(thick || got.len() == want.len(), "парапет не рвётся: {state:?} {got:?}");
            }
        }
    }
}
