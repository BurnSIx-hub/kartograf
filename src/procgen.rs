//! Готовые карты по плану (`plan.rs`): подземелье, пещера, лес, городской квартал,
//! дом и таверна. План говорит, что и зачем, а здесь это превращается в пол, стены,
//! двери, мебель, крыши и свет встроенными ассетами. Случайная карта идёт тем же
//! путём: окно генератора пишет случайный план, строитель его исполняет.
//!
//! Один план с тем же зерном даёт одну и ту же карту: вся случайность — из `Rng`,
//! порядок обхода везде постоянный.

use crate::generate::{self, Corridor, Kind, Rng, Room};
use crate::library;
use crate::map::{self, Label, Layer, Live, Map, Material, Paint, Path, Portal, PortalKind, Prop, Roof, RoofShape, Segment, Shadows, Wall, WallStyle};
use crate::mask::{self, Brush, Mask, Shape};
use crate::palette::{Palette, Pick};
use crate::plan::{self, Assets, CaveKind, Hills, LinkKind, Mood, Plan, River, Role, Season, Size, SizeName, OUTSIDE};
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    /// Подбор ассетов на время постройки: помощники просят ассет по слоту и не
    /// таскают лишний параметр. Ставится в `build`, снимается по его концу.
    static PALETTE: RefCell<Option<Palette>> = const { RefCell::new(None) };
    /// Чем исполнены просьбы плана: на каждую — её вещи, картинка и место. По виду их не узнать:
    /// просили одну бочку, а бочек в городе сотня. Снимается вместе с подбором.
    static GRANTED: RefCell<Vec<Granted>> = const { RefCell::new(Vec::new()) };
}

type Granted = Vec<(String, [f32; 2])>;

/// Просьба исполнена этими вещами.
fn grant<'a>(things: impl Iterator<Item = &'a Prop>) {
    let things: Granted = things.map(|q| (q.asset.clone(), q.pos)).collect();
    GRANTED.with(|g| g.borrow_mut().push(things));
}

/// Снимает подбор, когда постройка кончилась — и при ошибке тоже.
struct PaletteGuard;

impl Drop for PaletteGuard {
    fn drop(&mut self) {
        PALETTE.with(|p| *p.borrow_mut() = None);
        GRANTED.with(|g| g.borrow_mut().clear());
    }
}

/// Ассет под слот: свой из библиотеки или встроенный.
fn asset(slot: &str) -> Pick {
    asset_toned(slot, "")
}

/// Ассет слота в тоне `tone` (слово имени файла), если такие есть.
fn asset_toned(slot: &str, tone: &str) -> Pick {
    PALETTE.with(|p| match p.borrow().as_ref() {
        Some(pal) if tone.is_empty() => pal.pick(slot),
        Some(pal) => pal.pick_toned(slot, tone),
        None => Palette::builtin_pick(slot),
    })
}

/// Видимая рамка стоящего предмета в клетках карты: лево, верх, право, низ.
fn prop_box(q: &crate::map::Prop) -> [f32; 4] {
    let seen = PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.seen(&q.asset)));
    let visible = seen.map(|[l, t, r, b]| [l * q.size[0], t * q.size[1], r * q.size[0], b * q.size[1]]);
    let p = Pick { key: q.asset.clone(), size: q.size, own: true, visible, turn: 0.0 };
    let [l, t, r, u] = bounds(&p, "", q.rot, q.scale);
    [q.pos[0] + l, q.pos[1] + t, q.pos[0] + r, q.pos[1] + u]
}

/// Концы нити своего ассета в клетках от середины холста, без масштаба.
fn strand_ends(p: &Pick) -> Option<[f32; 4]> {
    let e = PALETTE.with(|pal| pal.borrow().as_ref().and_then(|pal| pal.ends(&p.key)))?;
    Some([e[0] * p.size[0], e[1] * p.size[1], e[2] * p.size[0], e[3] * p.size[1]])
}

/// Ключ объекта — ассет этого слота (свой или встроенный).
fn fits(slot: &str, asset: &str) -> bool {
    PALETTE.with(|p| match p.borrow().as_ref() {
        Some(pal) => pal.fits(slot, asset),
        None => asset == key(slot),
    })
}

include!("prop_bounds.rs");

#[path = "arena.rs"]
mod arena;
#[path = "quarter.rs"]
mod quarter;
#[path = "dungeon.rs"]
mod dungeon;
#[path = "church.rs"]
mod church;
#[path = "walls.rs"]
mod walls;
#[path = "jarl.rs"]
mod jarl;
#[path = "ruins.rs"]
mod ruins;
#[path = "wilds.rs"]
mod wilds;
#[path = "wear.rs"]
mod wear;
#[path = "osm.rs"]
pub mod osm;

/// Сколько клеток у края карты отдаётся реке у дома.
const RIVER_ROOM: i32 = 9;

/// Мебель в домах крупнее настоящей: на столе играют фигурки, а не меряют комнаты.
const FURNITURE: f32 = 1.35;
/// Сколько от оси стены до предмета: половина её толщины.
const WALL_GAP: f32 = 0.2;

/// Что вышло: сколько главного (комнат, домов, деревьев) и что из плана не удалось.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub count: usize,
    pub warnings: Vec<String>,
}

/// Ключ встроенного ассета — для косяков, которые всегда встроенные.
fn key(name: &str) -> String {
    format!("{}{name}", library::BUILTIN)
}

fn mat(m: &mut Map, name: &str) -> usize {
    let k = asset(name).key;
    m.material_index(Material { name: library::label(&k), paint: Paint::Texture(k), vary: false, live: Live::Auto, rot: 0.0, seep: Default::default() }).unwrap_or(0)
}

/// Стена слота: картинка своя или встроенная, толщина — встроенной полосы.
fn wall(name: &str) -> WallStyle {
    wall_toned(name, "")
}

/// Стена слота в тоне камня `tone` (слово имени файла), если такие есть.
fn wall_toned(name: &str, tone: &str) -> WallStyle {
    let pick = asset_toned(name, tone);
    // Скала FA толщиной в свою картинку (`size` — точки / 256), прочие свои — 0,35. Решётка — тоже
    // в свою, но не толще стены: картинка бывает и квадратной.
    let width = library::builtin_wall_width(&pick.key).unwrap_or(if library::is_cliff(&pick.key) {
        pick.size[1]
    } else if library::is_bars(&pick.key) {
        pick.size[1].min(0.35)
    } else {
        0.35
    });
    WallStyle { paint: Paint::Texture(pick.key), width }
}

/// Вещи, у которых в жизни один размер: мебель, тара, каменная обстановка.
const SIZED: [&str; 32] = [
    "Altar", "Anvil", "Armchair", "Bag", "Barrel", "Bed", "Bench", "Bookcase", "Cabinet", "Cauldron", "Chair", "Chest", "Coffin", "Couch", "Crate", "Desk", "Firepit",
    "Pillar", "Rack", "Sack", "Sarcophagus", "Shelf", "Stool", "Table", "Throne", "Wardrobe",
    "Brazier", "Bucket", "Key_", "Tongs", "Torment", "Winch",
];

/// Такая вещь из пака нарисована по клетке, и крупнее она уже великанская: выше одной десятой
/// не растягивается. То же всё, что ставят с мебельной прибавкой [`FURNITURE`]: прибавка нужна
/// мелким встроенным картинкам. Деревья, верёвки, паутина и ковры растут как просят.
fn natural(p: &Pick, scale: f32) -> f32 {
    let name = library::label(&p.key);
    // Решётка «Torment» — не орудие пытки, а крышка ямы: во всю яму.
    let sized = scale == FURNITURE || (SIZED.iter().any(|w| name.contains(w)) && !name.contains("Floor_Grate"));
    if p.own && sized { scale.min(1.1) } else { scale }
}

/// Видимый предмет от центра с учётом поворота на четверти: лево, верх, право, низ.
/// У встроенных — по таблице, у своих — весь холст.
fn bounds(p: &Pick, slot: &str, rot: f32, scale: f32) -> [f32; 4] {
    extent(p, slot, rot, natural(p, scale))
}

/// Сколько клеток вещь занимает при расстановке — по запрошенному размеру: уменьшенная до
/// своего (см. [`natural`]) не должна от этого вставать теснее и ближе к дверям.
fn claim(p: &Pick, slot: &str, rot: f32, scale: f32) -> (i32, i32) {
    let [l, t, r, u] = extent(p, slot, rot, scale);
    (cells_of(r - l), cells_of(u - t))
}

fn extent(p: &Pick, slot: &str, rot: f32, scale: f32) -> [f32; 4] {
    let s = p.size;
    let whole = [-s[0] / 2.0, -s[1] / 2.0, s[0] / 2.0, s[1] / 2.0];
    let b = if p.own { p.visible.unwrap_or(whole) } else { BOUNDS.iter().find(|t| t.0 == slot).map_or(whole, |t| t.1) };
    let [l, t, r, u] = b.map(|v| v * scale);
    match (rot / 90.0).round() as i32 % 4 {
        0 => [l, t, r, u],
        1 => [-u, l, -t, r],
        2 => [-r, -u, -l, -t],
        _ => [t, -r, u, -l],
    }
}

fn cells_of(len: f32) -> i32 {
    ((len - 0.02).ceil() as i32).max(1)
}

/// Занятые клетки: объекты не налезают друг на друга и не перекрывают проходы.
#[derive(Clone)]
struct Spots {
    w: i32,
    h: i32,
    used: Vec<bool>,
    /// Беречь проходы: вещь встаёт, только если мимо неё останется где пройти
    /// ([`Spots::leaves_way`]). В самих клетках — где не ставить ничего, но пройти можно:
    /// устья ходов, место у дверей, проход к стойке, ковёр.
    clear: Option<Vec<bool>>,
    /// Клетки у створа дверей: их не отрезает и закуток в клетку-две.
    sills: Vec<(i32, i32)>,
    /// Комната, которую сейчас обставляют: за её стены обхода нет.
    room: Option<Room>,
    /// Вещь по просьбе: место важнее обхода.
    asked: bool,
}

impl Spots {
    fn new(m: &Map) -> Self {
        let (w, h) = (m.width as i32, m.height as i32);
        Self { w, h, used: vec![false; (w * h) as usize], clear: None, sills: Vec::new(), room: None, asked: false }
    }

    /// Беречь проходы в домах: к каждой двери карты, что есть и что ещё встанет, можно подойти.
    fn keep_ways(&mut self, m: &Map) {
        self.clear = Some(vec![false; self.used.len()]);
        m.portals.iter().for_each(|d| self.keep_door(d));
    }

    fn keep_door(&mut self, d: &Portal) {
        if d.kind == PortalKind::Window {
            return;
        }
        let vertical = (d.a[0] - d.b[0]).abs() < 0.01;
        let k = usize::from(vertical);
        let (c, s, e) = (d.a[1 - k].round() as i32, d.a[k].min(d.b[k]).round() as i32, d.a[k].max(d.b[k]).round() as i32);
        self.sills.extend((s..e).flat_map(|t| if vertical { [(c - 1, t), (c, t)] } else { [(t, c - 1), (t, c)] }));
    }

    /// Пройти можно, а ставить нельзя. Проходы не берегутся — клетки просто заняты.
    fn aisle(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some(clear) = &mut self.clear else { return self.block(x, y, w, h) };
        for j in y.max(0)..(y + h).min(self.h) {
            for i in x.max(0)..(x + w).min(self.w) {
                clear[(j * self.w + i) as usize] = true;
            }
        }
    }

    /// Место свободно, и мимо вещи на нём пройдут.
    fn fits(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.free(x, y, w, h) && self.leaves_way(x, y, w, h)
    }

    /// Место есть и двери не мешает: предмет у створа — по той же мерке, что окно «Проверка».
    fn takes(&self, m: &Map, (x, y, w, h): (i32, i32, i32, i32), p: &Pick, pos: [f32; 2], scale: f32) -> bool {
        let [a, b] = p.size.map(|s| s * scale);
        let reach = 0.5 + 0.4 * a.min(b) + 0.01;
        self.fits(x, y, w, h) && (self.clear.is_none() || a * b < 0.99 || !m.portals.iter().any(|d| d.kind != PortalKind::Window && map::segment_distance(pos, d.a, d.b) < reach))
    }

    fn block(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for j in y.max(0)..(y + h).min(self.h) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.used[(j * self.w + i) as usize] = true;
            }
        }
    }

    /// Вернуть место: только что занятое и не пригодившееся.
    fn unblock(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for j in y.max(0)..(y + h).min(self.h) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.used[(j * self.w + i) as usize] = false;
            }
        }
    }

    fn free(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        x >= 0 && y >= 0 && x + w <= self.w && y + h <= self.h && (y..y + h).all(|j| (x..x + w).all(|i| !self.used[(j * self.w + i) as usize]))
    }

    /// Пройдёт ли фишка, если занять эти клетки: всё свободное, чего они касаются, по-прежнему
    /// связано ходом в клетку, и обход рядом. Тупичок в клетку-две — не проход: идти туда незачем.
    /// Без `clear` проходы не в счёт.
    fn leaves_way(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        const NOOK: usize = 2;
        // В комнате обход ищется по всей комнате: она невелика, и фишка обойдёт стол кругом.
        let near = if self.room.is_some() { 8 } else { 3 };
        let Some(clear) = &self.clear else { return true };
        let taken = |i: i32, j: i32| (x..x + w).contains(&i) && (y..y + h).contains(&j);
        if (y..y + h).any(|j| (x..x + w).any(|i| clear.get((j * self.w + i) as usize).is_some_and(|c| *c))) {
            return false;
        }
        if self.asked {
            return true;
        }
        let here = |i: i32, j: i32| self.room.is_none_or(|r| i >= r.x && j >= r.y && i < r.x + r.w && j < r.y + r.h);
        let open = |(i, j): (i32, i32)| here(i, j) && (x - near..x + w + near).contains(&i) && (y - near..y + h + near).contains(&j) && !taken(i, j) && self.free(i, j, 1, 1);
        let sides = (x..x + w).flat_map(|i| [(i, y - 1), (i, y + h)]).chain((y..y + h).flat_map(|j| [(x - 1, j), (x + w, j)]));
        let mut seen: Vec<(i32, i32)> = Vec::new();
        let mut parts = 0;
        for s in sides {
            if !open(s) || seen.contains(&s) {
                continue;
            }
            let from = seen.len();
            seen.push(s);
            let mut k = from;
            while let Some(&(i, j)) = seen.get(k) {
                for n in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                    if open(n) && !seen.contains(&n) {
                        seen.push(n);
                    }
                }
                k += 1;
            }
            parts += (seen.len() - from > NOOK || seen[from..].iter().any(|q| self.sills.contains(q))) as i32;
        }
        parts < 2
    }
}

/// Объект без проверки места: `pos` — центр холста.
fn drop(m: &mut Map, name: &str, pos: [f32; 2], rot: f32, scale: f32) {
    let pick = asset(name);
    // Голые деревья FA по 8–11 клеток — втрое больше кроны: без ужатия ветви
    // накрывают весь зимний лес.
    let scale = if name == "tree_bare" && pick.own { scale * (5.0 / pick.size[0].max(pick.size[1])).min(1.0) } else { scale };
    drop_as(m, name, &pick, pos, rot, scale);
}

/// Как [`drop`], но ассет уже выбран: когда масштаб считается от его размера.
fn drop_as(m: &mut Map, name: &str, pick: &Pick, pos: [f32; 2], rot: f32, scale: f32) {
    drop_pick(m, pick, pos, rot, scale);
    let Some(p) = m.props.last_mut() else { return };
    // Слот дерева — дерево (пни, бревна и пальмы не берутся): своё тоже уходит
    // в Foundry кроной над токенами, как встроенное.
    if (name.starts_with("tree") || matches!(name, "pine" | "fir" | "encina" | "olivo")) && !crate::map::canopy_by_name(&p.asset) {
        p.canopy = Some(true);
    }
    // У встроенного дерева и куста одна картинка на все сезоны — подкрашиваем.
    if !pick.own {
        p.tint = season_tint(name);
    }
}

/// Подкраска встроенного под время года: умножение, поэтому только темнее и в цвет.
fn season_tint(slot: &str) -> Option<[u8; 3]> {
    match slot.split_once('_').map(|(_, s)| s) {
        Some("autumn") => Some([255, 150, 70]),
        Some("spring") => Some([215, 255, 190]),
        Some("winter" | "bare") => Some([120, 165, 185]),
        Some("magic") => Some([130, 160, 255]),
        _ => None,
    }
}

/// Лес по времени года: земля, пятна на ней, подстилка под деревьями, кусты.
struct ForestLook {
    ground: &'static str,
    patches: &'static str,
    under: &'static str,
    bush: &'static str,
    /// Доля голых деревьев: зимой больше половины, ранней весной немного.
    bare: f64,
    /// Сколько кустов против летнего: зимой их почти нет.
    brush: f32,
}

fn forest_look(season: Season) -> ForestLook {
    match season {
        Season::Summer => ForestLook { ground: "grass_green", patches: "grass_dry", under: "forest_floor", bush: "bush_summer", bare: 0.0, brush: 1.0 },
        Season::Spring => ForestLook { ground: "grass_green", patches: "mud", under: "moss", bush: "bush_spring", bare: 0.15, brush: 1.2 },
        Season::Autumn => ForestLook { ground: "grass_dry", patches: "forest_floor", under: "forest_floor", bush: "bush_autumn", bare: 0.1, brush: 1.0 },
        Season::Winter => ForestLook { ground: "snow", patches: "grass_frost", under: "grass_frost", bush: "bush_summer", bare: 0.55, brush: 0.3 },
        Season::Magic => ForestLook { ground: "moss", patches: "grass_green", under: "forest_floor", bush: "bush_magic", bare: 0.0, brush: 1.3 },
    }
}

/// Пещера по виду: пол, стены, пятна на полу (слот, сколько, радиус, растёкость),
/// водоём (мелкое и середина, сколько) и что стоит по пещере.
struct CaveLook {
    outside: &'static str,
    floor: &'static str,
    wall: &'static str,
    patches: [(&'static str, i32, f32, f32); 3],
    pool: Option<(&'static str, &'static str)>,
    pools: [i32; 2],
    /// Камни и прочее; повторы — чаще. Своего нет (грибов во встроенных) — пропуск.
    scatter: &'static [&'static str],
    /// Что растёт у воды.
    shore: Option<&'static str>,
    /// Размер водоёма против каменной пещеры.
    pool_size: f32,
    /// Сколько всего стоит против каменной.
    clutter: f32,
}

fn cave_look(kind: CaveKind) -> CaveLook {
    match kind {
        CaveKind::Stone => CaveLook {
            outside: "rocky_ground",
            floor: "cave_slate",
            wall: "wall_cave_stone",
            patches: [("gravel", 8, 2.2, 0.8), ("moss", 7, 1.8, 0.7), ("rocky_ground", 6, 2.4, 0.6)],
            pool: Some(("water_shallow", "water_deep")),
            pools: [1, 2],
            scatter: &["boulder", "boulder", "rubble"],
            shore: None,
            pool_size: 1.0,
            clutter: 1.0,
        },
        CaveKind::Ice => CaveLook {
            outside: "snow",
            floor: "ice",
            wall: "wall_cave_ice",
            patches: [("snow", 9, 2.4, 0.8), ("gravel", 4, 1.8, 0.7), ("cave_slate", 5, 2.2, 0.6)],
            // Подо льдом тёмная вода: полынья.
            pool: Some(("ice", "water_deep")),
            pools: [1, 2],
            scatter: &["stalagmite_ice", "stalagmite_ice", "boulder"],
            shore: None,
            pool_size: 1.3,
            clutter: 1.2,
        },
        CaveKind::Sand => CaveLook {
            outside: "sand",
            floor: "cave_sandstone",
            wall: "wall_cave_sand",
            patches: [("sand", 10, 2.6, 0.8), ("gravel", 6, 2.0, 0.7), ("rocky_ground", 4, 2.0, 0.6)],
            pool: None,
            pools: [0, 0],
            scatter: &["boulder", "rubble", "rubble"],
            shore: None,
            pool_size: 1.0,
            clutter: 1.0,
        },
        CaveKind::Swamp => CaveLook {
            outside: "mud",
            floor: "cave_earthy",
            wall: "wall_cave_moss",
            patches: [("mud", 10, 2.4, 0.8), ("moss", 9, 2.0, 0.7), ("swamp", 4, 1.6, 0.6)],
            pool: Some(("swamp_wet", "water_shallow")),
            pools: [2, 4],
            scatter: &["mushroom", "boulder", "cattail"],
            shore: Some("cattail"),
            pool_size: 1.7,
            clutter: 1.4,
        },
        CaveKind::Volcanic => CaveLook {
            outside: "ash",
            floor: "cave_volcanic",
            wall: "wall_cave_volcanic",
            patches: [("ash", 9, 2.4, 0.8), ("rocky_ground", 6, 2.2, 0.7), ("gravel", 4, 1.8, 0.6)],
            pool: Some(("lava", "lava")),
            pools: [1, 3],
            scatter: &["boulder", "boulder", "rubble"],
            shore: None,
            pool_size: 1.3,
            clutter: 1.0,
        },
        CaveKind::Fungal => CaveLook {
            outside: "rocky_ground",
            floor: "cave_slate",
            wall: "wall_cave_purple",
            patches: [("moss", 10, 2.4, 0.8), ("cave_earthy", 6, 2.2, 0.7), ("gravel", 4, 1.8, 0.6)],
            pool: Some(("water_shallow", "water_deep")),
            pools: [1, 2],
            scatter: &["mushroom_glow", "mushroom_glow", "crystal", "mushroom", "boulder"],
            shore: Some("mushroom_glow"),
            pool_size: 1.2,
            clutter: 2.2,
        },
    }
}

/// Встроенная лестница вниз: светлая верхняя ступень — к комнате, тёмный низ — к стене. Сама
/// картинка нарисована тёмным низом к комнате: так стоит лестница наверх.
fn way_down() -> Pick {
    Pick { turn: 180.0, ..Palette::builtin_pick("stairs") }
}

/// Слот, которому нет встроенной картинки и не нашлось своей: грибы, кристаллы.
fn missing(slot: &str) -> bool {
    let p = asset(slot);
    !p.own && !library::is_builtin_key(&p.key)
}

/// Дерево у построек по времени года: зимой больше половины голых.
fn season_tree(rng: &mut Rng, season: Season) -> &'static str {
    let look = forest_look(season);
    if look.bare > 0.0 && rng.chance(look.bare) { "tree_bare" } else { tree_slot(season) }
}

/// Куст у построек по времени года; зимой их почти нет — тогда ничего.
fn season_bush(rng: &mut Rng, season: Season) -> Option<&'static str> {
    let look = forest_look(season);
    (look.brush >= 1.0 || rng.chance(look.brush as f64)).then_some(look.bush)
}

/// Трава в квартале: летом и весной зелёная, осенью сухая, зимой снег, в магическом — мох.
fn town_grass(season: Season) -> (&'static str, &'static str) {
    match season {
        Season::Summer | Season::Spring => ("grass_green", "mud"),
        Season::Autumn => ("grass_dry", "mud"),
        Season::Winter => ("snow", "grass_frost"),
        Season::Magic => ("moss", "grass_green"),
    }
}

fn tree_slot(season: Season) -> &'static str {
    match season {
        Season::Summer => "tree_summer",
        Season::Spring => "tree_spring",
        Season::Autumn => "tree_autumn",
        Season::Winter => "tree_winter",
        Season::Magic => "tree_magic",
    }
}

fn drop_pick(m: &mut Map, p: &Pick, pos: [f32; 2], rot: f32, scale: f32) {
    let scale = natural(p, scale);
    m.props.push(Prop { asset: p.key.clone(), pos, size: p.size, rot, scale, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
}

/// Пролёт вниз из ступеней FA: сколько их, шаг между ними, длина и яркость самой нижней.
/// Камня в картинке ступени — пятая часть клетки: при шаге шире в щели проступает пол.
const FLIGHT_STEPS: i32 = 12;
const FLIGHT_PITCH: f32 = 0.19;
const FLIGHT_LEN: f32 = FLIGHT_STEPS as f32 * FLIGHT_PITCH;
const FLIGHT_DEPTHS: f32 = 18.0;

/// Спуск вниз: ступени по одной, каждая темнее предыдущей, уходят в черноту между двумя
/// низкими стенками. `mid` — середина пролёта, `up` — от нижнего конца к верхнему.
fn flight_down(m: &mut Map, step: &Pick, mid: [f32; 2], up: [f32; 2], scale: f32) {
    let across = [-up[1], up[0]];
    let at = |along: f32, side: f32| [mid[0] + (up[0] * along + across[0] * side) * scale, mid[1] + (up[1] * along + across[1] * side) * scale];
    // Верх картинки — к верхнему концу пролёта.
    let rot = up[0].atan2(-up[1]).to_degrees().round().rem_euclid(360.0);
    // Широкая ступень — в весь пролёт и без шва посередине, узких нужно две.
    let lanes: &[f32] = if step.size[0] >= 1.5 { &[0.0] } else { &[-0.5, 0.5] };
    // Сначала нижние: верхняя ложится поверх и тенью своей ложится на следующую.
    for j in (0..FLIGHT_STEPS).rev() {
        // Ступень нарисована у верхнего края своей клетки, под нею — её тень.
        let along = FLIGHT_LEN / 2.0 - (j as f32 * FLIGHT_PITCH + 0.5);
        let light = (255.0 - (255.0 - FLIGHT_DEPTHS) * (j as f32 / (FLIGHT_STEPS - 1) as f32).powf(0.8)) as u8;
        for &side in lanes {
            drop_pick(m, step, at(along, side), rot, scale);
            if let Some(p) = m.props.last_mut() {
                p.shadow = Some(false);
                p.tint = Some([light; 3]);
            }
        }
    }
    // Стенки по бокам: сойти в пролёт можно только сверху.
    for side in [-1.0, 1.0] {
        // Лицом обе стенки от лестницы наружу: полоса стены несимметрична, и сторону
        // задаёт направление обхода — по бокам оно встречное.
        let mut points = vec![at(FLIGHT_LEN / 2.0, side), at(-FLIGHT_LEN / 2.0, side)];
        if side > 0.0 {
            points.reverse();
        }
        m.walls.push(Wall { points, closed: false, bends: Vec::new(), low: true, style: Some(m.wall_style.clone()) });
    }
}

/// Объект в свободные клетки, `x`, `y` — левый верхний угол занятого места.
fn put(m: &mut Map, sp: &mut Spots, name: &str, x: i32, y: i32, rot: f32, scale: f32) -> bool {
    put_pick(m, sp, &asset(name), name, x, y, rot, scale)
}

#[allow(clippy::too_many_arguments)]
fn put_pick(m: &mut Map, sp: &mut Spots, p: &Pick, slot: &str, x: i32, y: i32, rot: f32, scale: f32) -> bool {
    let [l, t, r, u] = bounds(p, slot, rot, scale);
    let (fw, fh) = claim(p, slot, rot, scale);
    let pos = [x as f32 + fw as f32 / 2.0 - (l + r) / 2.0, y as f32 + fh as f32 / 2.0 - (t + u) / 2.0];
    // По ковру ходят: он ничего не перегораживает, а мебель на него не встаёт.
    if sp.room.is_some() && ["rug", "rug_round", "fur_pelt"].contains(&slot) {
        let bare = sp.free(x, y, fw, fh) && (y..y + fh).all(|j| (x..x + fw).all(|i| !sp.clear.as_ref().is_some_and(|c| c[(j * sp.w + i) as usize])));
        if bare {
            sp.aisle(x, y, fw, fh);
            drop_pick(m, p, pos, rot, scale);
        }
        return bare;
    }
    if !sp.takes(m, (x, y, fw, fh), p, pos, scale) {
        return false;
    }
    sp.block(x, y, fw, fh);
    drop_pick(m, p, pos, rot, scale);
    true
}

/// Спиной вплотную к случайной стене комнаты; `corner` — ещё и боком к соседней.
fn by_wall(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, name: &str, scale: f32, corner: bool) -> bool {
    by_side(m, sp, rng, r, name, scale, corner, &[0, 1, 2, 3])
}

/// То же, но только у стен `sides` (0 — север, 1 — восток, 2 — юг, 3 — запад).
#[allow(clippy::too_many_arguments)]
fn by_side(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, name: &str, scale: f32, corner: bool, sides: &[i32]) -> bool {
    by_side_pick(m, sp, rng, r, &asset(name), name, scale, corner, sides)
}

/// То же для уже выбранного ассета: подземелье ставит один вариант везде.
#[allow(clippy::too_many_arguments)]
fn by_side_pick(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, p: &Pick, name: &str, scale: f32, corner: bool, sides: &[i32]) -> bool {
    if sides.is_empty() {
        return false;
    }
    for _ in 0..40 {
        let side = sides[rng.int(0, sides.len() as i32 - 1) as usize];
        let rot = (side as f32 * 90.0 + p.turn) % 360.0;
        let [left, top, right, low] = bounds(p, name, rot, scale);
        let (fw, fh) = claim(p, name, rot, scale);
        if fw > r.w || fh > r.h {
            continue;
        }
        let (lo_x, hi_x, lo_y, hi_y) = (r.x, r.x + r.w - fw, r.y, r.y + r.h - fh);
        let pick_axis = |rng: &mut Rng, lo: i32, hi: i32| if corner { if rng.chance(0.5) { lo } else { hi } } else { rng.int(lo, hi) };
        let (x, y) = match side {
            0 => (pick_axis(rng, lo_x, hi_x), lo_y),
            1 => (hi_x, pick_axis(rng, lo_y, hi_y)),
            2 => (pick_axis(rng, lo_x, hi_x), hi_y),
            _ => (lo_x, pick_axis(rng, lo_y, hi_y)),
        };
        if !sp.free(x, y, fw, fh) {
            continue;
        }
        let mut pos = [x as f32 + fw as f32 / 2.0 - (left + right) / 2.0, y as f32 + fh as f32 / 2.0 - (top + low) / 2.0];
        // Предмет дотягивается до стены: клетки шире его самого.
        if x == lo_x && (side == 3 || corner) {
            pos[0] = r.x as f32 + WALL_GAP - left;
        }
        if x == hi_x && (side == 1 || corner) {
            pos[0] = (r.x + r.w) as f32 - WALL_GAP - right;
        }
        if y == lo_y && (side == 0 || corner) {
            pos[1] = r.y as f32 + WALL_GAP - top;
        }
        if y == hi_y && (side == 2 || corner) {
            pos[1] = (r.y + r.h) as f32 - WALL_GAP - low;
        }
        if !sp.takes(m, (x, y, fw, fh), p, pos, scale) {
            continue;
        }
        sp.block(x, y, fw, fh);
        drop_pick(m, p, pos, rot, scale);
        return true;
    }
    false
}

fn inside(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, name: &str, scale: f32) -> bool {
    let p = asset(name);
    let (fw, fh) = claim(&p, name, 0.0, scale);
    if fw > r.w || fh > r.h {
        return false;
    }
    let done = (0..16).any(|_| {
        let (x, y) = (rng.int(r.x, r.x + r.w - fw), rng.int(r.y, r.y + r.h - fh));
        put_pick(m, sp, &p, name, x, y, 0.0, scale)
    });
    if done
        && !p.own
        && let Some(q) = m.props.last_mut()
    {
        q.tint = season_tint(name);
    }
    done
}

fn pick<'a>(rng: &mut Rng, of: &[&'a str]) -> &'a str {
    of[rng.int(0, of.len() as i32 - 1) as usize]
}

