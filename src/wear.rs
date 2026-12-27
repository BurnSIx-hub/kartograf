//! Следы времени на процедурной карте: что наросло и намело в швы кладки ([`map::Seep`]) и мелкий
//! рельеф земли ([`dents`]). Последний шаг сборки: пол, стены и вещи уже стоят. Случай здесь свой,
//! поэтому на прежнем зерне ни стена, ни стул не сдвинутся — меняется только земля.

use super::*;
use crate::dents::{self, Brush as Spade, Dents, Dig, Look, Style};
use crate::plan::{DungeonKind, RuinPlace};

/// Что за пол видно в точке.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Плиты, брусчатка, кирпич: есть швы.
    Masonry,
    Wood,
    /// Земля, трава, снег, песок, голая скала: швов нет, зато бывают ямы и кочки.
    Soil,
    /// Вода, лава, пустота, железо.
    None,
}

fn seen(m: &Material) -> Seen {
    let Some((kind, _)) = dents::kind(m) else { return Seen::None };
    let bare = match &m.paint {
        Paint::Texture(k) => ["cave", "rocky", "ground", "gravel"].iter().any(|w| k.to_lowercase().rsplit(['/', ':']).next().unwrap_or("").contains(w)),
        Paint::Color(_) => return Seen::None,
    };
    match (m.surface(), kind) {
        (Some('s'), _) if !bare => Seen::Masonry,
        (Some('o' | 'k'), _) => Seen::Wood,
        (Some('e'), _) => Seen::None,
        _ => Seen::Soil,
    }
}

/// Вода, лава и лёд: ни ям, ни кочек на них нет.
fn level(m: &Material) -> bool {
    let ice = |k: &str| k.to_lowercase().rsplit(['/', ':']).next().unwrap_or("").split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "ice" | "лёд" | "лед"));
    dents::kind(m).is_none() || matches!(&m.paint, Paint::Texture(k) if ice(k))
}

/// Гладкий случай по месту, 0–1, около 0,5: два слоя узлов через `size` клеток.
struct Noise(u32);

impl Noise {
    fn new(seed: &str, what: &str) -> Self {
        Noise((Rng::new(&format!("{seed}/{what}")).random() * 4294967295.0) as u32)
    }

    fn knot(&self, x: i32, y: i32) -> f32 {
        let mut h = self.0 ^ (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    }

    fn layer(&self, x: f32, y: f32) -> f32 {
        let (i, j) = (x.floor(), y.floor());
        let s = |t: f32| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (s(x - i), s(y - j));
        let (i, j) = (i as i32, j as i32);
        let row = |j: i32| self.knot(i, j) * (1.0 - fx) + self.knot(i + 1, j) * fx;
        row(j) * (1.0 - fy) + row(j + 1) * fy
    }

    fn at(&self, p: [f32; 2], size: f32) -> f32 {
        let (x, y) = (p[0] / size, p[1] / size);
        self.layer(x, y) * 0.65 + self.layer(x * 2.3 + 17.0, y * 2.3 - 9.0) * 0.35
    }
}

fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Земля готовой карты по точкам маски.
struct Land {
    w: usize,
    h: usize,
    seen: Vec<Seen>,
    inside: Vec<bool>,
    /// Вода, лава, лёд: земля под ними ровная.
    wet: Vec<bool>,
    /// До края своего куска кладки, клетки: у стены комнаты, у кромки мостовой — 0.
    edge: Vec<f32>,
}

impl Land {
    fn new(m: &Map) -> Self {
        let (w, h) = (m.rooms.w, m.rooms.h);
        let kinds: Vec<Seen> = m.materials.iter().map(seen).collect();
        let inside: Vec<bool> = (0..w * h).map(|k| m.rooms.at(k) >= 128).collect();
        // Грязь в швах мостовую не прерывает: смотрим на пол под ней.
        let plain = |coats: &[map::Coat]| -> Vec<map::Coat> { coats.iter().filter(|c| !m.seeps(c.material as usize)).cloned().collect() };
        let (rooms, terrain) = (plain(&m.room_floor), plain(&m.terrain));
        let top: Vec<Option<usize>> = (0..w * h).map(|k| map::visible_coat(if inside[k] { &rooms } else { &terrain }, (k % w) as isize, (k / w) as isize)).collect();
        let seen: Vec<Seen> = top.iter().map(|c| c.and_then(|c| kinds.get(c).copied()).unwrap_or(Seen::None)).collect();
        let wet = top.iter().map(|c| c.and_then(|c| m.materials.get(c)).is_some_and(level)).collect();
        // Расстояние двумя проходами: шаг прямо — 1, наискось — 1,4. Край карты — не край кладки.
        let solid = |k: usize| inside[k] || seen[k] == Seen::Masonry;
        let mut edge: Vec<f32> = (0..w * h).map(|k| if solid(k) { f32::MAX } else { 0.0 }).collect();
        let side = |k: usize, n: usize| inside[k] != inside[n];
        let mut pass = |order: &mut dyn Iterator<Item = usize>, back: bool| {
            for k in order {
                let (x, y) = ((k % w) as isize, (k / w) as isize);
                for (dx, dy, d) in [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, 1.4), (1, -1, 1.4)] {
                    let (nx, ny) = if back { (x - dx, y - dy) } else { (x + dx, y + dy) };
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let n = ny as usize * w + nx as usize;
                    let from = if side(k, n) { 0.0 } else { edge[n] };
                    if from + d < edge[k] {
                        edge[k] = from + d;
                    }
                }
            }
        };
        pass(&mut (0..w * h), false);
        pass(&mut (0..w * h).rev(), true);
        edge.iter_mut().for_each(|e| *e /= mask::RES as f32);
        Self { w, h, seen, inside, wet, edge }
    }

