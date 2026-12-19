//! Склеп: от замысла к сценам. Раскладку комнат даёт `dungeon.rs`, а здесь решается, что в
//! них и почему. Четыре шага, у каждого свой поток случайности — правка одного не
//! перетряхивает остальные:
//!
//! 1. **Замысел** ([`think`]): роли комнат из таблицы [`ROLES`] (вес, предел, каким комнатам
//!    подходит), добыча в пределах общего запаса, опасность — от добычи: что ценнее, то и
//!    стерегут. Набросков несколько, остаётся лучший.
//! 2. **Проходы** ([`passages`]): чем дальше от входа, тем труднее дверь; перед гробницей —
//!    два стража, спуск — за решёткой.
//! 3. **Сцены** ([`play`]): комната — не россыпь вещей, а одна сцена. Сцены сняты с принятых
//!    карт: круг саркофагов вокруг жаровни, саркофаг с четырьмя свечами и алтарь с покровом —
//!    Собор Алого монастыря, ряд саркофагов — его кладбище. Хранятся слоты («алтарь»,
//!    «свечи»), а не картинки: без паков встаёт запасное или ничего.
//! 4. **Проверка** ([`audit`]): каждая комната строится несколькими способами, лучшие
//!    собираются в карту, карта идёт через ту же проверку, что и в окне «Проверка»; комната
//!    с замечанием берёт следующий вариант.

use super::*;
use crate::check;
use std::collections::VecDeque;

// ----- таблица -----

/// Что за сцена в комнате.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scene {
    Entrance,
    Climax,
    Treasure,
    Exit,
    Tomb,
    Catacomb,
    Ossuary,
    Chapel,
    Ancestors,
    Embalm,
    Looters,
    Rite,
    Store,
    /// Роль из плана, для которой у склепа своей сцены нет.
    Plan(Role),
}

/// Что известно о комнате до выбора роли.
struct Site {
    area: i32,
    short: i32,
    long: i32,
    rect: bool,
    /// Сколько выходов.
    ways: usize,
    /// 0 — вход, 1 — самая дальняя комната.
    depth: f32,
    /// Соседи через коридоры.
    near: Vec<usize>,
}

/// Строка таблицы ролей.
struct Row {
    scene: Scene,
    name: &'static str,
    weight: f32,
    /// Не больше стольких на карту.
    most: usize,
    /// Добыча: от и до.
    loot: [i32; 2],
    /// Множитель веса по комнате, 0 — сюда нельзя.
    fit: fn(&Site) -> f32,
}

const fn row(scene: Scene, name: &'static str, weight: f32, most: usize, loot: [i32; 2], fit: fn(&Site) -> f32) -> Row {
    Row { scene, name, weight, most, loot, fit }
}

fn yes_if(ok: bool) -> f32 {
    if ok { 1.0 } else { 0.0 }
}

const ROLES: &[Row] = &[
    row(Scene::Tomb, "Усыпальница", 3.0, 3, [1, 2], |s| if s.short >= 5 { 1.0 } else { 0.4 }),
    row(Scene::Catacomb, "Катакомба", 2.4, 3, [0, 1], |s| yes_if(s.rect) * if s.long >= 8 { 2.0 } else { 1.0 }),
    row(Scene::Ossuary, "Оссуарий", 1.6, 2, [0, 1], |s| yes_if(s.area <= 70) * if s.ways == 1 { 1.6 } else { 0.8 }),
    row(Scene::Chapel, "Часовня", 2.2, 1, [1, 1], |s| yes_if(s.rect && s.short >= 5 && s.long >= 6)),
    row(Scene::Ancestors, "Галерея предков", 0.9, 1, [0, 1], |s| yes_if(s.rect && s.short >= 5 && s.long >= 7) * if s.ways >= 2 { 1.5 } else { 0.7 }),
    row(Scene::Embalm, "Бальзамировочная", 1.8, 1, [1, 1], |s| yes_if(s.short >= 5 && s.area <= 80)),
    row(Scene::Store, "Кладовая", 0.8, 1, [0, 1], |s| yes_if(s.area <= 45)),
];

/// Что случилось в склепе: не больше одного на карту, и не в каждом.
const TALES: &[Row] = &[
    // Грабители дошли не до конца: стоянка на полпути.
    row(Scene::Looters, "Лагерь грабителей", 1.0, 1, [1, 2], |s| yes_if(s.short >= 6 && s.area >= 42 && (0.15..0.85).contains(&s.depth))),
    // Осквернённый зал — в глубине.
    row(Scene::Rite, "Осквернённый зал", 1.0, 1, [1, 2], |s| yes_if(s.short >= 5 && s.area >= 30 && s.depth >= 0.4) * if s.ways == 1 { 2.0 } else { 1.0 }),
];

fn name_of(scene: Scene) -> &'static str {
    match scene {
        Scene::Entrance => "Вход",
        Scene::Climax => "Гробница",
        Scene::Treasure => "Тайник",
        Scene::Exit => "Спуск",
        Scene::Plan(_) => "",
        _ => ROLES.iter().chain(TALES).find(|r| r.scene == scene).map_or("", |r| r.name),
    }
}

// ----- замысел -----

/// Чем закрыт проход.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gate {
    Open,
    Wood,
    Iron,
    Grate,
    Secret,
}

struct Idea {
    scenes: Vec<Scene>,
    /// Добыча и опасность комнат, 0–3.
    loot: Vec<i32>,
    danger: Vec<i32>,
    /// Тайник за тайной дверью.
    hidden: bool,
}

/// Комнаты по коридорам: соседи, выходы, глубина. Тайные ходы в глубину не идут: игроки
/// о них не знают.
fn survey(lay: &Layout) -> Vec<Site> {
    let n = lay.rooms.len();
    let mut near = vec![Vec::new(); n];
    let mut ways = vec![0; n];
    let mut plain = vec![Vec::new(); n];
    for h in &lay.halls {
        ways[h.a] += 1;
        if h.b >= n {
            continue;
        }
        ways[h.b] += 1;
        near[h.a].push(h.b);
        near[h.b].push(h.a);
        if !h.secret {
            plain[h.a].push(h.b);
            plain[h.b].push(h.a);
        }
    }
    let mut dist = vec![usize::MAX; n];
    dist[0] = 0;
    let mut todo = VecDeque::from([0]);
    while let Some(i) = todo.pop_front() {
        for &j in &plain[i] {
            if dist[j] == usize::MAX {
                dist[j] = dist[i] + 1;
                todo.push_back(j);
            }
        }
    }
    let far = dist.iter().filter(|d| **d != usize::MAX).max().copied().unwrap_or(0).max(1);
    ways[0] += 1;
    lay.rooms
        .iter()
        .zip(near)
        .enumerate()
        .map(|(i, (c, near))| {
            let (w, h) = (c.r.w, c.r.h);
            Site { area: w * h, short: w.min(h), long: w.max(h), rect: c.shape == super::Shape::Rect, ways: ways[i], depth: dist[i].min(far) as f32 / far as f32, near }
        })
        .collect()
}

/// Случайная из строк по весам; все нули — `None`.
fn draw(rng: &mut Rng, weights: &[f32]) -> Option<usize> {
    let sum: f32 = weights.iter().sum();
    if sum <= 0.0 {
        return None;
    }
    let mut x = rng.random() as f32 * sum;
    weights.iter().position(|w| {
        x -= w;
        *w > 0.0 && x < 0.0
    })
}

/// Комнаты, чья роль известна до раздачи: вход, главный зал, спуск, тайник и то, что
/// назвал план.
fn settled(p: &Plan, marks: &Marks, n: usize) -> Vec<Option<Scene>> {
    let mut fixed: Vec<Option<Scene>> = vec![None; n];
    fixed[0] = Some(Scene::Entrance);
    for (at, scene) in [(marks.climax, Scene::Climax), (marks.exit, Scene::Exit), (marks.treasure, Scene::Treasure)] {
        if let Some(i) = at {
            fixed[i] = Some(scene);
        }
    }
    for (i, spec) in p.rooms.iter().enumerate().take(n) {
        match spec.role {
            Role::Auto => {}
            Role::Entrance => fixed[i] = Some(Scene::Entrance),
            Role::Exit => fixed[i] = Some(Scene::Exit),
            Role::Treasure => fixed[i] = Some(Scene::Treasure),
            Role::Shrine => fixed[i] = Some(Scene::Chapel),
            Role::Storage => fixed[i] = Some(Scene::Store),
            r => fixed[i] = Some(Scene::Plan(r)),
        }
    }
    fixed
}

/// Роли, добыча и опасность. Набросков — сорок, остаётся лучший: разные комнаты рядом,
/// добычи не больше запаса. `suits` — насколько сцена встаёт в комнату `i`
/// (пробная постройка): часовня без места под скамьи часовней не будет.
fn think(p: &Plan, sites: &[Site], mut fixed: Vec<Option<Scene>>, secret: bool, suits: &dyn Fn(usize, Scene) -> f32) -> Idea {
    let n = sites.len();
    // Что случилось — одно на все наброски.
    let mut tale = Rng::new(&format!("{}/crypt/tale", p.seed));
    if n >= 6 && tale.chance(0.75) {
        let first = tale.int(0, TALES.len() as i32 - 1) as usize;
        for k in 0..TALES.len() {
            let t = &TALES[(first + k) % TALES.len()];
            let w: Vec<f32> = (0..n).map(|i| if fixed[i].is_none() { (t.fit)(&sites[i]) * suits(i, t.scene) } else { 0.0 }).collect();
            if let Some(i) = draw(&mut tale, &w) {
                fixed[i] = Some(t.scene);
                break;
            }
        }
    }
    // Запас добычи на обычные комнаты: склеп не лавка.
    let budget = (n as f32 * 0.6).round() as i32;
    // Пределы таблицы — на дюжину комнат; в большом склепе их больше.
    let most = |row: &Row| row.most * n.div_ceil(14);
    let mut best: Option<(f32, Idea)> = None;
    for k in 0..40 {
        let mut rng = Rng::new(&format!("{}/crypt/idea/{k}", p.seed));
        let mut scenes = fixed.clone();
        let mut used = [0usize; ROLES.len()];
        for s in scenes.iter().flatten() {
            if let Some(r) = ROLES.iter().position(|r| r.scene == *s) {
                used[r] += 1;
            }
        }
        // Сперва большие комнаты: часовне и галерее нужны они, катакомбе всё равно.
        let mut order: Vec<usize> = (0..n).filter(|&i| fixed[i].is_none()).collect();
        order.sort_by(|&a, &b| sites[b].area.cmp(&sites[a].area).then(a.cmp(&b)));
        for i in order {
            let w: Vec<f32> = ROLES
                .iter()
                .enumerate()
                .map(|(r, row)| {
                    if used[r] >= most(row) {
                        return 0.0;
                    }
                    let twin = sites[i].near.iter().any(|&j| scenes[j] == Some(row.scene));
                    row.weight * (row.fit)(&sites[i]) * suits(i, row.scene) * 0.45f32.powi(used[r] as i32) * if twin { 0.1 } else { 1.0 }
                })
                .collect();
            let r = draw(&mut rng, &w);
            if let Some(r) = r {
                used[r] += 1;
            }
            scenes[i] = Some(r.map_or(Scene::Ossuary, |r| ROLES[r].scene));
        }
        let scenes: Vec<Scene> = scenes.into_iter().map(|s| s.unwrap_or(Scene::Ossuary)).collect();
        let mut loot: Vec<i32> = scenes
            .iter()
            .map(|s| match s {
                Scene::Climax | Scene::Treasure => 3,
                s => ROLES.iter().chain(TALES).find(|r| r.scene == *s).map_or(0, |r| rng.int(r.loot[0], r.loot[1])),
            })
            .collect();
        let plain = |i: usize| !matches!(scenes[i], Scene::Climax | Scene::Treasure);
        // Лишнее снимается с ближних к входу: ценное лежит глубже.
        let mut shallow: Vec<usize> = (0..n).filter(|&i| plain(i)).collect();
        shallow.sort_by(|&a, &b| sites[a].depth.total_cmp(&sites[b].depth).then(a.cmp(&b)));
        let mut sum: i32 = shallow.iter().map(|&i| loot[i]).sum();
        for &i in &shallow {
            while sum > budget && loot[i] > 0 {
                loot[i] -= 1;
                sum -= 1;
            }
        }
        let hidden = secret && rng.chance(0.5);
        // Опасность — от добычи; изредка стерегут пустое.
        let danger: Vec<i32> = (0..n)
            .map(|i| match scenes[i] {
                Scene::Entrance | Scene::Plan(_) => 0,
                Scene::Climax => 3,
                // Тайник за тайной дверью сам себя прячет.
                Scene::Treasure => if hidden { 1 } else { 3 },
                Scene::Exit => 1,
                _ => (loot[i] + i32::from(rng.chance(0.2))).min(3),
            })
            .collect();
        let twins = (0..n).flat_map(|i| sites[i].near.iter().map(move |&j| (i, j))).filter(|&(i, j)| i < j && scenes[i] == scenes[j]).count();
        let kinds = ROLES.iter().filter(|r| scenes.contains(&r.scene)).count();
        let crowd: usize = used.iter().map(|u| u.saturating_sub(2)).sum();
        // Сколько сцен не встаёт в свои комнаты: вдвое реже — полбалла долой.
        let cramped: f32 = (0..n).filter(|&i| fixed[i].is_none()).map(|i| (-suits(i, scenes[i]).max(1e-3).log2()).clamp(0.0, 6.0)).sum();
        let score = kinds as f32 - 0.5 * cramped - 4.0 * twins as f32 - 1.5 * crowd as f32 - 0.5 * (budget - sum).abs() as f32;
        if best.as_ref().is_none_or(|b| score > b.0 + 1e-4) {
            best = Some((score, Idea { scenes, loot, danger, hidden }));
        }
    }
    best.map(|b| b.1).unwrap_or(Idea { scenes: vec![Scene::Entrance; n], loot: vec![0; n], danger: vec![0; n], hidden: false })
}

