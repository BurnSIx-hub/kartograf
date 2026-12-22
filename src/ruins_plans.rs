//! Чем руины были: целые постройки до обвала. Каждая — в своих координатах, лицом
//! куда удобно чертить; на карту её ставит [`choose`]: четверть оборота, отражение и
//! место, где с нужных сторон остаётся поле — под дорогу, ручей, пруд или осаду.
//!
//! У каждой несколько величин, от полной до крошечной: на карту идёт крупнейшая из
//! тех, что помещаются, а изредка — ступенью меньше.

use super::{Dice, P, RuinKind, RuinPlace, add, in_poly, ray};
use std::f32::consts::FRAC_PI_2;

/// Пол по роли: чем его мостить, решает место (`Look::floor`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Floor {
    /// Главный зал.
    Hall,
    /// Помещение поменьше.
    Inner,
    /// Мощёный двор.
    Yard,
    /// Камень под открытым небом: башня без крыши, проезд ворот.
    Open,
    /// Сад посреди двора.
    Garth,
    /// Бассейн.
    Basin,
}

#[derive(Clone)]
pub enum Form {
    Rect([f32; 4]),
    Oval([f32; 4]),
    Poly(Vec<P>),
}

impl Form {
    pub fn has(&self, q: P) -> bool {
        match self {
            Form::Rect(r) => q[0] > r[0] && q[0] < r[2] && q[1] > r[1] && q[1] < r[3],
            Form::Oval(r) => ((q[0] * 2.0 - r[0] - r[2]) / (r[2] - r[0])).powi(2) + ((q[1] * 2.0 - r[1] - r[3]) / (r[3] - r[1])).powi(2) < 1.0,
            Form::Poly(p) => in_poly(q, p),
        }
    }

    /// Рамка фигуры.
    pub fn frame(&self) -> [f32; 4] {
        match self {
            Form::Rect(r) | Form::Oval(r) => *r,
            Form::Poly(p) => p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]),
        }
    }
}

pub struct Column {
    pub at: P,
    /// Толстая, несущая; иначе стройная.
    pub big: bool,
    /// Стоит на парапете — опора аркады.
    pub arcade: bool,
}

pub struct Room {
    pub area: [f32; 4],
    /// Годится под стоянку: есть угол без колонн и вещей.
    pub shelter: bool,
    /// Было под кровлей: на полу её балки.
    pub roofed: bool,
}

pub struct Item {
    pub slot: &'static str,
    pub at: P,
    pub face: P,
    pub claim: f32,
}

/// Кладбище в ограде: где и куда от камня лежит могила.
pub struct Graves {
    pub area: [f32; 4],
    pub face: P,
}

#[derive(Default)]
pub struct Building {
    /// Ломаная, исходная высота и толщина.
    pub walls: Vec<(Vec<P>, f32, f32)>,
    /// Проёмы: середина и ширина.
    pub gaps: Vec<(P, f32)>,
    pub areas: Vec<(Form, Floor)>,
    pub rooms: Vec<Room>,
    pub columns: Vec<Column>,
    pub items: Vec<Item>,
    /// Входы и куда из них выходят; первый — парадный.
    pub entries: Vec<(P, P)>,
    /// Где стену могли пробить осадой: середина куртины и сторона врага.
    pub breaches: Vec<(P, P)>,
    pub graves: Option<Graves>,
    /// Навес у стены, рухнувший целиком.
    pub shed: Option<[f32; 4]>,
    /// Жёлоб для воды: откуда и куда.
    pub channel: Option<(P, P)>,
}

/// Ломаная по дуге: середина, радиус, углы в градусах.
fn arc(c: P, r: f32, from: f32, to: f32, n: usize) -> Vec<P> {
    (0..=n).map(|i| add(c, ray((from + (to - from) * i as f32 / n as f32).to_radians()), r)).collect()
}

fn square([x0, y0, x1, y1]: [f32; 4]) -> Vec<P> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

impl Building {
    fn wall(&mut self, p: impl Into<Vec<P>>, base: f32) {
        self.walls.push((p.into(), base, 0.9));
    }

