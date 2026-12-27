//! Библиотека ассетов: картинки из папки пользователя и из паков Dungeondraft.
//!
//! Ассет называется ключом: для файла это путь к нему, для картинки из пака —
//! `pack:<файл пака>|<путь внутри>`. Ключ и пишется в карту.
//!
//! Картинки грузятся в фоновых потоках: окно не ждёт, пока прочитается и разожмётся
//! webp из пака в четыре гигабайта. Пока картинки нет, на её месте заглушка.

use crate::pck;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, RwLock};

pub const IMAGE_EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// Пикселей на клетку у ассетов Dungeondraft (и Forgotten Adventures).
pub const PX_PER_CELL: f32 = 256.0;
/// С мип-уровнями: отдалённая карта сжимает картинку в разы, и без них
/// мелкий рисунок рябит.
const TEX_OPTIONS: TextureOptions = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR_REPEAT };
const MAX_FILES: usize = 20000;
const THUMB_SIDE: u32 = 128;
const FULL_SIDE: u32 = 2048;

/// Размеры, в которых картинка раскрывается: миниатюра и полная.
pub const THUMB: u8 = 0;
pub const FULL: u8 = 2;

fn side_of(level: u8) -> u32 {
    if level == THUMB { THUMB_SIDE } else { FULL_SIDE }
}
/// Ключ встроенной текстуры: `builtin:<имя>` (см. [`BUILTIN_TEXTURES`]).
pub const BUILTIN: &str = "builtin:";

/// Текстуры, зашитые в программу: новая карта начинается с них, и карта с ними
/// открывается на любом компьютере. Имя, подпись, нужно ли разнообразие, байты.
pub const BUILTIN_TEXTURES: [(&str, &str, bool, &[u8]); 27] = [
    ("flagstones", "Плиты", false, include_bytes!("../assets/builtin/flagstones.webp")),
    ("wood_planks", "Доски", false, include_bytes!("../assets/builtin/wood_planks.webp")),
    ("dirt", "Земля", true, include_bytes!("../assets/builtin/dirt.webp")),
    ("grass_green", "Трава", true, include_bytes!("../assets/builtin/grass_green.webp")),
    ("stone_tiles", "Плитка", false, include_bytes!("../assets/builtin/stone_tiles.webp")),
    ("grass_dry", "Сухая трава", true, include_bytes!("../assets/builtin/grass_dry.webp")),
    ("grass_frost", "Иней", true, include_bytes!("../assets/builtin/grass_frost.webp")),
    ("snow", "Снег", true, include_bytes!("../assets/builtin/snow.webp")),
    ("water_shallow", "Мелководье", true, include_bytes!("../assets/builtin/water_shallow.webp")),
    ("water_deep", "Глубина", true, include_bytes!("../assets/builtin/water_deep.webp")),
    ("cave_floor", "Пол пещеры", true, include_bytes!("../assets/builtin/cave_floor.webp")),
    ("gravel", "Гравий", true, include_bytes!("../assets/builtin/gravel.webp")),
    ("ice", "Лёд", true, include_bytes!("../assets/builtin/ice.webp")),
    ("sand", "Песок", true, include_bytes!("../assets/builtin/sand.webp")),
    ("mud", "Грязь", true, include_bytes!("../assets/builtin/mud.webp")),
    ("swamp", "Болото", true, include_bytes!("../assets/builtin/swamp.webp")),
    ("forest_floor", "Лесная подстилка", true, include_bytes!("../assets/builtin/forest_floor.webp")),
    ("moss", "Мох", true, include_bytes!("../assets/builtin/moss.webp")),
    ("rocky_ground", "Каменистая земля", true, include_bytes!("../assets/builtin/rocky_ground.webp")),
    ("ash", "Пепел", true, include_bytes!("../assets/builtin/ash.webp")),
    ("lava", "Лава", false, include_bytes!("../assets/builtin/lava.webp")),
    ("dungeon_flagstones", "Плиты подземелья", false, include_bytes!("../assets/builtin/dungeon_flagstones.webp")),
    ("dungeon_flagstones_moss", "Плиты со мхом", false, include_bytes!("../assets/builtin/dungeon_flagstones_moss.webp")),
    ("cobblestone", "Брусчатка", false, include_bytes!("../assets/builtin/cobblestone.webp")),
    ("brick_floor", "Кирпич", false, include_bytes!("../assets/builtin/brick_floor.webp")),
    ("sandstone", "Песчаник", false, include_bytes!("../assets/builtin/sandstone.webp")),
    ("marble", "Мрамор", false, include_bytes!("../assets/builtin/marble.webp")),
];