// ----- проходы -----

/// Чем закрыт каждый коридор: у `a` и у `b`. С глубиной дверь крепче.
fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
    let n = sites.len();
    lay.halls
        .iter()
        .enumerate()
        .map(|(k, h)| {
            let mut rng = Rng::new(&format!("{}/crypt/hall/{k}", p.seed));
            if h.b >= n {
                // Второй вход: тайная дверь — у края карты.
                return [Gate::Open, Gate::Open];
            }
            let child = lay.rooms[h.b].parent == Some(h.a);
            let to = |s: Scene| child && idea.scenes[h.b] == s;
            // Спрятанный тайник закрыт со всех сторон: кольцевой коридор входит в него так же
            // тайно, как и главный, иначе прятать нечего.
            let vault = |i: usize| idea.hidden && idea.scenes[i] == Scene::Treasure;
            if vault(h.a) && !h.secret {
                return [Gate::Secret, Gate::Open];
            }
            if h.secret || vault(h.b) {
                // С одной стороны тайная, с другой коридор виден.
                return [Gate::Open, Gate::Secret];
            }
            if to(Scene::Climax) {
                return [Gate::Iron, Gate::Open];
            }
            if to(Scene::Exit) {
                return [Gate::Open, Gate::Grate];
            }
            let deep = sites[h.a].depth.max(sites[h.b].depth);
            let x = rng.random();
            let g = if deep < 0.34 {
                if x < 0.35 { Gate::Wood } else { Gate::Open }
            } else if deep < 0.67 {
                if x < 0.55 { Gate::Wood } else if x < 0.75 { Gate::Iron } else { Gate::Open }
            } else if x < 0.65 {
                Gate::Iron
            } else if x < 0.85 {
                Gate::Wood
            } else {
                Gate::Open
            };
            [Gate::Open, g]
        })
        .collect()
}

// ----- набор вещей -----

/// Вещи склепа: по одному-двум вариантам на слот, одни на все комнаты. Нет ни своего, ни
/// встроенного — `None`, и сцена обходится без них.
struct Gear {
    sarcophagus: Pick,
    cracked: Pick,
    open: Option<Pick>,
    lid: Option<Pick>,
    coffins: Vec<Pick>,
    coffin_open: Option<Pick>,
    mummy: Option<Pick>,
    shroud: Option<Pick>,
    urns: Vec<Pick>,
    candle: Option<Pick>,
    bones: Vec<Pick>,
    skull: Option<Pick>,
    altar: Pick,
    cloth: Option<Pick>,
    banner: Option<Pick>,
    pew: Pick,
    statue: Pick,
    pillar: Pick,
    broken: Pick,
    brazier: Pick,
    chest: Pick,
    chest_open: Pick,
    coins: Vec<Pick>,
    hoard: Option<Pick>,
    circle: Option<Pick>,
    book: Option<Pick>,
    fire: Pick,
    bedrolls: Vec<Pick>,
    pickaxe: Option<Pick>,
    shovel: Option<Pick>,
    crates: Vec<Pick>,
    shelf: Option<Pick>,
    rubble: Vec<Pick>,
    doors: [Pick; 3],
}

impl Gear {
    fn new(kit: &Kit, tone: &str, rng: &mut Rng) -> Self {
        // Ткань одного цвета на весь склеп: покров алтаря и знамя. Огонь — живой, изредка мёртвый.
        let dye = pick(rng, &["red", "purple", "black"]);
        let fire = pick(rng, &["orange", "orange", "orange", "orange", "green", "blue"]);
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
        // Встроенных гробов нет: алтарная плита и сундук, вытянутые в рост человека.
        let long = |name: &str, w: f32, h: f32| Pick { size: [w, h], own: true, visible: Some([-w * 0.46, -h * 0.46, w * 0.46, h * 0.46]), ..Palette::builtin_pick(name) };
        let sarcophagus = opt("sarcophagus_whole").unwrap_or_else(|| long("altar", 1.1, 2.1));
        let coffins = some("coffin_closed", 2);
        let dyed = |slot: &str| (!missing(slot)).then(|| asset_toned(slot, dye));
        Gear {
            cracked: opt("sarcophagus_cracked").unwrap_or_else(|| sarcophagus.clone()),
            sarcophagus,
            open: opt("sarcophagus_open"),
            lid: opt("sarcophagus_lid"),
            coffins: if coffins.is_empty() { vec![long("chest", 0.8, 1.8)] } else { coffins },
            coffin_open: opt("coffin_open"),
            mummy: opt("mummy"),
            shroud: opt("shroud"),
            urns: some("urn", 3),
            candle: opt("candle"),
            bones: {
                let v = some("bones", 4);
                if v.is_empty() { vec![kit.bones.clone()] } else { v }
            },
            skull: opt("skull"),
            altar: kit.altar.clone(),
            banner: dyed("banner_large"),
            cloth: dyed("altar_runner"),
            pew: asset(or("pew", "bench")),
            statue: kit.statue.clone(),
            pillar: kit.pillar.clone(),
            broken: kit.broken.clone(),
            brazier: if missing("brazier_lit") { kit.brazier.clone() } else { asset_toned("brazier_lit", fire) },
            chest: kit.chest.clone(),
            chest_open: asset("chest_open"),
            coins: some("coins", 3),
            hoard: opt("treasure"),
            circle: opt("magic_circle"),
            book: opt("lectern"),
            fire: asset("campfire"),
            bedrolls: some("bedroll", 2),
            pickaxe: opt("pickaxe"),
            shovel: opt("shovel"),
            crates: some("crate_plain", 2),
            shelf: opt("shelf_bare"),
            rubble: some(if missing("rubble_heap") { "rubble" } else { "rubble_heap" }, 6),
            doors: [asset("door_wood"), kit.door.clone(), asset(or("portcullis", "door_metal"))],
        }
    }
}

// ----- площадка сцены -----

/// Как вещь занимает место.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Мебель: не на другой мебели и не в проходе.
    Solid,
    /// Мелочь на полу: место не держит, но на чужое не ложится.
    Small,
    /// Лежит на другой вещи или плоско на полу.
    Top,
}

/// Комната, в которой ставят сцену. Свои оси: `u` — вдоль дальней стены `back`, `v` — от
/// неё к зрителю, в клетках. Сцена описана так, будто дальняя стена вверху.
struct Stage<'a> {
    m: &'a mut Map,
    sp: Spots,
    rng: Rng,
    g: &'a Gear,
    c: &'a Chamber,
    doors: Vec<Segment>,
    back: i32,
    /// Клетки, которые сцена не занимает: у дверей и на пути между ними.
    kept: Vec<(i32, i32)>,
    /// Рамки того, что уже стоит.
    solids: Vec<[f32; 4]>,
    /// Рисунок на полу и возвышение: ходить можно, ставить мебель — нет.
    flats: Vec<[f32; 4]>,
    /// Что главное не встало.
    missed: f32,
    /// Сундук стоит — закрытый или вскрытый.
    chest: bool,
    /// Куда ещё нужен путь от двери: клетки схода с лестницы.
    goal: Vec<(i32, i32)>,
}

/// Углы видимой части от середины холста и их рамка.
fn outline(p: &Pick, slot: &str, rot: f32, scale: f32) -> ([[f32; 2]; 4], [f32; 4]) {
    let [l, t, r, b] = bounds(p, slot, 0.0, scale);
    let (s, c) = rot.to_radians().sin_cos();
    let q = [[l, t], [r, t], [r, b], [l, b]].map(|[x, y]| [x * c - y * s, x * s + y * c]);
    let f = |i: usize, g: fn(f32, f32) -> f32| q.iter().map(|v| v[i]).reduce(g).unwrap_or(0.0);
    (q, [f(0, f32::min), f(1, f32::min), f(0, f32::max), f(1, f32::max)])
}

/// Расстояние от точки до отрезка двери.
fn away(q: [f32; 2], (a, b): Segment) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (q[0] - a[0] - dx * t).hypot(q[1] - a[1] - dy * t)
}

/// Рамки пересекаются глубже, чем на `by`.
fn cross(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a[2].min(b[2]) - a[0].max(b[0]) > by && a[3].min(b[3]) - a[1].max(b[1]) > by
}

/// Видимая рамка стоящей вещи при любом повороте.
fn box_of(q: &Prop) -> [f32; 4] {
    let seen = PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.seen(&q.asset)));
    let visible = seen.map(|[l, t, r, b]| [l * q.size[0], t * q.size[1], r * q.size[0], b * q.size[1]]);
    let p = Pick { key: q.asset.clone(), size: q.size, own: true, visible, turn: 0.0 };
    let (_, b) = outline(&p, "", q.rot, q.scale);
    [q.pos[0] + b[0], q.pos[1] + b[1], q.pos[0] + b[2], q.pos[1] + b[3]]
}

/// Сторона комнаты, на которой дверь.
fn side_of(c: &Chamber, seg: Segment) -> i32 {
    let r = c.r;
    let mid = [(seg.0[0] + seg.1[0]) / 2.0, (seg.0[1] + seg.1[1]) / 2.0];
    if seg.0[1] == seg.1[1] { if (mid[1] - r.y as f32).abs() < (mid[1] - (r.y + r.h) as f32).abs() { 0 } else { 2 } } else if (mid[0] - (r.x + r.w) as f32).abs() < (mid[0] - r.x as f32).abs() { 1 } else { 3 }
}

impl<'a> Stage<'a> {
    fn new(m: &'a mut Map, g: &'a Gear, c: &'a Chamber, doors: Vec<Segment>, back: i32, rng: Rng) -> Self {
        let mut sp = Spots::new(m);
        let r = c.r;
        // Вне формы комнаты — скала; кольцо вокруг — чтобы крупное не вылезло за стену.
        for y in r.y - 1..=r.y + r.h {
            for x in r.x - 1..=r.x + r.w {
                if !c.whole(x, y) {
                    sp.block(x, y, 1, 1);
                }
            }
        }
        // У двери свободно: её ширина на две клетки вглубь.
        let mut kept = Vec::new();
        for &d in &doors {
            let (x, y) = (d.0[0] as i32, d.0[1] as i32);
            for k in 0..2 {
                for j in 0..2 {
                    kept.push(match side_of(c, d) {
                        0 => (x + k, y + j),
                        2 => (x + k, y - 1 - j),
                        1 => (x - 1 - j, y + k),
                        _ => (x + j, y + k),
                    });
                }
            }
        }
        Stage { m, sp, rng, g, c, doors, back, kept, solids: Vec::new(), flats: Vec::new(), missed: 0.0, chest: false, goal: Vec::new() }
    }

    /// Та же комната с чистого листа: всё поставленное с этих номеров убрано.
    fn anew(self, props: usize, platforms: usize) -> Self {
        let Stage { m, rng, g, c, doors, back, .. } = self;
        m.props.truncate(props);
        m.platforms.truncate(platforms);
        Stage::new(m, g, c, doors, back, rng)
    }

    /// Ширина дальней стены и глубина комнаты.
    fn along(&self) -> f32 {
        if self.back % 2 == 0 { self.c.r.w as f32 } else { self.c.r.h as f32 }
    }

    fn deep(&self) -> f32 {
        if self.back % 2 == 0 { self.c.r.h as f32 } else { self.c.r.w as f32 }
    }

