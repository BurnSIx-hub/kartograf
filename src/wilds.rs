//! Местность: кусок края с дорогой, рекой, обрывами и местами, ради которых по нему идут, —
//! хутор, руины, логово, стоянка, капище. Порядок — от замысла к сценам: сперва высоты, по ним
//! течёт река, на них ищутся места, между местами ложатся тропы, и уже под тропы правится земля:
//! съезды через обрывы, ровные поляны. Потом в местах ставятся сцены (`wilds_scenes.rs`), а лес
//! растёт в том, что осталось.
//!
//! Замыслов пробуется несколько, строится лучший ([`Draft::score`]): дешёвые — без единого
//! предмета, одни высоты и линии.

use super::quarter;
use super::ruins::{Dice, add, dot, gap, mix, ray};
use super::*;
use crate::plan::Host;
use crate::relief::{CLIFF, Relief, fbm, noise};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::f32::consts::{PI, TAU};

pub(super) use scenes::tidy;

#[path = "wilds_river.rs"]
pub(super) mod river;
#[path = "wilds_scenes.rs"]
mod scenes;

type P = [f32; 2];

/// Сколько замыслов примеряется; на большой карте — вдвое меньше.
const TRIES: usize = 10;
/// Круче этого дорога не идёт: подъём в клетках на клетку пути.
const CLIMB: f32 = 0.4;
/// Дальше этого от своей линии дорога землю не трогает, клетки.
const VERGE: f32 = 5.0;
/// Ширина дома и двора на хуторе.
const HOME: i32 = 7;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Что на местности стоит.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum What {
    Farm,
    Ruin,
    Den,
    /// Лагерь: чей.
    Camp(Host),
    Shrine,
    Logging,
    Graves,
    /// Разбитый воз у дороги.
    Wreck,
    Fishing,
    Bog,
}

impl What {
    /// Во что место ценится, когда выбирают замысел.
    fn worth(self) -> f32 {
        match self {
            What::Farm | What::Ruin => 3.0,
            What::Den => 2.5,
            What::Camp(h) => if rough(h) { 2.5 } else { 2.0 },
            What::Shrine => 2.0,
            _ => 1.5,
        }
    }

    /// Радиус поляны.
    fn reach(self) -> f32 {
        match self {
            What::Camp(h) => match h {
                Host::Auto | Host::Travelers => 5.0,
                Host::Hunters => 6.0,
                Host::Goblins => 6.8,
                Host::Bandits => 7.0,
                Host::Merchants => 7.6,
                Host::Soldiers => 8.2,
            },
            What::Den | What::Shrine | What::Bog => 4.4,
            What::Logging => 4.6,
            What::Graves => 4.2,
            What::Fishing => 3.8,
            What::Wreck => 2.6,
            What::Farm | What::Ruin => 7.0,
        }
    }

    /// Где на поляне кончается тропа, клеток от середины: у костра, у калитки, у края топи.
    fn end(self) -> f32 {
        match self {
            What::Den => 1.2,
            What::Graves => 2.5,
            What::Bog => 4.0,
            What::Fishing => 1.6,
            _ => 2.1,
        }
    }

    /// К нему ведёт тропа. Топь никому не нужна, а воз и так у дороги.
    fn trail(self) -> bool {
        !matches!(self, What::Bog | What::Wreck)
    }
}

/// Лихой народ: от дороги держится подальше.
fn rough(h: Host) -> bool {
    matches!(h, Host::Bandits | Host::Goblins)
}

/// Место: где, какой поляной и куда открыто.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub what: What,
    pub at: P,
    /// Половина сторон; у круглого обе — радиус.
    pub half: P,
    pub round: bool,
    /// Сторона, с которой приходят.
    pub face: P,
    /// Она же номером: 0 — север, 1 — восток, 2 — юг, 3 — запад. Только у построек.
    pub side: i32,
    /// Насколько вход в стороне от середины и насколько он в глубине участка.
    shift: P,
    deep: f32,
    /// Где у логова скала.
    pub back: Option<P>,
    /// Насколько далеко от въездов на карту, 0…1: дальше — опаснее и богаче.
    pub far: f32,
}

impl Place {
    fn round(what: What, at: P) -> Self {
        let r = what.reach();
        Self { what, at, half: [r, r], round: true, face: [0.0, 1.0], side: 2, shift: [0.0; 2], deep: r - what.end(), back: None, far: 0.5 }
    }

    /// Насколько точка за краем поляны; внутри — меньше нуля.
    pub fn out(&self, q: P) -> f32 {
        if self.round {
            return gap(q, self.at) - self.half[0];
        }
        let d = [(q[0] - self.at[0]).abs() - self.half[0], (q[1] - self.at[1]).abs() - self.half[1]];
        d[0].max(0.0).hypot(d[1].max(0.0)) + d[0].max(d[1]).min(0.0)
    }

    pub fn reach(&self) -> f32 {
        if self.round { self.half[0] } else { self.half[0].hypot(self.half[1]) * 0.86 }
    }

    /// Куда приходит тропа: сразу за краем поляны.
    fn gate(&self) -> P {
        let far = if self.round { self.half[0] } else if self.face[0].abs() > 0.5 { self.half[0] } else { self.half[1] };
        add(add(self.at, self.face, far + 0.5), self.shift, 1.0)
    }

    /// Где тропа кончается: у двери, а на поляне — чуть за краем.
    fn inner(&self) -> P {
        add(self.gate(), self.face, -0.5 - self.deep)
    }
}

/// Готовая постройка, под которую ищется место: размер и куда выходит дверь.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lot {
    half: P,
    face: P,
    side: i32,
    shift: P,
    deep: f32,
}

#[derive(Clone, Debug)]
struct Road {
    points: Vec<P>,
    width: f32,
}

/// Крупная форма земли.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    /// Склон: обрыв-другой поперёк карты.
    Slope,
    /// Холм с плоской вершиной.
    Hill,
    /// Лощина: по дну река, по бокам высокие берега.
    Gorge,
    /// Гряда с перевалом.
    Ridge,
}

/// Форма на карте: поворот, середина, высоты уступов и где они проходят.
struct Shape {
    form: Form,
    turn: f32,
    mid: P,
    steps: [f32; 2],
    cut: [f32; 2],
    /// Где перевал.
    pass: f32,
    sway: f32,
    hills: f32,
    /// Уступов нет вовсе: одни пологие холмы.
    gentle: bool,
    seeds: [u32; 4],
}

impl Shape {
    fn new(d: &mut Dice, [w, h]: P, form: Form, gentle: bool) -> Self {
        let turn = d.int(0, 3) as f32 * TAU / 4.0 + d.f(-0.38, 0.38);
        let half = (w / 2.0 * turn.sin()).abs() + (h / 2.0 * turn.cos()).abs();
        let side = w.min(h);
        // Чем карта больше, тем выше может быть уступ.
        let most = if gentle { 2 } else if side < 30.0 { 3 } else { 4 };
        let step = |d: &mut Dice| d.int(if gentle { 1 } else { 2 }, most) as f32;
        let (a, b) = (step(d), step(d));
        let mut mid = [w / 2.0, h / 2.0];
        let (steps, cut) = match form {
            Form::Slope => ([a, if half > 14.0 { b } else { 0.0 }], [-half * d.f(0.05, 0.3), half * d.f(0.35, 0.55)]),
            Form::Hill => {
                mid = add(mid, ray(d.f(0.0, TAU)), side * 0.2);
                let r = side * d.f(0.25, 0.32);
                ([a, if r > 8.5 && !gentle { 2.0 } else { 0.0 }], [r, r * 0.5])
            }
            Form::Gorge => ([a, if d.chance(0.7) { b } else { 1.0 }], [(half * d.f(0.24, 0.34)).max(6.0), (half * d.f(0.24, 0.34)).max(6.0)]),
            Form::Ridge => {
                mid = add(mid, ray(turn + TAU / 4.0), half * d.f(-0.3, 0.3));
                ([a, 0.0], [half * d.f(0.2, 0.28), 0.0])
            }
        };
        let long = (w / 2.0 * turn.cos()).abs() + (h / 2.0 * turn.sin()).abs();
        let pass = long * d.f(-0.45, 0.45);
        let seeds = [0; 4].map(|_| d.int(0, 1 << 24) as u32);
        Self { form, turn, mid, steps, cut, pass, sway: half * 0.42, hills: if gentle { 1.9 } else { 0.8 }, gentle, seeds }
    }

    fn height(&self, q: P) -> f32 {
        let r = [q[0] - self.mid[0], q[1] - self.mid[1]];
        let (s, c) = self.turn.sin_cos();
        let (u, v) = (r[0] * c + r[1] * s, r[1] * c - r[0] * s);
        let bend = (fbm(q, 13.0, self.seeds[0]) - 0.5) * 2.0 * self.sway + (noise(q[0] * 0.9, q[1] * 0.9, self.seeds[1]) - 0.5) * 0.9;
        let v = v + bend;
        // Обрыв не сплошной: местами уступ расплывается в склон, по которому можно подняться.
        let open = smooth(0.52, 0.6, fbm(q, 9.0, self.seeds[2]));
        let width = if self.gentle { 5.5 } else { 0.35 + open * 4.2 };
        let up = |sd: f32| smooth(-width, width, sd);
        let z = match self.form {
            Form::Slope => self.steps[0] * up(v - self.cut[0]) + self.steps[1] * up(v - self.cut[1]),
            Form::Hill => {
                let far = (u * 0.85).hypot(v - bend) + bend * 0.6;
                self.steps[0] * up(self.cut[0] - far) + self.steps[1] * up(self.cut[1] - far)
            }
            Form::Gorge if v > 0.0 => self.steps[0] * up(v - self.cut[0]),
            Form::Gorge => self.steps[1] * up(-v - self.cut[1]),
            Form::Ridge => {
                let gate = (-((u - self.pass) / 4.8).powi(2)).exp();
                self.steps[0] * up(self.cut[0] - v.abs()) * (1.0 - 0.92 * gate)
            }
        };
        z + (fbm(q, 13.0, self.seeds[3]) - 0.5) * 2.0 * self.hills
    }
}

/// Пути по клеткам от начал: во что обошлось дойти и откуда пришли.
struct Walk {
    cost: Vec<f32>,
    from: Vec<usize>,
}

impl Walk {
    /// Клетки от `end` к началу.
    fn trace(&self, end: usize) -> Vec<usize> {
        let mut out = vec![end];
        while self.from[out[out.len() - 1]] != usize::MAX {
            out.push(self.from[out[out.len() - 1]]);
        }
        out
    }
}

/// Замысел: высоты, река, места и дороги.
struct Draft {
    size: P,
    w: usize,
    h: usize,
    land: Relief,
    hills: Hills,
    /// Линия реки и ширина воды.
    river: Option<(Vec<P>, f32)>,
    places: Vec<Place>,
    /// Первая — большая дорога.
    roads: Vec<Road>,
    /// Вязкость земли: ею дороги и реки виляют и там, где ровно.
    rough: Vec<f32>,
    /// Карта одного лагеря ([`Kind::Camp`]).
    camp: bool,
}

/// Река для [`square_crossing`] и расстояний — без красок.
fn bare_stream(line: &[P], width: f32) -> Stream {
    let strip = |width: f32| Path { points: line.to_vec(), material: 0, width, soft: 0.0, rough: 0.0, along: false };
    Stream { bank: strip(width + 1.6), water: strip(width), deep: strip(1.0) }
}

/// Насколько точки маски дальше края ближайшей из линий (линия и половина её ширины); дальше
/// `reach` не считается.
fn margins(w: usize, h: usize, lines: &[(Vec<P>, f32)], reach: f32) -> Vec<f32> {
    let res = mask::RES as f32;
    let mut out = vec![f32::INFINITY; w * h];
    for (line, half) in lines {
        let n = ((reach + half) * res).ceil() as isize;
        for c in line {
            let (ci, cj) = ((c[0] * res) as isize, (c[1] * res) as isize);
            for j in (cj - n).max(0)..=(cj + n).min(h as isize - 1) {
                for i in (ci - n).max(0)..=(ci + n).min(w as isize - 1) {
                    let d = gap(mask::sample_pos(i, j), *c) - half;
                    let k = j as usize * w + i as usize;
                    if d < out[k] {
                        out[k] = d;
                    }
                }
            }
        }
    }
    out
}

/// Клетки пути — в редкие вершины плавной линии: лесенка по сетке уходит.
fn thin(line: &[P]) -> Vec<P> {
    if line.len() < 3 {
        return line.to_vec();
    }
    // Сперва сгладить: каждая точка — к середине соседей.
    let mut s = line.to_vec();
    for _ in 0..3 {
        for i in 1..s.len() - 1 {
            s[i] = mix(s[i], mix(s[i - 1], s[i + 1], 0.5), 0.6);
        }
    }
    let mut out = vec![s[0]];
    for (i, &q) in s.iter().enumerate().skip(1) {
        if gap(q, out[out.len() - 1]) >= 3.0 && gap(q, s[s.len() - 1]) >= 1.6 || i == s.len() - 1 {
            out.push(q);
        }
    }
    out
}

impl Draft {
    fn node(&self, q: P) -> usize {
        let x = (q[0].max(0.0) as usize).min(self.w - 1);
        let y = (q[1].max(0.0) as usize).min(self.h - 1);
        y * self.w + x
    }