/// Объекты, зашитые в программу: имя, подпись, размер в клетках, байты. Картинка —
/// 256 точек на клетку с прозрачным полем и тенью (`tools/cutout.py`).
pub const BUILTIN_OBJECTS: [(&str, &str, [f32; 2], &[u8]); 55] = [
    ("chair", "Стул", [1.0, 1.0], include_bytes!("../assets/builtin/objects/chair.webp")),
    ("stool", "Табурет", [1.0, 1.0], include_bytes!("../assets/builtin/objects/stool.webp")),
    ("table", "Стол", [2.0, 1.0], include_bytes!("../assets/builtin/objects/table.webp")),
    ("table_round", "Круглый стол", [2.0, 2.0], include_bytes!("../assets/builtin/objects/table_round.webp")),
    ("desk", "Письменный стол", [2.0, 1.0], include_bytes!("../assets/builtin/objects/desk.webp")),
    ("sofa", "Диван", [2.0, 1.0], include_bytes!("../assets/builtin/objects/sofa.webp")),
    ("armchair", "Кресло", [1.0, 1.0], include_bytes!("../assets/builtin/objects/armchair.webp")),
    ("bench", "Скамья", [2.0, 1.0], include_bytes!("../assets/builtin/objects/bench.webp")),
    ("bed", "Кровать", [1.0, 2.0], include_bytes!("../assets/builtin/objects/bed.webp")),
    ("bed_double", "Двуспальная кровать", [2.0, 2.0], include_bytes!("../assets/builtin/objects/bed_double.webp")),
    ("wardrobe", "Шкаф", [2.0, 1.0], include_bytes!("../assets/builtin/objects/wardrobe.webp")),
    ("bookshelf", "Книжный шкаф", [3.0, 1.0], include_bytes!("../assets/builtin/objects/bookshelf.webp")),
    ("chest", "Сундук", [1.0, 1.0], include_bytes!("../assets/builtin/objects/chest.webp")),
    ("chest_open", "Открытый сундук", [1.0, 1.0], include_bytes!("../assets/builtin/objects/chest_open.webp")),
    ("chest_empty", "Пустой сундук", [1.0, 1.0], include_bytes!("../assets/builtin/objects/chest_empty.webp")),
    ("barrel", "Бочка", [1.0, 1.0], include_bytes!("../assets/builtin/objects/barrel.webp")),
    ("crate", "Ящик", [1.0, 1.0], include_bytes!("../assets/builtin/objects/crate.webp")),
    ("sacks", "Мешки", [1.0, 1.0], include_bytes!("../assets/builtin/objects/sacks.webp")),
    ("rug", "Ковёр", [3.0, 2.0], include_bytes!("../assets/builtin/objects/rug.webp")),
    ("rug_round", "Круглый ковёр", [2.0, 2.0], include_bytes!("../assets/builtin/objects/rug_round.webp")),
    ("fireplace", "Камин", [3.0, 3.0], include_bytes!("../assets/builtin/objects/fireplace.webp")),
    ("cauldron", "Котёл", [1.0, 1.0], include_bytes!("../assets/builtin/objects/cauldron.webp")),
    ("anvil", "Наковальня", [1.0, 1.0], include_bytes!("../assets/builtin/objects/anvil.webp")),
    ("campfire", "Костёр", [1.0, 1.0], include_bytes!("../assets/builtin/objects/campfire.webp")),
    ("brazier", "Жаровня", [1.0, 1.0], include_bytes!("../assets/builtin/objects/brazier.webp")),
    ("weapon_rack", "Стойка с мечами", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack.webp")),
    ("weapon_rack_spears", "Стойка с копьями", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack_spears.webp")),
    ("weapon_rack_axes", "Стойка с топорами", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack_axes.webp")),
    ("weapon_rack_maces", "Стойка с булавами", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack_maces.webp")),
    ("weapon_rack_bows", "Стойка с луками", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack_bows.webp")),
    ("weapon_rack_mixed", "Стойка с разным оружием", [2.0, 2.0], include_bytes!("../assets/builtin/objects/weapon_rack_mixed.webp")),
    ("altar", "Алтарь", [1.0, 1.0], include_bytes!("../assets/builtin/objects/altar.webp")),
    ("statue", "Статуя", [1.0, 1.0], include_bytes!("../assets/builtin/objects/statue.webp")),
    ("pillar", "Колонна", [1.0, 1.0], include_bytes!("../assets/builtin/objects/pillar.webp")),
    ("rubble", "Обломки", [1.0, 1.0], include_bytes!("../assets/builtin/objects/rubble.webp")),
    ("boulder", "Валун", [1.0, 1.0], include_bytes!("../assets/builtin/objects/boulder.webp")),
    ("well", "Колодец", [2.0, 2.0], include_bytes!("../assets/builtin/objects/well.webp")),
    ("plant_pot", "Растение в горшке", [1.0, 1.0], include_bytes!("../assets/builtin/objects/plant_pot.webp")),
    ("bush", "Куст", [1.0, 1.0], include_bytes!("../assets/builtin/objects/bush.webp")),
    ("tree", "Дерево", [3.0, 3.0], include_bytes!("../assets/builtin/objects/tree.webp")),
    ("fountain", "Фонтан", [4.0, 4.0], include_bytes!("../assets/builtin/objects/fountain.webp")),
    ("market_stall", "Лавка с красным навесом", [3.0, 3.0], include_bytes!("../assets/builtin/objects/market_stall.webp")),
    ("market_stall_blue", "Лавка с синим навесом", [3.0, 3.0], include_bytes!("../assets/builtin/objects/market_stall_blue.webp")),
    ("market_stall_ochre", "Лавка с жёлтым навесом", [3.0, 3.0], include_bytes!("../assets/builtin/objects/market_stall_ochre.webp")),
    ("cart", "Телега", [2.0, 3.0], include_bytes!("../assets/builtin/objects/cart.webp")),
    ("street_lamp", "Фонарь", [1.0, 1.0], include_bytes!("../assets/builtin/objects/street_lamp.webp")),
    ("notice_board", "Доска объявлений", [3.0, 2.0], include_bytes!("../assets/builtin/objects/notice_board.webp")),
    ("stocks", "Колодки", [2.0, 2.0], include_bytes!("../assets/builtin/objects/stocks.webp")),
    ("planter", "Ящик с цветами", [1.0, 1.0], include_bytes!("../assets/builtin/objects/planter.webp")),
    ("bar_counter", "Барная стойка", [7.0, 2.0], include_bytes!("../assets/builtin/objects/bar_counter.webp")),
    ("bridge", "Мост", [6.0, 4.0], include_bytes!("../assets/builtin/objects/bridge.webp")),
    ("stairs", "Лестница вниз", [3.0, 3.0], include_bytes!("../assets/builtin/objects/stairs.webp")),
    ("stairs_shade", "Тень спуска", [3.0, 1.0], include_bytes!("../assets/builtin/objects/stairs_shade.webp")),
    ("pit_shade", "Тень ямы", [3.0, 3.0], include_bytes!("../assets/builtin/objects/pit_shade.webp")),
    ("stump", "Пень", [3.0, 3.0], include_bytes!("../assets/builtin/objects/stump.webp")),
];

/// Стены, зашитые в программу: имя, подпись, толщина в клетках, байты. Картинка —
/// полоса гребня стены, бесшовная по длине, высотой «толщина × 256» с обводкой
/// по краям, как в паках FA (`tools/walls.py`); исходные текстуры — ambientCG CC0,
/// сборка всех стен и проёмов — `tools/walls_cc0.py`.
pub const BUILTIN_WALLS: [(&str, &str, f32, &[u8]); 23] = [
    ("wall_stone_blocks", "Каменные блоки", 0.45, include_bytes!("../assets/builtin/walls/stone_blocks.webp")),
    ("wall_sandstone", "Песчаник", 0.45, include_bytes!("../assets/builtin/walls/sandstone.webp")),
    ("wall_brick", "Кирпич", 0.35, include_bytes!("../assets/builtin/walls/brick.webp")),
    ("wall_fieldstone", "Бутовый камень", 0.4, include_bytes!("../assets/builtin/walls/fieldstone.webp")),
    ("wall_ruined", "Руины из бута", 0.45, include_bytes!("../assets/builtin/walls/ruined.webp")),
    ("wall_ruined_blocks", "Руины из блоков", 0.45, include_bytes!("../assets/builtin/walls/ruined_blocks.webp")),
    ("wall_wood", "Доски", 0.3, include_bytes!("../assets/builtin/walls/wood.webp")),
    ("wall_palisade", "Частокол", 0.4, include_bytes!("../assets/builtin/walls/palisade.webp")),
    ("wall_stakes", "Частокол из кольев", 0.4, include_bytes!("../assets/builtin/walls/stakes.webp")),
    ("wall_metal", "Металл", 0.3, include_bytes!("../assets/builtin/walls/metal.webp")),
    // Тюремная решётка, `tools/bars.py`: сквозь неё видно ([`is_bars`]).
    ("wall_bars", "Решётка", 0.14, include_bytes!("../assets/builtin/walls/bars.webp")),
    ("wall_thatch", "Солома", 0.45, include_bytes!("../assets/builtin/walls/thatch.webp")),
    ("wall_timber", "Фахверк", 0.35, include_bytes!("../assets/builtin/walls/timber.webp")),
    ("wall_hedge", "Живая изгородь", 0.5, include_bytes!("../assets/builtin/walls/hedge.webp")),
    ("wall_cave", "Скала", 0.6, include_bytes!("../assets/builtin/walls/cave.webp")),
    // Из каменных блоков, `tools/races.py`.
    ("wall_dwarven", "Гномья кладка", 0.45, include_bytes!("../assets/builtin/walls/dwarven.webp")),
    ("wall_drow", "Обсидиан дроу", 0.45, include_bytes!("../assets/builtin/walls/drow.webp")),
    // Зубцы парапета из каменных блоков, `tools/crenels.py`: мерлон ~1 клетка, бойница ~0,45.
    ("wall_crenels", "Зубцы", 0.5, include_bytes!("../assets/builtin/walls/crenels.webp")),
    // Полосы рельефа, `tools/cliffs.py`: стенка обрыва, гребень уступа (кромка травой,
    // сухой травой, снегом), осыпь под обрывом.
    ("wall_cliff", "Обрыв", 1.0, include_bytes!("../assets/builtin/walls/cliff.webp")),
    ("wall_ridge", "Гребень", 1.0, include_bytes!("../assets/builtin/walls/ridge.webp")),
    ("wall_ridge_dry", "Гребень, сухая трава", 1.0, include_bytes!("../assets/builtin/walls/ridge_dry.webp")),
    ("wall_ridge_snow", "Гребень, снег", 1.0, include_bytes!("../assets/builtin/walls/ridge_snow.webp")),
    ("wall_under_cliff", "Осыпь", 0.5, include_bytes!("../assets/builtin/walls/under_cliff.webp")),
];

/// Встроенные двери, косяки и окна (`tools/portals.py`): ключ, подпись, размер холста
/// в клетках, байты. Створка — доска поперёк холста 1×1 с петлёй справа; косяк
/// `frame_*_N` — столбы для проёма в N клеток на холсте N+1; окно — подоконник 2×1.
pub const BUILTIN_PORTALS: [(&str, &str, [f32; 2], &[u8]); 12] = [
    ("door_wood", "Дверь деревянная", [1.0, 1.0], include_bytes!("../assets/builtin/portals/door_wood.webp")),
    ("door_wood_iron", "Дверь окованная", [1.0, 1.0], include_bytes!("../assets/builtin/portals/door_wood_iron.webp")),
    ("door_metal", "Дверь железная", [1.0, 1.0], include_bytes!("../assets/builtin/portals/door_metal.webp")),
    ("door_bars", "Дверь решётчатая", [1.0, 1.0], include_bytes!("../assets/builtin/portals/door_bars.webp")),
    ("frame_wood_1", "Косяк деревянный", [2.0, 1.0], include_bytes!("../assets/builtin/portals/frame_wood_1.webp")),
    ("frame_wood_2", "Косяк деревянный, 2 клетки", [3.0, 1.0], include_bytes!("../assets/builtin/portals/frame_wood_2.webp")),
    ("frame_wood_3", "Косяк деревянный, 3 клетки", [4.0, 1.0], include_bytes!("../assets/builtin/portals/frame_wood_3.webp")),
    ("frame_stone_1", "Косяк каменный", [2.0, 1.0], include_bytes!("../assets/builtin/portals/frame_stone_1.webp")),
    ("frame_stone_2", "Косяк каменный, 2 клетки", [3.0, 1.0], include_bytes!("../assets/builtin/portals/frame_stone_2.webp")),
    ("frame_stone_3", "Косяк каменный, 3 клетки", [4.0, 1.0], include_bytes!("../assets/builtin/portals/frame_stone_3.webp")),
    ("window_stone", "Окно, каменный подоконник", [2.0, 1.0], include_bytes!("../assets/builtin/portals/window_stone.webp")),
    ("window_wood", "Окно, деревянный подоконник", [2.0, 1.0], include_bytes!("../assets/builtin/portals/window_wood.webp")),
];

/// Створка по умолчанию — для дверей без своей картинки, в том числе в выгрузке.
pub const DEFAULT_DOOR: &str = "builtin:door_wood";

/// Покрытия крыш (`tools/roofs.py`): бесшовные, 512 px — две клетки; ряды
/// поперёк, низ картинки — к свесу, как у узоров крыш FA.
pub const BUILTIN_ROOFS: [(&str, &str, &[u8]); 9] = [
    ("roof_clay_red", "Черепица красная", include_bytes!("../assets/builtin/roofs/roof_clay_red.webp")),
    ("roof_clay_brown", "Черепица коричневая", include_bytes!("../assets/builtin/roofs/roof_clay_brown.webp")),
    ("roof_clay_green", "Черепица зелёная", include_bytes!("../assets/builtin/roofs/roof_clay_green.webp")),
    ("roof_slate_blue", "Сланец синий", include_bytes!("../assets/builtin/roofs/roof_slate_blue.webp")),
    ("roof_slate_gray", "Сланец серый", include_bytes!("../assets/builtin/roofs/roof_slate_gray.webp")),
    ("roof_shingle", "Дранка", include_bytes!("../assets/builtin/roofs/roof_shingle.webp")),
    ("roof_thatch", "Солома", include_bytes!("../assets/builtin/roofs/roof_thatch.webp")),
    ("roof_metal", "Профнастил", include_bytes!("../assets/builtin/roofs/roof_metal.webp")),
    ("roof_copper", "Медь", include_bytes!("../assets/builtin/roofs/roof_copper.webp")),
];
pub const DEFAULT_ROOF: &str = "builtin:roof_clay_red";

/// Встроенное дерево — единственное, чья крона уходит в тайл сама; и пень под неё.
pub const TREE: &str = "builtin:tree";
pub const STUMP: &str = "builtin:stump";
/// Пень под кроной: доля размера дерева. Ствол, а не вся крона.
pub const STUMP_SHARE: f32 = 0.4;

/// Слова имени файла ассета: `Window_Sill_Wood_Ashen_A1_1x1` → window, sill, wood…
fn key_words(key: &str) -> Vec<String> {
    let file = key.rsplit(['/', '\\', '|']).next().unwrap_or(key);
    let name = file.rsplit_once('.').map_or(file, |(n, _)| n);
    name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

/// Стекло с переплётом к подоконнику FA. Окно FA — три картинки: подоконник в разрезе
/// стены, стойки рамы по краям и само окно (`Window_Wood_Ashen_A_1x1`, среди объектов)
/// поверх. Берётся окно того же материала и цвета; проём от двух клеток — большое
/// (`Window_Large_*_2x1`). Вариант (A, B, C…) — по ключу подоконника, всегда один.
#[cfg(test)]
pub fn window_glass(assets: &[Asset], sill: &str, len: f32) -> Option<String> {
    window_glass_in(&glass_pool(assets), sill, len)
}

/// Окна библиотеки со словами имени — то, из чего [`window_glass_in`] выбирает стекло.
/// Отбирается один раз: разбирать имена всех двадцати тысяч ассетов на каждый
/// подоконник — город 90×90 открывался с кадром в 10 секунд.
pub fn glass_pool(assets: &[Asset]) -> Vec<(String, Vec<String>)> {
    assets
        .iter()
        .filter(|a| a.kind == Kind::Object)
        .filter_map(|a| {
            let f = key_words(&a.key);
            (f.first().map(String::as_str) == Some("window")).then(|| (a.key.clone(), f))
        })
        .collect()
}

/// [`window_glass`] по отобранным окнам.
pub fn window_glass_in(pool: &[(String, Vec<String>)], sill: &str, len: f32) -> Option<String> {
    let words = key_words(sill);
    if !words.iter().any(|w| w == "sill") {
        return None;
    }
    let large = len >= 1.5;
    // `Small` — форточка посередине проёма, к ней своя узкая рама.
    const SKIP: [&str; 10] = ["sill", "frame", "curtain", "curtains", "broken", "stained", "wired", "shutter", "shutters", "small"];
    let mut best: Vec<(usize, &str)> = Vec::new();
    for (key, f) in pool {
        if f.iter().any(|w| SKIP.contains(&w.as_str())) || f.iter().any(|w| w == "large") != large {
            continue;
        }
        // Стекло FA — варианты одной буквой (`_E_`); `_A1_`, `_B1_` у малых окон —
        // брусок и доска-ставень, в проёме они лежали поперёк.
        if !large && !f.iter().any(|w| w.len() == 1 && w.chars().all(|c| c.is_ascii_lowercase())) {
            continue;
        }
        let score = f.iter().filter(|w| words.contains(w)).count();
        match best.first() {
            Some((s, _)) if score < *s => {}
            Some((s, _)) if score == *s => best.push((score, key)),
            _ => best = vec![(score, key)],
        }
    }
    if best.is_empty() {
        return None;
    }
    // У FA варианты A–B — с защёлками (смотрятся форточкой), G–N — с переплётами и
    // подставками, O–P — решётка без стекла. Чистое стекло — C–F: его, если есть.
    if !large {
        let plain: Vec<(usize, &str)> = best.iter().copied().filter(|(_, k)| key_words(k).iter().any(|w| ["c", "d", "e", "f"].contains(&w.as_str()))).collect();
        if !plain.is_empty() {
            best = plain;
        }
    }
    best.sort_by(|a, b| a.1.cmp(b.1));
    let h = sill.bytes().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    Some(best[h as usize % best.len()].1.to_owned())
}

/// Встроенный косяк под ширину проёма: у них варианты на 1, 2 и 3 клетки.
/// Чужой косяк остаётся как есть.
pub fn frame_for_width(key: &str, width: f32) -> String {
    match key.strip_prefix(BUILTIN).and_then(|id| id.rsplit_once('_')) {
        Some((style, _)) if style.starts_with("frame_") => format!("{BUILTIN}{style}_{}", (width.round() as i32).clamp(1, 3)),
        _ => key.to_owned(),
    }
}

/// Подпись и байты встроенной картинки — текстуры, объекта или стены.
fn builtin(key: &str) -> Option<(&'static str, &'static [u8])> {
    let id = key.strip_prefix(BUILTIN)?;
    BUILTIN_TEXTURES
        .iter()
        .find(|t| t.0 == id)
        .map(|t| (t.1, t.3))
        .or_else(|| BUILTIN_OBJECTS.iter().find(|t| t.0 == id).map(|t| (t.1, t.3)))
        .or_else(|| BUILTIN_WALLS.iter().find(|t| t.0 == id).map(|t| (t.1, t.3)))
        .or_else(|| BUILTIN_PORTALS.iter().find(|t| t.0 == id).map(|t| (t.1, t.3)))
        .or_else(|| BUILTIN_ROOFS.iter().find(|t| t.0 == id).map(|t| (t.1, t.2)))
}

/// Встроенный ассет с таким ключом есть: текстура, объект, стена, дверь или крыша.
pub fn is_builtin_key(key: &str) -> bool {
    builtin(key).is_some()
}

fn is_cliff_path(lower: &str) -> bool {
    lower.contains("cliff") && !lower.contains("under_cliff")
}

fn is_relief_path(lower: &str) -> bool {
    ["grass_ridge_", "/bank_", "under_cliff_"].iter().any(|w| lower.contains(w))
}

/// Скала FA из паков: стена-дорожка, толщина которой — высота картинки.
pub fn is_cliff(key: &str) -> bool {
    let lower = key.to_lowercase();
    lower.contains("|textures/paths/") && is_cliff_path(&lower)
}

/// Полоса кромки рельефа — какая это из трёх: стенка обрыва, гребень уступа,
/// осыпь под обрывом. Встроенные полосы — по ключу, FA — по имени: тегами FA
/// помечены только плитки скал (`[FA] Cliff Tiles`), а дорожки обрыва — нет.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strip {
    Face,
    Ridge,
    Under,
}

impl Strip {
    pub const ALL: [Strip; 3] = [Strip::Face, Strip::Ridge, Strip::Under];

    pub fn fits(self, key: &str) -> bool {
        let key = untint(key).1;
        if let Some(id) = key.strip_prefix(BUILTIN) {
            return match self {
                Strip::Face => id == "wall_cliff",
                Strip::Ridge => id.starts_with("wall_ridge"),
                Strip::Under => id == "wall_under_cliff",
            };
        }
        let lower = key.to_lowercase();
        if !lower.contains("|textures/paths/") {
            return false;
        }
        // По имени файла: гребни FA лежат в папке `Cliffs_Paths`.
        let name = lower.rsplit('/').next().unwrap_or(&lower);
        let ridge = name.starts_with("grass_ridge_") || name.starts_with("bank_");
        match self {
            Strip::Face => name.contains("cliff") && !name.contains("under_cliff") && !ridge,
            Strip::Ridge => ridge,
            Strip::Under => name.contains("under_cliff"),
        }
    }
}

/// Толщина скалы в клетках: у FA 256 точек на клетку, скалы бывают в 1–4 клетки.
pub fn cliff_width(px: [u32; 2]) -> f32 {
    (px[1] as f32 / 256.0).max(0.25)
}

/// Толщина встроенной стены в клетках — под неё нарисована полоса.
pub fn builtin_wall_width(key: &str) -> Option<f32> {
    let id = key.strip_prefix(BUILTIN)?;
    BUILTIN_WALLS.iter().find(|t| t.0 == id).map(|t| t.2)
}

/// Решётка: сквозь такую стену видно, слышно и светит, держит она только шаг. Кроме встроенной —
/// по имени: дорожка FA `Cell_Bars_…`, своя «Решётка …». Перекрашенная — та же решётка.
pub fn is_bars(key: &str) -> bool {
    let key = untint(key.strip_prefix(VARY).unwrap_or(key)).1;
    if key.strip_prefix(BUILTIN) == Some("wall_bars") {
        return true;
    }
    let file = key.rsplit(['/', '\\', '|']).next().unwrap_or(key).to_lowercase();
    let words: Vec<&str> = file.split(|c: char| !c.is_alphanumeric()).collect();
    words.contains(&"bars") && ["cell", "jail", "prison"].iter().any(|w| words.contains(w)) || words.iter().any(|w| w.starts_with("решётк") || w.starts_with("решетк"))
}

/// Решётчатая дверь: своя встроенная (и перекрашенная) или «Дверь решётчатая …», `Door_Barred_…` по имени.
pub fn is_bar_door(key: &str) -> bool {
    let key = untint(key.strip_prefix(VARY).unwrap_or(key)).1;
    if key.strip_prefix(BUILTIN) == Some("door_bars") {
        return true;
    }
    let file = key.rsplit(['/', '\\', '|']).next().unwrap_or(key).to_lowercase();
    file.split(|c: char| !c.is_alphanumeric()).any(|w| w == "barred" || w.starts_with("решётчат") || w.starts_with("решетчат"))
}

/// Стены из отдельных штук (брёвна частокола): картинка — ряд из стольких
/// кругов, и программа расставляет их вдоль стены, а не тянет полосу.
pub const STAMPED_WALLS: [(&str, u32); 2] = [("wall_palisade", 8), ("wall_stakes", 8)];

pub fn builtin_wall_stamps(key: &str) -> Option<u32> {
    let id = key.strip_prefix(BUILTIN)?;
    STAMPED_WALLS.iter().find(|t| t.0 == id).map(|t| t.1)
}

/// Размер встроенного объекта в клетках — известен и до загрузки картинки.
pub fn builtin_size(key: &str) -> Option<[f32; 2]> {
    let id = key.strip_prefix(BUILTIN)?;
    BUILTIN_OBJECTS.iter().find(|t| t.0 == id).or_else(|| BUILTIN_PORTALS.iter().find(|t| t.0 == id)).map(|t| t.2)
}

/// Ключ с этой приставкой — та же картинка, но с «разнообразием» (см. [`vary`]).
pub const VARY: &str = "vary:";
/// Ключ тени объекта: `shadow:<размытие в десятых клетки>:<ключ картинки>`.
/// Вместо размера картинки слот тени отдаёт [поле, ширина силуэта] в точках —
/// по ним видно, сколько поля под размытие в долях объекта.
pub const SHADOW: &str = "shadow:";
const SHADOW_SIDE: u32 = 256;
/// Радиус размытия тени в точках её картинки, к которому подгоняется её размер.
const SHADOW_RADIUS_PX: f32 = 4.0;
/// Меньше точек на клетку у тени не бывает: края и у резкой тени гладкие.
const SHADOW_MIN_PPC: f32 = 8.0;
/// Ключ картинки в чужом цвете: `tint:rrggbb:<ключ картинки>`. Узор и светотень
/// картинки остаются, средний цвет становится этим. Кирпича в цвет Кремля
/// (`#ec8859`) в паках FA нет — их кирпич серый и бежевый.
pub const TINT: &str = "tint:";

/// Ключ картинки `key` в цвете `rgb`.
pub fn tint_key(rgb: [u8; 3], key: &str) -> String {
    format!("{TINT}{:02x}{:02x}{:02x}:{}", rgb[0], rgb[1], rgb[2], untint(key).1)
}

/// Цвет и сам ключ картинки, если ключ в цвете; иначе `None` и ключ как есть.
pub fn untint(key: &str) -> (Option<[u8; 3]>, &str) {
    let Some((hex, inner)) = key.strip_prefix(TINT).and_then(|rest| rest.split_once(':')) else { return (None, key) };
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    match (hex.len(), byte(0), byte(2), byte(4)) {
        (6, Some(r), Some(g), Some(b)) => (Some([r, g, b]), inner),
        _ => (None, key),
    }
}

/// Картинка по ключу из её байтов, в цвете ключа (`tint:`), если он есть: для
/// того, что рисуется не видеокартой, а точками (крыши по контуру).
pub fn decode_tinted(key: &str, bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut img = image::load_from_memory(bytes).map_err(|e| format!("{}: {e}", label(key)))?.to_rgba8();
    if let Some(c) = untint(key).0 {
        tinted(&mut img, c);
    }
    Ok(img)
}

/// Перекрасить картинку: срединная яркость непрозрачного (сам кирпич) ложится в
/// `rgb`; темнее неё — темнее `rgb` во столько же раз (тени), светлее — к белому
/// (швы). Множитель и для светлого обрезал швы яркого цвета о 255.
fn tinted(img: &mut image::RgbaImage, rgb: [u8; 3]) {
    let luma = |p: &image::Rgba<u8>| 0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32;
    let mut hist = [0u64; 256];
    for p in img.pixels().filter(|p| p.0[3] > 0) {
        hist[luma(p).round().clamp(0.0, 255.0) as usize] += 1;
    }
    let half = hist.iter().sum::<u64>().div_ceil(2);
    let mut seen = 0;
    let median = hist.iter().position(|&n| {
        seen += n;
        seen >= half.max(1)
    });
    let median = median.unwrap_or(128).max(1) as f32;
    for p in img.pixels_mut() {
        let k = luma(p) / median;
        for (out, &v) in p.0.iter_mut().zip(&rgb) {
            let v = v as f32;
            let c = if k <= 1.0 { v * k } else { v + (255.0 - v) * ((k - 1.0) / (255.0 / median - 1.0).max(0.01)).min(1.0) };
            *out = c.round().clamp(0.0, 255.0) as u8;
        }
    }
}
/// Во сколько раз плитка с разнообразием больше исходной по каждой стороне.
pub const VARY_TIMES: u32 = 3;
/// Высота пола по его картинке (`height:<ключ пола>`): по ней второй слой ложится сперва в
/// швы ([`crate::seams`]).
pub const HEIGHT: &str = "height:";
/// Встроенные полы, у которых шов светлее камня: раствор в кирпиче, прожилки льда и лавы. У
/// прочих картинок шов — тёмное: так нарисованы и FA, и фотографии кладки, а угадывать по
/// самой картинке ненадёжно (светлая крошка в земле похожа на светлые швы).
const LIGHT_SEAMS: [&str; 3] = ["brick_floor", "ice", "lava"];
/// Сторона картинки высоты, точек, и её подробность, точек на клетку.
const HEIGHT_SIDE: u32 = 1536;
const HEIGHT_PPC: f32 = 128.0;
/// Исходник для разнообразия не крупнее этого: большая плитка — втрое больше.
const VARY_SIDE: u32 = 1024;
/// Плитки, сшитые `tools/quilt.py` и разложенные `tools/masonry.py`: уже большие и без
/// повтора, а разнообразие только наложило бы их камни и листья друг на друга.
const QUILTED: [&str; 13] = ["dirt", "wood_planks", "gravel", "forest_floor", "rocky_ground", "flagstones", "dungeon_flagstones", "dungeon_flagstones_moss", "stone_tiles", "sandstone", "marble", "brick_floor", "cobblestone"];
/// Больше миниатюр в памяти не держим: давно не показанные выбрасываются.
const THUMB_BUDGET: usize = 3000;
/// Видеопамять под полные картинки, тени и разнообразный пол. Сверх неё давно не
/// показанные выгружаются (сначала самые старые) — понадобятся, раскроются снова.
/// Без этого каждый новый квартал добавлял картинки, а старые оставались.
const FULL_BUDGET: usize = 1 << 30;
/// Сколько кадров картинку не показывали, прежде чем её можно выгрузить.
const FULL_IDLE: u64 = 300;
const WORKERS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Floor,
    Wall,
    Door,
    Object,
    Roof,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Floor, Kind::Wall, Kind::Door, Kind::Object, Kind::Roof];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Floor => "Пол",
            Kind::Wall => "Стены",
            Kind::Door => "Двери",
            Kind::Object => "Объекты",
            Kind::Roof => "Крыши",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub key: String,
    pub name: String,
    /// Папка внутри библиотеки — для поиска и подсказки.
    pub folder: String,
    pub kind: Kind,
    /// Для поиска: имя и папка в нижнем регистре.
    search: String,
    /// Слова имени и папки (`HeightMap` → height, map) — для ранжирования поиска.
    name_words: Vec<String>,
    folder_words: Vec<String>,
    /// Варианты одного предмета лежат на полке одной миниатюрой.
    pub family: String,
}

impl Asset {
    pub fn new(key: String, inner: &str, kind: Kind) -> Self {
        let (folder, file) = inner.rsplit_once(['/', '\\']).unwrap_or(("", inner));
        let name = file.rsplit_once('.').map_or(file, |(n, _)| n).to_owned();
        let search = format!("{} {}", name, folder).to_lowercase().replace('_', " ");
        let family = family_of(&key, &name, folder);
        let (name_words, folder_words) = (name_tokens(&name), name_tokens(folder));
        Self { key, name, folder: folder.to_owned(), kind, search, family, name_words, folder_words }
    }

    /// Насколько ассет подходит под запрос; `None` — не нашлось какое-то слово.
    /// Выше всего — то же имя (без хвоста размера `_1x1`), потом слова имени целиком
    /// и подряд с начала, ниже — начало слова (`table` в `tablet`), слово папки и,
    /// последним, кусок внутри слова. Ломаное, павшее, пустынное, киберпанк и прочие
    /// особые ветки паков опускаются вниз, если их не просили.
    pub fn score(&self, words: &[String]) -> Option<f32> {
        if words.is_empty() {
            return Some(0.0);
        }
        let key = self.key.to_lowercase();
        let mut s = 0.0;
        for w in words {
            s += if self.name_words.iter().any(|n| n == w) {
                20.0
            } else if self.folder_words.iter().any(|n| n == w || n.starts_with(w.as_str())) {
                6.0
            } else if self.name_words.iter().any(|n| n.starts_with(w.as_str())) {
                4.0
            } else if self.search.contains(w.as_str()) || key.contains(w.as_str()) {
                1.0
            } else {
                return None;
            };
        }
        let plain: Vec<&String> = self.name_words.iter().filter(|n| !is_size_word(n)).collect();
        let asked: Vec<&String> = words.iter().filter(|w| !is_size_word(w)).collect();
        if self.name_words.as_slice() == words || (!asked.is_empty() && plain == asked) {
            s += 1000.0;
        }
        // Слова запроса с начала имени, по порядку; последнее может быть началом слова.
        let lead = words.iter().zip(&self.name_words).enumerate().take_while(|(i, (w, n))| n == w || (*i + 1 == words.len() && n.starts_with(w.as_str()))).count();
        s += if lead == words.len() { 40.0 * lead as f32 } else { 10.0 * lead as f32 };
        let found = words.iter().filter(|w| self.name_words.contains(w)).count();
        s -= 1.5 * plain.len().saturating_sub(found) as f32;
        let mut junk: Vec<&str> = self.name_words.iter().chain(&self.folder_words).map(String::as_str).filter(|n| SIDE_BRANCHES.contains(n) && !words.iter().any(|w| n.starts_with(w.as_str()))).collect();
        junk.sort_unstable();
        junk.dedup();
        s -= (10.0 * junk.len() as f32).min(20.0);
        Some(s)
    }

    /// Есть ли в имени или папке слово (или его начало) из списка исключений.
    pub fn mentions(&self, words: &[String]) -> bool {
        words.iter().any(|w| self.name_words.iter().chain(&self.folder_words).any(|n| n.starts_with(w.as_str())) || self.search.contains(w.as_str()))
    }

    pub fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|w| self.search.contains(w.as_str()))
    }

    pub fn is_builtin(&self) -> bool {
        self.key.starts_with(BUILTIN)
    }

    /// Слова имени и папки по отдельности: `Barrel_Wood_A1_1x1` → barrel, wood, a1, 1x1.
    pub fn words(&self) -> Vec<&str> {
        self.search.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect()
    }
}

/// Особые ветки паков FA: в поиске опускаются, если их не назвали.
const SIDE_BRANCHES: [&str; 22] = [
    "broken", "damaged", "fallen", "ruin", "ruins", "ruined", "burnt", "burned", "debris", "destroyed", "desert", "arctic", "snowy", "frosty", "cyberpunk", "киберпанк", "ceremorph", "drow", "nursery", "spilled", "torn", "bloody",
];

/// Хвост размера FA: `1x1`, `2x3`.
fn is_size_word(w: &str) -> bool {
    w.split_once('x').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.chars().chain(b.chars()).all(|c| c.is_ascii_digit()))
}