    /// Точка карты по осям сцены — и обратно.
    fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let r = self.c.r;
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        match self.back {
            0 => [x + u, y + v],
            1 => [x + w - v, y + u],
            2 => [x + w - u, y + h - v],
            _ => [x + v, y + h - u],
        }
    }

    fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        let r = self.c.r;
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        match self.back {
            0 => [p[0] - x, p[1] - y],
            1 => [p[1] - y, x + w - p[0]],
            2 => [x + w - p[0], y + h - p[1]],
            _ => [y + h - p[1], p[0] - x],
        }
    }

    fn turn(&self, p: &Pick, local: f32) -> f32 {
        (self.back as f32 * 90.0 + local + p.turn).rem_euclid(360.0)
    }

    /// Где встанет середина холста и рамка вещи, чья видимая середина — в `u, v`.
    /// `None` — не влезает в форму комнаты.
    fn seat(&self, p: &Pick, slot: &str, uv: [f32; 2], local: f32, scale: f32) -> Option<([f32; 2], [f32; 4])> {
        let rot = self.turn(p, local);
        let (q, b) = outline(p, slot, rot, scale);
        let at = self.at(uv[0], uv[1]);
        let pos = [at[0] - (b[0] + b[2]) / 2.0, at[1] - (b[1] + b[3]) / 2.0];
        q.iter().all(|v| self.c.inside([pos[0] + v[0], pos[1] + v[1]], 0.15)).then_some((pos, [pos[0] + b[0], pos[1] + b[1], pos[0] + b[2], pos[1] + b[3]]))
    }

    /// Место свободно: ни проход, ни чужая вещь.
    fn clear(&self, b: [f32; 4]) -> bool {
        !self.solids.iter().any(|s| cross(*s, b, 0.03)) && !self.kept.iter().any(|&(x, y)| cross([x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], b, 0.12))
    }

    /// Вещь видимой серединой в `u, v`, повёрнутая на `local` от дальней стены.
    fn put(&mut self, p: &Pick, slot: &str, uv: [f32; 2], local: f32, scale: f32, how: How) -> bool {
        let Some((pos, b)) = self.seat(p, slot, uv, local, scale) else { return false };
        // Статуе — воздух вокруг: впритык к жаровне она читается одним пятном.
        let air = if slot == "statue_figure" { 0.08 } else { 0.0 };
        if how != How::Top && !self.clear([b[0] - air, b[1] - air, b[2] + air, b[3] + air]) || how == How::Solid && self.flats.iter().any(|f| cross(*f, b, 0.03)) {
            return false;
        }
        let rot = self.turn(p, local);
        let (w, h) = (p.size[0] * scale, p.size[1] * scale);
        if how == How::Solid && w * h >= 1.0 {
            // Та же мера, что у проверки «Двери»: крупное от створа — на свою полуширину.
            let reach = 0.52 + 0.4 * w.min(h);
            if self.doors.iter().any(|d| away(pos, *d) < reach) {
                return false;
            }
        }
        if how == How::Solid {
            // Наискось рамка шире самой вещи.
            let k = if rot % 90.0 == 0.0 { 0.0 } else { 0.14 };
            let (dx, dy) = ((b[2] - b[0]) * k, (b[3] - b[1]) * k);
            self.solids.push([b[0] + dx, b[1] + dy, b[2] - dx, b[3] - dy]);
        }
        drop_pick(self.m, p, pos, rot, scale);
        self.chest |= slot == "chest" || slot == "chest_open";
        // Свеча, золото и кости маленькие, но ставить на них сундук или урну нельзя.
        if how == How::Small {
            self.flats.push(b);
        }
        true
    }

    /// Спиной к стене `side` (0 — дальняя, 1 — правая, 2 — ближняя, 3 — левая) в `t` клетках
    /// от её начала; у кривой стены отступает внутрь.
    fn hug(&mut self, p: &Pick, slot: &str, side: i32, t: f32, scale: f32, how: How) -> bool {
        let (_, b) = outline(p, slot, p.turn, scale);
        let half = (b[3] - b[1]) / 2.0;
        // Первое место, где вещь входит в форму комнаты: занято — дальше не ищем.
        for k in 0..50 {
            let v = WALL_GAP + half + k as f32 * 0.05;
            let uv = match side {
                0 => [t, v],
                1 => [self.along() - v, t],
                2 => [t, self.deep() - v],
                _ => [v, t],
            };
            if self.seat(p, slot, uv, side as f32 * 90.0, scale).is_some() {
                return self.put(p, slot, uv, side as f32 * 90.0, scale, how);
            }
        }
        false
    }

    /// Спиной к круглой стене: `deg` — направление от середины, 0 — к дальней стене.
    fn rim(&mut self, p: &Pick, slot: &str, deg: f32, local: f32, scale: f32, how: How) -> Option<f32> {
        let mid = [self.along() / 2.0, self.deep() / 2.0];
        let (sn, cs) = deg.to_radians().sin_cos();
        let far = mid[0].max(mid[1]) * 1.1;
        for k in 0..80 {
            let r = far - k as f32 * 0.05;
            let uv = [mid[0] + sn * r, mid[1] - cs * r];
            if r > 0.0 && self.seat(p, slot, uv, deg + local, scale).is_some() {
                return self.put(p, slot, uv, deg + local, scale, how).then_some(r);
            }
        }
        None
    }

    fn mark(&self) -> [usize; 3] {
        [self.m.props.len(), self.solids.len(), self.flats.len()]
    }

    fn undo(&mut self, to: [usize; 3]) {
        self.m.props.truncate(to[0]);
        self.solids.truncate(to[1]);
        self.flats.truncate(to[2]);
    }

    /// Пара зеркально: у дальней или ближней стены — в `t` от обоих углов, у боковых —
    /// напротив друг друга. Обе или ни одной.
    fn twin(&mut self, p: &Pick, slot: &str, side: i32, t: f32, scale: f32, how: How) -> bool {
        let to = self.mark();
        let (a, b) = if side % 2 == 0 { ((side, t), (side, self.along() - t)) } else { ((1, t), (3, t)) };
        if self.hug(p, slot, a.0, a.1, scale, how) && self.hug(p, slot, b.0, b.1, scale, how) {
            return true;
        }
        self.undo(to);
        false
    }

    /// Пара по сторонам двери, у её стены.
    fn flank_door(&mut self, seg: Segment, p: &Pick, slot: &str, off: f32, scale: f32) -> bool {
        let side = (side_of(self.c, seg) - self.back).rem_euclid(4);
        let uv = self.uv([(seg.0[0] + seg.1[0]) / 2.0, (seg.0[1] + seg.1[1]) / 2.0]);
        let t = if side % 2 == 0 { uv[0] } else { uv[1] };
        let to = self.mark();
        if self.hug(p, slot, side, t - off, scale, How::Solid) && self.hug(p, slot, side, t + off, scale, How::Solid) {
            return true;
        }
        self.undo(to);
        false
    }

    /// Свободный путь между всеми дверями (и до `goal`): клетки уходят в `kept`. Зовётся, когда
    /// главное уже стоит. `false` — где-то пути нет.
    fn ways(&mut self) -> bool {
        let r = self.c.r;
        let idx = |x: i32, y: i32| ((y - r.y) * r.w + x - r.x) as usize;
        let open = |s: &Self, x: i32, y: i32| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h && s.c.whole(x, y) && !s.solids.iter().any(|b| cross(*b, [x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], 0.1));
        // Первые клетки в `kept` — у дверей, по четыре; дальше — пути прошлых вызовов.
        let mut ends: Vec<Vec<(i32, i32)>> = self.kept.chunks(4).take(self.doors.len()).map(|k| k.to_vec()).collect();
        if !self.goal.is_empty() {
            ends.push(self.goal.clone());
        }
        let mut all = true;
        for pair in ends.windows(2) {
            let mut from: Vec<Option<(i32, i32)>> = vec![None; (r.w * r.h) as usize];
            let mut todo: VecDeque<(i32, i32)> = VecDeque::new();
            for &(x, y) in &pair[0] {
                if open(self, x, y) {
                    from[idx(x, y)] = Some((x, y));
                    todo.push_back((x, y));
                }
            }
            let mut end = None;
            while let Some((x, y)) = todo.pop_front() {
                if pair[1].contains(&(x, y)) {
                    end = Some((x, y));
                    break;
                }
                for (i, j) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                    if open(self, i, j) && from[idx(i, j)].is_none() {
                        from[idx(i, j)] = Some((x, y));
                        todo.push_back((i, j));
                    }
                }
            }
            let Some(mut at) = end else {
                self.missed += 4.0;
                all = false;
                continue;
            };
            while let Some(prev) = from[idx(at.0, at.1)].filter(|q| *q != at) {
                if !self.kept.contains(&at) {
                    self.kept.push(at);
                }
                at = prev;
            }
        }
        all
    }

    /// Отдать место помощникам на клетках (`Spots`): занятое, проход, возвышение и место у
    /// дверей — закрыто. До створа они не меряют, поэтому у двери закрыта та же полоса 4×2,
    /// что у остальных подземелий, а не только сама дверь.
    fn to_cells(&mut self) {
        for d in &self.doors {
            super::block_door(&mut self.sp, self.c, *d);
        }
        for &(x, y) in &self.kept {
            self.sp.block(x, y, 1, 1);
        }
        let r = self.c.r;
        let wide = |b: &&[f32; 4]| (b[2] - b[0]) * (b[3] - b[1]) >= 1.0;
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                if self.solids.iter().chain(self.flats.iter().filter(wide)).any(|b| cross(*b, [x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], 0.1)) {
                    self.sp.block(x, y, 1, 1);
                }
            }
        }
    }

    /// Забрать поставленное помощниками с номера `from`.
    fn from_cells(&mut self, from: usize) {
        let boxes: Vec<[f32; 4]> = self.m.props[from..].iter().map(box_of).collect();
        self.solids.extend(boxes);
    }

    fn any(&mut self, of: &[Pick]) -> Option<Pick> {
        (!of.is_empty()).then(|| of[self.rng.int(0, of.len() as i32 - 1) as usize].clone())
    }

    /// Доля пола под вещами.
    fn cover(&self) -> f32 {
        let a: f32 = self.solids.iter().chain(&self.flats).map(|b| (b[2] - b[0]) * (b[3] - b[1])).sum();
        a / (self.c.r.w * self.c.r.h) as f32
    }
}

// ----- сцены -----

/// Одна свеча у `u, v`.
fn candle(s: &mut Stage, u: f32, v: f32, how: How) -> bool {
    let g = s.g;
    let turn = s.rng.int(0, 3) as f32 * 90.0;
    g.candle.as_ref().is_some_and(|p| s.put(p, "candle", [u, v], turn, 0.42, how))
}

/// Саркофаг: целый или вскрытый — крышка сдвинута и стоит рядом, внутри пусто.
fn sarcophagus(s: &mut Stage, uv: [f32; 2], local: f32, scale: f32, opened: bool) -> bool {
    let g = s.g;
    if let (true, Some(open)) = (opened, g.open.as_ref()) {
        if !s.put(open, "sarcophagus_open", uv, local, scale, How::Solid) {
            return false;
        }
        if let Some(lid) = &g.lid {
            // С той стороны, где есть место.
            let (sn, cs) = local.to_radians().sin_cos();
            for k in [0.78, -0.78] {
                if s.put(lid, "sarcophagus_lid", [uv[0] + cs * k * scale, uv[1] + sn * k * scale], local + 6.0 * k.signum(), scale, How::Small) {
                    if let Some(b) = s.m.props.last().map(box_of) {
                        s.solids.push(b);
                    }
                    break;
                }
            }
        }
        return true;
    }
    let p = if s.rng.chance(0.14) { &g.cracked } else { &g.sarcophagus };
    s.put(p, "sarcophagus", uv, local, scale, How::Solid)
}

/// Кости у `u, v` — мелочью, если есть место.
fn spill(s: &mut Stage, u: f32, v: f32) {
    let g = s.g;
    if let Some(b) = s.any(&g.bones) {
        let (du, dv) = (s.rng.random() as f32 - 0.5, s.rng.random() as f32 - 0.5);
        let turn = s.rng.int(0, 11) as f32 * 30.0;
        s.put(&b, "bones", [u + du, v + dv], turn, 0.6, How::Small);
    }
}

/// Круг предков: саркофаги кольцом вокруг жаровни, между ними свечи. Круглой комнате.
fn ring(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let short = w.min(h);
    let n = if short >= 10.0 { 12 } else { 8 };
    let mid = [w / 2.0, h / 2.0];
    let scale = 0.88;
    let spot = |r: f32, deg: f32| {
        let (sn, cs) = deg.to_radians().sin_cos();
        [mid[0] + sn * r, mid[1] - cs * r]
    };
    // Самый широкий круг, где все саркофаги ещё внутри.
    let step = 360.0 / n as f32;
    let Some(r) = (0..20).map(|k| short / 2.0 - 0.6 - k as f32 * 0.05).find(|r| (0..n).all(|i| s.seat(&g.sarcophagus, "sarcophagus", spot(*r, i as f32 * step), 90.0 + i as f32 * step, scale).is_some())) else { return false };
    if r < 2.2 {
        return false;
    }
    let start = s.mark();
    s.put(&g.brazier, "brazier", mid, 0.0, 0.95, How::Solid);
    let first = s.rng.int(0, n - 1);
    let mut opened = 0;
    let mut placed = 0;
    for k in 0..n {
        let i = (first + k) % n;
        let a = i as f32 * step;
        let open = opened < danger.min(2) && k % 3 == 1;
        if sarcophagus(s, spot(r, a), 90.0 + a, scale, open) {
            placed += 1;
            if open {
                opened += 1;
                let q = spot(r - 1.3, a);
                spill(s, q[0], q[1]);
            }
        }
    }
    if placed < n / 2 {
        s.undo(start);
        return false;
    }
    for i in 0..n {
        let q = spot(r + 0.12, (i as f32 + 0.5) * step);
        candle(s, q[0], q[1], How::Small);
    }
    true
}

/// Ряды саркофагов вдоль боковых стен, изголовьем к стене; проход посередине, в большой
/// комнате вдоль него колонны.
fn ranks(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let n = ((h - 0.8) / 1.9).floor().max(1.0) as i32;
    let pitch = (h - 0.4) / n as f32;
    let first = s.rng.int(0, n * 2 - 1);
    let mut opened = 0;
    let mut placed = 0;
    for k in 0..n * 2 {
        let i = (first + k) % (n * 2);
        let (side, j) = (if i % 2 == 0 { 3 } else { 1 }, i / 2);
        let t = 0.2 + (j as f32 + 0.5) * pitch;
        let (_, b) = outline(&g.sarcophagus, "sarcophagus", g.sarcophagus.turn, 1.0);
        let off = WALL_GAP + (b[3] - b[1]) / 2.0;
        let uv = [if side == 3 { off } else { w - off }, t];
        let open = opened < danger.min(2) && k % 2 == 1;
        if sarcophagus(s, uv, if side == 3 { 270.0 } else { 90.0 }, 1.0, open) {
            placed += 1;
            if open {
                opened += 1;
                spill(s, if side == 3 { off + 1.7 } else { w - off - 1.7 }, t);
            }
        }
    }
    s.ways();
    // Свечи в изголовьях, между соседними саркофагами.
    for j in 1..n {
        let t = 0.2 + j as f32 * pitch;
        for u in [0.45, w - 0.45] {
            candle(s, u, t, How::Small);
        }
    }
    if w >= 9.0 {
        for j in 0..=n {
            let t = (0.2 + j as f32 * pitch).clamp(0.7, h - 0.7);
            let to = s.mark();
            if !(s.put(&g.pillar, "pillar_stone", [3.0, t], 0.0, PILLAR, How::Solid) && s.put(&g.pillar, "pillar_stone", [w - 3.0, t], 0.0, PILLAR, How::Solid)) {
                s.undo(to);
            }
        }
    }
    shrine_end(s);
    placed >= 2
}

