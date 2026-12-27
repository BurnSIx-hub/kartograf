//! Сцены мест на местности: стоянка, логово, капище, вырубка, погост, разбитый воз, рыбаки, топь,
//! хутор и руины. У каждой своя поляна ([`Place`]) — ровная, с тропой, пришедшей со стороны
//! `face`. Мелкий рельеф здесь — часть сцены: раскопанная могила, курган, борозды поля, лужи топи.
//! Он копится в [`Done`] и попадает на карту вместе с общим (`wear.rs`).

use super::super::dungeon::{self, staging};
use super::super::{church, quarter, ruins, wear};
use super::*;
use crate::plan::RuinPlace;
use crate::dents::{Brush as Spade, Dents, Dig, FT, Look as Soil, Style};
use std::f32::consts::PI;

/// Круче этого вещь не стоит, клеток высоты на клетку.
const LEVEL: f32 = 1.0;
/// Глубже или выше этого (клетки) земля под вещью уже не ровная.
pub(super) const UNEVEN: f32 = 0.1;

/// Что сцены добавляют к карте помимо вещей.
pub(super) struct Done {
    pub dug: Dents,
    /// Куда, что (слот пола) и до какой высоты (клетки) налить.
    pub pours: Vec<(P, &'static str, f32)>,
    pub gaps: Vec<(P, f32)>,
    /// Где стоят руины: лево, верх, право, низ.
    pub old: Option<[f32; 4]>,
}

/// Руины, построенные в стороне.
pub(super) struct Old {
    pub map: Map,
    pub face: P,
    pub door: P,
    gaps: Vec<(P, f32)>,
}

/// Руины отдельной картой `side`×`side`: одни стены и что вокруг них, без окрестностей.
pub(super) fn old_walls(p: &Plan, side: u32) -> Option<Old> {
    if side == 0 {
        return None;
    }
    let mut sub = p.clone();
    sub.kind = Kind::Ruins;
    sub.size = Some([side, side]);
    sub.seed = format!("{}/руины местности", p.seed);
    sub.objects.clear();
    // У руин густота — это насколько они разрушены, а здесь просили о лесе.
    sub.options.density = crate::generate::Options::default().density;
    sub.options.ruin_place = if p.options.season == Season::Winter { RuinPlace::Snow } else { RuinPlace::Meadow };
    let mut m = Map::new(side, side);
    clear(&mut m);
    let mut marks = wear::Marks::default();
    let (door, out) = ruins::piece(&mut m, &sub, &mut marks)?;
    let face = if out[0].abs() > out[1].abs() { [out[0].signum(), 0.0] } else { [0.0, out[1].signum()] };
    Some(Old { map: m, face, door, gaps: marks.gaps })
}

/// Чем вещь отличается от обычной стоящей.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Firm,
    /// Лежит на земле плашмя: на неё наступают, ей всё равно, что рядом.
    Flat,
    /// Место выбрано точно: ни дорога, ни вода, ни склон не помеха — только другие вещи.
    There,
    /// Как [`How::Flat`], но растёт у самой воды и в ней.
    Shore,
}

/// Ближайшая к `q` точка отрезка.
fn foot(q: P, a: P, b: P) -> P {
    let v = [b[0] - a[0], b[1] - a[1]];
    let t = dot([q[0] - a[0], q[1] - a[1]], v) / dot(v, v).max(1e-6);
    mix(a, b, t.clamp(0.0, 1.0))
}

/// Как вещь повёрнута к середине сцены.
#[derive(Clone, Copy)]
enum Turn {
    /// Лицом (низом картинки) к середине.
    In,
    /// Длинной стороной поперёк луча.
    Across,
    /// Длинной стороной вдоль луча.
    Along,
    Any,
}

type Quad = [P; 4];

/// Четырёхугольники не ближе волоска: есть ось, на которой их тени врозь.
fn apart(a: &Quad, b: &Quad) -> bool {
    [a, b].iter().any(|q| {
        (0..4).any(|i| {
            let e = [q[(i + 1) % 4][0] - q[i][0], q[(i + 1) % 4][1] - q[i][1]];
            let n = [-e[1], e[0]];
            let l = n[0].hypot(n[1]).max(1e-4);
            let span = |s: &Quad| s.iter().map(|p| dot(*p, n) / l).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            a1 - 0.03 <= b0 || b1 - 0.03 <= a0
        })
    })
}

/// Куда повернуть картинку, чтобы её низ смотрел в `d`.
fn facing(d: P) -> f32 {
    (-d[0]).atan2(d[1]).to_degrees()
}

pub(super) struct Stage<'a> {
    m: &'a mut Map,
    d: Dice,
    season: Season,
    /// Свои картинки есть: сцены из них богаче.
    library: bool,
    taken: Vec<Quad>,
    /// Дороги: линия и половина ширины.
    lanes: Vec<(Vec<P>, f32)>,
    wet: Option<(Vec<P>, f32)>,
    out: Done,
}

/// Нетронутая земля карты.
pub(super) fn earth(m: &Map) -> Dents {
    Dents::for_cells(m.width, m.height, Soil::default(), String::new())
}

impl<'a> Stage<'a> {
    /// `dug` — что вырыто до сцен: русло.
    pub(super) fn new(m: &'a mut Map, p: &Plan, roads: &[Path], river: Option<&Stream>, dug: Dents) -> Self {
        let mut me = Self {
            d: Dice(Rng::new(&format!("{}/местность/сцены", p.seed))),
            season: p.options.season,
            library: !missing("ruin_tent"),
            taken: Vec::new(),
            lanes: roads.iter().map(|r| (r.curve(), r.width / 2.0)).collect(),
            wet: river.map(|s| (s.water.curve(), s.water.width / 2.0)),
            out: Done { dug, pours: Vec::new(), gaps: Vec::new(), old: None },
            m,
        };
        // Мосты уже стоят.
        for q in &me.m.props {
            me.taken.push(q.corners());
        }
        me
    }

    pub(super) fn done(self) -> Done {
        self.out
    }

    // ----- земля -----

    fn far(line: &[P], q: P) -> f32 {
        line.windows(2).map(|s| map::segment_distance(q, s[0], s[1])).fold(f32::INFINITY, f32::min)
    }

    /// Насколько точка дальше края воды.
    fn shore(&self, q: P) -> f32 {
        self.wet.as_ref().map_or(99.0, |(line, half)| Self::far(line, q) - half)
    }

    fn on_map(&self, q: P, by: f32) -> bool {
        q[0] > by && q[1] > by && q[0] < self.m.width as f32 - by && q[1] < self.m.height as f32 - by
    }