/// Слова имени: по `_`, `-`, пробелу, `/` и стыку строчной с заглавной
/// (`HeightMap` → height, map), в нижнем регистре.
pub fn name_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Служебные карты текстур — высоты, нормали, шероховатость: для движков, не для
/// карты. В библиотеку не берутся.
pub fn is_technical_map(path: &str) -> bool {
    const TECH: [&str; 11] = ["height", "normal", "normals", "nrm", "roughness", "specular", "metallic", "metalness", "displacement", "bump", "occlusion"];
    let file = path.rsplit(['/', '\\', '|']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(n, _)| n);
    name_tokens(stem).last().is_some_and(|w| TECH.contains(&w.as_str()))
}

/// Ширина и высота картинки в точках без полного раскрытия — по заголовку.
pub fn dimensions(sources: &Sources, key: &str) -> Option<[u32; 2]> {
    let bytes = read_source(key, sources).ok()?;
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    Some([w, h])
}

/// Видимая часть картинки: рамка непрозрачного в долях от середины (-0.5…0.5).
/// У FA у стола вокруг прозрачные поля, и стулья, придвинутые к краю холста,
/// висели в стороне от столешницы.
pub fn visible_box(sources: &Sources, key: &str) -> Option<[f32; 4]> {
    visible_shape(sources, key).map(|v| v.0)
}

/// Сторона маски видимой части, клеток маски.
pub const MASK: u32 = 16;

/// Видимая часть картинки и её маска: рамка `MASK`×`MASK` поверх видимой рамки, строка —
/// число, бит `i` — столбец `i` слева; клетка занята, если непрозрачна хотя бы на четверть.
/// По маске обходят предмет точнее, чем по рамке: круглый реактор, стол-подкова, колбы по углам.
///
/// Ответ запоминается на всю программу по ключу без цвета (перекраска прозрачность не
/// трогает): картинку раскрывать целиком — десятки миллисекунд, а спрашивают одно и то же
/// отрисовка подоконников, проверка, выгрузка. Картинки, раскрытые для показа в фоне,
/// кладут ответ сюда сами ([`remember_shape`]) — кадр его не ждёт.
pub fn visible_shape(sources: &Sources, key: &str) -> Option<([f32; 4], Vec<u16>)> {
    let key = untint(key).1;
    if let Some(v) = shapes().lock().ok().and_then(|m| m.get(key).cloned()) {
        return v;
    }
    let v = read_source(key, sources).ok().and_then(|bytes| image::load_from_memory(&bytes).ok()).and_then(|img| shape_of(&img.to_rgba8()));
    if let Ok(mut m) = shapes().lock() {
        m.insert(key.to_owned(), v.clone());
    }
    v
}

/// Запомненные видимые части картинок (см. [`visible_shape`]).
fn shapes() -> &'static std::sync::Mutex<HashMap<String, Option<([f32; 4], Vec<u16>)>>> {
    static SHAPES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Option<([f32; 4], Vec<u16>)>>>> = std::sync::OnceLock::new();
    SHAPES.get_or_init(Default::default)
}

/// Видимая часть, если уже известна: `None` — ещё не считали.
pub fn known_box(key: &str) -> Option<Option<[f32; 4]>> {
    shapes().lock().ok()?.get(untint(key).1).map(|v| v.as_ref().map(|s| s.0))
}

/// Забыть видимые части: файлы своей папки могли смениться.
pub fn forget_shapes() {
    if let Ok(mut m) = shapes().lock() {
        m.clear();
    }
}

/// Запомнить видимую часть по уже раскрытой картинке (той же, что раскрыла бы
/// [`visible_shape`], — без уменьшения).
fn remember_shape(key: &str, img: &image::RgbaImage) {
    let key = untint(key).1;
    if let Ok(mut m) = shapes().lock()
        && !m.contains_key(key)
    {
        m.insert(key.to_owned(), shape_of(img));
    }
}

/// Видимая часть и её маска по пикселям картинки.
fn shape_of(img: &image::RgbaImage) -> Option<([f32; 4], Vec<u16>)> {
    let (w, h) = img.dimensions();
    let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 40 {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
        }
    }
    if r <= l || b <= t {
        return None;
    }
    Some(([l as f32 / w as f32 - 0.5, t as f32 / h as f32 - 0.5, r as f32 / w as f32 - 0.5, b as f32 / h as f32 - 0.5], solid_mask(&img, [l, t, r, b])))
}

fn solid_mask(img: &image::RgbaImage, [l, t, r, b]: [u32; 4]) -> Vec<u16> {
    let (bw, bh) = ((r - l) as usize, (b - t) as usize);
    let n = MASK as usize;
    let mut solid = vec![0u32; n * n];
    let mut all = vec![0u32; n * n];
    for y in t..b {
        let v = ((y - t) as usize * n / bh).min(n - 1);
        for x in l..r {
            let u = ((x - l) as usize * n / bw).min(n - 1);
            all[v * n + u] += 1;
            if img.get_pixel(x, y)[3] > 40 {
                solid[v * n + u] += 1;
            }
        }
    }
    (0..n).map(|v| (0..n).filter(|&u| all[v * n + u] > 0 && solid[v * n + u] * 4 >= all[v * n + u]).fold(0u16, |m, u| m | 1 << u)).collect()
}

/// Картинка ассета целиком, RGBA, в цвете ключа (`tint:`).
pub fn load_rgba(sources: &Sources, key: &str) -> Option<image::RgbaImage> {
    let bytes = read_source(key, sources).ok()?;
    decode_tinted(key, &bytes).ok()
}

/// Концы нити (паутина): крайние непрозрачные точки вдоль главной оси рисунка,
/// доли холста от середины: `[x0, y0, x1, y1]`.
pub fn strand_ends(sources: &Sources, key: &str) -> Option<[f32; 4]> {
    let bytes = read_source(key, sources).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let step = (w.max(h) / 256).max(1);
    let pts: Vec<(f32, f32)> = img.enumerate_pixels().filter(|(x, y, p)| p[3] > 40 && x % step == 0 && y % step == 0).map(|(x, y, _)| (x as f32 + 0.5, y as f32 + 0.5)).collect();
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() as f32;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f32>() / n, pts.iter().map(|p| p.1).sum::<f32>() / n);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &(x, y) in &pts {
        let (dx, dy) = (x - mx, y - my);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (c, s) = (a.cos(), a.sin());
    let proj = |p: &&(f32, f32)| (p.0 - mx) * c + (p.1 - my) * s;
    let lo = pts.iter().min_by(|p, q| proj(p).total_cmp(&proj(q)))?;
    let hi = pts.iter().max_by(|p, q| proj(p).total_cmp(&proj(q)))?;
    let f = |p: &(f32, f32)| [p.0 / w as f32 - 0.5, p.1 / h as f32 - 0.5];
    let (a, b) = (f(lo), f(hi));
    Some([a[0], a[1], b[0], b[1]])
}

/// Средняя непрозрачность картинки, 0..1 (каждая восьмая точка). У FA среди полов
/// есть накладки — редкие доски на прозрачном (`Wood_Ashen_Flooring_H`, ~0,2 при
/// ~0,8 у прочих досок): полом комнаты такая не годится, сквозь неё виден двор.
/// Замер помнится, пока не перечитают папку ([`forget_opacity`]): разбор долгий.
pub fn opacity(sources: &Sources, key: &str) -> Option<f32> {
    if let Some(a) = OPACITY.lock().ok()?.get(key) {
        return *a;
    }
    let a = measure_opacity(sources, key);
    OPACITY.lock().ok()?.insert(key.to_owned(), a);
    a
}

static OPACITY: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Option<f32>>>> = std::sync::LazyLock::new(Default::default);

/// Картинки папки перечитаны — замеры непрозрачности заново.
pub fn forget_opacity() {
    if let Ok(mut seen) = OPACITY.lock() {
        seen.clear();
    }
}

fn measure_opacity(sources: &Sources, key: &str) -> Option<f32> {
    let bytes = read_source(key, sources).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (mut sum, mut n) = (0u64, 0u64);
    for y in (0..img.height()).step_by(8) {
        for x in (0..img.width()).step_by(8) {
            sum += img.get_pixel(x, y)[3] as u64;
            n += 1;
        }
    }
    (n > 0).then(|| sum as f32 / n as f32 / 255.0)
}

/// Встроенные предметы с вариантами: всё, что начинается с этих имён, — одна семья.
const BUILTIN_FAMILIES: [&str; 12] = ["market_stall", "chest", "weapon_rack", "door", "window", "rug", "bed", "table", "roof_clay", "roof_slate", "frame_wood", "frame_stone"];

/// Семья ассета. У встроенных — по таблице. У паков и папок — имя без хвоста, который
/// отличает варианты: размера, номера, буквы (`Barrel_Wood_A2_1x1` → `barrel_wood`).
/// Пусто после чистки — сам по себе.
pub fn family_of(key: &str, name: &str, folder: &str) -> String {
    if let Some(id) = key.strip_prefix(BUILTIN) {
        return BUILTIN_FAMILIES.iter().find(|f| id.starts_with(**f)).map_or_else(|| id.to_owned(), |f| (*f).to_owned());
    }
    let lower = name.to_lowercase();
    let mut words: Vec<&str> = lower.split(['_', '-', ' ']).filter(|w| !w.is_empty()).collect();
    while words.last().is_some_and(|w| is_variant_word(w)) {
        words.pop();
    }
    if words.is_empty() { format!("{folder}/{lower}") } else { format!("{folder}/{}", words.join("_")) }
}

