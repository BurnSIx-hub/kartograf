//! Склеп: таблица комнат, проходы, вещи и сцены. Как из них собирается карта — `staging.rs`.
//!
//! Сцены сняты с принятых карт: круг саркофагов вокруг жаровни, саркофаг с четырьмя свечами и
//! алтарь с покровом — Собор Алого монастыря, ряд саркофагов — его кладбище. Перед гробницей —
//! два стража, спуск — за решёткой.

use super::staging::*;
use super::*;
use std::ops::Deref;

// ----- таблица -----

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
pub(super) struct Gear {
    base: Base,
    sarcophagus: Pick,
    cracked: Pick,
    open: Option<Pick>,
    lid: Option<Pick>,
    coffins: Vec<Pick>,
    coffin_open: Option<Pick>,
    mummy: Option<Pick>,
    shroud: Option<Pick>,
    urns: Vec<Pick>,
    altar: Pick,
    cloth: Option<Pick>,
    banner: Option<Pick>,
    pew: Pick,
    statue: Pick,
    hoard: Option<Pick>,
    circle: Option<Pick>,
    book: Option<Pick>,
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
        let cracked = opt("sarcophagus_cracked").unwrap_or_else(|| sarcophagus.clone());
        let open = opt("sarcophagus_open");
        let lid = opt("sarcophagus_lid");
        let coffins = if coffins.is_empty() { vec![long("chest", 0.8, 1.8)] } else { coffins };
        let coffin_open = opt("coffin_open");
        let mummy = opt("mummy");
        let shroud = opt("shroud");
        let urns = some("urn", 3);
        let candle = opt("candle");
        let bones = {
            let v = some("bones", 4);
            if v.is_empty() { vec![kit.bones.clone()] } else { v }
        };
        let skull = opt("skull");
        let altar = kit.altar.clone();
        let banner = dyed("banner_large");
        let cloth = dyed("altar_runner");
        let pew = asset(or("pew", "bench"));
        let statue = kit.statue.clone();
        let pillar = kit.pillar.clone();
        let broken = kit.broken.clone();
        let brazier = if missing("brazier_lit") { kit.brazier.clone() } else { asset_toned("brazier_lit", fire) };
        let chest = kit.chest.clone();
        let chest_open = asset("chest_open");
        let coins = some("coins", 3);
        let hoard = opt("treasure");
        let circle = opt("magic_circle");
        let book = opt("lectern");
        let fire = asset("campfire");
        let bedrolls = some("bedroll", 2);
        let pickaxe = opt("pickaxe");
        let shovel = opt("shovel");
        let crates = some("crate_plain", 2);
        let shelf = opt("shelf_bare");
        let rubble = some(if missing("rubble_heap") { "rubble" } else { "rubble_heap" }, 6);
        let doors = [asset("door_wood"), kit.door.clone(), if missing("portcullis") { Palette::builtin_pick("door_bars") } else { asset("portcullis") }];
        Gear {
            base: Base { pillar, broken, brazier, candle, bones, skull, chest, chest_open, coins, crates, shelf, bedrolls, pickaxe, shovel, rubble, doors },
            sarcophagus,
            cracked,
            open,
            lid,
            coffins,
            coffin_open,
            mummy,
            shroud,
            urns,
            altar,
            cloth,
            banner,
            pew,
            statue,
            hoard,
            circle,
            book,
            fire,
        }
    }
}

// ----- сцены -----

type Stage<'a> = super::staging::Stage<'a, Gear>;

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
        if hug_open(s, &g.chest_open, "chest_open", side, t, 1.2) {
            if let (Some(p), Some(q)) = (s.any(&g.coins), s.m.props.last().map(|p| s.uv(p.pos))) {
                s.put(&p, "coins", [q[0] + 0.9, q[1]], 0.0, 0.8, How::Small);
            }
            break;
        }
    }
    if !s.chest {
        chest(s, true, 1.2);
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
    if s.hug(&g.chest, "chest", 0, mid[0], FURNITURE, How::Solid) {
        for (k, x) in [(-1.0, 1.15), (1.0, 1.2)] {
            let uv = [mid[0] + k * x, 0.75];
            match &g.hoard {
                Some(p) if k < 0.0 => s.put(p, "treasure", uv, 0.0, 0.75, How::Small),
                _ => s.any(&g.coins).is_some_and(|p| s.put(&p, "coins", uv, 0.0, 0.9, How::Small)),
            };
        }
    } else {
        chest(s, false, FURNITURE);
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
        if hug_open(s, &g.chest_open, "chest_open", side, t, 1.2) {
            break;
        }
    }
    urns(s, 4);
    pillars(s);
    ok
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
    chest(s, false, FURNITURE);
    free && tomb
}

/// Добыча сверх самой сцены: 1 — урны, 2 — ещё сундук.
fn goods(s: &mut Stage, loot: i32) {
    if loot <= 0 {
        return;
    }
    urns(s, 1 + loot);
    if loot >= 2 {
        chest(s, false, 1.15);
    }
}

// ----- вид -----

pub(super) struct Crypt;