    /// Ограда или парапет — в один ряд камня.
    fn low(&mut self, p: impl Into<Vec<P>>, base: f32) {
        self.walls.push((p.into(), base, 0.32));
    }

    fn thin(&mut self, p: impl Into<Vec<P>>, base: f32) {
        self.walls.push((p.into(), base, 0.62));
    }

    fn door(&mut self, x: f32, y: f32, w: f32) {
        self.gaps.push(([x, y], w));
    }

    fn floor(&mut self, r: [f32; 4], f: Floor) {
        self.areas.push((Form::Rect(r), f));
    }

    fn room(&mut self, area: [f32; 4], shelter: bool, roofed: bool) {
        self.rooms.push(Room { area, shelter, roofed });
    }

    fn item(&mut self, slot: &'static str, x: f32, y: f32, face: P, claim: f32) {
        self.items.push(Item { slot, at: [x, y], face, claim });
    }

    fn column(&mut self, x: f32, y: f32, big: bool) {
        self.columns.push(Column { at: [x, y], big, arcade: false });
    }

    /// Рамка всего, что начерчено.
    fn frame(&self) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut grow = |q: P, r: f32| b = [b[0].min(q[0] - r), b[1].min(q[1] - r), b[2].max(q[0] + r), b[3].max(q[1] + r)];
        for (p, _, th) in &self.walls {
            p.iter().for_each(|&q| grow(q, th / 2.0));
        }
        for (f, _) in &self.areas {
            let r = f.frame();
            grow([r[0], r[1]], 0.0);
            grow([r[2], r[3]], 0.0);
        }
        self.items.iter().for_each(|i| grow(i.at, 0.8));
        b
    }

    /// Отразить, повернуть на `quarter` четвертей и сдвинуть.
    fn place(&mut self, mirror: bool, quarter: i32, off: P) {
        let turn = |[x, y]: P| {
            let mut q = if mirror { [-x, y] } else { [x, y] };
            for _ in 0..quarter {
                q = [-q[1], q[0]];
            }
            q
        };
        let at = |q: P| add(turn(q), off, 1.0);
        let rect = |r: [f32; 4]| {
            let (a, b) = (at([r[0], r[1]]), at([r[2], r[3]]));
            [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
        };
        self.walls.iter_mut().for_each(|w| w.0.iter_mut().for_each(|q| *q = at(*q)));
        self.gaps.iter_mut().for_each(|g| g.0 = at(g.0));
        for (f, _) in &mut self.areas {
            match f {
                Form::Rect(r) | Form::Oval(r) => *r = rect(*r),
                Form::Poly(p) => p.iter_mut().for_each(|q| *q = at(*q)),
            }
        }
        self.rooms.iter_mut().for_each(|r| r.area = rect(r.area));
        self.columns.iter_mut().for_each(|c| c.at = at(c.at));
        for i in &mut self.items {
            (i.at, i.face) = (at(i.at), turn(i.face));
        }
        for e in self.entries.iter_mut().chain(&mut self.breaches) {
            *e = (at(e.0), turn(e.1));
        }
        if let Some(g) = &mut self.graves {
            (g.area, g.face) = (rect(g.area), turn(g.face));
        }
        self.shed = self.shed.map(rect);
        self.channel = self.channel.map(|(a, b)| (at(a), at(b)));
    }
}

const UP: P = [0.0, -1.0];
const DOWN: P = [0.0, 1.0];
const LEFT: P = [-1.0, 0.0];
const RIGHT: P = [1.0, 0.0];

