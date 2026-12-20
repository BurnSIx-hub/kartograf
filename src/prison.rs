//! Темница: таблица комнат, проходы, вещи, сцены и подкоп. Как из них собирается карта —
//! `staging.rs`.
//!
//! Камера — не картинка, а место: решётка с дверью к проходу, каменные простенки, внутри
//! один жилец. Вокруг камер — те, кто их держит: караулка, допросная, надзиратель; посередине
//! — яма под решёткой, куда спускают на цепи.

use super::staging::*;
use super::*;
use std::collections::{HashSet, VecDeque};
use std::ops::Deref;

// ----- таблица -----

const ROLES: &[Row] = &[
    row(Scene::Cells, "Камеры", 5.0, 4, [0, 1], |s| yes_if(s.short >= 4 && s.area >= 20) * if s.long >= 8 { 1.6 } else { 1.0 }),
    row(Scene::Pen, "Общая камера", 1.6, 1, [0, 1], |s| yes_if(s.short >= 5 && s.area >= 30) * if s.rect { 1.0 } else { 1.8 }),
    row(Scene::Guard, "Караульная", 2.6, 2, [0, 1], |s| yes_if(s.short >= 5) * if s.ways >= 2 { 1.6 } else { 0.8 }),
    row(Scene::Torture, "Допросная", 2.0, 1, [0, 1], |s| yes_if(s.short >= 5 && s.area <= 90) * if s.ways == 1 { 1.5 } else { 0.8 }),
    row(Scene::Warden, "Комната надзирателя", 2.0, 1, [1, 2], |s| yes_if(s.rect && s.short >= 5 && s.area <= 80 && (s.ways <= 2 || s.area >= 36)) * if s.ways <= 2 { 1.0 } else { 0.4 }),
    row(Scene::Barracks, "Казарма", 1.6, 1, [0, 1], |s| yes_if(s.rect && s.short >= 5 && s.long >= 6)),
    row(Scene::Hole, "Карцер", 3.0, 2, [0, 1], |s| yes_if(s.ways == 1 && s.area <= 42)),
    row(Scene::Store, "Кладовая", 0.9, 1, [0, 1], |s| yes_if(s.area <= 48)),
];

/// Что случилось в темнице: не больше одного на карту, и не в каждой.
const TALES: &[Row] = &[
    // Из камеры прокопались наружу — или не докопались.
    row(Scene::Escape, "Камеры с подкопом", 1.2, 1, [1, 1], |s| yes_if(s.rect && s.short >= 5 && s.area >= 30)),
    // Заключённые вырвались и разнесли караулку.
    row(Scene::Riot, "Разгромленная караульная", 1.0, 1, [0, 1], |s| yes_if(s.short >= 5 && s.area >= 30 && s.ways >= 2)),
];

/// Здесь держат людей.
fn jail(s: Scene) -> bool {
    matches!(s, Scene::Cells | Scene::Pen | Scene::Escape | Scene::Hole)
}

fn watch(s: Scene) -> bool {
    matches!(s, Scene::Guard | Scene::Riot)
}

/// Порядок в доме: камер вдоволь, у камер — караул и допросная, надзиратель — у караула.
fn order(scenes: &[Scene], sites: &[Site]) -> f32 {
    let n = scenes.len();
    let count = |f: fn(Scene) -> bool| scenes.iter().filter(|s| f(**s)).count();
    let by = |i: usize, f: fn(Scene) -> bool| sites[i].near.iter().any(|&j| f(scenes[j]));
    let blocks = count(|s| matches!(s, Scene::Cells | Scene::Pen | Scene::Escape));
    let mut x = -3.0 * (n / 4).max(1).saturating_sub(blocks) as f32;
    let lack = |from: usize, f: fn(Scene) -> bool, cost: f32| if n >= from && count(f) == 0 { -cost } else { 0.0 };
    // Темница без узников — не темница, даже маленькая.
    if blocks == 0 && count(|s| s == Scene::Hole) == 0 {
        x -= 6.0;
    }
    x += lack(3, watch, 4.0) + lack(7, |s| s == Scene::Warden, 2.0) + lack(8, |s| s == Scene::Torture, 1.5);
    for (i, s) in scenes.iter().enumerate() {
        x += match s {
            Scene::Guard | Scene::Riot if by(i, jail) => 1.2,
            Scene::Torture if by(i, jail) => 0.8,
            Scene::Warden | Scene::Barracks if by(i, watch) => 0.5,
            _ => 0.0,
        };
    }
    x
}

// ----- проходы -----

/// Чем закрыт каждый коридор. Где сидят — решётка, где прячут или пытают — железо, где живут
/// — дерево.
fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
    let n = sites.len();
    lay.halls
        .iter()
        .enumerate()
        .map(|(k, h)| {
            let mut rng = Rng::new(&format!("{}/prison/hall/{k}", p.seed));
            if h.b >= n {
                return [Gate::Open, Gate::Open];
            }
            if h.secret {
                return [Gate::Open, Gate::Secret];
            }
            let child = lay.rooms[h.b].parent == Some(h.a);
            let (a, b) = (idea.scenes[h.a], idea.scenes[h.b]);
            if child && b == Scene::Climax {
                return [Gate::Grate, Gate::Open];
            }
            // Дверь — у той комнаты, которую запирают.
            let lock = |s: Scene| match s {
                Scene::Treasure | Scene::Hole | Scene::Torture => Some(Gate::Iron),
                Scene::Exit | Scene::Cells | Scene::Pen | Scene::Escape => Some(Gate::Grate),
                _ => None,
            };
            if let Some(g) = lock(b) {
                return [Gate::Open, g];
            }
            if let Some(g) = lock(a) {
                return [g, Gate::Open];
            }
            // За постом у ворот — решётка.
            if a == Scene::Entrance && rng.chance(0.6) {
                return [Gate::Grate, Gate::Open];
            }
            // Вырвались — дверь осталась нараспашку.
            let wood = if a == Scene::Riot || b == Scene::Riot { 0.0 } else { 0.75 };
            [Gate::Open, if rng.chance(wood) { Gate::Wood } else { Gate::Open }]
        })
        .collect()
}

// ----- набор вещей -----

/// Вещи темницы: по одному-двум вариантам на слот, одни на все комнаты. Нет ни своего, ни
/// встроенного — `None`, и сцена обходится без них.
pub(super) struct Gear {
    base: Base,
    bars: WallStyle,
    /// Створка камеры.
    leaf: String,
    cots: Vec<Pick>,
    hay: Vec<Pick>,
    bucket: Option<Pick>,
    floor_irons: Vec<Pick>,
    wall_irons: Option<Pick>,
    ball: Option<Pick>,
    dead: Vec<Pick>,
    rack: Option<Pick>,
    seat: Option<Pick>,
    maiden: Option<Pick>,
    wheel: Option<Pick>,
    stocks: Pick,
    drain: Option<Pick>,
    tongs: Option<Pick>,
    coal: Option<Pick>,
    pit: Pick,
    grate: Option<Pick>,
    winch: Option<Pick>,
    /// Клетки: малая, длинная, большая.
    cages: [Option<Pick>; 3],
    bunk: Pick,
    blankets: Vec<Pick>,
    /// Столы: длинный и короткий; свой — в рост картинки, встроенный мельче.
    long: Pick,
    short: Pick,
    stool: Pick,
    chair: Pick,
    bench: Pick,
    cards: Vec<Pick>,
    mugs: Vec<Pick>,
    keys: Option<Pick>,
    weapons: Vec<Pick>,
    stripped: Option<Pick>,
    goods: Vec<Pick>,
    scrolls: Option<Pick>,
    papers: Option<Pick>,
    fallen: Vec<Pick>,
    tumbled: Vec<Pick>,
    blood: Vec<Pick>,
    shield: Option<Pick>,
    water: Pick,
    barrel: Pick,
    sacks: Vec<Pick>,
    rug: Pick,
}

impl Deref for Gear {
    type Target = Base;

    fn deref(&self) -> &Base {
        &self.base
    }
}

impl Gear {
    fn new(kit: &Kit, tone: &str) -> Self {
        let opt = |slot: &str| (!missing(slot)).then(|| asset_toned(slot, tone));
        let some = |slot: &str, n: usize| -> Vec<Pick> {
            let mut v: Vec<Pick> = Vec::new();
            for _ in 0..n {
                if let Some(p) = opt(slot).filter(|p| !v.contains(p)) {
                    v.push(p);
                }
            }
            v
        };
        let one = |slot: &str, spare: &str| opt(slot).unwrap_or_else(|| asset(spare));
        let many = |slot: &str, n: usize, spare: &str| {
            let v = some(slot, n);
            if v.is_empty() { vec![asset(spare)] } else { v }
        };
        let brazier = if missing("brazier_lit") { kit.brazier.clone() } else { asset_toned("brazier_lit", "orange") };
        let doors = [asset("door_wood"), kit.door.clone(), if missing("portcullis") { Palette::builtin_pick("door_bars") } else { asset("portcullis") }];
        Gear {
            base: Base {
                pillar: kit.pillar.clone(),
                broken: kit.broken.clone(),
                brazier,
                candle: opt("candle"),
                bones: many("bones", 3, "rubble"),
                skull: opt("skull"),
                chest: kit.chest.clone(),
                chest_open: asset("chest_open"),
                coins: some("coins", 3),
                crates: many("crate_dark", 2, "crate"),
                shelf: opt("shelf_bare"),
                bedrolls: some("bedroll", 2),
                pickaxe: opt("pickaxe"),
                shovel: opt("shovel"),
                rubble: some(if missing("rubble_heap") { "rubble" } else { "rubble_heap" }, 5),
                doors,
            },
            bars: wall("wall_bars"),
            // Дверь FA нарисована глухой, а сквозь решётку видно.
            leaf: Palette::builtin_pick("door_bars").key,
            cots: many("cell_cot", 3, "sacks"),
            hay: some("hay_pile", 2),
            bucket: opt("cell_bucket"),
            floor_irons: some("floor_irons", 3),
            wall_irons: opt("wall_irons"),
            ball: opt("ball_chain"),
            dead: some("skeleton", 3),
            rack: opt("torture_table"),
            seat: opt("torture_chair"),
            maiden: opt("iron_maiden"),
            wheel: opt("breaking_wheel"),
            stocks: asset("stocks"),
            drain: opt("floor_drain"),
            tongs: opt("tongs"),
            coal: opt("coal_bucket"),
            pit: Palette::builtin_pick("pit_shade"),
            grate: opt("pit_grate"),
            winch: opt("pit_winch"),
            cages: [opt("cage_small"), opt("cage_long"), opt("cage_big")],
            bunk: one("bunk", "bed"),
            blankets: some("bunk_blanket", 3),
            long: one("table_long", "table"),
            short: one("table_short", "table"),
            stool: one("stool_dark", "stool"),
            chair: one("chair_dark", "chair"),
            bench: one("bench_dark", "bench"),
            cards: some("cards", 2),
            mugs: some("mug", 3),
            keys: opt("key_ring"),
            weapons: many("weapon_rack_dark", 2, "weapon_rack"),
            stripped: opt("weapon_rack_empty"),
            goods: many("shelf_goods", 3, "bookshelf"),
            scrolls: opt("shelf_scrolls"),
            papers: opt("desk_papers"),
            fallen: some("table_fallen", 2),
            tumbled: some("chair_fallen", 3),
            blood: some("blood", 4),
            shield: opt("shield_broken"),
            water: one("water_barrel", "barrel"),
            barrel: one("barrel_dark", "barrel"),
            sacks: many("sack_plain", 2, "sacks"),
            rug: one("rug_large", "rug"),
        }
    }
}

// ----- камеры -----

type Stage<'a> = super::staging::Stage<'a, Gear>;

/// Точка по осям сцены: в `t` вдоль стены `side`, в `v` от неё.
fn on(s: &Stage, side: i32, t: f32, v: f32) -> [f32; 2] {
    match side {
        0 => [t, v],
        1 => [s.along() - v, t],
        2 => [t, s.deep() - v],
        _ => [v, t],
    }
}

/// Длина стены `side` и глубина комнаты от неё, в клетках.
fn reach(s: &Stage, side: i32) -> (i32, i32) {
    let (w, h) = (s.along() as i32, s.deep() as i32);
    if side % 2 == 0 { (w, h) } else { (h, w) }
}

/// Клетка карты у стены `side`.
fn tile(s: &Stage, side: i32, t: i32, v: i32) -> (i32, i32) {
    let uv = on(s, side, t as f32 + 0.5, v as f32 + 0.5);
    let p = s.at(uv[0], uv[1]);
    (p[0].floor() as i32, p[1].floor() as i32)
}

