//! Храм: таблица комнат, проходы, вещи и сцены. Как из них собирается карта — `staging.rs`.
//!
//! Храм живёт службой, и комнаты идут по её ходу: вошёл — омыл руки, окунулся в купель,
//! помолился в приделе, дошёл до святилища. В стороне от этого пути — жильё жрецов: кельи,
//! трапезная, скрипторий, а у самого святилища — ризница. Реликвия — в тупике, порой за тайной
//! дверью. Камень один — песчаник, ткань одна — в цвет храма: ковёр, покров, знамя, одеяла.

use super::staging::*;
use super::*;
use crate::platform::{self, Platform};
use std::ops::Deref;

// ----- таблица -----

const ROLES: &[Row] = &[
    row(Scene::Chapel, "Молельня", 2.2, 2, [0, 1], |s| yes_if(s.rect && s.short >= 5 && s.long >= 6)),
    // Омовение — до святилища, а не после.
    row(Scene::Font, "Купель", 2.6, 1, [0, 1], |s| yes_if(s.short >= 6) * if s.rect { 1.0 } else { 2.0 } * if s.depth < 0.6 { 1.5 } else { 0.7 }),
    row(Scene::Scriptorium, "Скрипторий", 2.0, 1, [0, 1], |s| yes_if(s.rect && s.short >= 5 && s.area >= 36)),
    row(Scene::Refectory, "Трапезная", 1.8, 1, [0, 0], |s| yes_if(s.rect && s.short >= 5 && s.long >= 7)),
    row(Scene::Dormitory, "Кельи", 2.2, 2, [0, 1], |s| yes_if(s.rect && s.short >= 5 && s.long >= 6)),
    row(Scene::Vestry, "Ризница", 1.8, 1, [1, 2], |s| yes_if(s.rect && s.area <= 64)),
    row(Scene::Oracle, "Зал прорицаний", 1.6, 1, [1, 1], |s| yes_if(s.short >= 6) * if s.rect { 0.4 } else { 3.0 }),
    row(Scene::Niche, "Придел", 1.4, 3, [0, 1], |s| yes_if(s.area <= 64)),
    row(Scene::Store, "Кладовая", 0.9, 1, [0, 1], |s| yes_if(s.rect && s.area <= 48)),
];

/// Что случилось в храме: не больше одного на карту, и не в каждом.
const TALES: &[Row] = &[
    row(Scene::Rite, "Осквернённая молельня", 1.0, 1, [1, 2], |s| yes_if(s.short >= 6 && s.area >= 42 && s.depth >= 0.3)),
    row(Scene::Pilgrims, "Ночлег паломников", 1.0, 1, [0, 1], |s| yes_if(s.rect && s.short >= 6 && s.area >= 42 && s.depth < 0.7)),
    row(Scene::Theft, "Следы кражи", 1.0, 1, [1, 1], |s| yes_if(s.short >= if s.rect { 5 } else { 7 } && s.area >= 30 && s.depth >= 0.3)),
    row(Scene::Collapse, "Обвал", 1.0, 1, [0, 1], |s| yes_if(s.short >= 5 && s.area >= 30) * if s.ways == 1 { 2.0 } else { 1.0 }),
];

/// Порядок в доме: ризница — рядом со святилищем, трапезная — рядом с кельями и кладовой,
/// скрипторий — неподалёку от келий, жильё — не у самого входа.
fn order(scenes: &[Scene], sites: &[Site]) -> f32 {
    let beside = |a: Scene, b: Scene| (0..scenes.len()).any(|i| scenes[i] == a && sites[i].near.iter().any(|&j| scenes[j] == b));
    let mut x = 0.0;
    for (a, b, v) in [
        (Scene::Vestry, Scene::Climax, 2.0),
        (Scene::Dormitory, Scene::Refectory, 1.5),
        (Scene::Refectory, Scene::Store, 1.0),
        (Scene::Scriptorium, Scene::Dormitory, 0.7),
        (Scene::Font, Scene::Entrance, 1.0),
    ] {
        x += if beside(a, b) { v } else { 0.0 };
    }
    let homely = |s: Scene| matches!(s, Scene::Dormitory | Scene::Refectory | Scene::Vestry);
    x - 0.7 * (0..scenes.len()).filter(|&i| homely(scenes[i]) && sites[i].near.contains(&0)).count() as f32
}

// ----- проходы -----

/// Куда ходят все — открыто, к жрецам — деревянная дверь, в святилище — окованная, к реликвии —
/// железная или тайная, вниз — решётка.
fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
    let n = sites.len();
    let private = |i: usize| matches!(idea.scenes[i], Scene::Dormitory | Scene::Scriptorium | Scene::Vestry | Scene::Store | Scene::Refectory);
    lay.halls
        .iter()
        .enumerate()
        .map(|(k, h)| {
            let mut rng = Rng::new(&format!("{}/temple/hall/{k}", p.seed));
            if h.b >= n {
                return [Gate::Open, Gate::Open];
            }
            let child = lay.rooms[h.b].parent == Some(h.a);
            let to = |s: Scene| child && idea.scenes[h.b] == s;
            let vault = |i: usize| idea.hidden && idea.scenes[i] == Scene::Treasure;
            // Спрятанный реликварий закрыт со всех сторон.
            if vault(h.a) && !h.secret {
                return [Gate::Secret, Gate::Open];
            }
            if h.secret || vault(h.b) {
                return [Gate::Open, Gate::Secret];
            }
            if to(Scene::Climax) {
                return [Gate::Iron, Gate::Open];
            }
            if to(Scene::Exit) {
                return [Gate::Open, Gate::Grate];
            }
            if to(Scene::Treasure) {
                return [Gate::Open, Gate::Iron];
            }
            if private(h.b) && !rng.chance(0.12) {
                return [Gate::Open, Gate::Wood];
            }
            if private(h.a) && !rng.chance(0.12) {
                return [Gate::Wood, Gate::Open];
            }
            [Gate::Open, if rng.chance(0.25) { Gate::Wood } else { Gate::Open }]
        })
        .collect()
}

// ----- набор вещей -----

/// Цвета храма: слово в именах тканей, дорожек и ковриков, цвет самой дорожки.
const DYES: [(&str, &str, &str, [u8; 3]); 3] = [("red", "redgold", "red", [104, 24, 24]), ("blue", "bluesilver", "navy", [26, 38, 74]), ("purple", "purple", "purple", [70, 34, 92])];
/// Кайма дорожки.
const TRIM: [u8; 3] = [148, 112, 50];

pub(super) struct Gear {
    base: Base,
    /// Ковровая дорожка снизу вверх: кайма, цвет, узор.
    weave: Vec<Material>,
    altar: Pick,
    cloth: Option<Pick>,
    banner: Option<Pick>,
    pew: Pick,
    deity: Pick,
    wings: Option<Pick>,
    bowl: Pick,
    prayer: Pick,
    sage: Pick,
    guard: Pick,
    shards: Vec<Pick>,
    basin: Option<Pick>,
    seal: Pick,
    lamp: Pick,
    spirit: Pick,
    boulders: Vec<Pick>,
    heaps: Vec<Pick>,
    mat: Option<Pick>,
    round: Pick,
    rug: Pick,
    relic: Option<Pick>,
    hoard: Option<Pick>,
    urns: Vec<Pick>,
    book: Option<Pick>,
    seat: Pick,
    wardrobes: Vec<Pick>,
    dressers: Vec<Pick>,
    nightstand: Option<Pick>,
    bookcases: Vec<Pick>,
    shelves: Vec<Pick>,
    short: Pick,
    long: Pick,
    bench: Pick,
    bench_long: Pick,
    stool: Pick,
    chair: Pick,
    bed: Pick,
    blankets: Vec<Pick>,
    barrel: Pick,
    crates: Vec<Pick>,
    sacks: Vec<Pick>,
    papers: Vec<Pick>,
    circle: Option<Pick>,
    blood: Vec<Pick>,
    shield: Option<Pick>,
    fire: Pick,
}

impl Deref for Gear {
    type Target = Base;

    fn deref(&self) -> &Base {
        &self.base
    }
}

impl Gear {
    fn new(kit: &Kit, tone: &str, rng: &mut Rng) -> Self {
        // Без паков скатерть нарисована на самом алтаре и красная — тогда красное и остальное.
        let nth = rng.int(0, DYES.len() as i32 - 1) as usize;
        let (dye, woven, knelt, plain) = DYES[if missing("altar_runner") { 0 } else { nth }];
        let opt = |slot: &str| (!missing(slot)).then(|| asset_toned(slot, tone));
        let dyed = |slot: &str| (!missing(slot)).then(|| asset_toned(slot, dye));
        let several = |n: usize, next: &dyn Fn() -> Option<Pick>| {
            let mut v: Vec<Pick> = Vec::new();
            for _ in 0..n {
                if let Some(p) = next().filter(|p| !v.contains(p)) {
                    v.push(p);
                }
            }
            v
        };
        let some = |slot: &str, n: usize| several(n, &|| opt(slot));
        let one = |slot: &str, spare: &str| opt(slot).unwrap_or_else(|| asset(spare));
        let many = |slot: &str, n: usize, spare: &str| {
            let v = some(slot, n);
            if v.is_empty() { vec![asset(spare)] } else { v }
        };
        let figure = |slot: &str| opt(slot).unwrap_or_else(|| kit.statue.clone());
        let flame = |color: &str| if missing("brazier_lit") { kit.brazier.clone() } else { asset_toned("brazier_lit", color) };
        let strip = |name: &str, paint: Paint| Material { name: name.into(), paint, vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() };
        // Узор ложится на цвет: у части текстур FA полотно просвечивает.
        let mut weave = vec![strip("Кайма ковра", Paint::Color(TRIM)), strip("Храмовый ковёр", Paint::Color(plain))];
        if !missing("temple_carpet") {
            let key = asset_toned("temple_carpet", woven).key;
            weave.push(strip(&library::label(&key), Paint::Texture(key)));
        }
        // Того же цвета кресла может не быть — тогда просто ореховое.
        let seat = dyed("throne_any").map(|p| if p.key.to_lowercase().contains(dye) { p } else { asset_toned("throne_any", "walnut") });
        Gear {
            base: Base {
                pillar: opt("temple_pillar").unwrap_or_else(|| kit.pillar.clone()),
                broken: kit.broken.clone(),
                brazier: flame("orange"),
                candle: opt("candle"),
                bones: some("bones", 3),
                skull: opt("skull"),
                chest: asset_toned(or("treasure_chest", "chest"), "walnut"),
                chest_open: asset("chest_open"),
                coins: some("coins", 3),
                crates: many("crate_walnut", 3, "crate"),
                shelf: opt("shelf_walnut"),
                bedrolls: some("bedroll", 3),
                pickaxe: opt("pickaxe"),
                shovel: opt("shovel"),
                rubble: some(if missing("rubble_heap") { "rubble" } else { "rubble_heap" }, 6),
                doors: [asset("door_wood"), kit.door.clone(), if missing("portcullis") { Palette::builtin_pick("door_bars") } else { asset("portcullis") }],
            },
            weave,
            altar: kit.altar.clone(),
            cloth: dyed("altar_runner"),
            banner: dyed("banner_whole"),
            pew: asset_toned(or("pew", "bench"), "walnut"),
            deity: figure("deity"),
            wings: opt("deity_wings"),
            // Без паков статуя одна, и для пары у двери или у воды она не годится: там колонны.
            bowl: opt("statue_bowl").unwrap_or_else(|| kit.pillar.clone()),
            prayer: figure("statue_prayer"),
            sage: figure("statue_sage"),
            guard: opt("statue_guard").unwrap_or_else(|| kit.pillar.clone()),
            shards: some("statue_shard", 3),
            basin: opt("basin_full"),
            seal: one("floor_seal", "rug_round"),
            lamp: opt("brazier_small").unwrap_or_else(|| flame("orange")),
            spirit: flame(if dye == "red" { "orange" } else { dye }),
            boulders: some("rubble_big", 3),
            heaps: some("candle_heap", 3),
            mat: (!missing("prayer_rug")).then(|| asset_toned("prayer_rug", knelt)),
            round: dyed("rug_circle").unwrap_or_else(|| asset("rug_round")),
            rug: dyed("rug_hall").unwrap_or_else(|| asset("rug")),
            relic: opt("relic"),
            hoard: opt("treasure"),
            urns: some("urn", 3),
            book: opt("lectern"),
            seat: seat.unwrap_or_else(|| asset("armchair")),
            wardrobes: many("wardrobe_walnut", 2, "wardrobe"),
            dressers: many("dresser_walnut", 2, "wardrobe"),
            nightstand: opt("nightstand_walnut"),
            bookcases: {
                let mut v = many("bookcase_walnut", 2, "bookshelf");
                v.extend(opt("scrolls_walnut"));
                v
            },
            shelves: many("shelf_walnut", 3, "bookshelf"),
            short: one("table_walnut", "table"),
            long: one("table_walnut_long", "table"),
            bench: one("bench_walnut", "bench"),
            bench_long: one("bench_walnut_long", "bench"),
            stool: one("stool_walnut", "stool"),
            chair: one("chair_walnut", "chair"),
            bed: one("bunk", "bed"),
            blankets: several(3, &|| dyed("bed_blanket")),
            barrel: one("barrel_walnut", "barrel"),
            crates: many("crate_walnut", 3, "crate"),
            sacks: many("sack_white", 3, "sacks"),
            papers: some("desk_papers", 3),
            circle: opt("magic_circle"),
            blood: some("blood", 3),
            shield: opt("shield_broken"),
            fire: asset("campfire"),
        }
    }
}

// ----- камень и ткань -----

type Stage<'a> = super::staging::Stage<'a, Gear>;

/// Ступень из того же камня, что пол, только светлее: контур по осям сцены.
fn slab(s: &mut Stage, outline: &[[f32; 2]]) {
    let points = outline.iter().map(|q| s.at(q[0], q[1])).collect();
    s.m.platforms.push(Platform { color: [255, 244, 222], strength: 0.14, side: [122, 100, 68], lip: Some([232, 214, 178]), ..Platform::new(points, 0.1) });
}