/// Монастырь: церковь с апсидой, башня, клуатр с колодцем, капитул, трапезная,
/// кладбище. Меньше — церковь с погостом, ещё меньше — часовня.
fn monastery(d: &mut Dice, size: usize) -> Building {
    let mut b = Building::default();
    let (l, w) = match size {
        0..=2 => (d.f(14.5, 17.5), d.f(7.6, 8.6)),
        3 => (d.f(12.0, 14.0), d.f(7.2, 8.0)),
        4 => (d.f(8.0, 9.5), d.f(5.6, 6.4)),
        _ => (d.f(5.6, 6.2), d.f(4.6, 5.0)),
    };
    let mid = w / 2.0;
    // Апсида; у крошечной часовни вместо неё глухая стена.
    let apse = size < 5;
    let neck = if size < 4 { 2.4 } else { 0.8 };
    let r = mid - 0.9;
    let chapel = size < 3 && d.chance(0.75);
    let mut top = vec![[0.0, w], [0.0, 0.0]];
    if chapel {
        top.extend([[l - 5.0, 0.0], [l - 5.0, -3.0], [l, -3.0], [l, 0.5]]);
    } else {
        top.push([l, 0.0]);
    }
    if apse {
        top.push([l + neck, mid - r]);
        b.wall(top, 0.9);
        b.wall(arc([l + neck + 0.3, mid], r, -86.0, 86.0, 14), 0.84);
        b.wall([[l + neck, mid + r], [l, w], [0.0, w]], 0.95);
        let mut hall = arc([l + neck + 0.3, mid], r, -90.0, 90.0, 14);
        hall.extend([[l - 0.4, w], [l - 0.4, 0.4]]);
        b.areas.push((Form::Poly(hall), Floor::Hall));
        b.item("ruin_altar", l + neck + 0.4, mid, LEFT, 1.1);
    } else {
        top.extend([[l, w], [0.0, w]]);
        b.wall(top, 0.9);
        b.item("ruin_altar", l - 1.1, mid, LEFT, 1.0);
    }
    b.floor([0.0, 0.0, l, w], Floor::Hall);
    b.room([0.4, 0.4, l, w - 0.4], size >= 4, true);
    b.door(0.0, mid, if size < 4 { 2.2 } else { 1.6 });
    if chapel {
        b.floor([l - 5.0, -3.0, l, 0.5], Floor::Hall);
        b.item("ruin_statue", l - 2.5, -1.4, DOWN, 1.0);
    }
    if w > 7.0 {
        let n = ((l - 1.6) / 3.0) as i32;
        for i in 0..n {
            let x = 2.6 + (l - 3.4) * i as f32 / (n - 1).max(1) as f32;
            b.column(x, w * 0.31, false);
            b.column(x, w * 0.69, false);
        }
    }
    if size == 0 || size == 2 || size == 3 {
        b.wall(arc([-3.6, 0.5], 2.6, 30.0, 390.0, 26), 0.74);
        b.areas.push((Form::Oval([-6.0, -1.9, -1.2, 2.9]), Floor::Open));
        b.room([-5.4, -1.3, -1.8, 2.3], false, false);
        b.door(-3.6 + 2.6 * 0.93, 0.5 + 2.6 * 0.36, 1.5);
    }
    if size < 3 {
        // Клуатр: сад с колодцем, вокруг крытый ход за аркадой.
        let (x0, x1) = (1.0, l - 1.6);
        let (y0, y1) = (w, w + (x1 - x0) * d.f(0.86, 0.96));
        b.wall([[x0, y0 + 0.4], [x0, y1]], 0.78);
        b.wall([[x0, y1], [x1, y1]], 0.74);
        b.wall([[x1, y0 + 0.4], [x1, y1]], 0.86);
        b.floor([x0, y0, x1, y1], Floor::Yard);
        let g = [x0 + 2.8, y0 + 2.9, x1 - 2.8, y1 - 2.7];
        b.floor(g, Floor::Garth);
        b.room([x0, y0, x1, y1], false, false);
        for (p, q) in [([g[0], g[1]], [g[2], g[1]]), ([g[2], g[1]], [g[2], g[3]]), ([g[2], g[3]], [g[0], g[3]]), ([g[0], g[3]], [g[0], g[1]])] {
            b.low([p, q], 0.44);
            let m = super::mix(p, q, 0.5);
            b.door(m[0], m[1], 1.7);
            let n = (super::gap(p, q) / 1.65).round().max(2.0) as i32;
            for i in 0..n {
                b.columns.push(Column { at: super::mix(p, q, i as f32 / n as f32), big: true, arcade: true });
            }
        }
        let (gx, gy) = ((g[0] + g[2]) / 2.0, (g[1] + g[3]) / 2.0);
        b.item("ruin_well", gx, gy, DOWN, 1.3);
        b.door(x0, gy, 2.4);
        b.door(x0 + 3.0, w, 1.6);
        b.door(x1 - 1.6, w, 1.6);
        b.entries.push(([x0, gy], LEFT));
        if size < 2 {
            // Капитул: зал совета с каменными скамьями и комната рядом.
            let (c0, c1, m) = (x1, x1 + d.f(6.4, 7.4), y0 + 1.2 + (y1 - y0 - 1.2) * 0.47);
            b.wall([[c0, y0 + 1.2], [c1, y0 + 1.2], [c1, y1], [c0, y1]], 0.9);
            b.wall([[c0 + 0.4, m], [c1 - 0.4, m]], 0.76);
            b.floor([c0, y0 + 1.2, c1, y1], Floor::Inner);
            b.room([c0 + 0.4, y0 + 1.6, c1 - 0.4, m - 0.4], false, true);
            b.room([c0 + 0.4, m + 0.4, c1 - 0.4, y1 - 0.4], true, true);
            b.door(c0, (y0 + 1.2 + m) / 2.0, 1.5);
            b.door(c0, (m + y1) / 2.0, 1.5);
            b.door((c0 + c1) / 2.0, m, 1.5);
            b.item("ruin_bench_damaged", c0 + 2.2, y0 + 2.15, DOWN, 1.0);
            b.item("ruin_bench", c0 + 4.5, y0 + 2.15, DOWN, 1.0);
            b.item("ruin_bench", c0 + 1.6, m - 0.95, UP, 1.0);
            b.item("ruin_bench_fallen", c0 + 3.4, (y0 + 1.6 + m) / 2.0, [0.4, 0.9], 0.8);
        }
        if size == 0 {
            // Трапезная.
            let y2 = y1 + d.f(5.2, 5.8);
            b.wall([[x0, y1 + 0.4], [x0, y2], [x1, y2], [x1, y1 + 0.4]], 0.6);
            b.floor([x0, y1, x1, y2], Floor::Inner);
            b.room([x0 + 0.4, y1 + 0.4, x1 - 0.4, y2 - 0.4], true, true);
            b.door(gx, y1, 1.8);
        }
    }
    b.entries.push(([0.0, mid], LEFT));
    if size < 5 {
        // Погост вдоль глухой стены церкви.
        let (g0, g1) = (if size < 4 { 1.0 } else { 0.4 }, if chapel { l - 6.0 } else { l - 1.0 });
        let deep = if size < 4 { d.f(5.0, 5.8) } else { 3.4 };
        b.low([[g0, -0.6], [g0, -deep], [g1, -deep], [g1, -0.6]], 0.42);
        b.door(g1 - 1.6, -deep, 1.6);
        b.graves = Some(Graves { area: [g0 + 0.6, 0.6 - deep, g1 - 0.4, -0.8], face: DOWN });
    }
    b
}

