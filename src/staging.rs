//! Подземелье по замыслу: общий механизм видов, у которых комната — не россыпь вещей, а сцена.
//! Раскладку комнат даёт `dungeon.rs`, а здесь решается, что в них и почему. Четыре шага, у
//! каждого свой поток случайности — правка одного не перетряхивает остальные:
//!
//! 1. **Замысел** ([`think`]): роли комнат из таблицы вида (вес, предел, каким комнатам
//!    подходит), добыча в пределах общего запаса, опасность — от добычи: что ценнее, то и
//!    стерегут. Набросков несколько, остаётся лучший.
//! 2. **Проходы** ([`Theme::passages`]): чем важнее комната, тем труднее дверь.
//! 3. **Сцены** ([`play`]): комната строится на площадке ([`Stage`]) со своими осями. Хранятся
//!    слоты («алтарь», «свечи»), а не картинки: без паков встаёт запасное или ничего.
//! 4. **Проверка** ([`audit`]): каждая комната строится несколькими способами, лучшие
//!    собираются в карту, карта идёт через ту же проверку, что и в окне «Проверка», и вдобавок
//!    фишка должна дойти до каждой двери, лестницы и сундука ([`shut`]); комната с замечанием
//!    берёт следующий вариант, не помогло — убирается мелочь, а остаток говорится вслух.
//!
//! Своё у вида — таблицы, вещи, сцены и правила проходов ([`Theme`]): склеп — `crypt.rs`,
//! темница — `prison.rs`, храм — `temple.rs`.

use super::*;
use crate::check;
use std::collections::VecDeque;
use std::ops::Deref;

// ----- вид -----

/// Вещи, нужные любому виду: ими ставят общие куски сцен. Нет ни своей картинки, ни
/// встроенной — `None` или пусто, и сцена обходится без неё.
pub(super) struct Base {
    pub(super) pillar: Pick,
    pub(super) broken: Pick,
    pub(super) brazier: Pick,
    pub(super) candle: Option<Pick>,
    pub(super) bones: Vec<Pick>,
    pub(super) skull: Option<Pick>,
    pub(super) chest: Pick,
    pub(super) chest_open: Pick,
    pub(super) coins: Vec<Pick>,
    pub(super) crates: Vec<Pick>,
    pub(super) shelf: Option<Pick>,
    pub(super) bedrolls: Vec<Pick>,
    pub(super) pickaxe: Option<Pick>,
    pub(super) shovel: Option<Pick>,
    pub(super) rubble: Vec<Pick>,
    /// Створки: деревянная, железная, решётка.
    pub(super) doors: [Pick; 3],
}

/// Набор вещей вида: свои и общие.
pub(super) trait Things: Deref<Target = Base> {}
impl<T: Deref<Target = Base>> Things for T {}

/// Вид подземелья: что в нём бывает и как это выглядит.
pub(super) trait Theme {
    type Gear: Things;
    /// Имя потоков случайности.
    const KEY: &'static str;
    const ROLES: &'static [Row];
    /// Что случилось: не больше одного на карту, и не в каждом.
    const TALES: &'static [Row];
    /// Имена опорных комнат: вход, главный зал, тайник, спуск.
    const NAMES: [&'static str; 4];
    /// Комната, для которой роли не нашлось.
    const SPARE: Scene;
    /// Тайник бывает за тайной дверью.
    const HIDES: bool;
    /// С какого числа комнат есть отдельный тайник: в маленьком подземелье место нужнее.
    const HOARD_FROM: usize = 0;

    fn gear(kit: &Kit, tone: &str, rng: &mut Rng) -> Self::Gear;
    /// Сцена для роли, названной планом.
    fn role(role: Role) -> Option<Scene>;
    /// Порядок в доме: баллы наброску за то, что у вида должно сойтись.
    fn order(_scenes: &[Scene], _sites: &[Site]) -> f32 {
        0.0
    }
    /// Чем закрыт каждый коридор: у `a` и у `b`.
    fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]>;
    /// Ход мимо коридоров — подкоп: комната и отрезок лаза на её стене. Роль, для которой хода
    /// не вышло, вид меняет сам.
    fn dig(_m: &mut Map, _g: &Self::Gear, _p: &Plan, _lay: &Layout, _idea: &mut Idea) -> Option<(usize, Segment)> {
        None
    }
    /// Свой пол важных комнат.
    fn floors(_m: &mut Map, _p: &Plan, _rooms: &[Chamber], _scenes: &[Scene]) {}
    /// Сцене нужен торец длинной стороны.
    fn gallery(job: &Job) -> bool;
    /// Стражи у двери в главный зал.
    fn sentries(s: &mut Stage<Self::Gear>, door: Segment) -> bool;
    /// Сама сцена; чего не вышло — в `missed`.
    fn play(s: &mut Stage<Self::Gear>, job: &Job, kit: &Kit);
    /// Что добавить, когда добыча сочтена.
    fn after(_s: &mut Stage<Self::Gear>, _job: &Job) {}
    /// Одна мелочь спиной к стене `side` в `t` от её начала: ею добирается голая комната.
    fn litter(s: &mut Stage<Self::Gear>, side: i32, t: f32) -> bool;
    /// Паутины в углах.
    fn webs(scene: Scene) -> i32;
}

// ----- таблица -----

/// Что за сцена в комнате.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Scene {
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
    // Темница.
    Cells,
    Pen,
    Hole,
    Guard,
    Torture,
    Warden,
    Barracks,
    Escape,
    Riot,
    // Храм.
    Niche,
    Font,
    Scriptorium,
    Refectory,
    Dormitory,
    Vestry,
    Oracle,
    Pilgrims,
    Theft,
    Collapse,
    /// Роль из плана, для которой у вида своей сцены нет.
    Plan(Role),
}

/// Что известно о комнате до выбора роли.
pub(super) struct Site {
    pub(super) area: i32,
    pub(super) short: i32,
    pub(super) long: i32,
    pub(super) rect: bool,
    /// Сколько выходов.
    pub(super) ways: usize,
    /// 0 — вход, 1 — самая дальняя комната.
    pub(super) depth: f32,
    /// Соседи через коридоры.
    pub(super) near: Vec<usize>,
}

/// Строка таблицы ролей.
pub(super) struct Row {
    pub(super) scene: Scene,
    pub(super) name: &'static str,
    pub(super) weight: f32,
    /// Не больше стольких на карту.
    pub(super) most: usize,
    /// Добыча: от и до.
    pub(super) loot: [i32; 2],
    /// Множитель веса по комнате, 0 — сюда нельзя.
    pub(super) fit: fn(&Site) -> f32,
}

pub(super) const fn row(scene: Scene, name: &'static str, weight: f32, most: usize, loot: [i32; 2], fit: fn(&Site) -> f32) -> Row {
    Row { scene, name, weight, most, loot, fit }
}

pub(super) fn yes_if(ok: bool) -> f32 {
    if ok { 1.0 } else { 0.0 }
}

/// Имя комнаты для ведущего.
pub(super) fn name_of<T: Theme>(scene: Scene) -> &'static str {
    match scene {
        Scene::Entrance => T::NAMES[0],
        Scene::Climax => T::NAMES[1],
        Scene::Treasure => T::NAMES[2],
        Scene::Exit => T::NAMES[3],
        Scene::Plan(_) => "",
        _ => T::ROLES.iter().chain(T::TALES).find(|r| r.scene == scene).map_or("", |r| r.name),
    }
}

// ----- замысел -----

/// Чем закрыт проход.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Gate {
    Open,
    Wood,
    Iron,
    Grate,
    Secret,
}

pub(super) struct Idea {
    pub(super) scenes: Vec<Scene>,
    /// Добыча и опасность комнат, 0–3.
    pub(super) loot: Vec<i32>,
    pub(super) danger: Vec<i32>,
    /// Тайник за тайной дверью.
    pub(super) hidden: bool,
}