/// Рамка карты по двум углам сцены.
fn frame(s: &Stage, a: [f32; 2], b: [f32; 2]) -> [f32; 4] {
    let (a, b) = (s.at(a[0], a[1]), s.at(b[0], b[1]));
    [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

/// Возвышение у дальней стены: от `mid - half` до `mid + half`, глубиной `deep`, в `steps` ступеней.
/// Где до боковой стены меньше клетки — до самой стены.
fn dais(s: &mut Stage, half: f32, deep: f32, steps: i32) {
    let w = s.along();
    let mid = w / 2.0;
    for k in 0..steps {
        let out = (steps - 1 - k) as f32 * 0.4;
        let reach = half + out;
        let (a, b) = if mid - reach < 0.9 { (0.0, w) } else { (mid - reach, mid + reach) };
        slab(s, &[[a, 0.0], [b, 0.0], [b, deep + out], [a, deep + out]]);
        if k == 0 {
            let f = frame(s, [a, 0.0], [b, deep + out]);
            s.flats.push(f);
        }
    }
}

/// Ковровая дорожка с каймой от `a` до `b`. Это полоса пола, как тропа: любой длины, ступени и
/// вещи ложатся поверх, а в Foundry она часть картинки.
fn carpet(s: &mut Stage, a: [f32; 2], b: [f32; 2], wide: f32) {
    let g = s.g;
    let (p, q) = (s.at(a[0], a[1]), s.at(b[0], b[1]));
    let len = (q[0] - p[0]).hypot(q[1] - p[1]);
    if len < 1.0 {
        return;
    }
    for (i, cloth) in g.weave.iter().enumerate() {
        let by = if i == 0 { 0.0 } else { 0.1 };
        let (ux, uy) = ((q[0] - p[0]) / len * by, (q[1] - p[1]) / len * by);
        if let Some(material) = s.m.material_index(cloth.clone()) {
            s.m.paths.push(Path { points: vec![[p[0] + ux, p[1] + uy], [q[0] - ux, q[1] - uy]], material, width: wide - by * 2.0, soft: 0.0, rough: 0.0, along: true });
        }
    }
    let side = if (a[0] - b[0]).abs() < (a[1] - b[1]).abs() { [wide / 2.0, 0.0] } else { [0.0, wide / 2.0] };
    let f = frame(s, [a[0].min(b[0]) - side[0], a[1].min(b[1]) - side[1]], [a[0].max(b[0]) + side[0], a[1].max(b[1]) + side[1]]);
    s.flats.push(f);
}

/// Дорожка по середине комнаты от `from` к ближней стене: до порога, если дверь напротив.
fn aisle(s: &mut Stage, from: f32, wide: f32) -> f32 {
    let (mid, h) = (s.along() / 2.0, s.deep());
    let door = s.doors.iter().any(|d| {
        let q = s.uv([(d.0[0] + d.1[0]) / 2.0, (d.0[1] + d.1[1]) / 2.0]);
        q[1] > h - 0.1 && (q[0] - mid).abs() < 0.6
    });
    let to = if door { h } else { h - 0.8 };
    carpet(s, [mid, from], [mid, to], wide);
    to
}

/// Плоское на полу: ковёр, коврик. Не под мебелью и не поверх другого ковра, а ходить по нему
/// можно. `under` — лечь и под мебель, которая на нём стоит.
fn lay(s: &mut Stage, p: &Pick, slot: &str, uv: [f32; 2], local: f32, scale: f32, under: bool) -> bool {
    let Some((_, b)) = s.seat(p, slot, uv, local, scale) else { return false };
    if !under && s.solids.iter().chain(&s.flats).any(|o| cross(*o, b, 0.03)) {
        return false;
    }
    if !s.put(p, slot, uv, local, scale, How::Top) {
        return false;
    }
    if !under {
        s.flats.push(b);
    }
    true
}

/// Молитвенные коврики рядами лицом к дальней стене, по сторонам прохода шириной `gap`.
fn mats(s: &mut Stage, [from, to]: [f32; 2], rows: i32, gap: f32, reach: f32) -> i32 {
    let g = s.g;
    let Some(p) = &g.mat else { return 0 };
    let mid = s.along() / 2.0;
    let [hw, hh] = half(p, "prayer_rug", 1.15);
    let mut n = 0;
    for j in 0..rows {
        let v = from + hh + j as f32 * (hh * 2.0 + 0.45);
        if v + hh > to {
            break;
        }
        let mut u = gap / 2.0 + hw;
        while u + hw <= reach {
            for k in [-1.0, 1.0] {
                n += i32::from(lay(s, p, "prayer_rug", [mid + k * u, v], 0.0, 1.15, false));
            }
            u += hw * 2.0 + 0.3;
        }
    }
    n
}

/// Убранство алтаря: покров и свечи по краям.
fn dress(s: &mut Stage, at: [f32; 2], scale: f32) {
    let g = s.g;
    if let Some(p) = &g.cloth {
        s.put(p, "altar_runner", at, 0.0, scale, How::Top);
    }
    let [hw, _] = half(&g.altar, "altar", scale);
    if hw > 0.6 {
        for k in [-1.0, 1.0] {
            candle(s, at[0] + k * (hw - 0.2), at[1], How::Top);
        }
    }
}

/// Кучка свечей у `u, v`.
fn heap(s: &mut Stage, u: f32, v: f32, how: How) -> bool {
    let g = s.g;
    let turn = s.rng.int(0, 3) as f32 * 90.0;
    s.any(&g.heaps).is_some_and(|p| s.put(&p, "candle_heap", [u, v], turn, 0.9, how))
}

/// Урны с маслом и прахом: в углах и у стен, кучкой.
fn urns(s: &mut Stage, n: i32) {
    let g = s.g;
    let mut left = n;
    for (side, t) in nooks(s) {
        if left <= 0 {
            return;
        }
        let Some(p) = s.any(&g.urns) else { return };
        left -= i32::from(s.hug(&p, "urn", side, t, 0.85, How::Solid));
    }
}

/// Вещь у стены `side` на первом подходящем месте из `at` (доли длины стены); путь мимо неё есть.
fn along(s: &mut Stage, p: &Pick, slot: &str, side: i32, at: &[f32], scale: f32) -> bool {
    let len = reach(s, side).0 as f32;
    at.iter().any(|k| against(s, p, slot, side, len * k, scale))
}

/// Вещь вплотную к стене `side` в точке `t`, и все двери по-прежнему соединены.
fn against(s: &mut Stage, p: &Pick, slot: &str, side: i32, t: f32, scale: f32) -> bool {
    s.attempt(|s| s.hug(p, slot, side, t, scale, How::Solid) && (s.c.shape != Shape::Rect || flush(s, side)) && s.ways())
}

/// Пары колонн по сторонам прохода: от `from` до `to`, всего `n + 1` пара, в `inset` от боковых
/// стен. Сколько встало: мешает дверь — пары на этом месте нет.
fn columns(s: &mut Stage, from: f32, to: f32, n: i32, inset: f32) -> i32 {
    let g = s.g;
    let w = s.along();
    let mut rows = 0;
    for j in 0..=n {
        let v = from + (to - from) * j as f32 / n as f32;
        let at = s.mark();
        if [inset, w - inset].into_iter().all(|u| s.put(&g.pillar, "pillar_stone", [u, v], 0.0, PILLAR, How::Solid)) {
            rows += 1;
        } else {
            s.undo(at);
        }
    }
    rows
}

/// Колоннада между `from` и `to`: из отступов `insets`, шагов и сдвигов берётся та, где меньше
/// пропусков, и чтобы от двери до двери можно было пройти. Одна пара — не ряд. Отступ от стен.
fn colonnade(s: &mut Stage, from: f32, to: f32, insets: &[f32]) -> Option<f32> {
    if s.c.shape != Shape::Rect {
        return None;
    }
    let mut tries = Vec::new();
    for &inset in insets {
        for gap in [2.6, 2.1, 3.2] {
            for (a, b) in [(0.0, 0.0), (0.6, 0.0), (0.0, 0.6), (0.6, 0.6), (1.2, 0.0), (0.0, 1.2), (1.2, 0.6), (0.6, 1.2)] {
                let (a, b) = (from + a, to - b);
                let n = ((b - a) / gap).round() as i32;
                if n < 1 || (b - a) / (n as f32) < 1.7 {
                    continue;
                }
                let at = s.mark();
                let rows = columns(s, a, b, n, inset);
                s.undo(at);
                if rows >= 2 {
                    tries.push((n + 1 - rows, a, b, n, inset));
                }
            }
        }
    }
    tries.sort_by_key(|t| t.0);
    tries.into_iter().take(8).find(|&(_, a, b, n, inset)| s.attempt(|s| columns(s, a, b, n, inset) >= 2 && s.ways())).map(|t| t.4)
}

/// Ряд шкафов вдоль стены `side`, серединой к середине стены; посередине — просвет `skip`.
/// Мешает дверь — вплотную друг к другу, сколько войдёт.
fn cases(s: &mut Stage, of: &[Pick], slot: &str, side: i32, skip: f32) -> i32 {
    let len = reach(s, side).0 as f32;
    let Some(first) = of.first().filter(|_| s.c.shape == Shape::Rect) else { return 0 };
    let scale = if first.own { 1.1 } else { 0.8 };
    let wide = of.iter().map(|p| half(p, slot, scale)[0]).fold(0.0, f32::max) * 2.0 + 0.1;
    let put = |s: &mut Stage, t: f32, k: i32| against(s, &of[k as usize % of.len()], slot, side, t, scale);
    let mut n = 0;
    if skip > 0.0 {
        let room = len / 2.0 - skip / 2.0 - 0.3;
        for k in 0..(room / wide).floor() as i32 {
            for d in [-1.0, 1.0] {
                n += i32::from(put(s, len / 2.0 + d * (skip / 2.0 + (k as f32 + 0.5) * wide), k));
            }
        }
        return n;
    }
    let count = ((len - 0.6) / wide).floor() as i32;
    if s.attempt(|s| (0..count).all(|k| put(s, len / 2.0 + (k as f32 - (count - 1) as f32 / 2.0) * wide, k))) {
        return count;
    }
    let mut t = 0.3 + wide / 2.0;
    while t <= len - 0.3 - wide / 2.0 {
        let ok = put(s, t, n);
        n += i32::from(ok);
        t += if ok { wide } else { 0.25 };
    }
    n
}

// ----- купель -----

/// Ширина каменного борта.
const CURB: f32 = 0.4;

/// Бассейн купели: восемь углов борта снаружи, на карте. От способа постройки не зависит — вода
/// льётся на пол раньше, чем в комнату ставят вещи.
fn pool(c: &Chamber) -> Vec<[f32; 2]> {
    let (x, y, w, h) = (c.r.x as f32, c.r.y as f32, c.r.w as f32, c.r.h as f32);
    let short = w.min(h);
    let inset = if short < 7.0 { 1.5 } else if short < 9.0 { 2.0 } else { 2.5 };
    let (pw, ph) = (w - inset * 2.0, h - inset * 2.0);
    let (pw, ph) = (pw.min(ph * 1.6), ph.min(pw * 1.6));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (x0, y0, x1, y1) = (cx - pw / 2.0, cy - ph / 2.0, cx + pw / 2.0, cy + ph / 2.0);
    let cut = if (pw - ph).abs() < 0.6 { 0.293 * pw.min(ph) } else { 0.7 };
    vec![[x0 + cut, y0], [x1 - cut, y0], [x1, y0 + cut], [x1, y1 - cut], [x1 - cut, y1], [x0 + cut, y1], [x0, y1 - cut], [x0, y0 + cut]]
}

/// Вода и каменный борт купели. Борт — полоса кладки стен, как у дорожки: в Foundry это рисунок,
/// и в воду можно войти.
fn fill_pool(m: &mut Map, c: &Chamber) {
    let outer = pool(c);
    let free = vec![true; outer.len()];
    let inside = |d: f32| platform::offset(&outer, &free, -d);
    let (brim, inner) = (inside(CURB / 2.0), inside(CURB));
    let (mw, mh) = (m.rooms.w, m.rooms.h);
    let k = mask::RES as f32;
    // Своё имя: в Foundry вода купели стоит и молчит, рыб в ней нет (`Material::fishless`).
    let paint = Paint::Texture(asset("water_shallow").key);
    let wet = m.material_index(Material { name: "Купель".into(), paint, vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap_or(0);
    let r = c.r;
    let mut water = Vec::new();
    for j in (r.y as usize * mask::RES)..((r.y + r.h) as usize * mask::RES).min(mh) {
        for i in (r.x as usize * mask::RES)..((r.x + r.w) as usize * mask::RES).min(mw) {
            if platform::contains(&brim, [(i as f32 + 0.5) / k, (j as f32 + 0.5) / k]) {
                water.push((j * mw + i, 1.0));
            }
        }
    }
    m.paint(Layer::Rooms, wet, &water);
    let paint = m.wall_style.paint.clone();
    let name = match &paint {
        Paint::Texture(key) => library::label(key),
        Paint::Color(_) => "Борт".into(),
    };
    let stone = m.material_index(Material { name, paint, vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() });
    let n = outer.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (brim[i], brim[j]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-3);
        // Концы заходят за угол ровно настолько, чтобы внешняя кромка сошлась.
        let (ux, uy) = ((b[0] - a[0]) / len * CURB * 0.2, (b[1] - a[1]) / len * CURB * 0.2);
        if let Some(material) = stone {
            m.paths.push(Path { points: vec![[a[0] - ux, a[1] - uy], [b[0] + ux, b[1] + uy]], material, width: CURB, soft: 0.0, rough: 0.0, along: true });
        }
        // Борт выше и пола, и воды: тень от него в обе стороны.
        let points = vec![outer[i], outer[j], inner[j], inner[i]];
        m.platforms.push(Platform { color: [255, 244, 222], strength: 0.1, side: [110, 90, 62], lip: Some([226, 208, 172]), open: vec![1, 3], ..Platform::new(points, 0.07) });
    }
    // Ступень под водой: за ней глубже.
    let deep = platform::offset(&outer, &free, -(CURB + 0.45));
    m.platforms.push(Platform { color: [6, 34, 48], strength: 0.34, open: (0..n).collect(), ..Platform::new(deep, 0.02) });
}

/// Купель: бассейн посередине, у стен — статуи с чашами, свет и скамьи, где раздеваются.
fn font(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let p = pool(s.c);
    let (lo, hi) = p.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(l, r), q| ([l[0].min(q[0]), l[1].min(q[1])], [r[0].max(q[0]), r[1].max(q[1])]));
    s.flats.push([lo[0], lo[1], hi[0], hi[1]]);
    let mut placed = 0;
    if s.c.shape == Shape::Rect {
        for side in [0, 2] {
            placed += i32::from([1.0, 0.85, 0.75].into_iter().any(|k| s.twin(&g.bowl, "statue_figure", side, 1.0, k, How::Solid)));
        }
        if placed == 0 {
            placed += i32::from([1.0, 0.85, 0.75].into_iter().any(|k| s.hug(&g.bowl, "statue_figure", 0, w / 2.0, k, How::Solid)));
        }
    } else {
        // В круглой — по диагоналям, лицом к воде.
        for deg in [45.0, 135.0, 225.0, 315.0] {
            placed += i32::from([1.0, 0.85, 0.75].into_iter().any(|k| s.rim(&g.bowl, "statue_figure", deg, 0.0, k, How::Solid).is_some()));
        }
    }
    s.ways();
    for side in [1, 3, 0, 2] {
        let len = if side % 2 == 0 { w } else { h };
        if len >= 8.0 && s.c.shape == Shape::Rect {
            s.hug(&g.bench, "bench", side, len / 2.0, 1.1, How::Solid);
        }
    }
    fires(s, &g.brazier, &[], 3);
    placed > 0
}

// ----- сцены -----

/// Притвор: огонь у ворот, стражи у внутренней двери, чаши с водой для омовения, скамьи вдоль
/// стен; от ворот к двери напротив — дорожка.
fn entrance(s: &mut Stage, gate: Segment) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let lit = [(1.75, 0.95), (2.1, 0.95), (1.5, 0.9)].into_iter().any(|(off, k)| s.flank_door(gate, &g.brazier, "brazier", off, k))
        || [h / 2.0, h - 0.75, 0.75].into_iter().any(|t| s.twin(&g.brazier, "brazier", 1, t, 0.95, How::Solid));
    let inner: Vec<Segment> = s.doors.iter().copied().filter(|d| *d != gate).collect();
    let guards = inner.iter().any(|d| [(2.35, 1.0), (2.2, 0.85)].into_iter().any(|(off, k)| s.flank_door(*d, &g.guard, "statue_figure", off, k))) || s.twin(&g.guard, "statue_figure", 0, 1.0, 1.0, How::Solid);
    s.ways();
    // Ворота напротив двери — между ними дорожка, и ничто на неё не встанет.
    let at = |s: &Stage, d: &Segment| s.uv([(d.0[0] + d.1[0]) / 2.0, (d.0[1] + d.1[1]) / 2.0]);
    let a = at(s, &gate);
    if let Some(b) = inner.iter().map(|d| at(s, d)).find(|b| ((a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() > 3.0) || ((a[1] - b[1]).abs() < 0.1 && (a[0] - b[0]).abs() > 3.0)) {
        let f = frame(s, [a[0].min(b[0]) - 0.6, a[1].min(b[1]) - 0.6], [a[0].max(b[0]) + 0.6, a[1].max(b[1]) + 0.6]);
        if !s.solids.iter().any(|o| cross(*o, f, 0.03)) {
            carpet(s, a, b, 1.2);
        }
    }
    // Чаша длинной стороной вдоль стены: к ней подходят вдвоём.
    if let Some(p) = &g.basin {
        let side = [1, 3, 0, 2].into_iter().find(|&side| [0.5, 0.35, 0.65, 0.22, 0.78].into_iter().any(|k| bowl(s, p, side, reach(s, side).0 as f32 * k)));
        if let Some(side) = side.filter(|_| w * h >= 48.0) {
            let across = (side + 2) % 4;
            let _ = [0.5, 0.35, 0.65, 0.22, 0.78].into_iter().any(|k| bowl(s, p, across, reach(s, across).0 as f32 * k));
        }
    }
    if w.min(h) >= 8.0 {
        colonnade(s, 1.8, h - 1.8, &[2.1, 2.6]);
    }
    // Посередине просторного притвора — круглый ковёр.
    if s.m.paths.len() == s.from[4] && w.min(h) >= 5.0 {
        let most = (w.min(h) - 2.6).clamp(2.4, 4.0);
        let _ = [most, most * 0.75, 2.2].into_iter().any(|wide| [[0.5, 0.5], [0.5, 0.4], [0.5, 0.6], [0.4, 0.5], [0.6, 0.5], [0.5, 0.3], [0.5, 0.7]].into_iter().any(|q| roundel(s, &g.round, "rug_circle", [w * q[0], h * q[1]], wide)));
    }
    let mut seats = 0;
    for side in [1, 3, 0, 2] {
        if seats < 3 && along(s, &g.bench, "bench", side, &[0.5, 0.25, 0.75, 0.15, 0.85], 1.1) {
            seats += 1;
        }
    }
    hangings(s, 2);
    lit || guards
}

/// Круглый ковёр или резная печать шириной `wide`: на свободном полу, ходить можно.
fn roundel(s: &mut Stage, p: &Pick, slot: &str, at: [f32; 2], wide: f32) -> bool {
    let [hw, hh] = half(p, slot, 1.0);
    lay(s, p, slot, at, 0.0, wide / (hw.max(hh) * 2.0).max(0.5), false)
}

/// Чаша с водой у стены `side`, длинной стороной вдоль неё.
fn bowl(s: &mut Stage, p: &Pick, side: i32, t: f32) -> bool {
    let [_, deep] = half(p, "basin_full", 1.0);
    s.attempt(|s| {
        // Картинка стоит торцом к стене: повёрнута на четверть.
        let uv = on(s, side, t, WALL_GAP + half(p, "basin_full", 1.0)[0]);
        deep > 0.0 && s.put(p, "basin_full", uv, side as f32 * 90.0 + 90.0, 1.0, How::Solid) && s.ways()
    })
}

/// Знамя на стене `side` серединой в `t`. За статуей и шкафом его не видно, на ступенях оно легло бы
/// под крыло божества, а в проёме ему не за что держаться.
fn hang(s: &mut Stage, side: i32, t: f32) -> bool {
    let Some(p) = &s.g.banner else { return false };
    let [hw, _] = half(p, "banner_whole", 0.7);
    let (a, b) = (on(s, side, t - hw, 0.0), on(s, side, t + hw, 0.5));
    let f = frame(s, a, b);
    let open = s.doors.iter().any(|d| away([(f[0] + f[2]) / 2.0, (f[1] + f[3]) / 2.0], *d) <= hw + 0.3);
    !open && s.clear(f) && !s.flats.iter().any(|o| cross(*o, f, 0.03)) && s.hug(p, "banner_whole", side, t, 0.7, How::Top)
}

/// Знамёна по свободным стенам, не больше `most`.
fn hangings(s: &mut Stage, most: i32) {
    let mut n = 0;
    for side in [0, 2, 1, 3] {
        let len = reach(s, side).0 as f32;
        // У круглой и гранёной комнаты прямая стена — только посередине стороны.
        let spots: &[f32] = if s.c.shape == Shape::Rect { &[0.5, 0.25, 0.75] } else { &[0.5] };
        n += i32::from(n < most && spots.iter().any(|k| hang(s, side, len * k)));
    }
}

/// Главный зал: божество у стены, а если она вся в дверях — посреди зала на круглых ступенях.
fn sanctuary(s: &mut Stage) -> bool {
    if climax(s) {
        return true;
    }
    s.anew();
    let ok = rotunda(s);
    if ok {
        s.missed += 1.5;
        return true;
    }
    s.anew();
    s.missed += 3.0;
    niche(s)
}

/// Святилище: божество у дальней стены, перед ним на ступенях алтарь; ковёр к двери, по сторонам
/// от него коврики молящихся и колонны.
fn climax(s: &mut Stage) -> bool {
    if s.c.shape != Shape::Rect {
        return rotunda(s);
    }
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    let [_, ah] = half(&g.altar, "altar", 1.25);
    let Some((k, dh)) = [1.55, 1.25, 1.0, 0.8].into_iter().map(|k| (k, half(&g.deity, "statue_figure", k)[1])).find(|(_, dh)| dh * 2.0 + ah * 2.0 + 1.3 <= h - 2.0) else { return false };
    // Крылья — отдельной картинкой, за спиной статуи.
    if let Some(p) = &g.wings {
        let full = half(p, "deity_wings", 1.0)[0] * 2.0;
        let scale = (k * 0.8).min((w - 1.2) / full);
        let v = WALL_GAP + dh * 0.75;
        s.put(p, "deity_wings", [mid, v.max(half(p, "deity_wings", scale)[1] + 0.2)], 0.0, scale, How::Top);
    }
    if !s.hug(&g.deity, "statue_figure", 0, mid, k, How::Solid) {
        return false;
    }
    let at = [mid, WALL_GAP + dh * 2.0 + 0.55 + ah];
    if !s.put(&g.altar, "altar", at, 0.0, 1.25, How::Solid) {
        return false;
    }
    dress(s, at, 1.25);
    let deep = at[1] + ah + 0.55;
    // Под крыльями пусто: вещь у стены легла бы на перья.
    let mut under = WALL_GAP;
    if let Some(p) = &g.wings {
        let [hw, hh] = half(p, "deity_wings", (k * 0.8).min((w - 1.2) / (half(p, "deity_wings", 1.0)[0] * 2.0)));
        under = (WALL_GAP + dh * 0.75).max(hh + 0.2) + hh;
        let f = frame(s, [mid - hw, 0.0], [mid + hw, under]);
        s.flats.push(f);
    }
    let half_dais: f32 = if w >= 9.0 { 3.1 } else { 2.2 };
    // В узком зале жаровни сомкнулись бы с алтарём в преграду от стены до стены.
    for d in if w >= 7.0 { &[-1.0, 1.0][..] } else { &[] } {
        s.put(&g.brazier, "brazier", [mid + d * (half_dais.min(mid - 0.2) - 0.55), deep - 0.6], 0.0, 1.0, How::Solid);
    }
    let low = deep + if h >= 9.0 { 0.4 } else { 0.0 };
    // В широком зале ряды стоят ближе к проходу, и за ними остаются боковые нефы.
    let insets: &[f32] = if w >= 12.0 { &[3.2, 2.7, 2.1] } else if w >= 10.0 { &[2.6, 2.1, 1.7] } else { &[2.1, 1.7] };
    // Колонны — раньше сундука: путь к нему лёг бы там, где им стоять.
    let rows = if w >= 8.0 { colonnade(s, low + 0.9, h - 1.2, insets) } else { None };
    if rows.is_none() {
        s.ways();
        s.missed += if w >= 9.0 { 0.8 } else { 0.0 };
    }
    // Казна храма — за спиной у жреца, рядом с божеством.
    let side = if s.rng.chance(0.5) { 1.0 } else { -1.0 };
    let beside = [2.3, -2.3, 2.7, -2.7, 1.9, -1.9].map(|x| mid + side * x);
    let stood = beside.into_iter().any(|x| hug_open(s, &g.chest, "chest", 0, x, FURNITURE))
        || beside.into_iter().any(|x| {
            let v = under + half(&g.chest, "chest", FURNITURE)[1] + 0.12;
            reachable(s, |s| s.put(&g.chest, "chest", [x, v], 0.0, FURNITURE, How::Solid))
        });
    if stood {
        if let (Some(p), Some(q)) = (s.any(&g.coins), s.m.props.last().map(|q| s.uv(q.pos))) {
            let _ = s.put(&p, "coins", [q[0], q[1] + 0.8], 0.0, 0.8, How::Small);
        }
    } else {
        chest(s, false, FURNITURE);
    }
    // Ступени — последними: на занятое ими место сундук уже не встал бы.
    dais(s, half_dais, deep, if h >= 9.0 { 2 } else { 1 });
    behind(s, half_dais);
    let wide = if w >= 9.0 { 1.6 } else { 1.2 };
    let end = aisle(s, low - 0.05, wide);
    mats(s, [low + 0.45, end.min(h - 1.0)], 2, wide + 0.4, rows.map_or((mid - 0.7).min(3.2), |inset| mid - inset - 0.8));
    // За колоннами, у боковых стен, — молящиеся статуи и огонь.
    if w >= 10.0 {
        let _ = [0.62, 0.75, 0.5, 0.85].into_iter().any(|k| s.attempt(|s| s.twin(&g.prayer, "statue_figure", 1, h * k, 0.95, How::Solid) && s.ways())) || [1.2, 2.2].into_iter().any(|t| s.attempt(|s| s.twin(&g.prayer, "statue_figure", 2, t, 0.95, How::Solid) && s.ways()));
    }
    fires(s, &g.lamp, &[0], if w * h >= 90.0 { 4 } else { 2 });
    hangings(s, 2);
    true
}

/// Святилище в круглом зале: божество и алтарь посередине на круглых ступенях, у стен стражи.
fn rotunda(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let short = w.min(h);
    let mid = [w / 2.0, h / 2.0];
    let k = if short >= 10.0 { 1.4 } else { 1.0 };
    let dh = half(&g.deity, "statue_figure", k)[1];
    let ah = half(&g.altar, "altar", 1.1)[1];
    let span = dh + ah + 0.15;
    if !s.put(&g.deity, "statue_figure", [mid[0], mid[1] - ah - 0.1], 0.0, k, How::Solid) {
        return false;
    }
    let at = [mid[0], mid[1] + dh + 0.1];
    if !s.put(&g.altar, "altar", at, 0.0, 1.1, How::Solid) {
        return false;
    }
    dress(s, at, 1.1);
    let r = (span + 0.75).min(short / 2.0 - 1.6);
    for out in if short >= 10.0 { &[0.45, 0.0][..] } else { &[0.0] } {
        let ring: Vec<[f32; 2]> = (0..32).map(|i| (i as f32 * 11.25).to_radians().sin_cos()).map(|(sn, cs)| [mid[0] + sn * (r + out), mid[1] - cs * (r + out)]).collect();
        slab(s, &ring);
    }
    // Жаровни по сторонам, на ступенях.
    for d in [-1.0, 1.0] {
        s.put(&g.brazier, "brazier", [mid[0] + d * (r - 0.55), mid[1]], 0.0, 0.95, How::Solid);
    }
    let edge = r + if short >= 10.0 { 0.45 } else { 0.0 };
    // Круг рамкой меряется с запасом: у углов квадрата место свободно.
    let f = frame(s, [mid[0] - edge * 0.85, mid[1] - edge * 0.85], [mid[0] + edge * 0.85, mid[1] + edge * 0.85]);
    s.flats.push(f);
    s.ways();
    // В тесном зале между стражами и ступенями уже не пройти.
    for deg in if short >= 7.0 { &[45.0, 135.0, 225.0, 315.0][..] } else { &[] } {
        let _ = [1.0, 0.85].into_iter().any(|k| s.rim(&g.guard, "statue_figure", *deg, 0.0, k, How::Solid).is_some());
    }
    chest(s, false, FURNITURE);
    if let Some(p) = &g.mat {
        for k in 0..12 {
            let deg = k as f32 * 30.0 + 15.0;
            let (sn, cs) = deg.to_radians().sin_cos();
            let at = [mid[0] + sn * (edge + 1.0), mid[1] - cs * (edge + 1.0)];
            lay(s, p, "prayer_rug", at, deg + 180.0, 1.05, false);
        }
    }
    true
}

/// Молельня: алтарь на ступени, за ним знамя или статуя, скамьи рядами, между ними дорожка.
fn chapel(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    let [_, ah] = half(&g.altar, "altar", 1.1);
    let dh = half(&g.prayer, "statue_figure", 1.0)[1];
    let tall = h >= dh * 2.0 + ah * 2.0 + 5.6 && s.hug(&g.prayer, "statue_figure", 0, mid, 1.0, How::Solid);
    let v = if tall { WALL_GAP + dh * 2.0 + 0.4 + ah } else { 0.75 + ah };
    if !s.put(&g.altar, "altar", [mid, v], 0.0, 1.1, How::Solid) {
        return false;
    }
    dress(s, [mid, v], 1.1);
    let deep = v + ah + 0.5;
    if !tall {
        hang(s, 0, mid);
    }
    let out = if w >= 7.0 { 2.0 } else { 1.6 };
    for d in [-1.0, 1.0] {
        s.put(&g.brazier, "brazier", [mid + d * (out - 0.25), if tall { 0.75 } else { v }], 0.0, 0.9, How::Solid);
    }
    dais(s, out + 0.35, deep, 1);
    s.ways();
    // Скамьи лицом к алтарю, проход посередине.
    let wide = if w >= 7.0 { 1.1 } else { 0.9 };
    let gap = wide / 2.0 + 0.12;
    let [pw, ph] = half(&g.pew, "pew", 1.0).map(|v| v * 2.0);
    // В широкой молельне вдоль стен остаются боковые проходы.
    let room = mid - gap - if w >= 11.0 { 1.25 } else { 0.35 };
    let scale = (room / pw).min(1.15);
    let mut rows = 0;
    if scale >= 0.6 {
        let per = ((room + 0.1) / (pw * scale + 0.1)).floor().max(1.0) as i32;
        let mut t = deep + 0.9 + ph * scale / 2.0;
        while t < h - 0.8 {
            for k in 0..per {
                let off = gap + (k as f32 + 0.5) * (pw * scale + 0.1);
                let to = s.mark();
                // Парой по сторонам прохода: половина ряда выглядит сломанной.
                if s.put(&g.pew, "pew", [mid - off, t], 180.0, scale, How::Solid) && s.put(&g.pew, "pew", [mid + off, t], 180.0, scale, How::Solid) {
                    rows += 1;
                } else {
                    s.undo(to);
                }
            }
            t += 1.35;
        }
    }
    let end = aisle(s, deep - 0.05, wide);
    // Скамьям мешают двери — молятся на ковриках: через них можно пройти.
    let knelt = if rows == 0 { mats(s, [deep + 0.45, end.min(h - 0.8)], 3, wide + 0.4, (mid - 0.6).min(3.2)) } else { 0 };
    fires(s, &g.lamp, &[0], 1);
    s.missed += match (rows, knelt) {
        (0, ..4) => 3.0,
        (0, _) => 1.5,
        (1, _) => 1.0,
        _ => 0.0,
    };
    behind(s, out + 0.35);
    true
}

/// Дверь за спиной у божества или сбоку от алтаря — вход не с той стороны: такой вариант хуже.
fn behind(s: &mut Stage, half: f32) {
    let mid = s.along() / 2.0;
    for d in s.doors.clone() {
        let q = s.uv([(d.0[0] + d.1[0]) / 2.0, (d.0[1] + d.1[1]) / 2.0]);
        if q[1] < 0.1 {
            s.missed += if (q[0] - mid).abs() < half + 1.5 { 4.0 } else { 1.0 };
        }
    }
}

/// Свечи и черепа по бокам статуи (она в `solids[n]`), урна и монеты у её ног. Отдаёт, где кончаются ноги.
fn offerings(s: &mut Stage, n: usize, gifts: bool) -> f32 {
    let g = s.g;
    let b = s.solids[n];
    let (p, q) = (s.uv([b[0], b[1]]), s.uv([b[2], b[3]]));
    let (u0, u1, foot) = (p[0].min(q[0]), p[0].max(q[0]), p[1].max(q[1]));
    let (mid, back) = ((u0 + u1) / 2.0, p[1].min(q[1]));
    for (u, d) in [(u0, -1.0), (u1, 1.0)] {
        if !heap(s, u + d * 0.5, back + 0.45, How::Small) {
            candle(s, u + d * 0.35, back + 0.45, How::Small);
        }
        candle(s, u + d * 0.3, foot - 0.2, How::Small);
    }
    if gifts && let Some(p) = s.any(&g.urns) {
        s.put(&p, "urn", [mid - 0.3, foot + 0.35], 0.0, 0.55, How::Solid);
    }
    if gifts && let Some(p) = s.any(&g.coins) {
        s.put(&p, "coins", [mid + 0.35, foot + 0.4], 0.0, 0.5, How::Small);
    }
    foot
}

/// Придел: статуя у дальней стены, у ног свечи и приношения, перед ней коврики; в просторном —
/// колонны и скамьи у стен.
fn niche(s: &mut Stage) -> bool {
    let g = s.g;
    let figure = if g.bowl.own && s.rng.chance(0.5) { &g.bowl } else { &g.prayer };
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    // Статуя с дарами у ног — такая, чтобы мимо прошли; не выходит — даров нет, статуя меньше.
    let mut foot = 0.0;
    let stood = [(1.3, true), (1.1, true), (1.3, false), (1.1, false), (0.95, true), (0.95, false), (0.85, false), (0.7, false)].into_iter().any(|(k, gifts)| {
        s.attempt(|s| {
            let before = s.solids.len();
            if !s.hug(figure, "statue_figure", 0, mid, k, How::Solid) {
                return false;
            }
            foot = offerings(s, before, gifts);
            s.ways()
        })
    });
    if !stood {
        return shrine(s, figure) || idol(s, figure);
    }
    if g.mat.is_some() {
        mats(s, [foot + 0.95, h - 0.6], if h >= 7.0 { 2 } else { 1 }, 0.3, (mid - 0.5).min(2.2));
    } else {
        roundel(s, &g.round, "rug_circle", [mid, foot + 1.6], 2.0);
    }
    if w >= 8.0 {
        colonnade(s, 1.6, h - 1.6, &[1.8, 2.2]);
    }
    for side in [1, 3] {
        if h >= 6.0 {
            along(s, &g.bench, "bench", side, &[0.5, 0.65, 0.35], 1.1);
        }
    }
    fires(s, &g.brazier, &[0], 2);
    hangings(s, 2);
    true
}

/// Перекрёсток с божком: у стен двери, поэтому статуя посередине, на ступени, вокруг свечи.
fn shrine(s: &mut Stage, figure: &Pick) -> bool {
    let g = s.g;
    let mid = [s.along() / 2.0, s.deep() / 2.0];
    let Some(k) = [1.2, 1.0, 0.8].into_iter().find(|&k| s.attempt(|s| s.put(figure, "statue_figure", mid, 0.0, k, How::Solid) && s.ways())) else { return false };
    let [hw, hh] = half(figure, "statue_figure", k);
    let r = hw.max(hh) + 0.35;
    let ring: Vec<[f32; 2]> = (0..24).map(|i| (i as f32 * 15.0).to_radians().sin_cos()).map(|(sn, cs)| [mid[0] + sn * r, mid[1] - cs * r]).collect();
    slab(s, &ring);
    for i in 0..6 {
        let (sn, cs) = (i as f32 * 60.0 + 30.0).to_radians().sin_cos();
        candle(s, mid[0] + sn * (r - 0.12), mid[1] - cs * (r - 0.12), How::Top);
    }
    fires(s, &g.brazier, &[], 2);
    hangings(s, 2);
    true
}

/// Комната, где двери со всех сторон: статуя — у любой стены, к которой подойдут, рядом свечи.
fn idol(s: &mut Stage, figure: &Pick) -> bool {
    let g = s.g;
    if ![0.95, 0.8, 0.65].into_iter().any(|k| nooks(s).into_iter().any(|(side, t)| hug_open(s, figure, "statue_figure", side, t, k))) {
        return false;
    }
    let b = s.solids[s.solids.len() - 1];
    for q in [[b[0] - 0.25, b[1]], [b[2] + 0.25, b[1]], [b[0] - 0.25, b[3]], [b[2] + 0.25, b[3]]] {
        let uv = s.uv(q);
        candle(s, uv[0], uv[1], How::Small);
    }
    fires(s, &g.brazier, &[], 1);
    true
}

/// Стол писца: рукопись, свеча, табурет; писец сидит лицом к дальней стене. Вокруг — место, чтобы
/// подойти: шкафы сюда уже не встанут.
fn desk(s: &mut Stage, at: [f32; 2]) -> bool {
    let g = s.g;
    let k = plank(&g.short);
    let [hw, hh] = half(&g.short, "table", k);
    let seat = half(&g.stool, "stool", 1.2)[1] + 0.02;
    let turn = s.rng.int(-12, 12) as f32;
    if !s.attempt(|s| s.put(&g.short, "table", at, 0.0, k, How::Solid) && s.put(&g.stool, "stool", [at[0], at[1] + hh + seat], turn, 1.2, How::Solid)) {
        return false;
    }
    if let Some(p) = s.any(&g.papers) {
        let x = s.rng.int(-1, 1) as f32 * 0.12;
        s.put(&p, "desk_papers", [at[0] + x, at[1]], 0.0, 0.85, How::Top);
    }
    candle(s, at[0] + hw - 0.22, at[1] - hh * 0.35, How::Top);
    let around = frame(s, [at[0] - hw - 0.5, at[1] - hh - 0.3], [at[0] + hw + 0.5, at[1] + hh + seat * 2.0 + 0.3]);
    s.flats.push(around);
    true
}

/// Скрипторий: столы писцов рядами, книги у дальней стены, между ними — мудрец с книгой.
fn scriptorium(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    // Стражи у дверей уже стоят: между ними и столами остаётся проход.
    let guards = s.solids.clone();
    let [dw, dh] = half(&g.short, "table", plank(&g.short));
    let sage = w >= 7.0 && s.hug(&g.sage, "statue_figure", 0, mid, 1.0, How::Solid);
    let top = if sage { 3.3 } else { 2.1 };
    // Между рядами — проход в клетку: широким столам в той же комнате хватит места двум, а не трём.
    let three = (w * 0.2).min(mid - dw * 2.0 - 1.0);
    let two = (w * 0.27).min(mid - dw - 0.5);
    let columns: Vec<f32> = if w >= 10.0 && three >= dw + 0.1 {
        vec![three, mid, w - three]
    } else if w >= 7.0 && two >= dw + 0.1 {
        vec![two, w - two]
    } else {
        vec![mid]
    };
    if sage && columns.len() == 2 && let Some(p) = &g.book {
        s.put(p, "lectern", [mid, 3.0], 180.0, 1.1, How::Solid);
    }
    // Столы — раньше проходов: путь между дверями огибает их, а не наоборот.
    let lines = (((h - 1.2 - top) / 2.1).floor() as i32 + 1).max(1);
    let full = lines * columns.len() as i32;
    let (mut desks, mut last) = (0, 0.0);
    let _ = [1.0, 0.75, 0.5, 0.0].into_iter().any(|share| {
        [0.0, -0.5, 0.5, -1.0, 1.0].into_iter().any(|by| {
            s.attempt(|s| {
                desks = 0;
                for j in 0..lines {
                    for &u in &columns {
                        let at = [u + by, top + j as f32 * 2.1];
                        let room = frame(s, [at[0] - dw - 0.95, at[1] - dh], [at[0] + dw + 0.95, at[1] + dh + 0.9]);
                        if !guards.iter().any(|b| cross(*b, room, 0.0)) && desk(s, at) {
                            (desks, last) = (desks + 1, at[1]);
                        }
                    }
                }
                desks as f32 >= (full as f32 * share).max(1.0) && s.ways()
            })
        })
    });
    s.ways();
    let gap = if sage { half(&g.sage, "statue_figure", 1.0)[0] * 2.0 + 0.3 } else { 0.0 };
    let mut books = cases(s, &g.bookcases, "bookcase_walnut", 0, gap);
    // За последним рядом шкафам место, если между ними и писцом пройдут.
    let behind = h - last - dh - half(&g.stool, "stool", 1.2)[1] * 2.0 >= 2.0;
    for side in [1, 3, 2] {
        if books < 7 && (side != 2 || behind) {
            books += cases(s, &g.bookcases, "bookcase_walnut", side, 0.0);
        }
    }
    fires(s, &g.lamp, if behind { &[0] } else { &[0, 2] }, 3);
    s.missed += (1.0 - desks as f32 / full as f32) * 3.0;
    books + desks >= 3
}

/// Трапезная: длинные столы со скамьями, у дальней стены — стол настоятеля.
fn refectory(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    let k = plank(&g.long);
    let [hw, hh] = half(&g.long, "table", k);
    let head = h >= 7.0
        && s.attempt(|s| {
            let kc = 1.2;
            let seat = half(&g.chair, "chair", kc)[1];
            let v = WALL_GAP + seat * 2.0 + 0.02 + hh;
            let ok = s.put(&g.long, "table", [mid, v], 0.0, k, How::Solid) && [-0.45, 0.45].into_iter().all(|x| s.put(&g.chair, "chair", [mid + x * hw, WALL_GAP + seat], 0.0, kc, How::Solid));
            for x in [-0.8, 0.8] {
                candle(s, mid + x * hw, v, How::Top);
            }
            ok
        });
    // Столы — в глубину, торец к торцу; скамьи по обе стороны.
    let kb = if g.bench_long.own { 1.0 } else { FURNITURE };
    let [bl, bh] = half(&g.bench_long, "bench", kb);
    let fit = (hw / bl).min(1.0) * kb;
    let wide = (hh + bh * 2.0 + 0.1) * 2.0;
    let rows = ((w - 1.0) / (wide + 1.0)).floor().clamp(1.0, 3.0) as i32;
    let (top, low) = (if head { WALL_GAP + hh * 2.0 + 2.1 } else { 0.9 }, h - 0.9);
    let n = ((low - top) / (hw * 2.0)).floor().max(1.0) as i32;
    let first = (top + low - n as f32 * hw * 2.0) / 2.0 + hw;
    let full = rows * n * 3;
    let mut set = 0;
    // Мешает дверь — столы сдвигаются туда, где скамьи есть с обеих сторон; проход огибает их.
    let _ = [1.0, 0.8, 0.6, 0.3, 0.0].into_iter().any(|share| {
        [0.0, -0.5, 0.5, -1.0, 1.0, -1.5, 1.5].into_iter().any(|by| {
            s.attempt(|s| {
                set = 0;
                for j in 0..rows {
                    let u = mid + by + (j as f32 - (rows - 1) as f32 / 2.0) * (w / rows as f32);
                    for i in 0..n {
                        let v = first + i as f32 * hw * 2.0;
                        if !s.put(&g.long, "table", [u, v], 90.0, k, How::Solid) {
                            continue;
                        }
                        set += 1;
                        for d in [-1.0, 1.0] {
                            set += i32::from(s.put(&g.bench_long, "bench", [u + d * (hh + 0.1 + bh), v], 90.0, fit, How::Solid));
                        }
                        candle(s, u, v, How::Top);
                    }
                }
                set as f32 >= (full as f32 * share).max(1.0) && s.ways()
            })
        })
    });
    s.ways();
    for _ in 0..2 {
        let _ = [(2, 0.75), (2, w - 0.75), (0, 0.75), (0, w - 0.75), (2, 1.7), (2, w - 1.7)].into_iter().any(|(side, t)| against(s, &g.barrel, "barrel", side, t, 1.1));
    }
    let _ = [0, 2, 1, 3].into_iter().any(|side| along(s, &g.shelves[0], "shelf_walnut", side, &[0.5, 0.3, 0.7], 1.1));
    fires(s, &g.lamp, &[], 3);
    hangings(s, 2);
    s.missed += (1.0 - set as f32 / full as f32) * 2.0;
    set >= 2
}

/// Глубина и наименьшая ширина кельи.
const CELL: [f32; 2] = [2.35, 2.0];
/// Толщина простенка между кельями.
const STUB: f32 = 0.2;

/// Одеяло на постели, которая только что встала.
fn blanket(s: &mut Stage, scale: f32) {
    let g = s.g;
    if let Some(b) = s.any(&g.blankets)
        && let Some((pos, rot)) = s.m.props.last().map(|p| (p.pos, p.rot))
    {
        drop_pick(s.m, &b, pos, rot, scale);
    }
}

/// Спальня без углов: закуткам держаться не за что, и постели стоят по кругу изголовьем к стене.
fn ward(s: &mut Stage) -> bool {
    let g = s.g;
    let short = s.along().min(s.deep());
    s.ways();
    let k = if g.bed.own { 1.0 } else { 1.15 };
    let n = if s.c.shape == Shape::Round && short >= 10.0 { 12 } else { 8 };
    let step = 360.0 / n as f32;
    let mut beds = 0;
    for j in 0..n {
        if s.rim(&g.bed, "bed", j as f32 * step, 0.0, k, How::Solid).is_some() {
            beds += 1;
            blanket(s, k);
        }
    }
    if let Some(p) = &g.nightstand {
        for j in 0..n {
            if s.rim(p, "nightstand_walnut", (j as f32 + 0.5) * step, 0.0, 0.9, How::Solid).is_some()
                && let Some(q) = s.m.props.last().map(|q| s.uv(q.pos))
            {
                candle(s, q[0], q[1], How::Top);
            }
        }
    }
    let mid = [s.along() / 2.0, s.deep() / 2.0];
    let hearth = short >= 8.0 && s.attempt(|s| s.put(&g.brazier, "brazier", mid, 0.0, 0.95, How::Solid) && s.ways());
    fires(s, &g.lamp, &[], if hearth { 1 } else { 2 });
    s.missed += (3 - beds).max(0) as f32;
    beds >= 2
}

/// Кельи: вдоль стен закутки в два шага, в каждом постель, столик и свеча; посередине проход.
fn dormitory(s: &mut Stage) -> bool {
    if s.c.shape != Shape::Rect {
        return ward(s);
    }
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    s.ways();
    let sides: &[i32] = if w >= CELL[0] * 2.0 + 1.9 { &[3, 1] } else if s.rng.chance(0.5) { &[3] } else { &[1] };
    let n = (h / CELL[1]).floor().max(1.0) as usize;
    let pitch = h / n as f32;
    let mut beds = 0;
    let mut stubs = Vec::new();
    for &side in sides {
        let u = |v: f32| if side == 3 { v } else { w - v };
        let free: Vec<bool> = (0..n)
            .map(|j| {
                // Вместе с простенками: у створа им не стоять.
                let (top, low) = ((j as f32 * pitch - 0.1).max(0.1), ((j + 1) as f32 * pitch + 0.1).min(h - 0.1));
                let f = frame(s, [u(0.1), top], [u(CELL[0] - 0.1), low]);
                s.clear(f)
            })
            .collect();
        for j in (0..n).filter(|&j| free[j]) {
            for (edge, other) in [(j, j.checked_sub(1)), (j + 1, (j + 1 < n).then_some(j + 1))] {
                // Простенок между двумя кельями ставит верхняя.
                if edge == 0 || edge == n || (edge == j && other.is_some_and(|o| free[o])) {
                    continue;
                }
                let v = edge as f32 * pitch;
                stubs.push([s.at(u(0.0), v), s.at(u(CELL[0]), v)]);
                // Простенок держит место наравне с мебелью.
                let f = frame(s, [u(0.0), v - STUB / 2.0], [u(CELL[0]), v + STUB / 2.0]);
                s.solids.push(f);
            }
        }
        for j in (0..n).filter(|&j| free[j]) {
            let k = if g.bed.own { 1.0 } else { 1.15 };
            let hw = half(&g.bed, "bed", k)[0];
            // Постель — у верхнего простенка, столик — у нижнего.
            let t = j as f32 * pitch + 0.2 + hw;
            if !s.hug(&g.bed, "bed", side, t, k, How::Solid) {
                continue;
            }
            beds += 1;
            blanket(s, k);
            if let Some(p) = &g.nightstand {
                let free = pitch - 0.2 - hw * 2.0 - 0.05 - 0.18;
                let full = half(p, "nightstand_walnut", 1.0)[0] * 2.0;
                let size = (free / full).min(1.0);
                let low = (j + 1) as f32 * pitch - 0.18 - full * size / 2.0;
                if size >= 0.5
                    && s.hug(p, "nightstand_walnut", side, low, size, How::Solid)
                    && let Some(q) = s.m.props.last().map(|q| s.uv(q.pos))
                {
                    candle(s, q[0], q[1], How::Top);
                }
            }
        }
    }
    let style = WallStyle { paint: s.m.wall_style.paint.clone(), width: STUB };
    for points in stubs {
        s.m.walls.push(Wall { points: points.to_vec(), closed: false, bends: Vec::new(), low: false, style: Some(style.clone()) });
    }
    if sides.len() == 1 {
        // Кельи по одну сторону — по другую шкафы с одеждой и скамья.
        let side = 4 - sides[0];
        cases(s, &g.wardrobes, "wardrobe_walnut", side, 0.0);
    }
    // В широкой спальне посередине греются: жаровня и скамьи по сторонам.
    if sides.len() == 2 && w >= 8.0 {
        let mid = [w / 2.0, h / 2.0];
        let _ = [0.0, 0.8, -0.8, 1.6, -1.6].into_iter().any(|by| {
            s.attempt(|s| {
                let v = mid[1] + by;
                s.put(&g.brazier, "brazier", [mid[0], v], 0.0, 0.95, How::Solid) && [-1.05, 1.05].into_iter().all(|d| s.put(&g.bench, "bench", [mid[0], v + d], 0.0, 1.05, How::Solid)) && s.ways()
            })
        });
    }
    let want = n as f32 * sides.len() as f32 * 0.7;
    s.missed += ((want - beds as f32) / want).max(0.0) * 4.0;
    fires(s, &g.lamp, &[sides[0], if sides.len() == 2 { sides[1] } else { sides[0] }], 2);
    beds >= 3
}

/// Сундук там, куда от двери доходят; нет такого места — сундука нет, и добыча на карте меньше.
fn coffer(s: &mut Stage, scale: f32) -> bool {
    let g = s.g;
    nooks(s).into_iter().any(|(side, t)| hug_open(s, &g.chest, "chest", side, t, scale))
}

/// Ризница: посередине на ковре стол, где готовят облачения, сами они — в шкафах и комодах.
fn vestry(s: &mut Stage, hoard: bool) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let k = plank(&g.short);
    let table = [[0.5, 0.5], [0.5, 0.42], [0.5, 0.58], [0.4, 0.5], [0.6, 0.5]].into_iter().map(|q| [w * q[0], h * q[1]]).find(|&at| s.attempt(|s| s.put(&g.short, "table", at, 0.0, k, How::Solid) && s.ways()));
    if let Some(at) = table {
        if let Some(p) = &g.cloth {
            s.put(p, "altar_runner", at, 0.0, k * 0.9, How::Top);
        }
        candle(s, at[0] + 0.6, at[1], How::Top);
    }
    s.ways();
    let mut n = cases(s, &g.wardrobes, "wardrobe_walnut", 0, 0.0);
    for side in [1, 3] {
        n += cases(s, &g.dressers, "dresser_walnut", side, 0.0);
    }
    if let Some(at) = table {
        let [rw, rh] = half(&g.rug, "rug", 1.0);
        let size = ((w - 2.6) / (rw * 2.0)).min((h - 2.6) / (rh * 2.0)).min(1.0);
        if size >= 0.45 {
            lay(s, &g.rug, "rug", at, 0.0, size, true);
        }
    }
    // Сундук — раньше огня: жаровня между столом и стеной закрыла бы к нему путь.
    if hoard {
        coffer(s, 1.15);
    }
    fires(s, &g.lamp, &[0], 2);
    s.missed += if table.is_none() { 1.0 } else { 0.0 };
    n >= 3
}

/// Печать на полу нужной ширины: резьба в камне, без тени и под всем остальным.
fn seal(s: &mut Stage, p: &Pick, at: [f32; 2], wide: f32) {
    let [hw, hh] = half(p, "floor_seal", 1.0);
    let k = wide / (hw.max(hh) * 2.0).max(0.5);
    if s.put(p, "floor_seal", at, 0.0, k, How::Top)
        && let Some(q) = s.m.props.last_mut()
    {
        q.shadow = Some(false);
        q.layer = Some(100);
    }
}

/// Зал прорицаний: круг на полу, в нём огонь; у стены — кресло оракула, напротив садятся
/// спрашивающие.
fn oracle(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let short = w.min(h);
    let mid = [w / 2.0, h / 2.0];
    let seated = if s.c.shape == Shape::Rect { s.hug(&g.seat, "throne_any", 0, mid[0], 1.1, How::Solid) } else { s.rim(&g.seat, "throne_any", 0.0, 0.0, 1.1, How::Solid).is_some() };
    let ok = s.put(&g.spirit, "brazier", mid, 0.0, 1.15, How::Solid);
    s.ways();
    let wide = (short - 3.2).clamp(2.2, 4.6);
    seal(s, &g.seal, mid, wide);
    for k in 0..8 {
        let (sn, cs) = (k as f32 * 45.0 + 22.5).to_radians().sin_cos();
        candle(s, mid[0] + sn * (wide * 0.5 + 0.15), mid[1] - cs * (wide * 0.5 + 0.15), How::Top);
    }
    if let Some(p) = &g.mat {
        for deg in [116.0f32, 148.0, 180.0, 212.0, 244.0] {
            let (sn, cs) = deg.to_radians().sin_cos();
            let r = wide * 0.5 + 0.9;
            lay(s, p, "prayer_rug", [mid[0] + sn * r, mid[1] - cs * r], deg + 180.0, 0.95, false);
        }
    }
    if let Some(p) = &g.book {
        let _ = [40.0, -40.0].into_iter().any(|deg| s.rim(p, "lectern", deg, 0.0, 1.1, How::Solid).is_some());
    }
    if s.c.shape == Shape::Rect {
        let _ = s.twin(&g.prayer, "statue_figure", 0, 1.0, 0.95, How::Solid) || s.twin(&g.prayer, "statue_figure", 2, 1.0, 0.95, How::Solid);
    } else {
        for deg in [90.0, 270.0] {
            s.rim(&g.prayer, "statue_figure", deg, 0.0, 0.9, How::Solid);
        }
    }
    hangings(s, 2);
    ok && seated
}

/// Кладовая: вдоль стен полки, бочки и мешки, посередине — то, что ещё не разобрали.
fn store(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    if w.min(h) >= 4.5 && w * h >= 30.0 {
        let spots = [[0.5, 0.5], [0.35, 0.5], [0.65, 0.5], [0.5, 0.62], [0.5, 0.38], [0.25, 0.5], [0.75, 0.5], [0.25, 0.65], [0.75, 0.65]];
        let _ = spots.into_iter().any(|q| {
            s.attempt(|s| {
                let mut set = 0;
                for (du, dv) in [(-0.5, -0.42), (0.5, -0.4), (-0.42, 0.45), (0.55, 0.5)] {
                    let (of, slot) = if dv > 0.48 { (&g.sacks, "sacks") } else { (&g.crates, "crate") };
                    if let Some(p) = s.any(of) {
                        set += i32::from(s.put(&p, slot, [w * q[0] + du, h * q[1] + dv], 0.0, 1.1, How::Solid));
                    }
                }
                set >= 3 && s.ways()
            })
        });
    }
    s.ways();
    let mut n = cases(s, &g.shelves, "shelf_walnut", 0, 0.0);
    let side = if s.rng.chance(0.5) { 1 } else { 3 };
    for k in 0..4 {
        n += i32::from(against(s, &g.barrel, "barrel", side, h - 0.75 - k as f32 * 0.95, 1.1));
        if let Some(p) = s.any(&g.sacks) {
            n += i32::from(against(s, &p, "sacks", 4 - side, h - 0.75 - k as f32 * 0.85, 1.1));
        }
    }
    // Ящики — по остаткам стен: сначала у двери, в просторной и дальше.
    for side in [2, 0, 4 - side] {
        let len = reach(s, side).0 as f32;
        let mut t = 0.75;
        while t <= len - 0.7 && (side == 2 || (n as f32) < w * h * 0.22) {
            if let Some(p) = s.any(&g.crates) {
                n += i32::from(against(s, &p, "crate", side, t, 1.1));
            }
            t += 1.05;
        }
    }
    fires(s, &g.lamp, &[0], 1);
    s.missed += (6 - n).max(0) as f32 * 0.3;
    n >= 3
}

/// Реликварий: посередине на ступени алтарь с реликвией, у стены сундук и пожертвования.
fn treasure(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let [aw, ah] = half(&g.altar, "altar", 1.0).map(|v| v + 0.65);
    // Сундук — у дальней стены, и путь к нему остаётся свободным от всего, что встанет потом; не
    // выходит — у любой другой. В длинной комнате дверь бывает напротив середины — алтарь отходит
    // вглубь или к входу.
    let coffer = |s: &mut Stage, back: bool| if back { hug_open(s, &g.chest, "chest", 0, w / 2.0, FURNITURE) } else { nooks(s).into_iter().any(|(side, t)| hug_open(s, &g.chest, "chest", side, t, FURNITURE)) };
    let stand = [true, false].into_iter().find_map(|back| {
        [0.5, 0.4, 0.6, 0.32, 0.68, 0.25, 0.75].into_iter().map(|k| [w / 2.0, h * k]).find(|&at| {
            let room = at[1] - ah >= 1.4 && at[1] + ah <= h - 1.0 && w / 2.0 - aw >= 0.9;
            room && s.attempt(|s| s.put(&g.altar, "altar", at, 0.0, 1.0, How::Solid) && s.ways() && coffer(s, back))
        })
    });
    let ok = stand.is_some() || coffer(s, true) || chest(s, false, FURNITURE);
    if let Some(mid) = stand {
        if let Some(p) = &g.cloth {
            s.put(p, "altar_runner", mid, 0.0, 1.0, How::Top);
        }
        if let Some(p) = &g.relic {
            s.put(p, "relic", mid, 0.0, 0.8, How::Top);
        }
        slab(s, &[[mid[0] - aw, mid[1] - ah], [mid[0] + aw, mid[1] - ah], [mid[0] + aw, mid[1] + ah], [mid[0] - aw, mid[1] + ah]]);
        let f = frame(s, [mid[0] - aw, mid[1] - ah], [mid[0] + aw, mid[1] + ah]);
        s.flats.push(f);
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            candle(s, mid[0] + a * (aw - 0.25), mid[1] + b * (ah - 0.25), How::Top);
        }
    }
    s.missed += if stand.is_none() { 1.5 } else { 0.0 };
    let mid = w / 2.0;
    for (k, x) in [(-1.0, 1.15), (1.0, 1.2)] {
        let uv = [mid + k * x, 0.75];
        match &g.hoard {
            Some(p) if k < 0.0 => s.put(p, "treasure", uv, 0.0, 0.75, How::Small),
            _ => s.any(&g.coins).is_some_and(|p| s.put(&p, "coins", uv, 0.0, 0.9, How::Small)),
        };
    }
    if danger >= 1 {
        let _ = s.twin(&g.guard, "statue_figure", 0, 1.0, 0.95, How::Solid) || s.twin(&g.guard, "statue_figure", 2, 1.0, 0.95, How::Solid);
    }
    s.ways();
    // В просторном — статуи святых по бокам.
    if h >= 8.0 {
        let _ = [0.5, 0.7, 0.3, 0.85].into_iter().any(|k| s.attempt(|s| s.twin(&g.prayer, "statue_figure", 1, h * k, 0.95, How::Solid) && s.ways()));
    }
    cases(s, &g.shelves, "shelf_walnut", 1, 0.0);
    urns(s, 3);
    fires(s, &g.brazier, &[], if w * h >= 50.0 { 3 } else { 2 });
    ok
}