/// Башня крепости: круглая или квадратная.
fn tower(b: &mut Building, c: P, r: f32, round: bool, base: f32) {
    let sq = [c[0] - r, c[1] - r, c[0] + r, c[1] + r];
    if round {
        b.wall(arc(c, r, 60.0, 420.0, 26), base);
        b.areas.push((Form::Oval(sq), Floor::Open));
    } else {
        b.wall(square(sq), base);
        b.floor(sq, Floor::Open);
    }
    b.room([c[0] - r * 0.7, c[1] - r * 0.7, c[0] + r * 0.7, c[1] + r * 0.7], false, false);
}

/// Застава: стена с башнями, ворота, донжон, казарма, навес, колодец во дворе.
/// Меньше — двор с парой башен, ещё меньше — одинокая башня с оградой.
fn outpost(d: &mut Dice, size: usize) -> Building {
    let mut b = Building::default();
    let round = d.chance(0.6);
    if size >= 2 {
        // Сторожевая башня; у той, что побольше, — двор за низкой стеной.
        let r = if size == 2 { d.f(2.9, 3.4) } else { 2.5 };
        tower(&mut b, [r, r], r, round, 0.95);
        b.rooms[0].shelter = r > 2.8;
        b.door(r * 2.0, r, 1.5);
        if size > 2 {
            b.entries.push(([r * 2.0, r], RIGHT));
            return b;
        }
        let (w, h) = (r * 2.0 + d.f(6.5, 8.5), r * 2.0 + d.f(2.5, 4.0));
        b.thin([[r * 1.8, 0.4], [w, 0.4], [w, h], [0.6, h], [0.6, r * 1.9]], 0.6);
        b.floor([0.6, 0.4, w, h], Floor::Yard);
        b.room([r * 2.0 + 0.4, 0.8, w - 0.4, h - 0.4], true, false);
        b.door(w, h * 0.55, 2.2);
        b.entries.push(([w, h * 0.55], RIGHT));
        b.breaches.push((([(r * 2.0 + w) / 2.0, h]), DOWN));
        b.item("ruin_well", w - 2.6, h - 2.4, DOWN, 1.3);
        return b;
    }
    let full = size == 0;
    let (w, h) = if full { (d.f(20.0, 23.5), d.f(17.0, 19.5)) } else { (d.f(14.5, 16.5), d.f(13.0, 14.5)) };
    let r = if full { 2.5 } else { 2.1 };
    for (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)] {
        // Во дворе поменьше башни только со стороны ворот.
        if full || y > 0.0 {
            tower(&mut b, [x, y], r, round, 0.86);
            let (sx, sy) = (if x > 0.0 { -1.0 } else { 1.0 }, if y > 0.0 { -1.0 } else { 1.0 });
            let k = if round { r * 0.707 } else { r };
            b.door(x + sx * k, y + if round { sy * k } else { sy * r * 0.35 }, 1.5);
        }
    }
    let t = if full { r } else { 0.0 };
    b.wall([[t, 0.0], [w - t, 0.0]], 0.88);
    b.wall([[w, t], [w, h - r]], 0.9);
    b.wall([[0.0, h - r], [0.0, t]], 0.88);
    let gx = w * d.f(0.46, 0.54);
    // У малого двора ворота без башен — между двумя поперечными столбами кладки.
    let half = if full { 5.0 } else { 2.05 };
    b.wall([[w - r, h], [gx + half, h]], 0.86);
    b.wall([[gx - half, h], [r, h]], 0.86);
    b.floor([0.0, 0.0, w, h], Floor::Yard);
    b.room([0.4, 0.4, w - 0.4, h - 0.4], false, false);
    // Ворота: две башни с проездом между ними.
    let (g0, g1, in_) = (h - if full { 1.8 } else { 0.9 }, h + if full { 2.2 } else { 1.7 }, 1.6);
    for s in [-1.0f32, 1.0] {
        if !full {
            b.wall([[gx + s * half, g0], [gx + s * half, g1]], 0.95);
            continue;
        }
        let (p, q) = ((gx + s * in_).min(gx + s * half), (gx + s * in_).max(gx + s * half));
        b.wall(square([p, g0, q, g1]), 0.92);
        b.floor([p, g0, q, g1], Floor::Inner);
        b.door((p + q) / 2.0, g0, 1.4);
        b.room([p + 0.4, g0 + 0.4, q - 0.4, g1 - 0.4], false, true);
    }
    b.floor([gx - in_, g0 - 0.2, gx + in_, g1 + 0.2], Floor::Open);
    b.entries.push(([gx, g1], DOWN));
    b.breaches.extend([([0.0, h * 0.48], LEFT), ([w, h * 0.55], RIGHT)]);
    // Донжон — в дальнем углу от ворот.
    let (kw, kh) = if full { (d.f(8.0, 9.0), d.f(7.6, 8.6)) } else { (d.f(6.2, 6.8), d.f(5.8, 6.4)) };
    let k = [w - 2.6 - kw, 2.6, w - 2.6, 2.6 + kh];
    b.wall(square(k), 0.95);
    b.floor(k, Floor::Inner);
    b.door(k[0], k[1] + kh * 0.5, 1.6);
    if full {
        let m = k[0] + kw * 0.56;
        b.wall([[m, k[1] + 0.4], [m, k[3] - 0.4]], 0.78);
        b.door(m, k[1] + kh * 0.76, 1.5);
        b.room([k[0] + 0.4, k[1] + 0.4, m - 0.4, k[3] - 0.4], true, true);
        b.room([m + 0.4, k[1] + 0.4, k[2] - 0.4, k[3] - 0.4], false, true);
        // Казарма вдоль стены: две комнаты под одним скатом.
        let (x, y0, y1) = (d.f(4.0, 4.5), h * 0.33, h * 0.84);
        let ym = (y0 + y1) / 2.0;
        b.thin([[x, y0], [x, y1]], 0.56);
        for y in [y0, ym, y1] {
            b.thin([[0.5, y], [x - 0.3, y]], 0.52);
        }
        b.door(x, (y0 + ym) / 2.0, 1.4);
        b.door(x, (ym + y1) / 2.0, 1.4);
        b.floor([0.4, y0, x, y1], Floor::Inner);
        b.room([0.5, y0 + 0.3, x - 0.3, ym - 0.3], false, true);
        b.room([0.5, ym + 0.3, x - 0.3, y1 - 0.3], false, true);
        b.shed = Some([2.8, 0.7, k[0] - 1.0, 3.0]);
        b.item("ruin_well", (x + gx) / 2.0 + 0.6, h * 0.7, DOWN, 1.3);
    } else {
        b.room([k[0] + 0.4, k[1] + 0.4, k[2] - 0.4, k[3] - 0.4], true, true);
        b.shed = Some([0.8, 2.2, 3.0, 7.0]);
        b.item("ruin_well", w * 0.27, h * 0.7, DOWN, 1.3);
    }
    b
}