/// Комнаты по коридорам: соседи, выходы, глубина. Тайные ходы в глубину не идут: игроки
/// о них не знают.
pub(super) fn survey(lay: &Layout) -> Vec<Site> {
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
pub(super) fn draw(rng: &mut Rng, weights: &[f32]) -> Option<usize> {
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
pub(super) fn settled<T: Theme>(p: &Plan, marks: &Marks, n: usize) -> Vec<Option<Scene>> {
    let mut fixed: Vec<Option<Scene>> = vec![None; n];
    fixed[0] = Some(Scene::Entrance);
    for (at, scene) in [(marks.climax, Scene::Climax), (marks.exit, Scene::Exit), (marks.treasure.filter(|_| n >= T::HOARD_FROM), Scene::Treasure)] {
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
            r => fixed[i] = Some(T::role(r).unwrap_or(Scene::Plan(r))),
        }
    }
    fixed
}

/// Роли, добыча и опасность. Набросков — сорок, остаётся лучший: разные комнаты рядом,
/// добычи не больше запаса. `suits` — насколько сцена встаёт в комнату `i`
/// (пробная постройка): часовня без места под скамьи часовней не будет.
pub(super) fn think<T: Theme>(p: &Plan, sites: &[Site], mut fixed: Vec<Option<Scene>>, secret: bool, suits: &dyn Fn(usize, Scene) -> f32) -> Idea {
    let n = sites.len();
    // Что случилось — одно на все наброски.
    let mut tale = Rng::new(&format!("{}/{}/tale", p.seed, T::KEY));
    if n >= 6 && tale.chance(0.75) {
        let first = tale.int(0, T::TALES.len() as i32 - 1) as usize;
        for k in 0..T::TALES.len() {
            let t = &T::TALES[(first + k) % T::TALES.len()];
            let w: Vec<f32> = (0..n).map(|i| if fixed[i].is_none() { (t.fit)(&sites[i]) * suits(i, t.scene) } else { 0.0 }).collect();
            if let Some(i) = draw(&mut tale, &w) {
                fixed[i] = Some(t.scene);
                break;
            }
        }
    }
    // Запас добычи на обычные комнаты: подземелье не лавка.
    let budget = (n as f32 * 0.6).round() as i32;
    // Пределы таблицы — на четырнадцать комнат; в большом подземелье их больше.
    let most = |row: &Row| row.most * n.div_ceil(14);
    let mut best: Option<(f32, Idea)> = None;
    for k in 0..40 {
        let mut rng = Rng::new(&format!("{}/{}/idea/{k}", p.seed, T::KEY));
        let mut scenes = fixed.clone();
        let mut used = vec![0usize; T::ROLES.len()];
        for s in scenes.iter().flatten() {
            if let Some(r) = T::ROLES.iter().position(|r| r.scene == *s) {
                used[r] += 1;
            }
        }
        // Сперва большие комнаты: часовне и галерее нужны они, катакомбе всё равно.
        let mut order: Vec<usize> = (0..n).filter(|&i| fixed[i].is_none()).collect();
        order.sort_by(|&a, &b| sites[b].area.cmp(&sites[a].area).then(a.cmp(&b)));
        for i in order {
            let w: Vec<f32> = T::ROLES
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
            scenes[i] = Some(r.map_or(T::SPARE, |r| T::ROLES[r].scene));
        }
        let scenes: Vec<Scene> = scenes.into_iter().map(|s| s.unwrap_or(T::SPARE)).collect();
        let mut loot: Vec<i32> = scenes
            .iter()
            .map(|s| match s {
                Scene::Climax | Scene::Treasure => 3,
                s => T::ROLES.iter().chain(T::TALES).find(|r| r.scene == *s).map_or(0, |r| rng.int(r.loot[0], r.loot[1])),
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
        let hidden = T::HIDES && secret && rng.chance(0.5);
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
        let kinds = T::ROLES.iter().filter(|r| scenes.contains(&r.scene)).count();
        let crowd: usize = used.iter().map(|u| u.saturating_sub(2)).sum();
        // Сколько сцен не встаёт в свои комнаты: вдвое реже — полбалла долой.
        let cramped: f32 = (0..n).filter(|&i| fixed[i].is_none()).map(|i| (-suits(i, scenes[i]).max(1e-3).log2()).clamp(0.0, 6.0)).sum();
        let score = kinds as f32 - 0.5 * cramped - 4.0 * twins as f32 - 1.5 * crowd as f32 - 0.5 * (budget - sum).abs() as f32 + T::order(&scenes, sites);
        if best.as_ref().is_none_or(|b| score > b.0 + 1e-4) {
            best = Some((score, Idea { scenes, loot, danger, hidden }));
        }
    }
    best.map(|b| b.1).unwrap_or(Idea { scenes: vec![Scene::Entrance; n], loot: vec![0; n], danger: vec![0; n], hidden: false })
}

// ----- площадка сцены -----

/// Как вещь занимает место.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    /// Мебель: не на другой мебели и не в проходе.
    Solid,
    /// Мелочь на полу: место не держит, но на чужое не ложится.
    Small,
    /// Лежит на другой вещи или плоско на полу.
    Top,
}

/// Комната, в которой ставят сцену. Свои оси: `u` — вдоль дальней стены `back`, `v` — от
/// неё к зрителю, в клетках. Сцена описана так, будто дальняя стена вверху.
pub(super) struct Stage<'a, G> {
    pub(super) m: &'a mut Map,
    pub(super) sp: Spots,
    pub(super) rng: Rng,
    pub(super) g: &'a G,
    pub(super) c: &'a Chamber,
    pub(super) doors: Vec<Segment>,
    pub(super) back: i32,
    /// Клетки, которые сцена не занимает: у дверей и на пути между ними.
    pub(super) kept: Vec<(i32, i32)>,
    /// Рамки того, что уже стоит.
    pub(super) solids: Vec<[f32; 4]>,
    /// Рисунок на полу и возвышение: ходить можно, ставить мебель — нет.
    pub(super) flats: Vec<[f32; 4]>,
    /// Что главное не встало.
    pub(super) missed: f32,
    /// Сундук стоит — закрытый или вскрытый.
    pub(super) chest: bool,
    /// Куда ещё нужен путь от двери: клетки схода с лестницы.
    pub(super) goal: Vec<(i32, i32)>,
    /// С каких номеров карты начинается эта комната: вещи, стены, помосты, проёмы, дорожки.
    pub(super) from: [usize; 5],
}

/// Углы видимой части от середины холста и их рамка.
pub(in crate::procgen) fn outline(p: &Pick, slot: &str, rot: f32, scale: f32) -> ([[f32; 2]; 4], [f32; 4]) {
    let [l, t, r, b] = bounds(p, slot, 0.0, scale);
    let (s, c) = rot.to_radians().sin_cos();
    let q = [[l, t], [r, t], [r, b], [l, b]].map(|[x, y]| [x * c - y * s, x * s + y * c]);
    let f = |i: usize, g: fn(f32, f32) -> f32| q.iter().map(|v| v[i]).reduce(g).unwrap_or(0.0);
    (q, [f(0, f32::min), f(1, f32::min), f(0, f32::max), f(1, f32::max)])
}

/// Расстояние от точки до отрезка двери.
pub(super) fn away(q: [f32; 2], (a, b): Segment) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (q[0] - a[0] - dx * t).hypot(q[1] - a[1] - dy * t)
}

/// Рамки пересекаются глубже, чем на `by`.
pub(super) fn cross(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a[2].min(b[2]) - a[0].max(b[0]) > by && a[3].min(b[3]) - a[1].max(b[1]) > by
}

/// Видимая рамка стоящей вещи при любом повороте.
pub(super) fn box_of(q: &Prop) -> [f32; 4] {
    let seen = PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.seen(&q.asset)));
    let visible = seen.map(|[l, t, r, b]| [l * q.size[0], t * q.size[1], r * q.size[0], b * q.size[1]]);
    let p = Pick { key: q.asset.clone(), size: q.size, own: true, visible, turn: 0.0 };
    let (_, b) = outline(&p, "", q.rot, q.scale);
    [q.pos[0] + b[0], q.pos[1] + b[1], q.pos[0] + b[2], q.pos[1] + b[3]]
}