    fn at(&self, p: [f32; 2]) -> Option<usize> {
        let (i, j) = ((p[0] * mask::RES as f32).floor(), (p[1] * mask::RES as f32).floor());
        (i >= 0.0 && j >= 0.0 && i < self.w as f32 && j < self.h as f32).then(|| j as usize * self.w + i as usize)
    }

    fn open(&self, p: [f32; 2], want: impl Fn(Seen) -> bool, inside: bool) -> bool {
        self.at(p).is_some_and(|k| self.inside[k] == inside && want(self.seen[k]))
    }
}

/// Слой, что ложится в швы: сколько его у стен и пятнами. Доли — какую часть рисунка он закроет.
struct Film {
    slot: &'static str,
    /// Вдоль стен и по углам: доля у самой стены и докуда, клетки.
    walls: (f32, f32),
    /// Пятнами: доля в середине и с какого случая начинаются (0,5 — половина пола).
    spots: (f32, f32),
}

const fn film(slot: &'static str, walls: (f32, f32), spots: (f32, f32)) -> Film {
    Film { slot, walls, spots }
}

/// Больше этой доли кладки слой не закрывает: пол остаётся узнаваемым.
const MOST: f32 = 0.62;

/// Встроенный мох — с летней поляны, а среди полов FA мха нет, и вместо него берётся трава.
/// Под крышей и под землёй он темнее и глуше.
const DEEP_MOSS: [u8; 3] = [70, 80, 44];