/// `2`, `a`, `a2`, `v3`, `2x1` — хвост варианта, а не часть названия.
fn is_variant_word(w: &str) -> bool {
    let digits = w.trim_start_matches(|c: char| c.is_alphabetic());
    let letters = w.chars().count() - digits.chars().count();
    let number = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
    let size = w.split_once('x').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && (a.to_owned() + b).chars().all(|c| c.is_ascii_digit()));
    size || (letters <= 1 && (number || digits.is_empty()))
}

/// Размер картинки ассета `key` в клетках по её точкам `px`. Картинка вдвое крупнее обычной
/// (512 точек на клетку, как объединённые) узнаётся по размеру в имени: `…_2.5x1.25`.
pub fn picture_size(key: &str, px: [u32; 2]) -> [f32; 2] {
    // Обе стороны: своя картинка 512×384 с «1x1» в имени — просто две клетки шириной. Допуск — в
    // точках: размер в имени округлён до сотой клетки, у тонкой вещи (0,49) это уже процент.
    if let Some(s) = size_from_name(&label(key))
        && s.iter().zip(px).all(|(s, px)| *s > 0.0 && (px as f32 - s * 2.0 * PX_PER_CELL).abs() <= 4.0)
    {
        return s;
    }
    [px[0] as f32 / PX_PER_CELL, px[1] as f32 / PX_PER_CELL]
}

/// Размер в клетках, пока картинка не загружена: по заголовку файла, а не читается — по имени.
/// Имени одному верить нельзя: FA обрезает мелочь по рисунку (цветок 64×64 при «1x1»),
/// и поставленное до загрузки растягивалось на всю клетку.
pub fn size_on_disk(sources: &Sources, key: &str) -> [f32; 2] {
    size_in_file(sources, key).unwrap_or_else(|| size_from_name(&label(key)).unwrap_or([1.0, 1.0]))
}

/// Размер в клетках по заголовку файла; `None` — файл сейчас не читается. Свежую картинку
/// своей папки первые мгновения держит антивирус или тот, кто её пишет: размер по имени —
/// только догадка на этот раз, запоминать её нельзя.
pub fn size_in_file(sources: &Sources, key: &str) -> Option<[f32; 2]> {
    dimensions(sources, key).map(|px| picture_size(key, px))
}

/// Размер из `known`, а нет — с диска. Запоминается только прочитанное из файла.
pub fn remembered_size(known: &mut HashMap<String, [f32; 2]>, sources: &Sources, key: &str) -> [f32; 2] {
    if let Some(size) = known.get(key) {
        return *size;
    }
    let Some(size) = size_in_file(sources, key) else { return size_on_disk(sources, key) };
    known.insert(key.to_owned(), size);
    size
}

/// Размер в клетках по имени ассета FA: `Oak_Tree_A_3x3.webp` → 3×3.
pub fn size_from_name(name: &str) -> Option<[f32; 2]> {
    let tail = name.rsplit('_').next()?;
    let (w, h) = tail.split_once(['x', 'X'])?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

/// Ассеты пака без загрузчика: для проверок подбора на настоящих паках.
#[cfg(test)]
pub fn pack_assets(file: &std::path::Path) -> Result<Vec<Asset>, String> {
    let pack = crate::pck::read_index(file)?;
    Ok(pack
        .entries
        .iter()
        .filter_map(|e| {
            let kind = kind_of(&e.path, true)?;
            if is_technical_map(&e.path) {
                return None;
            }
            let inner = e.path.strip_prefix("textures/").unwrap_or(&e.path);
            let inner = inner.split_once('/').map_or(inner, |(_, rest)| rest);
            Some(Asset::new(pack_key(&pack.file, &e.path), &format!("{}/{inner}", pack.name), kind))
        })
        .collect())
}

/// Вид ассета по папке. Для паков — по разделу Dungeondraft, для своих папок —
/// по словам в пути; всё прочее считается полом.
fn kind_of(inner: &str, from_pack: bool) -> Option<Kind> {
    let lower = inner.to_lowercase();
    if from_pack {
        let section = lower.strip_prefix("textures/")?.split('/').next()?;
        // Узоры крыш FA: черепица, сланец, дранка, солома, профнастил.
        if section == "patterns" && (lower.contains("roof") || lower.contains("corrugated")) {
            return Some(Kind::Roof);
        }
        return match section {
            "terrain" | "patterns" => Some(Kind::Floor),
            "walls" => Some(Kind::Wall),
            // Скалы FA — дорожки Dungeondraft (`paths/…Cliff…`): полоса вдоль линии,
            // как стена.
            "paths" if is_cliff_path(&lower) => Some(Kind::Wall),
            // Полосы рельефа FA: гребень уступа, берег, осыпь под обрывом.
            "paths" if is_relief_path(&lower) => Some(Kind::Wall),
            // Решётка камеры FA — тоже полоса вдоль линии.
            "paths" if lower.contains("cell_bars") => Some(Kind::Wall),
            // Каменные ступени FA — тоже дорожка, но ставятся пролётом, как предмет.
            "paths" if lower.contains("/stairs_stone_") || lower.contains("/stairs_railing_stone_") => Some(Kind::Object),
            "portals" => Some(Kind::Door),
            "objects" => Some(Kind::Object),
            _ => None,
        };
    }
    let parts: Vec<&str> = lower.split(['/', '\\']).collect();
    let has = |names: &[&str]| parts.iter().any(|p| names.contains(p));
    Some(if has(&["roofs", "крыши"]) {
        Kind::Roof
    } else if has(&["objects", "props", "объекты", "предметы"]) {
        Kind::Object
    } else if has(&["walls", "стены"]) {
        Kind::Wall
    } else if has(&["doors", "portals", "двери"]) {
        Kind::Door
    } else {
        Kind::Floor
    })
}

/// Картинки в папке и её подпапках, по алфавиту. В модуле — из папки, выбранной
/// в окне браузера, или из данных Foundry (`plat::fs`).
#[cfg(target_arch = "wasm32")]
pub fn scan(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = crate::plat::fs::tree(dir).into_iter().filter(|p| p.extension().is_some_and(|x| IMAGE_EXTS.contains(&x.to_string_lossy().to_lowercase().as_str()))).collect();
    out.sort();
    out.truncate(MAX_FILES);
    out
}

/// Картинки в папке и её подпапках, по алфавиту.
#[cfg(not(target_arch = "wasm32"))]
pub fn scan(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| IMAGE_EXTS.contains(&x.to_string_lossy().to_lowercase().as_str())) {
                out.push(p);
                if out.len() >= MAX_FILES {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

pub fn pack_key(pack: &Path, inner: &str) -> String {
    format!("pack:{}|{inner}", pack.display())
}

/// Короткое имя ассета по ключу — для подписей.
pub fn label(key: &str) -> String {
    let key = untint(key).1;
    if let Some(t) = builtin(key) {
        return t.0.to_owned();
    }
    let inner = key.rsplit_once('|').map_or(key, |(_, i)| i);
    let file = inner.rsplit(['/', '\\']).next().unwrap_or(inner);
    file.rsplit_once('.').map_or(file, |(n, _)| n).to_owned()
}

/// Где лежат байты картинки из пака.
pub type Sources = Arc<RwLock<HashMap<String, (PathBuf, u64, u64)>>>;

/// Ключ картинки встроенного набора: `set:cyberpunk/objects/Sofa_Neon_A_2x1.webp`.
pub const SET: &str = "set:";

/// Подписи наборов на полке. Самих картинок в программе нет (их рисовал генератор,
/// убраны 05.12.2026): наборы читаются только из своей папки, `own/sets/<набор>/…`.
pub const SET_TITLES: [(&str, &str); 8] = [
    ("cyberpunk", "Киберпанк"),
    ("bridges", "Мосты"),
    ("bushes", "Кусты"),
    ("ground", "Земля"),
    ("scifi", "Sci-fi"),
    ("steampunk", "Стимпанк"),
    ("swamp", "Болото"),
    ("trees", "Деревья"),
];

/// Набор ассета (`cyberpunk`), если он из набора своей папки. Киберпанк идёт
/// только в свой генератор, прочие наборы — как своя папка.
pub fn set_of(key: &str) -> Option<&str> {
    key.strip_prefix(SET)?.split('/').next()
}

/// Своя папка картинок: перекрывает встроенные под теми же ключами, и карты не меняются.
/// `own/builtin/<имя>.webp|png` и `own/sets/<набор>/<вид>/<файл>` рядом с программой;
/// другое место — переменная `KARTOGRAF_OWN`.
pub fn own_dir() -> Option<&'static Path> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let dir = std::env::var_os("KARTOGRAF_OWN").map(PathBuf::from).or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("own")))?;
        dir.is_dir().then_some(dir)
    })
    .as_deref()
}

/// Файл замены для ключа `builtin:` или `set:` в папке `dir`, если он там есть.
fn own_file(dir: &Path, key: &str) -> Option<PathBuf> {
    // Ключ приходит из файла карты: только простые имена, без выходов из папки.
    let plain = |rel: &str| Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if let Some(rel) = key.strip_prefix(SET) {
        plain(rel).then(|| dir.join("sets").join(rel)).filter(|p| p.is_file())
    } else {
        let id = key.strip_prefix(BUILTIN).filter(|id| plain(id))?;
        ["webp", "png"].iter().map(|ext| dir.join("builtin").join(format!("{id}.{ext}"))).find(|p| p.is_file())
    }
}

/// Наборы своей папки `dir/sets/<набор>/<вид>/<файл>` на полке — как своя папка:
/// «Киберпанк/objects/…», ключ `set:<набор>/<вид>/<файл>`.
fn set_assets(dir: Option<&Path>) -> Vec<Asset> {
    let Some(base) = dir.map(|d| d.join("sets")) else { return Vec::new() };
    let mut rels: Vec<String> = scan(&base).iter().filter_map(|p| Some(p.strip_prefix(&base).ok()?.to_string_lossy().replace('\\', "/"))).collect();
    rels.sort();
    rels.iter()
        .filter_map(|rel| {
            let kind = kind_of(rel, false)?;
            let (set, rest) = rel.split_once('/')?;
            let title = SET_TITLES.iter().find(|t| t.0 == set).map_or(set, |t| t.1);
            Some(Asset::new(format!("{SET}{rel}"), &format!("{title}/{rest}"), kind))
        })
        .collect()
}

fn own_bytes(dir: &Path, key: &str) -> Option<Vec<u8>> {
    std::fs::read(own_file(dir, key)?).ok()
}

/// Файл своей папки, что заменяет встроенную картинку `key` (для кэша снимков).
pub fn own_replacement(key: &str) -> Option<PathBuf> {
    own_file(own_dir()?, untint(key).1)
}

fn read_source(key: &str, sources: &Sources) -> Result<Vec<u8>, String> {
    let key = untint(key).1;
    if let Some(bytes) = own_dir().and_then(|dir| own_bytes(dir, key)) {
        return Ok(bytes);
    }
    if key.starts_with(SET) {
        Err(format!("нет картинки набора {key}: наборы лежат только в своей папке (own/sets)"))
    } else if key.starts_with(BUILTIN) {
        builtin(key).map(|t| t.1.to_vec()).ok_or_else(|| format!("нет встроенной картинки {key}"))
    } else if key.starts_with("pack:") {
        let src = sources.read().ok().and_then(|s| s.get(key).cloned());
        let (file, offset, size) = src.ok_or("пак с этой картинкой не подключён")?;
        pck::read_bytes(&file, offset, size)
    } else {
        crate::plat::fs::read(Path::new(key)).map_err(|e| e.to_string())
    }
}

struct Job {
    key: String,
    level: u8,
}

struct Done {
    key: String,
    level: u8,
    result: Result<(ColorImage, [u32; 2]), String>,
}

enum Slot {
    Loading,
    Ready { tex: TextureHandle, size: [u32; 2], used: u64 },
    Failed,
}

pub struct Textures {
    /// Ключ и размер ([`THUMB`], [`FULL`]).
    slots: HashMap<(String, u8), Slot>,
    /// Брать картинку по размеру на экране; выключено — всегда полную (выгрузка для Foundry).
    pub lod: bool,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    pub sources: Sources,
    frame: u64,
    /// В браузере потоков нет: заказы ждут здесь, и кадр разбирает их сам.
    #[cfg(target_arch = "wasm32")]
    queue: Receiver<Job>,
    /// Отложенные кадром заказы: миниатюры вперёд, крупные следом.
    #[cfg(target_arch = "wasm32")]
    backlog: (std::collections::VecDeque<Job>, std::collections::VecDeque<Job>),
}

/// Раскрыть заказанную картинку: тень, разнообразный пол или обычная.
fn load_job(job: &Job, sources: &Sources) -> Result<(ColorImage, [u32; 2]), String> {
    if let Some(floor) = job.key.strip_prefix(HEIGHT) {
        let (img, size) = load_job(&Job { key: floor.to_owned(), level: FULL }, sources)?;
        let id = untint(floor.strip_prefix(VARY).unwrap_or(floor)).1.strip_prefix(BUILTIN);
        return Ok((height_image(&img, size[0] as f32 / PX_PER_CELL, id.is_some_and(|id| LIGHT_SEAMS.contains(&id))), size));
    }
    let shadow = job.key.strip_prefix(SHADOW).and_then(|rest| rest.split_once(':'));
    if let Some((blur, inner)) = shadow {
        let blur = blur.parse::<f32>().unwrap_or(3.0) / 10.0;
        read_source(inner, sources).and_then(|bytes| shadow_image(&bytes, blur))
    } else {
        // `vary:` снаружи, `tint:` внутри: перекрашивается уже готовая плитка.
        let (varied, rest) = match job.key.strip_prefix(VARY) {
            Some(inner) => (true, inner),
            None => (false, job.key.as_str()),
        };
        let (tint, inner) = untint(rest);
        let paint = |mut rgba: image::RgbaImage| {
            if let Some(c) = tint {
                tinted(&mut rgba, c);
            }
            rgba
        };
        match varied {
            true if inner.strip_prefix(BUILTIN).is_some_and(|id| QUILTED.contains(&id)) => read_source(inner, sources).and_then(|bytes| decode_rgba(&bytes, side_of(job.level))).map(|(rgba, size)| (to_color_image(&paint(rgba)), size)),
            true => read_source(inner, sources).and_then(|bytes| decode_rgba(&bytes, VARY_SIDE)).map(|(rgba, size)| {
                // Раскладка — по полной картинке, затем уменьшение: у всех размеров она одна,
                // и пол при приближении не перескакивает.
                let big = paint(vary(&rgba, inner));
                let cap = side_of(job.level) * VARY_TIMES;
                let big = if job.level < FULL && big.width().max(big.height()) > cap { image::imageops::thumbnail(&big, cap.min(big.width()), cap.min(big.height())) } else { big };
                (to_color_image(&big), [size[0] * VARY_TIMES, size[1] * VARY_TIMES])
            }),
            false => read_source(inner, sources).and_then(|bytes| decode_rgba(&bytes, FULL_SIDE)).map(|(rgba, size)| {
                // Раскрыта целиком, без уменьшения, — заодно и видимая часть: подоконнику и
                // косяку она нужна в кадре, и считать её там — раскрывать картинку второй раз.
                if [rgba.width(), rgba.height()] == size {
                    remember_shape(inner, &rgba);
                }
                // Меньшие размеры — пополам за шаг в линейном свете, как мипмапы видеокарты:
                // уменьшенная по байтам цвета брусчатка выходила темнее и мягче полной.
                let rgba = if job.level < FULL { halve_linear(&rgba, side_of(job.level)) } else { rgba };
                (to_color_image(&paint(rgba)), size)
            }),
        }
    }
}

impl Textures {
    /// Байты картинки как есть — для выгрузки, где файл нужен целиком.
    pub fn bytes(&self, key: &str) -> Result<Vec<u8>, String> {
        read_source(key, &self.sources)
    }

    /// Картинка целиком, в цвете ключа (`tint:`): перекрашенный ковёр уходит в
    /// выгрузку перекрашенным, как в окне.
    pub fn rgba(&self, key: &str) -> Result<image::RgbaImage, String> {
        decode_tinted(key, &self.bytes(key)?)
    }