/// Нарисованное у стоящей вещи — мера проверки: у встроенных картинок рамка заметно шире.
pub(super) fn inked(q: &Prop) -> [f32; 4] {
    check::seen_box(&drawn(0, q)).map(|v| v as f32)
}

/// Сторона комнаты, на которой дверь.
pub(super) fn side_of(c: &Chamber, seg: Segment) -> i32 {
    let r = c.r;
    let mid = [(seg.0[0] + seg.1[0]) / 2.0, (seg.0[1] + seg.1[1]) / 2.0];
    if seg.0[1] == seg.1[1] { if (mid[1] - r.y as f32).abs() < (mid[1] - (r.y + r.h) as f32).abs() { 0 } else { 2 } } else if (mid[0] - (r.x + r.w) as f32).abs() < (mid[0] - r.x as f32).abs() { 1 } else { 3 }
}

impl<'a, G: Things> Stage<'a, G> {
    pub(super) fn new(m: &'a mut Map, g: &'a G, c: &'a Chamber, doors: Vec<Segment>, back: i32, rng: Rng) -> Self {
        let (sp, kept) = Self::blank(m, c, &doors);
        let from = [m.props.len(), m.walls.len(), m.platforms.len(), m.portals.len(), m.paths.len()];
        Stage { m, sp, rng, g, c, doors, back, kept, solids: Vec::new(), flats: Vec::new(), missed: 0.0, chest: false, goal: Vec::new(), from }
    }

    /// Чистая комната: занятые клетки и место у дверей.
    fn blank(m: &Map, c: &Chamber, doors: &[Segment]) -> (Spots, Vec<(i32, i32)>) {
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
        for &d in doors {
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
        (sp, kept)
    }

    /// Та же комната с чистого листа: всё поставленное сценой убрано, случай идёт дальше.
    pub(super) fn anew(&mut self) {
        let [props, walls, platforms, portals, paths] = self.from;
        self.m.props.truncate(props);
        self.m.walls.truncate(walls);
        self.m.platforms.truncate(platforms);
        self.m.portals.truncate(portals);
        self.m.paths.truncate(paths);
        (self.sp, self.kept) = Self::blank(self.m, self.c, &self.doors);
        self.solids.clear();
        self.flats.clear();
        self.goal.clear();
        (self.missed, self.chest) = (0.0, false);
    }

    /// Ширина дальней стены и глубина комнаты.
    pub(super) fn along(&self) -> f32 {
        if self.back % 2 == 0 { self.c.r.w as f32 } else { self.c.r.h as f32 }
    }

    pub(super) fn deep(&self) -> f32 {
        if self.back % 2 == 0 { self.c.r.h as f32 } else { self.c.r.w as f32 }
    }

    /// Точка карты по осям сцены — и обратно.
    pub(super) fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let r = self.c.r;
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        match self.back {
            0 => [x + u, y + v],
            1 => [x + w - v, y + u],
            2 => [x + w - u, y + h - v],
            _ => [x + v, y + h - u],
        }
    }