    fn pos(&self, k: usize) -> P {
        [(k % self.w) as f32 + 0.5, (k / self.w) as f32 + 0.5]
    }

    /// До края карты.
    fn edge(&self, q: P) -> f32 {
        q[0].min(q[1]).min(self.size[0] - q[0]).min(self.size[1] - q[1])
    }

    fn spread(&self, starts: &[usize], price: &dyn Fn(usize, usize, f32) -> f32) -> Walk {
        let n = self.w * self.h;
        let mut walk = Walk { cost: vec![f32::INFINITY; n], from: vec![usize::MAX; n] };
        let mut heap = BinaryHeap::new();
        let key = |c: f32| (c * 512.0) as u64;
        for &s in starts {
            walk.cost[s] = 0.0;
            heap.push(Reverse((0u64, s)));
        }
        while let Some(Reverse((c, a))) = heap.pop() {
            if c > key(walk.cost[a]) {
                continue;
            }
            let (x, y) = ((a % self.w) as isize, (a / self.w) as isize);
            for (dx, dy, len) in [(1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0), (1, 1, 1.414), (-1, 1, 1.414), (1, -1, 1.414), (-1, -1, 1.414)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w as isize || ny >= self.h as isize {
                    continue;
                }
                let b = ny as usize * self.w + nx as usize;
                let cost = walk.cost[a] + price(a, b, len) * len;
                if cost < walk.cost[b] - 1e-3 {
                    walk.cost[b] = cost;
                    walk.from[b] = a;
                    heap.push(Reverse((key(cost), b)));
                }
            }
        }
        walk
    }

    /// Клетки края карты: запад, север, восток, юг, — без углов.
    fn border(&self, side: usize) -> Vec<usize> {
        let (w, h) = (self.w, self.h);
        let run = |n: usize| (n * 3 / 20).max(1)..(n - (n * 3 / 20).max(1));
        match side {
            0 => run(h).map(|y| y * w).collect(),
            1 => run(w).collect(),
            2 => run(h).map(|y| y * w + w - 1).collect(),
            _ => run(w).map(|x| (h - 1) * w + x).collect(),
        }
    }

    /// Точка за краем карты напротив клетки края.
    fn beyond(&self, k: usize, far: f32) -> P {
        let q = self.pos(k);
        let (x, y) = (k % self.w, k / self.w);
        if x == 0 {
            [-far, q[1]]
        } else if x == self.w - 1 {
            [self.size[0] + far, q[1]]
        } else if y == 0 {
            [q[0], -far]
        } else {
            [q[0], self.size[1] + far]
        }
    }