/// Спуск: лестница, по сторонам огонь, у стены стражи. `false` — лестнице нет места.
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
    let first = s.rng.int(0, 3);
    let _ = (0..8).any(|k| {
        let (side, off) = ((first + k) % 4, if k < 4 { 1.0 } else { 1.4 });
        s.twin(&g.guard, "statue_figure", side, if side % 2 == 0 { off } else { s.deep() - off }, 0.95, How::Solid)
    });
    pillars(s);
    urns(s, 2);
    fires(s, &g.lamp, &[], 2);
    hangings(s, 2);
    // Печать на полу — там, где просторнее всего.
    let mut spot: Option<([f32; 2], f32)> = None;
    for j in 3..(s.deep() * 2.0) as i32 - 2 {
        for i in 3..(s.along() * 2.0) as i32 - 2 {
            let (u, v) = (i as f32 * 0.5, j as f32 * 0.5);
            let q = s.at(u, v);
            let wall = u.min(v).min(s.along() - u).min(s.deep() - v) - 0.4;
            let gap = s.solids.iter().chain(&s.flats).map(|o| (o[0] - q[0]).max(q[0] - o[2]).max(0.0).hypot((o[1] - q[1]).max(q[1] - o[3]).max(0.0))).fold(wall, f32::min);
            if gap > spot.map_or(1.2, |s| s.1 + 0.01) {
                spot = Some(([u, v], gap));
            }
        }
    }
    if let Some((at, gap)) = spot {
        seal(s, &g.seal, at, (gap * 2.0 - 0.3).min(3.4));
    }
    free
}