    fn steep(&self, q: P, r: f32) -> bool {
        self.m.relief.as_ref().is_some_and(|l| l.steepest(q, r) > LEVEL)
    }

    /// Рваное пятно земли.
    fn soil(&mut self, c: P, r: f32, slot: &str, flow: f32) {
        let mut spots = vec![(c, r * 0.8)];
        for i in 0..7 {
            let a = TAU * (i as f32 + self.d.f(-0.3, 0.3)) / 7.0;
            spots.push((add(c, ray(a), r * self.d.f(0.45, 0.8)), r * self.d.f(0.3, 0.5)));
        }
        let weights = blobs(self.m, &spots, 0.2, flow);
        let k = super::soil(self.m, slot);
        self.m.paint(Layer::Floor, k, &weights);
    }

    /// Вытоптано до земли; зимой — утоптанный снег.
    fn trod(&mut self, c: P, r: f32) {
        self.soil(c, r, soils(self.season).road, 0.75);
    }

    fn dig(&mut self, dig: Dig, size: f32, depth: f32, points: &[P]) {
        self.out.dug.draw(Spade { dig, size, depth, add: false }, None, points);
    }

    // ----- вещи -----

    fn fits(&self, q: &Quad, how: How) -> bool {
        let mid = mix(q[0], q[2], 0.5);
        let sides = (0..4).map(|i| mix(q[i], q[(i + 1) % 4], 0.5));
        // Бугорок бывает меньше вещи: щупаем и между серединой и углами.
        let inner = q.iter().map(|c| mix(mid, *c, 0.6));
        let probes: Vec<P> = q.iter().copied().chain(sides).chain(inner).chain([mid]).collect();
        if probes.iter().any(|p| !self.on_map(*p, 0.1)) {
            return false;
        }
        if how != How::There {
            let loose = matches!(how, How::Flat | How::Shore);
            let keep = if loose { 0.0 } else { 0.15 };
            let clear = |p: &P| self.lanes.iter().all(|(line, half)| Self::far(line, *p) > half + keep) && (how == How::Shore || self.shore(*p) > 0.3) && !self.steep(*p, 0.25) && (loose || self.out.dug.lift_at(*p).abs() < UNEVEN);
            if !probes.iter().all(clear) {
                return false;
            }
        }
        how == How::Flat || self.taken.iter().all(|t| apart(t, q))
    }

    fn put_pick(&mut self, slot: &str, pick: &Pick, at: P, rot: f32, scale: f32, how: How) -> bool {
        let rot = rot + pick.turn;
        let quad = staging::outline(pick, slot, rot, scale).0.map(|c| [at[0] + c[0], at[1] + c[1]]);
        if !self.fits(&quad, how) {
            return false;
        }
        drop_as(self.m, slot, pick, at, rot, scale);
        if let Some(q) = self.m.props.last_mut()
            && matches!(how, How::Flat | How::Shore)
        {
            q.ground = true;
        }
        if !matches!(how, How::Flat | How::Shore) {
            self.taken.push(quad);
        }
        true
    }

    fn put(&mut self, slot: &str, at: P, rot: f32, scale: f32, how: How) -> bool {
        !missing(slot) && self.put_pick(slot, &pick_of(slot), at, rot, scale, how)
    }

    /// Поставить вокруг `c`: на луче `a` ± `spread`, от `r.0` до `r.1`. Где вышло.
    #[allow(clippy::too_many_arguments)]
    fn ring(&mut self, slot: &str, c: P, r: (f32, f32), a: f32, spread: f32, turn: Turn, scale: f32) -> Option<P> {
        if missing(slot) {
            return None;
        }
        let pick = pick_of(slot);
        for i in 0..28 {
            // Сперва там, где просили, потом всё дальше в стороны.
            let k = i as f32 / 27.0;
            let at = add(c, ray(a + self.d.f(-spread, spread) * (0.15 + 0.85 * k)), self.d.f(r.0, r.1));
            let to = [c[0] - at[0], c[1] - at[1]];
            let wide = if pick.size[0] >= pick.size[1] { 0.0 } else { 90.0 };
            let rot = match turn {
                Turn::In => facing(to),
                Turn::Across => facing(to) + wide,
                Turn::Along => facing(to) + 90.0 - wide,
                Turn::Any => self.d.turn(),
            } + self.d.gauss(4.0);
            if self.put_pick(slot, &pick, at, rot, scale, How::Firm) {
                return Some(at);
            }
        }
        None
    }

    /// Разбросать мелочь вокруг точки.
    fn strew(&mut self, slot: &str, c: P, r: f32, n: i32, scale: (f32, f32)) {
        let kinds = if missing(slot) { Vec::new() } else { small(slot) };
        if kinds.is_empty() {
            return;
        }
        for _ in 0..n {
            let at = add(c, ray(self.d.f(0.0, TAU)), r * self.d.f(0.1, 1.0).sqrt());
            let (rot, scale) = (self.d.turn(), self.d.f(scale.0, scale.1));
            let pick = self.d.of(&kinds).clone();
            // Мелочь остаётся мелочью: бывает и куча костей в три клетки.
            let scale = scale * (1.5 / pick.size[0].max(pick.size[1])).min(1.0);
            self.put_pick(slot, &pick, at, rot, scale, How::Flat);
        }
    }

    /// Масштаб, с которым вещь не шире `most` клеток.
    fn within(slot: &str, most: f32) -> f32 {
        let p = pick_of(slot);
        (most / p.size[0].max(p.size[1])).min(1.0)
    }

    // ----- места -----

    pub(super) fn play(&mut self, place: &Place, old: Option<&Old>) {
        match place.what {
            What::Camp => self.camp(place),
            What::Band => self.band(place),
            What::Den => self.den(place),
            What::Shrine => self.shrine(place),
            What::Logging => self.logging(place),
            What::Graves => self.graves(place),
            What::Wreck => self.wreck(place),
            What::Fishing => self.fishing(place),
            What::Bog => self.bog(place),
            What::Farm => self.farm(place),
            What::Ruin => {
                if let Some(old) = old {
                    self.ruin(place, old);
                }
            }
        }
    }

    /// Костёр и сиденья вокруг; `n` — сколько.
    fn hearth(&mut self, c: P, gate: f32, n: i32) {
        self.trod(c, 2.5);
        self.put("ruin_fire", c, 0.0, 1.35, How::There);
        let seat = if missing("wild_seat") { "stump" } else { "wild_seat" };
        for i in 0..n {
            let a = gate + PI + TAU * (i as f32 + 1.0) / (n as f32 + 1.0) - PI;
            let scale = if seat == "stump" { Self::within(seat, 0.8) } else { 1.0 };
            self.ring(seat, c, (1.55, 1.8), a, 0.3, Turn::Across, scale);
        }
    }