    /// Русло: от края до края по самым низким местам. `want` — вдоль какой стороны карты.
    fn flow(&mut self, d: &mut Dice, want: River, axis: Option<f32>) {
        let z: Vec<f32> = (0..self.w * self.h).map(|k| self.land.at(self.pos(k))).collect();
        let lo = z.iter().copied().fold(f32::INFINITY, f32::min);
        let [w, h] = self.size;
        // У заданной стороны река держится своей трети.
        let band = |q: P| match want {
            River::North => (q[1] - h * 0.24).abs() / h,
            River::South => (q[1] - h * 0.76).abs() / h,
            River::West => (q[0] - w * 0.24).abs() / w,
            River::East => (q[0] - w * 0.76).abs() / w,
            _ => 0.0,
        };
        let sides: Vec<(usize, usize)> = match want {
            River::North | River::South => vec![(0, 2)],
            River::West | River::East => vec![(1, 3)],
            _ => vec![(0, 2), (1, 3), (0, 1), (1, 2), (2, 3), (3, 0)],
        };
        let price = |_: usize, b: usize, _: f32| {
            let q = self.pos(b);
            0.7 + 1.8 * (z[b] - lo) + self.rough[b] * 2.2 + band(q) * 14.0 + (4.0 - self.edge(q)).max(0.0) * 0.8
        };
        let mut best: Option<(f32, Vec<usize>)> = None;
        for (a, b) in sides {
            // Концы — в низинах своих сторон; у лощины — там, где она выходит к краю.
            let end = |side: usize| {
                let along = axis.map(|t| ray(t));
                self.border(side).into_iter().min_by(|&i, &j| {
                    let v = |k: usize| {
                        let q = self.pos(k);
                        let off = along.map_or(0.0, |u| ((q[1] - h / 2.0) * u[0] - (q[0] - w / 2.0) * u[1]).abs() * 0.15);
                        z[k] + self.rough[k] * 1.4 + band(q) * 10.0 + off
                    };
                    v(i).total_cmp(&v(j))
                })
            };
            let (Some(s), Some(t)) = (end(a), end(b)) else { continue };
            let length = gap(self.pos(s), self.pos(t));
            if length < w.min(h) * 0.8 {
                continue;
            }
            let walk = self.spread(&[s], &price);
            // Угол срезать дешевле, чем пройти карту насквозь: длина в цену не входит.
            let cost = walk.cost[t] / length + d.f(0.0, 0.7) + if (a + b) % 2 == 1 { 0.5 } else { 0.0 };
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, walk.trace(t)));
            }
        }
        let Some((_, nodes)) = best else { return };
        let mut line: Vec<P> = nodes.iter().map(|&k| self.pos(k)).collect();
        line.insert(0, self.beyond(nodes[0], 1.6));
        line.push(self.beyond(nodes[nodes.len() - 1], 1.6));
        let width = (w.min(h) * 0.1).clamp(4.0, 5.4);
        self.river = Some((thin(&line), width));
        self.sink();
    }

    /// Река — на одном уровне по всей длине: вода не перетекает через уступы.
    fn sink(&mut self) {
        let Some((line, width)) = &self.river else { return };
        let half = width / 2.0 + 0.8;
        let far = margins(self.land.w, self.land.h, &[(map::smooth_line(line), half)], 6.0);
        let low = far.iter().zip(&self.land.data).filter(|(m, _)| **m < 0.0).map(|(_, z)| *z).fold(f32::INFINITY, f32::min);
        if !low.is_finite() {
            return;
        }
        for (z, m) in self.land.data.iter_mut().zip(&far) {
            // Берег у высокого места круче: река его подмыла.
            let run = 2.6 + (*z - low).clamp(0.0, 2.5);
            *z += (low - *z) * (1.0 - smooth(0.4, 0.4 + run, *m));
        }
    }

    /// Насколько клетки карты дальше берега.
    fn shore(&self) -> Vec<f32> {
        let n = self.w * self.h;
        let Some((line, width)) = &self.river else { return vec![99.0; n] };
        let line = map::smooth_line(line);
        (0..n).map(|k| line.windows(2).map(|s| map::segment_distance(self.pos(k), s[0], s[1])).fold(f32::INFINITY, f32::min) - width / 2.0 - 0.8).collect()
    }

    /// Перепад высот в круге.
    fn uneven(&self, q: P, r: f32) -> f32 {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for (k, n) in [(0.0, 1), (0.35, 6), (0.7, 10), (1.0, 14)] {
            for i in 0..n {
                let z = self.land.at(add(q, ray(TAU * i as f32 / n as f32), r * k));
                (lo, hi) = (lo.min(z), hi.max(z));
            }
        }
        hi - lo
    }

    /// Скала рядом с точкой: куда до неё, высота над точкой.
    fn rock(&self, q: P) -> Option<(P, f32)> {
        let z = self.land.at(q);
        let mut best: Option<(P, f32)> = None;
        for i in 0..24 {
            let v = ray(TAU * i as f32 / 24.0);
            let along: Vec<f32> = (0..=10).map(|k| self.land.at(add(q, v, 1.0 + k as f32 * 0.5))).collect();
            let steep = along.windows(2).any(|s| (s[1] - s[0]) / 0.5 > CLIFF * 1.15);
            let rise = along[10] - z;
            // Сразу за точкой ещё ровно, а верх — не тонкий гребень.
            if steep && along[0] - z < 0.5 && rise > 1.5 && best.is_none_or(|b| rise > b.1 + 0.05) {
                best = Some((v, rise));
            }
        }
        best
    }

    /// Лучшее место для `what`: перебор по клеткам, цена — по вкусу каждого.
    fn seat(&self, d: &mut Dice, what: What, lot: Option<Lot>, dry: &[f32], tall: &dyn Fn(P) -> f32) -> Option<Place> {
        // Карта лагеря без лагеря не бывает: между дорогой и берегом тесно — он встанет потеснее.
        let tight: &[f32] = if self.camp && matches!(what, What::Camp(_)) { &[1.0, 0.85, 0.7, 0.58] } else { &[1.0] };
        tight.iter().find_map(|k| self.seat_in(d, what, lot, dry, tall, *k))
    }

    fn seat_in(&self, d: &mut Dice, what: What, lot: Option<Lot>, dry: &[f32], tall: &dyn Fn(P) -> f32, tight: f32) -> Option<Place> {
        let mut best: Option<(f32, Place)> = None;
        let shy = d.f(0.0, 60.0);
        let main: Option<Vec<P>> = self.roads.first().map(|t| map::smooth_line(&t.points).into_iter().step_by(4).collect());
        for k in 0..self.w * self.h {
            let q = self.pos(k);
            let mut place = Place::round(what, q);
            if self.camp && matches!(what, What::Camp(_)) {
                // Карта мала — лагерь теснее, но он есть.
                place.half = place.half.map(|r| r.min(self.size[0].min(self.size[1]) / 2.0 - 1.0) * tight);
                // Тропа кончается у поляны, а не в костре.
                place.deep = place.half[0] - what.end();
            }
            if let Some(l) = lot {
                // Постройки стоят по клеткам.
                place = Place { at: [q[0] - 0.5 + (l.half[0] % 1.0), q[1] - 0.5 + (l.half[1] % 1.0)], half: l.half, round: false, face: l.face, side: l.side, shift: l.shift, deep: l.deep, ..place };
            }
            let (q, r) = (place.at, place.reach());
            let inside = if place.round { self.edge(q) - r } else { (q[0] - l0(&place)).min(q[1] - l1(&place)).min(self.size[0] - q[0] - l0(&place)).min(self.size[1] - q[1] - l1(&place)) };
            let room = match what {
                What::Den => inside + 1.4,
                What::Bog | What::Wreck => inside + 1.0,
                _ => inside,
            };
            if room < 0.8 || self.places.iter().any(|p| gap(p.at, q) < p.reach() + r + 1.6) {
                continue;
            }
            // У построек перед дверью проходит дорога.
            if !place.round && self.edge(add(place.gate(), place.face, 1.6)) < 1.4 {
                continue;
            }
            let shore = dry[k] - r;
            let road = main.iter().flatten().map(|c| gap(*c, q)).fold(f32::INFINITY, f32::min) - r;
            let fits = match what {
                What::Fishing => dry[k] > 1.4 && dry[k] < 3.0 && road > 0.9,
                What::Wreck => road < 0.4 && road > -1.6 && shore > 2.0,
                _ => shore > 0.6 && road > 0.9,
            };
            if !fits {
                continue;
            }
            // Что за перепад придётся срыть; под дом и руины — почти ничего.
            let cut = self.uneven(q, if what == What::Den { r * 0.5 } else { r });
            if cut > if what == What::Den { 1.4 } else { 2.6 } {
                continue;
            }
            let near = |v: f32, want: f32, wide: f32| -((v - want) / wide).abs().min(2.0);
            let way = if road.is_finite() { road } else { 8.0 };
            let mut score = -cut * 0.7 + (noise(q[0] * 0.4 + shy, q[1] * 0.4, 7) - 0.5) * 1.6;
            score += match what {
                What::Farm => near(shore, 4.0, 12.0) - tall(q) * 1.2,
                What::Ruin => tall(q) * 2.2 + near(way, 9.0, 14.0),
                // Лагерь — вся карта: ему место посередине.
                What::Camp(_) if self.camp => -gap(q, [self.size[0] / 2.0, self.size[1] / 2.0]) / self.size[0].min(self.size[1]) * 12.0,
                What::Den => (way / 14.0).min(1.4) + near(shore, 9.0, 20.0) * 0.3,
                What::Camp(h) if rough(h) => (way / 14.0).min(1.4) + near(shore, 9.0, 20.0) * 0.3,
                What::Camp(h) => near(way, if h == Host::Hunters { 7.0 } else { 2.0 }, 7.0) + near(shore, 5.0, 14.0) * 0.6,
                What::Shrine => tall(q) * 2.6 + (way / 18.0).min(0.8),
                What::Logging => near(way, 6.0, 9.0),
                What::Graves => self.places.iter().filter(|p| matches!(p.what, What::Farm | What::Ruin)).map(|p| near(gap(p.at, q), 15.0, 9.0)).fold(-1.0, f32::max) + tall(q) * 0.6,
                What::Wreck => near(self.edge(q), 9.0, 14.0),
                What::Fishing => near(way, 8.0, 12.0),
                What::Bog => -tall(q) * 2.4 + near(shore, 3.0, 9.0) + (way / 16.0).min(0.6),
            };
            if matches!(what, What::Camp(_)) {
                // Берег сходит к воде уступами: по ним палаток не поставить.
                score -= (4.5 - shore).max(0.0) * 0.8;
            }
            if what == What::Den {
                match self.rock(q) {
                    Some((v, rise)) => {
                        score += 3.0 + rise.min(3.5) * 0.5;
                        place.back = Some(v);
                    }
                    None => score -= 0.5,
                }
            }
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, place));
            }
        }
        best.map(|b| b.1)
    }

    /// Поляна места — на одной высоте.
    fn flatten(&mut self, place: &Place) {
        let level = self.land.at(place.at);
        let seed = (place.at[0] * 97.0 + place.at[1] * 31.0) as u32;
        let (w, h) = (self.land.w, self.land.h);
        for j in 0..h {
            for i in 0..w {
                let q = mask::sample_pos(i as isize, j as isize);
                // Край площадки неровный: ровный лёг бы вокруг постройки прямоугольным валиком.
                let k = j * w + i;
                let out = place.out(q);
                if out > 6.0 {
                    continue;
                }
                let slope = 1.6 + 4.4 * smooth(0.36, 0.64, fbm(q, 5.0, seed));
                if out > slope || self.places.iter().any(|p| p.at != place.at && p.out(q) < 0.4) {
                    continue;
                }
                let z = &mut self.land.data[k];
                // Скала за логовом остаётся скалой.
                if place.back.is_some() && *z > level + 0.7 {
                    continue;
                }
                *z += (level - *z) * (1.0 - smooth(0.0, slope, out));
            }
        }
    }

    /// Земля под дорогой: подъёмы не круче [`CLIMB`], по бокам — откосы.
    fn grade(&mut self, k: usize) {
        let road = self.roads[k].clone();
        let line = map::smooth_line(&road.points);
        if line.len() < 2 {
            return;
        }
        let mut run = vec![0.0f32];
        for s in line.windows(2) {
            run.push(run[run.len() - 1] + gap(s[0], s[1]));
        }
        let z: Vec<f32> = line.iter().map(|q| self.land.at(*q)).collect();
        // Середина между самым низким и самым высоким путём с таким подъёмом: где-то насыпь,
        // где-то выемка.
        let (mut low, mut top) = (z.clone(), z.clone());
        for i in 1..z.len() {
            let s = CLIMB * (run[i] - run[i - 1]);
            low[i] = low[i].min(low[i - 1] + s);
            top[i] = top[i].max(top[i - 1] - s);
        }
        for i in (0..z.len() - 1).rev() {
            let s = CLIMB * (run[i + 1] - run[i]);
            low[i] = low[i].min(low[i + 1] + s);
            top[i] = top[i].max(top[i + 1] - s);
        }
        let level: Vec<f32> = low.iter().zip(&top).map(|(a, b)| (a + b) / 2.0).collect();
        let (w, h, res) = (self.land.w, self.land.h, mask::RES as f32);
        let mut near: Vec<(f32, f32)> = vec![(f32::INFINITY, 0.0); w * h];
        let half = road.width / 2.0;
        let n = ((half + VERGE) * res).ceil() as isize;
        for (c, v) in line.iter().zip(&level).step_by(2) {
            let (ci, cj) = ((c[0] * res) as isize, (c[1] * res) as isize);
            for j in (cj - n).max(0)..=(cj + n).min(h as isize - 1) {
                for i in (ci - n).max(0)..=(ci + n).min(w as isize - 1) {
                    let at = j as usize * w + i as usize;
                    let d = gap(mask::sample_pos(i, j), *c) - half;
                    if d < near[at].0 {
                        near[at] = (d, *v);
                    }
                }
            }
        }
        // Старшие дороги уже легли: у развилки младшая их не ломает.
        let older: Vec<(Vec<P>, f32)> = self.roads[..k].iter().map(|r| (map::smooth_line(&r.points), r.width / 2.0)).collect();
        let kept = margins(w, h, &older, 2.5);
        for (at, &(d, v)) in near.iter().enumerate() {
            if d > VERGE {
                continue;
            }
            let q = mask::sample_pos((at % w) as isize, (at / w) as isize);
            let hold = self.places.iter().map(|p| smooth(-0.6, 0.8, p.out(q))).fold(1.0, f32::min) * smooth(0.0, 2.0, kept[at]);
            let z = &mut self.land.data[at];
            let run = (0.8 + (*z - v).abs() * 1.35).min(VERGE - 0.5);
            *z += (v - *z) * (1.0 - smooth(0.45, 0.45 + run, d)) * hold;
        }
    }

    /// Мелкие ступени — столбик в пару клеток от срытого холма, ямка между двумя склонами —
    /// вровень с тем, что вокруг: уступ вокруг них читался бы кратером.
    /// `skirt` — докуда от вершины ступени тянется её склон.
    fn level_crumbs(&mut self, lo: f32, skirt: f32) {
        const LEAST: usize = 34;
        let (w, h, cell) = (self.land.w, self.land.h, mask::RES * mask::RES);
        let top = self.land.data.iter().copied().fold(f32::NEG_INFINITY, f32::max) - lo;
        for (tier, up) in (1..=top.ceil() as i32).rev().flat_map(|t| [(t as f32, true), (t as f32, false)]) {
            // Сам островок — выше середины ступени, а срезается он вместе со склоном.
            let past = |z: f32, by: f32| if up { z - lo >= tier - by } else { z - lo < tier - 1.0 + by };
            let mut seen = vec![false; w * h];
            for start in 0..w * h {
                if seen[start] || !past(self.land.data[start], 0.5) {
                    continue;
                }
                let (mut crumb, mut at, mut size) = (vec![start], 0, 0);
                seen[start] = true;
                while at < crumb.len() {
                    let k = crumb[at];
                    at += 1;
                    size += past(self.land.data[k], 0.5) as usize;
                    let (x, y) = (k % w, k / w);
                    for n in [(x > 0).then(|| k - 1), (x + 1 < w).then(|| k + 1), (y > 0).then(|| k - w), (y + 1 < h).then(|| k + w)].into_iter().flatten() {
                        if !seen[n] && past(self.land.data[n], skirt) {
                            seen[n] = true;
                            crumb.push(n);
                        }
                    }
                }
                if size < LEAST * cell {
                    // Чуть ниже порога: ровно на нём ступень ещё считалась бы.
                    let by = skirt.max(0.55);
                    let flat = lo + if up { tier - by - 0.01 } else { tier - 1.0 + by };
                    crumb.iter().for_each(|&k| self.land.data[k] = flat);
                }
            }
        }
    }

    /// Узкие языки земли: уступ в две клетки шириной в кольце обрыва сверху читается чашей.
    /// Всё, что выступает вверх и уже двух радиусов, сравнивается с соседней землёй; широкое
    /// остаётся как было.
    fn level_tongues(&mut self, radius: f32) {
        let (w, h, r) = (self.land.w as isize, self.land.h as isize, radius * mask::RES as f32);
        let disc: Vec<(isize, isize)> = (-r as isize..=r as isize).flat_map(|j| (-r as isize..=r as isize).map(move |i| (i, j))).filter(|&(i, j)| ((i * i + j * j) as f32) <= r * r).collect();
        let sweep = |data: &[f32], pick: fn(f32, f32) -> f32| -> Vec<f32> {
            let near = |k: isize| {
                let (x, y) = (k % w, k / w);
                disc.iter().map(|(i, j)| (x + i, y + j)).filter(|&(a, b)| a >= 0 && b >= 0 && a < w && b < h).map(|(a, b)| data[(b * w + a) as usize]).fold(data[k as usize], pick)
            };
            (0..w * h).map(near).collect()
        };
        let low = sweep(&self.land.data, f32::min);
        self.land.data = sweep(&low, f32::max);
    }

    /// Ярусы: внутри земля ровная, между ними уступ. У дорог — ровный съезд.
    fn terrace(&mut self) {
        self.level_tongues(1.75);
        let lines: Vec<(Vec<P>, f32)> = self.roads.iter().map(|r| (map::smooth_line(&r.points), r.width / 2.0)).collect();
        let road = margins(self.land.w, self.land.h, &lines, 3.0);
        let lo = self.land.data.iter().copied().fold(f32::INFINITY, f32::min).round();
        self.level_crumbs(lo, 0.8);
        for (v, &far) in self.land.data.iter_mut().zip(&road) {
            let z = *v - lo;
            let base = z.floor();
            let stepped = base + smooth(0.2, 0.8, z - base);
            *v = lo + stepped + (z - stepped) * (1.0 - smooth(0.6, 2.5, far));
        }
        // У съездов ярусы смешаны с дорогой, и от ступени остаются точки.
        self.land.data.iter_mut().for_each(|v| *v -= lo);
        self.land.quantize();
        self.level_crumbs(0.0, 0.5);
        self.land.quantize();
    }

    /// Дороги: большая через всю карту и тропы от неё к местам.
    fn pave(&mut self, d: &mut Dice) {
        let dry = self.shore();
        // Большая дорога идёт мимо хутора, а нет его — через середину.
        let farm = self.places.iter().position(|p| p.what == What::Farm);
        let via = match farm {
            Some(k) => self.node(add(self.places[k].gate(), self.places[k].face, 1.6)),
            None => {
                let mut best = (f32::INFINITY, self.node([self.size[0] / 2.0, self.size[1] / 2.0]));
                for _ in 0..40 {
                    let q = [self.size[0] * d.f(0.3, 0.7), self.size[1] * d.f(0.3, 0.7)];
                    let cost = self.uneven(q, 2.0) + if dry[self.node(q)] < 2.5 { 9.0 } else { 0.0 } + if self.places.iter().any(|p| p.out(q) < 2.0) { 9.0 } else { 0.0 };
                    if cost < best.0 {
                        best = (cost, self.node(q));
                    }
                }
                best.1
            }
        };
        let walk = self.spread(&[via], &|a, b, len| self.toll(&dry, a, b, len, 9.0));
        let mut ends: Vec<(usize, f32, usize)> = Vec::new();
        for side in 0..4 {
            let end = self.border(side).into_iter().filter(|&k| dry[k] > 3.0).map(|k| (k, walk.cost[k] + self.rough[k] * 14.0 + d.f(0.0, 3.0))).min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((k, c)) = end {
                ends.push((k, c, side));
            }
        }
        let centre = self.pos(via);
        let mut best: Option<(f32, Vec<usize>, Vec<usize>)> = None;
        for i in 0..ends.len() {
            for j in i + 1..ends.len() {
                let (a, b) = (walk.trace(ends[i].0), walk.trace(ends[j].0));
                let way = |k: usize| {
                    let q = self.pos(k);
                    let l = gap(q, centre).max(0.1);
                    [(q[0] - centre[0]) / l, (q[1] - centre[1]) / l]
                };
                let wet = |t: &[usize]| t.windows(2).filter(|s| (dry[s[0]] < -0.5) != (dry[s[1]] < -0.5)).count() / 2;
                // Мост нужен один; без него река — просто вода сбоку.
                let bridge = match wet(&a) + wet(&b) {
                    0 if self.river.is_none() => 0.0,
                    0 => 0.0,
                    1 => -70.0,
                    n => n as f32 * 60.0,
                };
                let cost = ends[i].1 + ends[j].1 + dot(way(ends[i].0), way(ends[j].0)) * 26.0 + bridge + d.f(0.0, 14.0);
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { return };
        // Обе половины вышли из одной точки и могли пройти первые клетки вместе: тогда большая
        // дорога идёт мимо, а к месту от неё — отворот.
        let (ra, rb): (Vec<usize>, Vec<usize>) = (a.iter().rev().copied().collect(), b.iter().rev().copied().collect());
        let same = ra.iter().zip(&rb).take_while(|(x, y)| x == y).count().max(1);
        let mut main: Vec<P> = vec![self.beyond(a[0], 1.6)];
        main.extend(a[..=a.len() - same].iter().map(|&k| self.pos(k)));
        main.extend(rb[same..].iter().map(|&k| self.pos(k)));
        main.push(self.beyond(b[0], 1.6));
        self.lay(&main, 2.1);
        if let Some(k) = farm {
            let inner = self.places[k].inner();
            let mut spur = vec![inner];
            spur.extend(ra[..same].iter().map(|&k| self.pos(k)));
            if same > 1 {
                // Большая дорога на повороте срезает угол, и отворот до неё не доставал.
                spur.push(self.nearest(spur[spur.len() - 1]));
                self.lay(&spur, 1.5);
            } else {
                let to = self.nearest(centre);
                self.lay(&[inner, to], 1.5);
            }
        }
    }

    /// Ближайшая точка готовых дорог.
    fn nearest(&self, q: P) -> P {
        self.roads.iter().flat_map(|r| map::smooth_line(&r.points)).min_by(|a, b| gap(*a, q).total_cmp(&gap(*b, q))).unwrap_or(q)
    }

    /// Во что обходится клетка пути: подъём, вода, чужая поляна.
    fn toll(&self, dry: &[f32], a: usize, b: usize, len: f32, ford: f32) -> f32 {
        let s = (self.land.at(self.pos(b)) - self.land.at(self.pos(a))).abs() / len;
        let q = self.pos(b);
        let mut c = 1.0 + 8.0 * s * s + (s - 0.5).max(0.0) * 20.0 + self.rough[b] * 1.6;
        // У самой воды сыро, поперёк — только если надо.
        if dry[b] < 0.4 {
            c += ford;
        } else if dry[b] < 1.6 {
            c += 2.0;
        }
        c += (2.5 - self.edge(q)).max(0.0) * 1.2;
        // Мимо построек дорога идёт поодаль: у неё своя ширина, а у крыши — свес.
        let near = self.places.iter().filter(|p| p.what != What::Wreck).map(|p| p.out(q) - if p.round { 0.0 } else { 1.3 }).fold(f32::INFINITY, f32::min);
        if near < 0.4 {
            c += if near < -1.0 { 90.0 } else { 40.0 };
        }
        c
    }

    fn lay(&mut self, line: &[P], width: f32) {
        let mut path = Path { points: thin(line), material: 0, width, soft: 0.0, rough: 0.0, along: false };
        if let Some((river, water)) = &self.river {
            square_crossing(&mut path, &bare_stream(river, *water), self.size);
        }
        self.roads.push(Road { points: path.points, width });
    }

    /// Тропа к каждому месту — от того, что уже проложено; общий кусок двух троп один.
    fn trails(&mut self) {
        let dry = self.shore();
        for k in 0..self.places.len() {
            let place = self.places[k].clone();
            if !place.what.trail() || place.what == What::Farm || self.roads.is_empty() {
                continue;
            }
            let mut net: Vec<usize> = self.roads.iter().flat_map(|r| map::smooth_line(&r.points)).filter(|q| self.edge(*q) > 1.0).map(|q| self.node(q)).collect();
            net.sort_unstable();
            net.dedup();
            // Развилка — не у самой воды: там дорога прямая, под мост, и вторая вошла бы на него сбоку.
            if net.iter().any(|&k| dry[k] > FORK) {
                net.retain(|&k| dry[k] > FORK);
            }
            let walk = self.spread(&net, &|a, b, len| self.toll(&dry, a, b, len, 60.0));
            // Ворота — с той стороны, откуда дешевле прийти; у построек сторона уже есть.
            let ways: Vec<P> = if place.round { (0..16).map(|i| ray(TAU * i as f32 / 16.0)).collect() } else { vec![place.face] };
            let gate = ways
                .into_iter()
                .filter(|v| place.back.is_none_or(|b| dot(*v, b) < -0.15))
                .map(|face| Place { face, ..place.clone() })
                .filter(|p| self.edge(p.gate()) > 0.9 && dry[self.node(p.gate())] > 0.2)
                .min_by(|a, b| walk.cost[self.node(a.gate())].total_cmp(&walk.cost[self.node(b.gate())]));
            let Some(p) = gate else { continue };
            let end = self.node(p.gate());
            if !walk.cost[end].is_finite() {
                continue;
            }
            let nodes = walk.trace(end);
            let mut line = vec![p.inner(), p.gate()];
            line.extend(nodes.iter().skip(1).map(|&k| self.pos(k)));
            let to = self.nearest(line[line.len() - 1]);
            line.push(to);
            self.places[k].face = p.face;
            self.lay(&line, 1.25);
        }
    }

    /// Чем замысел хорош: сколько мест и каких, есть ли скалы и мост, разбросано ли всё по карте.
    /// `want` — у какой стороны просили реку.
    fn score(&self, want: River) -> f32 {
        let [w, h] = self.size;
        let mut score: f32 = self.places.iter().map(|p| p.what.worth() + if p.back.is_some() { 1.6 } else { 0.0 }).sum();
        let quarter = |q: P| usize::from(q[0] > w / 2.0) + 2 * usize::from(q[1] > h / 2.0);
        score += (0..4).filter(|k| self.places.iter().any(|p| quarter(p.at) == *k)).count() as f32 * 0.8;
        if let Some((river, water)) = &self.river {
            let mean = [0, 1].map(|k| river.iter().map(|q| q[k]).sum::<f32>() / river.len() as f32 - self.size[k] / 2.0);
            let there = match want {
                River::North => mean[1] < 0.0,
                River::South => mean[1] > 0.0,
                River::West => mean[0] < 0.0,
                River::East => mean[0] > 0.0,
                _ => true,
            };
            score -= if there { 0.0 } else { 12.0 };
            let river = bare_stream(river, *water);
            let bridges = self.roads.iter().filter(|r| crossing(&Path { points: r.points.clone(), ..Path::template(0) }, &river.water).is_some()).count();
            score += match bridges {
                0 => 0.0,
                1 => 1.8,
                n => 1.8 - n as f32 * 0.6,
            };
            // Дорога сворачивает на самом мосту — на него пришлось бы заходить сбоку.
            score -= self.roads.iter().filter(|r| askew(&Path { points: r.points.clone(), ..Path::template(0) }, &river) > ASKEW).count() as f32 * 6.0;
        }
        let cliffs = (0..self.w * self.h).filter(|&k| self.land.slope_at(self.pos(k)) > CLIFF).count() as f32 / (w + h);
        score += if self.hills == Hills::Cliffs { (cliffs * 3.0).min(2.4) - (cliffs - 1.6).max(0.0) * 2.0 } else { 0.0 };
        // По дороге нужно пройти.
        let steep = self.roads.iter().flat_map(|r| map::smooth_line(&r.points)).step_by(3).filter(|q| self.edge(*q) > 0.5 && self.land.steepest(*q, 0.4) > CLIFF * 0.85).count();
        score -= (steep as f32 * 0.7).min(14.0);
        if self.roads.is_empty() {
            score -= 12.0;
        }
        // Лагерь — вся карта: он в середине, остальное вокруг.
        if self.camp {
            score -= match self.places.first() {
                Some(p) if matches!(p.what, What::Camp(_)) => (gap(p.at, [w / 2.0, h / 2.0]) / w.min(h) - 0.08).max(0.0) * 40.0 + (p.what.reach().min(w.min(h) / 2.0 - 1.0) - p.half[0]) * 3.0,
                _ => 60.0,
            };
        }
        // И большая дорога идёт мимо костра: на тесной карте ей проще всего напрямик.
        if let Some(p) = self.places.first().filter(|p| self.camp && matches!(p.what, What::Camp(_))) {
            let near = self.roads.iter().filter(|r| r.width > 2.0).flat_map(|r| map::smooth_line(&r.points)).map(|q| gap(q, p.at) - 1.0).fold(f32::INFINITY, f32::min);
            score -= (p.half[0] * 0.65 - near).max(0.0) * 12.0;
        }
        // Сквозь дом и руины дороги не ходят. Выпрямленный подъезд к мосту бывает длиннее, чем
        // дорога шла по нему сама, — такой замысел проигрывает.
        let built: Vec<&Place> = self.places.iter().filter(|p| !p.round).collect();
        let hit = |r: &Road| {
            let from = r.points[0];
            // На участок тропа заходит только на свой и только от ворот до двери.
            let through = |p: &Place, q: P| p.out(q) < if r.width > 2.0 { 0.6 } else { 0.0 } && !(p.out(from) < 0.0 && gap(q, from) < p.deep + 1.0);
            map::smooth_line(&r.points).iter().filter(|q| built.iter().any(|p| through(p, **q))).count()
        };
        score -= (self.roads.iter().map(hit).sum::<usize>() as f32 * 4.0).min(60.0);
        let length: f32 = self.roads.iter().flat_map(|r| r.points.windows(2)).map(|s| gap(s[0], s[1])).sum();
        score - (length / (w + h) - 1.5).max(0.0) * 1.5
    }

    fn new(p: &Plan, size: P, n: usize, lots: &Lots) -> Self {
        let dice = |stage: &str| Dice(Rng::new(&format!("{}/местность/{n}/{stage}", p.seed)));
        let mut d = dice("земля");
        let hills = match p.hills {
            Hills::Auto if d.chance(0.8) => Hills::Cliffs,
            Hills::Auto => Hills::Gentle,
            k => k,
        };
        let (w, h) = (size[0] as usize, size[1] as usize);
        let wide = size[0].min(size[1]);
        let mut land = Relief::for_cells(w as u32, h as u32);
        let forms = [Form::Slope, Form::Slope, Form::Hill, Form::Gorge, Form::Gorge, Form::Ridge];
        let mut form = *d.of(&forms);
        if p.river == River::None && form == Form::Gorge {
            form = Form::Slope;
        }
        let shape = Shape::new(&mut d, size, form, hills == Hills::Gentle);
        if hills != Hills::None {
            for (k, z) in land.data.iter_mut().enumerate() {
                *z = shape.height(mask::sample_pos((k % land.w) as isize, (k / land.w) as isize));
            }
        }
        let rough_seed = d.int(0, 1 << 24) as u32;
        let rough = (0..w * h).map(|k| smooth(0.42, 0.6, fbm([(k % w) as f32, (k / w) as f32], 6.0, rough_seed))).collect();
        let mut me = Self { size, w, h, land, hills, river: None, places: Vec::new(), roads: Vec::new(), rough, camp: p.kind == Kind::Camp };

        let mut d = dice("вода");
        let water = match p.river {
            River::None => false,
            River::Auto => wide >= 26.0 && (form == Form::Gorge || d.chance(0.6)),
            _ => true,
        };
        if water {
            let axis = (form == Form::Gorge && hills != Hills::None).then_some(shape.turn);
            me.flow(&mut d, p.river, axis);
        }

        let mut d = dice("места");
        let most = ((size[0] * size[1] / 420.0).round() as usize).clamp(2, 9);
        let dry = me.shore();
        let sorted = {
            let mut z = me.land.data.clone();
            z.sort_unstable_by(f32::total_cmp);
            z
        };
        // Высоко ли место: доля карты, что ниже него.
        let tall = move |z: f32| sorted.partition_point(|v| *v < z - 0.3) as f32 / sorted.len() as f32;
        let settle = |me: &mut Self, d: &mut Dice, what: What, lot: Option<Lot>| {
            let place = me.seat(d, what, lot, &dry, &|q| tall(me.land.at(q)));
            if let Some(place) = place {
                me.flatten(&place);
                me.places.push(place);
            }
        };
        // Чьи лагеря: мирный и лихой. Хозяина выбирают только у вида «Лагерь».
        let asked = if me.camp { p.options.host } else { Host::Auto };
        let host = match asked {
            Host::Auto if me.camp && wide < 20.0 => *d.of(&[Host::Travelers, Host::Hunters]),
            Host::Auto if me.camp => *d.of(&Host::ALL[1..]),
            Host::Auto if wide >= 40.0 => *d.of(&[Host::Travelers, Host::Travelers, Host::Hunters, Host::Merchants]),
            Host::Auto => *d.of(&[Host::Travelers, Host::Travelers, Host::Hunters]),
            h => h,
        };
        let foe = if wide >= 44.0 { *d.of(&[Host::Bandits, Host::Bandits, Host::Goblins, Host::Soldiers]) } else { *d.of(&[Host::Bandits, Host::Goblins]) };
        if me.camp {
            settle(&mut me, &mut d, What::Camp(host), None);
        }
        // Крупное — первым: ему места меньше всего.
        if let Some(l) = lots.farm(&mut d)
            && !me.camp
            && most >= 3
            && d.chance(0.72)
        {
            settle(&mut me, &mut d, What::Farm, Some(l));
        }
        if let Some(l) = lots.ruin
            && !me.camp
            && most >= 3
            && (me.places.is_empty() || most >= 5 && d.chance(0.75))
        {
            settle(&mut me, &mut d, What::Ruin, Some(l));
        }
        me.pave(&mut dice("дорога"));
        let mut rest = vec![What::Shrine, What::Logging, What::Graves, What::Wreck, What::Bog];
        if !me.camp {
            rest.push(What::Camp(foe));
        }
        if me.river.is_some() {
            rest.push(What::Fishing);
        }
        for i in (1..rest.len()).rev() {
            let j = d.int(0, i as i32) as usize;
            rest.swap(i, j);
        }
        // Логово и стоянка есть почти всегда: чего бояться и где отдохнуть.
        let first = if me.camp { Vec::new() } else { vec![What::Den, What::Camp(host)] };
        // Вокруг лагеря — лес: места лишь там, где до них далеко.
        let most = if me.camp { 1 + most / 3 } else { most };
        for what in first.into_iter().chain(rest) {
            if me.places.len() >= most {
                break;
            }
            settle(&mut me, &mut d, what, None);
        }
        let ends: Vec<P> = me.roads.first().map_or(Vec::new(), |r| vec![r.points[0], r.points[r.points.len() - 1]]);
        for place in &mut me.places {
            let far = ends.iter().map(|e| gap(*e, place.at)).fold(f32::INFINITY, f32::min);
            place.far = if far.is_finite() { (far / (size[0].hypot(size[1]) * 0.55)).min(1.0) } else { 0.5 };
        }
        me.trails();
        if hills != Hills::None {
            for k in 0..me.roads.len() {
                me.grade(k);
            }
            me.sink();
            me.terrace();
        }
        me
    }
}

fn l0(p: &Place) -> f32 {
    p.half[0]
}

fn l1(p: &Place) -> f32 {
    p.half[1]
}

/// Куда смотрит сторона с таким номером.
const SIDES: [P; 4] = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];