/// Святилище в тесном зале, откуда ведёт и спуск: сперва лестница, алтарь — где осталось место.
fn crowded(s: &mut Stage, kit: &Kit) -> bool {
    let g = s.g;
    let Some((_, free)) = descent(s, kit, true) else { return false };
    let (w, h) = (s.along(), s.deep());
    let at = [0, 1, 3, 2].into_iter().find(|&side| s.hug(&g.altar, "altar", side, if side % 2 == 0 { w } else { h } / 2.0, 1.0, How::Solid));
    let altar = at.is_some() || stash(s, &g.altar, "altar", 1.0);
    chest(s, false, FURNITURE);
    fires(s, &g.brazier, &[], 2);
    free && altar
}

// ----- что случилось -----

/// Осквернённая молельня: круг на месте алтаря, свечи, кровь; статуи разбиты, скамьи сдвинуты.
fn rite(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let wide = (w.min(h) - 2.6).clamp(2.4, 4.2);
    if let Some(p) = &g.circle {
        seal(s, p, mid, wide);
    }
    let lit = (0..6)
        .filter(|k| {
            let (sn, cs) = (*k as f32 * 60.0).to_radians().sin_cos();
            candle(s, mid[0] + sn * (wide * 0.5 + 0.15), mid[1] - cs * (wide * 0.5 + 0.15), How::Small)
        })
        .count();
    if let Some(p) = &g.skull {
        s.put(p, "skull", mid, 0.0, 0.45, How::Top);
    }
    if let Some(p) = s.any(&g.blood) {
        s.put(&p, "blood", [mid[0] + 0.5, mid[1] + 0.6], 40.0, 0.9, How::Top);
    }
    s.ways();
    // Алтарь сдвинут к стене, покров содран.
    let altar = [(1, 0.5), (3, 0.5), (0, 0.5), (1, 0.75), (3, 0.75)].into_iter().any(|(side, k)| along(s, &g.altar, "altar", side, &[k], 1.05));
    // Скамьи свалены как попало.
    let mut pews = 0;
    for (u, v, turn) in [(1.3, 1.1, 24.0), (w - 1.4, 1.2, -62.0), (1.3, h - 1.1, 100.0), (w - 1.3, h - 1.2, 12.0)] {
        let to = s.mark();
        pews += i32::from(s.put(&g.pew, "pew", [u, v], turn, 0.95, How::Solid) && s.ways_past(to));
    }
    // Обломки статуи — там, где она упала.
    for k in 0..3 {
        if let Some(p) = s.any(if k == 0 { &g.shards } else { &g.rubble }) {
            let at = [mid[0] + [-0.2, 0.6, -0.9][k], [0.8, 0.6, 0.9][k]];
            let turn = s.rng.int(0, 3) as f32 * 90.0;
            s.put(&p, "rubble", at, turn, 1.0, How::Solid);
        }
    }
    fires(s, &g.spirit, &[], 1);
    altar && pews >= 1 && (lit >= 4 || g.candle.is_none())
}