/// Конец прохода у дальней стены: статуя и свечи по сторонам.
fn shrine_end(s: &mut Stage) {
    let g = s.g;
    let mid = s.along() / 2.0;
    if s.hug(&g.statue, "statue_figure", 0, mid, 0.9, How::Solid) {
        for k in [-1.05, 1.05] {
            candle(s, mid + k, 0.5, How::Small);
        }
    }
}

/// Один саркофаг посередине, четыре свечи по углам.
fn lone(s: &mut Stage, danger: i32) -> bool {
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let ok = sarcophagus(s, mid, 0.0, 1.0, danger >= 2);
    if ok {
        for (du, dv) in [(-1.0, -1.2), (1.0, -1.2), (-1.0, 1.2), (1.0, 1.2)] {
            candle(s, mid[0] + du, mid[1] + dv, How::Small);
        }
    }
    s.ways();
    let g = s.g;
    if !s.twin(&g.statue, "statue_figure", 0, 0.95, 0.8, How::Solid) {
        urns(s, 2);
    }
    ok
}

/// Урны в углах и у стен, кучкой.
fn urns(s: &mut Stage, n: i32) {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mut left = n;
    let corners = [(0.6, 0.6, 1.0, 1.0), (w - 0.6, 0.6, -1.0, 1.0), (0.6, h - 0.6, 1.0, -1.0), (w - 0.6, h - 0.6, -1.0, -1.0)];
    let first = s.rng.int(0, 1) as usize;
    for k in 0..corners.len() {
        let (u, v, su, sv) = corners[(first + k) % corners.len()];
        for (du, dv) in [(0.0, 0.0), (0.72, 0.05), (0.08, 0.74)] {
            if left <= 0 {
                return;
            }
            let Some(p) = s.any(&g.urns) else { return };
            if s.put(&p, "urn", [u + du * su, v + dv * sv], 0.0, 0.85, How::Solid) {
                left -= 1;
            }
        }
    }
}

/// Катакомба: ниши в обе боковые стены, в нишах гробы, проход посередине.
fn catacomb(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let depth = 1.95;
    let sides: &[i32] = if w >= 5.0 { &[3, 1] } else if s.rng.chance(0.5) { &[3] } else { &[1] };
    let rows = h as i32;
    // Клетка ниши свободна от дверей.
    let mut filled = 0;
    let mut open_left = danger.min(2);
    let mut stubs: Vec<([f32; 2], [f32; 2])> = Vec::new();
    s.ways();
    for &side in sides {
        let u = |v: f32| if side == 3 { v } else { w - v };
        let nook: Vec<bool> = (0..rows)
            .map(|j| {
                let (a, b) = (s.at(u(0.1), j as f32 + 0.1), s.at(u(depth - 0.1), j as f32 + 0.9));
                let b = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
                s.clear(b)
            })
            .collect();
        // Ниша в одиночку между дверью и углом — не галерея.
        for j in 0..rows {
            let k = j as usize;
            if !nook[k] {
                continue;
            }
            for (edge, other) in [(j, k.checked_sub(1)), (j + 1, (k + 1 < nook.len()).then_some(k + 1))] {
                // Простенок — раз на границу: у пары соседних ниш его ставит верхняя.
                if edge == 0 || edge == rows || (edge == j && other.is_some_and(|o| nook[o])) {
                    continue;
                }
                stubs.push((s.at(u(0.0), edge as f32), s.at(u(depth), edge as f32)));
            }
            let t = j as f32 + 0.5;
            let x = s.rng.random();
            let turn = side as f32 * 90.0;
            let mid = u(1.05);
            if open_left > 0 && x < 0.35 && g.coffin_open.is_some() {
                // Вскрытый: крышки нет, покойника тоже.
                if let Some(p) = &g.coffin_open
                    && s.put(p, "coffin_open", [mid, t], turn, 0.95, How::Solid)
                {
                    open_left -= 1;
                    filled += 1;
                    spill(s, u(2.6), t);
                }
            } else if x < 0.8 {
                if let Some(p) = s.any(&g.coffins)
                    && s.put(&p, "coffin_closed", [mid, t], turn, 0.95, How::Solid)
                {
                    filled += 1;
                }
            } else if x < 0.88 && let Some(p) = &g.shroud {
                s.put(p, "shroud", [mid, t], turn, 0.9, How::Solid);
                filled += 1;
            } else if x < 0.95 {
                for v in [0.6, 1.35] {
                    if let Some(p) = s.any(&g.urns) {
                        s.put(&p, "urn", [u(v), t], 0.0, 0.75, How::Solid);
                    }
                }
            } else if let Some(p) = s.any(&g.bones) {
                s.put(&p, "bones", [u(0.8), t], turn, 0.65, How::Solid);
            }
        }
    }
    let style = WallStyle { paint: s.m.wall_style.paint.clone(), width: 0.2 };
    for (a, b) in stubs {
        s.m.walls.push(Wall { points: vec![a, b], closed: false, bends: Vec::new(), low: false, style: Some(style.clone()) });
    }
    if w >= 6.0 {
        shrine_end(s);
    }
    // Две-три ниши на зал — не катакомба.
    s.missed += (1.0 - filled as f32 / (rows as f32 * sides.len() as f32 * 0.75)).max(0.0) * 4.0;
    filled >= 4
}

/// Оссуарий: кости уложены вдоль стен сплошной кладкой, у дальней — алтарь с черепом.
fn ossuary(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let altar = s.hug(&g.altar, "altar", 0, w / 2.0, 1.0, How::Solid);
    if altar {
        let v = s.m.props.last().map_or(0.8, |p| s.uv(p.pos)[1]);
        if let Some(skull) = &g.skull {
            s.put(skull, "skull", [w / 2.0, v], 0.0, 0.36, How::Top);
        }
        for k in [-0.72, 0.72] {
            candle(s, w / 2.0 + k, v, How::Top);
        }
    }
    s.ways();
    let mut n = 0;
    if s.c.shape != super::Shape::Rect {
        // В круглом и восьмиугольном зале кладка идёт кольцом.
        let count = ((w + h) / 2.0 * std::f32::consts::PI * 0.86 / 0.9) as i32;
        for k in 0..count {
            let Some(p) = s.any(&g.bones) else { break };
            n += i32::from(s.rim(&p, "bones", (k as f32 + 0.5) * 360.0 / count as f32, 0.0, 0.72, How::Solid).is_some());
        }
        if w.min(h) >= 7.0 {
            s.put(&g.brazier, "brazier", [w / 2.0, h / 2.0], 0.0, 0.95, How::Solid);
        }
        return n >= 8;
    }
    for (side, len) in [(0, w), (1, h), (3, h), (2, w)] {
        // У ближней стены — только в большой комнате: у двери кладку разобрали.
        if side == 2 && w * h < 60.0 {
            continue;
        }
        let count = ((len - 0.5) / 0.84).floor().max(1.0);
        for k in 0..count as i32 {
            let t = len / 2.0 + (k as f32 - (count - 1.0) / 2.0) * 0.84;
            let Some(p) = s.any(&g.bones) else { break };
            if s.hug(&p, "bones", side, t, 0.72, How::Solid) {
                n += 1;
            }
        }
    }
    if w >= 7.0 && h >= 7.0 {
        s.put(&g.brazier, "brazier", [w / 2.0, h / 2.0], 0.0, 0.95, How::Solid);
    }
    n >= 6
}

/// Часовня: алтарь под покровом со свечами, жаровни и знамя за ним, скамьи рядами.
fn chapel(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = w / 2.0;
    let v = if h >= 6.0 { 1.45 } else { 1.0 };
    let ok = s.put(&g.altar, "altar", [mid, v], 0.0, 1.15, How::Solid);
    if !ok {
        return false;
    }
    if let Some(p) = &g.cloth {
        s.put(p, "altar_runner", [mid, v], 0.0, 1.0, How::Top);
    }
    for k in [-0.85, 0.85] {
        candle(s, mid + k, v, How::Top);
    }
    if let Some(p) = g.banner.as_ref().filter(|_| v > 1.2) {
        s.hug(p, "banner_large", 0, mid, 0.75, How::Small);
    }
    if w >= 5.5 {
        s.twin(&g.brazier, "brazier", 0, mid - 2.15, 0.9, How::Solid);
    }
    s.ways();
    // Скамьи лицом к алтарю, проход посередине.
    let (_, b) = outline(&g.pew, "pew", g.pew.turn, 1.0);
    let len = b[2] - b[0];
    let room = w / 2.0 - 0.75;
    let scale = (room / len).min(1.0);
    let mut rows = 0;
    if scale >= 0.65 {
        let per = (room / (len * scale + 0.15)).floor().max(1.0) as i32;
        let mut t = v + 1.75;
        while t < h - 1.1 {
            for k in 0..per {
                // Парой по сторонам прохода: половина ряда выглядит сломанной.
                let off = 0.75 + (k as f32 + 0.5) * (len * scale + 0.12);
                let to = s.mark();
                if s.put(&g.pew, "pew", [mid - off, t], 180.0, scale, How::Solid) && s.put(&g.pew, "pew", [mid + off, t], 180.0, scale, How::Solid) {
                    rows += 1;
                } else {
                    s.undo(to);
                }
            }
            t += 1.3;
        }
    }
    s.missed += match rows {
        0 => 3.0,
        1 => 1.0,
        _ => 0.0,
    };
    ok
}

/// Галерея предков: статуи вдоль обеих длинных стен, у ног свечи; в конце — саркофаг рода.
fn ancestors(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let far = w >= 6.0 && sarcophagus(s, [w / 2.0, 1.35], 90.0, 1.0, danger >= 2);
    if far {
        for k in [-1.35, 1.35] {
            candle(s, w / 2.0 + k, 1.35, How::Small);
        }
    }
    s.ways();
    let top = if far && w < 8.0 { 2.4 } else { 0.4 };
    let n = ((h - top) / 2.2).floor().max(1.0) as i32;
    let pitch = (h - top) / n as f32;
    let mut placed = 0;
    let mut rows: [Vec<f32>; 2] = Default::default();
    for j in 0..n {
        let t = top + (j as f32 + 0.5) * pitch;
        for side in [1, 3] {
            if s.hug(&g.statue, "statue_figure", side, t, 0.85, How::Solid) {
                placed += 1;
                rows[usize::from(side == 3)].push(t);
            }
        }
    }
    // Свечи у ног — у всего ряда или ни у кого; в узкой галерее — один ряд посередине.
    let lights: Vec<Vec<[f32; 2]>> = if w < 5.6 {
        let mut all: Vec<f32> = rows.concat();
        all.sort_by(f32::total_cmp);
        all.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        vec![all.into_iter().map(|t| [w / 2.0, t]).collect()]
    } else {
        rows.iter().zip([w - 2.15, 2.15]).map(|(r, u)| r.iter().map(|&t| [u, t]).collect()).collect()
    };
    for row in lights {
        let to = s.mark();
        if !row.iter().all(|q| candle(s, q[0], q[1], How::Small)) {
            s.undo(to);
        }
    }
    if !far {
        urns(s, 2);
    }
    placed >= 3
}

/// Полка с погребальными сосудами спиной к стене `side`.
fn urn_shelf(s: &mut Stage, side: i32, t: f32) -> bool {
    let g = s.g;
    let Some(p) = &g.shelf else { return false };
    if !s.hug(p, "shelf_bare", side, t, 1.0, How::Solid) {
        return false;
    }
    let Some([u, v]) = s.m.props.last().map(|q| s.uv(q.pos)) else { return false };
    for k in [-0.48, 0.0, 0.48] {
        if let Some(urn) = s.any(&g.urns).filter(|_| s.rng.chance(0.85)) {
            let at = if side % 2 == 0 { [u + k, v] } else { [u, v + k] };
            s.put(&urn, "urn", at, 0.0, 0.5, How::Top);
        }
    }
    true
}

/// Бальзамировочная: тело на каменном столе, полки с сосудами, ждущие очереди — в саванах.
fn embalm(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, h / 2.0];
    let ok = s.put(&g.altar, "altar", mid, 0.0, 1.25, How::Solid);
    if ok {
        if let Some(p) = &g.mummy {
            s.put(p, "mummy", mid, 90.0, 1.1, How::Top);
        }
        for (du, dv) in [(-1.6, -0.5), (1.6, 0.5)] {
            candle(s, mid[0] + du, mid[1] + dv, How::Small);
        }
    }
    s.ways();
    let mut shelves = 0;
    for t in [w / 2.0 - 1.05, w / 2.0 + 1.05, w / 2.0] {
        if shelves < 2 && urn_shelf(s, 0, t) {
            shelves += 1;
        }
    }
    let mut laid = 0;
    if let Some(p) = &g.shroud {
        let side = if s.rng.chance(0.5) { 1 } else { 3 };
        for side in [side, 4 - side] {
            let mut t = h - 0.8;
            while t > 1.0 && laid < 3 {
                if s.hug(p, "shroud", side, t, 0.9, How::Solid) {
                    laid += 1;
                }
                t -= 1.0;
            }
        }
    }
    urns(s, 5 - shelves);
    ok && shelves + laid >= 1
}