/// Пол слота под землёй: как обычный, но мох приглушён.
pub(super) fn mat_below(m: &mut Map, slot: &str) -> usize {
    let plain = mat(m, slot);
    let Some(Material { name, paint: Paint::Texture(k), .. }) = m.materials.get(plain).filter(|_| slot == "moss") else { return plain };
    let paint = Paint::Texture(library::tint_key(DEEP_MOSS, k));
    m.material_index(Material { name: name.clone(), paint, vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap_or(plain)
}

fn seep(m: &mut Map, slot: &str, below: bool) -> Option<usize> {
    // На мостовую вокруг арены песок выносят с её же поля.
    let field = map::visible_coat(&m.terrain, m.rooms.w as isize / 2, m.rooms.h as isize / 2).filter(|_| slot == "arena_sand");
    let known = m.materials.len();
    let plain = match field {
        Some(t) => t,
        None if below => mat_below(m, slot),
        None => mat(m, slot),
    };
    let t = m.material_with_seep(plain, map::Seep::Low)?;
    // Обычный пол заводился ради образца: на карте его нет, и в палитре он ни к чему.
    if t < known {
        m.materials.truncate(known);
        return Some(t);
    }
    m.materials.drain(known..t);
    Some(known)
}

/// Разложить слой по кладке: внутри комнат или под открытым небом.
fn spread(m: &mut Map, land: &Land, seed: &str, f: &Film, inside: bool, wood: f32, below: bool) {
    let (along, spots) = (Noise::new(seed, &format!("{}/стены", f.slot)), Noise::new(seed, &format!("{}/пятна", f.slot)));
    let mut weights = Vec::new();
    for k in (0..land.w * land.h).filter(|&k| land.inside[k] == inside) {
        let part = match land.seen[k] {
            Seen::Masonry => 1.0,
            Seen::Wood => wood,
            _ => continue,
        };
        let p = mask::sample_pos((k % land.w) as isize, (k / land.w) as isize);
        let wall = f.walls.0 * (1.0 - smooth(0.0, f.walls.1, land.edge[k])) * smooth(0.25, 0.75, along.at(p, 2.6)) * 1.35;
        let spot = f.spots.0 * smooth(f.spots.1, f.spots.1 + 0.2, spots.at(p, 4.2));
        let v = ((wall + spot) * part).min(MOST);
        if v > 0.02 {
            weights.push((k, v));
        }
    }
    if !weights.is_empty()
        && let Some(t) = seep(m, f.slot, below)
    {
        m.paint_seeping(t, &weights);
    }
}

/// Грязь или снег, что нанесли через порог: по обе стороны наружных дверей.
fn doorsteps(m: &mut Map, land: &Land, slot: &str, share: f32) {
    let mut spots = Vec::new();
    for p in &m.portals {
        if !matches!(p.kind, PortalKind::Door | PortalKind::DoubleDoor | PortalKind::Opening) {
            continue;
        }
        let mid = [(p.a[0] + p.b[0]) / 2.0, (p.a[1] + p.b[1]) / 2.0];
        let (dx, dy) = (p.b[0] - p.a[0], p.b[1] - p.a[1]);
        let l = dx.hypot(dy).max(0.01);
        let n = [-dy / l, dx / l];
        let side = |s: f32| land.at([mid[0] + n[0] * s, mid[1] + n[1] * s]).map(|k| land.inside[k]);
        for s in [0.6, -0.6] {
            if side(s) == Some(true) && side(-s) == Some(false) {
                spots.push(([mid[0] + n[0] * s, mid[1] + n[1] * s], (l * 0.7 + 0.5).min(1.8)));
            }
        }
    }
    let weights: Vec<(usize, f32)> = blobs(m, &spots, 0.0, share).into_iter().filter(|(k, _)| land.inside[*k] && matches!(land.seen[*k], Seen::Masonry | Seen::Wood)).collect();
    if !weights.is_empty()
        && let Some(t) = seep(m, slot, false)
    {
        m.paint_seeping(t, &weights);
    }
}

/// Что про карту знает только её генератор: по готовой этого не разобрать.
#[derive(Default)]
pub(super) struct Marks {
    /// Проёмы в стенах руин, середина и ширина: дверей там нет, стена просто прервана.
    pub gaps: Vec<([f32; 2], f32)>,
    /// Какие из `Map::paths` — дороги и тропы: прочие полосы — наносы и берега. `None` — все.
    pub roads: Option<Vec<usize>>,
    /// Ямы и насыпи, которые уже вырыли сцены места: общий рельеф ложится вокруг них.
    pub dug: Option<Dents>,
    /// Куда, что (слот пола) и до какой высоты, клетки, налить, когда рельеф готов.
    pub pours: Vec<([f32; 2], &'static str, f32)>,
    /// Русло, вырытое в земле: ямы и колеи его обходят, а вода встаёт на его уровень.
    pub river: Option<wilds::river::Bed>,
    /// Где на карте стоят руины — их стены можно подмыть: лево, верх, право, низ.
    pub old: Option<[f32; 4]>,
}

/// Где земля остаётся ровной — под вещами, в дверях, у стен, на дорогах и помостах: насколько, в
/// клетках, ей там можно подняться или просесть. По точкам маски.
#[derive(Clone)]
struct Even {
    w: usize,
    h: usize,
    most: Vec<f32>,
}

/// До полуфута вещь стоит как стояла; дверь, стена и дорога требуют ровнее.
const UNDER_THING: f32 = 0.09;
const UNDER_WALL: f32 = 0.05;

impl Even {
    /// Точки в охвате `corners`, про которые `inside` скажет «да».
    fn hold(&mut self, corners: &[[f32; 2]], most: f32, inside: impl Fn([f32; 2]) -> bool) {
        for (i, j) in self.span(corners, 0.0) {
            let at = j * self.w + i;
            if most < self.most[at] && inside(mask::sample_pos(i as isize, j as isize)) {
                self.most[at] = most;
            }
        }
    }

    fn disc(&mut self, c: [f32; 2], r: f32, most: f32) {
        self.line(c, c, r, most);
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], r: f32, most: f32) {
        let ends = [[a[0].min(b[0]) - r, a[1].min(b[1]) - r], [a[0].max(b[0]) + r, a[1].max(b[1]) + r]];
        self.hold(&ends, most, |p| map::segment_distance(p, a, b) <= r);
    }

    fn poly(&mut self, points: &[[f32; 2]], most: f32) {
        self.hold(points, most, |p| crate::platform::contains(points, p));
    }

    /// Точки маски в охвате `points` с запасом `more`.
    fn span(&self, points: &[[f32; 2]], more: f32) -> impl Iterator<Item = (usize, usize)> + use<> {
        let side = |k: usize, n: usize| {
            let (lo, hi) = points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
            let at = |v: f32| ((v * mask::RES as f32).max(0.0) as usize).min(n);
            at(lo - more)..(at(hi + more) + 1).min(n)
        };
        let (xs, ys) = (side(0, self.w), side(1, self.h));
        ys.flat_map(move |j| xs.clone().map(move |i| (i, j)))
    }

    /// На помосте рельефа нет вовсе: он выше земли.
    fn bare(&self, p: [f32; 2]) -> bool {
        let [i, j] = p.map(|v| (v * mask::RES as f32).max(0.0) as usize);
        i >= self.w || j >= self.h || self.most[j * self.w + i] > 0.0
    }

    /// Мазок, если всё ровное после него ровным и осталось: край у ямы свой, рваный, и заранее
    /// его не угадать.
    fn draw(&self, d: &mut Dents, spade: Spade, own: Option<&Style>, line: &[[f32; 2]]) -> bool {
        let mut next = d.clone();
        next.draw(spade, own, line);
        let fine = self.span(line, spade.size * 1.4).all(|(i, j)| {
            let most = self.most[j * self.w + i];
            most == f32::MAX || next.lift_at(mask::sample_pos(i as isize, j as isize)).abs() <= most
        });
        if fine {
            *d = next;
        }
        fine
    }
}

/// Мелкий рельеф вида: сколько его и какой.
struct Bumps {
    look: Look,
    /// На сколько клеток земли — одна кочка, одна яма, одно неровное пятно; 0 — без них.
    per: [f32; 3],
    /// Поперечник, клетки.
    size: (f32, f32),
    /// Глубина и высота, футы.
    depth: (f32, f32),
    inside: bool,
}

const fn look(slope: f32, rag: f32, bare: f32, stones: f32, wave: f32, shade: f32) -> Look {
    Look { slope, rag, bare, stones, lip: 0.0, wave, shade }
}

fn bumps(p: &Plan) -> Option<Bumps> {
    let snowy = p.options.season == Season::Winter;
    let yard = if snowy { look(0.92, 0.45, 0.0, 0.0, 0.32, 0.4) } else { look(0.85, 0.5, 0.14, 0.12, 0.32, 0.45) };
    let out = |look: Look, per: [f32; 3]| Bumps { look, per, size: (1.1, 3.0), depth: (0.5, 1.6), inside: false };
    Some(match p.kind {
        Kind::Cyber => return None,
        Kind::Forest | Kind::Wilds | Kind::Camp => out(yard, [70.0, 95.0, 150.0]),
        Kind::House | Kind::Tavern | Kind::Church | Kind::Jarl | Kind::Walls => out(yard, [95.0, 130.0, 160.0]),
        Kind::Town => Bumps { size: (0.8, 1.7), depth: (0.4, 0.9), ..out(Look { wave: 0.2, ..yard }, [0.0, 90.0, 140.0]) },
        Kind::Arena => Bumps { size: (0.9, 2.0), depth: (0.4, 0.9), ..out(Look { wave: 0.15, ..yard }, [0.0, 60.0, 40.0]) },
        Kind::Ruins => match p.options.ruin_place {
            RuinPlace::Meadow => out(look(0.8, 0.6, 0.25, 0.25, 0.4, 0.5), [60.0, 75.0, 120.0]),
            RuinPlace::Snow => out(look(0.92, 0.45, 0.0, 0.0, 0.4, 0.42), [55.0, 110.0, 0.0]),
            RuinPlace::Desert => out(look(0.9, 0.35, 0.0, 0.1, 0.45, 0.45), [60.0, 90.0, 0.0]),
        },
        Kind::Cave => Bumps { size: (1.2, 3.2), depth: (0.6, 1.8), inside: true, ..out(look(0.75, 0.6, 0.0, 0.25, 0.0, 0.5), [60.0, 45.0, 28.0]) },
        // Плиты осели только там, где подземелье брошено.
        Kind::Dungeon if p.options.dungeon == DungeonKind::Ruins || p.mood == Mood::Abandoned => Bumps { size: (0.9, 2.2), depth: (0.4, 1.0), inside: true, ..out(look(0.8, 0.6, 0.2, 0.3, 0.0, 0.45), [0.0, 60.0, 70.0]) },
        Kind::Dungeon => return None,
    })
}

/// Не больше стольких мазков каждого вида: на огромной карте мелочь не видна, а время уходит.
const STROKES: usize = 260;

fn relief(m: &mut Map, p: &Plan, land: &Land, marks: &Marks) {
    let Some(b) = bumps(p) else { return };
    let mut rng = Rng::new(&format!("{}/рельеф", p.seed));
    // Что вырыто сценами, то и лежит в основе; вид у земли один на всю карту.
    let mut d = marks.dug.clone().map_or_else(|| Dents::for_cells(m.width, m.height, b.look, String::new()), |d| Dents { look: b.look, ..d });
    let scene = |q: [f32; 2]| marks.dug.as_ref().is_some_and(|d| d.lift_at(q).abs() > 0.01);
    // Дороги: ям на них нет, зато от телег — колеи.
    let roads: Vec<(Vec<[f32; 2]>, f32, bool)> = m
        .paths
        .iter()
        .enumerate()
        .filter(|(k, _)| marks.roads.as_ref().is_none_or(|r| r.contains(k)))
        .map(|(_, r)| {
            let soil = m.materials.get(r.material).is_some_and(|x| seen(x) == Seen::Soil && dents::kind(x).is_some_and(|k| k.0 != dents::Kind::Stone));
            (r.curve(), r.width, soil && !r.along && r.width >= 1.4)
        })
        .collect();
    let walls: Vec<([f32; 2], [f32; 2])> = m.walls.iter().filter(|w| !w.is_decor()).flat_map(|w| w.segments()).collect();
    // Вещь стоит ровно: ямы и кочки её обходят. Дерево на кочке — обычное дело. Камни, которыми
    // выложена сама стена, — не вещи.
    let bush = |q: &map::Prop| map::name_traits(&q.asset).bush;
    let things: Vec<&map::Prop> = m.props.iter().filter(|q| !q.is_canopy() && !q.ground && !q.with_walls()).collect();
    let (w, h) = (land.w, land.h);
    let mut even = Even { w, h, most: vec![f32::MAX; w * h] };
    // С запасом в полшага маски, а камешек бывает и мельче неё.
    let lying = |even: &mut Even, q: &map::Prop| {
        let half = (q.size[0].hypot(q.size[1]) * q.scale / 2.0).max(0.01);
        even.poly(&q.corners().map(|c| [0, 1].map(|k| q.pos[k] + (c[k] - q.pos[k]) * (1.0 + 0.17 / half))), UNDER_THING);
        even.disc(q.pos, 0.3, UNDER_THING);
    };
    things.iter().filter(|q| !bush(q)).for_each(|q| lying(&mut even, q));
    m.portals.iter().for_each(|q| even.line(q.a, q.b, 0.5, UNDER_WALL));
    marks.gaps.iter().for_each(|g| even.disc(g.0, g.1 / 2.0 + 0.3, UNDER_WALL));
    roads.iter().for_each(|(line, w, _)| line.windows(2).for_each(|s| even.line(s[0], s[1], w * 0.4, UNDER_WALL)));
    // Берег ручья и пруда яма не рвёт: на воде её не видно, и край вышел бы обрубленным.
    let shore = 0.4;
    for r in m.paths.iter().filter(|r| m.materials.get(r.material).is_some_and(level)) {
        r.curve().windows(2).for_each(|s| even.line(s[0], s[1], r.width / 2.0 + shore, UNDER_WALL));
    }
    if let Some(r) = &marks.river {
        r.line.windows(2).for_each(|s| even.line(s[0], s[1], r.half + shore, UNDER_WALL));
    }
    for k in (0..w * h).filter(|&k| land.wet[k]) {
        even.disc(mask::sample_pos((k % w) as isize, (k / w) as isize), shore, UNDER_WALL);
    }
    for q in &m.platforms {
        even.poly(&q.points, 0.0);
        q.stairs.iter().filter_map(|s| crate::platform::stair_geo(&q.points, s)).for_each(|g| even.poly(&g.outline(), 0.0));
    }
    // Подкоп идёт под стену, прочий рельеф — нет. Куст ему не помеха: уйдёт вместе с землёй. Дерево
    // не уйдёт: яма слишком глубока, чтобы ему над ней стоять.
    let mut under = even.clone();
    m.props.iter().filter(|q| q.is_canopy()).for_each(|q| under.disc(q.pos, 0.6, UNDER_THING));
    things.iter().filter(|q| bush(q)).for_each(|q| lying(&mut even, q));
    // Скале ровная земля не нужна: лишь бы ямы под ней не стали подкопом.
    let foot = if p.kind == Kind::Cave { 0.3 } else { UNDER_WALL };
    m.room_edges().iter().for_each(|s| even.line(s.0, s.1, 0.3, foot));
    walls.iter().for_each(|s| even.line(s.0, s.1, 0.3, UNDER_WALL));
    let round = |q: &&map::Prop| (q.pos, q.size[0].max(q.size[1]) * q.scale / 2.0);
    let solid: Vec<([f32; 2], f32)> = things.iter().filter(|q| !bush(q)).map(round).collect();
    let things: Vec<([f32; 2], f32)> = things.iter().map(round).collect();
    let ground = |s: Seen| s == Seen::Soil || (s == Seen::Masonry && matches!(p.kind, Kind::Town | Kind::Dungeon | Kind::Walls));
    let fits = |c: [f32; 2], r: f32, whole: bool| {
        let round = [[0.0, 0.0], [r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]];
        round.iter().map(|o| [c[0] + o[0], c[1] + o[1]]).all(|q| land.open(q, ground, b.inside) && even.bare(q) && !scene(q))
            && (!whole || things.iter().all(|(q, s)| (q[0] - c[0]).hypot(q[1] - c[1]) > r * 0.8 + s * 0.8))
            && walls.iter().all(|s| map::segment_distance(c, s.0, s.1) > r)
            && roads.iter().all(|(line, w, _)| line.windows(2).all(|s| map::segment_distance(c, s[0], s[1]) > r * 0.7 + w / 2.0))
    };
    let area = (0..land.w * land.h).filter(|&k| land.inside[k] == b.inside && ground(land.seen[k])).count() as f32 / (mask::RES * mask::RES) as f32;
    let rough = if p.mood == Mood::Abandoned { 1.4 } else { 1.0 };
    for (dig, per) in [Dig::Rough, Dig::Hump, Dig::Pit].into_iter().zip([b.per[2], b.per[0], b.per[1]]) {
        if per <= 0.0 {
            continue;
        }
        for _ in 0..((area * rough / per) as usize).min(STROKES) {
            for _ in 0..12 {
                let c = [rng.random() as f32 * m.width as f32, rng.random() as f32 * m.height as f32];
                let t = rng.random() as f32;
                let size = b.size.0 + (b.size.1 - b.size.0) * t * if dig == Dig::Rough { 1.3 } else { 1.0 };
                let depth = b.depth.0 + (b.depth.1 - b.depth.0) * (t * 0.6 + rng.random() as f32 * 0.4);
                if !fits(c, size * 0.45, dig != Dig::Rough) {
                    continue;
                }
                // Не круглая: мазок в две-три точки со случайным ходом.
                let a = rng.random() as f32 * std::f32::consts::TAU;
                let l = size * (0.2 + 0.5 * rng.random() as f32);
                let line = [c, [c[0] + a.cos() * l, c[1] + a.sin() * l], [c[0] + (a + 0.7).cos() * l * 1.6, c[1] + (a + 0.7).sin() * l * 1.6]];
                let n = line.iter().take_while(|q| fits(**q, size * 0.4, dig != Dig::Rough)).count();
                if even.draw(&mut d, Spade { dig, size, depth, add: false }, None, &line[..n.max(1)]) {
                    break;
                }
            }
        }
    }
    // Подмывает только руины — всю карту или место, где они стоят.
    let old: Vec<_> = match marks.old {
        _ if p.kind == Kind::Ruins => walls.clone(),
        Some([l, t, r, b]) => walls.iter().copied().filter(|s| [s.0, s.1].iter().all(|q| q[0] >= l && q[0] <= r && q[1] >= t && q[1] <= b)).collect(),
        None => Vec::new(),
    };
    if !old.is_empty() {
        let clear = |c: [f32; 2], r: f32| {
            solid.iter().all(|(q, s)| (q[0] - c[0]).hypot(q[1] - c[1]) > r + s + 0.35)
                && marks.gaps.iter().all(|g| (g.0[0] - c[0]).hypot(g.0[1] - c[1]) > r + g.1 / 2.0)
                && roads.iter().all(|(line, w, _)| line.windows(2).all(|s| map::segment_distance(c, s[0], s[1]) > r + w / 2.0))
        };
        undermine(&mut d, &p.seed, &old, &under, &|c, r| land.at(c).is_some_and(|k| matches!(land.seen[k], Seen::Soil | Seen::Masonry)) && clear(c, r));
    }
    // Что росло и лежало на земле — трава, куст, намёт, щебень, — ушло вместе с ней.
    let washed = |q: &map::Prop| q.corners().iter().map(|c| [0, 1].map(|k| q.pos[k] + (c[k] - q.pos[k]) * 0.6)).chain([q.pos]).any(|c| d.lift_at(c) < -dents::FOOTING);
    // Камышу и кувшинкам там и место.
    m.props.retain(|q| !(q.ground || bush(q)) || !washed(q) || ["wild_reeds", "cattail", "lilypad"].iter().any(|s| super::fits(s, &q.asset)));
    let wet = |c: [f32; 2]| marks.river.as_ref().is_some_and(|r| r.far(c) < 0.0);
    for (line, w, _) in roads.iter().filter(|r| r.2) {
        // Колея рвётся там, где дорога уходит с земли: на мосту, в воде, в доме.
        let on = |c: [f32; 2]| land.at(c).is_some_and(|k| !land.inside[k] && land.seen[k] != Seen::None) && !wet(c);
        let mut run: Vec<[f32; 2]> = Vec::new();
        for (k, c) in line.iter().enumerate() {
            if on(*c) {
                if k % 3 == 0 {
                    run.push(*c);
                }
                continue;
            }
            rut(&mut d, &std::mem::take(&mut run), *w);
        }
        rut(&mut d, &run, *w);
    }
    // Ни ямы, ни общей неровности: пустой рельеф карте ни к чему.
    if d.untouched() {
        return;
    }
    if let Some(r) = &marks.river {
        let water = mat(m, "wild_river");
        d.lay_on(m);
        d.pour_to(r.at, water as u8, false, r.level);
    }
    if !marks.pours.is_empty() {
        // Одна жижа на все лужи карты: у слота картинок много, и каждая вышла бы своей.
        let slots: std::collections::BTreeSet<&str> = marks.pours.iter().map(|q| q.1).collect();
        let liquids: Vec<(&str, usize)> = slots.into_iter().map(|s| (s, mat(m, s))).collect();
        d.lay_on(m);
        for (at, slot, level) in &marks.pours {
            // Лужа, до которой достал пруд, — уже он.
            if let Some((_, k)) = liquids.iter().find(|l| l.0 == *slot)
                && d.pool_at(*at).is_none()
            {
                d.pour_to(*at, *k as u8, false, *level);
            }
        }
    }
    m.dents = Some(d);
}

/// Одна подмытая стена — на столько клеток кладки.
const WASHED: f32 = 45.0;

/// Подмытые стены руин: изредка яма уходит под кладку, и та висит над пустотой. `clear(точка,
/// радиус)` — там земля или плиты, а вещи, проёмы и дороги в стороне. Случай свой: прочий рельеф
/// остаётся прежним. И вид свой: под снегом и песком на дне — голая земля и камни, а не ровная тень.
fn undermine(d: &mut Dents, seed: &str, walls: &[([f32; 2], [f32; 2])], even: &Even, clear: &dyn Fn([f32; 2], f32) -> bool) {
    let mut rng = Rng::new(&format!("{seed}/подкоп"));
    let long: Vec<_> = walls.iter().map(|&(a, b)| (a, b, (b[0] - a[0]).hypot(b[1] - a[1]))).filter(|w| w.2 >= 3.0).collect();
    let all: f32 = long.iter().map(|w| w.2).sum();
    if all <= 0.0 {
        return;
    }
    let own = Style::new(look(0.82, 0.55, 0.32, 0.28, 0.0, 0.5), String::new());
    let mut done: Vec<[f32; 2]> = Vec::new();
    let want = (all / WASHED).round().clamp(1.0, 5.0) as usize;
    for _ in 0..300 * want {
        if done.len() == want {
            break;
        }
        let mut along = rng.random() as f32 * all;
        let side = if rng.random() < 0.5 { 1.0 } else { -1.0 };
        let (size, depth, slant) = (2.3 + 1.0 * rng.random() as f32, 5.0 + 2.0 * rng.random() as f32, (rng.random() as f32 - 0.5) * 0.9);
        let Some(&(a, b, len)) = long.iter().find(|w| {
            along -= w.2;
            along <= 0.0
        }) else {
            continue;
        };
        // Не у самого конца стены: там не видно, что она висит.
        let t = (len + along).clamp(1.2, len - 1.2) / len;
        let (u, c) = ([(b[0] - a[0]) / len, (b[1] - a[1]) / len], [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        if done.iter().any(|q| (q[0] - c[0]).hypot(q[1] - c[1]) <= 6.0) {
            continue;
        }
        let at = |s: f32| [c[0] - u[1] * s * side + u[0] * s * slant, c[1] + u[0] * s * side + u[1] * s * slant];
        // Не вошла яма — войдёт поменьше.
        let dug = [1.0, 0.85, 0.7].into_iter().any(|k| {
            let size = size * k;
            let line = [at(-0.5 * k), at(0.1), at(size * 0.45)];
            line.iter().all(|&q| clear(q, size * 0.5)) && even.draw(d, Spade { dig: Dig::Pit, size, depth: depth * k, add: false }, Some(&own), &line)
        });
        if dug {
            done.push(c);
        }
    }
}

fn rut(d: &mut Dents, line: &[[f32; 2]], width: f32) {
    if line.len() > 3 {
        d.draw(Spade { dig: Dig::Ruts, size: (width * 0.45).clamp(0.6, 1.1), depth: 0.6, add: false }, None, line);
    }
}

/// Состарить готовую карту.
pub(super) fn wear(m: &mut Map, p: &Plan, marks: &Marks) {
    let o = &p.options;
    let winter = o.season == Season::Winter;
    let abandoned = p.mood == Mood::Abandoned;
    let seed = &p.seed;
    let land = Land::new(m);
    // Сколько лет без уборки: ко всем долям.
    let years = if abandoned { 1.35 } else { 1.0 };
    let aged = |f: Film| Film { walls: (f.walls.0 * years, f.walls.1 * years), spots: (f.spots.0 * years, f.spots.1 - if abandoned { 0.08 } else { 0.0 }), ..f };
    let (inside, wood): (Vec<Film>, f32) = match p.kind {
        Kind::Dungeon => (
            match o.dungeon {
                DungeonKind::Crypt => vec![film("ruin_dirt", (0.5, 1.3), (0.36, 0.56)), film("moss", (0.16, 1.0), (0.42, 0.66))],
                DungeonKind::Prison => vec![film("ruin_dirt", (0.55, 1.5), (0.45, 0.52)), film("moss", (0.2, 0.8), (0.3, 0.68))],
                DungeonKind::Temple => vec![film("ruin_sand", (0.5, 1.4), (0.36, 0.58))],
                DungeonKind::Ruins => vec![film("ruin_dirt", (0.6, 1.8), (0.5, 0.5)), film("moss", (0.4, 1.4), (0.55, 0.56))],
                DungeonKind::Cyber => vec![],
            },
            0.35,
        ),
        Kind::House | Kind::Tavern | Kind::Jarl | Kind::Church if abandoned => (vec![film("ruin_dirt", (0.5, 1.4), (0.42, 0.5)), film("moss", (0.2, 1.0), (0.3, 0.66))], 0.7),
        _ => (vec![], 0.0),
    };
    for f in inside {
        spread(m, &land, seed, &aged(f), true, wood, true);
    }
    if matches!(p.kind, Kind::House | Kind::Tavern | Kind::Jarl | Kind::Church) {
        doorsteps(m, &land, if winter { "snow" } else { "ruin_dirt" }, 0.42);
    }
    let outside: Vec<Film> = match p.kind {
        Kind::Dungeon | Kind::Cave | Kind::Cyber => vec![],
        Kind::Arena => vec![film("arena_sand", (0.3, 1.0), (0.34, 0.54))],
        Kind::Ruins => match o.ruin_place {
            RuinPlace::Meadow => vec![film("ruin_dirt", (0.3, 1.2), (0.36, 0.55)), film("ruin_meadow", (0.6, 2.2), (0.5, 0.5))],
            RuinPlace::Snow => vec![film("ruin_snow", (0.62, 2.4), (0.55, 0.42))],
            RuinPlace::Desert => vec![film("ruin_sand", (0.62, 2.4), (0.55, 0.45))],
        },
        // На местности мостят только руины.
        Kind::Wilds | Kind::Camp if winter => vec![film("ruin_snow", (0.62, 2.4), (0.55, 0.42))],
        Kind::Wilds | Kind::Camp => vec![film("ruin_dirt", (0.3, 1.2), (0.36, 0.55)), film("ruin_meadow", (0.6, 2.2), (0.5, 0.5))],
        _ if winter => vec![film("snow", (0.6, 1.8), (0.5, 0.46))],
        _ => vec![film("ruin_dirt", (0.3, 1.2), (0.36, 0.55)), film(town_grass(o.season).0, (0.55, 1.4), (0.24, 0.66))],
    };
    for f in outside {
        spread(m, &land, seed, &aged(f), false, 0.4, false);
    }
    relief(m, p, &land, marks);
}