    pub fn new(ctx: &egui::Context) -> Self {
        let (jobs, job_rx) = channel::<Job>();
        let (done_tx, done) = channel::<Done>();
        let sources: Sources = Arc::default();
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (done_tx, ctx);
            return Self { slots: HashMap::new(), lod: true, jobs, done, sources, frame: 0, queue: job_rx, backlog: Default::default() };
        }
        #[cfg(not(target_arch = "wasm32"))]
        let job_rx = Arc::new(Mutex::new(job_rx));
        #[cfg(not(target_arch = "wasm32"))]
        for _ in 0..WORKERS {
            let (rx, tx, sources, ctx) = (job_rx.clone(), done_tx.clone(), sources.clone(), ctx.clone());
            std::thread::spawn(move || {
                loop {
                    let job = match rx.lock() {
                        Ok(r) => match r.recv() {
                            Ok(j) => j,
                            Err(_) => return,
                        },
                        Err(_) => return,
                    };
                    let result = load_job(&job, &sources);
                    if tx.send(Done { key: job.key, level: job.level, result }).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self { slots: HashMap::new(), lod: true, jobs, done, sources, frame: 0 }
    }

    /// Раз в кадр: забрать готовые картинки и выбросить лишние миниатюры.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        #[cfg(target_arch = "wasm32")]
        {
            // Картинку из пака раскрывает сам браузер (`createImageBitmap`, вне
            // основного потока и в разы быстрее декодера в wasm) — она придёт позже.
            // Остальное (тени, разнообразный пол, встроенные) — здесь, миниатюры первыми.
            while let Ok(job) = self.queue.try_recv() {
                if web_decode(&job, &self.sources) {
                    continue;
                }
                if job.level == THUMB { self.backlog.0.push_back(job) } else { self.backlog.1.push_back(job) }
            }
            let mut busy = false;
            if let Ok(v) = crate::plat::web::call("kartografTakeDecoded", &[]) {
                for item in js_sys::Array::from(&v).iter() {
                    busy = true;
                    let get = |k: &str| js_sys::Reflect::get(&item, &k.into()).ok();
                    let key = get("key").and_then(|v| v.as_string()).unwrap_or_default();
                    let thumb = get("thumb").and_then(|v| v.as_bool()).unwrap_or(false);
                    let num = |k: &str| get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as usize;
                    let slot = match get("data").filter(|d| !d.is_undefined() && !d.is_null()) {
                        Some(d) => {
                            let px = js_sys::Uint8ClampedArray::new(&d).to_vec();
                            let (w, h) = (num("w"), num("h"));
                            if px.len() == w * h * 4 && w > 0 {
                                let image = ColorImage::from_rgba_unmultiplied([w, h], &px);
                                Slot::Ready { tex: ctx.load_texture(&key, image, TEX_OPTIONS), size: [num("ow") as u32, num("oh") as u32], used: self.frame }
                            } else {
                                Slot::Failed
                            }
                        }
                        None => Slot::Failed,
                    };
                    self.slots.insert((key, if thumb { THUMB } else { FULL }), slot);
                }
            }
            // Не дольше ~12 мс за кадр, остальное — в следующих.
            let started = crate::plat::Instant::now();
            while started.elapsed().as_millis() < 12 {
                let Some(job) = self.backlog.0.pop_front().or_else(|| self.backlog.1.pop_front()) else { break };
                busy = true;
                let result = load_job(&job, &self.sources);
                self.slots.insert((job.key.clone(), job.level), match result {
                    Ok((image, size)) => Slot::Ready { tex: ctx.load_texture(&job.key, image, TEX_OPTIONS), size, used: self.frame },
                    Err(_) => Slot::Failed,
                });
            }
            let waiting = crate::plat::web::call("kartografDecoding", &[]).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) > 0.0;
            if busy || waiting || !self.backlog.0.is_empty() || !self.backlog.1.is_empty() {
                ctx.request_repaint();
            }
        }
        while let Ok(d) = self.done.try_recv() {
            let slot = match d.result {
                Ok((image, size)) => Slot::Ready { tex: ctx.load_texture(&d.key, image, TEX_OPTIONS), size, used: self.frame },
                Err(_) => Slot::Failed,
            };
            self.slots.insert((d.key, d.level), slot);
        }
        let thumbs = self.slots.keys().filter(|k| k.1 == THUMB).count();
        if thumbs > THUMB_BUDGET {
            let cutoff = self.frame.saturating_sub(120);
            self.slots.retain(|k, s| k.1 != THUMB || !matches!(s, Slot::Ready { used, .. } if *used < cutoff));
        }
        self.evict_full();
    }

    /// Полные картинки сверх [`FULL_BUDGET`]: выгрузить давно не показанные.
    fn evict_full(&mut self) {
        // Мипмапы добавляют треть.
        let bytes = |t: &TextureHandle| t.size()[0] * t.size()[1] * 4 * 4 / 3;
        let mut total = 0;
        let mut idle = Vec::new();
        let cutoff = self.frame.saturating_sub(FULL_IDLE);
        for (k, s) in &self.slots {
            if let (true, Slot::Ready { tex, used, .. }) = (k.1 != THUMB, s) {
                total += bytes(tex);
                if *used < cutoff {
                    idle.push((*used, bytes(tex), k.clone()));
                }
            }
        }
        if total <= FULL_BUDGET {
            return;
        }
        idle.sort_by_key(|i| i.0);
        for (_, b, k) in idle {
            if total <= FULL_BUDGET {
                break;
            }
            self.slots.remove(&k);
            total -= b;
        }
    }

    /// Картинка и её настоящий размер в пикселях. `None` — ещё грузится или не читается.
    pub fn get(&mut self, key: &str, thumb: bool) -> Option<(&TextureHandle, [u32; 2])> {
        self.get_level(key, if thumb { THUMB } else { FULL })
    }

    /// Картинка размера `level` (заказать, если нет).
    fn get_level(&mut self, key: &str, level: u8) -> Option<(&TextureHandle, [u32; 2])> {
        let id = (key.to_owned(), level);
        if !self.slots.contains_key(&id) {
            self.slots.insert(id.clone(), Slot::Loading);
            let _ = self.jobs.send(Job { key: key.to_owned(), level });
            return None;
        }
        match self.slots.get_mut(&id) {
            Some(Slot::Ready { tex, size, used }) => {
                *used = self.frame;
                Some((tex, *size))
            }
            _ => None,
        }
    }

    /// Размер, которого хватит, чтобы вся картинка легла на `need` точек экрана по большей
    /// стороне (у разнообразного пола плитка втрое больше раскрытой картинки).
    fn level_for(&self, key: &str, need: f32) -> u8 {
        if !self.lod {
            return FULL;
        }
        // Разнообразный пол — всегда полный: уменьшенная раскладка выходила заметно мягче
        // (брусчатка «Порта»), а таких картинок на карте единицы.
        if key.starts_with(VARY) {
            return FULL;
        }
        // Только вдали и с запасом вдвое: уменьшенная заранее картинка чуть иначе по тону, чем
        // уменьшенная видеокартой (куст «Затона» светлее, брусчатка «Порта» мягче), — на
        // предмете в 64 точки экрана этого не видно, крупнее — уже заметно. Ближе — полная.
        // Средний размер (512 точек) пробовал — на нём разница уже видна.
        let need = need * 2.0;
        if need <= THUMB_SIDE as f32 { THUMB } else { FULL }
    }

    /// Картинка не мельче `need` точек экрана по большей стороне. Пока нужная раскрывается —
    /// уже готовая другого размера (сперва крупнее): при приближении предмет не пропадает.
    pub fn get_sized(&mut self, key: &str, need: f32) -> Option<(&TextureHandle, [u32; 2])> {
        let level = self.level_for(key, need);
        let ready = |s: &Textures, l: u8| matches!(s.slots.get(&(key.to_owned(), l)), Some(Slot::Ready { .. }));
        if ready(self, level) {
            return self.get_level(key, level);
        }
        // Заказать нужный размер, а показать пока какой есть.
        let _ = self.get_level(key, level);
        let other = [FULL, THUMB].into_iter().find(|&l| l != level && ready(self, l))?;
        self.get_level(key, other)
    }

    /// Картинка, у которой точка исходной картинки — `k` точек экрана (плитка пола).
    /// Исходный размер известен, как только раскрыт любой размер; до того — миниатюра.
    pub fn get_scaled(&mut self, key: &str, k: f32) -> Option<(&TextureHandle, [u32; 2])> {
        let size = [THUMB, FULL].into_iter().find_map(|l| match self.slots.get(&(key.to_owned(), l)) {
            Some(Slot::Ready { size, .. }) => Some(*size),
            _ => None,
        });
        match size {
            Some(s) => self.get_sized(key, s[0].max(s[1]) as f32 * k),
            None if !self.lod => self.get_level(key, FULL),
            None => {
                let _ = self.get_level(key, THUMB);
                None
            }
        }
    }

    /// Высота пола `key` ([`HEIGHT`]) — одного размера на все масштабы.
    pub fn height(&mut self, key: &str) -> Option<(egui::TextureId, [u32; 2])> {
        self.get_level(&format!("{HEIGHT}{key}"), FULL).map(|(t, size)| (t.id(), size))
    }

    /// Сколько картинок в памяти: миниатюр, полных и сколько мегабайт полные.
    pub fn stats(&self) -> serde_json::Value {
        let (mut thumbs, mut full, mut bytes) = (0usize, 0usize, 0usize);
        // По видам ключа: откуда столько картинок.
        let mut kinds: HashMap<String, (usize, usize)> = HashMap::new();
        for (k, s) in &self.slots {
            if let Slot::Ready { tex, .. } = s {
                if k.1 == THUMB {
                    thumbs += 1;
                } else {
                    full += 1;
                    let b = tex.size()[0] * tex.size()[1] * 4 * 4 / 3;
                    bytes += b;
                    let kind = if let Some(rest) = k.0.strip_prefix(BUILTIN) { format!("builtin:{}", rest.split('_').next().unwrap_or("")) } else if k.0.contains(':') && !k.0.starts_with("pack:") && k.0.len() > 2 && k.0.as_bytes()[1] != b':' { k.0.split(':').next().unwrap_or("").to_owned() } else { k.0.rsplit(['/', '\\']).nth(1).unwrap_or("").to_owned() };
                    let e = kinds.entry(kind).or_default();
                    e.0 += 1;
                    e.1 += b;
                }
            }
        }
        let mut kinds: Vec<(String, (usize, usize))> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1.1));
        let top: Vec<serde_json::Value> = kinds.into_iter().take(12).map(|(k, (n, b))| serde_json::json!({"kind": k, "count": n, "mb": b / (1 << 20)})).collect();
        serde_json::json!({"thumbs": thumbs, "full": full, "full_mb": bytes / (1 << 20), "top": top})
    }

    /// Забыть картинки из папки (и их тени): файлы в ней переписаны.
    pub fn forget_dir(&mut self, dir: &Path) {
        let norm = |s: &str| s.replace('\\', "/").to_lowercase();
        let mut d = norm(&dir.to_string_lossy());
        if !d.ends_with('/') {
            d.push('/');
        }
        self.slots.retain(|k, _| !norm(&k.0).contains(&d));
    }

    pub fn failed(&self, key: &str, thumb: bool) -> bool {
        matches!(self.slots.get(&(key.to_owned(), if thumb { THUMB } else { FULL })), Some(Slot::Failed))
    }

    /// Все ли запрошенные картинки уже пришли (для самопроверки).
    pub fn idle(&self) -> bool {
        !self.slots.values().any(|s| matches!(s, Slot::Loading))
    }
}

/// Отдать браузеру картинку из пака: кусок файла он раскроет сам, тень — размоет
/// (`ctx.filter`, то же размытие, что [`shadow_image`]). `false` — не из пака или
/// разнообразный пол: раскрываем здесь.
#[cfg(target_arch = "wasm32")]
fn web_decode(job: &Job, sources: &Sources) -> bool {
    use wasm_bindgen::JsValue;
    let (inner, side, blur) = match job.key.strip_prefix(SHADOW).and_then(|rest| rest.split_once(':')) {
        Some((blur, inner)) => (inner, SHADOW_SIDE, blur.parse::<f32>().unwrap_or(3.0) / 10.0),
        None => (job.key.as_str(), if job.level == THUMB { THUMB_SIDE } else { FULL_SIDE }, 0.0),
    };
    // Своя папка в модуле — файлы из окна браузера: их тоже раскрывает браузер.
    let own = || -> Option<(PathBuf, u64, u64)> {
        let size = crate::plat::web::call("kartografFileSize", &[JsValue::from_str(inner)]).ok()?.as_f64()?;
        Some((PathBuf::from(inner), 0, size as u64))
    };
    let found = if inner.starts_with("pack:") {
        sources.read().ok().and_then(|s| s.get(inner).cloned())
    } else if inner.starts_with('/') {
        own()
    } else {
        None
    };
    let Some((file, offset, size)) = found else { return false };
    let args = [
        JsValue::from_str(&job.key),
        JsValue::from_bool(job.level == THUMB),
        JsValue::from_str(&file.to_string_lossy()),
        JsValue::from_f64(offset as f64),
        JsValue::from_f64(size as f64),
        JsValue::from_f64(side as f64),
        JsValue::from_f64(blur as f64),
        JsValue::from_f64(PX_PER_CELL as f64),
    ];
    // Браузер без размытия на холсте вернёт `false` — тогда тень считаем сами.
    crate::plat::web::call("kartografDecode", &args).is_ok_and(|v| v.as_bool() != Some(false))
}

/// Картинка, уменьшенная пополам столько раз, чтобы большая сторона стала не больше
/// `max_side`: каждый шаг — среднее четырёх точек в линейном свете с учётом прозрачности,
/// как строит мипмапы видеокарта у sRGB-картинки.
fn halve_linear(img: &image::RgbaImage, max_side: u32) -> image::RgbaImage {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }));
    let to_srgb = |l: f32| {
        let c = if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
        (c * 255.0).round().clamp(0.0, 255.0) as u8
    };
    let mut cur = img.clone();
    while cur.width().max(cur.height()) > max_side && cur.width().max(cur.height()) > 1 {
        let (w, h) = (cur.width(), cur.height());
        let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
        let mut out = image::RgbaImage::new(nw, nh);
        for y in 0..nh {
            for x in 0..nw {
                let (mut sum, mut alpha) = ([0f32; 3], 0f32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = cur.get_pixel((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1)).0;
                    let a = p[3] as f32 / 255.0;
                    for c in 0..3 {
                        sum[c] += lut[p[c] as usize] * a;
                    }
                    alpha += a;
                }
                let px = if alpha > 0.0 { [to_srgb(sum[0] / alpha), to_srgb(sum[1] / alpha), to_srgb(sum[2] / alpha), (alpha / 4.0 * 255.0).round() as u8] } else { [0, 0, 0, 0] };
                out.put_pixel(x, y, image::Rgba(px));
            }
        }
        cur = out;
    }
    cur
}

/// Картинка не крупнее `max_side` и её настоящий размер.
fn decode_rgba(bytes: &[u8], max_side: u32) -> Result<(image::RgbaImage, [u32; 2]), String> {
    let picture = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let size = [picture.width(), picture.height()];
    let picture = if size[0].max(size[1]) > max_side { picture.thumbnail(max_side, max_side) } else { picture };
    Ok((picture.to_rgba8(), size))
}

/// Тень объекта: силуэт по прозрачности, размытый тремя проходами ящика
/// (почти по Гауссу), с полями под размытие. Картинка мелкая — тень мягкая,
/// подробности ей ни к чему.
pub fn shadow_image(bytes: &[u8], blur_cells: f32) -> Result<(ColorImage, [u32; 2]), String> {
    let (small, orig) = decode_rgba(bytes, SHADOW_SIDE)?;
    // Размытой тени мелкие подробности ни к чему: точек на клетку — столько, чтобы радиус
    // размытия был в несколько точек. Тень с размытием в клетку — 8 точек на клетку, а не
    // 50: у предмета десять слоёв тени со своим размытием, и на «Иерихоне» 457 предметов
    // держали 1308 таких картинок — 1,9 ГБ.
    let cells = (orig[0] as f32 / PX_PER_CELL).max(1e-3);
    let want = (SHADOW_RADIUS_PX * 2.0 / blur_cells.max(1e-3)).max(SHADOW_MIN_PPC);
    let small = if (small.width() as f32 / cells) > want * 1.25 {
        let k = want * cells / small.width() as f32;
        let (nw, nh) = (((small.width() as f32 * k).round() as u32).max(8), ((small.height() as f32 * k).round() as u32).max(8));
        image::imageops::resize(&small, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        small
    };
    let (w, h) = (small.width() as usize, small.height() as usize);
    let ppc = w as f32 / cells;
    let r = ((blur_cells * ppc / 2.0).round() as usize).clamp(1, 64);
    let pad = 3 * r + 1;
    let (pw, ph) = (w + 2 * pad, h + 2 * pad);
    let mut a = vec![0f32; pw * ph];
    for (x, y, p) in small.enumerate_pixels() {
        a[(y as usize + pad) * pw + x as usize + pad] = p.0[3] as f32;
    }
    let mut tmp = vec![0f32; pw * ph];
    for _ in 0..3 {
        box_pass(&a, &mut tmp, pw, ph, r, true);
        box_pass(&tmp, &mut a, pw, ph, r, false);
    }
    let rgba: Vec<u8> = a.iter().flat_map(|&v| [0, 0, 0, v.round().clamp(0.0, 255.0) as u8]).collect();
    Ok((ColorImage::from_rgba_unmultiplied([pw, ph], &rgba), [pad as u32, w as u32]))
}

/// Скользящее среднее по строкам или столбцам, окно 2r+1, за краем — пусто.
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, rows: bool) {
    let (n, lines) = if rows { (w, h) } else { (h, w) };
    let at = |line: usize, k: usize| if rows { line * w + k } else { k * w + line };
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let mut sum = 0.0;
        for k in 0..=r.min(n - 1) {
            sum += src[at(line, k)];
        }
        for k in 0..n {
            dst[at(line, k)] = sum * norm;
            if k + r + 1 < n {
                sum += src[at(line, k + r + 1)];
            }
            if k >= r {
                sum -= src[at(line, k - r)];
            }
        }
    }
}