impl Theme for Crypt {
    type Gear = Gear;
    const KEY: &'static str = "crypt";
    const ROLES: &'static [Row] = ROLES;
    const TALES: &'static [Row] = TALES;
    const NAMES: [&'static str; 4] = ["Вход", "Гробница", "Тайник", "Спуск"];
    const SPARE: Scene = Scene::Ossuary;
    const HIDES: bool = true;

    fn gear(kit: &Kit, tone: &str, rng: &mut Rng) -> Gear {
        Gear::new(kit, tone, rng)
    }

    fn role(role: Role) -> Option<Scene> {
        match role {
            Role::Shrine => Some(Scene::Chapel),
            Role::Storage => Some(Scene::Store),
            _ => None,
        }
    }

    fn passages(p: &Plan, lay: &Layout, sites: &[Site], idea: &Idea) -> Vec<[Gate; 2]> {
        passages(p, lay, sites, idea)
    }

    /// Узорная плитка — в зале хозяина и часовне: видно, что место важное. Пол, названный
    /// планом, — для комнаты или на весь склеп — главнее.
    fn floors(m: &mut Map, p: &Plan, rooms: &[Chamber], scenes: &[Scene]) {
        if !missing("crypt_hall") && p.style.floor.is_none() {
            let stone = m.room_floor.first().and_then(|c| m.materials.get(c.material as usize)).map(|x| x.name.to_lowercase()).unwrap_or_default();
            let key = asset_toned("crypt_hall", if stone.contains("volcanic") { "volcanic" } else { "slate" }).key;
            let tiles = m.material_index(Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() });
            for i in (0..rooms.len()).filter(|&i| matches!(scenes[i], Scene::Climax | Scene::Chapel) && p.rooms.get(i).is_none_or(|s| s.floor.is_none())) {
                if let Some(t) = tiles {
                    let (mw, mh) = (m.rooms.w, m.rooms.h);
                    m.paint(Layer::Rooms, t, &shape_mask(&rooms[i], mw, mh));
                }
            }
        }
    }

    fn gallery(job: &Job) -> bool {
        matches!(job.scene, Scene::Catacomb | Scene::Ancestors) || (job.scene == Scene::Tomb && job.c.shape == super::Shape::Rect)
    }

    fn sentries(s: &mut Stage, door: Segment) -> bool {
        let g = s.g;
        [(2.35, 0.95), (2.6, 0.95), (2.2, 0.8)].into_iter().any(|(off, scale)| s.flank_door(door, &g.statue, "statue_figure", off, scale))
    }

    fn play(s: &mut Stage, job: &Job, kit: &Kit) {
        let c = job.c;
        let short = c.r.w.min(c.r.h);
        let ok = match job.scene {
            Scene::Entrance => {
                let gate = job.gate.or(job.doors.first().copied());
                gate.is_some_and(|d| entrance(s, d))
            }
            Scene::Climax => {
                let ok = climax(s, job.danger);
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
            Scene::Tomb => {
                let round = c.shape != super::Shape::Rect;
                let ok = if round && short >= 7 && (c.r.w - c.r.h).abs() <= 1 {
                    // Дверей много, круг рвётся — тогда один саркофаг посередине.
                    ring(s, job.danger) || lone(s, job.danger)
                } else if !round && short >= 6 {
                    ranks(s, job.danger)
                } else {
                    lone(s, job.danger)
                };
                if round && short >= 7 {
                    s.ways();
                }
                ok
            }
            Scene::Catacomb => catacomb(s, job.danger),
            Scene::Ossuary => ossuary(s),
            Scene::Chapel => chapel(s),
            Scene::Ancestors => ancestors(s, job.danger),
            Scene::Embalm => embalm(s),
            Scene::Looters => looters(s),
            Scene::Rite => rite(s),
            Scene::Store => store(s),
            // Роль плана и сцены других видов.
            _ => true,
        };
        if !ok {
            s.missed += 3.0;
        }
        match job.scene {
            // Там, где добыча и есть сцена, сверх неё ничего.
            Scene::Climax | Scene::Treasure | Scene::Looters | Scene::Entrance | Scene::Exit | Scene::Embalm | Scene::Store | Scene::Plan(_) => {}
            _ => goods(s, job.loot),
        }
    }

    fn after(s: &mut Stage, job: &Job) {
        if job.scene == Scene::Climax {
            urns(s, 4);
        }
    }

    fn litter(s: &mut Stage, side: i32, t: f32) -> bool {
        let g = s.g;
        match s.rng.int(0, 4) {
            0 | 1 => s.any(&g.rubble).is_some_and(|p| s.hug(&p, "rubble", side, t, 0.9, How::Solid)),
            2 => s.any(&g.bones).is_some_and(|p| s.hug(&p, "bones", side, t, 0.65, How::Solid)),
            3 => s.any(&g.urns).is_some_and(|p| s.hug(&p, "urn", side, t, 0.85, How::Solid)),
            _ => s.hug(&g.broken, "pillar_broken", side, t, 0.9, How::Solid),
        }
    }

    fn webs(scene: Scene) -> i32 {
        match scene {
            Scene::Looters | Scene::Plan(_) => 0,
            Scene::Entrance | Scene::Exit | Scene::Chapel | Scene::Embalm => 1,
            _ => 2,
        }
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
            let mut p = plan(DungeonKind::Crypt, &format!("вслух {k}"), 14);
            (p.options.room_size, p.options.loops) = ([4, 6], if k < 30 { 0.3 } else { 1.0 });
            p.mood = Mood::Abandoned;
            // Кухне 4×6 с дверями на обоих концах стол девать некуда.
            for (i, r) in p.rooms.iter_mut().enumerate().skip(1) {
                r.role = if i % 2 == 0 { Role::Kitchen } else { Role::Bedroom };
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
        let prop = |asset: &str| Prop { asset: asset.into(), pos: [3.333, 4.0], size: [1.0, 1.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false };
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
            let idea = think::<Crypt>(&p, &sites, settled::<Crypt>(&p, &marks, lay.rooms.len()), marks.treasure.is_some(), &|_, _| 1.0);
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