    /// Стоянка у дороги: путники встали на ночь.
    fn camp(&mut self, place: &Place) {
        let (c, gate) = (place.at, place.face[1].atan2(place.face[0]));
        self.hearth(c, gate, 3);
        let back = gate + PI;
        let side = self.d.sign();
        for a in [back - 0.5 * side, back + 0.75 * side] {
            if self.ring("ruin_tent", c, (3.1, 3.6), a, 0.3, Turn::In, 1.0).is_none() {
                self.ring("wild_shelter", c, (3.0, 3.6), a, 0.4, Turn::In, 1.0);
            }
        }
        self.ring("ruin_bedroll_other", c, (2.4, 2.9), gate + 1.5 * side, 0.5, Turn::Along, 1.0);
        self.ring("firewood_pile", c, (2.7, 3.4), gate - 1.2 * side, 0.5, Turn::Across, 0.9);
        let cart = if self.season == Season::Winter && !missing("ruin_cart_snow") { "ruin_cart_snow" } else { "cart" };
        self.ring(cart, c, (3.4, 4.0), gate - 0.7 * side, 0.4, Turn::Any, 1.0);
        for slot in ["sacks", "crate", "barrel", "sacks"] {
            self.ring(slot, c, (3.0, 4.0), back, 1.9, Turn::Any, 0.95);
        }
        if let Some(at) = self.ring("stump", c, (3.2, 3.9), gate + 0.8 * side, 0.6, Turn::Any, Self::within("stump", 1.0)) {
            let turn = self.d.turn();
            self.put("wild_axe", add(at, ray(turn), 0.8), turn, 1.0, How::Flat);
        }
    }

    /// Лагерь разбойников: частокол со спины, рогатки у входа, добыча у дальнего шатра.
    fn band(&mut self, place: &Place) {
        let (c, gate) = (place.at, place.face[1].atan2(place.face[0]));
        let r = place.half[0] - 0.4;
        // Частокол — встроенный: у паков стены из кольев нет, доска вместо неё — забор, а не укрепление.
        let stakes = WallStyle { paint: Paint::Texture(format!("{}wall_palisade", crate::library::BUILTIN)), width: 0.4 };
        // Частокол дугами; где склон или край карты — его нет.
        let mut run: Vec<P> = Vec::new();
        let n = 22;
        let skip = [self.d.int(4, 8), self.d.int(13, 17)];
        for i in 0..=n {
            let a = gate + 0.75 + (TAU - 1.5) * i as f32 / n as f32;
            let q = add(c, ray(a), r + self.d.f(-0.12, 0.12));
            let ok = i < n && !skip.contains(&i) && self.on_map(q, 0.5) && !self.steep(q, 0.4) && self.shore(q) > 0.6;
            if ok {
                run.push(q);
                continue;
            }
            let line = std::mem::take(&mut run);
            if line.len() < 3 {
                continue;
            }
            for s in line.windows(2) {
                let l = gap(s[0], s[1]).max(0.1);
                let o = [-(s[1][1] - s[0][1]) / l * 0.22, (s[1][0] - s[0][0]) / l * 0.22];
                self.taken.push([add(s[0], o, 1.0), add(s[1], o, 1.0), add(s[1], o, -1.0), add(s[0], o, -1.0)]);
            }
            self.m.walls.push(Wall { points: line, closed: false, bends: Vec::new(), low: false, style: Some(stakes.clone()) });
        }
        for side in [-0.55, 0.55] {
            self.ring("arena_barricade", c, (r - 0.2, r + 0.3), gate + side, 0.15, Turn::In, 0.9);
        }
        self.hearth(c, gate, 4);
        let back = gate + PI;
        for a in [0.0, 1.05, -1.05] {
            self.ring("ruin_tent", c, (3.0, 3.3), back + a, 0.25, Turn::In, 1.0);
        }
        self.ring("chest", c, (2.6, r - 0.6), back + 0.5, 0.6, Turn::In, 0.95);
        self.ring("weapon_rack", c, (2.8, r - 0.6), gate + 1.35, 0.5, Turn::Across, 0.9);
        for slot in ["crate", "barrel", "sacks", "crate", "ruin_bedroll_other"] {
            self.ring(slot, c, (2.6, r - 0.5), back, 2.2, Turn::Any, 0.95);
        }
        self.strew("bones", add(c, ray(gate + 0.4), 2.4), 0.8, 1, (0.5, 0.7));
    }