/// Размытие тремя проходами ящика по картинке, у которой края сходятся (плитка).
fn blur_round(a: &mut Vec<f32>, w: usize, h: usize, r: usize) {
    let mut out = vec![0f32; a.len()];
    for pass in 0..6 {
        let rows = pass % 2 == 0;
        let (n, lines) = if rows { (w, h) } else { (h, w) };
        let r = r.min((n - 1) / 2);
        let at = |line: usize, k: usize| if rows { line * w + k } else { k * w + line };
        let norm = 1.0 / (2 * r + 1) as f32;
        for line in 0..lines {
            let mut sum: f32 = (0..=2 * r).map(|k| a[at(line, (k + n - r) % n)]).sum();
            for k in 0..n {
                out[at(line, k)] = sum * norm;
                sum += a[at(line, (k + r + 1) % n)] - a[at(line, (k + n - r) % n)];
            }
        }
        std::mem::swap(a, &mut out);
    }
}

/// Высота пола по его картинке: шов — чёрный, верх камня — белый, а промежуточных поровну
/// (доля точек темнее `v` и есть `v`). У земли FA высота записана в прозрачности, у прочих
/// берётся светлота против окрестности: шов темнее камня рядом (`light` — светлее). `cells` —
/// ширина плитки в клетках.
pub fn height_image(img: &ColorImage, cells: f32, light: bool) -> ColorImage {
    let (w, h) = (img.size[0], img.size[1]);
    if w == 0 || h == 0 {
        return img.clone();
    }
    // Уменьшить средним: подробности мельче шва только рябят.
    let ppc = w as f32 / cells.max(1e-3);
    let k = (ppc / HEIGHT_PPC).max(w.max(h) as f32 / HEIGHT_SIDE as f32).max(1.0);
    let (nw, nh) = (((w as f32 / k).round() as usize).max(1), ((h as f32 / k).round() as usize).max(1));
    let (mut lum, mut alpha, mut count) = (vec![0f32; nw * nh], vec![0f32; nw * nh], vec![0f32; nw * nh]);
    for (y, row) in img.pixels.chunks_exact(w).enumerate() {
        let line = (y * nh / h) * nw;
        for (x, p) in row.iter().enumerate() {
            let o = line + x * nw / w;
            // Цвет в картинке уже умножен на прозрачность.
            let a = p.a() as f32;
            let c = 0.3 * p.r() as f32 + 0.59 * p.g() as f32 + 0.11 * p.b() as f32;
            lum[o] += if a > 0.0 { c * 255.0 / a } else { 0.0 };
            alpha[o] += a;
            count[o] += 1.0;
        }
    }
    for (o, n) in count.iter().enumerate() {
        lum[o] /= n.max(1.0) * 255.0;
        alpha[o] /= n.max(1.0) * 255.0;
    }
    let spread = |v: &[f32]| {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / v.len() as f32).sqrt()
    };
    let ppc = nw as f32 / cells.max(1e-3);
    let radius = |cells: f32| ((cells * ppc).round() as usize).max(1);
    // Две окрестности: по узкой виден тонкий шов, по широкой середина большой плиты не
    // оказывается ниже её краёв.
    let (mut wide, mut far) = (lum.clone(), lum.clone());
    blur_round(&mut lum, nw, nh, radius(0.018));
    blur_round(&mut wide, nw, nh, radius(0.22));
    blur_round(&mut far, nw, nh, radius(0.7));
    wide.iter_mut().zip(&far).for_each(|(w, f)| *w = (*w + f) / 2.0);
    let mut near: Vec<f32> = lum.iter().zip(&wide).map(|(a, b)| if light { b - a } else { a - b }).collect();
    if spread(&alpha) > 0.03 {
        // Верх камней у FA срезан ровно: светлота решает, который из них выше.
        let even = 0.15 * spread(&alpha) / spread(&near).max(1e-4);
        blur_round(&mut alpha, nw, nh, radius(0.008));
        near.iter_mut().zip(&alpha).for_each(|(n, a)| *n = *n * even + a);
    }
    let (lo, hi) = near.iter().fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    const BINS: usize = 4096;
    if hi - lo < 1e-5 {
        return ColorImage::filled([nw, nh], egui::Color32::from_gray(128));
    }
    let bin = |v: f32| (((v - lo) / (hi - lo) * (BINS - 1) as f32) as usize).min(BINS - 1);
    let mut hist = vec![0u32; BINS];
    near.iter().for_each(|&v| hist[bin(v)] += 1);
    let (mut sum, total) = (0f32, near.len() as f32);
    let rank: Vec<u8> = hist
        .iter()
        .map(|&n| {
            let mid = (sum + n as f32 / 2.0) / total;
            sum += n as f32;
            (mid * 255.0).round() as u8
        })
        .collect();
    ColorImage::new([nw, nh], near.iter().map(|&v| egui::Color32::from_gray(rank[bin(v)])).collect())
}