/// Стол с местами вокруг. Занимает 3×4 клетки от `x`, `y`. Сиденья придвинуты
/// вплотную: по клеткам они отъезжали на полклетки. Стол кладётся после них, так что
/// чуть задвинутое сиденье уходит под столешницу, а не лежит на ней.
/// Место под обеденный стол со стульями и шаг между ними: у готовых наборов FA
/// (обычно 2×2) — 2×2 и проход в клетку, у своих стола со стульями — 3×4.
fn dining_cell() -> (i32, i32) {
    if missing("dining_set") {
        return (3, 4);
    }
    // Место — под самый мелкий набор слота (`dining` из шести попыток берёт тот,
    // что влез): у FA есть 2×2, а в своих бывают только 3×3, и в клетку 2×2 такой
    // не влезал — зал таверны оставался без столов. Мерим по именам, а не выбором:
    // выбор тянет случайное и сдвинул бы всю раскладку.
    let keys = PALETTE.with(|p| p.borrow().as_ref().map(|pal| pal.keys("dining_set")).unwrap_or_default());
    let small = keys.iter().filter_map(|k| library::size_from_name(&library::label(k))).map(|s| s[0].max(s[1])).fold(f32::INFINITY, f32::min);
    let c = if small.is_finite() { (small - 0.25).ceil().max(2.0) as i32 } else { 2 };
    (c, c)
}

fn dining(m: &mut Map, sp: &mut Spots, rng: &mut Rng, x: i32, y: i32) -> bool {
    let (cw, ch) = dining_cell();
    if !sp.fits(x, y, cw, ch) {
        return false;
    }
    sp.block(x, y, cw, ch);
    // Готовый набор FA — стол, стулья, посуда разом; лишь бы влез в своё место.
    if !missing("dining_set") {
        let c = [x as f32 + cw as f32 / 2.0, y as f32 + ch as f32 / 2.0];
        for _ in 0..6 {
            let set = asset("dining_set");
            for rot in [0.0f32, 90.0] {
                let [l, t, r, u] = bounds(&set, "dining_set", rot, 1.0);
                if r - l <= cw as f32 + 0.25 && u - t <= ch as f32 + 0.25 && (r - l).min(u - t) >= 1.5 {
                    drop_pick(m, &set, [c[0] - (l + r) / 2.0, c[1] - (t + u) / 2.0], rot, 1.0);
                    return true;
                }
            }
        }
        sp.unblock(x, y, cw, ch);
        return false;
    }
    let seat = pick(rng, &["stool", "chair", "chair"]);
    // Один выбор на весь стол: из библиотеки каждый вызов берёт новый вариант, а мерить
    // надо то, что ставится.
    let chair = asset(seat);
    let c = [x as f32 + 1.5, y as f32 + 2.0];
    let [sl, st, sr, su] = bounds(&chair, seat, 0.0, FURNITURE);
    let depth = (su - st).min(sr - sl);
    // От края стола до середины сиденья: под столешницей только самый край.
    let out = depth * 0.5 - depth * 0.12;
    if rng.chance(0.3) {
        let table = asset("table_round");
        let [l, _, r, _] = bounds(&table, "table_round", 0.0, 1.1);
        let rad = (r - l) / 2.0 + out;
        for (k, rot) in [0.0f32, 90.0, 180.0, 270.0].into_iter().enumerate() {
            if k > 0 && !rng.chance(0.85) {
                continue;
            }
            let a = (rot - 90.0).to_radians();
            drop_pick(m, &chair, [c[0] + rad * a.cos(), c[1] + rad * a.sin()], rot, FURNITURE);
        }
        drop_pick(m, &table, c, 0.0, 1.1);
    } else {
        let table = asset("table");
        let [l, t, r, u] = bounds(&table, "table", 0.0, FURNITURE);
        let along = (r - l) * 0.25;
        for (side, rot) in [(-1.0f32, 0.0), (1.0, 180.0)] {
            let edge = if side < 0.0 { t } else { u };
            for dx in [-along, along] {
                if rng.chance(0.85) {
                    drop_pick(m, &chair, [c[0] + dx, c[1] + edge + side * out], rot, FURNITURE);
                }
            }
        }
        drop_pick(m, &table, c, 0.0, FURNITURE);
        // Утварь на столешницу: кружки, миски, хлеб — если влезает в стол.
        if !missing("table_clutter") && rng.chance(0.75) {
            let stuff = asset("table_clutter");
            for rot in [0.0f32, 90.0] {
                let [sl, stp, sr, su] = bounds(&stuff, "table_clutter", rot, 1.0);
                if sr - sl <= (r - l) * 1.02 && su - stp <= (u - t) * 1.02 {
                    drop_pick(m, &stuff, [c[0] - (sl + sr) / 2.0, c[1] - (stp + su) / 2.0], rot, 1.0);
                    break;
                }
            }
        }
    }
    true
}

/// Стол без стульев (рабочий, кухонный) с утварью на нём; `false` — не встал.
fn dining_free_table(m: &mut Map, sp: &mut Spots, rng: &mut Rng, x: i32, y: i32) -> bool {
    let table = asset("table");
    let [l, t, r, u] = bounds(&table, "table", 0.0, FURNITURE);
    let (fw, fh) = (cells_of(r - l), cells_of(u - t));
    if !sp.fits(x, y, fw, fh) {
        return false;
    }
    sp.block(x, y, fw, fh);
    let c = [x as f32 + fw as f32 / 2.0, y as f32 + fh as f32 / 2.0];
    drop_pick(m, &table, [c[0] - (l + r) / 2.0, c[1] - (t + u) / 2.0], 0.0, FURNITURE);
    if !missing("table_clutter") && rng.chance(0.85) {
        let stuff = asset("table_clutter");
        for rot in [0.0f32, 90.0] {
            let [sl, st, sr, su] = bounds(&stuff, "table_clutter", rot, 1.0);
            if sr - sl <= (r - l) * 1.02 && su - st <= (u - t) * 1.02 {
                drop_pick(m, &stuff, [c[0] - (sl + sr) / 2.0, c[1] - (st + su) / 2.0], rot, 1.0);
                break;
            }
        }
    }
    true
}

/// Угол у камина: камин спиной к стене, перед ним ковёр, два кресла к огню.
/// `sides` — у каких стен можно (0 — север, 1 — восток, 2 — юг, 3 — запад).
/// Не нашлось места — `false`, тогда камин ставят как придётся.
fn hearth(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, sides: &[i32]) -> bool {
    let fire = asset("fireplace");
    let chair = asset("armchair");
    let rug = if rng.chance(0.5) { "rug_round" } else { "rug" };
    let carpet = asset(rug);
    let mut order: Vec<i32> = sides.to_vec();
    shuffle_i32(&mut order, rng);
    for side in order {
        let len = if side % 2 == 0 { r.w } else { r.h };
        let rot = (side as f32 * 90.0 + fire.turn) % 360.0;
        let [fl, ft, fr, fu] = bounds(&fire, "fireplace", rot, 1.0);
        let (along, depth) = if side % 2 == 0 { (fr - fl, fu - ft) } else { (fu - ft, fr - fl) };
        // Полоса у стены: камин, ковёр, кресла — глубиной до 4,5 клетки, шириной 4.
        let zone_w = (along.ceil() as i32).max(4);
        // Полоса целиком или никак: урезанная, она отпускала кресла за свой край, и
        // на них ложились стол и диван — тогда у этой стены просто камин.
        let zone_d = (depth + 3.4).ceil() as i32;
        if zone_w + 2 > len || zone_d > match side % 2 { 0 => r.h - 3, _ => r.w - 3 } {
            continue;
        }
        // Из стенных координат (вдоль стены u, от стены v) — в клетки карты.
        let to_world = |u: f32, v: f32| -> [f32; 2] {
            match side {
                0 => [r.x as f32 + u, r.y as f32 + v],
                1 => [(r.x + r.w) as f32 - v, r.y as f32 + u],
                2 => [r.x as f32 + u, (r.y + r.h) as f32 - v],
                _ => [r.x as f32 + v, r.y as f32 + u],
            }
        };
        let cell_rect = |u0: i32, v0: i32, du: i32, dv: i32| -> (i32, i32, i32, i32) {
            match side {
                0 => (r.x + u0, r.y + v0, du, dv),
                1 => (r.x + r.w - v0 - dv, r.y + u0, dv, du),
                2 => (r.x + u0, r.y + r.h - v0 - dv, du, dv),
                _ => (r.x + v0, r.y + u0, dv, du),
            }
        };
        // Середина стены, потом сдвиги — где свободно.
        let mid = (len - zone_w) / 2;
        let mut tries: Vec<i32> = vec![mid];
        for d in 1..=(len - zone_w - 1).max(0) {
            tries.push(mid - d);
            tries.push(mid + d);
        }
        for u0 in tries.into_iter().filter(|&u| u >= 1 && u + zone_w < len) {
            let (x, y, w, h) = cell_rect(u0, 0, zone_w, zone_d);
            let uc = u0 as f32 + zone_w as f32 / 2.0;
            let c = to_world(uc, WALL_GAP + depth / 2.0);
            let at = [c[0] - (fl + fr) / 2.0, c[1] - (ft + fu) / 2.0];
            if !sp.takes(m, (x, y, w, h), &fire, at, 1.0) {
                continue;
            }
            sp.block(x, y, w, h);
            drop_pick(m, &fire, at, rot, 1.0);
            let rug_rot = side as f32 * 90.0;
            let [rl, rt, rr, ru] = bounds(&carpet, rug, rug_rot, 1.0);
            let rug_depth = if side % 2 == 0 { ru - rt } else { rr - rl };
            let rc = to_world(uc, WALL_GAP + depth + 0.2 + rug_depth.min(2.4) / 2.0);
            drop_pick(m, &carpet, [rc[0] - (rl + rr) / 2.0, rc[1] - (rt + ru) / 2.0], rug_rot, 1.0);
            // Кресла лицом к огню: спинкой от стены.
            let crot = (side as f32 * 90.0 + 180.0 + chair.turn) % 360.0;
            let [cl, ct, cr, cu] = bounds(&chair, "armchair", crot, FURNITURE);
            for du in [-1.25f32, 1.25] {
                let cc = to_world(uc + du, WALL_GAP + depth + 1.9);
                drop_pick(m, &chair, [cc[0] - (cl + cr) / 2.0, cc[1] - (ct + cu) / 2.0], crot, FURNITURE);
            }
            return true;
        }
    }
    false
}

fn shuffle_i32(v: &mut [i32], rng: &mut Rng) {
    for i in (1..v.len()).rev() {
        let j = rng.int(0, i as i32) as usize;
        v.swap(i, j);
    }
}

/// Вдоль стен зала: скамьи, бочки, полки с добром, цветы — не на проходах и не у дверей.
fn dress_walls(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room) {
    let mut names: Vec<&str> = vec!["bench", "barrel", "plant_pot", "barrel", "crate", "bench"];
    if !missing("shelf_full") {
        names.push("shelf_full");
    }
    if !missing("storage_pile") {
        names.push("storage_pile");
        names.push("storage_pile");
    }
    for _ in 0..(r.w + r.h) / 4 {
        let n = pick(rng, &names);
        let scale = if ["shelf_full", "storage_pile"].contains(&n) { 1.0 } else { FURNITURE };
        by_wall(m, sp, rng, r, n, scale, false);
    }
}

/// Двор у дома: что нужно хозяйству, вокруг точки `c`; чего нет в паках — без того.
fn yard(m: &mut Map, sp: &mut Spots, rng: &mut Rng, names: &[&str], c: [f32; 2], avoid: &[Path]) {
    for &id in names {
        if missing(id) {
            continue;
        }
        let p = asset(id);
        let rot = rng.int(0, 3) as f32 * 90.0;
        let [l, t, r, u] = bounds(&p, id, rot, 1.0);
        let (fw, fh) = (cells_of(r - l), cells_of(u - t));
        for _ in 0..40 {
            let a = rng.random() as f32 * std::f32::consts::TAU;
            let d = 0.5 + rng.random() as f32 * 3.5;
            let (x, y) = ((c[0] + a.cos() * d - fw as f32 / 2.0).floor() as i32, (c[1] + a.sin() * d - fh as f32 / 2.0).floor() as i32);
            if x < 0 || y < 0 || x + fw > m.width as i32 || y + fh > m.height as i32 {
                continue;
            }
            let centre = [x as f32 + fw as f32 / 2.0, y as f32 + fh as f32 / 2.0];
            if avoid.iter().any(|p| p.distance(centre) < 1.6) {
                continue;
            }
            if put_pick(m, sp, &p, id, x, y, rot, 1.0) {
                break;
            }
        }
    }
}

/// Проход: клетки от `a` до `b` уголком — сперва прямо по `y` (от двери вглубь),
/// потом вдоль `x`; на них мебель не встанет.
fn walkway(sp: &mut Spots, a: [f32; 2], b: [f32; 2], inside: Room) {
    let (ax, ay) = (a[0].floor() as i32, a[1].floor() as i32);
    let (bx, by) = (b[0].floor() as i32, b[1].floor() as i32);
    let keep = |x: i32, y: i32| x >= inside.x && y >= inside.y && x < inside.x + inside.w && y < inside.y + inside.h;
    for y in ay.min(by)..=ay.max(by) {
        if keep(ax, y) {
            sp.aisle(ax, y, 1, 1);
        }
    }
    for x in ax.min(bx)..=ax.max(bx) {
        if keep(x, by) {
            sp.aisle(x, by, 1, 1);
        }
    }
}

fn furnish(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, role: Role) {
    let big = r.w.min(r.h) >= 6;
    let f = FURNITURE;
    if big && matches!(role, Role::Shrine | Role::Treasure | Role::Entrance) {
        for (x, y) in [(r.x + 1, r.y + 1), (r.x + r.w - 2, r.y + 1), (r.x + 1, r.y + r.h - 2), (r.x + r.w - 2, r.y + r.h - 2)] {
            put(m, sp, "pillar", x, y, 0.0, 1.0);
        }
    }
    match role {
        Role::Auto | Role::Empty => {}
        Role::Entrance => {
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
            inside(m, sp, rng, r, "rubble", 1.0);
        }
        Role::Exit => {
            // Лестница нужна всегда: в тесной комнате она меньше и стоит посередине.
            let own = asset("stairs");
            let p = if own.own { own } else { way_down() };
            if ![1.0, 0.7].into_iter().any(|scale| by_side_pick(m, sp, rng, r, &p, "stairs", scale, false, &[0, 1, 2, 3])) {
                drop(m, "stairs", [r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0], 0.0, 0.6);
            }
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
        }
        Role::Treasure => {
            by_wall(m, sp, rng, r, "chest", f, true);
            by_wall(m, sp, rng, r, "chest_open", f, false);
            by_wall(m, sp, rng, r, "statue", f, false);
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
        }
        Role::Shrine => {
            by_wall(m, sp, rng, r, "altar", f, false);
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
            by_wall(m, sp, rng, r, "brazier", 1.0, false);
            by_wall(m, sp, rng, r, "statue", f, true);
        }
        Role::Barracks => {
            for _ in 0..(r.w * r.h / 9).clamp(1, 5) {
                by_wall(m, sp, rng, r, "bed", f, false);
            }
            by_wall(m, sp, rng, r, "chest_empty", f, true);
        }
        Role::Storage => {
            // Груды FA — уже сложенные ящики и бочки; между ними россыпью свои.
            let piles = !missing("storage_pile");
            for _ in 0..(r.w * r.h / 4).clamp(3, 12) {
                if piles && rng.chance(0.5) {
                    by_wall(m, sp, rng, r, "storage_pile", 1.0, false);
                } else {
                    let n = pick(rng, &["crate", "barrel", "sacks", "crate"]);
                    by_wall(m, sp, rng, r, n, f, false);
                }
            }
        }
        Role::Library => {
            // В комнате неровной формы стены заняты проходами: тогда полки встают внутри.
            let mut shelves = 0;
            for _ in 0..(r.w + r.h) / 3 {
                shelves += by_wall(m, sp, rng, r, "bookshelf", 1.0, false) as i32;
            }
            for _ in shelves..2 {
                inside(m, sp, rng, r, "bookshelf", 1.0);
            }
            let (x, y) = (r.x + r.w / 2 - 1, r.y + r.h / 2);
            if put(m, sp, "desk", x, y, 0.0, f) {
                put(m, sp, "chair", x + 1, y - 1, 0.0, f);
            } else if inside(m, sp, rng, r, "desk", f) || by_wall(m, sp, rng, r, "desk", f, false) {
                inside(m, sp, rng, r, "chair", f);
            }
            by_wall(m, sp, rng, r, "chest", f, true);
        }
        Role::Armoury => {
            for _ in 0..(r.w + r.h) / 4 {
                let n = pick(rng, &["weapon_rack", "weapon_rack_spears", "weapon_rack_axes", "weapon_rack_maces", "weapon_rack_bows", "weapon_rack_mixed"]);
                by_wall(m, sp, rng, r, n, 1.0, false);
            }
            by_wall(m, sp, rng, r, "anvil", f, false);
        }
        Role::Ruin => {
            for _ in 0..(r.w * r.h / 6).clamp(1, 6) {
                let n = pick(rng, &["rubble", "rubble", "boulder"]);
                by_wall(m, sp, rng, r, n, 1.0, false);
            }
        }
        Role::Kitchen => {
            by_wall(m, sp, rng, r, "fireplace", 1.0, false);
            by_wall(m, sp, rng, r, "cauldron", f, false);
            if !missing("shelf_full") {
                by_wall(m, sp, rng, r, "shelf_full", 1.0, false);
            }
            if !missing("storage_pile") {
                by_wall(m, sp, rng, r, "storage_pile", 1.0, true);
            }
            for n in ["barrel", "sacks", "crate", "barrel"] {
                by_wall(m, sp, rng, r, n, f, true);
            }
            // Рабочий стол посередине — с утварью, если она есть.
            if !dining_free_table(m, sp, rng, r.x + r.w / 2 - 1, r.y + r.h / 2) {
                put(m, sp, "table", r.x + r.w / 2 - 1, r.y + r.h / 2, 0.0, f);
            }
        }
        Role::Bedroom => {
            let bed = pick(rng, &["bed", "bed_double"]);
            by_wall(m, sp, rng, r, bed, f, true);
            by_wall(m, sp, rng, r, "chest", f, false);
            by_wall(m, sp, rng, r, "wardrobe", f, true);
            if !missing("shelf_full") && rng.chance(0.5) {
                by_wall(m, sp, rng, r, "shelf_full", 1.0, false);
            }
            if r.w * r.h >= 30 {
                by_wall(m, sp, rng, r, "desk", f, false);
                by_wall(m, sp, rng, r, "bed", f, true);
            }
            if r.w * r.h >= 48 {
                by_wall(m, sp, rng, r, "bed", f, true);
                by_wall(m, sp, rng, r, "chest_empty", f, false);
                put(m, sp, "rug_round", r.x + r.w / 2 - 1, r.y + r.h / 2 - 1, 0.0, 1.3);
            }
        }
        Role::Hall | Role::Living => {
            // Угол у камина — у любой стены, кроме фасада (там вход).
            let cosy = hearth(m, sp, rng, r, &[0, 1, 3]) || hearth(m, sp, rng, r, &[2]);
            if !cosy {
                by_wall(m, sp, rng, r, "fireplace", 1.0, false);
            }
            let shelf = if !missing("shelf_full") && rng.chance(0.6) { "shelf_full" } else { "bookshelf" };
            by_wall(m, sp, rng, r, shelf, 1.0, false);
            by_wall(m, sp, rng, r, "sofa", f, false);
            if !cosy {
                by_wall(m, sp, rng, r, "armchair", f, true);
            }
            by_wall(m, sp, rng, r, "plant_pot", f, true);
            if !missing("storage_pile") && rng.chance(0.5) {
                by_wall(m, sp, rng, r, "storage_pile", 1.0, true);
            }
            if !cosy && r.w >= 6 && r.h >= 6 {
                put(m, sp, "rug", r.x + r.w / 2 - 2, r.y + r.h / 2 - 1, 0.0, 1.0);
            }
        }
    }
}

/// Обязательные объекты комнаты из плана: чего в ней ещё нет — ставится у стены
/// или внутри; что не влезло, уходит в предупреждения.
fn wanted(m: &mut Map, sp: &mut Spots, rng: &mut Rng, r: Room, names: &[String], who: &str, warn: &mut Vec<String>) {
    for name in names {
        let Some(id) = plan::object_id(name) else { continue };
        let here = |p: &Prop| fits(id, &p.asset) && p.pos[0] >= r.x as f32 && p.pos[0] <= (r.x + r.w) as f32 && p.pos[1] >= r.y as f32 && p.pos[1] <= (r.y + r.h) as f32;
        if m.props.iter().any(here) {
            grant(m.props.iter().filter(|q| here(q)));
            continue;
        }
        let was = m.props.len();
        let s = Palette::builtin_pick(id).size;
        let scale = if s[0].max(s[1]) >= 3.0 { 1.0 } else { FURNITURE };
        let mut stand = |sp: &mut Spots| by_wall(m, sp, rng, r, id, scale, false) || inside(m, sp, rng, r, id, scale) || inside(m, sp, rng, r, id, 1.0);
        let mut done = stand(sp);
        if !done && sp.clear.is_some() {
            sp.asked = true;
            done = stand(sp);
            sp.asked = false;
        }
        if done {
            grant(m.props[was..].iter().filter(|q| fits(id, &q.asset)));
        } else {
            warn.push(format!("{who}: объект «{}» не поместился", library::label(&key(id))));
        }
    }
}

/// Проём на стене с нужными створкой и косяком. Пустой проём остаётся с косяком,
/// тайный ход — ничем не выдаёт себя.
fn portal(a: [f32; 2], b: [f32; 2], kind: PortalKind, wood: bool) -> Portal {
    let style = if wood { "wood" } else { "stone" };
    let len = ((b[0] - a[0]).abs() + (b[1] - a[1]).abs()).round() as i32;
    let asset = match kind {
        PortalKind::Window => Some(window(style, len)),
        PortalKind::Door | PortalKind::DoubleDoor => Some(asset("door_wood").key),
        PortalKind::Opening | PortalKind::Secret => None,
    };
    let frame = match kind {
        PortalKind::Window => asset.as_deref().and_then(|k| PALETTE.with(|p| p.borrow().as_ref().and_then(|pal| pal.window_frame(k)))),
        PortalKind::Secret => None,
        _ => Some(key(&format!("frame_{style}_{}", len.clamp(1, 3)))),
    };
    Portal { a, b, kind, asset, frame }
}

/// Подоконник FA под ширину проёма: большой (`Large`) — на две клетки и шире, обычный —
/// на одну. Иначе стекло к нему не находится и в проёме лежит голая доска. Своего нет —
/// встроенное окно.
fn window(style: &str, len: i32) -> String {
    let slot = format!("window_{style}");
    for _ in 0..16 {
        let p = asset(&slot);
        if !p.own {
            return p.key;
        }
        let lower = p.key.to_lowercase();
        if lower.contains("sill") && lower.contains("large") == (len >= 2) {
            return p.key;
        }
    }
    key(&slot)
}

fn opening(a: [f32; 2], b: [f32; 2]) -> Portal {
    Portal { a, b, kind: PortalKind::Opening, asset: None, frame: None }
}

/// Вид подземелья по умолчанию: ставится при открытии окна, потом его можно поменять.
pub fn dungeon_look(m: &mut Map) -> usize {
    m.wall_style = wall("wall_stone_blocks");
    mat(m, "dungeon_flagstones")
}

/// Вокруг помещений темно: скала не спорит с комнатами.
fn dark_outside(m: &mut Map, level: f32) {
    let dark: Vec<(usize, f32)> = m.rooms.values().enumerate().filter(|(_, v)| *v < 128).map(|(i, _)| (i, 1.0)).collect();
    m.shade_paint(&dark, level);
}

/// Подпись комнаты из плана — посередине неё.
fn label(m: &mut Map, spec: &plan::RoomSpec, r: Room) {
    if !spec.name.trim().is_empty() {
        let mut l = Label::new(spec.name.trim().to_owned(), [r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0]);
        l.size = 0.5;
        // Название комнаты — подсказка ведущему: в выгрузку для игроков оно не идёт.
        l.gm = true;
        m.labels.push(l);
    }
}

/// Пределы ширины и высоты комнаты подземелья по плану.
fn dungeon_room_size(sz: Size, lo: i32, hi: i32) -> ([i32; 2], [i32; 2]) {
    let third = (hi - lo) / 3;
    match sz {
        Size::Cells([w, h]) => ([w as i32, h as i32], [w as i32, h as i32]),
        Size::Named(SizeName::Small) => ([lo, lo], [lo + third, lo + third]),
        Size::Named(SizeName::Medium) => ([lo, lo], [hi, hi]),
        Size::Named(SizeName::Large) => ([hi - third, hi - third], [hi, hi]),
    }
}

fn dungeon(m: &mut Map, p: &Plan, material: usize, rng: &mut Rng, warn: &mut Vec<String>) -> usize {
    let (w, h) = (m.width as i32, m.height as i32);
    let [lo, hi] = p.options.room_size;
    let (lo, hi) = (lo.max(2) as i32, hi.max(lo.max(2)) as i32);
    let sizes: Vec<_> = p.rooms.iter().map(|r| dungeon_room_size(r.size, lo, hi)).collect();
    let links: Vec<(usize, usize)> = p.inner_links().filter_map(|l| Some((p.room_index(&l.from)?, p.room_index(&l.to)?))).collect();
    let (mut cells, rooms, corridors) = generate::dungeon_with(m.width, m.height, &sizes, (!p.links.is_empty()).then_some(&links[..]), p.options.loops, &mut Rng::new(&p.seed));
    // Пол и стены — по виду подземелья, если план не сказал своё.
    let _ = material;
    let material = mat(m, p.style.floor.as_deref().and_then(plan::texture_id).unwrap_or(dungeon::floor_slot(p.options.dungeon)));
    m.wall_style = wall(p.style.walls.as_deref().and_then(plan::wall_id).unwrap_or(dungeon::wall_slot(p.options.dungeon, rng)));
    ground(m, "rocky_ground");
    // Безликая комната без связей — пожелание о числе комнат, а не требование.
    for spec in p.rooms[rooms.len()..].iter().filter(|r| r.role != Role::Auto || !r.name.is_empty() || !r.objects.is_empty() || p.links.iter().any(|l| l.touches(&r.id))) {
        warn.push(format!("комната «{}» не поместилась", spec.id));
    }
    if rooms.is_empty() {
        return 0;
    }
    // Коридор в клетку при толстых стенах — щель: ширим до двух.
    let was = cells.clone();
    let in_room = |x: i32, y: i32| rooms.iter().any(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h);
    let mut wide: Vec<Vec<bool>> = corridors.iter().map(|_| vec![false; cells.len()]).collect();
    for (c, w2) in corridors.iter().zip(&mut wide) {
        for &i in &c.cells {
            w2[i] = true;
        }
    }
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            if was[(y * w + x) as usize] && !in_room(x, y) {
                for (i, j) in [(1, 0), (0, 1), (1, 1)] {
                    cells[((y + j) * w + x + i) as usize] = true;
                }
            }
        }
    }
    for (c, w2) in corridors.iter().zip(&mut wide) {
        for &i in &c.cells {
            let (x, y) = (i as i32 % w, i as i32 / w);
            if in_room(x, y) {
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1), (1, 1)] {
                if x + dx < w && y + dy < h {
                    w2[((y + dy) * w + x + dx) as usize] = true;
                }
            }
        }
    }
    // Вход — ворота на краю карты: комната входа по плану, иначе ближайшая к краю.
    let reach = |r: &Room| [r.y, r.x, h - r.y - r.h, w - r.x - r.w];
    let first = p.entrance().filter(|&i| i < rooms.len() && (p.rooms[i].role == Role::Entrance || p.links.iter().any(|l| l.touches(OUTSIDE)))).unwrap_or_else(|| (0..rooms.len()).min_by_key(|&i| *reach(&rooms[i]).iter().min().unwrap_or(&0)).unwrap_or(0));
    let r = rooms[first];
    let side = (0..4).min_by_key(|&s| reach(&r)[s]).unwrap_or(0);
    let (cx, cy) = r.center();
    let mut set = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && x < w && y < h {
            cells[(y * w + x) as usize] = true;
        }
    };
    let gate = match side {
        0 => {
            (0..r.y).for_each(|y| [cx, cx + 1].iter().for_each(|&x| set(x, y)));
            ([cx as f32, 0.0], [cx as f32 + 2.0, 0.0])
        }
        1 => {
            (0..r.x).for_each(|x| [cy, cy + 1].iter().for_each(|&y| set(x, y)));
            ([0.0, cy as f32], [0.0, cy as f32 + 2.0])
        }
        2 => {
            (r.y + r.h..h).for_each(|y| [cx, cx + 1].iter().for_each(|&x| set(x, y)));
            ([cx as f32, h as f32], [cx as f32 + 2.0, h as f32])
        }
        _ => {
            (r.x + r.w..w).for_each(|x| [cy, cy + 1].iter().for_each(|&y| set(x, y)));
            ([w as f32, cy as f32], [w as f32, cy as f32 + 2.0])
        }
    };
    let (mw, mh, cw) = (m.rooms.w, m.rooms.h, w as usize);
    let weights: Vec<(usize, f32)> = cells
        .iter()
        .enumerate()
        .filter(|(_, on)| **on)
        .flat_map(|(k, _)| {
            let c = ((k % cw) as i32, (k / cw) as i32);
            mask::cells(mw, mh, c, c)
        })
        .collect();
    m.paint(Layer::Rooms, material, &weights);
    for (spec, r) in p.rooms.iter().zip(&rooms) {
        if let Some(t) = spec.floor.as_deref().and_then(plan::texture_id) {
            let t = mat(m, t);
            m.paint_rect(Layer::Rooms, (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1), Some(t));
        }
    }
    let edges = m.room_edges();
    m.sync_edge_looks(&edges);
    dark_outside(m, if p.mood == Mood::Gloomy { 0.95 } else { 0.8 });
    let gate_kind = p.links.iter().find(|l| l.touches(OUTSIDE)).map_or(LinkKind::DoubleDoor, |l| l.kind);
    match gate_kind {
        LinkKind::Opening => m.portals.push(opening(gate.0, gate.1)),
        LinkKind::Secret => m.portals.push(portal(gate.0, gate.1, PortalKind::Secret, false)),
        LinkKind::Door => m.portals.push(portal(gate.0, gate.1, PortalKind::Door, false)),
        LinkKind::DoubleDoor | LinkKind::Bridge => m.portals.push(portal(gate.0, gate.1, PortalKind::DoubleDoor, false)),
    }
    for (spec, r) in p.rooms.iter().zip(&rooms) {
        label(m, spec, *r);
    }
    if p.options.fill {
        furnish_dungeon(m, &cells, &rooms, first, rng, p, &corridors, &wide, warn);
    }
    rooms.len()
}