/// Лагерь грабителей: костёр, спальники вокруг, вскрытый саркофаг, кирка с лопатой и то, что
/// успели собрать.
fn looters(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    // Добыча: саркофаг у дальней стены, крышка сброшена.
    let off = if w >= 7.0 { w / 2.0 - 1.2 } else { w / 2.0 };
    let tomb = sarcophagus(s, [off, 0.95], 90.0, 1.0, true);
    if tomb {
        for (p, slot, du, dv, a) in [(&g.pickaxe, "pickaxe", 1.5, 0.3, 40.0), (&g.shovel, "shovel", 1.9, 0.9, 75.0)] {
            if let Some(p) = p {
                s.put(p, slot, [off + du, 0.8 + dv], a, 0.9, How::Small);
            }
        }
        if let Some(p) = s.any(&g.rubble) {
            s.put(&p, "rubble", [off - 1.4, 1.5], 0.0, 0.8, How::Small);
        }
    }
    let fire = [w / 2.0, h / 2.0 + 0.5];
    let ok = s.put(&g.fire, "campfire", fire, 0.0, 0.95, How::Solid);
    s.ways();
    // Спальники — звездой, ногами к огню.
    let mut beds = 0;
    let start = s.rng.int(0, 7) as f32 * 45.0;
    for k in 0..8 {
        if beds >= 3 {
            break;
        }
        let a = start + k as f32 * 45.0;
        let (sn, cs) = a.to_radians().sin_cos();
        if let Some(p) = s.any(&g.bedrolls)
            && s.put(&p, "bedroll", [fire[0] + sn * 1.95, fire[1] - cs * 1.95], a, 0.95, How::Solid)
        {
            beds += 1;
        }
    }
    let t = 0.75;
    for side in [2, 0] {
        if s.hug(&g.chest_open, "chest_open", side, t, 1.2, How::Solid) {
            if let (Some(p), Some(q)) = (s.any(&g.coins), s.m.props.last().map(|p| s.uv(p.pos))) {
                s.put(&p, "coins", [q[0] + 0.9, q[1]], 0.0, 0.8, How::Small);
            }
            break;
        }
    }
    if !s.chest {
        stash(s, &g.chest_open, "chest_open", 1.2);
    }
    for t in [w - 0.7, w - 1.7] {
        if let Some(p) = s.any(&g.crates) {
            s.hug(&p, "crate", 2, t, 1.1, How::Solid);
        }
    }
    ok
}

/// Осквернённый зал: магический круг на полу, свечи вокруг него, книга на подставке и
/// вскрытый саркофаг.
fn rite(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let mid = [w / 2.0, if h >= 7.0 { h / 2.0 + 0.6 } else { h / 2.0 }];
    let wide = (w.min(h) - 2.2).clamp(2.2, 4.2);
    // Вскрытый саркофаг — у стены и не на круге; в тесной комнате круг остаётся один.
    if !(h - wide >= 2.8 && sarcophagus(s, [w / 2.0, 0.95], 90.0, 1.0, true)) {
        s.missed += 0.5;
    }
    // Круг — по видимому рисунку: у картинки широкие поля.
    if let Some(p) = &g.circle {
        let (_, b) = outline(p, "magic_circle", 0.0, 1.0);
        let k = (wide - 0.5) / (b[2] - b[0]).max(b[3] - b[1]).max(0.5);
        s.put(p, "magic_circle", mid, 0.0, k, How::Top);
        if let Some(q) = s.m.props.last_mut().filter(|q| q.asset == p.key) {
            // Рисунок на полу: без тени и под всем остальным.
            q.shadow = Some(false);
            q.layer = Some(100);
            let b = box_of(q);
            s.flats.push(b);
        }
    }
    // Шесть свечей вокруг рисунка; на пути от двери круг поворачивается.
    let mut lit = 0;
    for start in [0.0f32, 30.0] {
        let to = s.mark();
        lit = (0..6)
            .filter(|k| {
                let (sn, cs) = (start + *k as f32 * 60.0).to_radians().sin_cos();
                candle(s, mid[0] + sn * (wide * 0.5 + 0.1), mid[1] - cs * (wide * 0.5 + 0.1), How::Small)
            })
            .count();
        if lit == 6 || start > 0.0 {
            break;
        }
        s.undo(to);
    }
    s.missed += (6 - lit) as f32 * 0.5;
    if let Some(p) = &g.skull {
        s.put(p, "skull", mid, 0.0, 0.4, How::Small);
    }
    s.ways();
    if let Some(p) = &g.book {
        s.put(p, "lectern", [mid[0] + wide * 0.5 + 1.0, mid[1]], 90.0, 1.0, How::Solid);
    }
    for (u, v) in [(0.9, h - 0.9), (w - 0.9, h - 0.9)] {
        spill(s, u, v);
    }
    lit >= 4
}

/// Кладовая: полки с сосудами, ящики, запас гробов у стены.
fn store(s: &mut Stage) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    s.ways();
    let mut n = 0;
    let count = ((w - 0.8) / 1.9).floor().max(1.0);
    for k in 0..count as i32 {
        n += i32::from(urn_shelf(s, 0, w / 2.0 + (k as f32 - (count - 1.0) / 2.0) * 1.9));
    }
    // Пустые гробы про запас — стопкой у боковой стены.
    let side = if s.rng.chance(0.5) { 1 } else { 3 };
    for side in [side, 4 - side] {
        for k in 0..3 {
            if n < 6
                && let Some(p) = s.any(&g.coffins)
            {
                n += i32::from(s.hug(&p, "coffin_closed", side, h - 0.8 - k as f32 * 0.95, 0.95, How::Solid));
            }
        }
    }
    for (side, t) in [(2, 0.7), (2, 1.7), (2, w - 0.7), (2, w - 1.7)] {
        if let Some(p) = s.any(&g.crates) {
            n += i32::from(s.hug(&p, "crate", side, t, 1.0, How::Solid));
        }
    }
    urns(s, 3);
    n >= 3
}

/// Вход: жаровни у ворот, статуи по сторонам прохода дальше.
fn entrance(s: &mut Stage, gate: Segment) -> bool {
    let g = s.g;
    let mut ok = false;
    for off in [1.75, 2.1, 1.5] {
        if s.flank_door(gate, &g.brazier, "brazier", off, 0.95) {
            ok = true;
            break;
        }
    }
    if !ok {
        let (len, v) = (s.deep(), s.deep() / 2.0);
        ok = [v, len - 0.75, 0.75].into_iter().any(|t| s.twin(&g.brazier, "brazier", 1, t, 0.95, How::Solid));
    }
    let guards = (0..s.doors.len()).any(|k| s.doors[k] != gate && [(2.35, 0.95), (2.2, 0.8)].into_iter().any(|(off, scale)| s.flank_door(s.doors[k], &g.statue, "statue_figure", off, scale))) || s.twin(&g.statue, "statue_figure", 0, 0.95, 0.95, How::Solid);
    s.ways();
    pillars(s);
    ok || guards
}

/// Колонна FA уже клетки; на принятых картах она стоит в полтора раза крупнее.
const PILLAR: f32 = 1.5;

/// Колонны в два ряда вдоль длинной стороны, не ближе двух клеток к стене.
fn pillars(s: &mut Stage) {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    if w.min(h) < 7.0 {
        return;
    }
    let (across, len) = (w, h);
    let start = s.mark();
    let mut rows = 0;
    let n = ((len - 2.0) / 2.8).floor().max(1.0) as i32;
    let gap = (len - 2.0) / n as f32;
    for j in 0..=n {
        let v = 1.0 + j as f32 * gap;
        let v = if j == 0 { v + 0.6 } else if j == n { v - 0.6 } else { v };
        // Колонна вплотную к жаровне или сундуку выглядит случайной.
        let roomy = |u: f32| {
            let [x, y] = s.at(u, v);
            let b = [x - 0.75, y - 0.75, x + 0.75, y + 0.75];
            !s.solids.iter().chain(&s.flats).any(|o| cross(*o, b, 0.0))
        };
        if !(roomy(2.1) && roomy(across - 2.1)) {
            continue;
        }
        let to = s.mark();
        if s.put(&g.pillar, "pillar_stone", [2.1, v], 0.0, PILLAR, How::Solid) && s.put(&g.pillar, "pillar_stone", [across - 2.1, v], 0.0, PILLAR, How::Solid) {
            rows += 1;
        } else {
            s.undo(to);
        }
    }
    // Одна пара на зал — не ряд.
    if rows < 2 {
        s.undo(start);
    }
}

/// Гробница: саркофаг хозяина на двух каменных ступенях, свечи по углам; вдоль боковых стен
/// (в круглом зале — кольцом) саркофаги свиты, у дальней — клад между двумя статуями.
fn climax(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let short = w.min(h);
    let mid = [w / 2.0, h / 2.0];
    let rect = s.c.shape == super::Shape::Rect;
    // Камень тот же, что у свиты, а сам крупнее.
    let (p, slot, scale) = (&g.sarcophagus, "sarcophagus", if short >= 8.0 { 1.4 } else { 1.1 });
    if !s.put(p, slot, mid, 0.0, scale, How::Solid) {
        return false;
    }
    let (_, b) = outline(p, slot, p.turn, scale);
    let (du, dv) = ((b[2] - b[0]) / 2.0 + 0.7, (b[3] - b[1]) / 2.0 + 0.65);
    let steps: &[f32] = if short >= 9.0 { &[0.42, 0.0] } else if short >= 6.0 { &[0.0] } else { &[] };
    for out in steps {
        let (a, b) = (du + out, dv + out);
        let points = [[-a, -b], [a, -b], [a, b], [-a, b]].map(|[x, y]| s.at(mid[0] + x, mid[1] + y)).to_vec();
        s.m.platforms.push(crate::platform::Platform { color: [200, 198, 192], strength: 0.12, side: [62, 62, 66], lip: Some([140, 140, 142]), ..crate::platform::Platform::new(points, 0.1) });
    }
    if let Some(out) = steps.first() {
        let (a, b) = (s.at(mid[0] - du - out, mid[1] - dv - out), s.at(mid[0] + du + out, mid[1] + dv + out));
        s.flats.push([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
    }
    for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        candle(s, mid[0] + a * (du - 0.3), mid[1] + b * (dv - 0.3), How::Small);
    }
    // Клад: сундук и россыпь золота у дальней стены, над ним статуи.
    let chest = s.hug(&g.chest, "chest", 0, mid[0], FURNITURE, How::Solid);
    if chest {
        for (k, x) in [(-1.0, 1.15), (1.0, 1.2)] {
            let uv = [mid[0] + k * x, 0.75];
            match &g.hoard {
                Some(p) if k < 0.0 => s.put(p, "treasure", uv, 0.0, 0.75, How::Small),
                _ => s.any(&g.coins).is_some_and(|p| s.put(&p, "coins", uv, 0.0, 0.9, How::Small)),
            };
        }
    } else {
        stash(s, &g.chest, "chest", FURNITURE);
    }
    if !s.twin(&g.statue, "statue_figure", 0, (mid[0] - 2.6).max(1.05), 1.0, How::Solid) {
        s.twin(&g.statue, "statue_figure", 0, 1.05, 1.0, How::Solid);
    }
    s.ways();
    // Свита.
    let mut opened = 0;
    if rect && short >= 8.0 {
        let n = ((h - 1.6) / 2.5).floor().max(1.0) as i32;
        let pitch = (h - 1.6) / n as f32;
        for j in 0..n {
            let t = 1.4 + (j as f32 + 0.5) * pitch;
            for (side, u) in [(3, 1.15), (1, w - 1.15)] {
                let open = opened < danger - 1 && s.rng.chance(0.35);
                if sarcophagus(s, [u, t.min(h - 0.7)], side as f32 * 90.0, 0.95, open) && open {
                    opened += 1;
                    spill(s, if side == 3 { 2.7 } else { w - 2.7 }, t);
                }
            }
        }
    } else if !rect && short >= 9.0 {
        for k in 0..8 {
            let deg = 22.5 + k as f32 * 45.0;
            s.rim(&g.sarcophagus, "sarcophagus", deg, 90.0, 0.9, How::Solid);
        }
    }
    pillars(s);
    true
}

/// Тайник: сундук у дальней стены, монеты вокруг, урны по углам.
fn treasure(s: &mut Stage, danger: i32) -> bool {
    let g = s.g;
    let mid = s.along() / 2.0;
    let ok = s.hug(&g.chest, "chest", 0, mid, FURNITURE, How::Solid);
    let v = if ok { s.m.props.last().map_or(0.7, |p| s.uv(p.pos)[1]) } else { 0.7 };
    for (du, dv) in [(-1.15, 0.1), (1.1, 0.2), (0.35, 0.95)] {
        if let Some(p) = s.any(&g.coins) {
            s.put(&p, "coins", [mid + du, v + dv], 0.0, 0.85, How::Small);
        }
    }
    if danger >= 3 {
        s.twin(&g.statue, "statue_figure", 0, (mid - 2.4).max(0.95), 0.9, How::Solid);
    }
    s.ways();
    let h = s.deep();
    for (side, t) in [(1, h / 2.0), (3, h / 2.0), (1, h - 0.9), (3, h - 0.9)] {
        if s.hug(&g.chest_open, "chest_open", side, t, 1.2, How::Solid) {
            break;
        }
    }
    urns(s, 4);
    pillars(s);
    ok
}

/// Лестница вниз и свободный сход с неё: её рамка и встала ли она на пустое место. Негде —
/// `stairs_down` кладёт её посреди комнаты, не глядя на вещи. `path` — держать и тропу к ней
/// от двери: в гробнице, где между ними саркофаг, её заняли бы сундук и обломки.
fn descent(s: &mut Stage, kit: &Kit, path: bool) -> Option<([f32; 4], bool)> {
    let n = s.m.props.len();
    s.to_cells();
    let c = s.c;
    stairs_down(s.m, &mut s.sp, &mut s.rng, kit, c, true);
    let stairs = s.m.props[n..].iter().map(box_of).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    let b = stairs?;
    let free = !s.solids.iter().any(|q| cross(*q, b, 0.03));
    s.from_cells(n);
    // Сход не загораживать: две клетки перед лестницей, куда она открыта в комнату.
    let r = c.r;
    let (mx, my) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let tall = b[3] - b[1] > b[2] - b[0];
    let foot: Vec<(i32, i32)> = if tall {
        let y = if cy > my { b[3] } else { b[1] - 1.5 };
        (b[0].floor() as i32..b[2].ceil() as i32).flat_map(|x| [(x, y.floor() as i32), (x, y.floor() as i32 + 1)]).collect()
    } else {
        let x = if cx > mx { b[2] } else { b[0] - 1.5 };
        (b[1].floor() as i32..b[3].ceil() as i32).flat_map(|y| [(x.floor() as i32, y), (x.floor() as i32 + 1, y)]).collect()
    };
    let foot: Vec<(i32, i32)> = foot.into_iter().filter(|&(x, y)| c.has(x, y)).collect();
    if path {
        s.goal.clone_from(&foot);
    }
    s.kept.extend(foot);
    let reached = s.ways();
    Some((b, free && (reached || !path)))
}

/// Спуск: лестница вниз, по сторонам от неё свет. `false` — лестнице нет места.
fn exit(s: &mut Stage, kit: &Kit, path: bool) -> bool {
    let Some((b, free)) = descent(s, kit, path) else { return false };
    let g = s.g;
    let (mx, my) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let tall = b[3] - b[1] > b[2] - b[0];
    // Жаровни по сторонам пролёта.
    let spots = if tall { [[b[0] - 0.75, my], [b[2] + 0.75, my]] } else { [[mx, b[1] - 0.75], [mx, b[3] + 0.75]] };
    for q in spots {
        let uv = s.uv(q);
        s.put(&g.brazier, "brazier", uv, 0.0, 0.95, How::Solid);
    }
    let first = s.rng.int(0, 3);
    let _ = (0..8).any(|k| {
        let (side, off) = ((first + k) % 4, if k < 4 { 0.95 } else { 1.3 });
        s.twin(&g.statue, "statue_figure", side, if side % 2 == 0 { off } else { s.deep() - off }, 0.9, How::Solid)
    });
    pillars(s);
    free
}

/// Гробница в тесном зале, из которого ведёт и спуск: сперва лестница, саркофаг — посередине,
/// если осталось место, или у стены.
fn crowded(s: &mut Stage, kit: &Kit) -> bool {
    let g = s.g;
    let Some((_, free)) = descent(s, kit, true) else { return false };
    let (w, h) = (s.along(), s.deep());
    let tomb = s.put(&g.sarcophagus, "sarcophagus", [w / 2.0, h / 2.0], 0.0, 1.0, How::Solid)
        || [0, 1, 3, 2].into_iter().any(|side| s.hug(&g.sarcophagus, "sarcophagus", side, if side % 2 == 0 { w } else { h } / 2.0, 1.0, How::Solid))
        || stash(s, &g.sarcophagus, "sarcophagus", 1.0);
    stash(s, &g.chest, "chest", FURNITURE);
    free && tomb
}

/// Вещь спиной к стене, где найдётся место: сперва по углам, потом вдоль стен.
fn stash(s: &mut Stage, p: &Pick, slot: &str, scale: f32) -> bool {
    let (w, h) = (s.along(), s.deep());
    let corners = [(0, w - 0.9), (0, 0.9), (1, 0.9), (3, 0.9), (1, h - 0.9), (3, h - 0.9), (2, 0.9), (2, w - 0.9)];
    if corners.into_iter().any(|(side, t)| s.hug(p, slot, side, t, scale, How::Solid)) {
        return true;
    }
    [0, 1, 3, 2].into_iter().any(|side| {
        let len = if side % 2 == 0 { w } else { h };
        (0..((len - 2.4) * 2.0).max(0.0) as i32).any(|k| s.hug(p, slot, side, 1.4 + k as f32 * 0.5, scale, How::Solid))
    })
}

/// Добыча сверх самой сцены: 1 — урны, 2 — ещё сундук.
fn goods(s: &mut Stage, loot: i32) {
    let g = s.g;
    if loot <= 0 {
        return;
    }
    urns(s, 1 + loot);
    if loot >= 2 {
        stash(s, &g.chest, "chest", 1.15);
    }
}

/// Пусто: обломки, кости и свечи у стен, пока комната не перестанет быть голой.
fn fill(s: &mut Stage) {
    let g = s.g;
    let (w, h) = (s.along(), s.deep());
    let want = ((w * h * 0.1 - s.cover() * w * h) / 0.6).ceil().clamp(0.0, 6.0) as i32;
    let mut left = want;
    for _ in 0..want * 5 {
        if left <= 0 {
            break;
        }
        let side = s.rng.int(0, 3);
        let len = if side % 2 == 0 { w } else { h };
        // Ближе к углам: середина стен остаётся чистой.
        let x = s.rng.random() as f32;
        let t = 0.6 + x * x * (len / 2.0 - 0.6);
        let t = if s.rng.chance(0.5) { t } else { len - t };
        let ok = match s.rng.int(0, 4) {
            0 | 1 => s.any(&g.rubble).is_some_and(|p| s.hug(&p, "rubble", side, t, 0.9, How::Solid)),
            2 => s.any(&g.bones).is_some_and(|p| s.hug(&p, "bones", side, t, 0.65, How::Solid)),
            3 => s.any(&g.urns).is_some_and(|p| s.hug(&p, "urn", side, t, 0.85, How::Solid)),
            _ => s.hug(&g.broken, "pillar_broken", side, t, 0.9, How::Solid),
        };
        left -= i32::from(ok);
    }
}

// ----- комната целиком -----

/// Что построено в комнате одним из способов.
#[derive(Clone)]
struct Built {
    props: Vec<Prop>,
    walls: Vec<Wall>,
    platforms: Vec<crate::platform::Platform>,
    warn: Vec<String>,
    /// Добыча, какая вышла: сундук не встал — меньше задуманной.
    loot: i32,
    score: f32,
}

/// Всё, что нужно комнате, кроме способа.
struct Job<'a> {
    i: usize,
    c: &'a Chamber,
    scene: Scene,
    loot: i32,
    danger: i32,
    doors: Vec<Segment>,
    /// Ворота (у входа) и дверь, перед которой стоят стражи.
    gate: Option<Segment>,
    guard: Option<Segment>,
    /// Лестница в главном зале: тупика под спуск не нашлось.
    stairs: bool,
}