/// Участок постройки в клетках.
fn lot_of(p: &Place) -> Room {
    Room { x: (p.at[0] - p.half[0]).round() as i32, y: (p.at[1] - p.half[1]).round() as i32, w: (p.half[0] * 2.0) as i32, h: (p.half[1] * 2.0) as i32 }
}

/// Ширина участка вдоль его лицевой стороны и глубина от неё.
fn width(r: Room, side: i32) -> i32 {
    if side % 2 == 0 { r.w } else { r.h }
}

fn depth(r: Room, side: i32) -> i32 {
    if side % 2 == 0 { r.h } else { r.w }
}

/// Участки под постройки: хутор и заранее построенные руины.
struct Lots {
    size: P,
    ruin: Option<Lot>,
}

impl Lots {
    /// Хутор с полем, а на карте потеснее — без поля; лицом куда угодно.
    fn farm(&self, d: &mut Dice) -> Option<Lot> {
        let side = self.size[0].min(self.size[1]);
        let [w, h] = if side >= 38.0 { [16, 15] } else if side >= 30.0 { [8, 15] } else { return None };
        let side = d.int(0, 3);
        let face = SIDES[side as usize];
        let lot = if side % 2 == 0 { Room { x: 0, y: 0, w, h } } else { Room { x: 0, y: 0, w: h, h: w } };
        let half = [m_half(lot.w as u32), m_half(lot.h as u32)];
        // Тропа приходит к дому, а он сбоку от поля.
        let door = quarter::part(lot, side, HOME / 2, 0, 1, 1);
        let off = [door.x as f32 + 0.5 - half[0], door.y as f32 + 0.5 - half[1]];
        let shift = if side % 2 == 0 { [off[0], 0.0] } else { [0.0, off[1]] };
        Some(Lot { half, face, side, shift, deep: 0.8 })
    }
}