/// Ночлег паломников: статуя, у которой молились, костёр и спальники вокруг, поклажа у стен.
fn pilgrims(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let statue = [1.1, 0.9].into_iter().any(|k| s.hug(&g.prayer, "statue_figure", 0, w / 2.0, k, How::Solid));
    if statue {
        for d in [-1.15, 1.15] {
            heap(s, w / 2.0 + d, 0.65, How::Small);
        }
    }
    let fire = [w / 2.0, h / 2.0 + 0.7];
    let ok = s.put(&g.fire, "campfire", fire, 0.0, 0.95, How::Solid);
    s.ways();
    let mut beds = 0;
    let start = s.rng.int(0, 3) as f32 * 22.5;
    for k in 0..8 {
        if beds >= 5 {
            break;
        }
        let a = start + k as f32 * 45.0;
        let (sn, cs) = a.to_radians().sin_cos();
        if let Some(p) = s.any(&g.bedrolls)
            && [1.8, 2.1, 2.4].into_iter().any(|r| s.put(&p, "bedroll", [fire[0] + sn * r, fire[1] - cs * r], a, 0.95, How::Solid))
        {
            beds += 1;
        }
    }
    for (side, t) in [(3, h - 0.7), (3, h - 1.6), (1, h - 0.7), (2, 1.6), (1, h - 1.6)] {
        let p = if s.rng.chance(0.6) { s.any(&g.sacks).map(|p| (p, "sacks")) } else { s.any(&g.crates).map(|p| (p, "crate")) };
        if let Some((p, slot)) = p {
            s.hug(&p, slot, side, t, 1.0, How::Solid);
        }
    }
    urns(s, 1);
    ok && (beds >= 2 || g.bedrolls.is_empty())
}