/// Двери на входах коридоров, объекты по назначению комнат.
#[allow(clippy::too_many_arguments)]
fn furnish_dungeon(m: &mut Map, cells: &[bool], rooms: &[Room], first: usize, rng: &mut Rng, p: &Plan, corridors: &[Corridor], wide: &[Vec<bool>], warn: &mut Vec<String>) {
    let (w, h) = (m.width as i32, m.height as i32);
    let mut sp = Spots::new(m);
    let in_room = |x: i32, y: i32| rooms.iter().any(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h);
    let corridor = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && cells[(y * w + x) as usize] && !in_room(x, y);
    // Чей коридор выходит в эту клетку у комнаты `k` — и какой связью он задан.
    let link_at = |k: usize, x: i32, y: i32| -> Option<LinkKind> {
        let i = (y * w + x) as usize;
        let c = corridors.iter().zip(wide).find(|(c, w2)| (c.a == k || c.b == k) && w2[i]).map(|(c, _)| c)?;
        let (a, b) = (&p.rooms[c.a].id, &p.rooms[c.b].id);
        p.links.iter().find(|l| (l.from == *a && l.to == *b) || (l.from == *b && l.to == *a)).map(|l| l.kind)
    };
    for (k, r) in rooms.iter().enumerate() {
        // Вход коридора — ровно две клетки у стены комнаты; шире — это уже не проём.
        let mut doors = Vec::new();
        for x in r.x..r.x + r.w {
            for (y, out, inner) in [(r.y, r.y - 1, r.y), (r.y + r.h, r.y + r.h, r.y + r.h - 1)] {
                if corridor(x, out) && !corridor(x - 1, out) {
                    let pair = corridor(x + 1, out) && !corridor(x + 2, out);
                    doors.push((pair, [x as f32, y as f32], [x as f32 + 2.0, y as f32], x, inner, link_at(k, x, out)));
                }
            }
        }
        for y in r.y..r.y + r.h {
            for (x, out, inner) in [(r.x, r.x - 1, r.x), (r.x + r.w, r.x + r.w, r.x + r.w - 1)] {
                if corridor(out, y) && !corridor(out, y - 1) {
                    let pair = corridor(out, y + 1) && !corridor(out, y + 2);
                    doors.push((pair, [x as f32, y as f32], [x as f32, y as f32 + 2.0], inner, y, link_at(k, out, y)));
                }
            }
        }
        for (pair, a, b, x, y, link) in doors {
            sp.block(x - 1, y - 1, 4, 4);
            let one = [if a[0] == b[0] { a[0] } else { a[0] + 1.0 }, if a[1] == b[1] { a[1] } else { a[1] + 1.0 }];
            match link {
                None => {
                    if pair && rng.chance(0.6) {
                        m.portals.push(portal(a, b, PortalKind::DoubleDoor, false));
                    }
                }
                Some(LinkKind::Opening) => {}
                Some(LinkKind::Secret) => m.portals.push(portal(a, if pair { b } else { one }, PortalKind::Secret, false)),
                Some(LinkKind::DoubleDoor) if pair => m.portals.push(portal(a, b, PortalKind::DoubleDoor, false)),
                Some(LinkKind::Door) if pair => m.portals.push(portal(a, b, PortalKind::DoubleDoor, false)),
                Some(_) => m.portals.push(portal(a, one, PortalKind::Door, false)),
            }
        }
    }
    // Чем дальше от входа, тем важнее комната: в самой дальней лестница вниз, перед ней клад.
    // Роли из плана главнее.
    let (ox, oy) = rooms[first].center();
    let mut order: Vec<usize> = (0..rooms.len()).collect();
    order.sort_by_key(|&i| {
        let (x, y) = rooms[i].center();
        (x - ox).abs() + (y - oy).abs()
    });
    let last = order.len() - 1;
    let has_exit = p.rooms.iter().any(|r| r.role == Role::Exit);
    for (k, &i) in order.iter().enumerate() {
        let given = p.rooms[i].role;
        let role = if given != Role::Auto {
            given
        } else if k == 0 {
            Role::Entrance
        } else if k == last && !has_exit {
            Role::Exit
        } else if k + 1 == last && !has_exit {
            Role::Treasure
        } else {
            [Role::Shrine, Role::Barracks, Role::Storage, Role::Library, Role::Armoury, Role::Ruin, Role::Storage, Role::Ruin][rng.int(0, 7) as usize]
        };
        furnish(m, &mut sp, rng, rooms[i], role);
        if p.mood == Mood::Abandoned {
            furnish(m, &mut sp, rng, rooms[i], Role::Ruin);
        }
        wanted(m, &mut sp, rng, rooms[i], &p.rooms[i].objects, &format!("комната «{}»", p.rooms[i].id), warn);
    }
    wanted(m, &mut sp, rng, rooms[first], &p.objects, "подземелье", warn);
}

/// Карта с чистого листа: палитра и вид стен остаются.
fn clear(m: &mut Map) {
    let fresh = Map::new(m.width, m.height);
    m.terrain = fresh.terrain;
    m.rooms = fresh.rooms;
    m.room_floor = fresh.room_floor;
    m.walls.clear();
    m.wall_looks.clear();
    m.edge_looks.clear();
    m.portals.clear();
    m.props.clear();
    m.paths.clear();
    m.labels.clear();
    m.roofs.clear();
    m.outline_roofs.clear();
    m.platforms.clear();
    m.inspects.clear();
    m.flows.clear();
    m.rails.clear();
    m.shade = None;
    m.relief = None;
    m.dents = None;
    // День от прежних руин остался бы и в подземелье; выбранный человеком свет — его.
    if std::mem::take(&mut m.built_light) {
        m.scene_light.clear();
    }
    m.shadows = Shadows { on: true, angle: 45.0, dist: 0.7, blur: 0.3, opacity: 0.6, fade: 0.7, ..Shadows::default() };
}

/// Разом все круги одним мазком: `Map::paint` копирует маску, по кругу на вызов дорого.
fn blobs(m: &Map, spots: &[([f32; 2], f32)], hardness: f32, flow: f32) -> Vec<(usize, f32)> {
    let (w, h) = (m.rooms.w, m.rooms.h);
    let mut all = vec![0.0f32; w * h];
    for &(c, radius) in spots {
        let b = Brush { shape: Shape::Circle, radius, hardness, flow };
        for (i, v) in mask::dab(w, h, &b, c, 0) {
            all[i] = 1.0 - (1.0 - all[i]) * (1.0 - v);
        }
    }
    all.iter().enumerate().filter(|(_, v)| **v > 0.0).map(|(i, v)| (i, *v)).collect()
}

fn ground(m: &mut Map, name: &str) {
    let g = mat(m, name);
    let (w, h) = (m.width as i32, m.height as i32);
    m.paint_rect(Layer::Floor, (0, 0), (w - 1, h - 1), Some(g));
}

fn patches(m: &mut Map, rng: &mut Rng, name: &str, count: i32, r: (f32, f32), flow: f32) {
    let g = mat(m, name);
    let (w, h) = (m.width as f32, m.height as f32);
    let mut spots = Vec::new();
    for _ in 0..count {
        let c = [rng.random() as f32 * w, rng.random() as f32 * h];
        spots.push((c, r.0 + rng.random() as f32 * (r.1 - r.0)));
    }
    let weights = blobs(m, &spots, 0.2, flow);
    stain(m, g, &weights);
}

/// Пятно другого пола по рисунку того, что под ним: край рваный, на мостовой — в швах, а не
/// плёнкой поверх камней.
fn stain(m: &mut Map, material: usize, weights: &[(usize, f32)]) {
    let material = m.material_with_seep(material, map::Seep::Low).unwrap_or(material);
    m.paint_seeping(material, weights);
}

/// Объекты плана вокруг точки: по кругу, не ближе `keep` к тропам, на свободное место.
fn around(m: &mut Map, sp: &mut Spots, rng: &mut Rng, names: &[String], c: [f32; 2], who: &str, avoid: &[Path], keep: f32, warn: &mut Vec<String>) {
    for name in names {
        let Some(id) = plan::object_id(name) else { continue };
        let p = asset(id);
        let [l, t, r, u] = bounds(&p, id, 0.0, 1.0);
        let (fw, fh) = (cells_of(r - l), cells_of(u - t));
        let mut done = false;
        for k in 0..90 {
            let a = rng.random() as f32 * std::f32::consts::TAU;
            // Тесно у точки — ищем дальше: каждые 30 попыток кольцо шире.
            let d = 1.5 + rng.random() as f32 * 4.0 + (k / 30) as f32 * 2.5;
            let (x, y) = ((c[0] + a.cos() * d - fw as f32 / 2.0).floor() as i32, (c[1] + a.sin() * d - fh as f32 / 2.0).floor() as i32);
            let centre = [x as f32 + fw as f32 / 2.0, y as f32 + fh as f32 / 2.0];
            if avoid.iter().any(|p| p.distance(centre) < keep + (p.width / 2.0 - 1.0).max(0.0)) {
                continue;
            }
            let was = m.props.len();
            if put_pick(m, sp, &p, id, x, y, 0.0, 1.0) {
                grant(m.props[was..].iter());
                done = true;
                break;
            }
        }
        if !done {
            warn.push(format!("{who}: объект «{}» не поместился", library::label(&key(id))));
        }
    }
}