/// Вклеить готовый кусок `s` в `m` клеткой `[dx, dy]`: пол — поверх того, что есть, остальное —
/// со сдвигом.
fn graft(m: &mut Map, s: &Map, [dx, dy]: [i32; 2]) {
    let remap: Vec<usize> = s.materials.iter().map(|k| m.material_index(k.clone()).unwrap_or(0)).collect();
    let (mw, mh) = (m.rooms.w as i32, m.rooms.h as i32);
    let res = mask::RES as i32;
    let to = |k: usize| {
        let (i, j) = ((k % s.rooms.w) as i32 + dx * res, (k / s.rooms.w) as i32 + dy * res);
        (i >= 0 && j >= 0 && i < mw && j < mh).then(|| (j * mw + i) as usize)
    };
    // Полы ложатся слоями, а в куске они уже поделены на доли: слою — его доля от того, что
    // останется после тех, что лягут сверху.
    let mut left = vec![1.0f32; s.rooms.len()];
    let mut layers: Vec<(usize, Vec<(usize, f32)>)> = Vec::new();
    for c in s.terrain.iter().rev() {
        let mut weights = Vec::new();
        for (k, rest) in left.iter_mut().enumerate() {
            let v = c.mask.at(k) as f32 / 255.0;
            if v <= 0.0 {
                continue;
            }
            if let Some(at) = to(k) {
                weights.push((at, (v / rest.max(1e-3)).min(1.0)));
            }
            *rest = (*rest - v).max(0.0);
        }
        layers.push((remap[c.material as usize], weights));
    }
    for (k, weights) in layers.iter().rev() {
        m.paint(Layer::Floor, *k, weights);
    }
    if let Some(shade) = &s.shade {
        let weights: Vec<(usize, f32)> = (0..s.rooms.len()).filter(|&k| shade.at(k) > 0).filter_map(|k| to(k).map(|at| (at, shade.at(k) as f32 / 255.0))).collect();
        m.shade_paint(&weights, 1.0);
    }
    let by = |p: P| [p[0] + dx as f32, p[1] + dy as f32];
    for w in &s.walls {
        let mut w = w.clone();
        w.points.iter_mut().for_each(|p| *p = by(*p));
        m.walls.push(w);
    }
    m.portals.extend(s.portals.iter().map(|q| Portal { a: by(q.a), b: by(q.b), ..q.clone() }));
    m.props.extend(s.props.iter().map(|q| Prop { pos: by(q.pos), ..q.clone() }));
    for r in &s.paths {
        let mut r = r.clone();
        r.points.iter_mut().for_each(|p| *p = by(*p));
        r.material = remap[r.material];
        m.paths.push(r);
    }
}

/// Участок руин: вход у них там, где вышел.
fn ruin_lot(o: &scenes::Old) -> Lot {
    let half = [m_half(o.map.width), m_half(o.map.height)];
    let off = [o.door[0] - half[0], o.door[1] - half[1]];
    let ahead = dot(off, o.face);
    let side = SIDES.iter().position(|s| dot(*s, o.face) > 0.5).unwrap_or(2) as i32;
    Lot { half, face: o.face, side, shift: add(off, o.face, -ahead), deep: half[0] - ahead - 0.3 }
}

/// Сторона участка под руины: какая помещается на карту.
fn ruin_side(size: P) -> u32 {
    match size[0].min(size[1]) {
        s if s >= 44.0 => 18,
        s if s >= 36.0 => 15,
        s if s >= 30.0 => 12,
        _ => 0,
    }
}

/// Земля местности: основа, пятна по ней, под деревьями, наверху, в низинах и дорога.
struct Soils {
    base: &'static str,
    spots: &'static str,
    under: &'static str,
    top: &'static str,
    low: &'static str,
    road: &'static str,
}

fn soils(season: Season) -> Soils {
    match season {
        Season::Summer => Soils { base: "wild_meadow", spots: "wild_lush", under: "wild_wood", top: "wild_dry", low: "wild_lush", road: "wild_road" },
        Season::Spring => Soils { base: "wild_lush", spots: "wild_meadow", under: "wild_wood", top: "wild_meadow", low: "wild_lush", road: "wild_road" },
        Season::Autumn => Soils { base: "wild_rust", spots: "wild_dry", under: "wild_fall", top: "wild_dry", low: "wild_meadow", road: "wild_road" },
        Season::Winter => Soils { base: "ruin_snow", spots: "grass_frost", under: "grass_frost", top: "grass_frost", low: "ruin_snow", road: "wild_thaw" },
        Season::Magic => Soils { base: "moss", spots: "wild_lush", under: "forest_floor", top: "wild_lush", low: "moss", road: "wild_road" },
    }
}