/// Дальняя стена для способа `k`: сперва напротив входа, без дверей посередине; галереям —
/// торец длинной стороны.
fn backs(job: &Job) -> Vec<i32> {
    let c = job.c;
    let far = (c.entry + 2) % 4;
    let long = matches!(job.scene, Scene::Catacomb | Scene::Ancestors) || (job.scene == Scene::Tomb && c.shape == super::Shape::Rect);
    let mut all = vec![far, (far + 1) % 4, (far + 3) % 4, c.entry];
    let cost = |side: i32| {
        let mut x = 0;
        for d in &job.doors {
            if side_of(c, *d) == side {
                let (lo, len) = if side % 2 == 0 { (c.r.x, c.r.w) } else { (c.r.y, c.r.h) };
                let at = (if side % 2 == 0 { d.0[0] } else { d.0[1] }) + 1.0 - lo as f32 - len as f32 / 2.0;
                x += if at.abs() < 2.5 { 4 } else { 1 };
            }
        }
        let across = if side % 2 == 0 { c.r.w } else { c.r.h };
        if long && across > c.r.w.min(c.r.h) {
            x += 3;
        }
        x + i32::from(side == c.entry)
    };
    all.sort_by_key(|s| cost(*s));
    all
}

/// Сцена комнаты способом `k`.
fn play(m: &mut Map, p: &Plan, g: &Gear, kit: &Kit, job: &Job, k: usize) -> Built {
    let (np, nw, nf) = (m.props.len(), m.walls.len(), m.platforms.len());
    let order = backs(job);
    // Запасные помощники берут картинки сами: у каждой попытки свой поток.
    PALETTE.with(|pal| {
        if let Some(pal) = pal.borrow().as_ref() {
            pal.seed(&format!("{}/crypt/room/{}/{k}", p.seed, job.i));
        }
    });
    let rng = Rng::new(&format!("{}/crypt/room/{}/{k}", p.seed, job.i));
    let mut warn = Vec::new();
    let mut doors = job.doors.clone();
    doors.extend(job.gate);
    let c = job.c;
    let mut s = Stage::new(m, g, c, doors, order[k / 2 % 2], rng);
    // Стражи у двери в гробницу — раньше всего: они важнее рядов.
    if let Some(d) = job.guard {
        let ok = [(2.35, 0.95), (2.6, 0.95), (2.2, 0.8)].into_iter().any(|(off, scale)| s.flank_door(d, &g.statue, "statue_figure", off, scale));
        s.missed += if ok { 0.0 } else { 1.0 };
    }
    let short = c.r.w.min(c.r.h);
    let ok = match job.scene {
        Scene::Entrance => {
            let gate = job.gate.or(job.doors.first().copied());
            gate.is_some_and(|d| entrance(&mut s, d))
        }
        Scene::Climax => {
            let ok = climax(&mut s, job.danger);
            if !job.stairs || exit(&mut s, kit, true) {
                ok
            } else {
                s = s.anew(np, nf);
                s.missed += 1.0;
                crowded(&mut s, kit)
            }
        }
        Scene::Treasure => treasure(&mut s, job.danger),
        Scene::Exit => exit(&mut s, kit, false),
        Scene::Tomb => {
            let round = c.shape != super::Shape::Rect;
            let ok = if round && short >= 7 && (c.r.w - c.r.h).abs() <= 1 {
                // Дверей много, круг рвётся — тогда один саркофаг посередине.
                ring(&mut s, job.danger) || lone(&mut s, job.danger)
            } else if !round && short >= 6 {
                ranks(&mut s, job.danger)
            } else {
                lone(&mut s, job.danger)
            };
            if round && short >= 7 {
                s.ways();
            }
            ok
        }
        Scene::Catacomb => catacomb(&mut s, job.danger),
        Scene::Ossuary => ossuary(&mut s),
        Scene::Chapel => chapel(&mut s),
        Scene::Ancestors => ancestors(&mut s, job.danger),
        Scene::Embalm => embalm(&mut s),
        Scene::Looters => looters(&mut s),
        Scene::Rite => rite(&mut s),
        Scene::Store => store(&mut s),
        Scene::Plan(_) => true,
    };
    if !ok {
        s.missed += 3.0;
    }
    match job.scene {
        // Там, где добыча и есть сцена, сверх неё ничего.
        Scene::Climax | Scene::Treasure | Scene::Looters | Scene::Entrance | Scene::Exit | Scene::Embalm | Scene::Store | Scene::Plan(_) => {}
        _ => goods(&mut s, job.loot),
    }
    // Подпись обещает сундук: без него способ хуже, а добыча меньше.
    let loot = if job.loot >= 2 && !s.chest { 1 } else { job.loot };
    s.missed += (job.loot - loot) as f32;
    if job.scene == Scene::Climax {
        urns(&mut s, 4);
    }
    if !matches!(job.scene, Scene::Plan(_)) {
        fill(&mut s);
    }
    // Роль плана без своей сцены, запустение и вещи плана — прежними помощниками на клетках.
    s.to_cells();
    let n = s.m.props.len();
    if let Scene::Plan(role) = job.scene {
        furnish(s.m, &mut s.sp, &mut s.rng, c.r, role);
    }
    if p.mood == Mood::Abandoned {
        furnish(s.m, &mut s.sp, &mut s.rng, c.r, Role::Ruin);
    }
    if let Some(spec) = p.rooms.get(job.i) {
        wanted(s.m, &mut s.sp, &mut s.rng, c.r, &spec.objects, &format!("комната «{}»", spec.id), &mut warn);
    }
    if job.i == 0 {
        wanted(s.m, &mut s.sp, &mut s.rng, c.r, &p.objects, "подземелье", &mut warn);
    }
    s.from_cells(n);
    let webs = match job.scene {
        Scene::Looters | Scene::Plan(_) => 0,
        Scene::Entrance | Scene::Exit | Scene::Chapel | Scene::Embalm => 1,
        _ => 2,
    };
    if webs > 0 && !missing("cobweb") && c.shape == super::Shape::Rect {
        let n = s.m.props.len();
        cobwebs(s.m, &mut s.rng, c, webs);
        // Стоит за стеной — лишняя.
        let room = [c.r.x as f32 - 0.3, c.r.y as f32 - 0.3, (c.r.x + c.r.w) as f32 + 0.3, (c.r.y + c.r.h) as f32 + 0.3];
        let inside = |q: &Prop| {
            let b = box_of(q);
            b[0] >= room[0] && b[1] >= room[1] && b[2] <= room[2] && b[3] <= room[3]
        };
        let webs: Vec<Prop> = s.m.props.split_off(n);
        s.m.props.extend(webs.into_iter().filter(inside));
    }
    let score = s.missed * 3.0 + (0.1 - s.cover()).max(0.0) * 60.0 + warn.len() as f32 * 4.0;
    Built { props: m.props.split_off(np), walls: m.walls.split_off(nw), platforms: m.platforms.split_off(nf), warn, loot, score }
}

// ----- проверка -----

/// Во сколько раз реже даётся роль, чья сцена в комнату встаёт плохо (`score` постройки).
fn suit(score: f32) -> f32 {
    0.5f32.powf((score - 0.5).max(0.0))
}

/// Предмет глазами окна «Проверка»: по нарисованному, а не по рамке картинки, и с тем же
/// округлением — на самой грани правила иначе ответили бы по-разному.
fn drawn(index: usize, p: &Prop) -> check::Obj {
    let r2 = |v: f32| ((v * 100.0).round() / 100.0) as f64;
    let (w, h) = (p.size[0] * p.scale, p.size[1] * p.scale);
    // Встроенные картинки — в самой программе, подбор им не нужен.
    let shape = if p.asset.starts_with(library::BUILTIN) {
        library::visible_shape(&Default::default(), &p.asset)
    } else {
        PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.shape(&p.asset)))
    };
    let (seen, mask) = shape.unzip();
    check::Obj {
        index,
        name: library::label(&p.asset),
        x: r2(p.pos[0]),
        y: r2(p.pos[1]),
        w: r2(w),
        h: r2(h),
        rot: p.rot as f64,
        layer: p.layer() as i32,
        canopy: p.is_canopy(),
        vis: seen.map(|[l, t, r, b]| [r2(l * w), r2(t * h), r2(r * w), r2(b * h)]),
        mask,
        game: false,
    }
}