    /// Логово: нора под обрывом, а где скалы нет — яма под насыпью. Чем дальше от дорог, тем
    /// больше костей и тем богаче добыча.
    fn den(&mut self, place: &Place) {
        let c = place.at;
        let land = self.m.relief.clone();
        // Подошва ближайшего обрыва, что стоит над поляной, и куда он поднимается.
        let foot = land.as_ref().and_then(|land| {
            let edges = crate::relief::edges(land);
            let all = edges.iter().filter(|e| e.kind == crate::relief::EdgeKind::Cliff);
            all.flat_map(|e| (3..e.points.len().saturating_sub(3)).map(move |k| (e, k)))
                // По две клетки в обе стороны — сплошная скала: у короткого уступа вход висел бы в траве.
                .filter(|(e, k)| {
                    let (p, mut ends) = (e.points[*k], [0.0f32; 2]);
                    for (i, side) in [(-1isize, 0), (1, 1)] {
                        let mut n = *k as isize;
                        while n >= 0 && n < e.points.len() as isize && ends[side] < 1.9 && e.width[n as usize] > 0.75 && e.drop[n as usize] > 0.8 {
                            ends[side] = gap(e.points[n as usize], p);
                            n += i;
                        }
                    }
                    ends.iter().all(|v| *v >= 1.9)
                })
                .map(|(e, k)| (add(e.points[k], e.up(k), -e.width[k] * 0.75), e.up(k), e.width[k]))
                .filter(|(q, up, wide)| *wide > 0.8 && dot([q[0] - c[0], q[1] - c[1]], *up) > 0.4 && self.on_map(*q, 1.6))
                .map(|(q, up, _)| (q, up))
                .min_by(|a, b| gap(a.0, c).total_cmp(&gap(b.0, c)))
                .filter(|(q, _)| gap(*q, c) < place.reach() + 2.5)
        });
        let mouth = match foot {
            Some((q, up)) => {
                let side = [-up[1], up[0]];
                let mut stands = false;
                if self.library && !missing("wild_den") {
                    let was = self.m.props.len();
                    let p = asset("wild_den");
                    // Низ нарисованного — на подошве, а не низ пустых полей картинки.
                    let low = p.visible.map_or(p.size[1] / 2.0, |v| v[3] - p.size[1] / 2.0);
                    let hole = add(q, up, 0.15);
                    for s in [-0.25, 0.0, 0.25, 0.0] {
                        let dark = asset("wild_dark");
                        if !missing("wild_dark") {
                            drop_as(self.m, "wild_dark", &dark, add(hole, side, s), 0.0, 0.75);
                            if let Some(t) = self.m.props.last_mut() {
                                (t.ground, t.shadow) = (true, Some(false));
                            }
                        }
                    }
                    stands = self.put_pick("wild_den", &p, add(q, up, low - 0.1), facing([-up[0], -up[1]]), 1.0, How::There);
                    if !stands {
                        // Вход не встал — и темноте в нём лежать негде.
                        self.m.props.truncate(was);
                    }
                }
                if !stands {
                    self.dig(Dig::Pit, 1.7, 5.0, &[add(q, up, -0.7), add(q, up, -0.5)]);
                }
                for s in [-1.0, 1.0] {
                    let (at, turn, k) = (add(add(q, side, s * self.d.f(1.9, 2.3)), up, -0.5), self.d.turn(), self.d.f(0.7, 0.95));
                    self.put("boulder", at, turn, Self::within("boulder", 1.7) * k, How::Firm);
                    // Что выгребли из норы — по обе стороны от входа.
                    self.dig(Dig::Hump, 1.5, 1.3, &[add(add(q, side, s * 1.6), up, -1.9), add(add(q, side, s * 2.2), up, -2.5)]);
                }
                add(q, up, -1.0)
            }
            None => {
                let back = [-place.face[0], -place.face[1]];
                let q = add(c, back, 1.1);
                let side = [-back[1], back[0]];
                self.dig(Dig::Hump, 3.0, 3.0, &[add(add(q, back, 1.7), side, -1.3), add(q, back, 2.1), add(add(q, back, 1.7), side, 1.3)]);
                self.dig(Dig::Pit, 2.1, 6.0, &[q, add(q, side, 0.3)]);
                add(q, place.face, 1.3)
            }
        };
        self.trod(mix(mouth, c, 0.4), 2.2);
        self.dig(Dig::Rough, 2.4, 0.8, &[mouth, c]);
        let gate = place.face[1].atan2(place.face[0]);
        self.ring("wild_beast", c, (0.6, 2.2), gate + 1.2, 1.6, Turn::Any, 0.9);
        if place.far > 0.35 {
            let slot = if missing("treasure_chest") { "chest" } else { "treasure_chest" };
            self.ring(slot, mouth, (0.9, 2.0), gate + PI / 2.0, 1.2, Turn::In, 0.9);
            self.strew("coins", mouth, 1.3, 2, (0.6, 0.8));
        }
        if place.far > 0.55 {
            self.ring("wild_nest", c, (1.4, 2.8), gate - 1.6, 0.8, Turn::Any, 0.9);
        }
        self.ring("skeleton", c, (1.2, 2.8), gate, 1.8, Turn::Any, 0.9);
        self.strew("bones", c, 2.6, 1 + (place.far * 3.0) as i32, (0.5, 0.8));
        self.strew("arena_bones", c, 3.0, 2 + (place.far * 4.0) as i32, (0.6, 0.9));
    }

    /// Капище: круг стоячих камней с жертвенником — или курган с могильным камнем.
    fn shrine(&mut self, place: &Place) {
        let (c, gate) = (place.at, place.face[1].atan2(place.face[0]));
        let stone = if self.library && !missing("ruin_obelisk") { "ruin_obelisk" } else { "boulder" };
        if self.d.chance(0.4) {
            // Курган: насыпь, камни по подошве, у входа — плита.
            self.soil(c, 3.0, if self.season == Season::Winter { "grass_frost" } else { "wild_dry" }, 0.7);
            self.dig(Dig::Hump, 4.4, 5.0, &[c, add(c, ray(gate + PI / 2.0), 0.4)]);
            for i in 0..11 {
                let a = gate + 0.45 + (TAU - 0.9) * i as f32 / 10.0;
                if self.d.chance(0.12) {
                    continue;
                }
                let (at, turn) = (add(c, ray(a), 3.15 + self.d.f(-0.1, 0.2)), self.d.turn());
                let k = Self::within("boulder", 1.0) * self.d.f(0.75, 1.0);
                self.put("boulder", at, turn, k, How::Firm);
            }
            let door = add(c, place.face, 3.1);
            self.trod(door, 1.0);
            self.put("tombstone", door, facing(place.face), 1.0, How::Firm);
            self.ring("ruin_brazier", door, (1.1, 1.4), gate + 1.2, 0.3, Turn::Any, 0.8);
            self.ring("ruin_brazier", door, (1.1, 1.4), gate - 1.2, 0.3, Turn::Any, 0.8);
            self.strew("coins", add(door, place.face, 0.7), 0.5, 1, (0.6, 0.7));
            return;
        }
        self.soil(c, 3.3, if self.season == Season::Winter { "grass_frost" } else { "moss" }, 0.6);
        self.trod(c, 1.5);
        let n = self.d.int(7, 9);
        let fallen = self.d.int(1, n - 2);
        for i in 0..n {
            let a = gate + TAU * (i as f32 + 0.5) / n as f32;
            let at = add(c, ray(a), 3.1);
            // Камни стоят лицом в круг; один давно упал.
            let (turn, k) = (facing([-(a.cos()), -(a.sin())]) + self.d.gauss(5.0), self.d.f(0.9, 1.05));
            if i == fallen {
                self.put("boulder", add(c, ray(a), 3.4), turn, Self::within("boulder", 1.5), How::Firm);
            } else {
                self.put(stone, at, turn, Self::within(stone, 1.15) * k, How::Firm);
            }
        }
        self.put("ruin_altar", c, facing(place.face), 0.9, How::Firm);
        for s in [-1.0, 1.0] {
            self.put("ruin_brazier", add(c, [-place.face[1], place.face[0]], s * 1.7), 0.0, 0.8, How::Firm);
        }
        self.strew("candles", c, 1.6, 3, (0.7, 0.9));
        self.strew("coins", add(c, place.face, 1.2), 0.4, 1, (0.6, 0.7));
        self.strew("ruin_flower_white", c, 3.0, 16, (1.1, 1.5));
    }