/// Храм воды: пилон, двор с бассейном, колонный зал, святилище с приделами. Жёлоб
/// ведёт от кувшина богини в бассейн. Меньше — зал со святилищем, без двора.
fn temple(d: &mut Dice, size: usize) -> Building {
    let mut b = Building::default();
    let (half, hall, inner) = match size {
        0 => (d.f(8.2, 9.2), d.f(9.0, 9.8), 7.0),
        1 => (d.f(6.6, 7.2), d.f(7.0, 7.8), 6.2),
        2 => (d.f(4.2, 4.8), d.f(6.4, 7.4), 4.6),
        _ => (3.0, d.f(6.6, 7.4), 0.0),
    };
    let court = match size {
        0 => 10.2,
        1 => 7.4,
        _ => 0.0,
    };
    let x0 = if size == 0 { 3.2 + court } else { court };
    let (x1, x2) = (x0 + hall, x0 + hall + inner);
    let door = if size < 2 { 3.2 } else { 2.0 };
    // Зал и святилище под общей стеной.
    b.wall(vec![[x0, 0.0], [x0, -half], [x2, -half], [x2, half], [x0, half], [x0, 0.0]], 0.92);
    b.door(x0, 0.0, door);
    b.floor([x0, -half, x1, half], Floor::Hall);
    b.room([x0 + 0.4, 0.4 - half, x1 - 0.4, half - 0.4], size >= 3, size > 0);
    if inner > 0.0 {
        b.wall([[x1, 0.5 - half], [x1, half - 0.5]], 0.84);
        b.door(x1, 0.0, 2.0);
        b.floor([x1, -half, x2, half], Floor::Inner);
        let side = if half > 5.5 { half * 0.45 } else { half };
        if half > 5.5 {
            for s in [-1.0f32, 1.0] {
                b.wall([[x1 + 0.4, s * side], [x2 - 0.4, s * side]], 0.82);
                b.door(x1 + 1.8, s * side, 1.4);
                let (p, q) = if s < 0.0 { (0.4 - half, -side - 0.4) } else { (side + 0.4, half - 0.4) };
                b.room([x1 + 0.4, p, x2 - 0.4, q], s > 0.0, true);
                // Приношения — по сторонам богини, у задней стены: за ними не остаётся глухого угла.
                b.item("ruin_altar", x2 - 1.5, s * (side - 1.05), [0.0, -s], 0.9);
            }
            b.item("ruin_sarcophagus", x1 + inner * 0.52, -half + 2.4, LEFT, 1.0);
            for (x, y) in [(x2 - 1.1, 1.3 - half), (x2 - 1.9, 1.0 - half), (x1 + 1.1, 1.2 - half)] {
                b.item("ruin_urn", x, y, DOWN, 0.35);
            }
        }
        b.room([x1 + 0.4, 0.4 - side, x2 - 0.4, side - 0.4], size == 2, true);
        b.item("ruin_goddess", x2 - 1.7, 0.0, LEFT, 1.1);
        for s in [-1.0, 1.0] {
            b.item("ruin_brazier", x1 - 0.95, s * 1.75, LEFT, 0.5);
        }
    } else {
        b.item("ruin_goddess", x2 - 1.5, 0.0, LEFT, 1.0);
    }
    let rows: &[f32] = if size == 0 { &[0.32, 0.68] } else if size < 3 { &[0.52] } else { &[] };
    let n = ((hall - 1.6) / 2.4).round().max(2.0) as i32;
    for i in 0..n {
        let x = x0 + hall * (i as f32 + 1.0) / (n + 1) as f32;
        for k in rows {
            b.column(x, -half * k, true);
            b.column(x, half * k, true);
        }
    }
    if size > 1 {
        b.entries.push(([x0, 0.0], LEFT));
        return b;
    }
    // Двор с бассейном; вокруг воды парапет в один ряд.
    let (c0, wide) = (x0 - court, half - 1.0);
    b.wall([[c0 + 0.2, -wide], [x0, -wide]], 0.8);
    b.wall([[c0 + 0.2, wide], [x0, wide]], 0.76);
    b.floor([c0, -wide, x0, wide], Floor::Yard);
    b.room([c0, 0.4 - wide, x0 - 0.4, wide - 0.4], false, false);
    let (px, pw, ph) = ((c0 + x0) / 2.0, court * 0.265, if size == 0 { 2.6 } else { 1.9 });
    let g = [px - pw, -ph, px + pw, ph];
    b.floor(g, Floor::Basin);
    for (p, q) in [([g[0], g[1]], [g[2], g[1]]), ([g[2], g[1]], [g[2], g[3]]), ([g[2], g[3]], [g[0], g[3]]), ([g[0], g[3]], [g[0], g[1]])] {
        b.low([p, q], 0.52);
    }
    b.door(g[0], 0.0, 1.5);
    b.door(g[2], 0.0, 0.8);
    b.channel = Some(([x2 - 2.6, 0.0], [g[2] - 0.3, 0.0]));
    for i in 0..3 {
        let x = px + (i - 1) as f32 * court * 0.24;
        b.column(x, -wide * 0.72, false);
        b.column(x, wide * 0.72, false);
    }
    if size == 0 {
        // Пилон: две глухие башни, между ними вход.
        for s in [-1.0f32, 1.0] {
            let (p, q) = ((s * 2.5).min(s * (half - 0.5)), (s * 2.5).max(s * (half - 0.5)));
            b.wall(square([0.0, p, 3.0, q]), 0.95);
            b.floor([0.0, p, 3.0, q], Floor::Inner);
            b.room([0.4, p + 0.4, 2.6, q - 0.4], false, true);
            b.door(3.0, (p + q) / 2.0, 1.3);
        }
        b.floor([0.0, -2.5, 3.4, 2.5], Floor::Yard);
        b.entries.push(([0.0, 0.0], LEFT));
        for y in [-3.1, 3.1] {
            b.item("ruin_obelisk", -2.0, y, LEFT, 1.0);
        }
    } else {
        b.wall([[c0, -wide], [c0, wide]], 0.88);
        b.door(c0, 0.0, 2.6);
        b.entries.push(([c0, 0.0], LEFT));
    }
    b
}