/// Следы кражи: постамент пуст, покров съехал, сундук вскрыт, к двери тянется золото; был бой.
fn theft(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h * 0.42];
    let ok = s.put(&g.altar, "altar", mid, 0.0, 1.1, How::Solid);
    if ok && let Some(p) = &g.cloth {
        s.put(p, "altar_runner", [mid[0] + 0.25, mid[1] + 0.35], 24.0, 1.0, How::Top);
    }
    let _ = s.twin(&g.guard, "statue_figure", 0, 1.0, 0.95, How::Solid);
    let opened = chest(s, true, 1.25);
    s.ways();
    // Золото — по дороге к двери: теряли на бегу.
    if let Some(d) = s.doors.first().copied() {
        let to = s.uv([(d.0[0] + d.1[0]) / 2.0, (d.0[1] + d.1[1]) / 2.0]);
        for k in [0.3, 0.55, 0.8] {
            if let Some(p) = s.any(&g.coins) {
                let j = (s.rng.random() as f32 - 0.5) * 0.5;
                let at = [mid[0] + (to[0] - mid[0]) * k + j, mid[1] + (to[1] - mid[1]) * k - j];
                s.put(&p, "coins", at, 0.0, 0.5, How::Top);
            }
        }
    }
    if let Some(p) = s.any(&g.blood) {
        s.put(&p, "blood", [mid[0] - 1.3, mid[1] + 1.2], 70.0, 0.9, How::Top);
    }
    if let Some(p) = &g.shield {
        s.put(p, "shield_broken", [mid[0] - 1.6, mid[1] + 0.8], 30.0, 0.9, How::Small);
    }
    cases(s, &g.shelves, "shelf_walnut", 0, w * 0.5);
    fires(s, &g.brazier, &[], 2);
    ok && opened
}

/// Камни завала лежат друг на друге, но не на том, что стояло до них (`old`), и не на проходе:
/// он остаётся шириной в клетку, без обычного допуска.
fn fallen(s: &mut Stage, p: &Pick, at: [f32; 2], turn: f32, scale: f32, old: usize) -> bool {
    let Some((_, b)) = s.seat(p, "rubble", at, turn, scale) else { return false };
    if s.solids[..old].iter().any(|o| cross(*o, b, 0.03)) || s.kept.iter().any(|&(x, y)| cross([x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], b, 0.01)) {
        return false;
    }
    s.put(p, "rubble", at, turn, scale, How::Top);
    s.solids.push(b);
    true
}

/// Обвал: свод рухнул в дальнем от дверей углу, из завала торчит колонна; его уже разбирают.
fn collapse(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    s.ways();
    let doors: Vec<[f32; 2]> = s.doors.iter().map(|d| s.uv([(d.0[0] + d.1[0]) / 2.0, (d.0[1] + d.1[1]) / 2.0])).collect();
    let near = |q: [f32; 2]| doors.iter().map(|d| (d[0] - q[0]).hypot(d[1] - q[1])).fold(f32::MAX, f32::min);
    let corner = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]].into_iter().max_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or([0.0, 0.0]);
    let (su, sv) = (if corner[0] > 0.0 { -1.0 } else { 1.0 }, if corner[1] > 0.0 { -1.0 } else { 1.0 });
    let far = w.min(h) * 0.55 + w.max(h) * 0.14;
    let old = s.solids.len();
    let mut n = 0;
    // Сперва крупные груды у самого угла, вокруг — осыпь.
    for (x, y) in [(1.2, 1.2), (far * 0.62, 1.0), (1.0, far * 0.62)] {
        if let Some(p) = s.any(&g.boulders) {
            let turn = s.rng.int(0, 11) as f32 * 30.0;
            n += 2 * i32::from([1.25, 1.0, 0.8].into_iter().any(|k| fallen(s, &p, [corner[0] + su * x, corner[1] + sv * y], turn, k, old)));
        }
    }
    for j in 0..8 {
        for i in 0..8 {
            let (x, y) = (0.6 + i as f32 * 0.8, 0.6 + j as f32 * 0.8);
            let edge = far * (0.85 + s.rng.random() as f32 * 0.3);
            if x.hypot(y) > edge {
                continue;
            }
            let at = [corner[0] + su * (x + s.rng.random() as f32 * 0.2), corner[1] + sv * (y + s.rng.random() as f32 * 0.2)];
            let Some(p) = s.any(&g.rubble) else { return false };
            let (turn, k) = (s.rng.int(0, 11) as f32 * 30.0, 1.0 + s.rng.random() as f32 * 0.35);
            n += i32::from(fallen(s, &p, at, turn, k, old));
        }
    }
    s.put(&g.broken, "pillar_broken", [corner[0] + su * far * 0.55, corner[1] + sv * far * 0.5], 35.0, 1.2, How::Top);
    // Инструмент — у края завала.
    for (p, slot, d) in [(&g.pickaxe, "pickaxe", 0.35f32), (&g.shovel, "shovel", 1.1)] {
        if let Some(p) = p {
            let at = [corner[0] + su * (far * 0.95 + 0.6) * (1.2 - d).max(0.2), corner[1] + sv * (far * 0.95 + 0.6) * d];
            s.put(p, slot, at, 40.0 + d * 60.0, 0.9, How::Small);
        }
    }
    let _ = s.twin(&g.prayer, "statue_figure", 0, 1.0, 0.95, How::Solid) || stash(s, &g.prayer, "statue_figure", 0.95);
    fires(s, &g.brazier, &[], 1);
    n >= 4
}