/// Карта глазами окна «Проверка»: те же правила по тем же картинкам, только без подписей.
fn audit(m: &Map, room_walls: &[([f64; 2], [f64; 2])]) -> Vec<check::Issue> {
    let pt = |q: [f32; 2]| [q[0] as f64, q[1] as f64];
    let edge = |q: [f64; 2]| q.map(|v| (v * 100.0).round() / 100.0);
    let objs = m.props.iter().enumerate().map(|(i, p)| drawn(i, p)).collect();
    check::run(&check::Input {
        width: m.width as f64,
        height: m.height as f64,
        objs,
        houses: Vec::new(),
        doors: m.portals.iter().enumerate().map(|(index, d)| check::Door { index, a: pt(d.a), b: pt(d.b), window: d.kind == PortalKind::Window, opening: d.kind == PortalKind::Opening, secret: d.kind == PortalKind::Secret }).collect(),
        labels: Vec::new(),
        walls: m.walls.iter().map(|w| check::Line { points: w.points.iter().map(|&q| pt(q)).collect(), closed: w.closed }).collect(),
        room_walls: room_walls.iter().map(|&(a, b)| (edge(a), edge(b))).collect(),
        rails: Vec::new(),
    })
}

/// Сколько способов пробует каждая комната; починка перебирает их все.
const TRIES: usize = 6;

/// Подпись для ведущего — на свободном месте комнаты, ближе к середине; тесно — мельче.
fn tag(m: &mut Map, c: &Chamber, text: String, note: String) {
    let r = c.r;
    let room = [r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32];
    let boxes: Vec<[f32; 4]> = m.props.iter().map(box_of).filter(|b| cross(*b, room, 0.0)).collect();
    // Углы холста крупных вещей: по ним «подпись на предмете» считает проверка карты.
    let angles: Vec<[f32; 2]> = m
        .props
        .iter()
        .filter(|q| q.size[0] * q.size[1] * q.scale * q.scale >= 1.0)
        .flat_map(|q| {
            let (sn, cs) = q.rot.to_radians().sin_cos();
            let (w, h) = (q.size[0] * q.scale * 0.4, q.size[1] * q.scale * 0.4);
            [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| [q.pos[0] + x * cs - y * sn, q.pos[1] + x * sn + y * cs])
        })
        .filter(|q| q[0] > room[0] - 1.0 && q[1] > room[1] - 1.0 && q[0] < room[2] + 1.0 && q[1] < room[3] + 1.0)
        .collect();
    let mid = [(room[0] + room[2]) / 2.0, (room[1] + room[3]) / 2.0];
    let mut best: Option<(f32, Label, Label)> = None;
    for size in [0.5f32, 0.42, 0.35] {
        let mut name = Label::new(text.clone(), mid);
        name.size = size;
        name.gm = true;
        let mut small = Label::new(note.clone(), mid);
        small.size = size * 0.64;
        small.gm = true;
        let [nw, nh] = name.half_extent();
        let [sw, sh] = if note.is_empty() { [0.0, 0.0] } else { small.half_extent() };
        let (hw, hh) = (nw.max(sw) + 0.05, nh + sh + 0.05);
        for j in 0..=(r.h * 5) {
            for i in 0..=(r.w * 5) {
                let q = [room[0] + i as f32 / 5.0, room[1] + j as f32 / 5.0];
                let b = [q[0] - hw, q[1] - hh, q[0] + hw, q[1] + hh];
                let over: f32 = boxes.iter().map(|o| (b[2].min(o[2]) - b[0].max(o[0])).max(0.0) * (b[3].min(o[3]) - b[1].max(o[1])).max(0.0)).sum();
                let out = (room[0] - b[0]).max(0.0) + (b[2] - room[2]).max(0.0) + (room[1] - b[1]).max(0.0) + (b[3] - room[3]).max(0.0);
                // Мельче — только если крупной места нет.
                let hits = angles.iter().filter(|a| a[0] > b[0] && a[0] < b[2] && a[1] > b[1] && a[1] < b[3]).count() as f32;
                let cost = hits * 12.0 + over * 30.0 + out * 6.0 + (q[0] - mid[0]).hypot(q[1] - mid[1]) * 0.2 + (0.5 - size) * 20.0;
                if best.as_ref().is_none_or(|b| cost < b.0 - 1e-4) {
                    name.pos = [q[0], q[1] - sh];
                    small.pos = [q[0], q[1] + nh];
                    best = Some((cost, name.clone(), small.clone()));
                }
            }
        }
    }
    if let Some((_, name, small)) = best {
        m.labels.push(name);
        if !small.text.is_empty() {
            m.labels.push(small);
        }
    }
}

/// Отрезок ворот у самой комнаты: коридор от края карты входит в неё здесь.
fn gate_at(c: &Chamber, gate: Segment) -> Segment {
    let r = c.r;
    let (a, b) = gate;
    match c.entry {
        0 => ([a[0], r.y as f32], [b[0], r.y as f32]),
        2 => ([a[0], (r.y + r.h) as f32], [b[0], (r.y + r.h) as f32]),
        1 => ([(r.x + r.w) as f32, a[1]], [(r.x + r.w) as f32, b[1]]),
        _ => ([r.x as f32, a[1]], [r.x as f32, b[1]]),
    }
}