    /// Вырубка: пни, штабель, недопиленный ствол и ямы от корчёванных пней.
    fn logging(&mut self, place: &Place) {
        let (c, gate) = (place.at, place.face[1].atan2(place.face[0]));
        self.trod(c, 2.6);
        let back = gate + PI;
        // Штабель: брёвна бок о бок.
        if !missing("wild_seat") {
            let (at, a) = (add(c, ray(back + 0.7), 2.9), back + 0.7);
            let along = ray(a + PI / 2.0);
            let step = 0.62;
            for i in 0..4 {
                self.put("wild_trunk", add(at, ray(a), (i as f32 - 1.5) * step), facing(along), 0.95, How::There);
            }
        }
        for i in 0..2 {
            let a = if i == 0 { gate + 1.4 } else { gate - 1.5 };
            if i == 0 || missing("wild_trunk") {
                self.ring("firewood_pile", c, (2.6, 3.5), a, 0.5, Turn::Across, 0.95);
            }
        }
        if let Some(at) = self.ring("wild_log", c, (0.8, 1.8), back - 0.7, 0.6, Turn::Across, 0.8) {
            let turn = self.d.turn();
            self.put("wild_saw", add(at, ray(gate), 1.3), turn, 0.9, How::Flat);
        }
        for _ in 0..2 {
            let q = add(c, ray(self.d.f(0.0, TAU)), self.d.f(2.6, 3.9));
            if self.taken.iter().all(|t| gap(mix(t[0], t[2], 0.5), q) > 2.4) && self.lanes.iter().all(|(l, half)| Self::far(l, q) > half + 1.0) && self.shore(q) > 1.5 && self.on_map(q, 1.2) {
                self.dig(Dig::Pit, 1.3, 2.0, &[q, add(q, ray(1.0), 0.2)]);
                let (at, turn) = (add(q, ray(self.d.f(0.0, TAU)), 1.25), self.d.turn());
                self.put("stump", at, turn, Self::within("stump", 1.2), How::Firm);
            }
        }
        let cart = self.ring("cart", c, (3.0, 3.9), gate - 0.75, 0.4, Turn::Any, 1.0);
        if cart.is_some() {
            self.ring("wild_shelter", c, (3.2, 3.9), back - 1.4, 0.5, Turn::In, 1.0);
        }
        let mut axe = false;
        for _ in 0..9 {
            let a = self.d.f(0.0, TAU);
            let k = Self::within("stump", 0.95) * self.d.f(0.75, 1.0);
            let Some(at) = self.ring("stump", c, (1.4, 4.4), a, 0.3, Turn::Any, k) else { continue };
            if !axe {
                let turn = self.d.turn();
                axe = self.put("wild_axe", at, turn, 0.95, How::Flat);
            }
        }
    }

    /// Погост: ряды могил за оградой; одна раскопана.
    fn graves(&mut self, place: &Place) {
        let c = place.at;
        let winter = self.season == Season::Winter;
        self.soil(c, 3.2, if winter { "grass_frost" } else { "wild_dry" }, 0.55);
        let dirt = super::soil(self.m, "dirt");
        let library = !missing("tombstone");
        let open = self.d.int(0, 5);
        for i in 0..6 {
            let q = [c[0] + if i % 2 == 0 { -1.35 } else { 1.45 } + self.d.f(-0.08, 0.08), c[1] + (i / 2) as f32 * 1.75 - 1.75 + self.d.f(-0.08, 0.08)];
            let quad = |x: f32, y: f32| [[q[0] - x - 0.15, q[1] - y], [q[0] + x, q[1] - y], [q[0] + x, q[1] + y], [q[0] - x - 0.15, q[1] + y]];
            if self.d.chance(0.12) || !self.fits(&quad(1.0, 0.45), How::Firm) {
                continue;
            }
            if i == open {
                // Кто-то копал: яма, рядом земля и брошенная лопата.
                self.dig(Dig::Pit, 1.05, 4.0, &[add(q, [1.0, 0.0], -0.35), add(q, [1.0, 0.0], 0.5)]);
                self.taken.push(quad(1.1, 0.6));
                let turn = self.d.gauss(8.0);
                self.put("tombstone", add(q, [1.0, 0.0], -1.15), 90.0, 0.95, How::There);
                self.put("wild_dirt", add(q, [0.1, 0.85], 1.0), 90.0 + turn, 0.8, How::Flat);
                self.put("shovel", add(q, [0.9, 0.95], 1.0), 70.0 + turn, 0.85, How::Flat);
                continue;
            }
            church::grave(self.m, &mut self.d.0, q, library, dirt, winter && !missing("snow_pile"));
            self.taken.push(quad(1.1, 0.5));
        }
        // Ограда: с калиткой там, где входит тропа, и дырами, где жерди давно упали.
        let (x, y) = (3.0, 2.9);
        let side = if place.face[0].abs() * y > place.face[1].abs() * x { if place.face[0] > 0.0 { 1 } else { 3 } } else if place.face[1] > 0.0 { 2 } else { 0 };
        let corners = [[-x, -y], [x, -y], [x, y], [-x, y]].map(|o| add(c, o, 1.0));
        let rails = WallStyle { width: 0.18, ..wall_toned("wall_wood", "ashen") };
        let hole = self.d.int(0, 3);
        for k in 0..4 {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            let mut holes: Vec<(f32, f32)> = Vec::new();
            // Тропа к калитке изгибается, поэтому смотрим, где она проходит на самом деле.
            let long = gap(a, b);
            let along = |q: P| (dot([q[0] - a[0], q[1] - a[1]], [(b[0] - a[0]) / long, (b[1] - a[1]) / long]) / long).clamp(0.0, 1.0);
            let trail = self.lanes.iter().flat_map(|(line, _)| line).find(|q| map::segment_distance(**q, a, b) < 0.1).map(|q| along(*q));
            if let Some(t) = trail.or((k as i32 == side && !self.lanes.iter().any(|(line, _)| line.iter().any(|q| place.out(*q) < -1.0))).then_some(0.5)) {
                holes.push(((t - 0.13).max(0.0), (t + 0.13).min(1.0)));
            } else if k as i32 == hole {
                let t = self.d.f(0.2, 0.6);
                holes.push((t, t + 0.2));
            }
            let mut from = 0.0;
            for (h0, h1) in holes.into_iter().chain([(1.0, 1.0)]) {
                if h0 - from > 0.05 {
                    self.m.walls.push(Wall { points: vec![mix(a, b, from), mix(a, b, h0)], closed: false, bends: Vec::new(), low: true, style: Some(rails.clone()) });
                }
                from = h1;
            }
        }
        let tree = if self.d.chance(0.7) { "tree_bare" } else { tree_slot(self.season) };
        let at = add(c, [self.d.sign() * 3.9, self.d.sign() * 3.4], 1.0);
        if !missing(tree) && self.on_map(at, 0.5) && self.lanes.iter().all(|(l, half)| Self::far(l, at) > half + 1.0) && !self.steep(at, 0.6) && self.shore(at) > 0.8 {
            drop(self.m, tree, at, self.d.turn(), 0.9);
        }
    }