/// Земля под слот. У паков одна текстура лежит дважды, и у той, что под смешивание, в альфе
/// высота: основой карты она пропустила бы чёрный фон. Поэтому берётся сплошная.
fn soil(m: &mut Map, slot: &str) -> usize {
    let k = soil_key(slot);
    m.material_index(Material { name: library::label(&k), paint: Paint::Texture(k), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap_or(0)
}

fn soil_key(slot: &str) -> String {
    PALETTE.with(|p| p.borrow().as_ref().map_or_else(|| Palette::builtin_pick(slot).key, |p| p.ground_toned(slot, "")))
}

/// Вещь для местности: камень и дерево на всей карте одного тона.
fn pick_of(slot: &str) -> Pick {
    let tone = match slot {
        "boulder" | "ruin_obelisk" | "ruin_altar" | "tombstone" => "earthy",
        "barrel" | "crate" | "cart" | "chest" | "firewood_pile" | "weapon_rack" | "notice_board" | "wild_beast" | "stump" => "ashen",
        _ => "",
    };
    let mut pick = asset_toned(slot, tone);
    // Валун — округлый: длинный камень на земле читается костью.
    for _ in 0..6 {
        let [w, h] = pick.visible.map_or(pick.size, |v| [v[2] - v[0], v[3] - v[1]]);
        if slot != "boulder" || w.max(h) < 1.5 * w.min(h) {
            break;
        }
        pick = asset_toned(slot, tone);
    }
    pick
}

/// Мелочь её настоящего размера: клетка из имени картинки растянула бы цветок.
fn small(slot: &str) -> Vec<Pick> {
    let own = PALETTE.with(|p| p.borrow().as_ref().map_or(Vec::new(), |pal| pal.family(slot, "")));
    if own.is_empty() && !missing(slot) { vec![asset(slot)] } else { own }
}

/// На сколько клеток конец моста отстоит от дороги, что по нему идёт.
fn askew(road: &Path, river: &Stream) -> f32 {
    let Some((at, along, span)) = deck(road, river) else { return 0.0 };
    [-0.5, 0.5].iter().map(|k| road.distance(add(at, ray(along.to_radians()), span * k))).fold(0.0, f32::max)
}

/// Столько ещё незаметно, клетки.
const ASKEW: f32 = 0.9;

/// На сколько клеток от берега отходит развилка.
const FORK: f32 = 2.6;

/// Местность по плану. Возвращает, сколько на ней мест.
pub(super) fn wilds(m: &mut Map, p: &Plan, marks: &mut super::wear::Marks, warn: &mut Vec<String>) -> usize {
    let size = [m.width as f32, m.height as f32];
    let season = p.options.season;
    let soils = soils(season);
    if m.scene_light.is_empty() {
        m.scene_light = "day".into();
        m.built_light = true;
    }
    // Руины строятся раньше замысла: дверь у них там, где вышла, под неё и место.
    let old = scenes::old_walls(p, ruin_side(size));
    let lots = Lots { size, ruin: old.as_ref().map(ruin_lot) };
    let tries = if size[0] * size[1] > 6000.0 { TRIES / 2 } else { TRIES };
    let best = (0..tries).map(|n| Draft::new(p, size, n, &lots)).map(|d| (d.score(p.river), d)).reduce(|a, b| if b.0 > a.0 { b } else { a });
    let Some((_, plan)) = best else { return 0 };
    if plan.places.is_empty() {
        warn.push("местность: ни одному месту не хватило ровной земли".into());
    }

    let mut rng = Rng::new(&format!("{}/местность/трава", p.seed));
    let [w, h] = size;
    let base = soil(m, soils.base);
    m.paint_rect(Layer::Floor, (0, 0), (m.width as i32 - 1, m.height as i32 - 1), Some(base));
    let spots: Vec<(P, f32)> = (0..(w * h / 60.0) as i32).map(|_| ([rng.random() as f32 * w, rng.random() as f32 * h], 2.0 + rng.random() as f32 * 2.5)).collect();
    let weights = blobs(m, &spots, 0.0, 0.45);
    let other = soil(m, soils.spots);
    m.paint(Layer::Floor, other, &weights);
    if plan.hills != Hills::None && !plan.land.is_flat() {
        let mut r = plan.land.clone();
        relief_strips(&mut r, season);
        // На снегу земляная кромка пака читается корнем: уступ там — снежный надув.
        if season == Season::Winter {
            r.ridge = format!("{}wall_ridge_snow", crate::library::BUILTIN);
        }
        // Низина здесь — не дно ямы, а такая же земля под солнцем: темнеет только тень обрыва.
        r.natural = true;
        m.relief = Some(r);
        heights(m, &soils, rng.int(0, 1 << 20) as u32);
    }

    // Реку не рисуют, а роют: воду в русло нальют, когда вся земля готова.
    let river = plan.river.as_ref().map(|(line, width)| bare_stream(line, *width));
    let mut dug = scenes::earth(m);
    let bed = plan.river.as_ref().map(|(line, width)| river::carve(m, p, line, *width, soil_key(if season == Season::Winter { "wild_shoal_cold" } else { "wild_shoal" }), &mut dug));
    m.paths = Vec::new();
    // Тропы, большая дорога — поверх всех.
    let dirt = soil(m, soils.road);
    let first = m.paths.len();
    for r in plan.roads.iter().rev() {
        m.paths.push(Path { points: r.points.clone(), material: dirt, width: r.width, soft: if r.width > 2.0 { 0.5 } else { 0.6 }, rough: 0.3, along: false });
    }
    marks.roads = Some((first..m.paths.len()).collect());
    let roads: Vec<Path> = m.paths[first..].to_vec();

    if let Some(s) = &river {
        for r in roads.iter().rev() {
            bridge(m, r, s);
        }
    }
    if let Some(b) = &bed {
        let whole: Vec<P> = m.props.iter().filter(|q| map::bridge_by_name(&q.asset) && !river::broken(&q.asset)).map(|q| q.pos).collect();
        m.flows = b.flows(m.rooms.blank_like(), &whole);
    }
    let mut stage = scenes::Stage::new(m, p, &roads, river.as_ref(), dug);
    for place in &plan.places {
        stage.play(place, old.as_ref());
    }
    stage.signpost(&roads);
    if let Some(s) = &river {
        stage.banks(s);
    }
    let done = stage.done();
    marks.dug = Some(done.dug);
    marks.pours = done.pours;
    marks.gaps = done.gaps;
    marks.old = done.old;
    marks.river = bed;

    // Уступы одеваются в стороне от сцен: им камни не нужны.
    let mut avoid = m.paths.clone();
    avoid.extend(river.iter().map(|s| s.bank.clone()));
    avoid.extend(plan.places.iter().map(|q| Path { points: vec![q.at, add(q.at, [0.1, 0.0], 1.0)], width: q.reach() * 2.0, ..Path::template(0) }));
    let loose = m.props.len();
    crags(m, &mut rng, &avoid);
    grow(m, p, &plan, &roads, river.as_ref(), &mut rng);
    // Что поставлено по просьбе: уборка этого не тронет.
    let mut asked: Vec<(String, P)> = Vec::new();
    let homes: Vec<Room> = plan.places.iter().filter(|q| !q.round).map(lot_of).collect();
    if !p.objects.is_empty() {
        let mut sp = Spots::new(m);
        homes.iter().for_each(|r| sp.block(r.x, r.y, r.w, r.h));
        // На обрыве и на краю ямы вещь стояла бы боком.
        for (x, y) in (0..m.height as i32).flat_map(|y| (0..m.width as i32).map(move |x| (x, y))) {
            let c = [x as f32 + 0.5, y as f32 + 0.5];
            let tilted = marks.dug.as_ref().is_some_and(|d| (0..9).any(|k| d.lift_at([c[0] + (k % 3 - 1) as f32 * 0.45, c[1] + (k / 3 - 1) as f32 * 0.45]).abs() >= scenes::UNEVEN));
            if tilted || m.relief.as_ref().is_some_and(|r| r.steepest(c, 0.7) > CLIFF) {
                sp.block(x, y, 1, 1);
            }
        }
        // Частокол — тоже занято: колодец на кольях не стоит.
        for (a, b) in m.walls.iter().flat_map(|k| k.segments()) {
            let n = (gap(a, b) / 0.2).ceil().max(1.0);
            (0..=n as i32).map(|k| mix(a, b, k as f32 / n)).for_each(|q| sp.block(q[0] as i32, q[1] as i32, 1, 1));
        }
        for q in &m.props {
            let [l, t, r, b] = prop_box(q);
            sp.block(l.floor() as i32, t.floor() as i32, (r.ceil() - l.floor()) as i32, (b.ceil() - t.floor()) as i32);
        }
        // Нет стоянки — у первого же места, а у постройки — перед воротами.
        let c = plan.places.iter().find(|q| matches!(q.what, What::Camp(_))).or(plan.places.first()).map_or([w / 2.0, h / 2.0], |q| if q.round { q.at } else { add(q.gate(), q.face, 1.0) });
        let mut avoid = m.paths.clone();
        avoid.extend(river.iter().map(|s| s.bank.clone()));
        let was = m.props.len();
        // У первого места тесно — ищем у остальных, а потом и посреди карты.
        let rest: Vec<P> = plan.places.iter().map(|q| add(q.gate(), q.face, 1.0)).chain([[w / 2.0, h / 2.0]]).collect();
        for name in &p.objects {
            let mut told = Vec::new();
            for &c in [c].iter().chain(&rest) {
                told.clear();
                around(m, &mut sp, &mut rng, std::slice::from_ref(name), c, "местность", &avoid, 1.8, &mut told);
                if told.is_empty() {
                    break;
                }
            }
            warn.append(&mut told);
        }
        asked = m.props[was..].iter().map(|q| (q.asset.clone(), q.pos)).collect();
    }
    if p.mood == Mood::Abandoned {
        let was = m.props.len();
        abandon(m, &mut rng, &homes);
        // Валун — того же тона, что и все камни карты.
        for q in m.props[was..].iter_mut().filter(|q| fits("boulder", &q.asset)) {
            let pick = pick_of("boulder");
            q.scale = (q.scale * q.size[0].max(q.size[1]) / pick.size[0].max(pick.size[1])).min(1.1);
            (q.asset, q.size) = (pick.key, pick.size);
        }
        // Куча из пака бывает в три клетки: серединой в стороне, а краем на дороге. И на обрыве ей
        // не удержаться.
        let land = m.relief.clone();
        let stands = |q: P| land.as_ref().is_none_or(|r| r.steepest(q, 0.25) <= CLIFF) && roads.iter().all(|r| r.distance(q) > r.width / 2.0);
        let mut k = 0;
        m.props.retain(|q| {
            k += 1;
            k <= was || stands(q.pos) && q.corners().iter().all(|c| stands(mix(q.pos, *c, 0.8)))
        });
    }
    let kept = |q: &Prop| asked.iter().any(|(k, at)| *k == q.asset && *at == q.pos);
    // Россыпь о ямах и кочках сцен не знает: камень на краю ямы стоял бы боком.
    if let Some(dug) = &marks.dug {
        let level = |q: &Prop| q.corners().iter().map(|c| [0, 1].map(|k| q.pos[k] + (c[k] - q.pos[k]) * 0.7)).chain([q.pos]).all(|c| dug.lift_at(c).abs() < scenes::UNEVEN);
        let mut k = 0;
        m.props.retain(|q| {
            k += 1;
            k <= loose || q.ground || q.is_canopy() || map::name_traits(&q.asset).bush || kept(q) || level(q)
        });
    }
    tidy(m, &kept);
    m.prune();
    plan.places.len()
}

/// Стоянка на готовой поляне леса: `r` — сколько вокруг `at` свободно, `from` — откуда приходят.
pub(super) fn glade(m: &mut Map, p: &Plan, at: P, r: f32, from: P, roads: &[Path], river: Option<&Stream>) -> crate::dents::Dents {
    let mut d = Dice(Rng::new(&format!("{}/стоянка", p.seed)));
    let mut place = Place::round(What::Camp(*d.of(&[Host::Travelers, Host::Travelers, Host::Hunters])), at);
    place.half = place.half.map(|k| k.min(r));
    let l = gap(from, at).max(0.1);
    place.face = [(from[0] - at[0]) / l, (from[1] - at[1]) / l];
    let dug = scenes::earth(m);
    let mut stage = scenes::Stage::new(m, p, roads, river, dug);
    stage.play(&place, None);
    stage.done().dug
}

fn m_half(cells: u32) -> f32 {
    cells as f32 / 2.0
}

/// Земля по высотам: наверху суше и каменистей, внизу сочнее.
fn heights(m: &mut Map, s: &Soils, seed: u32) {
    let Some(r) = m.relief.clone() else { return };
    let hi = r.data.iter().copied().fold(0.0, f32::max).max(1.0);
    let (mut top, mut low) = (Vec::new(), Vec::new());
    for (k, z) in r.data.iter().enumerate() {
        let q = mask::sample_pos((k % r.w) as isize, (k / r.w) as isize);
        let spot = smooth(0.44, 0.58, fbm(q, 7.0, seed));
        let up = smooth(0.55, 0.95, z / hi) * (0.25 + 0.55 * spot);
        let down = (1.0 - smooth(0.0, 0.3, z / hi)) * spot * 0.4;
        if up > 0.02 {
            top.push((k, up));
        }
        if down > 0.02 {
            low.push((k, down));
        }
    }
    for (name, weights) in [(s.low, low), (s.top, top)] {
        let k = soil(m, name);
        m.paint(Layer::Floor, k, &weights);
    }
}

/// Уступы: голая земля узкой кромкой поверху, у подошвы — валуны кучками, крупный с мелочью.
fn crags(m: &mut Map, rng: &mut Rng, avoid: &[Path]) {
    let Some(r) = m.relief.clone() else { return };
    let edges: Vec<crate::relief::Edge> = crate::relief::edges(&r).into_iter().filter(|e| e.kind == crate::relief::EdgeKind::Cliff).collect();
    let mut rim = Vec::new();
    for e in &edges {
        for k in (0..e.points.len()).step_by(2) {
            rim.push((add(e.points[k], e.up(k), 0.1 + rng.random() as f32 * 0.4), 0.3 + rng.random() as f32 * 0.4));
        }
    }
    let weights = blobs(m, &rim, 0.2, 0.4);
    let bare = soil(m, "wild_field");
    m.paint(Layer::Floor, bare, &weights);
    let lines: Vec<(Vec<P>, f32)> = avoid.iter().map(|p| (p.curve(), p.width / 2.0)).collect();
    let (w, h) = (m.width as f32, m.height as f32);
    let mut done: Vec<(P, f32)> = Vec::new();
    for e in &edges {
        for k in (0..e.points.len()).step_by(4) {
            if !rng.chance(0.3) {
                continue;
            }
            let up = e.up(k);
            let foot = add(e.points[k], up, -(e.width[k] * 0.8 + 0.2));
            let along = [-up[1], up[0]];
            for i in 0..rng.int(1, 4) {
                let size = if i == 0 { 1.0 + rng.random() as f32 * 0.7 } else { 0.35 + rng.random() as f32 * 0.45 };
                let q = add(add(foot, along, if i == 0 { 0.0 } else { (rng.random() as f32 - 0.5) * 3.2 }), up, -(rng.random() as f32 * 0.7 + size * 0.2));
                let clear = lines.iter().all(|(l, half)| l.windows(2).all(|s| map::segment_distance(q, s[0], s[1]) > half + 0.4 + size * 0.5));
                if !clear || q[0] < 0.5 || q[1] < 0.5 || q[0] > w - 0.5 || q[1] > h - 0.5 || r.steepest(q, 0.3) >= CLIFF || done.iter().any(|(c, s)| gap(*c, q) < (s + size) * 0.5) {
                    continue;
                }
                let pick = pick_of("boulder");
                // Мелкий камень до валуна не растягивается: вместе с ним толстел бы и контур.
                let scale = (size / pick.size[0].max(pick.size[1])).min(if pick.own { 1.1 } else { f32::MAX });
                drop_as(m, "boulder", &pick, q, rng.random() as f32 * 360.0, scale);
                done.push((q, size));
            }
        }
    }
}

/// Лес в том, что осталось: куртинами, гуще — куда пешком не попасть, реже — на лугах.
fn grow(m: &mut Map, p: &Plan, plan: &Draft, roads: &[Path], river: Option<&Stream>, rng: &mut Rng) {
    let (look, soils) = (forest_look(p.options.season), soils(p.options.season));
    let density = p.options.density;
    let [w, h] = plan.size;
    let seed = rng.int(0, 1 << 20) as u32;
    let lines: Vec<(Vec<P>, f32)> = roads.iter().map(|r| (r.curve(), r.width / 2.0)).collect();
    let (gw, gh) = (m.rooms.w, m.rooms.h);
    let road = margins(gw, gh, &lines, 9.0);
    let shore = margins(gw, gh, &river.map_or(Vec::new(), |s| vec![(s.bank.curve(), s.bank.width / 2.0)]), 8.0);
    let at = |q: P| {
        let i = ((q[0] * mask::RES as f32) as usize).min(gw - 1);
        let j = ((q[1] * mask::RES as f32) as usize).min(gh - 1);
        j * gw + i
    };
    // Куда с дороги не дойти: уступ без съезда, угол за рекой. Там стоит глухая чаща.
    let lost = {
        let n = plan.w * plan.h;
        let shut: Vec<bool> = (0..n).map(|k| plan.land.steepest(plan.pos(k), 0.4) > CLIFF || shore[at(plan.pos(k))] < 0.0).collect();
        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = roads.iter().flat_map(|r| r.curve()).filter(|q| plan.edge(*q) > 0.0).map(|q| plan.node(q)).collect();
        while let Some(k) = stack.pop() {
            if std::mem::replace(&mut seen[k], true) {
                continue;
            }
            let (x, y) = (k % plan.w, k / plan.w);
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < plan.w && ny < plan.h && !shut[ny * plan.w + nx] {
                    stack.push(ny * plan.w + nx);
                }
            }
        }
        seen.into_iter().map(|s| !s).collect::<Vec<bool>>()
    };
    let thick = |q: P| -> f32 {
        let c = ((fbm(q, 11.0, seed) - 0.45) / 0.12).clamp(0.0, 1.0);
        let wet = (1.0 - shore[at(q)] / 6.0).clamp(0.0, 1.0);
        let rim = (1.0 - plan.edge(q) / 7.0).clamp(0.0, 1.0);
        // Вдоль дороги лес расступается.
        let way = 1.0 - smooth(1.0, 6.0, road[at(q)]);
        let base = 0.08 + 0.92 * c * c * (3.0 - 2.0 * c) + 0.35 * wet + 0.35 * rim - 0.3 * way + (density - 0.5) * 0.7;
        if lost[plan.node(q)] { base.max(0.85) } else { base.clamp(0.0, 1.0) }
    };
    let free = |q: P, by: f32| plan.places.iter().all(|p| p.out(q) > by);
    let steep = |m: &Map, q: P, r: f32, lim: f32| m.relief.as_ref().is_some_and(|l| l.steepest(q, r) > lim);
    let solid: Vec<(P, f32)> = m.props.iter().filter(|q| !q.ground).map(|q| (q.pos, q.size[0].max(q.size[1]) * q.scale * 0.5)).collect();
    let tents: Vec<[P; 4]> = m.props.iter().filter(|q| {
        let camp = plan.places.iter().any(|p| matches!(p.what, What::Camp(_)) && p.out(q.pos) < 0.5);
        camp && !q.ground && q.size[0].max(q.size[1]) * q.scale > 1.6
    }).map(|q| q.corners()).collect();
    let bridges: Vec<P> = river.map_or(Vec::new(), |s| roads.iter().filter_map(|r| crossing(r, &s.water)).map(|c| c.0).collect());
    let mut trees: Vec<(P, f32, f32)> = Vec::new();
    for _ in 0..(w * h * 4.0) as i32 {
        let q = [rng.random() as f32 * w, rng.random() as f32 * h];
        let d = thick(q);
        if d < 0.15 {
            continue;
        }
        let scale = 0.75 + 0.6 * d + rng.random() as f32 * 0.2;
        let space = (1.3 + scale) / d.max(0.3).sqrt();
        // Крона — около двух клеток на единицу размера: над тропой и водой её край, а не вся.
        if road[at(q)] < 0.3 + 1.6 * scale
            || shore[at(q)] < 0.9 * scale - 0.3
            || !free(q, 0.2 + scale * 1.5)
            || steep(m, q, 0.9, 1.0)
            || bridges.iter().any(|c| gap(*c, q) < 6.5)
            || solid.iter().any(|(c, r)| gap(*c, q) < r + 1.0)
            || !trees.iter().all(|&(t, _, g)| gap(t, q) >= (space + g) / 2.0)
        {
            continue;
        }
        trees.push((q, scale, space));
    }
    let under: Vec<(P, f32)> = trees.iter().map(|&(t, s, _)| (t, 1.8 * s + 0.6)).collect();
    let floor = soil(m, soils.under);
    let shade = blobs(m, &under, 0.15, 0.8);
    m.paint(Layer::Floor, floor, &shade);
    // Низкое — до деревьев: кроны накрывают камни и кусты, а не наоборот.
    let winter = p.options.season == Season::Winter;
    let mut low: Vec<(P, f32)> = Vec::new();
    let logs = !missing("wild_log");
    for _ in 0..(w * h * (0.05 + density * 0.05) * look.brush.max(0.5)) as i32 {
        let q = [rng.random() as f32 * w, rng.random() as f32 * h];
        let d = thick(q);
        if road[at(q)] < 0.6 || shore[at(q)] < 0.5 || !free(q, 0.2) || steep(m, q, 0.6, 1.1) || plan.edge(q) < 0.6 {
            continue;
        }
        if trees.iter().any(|(t, ..)| gap(*t, q) < 1.3) || low.iter().any(|(c, r)| gap(*c, q) < r + 0.7) || solid.iter().any(|(c, r)| gap(*c, q) < r + 0.7) {
            continue;
        }
        let roll = rng.random() as f32;
        // Бревно лежит на прогалине: под кроной от него видны одни концы.
        let glade = trees.iter().all(|&(t, s, _)| gap(t, q) > 1.6 * s + 1.4) && free(q, 2.4) && road[at(q)] > 2.2 && shore[at(q)] > 2.2;
        let (slot, scale, r): (&str, f32, f32) = if logs && glade && roll < 0.08 {
            ("wild_log", 0.8 + rng.random() as f32 * 0.2, 1.6)
        } else if roll < 0.24 {
            ("boulder", 0.6 + rng.random() as f32 * 0.9, 0.8)
        } else if roll < 0.3 && d > 0.4 {
            ("stump", 0.9, 0.7)
        } else if winter && roll > 0.55 {
            continue;
        } else {
            (look.bush, 0.6 + rng.random() as f32 * 0.6, 0.7)
        };
        if missing(slot) {
            continue;
        }
        let pick = pick_of(slot);
        let long = pick.size[0].max(pick.size[1]);
        let fit = match slot {
            "boulder" => 1.0 / long,
            "stump" => (1.1 / long).min(1.0),
            _ => 1.0,
        };
        drop_as(m, slot, &pick, q, rng.random() as f32 * 360.0, scale * fit);
        low.push((q, r));
    }
    // Луга: трава и цветы куртинами, где леса нет.
    if !winter {
        for slot in ["tussock", "ruin_flower_white", "tussock", "ruin_flower_yellow", "fern"] {
            let kinds = if slot == "fern" { vec![asset(slot)] } else { small(slot) };
            if missing(slot) || kinds.is_empty() {
                continue;
            }
            let (thin, wide) = if slot.contains("flower") { (1.1, 1.5) } else { (0.7, 1.05) };
            for _ in 0..(w * h / 70.0) as i32 {
                let c = [rng.random() as f32 * w, rng.random() as f32 * h];
                let open = thick(c) < 0.35;
                if open == (slot == "fern") {
                    continue;
                }
                for _ in 0..if slot.contains("flower") { rng.int(8, 18) } else { rng.int(4, 9) } {
                    let q = [c[0] + (rng.random() as f32 - 0.5) * 3.2, c[1] + (rng.random() as f32 - 0.5) * 2.6];
                    let built = plan.places.iter().any(|p| matches!(p.what, What::Farm | What::Ruin | What::Graves) && p.out(q) < 0.4);
                    if plan.edge(q) < 0.2 || road[at(q)] < 0.2 || shore[at(q)] < 0.2 || built || !free(q, -0.8) || steep(m, q, 0.3, 1.1) || solid.iter().any(|(c, r)| gap(*c, q) < r + 0.3) {
                        continue;
                    }
                    let pick = &kinds[rng.int(0, kinds.len() as i32 - 1) as usize];
                    drop_as(m, slot, pick, q, rng.random() as f32 * 360.0, thin + rng.random() as f32 * (wide - thin));
                    if let Some(t) = m.props.last_mut() {
                        t.ground = true;
                        t.shadow = Some(false);
                    }
                }
            }
        }
    }
    for &(q, scale, _) in &trees {
        let slot = if rng.chance(look.bare) { "tree_bare" } else { tree_slot(p.options.season) };
        drop(m, slot, q, rng.random() as f32 * 360.0, scale);
        super::crown_beside(m, &tents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Река — одна вода на одном уровне от края до края карты, ниже берега; у каждого её места своё
    /// течение; дно без колей, а концы моста — на сухом и на дороге. Пруд с водой там, где вырыт.
    fn waters(m: &Map, marks: &wear::Marks, what: &str) {
        let inside = |q: P| q[0] > 0.3 && q[1] > 0.3 && q[0] < m.width as f32 - 0.3 && q[1] < m.height as f32 - 0.3;
        for (at, slot, level) in &marks.pours {
            let d = m.dents.as_ref().unwrap();
            let pool = &d.pools[d.pool_at(*at).unwrap_or_else(|| panic!("{what}: {slot} у {at:?} сухой"))];
            assert!(pool.level < 0.0 && pool.level > level - 0.12, "{what}: {slot} на {}, а не на {level}", pool.level);
        }
        let Some(bed) = &marks.river else {
            assert!(m.flows.is_empty(), "{what}: течение без реки");
            return;
        };
        let d = m.dents.as_ref().unwrap();
        let river = d.pool_at(bed.at).unwrap_or_else(|| panic!("{what}: русло сухое"));
        assert!((d.pools[river].level - bed.level).abs() < 0.02 && bed.level < -0.2, "{what}: вода на {}", d.pools[river].level);
        let rings: Vec<Vec<P>> = m.flows.iter().map(|f| f.points.iter().copied().chain([f.points[0]]).collect()).collect();
        for q in bed.line.iter().filter(|q| inside(**q)) {
            assert_eq!(d.pool_at(*q), Some(river), "{what}: река прервана у {q:?}");
            // Шов — только под мостом.
            let seam = m.props.iter().any(|b| map::bridge_by_name(&b.asset) && gap(b.pos, *q) < 0.7);
            assert!(seam || rings.iter().filter(|r| crate::export::inside(*q, r)).count() == 1, "{what}: течение у {q:?}");
        }
        d.worn.for_each_nonzero(|i, j, _| {
            let q = [i as f32 + 0.5, j as f32 + 0.5].map(|v| v / crate::dents::PER as f32);
            assert!(bed.far(q) > -0.6, "{what}: колея по дну у {q:?}");
        });
        for b in m.props.iter().filter(|q| map::bridge_by_name(&q.asset)) {
            let along = if b.size[0] >= b.size[1] { b.rot } else { b.rot + 90.0 };
            let half = b.size[0].max(b.size[1]) * b.scale / 2.0;
            for side in [-1.0, 1.0] {
                let end = add(b.pos, ray(along.to_radians()), side * half);
                assert!(!inside(end) || d.pool_at(end) != Some(river), "{what}: конец моста в воде у {end:?}");
                let road = m.paths.iter().map(|p| p.distance(end)).fold(f32::INFINITY, f32::min);
                assert!(road < 1.4, "{what}: мост у {end:?} мимо дороги на {road:.1}");
            }
        }
    }

    /// Местность такого размера во все времена года и со всяким рельефом: «Проверка» молчит,
    /// большая дорога не идёт сквозь дом, а у холмов нет столбиков и ямок в пару клеток.
    fn holds(size: [u32; 2], seeds: &[&str]) {
        for (n, seed) in seeds.iter().enumerate() {
            for (k, hills) in Hills::ALL.into_iter().enumerate() {
                let season = Season::ALL[(n + k) % Season::ALL.len()];
                let what = format!("«{seed}» {size:?} {hills:?} {season:?}");
                let plan = Plan::random(&crate::generate::Options { kind: crate::generate::Kind::Wilds, seed: seed.to_string(), hills, season, ..Default::default() }, size);
                let mut m = Map::new(size[0], size[1]);
                let (r, marks) = build_marked(&mut m, &plan, 0, Palette::builtin()).unwrap();
                assert!(r.count >= 2, "{what}: мест {}", r.count);
                assert!(r.warnings.is_empty(), "{what}: {:?}", r.warnings);
                let bad: Vec<String> = super::super::dungeon::staging::audit_open(&m).into_iter().map(|i| i.text).collect();
                assert!(bad.is_empty(), "{what}: {bad:?}");
                let own = m.props.iter().map(|q| &q.asset).chain(m.materials.iter().filter_map(|k| if let Paint::Texture(t) = &k.paint { Some(t) } else { None }));
                let alien: Vec<&String> = own.filter(|k| !library::is_builtin_key(library::untint(k).1)).collect();
                assert!(alien.is_empty(), "{what}: {alien:?}");
                for p in m.paths.iter().filter(|p| p.width > 2.0) {
                    for q in p.curve() {
                        let under = m.roofs.iter().any(|r| q[0] > r.a[0] && q[0] < r.b[0] && q[1] > r.a[1] && q[1] < r.b[1]);
                        assert!(!under, "{what}: дорога под крышей у {q:?}");
                    }
                }
                // Тропа и отворот к хутору начинаются от другой дороги, а не посреди луга.
                let roads: Vec<&Path> = m.paths.iter().filter(|p| [1.25, 1.5, 2.1].contains(&p.width)).collect();
                for p in roads.iter().filter(|p| p.width < 2.0) {
                    let end = p.points[p.points.len() - 1];
                    let near = roads.iter().filter(|r| !std::ptr::eq(**r, *p)).flat_map(|r| r.curve()).map(|q| gap(q, end)).fold(f32::INFINITY, f32::min);
                    assert!(near < 1.2, "{what}: тропа обрывается у {end:?}, до дороги {near:.1}");
                }
                waters(&m, &marks, &what);
                let Some(land) = &m.relief else { continue };
                for e in crate::relief::edges(land).iter().filter(|e| e.closed) {
                    let around: f32 = e.points.windows(2).map(|s| gap(s[0], s[1])).sum();
                    assert!(around > 12.0, "{what}: кратер в обхвате {around:.1} у {:?}", e.points[0]);
                }
            }
        }
    }

    /// Всё, чего на местности быть не должно: камень в доме, вещь на дороге, на обрыве и боком на
    /// ямке, тропа сквозь дом и по обрыву, а просьба — пропавшая или в чужом доме.
    fn flaws(m: &Map, marks: &wear::Marks, asked: &[&str], told: &[String], palette: &Palette) -> Vec<String> {
        let mut out = Vec::new();
        let inside = |q: P| q[0] > 0.1 && q[1] > 0.1 && q[0] < m.width as f32 - 0.1 && q[1] < m.height as f32 - 0.1;
        let home = |q: P| inside(q) && m.rooms.at((q[1] * 4.0) as usize * m.rooms.w + (q[0] * 4.0) as usize) >= 128;
        let steep = |q: P| m.relief.as_ref().is_some_and(|r| r.steepest(q, 0.2) > CLIFF);
        let lift = |q: P| m.dents.as_ref().map_or(0.0, |d| d.lift_at(q).abs());
        let roads: Vec<(Vec<P>, f32)> = marks.roads.iter().flatten().map(|&k| (m.paths[k].curve(), m.paths[k].width)).collect();
        for (line, width) in &roads {
            let n = line.iter().filter(|q| home(**q)).count();
            if n > 1 {
                out.push(format!("дорога {width} сквозь дом: {n} точек"));
            }
            let fence: Vec<P> = m.walls.iter().filter(|w| w.low && !w.is_decor()).flat_map(|w| w.segments()).filter_map(|s| line.iter().copied().find(|q| map::segment_distance(*q, s.0, s.1) < 0.1)).collect();
            if !fence.is_empty() {
                out.push(format!("дорога {width} сквозь ограду у {:?}", fence[0]));
            }
            let n = line.iter().filter(|q| inside(**q) && steep(**q)).count();
            if n > 6 {
                out.push(format!("дорога {width} по обрыву: {n} точек"));
            }
        }
        let wanted = |q: &Prop| asked.iter().any(|a| palette.fits(a, &q.asset));
        for q in m.props.iter().filter(|q| !q.ground && !q.is_canopy() && !q.with_walls() && !map::bridge_by_name(&q.asset)) {
            let name = q.asset.rsplit(['/', ':']).next().unwrap_or_default().to_lowercase();
            let probes: Vec<P> = q.corners().iter().map(|c| mix(q.pos, *c, 0.6)).chain([q.pos]).collect();
            if roads.iter().any(|(line, width)| probes.iter().any(|p| line.iter().any(|s| gap(*p, *s) < width / 2.0 - 0.25))) {
                out.push(format!("на дороге {name} у {:?}", q.pos));
            }
            if ["rubble", "boulder", "stump"].iter().any(|w| name.contains(w)) && home(q.pos) {
                out.push(format!("в доме {name} у {:?}", q.pos));
            }
            // Стол и у хозяев свой.
            if ["rubble", "boulder", "barrel", "crate"].iter().any(|w| name.contains(w)) && steep(q.pos) {
                out.push(format!("на обрыве {name} у {:?}", q.pos));
            }
            if wanted(q) && (home(q.pos) && !name.contains("table") || steep(q.pos) || lift(q.pos) > 0.15) {
                out.push(format!("не к месту {name} у {:?}", q.pos));
            }
        }
        for a in asked {
            if !m.props.iter().any(|q| palette.fits(a, &q.asset)) && !told.iter().any(|w| w.contains(&library::label(&key(a)))) {
                out.push(format!("просили {a}: ни его, ни предупреждения"));
            }
        }
        out
    }

    /// Библиотека с вещами из просьб: у каждой по два вида, как в настоящих паках.
    fn own_things() -> Palette {
        use crate::library::{Asset, Kind as K};
        let a = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = ["Anvil_Metal_Gray_A1_1x1", "Anvil_Metal_Gray_A2_1x1", "Table_Wood_Light_A1_2x1", "Table_Wood_Light_A2_2x1", "Altar_Stone_A1_2x1", "Altar_Stone_A2_2x1", "Statue_Stone_A1_1x1", "Statue_Stone_A2_1x1"];
        Palette::from_library(&names.map(a), Box::new(crate::palette::fake_measure))
    }

    /// Карты перебором; всё найденное — одним списком.
    fn sweep(size: [u32; 2], seeds: std::ops::Range<usize>, word: &str, tune: &dyn Fn(usize, &mut Plan)) -> Vec<String> {
        let mut all = Vec::new();
        for i in seeds {
            let (hills, season) = (Hills::ALL[i % 4], Season::ALL[i % 5]);
            let mut p = Plan::random(&crate::generate::Options { kind: crate::generate::Kind::Wilds, seed: format!("{word}{i}"), hills, season, ..Default::default() }, size);
            tune(i, &mut p);
            let own = || if p.assets == Assets::Library { own_things() } else { Palette::builtin() };
            let mut m = Map::new(size[0], size[1]);
            let (r, marks) = build_marked(&mut m, &p, 0, own()).unwrap();
            let asked: Vec<&str> = p.objects.iter().map(String::as_str).collect();
            all.extend(flaws(&m, &marks, &asked, &r.warnings, &own()).into_iter().map(|f| format!("«{word}{i}» {size:?} {hills:?} {season:?}: {f}")));
        }
        all
    }

    /// Что просили — на карте или в предупреждении: уборка чужую просьбу не выкидывает, хоть
    /// картинка и из библиотеки, и стоит оно на ровном месте под небом.
    #[test]
    fn what_was_asked_for_is_there() {
        let bad = sweep([40, 30], 0..12, "рев", &|i, p| {
            p.objects = ["anvil", "altar", "statue", "table"].map(String::from).to_vec();
            p.assets = if i % 3 == 2 { Assets::Builtin } else { Assets::Library };
        });
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Хозяин выбирается только у вида «Лагерь»: местность от него не меняется.
    #[test]
    fn a_wild_ignores_whose_camp_was_asked_for() {
        let map = |kind, host| {
            let p = Plan::random(&crate::generate::Options { kind, seed: "чей".into(), host, ..Default::default() }, [44, 34]);
            let mut m = Map::new(44, 34);
            build_marked(&mut m, &p, 0, Palette::builtin()).unwrap();
            m.to_json()
        };
        let (wild, camp) = (crate::generate::Kind::Wilds, crate::generate::Kind::Camp);
        assert!(map(wild, Host::Auto) == map(wild, Host::Goblins), "местность та же");
        assert!(map(camp, Host::Hunters) != map(camp, Host::Goblins), "а лагерь другой");
    }

    #[test]
    fn an_abandoned_wild_has_no_rubble_indoors() {
        let bad = sweep([40, 30], 0..12, "рев", &|_, p| p.mood = Mood::Abandoned);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn trails_go_round_the_houses_and_camps_off_the_road() {
        let mut bad = sweep([40, 30], 30..31, "рев", &|_, _| ());
        bad.extend(sweep([40, 30], 37..38, "рев", &|_, _| ()));
        bad.extend(sweep([56, 42], 53..54, "рев", &|_, _| ()));
        bad.extend(sweep([56, 42], 59..60, "рев", &|_, _| ()));
        bad.extend([1, 18, 22, 23, 38].into_iter().flat_map(|i| sweep([56, 42], i..i + 1, "рев", &|_, _| ())));
        let side = |i: usize, p: &mut Plan| p.river = [River::North, River::East, River::South, River::West][i / 4 % 4];
        bad.extend(sweep([16, 30], 0..16, "река", &side));
        bad.extend(sweep([24, 24], 0..16, "река", &side));
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Лагеря перебором: костёр посреди карты и в стороне от дороги, «Проверка» молчит, в палатку
    /// можно войти. `own` — с палатками, повозками и кострами из библиотеки.
    fn camps(host: Host, sizes: &[[u32; 2]], own: bool) -> Vec<String> {
        use crate::library::{Asset, Kind as K};
        let a = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = [
            "Tent_Cloth_Tan_A1_3x3", "Tent_Cloth_Red_A1_3x3", "Tent_Cloth_Tan_B2_2x2", "Tent_Cloth_Red_B2_2x2", "Tent_Cloth_Tan_E2_4x4", "Tent_Cloth_Red_E2_4x4", "Tent_Leather_Tan_B2_2x2", "Tent_Leather_Tan_E2_4x4",
            "Campfire_Wood_Ashen_Stone_Earthy_Lit_C1_2x2", "Wagon_Wood_Ashen_A3_3x6", "Wagon_Wood_Ashen_B3_3x6", "Barrel_Wood_Ashen_A_1x1", "Crate_Wood_Ashen_A_1x1", "Cage_Wood_Ashen_A_2x2",
        ];
        let palette = || if own { Palette::from_library(&names.map(a), Box::new(crate::palette::fake_measure)) } else { Palette::builtin() };
        let mut all = Vec::new();
        for (i, &size) in sizes.iter().enumerate() {
            let (hills, season) = (Hills::ALL[(i + host as usize) % 4], Season::ALL[(i + host as usize) % 5]);
            let seed = format!("стан{i}");
            let what = format!("{host:?} «{seed}» {size:?} {hills:?} {season:?}");
            let mut p = Plan::random(&crate::generate::Options { kind: crate::generate::Kind::Camp, seed, hills, season, host, ..Default::default() }, size);
            p.assets = if own { Assets::Library } else { Assets::Builtin };
            let mut m = Map::new(size[0], size[1]);
            let (r, marks) = build_marked(&mut m, &p, 0, palette()).unwrap();
            let mut bad = flaws(&m, &marks, &[], &r.warnings, &palette());
            bad.extend(r.warnings);
            bad.extend(super::super::dungeon::staging::audit_open(&m).into_iter().map(|i| i.text));
            let mid = [m_half(size[0]), m_half(size[1])];
            let fires = m.props.iter().filter(|q| q.asset.to_lowercase().contains("campfire"));
            if !fires.into_iter().any(|q| gap(q.pos, mid) < size[0].max(size[1]) as f32 * 0.42) {
                bad.push("посреди карты нет костра".into());
            }
            let tents: Vec<&Prop> = m.props.iter().filter(|q| q.is_tent()).collect();
            // У обоза шатёр один, зато возы.
            if own && size[0].min(size[1]) > 25 && tents.len() < if host == Host::Merchants { 1 } else { 2 } {
                bad.push(format!("палаток {}", tents.len()));
            }
            bad.extend(m.props.iter().filter(|q| q.asset.contains("/Tent_") && q.open.is_none()).map(|q| format!("палатка без входа у {:?}", q.pos)));
            // Крона не накрывает палатку, и ствол в ней не стоит.
            for t in &tents {
                let c = t.corners();
                for k in m.props.iter().filter(|k| k.is_canopy() && !k.is_awning()) {
                    let near = (0..4).map(|i| map::segment_distance(k.pos, c[i], c[(i + 1) % 4])).fold(f32::INFINITY, f32::min);
                    let crown = k.size[0].max(k.size[1]) * k.scale * 0.45;
                    if near < crown - 0.35 || crate::export::inside(k.pos, &[c[0], c[1], c[2], c[3], c[0]]) {
                        bad.push(format!("«{}» {:?}×{:.2} у {:?} на палатке {:?}×{:.2} у {:?}", k.asset, k.size, k.scale, k.pos, t.size, t.scale, t.pos));
                    }
                }
            }
            all.extend(bad.into_iter().map(|f| format!("{what}: {f}")));
        }
        all
    }

    const YARDS: [[u32; 2]; 10] = [[36, 32], [30, 40], [18, 18], [60, 24], [16, 22], [20, 20], [18, 18], [24, 24], [22, 16], [18, 18]];

    #[test]
    fn camps_of_quiet_folk_hold_together() {
        let bad: Vec<String> = [Host::Auto, Host::Travelers, Host::Hunters, Host::Merchants].into_iter().flat_map(|h| camps(h, &YARDS, false)).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn camps_of_armed_folk_hold_together() {
        let bad: Vec<String> = [Host::Bandits, Host::Soldiers, Host::Goblins].into_iter().flat_map(|h| camps(h, &YARDS, false)).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Колодец по просьбе — за частоколом или внутри него, но не на кольях.
    #[test]
    fn asked_things_keep_off_the_palisade() {
        let mut bad = Vec::new();
        for i in 0..32 {
            let host = [Host::Bandits, Host::Soldiers][i % 2];
            let mut p = Plan::random(&crate::generate::Options { kind: crate::generate::Kind::Camp, seed: format!("кол{i}"), host, ..Default::default() }, [36, 32]);
            p.objects = ["well", "table", "well", "table"].map(String::from).to_vec();
            let mut m = Map::new(36, 32);
            build_marked(&mut m, &p, 0, Palette::builtin()).unwrap();
            for q in m.props.iter().filter(|q| q.asset == "builtin:well" || q.asset == "builtin:table") {
                let c = q.corners().map(|c| mix(q.pos, c, 0.85));
                let inside = |v: P| crate::export::inside(v, &[c[0], c[1], c[2], c[3], c[0]]);
                if m.walls.iter().flat_map(|k| k.segments()).any(|(a, b)| (0..=8).any(|k| inside(mix(a, b, k as f32 / 8.0)))) {
                    bad.push(format!("«кол{i}» {host:?}: «{}» на частоколе у {:?}", q.asset, q.pos));
                }
            }
        }
        assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
    }

    /// Запустение сыплет камни на землю, а не на палатки.
    #[test]
    fn an_abandoned_camp_has_no_rubble_on_its_tents() {
        use crate::library::{Asset, Kind as K};
        let a = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = ["Tent_Cloth_Tan_A1_3x3", "Tent_Cloth_Tan_B2_2x2", "Tent_Cloth_Tan_E2_4x4", "Tent_Leather_Tan_B2_2x2", "Tent_Leather_Tan_E2_4x4", "Rubble_Pile_Stone_Slate_A2_2x2", "Boulder_Stone_Slate_C1_1x1"];
        let mut bad = Vec::new();
        for i in 0..36 {
            let kind = [crate::generate::Kind::Camp, crate::generate::Kind::Forest][i % 2];
            let mut p = Plan::random(&crate::generate::Options { kind, seed: format!("брошен{i}"), ..Default::default() }, [36, 32]);
            (p.mood, p.assets) = (Mood::Abandoned, Assets::Library);
            let mut m = Map::new(36, 32);
            build_marked(&mut m, &p, 0, Palette::from_library(&names.map(a), Box::new(crate::palette::fake_measure))).unwrap();
            for t in m.props.iter().filter(|t| t.is_awning()) {
                let c = t.corners();
                let on = |q: &&Prop| ["Rubble", "Boulder"].iter().any(|w| q.asset.contains(w)) && crate::export::inside(q.pos, &[c[0], c[1], c[2], c[3], c[0]]);
                bad.extend(m.props.iter().filter(on).map(|q| format!("«брошен{i}» {kind:?}: «{}» на палатке у {:?}", q.asset, t.pos)));
            }
        }
        assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
    }

    #[test]
    fn camps_with_own_tents_have_a_way_in() {
        let bad: Vec<String> = [Host::Travelers, Host::Merchants, Host::Bandits, Host::Soldiers, Host::Goblins].into_iter().flat_map(|h| camps(h, &YARDS[..2], true)).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn a_small_wild_holds_together() {
        holds([24, 24], &["а", "б", "в", "г", "д", "е"]);
        holds([40, 30], &["а", "б", "в", "г", "д"]);
    }

    #[test]
    fn a_wild_holds_together() {
        holds([56, 42], &["а", "б", "в"]);
        holds([36, 60], &["а", "б"]);
    }

    #[test]
    fn a_large_wild_holds_together() {
        holds([70, 60], &["а", "б"]);
    }
}