/// Двери, обстановка и подписи склепа. Пол и стены комнат уже готовы.
pub(super) fn crypt(m: &mut Map, p: &Plan, lay: &Layout, kit: &Kit, tone: &str, warn: &mut Vec<String>) {
    let rooms = &lay.rooms;
    let n = rooms.len();
    let sites = survey(lay);
    let gear = Gear::new(kit, tone, &mut Rng::new(&format!("{}/crypt/gear", p.seed)));
    let marks = landmarks(p, rooms);
    // Перед гробницей — стражи: в комнате, из которой в неё входят.
    let mut guard: Vec<Option<Segment>> = vec![None; n];
    if let Some(h) = lay.halls.iter().find(|h| h.b < n && Some(h.b) == marks.climax && rooms[h.b].parent == Some(h.a) && h.a != 0) {
        guard[h.a] = Some(h.door_a);
    }
    let job = |i: usize, scene: Scene, loot: i32, danger: i32, stairs: bool| Job {
        i,
        c: &rooms[i],
        scene,
        loot,
        danger,
        doors: lay.halls.iter().filter_map(|h| if h.a == i { Some(h.door_a) } else if h.b == i { Some(h.door_b) } else { None }).collect(),
        gate: (i == 0).then(|| gate_at(&rooms[i], lay.gate.0)),
        guard: guard[i],
        stairs,
    };
    // Пробная постройка: каждая сцена в каждой свободной комнате.
    let fixed = settled(p, &marks, n);
    let mut tried: BTreeMap<(usize, &str), f32> = BTreeMap::new();
    for i in (0..n).filter(|&i| p.options.fill && fixed[i].is_none()) {
        for row in ROLES.iter().chain(TALES).filter(|r| (r.fit)(&sites[i]) > 0.0) {
            let one = job(i, row.scene, 1, 1, false);
            let score = (0..3).map(|k| play(m, p, &gear, kit, &one, k).score).fold(f32::MAX, f32::min);
            tried.insert((i, row.name), suit(score));
        }
    }
    let idea = think(p, &sites, fixed, marks.treasure.is_some(), &|i, scene| tried.get(&(i, name_of(scene))).copied().unwrap_or(1.0));
    let gates = passages(p, lay, &sites, &idea);
    // Узорная плитка — в зале хозяина и часовне: видно, что место важное. Пол, названный
    // планом, — для комнаты или на весь склеп — главнее.
    if !missing("crypt_hall") && p.style.floor.is_none() {
        let stone = m.room_floor.first().and_then(|c| m.materials.get(c.material as usize)).map(|x| x.name.to_lowercase()).unwrap_or_default();
        let key = asset_toned("crypt_hall", if stone.contains("volcanic") { "volcanic" } else { "slate" }).key;
        let tiles = m.material_index(Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: Live::Auto, rot: 0.0 });
        for i in (0..n).filter(|&i| matches!(idea.scenes[i], Scene::Climax | Scene::Chapel) && p.rooms.get(i).is_none_or(|s| s.floor.is_none())) {
            if let Some(t) = tiles {
                let (mw, mh) = (m.rooms.w, m.rooms.h);
                m.paint(Layer::Rooms, t, &shape_mask(&rooms[i], mw, mh));
            }
        }
    }
    for (h, ends) in lay.halls.iter().zip(&gates) {
        for (seg, room, g) in [(h.door_a, h.a, ends[0]), (h.door_b, h.b, ends[1])] {
            if room >= n || g == Gate::Open {
                continue;
            }
            let pk = if g == Gate::Secret { PortalKind::Secret } else { PortalKind::DoubleDoor };
            let mut d = door(m, seg.0, seg.1, pk, kit);
            if let Some(leaf) = match g {
                Gate::Wood => Some(&gear.doors[0]),
                Gate::Iron => Some(&gear.doors[1]),
                Gate::Grate => Some(&gear.doors[2]),
                _ => None,
            } {
                d.asset = Some(leaf.key.clone());
                if g == Gate::Grate {
                    // Решётка — одна на весь проём.
                    d.kind = PortalKind::Door;
                }
            }
            m.portals.push(d);
        }
    }
    // До обстановки: сцены и проверка видят тайную дверь уже в стене.
    wall_up_secrets(m);
    let order = bfs(rooms, &lay.halls);
    let number = |i: usize| order.iter().position(|&j| j == i).unwrap_or(i) + 1;
    let mut loot = idea.loot.clone();
    if p.options.fill {
        let no_exit = !idea.scenes.contains(&Scene::Exit);
        let jobs: Vec<Job> = (0..n).map(|i| job(i, idea.scenes[i], idea.loot[i], idea.danger[i], no_exit && idea.scenes[i] == Scene::Climax)).collect();
        // Каждая комната — несколькими способами, лучший первым.
        let built: Vec<Vec<Built>> = jobs
            .iter()
            .map(|job| {
                let mut v: Vec<Built> = (0..TRIES).map(|k| play(m, p, &gear, kit, job, k)).collect();
                v.sort_by(|a, b| a.score.total_cmp(&b.score));
                v
            })
            .collect();
        let edges: Vec<([f64; 2], [f64; 2])> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
        let base = (m.props.len(), m.walls.len(), m.platforms.len());
        let assemble = |m: &mut Map, pick: &[usize]| {
            m.props.truncate(base.0);
            m.walls.truncate(base.1);
            m.platforms.truncate(base.2);
            for (v, &k) in built.iter().zip(pick) {
                m.props.extend(v[k].props.iter().cloned());
                m.walls.extend(v[k].walls.iter().cloned());
                m.platforms.extend(v[k].platforms.iter().cloned());
            }
        };
        let home = |at: [f64; 2]| rooms.iter().position(|c| at[0] >= c.r.x as f64 - 0.5 && at[1] >= c.r.y as f64 - 0.5 && at[0] <= (c.r.x + c.r.w) as f64 + 0.5 && at[1] <= (c.r.y + c.r.h) as f64 + 0.5);
        let count = |issues: &[check::Issue]| {
            let mut v = vec![0usize; n];
            for i in issues.iter().filter_map(|i| home(i.at)) {
                v[i] += 1;
            }
            v
        };
        // Комнаты друг от друга не зависят: способ с наименьшим числом замечаний у каждой свой.
        let mut pick = vec![0usize; n];
        assemble(m, &pick);
        let mut bad = count(&audit(m, &edges));
        for round in 1..TRIES {
            if bad.iter().all(|b| *b == 0) {
                break;
            }
            let next: Vec<usize> = (0..n).map(|i| if bad[i] > 0 { round } else { pick[i] }).collect();
            assemble(m, &next);
            let now = count(&audit(m, &edges));
            for i in 0..n {
                if bad[i] > 0 && now[i] < bad[i] {
                    (pick[i], bad[i]) = (next[i], now[i]);
                }
            }
        }
        assemble(m, &pick);
        for (i, (v, &k)) in built.iter().zip(&pick).enumerate() {
            warn.extend(v[k].warn.iter().cloned());
            loot[i] = v[k].loot;
        }
        // Ни один способ не прошёл проверку — об этом говорится, а не молчится.
        let tight: Vec<String> = order.iter().filter(|&&i| bad[i] > 0).map(|&i| number(i).to_string()).collect();
        if !tight.is_empty() {
            warn.push(format!("тесно в комнатах: {} (подробности — «Проверка»)", tight.join(", ")));
        }
    }
    for &i in &order {
        let name = p.rooms.get(i).map(|s| s.name.trim()).filter(|s| !s.is_empty()).unwrap_or(name_of(idea.scenes[i]));
        let text = if name.is_empty() { format!("{}", number(i)) } else { format!("{}. {name}", number(i)) };
        let note = match (idea.danger[i], loot[i]) {
            (0, 0) => String::new(),
            (d, 0) => format!("опасность {d}"),
            (0, l) => format!("добыча {l}"),
            (d, l) => format!("опасность {d} · добыча {l}"),
        };
        tag(m, &rooms[i], text, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Kind, Options};
    use crate::plan::{DungeonKind, RoomSpec};

    fn plan(kind: DungeonKind, seed: &str, rooms: u32) -> Plan {
        let o = Options { kind: Kind::Dungeon, seed: seed.into(), rooms, dungeon: kind, ..Options::default() };
        Plan::random(&o, [50, 40])
    }

    fn built(p: &Plan) -> Map {
        let mut m = Map::new(50, 40);
        crate::procgen::build(&mut m, p, 0, Palette::builtin()).unwrap();
        m
    }

    fn named(m: &Map, name: &str) -> usize {
        m.labels.iter().filter(|l| l.text.ends_with(&format!(". {name}"))).count()
    }

    #[test]
    fn crypts_repeat_by_seed_and_pass_the_map_check() {
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        let mut issues = Vec::new();
        for k in 0..40 {
            let p = plan(DungeonKind::Crypt, &format!("склеп {k}"), 8 + k % 8);
            let m = built(&p);
            if k % 8 == 0 {
                let again = built(&p);
                assert_eq!(serde_json::to_string(&m.props).unwrap(), serde_json::to_string(&again.props).unwrap(), "склеп {k} не повторился");
                assert_eq!(serde_json::to_string(&m.labels).unwrap(), serde_json::to_string(&again.labels).unwrap());
            }
            for r in ROLES.iter().chain(TALES) {
                *seen.entry(r.name).or_default() += named(&m, r.name);
            }
            let tales: usize = TALES.iter().map(|r| named(&m, r.name)).sum();
            assert!(tales <= 1, "склеп {k}: событий {tales}");
            assert_eq!(named(&m, "Гробница"), 1, "склеп {k}");
            assert_eq!(m.props.iter().filter(|q| q.asset.ends_with("stairs")).count(), 1, "склеп {k}: спуск один");
            let edges: Vec<_> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
            issues.extend(audit(&m, &edges).into_iter().map(|i| format!("склеп {k}: {}", i.text)));
        }
        println!("{seen:?}");
        assert!(issues.is_empty(), "{issues:#?}");
        assert!(seen.values().all(|&n| n > 0), "сцена не встречается: {seen:?}");
    }

    #[test]
    fn a_planned_exit_is_the_only_way_down() {
        for kind in DungeonKind::ALL {
            for seed in ["спуск", "лестница", "провал"] {
                let mut p = plan(kind, seed, 8);
                p.rooms = (0..8).map(|i| RoomSpec::new(format!("r{i}"), if i == 4 { Role::Exit } else { Role::Auto })).collect();
                let m = built(&p);
                let stairs = m.props.iter().filter(|q| q.asset.ends_with("stairs")).count();
                assert_eq!(stairs, 1, "{kind:?} {seed}: спусков {stairs}");
            }
        }
    }

    /// Замечания проверки карты, построенной с этим подбором.
    fn remarks(m: &Map) -> Vec<String> {
        let edges: Vec<_> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
        audit(m, &edges).into_iter().map(|i| i.text).collect()
    }

    fn rooms_of(p: &Plan, size: [i32; 2]) -> Layout {
        let [lo, hi] = p.options.room_size.map(|v| v as i32);
        grow(size[0], size[1], p.rooms.len(), lo, hi, p.options.loops, &mut Rng::new(&format!("{}/dungeon", p.seed)))
    }

    #[test]
    fn abandoned_crypts_keep_their_doors_clear() {
        // Обломки запустения ставят помощники на клетках: до створа они сами не меряют.
        for k in 0..24 {
            let mut p = plan(DungeonKind::Crypt, &format!("запустение {k}"), 6 + k % 10);
            p.mood = Mood::Abandoned;
            let found = remarks(&built(&p));
            assert!(found.is_empty(), "запустение {k}: {found:#?}");
        }
    }

    #[test]
    fn tiny_crypts_fit_the_tomb_and_the_stairs() {
        // Две комнаты: спуск — в самой гробнице, и лестница не ложится на саркофаг.
        for k in 0..40 {
            for size in [[14, 12], [20, 20], [30, 20]] {
                let o = Options { kind: Kind::Dungeon, seed: format!("тесно {k}"), rooms: 2, dungeon: DungeonKind::Crypt, ..Options::default() };
                let p = Plan::random(&o, size);
                let mut m = Map::new(size[0], size[1]);
                crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
                let found = remarks(&m);
                assert!(found.is_empty(), "тесно {k} {size:?}: {found:#?}");
            }
        }
    }

    #[test]
    fn the_stairs_in_a_narrow_tomb_can_be_reached() {
        // Две узкие комнаты в запустении: за саркофагом, сундуком и обломками — спуск.
        for (seed, size, loops) in [("свежий 418", [36, 50], 0.5), ("свежий 1177", [60, 45], 0.1), ("узко 1", [40, 30], 0.1), ("узко 2", [40, 30], 0.1)] {
            let o = Options { kind: Kind::Dungeon, seed: seed.into(), rooms: 2, min_size: 4, max_size: 8, loops, dungeon: DungeonKind::Crypt, ..Options::default() };
            let mut p = Plan::random(&o, size);
            p.mood = Mood::Abandoned;
            let mut m = Map::new(size[0], size[1]);
            crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let lay = rooms_of(&p, size.map(|v| v as i32));
            let stairs = m.props.iter().find(|q| q.asset.ends_with(":stairs")).expect("спуск");
            let k = lay.rooms.iter().position(|c| c.has(stairs.pos[0] as i32, stairs.pos[1] as i32)).unwrap();
            let r = lay.rooms[k].r;
            // Фишка радиусом 0,3 по сетке в четверть клетки.
            let low = ["stairs", "candle", "skull", "bones", "coins", "cobweb", "shovel", "pickaxe"];
            let solid: Vec<[f32; 4]> = m.props.iter().filter(|q| !low.iter().any(|w| q.asset.contains(w))).map(|q| {
                let shape = library::visible_shape(&Default::default(), &q.asset).map_or([-0.4, -0.4, 0.4, 0.4], |v| v.0);
                let (w, h) = (q.size[0] * q.scale, q.size[1] * q.scale);
                let (sn, cs) = q.rot.to_radians().sin_cos();
                let at = |x: f32, y: f32| [q.pos[0] + x * w * cs - y * h * sn, q.pos[1] + x * w * sn + y * h * cs];
                let c = [at(shape[0], shape[1]), at(shape[2], shape[1]), at(shape[2], shape[3]), at(shape[0], shape[3])];
                c.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])])
            }).collect();
            let free = |q: [f32; 2]| q[0] > r.x as f32 + 0.25 && q[1] > r.y as f32 + 0.25 && q[0] < (r.x + r.w) as f32 - 0.25 && q[1] < (r.y + r.h) as f32 - 0.25 && !solid.iter().any(|b| (b[0] - q[0]).max(q[0] - b[2]).max(0.0).hypot((b[1] - q[1]).max(q[1] - b[3]).max(0.0)) < 0.3);
            let at = |i: i32, j: i32| [r.x as f32 + i as f32 * 0.25, r.y as f32 + j as f32 * 0.25];
            let door = lay.halls.iter().find_map(|h| if h.b == k { Some(h.door_b) } else if h.a == k { Some(h.door_a) } else { None }).unwrap();
            let mut todo: Vec<(i32, i32)> = (0..=r.w * 4).flat_map(|i| (0..=r.h * 4).map(move |j| (i, j))).filter(|&(i, j)| free(at(i, j)) && map::segment_distance(at(i, j), door.0, door.1) < 0.6).collect();
            let mut seen: std::collections::HashSet<(i32, i32)> = todo.iter().copied().collect();
            let mut there = false;
            while let Some((i, j)) = todo.pop() {
                let (q, b) = (at(i, j), box_of(stairs));
                there |= (b[0] - q[0]).max(q[0] - b[2]).max(0.0).hypot((b[1] - q[1]).max(q[1] - b[3]).max(0.0)) < 0.3;
                todo.extend([(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)].into_iter().filter(|&(x, y)| free(at(x, y)) && seen.insert((x, y))));
            }
            assert!(there, "{seed}: до спуска не дойти");
        }
    }

    #[test]
    fn what_could_not_be_fixed_is_said_aloud() {
        // Тесные комнаты, роли раздал план: где проверка всё же недовольна, есть предупреждение,
        // и только там.
        let (mut bad, mut quiet) = (0, 0);
        for k in 0..60 {
            let mut p = plan(DungeonKind::Crypt, &format!("вслух {k}"), 12);
            p.options.room_size = [4, 6];
            p.mood = Mood::Abandoned;
            for (i, r) in p.rooms.iter_mut().enumerate().skip(1) {
                r.role = if i % 2 == 0 { Role::Library } else { Role::Armoury };
            }
            let mut m = Map::new(50, 40);
            let r = crate::procgen::build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let (found, said) = (remarks(&m), r.warnings.iter().any(|w| w.starts_with("тесно в комнатах")));
            assert_eq!(!found.is_empty(), said, "вслух {k}: {found:#?} {:?}", r.warnings);
            (bad, quiet) = (bad + usize::from(said), quiet + usize::from(!said));
        }
        assert!(bad > 0 && quiet > 0, "с замечаниями {bad}, без {quiet} — проверять нечего");
    }

    #[test]
    fn the_crypt_is_checked_by_the_drawing_not_by_the_frame() {
        let prop = |asset: &str| Prop { asset: asset.into(), pos: [3.333, 4.0], size: [1.0, 1.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None };
        let o = drawn(0, &prop("builtin:chest"));
        assert!(o.mask.is_some() && o.vis.is_some(), "встроенная картинка меряется без подбора");
        assert!((o.x - 3.33).abs() < 1e-5, "округление — как у окна: {}", o.x);
        let key = "pack:fa.dungeondraft_pack|textures/x/Chest.webp";
        assert!(drawn(0, &prop(key)).vis.is_none(), "подбора нет — мерить нечем");
        PALETTE.with(|p| *p.borrow_mut() = Some(Palette::builtin().with_shapes(Box::new(|_| Some(([-0.25, -0.5, 0.25, 0.5], vec![3; 16]))))));
        let o = drawn(0, &prop(key));
        PALETTE.with(|p| *p.borrow_mut() = None);
        assert_eq!((o.vis, o.mask), (Some([-0.25, -0.5, 0.25, 0.5]), Some(vec![3; 16])));
    }

    #[test]
    fn a_hidden_vault_has_no_open_way_in() {
        let mut hidden = 0;
        for k in 0..200 {
            let mut p = plan(DungeonKind::Crypt, &format!("тайник {k}"), 6 + k % 10);
            p.options.loops = 0.5;
            let lay = rooms_of(&p, [50, 40]);
            let (sites, marks) = (survey(&lay), landmarks(&p, &lay.rooms));
            let idea = think(&p, &sites, settled(&p, &marks, lay.rooms.len()), marks.treasure.is_some(), &|_, _| 1.0);
            let Some(t) = marks.treasure.filter(|_| idea.hidden) else { continue };
            hidden += 1;
            for (h, ends) in lay.halls.iter().zip(passages(&p, &lay, &sites, &idea)).filter(|(h, _)| h.a == t || h.b == t) {
                // Второй вход у края карты тайный сам по себе.
                assert!(ends.contains(&Gate::Secret) || h.b >= lay.rooms.len(), "тайник {k}: открытый ход {}–{}", h.a, h.b);
            }
        }
        assert!(hidden > 30, "спрятанных {hidden} — проверять нечего");
    }

    #[test]
    fn promised_loot_is_in_the_room() {
        let mut rich = 0;
        for k in 0..40 {
            let p = plan(DungeonKind::Crypt, &format!("добыча {k}"), 6 + k % 10);
            let m = built(&p);
            let lay = rooms_of(&p, [50, 40]);
            for w in m.labels.windows(2).filter(|w| w[1].text.ends_with("добыча 2") || w[1].text.ends_with("добыча 3")) {
                let Some(c) = lay.rooms.iter().find(|c| c.has(w[0].pos[0] as i32, w[0].pos[1] as i32)) else { continue };
                rich += 1;
                // Встроенный гроб — вытянутый сундук, его выдаёт размер.
                let chest = |q: &&Prop| (q.asset.ends_with("chest") || q.asset.ends_with("chest_open")) && q.size != [0.8, 1.8];
                assert!(m.props.iter().filter(chest).any(|q| c.has(q.pos[0] as i32, q.pos[1] as i32)), "добыча {k}: «{}», {}", w[0].text, w[1].text);
            }
        }
        assert!(rich > 40, "комнат с добычей {rich}");
    }

    #[test]
    fn the_floor_named_by_the_plan_stays() {
        let tiles = || {
            let a = |n: &str| library::Asset::new(format!("pack:fa.dungeondraft_pack|textures/x/{n}.webp"), &format!("FA/{n}.webp"), library::Kind::Floor);
            Palette::from_library(&[a("Stone_Patterned_Tiles_Slate_A_04")], Box::new(crate::palette::fake_measure))
        };
        let patterned = |floor: Option<&str>| {
            let mut p = plan(DungeonKind::Crypt, "пол", 10);
            p.style.floor = floor.map(str::to_owned);
            p.assets = Assets::Library;
            let mut m = Map::new(50, 40);
            crate::procgen::build(&mut m, &p, 0, tiles()).unwrap();
            m.room_floor.iter().filter_map(|c| m.materials.get(c.material as usize)).any(|x| x.name.contains("Patterned"))
        };
        assert!(patterned(None), "без указаний в гробнице узорная плитка");
        assert!(!patterned(Some("sandstone")), "план назвал пол на весь склеп");
    }

    #[test]
    fn a_named_room_keeps_its_name_and_role() {
        let mut p = plan(DungeonKind::Crypt, "имя", 8);
        p.rooms = (0..8).map(|i| RoomSpec::new(format!("r{i}"), Role::Auto)).collect();
        p.rooms[3].name = "Покои сестёр".into();
        p.rooms[3].role = Role::Treasure;
        let m = built(&p);
        assert_eq!(named(&m, "Покои сестёр"), 1);
        assert_eq!(named(&m, "Тайник"), 0, "тайник уже назван планом");
    }
}