    /// Разбитый воз у дороги: колесо в стороне, груз рассыпан, след юзом.
    fn wreck(&mut self, place: &Place) {
        let Some((line, half)) = self.lanes.last().cloned() else { return };
        let Some(i) = (1..line.len().saturating_sub(1)).min_by(|&a, &b| gap(line[a], place.at).total_cmp(&gap(line[b], place.at))) else { return };
        let (q, way) = (line[i], [line[i + 1][0] - line[i - 1][0], line[i + 1][1] - line[i - 1][1]]);
        let l = way[0].hypot(way[1]).max(0.01);
        let way = [way[0] / l, way[1] / l];
        let to = [place.at[0] - q[0], place.at[1] - q[1]];
        let out = if dot(to, [-way[1], way[0]]) < 0.0 { [way[1], -way[0]] } else { [-way[1], way[0]] };
        let slot = if missing("wild_wagon") { "cart" } else { "wild_wagon" };
        let pick = asset(slot);
        let long = pick.size[0].max(pick.size[1]);
        let mut done = None;
        for k in 0..14 {
            let at = add(q, out, half + long * 0.36 + k as f32 * 0.15);
            let turn = facing([way[0] * 0.75 + out[0] * 0.66, way[1] * 0.75 + out[1] * 0.66]) + self.d.gauss(6.0);
            if self.put_pick(slot, &pick, at, turn, 1.0, How::Firm) {
                done = Some(at);
                break;
            }
        }
        let Some(at) = done else { return };
        self.trod(at, 1.9);
        // Колёса съехали с дороги.
        let back = add(q, way, -3.0);
        let track = [back, add(mix(back, at, 0.5), way, 0.4), add(at, way, -long * 0.3)];
        if track.iter().all(|t| self.shore(*t) > 1.0 && !self.steep(*t, 0.5)) {
            self.dig(Dig::Ruts, 0.7, 0.8, &track);
        }
        self.ring("wild_wheel", at, (1.6, 2.4), out[1].atan2(out[0]) + 0.8, 1.2, Turn::Any, 0.75);
        for slot in ["crate", "sacks", "barrel", "crate"] {
            self.ring(slot, at, (1.4, 2.7), out[1].atan2(out[0]), 1.8, Turn::Any, 0.9);
        }
        self.ring("skeleton", at, (1.4, 2.6), (-way[1]).atan2(-way[0]), 1.4, Turn::Any, 0.9);
        self.strew("wild_arrow", at, 2.0, 5, (0.8, 1.0));
        self.strew("bones", at, 2.2, 1, (0.5, 0.6));
    }

    /// Рыбаки у воды: лодка носом на берег, навес, костёр, сети.
    fn fishing(&mut self, place: &Place) {
        let Some((line, half)) = self.wet.clone() else { return };
        let c = place.at;
        let Some(near) = line.iter().copied().min_by(|a, b| gap(*a, c).total_cmp(&gap(*b, c))) else { return };
        let l = gap(near, c).max(0.1);
        let to = [(near[0] - c[0]) / l, (near[1] - c[1]) / l];
        let gate = to[1].atan2(to[0]);
        let edge = add(near, to, -half);
        let side = [-to[1], to[0]];
        if self.library && !missing("wild_boat") {
            for (k, turn) in [(0.6, 12.0), (2.3, -10.0)] {
                let p = asset("wild_boat");
                let at = add(add(edge, side, k), to, 0.35);
                self.put_pick("wild_boat", &p, at, facing([-to[0], -to[1]]) + turn, 0.95, How::There);
            }
        }
        let c = add(edge, to, -3.1);
        self.hearth(c, gate, 2);
        self.ring("wild_shelter", c, (2.6, 3.2), gate + PI, 0.5, Turn::In, 1.0);
        self.ring("wild_net", c, (2.0, 3.0), gate - 1.1, 0.6, Turn::Any, 0.9);
        for slot in ["barrel", "crate", "wild_fish", "barrel"] {
            self.ring(slot, c, (1.9, 3.1), gate + 1.4, 1.2, Turn::Any, 0.9);
        }
        self.strew("wild_tackle", c, 2.4, 2, (0.8, 0.9));
        self.reeds(add(edge, side, -2.2), 1.2);
    }

    /// Пруд: мель по краю и глубина посередине, рядом топкие лужи, камыш, сухие деревья.
    fn bog(&mut self, place: &Place) {
        let c = place.at;
        let r = place.half[0];
        self.soil(c, r * 0.95, if self.season == Season::Winter { "wild_thaw" } else { "wild_damp" }, 0.75);
        let by = add(c, ray(self.d.f(0.0, TAU)), r * 0.5);
        self.soil(by, r * 0.45, "wild_silt", 0.6);
        let (a, bend) = (self.d.f(0.0, TAU), self.d.f(0.5, 1.1));
        let shape = [add(c, ray(a), -1.2), c, add(c, ray(a + bend), 1.2)];
        let bed = Style::new(river::LOOK, soil_key("wild_silt"));
        let mut dig = |size: f32, depth: f32, add: bool, points: &[P]| self.out.dug.draw(Spade { dig: Dig::Pit, size, depth, add }, Some(&bed), points);
        dig(4.2, 2.0, false, &shape);
        dig(2.5, 2.6, true, &[mix(shape[0], c, 0.3), c, mix(shape[2], c, 0.3)]);
        self.out.pours.push((c, "wild_pond", -0.7 / FT));
        let mut pools: Vec<(P, f32)> = Vec::new();
        for _ in 0..40 {
            let size = self.d.f(1.3, 2.0);
            let q = add(c, ray(self.d.f(0.0, TAU)), r * self.d.f(0.6, 0.95));
            if pools.len() >= 3 || Self::far(&shape, q) < 2.6 + size * 0.8 || pools.iter().any(|(o, s)| gap(*o, q) < (s + size) * 0.62 + 0.6) || !self.on_map(q, size * 0.7) || self.steep(q, size * 0.6) || self.shore(q) < size * 0.6 + 0.6 {
                continue;
            }
            if self.lanes.iter().any(|(l, half)| Self::far(l, q) < half + size * 0.7) {
                continue;
            }
            let (a, l) = (self.d.f(0.0, TAU), size * 0.32);
            self.dig(Dig::Pit, size, 1.6, &[add(q, ray(a), -l), q, add(q, ray(a + 0.6), l)]);
            self.out.pours.push((q, "swamp", -0.35 / FT));
            pools.push((q, size));
        }
        for i in 0..11 {
            let q = add(c, ray(TAU * i as f32 / 11.0 + self.d.f(-0.2, 0.2)), 4.0);
            let on = shape.windows(2).map(|s| foot(q, s[0], s[1])).min_by(|a, b| gap(*a, q).total_cmp(&gap(*b, q))).unwrap_or(c);
            if self.d.f(0.0, 1.0) < 0.45 {
                self.reeds(mix(on, q, 1.95 / gap(on, q).max(0.1)), 0.3);
            }
        }
        if self.season != Season::Winter {
            for (n, q) in [(4, shape[0]), (3, shape[2])] {
                self.strew("lilypad", q, 1.2, n, (0.6, 0.9));
            }
        }
        for (q, s) in pools.clone() {
            for _ in 0..2 {
                let at = add(q, ray(self.d.f(0.0, TAU)), s * self.d.f(0.62, 0.8));
                self.reeds(at, 0.45);
            }
            if self.season != Season::Winter {
                self.strew("lilypad", q, s * 0.4, (s * 1.6) as i32, (0.5, 0.8));
            }
        }
        for _ in 0..3 {
            let at = add(c, ray(self.d.f(0.0, TAU)), r * self.d.f(0.5, 1.0));
            let clear = Self::far(&shape, at) > 2.8 && pools.iter().all(|(q, s)| gap(*q, at) > s * 0.7 + 0.5) && self.lanes.iter().all(|(l, half)| Self::far(l, at) > half + 1.2);
            if clear && self.on_map(at, 0.3) && !missing("tree_bare") && !self.steep(at, 0.6) {
                drop(self.m, "tree_bare", at, self.d.turn(), self.d.f(0.6, 0.9));
            }
        }
        self.strew("mushroom", c, r, 8, (0.9, 1.2));
        self.strew("tussock", c, r, 12, (0.7, 1.0));
    }