// ----- вид -----

pub(super) struct Temple;

impl Theme for Temple {
    type Gear = Gear;
    const KEY: &'static str = "temple";
    const ROLES: &'static [Row] = ROLES;
    const TALES: &'static [Row] = TALES;
    const NAMES: [&'static str; 4] = ["Вход", "Святилище", "Реликварий", "Спуск"];
    const SPARE: Scene = Scene::Niche;
    const HIDES: bool = true;
    const HOARD_FROM: usize = 6;

    fn gear(kit: &Kit, tone: &str, rng: &mut Rng) -> Gear {
        Gear::new(kit, tone, rng)
    }

    fn role(role: Role) -> Option<Scene> {
        match role {
            Role::Shrine => Some(Scene::Chapel),
            Role::Library => Some(Scene::Scriptorium),
            Role::Bedroom | Role::Barracks => Some(Scene::Dormitory),
            Role::Storage => Some(Scene::Store),
            _ => None,
        }
    }

    fn order(scenes: &[Scene], sites: &[Site]) -> f32 {
        order(scenes, sites)
    }

    fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
        passages(p, lay, sites, idea)
    }

    /// Узорная плитка — в залах службы. Пол, названный планом, главнее; вода в купели — всегда.
    fn floors(m: &mut Map, p: &Plan, rooms: &[Chamber], scenes: &[Scene]) {
        if p.style.floor.is_none() {
            let key = asset("temple_hall").key;
            let tiles = m.material_index(Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() });
            let hall = |s: Scene| matches!(s, Scene::Climax | Scene::Chapel | Scene::Font | Scene::Oracle | Scene::Rite);
            for i in (0..rooms.len()).filter(|&i| hall(scenes[i]) && p.rooms.get(i).is_none_or(|s| s.floor.is_none())) {
                if let Some(t) = tiles {
                    let (mw, mh) = (m.rooms.w, m.rooms.h);
                    m.paint(Layer::Rooms, t, &shape_mask(&rooms[i], mw, mh));
                }
            }
        }
        for i in (0..rooms.len()).filter(|&i| scenes[i] == Scene::Font) {
            fill_pool(m, &rooms[i]);
        }
    }

    fn gallery(job: &Job) -> bool {
        job.c.shape == Shape::Rect && matches!(job.scene, Scene::Climax | Scene::Chapel | Scene::Dormitory | Scene::Scriptorium | Scene::Refectory)
    }

    fn sentries(s: &mut Stage, door: Segment) -> bool {
        let g = s.g;
        [(2.35, 1.0), (2.6, 1.0), (2.2, 0.85)].into_iter().any(|(off, k)| s.flank_door(door, &g.guard, "statue_figure", off, k))
    }

    fn play(s: &mut Stage, job: &Job, kit: &Kit) {
        let ok = match job.scene {
            Scene::Entrance => {
                let gate = job.gate.or(job.doors.first().copied());
                gate.is_some_and(|d| entrance(s, d))
            }
            Scene::Climax => {
                let ok = sanctuary(s);
                if !job.stairs || exit(s, kit, true) {
                    ok
                } else {
                    s.anew();
                    s.missed += 1.0;
                    crowded(s, kit)
                }
            }
            Scene::Treasure => treasure(s, job.danger),
            Scene::Exit => exit(s, kit, false),
            Scene::Chapel => {
                chapel(s) || {
                    // Круглая или тесная комната из плана: молятся у статуи.
                    s.anew();
                    s.missed += 1.0;
                    niche(s)
                }
            }
            Scene::Font => font(s),
            Scene::Scriptorium => scriptorium(s),
            Scene::Refectory => refectory(s),
            Scene::Dormitory => dormitory(s),
            Scene::Vestry => vestry(s, job.loot >= 2),
            Scene::Oracle => oracle(s),
            Scene::Niche => niche(s),
            Scene::Store => store(s),
            Scene::Rite => rite(s),
            Scene::Pilgrims => pilgrims(s),
            Scene::Theft => theft(s),
            Scene::Collapse => collapse(s),
            // Роль плана и сцены других видов.
            _ => true,
        };
        if !ok {
            s.missed += 3.0;
        }
        if job.loot >= 2 && !s.chest {
            coffer(s, 1.15);
        }
    }

    fn litter(s: &mut Stage, side: i32, t: f32) -> bool {
        let g = s.g;
        match s.rng.int(0, 4) {
            0 | 1 => s.any(&g.urns).is_some_and(|p| s.hug(&p, "urn", side, t, 0.85, How::Solid)),
            2 => s.any(&g.heaps).is_some_and(|p| s.hug(&p, "candle_heap", side, t, 0.85, How::Solid)),
            3 => s.hug(&g.bench, "bench", side, t, 1.05, How::Solid),
            _ => s.any(&g.crates).is_some_and(|p| s.hug(&p, "crate", side, t, 1.0, How::Solid)),
        }
    }

    fn webs(scene: Scene) -> i32 {
        match scene {
            Scene::Treasure | Scene::Exit | Scene::Rite | Scene::Collapse | Scene::Store => 1,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Kind, Options};
    use crate::plan::{DungeonKind, RoomSpec};

    fn plan(seed: &str, rooms: u32) -> Plan {
        let o = Options { kind: Kind::Dungeon, seed: seed.into(), rooms, dungeon: DungeonKind::Temple, ..Options::default() };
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

    /// Комната с подписью `name`.
    fn room<'a>(m: &Map, lay: &'a Layout, name: &str) -> Option<&'a Chamber> {
        let l = m.labels.iter().find(|l| l.text.ends_with(&format!(". {name}")))?;
        lay.rooms.iter().find(|c| within(c, l.pos))
    }

    #[test]
    fn temples_repeat_by_seed_and_pass_the_map_check() {
        let mut seen: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut issues = Vec::new();
        for k in 0..40 {
            let p = plan(&format!("храм {k}"), 8 + k % 8);
            let m = built(&p);
            if k % 8 == 0 {
                assert_eq!(m.to_json(), built(&p).to_json(), "храм {k} не повторился");
            }
            for r in ROLES.iter().chain(TALES) {
                *seen.entry(r.name).or_default() += named(&m, r.name);
            }
            let tales: usize = TALES.iter().map(|r| named(&m, r.name)).sum();
            assert!(tales <= 1, "храм {k}: событий {tales}");
            assert_eq!(m.props.iter().filter(|q| q.asset.ends_with(":stairs")).count(), 1, "храм {k}: спуск один");
            issues.extend(remarks(&m).into_iter().map(|t| format!("храм {k}: {t}")));
        }
        println!("{seen:?}");
        assert!(issues.is_empty(), "{issues:#?}");
        assert!(seen.values().all(|&n| n > 0), "сцена не встречается: {seen:?}");
    }

    #[test]
    fn every_sanctuary_has_a_god_an_altar_and_steps() {
        let (mut square, mut round) = (0, 0);
        for k in 0..40 {
            let p = plan(&format!("святилище {k}"), 6 + k % 8);
            let (m, lay) = (built(&p), rooms_of(&p));
            let c = room(&m, &lay, "Святилище").unwrap_or_else(|| panic!("святилище {k}: нет главного зала"));
            for what in ["altar", "statue"] {
                assert!(m.props.iter().any(|q| q.asset.contains(what) && within(c, q.pos)), "святилище {k}: нет {what}");
            }
            let steps = |f: &Platform| f.points.iter().all(|q| q[0] >= c.r.x as f32 && q[1] >= c.r.y as f32 && q[0] <= (c.r.x + c.r.w) as f32 && q[1] <= (c.r.y + c.r.h) as f32);
            assert!(m.platforms.iter().any(steps), "святилище {k}: алтарь не на ступенях");
            *if c.shape == Shape::Rect { &mut square } else { &mut round } += 1;
        }
        assert!(square > 0 && round > 0, "прямых {square}, круглых {round}");
    }

    #[test]
    fn the_pool_of_the_font_stays_inside_the_curb() {
        let mut pools = 0;
        for k in 0..40 {
            let p = plan(&format!("купель {k}"), 10);
            let (m, lay) = (built(&p), rooms_of(&p));
            let Some(c) = room(&m, &lay, "Купель") else { continue };
            pools += 1;
            let edge = pool(c);
            let water = m.materials.iter().position(|w| w.name == "Купель").expect("вода");
            assert!(m.materials[water].still() && m.materials[water].fishless(), "купель {k}: в Foundry вода побежит, в ней заведётся рыба");
            let wet = &m.room_floor.iter().find(|f| f.material as usize == water).expect("вода налита").mask;
            let mut drops = 0;
            wet.for_each_nonzero(|i, j, _| {
                drops += 1;
                let q = [(i as f32 + 0.5) / mask::RES as f32, (j as f32 + 0.5) / mask::RES as f32];
                assert!(platform::contains(&edge, q), "купель {k}: вода за бортом у {q:?}");
            });
            assert!(drops > 0, "купель {k}: сухая");
        }
        assert!(pools > 10, "купелей {pools}");
    }

    #[test]
    fn every_room_is_lit() {
        let (mut rooms, mut dark) = (0, Vec::new());
        for k in 0..40 {
            let p = plan(&format!("огонь {k}"), 8 + k % 8);
            let m = built(&p);
            for c in &rooms_of(&p).rooms {
                let Some(l) = m.labels.iter().find(|l| within(c, l.pos)) else { continue };
                rooms += 1;
                if !m.props.iter().any(|q| (q.asset.ends_with(":brazier") || q.asset.ends_with(":campfire")) && within(c, q.pos)) {
                    dark.push(format!("огонь {k}: {}", l.text));
                }
            }
        }
        println!("комнат {rooms}, без огня {}: {dark:?}", dark.len());
        assert!(dark.len() * 25 <= rooms, "{dark:#?}");
    }

    #[test]
    fn a_scriptorium_leaves_aisles_between_the_desks() {
        // Комната 10×10: три встроенных стола в ряд встали бы стенкой от стены до стены.
        for k in [39, 3, 17, 28] {
            let mut p = plan(&format!("вслух {k}"), 14);
            (p.options.room_size, p.options.loops, p.mood) = ([5, 7], 1.0, Mood::Abandoned);
            for r in p.rooms.iter_mut().skip(1) {
                r.role = Role::Library;
            }
            let mut m = Map::new(50, 40);
            let r = crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
            assert!(m.labels.iter().any(|l| l.text.ends_with("Скрипторий")), "{k}: скриптория нет");
            assert!(!r.warnings.iter().any(|w| w.contains("тесно")), "{k}: {:?}", r.warnings);
        }
    }

    #[test]
    fn abandoned_temples_keep_their_doors_clear() {
        for k in 0..24 {
            let mut p = plan(&format!("запустение {k}"), 6 + k % 10);
            p.mood = Mood::Abandoned;
            let found = remarks(&built(&p));
            assert!(found.is_empty(), "запустение {k}: {found:#?}");
        }
    }

    #[test]
    fn tiny_temples_still_have_a_way_down() {
        for k in 0..40 {
            for size in [[14, 12], [20, 20], [30, 20]] {
                let o = Options { kind: Kind::Dungeon, seed: format!("тесно {k}"), rooms: 2, dungeon: DungeonKind::Temple, ..Options::default() };
                let p = Plan::random(&o, size);
                let mut m = Map::new(size[0], size[1]);
                crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
                let found = remarks(&m);
                assert!(found.is_empty(), "тесно {k} {size:?}: {found:#?}");
                // Одна комната — это вход, вниз из него не ведёт ничего.
                let way_down = m.props.iter().filter(|q| q.asset.ends_with(":stairs")).count();
                let rooms = m.labels.iter().filter(|l| l.text.contains(". ")).count();
                assert_eq!(way_down, usize::from(rooms > 1), "тесно {k} {size:?}: комнат {rooms}");
            }
        }
    }

    /// Имя комнаты, опасность и добыча, как их прочтёт ведущий.
    fn notes(m: &Map) -> Vec<(String, [f32; 2], i32, i32)> {
        let number = |text: &str, word: &str| text.split(word).nth(1).and_then(|t| t.trim().chars().next()).and_then(|c| c.to_digit(10)).unwrap_or(0) as i32;
        let rooms = m.labels.iter().enumerate().filter_map(|(i, l)| Some((i, l, l.text.split_once(". ")?.1)));
        rooms
            .map(|(i, l, name)| {
                let note = m.labels.get(i + 1).filter(|n| n.text.contains("добыча") || n.text.contains("опасность")).map_or("", |n| n.text.as_str());
                (name.to_string(), l.pos, number(note, "опасность"), number(note, "добыча"))
            })
            .collect()
    }

    /// Храм, где комнатам, кроме входа, роли раздаёт `role`.
    fn ordered(seed: &str, rooms: u32, role: impl Fn(usize) -> Role) -> Plan {
        let mut p = plan(seed, rooms);
        for (i, r) in p.rooms.iter_mut().enumerate().skip(1) {
            r.role = role(i);
        }
        p
    }

    fn shut_in(m: &Map, p: &Plan) -> Vec<String> {
        let edges: Vec<_> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
        let lay = rooms_of(p);
        let doors = |i: usize| lay.halls.iter().filter_map(move |h| if h.a == i { Some(h.door_a) } else if h.b == i { Some(h.door_b) } else { None }).collect::<Vec<_>>();
        (0..lay.rooms.len()).flat_map(|i| shut(m, &edges, &lay.rooms[i], &doors(i), &asset_key("stairs"))).map(|q| format!("{}: не подойти к {q:?}", p.seed)).collect()
    }

    #[test]
    fn labels_promise_only_what_lies_in_the_room() {
        let (mut rich, mut watched) = (0, 0);
        for k in 0..40 {
            let p = plan(&format!("подпись {k}"), 8 + k % 8);
            let (m, lay) = (built(&p), rooms_of(&p));
            for (name, pos, danger, loot) in notes(&m) {
                let c = lay.rooms.iter().find(|c| within(c, pos)).unwrap_or_else(|| panic!("подпись {k}: «{name}» мимо комнат"));
                if loot >= 2 {
                    rich += 1;
                    assert!(m.props.iter().any(|q| q.asset.contains("chest") && within(c, q.pos)), "подпись {k}: «{name}» — добыча {loot}, а сундука нет");
                }
                if loot >= 1 {
                    watched += 1;
                    assert!(danger >= 1, "подпись {k}: «{name}» — добыча {loot}, а стеречь некому");
                }
            }
        }
        assert!(rich > 40 && watched > rich, "с сундуком {rich}, с добычей {watched}");
    }

    #[test]
    fn labels_stay_inside_the_walls() {
        for k in 0..60 {
            let p = plan(&format!("надпись {k}"), 8 + k % 14);
            let (m, lay) = (built(&p), rooms_of(&p));
            for l in &m.labels {
                let Some(c) = lay.rooms.iter().find(|c| within(c, l.pos)) else { continue };
                let [hw, _] = l.half_extent();
                let r = c.r;
                assert!(l.pos[0] - hw > r.x as f32 && l.pos[0] + hw < (r.x + r.w) as f32, "надпись {k}: «{}» вылезла за стену", l.text);
            }
        }
    }

    #[test]
    fn a_treasury_from_the_plan_is_built_where_it_was_asked() {
        for k in 0..12 {
            let p = ordered(&format!("сокровищница {k}"), 8, |i| if i % 3 == 2 { Role::Treasure } else { Role::Auto });
            let (m, lay) = (built(&p), rooms_of(&p));
            for i in [2, 5] {
                let Some(c) = lay.rooms.get(i) else { continue };
                assert!(notes(&m).iter().any(|n| n.0 == "Реликварий" && within(c, n.1)), "сокровищница {k}: комната {i} — не реликварий");
                assert!(m.props.iter().any(|q| q.asset.contains("chest") && within(c, q.pos)), "сокровищница {k}: сундука нет");
            }
            assert!(shut_in(&m, &p).is_empty(), "{:#?}", shut_in(&m, &p));
        }
    }

    #[test]
    fn doors_grow_stronger_towards_the_depth() {
        let (mut iron, mut grate, mut vault) = (0, 0, 0);
        for k in 0..40 {
            let p = plan(&format!("дверь {k}"), 8 + k % 8);
            let (m, lay) = (built(&p), rooms_of(&p));
            let rooms = notes(&m);
            let name = |i: usize| lay.rooms.get(i).and_then(|c| rooms.iter().find(|n| within(c, n.1)));
            let hidden = |i: usize| name(i).is_some_and(|n| n.0 == "Реликварий" && n.2 == 1);
            for h in lay.halls.iter().filter(|h| h.b < lay.rooms.len()) {
                let leaf = |s: Segment| m.portals.iter().find(|d| d.center() == [(s.0[0] + s.1[0]) / 2.0, (s.0[1] + s.1[1]) / 2.0]);
                let ends = [leaf(h.door_a), leaf(h.door_b)];
                let made = |of: &str| ends.iter().flatten().any(|d| d.asset.as_ref().is_some_and(|a| a.contains(of)));
                let secret = ends.iter().flatten().any(|d| d.kind == PortalKind::Secret);
                if hidden(h.a) || hidden(h.b) {
                    vault += 1;
                    assert!(secret, "дверь {k}: спрятанный реликварий открыт");
                }
                if secret || lay.rooms[h.b].parent != Some(h.a) {
                    continue;
                }
                match name(h.b).map(|n| n.0.as_str()) {
                    Some("Святилище") => {
                        iron += 1;
                        assert!(made("door_wood_iron"), "дверь {k}: в святилище — {ends:?}");
                    }
                    Some("Реликварий") => assert!(made("door_wood_iron"), "дверь {k}: в реликварий — {ends:?}"),
                    Some("Спуск") => {
                        grate += 1;
                        assert!(made("portcullis") || made("door_bars"), "дверь {k}: к спуску — {ends:?}");
                    }
                    _ => {}
                }
            }
        }
        assert!(iron > 20 && grate > 5 && vault > 5, "кованых {iron}, решёток {grate}, тайных {vault}");
    }

    #[test]
    fn cells_keep_off_the_doors_and_off_the_round_walls() {
        let (mut stubs, mut wards, mut cots) = (0, 0, 0);
        for k in 0..30 {
            let p = ordered(&format!("кельи {k}"), 10, |_| Role::Barracks);
            let (m, lay) = (built(&p), rooms_of(&p));
            for (i, c) in lay.rooms.iter().enumerate().skip(1) {
                let inner: Vec<[f32; 4]> = m.walls.iter().flat_map(|w| w.segments()).filter(|(a, b)| within(c, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])).map(|(a, b)| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]).collect();
                let beds = m.props.iter().filter(|q| (q.asset.ends_with(":bunk") || q.asset.ends_with(":bed")) && within(c, q.pos)).count();
                if c.shape != Shape::Rect {
                    assert!(inner.is_empty(), "кельи {k}/{i}: простенки в комнате без углов");
                    assert!(beds >= 1, "кельи {k}/{i}: спать негде");
                    (wards, cots) = (wards + 1, cots + beds);
                    continue;
                }
                stubs += inner.len();
                for q in m.props.iter().filter(|q| within(c, q.pos)) {
                    let b = inked(q);
                    let solid = ["bed", "bunk", "nightstand", "brazier", "bench", "wardrobe"].iter().any(|w| q.asset.contains(w)) && !q.asset.contains("blanket");
                    assert!(!solid || inner.iter().all(|w| !cross([w[0] - 0.1, w[1] - 0.1, w[2] + 0.1, w[3] + 0.1], b, 0.1)), "кельи {k}/{i}: {} поперёк простенка", q.asset);
                }
                for h in &lay.halls {
                    for (seg, room) in [(h.door_a, h.a), (h.door_b, h.b)] {
                        if room == i {
                            let at = [(seg.0[0] + seg.1[0]) / 2.0, (seg.0[1] + seg.1[1]) / 2.0];
                            let near = [at[0] - 0.9, at[1] - 0.9, at[0] + 0.9, at[1] + 0.9];
                            assert!(!inner.iter().any(|w| cross([w[0] - 0.01, w[1] - 0.01, w[2] + 0.01, w[3] + 0.01], near, 0.0)), "кельи {k}/{i}: простенок у двери");
                        }
                    }
                }
            }
        }
        assert!(stubs > 100 && wards > 5 && cots >= wards * 3, "простенков {stubs}, спален без углов {wards}, постелей в них {cots}");
    }

    #[test]
    fn pews_face_the_altar() {
        let mut pews = 0;
        for k in 0..40 {
            let p = plan(&format!("скамьи {k}"), 10);
            let (m, lay) = (built(&p), rooms_of(&p));
            let Some(c) = room(&m, &lay, "Молельня") else { continue };
            let Some(altar) = m.props.iter().find(|q| q.asset.ends_with(":altar") && within(c, q.pos)) else { continue };
            for q in m.props.iter().filter(|q| q.asset == asset_key("pew") && within(c, q.pos)) {
                pews += 1;
                let (sn, cs) = q.rot.to_radians().sin_cos();
                // У встроенной скамьи лицо — вниз картинки.
                let face = (altar.pos[0] - q.pos[0]) * -sn + (altar.pos[1] - q.pos[1]) * cs;
                assert!(face > 0.0, "скамьи {k}: спиной к алтарю у {:?}", q.pos);
            }
        }
        assert!(pews > 40, "скамей {pews}");
    }

    fn asset_key(slot: &str) -> String {
        Palette::builtin().pick(slot).key
    }

    #[test]
    fn the_floor_of_the_plan_is_not_tiled_over() {
        let mut halls = 0;
        for k in 0..10 {
            let mut p = plan(&format!("пол {k}"), 8);
            let (m, lay) = (built(&p), rooms_of(&p));
            let tiled = |m: &Map, c: &Chamber| {
                let tiles = m.materials.iter().position(|t| matches!(&t.paint, Paint::Texture(key) if *key == asset_key("temple_hall")));
                let mut n = 0;
                for f in m.room_floor.iter().filter(|f| Some(f.material as usize) == tiles) {
                    f.mask.for_each_nonzero(|i, j, _| n += usize::from(c.has(i as i32 / mask::RES as i32, j as i32 / mask::RES as i32)));
                }
                n
            };
            let Some(i) = room(&m, &lay, "Святилище").and_then(|c| lay.rooms.iter().position(|q| q.r.x == c.r.x && q.r.y == c.r.y)) else { continue };
            halls += 1;
            assert!(tiled(&m, &lay.rooms[i]) > 0, "пол {k}: в святилище нет плитки");
            p.rooms[i].floor = Some("wood_planks".into());
            assert_eq!(tiled(&built(&p), &lay.rooms[i]), 0, "пол {k}: плитка легла на пол из плана");
        }
        assert!(halls > 5, "святилищ {halls}");
    }

    #[test]
    fn nothing_flat_peeks_from_under_the_stairs() {
        let mut seen = 0;
        for k in 0..160 {
            // В храме на две комнаты лестница встаёт прямо в святилище, рядом с ковриком.
            let mut p = plan(&format!("лестница {k}"), if k % 4 == 0 { 3 + k / 4 % 3 } else { 2 });
            p.options.room_size = [[4, 5], [4, 7]][k as usize % 2];
            let m = built(&p);
            let Some(stairs) = m.props.iter().find(|q| q.asset.ends_with(":stairs")).map(inked) else { continue };
            let under = |q: &&Prop| ["rug", "banner", "candle", "runner", "mat", "seal"].iter().any(|w| q.asset.contains(w)) && cross(inked(q), stairs, 0.1);
            let found: Vec<&str> = m.props.iter().filter(under).map(|q| q.asset.as_str()).collect();
            assert!(found.is_empty(), "лестница {k}: под ступенями {found:?}");
            seen += 1;
        }
        assert!(seen > 100, "лестниц {seen}");
    }

    #[test]
    fn what_the_plan_asked_for_is_not_tidied_away() {
        // Тесные комнаты с петлями чинятся: мелочь убирается, заказанное — нет, даже если стояло само.
        let things = ["barrel", "statue", "brazier", "crate", "pillar"];
        for k in 0..60 {
            let roles = [Role::Storage, Role::Kitchen, Role::Treasure, Role::Auto];
            let mut p = ordered(&format!("заказ {k}"), 14, |i| roles[(i + k as usize) % roles.len()]);
            (p.options.room_size, p.options.loops, p.mood) = ([4, 6], 1.0, Mood::Abandoned);
            for (i, r) in p.rooms.iter_mut().enumerate() {
                r.objects = vec![things[(i + k as usize / 4) % things.len()].into()];
            }
            let mut m = Map::new(50, 40);
            let r = crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
            for (spec, c) in p.rooms.iter().zip(&rooms_of(&p).rooms) {
                let there = m.props.iter().any(|q| q.asset.contains(&spec.objects[0]) && within(c, q.pos));
                let said = r.warnings.iter().any(|w| w.contains(&format!("комната «{}»: объект", spec.id)));
                assert!(there || said, "заказ {k}: в комнате {} нет «{}», и об этом не сказано: {:?}", spec.id, spec.objects[0], r.warnings);
            }
        }
    }

    #[test]
    fn a_row_of_barrels_shuts_off_what_stands_behind_it() {
        // Комната 8×6, двери слева и справа; за рядом бочек поперёк неё — сундук и лестница.
        let c = Chamber { r: Room { x: 2, y: 2, w: 8, h: 6 }, shape: Shape::Rect, parent: None, entry: 3, big: false };
        let doors: [Segment; 2] = [([2.0, 4.0], [2.0, 6.0]), ([10.0, 4.0], [10.0, 6.0])];
        let edges = [([2.0, 2.0], [10.0, 2.0]), ([10.0, 2.0], [10.0, 8.0]), ([10.0, 8.0], [2.0, 8.0]), ([2.0, 8.0], [2.0, 2.0])];
        let shut_by = |barrels: &[usize], chest: [f32; 2]| {
            let mut m = Map::new(14, 10);
            let mut put = |name: &str, pos: [f32; 2], size: [f32; 2]| drop_pick(&mut m, &Pick { key: format!("builtin:{name}"), size, own: false, visible: None, turn: 0.0 }, pos, 0.0, 1.0);
            for &k in barrels {
                put("barrel", [6.5, 2.5 + k as f32], [1.0, 1.0]);
            }
            put("chest", [9.4, 7.4], chest);
            put("stairs", [9.0, 2.6], [1.0, 1.0]);
            shut(&m, &edges, &c, &doors, "builtin:stairs").len()
        };
        let chest = [0.8, 0.6];
        assert_eq!(shut_by(&[], chest), 0, "пустая комната закрыта");
        assert_eq!(shut_by(&[0, 1, 2, 3, 4, 5], chest), 3, "за бочками дверь, сундук и лестница");
        assert_eq!(shut_by(&[0, 1, 3, 4, 5], chest), 0, "в ряду есть проход");
        assert_eq!(shut_by(&[0, 1, 2, 3, 4, 5], [0.8, 1.8]), 2, "гроб открывать не надо");
    }

    #[test]
    fn a_chest_is_known_by_its_file_name() {
        for yes in ["builtin:chest", "builtin:chest_open", "pack:x|textures/objects/Loot/Treasure_Chest_Wood_Red_A1_1x1.webp", "pack:x|textures/objects/Chest_Small_Wood_Dark_Open_B1_1x1.webp"] {
            assert!(is_chest(yes), "{yes}");
        }
        for no in ["builtin:crate", "pack:x|textures/objects/Chests/Crate_Wood_1x1.webp", "pack:x|textures/objects/Armor_Chest_Metal_Gray_A1_1x1.webp"] {
            assert!(!is_chest(no), "{no}");
        }
    }

    #[test]
    fn a_token_reaches_every_door_and_every_chest() {
        // Завал, стражи и мелочь не запирают ни дверь, ни сундук: роли раздал план, все — с сундуком
        // или там, где тесно.
        let roles = [Role::Treasure, Role::Storage, Role::Shrine, Role::Auto, Role::Library];
        for k in 0..40 {
            let p = if k % 2 == 0 { plan(&format!("дорога {k}"), 8 + k % 14) } else { ordered(&format!("дорога {k}"), 10, |i| roles[(i + k as usize) % roles.len()]) };
            let mut m = Map::new(50, 40);
            let r = crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let (found, said) = (shut_in(&m, &p), r.warnings.iter().any(|w| w.contains("тесно")));
            assert!(found.is_empty() || said, "{found:#?} {:?}", r.warnings);
            assert!(found.is_empty() || k % 2 == 1, "{found:#?}");
        }
    }

    #[test]
    fn a_named_room_keeps_its_name_and_role() {
        let mut p = plan("имя", 8);
        p.rooms = (0..8).map(|i| RoomSpec::new(format!("r{i}"), if i == 3 { Role::Barracks } else { Role::Auto })).collect();
        p.rooms[3].name = "Спальня послушников".into();
        let m = built(&p);
        assert_eq!(named(&m, "Спальня послушников"), 1);
        let c = &rooms_of(&p).rooms[3];
        assert!(m.props.iter().any(|q| q.asset.contains("bed") && within(c, q.pos)), "в кельях нет постелей");
    }
}