fn cave(m: &mut Map, p: &Plan, rng: &mut Rng, warn: &mut Vec<String>) -> usize {
    let density = p.options.density;
    let (w, h) = (m.width as i32, m.height as i32);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let mut open = Vec::new();
    // Клеточный автомат: стены собираются в массивы, пустоты — в залы. Берём самую большую пустоту.
    for _ in 0..30 {
        let fill = 0.5 + density as f64 * 0.1;
        let mut c: Vec<bool> = (0..w * h).map(|i| i % w >= 2 && i % w < w - 2 && i / w >= 2 && i / w < h - 2 && rng.chance(fill)).collect();
        for _ in 0..5 {
            let was = c.clone();
            for y in 2..h - 2 {
                for x in 2..w - 2 {
                    let n = (-1..=1).flat_map(|j| (-1..=1).map(move |i| (i, j))).filter(|&(i, j)| was[at(x + i, y + j)]).count();
                    c[at(x, y)] = n >= 5;
                }
            }
        }
        let mut seen = vec![false; c.len()];
        let mut best: Vec<usize> = Vec::new();
        for s in 0..c.len() {
            if !c[s] || seen[s] {
                continue;
            }
            let (mut stack, mut part) = (vec![s], Vec::new());
            seen[s] = true;
            while let Some(i) = stack.pop() {
                part.push(i);
                for n in [i + 1, i.wrapping_sub(1), i + w as usize, i.wrapping_sub(w as usize)] {
                    if n < c.len() && c[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            if part.len() > best.len() {
                best = part;
            }
        }
        if best.len() as i32 * 4 >= w * h || open.is_empty() {
            open = best.clone();
        }
        if best.len() as i32 * 3 >= w * h {
            break;
        }
    }
    let mut cells = vec![false; (w * h) as usize];
    for &i in &open {
        cells[i] = true;
    }
    let look = cave_look(p.options.cave);
    ground(m, look.outside);
    if open.is_empty() {
        return 0;
    }

    // Вход и выход: ход шириной в три клетки до края карты на двух противоположных сторонах.
    let along_x = w >= h;
    let mut gates = Vec::new();
    for near in [true, false] {
        let key_of = |i: usize| if along_x { i as i32 % w } else { i as i32 / w };
        let end = if near { open.iter().copied().min_by_key(|&i| key_of(i)) } else { open.iter().copied().max_by_key(|&i| key_of(i)) };
        let Some(end) = end else { continue };
        let (ex, ey) = (end as i32 % w, end as i32 / w);
        let (mid, from, to) = if along_x { (ey.clamp(1, h - 3), ex, if near { 0 } else { w - 1 }) } else { (ex.clamp(1, w - 3), ey, if near { 0 } else { h - 1 }) };
        for t in from.min(to)..=from.max(to) {
            for s in -1..=1 {
                let i = if along_x { at(t, mid + s) } else { at(mid + s, t) };
                cells[i] = true;
            }
        }
        let far = if near { 0.0 } else if along_x { w as f32 } else { h as f32 };
        let (a, b) = (mid as f32 - 1.0, mid as f32 + 2.0);
        gates.push(if along_x { opening([far, a], [far, b]) } else { opening([a, far], [b, far]) });
    }
    let open: Vec<usize> = (0..cells.len()).filter(|&i| cells[i]).collect();
    let cell_pos = |i: usize| [(i as i32 % w) as f32 + 0.5, (i as i32 / w) as f32 + 0.5];
    let floor = mat(m, p.style.floor.as_deref().and_then(plan::texture_id).unwrap_or(look.floor));
    let spots: Vec<_> = open.iter().map(|&i| (cell_pos(i), 0.95)).collect();
    let weights = blobs(m, &spots, 0.8, 1.0);
    m.paint(Layer::Rooms, floor, &weights);
    m.wall_style = wall(p.style.walls.as_deref().and_then(plan::wall_id).unwrap_or(look.wall));
    let edges = m.room_edges();
    m.sync_edge_looks(&edges);
    dark_outside(m, if p.mood == Mood::Gloomy { 0.95 } else { 0.8 });
    m.portals = gates;

    // Внутренние клетки: от них до стены хотя бы две клетки.
    let deep: Vec<usize> = open
        .iter()
        .copied()
        .filter(|&i| {
            let (x, y) = (i as i32 % w, i as i32 / w);
            (-2..=2).all(|j| (-2..=2).all(|k| x + k >= 0 && y + j >= 0 && x + k < w && y + j < h && cells[at(x + k, y + j)]))
        })
        .collect();
    let mut sp = Spots::new(m);
    for i in 0..cells.len() {
        if !cells[i] {
            sp.used[i] = true;
        }
    }
    // Ничто не затыкает ни ход, ни перемычку между залами; у самого входа пусто.
    let (long, far) = if along_x { (w, 0) } else { (h, 1) };
    sp.clear = Some((0..w * h).map(|i| [i % w, i / w][far]).map(|t| t < 2 || t >= long - 2).collect());
    let inner = |m: &Map, weights: Vec<(usize, f32)>| -> Vec<(usize, f32)> { weights.into_iter().filter(|(i, _)| m.rooms.at(*i) > 200).collect() };
    for (name, count, radius, flow) in look.patches {
        let g = wear::mat_below(m, name);
        let mut spots = Vec::new();
        for _ in 0..count {
            spots.push((cell_pos(open[rng.int(0, open.len() as i32 - 1) as usize]), radius));
        }
        let weights = inner(m, blobs(m, &spots, 0.2, flow));
        stain(m, g, &weights);
    }
    // Костёр: вокруг клетка свободна, и мимо пройдут.
    let fire = asset("camp_fire_big");
    let scale = (1.7 / fire.size[0].max(fire.size[1])).min(1.0);
    let (fw, fh) = claim(&fire, "camp_fire_big", 0.0, scale);
    let camp = |sp: &Spots, i: i32| sp.free(i % w - 1, i / w - 1, fw + 2, fh + 2) && sp.leaves_way(i % w, i / w, fw, fh);
    let mut shores = Vec::new();
    if !deep.is_empty()
        && let Some((shallow, depth)) = look.pool
    {
        let (shallow, depth) = (mat(m, shallow), mat(m, depth));
        let half = (3.0 * look.pool_size).round() as i32;
        // Через лаву не ходят: от входа до выхода остаётся сухой ход хотя бы в клетку.
        let mut hot = look.pool.is_some_and(|(s, _)| s == "lava").then(|| vec![false; cells.len()]);
        let ends = m.portals.iter().map(|g| [0, 1].map(|k| ((g.a[k] + g.b[k]) / 2.0) as i32)).map(|[x, y]| at(x.min(w - 1), y.min(h - 1))).collect::<Vec<_>>();
        for _ in 0..rng.int(look.pools[0], look.pools[1]) {
            for _ in 0..8 {
                let c = cell_pos(deep[rng.int(0, deep.len() as i32 - 1) as usize]);
                // В тесной пещере водоём занял бы всю глубину: место для ночлега остаётся.
                let mut then = sp.clone();
                then.block(c[0] as i32 - half, c[1] as i32 - half, half * 2 + 1, half * 2 + 1);
                if !deep.iter().any(|&i| camp(&then, i as i32)) {
                    continue;
                }
                let mut lobes = Vec::new();
                for _ in 0..4 {
                    let (dx, dy) = (rng.random() as f32 * 2.0 - 1.0, rng.random() as f32 * 2.0 - 1.0);
                    lobes.push(([c[0] + dx * look.pool_size, c[1] + dy * look.pool_size], (1.1 + rng.random() as f32 * 0.6) * look.pool_size));
                }
                let shape = inner(m, blobs(m, &lobes, 0.6, 1.0));
                let core = inner(m, blobs(m, &[(c, 0.9 * look.pool_size)], 0.3, 0.9));
                if let Some(old) = &hot {
                    let mut now = old.clone();
                    for (i, _) in shape.iter().chain(&core).filter(|(_, v)| *v > 0.25) {
                        now[at((i % m.rooms.w / mask::RES) as i32, (i / m.rooms.w / mask::RES) as i32)] = true;
                    }
                    let dry = reached(w, h, ends[0], |i| cells[i] && !now[i]);
                    // За лавой ни костра, ни клада: туда не дойти.
                    (0..cells.len()).filter(|&i| !dry[i]).for_each(|i| then.used[i] = true);
                    if !ends.iter().all(|&e| dry[e]) || !deep.iter().any(|&i| camp(&then, i as i32)) {
                        continue;
                    }
                    hot = Some(now);
                }
                sp = then;
                m.paint(Layer::Rooms, shallow, &shape);
                m.paint(Layer::Rooms, depth, &core);
                shores.push(c);
                break;
            }
        }
    }
    // Стоянка в глубине и клад там, куда дальше всего идти, — раньше камней: место им нужнее.
    let wild = m.props.len();
    let (mut hoard, mut nooks) = (None, Vec::new());
    if !deep.is_empty() {
        let c = deep[rng.int(0, deep.len() as i32 - 1) as usize] as i32;
        // Ночуют там, где просторнее и не на входе; выпавшая клетка — при прочих равных.
        let doors: Vec<[f32; 2]> = m.portals.iter().map(|g| [(g.a[0] + g.b[0]) / 2.0, (g.a[1] + g.b[1]) / 2.0]).collect();
        let door = |i: i32| doors.iter().map(|g| (g[0] - (i % w) as f32 - 0.5).hypot(g[1] - (i / w) as f32 - 0.5)).fold(f32::INFINITY, f32::min);
        let room = |i: i32| (-3..=3).flat_map(|j| (-3..=3).map(move |k| (j, k))).filter(|&(j, k)| sp.free(i % w + k, i / w + j, 1, 1)).count() as f32;
        let score = |i: i32| room(i) + door(i).min(8.0) * 1.5 - (i % w - c % w).abs().max((i / w - c / w).abs()) as f32 * 0.3;
        let c = deep.iter().map(|&i| i as i32).filter(|&i| camp(&sp, i)).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(c);
        let (x, y) = (c % w, c / w);
        if put_pick(m, &mut sp, &fire, "camp_fire_big", x, y, 0.0, scale) {
            lodge(m, &mut sp, p, x, y, fw);
            // У самого огня камни не валяются.
            for i in (0..w * h).filter(|&i| (x - 1..=x + fw).contains(&(i % w)) && (y - 1..=y + fh).contains(&(i / w))) {
                sp.clear.as_mut().map(|c| c[i as usize] = true);
            }
        }
        // Дальше всего от костра бывает и сам вход: клад на пороге не прячут.
        let mut far: Vec<i32> = open.iter().map(|&i| i as i32).filter(|&i| door(i) > (w.max(h) as f32 * 0.2).min(6.0)).collect();
        far.sort_by_key(|&i| -((i % w - x).abs() + (i / w - y).abs()));
        hoard = far.iter().find(|&&f| put(m, &mut sp, "chest", f % w, f / w, 0.0, 1.0)).and_then(|_| m.props.last()).map(|q| q.pos);
        nooks = far;
        around(m, &mut sp, rng, &p.objects, [x as f32 + 0.5, y as f32 + 0.5], "пещера", &[], 0.0, warn);
    } else if !p.objects.is_empty() {
        warn.push("пещера: негде поставить объекты, нет глубины".into());
    }
    let ours: Vec<[f32; 2]> = m.props[wild..].iter().map(|q| q.pos).collect();
    // У воды — рогоз, у грибной — грибы: кольцом по берегу, за пределами водоёма. После стоянки:
    // в тесной пещере они заняли бы последнее место у огня.
    if let Some(s) = look.shore.filter(|s| !missing(s)) {
        for c in &shores {
            for k in 0..rng.int(4, 7) {
                let a = k as f32 * 1.1 + rng.random() as f32 * 0.8;
                let r = 3.6 * look.pool_size + rng.random() as f32 * 0.9;
                let (x, y) = ((c[0] + a.cos() * r) as i32, (c[1] + a.sin() * r) as i32);
                if x >= 0 && y >= 0 && x < w && y < h && cells[at(x, y)] {
                    put(m, &mut sp, s, x, y, rng.int(0, 3) as f32 * 90.0, 0.8 + rng.random() as f32 * 0.4);
                }
            }
        }
    }
    let scatter = (open.len() as f32 * (0.03 + density * 0.05) * look.clutter) as i32;
    let things: Vec<&str> = look.scatter.iter().copied().filter(|s| !missing(s)).collect();
    let things = if things.is_empty() { vec!["boulder"] } else { things };
    for _ in 0..scatter {
        let n = pick(rng, &things);
        let scale = 0.7 + rng.random() as f32 * 0.5;
        // Не встало — тесно или загородило бы проход: пробуем в другом месте.
        let mut spot = || open[rng.int(0, open.len() as i32 - 1) as usize] as i32;
        let Some(i) = (0..4).map(|_| spot()).find(|i| put(m, &mut sp, n, i % w, i / w, 0.0, scale)) else { continue };
        // Грибы, кристаллы, рогоз и ледяные сталагмиты растут кучками.
        if n != "boulder" && n != "rubble" {
            for _ in 0..rng.int(1, 3) {
                let (x, y) = (i % w + rng.int(-1, 1), i / w + rng.int(-1, 1));
                if x >= 0 && y >= 0 && x < w && y < h && cells[at(x, y)] {
                    put(m, &mut sp, n, x, y, rng.int(0, 3) as f32 * 90.0, 0.6 + rng.random() as f32 * 0.4);
                }
            }
        }
    }
    // Скала идёт не по клеткам и местами заходит в них: точное слово — за «Проверкой». Уходит камень
    // или гриб, а не стоянка с кладом.
    wilds::tidy(m, &|q| ours.contains(&q.pos));
    // Сундук и камень рядом затыкают ход вдвоём: клад ищет другой закуток.
    let plugs = |m: &Map, at: [f32; 2]| dungeon::staging::audit_open(m).iter().any(|i| i.objects.iter().any(|&k| m.props[k].pos == at));
    let mut nooks = nooks.into_iter();
    while let Some(at) = hoard.filter(|&at| plugs(m, at)) {
        m.props.retain(|q| q.pos != at);
        hoard = nooks.find(|f| put(m, &mut sp, "chest", f % w, f / w, 0.0, 1.0)).and_then(|_| m.props.last()).map(|q| q.pos);
    }
    open.len()
}

/// До каких клеток карты `w`×`h` есть ход от `from` по клеткам `ok`, через их стороны.
fn reached(w: i32, h: i32, from: usize, ok: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut seen = vec![false; (w * h) as usize];
    let mut todo = vec![(from as i32 % w, from as i32 / w)];
    while let Some((x, y)) = todo.pop() {
        let i = (y * w + x) as usize;
        if x < 0 || y < 0 || x >= w || y >= h || seen[i] || !ok(i) {
            continue;
        }
        seen[i] = true;
        todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    seen
}

/// Ночлег в пещере у костра с углом в клетке `x`, `y` и шириной `n`: котелок, спальники ногами к
/// огню, бревно и припасы.
fn lodge(m: &mut Map, sp: &mut Spots, p: &Plan, x: i32, y: i32, n: i32) {
    let mut d = Rng::new(&format!("{}/ночлег", p.seed));
    let Some(mid) = m.props.last().map(|q| q.pos) else { return };
    if !missing("camp_tripod") {
        drop(m, "camp_tripod", mid, d.int(0, 359) as f32, 0.6);
        let rot = d.int(0, 359) as f32;
        if !missing("camp_pot") {
            drop(m, "camp_pot", mid, rot, 0.45);
        }
    }
    // Бревно FA вытянуто вниз, встроенная скамья — вбок.
    let log = asset("camp_log").size;
    let lying = log[0] > log[1];
    // Чего в наборе нет, того и не ставим.
    let mut lay = |name: &str, x: i32, y: i32, rot: f32, scale: f32| {
        if !missing(name) {
            put(m, sp, name, x, y, rot, scale);
        }
    };
    let first = d.int(0, 3);
    for k in 0..4 {
        let (dx, dy) = [(0, -1), (1, 0), (0, 1), (-1, 0)][((first + k) % 4) as usize];
        // Проход вокруг огня — клетка.
        let near = |k: i32, d: i32, long: i32| if d < 0 { k - 1 - long } else if d > 0 { k + n + 1 } else { k };
        if k == 2 {
            // Бревно — поперёк.
            lay("camp_log", near(x, dx, 1), near(y, dy, 1), if (dx == 0) != lying { 90.0 } else { 0.0 }, 0.9);
            continue;
        }
        let rot = (dx as f32).atan2(-dy as f32).to_degrees();
        lay("camp_bedroll", near(x, dx, 2), near(y, dy, 2), rot, 0.9);
    }
    for ((i, j), (name, scale)) in [(-1, -1), (1, -1), (1, 1), (-1, 1)].into_iter().zip([("camp_sack", 0.8), ("camp_crate", 0.85), ("camp_backpack", 0.6), ("camp_barrel", 0.8)]) {
        let side = |k: i32, s: i32, by: i32| if s < 0 { k - by } else { k + n - 1 + by };
        let (i, j) = (side(x, i, d.int(1, 2)), side(y, j, d.int(1, 2)));
        lay(name, i, j, d.int(-20, 20) as f32, scale);
    }
}

/// Спокойная кривая: одна-две широкие дуги и немного неровности, без зигзага.
fn road(rng: &mut Rng, a: [f32; 2], b: [f32; 2], sway: f32) -> Vec<[f32; 2]> {
    let n = 5;
    let phase = rng.random() as f32 * std::f32::consts::TAU;
    let waves = 0.6 + rng.random() as f32 * 0.5;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(1.0);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let off = ((t * waves * std::f32::consts::TAU + phase).sin() - phase.sin() * (1.0 - t) - (waves * std::f32::consts::TAU + phase).sin() * t) * sway + (rng.random() as f32 - 0.5) * sway * 0.2 * ((t * std::f32::consts::PI).sin());
            [a[0] + dx * t - dy / len * off, a[1] + dy * t + dx / len * off]
        })
        .collect()
}

/// Где линии сходятся ближе всего и куда там идёт первая, в градусах.
fn crossing(a: &Path, b: &Path) -> Option<([f32; 2], f32)> {
    let line = a.curve();
    let i = (1..line.len().saturating_sub(1)).min_by(|&i, &j| b.distance(line[i]).total_cmp(&b.distance(line[j])))?;
    (b.distance(line[i]) < 1.0).then(|| {
        let (p, q) = (line[i.saturating_sub(3)], line[(i + 3).min(line.len() - 1)]);
        (line[i], (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees())
    })
}

/// Река с галечным берегом и глубиной посередине: три полосы по одной линии.
/// `width` — ширина воды в клетках. Река от четырёх клеток: уже — рыба «Живой
/// карты» (около клетки длиной) в ней не помещается, а глубины не остаётся вовсе.
struct Stream {
    bank: Path,
    water: Path,
    deep: Path,
}

impl Stream {
    fn paths(&self) -> [Path; 3] {
        [self.bank.clone(), self.water.clone(), self.deep.clone()]
    }

    /// Ближе `d` клеток к краю берега.
    fn near(&self, p: [f32; 2], d: f32) -> bool {
        self.bank.distance(p) < self.bank.width / 2.0 + d
    }
}

fn stream(m: &mut Map, line: Vec<[f32; 2]>, width: f32) -> Stream {
    let (water, deep, gravel) = (mat(m, "water_shallow"), mat(m, "water_deep"), mat(m, "gravel"));
    let bank = Path { points: line.clone(), material: gravel, width: width + 1.6, soft: 0.6, rough: 0.35, along: false };
    let deep = Path { points: line.clone(), material: deep, width: (width * 0.45).max(1.2), soft: 0.8, rough: 0.35, along: false };
    let water = Path { points: line, material: water, width, soft: 0.45, rough: 0.3, along: false };
    Stream { bank, water, deep }
}

/// Направление русла у точки `c`: единичный вектор по течению.
fn flow_at(river: &Stream, c: [f32; 2]) -> Option<[f32; 2]> {
    let line = river.water.curve();
    let i = (0..line.len()).min_by(|&a, &b| {
        let d = |k: usize| (line[k][0] - c[0]).hypot(line[k][1] - c[1]);
        d(a).total_cmp(&d(b))
    })?;
    let (p, q) = (line[i.saturating_sub(2)], line[(i + 2).min(line.len() - 1)]);
    let len = (q[0] - p[0]).hypot(q[1] - p[1]);
    (len > 1e-3).then(|| [(q[0] - p[0]) / len, (q[1] - p[1]) / len])
}

/// Дорога через реку — прямо поперёк течения: у воды её линия выпрямляется на
/// длину моста с запасом. Мост потом ложится по дороге и тоже выходит поперёк.
/// Конец дороги за краем карты `size` у самой воды уходит за край по прямой;
/// конец на карте не сдвигается — прямая у него обрезается.
fn square_crossing(path: &mut Path, river: &Stream, size: [f32; 2]) {
    let Some((c, along)) = crossing(path, &river.water) else { return };
    let Some(f) = flow_at(river, c) else { return };
    let a = along.to_radians();
    let mut n = [-f[1], f[0]];
    if n[0] * a.cos() + n[1] * a.sin() < 0.0 {
        n = [-n[0], -n[1]];
    }
    // Чуть наискось можно — до SKEW: дорога, шедшая к реке под острым углом,
    // не ломается у въезда на мост.
    const SKEW: f32 = 20.0;
    // На сколько повернуть поперечную, чтобы она смотрела по дороге, — но не больше SKEW.
    let off = (n[0] * a.sin() - n[1] * a.cos()).atan2(n[0] * a.cos() + n[1] * a.sin());
    let turn = off.clamp(-SKEW.to_radians(), SKEW.to_radians());
    let n = [n[0] * turn.cos() - n[1] * turn.sin(), n[0] * turn.sin() + n[1] * turn.cos()];
    if path.points.len() < 2 {
        return;
    }
    let mut pts = path.points.clone();
    let t = |p: [f32; 2]| (p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1];
    // Отрезок ломаной, на котором дорога переходит реку: знак смещения меняется,
    // а из нескольких таких — ближайший к переправе.
    let Some(j) = (0..pts.len() - 1).filter(|&k| t(pts[k]) < 0.0 && t(pts[k + 1]) >= 0.0).min_by(|&x, &y| {
        let d = |k: usize| crate::map::segment_distance(c, pts[k], pts[k + 1]);
        d(x).total_cmp(&d(y))
    }) else {
        return;
    };
    let half = river.bank.width / 2.0;
    // Прямо — до `far`: у кривой через точки касательная в точке смотрит на соседей,
    // поэтому за `far` ещё одна точка на той же прямой, изгиб начинается за ней.
    let (near, far, out) = (half + 0.8, half + 2.5, half + 4.5);
    // Старые точки в полосе прямой выкидываются, концы дороги остаются.
    let mut before = j;
    while before > 0 && t(pts[before]) > -(out + 1.0) {
        before -= 1;
    }
    let mut after = j + 1;
    let last = pts.len() - 1;
    while after < last && t(pts[after]) < out + 1.0 {
        after += 1;
    }
    let at = |s: f32| [c[0] + n[0] * s, c[1] + n[1] * s];
    let outside = |p: [f32; 2]| p[0] < 0.0 || p[1] < 0.0 || p[0] > size[0] || p[1] > size[1];
    // Сколько идти по прямой от переправы до края карты, с клеткой запаса.
    let exit = |dir: f32| {
        let mut s = far;
        while !outside(at(dir * s)) && s < size[0] + size[1] {
            s += 0.5;
        }
        s + 1.0
    };
    if before == 0 && t(pts[0]) > -(out + 1.0) && outside(pts[0]) {
        pts[0] = at(-exit(-1.0));
    }
    if after == last && t(pts[last]) < out + 1.0 && outside(pts[last]) {
        pts[last] = at(exit(1.0));
    }
    let (lo, hi) = (t(pts[before]), t(pts[after]));
    let straight = [-out, -far, -near, 0.0, near, far, out].into_iter().filter(|&s| s > lo + 0.5 && s < hi - 0.5).map(at);
    let mut out: Vec<[f32; 2]> = pts[..=before].to_vec();
    out.extend(straight);
    out.extend_from_slice(&pts[after..]);
    path.points = out;
}

/// Где на `path` стоять мосту: середина, направление в градусах и длина до сухого.
fn deck(path: &Path, river: &Stream) -> Option<([f32; 2], f32, f32)> {
    let (at, along) = crossing(path, &river.water)?;
    // Наискось через реку мост длиннее: ширина берега по ходу дороги.
    let skew = flow_at(river, at).map_or(1.0, |f| {
        let a = along.to_radians();
        (f[0] * a.sin() - f[1] * a.cos()).abs().max(0.5)
    });
    Some((at, along, river.bank.width / skew + 1.4))
}

/// Мост через реку там, где `path` её пересекает: по ходу дороги и серединой на
/// ней, концами на сухом за галькой. Картинка тянется по длине под ширину
/// реки (до полутора раз), а сверх того — растёт целиком.
fn bridge(m: &mut Map, path: &Path, river: &Stream) -> bool {
    let Some((at, along, span)) = deck(path, river) else { return false };
    let mut rot = along;
    let pick = asset("bridge");
    let [l, t, r, u] = bounds(&pick, "bridge", 0.0, 1.0);
    // Длинная сторона картинки — вдоль хода: у встроенного и у FA мост лежит по x.
    let lengthwise = r - l >= u - t;
    let long = if lengthwise { r - l } else { u - t };
    if !lengthwise {
        rot -= 90.0;
    }
    let f = span / long.max(0.5);
    let scale = if f > 1.5 { f / 1.5 } else if f < 0.75 { f / 0.75 } else { 1.0 };
    let stretch = f / scale;
    drop_pick(m, &pick, at, rot.rem_euclid(360.0), scale);
    if let Some(pr) = m.props.last_mut() {
        pr.size[if lengthwise { 0 } else { 1 }] *= stretch;
    }
    true
}

fn forest(m: &mut Map, p: &Plan, rng: &mut Rng, marks: &mut wear::Marks, warn: &mut Vec<String>) -> usize {
    let density = p.options.density;
    let look = forest_look(p.options.season);
    let (w, h) = (m.width as f32, m.height as f32);
    ground(m, look.ground);
    patches(m, rng, look.patches, (w * h / 60.0) as i32, (2.0, 4.5), 0.6);
    let dirt = mat(m, "dirt");
    let glade = 2.5 + w.min(h) * 0.08;

    let (left, right) = (h * (0.25 + rng.random() as f32 * 0.5), h * (0.25 + rng.random() as f32 * 0.5));
    let line = road(rng, [-1.0, left], [w + 1.0, right], h * 0.14);
    let mut trail = Path { points: line, material: dirt, width: 2.0, soft: 0.5, rough: 0.25, along: false };
    // Ручей с севера на юг; план выбирает берег или убирает ручей вовсе.
    let river = match p.river {
        River::None => None,
        River::East => Some(true),
        River::West => Some(false),
        _ => Some(rng.chance(0.5)),
    };
    let water_paths = river.map(|side| {
        let x = if side { w * 0.75 } else { w * 0.25 };
        let (top, low) = (x + (rng.random() as f32 - 0.5) * w * 0.15, x + (rng.random() as f32 - 0.5) * w * 0.15);
        let width = (w * 0.12).clamp(4.0, 5.5);
        let line = road(rng, [top, -1.0], [low, h + 1.0], w * 0.09);
        stream(m, line, width)
    });
    if let Some(s) = &water_paths {
        square_crossing(&mut trail, s, [w, h]);
    }
    // Расстояния считаются от края гальки.
    let near_water = |p: [f32; 2], d: f32| water_paths.as_ref().is_some_and(|s| s.near(p, d - 1.6));

    // Рельеф — своим генератором случайности: прежние лесные сиды не сдвигаются.
    let mut rr = Rng::new(&format!("{}/relief", p.seed));
    let hills = match p.hills {
        Hills::Auto if rr.chance(0.5) => Hills::Cliffs,
        Hills::Auto => Hills::Gentle,
        k => k,
    };
    // Обрыв идёт поперёк карты с запада на восток, в стороне от дороги.
    let ridge: Option<Vec<[f32; 2]>> = (hills == Hills::Cliffs).then(|| {
        let mid = (left + right) / 2.0;
        let y = if mid > h / 2.0 { mid * (0.4 + rr.random() as f32 * 0.15) } else { mid + (h - mid) * (0.45 + rr.random() as f32 * 0.15) };
        let tilt = (rr.random() as f32 - 0.5) * h * 0.15;
        crate::map::smooth_line(&road(&mut rr, [-2.0, y - tilt], [w + 2.0, y + tilt], h * 0.07))
    });

    // Лагерь в стороне от дороги и ручья, к нему идёт своя тропинка.
    let mut camp = [w / 2.0, h / 2.0];
    let mut best = f32::MIN;
    for _ in 0..200 {
        let q = [w * (0.15 + rng.random() as f32 * 0.7), h * (0.15 + rng.random() as f32 * 0.7)];
        if ridge.as_ref().is_some_and(|r| side_distance(r, q).abs() < glade + 1.5) {
            continue;
        }
        let room = water_paths.as_ref().map_or(trail.distance(q), |s| trail.distance(q).min(s.bank.distance(q) - s.bank.width / 2.0 + 1.6));
        let score = -(room - glade - 2.0).abs();
        if score > best {
            best = score;
            camp = q;
        }
    }
    let line = trail.curve();
    let join = line.iter().copied().min_by(|a, b| (a[0] - camp[0]).hypot(a[1] - camp[1]).total_cmp(&(b[0] - camp[0]).hypot(b[1] - camp[1]))).unwrap_or(camp);
    let mut spur = road(rng, join, camp, 0.8);
    // Тропинка кончается у костра, а не под ним.
    let off = |q: [f32; 2]| (q[0] - camp[0]).hypot(q[1] - camp[1]);
    while spur.len() > 2 && off(spur[spur.len() - 1]) < 2.4 {
        spur.pop();
    }
    if let Some(&q) = spur.last().filter(|q| off(**q) > 2.4) {
        spur.push([0, 1].map(|k| camp[k] + (q[k] - camp[k]) * 2.0 / off(q)));
    }
    let side_path = Path { points: spur, material: dirt, width: 1.1, soft: 0.6, rough: 0.3, along: false };
    if hills != Hills::None {
        let mut keep = vec![trail.clone(), side_path.clone()];
        keep.extend(water_paths.as_ref().map(|s| s.bank.clone()));
        let mut r = forest_relief(m, &mut rr, hills, ridge.as_deref(), &keep, water_paths.as_ref().map(|s| &s.bank), camp, glade);
        relief_strips(&mut r, p.options.season);
        m.relief = Some(r);
    }
    let steep = |m: &Map, q: [f32; 2], r: f32, lim: f32| m.relief.as_ref().is_some_and(|rl| rl.steepest(q, r) > lim);
    let floor = mat(m, look.under);
    let bare = blobs(m, &[(camp, glade * 0.55)], 0.2, 0.6);
    m.paint(Layer::Floor, dirt, &bare);
    m.paths = match &water_paths {
        Some(s) => s.paths().into_iter().chain([trail.clone(), side_path.clone()]).collect(),
        None => vec![trail.clone(), side_path.clone()],
    };

    // Деревья — по полю густоты, как на снимках настоящего леса (круги сверки OSM):
    // стоят куртинами (вокруг дерева крон в 3,5–6 раз гуще среднего), жмутся к воде
    // (в 10 м от берега кроны втрое гуще, чем дальше) и до самой гальки, а поодиночке
    // мельче. Ровная сетка дротиков с одним шагом на всю карту выглядела посадкой.
    let seed = rng.int(0, 1 << 20) as u32;
    let thick = |q: [f32; 2]| -> f32 {
        let clump = crate::relief::fbm(q, 12.0, seed);
        let c = ((clump - 0.43) / 0.13).clamp(0.0, 1.0);
        let shore = water_paths.as_ref().map_or(0.0, |s| (1.0 - (s.bank.distance(q) - s.bank.width / 2.0) / 6.0).clamp(0.0, 1.0));
        (0.1 + 0.9 * c * c * (3.0 - 2.0 * c) + 0.6 * shore + (density - 0.5) * 0.4).clamp(0.0, 1.0)
    };
    // Шаг между деревьями — от густоты: в куртине кроны смыкаются, в редколесье
    // шаг шире, в просвете (густота ниже 0,15) деревьев нет. Вероятностью густоту
    // не задать: дротиков много, и редкое место всё равно забивалось до тесноты.
    let reach = |d: f32, scale: f32| (1.3 + 1.0 * scale) / d.max(0.3).sqrt();
    // У моста кроны не ложатся на настил: тропа у переправы свободна шире.
    let ford = water_paths.as_ref().and_then(|s| crossing(&trail, &s.water)).map(|(c, _)| c);
    let mut trees: Vec<([f32; 2], f32, f32)> = Vec::new();
    let mut tries = (w * h * 4.0) as i32;
    while tries > 0 {
        tries -= 1;
        let q = [rng.random() as f32 * w, rng.random() as f32 * h];
        let d = thick(q);
        if d < 0.15 {
            continue;
        }
        // Крона в сомкнутой куртине шире, одиночное дерево — мельче.
        let scale = 0.75 + 0.6 * d + rng.random() as f32 * 0.2;
        let gap = reach(d, scale);
        let far = |c: [f32; 2], g: f32| (c[0] - q[0]).hypot(c[1] - q[1]) >= g;
        let by_bridge = ford.is_some_and(|c| (c[0] - q[0]).hypot(c[1] - q[1]) < 7.0) && trail.distance(q) < 1.0 + 2.2 * scale;
        if by_bridge || !far(camp, glade + 1.0) || steep(m, q, 0.9, 1.0) || trail.distance(q) < 2.2 || side_path.distance(q) < 1.6 || near_water(q, 1.6) || !trees.iter().all(|&(t, _, g)| far(t, (gap + g) / 2.0)) {
            continue;
        }
        trees.push((q, scale, gap));
    }
    let trees: Vec<([f32; 2], f32)> = trees.into_iter().map(|(q, s, _)| (q, s)).collect();
    let under: Vec<_> = trees.iter().map(|&(t, s)| (t, 1.8 * s + 0.6)).collect();
    let shade = blobs(m, &under, 0.15, 0.8);
    m.paint(Layer::Floor, floor, &shade);
    let avoid = m.paths.clone();
    cliff_dressing(m, &mut rr, &avoid);
    // Сначала низкое, деревья последними: кроны накрывают камни и кусты, а не наоборот.
    let brush = (w * h * (0.02 + density * 0.03) * look.brush) as i32;
    for _ in 0..brush {
        let q = [rng.random() as f32 * w, rng.random() as f32 * h];
        let clear_of_tree = trees.iter().all(|(t, _)| (t[0] - q[0]).hypot(t[1] - q[1]) > 1.4);
        // Подлесок и камни — больше в просветах: под сомкнутым пологом им темно.
        let open = rng.chance((1.15 - thick(q)) as f64);
        if open && clear_of_tree && !steep(m, q, 0.5, 1.2) && trail.distance(q) > 1.5 && side_path.distance(q) > 1.2 && !near_water(q, 2.0) && (q[0] - camp[0]).hypot(q[1] - camp[1]) > glade * 0.7 {
            let n = pick(rng, &[look.bush, look.bush, look.bush, "boulder"]);
            drop(m, n, q, rng.int(0, 3) as f32 * 90.0, 0.6 + rng.random() as f32 * 0.6);
        }
    }
    // Поляна — под стоянку: куст, выросший на ней, занял бы место палатки.
    let clear = glade.min(6.2) + 0.3;
    m.props.retain(|q| (q.pos[0] - camp[0]).hypot(q.pos[1] - camp[1]) > clear);
    let was = m.props.len();
    marks.dug = Some(wilds::glade(m, p, camp, glade + 0.4, join, &[trail.clone(), side_path.clone()], water_paths.as_ref()));
    let stands: Vec<[[f32; 2]; 4]> = m.props[was..].iter().map(|q| q.corners()).collect();
    let tall: Vec<[[f32; 2]; 4]> = m.props[was..].iter().filter(|q| !q.ground && q.size[0].max(q.size[1]) * q.scale > 1.6).map(|q| q.corners()).collect();
    if let Some(s) = &water_paths {
        bridge(m, &trail, s);
    }
    if !p.objects.is_empty() {
        let mut sp = Spots::new(m);
        sp.block(camp[0] as i32 - 2, camp[1] as i32 - 2, 5, 5);
        for q in &stands {
            let side = |k: usize, by: fn(f32, f32) -> f32| q.iter().map(|c| c[k]).fold(q[0][k], by).floor() as i32;
            let (x, y) = (side(0, f32::min), side(1, f32::min));
            sp.block(x, y, side(0, f32::max) - x + 1, side(1, f32::max) - y + 1);
        }
        let avoid: Vec<Path> = m.paths.clone();
        around(m, &mut sp, rng, &p.objects, camp, "лес", &avoid, 1.8, warn);
    }
    if p.mood == Mood::Abandoned {
        abandon(m, rng, &[]);
    }
    let mut felled = 0;
    for &(q, scale) in &trees {
        let rot = rng.int(0, 3) as f32 * 90.0;
        let slot = if rng.chance(look.bare) { "tree_bare" } else { tree_slot(p.options.season) };
        drop(m, slot, q, rot, scale);
        felled += usize::from(!crown_beside(m, &tall));
    }
    trees.len() - felled
}

/// Крона последнего дерева не накрывает стоянку (`tall` — углы её вещей): у поляны дерево мельче, а
/// где и мелкому тесно — его нет. Осталось ли дерево.
fn crown_beside(m: &mut Map, tall: &[[[f32; 2]; 4]]) -> bool {
    let Some(tree) = m.props.last_mut() else { return false };
    let q = tree.pos;
    let room = tall.iter().flat_map(|c| (0..4).map(move |k| crate::map::segment_distance(q, c[k], c[(k + 1) % 4]))).fold(f32::INFINITY, f32::min) + 0.3;
    let crown = tree.size[0].max(tree.size[1]) * tree.scale * 0.45;
    if crown > room {
        tree.scale *= room / crown;
        if room < crown * 0.55 {
            m.props.pop();
            return false;
        }
    }
    true
}

/// Расстояние до ломаной со знаком: слева по ходу — плюс, справа — минус.
fn side_distance(line: &[[f32; 2]], p: [f32; 2]) -> f32 {
    let mut best = (f32::INFINITY, 1.0f32);
    for s in line.windows(2) {
        let d = crate::map::segment_distance(p, s[0], s[1]);
        if d < best.0 {
            let cross = (s[1][0] - s[0][0]) * (p[1] - s[0][1]) - (s[1][1] - s[0][1]) * (p[0] - s[0][0]);
            best = (d, if cross >= 0.0 { 1.0 } else { -1.0 });
        }
    }
    best.0 * best.1
}

/// Рельеф леса: холмы из шума, ручей в ложбине, лагерь на ровном. С обрывом —
/// ступень вдоль `ridge`; там, где её пересекают тропы и ручей, ступень
/// расплывается в пологий въезд.
#[allow(clippy::too_many_arguments)]
fn forest_relief(m: &Map, rng: &mut Rng, hills: Hills, ridge: Option<&[[f32; 2]]>, keep: &[Path], water: Option<&Path>, camp: [f32; 2], glade: f32) -> crate::relief::Relief {
    use crate::relief::{fbm, noise, Relief};
    let mut r = Relief::for_cells(m.width, m.height);
    let seed = (rng.random() * 4294967296.0) as u32;
    // Холмы — в два-три яруса; с обрывом холмы ниже, а сам обрыв — в 2–4 яруса.
    let (amp, scale) = if hills == Hills::Cliffs { (0.9, 14.0) } else { (1.7, 13.0) };
    let step = rng.int(2, 4) as f32;
    let up = if rng.chance(0.5) { 1.0 } else { -1.0 };
    let lines: Vec<(Vec<[f32; 2]>, f32)> = keep.iter().map(|p| (p.curve(), p.width / 2.0)).collect();
    let water_line = water.map(|p| (p.curve(), p.width / 2.0));
    let dist = |line: &[[f32; 2]], q: [f32; 2]| line.windows(2).map(|s| crate::map::segment_distance(q, s[0], s[1])).fold(f32::INFINITY, f32::min);
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // Насколько точка у дороги или ручья: там съезд, а не уступы.
    let mut road = vec![0.0f32; r.w * r.h];
    for j in 0..r.h {
        for i in 0..r.w {
            let q = crate::mask::sample_pos(i as isize, j as isize);
            let mut z = (fbm(q, scale, seed) - 0.5) * 2.0 * amp;
            let gap = lines.iter().map(|(l, half)| dist(l, q) - half).fold(f32::INFINITY, f32::min);
            // Съезд — только у троп (первые две линии), не вдоль всего ручья.
            let path_gap = lines.iter().take(2).map(|(l, half)| dist(l, q) - half).fold(f32::INFINITY, f32::min);
            road[j * r.w + i] = 1.0 - smooth(0.6, 2.5, path_gap);
            if let Some(line) = ridge {
                let open = 1.0 - smooth(0.8, 3.5, gap);
                let width = 0.35 + open * 3.0;
                // Край обрыва неровный: шум сдвигает его на полклетки.
                let sd = side_distance(line, q) * up + (noise(q[0] * 0.9, q[1] * 0.9, seed ^ 0xA5A5) - 0.5) * 0.9;
                z += step * smooth(-width, width, sd);
            }
            r.data[j * r.w + i] = z;
        }
    }
    // Ручей — на одном ярусе по всей длине: вода не перетекает через уступы.
    if let Some((l, half)) = &water_line {
        let mut low = f32::INFINITY;
        for j in 0..r.h {
            for i in 0..r.w {
                if dist(l, crate::mask::sample_pos(i as isize, j as isize)) < *half {
                    low = low.min(r.data[j * r.w + i]);
                }
            }
        }
        if low.is_finite() {
            for j in 0..r.h {
                for i in 0..r.w {
                    let k = j * r.w + i;
                    // У тропы к мосту спуск к воде длинный и пологий — съезд, а не стенка.
                    let t = 1.0 - smooth(half + 0.6, half + 3.5 + road[k] * 7.0, dist(l, crate::mask::sample_pos(i as isize, j as isize)));
                    r.data[k] += (low - r.data[k]) * t;
                }
            }
        }
    }
    // Лагерь — на ровном месте.
    let at_camp = r.at(camp);
    for j in 0..r.h {
        for i in 0..r.w {
            let q = crate::mask::sample_pos(i as isize, j as isize);
            let t = 1.0 - smooth(glade * 0.6, glade + 2.5, (q[0] - camp[0]).hypot(q[1] - camp[1]));
            let k = j * r.w + i;
            r.data[k] += (at_camp - r.data[k]) * t;
        }
    }
    // Ярусы: внутри яруса земля ровная, между ярусами — уступ. У дорог — ровный
    // съезд: уступы там сделали бы съезд обрывом. Нижний ярус — нулевой.
    let lo = r.data.iter().copied().fold(f32::INFINITY, f32::min).round();
    for (v, &near) in r.data.iter_mut().zip(&road) {
        let z = *v - lo;
        let base = z.floor();
        let stepped = base + smooth(0.2, 0.8, z - base);
        *v = stepped + (z - stepped) * near;
    }
    r.quantize();
    r
}

/// Полосы рельефа из библиотеки, если они там есть; нет — встроенные. Кромка
/// встроенного гребня — по сезону: зелёная трава на снег не ложится.
fn relief_strips(r: &mut crate::relief::Relief, season: Season) {
    let own = |slot: &str, tone: &str| {
        let p = asset_toned(slot, tone);
        if p.own { p.key } else { String::new() }
    };
    r.face = own("wall_cliff", "earthy");
    r.ridge = own("wall_ridge", "dirt");
    r.under = own("wall_under_cliff", "earthy");
    if r.ridge.is_empty() {
        let builtin = match season {
            Season::Winter => "wall_ridge_snow",
            Season::Autumn => "wall_ridge_dry",
            _ => "",
        };
        if !builtin.is_empty() {
            r.ridge = format!("{}{builtin}", crate::library::BUILTIN);
        }
    }
}

/// У обрывов поверху — полоса голой каменистой земли, у подножия — камни и осыпь.
fn cliff_dressing(m: &mut Map, rng: &mut Rng, avoid: &[Path]) {
    let Some(r) = m.relief.clone() else { return };
    let edges: Vec<crate::relief::Edge> = crate::relief::edges(&r).into_iter().filter(|e| e.kind == crate::relief::EdgeKind::Cliff).collect();
    if edges.is_empty() {
        return;
    }
    let rocky = mat(m, "rocky_ground");
    let mut rim = Vec::new();
    for e in &edges {
        for k in (0..e.points.len()).step_by(3) {
            let (p, up) = (e.points[k], e.up(k));
            rim.push(([p[0] + up[0] * 0.4, p[1] + up[1] * 0.4], 0.55));
        }
    }
    let weights = blobs(m, &rim, 0.25, 0.4);
    m.paint(Layer::Floor, rocky, &weights);
    let curves: Vec<(Vec<[f32; 2]>, f32)> = avoid.iter().map(|p| (p.curve(), p.width / 2.0)).collect();
    let (w, h) = (m.width as f32, m.height as f32);
    for e in &edges {
        for k in (0..e.points.len()).step_by(6) {
            if !rng.chance(0.55) {
                continue;
            }
            let (p, up) = (e.points[k], e.up(k));
            let d = e.width[k] * 0.85 + 0.25 + rng.random() as f32 * 0.6;
            let q = [p[0] - up[0] * d, p[1] - up[1] * d];
            let clear = curves.iter().all(|(l, half)| l.windows(2).map(|s| crate::map::segment_distance(q, s[0], s[1])).fold(f32::INFINITY, f32::min) > half + 1.0);
            if !clear || q[0] < 0.5 || q[1] < 0.5 || q[0] > w - 0.5 || q[1] > h - 0.5 || r.steepest(q, 0.3) >= crate::relief::CLIFF {
                continue;
            }
            let slot = pick(rng, &["boulder", "rubble", "boulder"]);
            drop(m, slot, q, rng.int(0, 3) as f32 * 90.0, 0.45 + rng.random() as f32 * 0.4);
        }
    }
}

/// Бордюр: стена-полоса вдоль контура мощёного; прямые стороны идут прямо, углы чуть скруглены.
/// По краю карты бордюра нет.
fn curbs(m: &mut Map, street: &Mask) {
    let stone = mat(m, "wall_fieldstone");
    let (w, h) = (m.width as f32, m.height as f32);
    let along_edge = |a: [f32; 2], b: [f32; 2]| {
        (a[0] < 0.1 && b[0] < 0.1) || (a[1] < 0.1 && b[1] < 0.1) || (a[0] > w - 0.1 && b[0] > w - 0.1) || (a[1] > h - 0.1 && b[1] > h - 0.1)
    };
    for line in mask::join(mask::contour(street)) {
        let line = crate::export::simplify(&line, true, 0.05);
        let mut run: Vec<[f32; 2]> = Vec::new();
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if along_edge(a, b) {
                push_curb(m, &mut run, stone);
                continue;
            }
            // Опорные точки у самых концов держат кривую на прямой; скругление остаётся в углу.
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let at = |t: f32| [a[0] + (b[0] - a[0]) * t / len, a[1] + (b[1] - a[1]) * t / len];
            let mut t = 0.25f32.min(len / 3.0);
            run.push(at(t));
            while t + 1.0 < len - 0.25 {
                t += 1.0;
                run.push(at(t));
            }
            run.push(at((len - 0.25).max(len * 2.0 / 3.0)));
        }
        push_curb(m, &mut run, stone);
    }
}

fn push_curb(m: &mut Map, run: &mut Vec<[f32; 2]>, material: usize) {
    if run.len() >= 2 {
        m.paths.push(Path { points: std::mem::take(run), material, width: 0.22, soft: 0.0, rough: 0.0, along: true });
    }
    run.clear();
}

// ----- дом и таверна по плану -----

/// Вес комнаты при делении дома: во сколько раз она больше кладовой.
fn room_weight(spec: &plan::RoomSpec, tavern: bool) -> f32 {
    let base = match spec.role {
        Role::Hall | Role::Living => {
            if tavern {
                6.0
            } else {
                4.0
            }
        }
        Role::Barracks => 3.0,
        Role::Kitchen | Role::Bedroom | Role::Library | Role::Shrine | Role::Armoury | Role::Ruin | Role::Entrance | Role::Auto => 2.0,
        Role::Treasure | Role::Exit | Role::Empty => 1.5,
        Role::Storage => 1.2,
    };
    base * spec.size.weight()
}

/// Обход комнат от входа по связям: соседи по плану идут рядом и в раскладке
/// оказываются рядом. Кто не связан — в конце, по порядку плана.
fn bfs_order(n: usize, start: usize, graph: &BTreeMap<usize, Vec<usize>>) -> Vec<usize> {
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    let mut queue = std::collections::VecDeque::from([start]);
    seen[start] = true;
    while let Some(i) = queue.pop_front() {
        out.push(i);
        if let Some(ns) = graph.get(&i) {
            for &j in ns {
                if !seen[j] {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
    }
    out.extend((0..n).filter(|&i| !seen[i]));
    out
}

fn shuffle(v: &mut [usize], rng: &mut Rng) {
    for i in (1..v.len()).rev() {
        let j = rng.int(0, i as i32) as usize;
        v.swap(i, j);
    }
}

/// Деление прямоугольника дома между комнатами по весам: группа комнат делится
/// надвое поперёк длинной стороны, каждая половина — дальше. Первые в списке
/// ложатся слева и сверху. Меньше четырёх клеток по стороне не бывает; кому не
/// хватило места, остаётся без комнаты.
fn slice(r: Room, items: &[usize], w: &[f32], out: &mut [Option<Room>], rng: &mut Rng) {
    const MIN: i32 = 4;
    if items.len() == 1 {
        out[items[0]] = Some(r);
        return;
    }
    let total: f32 = items.iter().map(|&i| w[i]).sum::<f32>().max(1e-3);
    let (mut k, mut acc, mut best) = (1, 0.0f32, f32::MAX);
    for c in 1..items.len() {
        acc += w[items[c - 1]];
        let d = (acc / total - 0.5).abs();
        if d < best {
            best = d;
            k = c;
        }
    }
    let f = items[..k].iter().map(|&i| w[i]).sum::<f32>() / total;
    let mut vertical = r.w >= r.h;
    if (if vertical { r.w } else { r.h }) < 2 * MIN {
        vertical = !vertical;
    }
    let long = if vertical { r.w } else { r.h };
    if long < 2 * MIN {
        out[items[0]] = Some(r);
        return;
    }
    let cut = ((long as f32 * f).round() as i32 + rng.int(-1, 1)).clamp(MIN, long - MIN);
    let (p, q) = if vertical { (Room { w: cut, ..r }, Room { x: r.x + cut, w: r.w - cut, ..r }) } else { (Room { h: cut, ..r }, Room { y: r.y + cut, h: r.h - cut, ..r }) };
    slice(p, &items[..k], w, out, rng);
    slice(q, &items[k..], w, out, rng);
}

/// Общая стена двух комнат: отрезок по узлам сетки, концы по возрастанию. Касание углом не считается.
fn shared(a: Room, b: Room) -> Option<Segment> {
    if a.x + a.w == b.x || b.x + b.w == a.x {
        let x = if a.x + a.w == b.x { b.x } else { a.x } as f32;
        let (y0, y1) = (a.y.max(b.y), (a.y + a.h).min(b.y + b.h));
        if y1 - y0 >= 1 {
            return Some(([x, y0 as f32], [x, y1 as f32]));
        }
    }
    if a.y + a.h == b.y || b.y + b.h == a.y {
        let y = if a.y + a.h == b.y { b.y } else { a.y } as f32;
        let (x0, x1) = (a.x.max(b.x), (a.x + a.w).min(b.x + b.w));
        if x1 - x0 >= 1 {
            return Some(([x0 as f32, y], [x1 as f32, y]));
        }
    }
    None
}

fn seg_len(s: &Segment) -> i32 {
    ((s.1[0] - s.0[0]).abs() + (s.1[1] - s.0[1]).abs()).round() as i32
}

/// Насколько раскладка отвечает плану: сошедшиеся связи, размеры, вход у южной стены.
fn layout_score(p: &Plan, rooms: &[Option<Room>], building: Room, start: usize) -> f32 {
    let mut s = 0.0;
    for l in p.inner_links() {
        if let (Some(a), Some(b)) = (p.room_index(&l.from), p.room_index(&l.to))
            && let (Some(ra), Some(rb)) = (rooms[a], rooms[b])
            && let Some(seg) = shared(ra, rb)
        {
            let need = if l.kind == LinkKind::DoubleDoor { 2 } else { 1 };
            if seg_len(&seg) >= need {
                s += 10.0;
            }
        }
    }
    for (i, spec) in p.rooms.iter().enumerate() {
        if let (Size::Cells([cw, ch]), Some(r)) = (spec.size, rooms[i]) {
            s -= ((r.w * r.h) as f32 - (cw * ch) as f32).abs() / (cw * ch) as f32 * 3.0;
        }
    }
    if let Some(r) = rooms[start]
        && r.y + r.h == building.y + building.h
    {
        s += 2.0;
    }
    s - rooms.iter().filter(|r| r.is_none()).count() as f32 * 50.0
}

/// Место для двери на стене `seg` шириной `width` клеток: не у самого угла и не там,
/// где в стену упирается поперечная (`corners` — такие точки вдоль стены), и не на
/// уже занятом куске. Без хорошего места — посередине.
fn door_spot(seg: Segment, width: i32, corners: &[i32], taken: &[(i32, i32)], rng: &mut Rng) -> Option<(i32, i32)> {
    let vertical = seg.0[0] == seg.1[0];
    let (s, e) = if vertical { (seg.0[1] as i32, seg.1[1] as i32) } else { (seg.0[0] as i32, seg.1[0] as i32) };
    if e - s < width {
        return None;
    }
    let free = |t: i32| !taken.iter().any(|&(a, b)| t < b + 1 && t + width > a - 1);
    let good: Vec<i32> = (s + 1..=e - width - 1).filter(|&t| free(t) && !corners.iter().any(|&c| t - 1 < c && c < t + width + 1)).collect();
    if !good.is_empty() {
        let t = good[rng.int(0, good.len() as i32 - 1) as usize];
        return Some((t, t + width));
    }
    let t = s + (e - s - width) / 2;
    free(t).then_some((t, t + width))
}

/// Проём на стене между `from` и `to` вдоль неё.
fn along(seg: Segment, from: i32, to: i32) -> ([f32; 2], [f32; 2]) {
    if seg.0[0] == seg.1[0] { ([seg.0[0], from as f32], [seg.0[0], to as f32]) } else { ([from as f32, seg.0[1]], [to as f32, seg.0[1]]) }
}

/// Запустение: обломки и валуны там, где нет комнат.
fn abandon(m: &mut Map, rng: &mut Rng, rooms: &[Room]) {
    let (w, h) = (m.width as f32, m.height as f32);
    // Камень на пологе палатки висел бы в воздухе.
    let tents: Vec<[[f32; 2]; 4]> = m.props.iter().filter(|t| t.is_awning()).map(|t| t.corners()).collect();
    let roofed = |q: [f32; 2]| tents.iter().any(|c| crate::export::inside(q, &[c[0], c[1], c[2], c[3], c[0]]) || (0..4).any(|k| map::segment_distance(q, c[k], c[(k + 1) % 4]) < 1.0));
    for _ in 0..((w * h) / 70.0) as i32 {
        let q = [rng.random() as f32 * w, rng.random() as f32 * h];
        let inside = rooms.iter().any(|r| q[0] >= r.x as f32 - 1.0 && q[0] <= (r.x + r.w) as f32 + 1.0 && q[1] >= r.y as f32 - 1.0 && q[1] <= (r.y + r.h) as f32 + 1.0);
        if !inside && !roofed(q) && m.paths.iter().all(|p| p.distance(q) > 1.0) {
            let n = pick(rng, &["rubble", "rubble", "boulder"]);
            drop(m, n, q, rng.int(0, 3) as f32 * 90.0, 0.6 + rng.random() as f32 * 0.5);
        }
    }
}

/// Желаемый размер комнаты по назначению, в клетках: ширина вдоль фасада и глубина.
/// Зал таверны считается от рядов столов (стол со стульями — 3×4 клетки, между
/// рядами проход), плюс полоса стойки у задней стены. Подсобки — сколько нужно делу.
fn target(spec: &plan::RoomSpec, tavern: bool) -> (i32, i32) {
    if let Size::Cells([w, h]) = spec.size {
        return (w as i32, h as i32);
    }
    let k = match spec.size {
        Size::Named(SizeName::Small) => 0,
        Size::Named(SizeName::Large) => 2,
        _ => 1,
    };
    let t: [(i32, i32); 3] = match spec.role {
        // Глубина: полоса стойки (4) + ряды столов по 5 + проход у входа.
        Role::Hall if tavern => [(9, 10), (13, 11), (17, 15)],
        Role::Hall | Role::Living => [(6, 5), (7, 6), (9, 7)],
        Role::Kitchen => [(4, 4), (5, 5), (6, 5)],
        Role::Storage => [(3, 3), (4, 4), (5, 4)],
        Role::Bedroom => [(4, 4), (4, 5), (5, 6)],
        Role::Barracks => [(5, 5), (6, 6), (8, 6)],
        Role::Treasure | Role::Exit | Role::Empty => [(3, 3), (4, 3), (5, 4)],
        _ => [(4, 4), (5, 5), (6, 6)],
    };
    t[k]
}

/// Раскладка «от зала»: зал — лицом на юг, у его задней стены ряд подсобок (кухня,
/// кладовые — ближе к стойке), что не влезло — крыло сбоку, от фасада вглубь.
/// Дом выходит буквой Г, П или прямоугольником — смотря сколько комнат и какие.
/// Координаты от угла (0, 0); вторым — рамка дома, третьим — корпуса (зал, задний
/// ряд, крыло): у каждого своя крыша. Не вышло — `None`.
type Layout = (Vec<Option<Room>>, Room, Vec<Room>);

fn wings(p: &Plan, tavern: bool, hall: usize, graph: &BTreeMap<usize, Vec<usize>>, rng: &mut Rng, scale: f32, shuffle_some: bool) -> Option<Layout> {
    let n = p.rooms.len();
    let dims: Vec<(i32, i32)> = p
        .rooms
        .iter()
        .map(|s| {
            let (w, h) = target(s, tavern);
            let k = if matches!(s.size, Size::Cells(_)) { 1.0 } else { scale };
            (((w as f32 * k).round() as i32).max(3), ((h as f32 * k).round() as i32).max(3))
        })
        .collect();
    let (hw, hh) = dims[hall];
    // Порядок: от зала по связям; кухня и кладовые — первыми, они за стойкой.
    let service = |i: usize| matches!(p.rooms[i].role, Role::Kitchen | Role::Storage);
    let linked = |a: usize, b: usize| graph.get(&a).is_some_and(|v| v.contains(&b));
    let mut order: Vec<usize> = bfs_order(n, hall, graph).into_iter().filter(|&i| i != hall).collect();
    order.sort_by_key(|&i| (!linked(hall, i) && !service(i), !service(i)));
    if shuffle_some && order.len() > 1 {
        for _ in 0..2 {
            let a = rng.int(0, order.len() as i32 - 2) as usize;
            order.swap(a, a + 1);
        }
    }
    // Задний ряд — во всю ширину зала или короче (тогда дом — буквой Г).
    let mut back: Vec<usize> = Vec::new();
    let mut rest: Vec<usize> = Vec::new();
    let mut len = 0;
    for &i in &order {
        if len + dims[i].0 <= hw + 1 && (back.is_empty() || !rng.chance(0.12)) {
            back.push(i);
            len += dims[i].0;
        } else {
            rest.push(i);
        }
    }
    // Рядом с кухней — то, что с ней связано: кладовая у кухни, а не через зал.
    if let Some(k) = back.iter().position(|&i| p.rooms[i].role == Role::Kitchen) {
        let kitchen = back[k];
        let mut row = vec![kitchen];
        for &i in &back {
            if i != kitchen && linked(kitchen, i) {
                row.push(i);
            }
        }
        for &i in &back {
            if !row.contains(&i) {
                row.push(i);
            }
        }
        back = row;
    }
    let depth = back.iter().map(|&i| dims[i].1).max().unwrap_or(0).min(hh.max(3));
    // Ряд вплотную к залу: короче зала — прижат к левому или правому краю.
    let fill = len >= hw - 2;
    let row_len = if fill { hw } else { len };
    let row_left = !rng.chance(0.5);
    // Крыло: ширина по самой широкой комнате, длина — вдоль зала и заднего ряда.
    let wing_w = rest.iter().map(|&i| dims[i].0).max().unwrap_or(0).clamp(0, 7);
    let column = depth + hh;
    let mut wing_hs: Vec<i32> = rest.iter().map(|&i| dims[i].1).collect();
    let sum: i32 = wing_hs.iter().sum();
    if sum > column {
        let k = column as f32 / sum as f32;
        for h in wing_hs.iter_mut() {
            *h = ((*h as f32 * k).floor() as i32).max(3);
        }
        let mut over = wing_hs.iter().sum::<i32>() - column;
        for h in wing_hs.iter_mut().rev() {
            while over > 0 && *h > 3 {
                *h -= 1;
                over -= 1;
            }
        }
        if over > 0 {
            return None;
        }
    }
    // Крыло со стороны, где задний ряд короче, — дом собраннее.
    let wing_left = if fill { rng.chance(0.5) } else { !row_left };
    let ox = if wing_left && !rest.is_empty() { wing_w } else { 0 };
    let hall_room = Room { x: ox, y: depth, w: hw, h: hh };
    let mut out = vec![None; n];
    out[hall] = Some(hall_room);
    // Задний ряд: ширины по желаемым, растянуты до ряда.
    if !back.is_empty() {
        let total: i32 = back.iter().map(|&i| dims[i].0).sum();
        let mut x = if row_left { ox } else { ox + hw - row_len };
        let mut left = row_len;
        for (k, &i) in back.iter().enumerate() {
            let w = if k + 1 == back.len() { left } else { ((dims[i].0 * row_len) as f32 / total as f32).round() as i32 };
            if w < 3 {
                return None;
            }
            out[i] = Some(Room { x, y: 0, w, h: depth });
            x += w;
            left -= w;
        }
    }
    // Крыло: снизу (у фасада) — связанные с залом, выше — остальные.
    if !rest.is_empty() {
        let mut idx: Vec<usize> = (0..rest.len()).collect();
        idx.sort_by_key(|&k| !linked(hall, rest[k]));
        let x = if wing_left { 0 } else { ox + hw };
        let mut y = depth + hh;
        for k in idx {
            let h = wing_hs[k];
            y -= h;
            out[rest[k]] = Some(Room { x, y, w: wing_w, h });
        }
    }
    let rooms: Vec<Room> = out.iter().flatten().copied().collect();
    let (x0, y0) = (rooms.iter().map(|r| r.x).min()?, rooms.iter().map(|r| r.y).min()?);
    let (x1, y1) = (rooms.iter().map(|r| r.x + r.w).max()?, rooms.iter().map(|r| r.y + r.h).max()?);
    let span = |ids: &[usize]| -> Option<Room> {
        let rs: Vec<Room> = ids.iter().filter_map(|&i| out[i]).collect();
        let (a, b) = (rs.iter().map(|r| r.x).min()?, rs.iter().map(|r| r.y).min()?);
        let (c, d) = (rs.iter().map(|r| r.x + r.w).max()?, rs.iter().map(|r| r.y + r.h).max()?);
        Some(Room { x: a, y: b, w: c - a, h: d - b })
    };
    let mut blocks = vec![hall_room];
    blocks.extend(span(&back));
    blocks.extend(span(&rest));
    Some((out, Room { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }, blocks))
}

/// Внешние куски стен комнаты среди комнат дома: сторона (0 — север, 1 — восток,
/// 2 — юг, 3 — запад) и отрезок. Где к стене прилегает соседняя комната — не внешняя.
fn outer_pieces(r: Room, all: &[Room]) -> Vec<(i32, Segment)> {
    let mut out = Vec::new();
    for side in 0..4 {
        let (line, s, e) = match side {
            0 => (r.y, r.x, r.x + r.w),
            1 => (r.x + r.w, r.y, r.y + r.h),
            2 => (r.y + r.h, r.x, r.x + r.w),
            _ => (r.x, r.y, r.y + r.h),
        };
        let mut covered: Vec<(i32, i32)> = all
            .iter()
            .filter(|o| **o != r)
            .filter_map(|o| match side {
                0 if o.y + o.h == line => Some((o.x, o.x + o.w)),
                1 if o.x == line => Some((o.y, o.y + o.h)),
                2 if o.y == line => Some((o.x, o.x + o.w)),
                3 if o.x + o.w == line => Some((o.y, o.y + o.h)),
                _ => None,
            })
            .collect();
        covered.sort();
        let mut t = s;
        let mut push = |a: i32, b: i32| {
            if b > a {
                let (a, b) = (a as f32, b as f32);
                let l = line as f32;
                out.push((side, if side % 2 == 0 { ([a, l], [b, l]) } else { ([l, a], [l, b]) }));
            }
        };
        for (cs, ce) in covered {
            if ce <= t || cs >= e {
                continue;
            }
            push(t, cs.max(t));
            t = t.max(ce);
        }
        push(t, e);
    }
    out
}

fn interior(m: &mut Map, p: &Plan, rng: &mut Rng, warn: &mut Vec<String>) -> usize {
    let tavern = p.kind == Kind::Tavern;
    let (w, h) = (m.width as i32, m.height as i32);
    let season = p.options.season;
    let look = forest_look(season);
    ground(m, look.ground);
    patches(m, rng, look.patches, w * h / 60, (2.0, 4.0), 0.6);
    let planks = mat(m, p.style.floor.as_deref().and_then(plan::texture_id).unwrap_or("wood_planks"));
    let outer = match p.style.walls.as_deref().and_then(plan::wall_id) {
        Some(st) => wall(st),
        None if tavern => wall("wall_timber"),
        None => wall(pick(rng, &["wall_timber", "wall_fieldstone", "wall_brick"])),
    };
    let wood = !matches!(&outer.paint, Paint::Texture(k) if k.ends_with("fieldstone"));
    let inner = WallStyle { width: outer.width * 0.8, ..outer.clone() };

    // Раскладка «от зала» (`wings`): размеры по назначению, несколько попыток,
    // лучшая — где сошлось больше связей; не влезло — комнаты помельче. Совсем не
    // вышло — прежняя нарезка прямоугольника.
    let n = p.rooms.len();
    let graph = plan::adjacency(p);
    let start = p.entrance().unwrap_or(0);
    let hall_i = p.rooms.iter().position(|s| s.role.is_hall()).unwrap_or(start);
    // По краям — двор: дорожка, деревья, объекты плана.
    // Река по плану просит полосу у своего края: вода в пять клеток, галька и суша.
    let river_at = p.river.side();
    let (room_w, room_h) = match river_at {
        Some(s) if s % 2 == 1 => (w - 4 - RIVER_ROOM, h - 5),
        Some(_) => (w - 4, h - 5 - RIVER_ROOM),
        None => (w - 4, h - 5),
    };
    let mut best: Option<(f32, Layout)> = None;
    for scale in [1.0f32, 0.85, 0.72, 0.6, 0.5] {
        for attempt in 0..24 {
            let Some(layout) = wings(p, tavern, hall_i, &graph, rng, scale, attempt > 0) else { continue };
            let (rooms, bb) = (&layout.0, layout.1);
            if bb.w > room_w || bb.h > room_h {
                continue;
            }
            let used: i32 = rooms.iter().flatten().map(|r| r.w * r.h).sum();
            let score = layout_score(p, rooms, bb, start) - (bb.w * bb.h - used) as f32 / (bb.w * bb.h) as f32 * 4.0;
            if best.as_ref().is_none_or(|b| score > b.0 + 1e-6) {
                best = Some((score, layout));
            }
        }
        if best.is_some() {
            break;
        }
    }
    let (laid, building, blocks) = match best {
        Some((_, (rooms, bb, blocks))) => {
            let (mut dx, mut dy) = ((w - bb.w) / 2, ((h - bb.h) / 2 - 1).max(1));
            // Дом — подальше от реки: середина оставшейся части карты.
            match river_at {
                Some(0) => dy = RIVER_ROOM + ((h - RIVER_ROOM - bb.h) / 2).max(0),
                Some(1) => dx = ((w - RIVER_ROOM - bb.w) / 2).max(1),
                Some(2) => dy = ((h - RIVER_ROOM - bb.h) / 2).max(1),
                Some(3) => dx = RIVER_ROOM + ((w - RIVER_ROOM - bb.w) / 2).max(0),
                _ => {}
            }
            let shift = |r: Room| Room { x: r.x + dx, y: r.y + dy, ..r };
            let moved = rooms.iter().map(|r| r.map(shift)).collect::<Vec<_>>();
            (moved, shift(bb), blocks.into_iter().map(shift).collect::<Vec<_>>())
        }
        None => {
            let (bw, bh) = plan::building_size(p.kind, m.width, m.height);
            let building = Room { x: (w - bw) / 2, y: ((h - bh) / 2 - 1).max(0), w: bw, h: bh };
            let weights: Vec<f32> = p.rooms.iter().map(|s| room_weight(s, tavern)).collect();
            let order = bfs_order(n, start, &graph);
            let mut best: Option<(f32, Vec<Option<Room>>)> = None;
            for attempt in 0..24 {
                let mut ord = order.clone();
                if attempt > 0 {
                    shuffle(&mut ord, rng);
                }
                let mut rooms = vec![None; n];
                slice(building, &ord, &weights, &mut rooms, rng);
                let score = layout_score(p, &rooms, building, start);
                if best.as_ref().is_none_or(|b| score > b.0 + 1e-6) {
                    best = Some((score, rooms));
                }
            }
            (best.map(|b| b.1).unwrap_or_default(), building, vec![building])
        }
    };
    let (bw, bh) = (building.w, building.h);
    for (spec, r) in p.rooms.iter().zip(&laid) {
        if r.is_none() {
            warn.push(format!("комната «{}» не поместилась в дом {bw}×{bh}", spec.id));
        }
    }
    let placed: Vec<(usize, Room)> = laid.iter().enumerate().filter_map(|(i, r)| r.map(|r| (i, r))).collect();
    if placed.is_empty() {
        return 0;
    }
    let all: Vec<Room> = placed.iter().map(|(_, r)| *r).collect();
    for r in &all {
        m.paint_rect(Layer::Rooms, (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1), Some(planks));
    }
    m.wall_style = outer.clone();
    let edges = m.room_edges();
    m.sync_edge_looks(&edges);
    // Крыша — над каждым корпусом своя, конёк вдоль длинной стороны; в Foundry она
    // ляжет тайлом над токенами и спрячет комнаты, пока туда не войдут.
    let roof = match p.style.roof.as_deref().and_then(plan::roof_id) {
        Some(r) => r,
        None => match &outer.paint {
            Paint::Texture(k) if k.ends_with("fieldstone") || k.ends_with("stone_blocks") => pick(rng, &["roof_slate_gray", "roof_slate_blue", "roof_shingle"]),
            Paint::Texture(k) if k.ends_with("brick") => pick(rng, &["roof_clay_brown", "roof_clay_red"]),
            _ => pick(rng, &["roof_clay_red", "roof_thatch", "roof_shingle", "roof_clay_brown"]),
        },
    };
    // Крыши — всегда встроенные: они нарисованы под скаты и конёк, библиотечные — нет.
    let roof_key = key(roof);
    for b in blocks.iter().filter(|b| b.w >= 2 && b.h >= 2) {
        // Почти квадратный большой зал — шатром на четыре ската, остальное — два ската.
        let squareish = b.w.min(b.h) * 5 >= b.w.max(b.h) * 4 && b.w.min(b.h) >= 8;
        let shape = if squareish { RoofShape::Hip } else { RoofShape::Gable };
        m.roofs.push(Roof { a: [b.x as f32, b.y as f32], b: [(b.x + b.w) as f32, (b.y + b.h) as f32], shape, paint: roof_key.clone(), turn: u8::from(b.h > b.w), overhang: 0.3, rail: None });
    }

    // Перегородки: общие стены соседей, слитые в прямые линии.
    let mut lines: BTreeMap<(bool, i32), Vec<(i32, i32)>> = BTreeMap::new();
    let mut corners: BTreeMap<(bool, i32), Vec<i32>> = BTreeMap::new();
    for &(_, r) in &placed {
        for (vertical, c, along_c) in [(true, r.x, r.y), (true, r.x + r.w, r.y), (false, r.y, r.x), (false, r.y + r.h, r.x)] {
            let ends = if vertical { [along_c, along_c + r.h] } else { [along_c, along_c + r.w] };
            corners.entry((vertical, c)).or_default().extend(ends);
        }
    }
    for (k, &(_, a)) in placed.iter().enumerate() {
        for &(_, b) in &placed[k + 1..] {
            if let Some(seg) = shared(a, b) {
                let vertical = seg.0[0] == seg.1[0];
                let (c, s, e) = if vertical { (seg.0[0] as i32, seg.0[1] as i32, seg.1[1] as i32) } else { (seg.0[1] as i32, seg.0[0] as i32, seg.1[0] as i32) };
                lines.entry((vertical, c)).or_default().push((s, e));
            }
        }
    }
    for (&(vertical, c), iv) in &mut lines {
        iv.sort();
        let mut merged: Vec<(i32, i32)> = Vec::new();
        for &(s, e) in iv.iter() {
            match merged.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        for (s, e) in merged {
            let (a, b) = if vertical { ([c as f32, s as f32], [c as f32, e as f32]) } else { ([s as f32, c as f32], [e as f32, c as f32]) };
            m.walls.push(Wall { points: vec![a, b], closed: false, bends: Vec::new(), low: false, style: Some(inner.clone()) });
        }
    }

    // Двери по связям; занятые куски стен — чтобы двери не легли друг на друга.
    let mut taken: BTreeMap<(bool, i32), Vec<(i32, i32)>> = BTreeMap::new();
    let mut door_at: Vec<[f32; 2]> = Vec::new();
    // Дверь между комнатами: кто с кем уже соединён.
    let mut joined: Vec<(usize, usize)> = Vec::new();
    let room_of = |i: usize| laid[i];
    let place_door = |m: &mut Map, rng: &mut Rng, a: usize, b: usize, kind: LinkKind, taken: &mut BTreeMap<(bool, i32), Vec<(i32, i32)>>, door_at: &mut Vec<[f32; 2]>| -> Result<(), String> {
        let (Some(ra), Some(rb)) = (room_of(a), room_of(b)) else { return Err("комната не поместилась".into()) };
        let Some(seg) = shared(ra, rb) else { return Err("комнаты не смежны".into()) };
        let vertical = seg.0[0] == seg.1[0];
        let line = (vertical, if vertical { seg.0[0] } else { seg.0[1] } as i32);
        let width = match kind {
            LinkKind::DoubleDoor | LinkKind::Opening if seg_len(&seg) >= 4 => 2,
            _ => 1,
        };
        let (no_corners, no_taken) = (Vec::new(), Vec::new());
        let (s, e) = door_spot(seg, width, corners.get(&line).unwrap_or(&no_corners), taken.get(&line).unwrap_or(&no_taken), rng).ok_or("на общей стене нет места")?;
        taken.entry(line).or_default().push((s, e));
        let (da, db) = along(seg, s, e);
        let pk = match kind {
            LinkKind::Door => PortalKind::Door,
            LinkKind::DoubleDoor if width == 2 => PortalKind::DoubleDoor,
            LinkKind::DoubleDoor | LinkKind::Bridge => PortalKind::Door,
            LinkKind::Opening => PortalKind::Opening,
            LinkKind::Secret => PortalKind::Secret,
        };
        m.portals.push(portal(da, db, pk, true));
        door_at.push([(da[0] + db[0]) / 2.0, (da[1] + db[1]) / 2.0]);
        Ok(())
    };
    for l in p.inner_links() {
        let (Some(a), Some(b)) = (p.room_index(&l.from), p.room_index(&l.to)) else { continue };
        if l.kind == LinkKind::Bridge {
            warn.push(format!("связь «{}» — «{}»: мост внутри дома — обычная дверь", l.from, l.to));
        }
        match place_door(m, rng, a, b, l.kind, &mut taken, &mut door_at) {
            Ok(()) => joined.push((a, b)),
            Err(why) => warn.push(format!("связь «{}» — «{}» ({}) не поставлена: {why}", l.from, l.to, l.kind.label())),
        }
    }
    // Проходимость: до каждой комнаты должно быть как дойти. Куда дверей не хватило,
    // они добавляются по смежности — от уже достижимых комнат.
    let mut reach = vec![false; n];
    reach[start] = room_of(start).is_some();
    if !reach[start] && let Some(&(i, _)) = placed.first() {
        reach[i] = true;
    }
    loop {
        let mut grew = false;
        for &(a, b) in &joined {
            if reach[a] != reach[b] {
                reach[a] = true;
                reach[b] = true;
                grew = true;
            }
        }
        if grew {
            continue;
        }
        let Some(&(i, ri)) = placed.iter().find(|(i, _)| !reach[*i]) else { break };
        // Сосед среди достижимых с самой длинной общей стеной.
        let near = placed.iter().filter(|(j, rj)| reach[*j] && shared(ri, *rj).is_some()).max_by_key(|(_, rj)| shared(ri, *rj).map_or(0, |s| seg_len(&s))).map(|(j, _)| *j);
        let Some(j) = near else {
            warn.push(format!("комната «{}» отрезана от остальных", p.rooms[i].id));
            reach[i] = true;
            continue;
        };
        match place_door(m, rng, i, j, LinkKind::Door, &mut taken, &mut door_at) {
            Ok(()) => {
                if p.inner_links().next().is_some() {
                    warn.push(format!("комната «{}»: добавлена дверь в «{}», иначе не пройти", p.rooms[i].id, p.rooms[j].id));
                }
                joined.push((i, j));
            }
            Err(why) => {
                warn.push(format!("комната «{}»: не удалось поставить дверь в «{}»: {why}", p.rooms[i].id, p.rooms[j].id));
                reach[i] = true;
            }
        }
    }

    // Входы: связи с улицей; без них — зал (или первая комната) с юга.
    let mut outs: Vec<(usize, Option<LinkKind>)> = p.links.iter().filter(|l| l.touches(OUTSIDE)).filter_map(|l| Some((p.room_index(l.other(OUTSIDE))?, Some(l.kind)))).collect();
    if outs.is_empty() {
        outs.push((start, None));
    }
    let mut sp = Spots::new(m);
    sp.keep_ways(m);
    for d in &door_at {
        sp.aisle(d[0].floor() as i32 - 1, d[1].floor() as i32 - 1, 3, 3);
    }
    let river_side = p.river.side();
    let mut entrance: Option<(i32, [f32; 2], [f32; 2])> = None;
    let mut outer_doors: Vec<(usize, i32)> = Vec::new();
    for (ri, kind) in outs {
        let Some(r) = room_of(ri) else { continue };
        let mut sides = outer_pieces(r, &all);
        if sides.is_empty() {
            warn.push(format!("комната «{}» не у внешней стены: вход через неё невозможен", p.rooms[ri].id));
            continue;
        }
        // Юг — лицо дома; мост просит сторону реки.
        let rank = |side: i32| if kind == Some(LinkKind::Bridge) && river_side == Some(side) { -1 } else { [3, 2, 0, 1][side as usize] };
        sides.sort_by_key(|(s, seg)| (rank(*s), -seg_len(seg)));
        let (side, seg) = sides[0];
        let vertical = side % 2 == 1;
        let line = (vertical, if vertical { seg.0[0] } else { seg.0[1] } as i32);
        let wide = seg_len(&seg) >= 6;
        let (width, pk) = match kind {
            None | Some(LinkKind::DoubleDoor) | Some(LinkKind::Bridge) if wide => (2, PortalKind::DoubleDoor),
            None | Some(LinkKind::DoubleDoor) | Some(LinkKind::Bridge) | Some(LinkKind::Door) => (1, PortalKind::Door),
            Some(LinkKind::Opening) => (if wide { 2 } else { 1 }, PortalKind::Opening),
            Some(LinkKind::Secret) => (1, PortalKind::Secret),
        };
        if kind == Some(LinkKind::Bridge) && river_side != Some(side) {
            warn.push(format!("комната «{}»: для моста нужна река с той же стороны, что вход", p.rooms[ri].id));
        }
        let (no_corners, no_taken) = (Vec::new(), Vec::new());
        let Some((s, e)) = door_spot(seg, width, corners.get(&line).unwrap_or(&no_corners), taken.get(&line).unwrap_or(&no_taken), rng) else {
            warn.push(format!("комната «{}»: на внешней стене нет места для входа", p.rooms[ri].id));
            continue;
        };
        taken.entry(line).or_default().push((s, e));
        let (ga, gb) = along(seg, s, e);
        m.portals.push(portal(ga, gb, pk, wood));
        m.portals.last().into_iter().for_each(|d| sp.keep_door(d));
        outer_doors.push((ri, side));
        // Перед дверью внутри свободно.
        let (dx, dy): (i32, i32) = [(0, -1), (1, 0), (0, 1), (-1, 0)][side as usize];
        let mid = [(ga[0] + gb[0]) / 2.0, (ga[1] + gb[1]) / 2.0];
        let (ix, iy) = ((mid[0] - dx as f32 * 1.5).floor() as i32, (mid[1] - dy as f32 * 1.5).floor() as i32);
        sp.aisle(ix - 1, iy - 1, 3, 3);
        if entrance.is_none() {
            entrance = Some((side, ga, gb));
        }
    }
    // Задняя дверь кухни — во двор, не на фасад; у неё хозяйство.
    let mut back_yard: Option<[f32; 2]> = None;
    if let Some(&(ki, kr)) = placed.iter().find(|(i, _)| p.rooms[*i].role == Role::Kitchen)
        && !outer_doors.iter().any(|(i, _)| *i == ki)
    {
        let mut sides: Vec<(i32, Segment)> = outer_pieces(kr, &all).into_iter().filter(|(s, seg)| *s != 2 && seg_len(seg) >= 3).collect();
        sides.sort_by_key(|(s, seg)| (*s != 0, -seg_len(seg)));
        if let Some(&(side, seg)) = sides.first() {
            let vertical = side % 2 == 1;
            let line = (vertical, if vertical { seg.0[0] } else { seg.0[1] } as i32);
            let (no_corners, no_taken) = (Vec::new(), Vec::new());
            if let Some((s, e)) = door_spot(seg, 1, corners.get(&line).unwrap_or(&no_corners), taken.get(&line).unwrap_or(&no_taken), rng) {
                taken.entry(line).or_default().push((s, e));
                let (ga, gb) = along(seg, s, e);
                m.portals.push(portal(ga, gb, PortalKind::Door, wood));
                m.portals.last().into_iter().for_each(|d| sp.keep_door(d));
                outer_doors.push((ki, side));
                let (dx, dy): (f32, f32) = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][side as usize];
                let mid = [(ga[0] + gb[0]) / 2.0, (ga[1] + gb[1]) / 2.0];
                sp.aisle((mid[0] - dx * 1.5).floor() as i32 - 1, (mid[1] - dy * 1.5).floor() as i32 - 1, 3, 3);
                sp.aisle((mid[0] + dx * 0.5).floor() as i32 - 1, (mid[1] + dy * 0.5).floor() as i32 - 1, 3, 3);
                back_yard = Some([mid[0] + dx * 3.0, mid[1] + dy * 3.0]);
            }
        }
    }
    // Окна на внешних стенах длиной от шести клеток, кроме стены с входом.
    for &(i, _) in &placed {
        let Some(r) = room_of(i) else { continue };
        for (side, seg) in outer_pieces(r, &all) {
            if seg_len(&seg) < 5 || outer_doors.contains(&(i, side)) {
                continue;
            }
            let s = if side % 2 == 1 { seg.0[1] } else { seg.0[0] } as i32;
            let (a, b) = along(seg, s + 2, s + 4);
            m.portals.push(portal(a, b, PortalKind::Window, wood));
        }
    }

    // Мебель: зал с баром или гостиной, остальные по роли; плановые объекты и подписи.
    let hall = placed.iter().find(|(i, _)| p.rooms[*i].role.is_hall()).or_else(|| placed.iter().max_by_key(|(_, r)| r.w * r.h)).map(|(i, _)| *i).unwrap_or(start);
    let tiles = mat(m, "stone_tiles");
    let mut auto_roles = [Role::Kitchen, Role::Storage, Role::Bedroom, Role::Bedroom, Role::Library, Role::Bedroom, Role::Storage].into_iter();
    let mut bar_done = false;
    for &(i, r) in &placed {
        sp.room = Some(r);
        let spec = &p.rooms[i];
        let role = if i == hall {
            if tavern { Role::Hall } else { Role::Living }
        } else if spec.role == Role::Auto {
            auto_roles.next().unwrap_or(Role::Bedroom)
        } else {
            spec.role
        };
        match spec.floor.as_deref().and_then(plan::texture_id) {
            Some(t) => {
                let t = mat(m, t);
                m.paint_rect(Layer::Rooms, (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1), Some(t));
            }
            None if role == Role::Kitchen => {
                m.paint_rect(Layer::Rooms, (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1), Some(tiles));
            }
            None => {}
        }
        if role == Role::Hall && tavern && !bar_done {
            bar_done = true;
            let main = r;
            // Стойка отгораживает угол зала: за ней бочки и полки, перед ней табуреты.
            let scale = ((main.w - 3) as f32 / 7.0).clamp(0.6, 1.0);
            let bar = asset("bar_counter");
            let [left, top, right, low] = bounds(&bar, "bar_counter", 0.0, scale);
            let y = main.y as f32 + 2.2 - top;
            let width = cells_of(right - left);
            // Дверь кухни в задней стене зала — за стойкой: хозяин выходит из кухни
            // прямо к прилавку. Нет такой двери — стойка в левом углу, как раньше.
            let back_door = door_at.iter().filter(|d| (d[1] - main.y as f32).abs() < 0.01 && d[0] > main.x as f32 && d[0] < (main.x + main.w) as f32).map(|d| d[0]).next();
            let x0 = match back_door {
                Some(dx) => (dx - 1.0).clamp(main.x as f32 + 1.0, (main.x + main.w - width - 1).max(main.x + 1) as f32),
                None => main.x as f32 + 1.0,
            };
            let x = x0 + 0.6 - left;
            drop_pick(m, &bar, [x, y], 0.0, scale);
            let bx = x0.floor() as i32;
            sp.block(bx - 1, main.y, width + 2, 4);
            // За стойкой: полки и бочки вдоль стены, кроме места у двери.
            for k in 0..width / 2 {
                let px = x0 + k as f32 * 2.0 + 0.4;
                if back_door.is_some_and(|d| (px - d).abs() < 1.3) {
                    continue;
                }
                let n = if !missing("shelf_full") && k % 2 == 1 { "shelf_full" } else { pick(rng, &["barrel", "barrel", "crate"]) };
                drop(m, n, [px, main.y as f32 + 0.75], 0.0, if n == "shelf_full" { 1.0 } else { FURNITURE });
            }
            for k in 0..(width + 1) / 2 {
                drop(m, "stool", [x0 + 1.2 + k as f32 * 2.0, y + low + 0.5], 0.0, FURNITURE);
            }
            // Главный проход: от входа прямо к стойке — столы встанут по обе стороны.
            // Двери зала и так свободны (у каждой занят квадрат 3×3).
            let bar_front = [x0 + width as f32 / 2.0, y + low + 1.6];
            let mut aisle: Option<i32> = None;
            if let Some((side, ga, gb)) = entrance {
                let (dx, dy): (f32, f32) = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][side as usize];
                let gate = [(ga[0] + gb[0]) / 2.0 - dx * 0.5, (ga[1] + gb[1]) / 2.0 - dy * 0.5];
                walkway(&mut sp, gate, bar_front, main);
                if side % 2 == 0 {
                    aisle = Some(gate[0].floor() as i32);
                }
                // Лестница наверх — в переднем углу у входа, со стороны без стойки.
                let stairs = asset("stairs");
                let [sl, st, sr, su] = bounds(&stairs, "stairs", 0.0, 1.0);
                let (sw, sh) = (cells_of(sr - sl), cells_of(su - st));
                let left_bar = x0 + (width as f32) / 2.0 < main.x as f32 + main.w as f32 / 2.0;
                let sx = if left_bar { main.x + main.w - sw } else { main.x };
                if sh + 5 < main.h {
                    put_pick(m, &mut sp, &stairs, "stairs", sx, main.y + main.h - sh, 0.0, 1.0);
                }
            }
            // Камин с креслами — у боковой стены: задняя за стойкой, в передней вход.
            if !hearth(m, &mut sp, rng, main, &[1, 3]) && !hearth(m, &mut sp, rng, main, &[0, 2]) {
                by_wall(m, &mut sp, rng, main, "fireplace", 1.0, false);
            }
            // Ряды столов — сразу за проходом перед стойкой.
            let mut ty = (bar_front[1].floor() as i32 + 1).max(main.y + 4);
            let (cw, ch) = dining_cell();
            while ty + ch <= main.y + main.h {
                // Столы через клетку прохода; главный проход — в такой промежуток.
                let off = match aisle {
                    Some(ax) => (ax - main.x - 1 - cw).rem_euclid(cw + 1),
                    None => rng.int(0, 1),
                };
                let mut tx = main.x + 1 + off.min(main.w - cw - 1).max(0);
                while tx + cw < main.x + main.w {
                    if rng.chance(0.92) {
                        dining(m, &mut sp, rng, tx, ty);
                    }
                    tx += cw + 1;
                }
                ty += ch + 1;
            }
            // Вдоль стен — скамьи, бочки, полки: большой зал без них пустой.
            dress_walls(m, &mut sp, rng, main);
        } else if role.is_hall() {
            furnish(m, &mut sp, rng, r, Role::Living);
            // Обеденный стол — от середины комнаты к краям, где первым найдётся место.
            let (cw, ch) = dining_cell();
            let (cx, cy) = (r.x + (r.w - cw) / 2, r.y + (r.h - ch) / 2);
            let mut spots: Vec<(i32, i32)> = (r.y..=r.y + r.h - ch).flat_map(|y| (r.x..=r.x + r.w - cw).map(move |x| (x, y))).collect();
            spots.sort_by_key(|&(x, y)| (x - cx).abs() + (y - cy).abs());
            for (x, y) in spots {
                if dining(m, &mut sp, rng, x, y) {
                    break;
                }
            }
        } else {
            furnish(m, &mut sp, rng, r, role);
        }
        if p.mood == Mood::Abandoned {
            furnish(m, &mut sp, rng, r, Role::Ruin);
        }
        wanted(m, &mut sp, rng, r, &spec.objects, &format!("комната «{}»", spec.id), warn);
        label(m, spec, r);
    }

    // Снаружи: река по плану, дорожка от входа к краю карты, мост, двор вокруг.
    let dirt = mat(m, "dirt");
    let (wf, hf) = (w as f32, h as f32);
    let water_paths = river_side.and_then(|side| {
        let (near, far) = match side {
            0 => (0.0, building.y as f32),
            1 => ((building.x + building.w) as f32, wf),
            2 => ((building.y + building.h) as f32, hf),
            _ => (0.0, building.x as f32),
        };
        if far - near < 6.0 {
            warn.push(format!("для реки с {} не хватает места: нужно шесть клеток между домом и краем", ["севера", "востока", "юга", "запада"][side as usize]));
            return None;
        }
        // Вода — до пяти клеток, но с клеткой суши у дома и у края карты.
        let width = (far - near - 3.6).clamp(2.4, 5.0);
        let c = (near + far) / 2.0 + (rng.random() as f32 - 0.5) * (far - near - width - 3.6).max(0.0);
        let line = if side % 2 == 0 { road(rng, [-1.0, c], [wf + 1.0, c], 1.0) } else { road(rng, [c, -1.0], [c, hf + 1.0], 1.0) };
        Some(stream(m, line, width))
    });
    if let Some(s) = &water_paths {
        m.paths.extend(s.paths());
    }
    let mut lane: Option<Path> = None;
    if let Some((side, ga, gb)) = entrance {
        let (dx, dy): (f32, f32) = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][side as usize];
        let mid = [(ga[0] + gb[0]) / 2.0, (ga[1] + gb[1]) / 2.0];
        let from = [mid[0] + dx * 0.3, mid[1] + dy * 0.3];
        // Через реку тропа идёт прямо от двери: мост ровно продолжает её, а не стоит наискосок.
        let jitter = if water_paths.is_some() { 0.0 } else { (rng.random() as f32 - 0.5) * 6.0 };
        let to = match side {
            0 => [mid[0] + jitter, -1.0],
            1 => [wf + 1.0, mid[1] + jitter],
            2 => [mid[0] + jitter, hf + 1.0],
            _ => [-1.0, mid[1] + jitter],
        };
        // Прямая — частыми точками: мост ищется по ближайшей к воде точке линии.
        let straight = |n: usize| (0..=n).map(|k| {
            let t = k as f32 / n as f32;
            [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]
        }).collect::<Vec<_>>();
        let points = if water_paths.is_some() { straight(((to[0] - from[0]).hypot(to[1] - from[1]) as usize).max(2)) } else { road(rng, from, to, 0.7) };
        let path = Path { points, material: dirt, width: 2.0, soft: 0.5, rough: 0.3, along: false };
        if let Some(s) = &water_paths {
            bridge(m, &path, s);
        }
        m.paths.push(path.clone());
        lane = Some(path);
    }
    let avoid: Vec<Path> = m.paths.clone();
    for _ in 0..(w + h) / 2 {
        let q = [rng.random() as f32 * wf, rng.random() as f32 * hf];
        let near = q[0] > building.x as f32 - 1.5 && q[0] < (building.x + bw) as f32 + 1.5 && q[1] > building.y as f32 - 1.5 && q[1] < (building.y + bh) as f32 + 1.5;
        let on_lane = lane.as_ref().is_some_and(|l| l.distance(q) < 2.0);
        let on_water = water_paths.as_ref().is_some_and(|s| s.near(q, 0.8));
        if !near && !on_lane && !on_water {
            let n = match pick(rng, &["bush", "bush", "bush", "tree"]) {
                "tree" => Some(season_tree(rng, season)),
                _ => season_bush(rng, season),
            };
            if let Some(n) = n {
                drop(m, n, q, rng.int(0, 3) as f32 * 90.0, 0.8);
            }
        }
    }
    // Снаружи обойдут: полоса между домом и краем карты узка, и сено поперёк неё не помеха.
    (sp.room, sp.asked) = (None, true);
    // Хозяйство у задней двери: у таверны — конюшенный угол, у дома — дрова.
    for r in &all {
        sp.block(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
    }
    if let Some(c) = back_yard {
        let names: &[&str] = if tavern { &["cart", "hay", "hay", "trough", "firewood_pile", "barrel", "crate"] } else { &["firewood_pile", "barrel", "crate", "planter"] };
        yard(m, &mut sp, rng, names, c, &avoid);
    }
    if !p.objects.is_empty() {
        sp.block(building.x - 1, building.y - 1, bw + 2, bh + 2);
        let c = match entrance {
            Some((side, ga, gb)) => {
                let (dx, dy): (f32, f32) = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][side as usize];
                [(ga[0] + gb[0]) / 2.0 + dx * 3.0, (ga[1] + gb[1]) / 2.0 + dy * 3.0]
            }
            None => [building.x as f32 + bw as f32 / 2.0, (building.y + bh) as f32 + 3.0],
        };
        around(m, &mut sp, rng, &p.objects, c, "двор", &avoid, 1.6, warn);
    }
    if p.mood == Mood::Abandoned {
        abandon(m, rng, &all);
    }
    placed.len()
}

/// Настроение, общее для всех видов: мрачно — темнее и тени гуще.
fn mood(m: &mut Map, p: &Plan) {
    if p.mood == Mood::Gloomy {
        m.shadows.opacity = 0.75;
        m.shadows.dist = 0.9;
        let all: Vec<(usize, f32)> = (0..m.rooms.len()).map(|i| (i, 1.0)).collect();
        m.shade_paint(&all, 0.3);
    }
}

/// Есть ли на карте `size` место постройке по плану: без него сборка стёрла бы карту и оставила
/// голую землю. Спрашивать до неё.
pub fn has_room(p: &Plan, size: [u32; 2]) -> Result<(), String> {
    match p.kind {
        Kind::Ruins => ruins::fits(p, size),
        Kind::Jarl => jarl::fits(size),
        _ => Ok(()),
    }
}

/// Вся карта заново по плану. Ошибка — план не проходит проверку или не для этой
/// карты; что не удалось из задуманного — в предупреждениях отчёта.
/// `material` — пол подземелья из окна генератора; план со своим полом его перекрывает.
/// `palette` — свои ассеты из библиотеки; в деле только когда план просит
/// `assets: library`, иначе всё встроенное.
pub fn build(m: &mut Map, p: &Plan, material: usize, palette: Palette) -> Result<Report, String> {
    build_marked(m, p, material, palette).map(|r| r.0)
}

fn build_marked(m: &mut Map, p: &Plan, material: usize, palette: Palette) -> Result<(Report, wear::Marks), String> {
    p.validate([m.width, m.height])?;
    if let Some(size) = p.size
        && size != [m.width, m.height]
    {
        return Err(format!("план рассчитан на карту {}×{}, а эта {}×{}", size[0], size[1], m.width, m.height));
    }
    let mut warnings = p.unused();
    let _guard = PaletteGuard;
    if p.assets == Assets::Library || p.kind == Kind::Cyber {
        if palette.is_empty() && p.assets == Assets::Library {
            warnings.push("в библиотеке нет своих ассетов: построено встроенными".into());
        } else if !palette.is_empty() {
            palette.seed(&p.seed);
            PALETTE.with(|slot| *slot.borrow_mut() = Some(palette));
        }
    }
    let mut rng = Rng::new(&format!("{}/{:?}", p.seed, p.kind));
    let mut marks = wear::Marks::default();
    clear(m);
    let count = match p.kind {
        // Связи между комнатами задал план — комнаты ставятся под них; иначе подземелье
        // растёт от входа (`dungeon.rs`).
        Kind::Dungeon if p.links.iter().any(|l| !l.touches(OUTSIDE)) => dungeon(m, p, material, &mut rng, &mut warnings),
        Kind::Dungeon | Kind::Cyber => dungeon::dungeon(m, p, &mut rng, &mut warnings),
        Kind::Cave => cave(m, p, &mut rng, &mut warnings),
        Kind::Forest => forest(m, p, &mut rng, &mut marks, &mut warnings),
        Kind::Town => quarter::quarter(m, p, &mut rng, &mut warnings),
        Kind::House | Kind::Tavern => interior(m, p, &mut rng, &mut warnings),
        Kind::Arena => arena::arena(m, p, &mut rng, &mut warnings),
        Kind::Church => church::church(m, p, &mut rng, &mut warnings),
        Kind::Walls => walls::town_wall(m, p, &mut rng, &mut warnings),
        Kind::Jarl => jarl::jarl(m, p, &mut rng, &mut warnings),
        Kind::Ruins => ruins::ruins(m, p, &mut marks, &mut warnings),
        Kind::Wilds | Kind::Camp => wilds::wilds(m, p, &mut marks, &mut warnings),
    };
    wall_up_secrets(m);
    if matches!(p.kind, Kind::House | Kind::Tavern | Kind::Jarl | Kind::Church | Kind::Arena | Kind::Town | Kind::Walls) {
        clear_ways(m);
    }
    wear::wear(m, p, &marks);
    mood(m, p);
    Ok((Report { count, warnings }, marks))
}

/// Последнее слово о проходах — за «Проверкой»: клетками мерить грубее, чем ходит фишка. Что
/// затыкает проход или дверь, уходит; вместо очага, стойки, кровати — мелочь рядом, если дело в ней.
/// Вещи по просьбе остаются.
fn clear_ways(m: &mut Map) {
    const DEAR: [&str; 14] = ["fireplace", "oven", "forge", "anvil", "bar_counter", "bed", "bed_double", "altar", "altar_cloth", "throne", "table", "statue_figure", "well", "fountain"];
    const NEAR: f32 = 2.5;
    let granted = GRANTED.with(|g| g.take());
    // Просьбу держит последняя её вещь: из трёх бочек комнаты две, если надо, уйдут. `out` — уже уходят.
    let kept = |m: &Map, k: usize, out: &[usize]| {
        granted.iter().any(|things| {
            let of = |q: &Prop| things.iter().any(|(asset, at)| *asset == q.asset && *at == q.pos);
            of(&m.props[k]) && !m.props.iter().enumerate().any(|(i, q)| i != k && !out.contains(&i) && of(q))
        })
    };
    let dear = |q: &Prop| DEAR.iter().any(|id| fits(id, &q.asset));
    let groups = |found: Vec<crate::check::Issue>| -> Vec<Vec<usize>> { found.into_iter().map(|i| i.objects).filter(|o| !o.is_empty()).collect() };
    let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut now = groups(dungeon::staging::audit_ways(m));
    // Мелочь — разом по всей карте, по одной вещи на место: в городе таких мест бывает много.
    for _ in 0..4 {
        let mut out: Vec<usize> = Vec::new();
        for things in &now {
            let it = things.iter().copied().filter(|&k| !dear(&m.props[k]) && !kept(m, k, &out)).max();
            out.extend(it.filter(|&k| out.iter().all(|&o| apart(m.props[o].pos, m.props[k].pos) > 2.0 * NEAR)));
        }
        if out.is_empty() {
            break;
        }
        let mut k = 0;
        m.props.retain(|_| {
            k += 1;
            !out.contains(&(k - 1))
        });
        now = groups(dungeon::staging::audit_ways(m));
    }
    if now.is_empty() {
        return;
    }
    // Остальное — по одной вещи с примеркой: сперва соседняя мелочь, потом она сама. Примерка
    // смотрит только рядом, а после круга по всем местам — снова вся карта.
    let edges: Vec<([f64; 2], [f64; 2])> = m.room_edges().into_iter().map(|s| (s.0.map(f64::from), s.1.map(f64::from))).collect();
    // Места — по самим вещам: номера сдвигаются. `left` — где ничто не помогло.
    let mut left: Vec<Vec<[f32; 2]>> = Vec::new();
    loop {
        let spots: Vec<Vec<[f32; 2]>> = now.iter().map(|t| t.iter().map(|&k| m.props[k].pos).collect()).filter(|s| !left.contains(s)).collect();
        let was_props = m.props.len();
        for spot in spots {
            let (x0, y0) = spot.iter().fold((f32::MAX, f32::MAX), |a, q| (a.0.min(q[0]), a.1.min(q[1])));
            let (x1, y1) = spot.iter().fold((f32::MIN, f32::MIN), |a, q| (a.0.max(q[0]), a.1.max(q[1])));
            let (x, y) = (x0.floor() as i32, y0.floor() as i32);
            let r = Room { x, y, w: x1.ceil() as i32 - x, h: y1.ceil() as i32 - y };
            let near = |m: &Map| groups(dungeon::staging::audit_ways_near(m, &edges, r));
            let to = |q: &Prop| spot.iter().map(|&t| apart(t, q.pos)).fold(f32::MAX, f32::min);
            let found = near(m);
            // Проход уже открыла уборка по соседству.
            if !found.iter().flatten().any(|&k| spot.contains(&m.props[k].pos)) {
                continue;
            }
            let was = found.len();
            let mut try_out: Vec<usize> = (0..m.props.len()).filter(|&k| to(&m.props[k]) < NEAR && !dear(&m.props[k]) && !kept(m, k, &[])).collect();
            try_out.sort_by(|&a, &b| to(&m.props[a]).total_cmp(&to(&m.props[b])));
            try_out.truncate(8);
            try_out.extend((0..m.props.len()).rev().filter(|&k| spot.contains(&m.props[k].pos) && dear(&m.props[k]) && !kept(m, k, &[])));
            let better = try_out.into_iter().any(|k| {
                let q = m.props.remove(k);
                if near(m).len() < was {
                    return true;
                }
                m.props.insert(k, q);
                false
            });
            if !better {
                left.push(spot);
            }
        }
        if m.props.len() == was_props {
            break;
        }
        now = groups(dungeon::staging::audit_ways(m));
    }
}

/// Тайный ход прячет стена, а у подземелья её в устье коридора нет: комнаты и коридоры —
/// одна заливка. Где проём тайной двери ничем не закрыт, встаёт стена во весь просвет,
/// от линии сетки до линии, а у круглой комнаты — до самого края: он от сетки чуть отстоит.
/// Готовую стену не дублирует, повторный вызов ничего не меняет.
fn wall_up_secrets(m: &mut Map) {
    if !m.portals.iter().any(|p| p.kind == PortalKind::Secret) {
        return;
    }
    let mut segs = m.room_edges();
    segs.extend(m.walls.iter().filter(|w| !w.low && !w.is_decor()).flat_map(|w| w.segments()));
    let walled = |p: &Portal| {
        [0.1, 0.5, 0.9].iter().all(|t| {
            let q = [p.a[0] + (p.b[0] - p.a[0]) * t, p.a[1] + (p.b[1] - p.a[1]) * t];
            segs.iter().any(|s| map::segment_distance(q, s.0, s.1) < 0.05)
        })
    };
    let bare: Vec<Segment> = m.portals.iter().filter(|p| p.kind == PortalKind::Secret && !walled(p)).map(|p| (p.a, p.b)).collect();
    for (a, b) in bare {
        // Только вдоль проёма: поперёк стена осталась бы не на двери.
        let snap = |p: [f32; 2]| [0, 1].map(|k| if (a[k] - b[k]).abs() > 0.01 { p[k].round() } else { p[k] });
        let (a, b) = (snap(a), snap(b));
        // Конец тянется до стены и чуть заходит в неё: выгрузка спрямляет контур, и стык впритык
        // приоткрылся бы. Стена бывает и на волос раньше сетки. Рядом ничего нет — конец на сетке.
        let reach = |end: [f32; 2], from: [f32; 2]| {
            let l = (end[0] - from[0]).hypot(end[1] - from[1]).max(1e-3);
            let d = [(end[0] - from[0]) / l, (end[1] - from[1]) / l];
            let at = |k: i32| [end[0] + d[0] * k as f32 * 0.01, end[1] + d[1] * k as f32 * 0.01];
            (-5..=30).find(|k| segs.iter().any(|s| map::segment_distance(at(*k), s.0, s.1) < 0.006)).map_or(end, |k| at((k + 3).max(0)))
        };
        m.walls.push(Wall { points: vec![reach(a, b), reach(b, a)], closed: false, bends: Vec::new(), low: false, style: Some(m.wall_style.clone()) });
    }
}

/// Карта из выгрузки OpenStreetMap (`osm.rs`) и докачанных к ней контуров, с
/// подсказкой со снимка, если она есть; своими ассетами, если подбор не пуст.
pub fn import_osm(xml: &str, extra: &[String], cover: Option<&osm::Cover>, opt: osm::Options, palette: Palette) -> Result<(Map, Report), String> {
    let _guard = PaletteGuard;
    if !palette.is_empty() {
        palette.seed("osm");
        PALETTE.with(|slot| *slot.borrow_mut() = Some(palette));
    }
    osm::import_cover(xml, extra, cover, opt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::Options;
    use crate::plan::{Link, RoomSpec};
    use std::collections::VecDeque;

    #[test]
    fn a_flight_of_steps_is_one_passage() {
        // Двенадцать ступеней (узкие — в два ряда) — одна лестница: в выгрузке один переход,
        // в 3D один марш вдоль стенок, а не поперёк.
        for width in [1.0, 2.0] {
            let step = Pick { key: "objects/Stairs_Stone_Slate_A1_F_1x1.webp".into(), size: [width, 1.0], own: true, visible: None, turn: 0.0 };
            for up in [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]] {
                let mut m = Map::new(20, 20);
                flight_down(&mut m, &step, [10.0, 10.0], up, 1.0);
                let joined = crate::map::passages(&m.props, &|_| true);
                assert_eq!(joined.len(), 1, "{width} {up:?}");
                let (p, parts) = &joined[0];
                assert_eq!(parts.len(), m.props.len());
                assert!((p.size[0] - 2.0).abs() < 1e-3 && (p.size[1] - FLIGHT_LEN).abs() < 1e-3, "{:?}", p.size);
                assert!((p.pos[0] - 10.0).hypot(p.pos[1] - 10.0) < 1e-3, "{:?}", p.pos);
                // Рядом, но порознь — вторая лестница.
                flight_down(&mut m, &step, [15.0, 10.0], up, 1.0);
                assert_eq!(crate::map::passages(&m.props, &|_| true).len(), 2);
            }
        }
    }

    #[test]
    fn ready_made_stairs_side_by_side_stay_apart() {
        // Две готовые лестницы вплотную — боком или торцом, и три в ряд — каждая сама по себе:
        // сложенные в один квадрат, они теряли сторону подъёма.
        let stairs = |at: &[[f32; 2]], rot: f32| {
            let p = Pick { key: "objects/Stairs_Stone_A_2x1.webp".into(), size: [2.0, 1.0], own: true, visible: None, turn: 0.0 };
            let mut m = Map::new(20, 20);
            for &pos in at {
                drop_pick(&mut m, &p, pos, rot, 1.0);
            }
            crate::map::passages(&m.props, &|_| true)
        };
        for (at, rot) in [(vec![[5.0, 5.0], [5.0, 6.0]], 0.0), (vec![[5.0, 5.0], [7.0, 5.0]], 0.0), (vec![[5.0, 5.0], [5.0, 6.0], [5.0, 7.0]], 0.0), (vec![[5.0, 5.0], [6.0, 5.0]], 90.0)] {
            let joined = stairs(&at, rot);
            assert_eq!(joined.len(), at.len(), "{at:?}");
            assert!(joined.iter().enumerate().all(|(i, (p, parts))| parts == &[i] && p.pos == at[i] && p.size == [2.0, 1.0]), "{at:?}");
        }
    }

    /// Библиотека как у паков FA: по паре вариантов на слот, часть слотов без замены.
    fn fake_library() -> Palette {
        use crate::library::{Asset, Kind as K};
        let a = |path: &str, kind: K| Asset::new(format!("pack:fa.dungeondraft_pack|textures/x/{path}"), &format!("FA/{path}"), kind);
        let assets = vec![
            a("Furniture/Chair_Wooden_A_1x1.webp", K::Object),
            a("Furniture/Chair_Wooden_B_1x1.webp", K::Object),
            a("Furniture/Table_Long_A_2x1.webp", K::Object),
            a("Furniture/Bed_Single_A_1x2.webp", K::Object),
            a("Furniture/Bed_Double_A_2x2.webp", K::Object),
            a("Nature/Oak_Tree_A_3x3.webp", K::Object),
            a("Nature/Pine_Tree_B_3x3.webp", K::Object),
            a("Terrain/Grass_Green_A.webp", K::Floor),
            a("Terrain/Wood_Planks_A.webp", K::Floor),
            a("Walls/Wall_Timber_A.webp", K::Wall),
            a("Portals/Door_Wooden_A_1x1.webp", K::Door),
        ];
        Palette::from_library(&assets, Box::new(crate::palette::fake_measure))
    }

    #[test]
    fn pack_furniture_keeps_its_drawn_size() {
        let pick = |key: &str, own| Pick { key: key.to_owned(), size: [1.0, 1.0], own, visible: None, turn: 0.0 };
        assert_eq!(natural(&pick("objects/Barrel_Wood_Red_A_1x1.webp", true), 1.35), 1.1);
        assert_eq!(natural(&pick("objects/Barrel_Wood_Red_A_1x1.webp", true), 0.8), 0.8);
        assert_eq!(natural(&pick("objects/Plant_Multicolor3_A_1x1.webp", true), FURNITURE), 1.1);
        assert_eq!(natural(&pick("objects/Torment_Rack_Wood_A_2x3.webp", true), 1.25), 1.1);
        assert_eq!(natural(&pick("objects/Torment_Floor_Grate_Circle_A_6x6.webp", true), 1.25), 1.25, "решётка — во всю яму");
        // Растягиваются деревья и натянутое между домами, растут и встроенные картинки.
        for (key, own) in [("objects/Pine_Green_A_3x3.webp", true), ("objects/Clothes_Line_B_1x2.webp", true), ("builtin:barrel", false), (r"D:\Assets\Tables and Trees\Pine_A_3x3.png", true)] {
            assert_eq!(natural(&pick(key, own), 1.5), 1.5, "{key}");
        }
    }

    #[test]
    fn variant_of_a_slot_does_not_depend_on_other_slots() {
        // Вариант стула — тот же, сколько бы деревьев ни выбрали между выборами:
        // с общим генератором новые деревья по снимку сдвигали все выборы после них.
        let p = fake_library();
        let chairs = |trees_between: usize| {
            p.seed("стабильно");
            (0..6)
                .map(|_| {
                    for _ in 0..trees_between {
                        p.pick("tree");
                    }
                    p.pick("chair").key
                })
                .collect::<Vec<_>>()
        };
        let plain = chairs(0);
        assert_eq!(plain, chairs(7));
        assert!(plain.iter().any(|k| k != &plain[0]), "варианты всё же меняются: {plain:?}");
    }

    #[test]
    fn library_assets_replace_builtin_slots_and_repeat() {
        let mut p = tavern_plan();
        p.assets = Assets::Library;
        let mut m = Map::new(40, 30);
        let r = build(&mut m, &p, 0, fake_library()).unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let count = |word: &str| m.props.iter().filter(|q| q.asset.contains(word)).count();
        assert!(count("Chair_Wooden") > 0 && count("builtin:chair") == 0, "стулья не из библиотеки");
        assert!(count("builtin:barrel") > 0, "у бочки замены нет — встроенная");
        assert!(m.materials.iter().any(|t| matches!(&t.paint, Paint::Texture(k) if k.contains("Wood_Planks"))));
        assert!(matches!(&m.wall_style.paint, Paint::Texture(k) if k.contains("Wall_Timber")));
        assert!(m.portals.iter().any(|q| q.asset.as_deref().is_some_and(|k| k.contains("Door_Wooden"))));
        // Косяки всегда встроенные, окна без замены — тоже.
        assert!(m.portals.iter().filter_map(|q| q.frame.as_deref()).all(|f| f.starts_with("builtin:")));
        assert!(m.portals.iter().filter(|q| q.kind == PortalKind::Window).all(|q| q.asset.as_deref().is_some_and(|k| k.starts_with("builtin:"))));
        // Размер своего объекта — из имени.
        let bed = m.props.iter().find(|q| q.asset.contains("Bed_")).expect("кровать");
        assert_eq!(bed.size, if bed.asset.contains("Double") { [2.0, 2.0] } else { [1.0, 2.0] });
        let mut again = Map::new(40, 30);
        build(&mut again, &p, 0, fake_library()).unwrap();
        assert_eq!(m.to_json(), again.to_json());
        // Лес: деревья чередуются между вариантами.
        let mut f = Plan::random(&opt(Kind::Forest, "лес"), [40, 30]);
        f.assets = Assets::Library;
        let mut fm = Map::new(40, 30);
        build(&mut fm, &f, 0, fake_library()).unwrap();
        assert!(fm.props.iter().any(|q| q.asset.contains("Oak_Tree")) && fm.props.iter().any(|q| q.asset.contains("Pine_Tree")));
        // Просили библиотеку, а она пуста — предупреждение и всё встроенное.
        let mut e = Map::new(40, 30);
        let r = build(&mut e, &p, 0, Palette::builtin()).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("нет своих ассетов")), "{:?}", r.warnings);
        assert!(e.props.iter().all(|q| q.asset.starts_with("builtin:")));
    }

    fn opt(kind: Kind, seed: &str) -> Options {
        Options { kind, seed: seed.into(), ..Default::default() }
    }

    fn random(m: &mut Map, kind: Kind, seed: &str) -> Report {
        let plan = Plan::random(&opt(kind, seed), [m.width, m.height]);
        build(m, &plan, 0, Palette::builtin()).unwrap()
    }

    /// Комнаты, в которые можно попасть из `start` через двери на общих стенах.
    fn reachable(m: &Map, rooms: &[Room], start: usize) -> Vec<bool> {
        let mut seen = vec![false; rooms.len()];
        seen[start] = true;
        let mut queue = VecDeque::from([start]);
        while let Some(i) = queue.pop_front() {
            for j in 0..rooms.len() {
                if seen[j] {
                    continue;
                }
                let Some(seg) = shared(rooms[i], rooms[j]) else { continue };
                let door = m.portals.iter().any(|p| p.kind != PortalKind::Window && map::segment_distance(p.center(), seg.0, seg.1) < 0.01);
                if door {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        seen
    }

    fn tavern_plan() -> Plan {
        let mut p = Plan::new(Kind::Tavern);
        p.seed = "ясень".into();
        p.rooms = vec![
            RoomSpec { size: Size::Named(SizeName::Large), name: "Зал".into(), objects: vec!["камин".into()], ..RoomSpec::new("hall", Role::Hall) },
            RoomSpec::new("kitchen", Role::Kitchen),
            RoomSpec { name: "Подвал".into(), ..RoomSpec::new("cellar", Role::Storage) },
            RoomSpec::new("pantry", Role::Storage),
            RoomSpec::new("room", Role::Bedroom),
        ];
        p.links = vec![
            Link::new("hall", OUTSIDE, LinkKind::DoubleDoor),
            Link::new("hall", "kitchen", LinkKind::Door),
            Link::new("kitchen", "pantry", LinkKind::Door),
            Link::new("hall", "cellar", LinkKind::Door),
            Link::new("cellar", "pantry", LinkKind::Secret),
            Link::new("hall", "room", LinkKind::Door),
        ];
        p
    }

    #[test]
    fn forest_cliff_leaves_paths_and_trees_on_walkable_ground() {
        use crate::relief::{edges, EdgeKind, CLIFF};
        for seed in ["обрыв", "уступ", "кряж"] {
            let mut p = Plan::random(&opt(Kind::Forest, seed), [40, 30]);
            p.hills = Hills::Cliffs;
            let mut m = Map::new(40, 30);
            build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let r = m.relief.as_ref().expect("рельеф");
            assert!(edges(r).iter().any(|e| e.kind == EdgeKind::Cliff), "{seed}: обрыва нет");
            // Тропы и ручей пересекают обрыв по пологому въезду.
            for path in &m.paths {
                for q in path.curve() {
                    if q[0] > 0.5 && q[1] > 0.5 && q[0] < 39.5 && q[1] < 29.5 {
                        assert!(r.steepest(q, 0.25) < CLIFF, "{seed}: дорога по обрыву в {q:?}");
                    }
                }
            }
            for t in m.props.iter().filter(|t| t.asset.contains("tree")) {
                assert!(r.steepest(t.pos, 0.5) < CLIFF, "{seed}: дерево на обрыве в {:?}", t.pos);
            }
            // В Foundry кромка — стена, которую не пройти, а видно поверх.
            let la = crate::export::layout(&m, &[]);
            assert!(!la.cliffs.is_empty());
        }
        let mut p = Plan::random(&opt(Kind::Forest, "ровно"), [40, 30]);
        p.hills = Hills::None;
        let mut m = Map::new(40, 30);
        build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert!(m.relief.is_none());
    }

    #[test]
    fn every_kind_builds_and_repeats() {
        for kind in Kind::ALL {
            for (w, h) in [(40, 30), (24, 24), (12, 10), (80, 20), (60, 60)] {
                for seed in ["а", "б", "в"] {
                    let (mut a, mut b) = (Map::new(w, h), Map::new(w, h));
                    let r = random(&mut a, kind, seed);
                    random(&mut b, kind, seed);
                    assert_eq!(a.to_json(), b.to_json(), "{kind:?} {w}×{h}");
                    if (w, h) == (40, 30) {
                        assert!(r.count > 0 && !a.props.is_empty(), "{kind:?} пуста");
                        assert!(r.warnings.is_empty(), "{kind:?}: {:?}", r.warnings);
                    }
                    for p in &a.props {
                        assert!(p.pos[0].is_finite() && p.pos[1].is_finite());
                    }
                }
            }
        }
    }

    /// Кусок стены — из старых руин посреди местности: их размывает, как и отдельные руины.
    fn by_old(marks: &wear::Marks, s: &map::Segment) -> bool {
        marks.old.is_some_and(|[l, t, r, b]| [s.0, s.1].iter().all(|q| q[0] >= l && q[0] <= r && q[1] >= t && q[1] <= b))
    }

    #[test]
    fn only_ruins_have_walls_over_washed_out_pits() {
        use crate::plan::RuinPlace;
        let hung = |m: &Map, marks: &wear::Marks| {
            let half = m.wall_style.width / 2.0;
            let edges = m.room_edges();
            let walls = m.walls.iter().filter(|w| !w.is_decor()).flat_map(|w| w.segments()).chain(edges).filter(|s| !by_old(marks, s)).map(|s| (s, half));
            m.dents.as_ref().map_or(0, |d| d.undermined(walls).len())
        };
        let (mut washed, mut all) = (0, 0);
        for kind in Kind::ALL {
            for seed in ["а", "б", "в", "г"] {
                for place in RuinPlace::ALL.into_iter().take(if kind == Kind::Ruins { 3 } else { 1 }) {
                    let mut m = Map::new(44, 34);
                    let mut plan = Plan::random(&opt(kind, seed), [44, 34]);
                    plan.options.ruin_place = place;
                    let marks = build_marked(&mut m, &plan, 0, Palette::builtin()).unwrap().1;
                    let n = hung(&m, &marks);
                    if kind == Kind::Ruins {
                        (washed, all) = (washed + (n > 0) as usize, all + 1);
                        assert!(n <= 8, "«{seed}»: подмыта каждая стена, {n}");
                    } else {
                        assert_eq!(n, 0, "{kind:?} «{seed}»: стена дома висит");
                    }
                }
            }
        }
        assert!(washed * 2 >= all, "подмытые стены есть только на {washed} из {all}");
    }

    /// Руины и из камней: ими из библиотеки выложена сама стена.
    fn stone_library() -> Palette {
        use crate::library::{Asset, Kind as K};
        let a = |path: &str, kind: K| Asset::new(format!("pack:fa.dungeondraft_pack|textures/x/{path}"), &format!("FA/{path}"), kind);
        let assets = vec![
            a("Rubble/Rubble_Brick_Stone_A1_1x1.webp", K::Object),
            a("Rubble/Rubble_Brick_Stone_A2_1x1.webp", K::Object),
            a("Rubble/Rubble_Stone_A3_1x1.webp", K::Object),
            a("Walls/Wall_Stone_Blocks_A.webp", K::Wall),
        ];
        Palette::from_library(&assets, Box::new(|k| Some(if k.contains("Brick") { [76, 128] } else { [48, 48] })))
    }

    #[test]
    fn relief_leaves_doors_and_things_level() {
        use crate::plan::{DungeonKind, RuinKind, RuinPlace};
        const FT: f32 = 0.2;
        let (mut hung, mut ruins, mut relief) = ([0; 2], [0; 2], 0);
        let check = |m: &Map, marks: &wear::Marks, what: &str| {
            let Some(d) = &m.dents else { return 0 };
            let at = |p: [f32; 2]| d.lift_at(p).abs();
            // Трава, щебень и куст на склоне — обычное дело, но над подкопом они не висят.
            let loose = |q: &map::Prop| q.ground || map::name_traits(&q.asset).bush;
            // Над водой в русле и пруду — только то, чему там место: оно на воде, а не на дне.
            let afloat = |q: &map::Prop| {
                let wet = q.corners().into_iter().chain([q.pos]).any(|p| d.pool_at(p).is_some());
                wet && (map::bridge_by_name(&q.asset) || ["wild_boat", "wild_reeds", "cattail", "lilypad"].iter().any(|s| fits(s, &q.asset)))
            };
            for q in m.props.iter().filter(|q| loose(q) && !afloat(q)) {
                assert!(d.lift_at(q.pos) >= -crate::dents::FOOTING, "{what}: «{}» висит над ямой у {:?}", q.asset, q.pos);
            }
            for q in m.props.iter().filter(|q| !q.is_canopy() && !loose(q) && !q.with_walls() && !afloat(q)) {
                let most = q.corners().iter().map(|c| at([0, 1].map(|k| q.pos[k] + (c[k] - q.pos[k]) * 0.7))).fold(at(q.pos), f32::max);
                assert!(most <= 0.7 * FT, "{what}: «{}» у {:?} перекошен на {:.1} фута", q.asset, q.pos, most / FT);
            }
            for q in &m.portals {
                let most = [0.0, 0.5, 1.0].map(|t| at([0, 1].map(|k| q.a[k] + (q.b[k] - q.a[k]) * t))).into_iter().fold(0.0, f32::max);
                assert!(most <= 0.4 * FT, "{what}: {:?} у {:?} на {:.1} фута", q.kind, q.a, most / FT);
            }
            for g in &marks.gaps {
                assert!(at(g.0) <= 0.4 * FT, "{what}: проём у {:?} на {:.1} фута", g.0, at(g.0) / FT);
            }
            for q in &m.platforms {
                let (lo, hi) = q.bounds();
                let steps = |k: usize| (0..((hi[k] - lo[k]) * 4.0) as usize).map(move |i| lo[k] + (i as f32 + 0.5) / 4.0);
                let spots = steps(1).flat_map(|y| steps(0).map(move |x| [x, y])).filter(|p| crate::platform::contains(&q.points, *p));
                assert!(spots.into_iter().all(|p| at(p) <= 0.05 * FT), "{what}: яма под помостом у {:?}", q.points[0]);
            }
            for r in m.paths.iter().filter(|r| crate::dents::kind(&m.materials[r.material]).is_none()) {
                let c = r.curve().into_iter().find(|c| at(*c) > 0.4 * FT);
                assert!(c.is_none(), "{what}: рельеф на ручье у {c:?}");
            }
            // Колеи — только на дорогах и под возами лагеря, а не на языках снега и песка.
            let carts = |i, j| marks.dug.as_ref().is_some_and(|d| d.worn.get_u(i, j) > 0);
            if let Some(roads) = &marks.roads {
                let lines: Vec<_> = roads.iter().map(|&k| (m.paths[k].curve(), m.paths[k].width)).collect();
                d.worn.for_each_nonzero(|i, j, _| {
                    let p = [i as f32 + 0.5, j as f32 + 0.5].map(|v| v / crate::dents::PER as f32);
                    assert!(carts(i, j) || lines.iter().any(|(l, w)| l.windows(2).any(|s| map::segment_distance(p, s[0], s[1]) < *w)), "{what}: колея вне дороги у {p:?}");
                });
            }
            let walls: Vec<_> = m.walls_by_dents(&m.room_edges()).into_iter().map(|w| w.0).filter(|w| !by_old(marks, &w.0)).collect();
            d.undermined(walls).len()
        };
        for kind in Kind::ALL {
            for (seed, mood) in [("а", Mood::default()), ("б", Mood::Abandoned)] {
                let size = [44, 34];
                let mut plan = Plan::random(&opt(kind, seed), size);
                plan.mood = mood;
                if kind == Kind::Ruins {
                    for (n, own) in [false, true].into_iter().enumerate() {
                        for (place, form) in RuinPlace::ALL.into_iter().flat_map(|p| RuinKind::ALL.into_iter().map(move |k| (p, k))) {
                            (plan.options.ruin_place, plan.options.ruin) = (place, form);
                            plan.assets = if own { Assets::Library } else { Assets::Builtin };
                            let mut m = Map::new(44, 34);
                            let marks = build_marked(&mut m, &plan, 0, if own { stone_library() } else { Palette::builtin() }).unwrap().1;
                            assert!(!own || m.props.iter().any(|q| q.with_walls()), "стена не из камней");
                            hung[n] += (check(&m, &marks, &format!("{place:?} {form:?} «{seed}»")) > 0) as usize;
                            ruins[n] += 1;
                        }
                    }
                    continue;
                }
                for dungeon in DungeonKind::ALL.into_iter().take(if kind == Kind::Dungeon { 9 } else { 1 }).filter(|k| *k != DungeonKind::Cyber) {
                    plan.options.dungeon = dungeon;
                    let mut m = Map::new(44, 34);
                    let marks = build_marked(&mut m, &plan, 0, Palette::builtin()).unwrap().1;
                    assert_eq!(check(&m, &marks, &format!("{kind:?} {dungeon:?} «{seed}»")), 0);
                    relief += m.dents.is_some() as usize;
                }
            }
        }
        assert!(hung[0] * 2 > ruins[0] && hung[1] * 3 > ruins[1], "подмытых стен мало: {hung:?} из {ruins:?}");
        assert!(relief >= 14, "рельеф только у {relief}");
    }

    #[test]
    fn wear_touches_only_the_ground() {
        let mut touched = 0;
        for kind in Kind::ALL {
            for (seed, mood) in [("а", Mood::default()), ("б", Mood::Abandoned), ("в", Mood::Gloomy)] {
                let mut m = Map::new(40, 30);
                let mut plan = Plan::random(&opt(kind, seed), [40, 30]);
                plan.mood = mood;
                let marks = build_marked(&mut m, &plan, 0, Palette::builtin()).unwrap().1;
                touched += (m.dents.is_some() || m.terrain.iter().chain(&m.room_floor).any(|c| m.seeps(c.material as usize))) as usize;
                // Снова состарить уже чистую: ни одна вещь, стена, дверь и дорога не шелохнулись.
                let seeps: Vec<bool> = (0..m.materials.len()).map(|k| m.seeps(k)).collect();
                m.dents = None;
                m.terrain.retain(|c| !seeps[c.material as usize]);
                m.room_floor.retain(|c| !seeps[c.material as usize]);
                let clean = m.clone();
                wear::wear(&mut m, &plan, &marks);
                let what = format!("{kind:?} «{seed}»");
                assert!(m.rooms == clean.rooms, "{what}: комнаты");
                let bare = |x: &Map| {
                    let mut x = x.clone();
                    (x.dents, x.materials, x.terrain, x.room_floor) = (None, Vec::new(), Vec::new(), Vec::new());
                    x.to_json()
                };
                assert_eq!(bare(&m), bare(&clean), "{what}");
                // Слой лежит на прежних полах: полы те же, и места вместе занимают столько же.
                for (now, was) in [(&m.terrain, &clean.terrain), (&m.room_floor, &clean.room_floor)] {
                    let plain: Vec<u8> = now.iter().map(|c| c.material).filter(|t| !m.seeps(*t as usize)).collect();
                    assert_eq!(plain, was.iter().map(|c| c.material).collect::<Vec<_>>(), "{what}: полы");
                    let sum = |coats: &[map::Coat], k: usize| coats.iter().map(|c| c.mask.at(k) as i32).sum::<i32>();
                    let off = (0..m.rooms.w * m.rooms.h).filter(|&k| sum(was, k) == 255 && (sum(now, k) - 255).abs() > 3).count();
                    assert_eq!(off, 0, "{what}: просвет в полу");
                }
                // На воду, лаву и пустоту в швы ничего не ложится: швов там нет.
                for (coats, inside) in [(&m.terrain, false), (&m.room_floor, true)] {
                    let (seep, plain): (Vec<&map::Coat>, Vec<&map::Coat>) = coats.iter().partition(|c| m.seeps(c.material as usize));
                    let plain: Vec<map::Coat> = plain.into_iter().cloned().collect();
                    for (k, _) in seep.iter().flat_map(|c| (0..m.rooms.w * m.rooms.h).map(|k| (k, c.mask.at(k)))).filter(|(k, v)| *v > 0 && (m.rooms.at(*k) >= 128) == inside) {
                        let under = map::visible_coat(&plain, (k % m.rooms.w) as isize, (k / m.rooms.w) as isize).map(|t| &m.materials[t]);
                        assert!(under.is_some_and(|t| crate::dents::kind(t).is_some()), "{what}: в швах {:?}", under.map(|t| &t.name));
                    }
                }
            }
        }
        assert!(touched > 20, "состарено всего {touched}");
    }

    /// Чужой человек без своей папки и паков: каждый генератор (кроме киберпанка — он
    /// без своего набора спрятан) во всех вариантах берёт только встроенные картинки.
    /// Ключ `set:`, `pack:`, путь к файлу или несуществующий `builtin:` — дыра на карте.
    #[test]
    fn every_generator_uses_only_builtin_pictures() {
        use crate::plan::{CaveKind, District, DungeonKind, Hills, RuinKind, RuinPlace, Season};
        fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
            match v {
                serde_json::Value::String(s) => {
                    let lower = s.to_lowercase();
                    let picture = [".webp", ".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e));
                    if picture || s.starts_with(library::BUILTIN) || s.starts_with(library::SET) || s.starts_with("pack:") || s.starts_with(library::TINT) {
                        out.push(s.clone());
                    }
                }
                serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
                serde_json::Value::Object(o) => o.values().for_each(|x| walk(x, out)),
                _ => {}
            }
        }
        let mut variants: Vec<Options> = Vec::new();
        for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Cyber) {
            let base = Options { kind, ..Default::default() };
            variants.push(base.clone());
            match kind {
                Kind::Cave => variants.extend(CaveKind::ALL.map(|cave| Options { cave, ..base.clone() })),
                Kind::Dungeon => variants.extend(DungeonKind::ALL.map(|dungeon| Options { dungeon, ..base.clone() })),
                Kind::Town => variants.extend(District::ALL.into_iter().flat_map(|district| Season::ALL.map(|season| Options { district, season, ..base.clone() }))),
                Kind::Ruins => variants.extend(RuinPlace::ALL.into_iter().flat_map(|ruin_place| RuinKind::ALL.map(|ruin| Options { ruin_place, ruin, ..base.clone() }))),
                Kind::Forest => variants.extend(Season::ALL.into_iter().flat_map(|season| Hills::ALL.map(|hills| Options { season, hills, ..base.clone() }))),
                _ => variants.extend(Season::ALL.map(|season| Options { season, ..base.clone() })),
            }
        }
        let mut holes: Vec<String> = Vec::new();
        for o in &variants {
            for (seed, size) in [("а", [40, 30]), ("б", [60, 60]), ("в", [24, 24])] {
                let o = Options { seed: seed.into(), ..o.clone() };
                let mut m = Map::new(size[0], size[1]);
                let plan = Plan::random(&o, size);
                build(&mut m, &plan, 0, Palette::builtin()).unwrap();
                let mut keys = Vec::new();
                walk(&serde_json::from_str(&m.to_json()).unwrap(), &mut keys);
                for k in keys {
                    let inner = library::untint(&k).1;
                    if !library::is_builtin_key(inner) {
                        holes.push(format!("{:?}/{:?}/{:?}/{:?}/{:?} {seed}: {k}", o.kind, o.season, o.cave, o.dungeon, o.district));
                    }
                }
            }
        }
        holes.sort();
        holes.dedup();
        assert!(holes.is_empty(), "дыры у чужого ({}):\n{}", holes.len(), holes.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn caves_and_dungeons_have_a_way_out() {
        for seed in ["а", "б", "в", "г"] {
            let (mut c, mut d) = (Map::new(40, 30), Map::new(40, 30));
            random(&mut c, Kind::Cave, seed);
            random(&mut d, Kind::Dungeon, seed);
            assert_eq!(c.portals.iter().filter(|p| p.kind == PortalKind::Opening).count(), 2);
            assert!(d.portals.iter().any(|p| p.kind == PortalKind::DoubleDoor));
            assert!(d.props.iter().any(|p| p.asset.ends_with("stairs")));
        }
    }

    /// Вещь встаёт там, где мимо неё пройдёт фишка: ни перемычку, ни ход целиком она не займёт.
    #[test]
    fn a_thing_leaves_a_way_around() {
        // Два зала 5×5, между ними ход в три клетки.
        let mut sp = Spots::new(&Map::new(16, 9));
        for (i, u) in sp.used.iter_mut().enumerate() {
            let (x, y) = (i % 16, i / 16);
            *u = !((1..6).contains(&x) && (1..8).contains(&y) || (10..15).contains(&x) && (1..8).contains(&y) || (3..6).contains(&y) && (1..15).contains(&x));
        }
        assert!(sp.leaves_way(7, 3, 2, 3), "без просьбы проходы не берегутся");
        sp.clear = Some((0..16 * 9).map(|i| i % 16 == 1).collect());
        assert!(!sp.leaves_way(7, 3, 2, 3), "весь ход");
        assert!(!sp.leaves_way(5, 3, 1, 3), "устье зала");
        assert!(sp.leaves_way(7, 3, 2, 2), "сбоку клетка");
        assert!(sp.leaves_way(7, 4, 1, 1), "посреди хода: обойдут");
        assert!(sp.leaves_way(2, 1, 2, 2), "у стены");
        assert!(!sp.leaves_way(1, 5, 1, 1), "здесь просили пусто");
        // Второй камень заткнул бы оставшуюся щель, наискось — тоже.
        sp.block(7, 3, 2, 2);
        assert!(!sp.leaves_way(7, 5, 1, 1));
        assert!(!sp.leaves_way(9, 5, 1, 1) && !sp.leaves_way(6, 5, 1, 1));
        // Угол зала в одну клетку — не проход.
        assert!(sp.leaves_way(13, 1, 1, 1) && sp.leaves_way(13, 2, 2, 1));
    }

    /// Куда от входа не дойти посуху: фишка в 0,8 клетки идёт по полу пещеры, в лаву не ступая.
    fn astray(m: &Map) -> Vec<String> {
        const STEP: f32 = 0.25;
        let size = [m.width as f32, m.height as f32];
        let lava: Vec<bool> = m.materials.iter().map(|k| matches!(&k.paint, Paint::Texture(t) if t.to_lowercase().contains("lava"))).collect();
        let dry = |q: [f32; 2]| crate::map::floor_at(m, q) >= 128 && matches!(m.floor_under(q), Some((Layer::Rooms, k)) if !lava[k]);
        let (w, h) = ((size[0] / STEP) as i32, (size[1] / STEP) as i32);
        let fits = |x: i32, y: i32| (0..8).map(|k| (k as f32 * 45.0).to_radians().sin_cos()).all(|(s, c)| dry([x as f32 * STEP + c * 0.4, y as f32 * STEP + s * 0.4]));
        let sill = |g: &Portal| [0, 1].map(|k| ((g.a[k] + g.b[k]) / 2.0).clamp(0.5, size[k] - 0.5));
        let mut seen = vec![false; (w * h) as usize];
        let mut todo = vec![sill(&m.portals[0]).map(|v| (v / STEP) as i32)];
        while let Some([x, y]) = todo.pop() {
            if x < 0 || y < 0 || x >= w || y >= h || seen[(y * w + x) as usize] || !fits(x, y) {
                continue;
            }
            seen[(y * w + x) as usize] = true;
            todo.extend([[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]]);
        }
        let near = |q: [f32; 2], d: f32| (0..w * h).any(|k| seen[k as usize] && ((k % w) as f32 * STEP - q[0]).hypot((k / w) as f32 * STEP - q[1]) < d);
        let mut out = Vec::new();
        if !near(sill(&m.portals[1]), 0.6) {
            out.push("посуху не дойти до выхода".to_owned());
        }
        for (what, word) in [("костра", "campfire"), ("клада", "chest")] {
            match m.props.iter().find(|q| q.asset.to_lowercase().contains(word)) {
                Some(q) if !near(q.pos, 2.0) => out.push(format!("посуху не дойти до {what}")),
                Some(_) => {}
                None => out.push(format!("нет {what}")),
            }
        }
        out
    }

    /// Тесные пещеры одного вида: чего в них не хватает и куда не пройти.
    fn tight(kind: CaveKind, seed: &str, size: [u32; 2], n: usize) -> Vec<String> {
        use crate::library::{Asset, Kind as K};
        let own = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = ["Cattail_Brown_A1_1x1", "Underdark_Mushroom_Brown_A1_1x1", "Mushroom_Brown_J3_1x1", "Boulder_Stone_Slate_A2_2x2", "Boulder_Stone_Slate_C1_1x1"];
        let mut bad = Vec::new();
        for i in 0..n {
            let mut p = Plan::random(&opt(Kind::Cave, &format!("{seed}{i}")), size);
            p.options.cave = kind;
            p.assets = Assets::Library;
            let mut m = Map::new(size[0], size[1]);
            build(&mut m, &p, 0, Palette::from_library(&names.map(own), Box::new(crate::palette::fake_measure))).unwrap();
            bad.extend(astray(&m).into_iter().map(|q| format!("«{seed}{i}» {}×{}: {q}", size[0], size[1])));
        }
        bad
    }

    /// Мимо мебели проходят, и у дверей пусто — глазами окна «Проверка».
    fn stuck(m: &Map) -> Vec<String> {
        dungeon::staging::audit_open(m).into_iter().filter(|i| matches!(i.kind, crate::check::Kind::Pass | crate::check::Kind::Door)).map(|i| i.text).collect()
    }

    /// Мебель не затыкает ни комнаты, ни двери — на `n` картах каждого размера.
    fn leaves_a_way(kind: Kind, n: usize, sizes: &[[u32; 2]]) {
        let mut bad = Vec::new();
        for &size in sizes {
            for i in 0..n {
                let mut m = Map::new(size[0], size[1]);
                build(&mut m, &Plan::random(&opt(kind, &format!("мебель{i}")), size), 0, Palette::builtin()).unwrap();
                bad.extend(stuck(&m).into_iter().map(|t| format!("{kind:?} мебель{i} {size:?}: {t}")));
            }
        }
        assert!(bad.is_empty(), "{}: {:#?}", bad.len(), &bad[..bad.len().min(20)]);
    }

    #[test]
    fn furniture_leaves_a_way_in_a_house() {
        leaves_a_way(Kind::House, 24, &[[40, 32], [28, 22]]);
    }

    #[test]
    fn furniture_leaves_a_way_in_a_tavern() {
        leaves_a_way(Kind::Tavern, 20, &[[40, 32], [32, 26]]);
    }

    #[test]
    fn furniture_leaves_a_way_in_a_town() {
        leaves_a_way(Kind::Town, 4, &[[48, 40]]);
    }

    #[test]
    fn furniture_leaves_a_way_at_the_town_wall() {
        leaves_a_way(Kind::Walls, 4, &[[48, 40]]);
    }

    #[test]
    fn furniture_leaves_a_way_in_great_halls() {
        leaves_a_way(Kind::Jarl, 6, &[[40, 32]]);
        leaves_a_way(Kind::Church, 4, &[[40, 32]]);
        leaves_a_way(Kind::Arena, 3, &[[40, 40]]);
    }

    /// Проход дороже бочки, но не того, о чём просили: вещь из плана стоит, даже если мимо неё не
    /// разойтись.
    #[test]
    fn asked_things_stay_whatever_the_way() {
        let names = ["печь", "кровать", "сундук", "стол", "бочка", "книжный шкаф"];
        for i in 0..12 {
            let mut p = Plan::new(Kind::House);
            p.seed = format!("просьба{i}");
            let mut r = plan::RoomSpec::new("спальня", Role::Bedroom);
            r.objects = names.iter().filter(|n| plan::object_id(n).is_some()).map(|n| n.to_string()).collect();
            assert!(r.objects.len() >= 4, "{:?}", r.objects);
            let want = r.objects.clone();
            p.rooms.push(r);
            let mut m = Map::new(24, 20);
            let warn = build(&mut m, &p, 0, Palette::builtin()).unwrap().warnings;
            for n in &want {
                let id = plan::object_id(n).unwrap();
                let told = |w: &String| w.contains("не поместился") && w.contains(&library::label(&key(id)));
                assert!(m.props.iter().any(|q| fits(id, &q.asset)) || warn.iter().any(told), "просьба{i}: «{n}» пропал молча: {warn:?}");
            }
        }
    }

    /// Просьбу держит её собственная вещь, а не всё, что похоже: чужие бочки из прохода уходят.
    #[test]
    fn a_wish_keeps_only_its_own_things() {
        // Ход в полторы клетки между длинными стенами, в нём две бочки.
        let places = [[10.0, 4.8], [15.0, 4.8]];
        let left = |granted: Vec<Vec<usize>>| -> Vec<[f32; 2]> {
            let mut m = Map::new(24, 12);
            for y in [4.0, 5.6] {
                m.walls.push(Wall { points: vec![[1.0, y], [23.0, y]], closed: false, bends: Vec::new(), low: false, style: None });
            }
            places.iter().for_each(|&at| drop(&mut m, "barrel", at, 0.0, 1.0));
            assert_eq!(dungeon::staging::audit_ways(&m).len(), 2, "обе затыкают ход");
            let _guard = PaletteGuard;
            granted.iter().for_each(|g| grant(g.iter().map(|&k| &m.props[k])));
            clear_ways(&mut m);
            m.props.iter().map(|q| q.pos).collect()
        };
        assert!(left(vec![]).is_empty());
        assert_eq!(left(vec![vec![0]]), [places[0]]);
        assert_eq!(left(vec![vec![0], vec![1]]), places);
        assert_eq!(left(vec![vec![0, 1]]).len(), 1, "просьбе хватит и одной");
    }

    /// Одна просьба о бочке не бережёт все бочки города.
    #[test]
    fn a_wish_does_not_plug_the_town() {
        for i in 0..4 {
            let mut p = Plan::random(&opt(Kind::Town, &format!("рев{i}")), [48, 40]);
            p.objects = vec!["бочка".into()];
            let mut m = Map::new(48, 40);
            build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let bad: Vec<String> = dungeon::staging::audit_ways(&m).into_iter().filter(|q| !q.objects.is_empty()).map(|q| q.text).collect();
            assert!(bad.is_empty(), "рев{i}: {bad:#?}");
        }
    }

    /// В спальне ярла есть очаг, как бы ни было тесно.
    #[test]
    fn a_jarl_sleeps_by_the_fire() {
        for i in 0..30 {
            let o = Options { density: [0.5, 0.9, 0.2][i % 3], season: [Season::Summer, Season::Winter, Season::Autumn][i / 2 % 3], ..opt(Kind::Jarl, &format!("рев{i}")) };
            let mut m = Map::new(40, 32);
            build(&mut m, &Plan::random(&o, [40, 32]), 0, Palette::builtin()).unwrap();
            assert!(m.props.iter().any(|q| fits("fireplace", &q.asset)), "рев{i}: очага нет");
        }
    }

    /// В комнате обход ищется по всей комнате и не за её стенами; дверь не отрезается и закутком.
    #[test]
    fn a_room_is_walked_round() {
        let m = Map::new(20, 12);
        let mut sp = Spots::new(&m);
        sp.clear = Some(vec![false; 20 * 12]);
        // Комната 9×3: вещь во всю её ширину делит комнату, рядом с ней — нет.
        sp.room = Some(Room { x: 2, y: 2, w: 9, h: 3 });
        assert!(!sp.leaves_way(6, 2, 1, 3), "за стеной обхода нет");
        assert!(sp.leaves_way(6, 2, 1, 2));
        // Угол в клетку — закуток, а с дверью — уже нет.
        sp.block(3, 2, 1, 1);
        assert!(sp.leaves_way(2, 3, 1, 1), "закуток отрезать можно");
        sp.keep_door(&portal([2.0, 2.0], [2.0, 3.0], PortalKind::Door, true));
        assert!(!sp.leaves_way(2, 3, 1, 1), "а дверь — нельзя");
        sp.asked = true;
        assert!(sp.leaves_way(2, 3, 1, 1), "по просьбе — можно");
        // Клетки у дверей: пройти можно, поставить нельзя — и по просьбе тоже.
        sp.aisle(9, 3, 1, 1);
        assert!(sp.free(9, 3, 1, 1) && !sp.fits(9, 3, 1, 1));
    }

    /// Сундук и камень рядом затыкали ход вдвоём: клад переезжает, а не пропадает.
    #[test]
    fn a_chest_does_not_plug_a_passage() {
        use crate::library::{Asset, Kind as K};
        let own = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = ["Chest_Medium_Wood_Ashen_C1_1x1", "Campfire_Wood_Ashen_Stone_Earthy_Lit_C1_2x2", "Arctic_Stalagmite_Ice_Blue_A9_1x1"];
        for (seed, size, lib) in [("клад228", [24, 20], false), ("клад633", [24, 20], false), ("клад62", [44, 34], true), ("клад339", [50, 24], true), ("клад372", [44, 34], true)] {
            let mut p = Plan::random(&opt(Kind::Cave, seed), size);
            (p.options.cave, p.assets) = if lib { (CaveKind::Ice, Assets::Library) } else { (CaveKind::Stone, Assets::Builtin) };
            let mut m = Map::new(size[0], size[1]);
            let palette = if lib { Palette::from_library(&names.map(own), Box::new(crate::palette::fake_measure)) } else { Palette::builtin() };
            build(&mut m, &p, 0, palette).unwrap();
            assert!(m.props.iter().any(|q| q.asset.to_lowercase().contains("chest")), "{seed}: клада нет");
            let bad: Vec<String> = dungeon::staging::audit_open(&m).into_iter().map(|q| q.text).collect();
            assert!(bad.is_empty(), "{seed}: {bad:#?}");
        }
    }

    /// В тесной пещере лава не отрезает ни выхода, ни стоянки, ни клада.
    #[test]
    fn lava_never_cuts_a_tight_cave() {
        let bad = [tight(CaveKind::Volcanic, "лава", [24, 20], 60), tight(CaveKind::Volcanic, "лава", [30, 22], 40), tight(CaveKind::Volcanic, "лава", [22, 30], 20)].concat();
        assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    }

    /// Рогоз и грибы у воды не занимают последнего места под костёр.
    #[test]
    fn a_tight_wet_cave_still_has_its_camp() {
        let bad = [tight(CaveKind::Swamp, "болото", [24, 20], 50), tight(CaveKind::Swamp, "болото", [30, 22], 20), tight(CaveKind::Fungal, "грибы", [24, 20], 30)].concat();
        assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    }

    /// Камни, грибы и сталагмиты не затыкают ходов ни в одной пещере, и у входа ничего не стоит;
    /// от входа есть дорога до выхода, до костра и до клада, и лава её не перерезает.
    #[test]
    fn nothing_blocks_the_ways_of_a_cave() {
        use crate::library::{Asset, Kind as K};
        let own = |name: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/objects/{name}.webp"), &format!("FA/{name}.webp"), K::Object);
        let names = [
            "Boulder_Stone_Slate_A10_3x3", "Boulder_Stone_Slate_A2_2x2", "Boulder_Stone_Slate_B5_1x2", "Boulder_Stone_Slate_C1_1x1", "Rubble_Pile_Stone_Slate_A1_3x3", "Rubble_Pile_Stone_Slate_A2_2x2",
            "Mushroom_Brown_J3_1x1", "Mushroom_Brown_M8_1x1", "Mushroom_Tan_J6_1x1", "Underdark_Mushroom_Brown_A1_1x1", "Arctic_Stalagmite_Ice_Blue_A9_1x1", "Arctic_Stalagmite_Ice_Blue_A15_1x1",
            "Cattail_Brown_A1_1x1", "Campfire_Tripod_Wood_Ashen_A1_2x2",
        ];
        let mut bad = Vec::new();
        for (i, kind) in CaveKind::ALL.into_iter().cycle().take(72).enumerate() {
            let size = [[36, 28], [28, 36], [44, 34], [24, 20], [50, 24]][i % 5];
            let mut p = Plan::random(&Options { density: [0.3, 0.6, 1.0][i / 6 % 3], ..opt(Kind::Cave, &format!("валун{i}")) }, size);
            p.options.cave = kind;
            p.assets = if i < 36 { Assets::Builtin } else { Assets::Library };
            let mut m = Map::new(size[0], size[1]);
            let palette = if i < 36 { Palette::builtin() } else { Palette::from_library(&names.map(own), Box::new(crate::palette::fake_measure)) };
            build(&mut m, &p, 0, palette).unwrap();
            let mut say = |what: String| bad.push(format!("{kind:?} {i}: {what}"));
            dungeon::staging::audit_open(&m).into_iter().for_each(|q| say(q.text));
            // Полоса у входа, такая же у выхода, костёр и сундук.
            let pt = |x: f32, y: f32| [x as f64, y as f64];
            let sill = |g: &Portal| {
                let q = [0, 1].map(|k| ((g.a[k] + g.b[k]) / 2.0).clamp(0.5, size[k] as f32 - 0.5));
                let ([l, t], [r, b]) = (pt(q[0] - 0.5, q[1] - 0.5), pt(q[0] + 0.5, q[1] + 0.5));
                [l, t, r, b]
            };
            let mut goals = vec![("выхода", sill(&m.portals[1]), 0.0)];
            for (what, word) in [("костра", "campfire"), ("клада", "chest")] {
                let spot = m.props.iter().find(|q| q.asset.to_lowercase().contains(word)).map(|q| [q.pos[0], q.pos[1], q.pos[0], q.pos[1]].map(f64::from));
                match spot {
                    Some(b) => goals.push((what, b, 1.6)),
                    None => say(format!("нет {what}")),
                }
            }
            let list: Vec<_> = goals.iter().map(|g| (g.1, g.2)).collect();
            for k in dungeon::staging::out_of_reach(&m, sill(&m.portals[0]), &list) {
                say(format!("не дойти до {}", goals[k].0));
            }
            astray(&m).into_iter().for_each(&mut say);
            for q in m.props.iter().filter(|q| q.asset.starts_with("builtin:") && crate::library::builtin_size(&q.asset).is_none()) {
                say(format!("нет картинки «{}»", q.asset));
            }
        }
        assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    }

    /// В каждой пещере горит костёр, а клад лежит не на пороге.
    #[test]
    fn caves_have_a_fire_and_no_chest_on_the_doorstep() {
        for i in 0..16 {
            let mut m = Map::new(36, 28);
            random(&mut m, Kind::Cave, &format!("ночлег{i}"));
            let fire = m.props.iter().find(|p| p.asset.ends_with("campfire")).unwrap_or_else(|| panic!("ночлег{i}: нет костра"));
            let door = |q: [f32; 2]| m.portals.iter().map(|g| (g.a[0] - q[0]).hypot(g.a[1] - q[1])).fold(f32::INFINITY, f32::min);
            assert!(door(fire.pos) > 3.0, "ночлег{i}: костёр у входа");
            // Скамья — вдоль огня: сидят к нему лицом, а не боком.
            for b in m.props.iter().filter(|p| p.asset.ends_with(":bench")) {
                let to = [fire.pos[0] - b.pos[0], fire.pos[1] - b.pos[1]];
                let long = b.rot.to_radians().sin_cos();
                assert!((to[0] * long.1 + to[1] * long.0).abs() < to[0].hypot(to[1]) * 0.6, "ночлег{i}: скамья торцом к огню, {:?} {}", b.pos, b.rot);
            }
            for c in m.props.iter().filter(|p| p.asset.ends_with("chest")) {
                assert!(door(c.pos) > 4.0, "ночлег{i}: сундук у входа {:?}", c.pos);
            }
        }
    }

    #[test]
    fn every_cave_kind_builds_and_keeps_its_look() {
        for kind in CaveKind::ALL {
            let mut p = Plan::random(&opt(Kind::Cave, "кв"), [40, 30]);
            p.options.cave = kind;
            let mut m = Map::new(40, 30);
            let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
            assert!(r.count > 0, "{kind:?}");
            assert_eq!(m.portals.iter().filter(|q| q.kind == PortalKind::Opening).count(), 2, "{kind:?}");
            // Во встроенных грибов и рогоза нет — их и не ставит.
            assert!(m.props.iter().all(|q| crate::library::builtin_size(&q.asset).is_some()), "{kind:?}");
            let has = |name: &str| m.room_floor.iter().chain(&m.terrain).any(|c| matches!(&m.materials[c.material as usize].paint, Paint::Texture(k) if k.ends_with(&format!(":{name}"))));
            match kind {
                CaveKind::Ice => assert!(has("ice") && has("snow")),
                CaveKind::Sand => assert!(has("sand") && !has("water_shallow")),
                CaveKind::Swamp => assert!(has("swamp") && has("mud")),
                CaveKind::Volcanic => assert!(has("lava") && has("ash")),
                _ => {}
            }
        }
        let json = Plan::random(&opt(Kind::Cave, "x"), [30, 20]).to_json();
        assert!(!json.replace(' ', "").contains("\"cave\":"), "каменная по умолчанию не пишется");
        let mut p = Plan::random(&opt(Kind::Cave, "x"), [30, 20]);
        p.options.cave = CaveKind::Ice;
        let json = p.to_json();
        assert!(json.replace(' ', "").contains("\"cave\":\"ice\""), "{json}");
        assert_eq!(Plan::from_json(&json.replace("\"ice\"", "\"ледяная\"")).unwrap().options.cave, CaveKind::Ice);
    }

    #[test]
    fn yards_and_streets_follow_the_season() {
        for kind in [Kind::House, Kind::Tavern, Kind::Town] {
            let mut p = Plan::random(&opt(kind, "двор"), [40, 30]);
            p.options.season = Season::Winter;
            let mut m = Map::new(40, 30);
            build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let has = |name: &str| m.terrain.iter().any(|c| matches!(&m.materials[c.material as usize].paint, Paint::Texture(k) if k.ends_with(&format!(":{name}"))));
            assert!(has("snow"), "{kind:?}: снега нет");
            assert!(!has("grass_green"), "{kind:?}: зелёная трава зимой");
            // Встроенные деревья зимой подкрашены холодным; кусты, как в лесу, вечнозелёные.
            let plants: Vec<_> = m.props.iter().filter(|q| q.asset.ends_with("tree")).collect();
            assert!(plants.iter().all(|q| q.tint == Some([120, 165, 185])), "{kind:?}");
        }
    }

    #[test]
    fn builtin_forest_follows_the_season() {
        let mut p = Plan::random(&opt(Kind::Forest, "зима"), [40, 30]);
        p.options.season = Season::Winter;
        let mut m = Map::new(40, 30);
        build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert!(m.materials.iter().any(|t| matches!(&t.paint, Paint::Texture(k) if k.ends_with("snow"))));
        let trees: Vec<_> = m.props.iter().filter(|q| q.asset == "builtin:tree").collect();
        assert!(!trees.is_empty() && trees.iter().all(|q| q.tint.is_some() && q.is_canopy()));
        // Лето — как было: без подкраски.
        let mut m = Map::new(40, 30);
        build(&mut m, &Plan::random(&opt(Kind::Forest, "лето"), [40, 30]), 0, Palette::builtin()).unwrap();
        assert!(m.props.iter().all(|q| q.tint.is_none()));
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"season\":\"winter\""));
        assert_eq!(Plan::from_json(&json.replace("winter", "зима")).unwrap().options.season, Season::Winter);
    }

    #[test]
    fn pack_trees_from_the_generator_are_canopies() {
        use crate::library::{Asset, Kind as K};
        let assets = vec![Asset::new("pack:fa.dungeondraft_pack|textures/x/Trees/Tree_Oak_A_6x6.webp".into(), "FA/Trees/Tree_Oak_A_6x6.webp", K::Object)];
        let mut p = Plan::random(&opt(Kind::Forest, "кроны"), [40, 30]);
        p.assets = Assets::Library;
        let mut m = Map::new(40, 30);
        build(&mut m, &p, 0, Palette::from_library(&assets, Box::new(|_| None))).unwrap();
        let trees: Vec<_> = m.props.iter().filter(|q| q.asset.contains("Tree_Oak")).collect();
        assert!(!trees.is_empty() && trees.iter().all(|q| q.is_canopy()));
    }

    #[test]
    fn forest_keeps_camp_off_the_road_and_trees_on_top() {
        let mut m = Map::new(40, 30);
        random(&mut m, Kind::Forest, "лагерь");
        let camp = m.props.iter().find(|p| p.asset.ends_with("campfire")).unwrap();
        assert!(m.paths[2].distance(camp.pos) > 2.0);
        let first_tree = m.props.iter().position(|p| p.asset.ends_with("tree")).unwrap();
        assert!(m.props[first_tree..].iter().all(|p| p.asset.ends_with("tree")));
        // Без реки — ни моста, ни берега.
        let mut p = Plan::random(&opt(Kind::Forest, "сухо"), [40, 30]);
        p.river = River::None;
        let mut dry = Map::new(40, 30);
        build(&mut dry, &p, 0, Palette::builtin()).unwrap();
        assert_eq!(dry.paths.len(), 2);
        assert!(!dry.props.iter().any(|p| p.asset.ends_with("bridge")));
    }

    #[test]
    fn forest_bridge_lies_along_the_road_across_the_stream() {
        for seed in ["мост1", "мост2", "мост3", "мост4", "мост5", "мост6", "мост7", "мост8"] {
            let mut p = Plan::random(&opt(Kind::Forest, seed), [40, 30]);
            p.river = if seed.ends_with(['1', '3', '5', '7']) { River::East } else { River::West };
            let mut m = Map::new(40, 30);
            build(&mut m, &p, 0, Palette::builtin()).unwrap();
            let br = m.props.iter().find(|q| q.asset.ends_with("bridge")).unwrap_or_else(|| panic!("{seed}: нет моста"));
            let (water, trail) = (&m.paths[1], &m.paths[3]);
            let (at, along) = crossing(trail, water).unwrap();
            // Мост по дороге и на ней.
            let off = |a: f32, b: f32| {
                let d = (a - b).rem_euclid(180.0);
                d.min(180.0 - d)
            };
            assert!(off(br.rot, along) < 3.0, "{seed}: мост {} дорога {along}", br.rot);
            assert!(trail.distance(br.pos) < 0.3, "{seed}: мост мимо дороги");
            // Дорога через воду — поперёк течения, перекос не больше 20°.
            let line = water.curve();
            let i = (0..line.len()).min_by(|&a, &b| ((line[a][0] - at[0]).hypot(line[a][1] - at[1])).total_cmp(&(line[b][0] - at[0]).hypot(line[b][1] - at[1]))).unwrap();
            let (p0, p1) = (line[i.saturating_sub(2)], line[(i + 2).min(line.len() - 1)]);
            let flow = (p1[1] - p0[1]).atan2(p1[0] - p0[0]).to_degrees();
            assert!((off(along, flow) - 90.0).abs() < 22.0, "{seed}: дорога к течению под {}", off(along, flow));
        }
    }

    #[test]
    fn furniture_touches_the_wall() {
        let mut m = Map::new(30, 24);
        random(&mut m, Kind::House, "мебель");
        let segs: Vec<Segment> = m.room_edges().into_iter().chain(m.walls.iter().flat_map(|w| w.chords().collect::<Vec<_>>())).collect();
        let bed = m.props.iter().find(|p| p.asset.contains("bed")).expect("кровать");
        let slot = bed.asset.trim_start_matches(library::BUILTIN);
        let [l, t, r, u] = bounds(&Palette::builtin_pick(slot), slot, bed.rot, bed.scale);
        let near = [[bed.pos[0] + l, bed.pos[1]], [bed.pos[0] + r, bed.pos[1]], [bed.pos[0], bed.pos[1] + t], [bed.pos[0], bed.pos[1] + u]];
        let gap = near.iter().flat_map(|p| segs.iter().map(move |s| map::segment_distance(*p, s.0, s.1))).fold(f32::MAX, f32::min);
        assert!(gap < 0.35, "{gap}");
    }

    #[test]
    fn planned_tavern_has_its_rooms_links_and_secret_passage() {
        let p = tavern_plan();
        let mut m = Map::new(40, 30);
        let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert_eq!(r.count, 5, "{:?}", r.warnings);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        // Комнаты восстанавливаются по перегородкам: тайный ход — между подвалом и кладовой.
        let secret = m.portals.iter().filter(|q| q.kind == PortalKind::Secret).count();
        assert_eq!(secret, 1);
        assert!(m.portals.iter().any(|q| q.kind == PortalKind::DoubleDoor), "нет парадного входа");
        assert!(m.labels.iter().any(|l| l.text == "Подвал") && m.labels.iter().any(|l| l.text == "Зал"));
        assert!(m.props.iter().filter(|q| q.asset.ends_with("fireplace")).count() >= 1);
        assert!(m.props.iter().any(|q| q.asset.ends_with("bar_counter")));
        // Крыша над каждым корпусом и вся дома целиком под крышами.
        assert!(!m.roofs.is_empty());
        let covered = |x: f32, y: f32| m.roofs.iter().any(|r| x >= r.a[0] && x <= r.b[0] && y >= r.a[1] && y <= r.b[1]);
        for l in &m.labels {
            assert!(covered(l.pos[0], l.pos[1]), "«{}» без крыши", l.text);
        }
        // Тот же план — та же карта; другое зерно — другая.
        let mut again = Map::new(40, 30);
        build(&mut again, &p, 0, Palette::builtin()).unwrap();
        assert_eq!(m.to_json(), again.to_json());
        let mut other = Map::new(40, 30);
        build(&mut other, &Plan { seed: "дуб".into(), ..p.clone() }, 0, Palette::builtin()).unwrap();
        assert_ne!(m.to_json(), other.to_json());
    }

    #[test]
    fn planned_rooms_are_all_reachable() {
        for (seed, links) in [("а", true), ("б", true), ("в", false), ("г", false)] {
            let mut p = tavern_plan();
            p.seed = seed.into();
            if !links {
                p.links.clear();
            }
            let mut m = Map::new(40, 30);
            let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
            assert_eq!(r.count, 5, "{seed}: {:?}", r.warnings);
            let building = footprint(&m);
            // Комнаты — по перегородкам и внешним стенам: восстановим их из стен.
            let rooms = rooms_from_walls(&m, building);
            assert_eq!(rooms.len(), 5, "{seed}: {rooms:?}");
            let hall = rooms.iter().position(|r| m.labels.iter().any(|l| l.text == "Зал" && l.pos[0] > r.x as f32 && l.pos[0] < (r.x + r.w) as f32 && l.pos[1] > r.y as f32 && l.pos[1] < (r.y + r.h) as f32)).unwrap();
            let seen = reachable(&m, &rooms, hall);
            assert!(seen.iter().all(|&s| s), "{seed}: недостижимы {seen:?}");
            // Вход — на внешней стене дома: по одну сторону дом, по другую двор.
            assert!(m.portals.iter().any(|q| matches!(q.kind, PortalKind::Door | PortalKind::DoubleDoor) && on_outer_wall(&m, q)), "{seed}: нет входа снаружи");
        }
    }

    /// Клетка — в доме (маска комнат).
    fn in_house(m: &Map, x: i32, y: i32) -> bool {
        let r = mask::RES as isize;
        m.rooms.get(x as isize * r + r / 2, y as isize * r + r / 2) > 127
    }

    /// Рамка дома по маске комнат.
    fn footprint(m: &Map) -> Room {
        let cells: Vec<(i32, i32)> = (0..m.height as i32).flat_map(|y| (0..m.width as i32).map(move |x| (x, y))).filter(|&(x, y)| in_house(m, x, y)).collect();
        let (x0, y0) = (cells.iter().map(|c| c.0).min().unwrap(), cells.iter().map(|c| c.1).min().unwrap());
        let (x1, y1) = (cells.iter().map(|c| c.0).max().unwrap(), cells.iter().map(|c| c.1).max().unwrap());
        Room { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 }
    }

    /// Проём на стене между домом и двором: по одну сторону дом, по другую нет.
    fn on_outer_wall(m: &Map, q: &Portal) -> bool {
        let vertical = (q.a[0] - q.b[0]).abs() < 0.01;
        // Середина первой клетки проёма.
        let (x, y) = if vertical { (q.a[0].round() as i32, q.a[1].min(q.b[1]).floor() as i32) } else { (q.a[0].min(q.b[0]).floor() as i32, q.a[1].round() as i32) };
        if vertical { in_house(m, x - 1, y) != in_house(m, x, y) } else { in_house(m, x, y - 1) != in_house(m, x, y) }
    }

    /// Комнаты дома по перегородкам: клетки, разделённые стенами, — разные комнаты.
    fn rooms_from_walls(m: &Map, b: Room) -> Vec<Room> {
        let blocked = |x: i32, y: i32, nx: i32, ny: i32| -> bool {
            let (a, c) = if nx != x { let xx = x.max(nx) as f32; ([xx, y as f32], [xx, y as f32 + 1.0]) } else { let yy = y.max(ny) as f32; ([x as f32, yy], [x as f32 + 1.0, yy]) };
            let mid = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
            m.walls.iter().any(|w| w.distance(mid) < 0.01)
        };
        let mut owner = vec![usize::MAX; (b.w * b.h) as usize];
        let mut rooms = Vec::new();
        for s in 0..owner.len() {
            if owner[s] != usize::MAX || !in_house(m, b.x + s as i32 % b.w, b.y + s as i32 / b.w) {
                continue;
            }
            let id = rooms.len();
            let mut stack = vec![s];
            owner[s] = id;
            let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            while let Some(i) = stack.pop() {
                let (x, y) = (b.x + i as i32 % b.w, b.y + i as i32 / b.w);
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < b.x || ny < b.y || nx >= b.x + b.w || ny >= b.y + b.h || !in_house(m, nx, ny) || blocked(x, y, nx, ny) {
                        continue;
                    }
                    let n = ((ny - b.y) * b.w + nx - b.x) as usize;
                    if owner[n] == usize::MAX {
                        owner[n] = id;
                        stack.push(n);
                    }
                }
            }
            rooms.push(Room { x: lo.0, y: lo.1, w: hi.0 - lo.0 + 1, h: hi.1 - lo.1 + 1 });
        }
        rooms
    }

    #[test]
    fn planned_dungeon_follows_roles_and_links() {
        let mut p = Plan::new(Kind::Dungeon);
        p.seed = "культ".into();
        p.rooms = vec![
            RoomSpec::new("gate", Role::Entrance),
            RoomSpec { size: Size::Named(SizeName::Large), name: "Храм".into(), ..RoomSpec::new("temple", Role::Shrine) },
            RoomSpec::new("vault", Role::Treasure),
            RoomSpec { size: Size::Cells([4, 4]), ..RoomSpec::new("stairs", Role::Exit) },
        ];
        p.links = vec![
            Link::new("gate", OUTSIDE, LinkKind::DoubleDoor),
            Link::new("gate", "temple", LinkKind::Door),
            Link::new("temple", "vault", LinkKind::Secret),
            Link::new("temple", "stairs", LinkKind::Opening),
        ];
        let mut m = Map::new(40, 30);
        let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert_eq!(r.count, 4, "{:?}", r.warnings);
        assert!(m.portals.iter().any(|q| q.kind == PortalKind::Secret), "{:?}", m.portals);
        assert!(m.props.iter().any(|q| q.asset.ends_with("altar")) && m.props.iter().any(|q| q.asset.ends_with("stairs")));
        assert!(m.labels.iter().any(|l| l.text == "Храм"));
        // Ровно одна лестница: выход задан планом, дальняя комната её не дублирует.
        assert_eq!(m.props.iter().filter(|q| q.asset.ends_with("stairs")).count(), 1);
    }

    #[test]
    fn river_and_mood_change_the_yard() {
        let mut p = Plan::random(&opt(Kind::House, "река"), [36, 30]);
        p.river = River::South;
        p.links = vec![Link::new("hall", OUTSIDE, LinkKind::Bridge)];
        p.objects = vec!["колодец".into(), "телега".into()];
        p.mood = Mood::Gloomy;
        let mut m = Map::new(36, 30);
        let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!(m.props.iter().any(|q| q.asset.ends_with("bridge")), "нет моста");
        // Река не уже четырёх клеток, мост длиннее берега с галькой и лежит поперёк.
        let bank = m.paths.iter().map(|q| q.width).fold(0.0, f32::max);
        assert!(bank >= 4.0 + 1.6, "река узкая: берег {bank}");
        let br = m.props.iter().find(|q| q.asset.ends_with("bridge")).unwrap();
        assert!(br.size[0] * br.scale * 0.85 >= bank, "мост короче реки: {br:?}");
        assert!((br.rot.rem_euclid(180.0) - 90.0).abs() < 15.0, "мост не поперёк: {}", br.rot);
        assert!(m.props.iter().any(|q| q.asset.ends_with("well")) && m.props.iter().any(|q| q.asset.ends_with("cart")));
        assert!(m.shade.is_some() && m.shadows.opacity > 0.7);
        // Объекты не в доме.
        for q in m.props.iter().filter(|q| q.asset.ends_with("well") || q.asset.ends_with("cart")) {
            assert!(!in_house(&m, q.pos[0].floor() as i32, q.pos[1].floor() as i32), "{q:?}");
        }
    }

    #[test]
    fn unused_fields_warn_and_bad_plan_fails() {
        let mut p = Plan::random(&opt(Kind::Cave, "x"), [30, 20]);
        p.rooms.push(RoomSpec::new("a", Role::Auto));
        let mut m = Map::new(30, 20);
        let r = build(&mut m, &p, 0, Palette::builtin()).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("комнаты не используются")), "{:?}", r.warnings);
        p.options.host = plan::Host::Bandits;
        assert!(p.unused().iter().any(|w| w.contains("options.host")), "{:?}", p.unused());
        p.size = Some([10, 10]);
        assert!(build(&mut m, &p, 0, Palette::builtin()).unwrap_err().contains("рассчитан на карту"));
        let mut bad = Plan::new(Kind::House);
        bad.rooms = vec![RoomSpec::new("a", Role::Auto)];
        bad.links = vec![Link::new("a", "b", LinkKind::Door)];
        assert!(build(&mut m, &bad, 0, Palette::builtin()).unwrap_err().contains("«b» нет"));
    }

    #[test]
    fn example_plans_build_clean() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("plans");
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        assert!(files.len() >= 3, "мало примеров в {}", dir.display());
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            let p = Plan::from_json(&text).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let [w, h] = p.map_size([40, 30]);
            p.validate([w, h]).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let mut m = Map::new(w, h);
            let material = dungeon_look(&mut m);
            let r = build(&mut m, &p, material, Palette::builtin()).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            assert!(r.warnings.is_empty(), "{}: {:?}", f.display(), r.warnings);
            assert!(r.count > 0 && !m.props.is_empty(), "{}", f.display());
            // Карта из плана сохраняется и открывается.
            let again = Map::from_json(&m.to_json()).unwrap();
            assert_eq!(again, m);
        }
    }
}