    /// Куртина камыша.
    fn reeds(&mut self, c: P, r: f32) {
        let clumps = PALETTE.with(|p| p.borrow().as_ref().filter(|q| !q.keys("wild_reeds").is_empty()).map_or(Vec::new(), |q| q.family("wild_reeds", "")));
        if clumps.is_empty() {
            return self.strew("cattail", c, r, 5, (0.8, 1.2));
        }
        // Нарисован целой куртиной — хватит одной-двух.
        for _ in 0..if r > 0.5 { self.d.int(1, 2) } else { 1 } {
            let pick = self.d.of(&clumps).clone();
            let (at, turn) = (add(c, ray(self.d.f(0.0, TAU)), r * self.d.f(0.2, 1.0)), self.d.turn());
            let scale = self.d.f(1.1, 1.9) / pick.size[0].max(pick.size[1]);
            self.put_pick("wild_reeds", &pick, at, turn, scale, How::Shore);
        }
    }

    /// Хутор: дом с двором и сараем, рядом вспаханное поле.
    fn farm(&mut self, place: &Place) {
        let lot = super::lot_of(place);
        let face = place.side;
        let yard = Room { ..quarter::part(lot, face, 0, 1, super::HOME, super::depth(lot, face) - 1) };
        let lane = quarter::part(lot, face, super::HOME, 0, 1, super::depth(lot, face));
        // Двор вытоптан, перед домом — дорожка.
        let mid = |r: Room| [r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0];
        let front = quarter::part(lot, face, 1, 0, super::HOME - 2, 1);
        self.trod(mid(front), 1.9);
        self.trod(mid(quarter::part(lot, face, 1, 9, super::HOME - 2, 4)), 2.6);
        self.trod(mid(quarter::part(lot, face, super::HOME, 8, 1, 4)), 1.6);
        let was = self.m.props.len();
        quarter::farmstead(self.m, &mut self.d.0, yard, face, lane, self.season);
        self.settle(was);
        for q in &self.m.props {
            if place.out(q.pos) < 0.5 {
                self.taken.push(q.corners());
            }
        }
        let wide = super::width(lot, face) - super::HOME - 2;
        if wide < 5 {
            return;
        }
        let field = quarter::part(lot, face, super::HOME + 2, 1, wide, super::depth(lot, face) - 3);
        self.field(field);
        // На грядки ничего не ставят.
        let [l, t, r, b] = [field.x as f32, field.y as f32, (field.x + field.w) as f32, (field.y + field.h) as f32];
        self.taken.push([[l, t], [r, t], [r, b], [l, b]]);
        // За полем — стог и телега, у дороги ульи.
        let winter = self.season == Season::Winter;
        let end = mid(quarter::part(lot, face, super::HOME + 2, super::depth(lot, face) - 2, wide, 2));
        let a = self.d.turn();
        self.ring("hay_pile", end, (0.2, 1.6), a, 3.0, Turn::Any, 0.9);
        self.ring("wild_plough", end, (1.0, 3.2), a + 2.0, 3.0, Turn::Any, 1.0);
        self.ring(if winter && !missing("ruin_cart_snow") { "ruin_cart_snow" } else { "cart" }, end, (1.0, 3.4), a + 4.0, 3.0, Turn::Any, 1.0);
        let near = mid(quarter::part(lot, face, super::HOME + 2, 0, wide, 1));
        for _ in 0..3 {
            let a = self.d.f(0.0, TAU);
            self.ring("wild_hive", near, (0.5, 3.0), a, 3.0, Turn::Any, 0.9);
        }
    }