/// Поле вокруг постройки: слева, сверху, справа, снизу.
pub type Spare = [f32; 4];

/// Сторона, куда смотрит вектор, — номером в [`Spare`].
pub fn side_of(d: P) -> usize {
    ((d[1].atan2(d[0]) / FRAC_PI_2).round() as i32 + 2).rem_euclid(4) as usize
}

/// Постройка, поставленная на карту `w`×`h`: сама она, её рамка и поле вокруг.
pub fn choose(kind: RuinKind, place: RuinPlace, [w, h]: P, d: &mut Dice) -> Option<(Building, [f32; 4], Spare)> {
    let (draw, sizes): (fn(&mut Dice, usize) -> Building, usize) = match kind {
        RuinKind::Outpost => (outpost, 4),
        RuinKind::Temple => (temple, 4),
        _ => (monastery, 6),
    };
    let edge = if w.min(h) < 20.0 { 0.7 } else { 1.5 };
    let fits = |r: [f32; 4]| {
        let (a, b) = (r[2] - r[0] + 2.0 * edge, r[3] - r[1] + 2.0 * edge);
        a <= w && b <= h || a <= h && b <= w
    };
    let drawn: Vec<Building> = (0..sizes).map(|s| draw(d, s)).filter(|b| fits(b.frame())).collect();
    let skip = usize::from(drawn.len() > 1 && d.chance(0.22));
    let mut b = drawn.into_iter().nth(skip)?;
    let r = b.frame();
    // Место: дороге нужно поле перед входом, осаде — перед куртиной, ручью и пруду — сбоку.
    let mut best: Option<(f32, bool, i32, P)> = None;
    for _ in 0..60 {
        let (mirror, quarter) = (d.chance(0.5), d.int(0, 3));
        let turn = |[x, y]: P| {
            let mut q = if mirror { [-x, y] } else { [x, y] };
            for _ in 0..quarter {
                q = [-q[1], q[0]];
            }
            q
        };
        let (p, q) = (turn([r[0], r[1]]), turn([r[2], r[3]]));
        let f = [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])];
        let free = [w - (f[2] - f[0]), h - (f[3] - f[1])];
        if free[0] < 2.0 * edge || free[1] < 2.0 * edge {
            continue;
        }
        let at = [d.f(edge, free[0] - edge), d.f(edge, free[1] - edge)];
        let spare = [at[0], at[1], free[0] - at[0], free[1] - at[1]];
        let front = b.entries.first().map_or(0, |e| side_of(turn(e.1)));
        let mut score = (spare[front] / 6.0).min(1.0) * 1.2 + d.f(0.0, 0.25);
        let beside = (0..4).filter(|&i| i != front).map(|i| spare[i]).fold(0.0, f32::max);
        score += match place {
            _ if kind == RuinKind::Outpost => b.breaches.iter().map(|e| (spare[side_of(turn(e.1))] / 9.0).min(1.0)).fold(0.0, f32::max) * 1.2,
            RuinPlace::Meadow => (beside / 7.0).min(1.0),
            RuinPlace::Snow | RuinPlace::Desert => (beside / 8.5).min(1.0),
        };
        // На просторе постройка не жмётся к углу.
        score += spare.iter().map(|s| (s / (w.min(h) * 0.16)).min(1.0)).sum::<f32>() * 0.12;
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, mirror, quarter, [at[0] - f[0], at[1] - f[1]]));
        }
    }
    let (_, mirror, quarter, off) = best?;
    b.place(mirror, quarter, off);
    let f = b.frame();
    Some((b, f, [f[0], f[1], w - f[2], h - f[3]]))
}