/// Куски стены, у которых встаёт камера глубиной `deep`: ни двери, ни скругления, ни вещей,
/// и перед решёткой есть проход.
fn runs(s: &Stage, side: i32, deep: i32) -> Vec<(i32, i32)> {
    let (len, _) = reach(s, side);
    let free = |t: i32| {
        (0..=deep).all(|v| {
            let (x, y) = tile(s, side, t, v);
            let b = [x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0];
            s.c.whole(x, y) && (v == deep || !s.kept.contains(&(x, y))) && !s.solids.iter().any(|o| cross(*o, b, 0.1))
        })
    };
    let mut out = Vec::new();
    let mut from = None;
    for t in 0..=len {
        match (from, t < len && free(t)) {
            (None, true) => from = Some(t),
            (Some(a), false) => {
                if t - a >= 2 {
                    out.push((a, t));
                }
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Ширины камер на кусок в `len` клеток: по две-три, без остатка.
fn widths(rng: &mut Rng, len: i32) -> Vec<i32> {
    let (few, many) = ((len + 2) / 3, (len / 2).max(1));
    let n = if few < many { rng.int(few, many) } else { few.min(many) };
    let mut v = vec![len / n; n as usize];
    let first = rng.int(0, n - 1);
    for k in 0..len % n {
        v[((first + k) % n) as usize] += 1;
    }
    v
}

/// Камера у стены `side`: клетки от `a` до `b` вдоль неё, `deep` вглубь.
#[derive(Clone, Copy)]
struct Cell {
    side: i32,
    a: i32,
    b: i32,
    deep: i32,
    /// Дверь у дальнего по стене конца, а не у ближнего.
    flip: bool,
    /// Отступ от стены: у камер его нет, а клетка стоит посреди зала.
    off: i32,
}

impl Cell {
    fn wide(&self) -> f32 {
        (self.b - self.a) as f32
    }

    /// Точка сцены: `x` — от дверного края, `y` — от стены.
    fn uv(&self, s: &Stage, x: f32, y: f32) -> [f32; 2] {
        on(s, self.side, if self.flip { self.b as f32 - x } else { self.a as f32 + x }, self.off as f32 + y)
    }

    /// Где от дверного края начинается дверь: у края, у широкой общей камеры и у клетки —
    /// посередине.
    fn gate(&self) -> f32 {
        if self.b - self.a > 3 || self.off > 0 { ((self.b - self.a) / 2) as f32 } else { 0.0 }
    }

    /// Решётчатая дверь.
    fn hang(&self, s: &mut Stage) {
        let [a, b] = [self.gate(), self.gate() + 1.0].map(|x| {
            let uv = self.uv(s, x, self.deep as f32);
            s.at(uv[0], uv[1])
        });
        let mut door = portal(a, b, PortalKind::Door, false);
        door.frame = None;
        door.asset = Some(s.g.leaf.clone());
        s.m.portals.push(door);
    }

    /// Вещь в камере, повёрнутая на `tilt` от стены. У самой двери не встаёт ничего.
    fn put(&self, s: &mut Stage, p: &Pick, slot: &str, at: [f32; 2], tilt: f32, scale: f32, how: How) -> bool {
        let (w, h) = (p.size[0] * scale, p.size[1] * scale);
        let off = (at[0] - at[0].clamp(self.gate(), self.gate() + 1.0)).hypot(at[1] - self.deep as f32);
        if w * h >= 1.0 && off < 0.52 + 0.4 * w.min(h) {
            return false;
        }
        let uv = self.uv(s, at[0], at[1]);
        s.put(p, slot, uv, self.side as f32 * 90.0 + if self.flip { -tilt } else { tilt }, scale, how)
    }
}

/// Отрезок стены или решётки внутри комнаты.
fn partition(s: &mut Stage, side: i32, from: [i32; 2], to: [i32; 2], style: Option<WallStyle>) {
    let points = [from, to].map(|q| on(s, side, q[0] as f32, q[1] as f32)).map(|q| s.at(q[0], q[1])).to_vec();
    s.m.walls.push(Wall { points, closed: false, bends: Vec::new(), low: false, style });
}

/// Ряд камер на куске стены: решётка с дверями, простенки, торцы. Стены и двери готовы,
/// внутри пусто.
fn row_of(s: &mut Stage, side: i32, deep: i32, run: (i32, i32), wide: &[i32], flip: bool) -> Vec<Cell> {
    let g = s.g;
    partition(s, side, [run.0, deep], [run.1, deep], Some(g.bars.clone()));
    // Торец нужен там, где ряд кончается раньше стены комнаты.
    for (edge, beyond) in [(run.0, run.0 - 1), (run.1, run.1)] {
        let open = |v: &i32| {
            let (x, y) = tile(s, side, beyond, *v);
            s.c.has(x, y)
        };
        if let Some(v) = (0..deep).find(open) {
            partition(s, side, [edge, v], [edge, deep], None);
        }
    }
    let mut cells = Vec::new();
    let mut a = run.0;
    for &w in wide {
        let cell = Cell { side, a, b: a + w, deep, flip, off: 0 };
        a += w;
        if a < run.1 {
            partition(s, side, [a, 0], [a, deep], None);
        }
        cell.hang(s);
        cells.push(cell);
    }
    cells
}

/// Ряд готов: внутрь больше ничего не ставить и путей через решётку не вести, перед дверями
/// свободно.
fn close(s: &mut Stage, side: i32, deep: i32, run: (i32, i32)) {
    let [p, q] = [(run.0, 0), (run.1, deep)].map(|(t, v)| {
        let uv = on(s, side, t as f32, v as f32);
        s.at(uv[0], uv[1])
    });
    s.solids.push([p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]);
    for t in run.0..run.1 {
        let at = tile(s, side, t, deep);
        s.kept.push(at);
    }
}

/// Кто в камере.
#[derive(Clone, Copy, PartialEq)]
enum Inmate {
    /// Тюфяк, ведро, кандалы на стене.
    Lives,
    /// Охапка соломы.
    Straw,
    /// Пусто.
    Gone,
    /// Забыли.
    Dead,
}

/// Половина видимой ширины и высоты вещи.
fn half(p: &Pick, slot: &str, scale: f32) -> [f32; 2] {
    let (_, b) = outline(p, slot, p.turn, scale);
    [(b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0]
}

/// Постель спиной к стене у дальнего от двери края камеры.
fn bedding(s: &mut Stage, c: &Cell, straw: bool) -> bool {
    let g = s.g;
    let w = c.wide();
    if straw && let Some(p) = s.any(&g.hay) {
        let turn = s.rng.int(0, 1) as f32 * 180.0;
        // В мелкой камере до двери близко: охапка поменьше, в самом углу.
        return [(0.92, 0.98, 0.78), (0.72, 0.72, 0.6)].into_iter().any(|(x, y, k)| c.put(s, &p, "hay_pile", [w - x, y], turn, k, How::Solid));
    }
    let Some(p) = s.any(&g.cots) else { return false };
    let [hw, hh] = half(&p, "cell_cot", 1.0);
    let tilt = s.rng.int(-3, 3) as f32;
    c.put(s, &p, "cell_cot", [w - 0.24 - hw, 0.26 + hh], tilt, 1.0, How::Solid)
}

fn pail(s: &mut Stage, c: &Cell, x: f32, y: f32) {
    let g = s.g;
    let turn = s.rng.int(0, 11) as f32 * 30.0;
    if let Some(p) = &g.bucket {
        let _ = [[x, y], [c.wide() - x, y]].into_iter().any(|at| c.put(s, p, "cell_bucket", at, turn, 1.15, How::Small));
    }
}

fn irons(s: &mut Stage, c: &Cell, x: f32) {
    let g = s.g;
    if let Some(p) = &g.wall_irons {
        c.put(s, p, "wall_irons", [x, 0.32], 0.0, 1.1, How::Small);
    }
}

fn inmate(s: &mut Stage, c: &Cell, who: Inmate, loot: bool) {
    let g = s.g;
    let w = c.wide();
    match who {
        Inmate::Lives | Inmate::Straw => {
            bedding(s, c, who == Inmate::Straw);
            pail(s, c, 0.5, 0.5);
            if w > 2.5 {
                irons(s, c, 1.3);
            }
            if s.rng.chance(0.3) && let Some(p) = &g.ball {
                let y = c.deep as f32 - 0.85;
                c.put(s, p, "ball_chain", [if c.deep > 2 { w - 0.75 } else { 0.7 }, y], 0.0, 0.95, How::Small);
            }
        }
        Inmate::Gone => {
            irons(s, c, w / 2.0);
            if s.rng.chance(0.5) {
                pail(s, c, w - 0.55, 0.6);
            } else if let Some(p) = s.any(&g.rubble) {
                c.put(s, &p, "rubble", [w - 0.7, 0.7], 0.0, 0.7, How::Small);
            }
        }
        Inmate::Dead => {
            let tilt = s.rng.int(-14, 14) as f32;
            let (p, slot) = match s.any(&g.dead) {
                Some(p) => (Some(p), "skeleton"),
                None => (s.any(&g.bones), "bones"),
            };
            if let Some(p) = p {
                c.put(s, &p, slot, [w - 0.65, 1.08], tilt, 1.0, How::Solid);
            }
            // Припрятал в дальнем углу, подальше от двери, — или лежит как был, в кольце.
            let hid = loot && s.any(&g.coins).is_some_and(|p| c.put(s, &p, "coins", [0.45, 0.45], 0.0, 0.4, How::Small));
            if !hid && let Some(p) = s.any(&g.floor_irons) {
                c.put(s, &p, "floor_irons", [0.75, 0.75], 0.0, 0.95, How::Small);
            }
        }
    }
}

/// Кто сидит в `n` камерах: хоть один живой, мёртвый — не больше одного.
fn inmates(rng: &mut Rng, n: usize) -> Vec<Inmate> {
    let alive = rng.int(0, n as i32 - 1) as usize;
    let mut dead = false;
    (0..n)
        .map(|i| {
            let x = rng.random();
            if i == alive || x < 0.42 {
                Inmate::Lives
            } else if x < 0.66 {
                Inmate::Straw
            } else if x < 0.86 || dead {
                Inmate::Gone
            } else {
                dead = true;
                Inmate::Dead
            }
        })
        .collect()
}

/// Как стоят ряды камер: у каких стен и какой глубины.
struct Block {
    sides: &'static [i32],
    deep: i32,
    runs: Vec<(i32, (i32, i32))>,
}

/// Лучшая расстановка рядов: камер побольше, проход в две-три клетки. Клетка `hole` у дальней
/// стены — лаз: он обязан выйти в камеру.
fn lay_rows(s: &mut Stage, ways: &[&'static [i32]], hole: Option<i32>) -> Option<Block> {
    let mut best: Option<(f32, Block)> = None;
    for &sides in ways {
        let (_, across) = reach(s, sides[0]);
        for deep in [3, 2] {
            let aisle = across - deep * sides.len() as i32;
            if aisle < 2 {
                continue;
            }
            let runs: Vec<(i32, (i32, i32))> = sides.iter().flat_map(|&side| runs(s, side, deep).into_iter().map(move |r| (side, r))).collect();
            let cells: f32 = runs.iter().map(|(_, r)| ((r.1 - r.0) as f32 / 2.4).floor().max(1.0)).sum();
            let dug = hole.is_none_or(|t| runs.iter().any(|(side, r)| *side == 0 && (r.0..r.1).contains(&t)));
            if !dug || sides.iter().any(|side| !runs.iter().any(|r| r.0 == *side)) {
                continue;
            }
            let score = cells + if deep == 3 { 0.4 } else { 0.0 } - (aisle as f32 - 2.5).abs() * 0.45 + s.rng.random() as f32 * 0.8;
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, Block { sides, deep, runs }));
            }
        }
    }
    best.map(|b| b.1)
}

/// Огонь: у свободной стены, подальше от другого огня, не в тупике за камерами. `most` —
/// сколько жаровен в комнате всего, вместе с уже стоящими.
fn torches(s: &mut Stage, taken: &[i32], most: usize) {
    let g = s.g;
    let r = s.c.r;
    let (lo, hi) = ([r.x as f32, r.y as f32], [(r.x + r.w) as f32, (r.y + r.h) as f32]);
    let mut lit: Vec<[f32; 2]> = s.m.props.iter().filter(|p| p.asset == g.brazier.key).map(|p| p.pos).filter(|q| (0..2).all(|k| q[k] > lo[k] && q[k] < hi[k])).collect();
    // Сбоку и перед жаровней есть место: в щели шириной в клетку она закрыла бы её всю.
    let airy = |s: &Stage, side: i32, t: f32| {
        let empty = |t: f32, v: i32| {
            let (x, y) = tile(s, side, t.floor() as i32, v);
            let mid = [x as f32 + 0.5, y as f32 + 0.5];
            s.c.whole(x, y) && !s.solids.iter().any(|b| mid[0] > b[0] && mid[0] < b[2] && mid[1] > b[1] && mid[1] < b[3])
        };
        empty(t, 1) && (empty(t - 1.0, 0) || empty(t + 1.0, 0))
    };
    let free: Vec<i32> = [2, 0, 1, 3].into_iter().filter(|side| !taken.contains(side)).collect();
    for (sides, strict) in [(&free[..], true), (&[2, 1, 3, 0][..], false)] {
        for &side in sides {
            let len = reach(s, side).0 as f32;
            for t in [len / 2.0, 0.75, len - 0.75, len / 2.0 - 1.5, len / 2.0 + 1.5, len * 0.25, len * 0.75] {
                // Второй заход — только за первым огнём: тёмных комнат не бывает.
                if lit.len() >= if strict { most } else { 1 } {
                    break;
                }
                let uv = on(s, side, t, 0.5);
                let q = s.at(uv[0], uv[1]);
                // В тесном проходе встаёт жаровня поменьше.
                if lit.iter().all(|p| (p[0] - q[0]).hypot(p[1] - q[1]) > 3.5) && (!strict || airy(s, side, t)) && [0.95, 0.8, 0.7].into_iter().any(|k| s.hug(&g.brazier, "brazier", side, t, k, How::Solid)) {
                    lit.push(q);
                }
            }
        }
    }
    if lit.is_empty() && s.c.shape != Shape::Rect {
        let _ = [0.95, 0.75].into_iter().any(|size| (0..16).any(|k| s.rim(&g.brazier, "brazier", k as f32 * 22.5 + 11.0, 0.0, size, How::Solid).is_some()));
    }
}

/// От последней вещи до рамки `b` не ближе `by`.
fn apart(s: &Stage, b: [f32; 4], by: f32) -> bool {
    s.solids.last().is_some_and(|q| (b[0] - q[2]).max(q[0] - b[2]).max(0.0).hypot((b[1] - q[3]).max(q[1] - b[3]).max(0.0)) >= by)
}

/// Последняя вещь стоит у самой стены: в срезанном углу за ней остался бы закуток.
fn flush(s: &Stage, side: i32) -> bool {
    s.solids.last().is_some_and(|b| {
        let (p, q) = (s.uv([b[0], b[1]]), s.uv([b[2], b[3]]));
        let gap = match side {
            0 => p[1].min(q[1]),
            1 => s.along() - p[0].max(q[0]),
            2 => s.deep() - p[1].max(q[1]),
            _ => p[0].min(q[0]),
        };
        gap <= WALL_GAP + 0.3
    })
}

/// Стол тюремщика у стены `side`: ключи, кружка, табурет перед ним.
fn post(s: &mut Stage, side: i32, t: f32) -> bool {
    let g = s.g;
    let k = plank(&g.short);
    let to = s.mark();
    if !s.hug(&g.short, "table", side, t, k, How::Solid) || !flush(s, side) {
        s.undo(to);
        return false;
    }
    let v = half(&g.short, "table", k)[1];
    let small = |s: &mut Stage, p: &Option<Pick>, slot: &str, du: f32, scale: f32| {
        if let Some(p) = p {
            let uv = on(s, side, t + du, WALL_GAP + v);
            s.put(p, slot, uv, side as f32 * 90.0, scale, How::Top);
        }
    };
    let mug = s.any(&g.mugs);
    small(s, &g.keys, "key_ring", 0.35, 1.3);
    small(s, &mug, "mug", -0.4, MUG);
    let seat = on(s, side, t, WALL_GAP + v * 2.0 + 0.4);
    s.put(&g.stool, "stool", seat, 0.0, 1.25, How::Solid);
    true
}

/// Кружка и карты: картинка FA мельче клетки из имени и растянута на всю, поэтому меньше.
const MUG: f32 = 0.5;
const CARDS: f32 = 0.62;

/// Масштаб стола: свой — по картинке, встроенный мельче и растёт, как прочая мебель.
fn plank(p: &Pick) -> f32 {
    if p.own { 1.0 } else { FURNITURE }
}

/// Блок камер. `hole` — лаз в дальней стене: его камера живёт иначе.
fn cells(s: &mut Stage, hole: Option<Segment>, loot: i32) -> bool {
    let hole = hole.map(|(a, b)| s.uv([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])[0].floor() as i32);
    let ways: &[&'static [i32]] = if hole.is_some() { &[&[0], &[0, 2]] } else { &[&[0], &[1, 3], &[0, 2], &[1], &[3]] };
    let b = lay_rows(s, ways, hole).or_else(|| {
        // Угол с лазом заняли стражи у двери в главный зал — уступают они.
        s.undo([s.from[0], 0, 0]);
        s.missed += 1.0;
        lay_rows(s, ways, hole).or_else(|| lay_rows(s, ways, None))
    });
    let Some(b) = b else { return false };
    let flip = s.rng.chance(0.5);
    let mut all: Vec<Cell> = Vec::new();
    for &(side, run) in &b.runs {
        let w = widths(&mut s.rng, run.1 - run.0);
        all.extend(row_of(s, side, b.deep, run, &w, flip));
    }
    let who = inmates(&mut s.rng, all.len());
    let mut dug = false;
    for (c, w) in all.iter().zip(&who) {
        match hole {
            Some(t) if c.side == 0 && (c.a..c.b).contains(&t) => {
                burrow(s, c, t);
                dug = true;
            }
            _ => inmate(s, c, *w, loot > 0),
        }
    }
    for &(side, run) in &b.runs {
        close(s, side, b.deep, run);
    }
    s.ways();
    let (_, across) = reach(s, b.sides[0]);
    if across - b.deep * b.sides.len() as i32 >= 4 {
        let (len, _) = reach(s, 2);
        let _ = !b.sides.contains(&2) && [0.5, 0.3, 0.7].into_iter().any(|k| post(s, 2, len as f32 * k));
    }
    torches(s, b.sides, 2);
    all.len() >= 2 && (hole.is_none() || dug)
}

/// Из двери камеры к клетке `t` у дальней стены проходит фишка.
fn reaches(s: &Stage, c: &Cell, t: i32) -> bool {
    let door = if c.flip { c.b - 1 - c.gate() as i32 } else { c.a + c.gate() as i32 };
    let (mut todo, mut seen) = (vec![(door, c.deep - 1)], Vec::new());
    while let Some((i, v)) = todo.pop() {
        let (x, y) = tile(s, c.side, i, v);
        let b = [x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0];
        if !(c.a..c.b).contains(&i) || !(0..c.deep).contains(&v) || seen.contains(&(i, v)) || s.solids.iter().any(|o| cross(*o, b, 0.1)) {
            continue;
        }
        if (i, v) == (t, 0) {
            return true;
        }
        seen.push((i, v));
        todo.extend([(i + 1, v), (i - 1, v), (i, v + 1), (i, v - 1)]);
    }
    false
}

/// Камера с лазом в клетке `t` дальней стены: тюфяк отодвинут, у дыры земля и инструмент.
fn burrow(s: &mut Stage, c: &Cell, t: i32) {
    let g = s.g;
    let w = c.wide();
    let x = if c.flip { c.b as f32 - t as f32 - 0.5 } else { t as f32 + 0.5 - c.a as f32 };
    // Клетка у лаза остаётся пустой.
    let free = tile(s, 0, t, 0);
    s.kept.push(free);
    let side = if x < w / 2.0 { 1.0 } else { -1.0 };
    if let Some(p) = s.any(&g.cots) {
        // Тюфяк уже клетки: мимо него к лазу проходит фишка. Если он лёг бы у самой двери —
        // поперёк, к дальней стене.
        let [hw, hh] = half(&p, "cell_cot", 0.88);
        let far = |x: f32| if side > 0.0 { w - 0.16 - x } else { 0.16 + x };
        let _ = [(far(hw), c.deep as f32 - 0.25 - hh, 0.0), (far(hw), 0.30 + hh, 0.0), (far(hh), 0.26 + hw, 90.0)].into_iter().any(|(x, y, turn)| {
            let to = s.mark();
            if c.put(s, &p, "cell_cot", [x, y], turn, 0.88, How::Solid) && reaches(s, c, t) {
                return true;
            }
            s.undo(to);
            false
        });
    }
    if let Some(p) = s.any(&g.rubble) {
        c.put(s, &p, "rubble", [x, 1.25], 0.0, 0.6, How::Small);
    }
    let tool = if s.rng.chance(0.5) { g.pickaxe.as_ref().map(|p| (p, "pickaxe")) } else { g.shovel.as_ref().map(|p| (p, "shovel")) };
    if let Some((p, slot)) = tool {
        let _ = [(c.deep as f32 - 0.55).min(2.1), 1.5, 1.2].into_iter().any(|y| c.put(s, p, slot, [x + side * 0.1, y], 35.0, 0.8, How::Top));
    }
}

/// Общая камера: одна решётка на всю комнату, за ней — ряд постелей. В круглой комнате —
/// клетки.
fn pen(s: &mut Stage) -> bool {
    let mut best: Option<(i32, i32, i32, (i32, i32))> = None;
    for side in 0..4 {
        let (_, across) = reach(s, side);
        let deep = (across - 3).clamp(3, 4);
        if across - deep < 2 {
            continue;
        }
        for run in runs(s, side, deep) {
            let len = run.1 - run.0;
            if len >= 4 && best.as_ref().is_none_or(|b| len * deep > b.0) {
                best = Some((len * deep, side, deep, run));
            }
        }
    }
    let Some((_, side, deep, run)) = best else { return cages(s) };
    let flip = s.rng.chance(0.5);
    let c = row_of(s, side, deep, run, &[run.1 - run.0], flip)[0];
    bunks(s, &c);
    close(s, side, deep, run);
    s.ways();
    let front = (side + 2) % 4;
    let (wall, across) = reach(s, front);
    if across - deep >= 3 {
        let _ = [0.5, 0.3, 0.7].into_iter().any(|k| post(s, front, wall as f32 * k));
    }
    torches(s, &[side], 2);
    true
}

/// Ряд постелей на всю камеру: одна пустует, а на другой, бывает, уже не проснутся.
fn bunks(s: &mut Stage, c: &Cell) {
    let g = s.g;
    let (len, deep) = (c.b - c.a, c.deep);
    let n = ((len as f32 - 0.5) / 1.2).floor() as i32;
    let pitch = (len as f32 - 0.5) / n as f32;
    let gone = s.rng.int(0, n - 1);
    let dead = if s.rng.chance(0.4) { s.rng.int(0, n - 1) } else { -1 };
    for k in 0..n {
        let x = 0.25 + (k as f32 + 0.5) * pitch;
        let tilt = s.rng.int(-6, 6) as f32;
        if k == dead && let Some(p) = s.any(&g.dead) {
            c.put(s, &p, "skeleton", [x, 1.1], tilt, 1.0, How::Solid);
        } else if k == gone && n > 2 {
            // Кандалы вбивают в камень, а не в прутья.
            if c.off == 0 {
                irons(s, c, x);
            }
        } else if let Some(p) = s.any(&g.cots) {
            c.put(s, &p, "cell_cot", [x, 0.28 + half(&p, "cell_cot", 1.0)[1]], tilt, 1.0, How::Solid);
        }
    }
    pail(s, c, 0.55, deep as f32 - 0.6);
    pail(s, c, len as f32 - 0.55, deep as f32 - 0.55);
    if let Some(p) = s.any(&g.hay) {
        c.put(s, &p, "hay_pile", [len as f32 - 1.9, deep as f32 - 0.8], 90.0, 0.7, How::Small);
    }
}

/// Клетка, а в ней — кости или солома.
fn cage(s: &mut Stage, uv: [f32; 2], size: usize, turn: f32) -> bool {
    let g = s.g;
    let Some(p) = &g.cages[size] else { return false };
    let to = s.mark();
    let (what, slot, scale) = if size == 2 && s.rng.chance(0.6) {
        (s.any(&g.dead), "skeleton", 1.0)
    } else if s.rng.chance(0.4) {
        (s.any(&g.hay), "hay_pile", if size == 0 { 0.62 } else { 0.9 })
    } else {
        (s.any(&g.bones), "bones", if size == 0 { 0.7 } else { 0.9 })
    };
    if let Some(w) = what {
        s.put(&w, slot, uv, turn + 20.0, scale, How::Top);
    }
    let names = ["cage_small", "cage_long", "cage_big"];
    if s.put(p, names[size], uv, turn, 1.0, How::Solid) {
        return true;
    }
    s.undo(to);
    false
}

/// Клетка посреди круглого зала из тех же прутьев, что у камер, дверью к входу; по стенам —
/// огонь и кандалы.
fn coop(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along() as i32, s.deep() as i32);
    let rect = |s: &Stage, c: &Cell| {
        let [p, q] = [[c.a, c.off], [c.b, c.off + c.deep]].map(|q| s.at(q[0] as f32, q[1] as f32));
        [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]
    };
    let sizes = [5, 4, 3].into_iter().filter(|n| *n == 3 || w.min(h) - n >= 6);
    // В маленьком зале клетка отступает от середины, чтобы её обходили.
    let spots = sizes.flat_map(|n| [(0, 0), (0, -1), (1, -1), (-1, -1), (1, 0), (-1, 0)].map(|(i, j)| Cell { side: 0, a: (w - n) / 2 + i, b: (w + n) / 2 + i, deep: n, flip: false, off: (h - n) / 2 + j }));
    let Some((c, b)) = spots.filter(|c| c.a > 0 && c.off > 0).find_map(|c| {
        let b = rect(s, &c);
        let whole = (c.a..c.b).all(|t| (c.off..c.off + c.deep).all(|v| {
            let (x, y) = tile(s, 0, t, v);
            s.c.whole(x, y)
        }));
        // К двери клетки подходят: перед ней — клетка пола.
        let (x, y) = tile(s, 0, c.a + c.gate() as i32, c.off + c.deep);
        let ok = whole && s.c.whole(x, y) && s.clear(b) && s.attempt(|s| {
            s.solids.push(b);
            let goal = std::mem::replace(&mut s.goal, vec![(x, y)]);
            let ok = s.ways();
            s.goal = goal;
            ok
        });
        ok.then_some((c, b))
    }) else {
        return false;
    };
    s.solids.pop();
    s.kept.push(tile(s, 0, c.a + c.gate() as i32, c.off + c.deep));
    let points = vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
    s.m.walls.push(Wall { points, closed: true, bends: Vec::new(), low: false, style: Some(g.bars.clone()) });
    c.hang(s);
    bunks(s, &c);
    s.solids.push(b);
    for k in 0..4 {
        s.rim(&g.brazier, "brazier", 45.0 + k as f32 * 90.0, 0.0, 0.95, How::Solid);
    }
    if let Some(p) = &g.wall_irons {
        for deg in [0.0, 22.0, -22.0, 90.0, -90.0] {
            s.rim(p, "wall_irons", deg, 0.0, 1.1, How::Small);
        }
    }
    true
}

/// Круглая комната: большая клетка посередине, малые — вдоль стены.
fn cages(s: &mut Stage) -> bool {
    let g = s.g;
    if g.cages.iter().all(Option::is_none) {
        return coop(s);
    }
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let to = s.mark();
    let mut n = i32::from(w.min(h) >= 7.0 && cage(s, mid, 2, 0.0) && s.ways_past(to)) * 2;
    if n == 0 {
        s.ways();
    }
    let r = w.min(h) / 2.0;
    let count = if r >= 4.5 { 8 } else { 6 };
    for k in 0..count {
        let deg = (k as f32 + 0.5) * 360.0 / count as f32;
        if k % 2 == 1 {
            s.rim(&g.brazier, "brazier", deg, 0.0, 0.95, How::Solid);
            continue;
        }
        // Клетка стоит ровно, а не по кругу: прутья с сеткой карты не спорят.
        let (sn, cs) = deg.to_radians().sin_cos();
        n += i32::from((0..12).any(|j| {
            let q = r - 1.0 - j as f32 * 0.1;
            cage(s, [mid[0] + sn * q, mid[1] - cs * q], 0, 0.0)
        }));
    }
    n >= 2
}

/// Карцер: кольцо в полу, солома или тот, о ком забыли, и ни огонька.
fn hole(s: &mut Stage, loot: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    let gone = s.rng.chance(0.5);
    let side = if s.rng.chance(0.5) { 1.0 } else { -1.0 };
    let ring = s.any(&g.floor_irons).is_some_and(|p| s.put(&p, "floor_irons", [mid, 1.35], 0.0, 1.15, How::Solid));
    let lain = match if gone { s.any(&g.dead) } else { None } {
        Some(p) => s.put(&p, "skeleton", [mid + side * 1.05, 1.35], side * 12.0, 1.0, How::Solid),
        None => {
            let p = s.any(&g.hay).or_else(|| s.any(&g.cots));
            p.is_some_and(|p| s.put(&p, "hay_pile", [mid + side * 1.45, 1.35], 0.0, 0.85, How::Solid) || s.put(&p, "hay_pile", [mid - side * 1.45, 1.35], 0.0, 0.75, How::Solid))
        }
    };
    s.ways();
    if let Some(p) = &g.bucket {
        let _ = [(w - 0.55, 0.55), (0.55, 0.55), (0.55, h - 0.55), (w - 0.55, h - 0.55)].into_iter().any(|(u, v)| s.put(p, "cell_bucket", [u, v], 40.0, 1.15, How::Small));
    }
    if let Some(p) = &g.wall_irons {
        for t in [h * 0.35, h * 0.7] {
            s.hug(p, "wall_irons", if side > 0.0 { 3 } else { 1 }, t, 1.1, How::Solid);
        }
    }
    if loot > 0 && gone && let Some(p) = s.any(&g.coins) {
        s.put(&p, "coins", [mid + side * 1.7, 2.2], 0.0, 0.4, How::Small);
    }
    // Ни колец, ни соломы в наборе — колодки.
    ring || lain || s.put(&g.stocks, "stocks", [mid, 1.5], 0.0, 1.1, How::Solid)
}

// ----- кто держит -----

/// Стол, табуреты по длинным сторонам и то, что на столе. `false` — стол не встал или к нему
/// не сесть.
fn table(s: &mut Stage, uv: [f32; 2], turn: f32, long: bool) -> bool {
    let g = s.g;
    let to = s.mark();
    let p = if long { &g.long } else { &g.short };
    let k = plank(p);
    if !s.put(p, "table", uv, turn, k, How::Solid) {
        return false;
    }
    let [hw, hh] = half(p, "table", k);
    let (sn, cs) = turn.to_radians().sin_cos();
    let spot = |x: f32, y: f32| [uv[0] + x * cs - y * sn, uv[1] + x * sn + y * cs];
    let per = if hw > 1.2 { 2 } else { 1 };
    let seat = half(&g.stool, "stool", 1.25)[1] + 0.06;
    let mut seated = 0;
    for side in [-1.0, 1.0] {
        for j in 0..per {
            let x = if per == 1 { 0.25 * side } else { (j as f32 - 0.5) * hw * 1.05 };
            // Чьё-то место пустует: он на обходе.
            if s.rng.chance(0.12) || !s.put(&g.stool, "stool", spot(x, side * (hh + seat)), 0.0, 1.25, How::Solid) {
                continue;
            }
            seated += 1;
            if let Some(m) = s.any(&g.mugs) {
                s.put(&m, "mug", spot(x + 0.22, side * hh * 0.62), 0.0, MUG, How::Top);
            }
        }
    }
    if seated < per {
        s.undo(to);
        return false;
    }
    if let Some(c) = s.any(&g.cards) {
        s.put(&c, "cards", spot(0.0, 0.0), turn, CARDS, How::Top);
    }
    if let Some(c) = &g.keys {
        s.put(c, "key_ring", spot(hw - 0.3, 0.0), 25.0, 1.3, How::Top);
    }
    let at = spot(0.3 - hw, 0.0);
    candle(s, at[0], at[1], How::Top);
    true
}

/// Койка изголовьем к стене `side`, поверх — одеяло.
fn bed(s: &mut Stage, side: i32, t: f32) -> bool {
    let g = s.g;
    let k = if g.bunk.own { 1.0 } else { 1.15 };
    if !s.hug(&g.bunk, "bed", side, t, k, How::Solid) {
        return false;
    }
    if let Some(b) = s.any(&g.blankets)
        && let Some((pos, rot)) = s.m.props.last().map(|p| (p.pos, p.rot))
    {
        drop_pick(s.m, &b, pos, rot, k);
    }
    true
}

/// Караульная: стол с табуретами, стойки оружия, койка и бочка с водой.
fn guard(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let spots = [[0.5, 0.52], [0.5, 0.64], [0.5, 0.4], [0.34, 0.52], [0.66, 0.52]];
    // Сперва — где мимо стола проходят от двери к двери, потом — хоть как-то.
    let seat = |s: &mut Stage, open: bool| {
        [(true, 0.0), (true, 90.0), (false, 0.0), (false, 90.0)].into_iter().flat_map(|(long, turn)| spots.map(|q| (long, turn, q))).any(|(long, turn, q)| {
            let to = s.mark();
            table(s, [w * q[0], h * q[1]], turn, long) && (!open || s.ways_past(to))
        })
    };
    let ok = seat(s, true) || {
        let ok = seat(s, false);
        s.ways();
        ok
    };
    armory(s);
    let first = if s.rng.chance(0.5) { 0.8 } else { w - 0.8 };
    let _ = bed(s, 0, first) || bed(s, 0, w - first) || bed(s, 2, first) || bed(s, 2, w - first);
    stash(s, &g.water, "water_barrel", 1.1);
    torches(s, &[0], 2);
    ok
}

/// Стойка оружия спиной к стене.
fn arms(s: &mut Stage, side: i32, t: f32) -> bool {
    let g = s.g;
    let Some(p) = s.any(&g.weapons) else { return false };
    let to = s.mark();
    if s.hug(&p, "weapon_rack", side, t, rack(&p), How::Solid) && (s.c.shape == Shape::Rect || flush(s, side)) {
        return true;
    }
    s.undo(to);
    // У скошенной и круглой стены — лицом к середине.
    let turns = if s.c.shape == Shape::Round { &[0.0, 28.0, -28.0][..] } else { &[] };
    turns.iter().any(|d| s.rim(&p, "weapon_rack", side as f32 * 90.0 + d, 0.0, rack(&p), How::Solid).is_some())
}

/// Масштаб стойки: у FA она узкая полоса, встроенная — в рост.
fn rack(p: &Pick) -> f32 {
    if p.own { 1.3 } else { 1.0 }
}

/// Стойки караула: пара у дальней стены, нет места — у боковой.
fn armory(s: &mut Stage) {
    let (mid, h) = (s.along() / 2.0, s.deep() / 2.0);
    let a = arms(s, 0, mid - 1.0);
    let b = arms(s, 0, mid + 1.0);
    if !a && !b {
        let _ = arms(s, 1, h) || arms(s, 3, h) || arms(s, 2, mid);
    }
}

/// Казарма: койки рядами изголовьем к стене, в середине длинного ряда — жаровня.
fn barracks(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    s.ways();
    let mut n = 0;
    for side in [0, 2, 1, 3] {
        // Торцы — если у длинных стен места не нашлось.
        if side % 2 == 1 && n >= 3 {
            break;
        }
        let len = reach(s, side).0 as f32;
        let count = ((len - 0.4) / 1.5).floor() as i32;
        for k in 0..count {
            let t = len / 2.0 + (k as f32 - (count - 1) as f32 / 2.0) * 1.5;
            if count >= 5 && k == count / 2 && side == 0 {
                s.hug(&g.brazier, "brazier", side, t, 0.95, How::Solid);
            } else {
                n += i32::from(bed(s, side, t));
            }
        }
    }
    for side in [1, 3] {
        arms(s, side, h / 2.0);
    }
    if half(&g.bench, "bench", 1.3)[1] * 2.0 + 4.6 <= h {
        s.put(&g.bench, "bench", [w / 2.0, h / 2.0], 0.0, 1.3, How::Solid);
    }
    torches(s, &[0], 2);
    n >= 3
}

/// Стол надзирателя: за ним стул спиной к дальней стене, на нём бумаги и свеча.
fn desk(s: &mut Stage, at: [f32; 2], long: bool) -> bool {
    let g = s.g;
    let to = s.mark();
    let p = if long { &g.long } else { &g.short };
    let k = plank(p);
    let [hw, hh] = half(p, "table", k);
    let seat = half(&g.chair, "chair", 1.3)[1] + 0.05;
    if !s.put(p, "table", at, 0.0, k, How::Solid) || !s.put(&g.chair, "chair", [at[0], at[1] - hh - seat], 0.0, 1.3, How::Solid) {
        s.undo(to);
        return false;
    }
    if let Some(b) = &g.papers {
        s.put(b, "desk_papers", [at[0] - 0.15, at[1]], 180.0, 0.95, How::Top);
    }
    candle(s, at[0] + hw - 0.25, at[1], How::Top);
    true
}

/// Комната надзирателя: стол на ковре лицом ко входу, свитки, койка и сундук.
fn warden(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let spots = [[0.5, 0.45], [0.5, 0.36], [0.5, 0.58], [0.36, 0.42], [0.64, 0.42]];
    let before = s.solids.len();
    let at = [true, false].into_iter().flat_map(|long| spots.map(|q| (long, [w * q[0], (h * q[1]).max(1.7)]))).find(|&(long, at)| {
        let to = s.mark();
        desk(s, at, long) && s.ways_past(to)
    }).map(|q| q.1);
    // Стол и кресло: между ними и вещью у стены проходит фишка.
    let middle: Vec<[f32; 4]> = if at.is_some() { s.solids[before..].to_vec() } else { Vec::new() };
    let clear = |s: &mut Stage, to: [usize; 3], ok: bool| {
        let ok = ok && middle.iter().all(|b| apart(s, *b, 1.15));
        if !ok {
            s.undo(to);
        }
        ok
    };
    if let Some(at) = at {
        // Ковёр под столом и стулом — сколько помещается.
        let most = if g.rug.own { 1.15 } else { FURNITURE };
        let _ = [1.0, 0.88, 0.76].into_iter().any(|k| s.put(&g.rug, "rug", [at[0], at[1] - 0.2], 0.0, most * k, How::Top));
    }
    s.ways();
    // В проходной стол посередине не встал — у стены.
    let seated = at.is_some() || [0, 1, 3, 2].into_iter().any(|side| [0.5, 0.3, 0.7].into_iter().any(|k| post(s, side, reach(s, side).0 as f32 * k)));
    let first = if s.rng.chance(0.5) { 0.8 } else { w - 0.8 };
    let slept = bed(s, 0, first) || bed(s, 0, w - first) || bed(s, 2, first) || bed(s, 2, w - first);
    chest(s, false, 1.2);
    if let Some(p) = g.scrolls.as_ref().or(g.goods.first()) {
        let to = s.mark();
        let _ = [0.0, -0.8, 0.8, -1.8, 1.8, -2.6, 2.6].into_iter().any(|d| {
            let ok = s.hug(p, "shelf_scrolls", 0, w / 2.0 + d, 1.0, How::Solid);
            clear(s, to, ok)
        }) || {
            let ok = stash(s, p, "shelf_scrolls", 1.0);
            clear(s, to, ok)
        };
    }
    if w * h >= 48.0 {
        // Напротив стола, а в зале поуже — в стороне от него.
        let along = [0.5, 0.75, 0.25, 0.85, 0.15];
        if let Some(p) = s.any(&g.goods) {
            let to = s.mark();
            let _ = along.into_iter().flat_map(|k| [(1, k), (3, k)]).any(|(side, k)| {
                let ok = s.hug(&p, "shelf_goods", side, h * k, if p.own { 1.2 } else { 0.8 }, How::Solid);
                clear(s, to, ok)
            });
        }
        let to = s.mark();
        let _ = along.into_iter().flat_map(|k| [(3, k), (1, k)]).any(|(side, k)| {
            let ok = arms(s, side, h * k);
            clear(s, to, ok)
        });
    }
    torches(s, &[0], 2);
    seated && slept
}

/// Допросная: дыба или кресло над стоком, жаровня с клещами, железная дева, писарь у стены.
fn torture(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let turn = if s.rng.chance(0.5) { 0.0 } else { 90.0 };
    let seat = s.rng.chance(0.4);
    let off = if s.rng.chance(0.5) { 1.0 } else { -1.0 };
    if let Some(p) = &g.drain {
        let d = if seat { [0.0, 0.75] } else if turn == 0.0 { [off * 0.95, 0.0] } else { [0.0, off * 0.95] };
        s.put(p, "floor_drain", [mid[0] + d[0], mid[1] + d[1]], 0.0, 0.8, How::Small);
    }
    let ok = match (&g.seat, &g.rack) {
        (Some(p), _) if seat => s.put(p, "torture_chair", mid, 0.0, 1.3, How::Solid),
        (_, Some(p)) => s.put(p, "torture_table", mid, turn, 1.1, How::Solid),
        _ => s.put(&g.stocks, "stocks", mid, 0.0, 1.2, How::Solid),
    };
    // Жаровня с клещами — под рукой.
    let hot = [[-off * 1.9, 0.0], [off * 1.9, 0.0], [0.0, -1.9], [0.0, 1.9]].into_iter().map(|d| [mid[0] + d[0], mid[1] + d[1]]).find(|q| {
        let at = s.at(q[0], q[1]);
        let near = s.m.props.iter().any(|p| p.asset == g.brazier.key && (p.pos[0] - at[0]).hypot(p.pos[1] - at[1]) < 2.4);
        !near && s.put(&g.brazier, "brazier", *q, 0.0, 1.05, How::Solid)
    });
    if let Some(q) = hot {
        if let Some(p) = &g.tongs {
            s.put(p, "tongs", [q[0] + 0.3, q[1] + 0.1], 70.0, 1.3, How::Top);
        }
        if let Some(p) = &g.coal {
            let _ = [[0.0, 0.75], [0.0, -0.75], [-0.75, 0.0]].into_iter().any(|d| s.put(p, "coal_bucket", [q[0] + d[0], q[1] + d[1]], 20.0, 1.1, How::Solid));
        }
    }
    s.ways();
    let big: Vec<(&Pick, &str)> = [(&g.maiden, "iron_maiden"), (&g.wheel, "breaking_wheel")].into_iter().filter_map(|(p, slot)| p.as_ref().map(|p| (p, slot))).collect();
    for (k, (p, slot)) in big.into_iter().enumerate() {
        let t = if (k == 0) == (off > 0.0) { w * 0.28 } else { w * 0.72 };
        let _ = s.hug(p, slot, 0, t, 1.1, How::Solid) || stash(s, p, slot, 1.1);
    }
    if let Some(p) = &g.wall_irons {
        for (side, t) in [(1, h * 0.35), (3, h * 0.35), (1, h * 0.65), (3, h * 0.65), (0, w / 2.0)] {
            s.hug(p, "wall_irons", side, t, 1.15, How::Solid);
        }
    }
    // Писарь: всё сказанное записывают.
    let k = plank(&g.short);
    let v = half(&g.short, "table", k)[1];
    for (side, t) in [(2, 1.4), (2, w - 1.4), (1, h - 1.4), (3, h - 1.4)] {
        let to = s.mark();
        let seat = on(s, side, t, WALL_GAP + v * 2.0 + 0.38);
        if s.hug(&g.short, "table", side, t, k, How::Solid) && flush(s, side) && s.put(&g.stool, "stool", seat, 0.0, 1.25, How::Solid) {
            let uv = on(s, side, t, WALL_GAP + v);
            if let Some(p) = &g.papers {
                s.put(p, "desk_papers", uv, side as f32 * 90.0 + 180.0, 0.7, How::Top);
            }
            break;
        }
        s.undo(to);
    }
    torches(s, &[0], 2);
    ok
}

/// Полки вдоль дальней стены, в круглой комнате — по дуге; сколько встало.
fn shelves(s: &mut Stage, skip: f32) -> i32 {
    let g = s.g;
    let w = s.along();
    let mut n = 0;
    if s.c.shape != Shape::Rect {
        for deg in [-50.0, 50.0] {
            if let Some(p) = s.any(&g.goods) {
                n += i32::from(s.rim(&p, "shelf_goods", deg, 0.0, if p.own { 1.2 } else { 0.8 }, How::Solid).is_some());
            }
        }
        return n;
    }
    let count = ((w - 0.6) / 1.95).floor().max(1.0);
    for k in 0..count as i32 {
        let t = w / 2.0 + (k as f32 - (count - 1.0) / 2.0) * 1.95;
        if (t - w / 2.0).abs() >= skip && let Some(p) = s.any(&g.goods) {
            n += i32::from(s.hug(&p, "shelf_goods", 0, t, if p.own { 1.2 } else { 0.8 }, How::Solid));
        }
    }
    n
}

/// Кладовая: полки, бочки кучкой в углу, мешки и ящики.
fn store(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    s.ways();
    let mut n = shelves(s, 0.0);
    let side = if s.rng.chance(0.5) { 1 } else { 3 };
    for (k, p) in [&g.barrel, &g.barrel, &g.water].into_iter().enumerate() {
        n += i32::from(s.hug(p, "barrel", side, h - 0.75 - k as f32 * 0.95, 1.1, How::Solid));
    }
    for k in 0..3 {
        if let Some(p) = s.any(&g.sacks) {
            n += i32::from(s.hug(&p, "sacks", 4 - side, h - 0.75 - k as f32 * 0.85, 1.1, How::Solid));
        }
    }
    for t in [0.75, w - 0.75, 1.8, w - 1.8] {
        if let Some(p) = s.any(&g.crates) {
            n += i32::from(s.hug(&p, "crate", 2, t, 1.1, How::Solid));
        }
    }
    torches(s, &[0], 1);
    n >= 3
}

/// Изъятое: сундук между полками, чужое оружие и ящики.
fn seized(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let ok = s.hug(&g.chest, "chest", 0, w / 2.0, FURNITURE, How::Solid);
    for (du, dv) in [(-1.0, 0.75), (0.95, 0.85)] {
        if let Some(p) = s.any(&g.coins) {
            s.put(&p, "coins", [w / 2.0 + du, 0.3 + dv], 0.0, 0.8, How::Small);
        }
    }
    s.ways();
    shelves(s, 1.2);
    for side in [1, 3] {
        if s.c.shape != Shape::Rect {
            if let Some(p) = s.any(&g.weapons) {
                let _ = [95.0, 115.0].into_iter().any(|deg| s.rim(&p, "weapon_rack", if side == 1 { deg } else { 360.0 - deg }, 0.0, rack(&p), How::Solid).is_some());
            }
            continue;
        }
        let _ = [h * 0.4, h * 0.65, h * 0.25].into_iter().any(|t| arms(s, side, t));
    }
    for (side, t) in [(2, 0.75), (2, w - 0.75), (2, 1.85), (2, w - 1.85)] {
        if let Some(p) = s.any(&g.crates) {
            s.hug(&p, "crate", side, t, 1.1, How::Solid);
        }
    }
    torches(s, &[0], 2);
    ok
}

/// Вход: жаровни у ворот, стол, где записывают привезённых, скамья ждущих, стойка оружия.
fn entrance(s: &mut Stage, gate: Segment) -> bool {
    let g = s.g;
    let lit = [1.75, 2.1, 1.5].into_iter().any(|off| s.flank_door(gate, &g.brazier, "brazier", off, 0.95));
    s.ways();
    let first = if s.rng.chance(0.5) { 1 } else { 3 };
    let desk = [first, 4 - first, 0].into_iter().find(|&side| {
        let len = reach(s, side).0 as f32;
        [0.5, 0.35, 0.65].into_iter().any(|k| post(s, side, len * k))
    });
    for side in [4 - first, first, 0, 2] {
        let len = reach(s, side).0 as f32;
        if Some(side) != desk && [0.5, 0.3, 0.7].into_iter().any(|k| s.hug(&g.bench, "bench", side, len * k, 1.3, How::Solid)) {
            break;
        }
    }
    if let Some(p) = s.any(&g.weapons) {
        stash(s, &p, "weapon_rack", rack(&p));
    }
    if !lit {
        s.missed += 0.5;
    }
    torches(s, &[], 2);
    desk.is_some()
}

// ----- яма -----

/// Провал под решёткой поперечником `5,9·k`: борт, тьма, решётка кольцом и ворот с цепью.
fn shaft(s: &mut Stage, mid: [f32; 2], k: f32) -> bool {
    let g = s.g;
    if !s.put(&g.pit, "pit_shade", mid, 0.0, 2.0 * k, How::Solid) {
        return false;
    }
    if let Some(p) = &g.grate {
        s.put(p, "pit_grate", mid, 0.0, k, How::Top);
    }
    if let Some(p) = &g.winch {
        let turn = s.rng.int(0, 1) as f32 * 90.0;
        s.put(p, "pit_winch", mid, turn, k.max(0.75), How::Top);
    }
    true
}

/// Где и какой величины бывает провал, от лучшего к худшему: посередине с обходом кругом, а в
/// узком зале — в глубине, с краю от дверей.
fn pits(s: &Stage, stairs: bool) -> Vec<([f32; 2], f32)> {
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let mut tries: Vec<([f32; 2], f32)> = Vec::new();
    let k = ((w.min(h) - if stairs { 5.2 } else { 3.8 }) / 5.9).min(1.25);
    // В круглом и гранёном зале клетки у стены срезаны: обход шире — провал поменьше. В прямом
    // он мельчает, только если иначе к казне не подойти.
    let steps: &[f32] = if s.c.shape == Shape::Rect { &[0.0, 0.8] } else { &[0.0, 1.2, 2.4] };
    tries.extend(steps.iter().map(|d| (mid, k - d / 5.9)).filter(|t| t.1 >= 0.5));
    for free in [2.6, 3.4] {
        let k = ((w.min(h) - free) / 5.9).min(1.0);
        // Сколько провал может отступить от середины вдоль длинной стороны.
        let far = (w.max(h) - 5.9 * k) / 2.0 - 1.2;
        for off in [far, -far, far * 0.6, -far * 0.6] {
            if k >= 0.42 && far > 0.0 {
                tries.push((if w > h { [mid[0] + off, mid[1]] } else { [mid[0], mid[1] + off] }, k));
            }
        }
    }
    tries
}

/// Провал с огнём на борту: середина и радиус на карте, рамки жаровен.
struct Pit {
    at: [f32; 2],
    r: f32,
    fires: Vec<[f32; 4]>,
}

impl Pit {
    /// Между вещью с рамкой `b` и провалом с его огнём проходит фишка.
    fn passes(&self, b: &[f32; 4]) -> bool {
        const ROOM: f32 = 0.85;
        let gap = |a: &[f32; 4], b: &[f32; 4]| (a[0] - b[2]).max(b[0] - a[2]).max(0.0).hypot((a[1] - b[3]).max(b[1] - a[3]).max(0.0));
        let mid = [self.at[0], self.at[1], self.at[0], self.at[1]];
        gap(b, &mid) >= self.r + ROOM && self.fires.iter().all(|f| gap(b, f) >= ROOM)
    }

    /// Поставить вещь так, чтобы кругом ямы оставался проход.
    fn beside(&self, s: &mut Stage, f: impl FnOnce(&mut Stage) -> bool) -> bool {
        s.attempt(|s| {
            let from = s.solids.len();
            f(s) && s.solids[from..].iter().all(|b| self.passes(b))
        })
    }
}

/// Огонь у самого борта: не там, где он закрыл бы проход между ямой и поставленным с `from`.
fn fires(s: &mut Stage, pit: &mut Pit, mid: [f32; 2], k: f32, from: usize) {
    let g = s.g;
    let till = s.solids.len();
    for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        // Место провала и так занято: рамка у него — квадрат.
        let q = 2.95 * k * 0.71 + 0.42;
        s.attempt(|s| {
            let n = s.solids.len();
            s.perch(&g.brazier, "brazier", [mid[0] + a * q, mid[1] + b * q], if k < 0.7 { 0.85 } else { 1.05 }) && {
                pit.fires.extend_from_slice(&s.solids[n..]);
                let free = s.solids[from..till].iter().all(|b| pit.passes(b));
                if !free {
                    pit.fires.pop();
                }
                free
            }
        });
    }
}

/// Яма: провал, вокруг него огонь, у стен клетки, у дальней — казна.
fn climax(s: &mut Stage, kit: &Kit, stairs: bool) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let all = pits(s, stairs);
    let spots: Vec<(i32, f32)> = [(0, w / 2.0)].into_iter().chain(nooks(s)).collect();
    let mut pit = None;
    // Сперва — с огнём со всех сторон; тесно — огонь там, где его оставит казна.
    for (first, &(mid, k)) in [true, false].into_iter().flat_map(|f| all.iter().map(move |t| (f, t))) {
        let sp = s.sp.clone();
        let ok = s.attempt(|s| {
            if !shaft(s, mid, k) || !s.ways() {
                return false;
            }
            let mut it = Pit { at: s.at(mid[0], mid[1]), r: 2.95 * k, fires: Vec::new() };
            let from = s.solids.len();
            if first {
                fires(s, &mut it, mid, k, from);
            }
            // Лестница — раньше всего прочего: ей нужна стена и сход, казне хватит угла.
            let ok = (!stairs || it.beside(s, |s| exit(s, kit, true)))
                && spots.iter().any(|&(side, t)| it.beside(s, |s| hug_open(s, &g.chest, "chest", side, t, FURNITURE)));
            if ok && !first {
                fires(s, &mut it, mid, k, from);
            }
            pit = ok.then_some(it);
            ok
        });
        if ok {
            break;
        }
        s.sp = sp;
    }
    let Some(pit) = pit else { return false };
    for t in [w / 2.0 - 1.9, w / 2.0 + 1.9] {
        pit.beside(s, |s| arms(s, 0, t));
    }
    // Клетки — по углам, в прямоугольном зале ещё и вдоль боковых стен.
    let mut n = 0;
    for (u, v) in [(1.05, h - 1.05), (w - 1.05, h - 1.05), (1.05, 1.05), (w - 1.05, 1.05), (1.05, h / 2.0), (w - 1.05, h / 2.0)] {
        if n < 4 {
            n += i32::from(pit.beside(s, |s| cage(s, [u, v], 0, 0.0)));
        }
    }
    if let Some(p) = &g.wall_irons {
        for (side, t) in [(1, h * 0.35), (3, h * 0.35), (1, h * 0.65), (3, h * 0.65)] {
            pit.beside(s, |s| s.hug(p, "wall_irons", side, t, 1.15, How::Solid));
        }
    }
    true
}

/// Зал тесен и для малого провала: большая клетка вместо него.
fn crowded(s: &mut Stage, kit: &Kit, stairs: bool) -> bool {
    let g = s.g;
    let free = !stairs || descent(s, kit, true).is_some_and(|d| d.1);
    let mid = [s.along() / 2.0, s.deep() / 2.0];
    let main = [2, 1, 0].into_iter().any(|size| cage(s, mid, size, 0.0)) || s.put(&g.stocks, "stocks", mid, 0.0, 1.2, How::Solid);
    chest(s, false, FURNITURE);
    s.ways();
    torches(s, &[0], 2);
    free && main
}

/// Спуск в нижние камеры: лестница, по сторонам огонь, кандалы на стенах.
fn exit(s: &mut Stage, kit: &Kit, path: bool) -> bool {
    let Some((b, free)) = descent(s, kit, path) else { return false };
    let g = s.g;
    let (mx, my) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let tall = b[3] - b[1] > b[2] - b[0];
    let spots = if tall { [[b[0] - 0.75, my], [b[2] + 0.75, my]] } else { [[mx, b[1] - 0.75], [mx, b[3] + 0.75]] };
    for q in spots {
        let uv = s.uv(q);
        s.put(&g.brazier, "brazier", uv, 0.0, 0.95, How::Solid);
    }
    if path {
        return free;
    }
    // Пост у лестницы: тех, кого ведут вниз, записывают и здесь.
    let mut sides = [1, 3, 2, 0];
    if s.rng.chance(0.5) {
        sides.swap(0, 1);
    }
    let len = |s: &Stage, side: i32| reach(s, side).0 as f32;
    let wide = s.along().min(s.deep()) >= 6.0;
    let (w, h) = (s.along(), s.deep());
    let hall = w * h >= 64.0;
    let seated = hall && [[0.5, 0.5], [0.4, 0.5], [0.6, 0.5], [0.5, 0.65], [0.5, 0.35]].into_iter().any(|q| table(s, [w * q[0], h * q[1]], 0.0, true));
    // Посередине стены, а если там лестница — подальше от неё: мимо неё ходят.
    let along = |s: &Stage, side: i32| {
        let n = len(s, side);
        let gap = |t: f32| {
            let uv = on(s, side, t, 0.6);
            let q = s.at(uv[0], uv[1]);
            (b[0] - q[0]).max(q[0] - b[2]).max(0.0).hypot((b[1] - q[1]).max(q[1] - b[3]).max(0.0))
        };
        let mut at = [n * 0.5, n * 0.3, n * 0.7];
        if gap(at[0]) < 2.4 {
            at.sort_by(|a, b| gap(*b).total_cmp(&gap(*a)));
        }
        at
    };
    let desk = sides.into_iter().find(|&side| wide && !seated && along(s, side).into_iter().any(|t| post(s, side, t)));
    let _ = sides.into_iter().any(|side| {
        Some(side) != desk && along(s, side).into_iter().any(|t| {
            let to = s.mark();
            // Между стойкой и лестницей проходит фишка.
            if arms(s, side, t) && apart(s, b, 1.2) {
                return true;
            }
            s.undo(to);
            false
        })
    });
    if hall {
        // Большой зал у спуска — место для клеток: тех, кто ждёт своей очереди.
        let mut n = 0;
        for (u, v) in [(1.05, h - 1.05), (w - 1.05, h - 1.05), (1.05, 1.05), (w - 1.05, 1.05)] {
            if n < 2 {
                n += i32::from(cage(s, [u, v], 0, 0.0));
            }
        }
    }
    torches(s, &[], if hall { 3 } else { 2 });
    if let Some(p) = &g.wall_irons {
        for side in 0..4 {
            let len = reach(s, side).0 as f32;
            s.hug(p, "wall_irons", side, len * 0.25, 1.15, How::Solid);
            s.hug(p, "wall_irons", side, len * 0.75, 1.15, How::Solid);
        }
    }
    free
}

// ----- что случилось -----

/// Разгромленная караульная: столы и стулья опрокинуты, стойки пусты, на полу кровь.
fn riot(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let tilt = s.rng.int(1, 3) as f32 * 17.0;
    let over = |s: &mut Stage, uv: [f32; 2], turn: f32| match s.any(&g.fallen) {
        Some(p) => s.put(&p, "table_fallen", uv, turn, 1.25, How::Solid),
        None => s.put(&g.short, "table", uv, turn, plank(&g.short), How::Solid),
    };
    let ok = over(s, [w / 2.0 - 0.4, h / 2.0 + 0.2], tilt);
    over(s, [w * 0.72, h * 0.3], -tilt - 60.0);
    s.ways();
    let mut n = 0;
    for _ in 0..24 {
        if n >= 4 {
            break;
        }
        let uv = [0.8 + s.rng.random() as f32 * (w - 1.6), 0.8 + s.rng.random() as f32 * (h - 1.6)];
        let turn = s.rng.int(0, 23) as f32 * 15.0;
        n += i32::from(match s.any(&g.tumbled) {
            Some(p) => s.put(&p, "chair_fallen", uv, turn, 1.2, How::Solid),
            None => s.put(&g.stool, "stool", uv, turn, 1.25, How::Solid),
        });
    }
    for k in 0..6 {
        let p = match k {
            // Кровь — на полу: и под столом, и в проходе.
            0..=2 => s.any(&g.blood).map(|p| (p, "blood", 1.5 + k as f32 * 0.4, How::Top)),
            3 => g.shield.clone().map(|p| (p, "shield_broken", 1.0, How::Small)),
            4 => s.any(&g.cards).map(|p| (p, "cards", CARDS, How::Small)),
            _ => s.any(&g.mugs).map(|p| (p, "mug", MUG, How::Small)),
        };
        let Some((p, slot, scale, how)) = p else { continue };
        for _ in 0..8 {
            let uv = [0.9 + s.rng.random() as f32 * (w - 1.8), 0.9 + s.rng.random() as f32 * (h - 1.8)];
            let turn = s.rng.int(0, 11) as f32 * 30.0;
            if s.put(&p, slot, uv, turn, scale, how) {
                break;
            }
        }
    }
    let stripped = g.stripped.as_ref().unwrap_or(&g.weapons[0]);
    for t in [w * 0.3, w * 0.7] {
        s.hug(stripped, "weapon_rack", 0, t, rack(stripped), How::Solid);
    }
    if let Some(p) = s.any(&g.rubble) {
        stash(s, &p, "rubble", 0.9);
    }
    torches(s, &[0], 1);
    ok
}

/// Клетки подкопа от стены комнаты `i`: до чужого коридора или тупиком в скале. Комнат и
/// других ходов не задевает — между ними остаётся клетка камня.
fn tunnel(m: &Map, lay: &Layout, i: usize, rng: &mut Rng) -> Option<(Vec<(i32, i32)>, bool)> {
    let (w, h) = (m.width as i32, m.height as i32);
    let c = &lay.rooms[i];
    let mut owner: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    for (k, room) in lay.rooms.iter().enumerate() {
        for y in room.r.y..room.r.y + room.r.h {
            for x in room.r.x..room.r.x + room.r.w {
                if room.has(x, y) {
                    owner.insert((x, y), k);
                }
            }
        }
    }
    // Коридоры нумеруются после комнат; тайные и ворота — чужие, в них не копают.
    let base = lay.rooms.len();
    for (k, hall) in lay.halls.iter().enumerate() {
        owner.extend(hall.cells.iter().map(|&q| (q, base + k)));
    }
    owner.extend(lay.gate.1.iter().map(|&q| (q, usize::MAX)));
    let good = |k: usize| lay.halls.get(k.wrapping_sub(base)).is_some_and(|h| !h.secret && h.b < base && h.a != i && h.b != i);
    let around = |(x, y): (i32, i32)| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
    let sides = |(x, y): (i32, i32)| [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
    let rock = |q: (i32, i32)| q.0 >= 1 && q.1 >= 1 && q.0 < w - 1 && q.1 < h - 1 && !owner.contains_key(&q);
    // Двери комнаты: у них лаза нет.
    let doors: Vec<Segment> = lay.halls.iter().filter_map(|h| if h.a == i { Some(h.door_a) } else if h.b == i { Some(h.door_b) } else { None }).collect();
    let mut starts = Vec::new();
    for side in 0..4 {
        let len = if side % 2 == 0 { c.r.w } else { c.r.h };
        for t in 0..len {
            let (inner, outer) = match side {
                0 => ((c.r.x + t, c.r.y), (c.r.x + t, c.r.y - 1)),
                1 => ((c.r.x + c.r.w - 1, c.r.y + t), (c.r.x + c.r.w, c.r.y + t)),
                2 => ((c.r.x + t, c.r.y + c.r.h - 1), (c.r.x + t, c.r.y + c.r.h)),
                _ => ((c.r.x, c.r.y + t), (c.r.x - 1, c.r.y + t)),
            };
            let mid = [inner.0 as f32 + 0.5, inner.1 as f32 + 0.5];
            let near = |d: &Segment| away(mid, *d) < if side_of(c, *d) == side { 2.2 } else { 3.2 };
            if rock(outer) && around(outer).all(|q| owner.get(&q).is_none_or(|o| *o == i)) && !doors.iter().any(near) {
                starts.push((inner, outer));
            }
        }
    }
    let mut best: Option<(f32, Vec<(i32, i32)>, bool)> = None;
    for (inner, outer) in starts {
        let mut from = BTreeMap::from([(outer, inner)]);
        let mut todo = VecDeque::from([(outer, 1)]);
        while let Some((q, len)) = todo.pop_front() {
            let path = |from: &BTreeMap<(i32, i32), (i32, i32)>| {
                let mut v = vec![q];
                while v[v.len() - 1] != inner {
                    v.push(from[&v[v.len() - 1]]);
                }
                v.reverse();
                v
            };
            // Кого касается клетка: свою комнату — только первая.
            let touch: Vec<usize> = around(q).filter_map(|n| owner.get(&n).copied()).filter(|o| len > 1 || *o != i).collect();
            let end = sides(q).into_iter().find(|n| owner.get(n).is_some_and(|o| good(*o)));
            if let Some(end) = end.filter(|_| len >= 3 && touch.iter().all(|o| *o == touch[0])) {
                let mut v = path(&from);
                v.push(end);
                let score = 10.0 - (len as f32 - 7.0).abs() * 0.5 + rng.random() as f32 * 2.0;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, v, true));
                }
                continue;
            }
            if !touch.is_empty() {
                continue;
            }
            if len == 4 {
                let score = rng.random() as f32;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, path(&from), false));
                }
            }
            if len < 14 {
                for n in sides(q) {
                    if rock(n) && !from.contains_key(&n) && n != inner {
                        from.insert(n, q);
                        todo.push_back((n, len + 1));
                    }
                }
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// Подкоп на карте: земля, скальные стены, у дальнего конца — потайной выход в коридор или
/// тот, кто не докопал. Возвращает отрезок лаза на стене комнаты.
fn dig(m: &mut Map, g: &Gear, p: &Plan, lay: &Layout, i: usize) -> Option<Segment> {
    let mut rng = Rng::new(&format!("{}/prison/dig", p.seed));
    let (path, through) = tunnel(m, lay, i, &mut rng)?;
    let (mw, mh) = (m.rooms.w, m.rooms.h);
    let own = if through { &path[1..path.len() - 1] } else { &path[1..] };
    let dirt = mat(m, "dirt");
    let mid = |q: (i32, i32)| [q.0 as f32 + 0.5, q.1 as f32 + 0.5];
    // Узкий лаз с рваными краями; у концов — ровно в клетку, чтобы стык со стеной был чист.
    let mut spots: Vec<([f32; 2], f32)> = own.windows(2).flat_map(|q| [mid(q[0]), [(mid(q[0])[0] + mid(q[1])[0]) / 2.0, (mid(q[0])[1] + mid(q[1])[1]) / 2.0]]).map(|q| (q, 0.62 + rng.random() as f32 * 0.12)).collect();
    spots.extend(own.last().map(|&q| (mid(q), if through { 0.6 } else { 0.95 })));
    let mut weights = blobs(m, &spots, 1.0, 1.0);
    weights.extend(mask::cells(mw, mh, own[0], own[0]));
    if through {
        let q = own[own.len() - 1];
        weights.extend(mask::cells(mw, mh, q, q));
    }
    let stone: HashSet<(i32, i32)> = m.room_edges().iter().map(map::edge_key).collect();
    m.paint(Layer::Rooms, dirt, &weights);
    m.shade_fade(&weights);
    let edges = m.room_edges();
    m.sync_edge_looks(&edges);
    // Стены лаза — все новые, кроме грани у самой камеры: скала, а не кладка.
    let rough: Vec<Segment> = edges
        .iter()
        .filter(|(a, b)| {
            let q = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let tile = (q[0].floor() as i32, q[1].floor() as i32);
            let inside = |q: (i32, i32)| lay.rooms.iter().any(|c| c.has(q.0, q.1)) || lay.halls.iter().any(|h| h.cells.contains(&q));
            !stone.contains(&map::edge_key(&(*a, *b))) && !inside(tile) && ![(0.4, 0.0), (-0.4, 0.0), (0.0, 0.4), (0.0, -0.4)].iter().any(|d| inside(((q[0] + d.0).floor() as i32, (q[1] + d.1).floor() as i32)))
        })
        .copied()
        .collect();
    // Срез земли — вдвое тоньше, чем обрыв: лаз шириной в клетку, и она должна быть видна.
    let cave = WallStyle { width: 0.55, ..wall("wall_burrow") };
    m.set_edge_look(&rough, &cave);
    // Грань между двумя соседними клетками.
    let between = |a: (i32, i32), b: (i32, i32)| -> Segment {
        let (x, y) = (a.0.max(b.0) as f32, a.1.max(b.1) as f32);
        if a.0 != b.0 { ([x, y], [x, y + 1.0]) } else { ([x, y], [x + 1.0, y]) }
    };
    if through {
        let (a, b) = between(path[path.len() - 2], path[path.len() - 1]);
        m.portals.push(portal(a, b, PortalKind::Secret, false));
    } else {
        // Не докопал: лежит у забоя, кирка рядом.
        let (end, prev) = (mid(own[own.len() - 1]), mid(own[own.len() - 2]));
        let along = (end[1] - prev[1]).atan2(end[0] - prev[0]).to_degrees();
        if let Some(b) = g.dead.first().or(g.bones.first()) {
            drop_pick(m, b, [end[0] - 0.1, end[1]], (along + 90.0).rem_euclid(360.0), 0.9);
        }
        if let Some(q) = &g.pickaxe {
            drop_pick(m, q, [end[0] + 0.25, end[1] + 0.25], 40.0, 0.8);
        }
    }
    Some(between(path[0], path[1]))
}

// ----- вид -----

pub(super) struct Prison;

impl Theme for Prison {
    type Gear = Gear;
    const KEY: &'static str = "prison";
    const ROLES: &'static [Row] = ROLES;
    const TALES: &'static [Row] = TALES;
    const NAMES: [&'static str; 4] = ["Вход", "Яма", "Изъятое", "Спуск"];
    const SPARE: Scene = Scene::Store;
    const HIDES: bool = false;
    const HOARD_FROM: usize = 6;

    fn gear(kit: &Kit, tone: &str, _rng: &mut Rng) -> Gear {
        Gear::new(kit, tone)
    }

    fn role(role: Role) -> Option<Scene> {
        match role {
            Role::Storage => Some(Scene::Store),
            Role::Barracks => Some(Scene::Barracks),
            _ => None,
        }
    }

    fn order(scenes: &[Scene], sites: &[Site]) -> f32 {
        order(scenes, sites)
    }

    fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
        passages(p, lay, sites, idea)
    }

    fn dig(m: &mut Map, g: &Gear, p: &Plan, lay: &Layout, idea: &mut Idea) -> Option<(usize, Segment)> {
        let i = idea.scenes.iter().position(|s| *s == Scene::Escape)?;
        let hole = if p.options.fill { dig(m, g, p, lay, i) } else { None };
        if hole.is_none() {
            // Копать некуда — обычные камеры.
            idea.scenes[i] = Scene::Cells;
        }
        hole.map(|h| (i, h))
    }

    /// У надзирателя — дощатый пол: он здесь живёт. Пол, названный планом, главнее.
    fn floors(m: &mut Map, p: &Plan, rooms: &[Chamber], scenes: &[Scene]) {
        if missing("wood_planks") || p.style.floor.is_some() {
            return;
        }
        for i in (0..rooms.len()).filter(|&i| scenes[i] == Scene::Warden && p.rooms.get(i).is_none_or(|s| s.floor.is_none())) {
            let key = asset_toned("wood_planks", "dark").key;
            if let Some(t) = m.material_index(Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: Live::Auto, rot: 0.0 }) {
                let (mw, mh) = (m.rooms.w, m.rooms.h);
                m.paint(Layer::Rooms, t, &shape_mask(&rooms[i], mw, mh));
            }
        }
    }

    fn gallery(_job: &Job) -> bool {
        false
    }

    fn sentries(s: &mut Stage, door: Segment) -> bool {
        let g = s.g;
        [(1.75, 0.95), (2.1, 0.95), (1.5, 0.9)].into_iter().any(|(off, scale)| s.flank_door(door, &g.brazier, "brazier", off, scale))
    }

    fn play(s: &mut Stage, job: &Job, kit: &Kit) {
        let ok = match job.scene {
            Scene::Entrance => {
                let gate = job.gate.or(job.doors.first().copied());
                gate.is_some_and(|d| entrance(s, d))
            }
            Scene::Climax => {
                if climax(s, kit, job.stairs) {
                    true
                } else {
                    s.anew();
                    s.missed += 1.0;
                    crowded(s, kit, job.stairs)
                }
            }
            Scene::Treasure => seized(s),
            Scene::Exit => exit(s, kit, false),
            Scene::Cells | Scene::Escape => cells(s, job.hole, job.loot),
            Scene::Pen => pen(s),
            Scene::Hole => hole(s, job.loot),
            Scene::Guard => guard(s),
            Scene::Riot => riot(s),
            Scene::Torture => torture(s),
            Scene::Warden => warden(s),
            Scene::Barracks => barracks(s),
            Scene::Store => store(s),
            // Роль плана и сцены других видов.
            _ => true,
        };
        if !ok {
            s.missed += 3.0;
        }
        if job.loot >= 2 && !s.chest {
            chest(s, false, 1.15);
        }
    }

    fn litter(s: &mut Stage, side: i32, t: f32) -> bool {
        let g = s.g;
        match s.rng.int(0, 5) {
            0 | 1 => s.any(&g.rubble).is_some_and(|p| s.hug(&p, "rubble", side, t, 0.8, How::Solid)),
            2 => g.bucket.as_ref().is_some_and(|p| s.hug(p, "cell_bucket", side, t, 1.15, How::Solid)),
            3 => s.any(&g.hay).is_some_and(|p| s.hug(&p, "hay_pile", side, t, 0.55, How::Solid)),
            4 => s.hug(&g.barrel, "barrel", side, t, 1.1, How::Solid),
            _ => s.any(&g.crates).is_some_and(|p| s.hug(&p, "crate", side, t, 1.05, How::Solid)),
        }
    }

    fn webs(scene: Scene) -> i32 {
        match scene {
            Scene::Guard | Scene::Warden | Scene::Barracks | Scene::Riot | Scene::Plan(_) => 0,
            Scene::Hole => 2,
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Kind, Options};
    use crate::plan::{DungeonKind, RoomSpec};

    fn plan(seed: &str, rooms: u32) -> Plan {
        let o = Options { kind: Kind::Dungeon, seed: seed.into(), rooms, dungeon: DungeonKind::Prison, ..Options::default() };
        Plan::random(&o, [50, 40])
    }

    fn built(p: &Plan) -> Map {
        let mut m = Map::new(50, 40);
        crate::procgen::build(&mut m, p, 0, Palette::builtin()).unwrap();
        m
    }

    fn rooms_of(p: &Plan) -> Layout {
        let [lo, hi] = p.options.room_size.map(|v| v as i32);
        grow(50, 40, p.rooms.len(), lo, hi, p.options.loops, &mut Rng::new(&format!("{}/dungeon", p.seed)))
    }

    fn named(m: &Map, name: &str) -> usize {
        m.labels.iter().filter(|l| l.text.ends_with(&format!(". {name}"))).count()
    }

    fn remarks(m: &Map) -> Vec<String> {
        let edges: Vec<_> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
        audit(m, &edges).into_iter().map(|i| i.text).collect()
    }

    fn within(c: &Chamber, q: [f32; 2]) -> bool {
        let r = c.r;
        q[0] > r.x as f32 && q[1] > r.y as f32 && q[0] < (r.x + r.w) as f32 && q[1] < (r.y + r.h) as f32
    }

    #[test]
    fn prisons_repeat_by_seed_and_pass_the_map_check() {
        let mut seen: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut issues = Vec::new();
        for k in 0..40 {
            let p = plan(&format!("темница {k}"), 8 + k % 8);
            let m = built(&p);
            if k % 8 == 0 {
                assert_eq!(m.to_json(), built(&p).to_json(), "темница {k} не повторилась");
            }
            for r in ROLES.iter().chain(TALES) {
                *seen.entry(r.name).or_default() += named(&m, r.name);
            }
            let tales: usize = TALES.iter().map(|r| named(&m, r.name)).sum();
            assert!(tales <= 1, "темница {k}: событий {tales}");
            assert_eq!(named(&m, "Яма"), 1, "темница {k}");
            assert_eq!(m.props.iter().filter(|q| q.asset.ends_with(":stairs")).count(), 1, "темница {k}: спуск один");
            issues.extend(remarks(&m).into_iter().map(|t| format!("темница {k}: {t}")));
        }
        println!("{seen:?}");
        assert!(issues.is_empty(), "{issues:#?}");
        assert!(seen.values().all(|&n| n > 0), "сцена не встречается: {seen:?}");
    }

    #[test]
    fn every_prison_has_cells_with_barred_doors() {
        let mut round = 0;
        for k in 0..30 {
            let p = plan(&format!("решётка {k}"), 8 + k % 6);
            let m = built(&p);
            let lay = rooms_of(&p);
            let jails: Vec<&Chamber> = lay.rooms.iter().filter(|c| m.labels.iter().any(|l| within(c, l.pos) && ["Камеры", "Камеры с подкопом", "Общая камера"].iter().any(|n| l.text.ends_with(n)))).collect();
            assert!(!jails.is_empty(), "решётка {k}: камер нет");
            // Клетки среди встроенных картинок нет: в круглом зале она из тех же прутьев.
            for c in jails {
                let r = c.r;
                round += i32::from(c.shape == Shape::Round);
                let inside = |w: &&Wall| w.points.iter().all(|q| q[0] >= r.x as f32 && q[1] >= r.y as f32 && q[0] <= (r.x + r.w) as f32 && q[1] <= (r.y + r.h) as f32);
                assert!(m.walls.iter().filter(inside).any(|w| m.wall_look(w).is_bars()), "решётка {k}: камеры без решётки");
                let gates = m.portals.iter().filter(|q| q.kind == PortalKind::Door && within(c, [(q.a[0] + q.b[0]) / 2.0, (q.a[1] + q.b[1]) / 2.0])).count();
                assert!(gates > 0, "решётка {k}: в камеру не войти");
            }
        }
        assert!(round > 0, "ни одной круглой камеры не встретилось");
    }

    #[test]
    fn a_square_picture_of_bars_does_not_make_a_wall_four_cells_thick() {
        use crate::library::{Asset, Kind as Sort};
        for (name, size, width) in [("Решётка.webp", [1024, 1024], 0.35), ("Cell_Bars.webp", [1024, 72], 72.0 / 256.0), ("Cell_Bars.webp", [1024, 20], 0.25)] {
            let own = Asset::new(format!("D:/мои/walls/{name}"), &format!("walls/{name}"), Sort::Wall);
            let mut p = plan("своя решётка", 8);
            p.assets = crate::plan::Assets::Library;
            let mut m = Map::new(50, 40);
            let pal = Palette::from_sorted(std::rc::Rc::new(crate::palette::Sorted::new(&[own])), Box::new(move |_| Some(size)));
            crate::procgen::build(&mut m, &p, 0, pal).unwrap();
            let got: Vec<f32> = m.walls.iter().map(|w| m.wall_look(w)).filter(|l| l.is_bars()).map(|l| l.width).collect();
            assert!(!got.is_empty() && got.iter().all(|w| (w - width).abs() < 1e-4), "{name} {size:?}: {got:?}");
        }
    }

    #[test]
    fn small_prisons_hold_someone_too() {
        let (mut all, mut empty) = (0, Vec::new());
        for k in 0..60 {
            let p = plan(&format!("мало комнат {k}"), 4 + k % 3);
            let m = built(&p);
            if rooms_of(&p).rooms.len() < 4 {
                continue;
            }
            all += 1;
            if ["Камеры", "Камеры с подкопом", "Общая камера", "Карцер"].iter().all(|n| named(&m, n) == 0) {
                empty.push(k);
            }
        }
        // Бывает, что свободная комната для камер мала.
        assert!(all > 40 && empty.len() * 10 <= all, "из {all} темниц без узников {empty:?}");
    }

    #[test]
    fn labels_do_not_lie_across_the_bars() {
        let mut crossed = Vec::new();
        for k in 0..40 {
            let m = built(&plan(&format!("подпись {k}"), 5 + k % 10));
            for l in &m.labels {
                let [w, h] = l.half_extent();
                let (a, b) = ([l.pos[0] - w, l.pos[1] - h], [l.pos[0] + w, l.pos[1] + h]);
                let over = |(p, q): Segment| p[0].min(q[0]) < b[0] && p[0].max(q[0]) > a[0] && p[1].min(q[1]) < b[1] && p[1].max(q[1]) > a[1];
                if m.walls.iter().flat_map(|w| w.segments()).any(over) {
                    crossed.push(format!("подпись {k}: {}", l.text));
                }
            }
        }
        assert!(crossed.is_empty(), "{crossed:#?}");
    }

    #[test]
    fn every_room_but_the_dark_hole_is_lit() {
        let (mut rooms, mut dark) = (0, Vec::new());
        for k in 0..40 {
            let p = plan(&format!("огонь {k}"), 8 + k % 8);
            let m = built(&p);
            for c in &rooms_of(&p).rooms {
                let Some(l) = m.labels.iter().find(|l| within(c, l.pos)) else { continue };
                if l.text.ends_with("Карцер") {
                    continue;
                }
                rooms += 1;
                if !m.props.iter().any(|q| q.asset.ends_with(":brazier") && within(c, q.pos)) {
                    dark.push(format!("огонь {k}: {}", l.text));
                }
            }
        }
        println!("комнат {rooms}, без огня {}: {dark:?}", dark.len());
        assert!(dark.len() * 25 <= rooms, "{dark:#?}");
    }

    #[test]
    fn a_planned_exit_is_the_only_way_down() {
        for seed in ["спуск", "лестница", "провал"] {
            let mut p = plan(seed, 8);
            p.rooms = (0..8).map(|i| RoomSpec::new(format!("r{i}"), if i == 4 { Role::Exit } else { Role::Auto })).collect();
            let stairs = built(&p).props.iter().filter(|q| q.asset.ends_with(":stairs")).count();
            assert_eq!(stairs, 1, "{seed}: спусков {stairs}");
        }
    }

    #[test]
    fn nothing_stands_at_the_foot_of_the_stairs() {
        for k in 0..60 {
            let p = plan(&format!("сход {k}"), 5 + k % 10);
            let m = built(&p);
            let st = m.props.iter().find(|q| q.asset.ends_with(":stairs")).expect("спуск");
            // Сход — у светлой ступени, она вверху картинки; середина ступеней — левее середины холста.
            let (sn, cs) = st.rot.to_radians().sin_cos();
            let (u, v) = (-0.36 * st.scale, -1.8 * st.scale);
            let foot = [st.pos[0] + u * cs - v * sn, st.pos[1] + u * sn + v * cs];
            assert!(m.rooms.get((foot[0] * mask::RES as f32) as isize, (foot[1] * mask::RES as f32) as isize) > 127, "сход {k}: {foot:?} в скале, лестница {:?} {}", st.pos, st.rot);
            let in_way: Vec<&str> = m.props.iter().filter(|q| !std::ptr::eq(*q, st) && !["bones", "rubble", "chains", "coins"].iter().any(|w| q.asset.contains(w)) && (q.pos[0] - foot[0]).hypot(q.pos[1] - foot[1]) < 0.7).map(|q| q.asset.as_str()).collect();
            assert!(in_way.is_empty(), "сход {k}: {in_way:?} у {foot:?}, лестница {:?} {}", st.pos, st.rot);
        }
    }

    #[test]
    fn abandoned_prisons_keep_their_doors_clear() {
        for k in 0..24 {
            let mut p = plan(&format!("запустение {k}"), 6 + k % 10);
            p.mood = Mood::Abandoned;
            let found = remarks(&built(&p));
            assert!(found.is_empty(), "запустение {k}: {found:#?}");
        }
    }

    #[test]
    fn tiny_prisons_fit_the_pit_and_the_stairs() {
        for k in 0..40 {
            for size in [[14, 12], [20, 20], [30, 20]] {
                let o = Options { kind: Kind::Dungeon, seed: format!("тесно {k}"), rooms: 2, dungeon: DungeonKind::Prison, ..Options::default() };
                let p = Plan::random(&o, size);
                let mut m = Map::new(size[0], size[1]);
                crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
                let found = remarks(&m);
                assert!(found.is_empty(), "тесно {k} {size:?}: {found:#?}");
            }
        }
    }

    #[test]
    fn the_way_out_leads_from_a_cell() {
        // Подкоп: земляной ход начинается в камере, и в стене над ним — дыра.
        let (mut dug, mut tried) = (0, 0);
        // «Ход 384»: у угла с лазом стоит страж главного зала, и ряд глубиной в три туда не лёг.
        for (k, p) in (0..60).map(|k| plan(&format!("подкоп {k}"), 12)).chain([plan("ход 384", 10)]).enumerate() {
            let m = built(&p);
            let Some(l) = m.labels.iter().find(|l| l.text.ends_with("Камеры с подкопом")) else { continue };
            tried += 1;
            let lay = rooms_of(&p);
            let c = lay.rooms.iter().find(|c| within(c, l.pos)).unwrap();
            let r = c.r;
            // Открытый отрезок в клетку на стене комнаты, где коридор не приходит.
            let doors: Vec<Segment> = lay.halls.iter().flat_map(|h| [h.door_a, h.door_b]).collect();
            let edges = m.room_edges();
            let on_rim = |a: [f32; 2], b: [f32; 2]| a[1] == b[1] && (a[1] == r.y as f32 || a[1] == (r.y + r.h) as f32) || a[0] == b[0] && (a[0] == r.x as f32 || a[0] == (r.x + r.w) as f32);
            let cut: Vec<Segment> = m.walls.iter().flat_map(|w| w.segments()).collect();
            let mut open = 0;
            for t in 0..2 * (r.w + r.h) {
                let (x, y) = (r.x as f32, r.y as f32);
                let (w, h) = (r.w as f32, r.h as f32);
                let t = t as f32;
                let (a, b) = if t < w { ([x + t, y], [x + t + 1.0, y]) } else if t < 2.0 * w { ([x + t - w, y + h], [x + t - w + 1.0, y + h]) } else if t < 2.0 * w + h { ([x, y + t - 2.0 * w], [x, y + t - 2.0 * w + 1.0]) } else { ([x + w, y + t - 2.0 * w - h], [x + w, y + t - 2.0 * w - h + 1.0]) };
                let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let walled = edges.iter().any(|(p, q)| map::segment_distance(mid, *p, *q) < 0.05);
                let door = doors.iter().any(|d| map::segment_distance(mid, d.0, d.1) < 0.05);
                if !on_rim(a, b) || walled || door {
                    continue;
                }
                open += 1;
                // Лаз выходит за решётку, а не посреди комнаты: с закрытыми дверями из камеры не выйти.
                let inner = [(0.0, 0.5), (0.0, -0.5), (0.5, 0.0), (-0.5, 0.0)].map(|d| [mid[0] + d.0, mid[1] + d.1]).into_iter().find(|q| within(c, *q) && q.iter().all(|v| v.fract() == 0.5)).unwrap();
                let (mut todo, mut seen) = (vec![(inner[0] as i32, inner[1] as i32)], Vec::new());
                while let Some((x, y)) = todo.pop() {
                    if !c.has(x, y) || seen.contains(&(x, y)) {
                        continue;
                    }
                    seen.push((x, y));
                    todo.extend([(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().filter(|d| {
                        let q = [x as f32 + 0.5 + d.0 as f32 * 0.5, y as f32 + 0.5 + d.1 as f32 * 0.5];
                        !cut.iter().any(|(a, b)| map::segment_distance(q, *a, *b) < 0.1)
                    }).map(|d| (x + d.0, y + d.1)));
                }
                assert!(seen.len() <= 9, "подкоп {k}: лаз выходит не в камеру, а в {} клеток", seen.len());
            }
            dug += usize::from(open == 1);
            assert_eq!(open, 1, "подкоп {k}: дыр в стене {open}");
        }
        println!("подкопов {dug} из {tried}");
        assert!(tried >= 6, "подкоп почти не встречается: {tried}");
    }

    #[test]
    fn a_named_room_keeps_its_name_and_role() {
        let mut p = plan("имя", 8);
        p.rooms = (0..8).map(|i| RoomSpec::new(format!("r{i}"), if i == 3 { Role::Barracks } else { Role::Auto })).collect();
        p.rooms[3].name = "Спальня стражи".into();
        let m = built(&p);
        assert_eq!(named(&m, "Спальня стражи"), 1);
        let c = &rooms_of(&p).rooms[3];
        let beds = m.props.iter().filter(|q| q.asset.contains("bed") && within(c, q.pos)).count();
        assert!(beds >= 1, "в казарме нет коек");
    }
}