    /// Поле: борозды вдоль длинной стороны, между ними всходы, посередине пугало.
    fn field(&mut self, r: Room) {
        let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32);
        let tall = r.h >= r.w;
        let winter = self.season == Season::Winter;
        // Пашня с рваным краем.
        let mut spots = Vec::new();
        let (nx, ny) = ((r.w as f32 / 0.7) as i32, (r.h as f32 / 0.7) as i32);
        for i in 0..=nx {
            for j in 0..=ny {
                let q = [x0 + 0.35 + (x1 - x0 - 0.7) * i as f32 / nx as f32, y0 + 0.35 + (y1 - y0 - 0.7) * j as f32 / ny as f32];
                spots.push((q, 0.62 + self.d.f(-0.12, 0.12)));
            }
        }
        // Кисть колеи — две борозды: ходы ложатся впритык.
        let (long, wide) = if tall { (r.h as f32, r.w as f32) } else { (r.w as f32, r.h as f32) };
        let at = |u: f32, v: f32| if tall { [x0 + v, y0 + u] } else { [x0 + u, y0 + v] };
        let rows = (wide / 0.8).floor() as i32;
        if winter {
            // Зимой пашня под снегом: земля видна только гребнями борозд, и то не везде.
            spots.clear();
            for i in 0..rows {
                let v = (i as f32 + 0.5) * wide / rows as f32;
                let mut u = 0.5;
                while u < long - 0.5 {
                    if self.d.chance(0.8) {
                        spots.push((at(u, v + self.d.f(-0.05, 0.05)), self.d.f(0.2, 0.32)));
                    }
                    u += 0.3;
                }
            }
        }
        let weights = blobs(self.m, &spots, 0.3, if winter { 0.6 } else { 0.9 });
        let k = super::soil(self.m, "wild_field");
        self.m.paint(Layer::Floor, k, &weights);
        for i in 0..rows {
            let v = (i as f32 + 0.5) * wide / rows as f32;
            let line: Vec<P> = (0..=(long / 1.5) as i32 + 1).map(|k| at((k as f32 * 1.5).clamp(0.5, long - 0.5), v + self.d.f(-0.04, 0.04))).collect();
            self.dig(Dig::Ruts, 0.6, 0.9, &line);
        }
        if winter {
            return;
        }
        let crop = if self.d.chance(0.6) { "wild_cabbage" } else { "wild_pumpkin" };
        let kinds = if missing(crop) { Vec::new() } else { small(crop) };
        if !kinds.is_empty() {
            for i in 0..rows {
                let v = (i as f32 + 0.5) * wide / rows as f32;
                let mut u = 0.8;
                while u < long - 0.7 {
                    if self.d.chance(0.86) {
                        let (q, turn) = (at(u + self.d.f(-0.06, 0.06), v + self.d.f(-0.05, 0.05)), self.d.turn());
                        let pick = self.d.of(&kinds).clone();
                        // Кочан на грядке — в полклетки, какой бы ни была картинка.
                        let k = self.d.f(0.4, 0.56) / pick.size[0].max(pick.size[1]);
                        self.put_pick(crop, &pick, q, turn, k, How::Flat);
                    }
                    u += 0.62;
                }
            }
        }
        let c = at(long * self.d.f(0.4, 0.6), wide * 0.5);
        let turn = self.d.f(-12.0, 12.0);
        self.put("wild_scarecrow", c, turn, 1.0, How::There);
    }

    /// Готовый кусок не знает, куда попал: край его участка бывает и под самым обрывом. Вещи с
    /// номера `was`, что оказались на нём, уходят.
    fn settle(&mut self, was: usize) {
        let Some(land) = self.m.relief.take() else { return };
        let mut k = 0;
        self.m.props.retain(|q| {
            k += 1;
            k <= was || q.ground || q.with_walls() || land.steepest(q.pos, 0.25) <= CLIFF
        });
        self.m.relief = Some(land);
    }

    /// Руины: готовый кусок на своё место.
    fn ruin(&mut self, place: &Place, old: &Old) {
        let [x, y] = [place.at[0] - place.half[0], place.at[1] - place.half[1]];
        let was = self.m.props.len();
        graft(self.m, &old.map, [x.round() as i32, y.round() as i32]);
        self.settle(was);
        self.out.gaps.extend(old.gaps.iter().map(|(q, w)| ([q[0] + x, q[1] + y], *w)));
        self.out.old = Some([x, y, x + 2.0 * place.half[0], y + 2.0 * place.half[1]]);
        for q in &self.m.props {
            if place.out(q.pos) < 0.5 && !q.ground {
                self.taken.push(q.corners());
            }
        }
    }

    // ----- между местами -----

    /// Указатель у развилки: тропа отходит от большой дороги.
    pub(super) fn signpost(&mut self, roads: &[Path]) {
        let slot = if missing("wild_sign") { "notice_board" } else { "wild_sign" };
        let Some((main, trails)) = roads.split_last() else { return };
        let line = main.curve();
        let mut done: Vec<P> = Vec::new();
        for t in trails.iter().rev() {
            let Some(&end) = t.points.last() else { continue };
            if Self::far(&line, end) > 0.6 || done.len() >= 2 || done.iter().any(|q| gap(*q, end) < 14.0) {
                continue;
            }
            for _ in 0..30 {
                let at = add(end, ray(self.d.f(0.0, TAU)), self.d.f(1.6, 2.4));
                let turn = self.d.gauss(10.0);
                if self.put(slot, at, turn, if slot == "notice_board" { 0.8 } else { 1.0 }, How::Firm) {
                    done.push(at);
                    break;
                }
            }
        }
    }

    /// Берега: камыш куртинами и валуны у воды.
    pub(super) fn banks(&mut self, river: &Stream) {
        let line = river.water.curve();
        let half = river.water.width / 2.0;
        let mut run = 0.0;
        for i in 1..line.len().saturating_sub(1) {
            run += gap(line[i], line[i - 1]);
            if run < 1.9 {
                continue;
            }
            run = 0.0;
            let v = [line[i + 1][0] - line[i - 1][0], line[i + 1][1] - line[i - 1][1]];
            let l = v[0].hypot(v[1]).max(0.01);
            for s in [-1.0, 1.0] {
                let n = [-v[1] / l * s, v[0] / l * s];
                let roll = self.d.f(0.0, 1.0);
                if roll < 0.32 {
                    self.reeds(add(line[i], n, half + 0.65), 0.7);
                } else if roll < 0.55 {
                    let (at, turn, k) = (add(line[i], n, half + self.d.f(0.6, 1.1)), self.d.turn(), self.d.f(0.6, 1.0));
                    self.put("boulder", at, turn, Self::within("boulder", 1.4) * k, How::Firm);
                }
            }
        }
    }
}

/// Последний проход глазами проверки: из каждой пары, что легла внахлёст, уходит младшая вещь.
/// `kept` — что поставлено по просьбе: оно остаётся, как и мосты.
pub(super) fn tidy(m: &mut Map, kept: &dyn Fn(&Prop) -> bool) {
    let dear = |q: &Prop| ["wild_den", "ruin_altar", "ruin_statue", "ruin_goddess", "ruin_well"].iter().any(|s| fits(s, &q.asset));
    for round in 0..6 {
        let issues = dungeon::staging::audit_open(m);
        if issues.is_empty() {
            break;
        }
        let mut out: Vec<usize> = Vec::new();
        for i in issues {
            let it = i.objects.iter().rev().filter(|k| !kept(&m.props[**k]) && !map::bridge_by_name(&m.props[**k].asset)).find(|k| round > 1 || !dear(&m.props[**k]));
            out.extend(it);
        }
        if out.is_empty() && round > 1 {
            break;
        }
        let mut k = 0;
        m.props.retain(|_| {
            k += 1;
            !out.contains(&(k - 1))
        });
    }
}