fn to_color_image(rgba: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

/// «Разнообразие» против заметного повтора плитки. Из бесшовной картинки собирается
/// плитка в [`VARY_TIMES`] раз больше: сетка 6×6 кусков по полплитки, у каждого свой
/// случайный сдвиг и, через раз, поворот на пол-оборота. Переходы между кусками
/// узкие и мягкие, смешивание сохраняет разброс (Heitz — Neyret), чтобы на стыках
/// рисунок не мутнел. Сетка кусков замкнута, поэтому большая плитка тоже бесшовна.
/// Случайность — от ключа ассета: одна картинка всегда раскладывается одинаково.
/// Поворот только на пол-оборота: он не меняет направление линий, и волны снега
/// или ряби не ложатся крест-накрест. Доски и кладку разнообразие всё равно ломает —
/// в переходах швы двоятся; оно для травы, земли, воды, снега.
pub fn vary(src: &image::RgbaImage, seed: &str) -> image::RgbaImage {
    const PATCHES: i64 = 6;
    let (w, h) = (src.width() as i64, src.height() as i64);
    let (cw, ch) = (w * VARY_TIMES as i64, h * VARY_TIMES as i64);
    if w == 0 || h == 0 {
        return src.clone();
    }
    let mut rng = crate::generate::Rng::new(seed);
    let patches: Vec<(i64, i64, bool)> = (0..PATCHES * PATCHES)
        .map(|_| ((rng.random() * w as f64) as i64, (rng.random() * h as f64) as i64, rng.chance(0.5)))
        .collect();
    let mut mean = [0f64; 4];
    for p in src.pixels() {
        for c in 0..4 {
            mean[c] += p[c] as f64;
        }
    }
    let mean = mean.map(|m| (m / (w * h) as f64) as f32);
    // Доля соседнего куска на отрезке между центрами: переход — треть промежутка.
    let share = |t: f32| {
        let t = ((t - 0.5) * 3.0 + 0.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let along = |v: i64, step: f32| {
        let u = (v as f32 + 0.5) / step - 0.5;
        let i = u.floor();
        let s = share(u - i);
        [(i as i64, 1.0 - s), (i as i64 + 1, s)]
    };
    let (pw, ph) = (cw as f32 / PATCHES as f32, ch as f32 / PATCHES as f32);
    let mut out = image::RgbaImage::new(cw as u32, ch as u32);
    for y in 0..ch {
        let ys = along(y, ph);
        for x in 0..cw {
            let xs = along(x, pw);
            let (mut sum, mut sq, mut alpha) = ([0f32; 3], 0f32, 0f32);
            for &(j, wy) in &ys {
                for &(i, wx) in &xs {
                    let wgt = wx * wy;
                    if wgt < 1e-4 {
                        continue;
                    }
                    let (ox, oy, turned) = patches[(j.rem_euclid(PATCHES) * PATCHES + i.rem_euclid(PATCHES)) as usize];
                    let (a, b) = if turned { (-x, -y) } else { (x, y) };
                    let p = src.get_pixel((a + ox).rem_euclid(w) as u32, (b + oy).rem_euclid(h) as u32);
                    for c in 0..3 {
                        sum[c] += wgt * (p[c] as f32 - mean[c]);
                    }
                    alpha += wgt * p[3] as f32;
                    sq += wgt * wgt;
                }
            }
            let k = 1.0 / sq.sqrt().max(1e-4);
            let px = [0, 1, 2].map(|c| (mean[c] + sum[c] * k).round().clamp(0.0, 255.0) as u8);
            out.put_pixel(x as u32, y as u32, image::Rgba([px[0], px[1], px[2], alpha.round().clamp(0.0, 255.0) as u8]));
        }
    }
    out
}

/// Все ассеты: из папки и из паков. Оглавления паков читаются в фоне.
pub struct Library {
    pub assets: Vec<Asset>,
    pub packs: Vec<(PathBuf, Result<usize, String>)>,
    pending: usize,
    tx: Sender<(PathBuf, Result<pck::Pack, String>)>,
    rx: Receiver<(PathBuf, Result<pck::Pack, String>)>,
    /// Ассеты из папки — отдельно, чтобы смена папки не трогала паки.
    folder: Vec<Asset>,
    from_packs: Vec<Asset>,
    /// Объединённые из нескольких объектов (`App::bake`) — папка в данных программы.
    baked: Vec<Asset>,
    /// Предметы из клиента WoW (`crate::wow`) — тоже папка в данных программы.
    wow: Vec<Asset>,
    /// Предметы из свободных наборов 3D-моделей CC0 — своя папка в данных программы, отдельно
    /// от WoW: их можно отдавать, модели WoW — нет.
    cc0: Vec<Asset>,
    /// Разобранное по слотам генератора ([`Library::sorted`]), пока список ассетов не сменился.
    sorted: std::cell::RefCell<HashMap<(bool, bool), std::rc::Rc<crate::palette::Sorted>>>,
}

impl Default for Library {
    fn default() -> Self {
        let (tx, rx) = channel();
        let mut library = Self { assets: Vec::new(), packs: Vec::new(), pending: 0, tx, rx, folder: Vec::new(), from_packs: Vec::new(), baked: Vec::new(), wow: Vec::new(), cc0: Vec::new(), sorted: Default::default() };
        library.rebuild();
        library
    }
}

impl Library {
    pub fn set_folder(&mut self, dir: &Path) {
        // Файлы своей папки могли смениться: их видимые части считать заново.
        forget_shapes();
        // Свои живые механизмы: `live.json` в корне папки — «начало имени файла → раскладка».
        let live = crate::plat::fs::read(&dir.join("live.json")).ok().and_then(|b| String::from_utf8(b).ok());
        crate::map::set_live_table(live.map(|text| crate::map::parse_live_table(&text)).unwrap_or_default());
        self.folder = scan(dir)
            .into_iter()
            .filter_map(|p| {
                let inner = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().into_owned();
                if is_technical_map(&inner) {
                    return None;
                }
                let kind = kind_of(&inner, false)?;
                Some(Asset::new(p.to_string_lossy().into_owned(), &inner, kind))
            })
            .collect();
        self.rebuild();
    }

    /// Папка объединённых объектов: всё в ней — объекты, под папкой «Запечённые».
    pub fn set_baked(&mut self, dir: &Path) {
        self.baked = scan(dir)
            .into_iter()
            .map(|p| {
                let inner = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().into_owned();
                Asset::new(p.to_string_lossy().into_owned(), &format!("Запечённые/{inner}"), Kind::Object)
            })
            .collect();
        self.rebuild();
    }

    /// Папка предметов из WoW: всё в ней — объекты, под папкой «WoW» с путём модели в игре.
    pub fn set_wow(&mut self, dir: &Path) {
        self.wow = scan(dir)
            .into_iter()
            .map(|p| {
                let inner = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                Asset::new(p.to_string_lossy().into_owned(), &format!("WoW/{inner}"), Kind::Object)
            })
            .collect();
        self.rebuild();
    }

    pub fn set_cc0(&mut self, dir: &Path) {
        self.cc0 = scan(dir)
            .into_iter()
            .map(|p| {
                let inner = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                Asset::new(p.to_string_lossy().into_owned(), &format!("CC0/{inner}"), Kind::Object)
            })
            .collect();
        self.rebuild();
    }

    pub fn add_pack(&mut self, file: PathBuf) {
        if self.packs.iter().any(|(f, _)| *f == file) {
            return;
        }
        self.packs.push((file.clone(), Ok(0)));
        self.pending += 1;
        let tx = self.tx.clone();
        crate::plat::spawn(move || {
            let r = pck::read_index(&file);
            let _ = tx.send((file, r));
        });
    }

    pub fn loading(&self) -> bool {
        self.pending > 0
    }

    /// Забрать прочитанные оглавления. `true` — список ассетов изменился.
    pub fn poll(&mut self, textures: &Textures) -> bool {
        let mut changed = false;
        while let Ok((file, result)) = self.rx.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            let status = match result {
                Ok(pack) => {
                    let mut sources = textures.sources.write().unwrap_or_else(|e| e.into_inner());
                    let before = self.from_packs.len();
                    for e in &pack.entries {
                        let Some(kind) = kind_of(&e.path, true) else { continue };
                        if is_technical_map(&e.path) {
                            continue;
                        }
                        let key = pack_key(&pack.file, &e.path);
                        sources.insert(key.clone(), (pack.file.clone(), e.offset, e.size));
                        let inner = e.path.strip_prefix("textures/").unwrap_or(&e.path);
                        let inner = inner.split_once('/').map_or(inner, |(_, rest)| rest);
                        self.from_packs.push(Asset::new(key, &format!("{}/{inner}", pack.name), kind));
                    }
                    Ok(self.from_packs.len() - before)
                }
                Err(e) => Err(e),
            };
            if let Some(slot) = self.packs.iter_mut().find(|(f, _)| *f == file) {
                slot.1 = status;
            }
            changed = true;
        }
        if changed {
            self.rebuild();
        }
        changed
    }

    fn rebuild(&mut self) {
        let textures = BUILTIN_TEXTURES.iter().map(|t| Asset::new(format!("{BUILTIN}{}", t.0), &format!("Встроенные/{}", t.1), Kind::Floor));
        let objects = BUILTIN_OBJECTS.iter().map(|t| Asset::new(format!("{BUILTIN}{}", t.0), &format!("Встроенные/{}", t.1), Kind::Object));
        let walls = BUILTIN_WALLS.iter().map(|t| Asset::new(format!("{BUILTIN}{}", t.0), &format!("Встроенные/{}", t.1), Kind::Wall));
        let portals = BUILTIN_PORTALS.iter().map(|t| Asset::new(format!("{BUILTIN}{}", t.0), &format!("Встроенные/{}", t.1), Kind::Door));
        let roofs = BUILTIN_ROOFS.iter().map(|t| Asset::new(format!("{BUILTIN}{}", t.0), &format!("Встроенные/{}", t.1), Kind::Roof));
        let sets = set_assets(own_dir());
        let builtin = textures.chain(objects).chain(walls).chain(portals).chain(roofs).chain(sets);
        self.assets = builtin.chain(self.baked.iter().cloned()).chain(self.wow.iter().cloned()).chain(self.cc0.iter().cloned()).chain(self.folder.iter().cloned()).chain(self.from_packs.iter().cloned()).collect();
        self.sorted.get_mut().clear();
    }

    /// Библиотека по слотам генератора: свои ассеты и паки (`own`), набор киберпанка
    /// (`cyber`). Разбирается один раз на список ассетов, а не на каждую постройку:
    /// любая его смена идёт через `rebuild`, он же и забывает разобранное.
    pub fn sorted(&self, own: bool, cyber: bool) -> std::rc::Rc<crate::palette::Sorted> {
        self.sorted
            .borrow_mut()
            .entry((own, cyber))
            .or_insert_with(|| {
                std::rc::Rc::new(crate::palette::Sorted::new(self.assets.iter().filter(|a| match set_of(&a.key) {
                    Some("cyberpunk") => cyber,
                    _ => own,
                })))
            })
            .clone()
    }

    /// Есть ли на полке набор `set` (`cyberpunk`) — он бывает только в своей папке.
    pub fn has_set(&self, set: &str) -> bool {
        self.assets.iter().any(|a| set_of(&a.key) == Some(set))
    }

    /// Номера ассетов нужного вида, подходящих под строку поиска.
    pub fn filter(&self, kind: Kind, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        self.assets.iter().enumerate().filter(|(_, a)| a.kind == kind && a.matches(&words)).map(|(i, _)| i).collect()
    }

    /// Найденное по семьям: порядок — по первому представителю семьи.
    pub fn group(&self, found: &[usize]) -> Vec<Vec<usize>> {
        let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for &i in found {
            match at.entry(self.assets[i].family.as_str()) {
                std::collections::hash_map::Entry::Occupied(e) => groups[*e.get()].push(i),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(groups.len());
                    groups.push(vec![i]);
                }
            }
        }
        groups
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn search_ranks_whole_words_and_the_exact_name_first() {
        let a = |inner: &str| Asset::new(format!("pack:x|{inner}"), inner, Kind::Object);
        let lib = [
            a("FA/Writing/Wax_Tablet_Pen_Wood_A1_1x1.webp"),
            a("FA/Furniture/Broken/Table_Small_Wood_Ashen_Fallen_A1_2x1.webp"),
            a("FA/Furniture/Table_Small_Wood_Ashen_A1_2x1.webp"),
            a("FA/Furniture/Damaged/Chair_Damaged_Wood_Ashen_A_1x1.webp"),
            a("FA/Furniture/Chair_Wood_Ashen_Upholstered_A1_1x1.webp"),
            a("FA/Furniture/Chair_Wood_Ashen_A_1x1.webp"),
            a("FA/Desert/Palm_Tree_Frond_Green_B1_1x2.webp"),
            a("FA/Trees/Tree_Green_B1_4x4.webp"),
        ];
        let rank = |q: &str| {
            let words = name_tokens(q);
            let mut hits: Vec<(f32, &str)> = lib.iter().filter_map(|x| Some((x.score(&words)?, x.name.as_str()))).collect();
            hits.sort_by(|p, q| q.0.total_cmp(&p.0));
            hits.into_iter().map(|(_, n)| n).collect::<Vec<_>>()
        };
        let t = rank("table wood");
        assert_eq!(t[0], "Table_Small_Wood_Ashen_A1_2x1", "{t:?}");
        assert_eq!(t.last().copied(), Some("Wax_Tablet_Pen_Wood_A1_1x1"), "table внутри tablet — последним: {t:?}");
        assert_eq!(rank("Chair_Wood_Ashen_A_1x1")[0], "Chair_Wood_Ashen_A_1x1");
        assert_eq!(rank("Chair_Wood_Ashen_A")[0], "Chair_Wood_Ashen_A_1x1", "без хвоста размера");
        assert_eq!(rank("Tree_Green_B1")[0], "Tree_Green_B1_4x4");
        assert_eq!(rank("chair")[2], "Chair_Damaged_Wood_Ashen_A_1x1", "сломанное — после целых");
        assert_eq!(rank("damaged chair")[0], "Chair_Damaged_Wood_Ashen_A_1x1", "названное — не штрафуется");
        assert!(lib[1].mentions(&name_tokens("fallen")) && !lib[2].mentions(&name_tokens("fallen")));
    }

    #[test]
    fn engine_maps_are_not_library_pictures() {
        assert!(is_technical_map("textures/terrain/Dirt_E_01_height.webp"));
        assert!(is_technical_map("Stone_Normal.png") && is_technical_map("pack:x|t/Wood_roughness.jpg"));
        assert!(!is_technical_map("textures/patterns/Square_Tiles_HeightMap_Overlay_A.png"));
        assert!(!is_technical_map("Dirt_A_01.jpg"));
        assert_eq!(name_tokens("Square_Tiles_HeightMap_Overlay A"), ["square", "tiles", "height", "map", "overlay", "a"]);
        assert_eq!(name_tokens("Stool_Wood_Ashen_A1_1x1"), ["stool", "wood", "ashen", "a1", "1x1"]);
    }
}

#[cfg(test)]
mod tests {

    /// Плитка 256×256 в две клетки: камни по 64 точки, швы между ними по 8.
    fn masonry(stone: [u8; 4], seam: [u8; 4]) -> ColorImage {
        let px = |k: usize| if k % 64 < 8 { seam } else { stone };
        ColorImage::from_rgba_unmultiplied([256, 256], &(0..256 * 256).flat_map(|k| if (k / 256) % 64 < 8 { seam } else { px(k % 256) }).collect::<Vec<u8>>())
    }

    /// Высота в середине шва и в середине камня.
    fn seam_and_stone(img: &ColorImage) -> (u8, u8) {
        let at = |x: usize, y: usize| img.pixels[(y * img.size[1] / 256) * img.size[0] + x * img.size[0] / 256].r();
        (at(68, 100), at(100, 100))
    }

    #[test]
    fn the_seam_is_low_whatever_the_picture_calls_it() {
        // Темнее камня — низко; у встроенных со светлым швом — наоборот, по просьбе.
        let (seam, stone) = seam_and_stone(&height_image(&masonry([150, 150, 145, 255], [60, 58, 52, 255]), 2.0, false));
        assert!(seam < 70 && stone > 120, "тёмный шов: {seam} и {stone}");
        let (seam, stone) = seam_and_stone(&height_image(&masonry([120, 60, 50, 255], [190, 185, 180, 255]), 2.0, true));
        assert!(seam < 70 && stone > 120, "светлый шов: {seam} и {stone}");
        // У земли FA высота — в прозрачности, а цвет у шва и камня один.
        let (seam, stone) = seam_and_stone(&height_image(&masonry([150, 150, 145, 255], [150, 150, 145, 90]), 2.0, false));
        assert!(seam < 70 && stone > 120, "прозрачность: {seam} и {stone}");
        // Доля точек ниже `v` — сама `v`: полсилы слоя закрывают полкартины.
        let img = height_image(&vary_like(), 2.0, false);
        let low = img.pixels.iter().filter(|p| p.r() < 128).count() as f32 / img.pixels.len() as f32;
        assert!((low - 0.5).abs() < 0.03, "ниже середины {low}");
        // Одноцветному полу взять высоту неоткуда — ровная середина, без деления на ноль.
        let flat = height_image(&ColorImage::filled([64, 64], egui::Color32::from_gray(90)), 1.0, false);
        assert!(flat.pixels.iter().all(|p| p.r() == 128));
        assert_eq!(height_image(&ColorImage::new([0, 0], Vec::new()), 1.0, false).pixels.len(), 0);
    }

    /// Пёстрый пол без повторов яркости.
    fn vary_like() -> ColorImage {
        let v = |x: usize, y: usize| (128.0 + 60.0 * ((x as f32 * 0.31).sin() + (y as f32 * 0.17).cos() * (x as f32 * 0.05).sin())).clamp(0.0, 255.0) as u8;
        ColorImage::new([256, 256], (0..256 * 256).map(|k| egui::Color32::from_gray(v(k % 256, k / 256))).collect())
    }

    /// Кирпич FA серый — перекрашенный, сам кирпич цвета тега, швы светлее, но
    /// не обрезаны о 255.
    #[test]
    fn tinted_texture_keeps_its_pattern_in_the_new_colour() {
        let key = "pack:E:/fa.dungeondraft_pack|textures/terrain/brick_floor_a_01.webp";
        let red = tint_key([236, 136, 89], key);
        assert_eq!(red, format!("tint:ec8859:{key}"));
        assert_eq!(untint(&red), (Some([236, 136, 89]), key));
        assert_eq!(untint(key), (None, key));
        assert_eq!(tint_key([1, 2, 3], &red), format!("tint:010203:{key}"), "второй тон заменяет первый");
        assert_eq!(label(&red), "brick_floor_a_01");
        let mut img = image::RgbaImage::from_fn(8, 8, |x, _| if x % 4 == 0 { image::Rgba([200, 200, 195, 255]) } else { image::Rgba([140, 138, 130, 255]) });
        tinted(&mut img, [236, 136, 89]);
        let (seam, brick) = (img.get_pixel(0, 0).0, img.get_pixel(1, 0).0);
        for (c, want) in [236i32, 136, 89].into_iter().enumerate() {
            assert!((brick[c] as i32 - want).abs() <= 2, "кирпич, канал {c}: {} вместо {want}", brick[c]);
            assert!(seam[c] > brick[c] || brick[c] == 255, "шов не светлее, канал {c}: {seam:?} {brick:?}");
        }
        assert!(seam[0] < 255 && seam[1] < 255, "шов обрезан: {seam:?}");
    }

    #[test]
    fn fa_sill_gets_its_glass() {
        let a = |path: &str, kind: Kind| Asset::new(format!("pack:fa.dungeondraft_pack|textures/{path}"), &format!("FA/{path}"), kind);
        let assets = vec![
            a("objects/Structures/Windows/Window_Wood_Ashen_A_1x1.webp", Kind::Object),
            a("objects/Structures/Windows/Window_Wood_Dark_A_1x1.webp", Kind::Object),
            a("objects/Structures/Windows/Large_Windows/Window_Large_Wood_Ashen_A_2x1.webp", Kind::Object),
            a("objects/Structures/Windows/Stained_Windows/Stained_Window_Wood_Ashen_A_1x1.webp", Kind::Object),
            a("objects/Structures/Windows/Window_Sills/Frames/Window_Frame_Wood_Ashen_A_1x1.webp", Kind::Object),
            a("portals/Windows/Window_Sills/Window_Sill_Wood_Ashen_A1_1x1.webp", Kind::Door),
        ];
        let sill = &assets[5].key;
        assert_eq!(window_glass(&assets, sill, 1.0).as_deref(), Some(assets[0].key.as_str()));
        assert_eq!(window_glass(&assets, sill, 2.0).as_deref(), Some(assets[2].key.as_str()));
        assert_eq!(window_glass(&assets, "builtin:window_wood", 1.0), None);
    }
    #[test]
    fn variants_fall_into_one_family() {
        let fam = |name: &str| super::family_of("pack:x", name, "objects");
        assert_eq!(fam("Barrel_Wood_A2_1x1"), fam("Barrel_Wood_B_1x1"));
        assert_eq!(fam("Barrel_Wood_3"), fam("Barrel_Wood_B_1x1"));
        assert_ne!(fam("Barrel_Wood_A"), fam("Barrel_Iron_A"));
        assert_eq!(super::family_of("builtin:chest_empty", "", ""), "chest");
        assert_eq!(super::family_of("builtin:chest", "", ""), "chest");
        assert_eq!(super::family_of("builtin:barrel", "", ""), "barrel");
        let lib = super::Library::default();
        let found = lib.filter(super::Kind::Object, "сундук");
        assert_eq!(lib.group(&found).len(), 1);
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn builtin_objects_decode_with_transparency_and_their_size() {
        for (id, _, size, bytes) in super::BUILTIN_OBJECTS {
            let img = image::load_from_memory(bytes).unwrap_or_else(|e| panic!("{id}: {e}")).to_rgba8();
            // Встроенные объекты нарезаны по 512 px на клетку, вдвое крупнее паков:
            // их можно увеличивать без мыла. Размер в клетках у них из таблицы.
            let cells = [img.width() as f32 / 512.0, img.height() as f32 / 512.0];
            assert_eq!(cells, size, "{id}: размер в таблице не совпал с картинкой");
            assert_eq!(img.get_pixel(0, 0)[3], 0, "{id}: угол должен быть прозрачным");
            assert_eq!(super::builtin_size(&format!("{}{id}", super::BUILTIN)), Some(size));
        }
    }

    #[test]
    fn builtin_portals_match_their_size_and_frames_follow_width() {
        for (id, _, size, bytes) in super::BUILTIN_PORTALS {
            let img = image::load_from_memory(bytes).unwrap_or_else(|e| panic!("{id}: {e}")).to_rgba8();
            assert_eq!([img.width() as f32 / 512.0, img.height() as f32 / 512.0], size, "{id}");
            assert_eq!(img.get_pixel(0, 0)[3], 0, "{id}: угол прозрачен");
        }
        let b = super::BUILTIN;
        assert_eq!(super::frame_for_width(&format!("{b}frame_stone_1"), 2.0), format!("{b}frame_stone_2"));
        assert_eq!(super::frame_for_width(&format!("{b}frame_wood_3"), 1.0), format!("{b}frame_wood_1"));
        assert_eq!(super::frame_for_width(&format!("{b}frame_wood_1"), 6.0), format!("{b}frame_wood_3"));
        assert_eq!(super::frame_for_width("pack:x|Door_Frame_Wood_2x1.webp", 2.0), "pack:x|Door_Frame_Wood_2x1.webp");
        assert_eq!(super::builtin_size(&format!("{b}frame_wood_2")), Some([3.0, 1.0]));
    }

    #[test]
    fn size_before_loading_comes_from_the_file_not_the_name() {
        let dir = std::env::temp_dir().join(format!("kartograf-size-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, w: u32, h: u32| {
            let file = dir.join(name);
            image::RgbaImage::new(w, h).save(&file).unwrap();
            file.to_string_lossy().into_owned()
        };
        let src = super::Sources::default();
        // Цветок FA: в имени клетка, а картинка обрезана по рисунку до четверти.
        assert_eq!(super::size_on_disk(&src, &save("Flower_White_A1_1x1.png", 64, 64)), [0.25, 0.25]);
        assert_eq!(super::size_on_disk(&src, &save("Table_A1_2x1.png", 512, 256)), [2.0, 1.0]);
        // Файла нет — остаётся имя, а нет и размера в имени — клетка.
        let gone = |name: &str| dir.join(name).to_string_lossy().into_owned();
        assert_eq!(super::size_on_disk(&src, &gone("Table_B1_2x3.png")), [2.0, 3.0]);
        assert_eq!(super::size_on_disk(&src, &gone("table.png")), [1.0, 1.0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn double_density_is_told_by_both_sides() {
        assert_eq!(super::picture_size("D:/a/Стол_2.5x1.25.webp", [1280, 640]), [2.5, 1.25]);
        assert_eq!(super::picture_size("D:/a/Carpet_A_1x1.webp", [512, 384]), [2.0, 1.5]);
        // Тонкая вещь: размер в имени округлён до сотой, и на клетку её точек выходит 508.
        assert_eq!(super::picture_size("D:/a/Rail_A_3x0.49.webp", [1536, 249]), [3.0, 0.49]);
        assert_eq!(super::picture_size("D:/a/Rail_A_3x0.49.webp", [768, 125]), [3.0, 125.0 / 256.0]);
    }

    #[test]
    fn guess_by_name_is_forgotten_once_the_file_can_be_read() {
        let dir = std::env::temp_dir().join(format!("kartograf-size-later-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, file, mut known) = (super::Sources::default(), dir.join("Carpet_A_1x1.png"), std::collections::HashMap::new());
        let key = file.to_string_lossy().into_owned();
        // Картинку ещё пишут: пока верим имени.
        assert_eq!(super::remembered_size(&mut known, &src, &key), [1.0, 1.0]);
        image::RgbaImage::new(512, 1024).save(&file).unwrap();
        assert_eq!(super::remembered_size(&mut known, &src, &key), [2.0, 4.0]);
        // А прочитанное помнится и без файла.
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(super::remembered_size(&mut known, &src, &key), [2.0, 4.0]);
    }

    #[test]
    fn own_folder_replaces_builtin_and_set_pictures_only_inside_itself() {
        let dir = std::env::temp_dir().join(format!("kartograf-own-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("builtin")).unwrap();
        std::fs::create_dir_all(dir.join("sets/trees/objects")).unwrap();
        std::fs::write(dir.join("builtin/chair.webp"), b"chair").unwrap();
        std::fs::write(dir.join("sets/trees/objects/a.webp"), b"tree").unwrap();
        std::fs::write(dir.join("secret.webp"), b"no").unwrap();
        let get = |key: &str| super::own_bytes(&dir, key);
        assert_eq!(get("builtin:chair"), Some(b"chair".to_vec()));
        assert_eq!(get("set:trees/objects/a.webp"), Some(b"tree".to_vec()));
        assert_eq!(get("builtin:table"), None);
        assert_eq!(get("builtin:../secret"), None);
        assert_eq!(get("set:../secret.webp"), None);
        assert_eq!(get("pack:x|a.webp"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn builtin_walls_are_strips_of_their_thickness() {
        for (id, _, width, bytes) in super::BUILTIN_WALLS {
            let img = image::load_from_memory(bytes).unwrap_or_else(|e| panic!("{id}: {e}")).to_rgba8();
            assert_eq!(super::builtin_wall_width(&format!("{}{id}", super::BUILTIN)), Some(width));
            if let Some(n) = super::builtin_wall_stamps(&format!("{}{id}", super::BUILTIN)) {
                assert_eq!(img.width(), img.height() * n, "{id}: ряд из {n} квадратов");
                let c = img.height() / 2;
                assert_eq!(img.get_pixel(c, c)[3], 255, "{id}: середина круга непрозрачна");
                assert_eq!(img.get_pixel(0, 0)[3], 0, "{id}: угол квадрата прозрачен");
                continue;
            }
            let px = (width * super::PX_PER_CELL).round() as u32;
            assert_eq!(img.height(), px, "{id}: высота полосы — толщина × 256");
            assert!(img.width() > img.height() * 3, "{id}: полоса должна быть длинной");
            // Гребень и осыпь — полупрозрачные полосы рельефа: тень откоса тает книзу.
            if ["wall_ridge", "wall_ridge_dry", "wall_ridge_snow", "wall_under_cliff"].contains(&id) {
                continue;
            }
            let mid = img.height() / 2;
            assert_eq!(img.get_pixel(0, mid)[3], 255, "{id}: середина полосы непрозрачна");
            assert_eq!(super::builtin_wall_width(&format!("{}{id}", super::BUILTIN)), Some(width));
        }
    }

    #[test]
    fn sets_come_only_from_the_own_folder_with_titles_kinds_and_behaviour() {
        // В программе наборов нет: без своей папки их нет и на полке.
        assert!(super::set_assets(None).is_empty());
        let dir = std::env::temp_dir().join(format!("kartograf-sets-{}", std::process::id()));
        let files = [
            "bridges/objects/Bridge_Boardwalk_Straight_A_3x4.webp",
            "bushes/objects/Esparto_A1.webp",
            "trees/objects/Olivo_A1.webp",
            "ground/floors/Cobblestone_Scale_Slate.webp",
            "scifi/floors/Water_Cryo_Fluid_A1.webp",
            "cyberpunk/objects/Sofa_Neon_A_2x1.webp",
        ];
        for rel in files {
            let path = dir.join("sets").join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let assets = super::set_assets(Some(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(assets.len(), files.len());
        let find = |name: &str| assets.iter().find(|a| a.key.ends_with(name)).unwrap_or_else(|| panic!("нет {name}"));
        let bridge = find("/Bridge_Boardwalk_Straight_A_3x4.webp");
        assert_eq!(bridge.key, "set:bridges/objects/Bridge_Boardwalk_Straight_A_3x4.webp");
        assert_eq!((bridge.kind, super::set_of(&bridge.key)), (super::Kind::Object, Some("bridges")));
        assert_eq!(bridge.folder, "Мосты/objects");
        assert!(crate::map::bridge_by_name(&bridge.key));
        assert!(crate::map::bush_by_name(&find("/Esparto_A1.webp").key), "куст из набора качается");
        assert!(crate::map::has_trunk(&find("/Olivo_A1.webp").key));
        assert_eq!(find("/Cobblestone_Scale_Slate.webp").kind, super::Kind::Floor);
        assert_eq!(find("/Water_Cryo_Fluid_A1.webp").kind, super::Kind::Floor);
        assert_eq!(find("/Sofa_Neon_A_2x1.webp").folder, "Киберпанк/objects");
        // Картинки набора без своей папки нет — ошибка с подсказкой, а не паника.
        let none = super::read_source("set:cyberpunk/objects/Nope_A_1x1.webp", &Default::default());
        assert!(none.is_err_and(|e| e.contains("own/sets")));
    }

    #[test]
    fn vary_is_bigger_seamless_and_not_a_plain_repeat() {
        // Бесшовная «шумная» картинка 64×64.
        let src = image::RgbaImage::from_fn(64, 64, |x, y| {
            let v = ((x as f32 * 0.3).sin() * (y as f32 * 0.2).cos() * 60.0 + ((x * 7 + y * 13) % 17) as f32 * 4.0 + 100.0) as u8;
            image::Rgba([v, v / 2, 255 - v, 255])
        });
        let big = vary(&src, "проверка");
        assert_eq!(big.dimensions(), (192, 192));
        let d = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| (a[0] as i32 - b[0] as i32).abs();
        let inner: f32 = (0..191).map(|x| d(big.get_pixel(x, 50), big.get_pixel(x + 1, 50)) as f32).sum::<f32>() / 191.0;
        let seam: f32 = (0..192).map(|y| d(big.get_pixel(0, y), big.get_pixel(191, y)) as f32).sum::<f32>() / 192.0;
        assert!(seam < inner * 2.0, "шов {seam}, внутри {inner}");
        let same = (0..128).filter(|&x| big.get_pixel(x, 40) == big.get_pixel(x + 64, 40)).count();
        assert!(same < 100, "через исходную ширину рисунок не должен повторяться: совпало {same}");
        assert_eq!(vary(&src, "проверка"), big, "раскладка повторима");
    }

    use super::*;

    #[test]
    fn shadow_is_blurred_silhouette_with_margin() {
        // Квадрат 2×2 клетки: непрозрачная середина, прозрачные края.
        let mut img = image::RgbaImage::new(512, 512);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let inside = (128..384).contains(&x) && (128..384).contains(&y);
            *p = image::Rgba([200, 30, 30, if inside { 255 } else { 0 }]);
        }
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        let (shadow, [pad, w]) = shadow_image(&bytes, 0.3).unwrap();
        // Размытие 0,3 клетки — 4 точки радиуса: картинка ~27 точек на клетку, а не 128.
        assert!((50..=56).contains(&w), "{w}");
        assert_eq!(shadow.size, [w as usize + 2 * pad as usize, w as usize + 2 * pad as usize]);
        let at = |x: usize, y: usize| shadow.pixels[y * shadow.size[0] + x];
        let c = shadow.size[0] / 2;
        // Середина тёмная и чёрная, угол поля пустой, край силуэта (четверть ширины) — полутень.
        assert!(at(c, c).a() > 250 && at(c, c).r() == 0);
        assert_eq!(at(0, 0).a(), 0);
        let edge = at(pad as usize + w as usize / 4, c).a();
        assert!((90..170).contains(&edge), "{edge}");
        // Резкая тень (0,05 клетки) — не мельче прежнего: точек хватает на край.
        let (_, [_, sharp]) = shadow_image(&bytes, 0.05).unwrap();
        assert_eq!(sharp, 256);
    }

    #[test]
    fn size_and_kind_from_names() {
        assert_eq!(size_from_name("Oak_Tree_A_3x2"), Some([3.0, 2.0]));
        assert_eq!(size_from_name("Barrel"), None);
        assert_eq!(kind_of("textures/objects/Trees/Oak_2x2.webp", true), Some(Kind::Object));
        assert_eq!(kind_of("textures/portals/Doors/Door_1x1.webp", true), Some(Kind::Door));
        assert_eq!(kind_of("textures/terrain/Grass/Grass_A.webp", true), Some(Kind::Floor));
        assert_eq!(kind_of("textures/lights/Candle.png", true), None);
        // Скалы FA — дорожки, но в библиотеке это стены; тень под скалой и прочие дорожки — нет.
        assert_eq!(kind_of("textures/paths/Natural_Decor_Paths/Cliffs_Paths/Cliff_Stone_Earthy_A1.webp", true), Some(Kind::Wall));
        // Осыпь под обрывом — полоса рельефа, как и гребень.
        assert_eq!(kind_of("textures/paths/Cliff_Paths/Under_Cliff_Paths/Under_Cliff_A1.webp", true), Some(Kind::Wall));
        assert_eq!(kind_of("textures/paths/Natural_Decor_Paths/Cliffs_Paths/Grass_Ridge_Dirt_01_A1.webp", true), Some(Kind::Wall));
        assert_eq!(kind_of("textures/paths/Sand_Paths/Sand_Path_A.webp", true), None);
        // Решётка камеры — стена, сквозь которую видно; прочий металл глух.
        assert_eq!(kind_of("textures/paths/Other_Paths/Cell_Bars_Metal_Gray_Ribbon_A_Path.webp", true), Some(Kind::Wall));
        assert!(is_bars("pack:fa.dungeondraft_pack|textures/paths/Other_Paths/Cell_Bars_Metal_Gray_Ribbon_A_Path.webp") && is_bars("builtin:wall_bars"));
        assert!(is_bars("tint:c81e1e:builtin:wall_bars") && is_bars(&format!("{VARY}builtin:wall_bars")));
        for own in ["D:/мои/walls/Решётка.webp", "D:\\мои\\walls\\Решетка_камеры_A.webp", "D:/мои/walls/Cell_Iron_Bars.webp", "D:/мои/walls/Cell-Bars.webp"] {
            assert!(is_bars(own), "{own}");
        }
        assert!(!is_bars("D:/мои/Решётка/walls/Камень.webp") && !is_bars("D:/мои/walls/Gold_Bars.webp"));
        assert!(is_bar_door("builtin:door_bars") && is_bar_door("tint:c81e1e:builtin:door_bars") && is_bar_door("D:/мои/portals/Дверь решётчатая.webp"));
        assert!(!is_bar_door("builtin:door_metal") && !is_bar_door("builtin:wall_bars"));
        assert!(!is_bars("builtin:wall_metal") && !is_bars("pack:fa.dungeondraft_pack|textures/walls/Wall_Metal_Gray_A.webp"));
        assert_eq!(kind_of("textures/paths/Cable_Paths/Cable_Metal_Brass_A_Path.webp", true), None);
        assert!(is_cliff("pack:fa.dungeondraft_pack|textures/paths/Cliff_Paths/Cliff_Ice_A1.webp"));
        assert!(!is_cliff("pack:fa.dungeondraft_pack|textures/walls/Walls_Stone/Wall_Stone_A.webp"));
        assert_eq!(cliff_width([768, 512]), 2.0);
        let fa = |p: &str| format!("pack:fa.dungeondraft_pack|textures/paths/{p}");
        let only = |key: &str, s: Strip| Strip::ALL.iter().all(|&o| o.fits(key) == (o == s));
        assert!(only(&fa("Cliff_Paths/Cliff_Stone_Slate_A1.webp"), Strip::Face));
        assert!(only(&fa("Cliff_Paths/Under_Cliff_Paths/Under_Cliff_A1.webp"), Strip::Under));
        assert!(only(&fa("Natural_Decor_Paths/Cliffs_Paths/Grass_Ridge_Dirt_01_A1.webp"), Strip::Ridge), "гребень в папке скал — не стенка");
        assert!(only(&fa("Cliff_Paths/Bank_Stone_Slate_A1.webp"), Strip::Ridge));
        assert!(only(&format!("{BUILTIN}wall_ridge_snow"), Strip::Ridge) && only(&format!("{BUILTIN}wall_cliff"), Strip::Face));
        assert!(Strip::ALL.iter().all(|s| !s.fits("pack:fa.dungeondraft_pack|textures/walls/Walls_Stone/Wall_Stone_A.webp")));
        assert_eq!(kind_of("Мои/Объекты/бочка.png", false), Some(Kind::Object));
        assert_eq!(kind_of("плитка.png", false), Some(Kind::Floor));
    }

    /// Разбор по слотам держится между постройками и забывается, как только сменился
    /// список ассетов: новый файл в своей папке, другая папка, подключённый пак.
    #[test]
    fn sorted_slots_are_kept_until_the_library_changes() {
        use std::rc::Rc;
        let dir = std::env::temp_dir().join(format!("kartograf_sorted_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let own = dir.join("мои/objects");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("Chair_Wooden_A_1x1.png"), b"").unwrap();
        let mut lib = super::Library::default();
        let empty = lib.sorted(true, false);
        assert!(empty.keys("chair").is_empty());

        lib.set_folder(&dir.join("мои"));
        let one = lib.sorted(true, false);
        assert_eq!(one.keys("chair").len(), 1, "стул своей папки не попал в слот");
        assert!(Rc::ptr_eq(&one, &lib.sorted(true, false)), "та же библиотека разобрана второй раз");
        assert!(lib.sorted(false, true).keys("chair").is_empty(), "киберпанку чужой стул не положен");
        assert!(Rc::ptr_eq(&one, &lib.sorted(true, false)), "разбор для киберпанка вытеснил обычный");

        // `reload_assets` и кнопка папки — тот же `set_folder`.
        std::fs::write(own.join("Chair_Wooden_B_1x1.png"), b"").unwrap();
        lib.set_folder(&dir.join("мои"));
        assert_eq!(lib.sorted(true, false).keys("chair").len(), 2, "новый файл папки не виден генератору");

        let pack = dir.join("fa.dungeondraft_pack");
        crate::pck::write_test_pack(&pack, "fa", &[("textures/objects/Furniture/Chair_Stone_A_1x1.webp", vec![0]), ("textures/portals/Windows/Window_Frame_Stone_A_1x1.webp", vec![0])]);
        let textures = super::Textures::new(&eframe::egui::Context::default());
        lib.add_pack(pack);
        while lib.loading() {
            lib.poll(&textures);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(lib.sorted(true, false).keys("chair").len(), 3, "ассеты пака не видны генератору");

        std::fs::create_dir_all(dir.join("пусто")).unwrap();
        lib.set_folder(&dir.join("пусто"));
        assert_eq!(lib.sorted(true, false).keys("chair").len(), 1, "от прежней папки остались ассеты");
        assert_eq!(one.keys("chair").len(), 1, "разбор, взятый постройкой, меняться под ней не должен");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Картинку перерисовали под тем же именем: после перечитывания папки видна новая.
    #[test]
    fn redrawn_picture_is_read_again_after_the_folder_is_reread() {
        let dir = std::env::temp_dir().join(format!("kartograf-redrawn-{}", std::process::id()));
        for d in ["мои", "чужие"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            image::RgbaImage::new(8, 8).save(dir.join(d).join("Rug_A_1x1.png")).unwrap();
        }
        let ctx = eframe::egui::Context::default();
        let mut textures = super::Textures::new(&ctx);
        let key = |d: &str| dir.join(d).join("Rug_A_1x1.png").to_string_lossy().into_owned();
        let size = |t: &mut super::Textures, k: &str| {
            for _ in 0..1000 {
                t.poll(&ctx);
                if let Some((_, px)) = t.get(k, false) {
                    return px;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("картинка не пришла: {k}");
        };
        assert_eq!((size(&mut textures, &key("мои")), size(&mut textures, &key("чужие"))), ([8, 8], [8, 8]));
        for d in ["мои", "чужие"] {
            image::RgbaImage::new(16, 8).save(dir.join(d).join("Rug_A_1x1.png")).unwrap();
        }
        assert_eq!(size(&mut textures, &key("мои")), [8, 8]);
        textures.forget_dir(&dir.join("мои"));
        assert_eq!(size(&mut textures, &key("мои")), [16, 8], "осталась прежняя картинка");
        assert_eq!(size(&mut textures, &key("чужие")), [8, 8], "забыта картинка чужой папки");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_by_words_in_name_and_folder() {
        let a = Asset::new("k".into(), "FA/Furniture/Tables/Table_Round_Wood_2x2.webp", Kind::Object);
        assert!(a.matches(&["round".into(), "tables".into()]));
        assert!(!a.matches(&["chair".into()]));
        assert_eq!(a.name, "Table_Round_Wood_2x2");
        assert_eq!(label(&pack_key(Path::new("C:/p.dungeondraft_pack"), "textures/objects/X/Bed_2x1.png")), "Bed_2x1");
    }
}