    pub(super) fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        let r = self.c.r;
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        match self.back {
            0 => [p[0] - x, p[1] - y],
            1 => [p[1] - y, x + w - p[0]],
            2 => [x + w - p[0], y + h - p[1]],
            _ => [y + h - p[1], p[0] - x],
        }
    }

    pub(super) fn turn(&self, p: &Pick, local: f32) -> f32 {
        (self.back as f32 * 90.0 + local + p.turn).rem_euclid(360.0)
    }

    /// Где встанет середина холста и рамка вещи, чья видимая середина — в `u, v`.
    /// `None` — не влезает в форму комнаты.
    pub(super) fn seat(&self, p: &Pick, slot: &str, uv: [f32; 2], local: f32, scale: f32) -> Option<([f32; 2], [f32; 4])> {
        let rot = self.turn(p, local);
        let (q, b) = outline(p, slot, rot, scale);
        let at = self.at(uv[0], uv[1]);
        let pos = [at[0] - (b[0] + b[2]) / 2.0, at[1] - (b[1] + b[3]) / 2.0];
        q.iter().all(|v| self.c.inside([pos[0] + v[0], pos[1] + v[1]], 0.15)).then_some((pos, [pos[0] + b[0], pos[1] + b[1], pos[0] + b[2], pos[1] + b[3]]))
    }

    /// Место свободно: ни проход, ни чужая вещь.
    pub(super) fn clear(&self, b: [f32; 4]) -> bool {
        !self.solids.iter().any(|s| cross(*s, b, 0.03)) && !self.kept.iter().any(|&(x, y)| cross([x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], b, 0.12))
    }

    /// Вещь видимой серединой в `u, v`, повёрнутая на `local` от дальней стены.
    pub(super) fn put(&mut self, p: &Pick, slot: &str, uv: [f32; 2], local: f32, scale: f32, how: How) -> bool {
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

    /// Поставить на пробу: `f` ответила «нет» — её вещи и отмеченные пути убираются.
    pub(super) fn attempt(&mut self, f: impl FnOnce(&mut Self) -> bool) -> bool {
        let (to, kept, missed, chest) = (self.mark(), self.kept.len(), self.missed, self.chest);
        let goal = self.goal.clone();
        if f(self) {
            return true;
        }
        self.undo(to);
        self.kept.truncate(kept);
        self.goal = goal;
        (self.missed, self.chest) = (missed, chest);
        false
    }

    /// Вещь поверх другой, которая выступает за её край и потому тоже держит место: жаровня на
    /// борту ямы. Встаёт, только если мимо остаётся путь.
    pub(super) fn perch(&mut self, p: &Pick, slot: &str, uv: [f32; 2], scale: f32) -> bool {
        let Some((_, b)) = self.seat(p, slot, uv, 0.0, scale) else { return false };
        let shut = self.kept.iter().any(|&(x, y)| cross([x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0], b, 0.12));
        !shut
            && self.attempt(|s| {
                s.put(p, slot, uv, 0.0, scale, How::Top) && {
                    s.solids.push(b);
                    s.ways()
                }
            })
    }

    /// Спиной к стене `side` (0 — дальняя, 1 — правая, 2 — ближняя, 3 — левая) в `t` клетках
    /// от её начала; у кривой стены отступает внутрь.
    pub(super) fn hug(&mut self, p: &Pick, slot: &str, side: i32, t: f32, scale: f32, how: How) -> bool {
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
    pub(super) fn rim(&mut self, p: &Pick, slot: &str, deg: f32, local: f32, scale: f32, how: How) -> Option<f32> {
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

    pub(super) fn mark(&self) -> [usize; 4] {
        [self.m.props.len(), self.solids.len(), self.flats.len(), self.m.walls.len()]
    }

    pub(super) fn undo(&mut self, to: [usize; 4]) {
        self.m.props.truncate(to[0]);
        self.solids.truncate(to[1]);
        self.flats.truncate(to[2]);
        self.m.walls.truncate(to[3]);
    }

    /// Пути сходятся и мимо поставленного после `to`; нет — оно убирается.
    pub(super) fn ways_past(&mut self, to: [usize; 4]) -> bool {
        let (kept, missed) = (self.kept.len(), self.missed);
        if self.ways() {
            return true;
        }
        self.kept.truncate(kept);
        self.missed = missed;
        self.undo(to);
        false
    }

    /// Пара зеркально: у дальней или ближней стены — в `t` от обоих углов, у боковых —
    /// напротив друг друга. Обе или ни одной.
    pub(super) fn twin(&mut self, p: &Pick, slot: &str, side: i32, t: f32, scale: f32, how: How) -> bool {
        let to = self.mark();
        let (a, b) = if side % 2 == 0 { ((side, t), (side, self.along() - t)) } else { ((1, t), (3, t)) };
        if self.hug(p, slot, a.0, a.1, scale, how) && self.hug(p, slot, b.0, b.1, scale, how) {
            return true;
        }
        self.undo(to);
        false
    }

    /// Пара по сторонам двери, у её стены.
    pub(super) fn flank_door(&mut self, seg: Segment, p: &Pick, slot: &str, off: f32, scale: f32) -> bool {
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
    pub(super) fn ways(&mut self) -> bool {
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
    pub(super) fn to_cells(&mut self) {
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
    pub(super) fn from_cells(&mut self, from: usize) {
        let boxes: Vec<[f32; 4]> = self.m.props[from..].iter().map(box_of).collect();
        self.solids.extend(boxes);
    }

    pub(super) fn any(&mut self, of: &[Pick]) -> Option<Pick> {
        (!of.is_empty()).then(|| of[self.rng.int(0, of.len() as i32 - 1) as usize].clone())
    }

    /// Доля пола под вещами.
    pub(super) fn cover(&self) -> f32 {
        let a: f32 = self.solids.iter().chain(&self.flats).map(|b| (b[2] - b[0]) * (b[3] - b[1])).sum();
        a / (self.c.r.w * self.c.r.h) as f32
    }
}

fn middle(b: &[f32; 4]) -> [f32; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

/// `a` — рамка вещи `b` в `solids`: у повёрнутой она меньше нарисованной, но середина общая. По
/// площади отличается то, на чём вещь стоит посередине, — коврик под статуей.
fn same(a: &[f32; 4], b: &[f32; 4]) -> bool {
    let (p, q) = (middle(a), middle(b));
    let area = |o: &[f32; 4]| (o[2] - o[0]) * (o[3] - o[1]);
    (p[0] - q[0]).abs() < 0.02 && (p[1] - q[1]).abs() < 0.02 && area(a) > area(b) * 0.45
}

// ----- общие куски сцен -----

/// Одна свеча у `u, v`.
pub(super) fn candle<G: Things>(s: &mut Stage<G>, u: f32, v: f32, how: How) -> bool {
    let g = s.g;
    let turn = s.rng.int(0, 3) as f32 * 90.0;
    g.candle.as_ref().is_some_and(|p| s.put(p, "candle", [u, v], turn, 0.42, how))
}

/// Кости у `u, v` — мелочью, если есть место.
pub(super) fn spill<G: Things>(s: &mut Stage<G>, u: f32, v: f32) {
    let g = s.g;
    if let Some(b) = s.any(&g.bones) {
        let (du, dv) = (s.rng.random() as f32 - 0.5, s.rng.random() as f32 - 0.5);
        let turn = s.rng.int(0, 11) as f32 * 30.0;
        s.put(&b, "bones", [u + du, v + dv], turn, 0.6, How::Small);
    }
}

/// Колонна FA уже клетки; на принятых картах она стоит в полтора раза крупнее.
pub(super) const PILLAR: f32 = 1.5;

/// Колонны в два ряда вдоль длинной стороны, не ближе двух клеток к стене.
pub(super) fn pillars<G: Things>(s: &mut Stage<G>) {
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

/// Лестница вниз и свободный сход с неё: её рамка и встала ли она на пустое место. Негде —
/// `stairs_down` кладёт её посреди комнаты, не глядя на вещи. `path` — держать и тропу к ней
/// от двери: в гробнице, где между ними саркофаг, её заняли бы сундук и обломки.
pub(super) fn descent<G: Things>(s: &mut Stage<G>, kit: &Kit, path: bool) -> Option<([f32; 4], bool)> {
    let n = s.m.props.len();
    s.to_cells();
    let c = s.c;
    stairs_down(s.m, &mut s.sp, &mut s.rng, kit, c, true);
    // У встроенной лестницы ступени уже картинки: по рамке картинки не видно, куда сход.
    let drawn = |q: &Prop| {
        if q.asset.ends_with(":stairs") {
            let p = Pick { key: q.asset.clone(), size: q.size, own: false, visible: None, turn: 0.0 };
            let (_, b) = outline(&p, "stairs", q.rot, q.scale);
            return [q.pos[0] + b[0], q.pos[1] + b[1], q.pos[0] + b[2], q.pos[1] + b[3]];
        }
        box_of(q)
    };
    let stairs = s.m.props[n..].iter().map(drawn).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    let b = stairs?;
    let free = !s.solids.iter().any(|q| cross(*q, b, 0.03));
    let n = if free { n - sweep(s, n, b) } else { n };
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

/// Лестница (вещи с номера `n`) встаёт последней: коврик, знамя или свеча под нею торчали бы
/// из-под ступеней и убираются. Сколько убрано. Крылья божества остаются, но так хуже.
fn sweep<G: Things>(s: &mut Stage<G>, n: usize, b: [f32; 4]) -> usize {
    let mut under = Vec::new();
    for j in s.from[0]..n {
        let o = box_of(&s.m.props[j]);
        let (wide, high) = (o[2].min(b[2]) - o[0].max(b[0]), o[3].min(b[3]) - o[1].max(b[1]));
        let area = (o[2] - o[0]) * (o[3] - o[1]);
        if wide <= 0.03 || high <= 0.03 || wide * high < area * 0.08 || s.solids.iter().any(|q| same(q, &o)) {
            continue;
        }
        if s.m.props[j].asset.to_lowercase().contains("wings") {
            s.missed += 1.0;
        } else {
            under.push(j);
        }
    }
    for &j in under.iter().rev() {
        s.m.props.remove(j);
    }
    under.len()
}

/// Места у стен: сперва углы, потом вдоль.
pub(super) fn nooks<G: Things>(s: &Stage<G>) -> Vec<(i32, f32)> {
    let (w, h) = (s.along(), s.deep());
    let mut all = vec![(0, w - 0.9), (0, 0.9), (1, 0.9), (3, 0.9), (1, h - 0.9), (3, h - 0.9), (2, 0.9), (2, w - 0.9)];
    for side in [0, 1, 3, 2] {
        let len = if side % 2 == 0 { w } else { h };
        all.extend((0..((len - 2.4) * 2.0).max(0.0) as i32).map(|k| (side, 1.4 + k as f32 * 0.5)));
    }
    all
}

/// Вещь спиной к стене, где найдётся место.
pub(super) fn stash<G: Things>(s: &mut Stage<G>, p: &Pick, slot: &str, scale: f32) -> bool {
    nooks(s).into_iter().any(|(side, t)| s.hug(p, slot, side, t, scale, How::Solid))
}

/// Сундук у стены, до которого от двери доходят; нет такого места — где встанет.
pub(super) fn chest<G: Things>(s: &mut Stage<G>, open: bool, scale: f32) -> bool {
    let g = s.g;
    let (p, slot) = if open { (&g.chest_open, "chest_open") } else { (&g.chest, "chest") };
    nooks(s).into_iter().any(|(side, t)| hug_open(s, p, slot, side, t, scale)) || {
        s.missed += 0.5;
        stash(s, p, slot, scale)
    }
}

/// Вещь у стены, к которой от двери проходит фишка; путь этот остаётся свободным.
pub(super) fn hug_open<G: Things>(s: &mut Stage<G>, p: &Pick, slot: &str, side: i32, t: f32, scale: f32) -> bool {
    reachable(s, |s| s.hug(p, slot, side, t, scale, How::Solid))
}

/// Ставит `put` вещь — она остаётся, только если к ней от двери проходит фишка.
pub(super) fn reachable<G: Things>(s: &mut Stage<G>, put: impl Fn(&mut Stage<G>) -> bool) -> bool {
    s.attempt(|s| {
        let Some(&b) = put(s).then(|| s.solids.last()).flatten() else { return false };
        let near = |a: f32, b: f32| (a - 0.5).floor() as i32..(b + 0.5).ceil() as i32;
        let front = near(b[0], b[2]).flat_map(|x| near(b[1], b[3]).map(move |y| (x, y))).filter(|&(x, y)| s.c.has(x, y)).collect();
        let goal = std::mem::replace(&mut s.goal, front);
        let ok = s.ways();
        s.goal = goal;
        ok
    })
}

/// Пусто: мелочь вида у стен, пока комната не перестанет быть голой.
pub(super) fn fill<T: Theme>(s: &mut Stage<T::Gear>) {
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
        let ok = T::litter(s, side, t);
        left -= i32::from(ok);
    }
}

// ----- места и мебель -----

/// Точка по осям сцены: в `t` вдоль стены `side`, в `v` от неё.
pub(super) fn on<G: Things>(s: &Stage<G>, side: i32, t: f32, v: f32) -> [f32; 2] {
    match side {
        0 => [t, v],
        1 => [s.along() - v, t],
        2 => [t, s.deep() - v],
        _ => [v, t],
    }
}

/// Длина стены `side` и глубина комнаты от неё, в клетках.
pub(super) fn reach<G: Things>(s: &Stage<G>, side: i32) -> (i32, i32) {
    let (w, h) = (s.along() as i32, s.deep() as i32);
    if side % 2 == 0 { (w, h) } else { (h, w) }
}

/// Клетка карты у стены `side`.
pub(super) fn tile<G: Things>(s: &Stage<G>, side: i32, t: i32, v: i32) -> (i32, i32) {
    let uv = on(s, side, t as f32 + 0.5, v as f32 + 0.5);
    let p = s.at(uv[0], uv[1]);
    (p[0].floor() as i32, p[1].floor() as i32)
}

/// Половина видимой ширины и высоты вещи.
pub(super) fn half(p: &Pick, slot: &str, scale: f32) -> [f32; 2] {
    let (_, b) = outline(p, slot, p.turn, scale);
    [(b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0]
}

/// Последняя вещь стоит у самой стены: в срезанном углу за ней остался бы закуток.
pub(super) fn flush<G: Things>(s: &Stage<G>, side: i32) -> bool {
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

/// От последней вещи до рамки `b` не ближе `by`.
pub(super) fn apart<G: Things>(s: &Stage<G>, b: [f32; 4], by: f32) -> bool {
    s.solids.last().is_some_and(|q| (b[0] - q[2]).max(q[0] - b[2]).max(0.0).hypot((b[1] - q[3]).max(q[1] - b[3]).max(0.0)) >= by)
}

/// Масштаб стола: свой — по картинке, встроенный мельче и растёт, как прочая мебель.
pub(super) fn plank(p: &Pick) -> f32 {
    if p.own { 1.0 } else { FURNITURE }
}

/// Огонь `fire`: у свободной стены, подальше от другого огня, не в тупике за камерами. `most` —
/// сколько жаровен в комнате всего, вместе с уже стоящими.
pub(super) fn fires<G: Things>(s: &mut Stage<G>, fire: &Pick, taken: &[i32], most: usize) {
    let r = s.c.r;
    let (lo, hi) = ([r.x as f32, r.y as f32], [(r.x + r.w) as f32, (r.y + r.h) as f32]);
    let mut lit: Vec<[f32; 2]> = s.m.props.iter().filter(|p| p.asset == fire.key).map(|p| p.pos).filter(|q| (0..2).all(|k| q[k] > lo[k] && q[k] < hi[k])).collect();
    // Сбоку и перед жаровней есть место: в щели шириной в клетку она закрыла бы её всю.
    let airy = |s: &Stage<G>, side: i32, t: f32| {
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
                if lit.iter().all(|p| (p[0] - q[0]).hypot(p[1] - q[1]) > 3.5) && (!strict || airy(s, side, t)) && [0.95, 0.8, 0.7].into_iter().any(|k| s.hug(fire, "brazier", side, t, k, How::Solid)) {
                    lit.push(q);
                }
            }
        }
    }
    if lit.is_empty() && s.c.shape != Shape::Rect {
        let _ = [0.95, 0.75].into_iter().any(|size| (0..16).any(|k| s.rim(fire, "brazier", k as f32 * 22.5 + 11.0, 0.0, size, How::Solid).is_some()));
    }
}

// ----- комната целиком -----

/// Что построено в комнате одним из способов.
#[derive(Clone)]
pub(super) struct Built {
    pub(super) props: Vec<Prop>,
    pub(super) walls: Vec<Wall>,
    pub(super) platforms: Vec<crate::platform::Platform>,
    /// Двери внутри комнаты: у камер темницы.
    pub(super) portals: Vec<Portal>,
    /// Ковровые дорожки и борта купели.
    pub(super) paths: Vec<Path>,
    pub(super) warn: Vec<String>,
    /// Добыча, какая вышла: сундук не встал — меньше задуманной.
    pub(super) loot: i32,
    /// Где стоят вещи, названные планом: починка их не трогает.
    asked: Vec<[f32; 2]>,
    pub(super) score: f32,
}

/// Всё, что нужно комнате, кроме способа.
pub(super) struct Job<'a> {
    pub(super) i: usize,
    pub(super) c: &'a Chamber,
    pub(super) scene: Scene,
    pub(super) loot: i32,
    pub(super) danger: i32,
    pub(super) doors: Vec<Segment>,
    /// Ворота (у входа) и дверь, перед которой стоят стражи.
    pub(super) gate: Option<Segment>,
    pub(super) guard: Option<Segment>,
    /// Лестница в главном зале: тупика под спуск не нашлось.
    pub(super) stairs: bool,
    /// Лаз в стене: сцена строится от неё.
    pub(super) hole: Option<Segment>,
}

/// Все двери комнаты, с воротами у входа.
fn all_doors(job: &Job) -> Vec<Segment> {
    job.doors.iter().copied().chain(job.gate).collect()
}

/// Дальняя стена для способа `k`: сперва напротив входа, без дверей посередине; галереям —
/// торец длинной стороны.
pub(super) fn backs<T: Theme>(job: &Job) -> Vec<i32> {
    let c = job.c;
    let far = (c.entry + 2) % 4;
    let long = T::gallery(job);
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
pub(super) fn play<T: Theme>(m: &mut Map, p: &Plan, g: &T::Gear, kit: &Kit, job: &Job, k: usize) -> Built {
    let [np, nw, nf, nd, nr] = [m.props.len(), m.walls.len(), m.platforms.len(), m.portals.len(), m.paths.len()];
    let order = backs::<T>(job);
    // Запасные помощники берут картинки сами: у каждой попытки свой поток.
    let key = format!("{}/{}/room/{}/{k}", p.seed, T::KEY, job.i);
    PALETTE.with(|pal| {
        if let Some(pal) = pal.borrow().as_ref() {
            pal.seed(&key);
        }
    });
    let rng = Rng::new(&key);
    let mut warn = Vec::new();
    let doors = all_doors(job);
    let c = job.c;
    let back = job.hole.map_or(order[k / 2 % 2], |h| side_of(c, h));
    let mut s = Stage::new(m, g, c, doors, back, rng);
    // Стражи у двери в главный зал — раньше всего: они важнее рядов.
    if let Some(d) = job.guard {
        let ok = T::sentries(&mut s, d);
        s.missed += if ok { 0.0 } else { 1.0 };
    }
    T::play(&mut s, job, kit);
    // Подпись обещает сундук: без него способ хуже, а добыча меньше.
    let loot = if job.loot >= 2 && !s.chest { 1 } else { job.loot };
    s.missed += (job.loot - loot) as f32;
    T::after(&mut s, job);
    if !matches!(job.scene, Scene::Plan(_)) {
        fill::<T>(&mut s);
    }
    // Роль плана без своей сцены, запустение и вещи плана — прежними помощниками на клетках.
    s.to_cells();
    let n = s.m.props.len();
    if let Scene::Plan(role) = job.scene {
        furnish(s.m, &mut s.sp, &mut s.rng, c.r, role);
    }
    if p.mood == Mood::Abandoned {
        let old = s.m.props.len();
        furnish(s.m, &mut s.sp, &mut s.rng, c.r, Role::Ruin);
        // Глыба шире своей клетки: на ступенях и поперёк простенка ей не лежать.
        let steps = s.m.props[np..old].iter().filter(|q| q.asset == kit.stairs.key).map(inked);
        let stubs = s.m.walls[nw..].iter().flat_map(|w| w.segments()).map(|(a, b)| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
        let busy: Vec<[f32; 4]> = steps.chain(stubs).collect();
        let heaps = s.m.props.split_off(old);
        s.m.props.extend(heaps.into_iter().filter(|q| !busy.iter().any(|b| cross(*b, inked(q), -0.03))));
    }
    if let Some(spec) = p.rooms.get(job.i) {
        wanted(s.m, &mut s.sp, &mut s.rng, c.r, &spec.objects, &format!("комната «{}»", spec.id), &mut warn);
    }
    if job.i == 0 {
        wanted(s.m, &mut s.sp, &mut s.rng, c.r, &p.objects, "подземелье", &mut warn);
    }
    // Заказанное могло стоять и само, по замыслу, — тогда бережётся оно.
    let orders = p.rooms.get(job.i).map_or(&[][..], |r| &r.objects).iter().chain(if job.i == 0 { &p.objects[..] } else { &[] });
    let asked = orders.filter_map(|name| plan::object_id(name)).filter_map(|id| s.m.props[np..].iter().rev().find(|q| fits(id, &q.asset))).map(|q| q.pos).collect();
    s.from_cells(n);
    let webs = T::webs(job.scene);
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
    Built { asked, props: m.props.split_off(np), walls: m.walls.split_off(nw), platforms: m.platforms.split_off(nf), portals: m.portals.split_off(nd), paths: m.paths.split_off(nr), warn, loot, score }
}

// ----- проверка -----

/// Во сколько раз реже даётся роль, чья сцена в комнату встаёт плохо (`score` постройки).
pub(super) fn suit(score: f32) -> f32 {
    0.5f32.powf((score - 0.5).max(0.0))
}

/// Чем сцена жертвует ради прохода: 0 — мелочь, без которой она остаётся собой, 1 — шкаф или
/// колонна, их убирают вторыми. Остальное не трогают.
fn loose(p: &Prop) -> Option<u8> {
    let name = p.asset.rsplit(['/', '|', ':']).next().unwrap_or_default().to_lowercase();
    if ["shelf", "bookcase", "dresser", "wardrobe", "pillar"].iter().any(|w| name.contains(w)) {
        return Some(1);
    }
    ["rubble", "boulder", "rock_", "debris", "barrel", "crate", "sack", "brazier", "bucket", "stool", "hay", "bench", "pew", "weapon", "statue", "fallen", "mattress", "cage"].iter().any(|w| name.contains(w)).then_some(0)
}

/// Предмет глазами окна «Проверка»: по нарисованному, а не по рамке картинки, и с тем же
/// округлением — на самой грани правила иначе ответили бы по-разному.
pub(super) fn drawn(index: usize, p: &Prop) -> check::Obj {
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
        tent: p.is_tent(),
        vis: seen.map(|[l, t, r, b]| [r2(l * w), r2(t * h), r2(r * w), r2(b * h)]),
        mask,
        game: false,
    }
}

/// Карта глазами окна «Проверка»: те же правила по тем же картинкам, только без подписей.
pub(in crate::procgen) fn audit(m: &Map, room_walls: &[([f64; 2], [f64; 2])]) -> Vec<check::Issue> {
    check::run(&view(m, room_walls.iter().copied(), &|_| true))
}

/// Что стоит у дверей и затыкает проходы ([`check::ways`]).
pub(in crate::procgen) fn audit_ways(m: &Map) -> Vec<check::Issue> {
    check::ways(&view(m, m.room_edges().into_iter().map(|s| (s.0.map(f64::from), s.1.map(f64::from))), &|_| true))
}

/// То же у одного места `r`: вся карта на каждую примерку — минуты на большом городе.
pub(in crate::procgen) fn audit_ways_near(m: &Map, room_walls: &[([f64; 2], [f64; 2])], r: Room) -> Vec<check::Issue> {
    check::ways(&beside(m, room_walls, r, AROUND).0)
}

/// То же под открытым небом: дома — по крышам, как их видит окно «Проверка».
pub(in crate::procgen) fn audit_open(m: &Map) -> Vec<check::Issue> {
    let edges = m.room_edges().into_iter().map(|s| (s.0.map(f64::from), s.1.map(f64::from)));
    let mut all = view(m, edges, &|_| true);
    let pt = |q: [f32; 2]| q.map(f64::from);
    all.houses = m.roofs.iter().enumerate().map(|(index, r)| check::House { index, area: Some([r.a[0], r.a[1], r.b[0], r.b[1]].map(f64::from)), points: Vec::new(), flat: r.shape == RoofShape::Flat }).collect();
    let n = m.roofs.len();
    all.houses.extend(m.outline_roofs.iter().enumerate().filter_map(|(i, r)| {
        let p = r.pieces.first()?;
        Some(check::House { index: n + i, area: None, points: p.rings.first()?.iter().map(|&q| pt(q)).collect(), flat: p.form == crate::map::RoofForm::Flat })
    }));
    check::run(&all)
}

/// До чего фишка от `from` не доходит: номера целей ([`check::cut_off`]). Кучи щебня, о которых
/// проверка молчит, здесь — преграда.
#[cfg(test)]
pub(in crate::procgen) fn out_of_reach(m: &Map, from: [f64; 4], goals: &[([f64; 4], f64)]) -> Vec<usize> {
    let edges = m.room_edges().into_iter().map(|s| (s.0.map(f64::from), s.1.map(f64::from)));
    check::cut_off(&view(m, edges, &|_| true), [0.0, 0.0, m.width as f64, m.height as f64], from, goals)
}

/// Карта глазами проверки; предметы — только там, где `there`.
fn view(m: &Map, room_walls: impl Iterator<Item = ([f64; 2], [f64; 2])>, there: &dyn Fn([f64; 2]) -> bool) -> check::Input {
    let pt = |q: [f32; 2]| [q[0] as f64, q[1] as f64];
    let edge = |q: [f64; 2]| q.map(|v| (v * 100.0).round() / 100.0);
    let objs = m.props.iter().enumerate().filter(|(_, p)| !p.in_ground() && there(pt(p.pos))).map(|(i, p)| drawn(i, p)).collect();
    check::Input {
        width: m.width as f64,
        height: m.height as f64,
        objs,
        houses: Vec::new(),
        doors: m.portals.iter().enumerate().map(|(index, d)| check::Door { index, a: pt(d.a), b: pt(d.b), window: d.kind == PortalKind::Window, opening: d.kind == PortalKind::Opening, secret: d.kind == PortalKind::Secret }).collect(),
        labels: Vec::new(),
        walls: m.walls.iter().map(|w| check::Line { points: w.points.iter().map(|&q| pt(q)).collect(), closed: w.closed }).collect(),
        room_walls: room_walls.map(|(a, b)| (edge(a), edge(b))).collect(),
        rails: Vec::new(),
        tracks: Vec::new(),
    }
}

/// Дальше стольких клеток от комнаты проверка не смотрит: обход в проходе — до восьми.
const AROUND: f64 = 11.0;

/// То же для одной комнаты: в счёт только то, что рядом. Вся карта на каждую пробу — секунды на
/// большом подземелье; последнее слово всё равно за полной проверкой.
fn audit_near(m: &Map, room_walls: &[([f64; 2], [f64; 2])], r: Room) -> Vec<check::Issue> {
    let (part, [x0, y0]) = beside(m, room_walls, r, AROUND);
    let mut found = check::run(&part);
    found.iter_mut().for_each(|i| i.at = [i.at[0] + x0, i.at[1] + y0]);
    found
}

/// Кусок карты вокруг комнаты, не дальше `by` клеток от неё, и где его левый верхний угол.
fn beside(m: &Map, room_walls: &[([f64; 2], [f64; 2])], r: Room, by: f64) -> (check::Input, [f64; 2]) {
    let (x0, y0) = ((r.x as f64 - by).max(0.0), (r.y as f64 - by).max(0.0));
    let (x1, y1) = (((r.x + r.w) as f64 + by).min(m.width as f64), ((r.y + r.h) as f64 + by).min(m.height as f64));
    let near = |a: [f64; 2], b: [f64; 2]| a[0].min(b[0]) < x1 && a[0].max(b[0]) > x0 && a[1].min(b[1]) < y1 && a[1].max(b[1]) > y0;
    let mut part = view(m, room_walls.iter().copied().filter(|&(a, b)| near(a, b)), &|q| q[0] > x0 && q[0] < x1 && q[1] > y0 && q[1] < y1);
    let shift = |q: &mut [f64; 2]| *q = [q[0] - x0, q[1] - y0];
    (part.width, part.height) = (x1 - x0, y1 - y0);
    part.walls.retain(|w| w.points.windows(2).any(|s| near(s[0], s[1])));
    part.doors.retain(|d| near(d.a, d.b));
    part.objs.iter_mut().for_each(|o| (o.x, o.y) = (o.x - x0, o.y - y0));
    part.walls.iter_mut().flat_map(|w| &mut w.points).for_each(shift);
    part.room_walls.iter_mut().for_each(|(a, b)| [a, b].into_iter().for_each(shift));
    part.doors.iter_mut().for_each(|d| [&mut d.a, &mut d.b].into_iter().for_each(shift));
    (part, [x0, y0])
}

/// Сундук по имени файла: `chest`, `Treasure_Chest_…`, но не нагрудник `Armor_Chest_…`.
pub(super) fn is_chest(asset: &str) -> bool {
    let file = asset.rsplit(['/', '|', ':']).next().unwrap_or_default().to_lowercase();
    file.contains("chest") && !file.contains("armor")
}

/// Двери, лестница и сундуки комнаты, до которых фишка от первой двери не доходит. Пути на клетках
/// ([`Stage::ways`]) не видят ни осыпи, ни мелочи, поставленной после них, а проверка
/// «Проход перегорожен» не знает, что сундук должны открыть.
pub(super) fn shut(m: &Map, room_walls: &[([f64; 2], [f64; 2])], c: &Chamber, doors: &[Segment], stairs: &str) -> Vec<[f64; 2]> {
    let (part, [x0, y0]) = beside(m, room_walls, c.r, 1.0);
    // Полоса у створа: клетка вглубь, без косяков.
    let sill = |d: &Segment| {
        let (a, b) = ([d.0[0].min(d.1[0]), d.0[1].min(d.1[1])], [d.0[0].max(d.1[0]), d.0[1].max(d.1[1])]);
        let s = match side_of(c, *d) {
            0 => [a[0] + 0.3, a[1], b[0] - 0.3, a[1] + 1.0],
            2 => [a[0] + 0.3, a[1] - 1.0, b[0] - 0.3, a[1]],
            1 => [a[0] - 1.0, a[1] + 0.3, a[0], b[1] - 0.3],
            _ => [a[0], a[1] + 0.3, a[0] + 1.0, b[1] - 0.3],
        };
        [s[0] as f64 - x0, s[1] as f64 - y0, s[2] as f64 - x0, s[3] as f64 - y0]
    };
    let sills: Vec<[f64; 4]> = doors.iter().map(sill).collect();
    let Some(&first) = sills.first() else { return Vec::new() };
    let r = c.r;
    let room = [r.x as f64 - x0, r.y as f64 - y0, (r.x + r.w) as f64 - x0, (r.y + r.h) as f64 - y0];
    let inside = |o: &&check::Obj| o.x >= room[0] && o.y >= room[1] && o.x <= room[2] && o.y <= room[3];
    let own: Vec<&check::Obj> = part.objs.iter().filter(inside).collect();
    // Вытянутый «сундук» — гроб из встроенных картинок, его не открывают.
    let chest = |o: &check::Obj| is_chest(&m.props[o.index].asset) && m.props[o.index].size != [0.8, 1.8];
    let chests = own.iter().filter(|o| chest(o)).map(|o| check::seen_box(o));
    // Пролёт сложен из кусков: цель — весь.
    let flight = own.iter().filter(|o| m.props[o.index].asset == stairs).map(|o| check::seen_box(o)).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    let goals: Vec<([f64; 4], f64)> = sills.into_iter().map(|b| (b, 0.0)).chain(chests.chain(flight).map(|b| (b, 0.65))).collect();
    check::cut_off(&part, room, first, &goals).into_iter().map(|i| goals[i].0).map(|b| [(b[0] + b[2]) / 2.0 + x0, (b[1] + b[3]) / 2.0 + y0]).collect()
}

/// Сколько способов пробует каждая комната; починка перебирает их все.
pub(super) const TRIES: usize = 6;

/// Подпись для ведущего — на свободном месте комнаты, ближе к середине; тесно — мельче.
pub(super) fn tag(m: &mut Map, c: &Chamber, text: String, note: String) {
    let r = c.r;
    let room = [r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32];
    let boxes: Vec<[f32; 4]> = m.props.iter().map(box_of).filter(|b| cross(*b, room, 0.0)).collect();
    // Простенки и решётки внутри комнаты: поперёк них подпись не прочесть.
    let bars: Vec<[f32; 4]> = m
        .walls
        .iter()
        .flat_map(|w| {
            let half = m.wall_look(w).width / 2.0;
            w.segments().map(move |(a, b)| [a[0].min(b[0]) - half, a[1].min(b[1]) - half, a[0].max(b[0]) + half, a[1].max(b[1]) + half])
        })
        .filter(|b| cross(*b, room, 0.0))
        .collect();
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
    let mut spills = false;
    for size in [0.5f32, 0.42, 0.35, 0.28, 0.22] {
        // Совсем мелко — только если иначе подпись ляжет на предмет или вылезет за стену.
        if size < 0.3 && !spills && best.as_ref().is_some_and(|b| b.0 < 40.0) {
            break;
        }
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
                let out = (room[0] + 0.15 - b[0]).max(0.0) + (b[2] - room[2] + 0.15).max(0.0) + (room[1] + 0.15 - b[1]).max(0.0) + (b[3] - room[3] + 0.15).max(0.0);
                // Мельче — только если крупной места нет.
                let hits = angles.iter().filter(|a| a[0] > b[0] && a[0] < b[2] && a[1] > b[1] && a[1] < b[3]).count() + bars.iter().filter(|w| cross(**w, b, 0.0)).count();
                let cost = hits as f32 * 40.0 + over * 30.0 + out * 40.0 + (q[0] - mid[0]).hypot(q[1] - mid[1]) * 0.2 + (0.5 - size) * 20.0;
                if best.as_ref().is_none_or(|b| cost < b.0 - 1e-4) {
                    name.pos = [q[0], q[1] - sh];
                    small.pos = [q[0], q[1] + nh];
                    best = Some((cost, name.clone(), small.clone()));
                    spills = out > 0.1;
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
pub(super) fn gate_at(c: &Chamber, gate: Segment) -> Segment {
    let r = c.r;
    let (a, b) = gate;
    match c.entry {
        0 => ([a[0], r.y as f32], [b[0], r.y as f32]),
        2 => ([a[0], (r.y + r.h) as f32], [b[0], (r.y + r.h) as f32]),
        1 => ([(r.x + r.w) as f32, a[1]], [(r.x + r.w) as f32, b[1]]),
        _ => ([r.x as f32, a[1]], [r.x as f32, b[1]]),
    }
}

/// Двери, обстановка и подписи подземелья вида `T`. Пол и стены комнат уже готовы.
pub(super) fn build<T: Theme>(m: &mut Map, p: &Plan, lay: &Layout, kit: &Kit, tone: &str, warn: &mut Vec<String>) {
    let rooms = &lay.rooms;
    let n = rooms.len();
    let sites = survey(lay);
    let gear = T::gear(kit, tone, &mut Rng::new(&format!("{}/{}/gear", p.seed, T::KEY)));
    let marks = landmarks(p, rooms);
    // Перед главным залом — стражи: в комнате, из которой в него входят.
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
        hole: None,
    };
    // Пробная постройка: каждая сцена в каждой свободной комнате.
    let fixed = settled::<T>(p, &marks, n);
    let mut tried: BTreeMap<(usize, &str), f32> = BTreeMap::new();
    for i in (0..n).filter(|&i| p.options.fill && fixed[i].is_none()) {
        for row in T::ROLES.iter().chain(T::TALES).filter(|r| (r.fit)(&sites[i]) > 0.0) {
            let one = job(i, row.scene, 1, 1, false);
            let score = (0..3).map(|k| play::<T>(m, p, &gear, kit, &one, k).score).fold(f32::MAX, f32::min);
            tried.insert((i, row.name), suit(score));
        }
    }
    let mut idea = think::<T>(p, &sites, fixed, marks.treasure.is_some(), &|i, scene| tried.get(&(i, name_of::<T>(scene))).copied().unwrap_or(1.0));
    let hole = T::dig(m, &gear, p, lay, &mut idea);
    let gates = T::passages(p, lay, &sites, &idea);
    T::floors(m, p, rooms, &idea.scenes);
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
        let jobs: Vec<Job> = (0..n).map(|i| Job { hole: hole.filter(|h| h.0 == i).map(|h| h.1), ..job(i, idea.scenes[i], idea.loot[i], idea.danger[i], no_exit && idea.scenes[i] == Scene::Climax) }).collect();
        // Каждая комната — несколькими способами, лучший первым.
        let built: Vec<Vec<Built>> = jobs
            .iter()
            .map(|job| {
                let mut v: Vec<Built> = (0..TRIES).map(|k| play::<T>(m, p, &gear, kit, job, k)).collect();
                v.sort_by(|a, b| a.score.total_cmp(&b.score));
                v
            })
            .collect();
        let edges: Vec<([f64; 2], [f64; 2])> = m.room_edges().iter().map(|(a, b)| ([a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64])).collect();
        let base = (m.props.len(), m.walls.len(), m.platforms.len(), m.portals.len(), m.paths.len());
        let assemble = |m: &mut Map, pick: &[usize]| {
            m.props.truncate(base.0);
            m.walls.truncate(base.1);
            m.platforms.truncate(base.2);
            m.portals.truncate(base.3);
            m.paths.truncate(base.4);
            for (v, &k) in built.iter().zip(pick) {
                m.props.extend(v[k].props.iter().cloned());
                m.walls.extend(v[k].walls.iter().cloned());
                m.platforms.extend(v[k].platforms.iter().cloned());
                m.portals.extend(v[k].portals.iter().cloned());
                m.paths.extend(v[k].paths.iter().cloned());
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
        // Дверь, лестница или сундук, к которым не подойти, — тоже замечание, хоть окно «Проверка» и смотрит
        // только на проходы.
        let closed = |m: &Map, i: usize| shut(m, &edges, &rooms[i], &all_doors(&jobs[i]), &kit.stairs.key);
        let of = |m: &Map, i: usize| -> Vec<[f64; 2]> {
            let seen = audit_near(m, &edges, rooms[i].r).into_iter().map(|q| q.at).filter(|at| home(*at) == Some(i));
            seen.chain(closed(m, i)).collect()
        };
        // Комнаты друг от друга не зависят: способ с наименьшим числом замечаний у каждой свой.
        let mut pick = vec![0usize; n];
        assemble(m, &pick);
        let mut bad = count(&audit(m, &edges));
        for (i, bad) in bad.iter_mut().enumerate() {
            *bad += closed(m, i).len();
        }
        let sick: Vec<usize> = (0..n).filter(|&i| bad[i] > 0).collect();
        for &i in &sick {
            for k in 1..TRIES {
                if bad[i] == 0 {
                    break;
                }
                let was = std::mem::replace(&mut pick[i], k);
                assemble(m, &pick);
                let now = of(m, i).len();
                if now < bad[i] {
                    bad[i] = now;
                } else {
                    pick[i] = was;
                }
            }
        }
        assemble(m, &pick);
        for (i, (v, &k)) in built.iter().zip(&pick).enumerate() {
            warn.extend(v[k].warn.iter().cloned());
            loot[i] = v[k].loot;
        }
        // Ни один способ не прошёл — убирается мелочь, которая загородила дорогу: от места
        // замечания наружу, пока не станет лучше, а лишнее из убранного возвращается.
        let ease = |m: &mut Map, i: usize, at: [f64; 2], was: usize| {
            let asked = &built[i][pick[i]].asked;
            let all = m.props.clone();
            let far = |j: usize| (all[j].pos[0] as f64 - at[0]).hypot(all[j].pos[1] as f64 - at[1]) + loose(&all[j]).unwrap_or(0) as f64 * 2.0;
            let mut spare: Vec<usize> = (base.0..all.len()).filter(|&j| loose(&all[j]).is_some() && !asked.contains(&all[j].pos) && home(all[j].pos.map(f64::from)) == Some(i)).collect();
            spare.sort_by(|&a, &b| far(a).total_cmp(&far(b)));
            spare.truncate(8);
            let left = |m: &mut Map, out: &[usize]| {
                m.props = all.iter().enumerate().filter(|(j, _)| !out.contains(j)).map(|(_, q)| q.clone()).collect();
                of(m, i).len()
            };
            let Some(k) = (1..=spare.len()).find(|&k| left(m, &spare[..k]) < was) else {
                m.props = all;
                return false;
            };
            let mut out = spare[..k].to_vec();
            let least = left(m, &out);
            for j in spare[..k - 1].iter().copied() {
                let fewer: Vec<usize> = out.iter().copied().filter(|&q| q != j).collect();
                if left(m, &fewer) <= least {
                    out = fewer;
                }
            }
            left(m, &out);
            true
        };
        for i in (0..n).filter(|&i| bad[i] > 0).collect::<Vec<_>>() {
            // Замечаний бывает несколько, и первое — не всегда то, которое поддаётся.
            for _ in 0..4 {
                let spots = of(m, i);
                if !spots.iter().take(4).any(|&at| ease(m, i, at, spots.len())) {
                    break;
                }
            }
        }
        if !sick.is_empty() {
            bad = count(&audit(m, &edges));
        }
        // Не помогло и это — об этом говорится, а не молчится.
        let list = |bad: &dyn Fn(usize) -> bool| order.iter().filter(|&&i| bad(i)).map(|&i| number(i).to_string()).collect::<Vec<_>>().join(", ");
        let tight = list(&|i| bad[i] > 0);
        if !tight.is_empty() {
            warn.push(format!("тесно в комнатах: {tight} (подробности — «Проверка»)"));
        }
        let locked = list(&|i| bad[i] == 0 && !closed(m, i).is_empty());
        if !locked.is_empty() {
            warn.push(format!("тесно в комнатах: {locked} (не подойти к двери, лестнице или сундуку)"));
        }
    }
    for &i in &order {
        let name = p.rooms.get(i).map(|s| s.name.trim()).filter(|s| !s.is_empty()).unwrap_or(name_of::<T>(idea.scenes[i]));
        let text = if name.is_empty() { format!("{}", number(i)) } else { format!("{}. {name}", number(i)) };
        let note = match (idea.danger[i], loot[i]) {
            // Комнаты без обстановки пусты: ни врагов, ни добычи в них нет.
            _ if !p.options.fill => String::new(),
            (0, 0) => String::new(),
            (d, 0) => format!("опасность {d}"),
            (0, l) => format!("добыча {l}"),
            (d, l) => format!("опасность {d} · добыча {l}"),
        };
        tag(m, &rooms[i], text, note);
    }
}
