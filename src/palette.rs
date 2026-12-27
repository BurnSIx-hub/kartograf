//! Чем строить: встроенными ассетами или своими из библиотеки (папка и паки).
//!
//! Генераторы просят ассеты по слотам — встроенным именам: `chair`, `grass_green`,
//! `wall_timber`, `roof_clay_red`, `door_wood`. У каждого слота список слов, по
//! которым в библиотеке ищется замена. Первое слово — то, что предмет есть: у FA
//! оно первым и стоит в имени файла (`Table_Rectangle_…`, `Fancy_Chair_…`), поэтому
//! `Coffee_Table`, `Barricade` и всё из папки «Tables» столом не считаются. Остальные
//! слова — где угодно в имени, исключения — в имени и в папке. Слот `bed` найдёт
//! `Bed_Wooden_A_1x2`, но не `Bedroll`. Нашлось несколько — каждый раз берётся
//! случайный, повторимо по зерну. Не нашлось — встроенный.
//!
//! Размер своего объекта в клетках — по имени (`_2x2`), иначе по картинке
//! (256 точек на клетку). Косяки дверей всегда встроенные: они подгоняются под
//! ширину проёма.

use crate::generate::Rng;
use crate::library::{self, Asset, Kind, PX_PER_CELL};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

/// Слот, слова-альтернативы (каждая — все слова должны быть) и слова-исключения.
type Slot = (&'static str, &'static [&'static [&'static str]], &'static [&'static str]);

const FLOORS: &[Slot] = &[
    ("flagstones", &[&["flagstone"], &["flagstones"], &["плиты"]], &["dungeon", "moss"]),
    ("wood_planks", &[&["wood", "planks"], &["wood", "flooring"], &["wooden", "planks"], &["planks"], &["wood", "floor"], &["доски"]], &["wall"]),
    ("dirt", &[&["dirt"], &["earth"], &["soil"], &["земля"]], &["road", "path"]),
    ("grass_green", &[&["grass"], &["трава"]], &["dry", "dead", "yellow", "frost", "snow", "burnt"]),
    ("stone_tiles", &[&["tiles"], &["tile"], &["плитка"]], &["roof", "mosaic"]),
    ("grass_dry", &[&["grass", "dry"], &["grass", "dead"], &["grass", "yellow"], &["сухая", "трава"]], &[]),
    // Местность из OSM. Трава FA — семейства (`Grass_A`…`G`, `Short`, `Rough`, `Wild`,
    // `Marsh`…) в тонах по номеру, и номер у семейств значит разное: у `D`–`G`,
    // `Short`, `Rough`, `Wild` `_01` зелёный, `_02`–`_03` бурые, у `A` зелёный `_06`.
    // Поэтому луг и пустошь названы файлами поимённо: по номеру луг выходил бурым.
    ("meadow", &[&["grass", "short", "a", "01"], &["grass", "short", "b", "01"], &["grass", "a", "06"], &["grass", "d", "01"], &["grass", "e", "01"]], &["marsh", "rough", "sparse", "wild", "wind", "long", "medium"]),
    // Пустошь — средние оливково-бурые `Grass_A_04`, `A_07`, `A_09`: бурые `Rough`,
    // `Wild`, `E_02` на карте почти чёрные против снимка.
    ("rough_grass", &[&["grass", "a", "04"], &["grass", "a", "07"], &["grass", "a", "09"]], &["marsh", "rough", "wild", "sparse", "wind", "short", "long", "medium"]),
    // Сухая, скошенная трава по снимку — светлая ровная `Grass_A_09` (Lab ~35/−3/37,
    // пестрота самая низкая): кочковатые `A_04`, `A_07` на выгоне Малхема рябили.
    ("dry_grass", &[&["grass", "a", "09"]], &["marsh", "rough", "wild", "sparse", "wind", "short", "long", "medium"]),
    // Речная галька — светлая (`Gravel_03_Sandstone_B`–`E`, средний цвет ~(172, 146, 99)).
    // Альфа у текстур FA — высота для смешивания, а не прозрачность: на белом листе
    // `Gravel_01_Earthy_G` выглядела светлой, а её цвет ~(95, 86, 70), и отмель на
    // карте выходила тёмно-серой против почти белой на снимке. Подбирать по цвету.
    ("shingle", &[&["gravel", "03", "sandstone", "b"], &["gravel", "03", "sandstone", "c"], &["gravel", "03", "sandstone", "d"], &["gravel", "03", "sandstone", "e"]], &[]),
    // Гравийная дорожка парка — светлая утоптанная (`Gravel_03_Sandstone`): тёмный
    // гравий на траве почти не виден.
    ("path_gravel", &[&["gravel", "03", "sandstone"]], &[]),
    // Мостовая улицы — серый и землистый булыжник; размытый «грязный», рыжий,
    // чёрный и квадратный — нет.
    ("street", &[&["cobblestone", "earthy"], &["cobblestone", "slate"]], &["square", "snowy"]),
    // У FA иней — `Frosted_Grass`, `Grassy_Snow`; снег с песком (`Snow_Sand`) выглядит
    // булыжником — не берётся.
    ("grass_frost", &[&["grass", "frost"], &["frost"], &["frosted", "grass"], &["grassy", "snow"], &["иней"]], &[]),
    // Чистый снег: травянистый, каменистый и слякоть — не снежное поле.
    ("snow", &[&["snow"], &["снег"]], &["roof", "sand", "disturbed", "grassy", "rocky", "slush", "cobblestone", "flagstone", "herringbone", "overlay"]),
    // Голая земля по снимку (cover.py, класс «земля»), цвет мерен без альфы: мергель
    // пустыни Табернас (150, 149, 119) — светлая потрескавшаяся (167, 151, 118);
    // серый песок (179, 173, 161) на карте выходил сиреневым. Земля сухого
    // пастбища — бурая (104, 84, 60).
    // Свои (сгенерированные, папка текстур): мергель и потрескавшаяся глина пустыни;
    // нет своих — светлая потрескавшаяся FA.
    ("earth_pale", &[&["marga"], &["tierra", "agrietada"]], &[]),
    ("earth_pale_fa", &[&["cracked", "dirt", "a", "06"]], &[]),
    // Выгоревшая трава сухого пастбища (Испания в августе): своя, а нет — сухая FA.
    ("straw_grass", &[&["pasto", "seco"]], &[]),
    ("earth_dry", &[&["cracked", "dirt", "b", "02"], &["cracked", "dirt", "c", "02"], &["cracked", "dirt", "d", "02"]], &[]),
    // Летний лёд ледника серо-белый (168, 178, 160): белёсый лёд FA, не синий.
    ("ice_glacier", &[&["hielo", "glaciar"]], &[]),
    ("ice_pale", &[&["ice", "c1"], &["ice", "c2"]], &["cave"]),
    // Вода FA (`Water_Still_*`, `Water_Opaque_*`) — один рисунок в семи цветах по
    // номеру: 01 бирюза, 02 синяя, 03 голубая, 04 зелёная, 05 оливковая, 06 бурая,
    // 07 серая. Из любой брался то омут цвета ряски, то лужа. Мелководье — бирюза и
    // голубая рябь, глубина — синяя; «непрозрачная» без ряби рядом не смотрится.
    ("water_shallow", &[&["water", "shallow"], &["shallow"], &["water"], &["мелководье"], &["вода"]], &["deep", "fall", "lily", "opaque", "arctic", "cryo", "02", "04", "05", "06", "07"]),
    ("water_deep", &[&["water", "deep"], &["deep"], &["water", "still", "02"], &["глубина"]], &["fall"]),
    // Глубина моря — тёмная бирюза (`Water_Still_A_01`, `C_01`): на снимках у
    // берегов моря вода зелёно-бирюзовая, синяя `_02` выходила чернильной.
    ("sea_deep", &[&["water", "still", "a", "01"], &["water", "still", "c", "01"]], &["overlay"]),
    ("cave_floor", &[&["cave"], &["пещера"]], &["wall"]),
    // Полы пещер FA по породе: `Cave_Floor_02_Slate`, `_01_Earthy`, `_03_Sandstone`, `_05_Volcanic`.
    ("cave_slate", &[&["cave", "slate"]], &["wall"]),
    ("cave_earthy", &[&["cave", "earthy"]], &["wall"]),
    ("cave_sandstone", &[&["cave", "sandstone"]], &["wall"]),
    ("cave_volcanic", &[&["cave", "volcanic"]], &["wall"]),
    ("gravel", &[&["gravel"], &["pebbles"], &["гравий"]], &[]),
    ("ice", &[&["ice"], &["лёд"], &["лед"]], &["cream"]),
    ("sand", &[&["sand"], &["песок"]], &["stone", "sandstone"]),
    // У FA грязь — `Wet_Mud_*`: первое слово «wet».
    ("mud", &[&["mud"], &["wet", "mud"], &["грязь"]], &[]),
    ("swamp", &[&["swamp"], &["bog"], &["marsh"], &["болото"]], &[]),
    ("swamp_wet", &[&["marsh", "wet"], &["swamp", "wet"], &["топь"]], &[]),
    // Верховое болото (Виру раба): мох — мокрое болото FA с лужицами (85, 80, 40),
    // самое светлое из болотных; тёмные `Marsh _02` (61, 48, 11) — на кочки, а
    // сплошь выходили бурой тьмой против мха снимка (100, 95, 64). Grass_Marsh
    // почти чёрная.
    ("bog_moss", &[&["marsh", "wet", "a", "01"], &["marsh", "wet", "b", "01"]], &["grass"]),
    ("bog_hummock", &[&["marsh", "a", "02"], &["marsh", "b", "02"]], &["wet", "grass"]),
    // Бочаг на снимке чёрный: Opaque_A_05 — в золотых пятнах, читался мхом.
    ("bog_water", &[&["water", "opaque", "a", "02"]], &[]),
    ("bog_water_edge", &[&["water", "still", "b", "07"]], &[]),
    ("forest_floor", &[&["forest", "floor"], &["leaves"], &["подстилка"]], &[]),
    ("moss", &[&["moss"], &["мох"]], &["stone", "flagstone", "wall"]),
    ("rocky_ground", &[&["rock"], &["rocky"], &["stone", "ground"], &["камни"]], &["wall", "lava", "snow", "snowy", "ice", "arctic"]),
    // Голый камень местности из OSM по породе. У FA `Ground_Rock_*` варианты `A`, `B`
    // в тёмных швах — сверху мостовая; природный камень — `C`. Мел — светлый
    // `Desert_Rock_Ground_Chalk` `C`–`E`.
    ("rock_chalk", &[&["desert", "rock", "ground", "chalk", "c"], &["desert", "rock", "ground", "chalk", "d"], &["desert", "rock", "ground", "chalk", "e"]], &[]),
    ("rock_earthy", &[&["ground", "rock", "earthy", "c"]], &[]),
    ("rock_slate", &[&["ground", "rock", "slate", "c"]], &[]),
    // Скала и морена высокогорья: на снимке светло-серые (Мёнхсйох 175, 173, 162;
    // Мер-де-Глас 167, 178, 162) — светлый «меловой» камень FA (164, 159, 147),
    // сланец (98, 96, 94) выходил почти чёрным.
    ("rock_alpine", &[&["desert", "rough", "rock", "chalk"], &["desert", "rock", "ground", "chalk", "e"], &["desert", "rock", "ground", "chalk", "g"]], &[]),
    ("rock_sandstone", &[&["ground", "rock", "sandstone", "c"]], &[]),
    ("rock_redrock", &[&["ground", "rock", "redrock", "c"]], &[]),
    ("rock_volcanic", &[&["ground", "rock", "volcanic", "c"]], &[]),
    ("ash", &[&["ash"], &["пепел"]], &["tree"]),
    // У FA четвёртые — голубая и зелёная, G–J и пятая — остывшая, чёрная: лужи огня из них не выйдет.
    ("lava", &[&["lava"], &["magma"], &["лава"]], &["04", "05", "g", "h", "i", "j"]),
    ("dungeon_flagstones", &[&["dungeon"], &["flagstone", "dark"], &["подземелье"]], &["moss"]),
    // Пол подземелья по виду — только камень, в тёмных тонах (сланец, вулканический);
    // у храма мрамор и узорная плитка, у руин треснувшая и мшистая.
    // Киберпанк: металлические плиты; сетка — под живой неон.
    ("cy_floor", &[&["floor", "alloy", "grid"], &["floor", "alloy", "panels"], &["floor", "alloy", "dark"]], &[]),
    // Пол залов склепа: узорная плитка того же камня.
    ("crypt_hall", &[&["stone", "patterned", "tiles", "slate"], &["stone", "patterned", "tiles", "volcanic"]], &["snowy", "dirt", "cracked", "rotated"]),
    ("crypt_floor", &[&["large", "flagstone", "slate"], &["large", "flagstone", "volcanic"], &["flat", "stone", "floor", "slate"], &["flat", "stone", "floor", "volcanic"], &["stone", "square", "tiles", "slate"]], &["snowy", "dirt", "cracked", "rotated"]),
    ("prison_floor", &[&["rock", "tiles", "slate"], &["rock", "tiles", "volcanic"], &["cobblestone", "square", "slate"], &["cobblestone", "slate"], &["cobblestone", "volcanic"]], &["snowy", "mossy", "rotated", "dirt"]),
    ("temple_floor", &[&["marble", "tiles"], &["stone", "patterned", "tiles", "sandstone"], &["stone", "hexagonal", "tiles", "sandstone"], &["stone", "patterned", "tiles", "slate"]], &["cracked"]),
    // Храм: ровный песчаник всюду, узорная плитка — в залах; полотно ковровой дорожки.
    ("temple_stone", &[&["stone", "tiles", "sandstone"], &["stone", "square", "tiles", "sandstone"], &["rectangular", "tiles", "sandstone"], &["flat", "stone", "floor", "sandstone"]], &["cracked", "patterned", "hexagonal", "snowy", "dirt", "rotated", "mossy", "diagonal", "drow"]),
    ("temple_hall", &[&["stone", "patterned", "tiles", "sandstone"]], &["cracked", "snowy", "dirt", "rotated", "mossy", "drow"]),
    ("temple_carpet", &[&["carpet", "designd", "redgold"], &["carpet", "designa", "bluesilver"], &["carpet", "designd", "bluesilver"], &["carpet", "designa", "purple"]], &[]),
    ("ruin_floor", &[&["stone", "tiles", "cracked", "slate"], &["stone", "tiles", "cracked", "earthy"], &["rock", "tiles", "mossy"]], &["snowy"]),
    ("dungeon_flagstones_moss", &[&["flagstone", "moss"], &["dungeon", "moss"], &["мох", "плиты"]], &[]),
    ("cobblestone", &[&["cobblestone"], &["cobble"], &["cobbles"], &["брусчатка"]], &["wall", "snowy"]),
    ("cobblestone_snowy", &[&["cobblestone", "snowy"]], &["square", "wall"]),
    ("snow_trampled", &[&["snow", "disturbed"]], &[]),
    ("brick_floor", &[&["brick"], &["bricks"], &["кирпич"]], &["wall"]),
    ("sandstone", &[&["sandstone"], &["песчаник"]], &["wall"]),
    ("marble", &[&["marble"], &["мрамор"]], &["wall"]),
    // Колизей: тёплый песок арены (без серого и белого), крупный — пятнами;
    // ряды — каменные блоки, проходы — большие плиты, подиум — белый мрамор.
    ("arena_sand", &[&["sand", "02"], &["sand", "04"], &["sand", "05"]], &[]),
    ("arena_sand_rough", &[&["desert", "pebble", "sand", "yellow"], &["desert", "clumped", "sand", "yellow"]], &[]),
    ("arena_tiers_sand", &[&["stone", "tiles", "sandstone"]], &["cracked", "hexagonal", "diagonal", "square", "patterned"]),
    ("arena_tiers_slate", &[&["stone", "tiles", "slate"], &["stone", "tiles", "earthy"]], &["cracked", "hexagonal", "diagonal", "square", "patterned"]),
    ("arena_walk_sand", &[&["flagstone", "large", "sandstone"]], &[]),
    ("arena_walk_slate", &[&["flagstone", "large", "slate"]], &[]),
    ("arena_marble", &[&["marble", "tiles", "white"]], &["cracked"]),
    // Руины под открытым небом: плиты и брусчатка в тоне камня, земля места.
    ("ruin_flags", &[&["flagstone", "b"]], &[]),
    ("ruin_cobble", &[&["cobblestone", "a"]], &["square", "rotated", "dirt1", "dirt2"]),
    ("ruin_tiles_hall", &[&["stone", "tiles", "cracked", "c1"]], &[]),
    ("ruin_tiles_inner", &[&["stone", "tiles", "cracked", "b1"]], &[]),
    ("ruin_meadow", &[&["grass", "short", "a", "01"]], &[]),
    ("ruin_grass", &[&["grass", "e", "01"]], &[]),
    ("ruin_grass_rough", &[&["grass", "rough", "a", "01"], &["grass", "d", "01"]], &[]),
    ("ruin_dirt", &[&["dirt", "d", "01"]], &[]),
    // Земля местности поимённо: у FA номер текстуры значит разное, и наугад луг выходил
    // бурым или почти чёрным, а дорога по нему — невидимой.
    ("wild_meadow", &[&["grass", "a", "03"], &["grass", "g", "01"], &["grass", "f", "01"]], WILD_NOT),
    ("wild_lush", &[&["grass", "a", "06"], &["grass", "short", "b", "01"]], &["marsh", "rough", "sparse", "wild"]),
    ("wild_dry", &[&["grass", "a", "09"], &["grass", "b", "01"]], WILD_NOT),
    ("wild_rust", &[&["grass", "a", "01"], &["grass", "a", "04"]], WILD_NOT),
    ("wild_wood", &[&["forest", "floor", "twigs", "03"], &["forest", "floor", "leaves", "d", "01"]], &[]),
    ("wild_fall", &[&["forest", "floor", "leaves", "a", "01"], &["forest", "floor", "leaves", "b", "01"], &["forest", "floor", "leaves", "c", "01"]], &[]),
    ("wild_road", &[&["dirt", "b", "03"], &["dirt", "b", "04"], &["dirt", "a", "04"]], &[]),
    ("wild_field", &[&["dirt", "d", "02"], &["dirt", "d", "03"]], &[]),
    ("wild_river", &[&["water", "still", "a", "01"], &["water", "still", "a", "03"], &["water", "still", "c", "01"], &["water", "still", "c", "03"]], &["overlay"]),
    ("wild_pond", &[&["water", "still", "a", "05"], &["water", "still", "b", "05"]], &["overlay"]),
    // Сырая земля у пруда. Не `Marsh`: та сама жижа, а под жидкостью рельефа не видно.
    ("wild_damp", &[&["grassy", "dirt", "b", "01"], &["grassy", "dirt", "b", "03"]], &[]),
    ("wild_silt", &[&["wet", "mud", "b", "03"], &["wet", "mud", "b", "01"], &["wet", "mud", "e", "02"]], &["overlay"]),
    ("wild_shoal", &[&["gravel", "01", "earthy", "g"], &["gravel", "01", "earthy", "h"], &["gravel", "01", "earthy", "f"]], &[]),
    ("wild_shoal_cold", &[&["gravel", "02", "slate", "g"], &["gravel", "02", "slate", "h"], &["gravel", "02", "slate", "i"]], &[]),
    // Дорога зимой: снег разъезжен до земли.
    ("wild_thaw", &[&["grassy", "snow", "c1"]], &[]),
    ("ruin_snow", &[&["snow", "c1", "01"]], &["sand"]),
    ("ruin_snow_fresh", &[&["snow", "a1", "01"]], &["sand", "disturbed"]),
    ("ruin_snow_trod", &[&["snow", "disturbed", "a1"]], &[]),
    ("ruin_snow_grassy", &[&["grassy", "snow", "a1"]], &[]),
    ("ruin_snow_rocky", &[&["rocky", "snow", "a1"]], &[]),
    ("ruin_ice", &[&["ice", "a1", "01"]], &["cave", "cracked"]),
    ("ruin_sand", &[&["sand", "01", "a"]], &[]),
    ("ruin_sand_b", &[&["sand", "01", "f"]], &[]),
    ("ruin_cracked", &[&["cracked", "dirt", "a", "04"]], &[]),
    ("ruin_pit", &[&["desert", "cracked", "sand", "yellow"]], &[]),
    ("ruin_water", &[&["water", "still", "a", "01"]], &[]),
];

/// Полы комнат: сквозь них не должно быть видно двора (см. [`Palette::solid`]).
const INDOOR_FLOORS: &[&str] = &["wood_planks", "flagstones", "stone_tiles", "dungeon_flagstones", "dungeon_flagstones_moss", "cobblestone", "brick_floor", "sandstone", "marble", "crypt_floor", "prison_floor", "temple_floor", "temple_stone", "temple_hall", "ruin_floor"];

const OBJECTS: &[Slot] = &[
    ("chair", &[&["chair"], &["стул"]], &["arm", "armchair"]),
    ("stool", &[&["stool"], &["табурет"]], &[]),
    ("table", &[&["table"], &["стол"]], &["round", "side", "nightstand", "end", "runner", "leg", "cover", "cloth", "knife", "misc", "tray", "triangle", "halfcircle", "poligon", "круглый"]),
    ("table_round", &[&["table", "round"], &["стол", "круглый"]], &[]),
    ("desk", &[&["desk"], &["writing", "table"]], &[]),
    ("sofa", &[&["sofa"], &["couch"], &["диван"]], &[]),
    ("armchair", &[&["armchair"], &["chair", "arm"], &["кресло"]], &[]),
    // Простая деревянная: обитые кожей, школьные, пристенные и прочие — не то.
    ("bench", &[&["bench"], &["скамья"]], &["work", "workbench", "fancy", "ceremorph", "piano", "charpai", "school", "wall", "base", "stone", "metal", "snowy", "frosty"]),
    // Каменная — для площади и улицы.
    ("bench_stone", &[&["bench", "stone"]], &["wall", "base", "damaged", "fallen"]),
    ("bed", &[&["bed"], &["кровать"]], &["double", "large", "king", "bunk", "flower", "двуспальная"]),
    ("bed_double", &[&["bed", "double"], &["bed", "large"], &["bed", "king"], &["bed", "arranged"], &["кровать", "двуспальная"]], &[]),
    ("wardrobe", &[&["wardrobe"], &["closet"], &["armoire"], &["шкаф"]], &["book"]),
    ("bookshelf", &[&["bookshelf"], &["bookcase"], &["book", "shelf"], &["shelf"], &["books"]], &[]),
    ("chest", &[&["chest"], &["сундук"]], &["open", "empty", "drawers", "открытый", "пустой"]),
    // Киберпанк — только свой набор (имена из него).
    ("cy_bar", &[&["bar", "counter", "neon"]], &[]),
    ("cy_sofa", &[&["sofa", "neon"]], &[]),
    ("cy_arcade", &[&["arcade", "cabinet"]], &[]),
    ("cy_server", &[&["server", "rack"]], &[]),
    ("cy_terminal", &[&["terminal", "console"]], &[]),
    ("cy_holo_table", &[&["holo", "table"]], &[]),
    ("cy_holo", &[&["holo", "projector"]], &[]),
    ("cy_cryo", &[&["cryo", "pod"]], &[]),
    ("cy_med_bed", &[&["medical", "bed"]], &[]),
    ("cy_surgery", &[&["surgery", "chair", "cyber"]], &[]),
    ("cy_workbench", &[&["workbench", "robotics"]], &[]),
    ("cy_hovercar", &[&["hover", "car"]], &[]),
    ("cy_moto", &[&["motorcycle", "neon"]], &[]),
    ("cy_lockers", &[&["lockers", "row"]], &[]),
    ("cy_desk", &[&["desk", "glass"]], &[]),
    ("cy_chair", &[&["chair", "office", "neon"]], &[]),
    ("cy_vending", &[&["vending", "machine", "neon"]], &[]),
    ("cy_noodle", &[&["noodle", "stall"]], &[]),
    ("cy_crate", &[&["crate", "tech"]], &[]),
    ("cy_trash", &[&["trash", "bin", "tech"]], &[]),
    ("cy_planter", &[&["planter", "hydroponic"]], &[]),
    ("cy_reactor", &[&["reactor", "core"]], &[]),
    ("cy_turret", &[&["turret", "security"]], &[]),
    ("cy_drone", &[&["drone", "broken"]], &[]),
    ("cy_android", &[&["android", "wreck"]], &[]),
    ("cy_lamp", &[&["neon", "lamp"]], &[]),
    ("cy_hatch", &[&["floor", "hatch"]], &[]),
    ("cy_vent", &[&["floor", "vent"]], &[]),
    ("cy_cables", &[&["cables", "floor"]], &[]),
    ("cy_partition", &[&["glass", "partition"]], &[]),
    ("cy_weapons", &[&["weapon", "rack", "tech"]], &[]),
    ("cy_barrel", &[&["barrel", "toxic"]], &[]),
    ("cy_dj", &[&["dj", "booth"]], &[]),
    ("cy_kiosk", &[&["kiosk", "street"]], &[]),
    ("cy_speaker", &[&["speaker", "stack"]], &[]),
    ("cy_stool", &[&["stool", "bar", "neon"]], &[]),
    ("cy_cocktail", &[&["table", "cocktail"]], &[]),
    ("cy_biotank", &[&["bio", "tank"]], &[]),
    ("cy_chem", &[&["lab", "bench", "chem"]], &[]),
    ("cy_tools", &[&["tool", "chest", "rolling"]], &[]),
    ("cy_forklift", &[&["forklift", "robot"]], &[]),
    ("cy_pallet", &[&["pallet", "crates"]], &[]),
    ("cy_stall", &[&["market", "stall", "electronics"]], &[]),
    ("cy_meeting", &[&["meeting", "table"]], &[]),
    ("cy_cooling", &[&["cooling", "unit"]], &[]),
    ("cy_reactor_console", &[&["control", "console", "reactor"]], &[]),
    ("cy_coolant", &[&["coolant", "tank"]], &[]),
    ("cy_exosuit", &[&["exosuit", "dock"]], &[]),
    ("cy_tires", &[&["tire", "stack"]], &[]),
    ("cy_iv", &[&["iv", "stand"]], &[]),
    ("cy_bench", &[&["bench", "street", "neon"]], &[]),
    ("cy_plant", &[&["plant", "office"]], &[]),
    ("cy_cooler", &[&["water", "cooler"]], &[]),
    ("cy_capsule", &[&["capsule", "bed"]], &[]),
    ("cy_bed", &[&["bed", "neon"]], &[]),
    ("cy_fridge", &[&["fridge", "tech"]], &[]),
    ("cy_data_core", &[&["data", "core"]], &[]),
    ("cy_robot_arm", &[&["robot", "arm"]], &[]),
    ("cy_container", &[&["cargo", "container"]], &[]),
    ("cy_generator", &[&["generator", "portable"]], &[]),
    ("cy_dish", &[&["satellite", "dish"]], &[]),
    ("cy_drone_pad", &[&["drone", "pad"]], &[]),
    ("cy_street_lamp", &[&["street", "lamp"]], &[]),
    ("cy_mech", &[&["mech", "wreck"]], &[]),
    ("cy_kitchen", &[&["kitchen", "counter"]], &[]),
    ("cy_toilet", &[&["toilet", "tech"]], &[]),
    ("cy_shower", &[&["shower", "pod"]], &[]),
    ("cy_treadmill", &[&["treadmill"]], &[]),
    ("cy_weights", &[&["weight", "bench"]], &[]),
    ("cy_jukebox", &[&["jukebox", "neon"]], &[]),
    ("cy_barricade", &[&["barricade", "metal"]], &[]),
    ("cy_ammo", &[&["ammo", "crate"]], &[]),
    ("cy_fan", &[&["floor", "fan"]], &[]),
    ("cy_charger", &[&["charging", "station"]], &[]),
    ("cy_drone_delivery", &[&["drone", "delivery"]], &[]),
    ("cy_corner_sofa", &[&["sofa", "corner"]], &[]),
    ("cy_coffee", &[&["coffee", "table", "holo"]], &[]),
    ("cy_bunk", &[&["bunk", "bed"]], &[]),
    ("cy_hacker", &[&["hacker", "desk"]], &[]),
    ("cy_water_tank", &[&["water", "tank"]], &[]),
    ("cy_ac", &[&["ac", "unit"]], &[]),
    ("cy_dumpster", &[&["dumpster"]], &[]),
    ("cy_pipes", &[&["pipe", "valves"]], &[]),
    ("cy_armchair", &[&["armchair", "neon"]], &[]),
    ("cy_wardrobe", &[&["wardrobe", "tech"]], &[]),
    ("cy_sink", &[&["sink", "tech"]], &[]),
    ("cy_shelf", &[&["shelf", "storage"]], &[]),
    ("cy_bags", &[&["garbage", "bags"]], &[]),
    ("cy_utility", &[&["utility", "box"]], &[]),
    ("cy_dining", &[&["dining", "table"]], &[]),
    ("cy_ad", &[&["ad", "pillar"]], &[]),
    ("cy_med_crate", &[&["crate", "medical"]], &[]),
    ("cy_bathtub", &[&["bathtub", "tech"]], &[]),
    ("cy_gas", &[&["gas", "cylinders"]], &[]),
    ("cy_corner_desk", &[&["office", "desk", "corner"]], &[]),
    ("cy_scooter", &[&["scooter", "electric"]], &[]),
    ("cy_tarp", &[&["tarp", "shelter"]], &[]),
    ("cy_washer", &[&["washing", "machine"]], &[]),
    ("cy_manhole", &[&["manhole", "cover"]], &[]),
    ("cy_bookcase", &[&["bookcase", "alloy"]], &[]),
    // Сундук с сокровищем FA: у него есть открытый с монетами и пустой — в Foundry
    // он открывается (Gridventory).
    ("treasure_chest", &[&["treasure", "chest"]], &["coins", "empty", "false", "bottom", "open"]),
    ("chest_open", &[&["chest", "open"], &["сундук", "открытый"]], &["empty"]),
    ("chest_empty", &[&["chest", "empty"], &["сундук", "пустой"]], &[]),
    // Бочки с надписью «TNT» — не для таверны и не для улицы.
    // Открытая бочка с водой — свой слот `water_barrel`, в погреб она не годится.
    ("barrel", &[&["barrel"], &["бочка"]], &["broken", "tnt", "water"]),
    ("crate", &[&["crate"], &["ящик"]], &["broken", "flower", "planter"]),
    ("sacks", &[&["sack"], &["sacks"], &["bag"], &["мешки"], &["мешок"]], &["sleeping"]),
    ("rug", &[&["rug"], &["carpet"], &["ковёр"], &["ковер"]], &["round", "круглый"]),
    ("rug_round", &[&["rug", "round"], &["carpet", "round"], &["ковёр", "круглый"]], &[]),
    ("fireplace", &[&["fireplace"], &["hearth"], &["камин"]], &["accessories", "holder", "tool", "tools", "chimneyless"]),
    ("cauldron", &[&["cauldron"], &["pot", "cooking"], &["котёл"], &["котел"]], &["plant"]),
    // Подставка и сапожная наковальня — не то: на подставке FA одно бревно, рисованное мелко.
    ("anvil", &[&["anvil"], &["наковальня"]], &["stand", "small", "cobbler"]),
    // Подземелье. Встроенных нет: без библиотеки ставится запасное.
    // Закрытые крышкой, целые; открытая коробка без крышки читается как ящик.
    ("sarcophagus", &[&["sarcophagus", "lid"]], &["steps", "base", "dwarven", "double", "broken", "side"]),
    ("coffin", &[&["coffin"]], &["lid"]),
    // Груды костей 2×2; скелеты и черепа FA в разном масштабе — не берутся.
    ("bones", &[&["bones", "arranged"]], &["beast", "bloody", "tarrasque"]),
    // Самостоятельная статуя-фигура: без крыльев (это насадки), бюстов, статуэток и шаров.
    ("statue_figure", &[&["statue", "hooded", "figure"], &["statue", "standing"], &["statue", "death"], &["statue", "sitting", "lion"]], &["wings", "bust", "pointing", "fallen", "broken"]),
    ("cobweb", &[&["cobweb"]], &[]),
    ("candles", &[&["candles", "arranged"]], &[]),
    ("chains", &[&["hanging", "chain"]], &["sign", "pet"]),
    ("cage", &[&["cage", "metal"]], &["bird", "door", "top", "bed", "ceremorph", "small", "chain"]),
    ("pillar_stone", &[&["pillar", "stone"], &["pillar", "solid"], &["pillar", "marble"]], &["broken", "wood", "lamp", "railing", "torment", "drow", "dwarven", "palisade", "awning", "overlay", "metal", "brickwood", "stonewood", "blue", "green", "purple", "red", "white", "yellow"]),
    ("pillar_broken", &[&["pillar", "broken"]], &[]),
    // Горящий: у FA без `Lit` — дрова или зола (см. `map::glow_by_name`).
    ("campfire", &[&["campfire", "lit"], &["bonfire"], &["костёр"], &["костер"]], &["cold", "ash", "spit"]),
    // Горящая — см. [`PREFER`]. Волшебная «повелевающая элементалями», пыточная и упавшие — не для обстановки.
    ("brazier", &[&["brazier"], &["жаровня"]], &["commanding", "elementals", "fallen", "torment"]),
    ("weapon_rack", &[&["weapon", "rack"], &["sword", "rack"], &["стойка", "мечами"]], &["spear", "axe", "mace", "bow"]),
    ("weapon_rack_spears", &[&["spear", "rack"], &["spears", "rack"], &["копьями"]], &[]),
    ("weapon_rack_axes", &[&["axe", "rack"], &["axes", "rack"], &["топорами"]], &[]),
    ("weapon_rack_maces", &[&["mace", "rack"], &["maces", "rack"], &["булавами"]], &[]),
    ("weapon_rack_bows", &[&["bow", "rack"], &["bows", "rack"], &["луками"]], &[]),
    ("weapon_rack_mixed", &[&["weapon", "rack"], &["weapons", "rack"]], &[]),
    ("altar", &[&["altar"], &["алтарь"]], &[]),
    // Склеп (`crypt.rs`): каждая вещь — в одном состоянии, а не какая попадётся.
    ("sarcophagus_whole", &[&["sarcophagus", "lid", "1x2"]], &["base", "dwarven", "double", "broken", "side", "cracked"]),
    ("sarcophagus_cracked", &[&["sarcophagus", "lid", "cracked", "1x2"]], &["double", "broken", "side"]),
    ("sarcophagus_open", &[&["sarcophagus", "stone", "1x2"]], &["double", "dwarven", "steps"]),
    ("sarcophagus_lid", &[&["sarcophagus", "lid", "side", "1x2"]], &["double"]),
    ("coffin_closed", &[&["coffin", "wood", "top"]], &[]),
    // D и E — с обивкой в клетку и горошек.
    ("coffin_open", &[&["coffin", "wood"]], &["cloth", "d", "e"]),
    ("mummy", &[&["body", "mummified", "arranged"]], &[]),
    ("shroud", &[&["shroud"]], &["bloody"]),
    ("urn", &[&["urn", "stone", "closed"], &["urn", "clay", "closed"]], &[]),
    ("candle", &[&["candle", "yellow"], &["candle", "white"]], &["large", "medium", "small", "tiny", "fallen", "broken", "wax"]),
    ("brazier_lit", &[&["brazier", "lit"]], &[]),
    // Темница: камера, караулка, допросная, яма. Дерево — тёмное, железо — серое, одно на всю карту.
    ("cell_cot", &[&["metal", "bed", "mattress", "cloth", "dirty", "1x2"]], &["bloody"]),
    ("hay_pile", &[&["hay", "pile", "2x2"]], &[]),
    ("cell_bucket", &[&["bucket", "wood", "dark", "a"], &["bucket", "wood", "dark", "b1"]], &["filled", "water", "broken"]),
    ("floor_irons", &[&["chain", "gray", "floorhoop", "manacles"]], &[]),
    ("wall_irons", &[&["chain", "gray", "wall", "manacles"]], &[]),
    ("ball_chain", &[&["chain", "gray", "ball"]], &["collar"]),
    ("skeleton", &[&["skeleton", "humanoid", "white", "arranged", "1x2"]], &["bloody"]),
    ("torture_table", &[&["torture", "table", "dark", "1x2"]], &["bloody"]),
    ("torture_chair", &[&["torture", "chair", "dark", "1x1"]], &["bloody", "electric"]),
    ("iron_maiden", &[&["iron", "maiden", "gray", "2x2"]], &["bloody"]),
    ("breaking_wheel", &[&["breaking", "wheel", "dark", "2x2"]], &["bloody"]),
    ("floor_drain", &[&["drain", "gray", "b1"]], &[]),
    ("tongs", &[&["tongs", "gray"]], &[]),
    ("coal_bucket", &[&["coal", "bucket", "gray"]], &[]),
    ("pit_grate", &[&["torment", "floor", "grate", "circle", "gray", "6x6"]], &["damaged", "bloody"]),
    ("pit_winch", &[&["winch", "chain", "dark", "3x2"]], &[]),
    ("cage_small", &[&["cage", "metal", "gray", "2x2"]], &["bottom", "broken", "fallen", "bird", "chain", "hanging"]),
    ("cage_long", &[&["cage", "metal", "gray", "3x2"]], &["bottom", "broken", "fallen", "bird", "chain", "hanging"]),
    ("cage_big", &[&["cage", "metal", "gray", "3x3"]], &["bottom", "broken", "fallen", "bird", "chain", "hanging"]),
    ("bunk", &[&["bed", "dark", "1x2"]], &["double", "bunk", "bloody"]),
    ("bunk_blanket", &[&["bed", "brown", "blanket", "1x2"]], &[]),
    ("table_long", &[&["table", "rectangle", "dark", "3x2"]], &["fallen", "filled", "metal"]),
    ("table_short", &[&["table", "rectangle", "dark", "2x1"]], &["fallen", "filled", "metal", "damaged"]),
    ("stool_dark", &[&["stool", "wood", "dark", "a"], &["stool", "wood", "dark", "b"]], &["fabric", "metal", "bar"]),
    ("chair_dark", &[&["chair", "wood", "dark", "1x1"]], &["fabric", "metal", "upholstered", "fallen"]),
    ("bench_dark", &[&["bench", "wood", "dark", "a1", "2x1"], &["bench", "wood", "dark", "d1", "2x1"]], &["fabric", "metal"]),
    ("cards", &[&["playing", "cards"]], &[]),
    ("mug", &[&["mug", "wood", "dark"]], &["broken", "fallen"]),
    ("key_ring", &[&["key", "metal", "gray", "a"]], &[]),
    ("weapon_rack_dark", &[&["weapon", "rack", "dark"]], &["empty", "polearm"]),
    ("weapon_rack_empty", &[&["weapon", "rack", "dark", "empty"]], &["polearm"]),
    ("shelf_goods", &[&["shelf", "wood", "dark", "filled", "2x1"]], &[]),
    ("shelf_scrolls", &[&["scroll", "shelf", "dark", "filled", "2x1"]], &[]),
    ("desk_papers", &[&["desk", "arrangement", "a10"], &["desk", "arrangement", "a7"], &["desk", "arrangement", "a15"]], &[]),
    ("table_fallen", &[&["table", "rectangle", "fallen", "dark", "a1"], &["table", "rectangle", "fallen", "dark", "b1"]], &[]),
    ("chair_fallen", &[&["chair", "fallen", "dark"]], &[]),
    ("blood", &[&["blood", "splatter"]], &[]),
    ("barrel_dark", &[&["barrel", "wood", "dark", "a"], &["barrel", "wood", "dark", "b"], &["barrel", "wood", "dark", "d"], &["barrel", "wood", "dark", "e"]], &["stand", "torture"]),
    // Буква варианта без номера — пустая картинка: `Crate_Wood_Dark_Decor_A1` — с поклажей.
    ("crate_dark", &[&["crate", "wood", "dark", "a", "1x1"], &["crate", "wood", "dark", "c"], &["crate", "wood", "dark", "d"], &["crate", "wood", "dark", "e"]], &[]),
    ("sack_plain", &[&["sack", "brown", "a1"], &["sack", "brown", "b1"], &["sack", "brown", "c1"], &["sack", "brown", "d1"]], &["leaking", "open", "fallen", "spilled", "torn"]),
    ("rug_large", &[&["rug", "rectangle", "large", "red", "4x3"]], &[]),
    ("shield_broken", &[&["broken", "shield", "dark", "1x1"]], &["bloody"]),
    // Храм: статуи, утварь службы и жильё жрецов. Дерево — орех, ткани — в цвет храма (тоном).
    ("deity", &[&["statue", "standing", "man"]], &[]),
    ("deity_wings", &[&["statue", "bird", "wings", "spread"]], &[]),
    ("statue_bowl", &[&["statue", "hooded", "figure", "bowl"]], &[]),
    ("statue_prayer", &[&["statue", "hooded", "figure", "praying"], &["statue", "hooded", "figure", "hands"], &["statue", "hooded", "figure", "lantern"]], &[]),
    ("statue_sage", &[&["statue", "standing", "mage"]], &[]),
    ("statue_guard", &[&["statue", "standing", "knight"], &["statue", "sitting", "lion"]], &[]),
    ("temple_pillar", &[&["pillar", "stone", "c1"], &["pillar", "stone", "e1"]], &["blue", "green", "purple", "red", "white", "yellow", "black"]),
    ("rug_circle", &[&["rug", "circle", "medium", "a1", "blue"], &["rug", "circle", "large", "a1", "blue"], &["rug", "circle", "medium", "a1", "red"], &["rug", "circle", "large", "a1", "red"], &["rug", "circle", "designc", "a1", "purple"]], &[]),
    ("statue_shard", &[&["statue", "bust", "stone", "fallen"], &["statue", "bust", "stone", "broken"]], &[]),
    // A2 — с краном.
    ("basin_full", &[&["basin", "stone", "earthy", "full"], &["basin", "stone", "slate", "full"]], &["a2"]),
    // Среди прочих резных кругов — пентаграммы: в храме им не место.
    ("floor_seal", &[&["magiccircle", "engraved", "b"], &["magiccircle", "engraved", "e"], &["magiccircle", "engraved", "h"]], &[]),
    ("brazier_small", &[&["brazier", "small", "lit"]], &[]),
    ("banner_whole", &[&["flag", "banner", "fabric", "large", "a1"]], &["top", "ripped", "rail", "pole", "angled"]),
    ("candle_heap", &[&["candles", "yellow", "arranged", "1x1"], &["candles", "white", "arranged", "1x1"]], &[]),
    ("prayer_rug", &[&["rug", "rectangle", "small", "designc", "navy"], &["rug", "rectangle", "small", "designd", "purple"], &["rug", "rectangle", "small", "designa", "red"]], &[]),
    ("rug_hall", &[&["rug", "rectangle", "large", "a1"], &["rug", "rectangle", "large", "purple"]], &["c1", "d1"]),
    ("relic", &[&["urn", "metal", "gold", "closed"]], &[]),
    ("wardrobe_walnut", &[&["wardrobe", "walnut", "2x1"]], &["open"]),
    ("dresser_walnut", &[&["dresser", "walnut", "2x1"]], &["open"]),
    ("nightstand_walnut", &[&["nightstand", "walnut"]], &["fallen", "open"]),
    ("bookcase_walnut", &[&["bookcase", "wood", "walnut", "2x1"], &["bookshelf", "wood", "walnut", "2x1"]], &["path", "connector", "corner"]),
    ("scrolls_walnut", &[&["scroll", "shelf", "walnut", "filled", "2x1"], &["bookcase", "walnut", "scrolls", "2x1"]], &[]),
    ("shelf_walnut", &[&["shelf", "wood", "walnut", "filled", "2x1"]], &[]),
    ("table_walnut", &[&["table", "rectangle", "wood", "walnut", "2x1"]], &["broken", "fallen", "filled"]),
    ("table_walnut_long", &[&["table", "rectangle", "wood", "walnut", "3x2"]], &["broken", "fallen", "filled"]),
    ("bench_walnut", &[&["bench", "wood", "walnut", "2x1"]], &["fabric", "upholstered", "wall", "leather"]),
    ("bench_walnut_long", &[&["bench", "wood", "walnut", "3x1"]], &["fabric", "upholstered", "wall", "leather"]),
    ("stool_walnut", &[&["stool", "wood", "walnut"]], &["fabric", "metal", "bar"]),
    ("chair_walnut", &[&["chair", "wood", "walnut", "1x1"]], &["fabric", "upholstered", "torture", "childs", "fallen", "fancy", "leather"]),
    ("bed_blanket", &[&["bed", "blanket", "1x2"]], &["bloody", "worn"]),
    ("barrel_walnut", &[&["barrel", "walnut", "c"], &["barrel", "walnut", "f"], &["barrel", "walnut", "water"], &["barrel", "walnut", "oil"]], &["xxx", "rum", "tnt", "stand", "broken"]),
    ("crate_walnut", &[&["crate", "wood", "walnut", "decor", "1x1"], &["crate", "wood", "walnut", "breads", "1x1"], &["crate", "wood", "walnut", "fruits", "1x1"]], &[]),
    ("sack_white", &[&["sack", "white"]], &["leaking", "open", "fallen", "spilled", "torn"]),
    // Завал обвала: крупные груды камня.
    ("rubble_big", &[&["rubble", "pile", "stone", "2x2"], &["rubble", "pile", "stone", "3x2"], &["rubble", "pile", "stone", "3x3"]], &["straight", "wood", "corner"]),
    ("shelf_bare", &[&["shelf", "wood", "2x1"]], &["filled", "corner"]),
    ("crate_plain", &[&["crate", "wood", "1x1"]], &["breads", "decor", "fruits", "misc", "tools", "vegetables", "broken", "open"]),
    // Осыпь камня без досок, не шире двух клеток: у стены, а не через комнату.
    ("rubble_heap", &[&["rubble", "pile", "stone", "1x1"], &["rubble", "pile", "stone", "2x1"], &["rubble", "pile", "stone", "1x2"]], &["straight", "wood"]),
    ("skull", &[&["cranium"]], &["broken"]),
    ("altar_runner", &[&["altar", "runner"]], &["stone"]),
    ("magic_circle", &[&["magiccircle", "salt"], &["magiccircle", "bloody"]], &["pool", "worn"]),
    // A1–A25 — «1x1» лишь по имени: две-три монеты в 20–130 точек, на клетку их растянуло бы
    // в мыло крупнее сундука. С A26 куча нарисована на всю клетку.
    ("coins", &[&["coin", "pile", "gold", "1x1"], &["treasure", "pile", "gold", "1x1"]], &["edge", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9", "a10", "a11", "a12", "a13", "a14", "a15", "a16", "a17", "a18", "a19", "a20", "a21", "a22", "a23", "a24", "a25"]),
    ("treasure", &[&["treasure", "pile", "gold", "2x2"]], &[]),
    ("bedroll", &[&["bedroll", "cloth", "1x2"]], &["blanket", "red", "orange", "yellow", "pink", "purple", "white", "blue"]),
    ("pickaxe", &[&["pickaxe", "wood"]], &[]),
    ("shovel", &[&["shovel", "wood", "1x2"]], &[]),
    // Церковь.
    ("altar_cloth", &[&["altar", "stone", "runner"]], &[]),
    ("pew", &[&["pew"], &["скамья", "церковная"]], &[]),
    // Трубы органа FA — отдельные куски, не инструмент.
    ("organ", &[&["organ", "wood"], &["орган"]], &["pipes", "pile"]),
    ("lectern", &[&["bookstand"], &["book", "stand"], &["lectern"], &["кафедра"]], &["fallen"]),
    // Золотые и серебряные — настольные, нарисованы сбоку.
    ("candelabra", &[&["candelabra"], &["канделябр"]], &["handheld", "gold", "silver"]),
    ("font_base", &[&["basin", "base", "marble", "white", "small", "octagon"], &["basin", "base", "stone", "small", "octagon"]], &["tiled"]),
    ("font_water", &[&["basin", "water", "small", "octagon"]], &[]),
    ("tombstone", &[&["tombstone"], &["надгробие"]], &["broken", "fallen"]),
    // Папоротник FA — зелёный: рыжий (`Fern_Red`) ярко-алый, на пустоши как кровь.
    ("fern", &[&["fern", "green"]], &[]),
    // Пучок осоки на моховом болоте.
    ("tussock", &[&["grass", "patch", "green1"], &["grass", "patch", "green2"], &["grass", "patch", "green3"]], &[]),
    ("lilypad", &[&["lilypad", "green"]], &[]),
    ("grave_kerb", &[&["grave", "stone"]], &["double", "hole", "pile"]),
    ("grave_mound", &[&["rock", "pile", "grave"]], &[]),
    ("grave_open", &[&["grave", "hole", "dirt"]], &[]),
    ("ladder", &[&["ladder"], &["стремянка"]], &["fallen", "broken", "metal"]),
    // Зима.
    ("snow_pile", &[&["arctic", "snow", "pile"], &["сугроб"]], &[]),
    ("bench_snowy", &[&["bench", "wood", "snowy"]], &[]),
    ("firewood_snowy", &[&["firewood", "log", "pile", "snowy"]], &[]),
    ("statue", &[&["statue"], &["статуя"]], &["broken"]),
    ("pillar", &[&["pillar"], &["column"], &["колонна"]], &["broken", "ruined"]),
    ("rubble", &[&["rubble", "pile"], &["rubble"], &["debris"], &["обломки"]], &["wall"]),
    // Рудные камни FA (`Rock_Stone_*_Ore_Silver`) — не валуны: в поле выходили синей галькой.
    ("boulder", &[&["boulder"], &["rock"], &["валун"]], &["wall", "ground", "floor", "small", "ore"]),
    ("well", &[&["well"], &["колодец"]], &[]),
    ("plant_pot", &[&["plant", "pot"], &["potted"], &["plant"], &["растение"]], &["wall"]),
    ("bush", &[&["bush"], &["shrub"], &["куст"]], &["berry", "dead"]),
    // Только зелёный: Multicolor1 в летней траве выходил рыжим, осенним.
    ("bush_summer", &[&["bush", "green"]], &["berry", "dead"]),
    ("bush_spring", &[&["berry", "bush", "green"], &["bush", "green"]], &["dead"]),
    ("bush_autumn", &[&["bush", "red"], &["bush", "yellow"]], &["berry", "dead"]),
    ("bush_magic", &[&["bush", "multicolor2"], &["bush", "multicolor3"]], &["berry", "dead"]),
    ("tree", &[&["tree"], &["oak"], &["pine"], &["дерево"]], &["dead", "stump", "fallen", "log", "palm"]),
    // Времена года по цветам крон FA: Multicolor1 — оливковая зелень, 2 и 3 — бирюза с сиренью.
    ("tree_summer", &[&["tree", "green"], &["tree", "multicolor1"], &["pine", "green"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    ("tree_spring", &[&["tree", "green"], &["pine", "green"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    ("tree_autumn", &[&["tree", "red"], &["tree", "yellow"], &["pine", "orange"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    ("tree_winter", &[&["pine", "green"], &["pine", "blue"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    ("tree_magic", &[&["tree", "multicolor2"], &["tree", "multicolor3"], &["pine", "blue"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    ("tree_bare", &[&["bare", "tree"]], &["shadow", "branch", "fallen"]),
    // Камни-переходы через ручей и реку (`Stepping_Stone_*` FA).
    ("stepping_stone", &[&["stepping", "stone"]], &[]),
    // Хвойный лес из OSM: только зелёные сосны (у «зимнего» есть и синие).
    ("pine", &[&["pine", "green"], &["сосна"]], &["dead", "stump", "fallen", "log", "shadow"]),
    // Ель — звездой сверху, мельче сосны: для хвойных крон уже 6 м.
    ("fir", &[&["fir", "green"], &["ель"]], &["dead", "stump", "fallen", "log", "shadow", "snow", "frosted", "christmas"]),
    // Сухой юг (свои, сгенерированные): каменный дуб дехесы, олива, кусты —
    // ракитник, эспарто, розмарин. Нет своих — лиственное и куст FA.
    ("encina", &[&["encina"]], &[]),
    ("olivo", &[&["olivo"]], &[]),
    ("matorral", &[&["retama"], &["esparto"], &["romero"]], &[]),
    // Летнее лиственное без пестроты: у FA `Multicolor1` — с жёлтым и рыжим, рядом
    // со снимком лес выходил осенним.
    ("tree_green", &[&["tree", "green"]], &["dead", "stump", "fallen", "log", "palm", "shadow"]),
    // Фонтаны FA — части под сборку: половинки «Cut», настенные, струи. Целого нет,
    // поэтому фонтан всегда встроенный.
    ("fountain", &[&["fountain"], &["фонтан"]], &["cut", "wall", "arched", "feature", "spill", "spout", "water", "statue", "empty"]),
    // Торговое место FA — навес с товаром под ним одной картинкой.
    ("market_stall", &[&["stall"], &["market"], &["лавка"], &["tarps", "arranged"]], &["overlay"]),
    // Бочка с чистой водой во двор (у FA колодец сверху — тёмная вода с мусором).
    ("water_barrel", &[&["barrel", "water", "clear"]], &["rusty"]),
    // Прилавок лавки: витрина с товаром; без паков — стойка.
    ("shop_counter", &[&["display", "case", "filled"]], &["broken", "top"]),
    ("market_stall_blue", &[&["stall", "blue"], &["market", "blue"]], &[]),
    ("market_stall_ochre", &[&["stall", "yellow"], &["stall", "ochre"], &["market", "yellow"]], &[]),
    ("cart", &[&["cart"], &["wagon"], &["телега"]], &["broken"]),
    // Только уличный столб: у FA «Lamp» — и настольные, и ручные фонари, и бра.
    // Только фонарный столб: «Lamp_Street» FA сверху — металлическая перекладина,
    // на улице читается как кран; ручные лампы и бра — тем более.
    ("street_lamp", &[&["lamp", "pillar"], &["lamp", "post"], &["streetlight"], &["фонарь"]], &["table", "oil", "hanging", "wall", "light", "double"]),
    ("notice_board", &[&["notice", "board"], &["board"], &["sign"], &["доска"]], &["chess", "cutting", "game"]),
    ("stocks", &[&["stocks"], &["pillory"], &["колодки"]], &[]),
    ("planter", &[&["planter"], &["flower", "box"], &["flowers"], &["цветы"]], &[]),
    ("bar_counter", &[&["bar", "counter"], &["counter"], &["bar"], &["стойка"]], &["weapon", "оружие"]),
    // Готовые сценки FA: стол со стульями и едой, утварь на столешницу, полки с
    // добром, груды ящиков и бочек. Встроенных нет — без паков их не ставят.
    ("dining_set", &[&["table", "arrangement", "filled"], &["table", "round", "arrangement", "filled"]], &["fancy"]),
    ("table_clutter", &[&["table", "arrangement"]], &["filled", "wood", "round"]),
    ("shelf_full", &[&["shelf", "filled"], &["shelf", "arrangement"], &["cupboard", "arrangement"]], &["corner"]),
    ("storage_pile", &[&["storage", "arrangement"]], &[]),
    ("hay", &[&["hay", "bale"]], &["bundle"]),
    // Снежная — свой слот `firewood_snowy`, летом её быть не должно.
    ("firewood_pile", &[&["firewood", "pile"], &["firewood", "log", "pile"]], &["snowy", "frosty"]),
    ("trough", &[&["trough", "wood"]], &["wine"]),
    // Квартал: горн кузни, печь пекарни, нужник во дворе, бельё на верёвке.
    ("forge", &[&["forge", "lit"], &["forge"]], &["chimney", "tool", "accessor"]),
    ("oven", &[&["oven", "brick"], &["oven"]], &["shovel"]),
    ("privy", &[&["toilet", "wood"]], &["lid"]),
    ("clothes_line", &[&["clothes", "line"]], &["colorable"]),
    // Колизей. Своих нет у встроенных — без библиотеки этого просто не будет.
    ("throne", &[&["throne", "leather", "red"]], &[]),
    // Покои ярла: трон любого цвета (цвет — тоном), меха, стяги, головы на стену,
    // карта мира, кострище.
    ("throne_any", &[&["throne", "leather"]], &[]),
    ("fur_pelt", &[&["fur", "pelt"]], &["folded", "pile", "stack", "hanging", "rolled"]),
    ("banner", &[&["flag", "banner", "fabric"]], &["top", "ripped", "rail", "pole", "angled", "colorable", "multicolor"]),
    ("banner_large", &[&["flag", "banner", "fabric", "large"]], &["top", "ripped", "rail", "pole", "angled", "colorable", "multicolor"]),
    ("trophy", &[&["trophy", "wall"], &["wall", "trophy"]], &["frame"]),
    ("world_map", &[&["map", "world"]], &[]),
    ("firepit", &[&["firepit", "lit"]], &[]),
    ("arena_brazier", &[&["brazier", "orange", "lit"], &["brazier", "red", "lit"]], &[]),
    ("arena_statue", &[&["statue", "sitting", "lion"]], &["volcanic"]),
    ("arena_rug", &[&["rug", "red"]], &["round", "circle", "oval", "runner", "1x1", "1x2", "2x1"]),
    ("arena_obelisk", &[&["statue", "sandstone", "obelisk"], &["statue", "marble", "white", "obelisk"]], &[]),
    ("arena_barricade", &[&["barricade", "spike"]], &["bilateral"]),
    ("arena_grate", &[&["torment", "floor", "grate", "circle", "3x3"]], &["damaged", "bloody", "rusty"]),
    ("arena_trapdoor", &[&["torment", "floor", "grate", "square", "2x2"]], &["bloody", "rusty"]),
    ("arena_cage", &[&["cage", "metal", "gray", "2x2"]], &["broken", "fallen", "top", "chain"]),
    ("arena_bones", &[&["beast", "bone", "white", "pile"]], &[]),
    ("arena_blood", &[&["blood", "splatter"], &["blood", "puddle"]], &[]),
    ("arena_weapon", &[&["shield", "metal"], &["broken", "spear"], &["trident"], &["shortsword"], &["broken", "shield", "wood"]], &["bloody"]),
    // Цельный бревенчатый мост FA (`Log_Bridge_*_11x4`): без концов, пролётов,
    // верёвочных, подъёмных и мостков в доску.
    ("ballista", &[&["ballista", "wood"], &["баллиста"]], &["base", "bolt"]),
    ("bridge", &[&["bridge"], &["log", "bridge"], &["мост"]], &["straight", "rope", "draw", "track", "plank"]),
    // Накладки FA (`Stairs_Overlay`) прозрачны — лестницы на карте не видно.
    ("stairs", &[&["stairs"], &["staircase"], &["stair"], &["лестница"]], &["spiral", "overlay", "railing", "rolling", "library", "pillar", "path"]),
    // Каменные ступени FA — «дорожка» в разделе paths: пролёт 3×1 в тон камня.
    ("stairs_down", &[&["stairs", "stone", "path"]], &["railing"]),
    // Одна каменная ступень FA с тенью под нею: пролёт вниз набирается из таких.
    ("stair_step", &[&["stairs", "stone", "f"]], &["railing", "path", "platform", "corner"]),
    // Перила к ним: тонкая полоса той же длины.
    ("stair_rail", &[&["stairs", "railing", "stone", "path"]], &[]),
    ("stump", &[&["stump"], &["пень"]], &[]),
    ("stalagmite_ice", &[&["arctic", "stalagmite", "ice"], &["stalagmite", "ice"], &["сосулька"]], &[]),
    ("crystal", &[&["underdark", "crystal"], &["crystal", "rock"], &["кристалл"]], &[]),
    // Грибы у болота — бурые и белые; светящиеся Подземья — для грибной пещеры.
    ("mushroom", &[&["mushroom", "brown"], &["mushroom", "tan"], &["mushroom", "white"], &["гриб"]], &["stalk"]),
    ("mushroom_glow", &[&["underdark", "mushroom"]], &["stalk"]),
    ("wild_reeds", &[&["reeds", "cattail"], &["reeds", "sedge"], &["камыш"]], &[]),
    ("cattail", &[&["cattail", "brown"], &["cattail", "yellow"], &["рогоз"]], &[]),
    // Руины под открытым небом (`ruins.rs`): кладка камень к камню, осыпь, упавшие колонны.
    ("ruin_block", &[&["rubble", "brick", "stone"]], &["broken", "pile"]),
    ("ruin_block_broken", &[&["rubble", "brick", "stone", "broken"]], &["pile"]),
    ("ruin_bit", &[&["rubble", "stone"]], &["brick", "pile", "broken", "slab"]),
    ("ruin_pile", &[&["rubble", "pile", "stone"]], &["straight", "wood", "corner", "brick", "a17", "a23", "a33", "a34", "b8", "b9"]),
    ("ruin_column", &[&["pillar", "stone", "g1"]], &["broken"]),
    ("ruin_column_slim", &[&["pillar", "stone", "c1"]], &["broken"]),
    ("ruin_stub", &[&["pillar", "stone", "k1"]], &["broken"]),
    ("ruin_drum", &[&["pillar", "broken", "stone", "a20"], &["pillar", "broken", "stone", "a21"], &["pillar", "broken", "stone", "a22"], &["pillar", "broken", "stone", "a23"], &["pillar", "broken", "stone", "b20"], &["pillar", "broken", "stone", "b21"], &["pillar", "broken", "stone", "b22"], &["pillar", "broken", "stone", "b23"], &["pillar", "broken", "stone", "c21"], &["pillar", "broken", "stone", "c22"], &["pillar", "broken", "stone", "c23"], &["pillar", "broken", "stone", "d14"], &["pillar", "broken", "stone", "d19"], &["pillar", "broken", "stone", "d20"], &["pillar", "broken", "stone", "d21"], &["pillar", "broken", "stone", "d22"], &["pillar", "broken", "stone", "d23"], &["pillar", "broken", "stone", "d24"]], &["headstone", "piece"]),
    ("ruin_altar", &[&["altar", "stone"]], &[]),
    ("ruin_statue", &[&["statue", "stone", "hooded"]], &["pointing", "broken", "fallen"]),
    ("ruin_goddess", &[&["statue", "stone", "pitcher"]], &["broken", "fallen"]),
    ("ruin_obelisk", &[&["statue", "stone", "obelisk"]], &["broken", "fallen"]),
    ("ruin_well", &[&["well", "stone"]], &["c2", "d2", "d3"]),
    ("ruin_tomb", &[&["tombstone", "stone"]], &["broken", "fallen", "a5", "a6", "b5", "b6"]),
    ("ruin_bench", &[&["bench", "stone", "a2"]], &["damaged", "fallen", "wall"]),
    ("ruin_bench_damaged", &[&["bench", "stone", "damaged", "a2"]], &["wall"]),
    ("ruin_bench_fallen", &[&["bench", "stone", "fallen"]], &["wall"]),
    ("ruin_sarcophagus", &[&["sarcophagus", "stone", "a1"]], &[]),
    ("ruin_brazier", &[&["brazier", "a", "empty"], &["brazier", "b", "empty"]], &[]),
    ("ruin_urn", &[&["urn", "clay", "red", "open"]], &[]),
    // Кто пришёл после: костёр путников, искатели, след осады.
    ("ruin_fire", &[&["campfire", "stone", "a1", "lit"]], &["wood"]),
    ("ruin_fire_cold", &[&["campfire", "stone", "a1"]], &["wood", "lit", "spit"]),
    ("ruin_bedroll", &[&["bedroll", "cloth", "green", "1x2"]], &["blanket", "pillow", "fur"]),
    ("ruin_bedroll_other", &[&["bedroll", "cloth", "beige", "1x2"]], &["blanket", "pillow", "fur"]),
    ("ruin_backpack", &[&["backpack", "leather"]], &[]),
    ("ruin_firewood", &[&["firewood", "pile", "wood"]], &["log", "snowy", "frosty"]),
    ("ruin_beam", &[&["beam", "wood", "ashen", "broken"]], &[]),
    ("ruin_debris", &[&["debris", "pile", "wood", "ashen"], &["debris", "pile", "wood", "dark"]], &["snowy", "frosty"]),
    ("ruin_tent", &[&["tent", "cloth", "tan", "a1"], &["tent", "cloth", "tan", "a2"], &["tent", "cloth", "tan", "b1"], &["tent", "cloth", "tan", "b2"]], &["cutout", "modular", "canvas", "ending", "stripped", "entrance"]),
    ("ruin_crate", &[&["crate", "wood", "ashen", "a"], &["crate", "wood", "ashen", "b"], &["crate", "wood", "ashen", "c"]], &["misc"]),
    ("ruin_basket", &[&["basket", "wood", "ashen", "a"]], &[]),
    ("ruin_bucket", &[&["bucket", "wood", "ashen", "a1"], &["bucket", "wood", "ashen", "a2"]], &["filled"]),
    ("ruin_shovel", &[&["shovel", "wood", "ashen"]], &[]),
    ("ruin_pick", &[&["pickaxe", "wood", "ashen"]], &[]),
    ("ruin_barrow", &[&["wheelbarrow", "wood", "ashen", "a"]], &["filled"]),
    ("ruin_ladder", &[&["ladder", "wood", "ashen", "leaned", "a3"]], &[]),
    ("ruin_bones", &[&["skeleton", "humanoid", "white"]], &["arranged", "bloody"]),
    ("ruin_bones_old", &[&["skeleton", "humanoid", "yellowed"]], &["arranged", "bloody"]),
    ("ruin_camel", &[&["skeleton", "yellowed", "camel", "a1"]], &["jaw", "ribcage", "skull", "spine"]),
    ("ruin_catapult", &[&["catapult", "wood", "ashen"]], &[]),
    ("ruin_ammo", &[&["catapult", "ammo", "rock"]], &[]),
    ("ruin_ballista", &[&["ballista", "wood", "ashen"]], &["bolt"]),
    ("ruin_arrows", &[&["arrow", "volley"]], &[]),
    ("ruin_shield", &[&["broken", "shield", "wood", "ashen"]], &["bloody"]),
    ("ruin_weapon", &[&["sword", "metal", "rusty"], &["spear", "metal", "rusty"]], &["shamshir", "khopesh", "chain", "sickle"]),
    ("ruin_cart_snow", &[&["cart", "wood", "snowy"]], &[]),
    ("ruin_barrel_snow", &[&["barrel", "wood", "snowy"]], &["broken"]),
    ("ruin_barrel_broken", &[&["barrel", "broken", "side", "wood", "snowy"]], &[]),
    ("ruin_box_snow", &[&["box", "broken", "wood", "snowy"]], &[]),
    ("ruin_debris_snow", &[&["debris", "pile", "wood", "snowy"]], &[]),
    ("ruin_sled", &[&["sled", "wood", "snowy", "a1"]], &[]),
    ("ruin_log_snow", &[&["arctic", "fir", "log", "snowy"]], &["stump"]),
    ("ruin_hole", &[&["ice", "fishing", "hole", "a1"]], &[]),
    ("ruin_crack", &[&["arctic", "cracked", "ice", "clear"]], &[]),
    ("ruin_tracks", &[&["arctic", "snow", "tracks", "human"]], &[]),
    // Снег и песок у стен: кромки прямой стороной к кладке, шапки, намёты.
    ("ruin_snow_edge", &[&["arctic", "snow", "edge", "a2"], &["arctic", "snow", "edge", "a3"], &["arctic", "snow", "edge", "a5"]], &[]),
    ("ruin_snow_cap", &[&["arctic", "snow", "pile", "a1"], &["arctic", "snow", "pile", "a2"], &["arctic", "snow", "pile", "a3"], &["arctic", "snow", "pile", "a4"], &["arctic", "snow", "pile", "a5"], &["arctic", "snow", "pile", "a6"]], &[]),
    ("ruin_snow_heap", &[&["arctic", "snow", "pile", "a8"], &["arctic", "snow", "pile", "a9"], &["arctic", "snow", "pile", "a10"], &["arctic", "snow", "pile", "a11"]], &[]),
    ("ruin_sand_edge", &[&["desert", "sand", "yellow", "edge", "a1"], &["desert", "sand", "yellow", "edge", "a3"], &["desert", "sand", "yellow", "edge", "a9"]], &[]),
    ("ruin_sand_heap", &[&["desert", "sand", "yellow", "pile", "a5"], &["desert", "sand", "yellow", "pile", "a7"], &["desert", "sand", "yellow", "pile", "a9"], &["desert", "sand", "yellow", "pile", "a10"]], &[]),
    ("ruin_sand_mound", &[&["desert", "sand", "yellow", "pile", "a1"], &["desert", "sand", "yellow", "pile", "a2"], &["desert", "sand", "yellow", "pile", "a4"], &["desert", "sand", "yellow", "pile", "a8"]], &[]),
    // Что растёт на лугу, в снегу и в песках.
    ("ruin_tuft", &[&["grass", "patch", "green1"], &["grass", "patch", "green2"]], &[]),
    ("ruin_weed", &[&["weed", "green1"], &["weed", "green2"]], &["edge", "a21", "a22", "a23", "a24", "a25", "a26", "a27", "a28", "a29", "a30", "a31", "a32", "a33", "a34", "a35", "a36", "a37", "a38", "a39"]),
    ("ruin_long_grass", &[&["long", "grass", "green"]], &["a13", "a14", "a15", "a16", "a17", "a18", "a19", "a20"]),
    ("ruin_fern", &[&["fern", "green"]], &[]),
    ("ruin_flower_white", &[&["flower", "white", "a1"], &["flower", "white", "a2"], &["flower", "white", "a3"], &["flower", "white", "a4"], &["flower", "white", "a5"], &["flower", "white", "a6"], &["flower", "white", "a7"], &["flower", "white", "a8"]], &["large"]),
    ("ruin_flower_yellow", &[&["flower", "yellow", "a1"], &["flower", "yellow", "a2"], &["flower", "yellow", "a3"], &["flower", "yellow", "a4"], &["flower", "yellow", "a5"], &["flower", "yellow", "a6"], &["flower", "yellow", "a7"], &["flower", "yellow", "a8"]], &["large"]),
    ("ruin_ivy", &[&["ivy", "green1"]], &["leafless", "edge"]),
    ("ruin_vine", &[&["vine", "green"]], &[]),
    ("ruin_rock", &[&["rock", "stone", "mossy", "c1"], &["rock", "stone", "mossy", "c13"], &["rock", "stone", "mossy", "c17"]], &[]),
    ("ruin_rock_small", &[&["rock", "stone", "mossy"], &["stone", "mossy"]], &[]),
    ("ruin_bush", &[&["bush", "green"]], &[]),
    ("ruin_tree", &[&["tree", "green"]], &[]),
    ("ruin_fir_large", &[&["arctic", "fir", "tree", "snow", "large"]], &["stump"]),
    ("ruin_fir_medium", &[&["arctic", "fir", "tree", "snow", "medium"]], &["stump"]),
    ("ruin_fir_small", &[&["arctic", "fir", "tree", "snow", "small"]], &["stump"]),
    ("ruin_boulder_snow", &[&["arctic", "boulder", "stone", "snowy"]], &[]),
    ("ruin_rock_snow", &[&["arctic", "rock", "stone", "snowy"]], &[]),
    ("ruin_bush_snow", &[&["arctic", "bush", "snow"]], &[]),
    ("ruin_plant_snow", &[&["arctic", "plant", "snow", "dead"]], &[]),
    ("ruin_grass_snow", &[&["arctic", "snowy", "grass"]], &[]),
    ("ruin_palm", &[&["palm", "tree", "green1"]], &[]),
    ("ruin_boulder_sand", &[&["desert", "boulder", "sandstone"]], &[]),
    ("ruin_rock_sand", &[&["desert", "rock", "sandstone"]], &[]),
    ("ruin_rock_buried", &[&["desert", "buried", "rock", "sandstone"]], &[]),
    ("ruin_grass_sand", &[&["desert", "grass", "dry", "patch"]], &[]),
    ("ruin_sage", &[&["sage", "brush", "dry"]], &[]),
    ("ruin_cactus", &[&["cactus", "green", "a1"], &["cactus", "green", "a2"], &["cactus", "green", "a3"], &["cactus", "green", "a4"], &["cactus", "green", "a5"]], &["chunky", "saguaro"]),
    // Местность (`wilds.rs`): что стоит и лежит в её местах.
    ("wild_den", &[&["cliff", "entrance", "stone", "earthy", "a3"], &["cliff", "entrance", "stone", "earthy", "a4"], &["cliff", "entrance", "stone", "earthy", "a5"]], &["underdark"]),
    // Темнота в проёме логова — тени FA друг на друге.
    ("wild_dark", &[&["shadow", "b", "60", "circle", "full"]], &[]),
    ("wild_nest", &[&["nest", "huge"], &["nest", "large", "mossy"]], &["crows"]),
    ("wild_beast", &[&["skeleton", "white", "deer", "2x1"], &["skeleton", "white", "cow", "3x2"], &["skeleton", "white", "boar", "2x1"], &["skeleton", "white", "bear", "3x2"]], &["skull", "ribcage", "leg", "jaw", "spine", "bloody"]),
    ("wild_log", &[&["log", "light", "6x2"], &["log", "light", "5x2"]], &["bridge", "pile", "fir"]),
    ("wild_trunk", &[&["fir", "log", "ashen", "1x3"], &["fir", "log", "light", "1x3"]], &["snowy"]),
    ("wild_seat", &[&["fir", "log", "ashen", "1x2"], &["fir", "log", "mossy", "1x2"]], &["snowy"]),
    ("wild_axe", &[&["woodchopping", "axe", "wood"]], &["bloody"]),
    ("wild_saw", &[&["crosscut", "saw", "wood"]], &[]),
    ("wild_wagon", &[&["wagon", "wood", "ashen", "d1"], &["wagon", "wood", "ashen", "e1"], &["wagon", "wood", "ashen", "e2"]], &["filled"]),
    ("wild_wheel", &[&["wheel", "wood", "ashen", "a1"], &["wheel", "wood", "ashen", "b1"], &["wheel", "wood", "ashen", "d1"]], &["steering", "spinning", "water", "gear"]),
    ("wild_plough", &[&["plough", "wood", "ashen"], &["plough", "wood", "walnut"]], &["yoke"]),
    ("wild_scarecrow", &[&["scarecrow", "brown", "a2"], &["scarecrow", "yellow", "a2"], &["scarecrow", "green", "a2"]], &["hat"]),
    ("wild_hive", &[&["beehive", "wicker"]], &[]),
    ("wild_shelter", &[&["lean", "to", "wood", "ashen"]], &[]),
    ("wild_boat", &[&["rowboat", "wood", "ashen"]], &["broken", "upsidedown"]),
    ("wild_sign", &[&["sign", "post", "wood", "ashen"], &["sign", "post", "wood", "dark"]], &[]),
    ("wild_dirt", &[&["pile", "dirt", "01", "c2"], &["pile", "dirt", "01", "c3"]], &[]),
    ("wild_cabbage", &[&["cabbage", "green", "a1"], &["cabbage", "green", "a2"]], &["leaf"]),
    ("wild_pumpkin", &[&["pumpkin", "orange1"], &["pumpkin", "orange2"]], &["piece", "carved", "lit"]),
    ("wild_net", &[&["net", "01", "pile", "2x1"], &["net", "01", "pile", "1x1"]], &[]),
    ("wild_fish", &[&["fish", "01", "pile", "1x1"]], &[]),
    ("wild_tackle", &[&["fishing", "tackle"]], &["metal"]),
    ("wild_arrow", &[&["arrow", "a", "01"], &["arrow", "a", "02"], &["arrow", "stuck"]], &["colorable", "quiver"]),
    // Лагеря (`wilds_camps.rs`).
    ("camp_tent", &[&["tent", "cloth", "b2"], &["tent", "leather", "b2"]], &["cutout", "modular", "entrance", "ending", "rolled", "straight", "corner", "colorable"]),
    ("camp_tent_long", &[&["tent", "cloth", "a1"], &["tent", "cloth", "a2"], &["tent", "leather", "a1"], &["tent", "leather", "a2"]], &["cutout", "modular", "entrance", "ending", "rolled", "straight", "corner", "colorable"]),
    ("camp_tent_big", &[&["tent", "cloth", "d2"], &["tent", "cloth", "e2"], &["tent", "cloth", "f2"], &["tent", "leather", "d2"], &["tent", "leather", "e2"], &["tent", "leather", "f2"]], &["cutout", "modular", "entrance", "ending", "rolled", "straight", "corner", "colorable"]),
    ("camp_pavilion", &[&["tent", "cloth", "l1"]], &["cutout", "modular", "entrance", "ending", "rolled", "straight", "corner", "colorable"]),
    ("camp_lean", &[&["lean", "to", "cloth", "canvas"], &["lean", "to", "leather", "canvas"]], &[]),
    ("camp_tarp", &[&["tarp", "assembled", "wood", "ashen", "beige", "a2"], &["tarp", "assembled", "wood", "ashen", "beige", "a3"], &["tarp", "assembled", "wood", "ashen", "beige", "a4"]], &["ruined"]),
    ("camp_tent_down", &[&["folded", "tent", "canvas"]], &[]),
    ("camp_fire_big", &[&["campfire", "wood", "ashen", "stone", "earthy", "lit", "c1"]], &[]),
    ("camp_tripod", &[&["campfire", "tripod", "wood", "ashen"]], &[]),
    ("camp_pot", &[&["cauldron", "metal", "gray", "filled", "a1"], &["cauldron", "metal", "gray", "filled", "a2"], &["cauldron", "metal", "gray", "filled", "a3"], &["cauldron", "metal", "gray", "filled", "a4"], &["cauldron", "metal", "gray", "filled", "a5"], &["cauldron", "metal", "gray", "filled", "a6"]], &[]),
    ("camp_cauldron", &[&["cauldron", "metal", "gray", "filled", "b1"], &["cauldron", "metal", "gray", "filled", "b2"], &["cauldron", "metal", "gray", "filled", "b3"], &["cauldron", "metal", "gray", "filled", "b4"], &["cauldron", "metal", "gray", "filled", "b5"], &["cauldron", "metal", "gray", "filled", "b6"]], &[]),
    ("camp_spit", &[&["campfire", "spit", "metal", "black", "a1", "1x3"]], &[]),
    ("camp_grill", &[&["cooking", "pit", "brick", "earthy", "b1"], &["cooking", "pit", "brick", "earthy", "b2"]], &[]),
    ("camp_wagon", &[&["wagon", "wood", "ashen", "a3"], &["wagon", "wood", "ashen", "b3"]], &["filled"]),
    ("camp_wagon_load", &[&["wagon", "wood", "ashen", "filled", "c1"], &["wagon", "wood", "ashen", "filled", "d1"], &["wagon", "wood", "ashen", "filled", "d2"], &["wagon", "wood", "ashen", "filled", "d3"]], &[]),
    ("camp_wagon_jail", &[&["wagon", "wood", "ashen", "c1"]], &["filled"]),
    ("camp_cart", &[&["cart", "wood", "ashen", "filled"]], &["rusty"]),
    ("camp_hide_frame", &[&["tanning", "rack", "wood", "ashen", "leather", "gray", "b1"], &["tanning", "rack", "wood", "ashen", "leather", "gray", "c1"], &["tanning", "rack", "wood", "ashen", "leather", "gray", "a1"]], &[]),
    ("camp_hide_rack", &[&["tanning", "rack", "wood", "ashen", "leather", "gray", "a2"], &["tanning", "rack", "wood", "ashen", "leather", "gray", "b2"], &["tanning", "rack", "wood", "ashen", "leather", "gray", "c2"]], &[]),
    ("camp_fish_rack", &[&["drying", "rack", "wood", "ashen", "fish", "02", "e1"], &["drying", "rack", "wood", "ashen", "fish", "02", "e2"], &["drying", "rack", "wood", "ashen", "fish", "02", "c1"]], &[]),
    ("camp_hide", &[&["rawhide", "leather", "brown", "h1"], &["rawhide", "leather", "brown", "i1"], &["rawhide", "leather", "brown", "j1"], &["rawhide", "leather", "brown", "k1"]], &["gray", "folded", "rolled"]),
    ("camp_hide_roll", &[&["rawhide", "leather", "brown", "rolled"]], &["gray"]),
    ("camp_fur", &[&["rug", "fur", "a"]], &["02", "05", "10", "11", "12", "13", "14", "15"]),
    ("camp_bear", &[&["rug", "bear", "a"]], &[]),
    ("camp_line", &[&["clothes", "line", "a1"], &["clothes", "line", "a2"], &["clothes", "line", "a3"], &["clothes", "line", "a4"], &["clothes", "line", "a5"]], &["colorable"]),
    ("camp_post", &[&["fence", "wood", "ashen", "b", "post", "b1"], &["fence", "wood", "ashen", "b", "post", "c1"]], &[]),
    ("camp_spikes", &[&["barricade", "spike", "ashen", "a1"], &["barricade", "spike", "ashen", "a2"], &["barricade", "spike", "ashen", "b1"], &["barricade", "spike", "ashen", "b2"]], &["bilateral"]),
    ("camp_mantlet", &[&["mantlet", "wood", "ashen", "b1"], &["mantlet", "wood", "ashen", "b2"]], &[]),
    ("camp_target", &[&["target", "stand", "wood", "ashen"], &["target", "hay"]], &["colorable"]),
    ("camp_dummy", &[&["target", "dummy", "tan", "wood", "ashen"]], &[]),
    ("camp_forge", &[&["forge", "lit", "stone", "earthy", "small", "circle"]], &[]),
    ("camp_anvil", &[&["anvil", "stand", "metal", "gray"]], &[]),
    ("camp_grindstone", &[&["grindstone", "wood", "ashen", "a"]], &["rusty"]),
    ("camp_arrow", &[&["arrow", "a", "01"], &["arrow", "a", "02"]], &["colorable", "quiver", "stuck"]),
    ("camp_quiver", &[&["quiver", "leather", "brown"]], &["frosty"]),
    ("camp_banner", &[&["flag", "angled", "fabric", "a1"]], &["ripped"]),
    ("camp_log", &[&["fir", "log", "ashen", "c1"], &["fir", "log", "ashen", "c2"], &["fir", "log", "ashen", "c3"], &["fir", "log", "ashen", "c4"]], &["snowy"]),
    ("camp_bench", &[&["bench", "wood", "ashen", "d1"]], &["fabric", "leather"]),
    ("camp_stool", &[&["stool", "wood", "ashen", "a"], &["stool", "wood", "ashen", "a1"], &["stool", "wood", "ashen", "b"]], &["fabric", "leather", "broken", "fallen"]),
    ("camp_bowl", &[&["bowl", "metal", "gray", "filled", "a3"]], &[]),
    ("camp_ration", &[&["food", "ration", "cloth", "beige"]], &[]),
    ("camp_plates", &[&["table", "arrangement", "a12"]], &[]),
    ("camp_loot", &[&["table", "arrangement", "a161"]], &[]),
    ("camp_papers", &[&["table", "arrangement", "a172"]], &[]),
    ("camp_ham", &[&["meat", "ham"]], &[]),
    ("camp_cards", &[&["playing", "cards"]], &["colorable"]),
    ("camp_basket", &[&["basket", "bin", "wicker", "ashen", "filled", "a1"], &["basket", "bin", "wicker", "ashen", "filled", "a2"], &["basket", "bin", "wicker", "ashen", "filled", "a3"], &["basket", "bin", "wicker", "ashen", "filled", "a4"], &["basket", "bin", "wicker", "ashen", "filled", "a5"], &["basket", "bin", "wicker", "ashen", "filled", "a6"]], &[]),
    ("camp_crate", &[&["crate", "wood", "ashen", "a"], &["crate", "wood", "ashen", "b"]], &["lid", "open", "broken", "burnt", "snowy"]),
    ("camp_crate_tools", &[&["crate", "wood", "ashen", "tools"]], &[]),
    ("camp_crate_bread", &[&["crate", "wood", "ashen", "breads"]], &[]),
    ("camp_barrel", &[&["barrel", "wood", "ashen", "a"], &["barrel", "wood", "ashen", "b"], &["barrel", "wood", "ashen", "c"], &["barrel", "wood", "ashen", "d"]], &["lid", "open", "broken", "rum", "tnt", "xxx", "torture", "filled", "fallen", "snowy", "burnt", "side", "stand", "rusty"]),
    ("camp_sack", &[&["sack", "brown", "a1"], &["sack", "brown", "b1"], &["sack", "brown", "c1"], &["sack", "brown", "d1"], &["sack", "brown", "f1"], &["sack", "brown", "g1"], &["sack", "cloth", "brown", "a"]], &[]),
    ("camp_clothes", &[&["clothing", "folded", "pile", "brown"], &["clothing", "folded", "pile", "tan"], &["clothing", "folded", "pile", "olive"]], &[]),
    ("camp_rug_roll", &[&["rolled", "rug", "medium", "1x2"]], &["shadow", "colorable"]),
    ("camp_blood", &[&["blood", "splatter", "a1"], &["blood", "splatter", "a2"], &["blood", "splatter", "a3"], &["blood", "splatter", "a4"]], &[]),
    ("camp_spot", &[&["pile", "dirt", "01", "d1"]], &[]),
    ("camp_trap", &[&["hunting", "trap", "metal", "rusty"]], &[]),
    ("camp_skull", &[&["skeleton", "white", "boar", "skull"], &["skeleton", "white", "cow", "skull"], &["skeleton", "white", "moose", "skull"], &["skeleton", "white", "bear", "skull"]], &["jaw"]),
    ("camp_lantern", &[&["lantern", "metal", "gray"]], &["fallen", "broken", "hanging", "wall"]),
    ("camp_backpack", &[&["backpack", "leather", "tan"], &["backpack", "leather", "brown", "dark"]], &["colorable"]),
    ("camp_bedroll", &[&["bedroll", "cloth", "1x2"], &["bedroll", "leather", "1x2"]], &["fur", "pillow", "blanket", "orange", "purple", "yellow", "pink", "white"]),
    ("camp_bed_fur", &[&["bedroll", "cloth", "fur", "1x2"]], &["orange", "purple", "yellow", "pink", "white", "blue", "red"]),
    ("camp_bed_roll", &[&["bedroll", "cloth", "d", "1x1"], &["bedroll", "cloth", "e", "1x1"], &["bedroll", "cloth", "f", "1x1"]], &["fur", "orange", "purple", "yellow", "pink", "white"]),
    ("camp_torch", &[&["torch", "stake", "wood", "ashen", "lit"]], &["fallen", "broken"]),
    ("camp_water", &[&["bucket", "wood", "ashen", "filled", "a1"]], &[]),
    ("camp_guts", &[&["bucket", "wood", "ashen", "filled", "a10"]], &[]),
    ("camp_shovel", &[&["shovel", "wood", "ashen"]], &["rusty", "broken"]),
    ("camp_map", &[&["map", "world"]], &["e"]),
    ("camp_table", &[&["table", "rectangle", "wood", "ashen", "e", "2x1"], &["table", "rectangle", "wood", "ashen", "f", "2x1"], &["table", "rectangle", "wood", "ashen", "g", "2x1"]], &[]),
    ("camp_saddle", &[&["saddle", "stand", "leather", "brown1"], &["saddle", "stand", "leather", "brown2"], &["saddle", "stand", "leather", "brown3"]], &[]),
    ("camp_trough", &[&["trough", "wood", "ashen", "water"]], &[]),
    ("camp_feed", &[&["trough", "wood", "ashen", "grain"]], &[]),
    ("camp_straw", &[&["hay", "bedding", "c1", "brown"]], &[]),
    ("camp_hay", &[&["hay", "bale", "01", "a1"], &["hay", "bale", "01", "a2"], &["hay", "bale", "01", "a3"], &["hay", "bale", "01", "b1"], &["hay", "bale", "01", "b2"]], &[]),
    ("camp_hay_loose", &[&["hay", "pile", "01"]], &[]),
    ("camp_cage", &[&["cage", "wood", "ashen", "a"], &["cage", "wood", "ashen", "b"]], &["top", "bottom", "door"]),
    ("camp_stocks", &[&["stocks", "wood", "ashen", "a1"], &["stocks", "wood", "ashen", "a2"]], &["open", "side"]),
    ("camp_totem", &[&["totem", "bone", "antler"]], &[]),
    ("camp_drum", &[&["drum", "tribal", "wood", "ashen"]], &[]),
    ("camp_bone_spike", &[&["beast", "bone", "white", "spike"]], &[]),
    ("camp_chop", &[&["firewood", "log", "pile", "wood"]], &["snowy", "frosty"]),
];

/// Травы с тем же номером, но другого семейства.
const WILD_NOT: &[&str] = &["marsh", "rough", "sparse", "wild", "wind", "short", "long", "medium"];

const WALLS: &[Slot] = &[
    ("wall_stone_blocks", &[&["stone", "block"], &["stone", "blocks"], &["stone"], &["камень"]], &["field", "rubble", "ruin", "ruined", "cave", "rough"]),
    ("wall_sandstone", &[&["sandstone"], &["песчаник"]], &[]),
    ("wall_brick", &[&["brick"], &["bricks"], &["кирпич"]], &[]),
    ("wall_fieldstone", &[&["fieldstone"], &["field", "stone"], &["rubble"], &["rough", "stone"], &["бут"]], &["ruin", "ruined"]),
    ("wall_ruined", &[&["ruined"], &["ruin"], &["руины"]], &["block", "blocks"]),
    ("wall_ruined_blocks", &[&["ruined", "block"], &["ruined", "blocks"], &["ruin", "block"]], &[]),
    ("wall_wood", &[&["wood"], &["wooden"], &["plank"], &["planks"], &["log"], &["дерево"], &["доски"]], &["timber", "palisade"]),
    ("wall_palisade", &[&["palisade"], &["частокол"]], &[]),
    ("wall_metal", &[&["metal"], &["iron"], &["steel"], &["металл"]], &[]),
    // Только своя: решётка FA — дорожка (`…_Path`) толщиной в 0,03 клетки, на карте её не видно.
    ("wall_bars", &[&["cell", "bars"], &["решётка"], &["решетка"]], &[]),
    ("wall_thatch", &[&["thatch"], &["straw"], &["солома"]], &[]),
    ("wall_timber", &[&["timber"], &["halftimber"], &["half", "timber"], &["tudor"], &["фахверк"]], &[]),
    ("wall_hedge", &[&["hedge"], &["изгородь"]], &[]),
    // Скалы FA (`Cliff_Stone_*`): земляные, ледяные, песчаные — не пещера; верх скалы — часть.
    ("wall_cave", &[&["cliff", "stone"], &["cave"], &["rock"], &["скала"]], &["top"]),
    // Скалы под вид пещеры: каменная — сланец и бурый камень, болотная — мшистый и
    // земляной, грибная — лиловый.
    ("wall_cave_stone", &[&["cliff", "stone", "slate"], &["cliff", "stone", "earthy"]], &["top", "sand", "desert"]),
    ("wall_cave_ice", &[&["cliff", "ice"], &["arctic", "ice", "cliff"]], &["top"]),
    ("wall_cave_sand", &[&["cliff", "stone", "sandstone"], &["cliff", "sandy"]], &["top"]),
    ("wall_cave_moss", &[&["cliff", "stone", "mossy"], &["cliff", "dirt"]], &["top"]),
    ("wall_cave_volcanic", &[&["cliff", "stone", "volcanic"]], &["top", "sand", "desert"]),
    ("wall_cave_purple", &[&["cliff", "stone", "purple"]], &["top"]),
    // Лаз, вырытый в земле: бурый срез в клетку толщиной.
    ("wall_burrow", &[&["cliff", "dirt", "02", "f1"], &["cliff", "dirt", "02", "g1"]], &["top"]),
    // Рельеф: стенка обрыва (полоса скалы FA, верх — кромка), гребень уступа, осыпь.
    ("wall_cliff", &[&["cliff", "stone", "earthy"], &["cliff", "stone", "slate"], &["cliff", "stone"]], &["top", "sand", "desert", "purple", "arctic"]),
    ("wall_ridge", &[&["grass", "ridge", "dirt"], &["grass", "ridge", "stone"], &["bank", "grass"]], &[]),
    ("wall_under_cliff", &[&["under", "cliff", "stone", "earthy"], &["under", "cliff", "stone"], &["under", "cliff"]], &["desert"]),
    ("cy_wall", &[&["alloy"]], &[]),
    ("cy_wall_pipes", &[&["pipes", "steel"]], &[]),
    // Трубы по полу от приборов: полосы с прозрачным фоном.
    ("cy_pipe", &[&["pipe", "single"]], &[]),
    ("cy_pipe2", &[&["pipe", "double"]], &[]),
    ("wall_dwarven", &[&["dwarven"], &["dwarf"], &["гномья"]], &[]),
    ("wall_drow", &[&["drow"], &["obsidian"], &["обсидиан"]], &[]),
    // Под кладкой руин: лента, по которой в Foundry встают стены; бок раскопа.
    ("ruin_wall", &[&["stone", "a"]], &["brick"]),
    ("ruin_pit_face", &[&["cliff", "sandy", "01", "h1"]], &[]),
];

const PORTALS: &[Slot] = &[
    // `Door_Large` — двустворчатая на две клетки: в одну створку она растягивалась.
    ("door_wood", &[&["door"], &["дверь"]], &["frame", "double", "window", "arch", "gate", "secret", "trap", "trapdoor", "large", "косяк"]),
    ("door_wood_iron", &[&["door", "iron"], &["door", "reinforced"], &["дверь", "окованная"]], &["frame", "double"]),
    ("door_metal", &[&["door", "metal"], &["door", "steel"], &["дверь", "железная"]], &["frame", "double"]),
    // Решётка камеры: у FA это тонкая серая дверь `Door_Metal_Gray_A`.
    ("door_bars", &[&["door", "metal", "gray", "a"]], &["frame", "double"]),
    // Опускная решётка на весь проём в две клетки.
    ("portcullis", &[&["portcullis", "metal"]], &[]),
    // Железные косяки FA — для киберпанка.
    ("frame_door_metal", &[&["door", "frame", "metal"]], &["double"]),
    ("frame_double_metal", &[&["door", "frame", "double", "metal"]], &[]),
    // Каменные косяки FA в тон стены: на одну клетку и двойной на две.
    ("frame_door_stone", &[&["door", "frame", "stone"]], &["double"]),
    ("frame_double_stone", &[&["door", "frame", "double", "stone"]], &[]),
    // Малые подоконники FA нарисованы торчком, часть — на чёрном фоне.
    ("window_stone", &[&["window", "stone"], &["window"], &["окно"]], &["frame", "glass", "stained", "broken", "small"]),
    ("window_wood", &[&["window", "wood"], &["window", "wooden"], &["window"]], &["frame", "glass", "stained", "broken", "small"]),
];

const ROOFS: &[Slot] = &[
    ("roof_clay_red", &[&["clay", "red"], &["tile", "red"], &["tiles", "red"], &["terracotta"], &["clay"], &["черепица"]], &[]),
    ("roof_clay_brown", &[&["clay", "brown"], &["tile", "brown"], &["clay"], &["черепица"]], &[]),
    ("roof_clay_green", &[&["clay", "green"], &["tile", "green"], &["clay"], &["черепица"]], &[]),
    ("roof_slate_blue", &[&["slate", "blue"], &["slate"], &["сланец"]], &[]),
    ("roof_slate_gray", &[&["slate", "gray"], &["slate", "grey"], &["slate"], &["сланец"]], &[]),
    ("roof_shingle", &[&["shingle"], &["shingles"], &["wood"], &["дранка"]], &[]),
    ("roof_thatch", &[&["thatch"], &["straw"], &["hay"], &["солома"]], &[]),
    ("roof_metal", &[&["corrugated"], &["metal"], &["профнастил"]], &["copper"]),
    ("roof_copper", &[&["copper"], &["медь"]], &[]),
];

/// Слова в начале имени, что не говорят, что за предмет: `Fancy_Chair` — стул,
/// `Wall_Brick` — кирпич, `Double_Bed` — кровать (двуспальность ловит исключение).
const MODIFIERS: &[&str] = &["fancy", "single", "double", "small", "large", "big", "old", "wall", "walls", "roof", "texture", "fa", "arranged"];

/// Чего генератор не берёт никогда: серые заготовки под перекраску и накладки.
const NEVER: &[&str] = &["colorable", "overlay", "path"];

/// Части и обломки предметов у FA: каркас кровати, дверца шкафа, ножка стола, конец
/// моста. Сами по себе они не мебель, а целые наборы (`Arrangement`) — неведомого размера.
const PARTS: &[&str] = &[
    "frame", "headboard", "base", "lid", "insert", "sticker", "side", "end", "corner", "branch", "brackets", "support", "decoration",
    "winch", "patch", "shadow", "piece", "pieces", "part", "top", "leg", "cloth", "runner", "cover", "door", "drawer", "broken", "fallen",
    "arrangement", "filled", "spit", "pile", "flap", "connector", "ending", "blanket", "blankets", "mattress", "pillow", "pillows", "ladder", "headboards", "frames",
];

/// Куда смотрит спина своего предмета, если не вверх, как у встроенных: камины FA
/// нарисованы задней стенкой (дымоход, глухая сторона топки) влево, деревянной
/// полкой и устьем топки вправо; у полукруглого горна плоская сторона внизу.
/// Поворот по часовой, который ставит спину наверх.
fn turn_of(slot: &str, name: &str) -> f32 {
    let file = name.rsplit('/').next().unwrap_or(name);
    // Стойки FA для оружия нарисованы стоя: доской влево, крюками вправо.
    let standing = library::size_from_name(file).is_some_and(|s| s[1] > s[0]);
    if slot.starts_with("weapon_rack") && file.starts_with("Weapon_Rack") && standing {
        90.0
    } else if slot == "cy_bathtub" && file.starts_with("Bathtub_Tech") {
        // Ванна — длинной стороной вдоль стены.
        90.0
    } else if slot == "cy_toilet" && file.starts_with("Toilet_Tech") {
        // Бачок нарисован слева — к стене.
        90.0
    } else if slot == "forge" && file.contains("SemiCircle") {
        180.0
    } else if slot == "fireplace" && file.starts_with("Fireplace_") {
        90.0
    } else if (slot == "stairs_down" || slot == "stair_rail") && file.starts_with("Stairs_") {
        // Пролёт нарисован лёжа: ступени поперёк длинной стороны.
        90.0
    } else {
        0.0
    }
}

/// Размер из имени близок к встроенному — только у столов и сидений: под них место
/// размечено заранее (стол со стульями — 3×4 клетки), и стол 5×2 налезает на соседей,
/// а столик 1×1 оставляет стулья в воздухе. Прочее ставится по своему размеру.
fn fits_size(slot: &str, name: &str) -> bool {
    // Шкура на пол — во весь рост: мелкие и узкие у FA лежат полоской.
    if slot == "fur_pelt" {
        return library::size_from_name(name).is_none_or(|s| s[0].min(s[1]) >= 2.0);
    }
    let beds = ["bed", "bed_double"].contains(&slot);
    if !beds && !["table", "table_round", "chair", "stool", "bar_counter"].contains(&slot) {
        return true;
    }
    let (Some(own), Some(base)) = (library::size_from_name(name), library::builtin_size(&format!("{}{slot}", library::BUILTIN))) else { return true };
    let (big, small) = (own[0].max(own[1]), own[0].min(own[1]));
    let (bb, bs) = (base[0].max(base[1]), base[0].min(base[1]));
    // Застеленная кровать FA одна на оба слота: одиночную от двуспальной отличает ширина.
    big <= bb + 0.5 && small <= bs + 0.5 && big >= bb * 0.75 && (!beds || small >= bs * 0.75)
}

/// Из найденного под слот брать только с этим словом, если такие есть: у FA
/// `Single_Bed_*` — голый матрас под одеяло, застеленные — `Arranged_Bed_*`.
/// Окна FA: в деревянной стене — деревянный подоконник, в каменной — каменный.
/// Жаровня FA без `Lit` — холодные дрова (`map::glow_by_name`); из горящих — обычный огонь, не колдовской.
const PREFER: &[(&str, &str)] = &[("brazier", "lit"), ("brazier", "orange"), ("bed", "arranged"), ("bed_double", "arranged"), ("window_wood", "wood"), ("window_stone", "stone"), ("stair_step", "wide")];

/// Близкие слоты: чем заменить, когда своего под слот нет.
const NEAR: &[(&str, &str)] = &[
    ("tree_summer", "tree"),
    ("tree_spring", "tree"),
    ("tree_autumn", "tree"),
    ("tree_winter", "tree"),
    ("tree_magic", "tree"),
    ("tree_bare", "tree_winter"),
    ("pine", "tree"),
    ("fir", "pine"),
    ("tree_green", "tree_summer"),
    ("stepping_stone", "boulder"),
    ("meadow", "grass_green"),
    ("rough_grass", "grass_dry"),
    ("dry_grass", "rough_grass"),
    ("shingle", "gravel"),
    ("path_gravel", "gravel"),
    ("rock_chalk", "rocky_ground"),
    ("rock_earthy", "rocky_ground"),
    ("rock_slate", "rocky_ground"),
    ("rock_alpine", "rock_chalk"),
    ("rock_sandstone", "rocky_ground"),
    ("rock_redrock", "rocky_ground"),
    ("rock_volcanic", "rocky_ground"),
    ("street", "cobblestone"),
    ("bush_summer", "bush"),
    ("bush_spring", "bush"),
    ("bush_autumn", "bush"),
    ("bush_magic", "bush"),
    ("grass_dry", "grass_green"),
    ("grass_frost", "grass_green"),
    ("moss", "grass_green"),
    ("forest_floor", "grass_green"),
    ("mud", "dirt"),
    ("earth_pale", "earth_pale_fa"),
    ("earth_pale_fa", "dirt"),
    ("earth_dry", "dirt"),
    ("straw_grass", "dry_grass"),
    ("ice_glacier", "ice_pale"),
    ("ice_pale", "ice"),
    ("encina", "tree_green"),
    ("olivo", "tree_green"),
    ("matorral", "bush_summer"),
    ("swamp_wet", "swamp"),
    ("bog_moss", "swamp"),
    ("bog_hummock", "bog_moss"),
    ("bog_water", "water_deep"),
    ("bog_water_edge", "water_shallow"),
    ("ash", "dirt"),
    ("water_deep", "water_shallow"),
    ("sea_deep", "water_deep"),
    ("stone_tiles", "flagstones"),
    ("dungeon_flagstones", "flagstones"),
    ("crypt_floor", "dungeon_flagstones"),
    ("prison_floor", "flagstones"),
    ("temple_floor", "marble"),
    ("temple_stone", "sandstone"),
    ("temple_hall", "temple_stone"),
    ("ruin_floor", "dungeon_flagstones_moss"),
    ("pillar_stone", "pillar"),
    ("statue_figure", "statue"),
    ("pew", "bench"),
    ("altar_cloth", "altar"),
    ("pillar_broken", "rubble"),
    ("dungeon_flagstones_moss", "flagstones"),
    ("rug_round", "rug"),
    ("wall_timber", "wall_wood"),
    ("wall_thatch", "wall_wood"),
    ("wall_palisade", "wall_wood"),
    ("wall_fieldstone", "wall_stone_blocks"),
    ("wall_sandstone", "wall_stone_blocks"),
    ("wall_ruined", "wall_stone_blocks"),
    ("wall_ruined_blocks", "wall_stone_blocks"),
    ("wall_cave", "wall_stone_blocks"),
    ("wall_cave_stone", "wall_cave"),
    ("wall_cave_ice", "wall_cave"),
    ("wall_cave_sand", "wall_cave"),
    ("wall_cave_moss", "wall_cave"),
    ("wall_cave_volcanic", "wall_cave"),
    ("wall_cave_purple", "wall_cave"),
    ("wall_burrow", "wall_cave"),
    ("cave_slate", "cave_floor"),
    ("cave_earthy", "cave_floor"),
    ("cave_sandstone", "sand"),
    ("cave_volcanic", "ash"),
    ("wall_hedge", "wall_wood"),
    ("door_wood_iron", "door_wood"),
    ("weapon_rack_spears", "weapon_rack"),
    ("weapon_rack_axes", "weapon_rack"),
    ("weapon_rack_maces", "weapon_rack"),
    ("weapon_rack_bows", "weapon_rack"),
    ("market_stall_blue", "market_stall"),
    ("market_stall_ochre", "market_stall"),
    ("sandstone", "sand"),
    ("chest_open", "chest"),
    ("treasure_chest", "chest"),
    ("cy_bar", "bar_counter"),
    ("cy_desk", "table"),
    ("cy_chair", "chair"),
    ("cy_crate", "crate"),
    ("cy_floor", "flagstones"),
    ("chest_empty", "chest"),
    ("arena_sand", "sand"),
    ("arena_sand_rough", "sand"),
    ("arena_tiers_sand", "sandstone"),
    ("arena_tiers_slate", "flagstones"),
    ("arena_rug", "rug"),
    ("arena_obelisk", "statue"),
    ("arena_walk_sand", "flagstones"),
    ("arena_walk_slate", "flagstones"),
    ("arena_marble", "marble"),
    ("arena_brazier", "brazier"),
    ("arena_statue", "statue"),
    // Руины: у кого нет камней по одному — обычные вещи и земля.
    ("ruin_pile", "rubble"),
    ("ruin_column", "pillar_stone"),
    ("ruin_column_slim", "pillar_stone"),
    ("ruin_stub", "pillar_broken"),
    ("ruin_drum", "pillar_broken"),
    ("ruin_altar", "altar"),
    ("ruin_statue", "statue"),
    ("ruin_goddess", "statue"),
    ("ruin_obelisk", "statue"),
    ("ruin_well", "well"),
    ("ruin_tomb", "tombstone"),
    ("ruin_bench", "bench"),
    ("ruin_bench_damaged", "bench"),
    ("ruin_bench_fallen", "bench"),
    ("ruin_brazier", "brazier"),
    ("ruin_fire", "campfire"),
    ("ruin_fire_cold", "campfire"),
    ("ruin_bedroll", "bedroll"),
    ("ruin_bedroll_other", "bedroll"),
    ("ruin_crate", "crate"),
    ("ruin_ammo", "boulder"),
    ("ruin_debris", "rubble"),
    ("ruin_debris_snow", "rubble"),
    ("ruin_cart_snow", "cart"),
    ("ruin_barrel_snow", "barrel"),
    ("ruin_rock", "boulder"),
    ("ruin_rock_small", "boulder"),
    ("ruin_boulder_snow", "boulder"),
    ("ruin_rock_snow", "boulder"),
    ("ruin_boulder_sand", "boulder"),
    ("ruin_rock_sand", "boulder"),
    ("ruin_bush", "bush"),
    ("ruin_bush_snow", "bush"),
    ("ruin_tree", "tree_green"),
    ("ruin_fir_large", "tree_winter"),
    ("ruin_fir_medium", "tree_winter"),
    ("ruin_fir_small", "tree_winter"),
    ("ruin_palm", "tree"),
    ("ruin_flags", "flagstones"),
    ("ruin_cobble", "cobblestone"),
    ("ruin_tiles_hall", "stone_tiles"),
    ("ruin_tiles_inner", "stone_tiles"),
    ("ruin_meadow", "meadow"),
    ("ruin_grass", "grass_dry"),
    ("ruin_grass_rough", "rough_grass"),
    ("ruin_dirt", "dirt"),
    ("camp_fire_big", "campfire"),
    ("camp_cauldron", "cauldron"),
    ("camp_wagon", "cart"),
    ("camp_wagon_load", "cart"),
    ("camp_cart", "cart"),
    ("camp_log", "bench"),
    ("camp_bench", "bench"),
    ("camp_stool", "stool"),
    ("camp_table", "table"),
    ("camp_crate", "crate"),
    ("camp_barrel", "barrel"),
    ("camp_sack", "sacks"),
    ("camp_bedroll", "bedroll"),
    ("camp_bed_fur", "bedroll"),
    ("camp_anvil", "anvil"),
    ("camp_stocks", "stocks"),
    ("camp_torch", "brazier"),
    ("wild_meadow", "meadow"),
    ("wild_lush", "meadow"),
    ("wild_dry", "dry_grass"),
    ("wild_rust", "rough_grass"),
    ("wild_wood", "forest_floor"),
    ("wild_fall", "forest_floor"),
    ("wild_road", "dirt"),
    ("wild_field", "mud"),
    ("wild_river", "water_deep"),
    ("wild_pond", "water_deep"),
    ("wild_damp", "rough_grass"),
    ("wild_silt", "mud"),
    ("wild_reeds", "cattail"),
    ("wild_shoal", "gravel"),
    ("wild_shoal_cold", "gravel"),
    ("wild_thaw", "dirt"),
    ("ruin_snow", "snow"),
    ("ruin_snow_fresh", "snow"),
    ("ruin_snow_trod", "snow"),
    ("ruin_snow_grassy", "grass_frost"),
    ("ruin_snow_rocky", "rocky_ground"),
    ("ruin_ice", "ice"),
    ("ruin_sand", "sand"),
    ("ruin_sand_b", "sand"),
    ("ruin_cracked", "earth_dry"),
    ("ruin_pit", "sand"),
    ("ruin_water", "water_shallow"),
    ("ruin_wall", "wall_stone_blocks"),
    ("ruin_pit_face", "wall_cave_sand"),
];

/// Слова имени файла, строчными.
fn file_words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

/// Выбранный под слот ассет: ключ и размер в клетках. `own` — из библиотеки.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub key: String,
    pub size: [f32; 2],
    pub own: bool,
    /// Видимая рамка своего объекта в клетках от середины, без масштаба.
    pub visible: Option<[f32; 4]>,
    /// Доворот по часовой, чтобы спина предмета смотрела вверх (см. [`turn_of`]).
    pub turn: f32,
}

/// Чем мерить картинку, когда размер не в имени: ширина и высота в точках.
pub type Measure = Box<dyn Fn(&str) -> Option<[u32; 2]>>;
/// Чем мерить непрозрачность текстуры, 0..1.
pub type Opacity = Box<dyn Fn(&str) -> Option<f32>>;
/// Форма рисунка: видимая рамка долями холста от середины и маска её клеток.
pub type ShapeOf = Box<dyn Fn(&str) -> Option<([f32; 4], Vec<u16>)>>;

/// Библиотека, разобранная по слотам. От постройки не зависит — только от списка
/// ассетов, поэтому одна на все постройки, пока библиотека не сменилась
/// (`Library::sorted`). Случайность и замеры — в самой [`Palette`], они на одну постройку.
#[derive(Default, Debug, PartialEq)]
pub struct Sorted {
    /// Слот → ключи и имена подходящих ассетов, по алфавиту ключей.
    slots: BTreeMap<&'static str, Vec<(String, String)>>,
    /// Рамы окон FA (`Window_Frame_*`): ставятся поверх подоконника.
    frames: Vec<(String, String)>,
}

pub struct Palette {
    sorted: Rc<Sorted>,
    measure: Measure,
    sizes: RefCell<HashMap<String, [f32; 2]>>,
    /// Чем найти видимую часть картинки (доли от середины); нет — весь холст.
    visible: Option<Box<dyn Fn(&str) -> Option<[f32; 4]>>>,
    boxes: RefCell<HashMap<String, Option<[f32; 4]>>>,
    /// Концы нити по картинке (паутина), доли холста от середины.
    ends: Option<Box<dyn Fn(&str) -> Option<[f32; 4]>>>,
    strands: RefCell<HashMap<String, Option<[f32; 4]>>>,
    /// Форма рисунка для проверки карты: видимая рамка и маска (`library::visible_shape`).
    shapes: Option<ShapeOf>,
    /// Чем мерить непрозрачность текстуры пола; нет — не мерить.
    opacity: Option<Opacity>,
    alphas: RefCell<HashMap<String, Option<f32>>>,
    /// Случайность выбора вариантов — своя у каждого слота: вариант зависит от
    /// зерна карты, слота и номера выбора в этом слоте, а не от того, сколько
    /// выбрали до него. С общим генератором новый слот или сотня деревьев по снимку
    /// сдвигали все следующие выборы: тропа Лулворта выходила то серой, то бурой,
    /// аббатство Болтона — белым.
    rngs: RefCell<BTreeMap<String, Rng>>,
    base: RefCell<String>,
}

fn table_of(kind: Kind) -> &'static [Slot] {
    match kind {
        Kind::Floor => FLOORS,
        Kind::Object => OBJECTS,
        Kind::Wall => WALLS,
        Kind::Door => PORTALS,
        Kind::Roof => ROOFS,
    }
}

/// Первое слово имени файла, не считая оформления (`Fancy_Chair` → chair).
fn head_of(file: &[String]) -> &str {
    file.iter().find(|w| !MODIFIERS.contains(&w.as_str())).map_or("", |w| w.as_str())
}

/// Годится ли ассет слоту своей таблицы; `file` и `head` — слова его имени. Первым
/// делом — слова слота: они отсеивают почти всё. Пока `PARTS` искались у каждого ассета
/// для каждого слота, паки FA (300 000 ассетов) разбирались 17 секунд на каждую постройку.
fn suits((slot, alternatives, none): &Slot, a: &Asset, file: &[String], head: &str) -> bool {
    let in_file = |w: &str| file.iter().any(|f| f == w);
    if !alternatives.iter().any(|alt| alt[0] == head && alt[1..].iter().all(|w| in_file(w))) {
        return false;
    }
    let part = a.kind == Kind::Object && PARTS.iter().any(|w| in_file(w)) && !alternatives.iter().any(|alt| alt.iter().any(|w| PARTS.contains(w)));
    let flight = ["stairs_down", "stair_rail"].contains(slot);
    if part || NEVER.iter().any(|w| in_file(w) && !(flight && *w == "path")) {
        return false;
    }
    let words = a.words();
    !none.iter().any(|w| in_file(w) || words.contains(w)) && fits_size(slot, &a.name)
}

/// Из найденного под слот — только с предпочитаемым словом ([`PREFER`]), если такие есть.
fn keep_preferred(slot: &str, found: &mut Vec<(String, String)>) {
    for (_, word) in PREFER.iter().filter(|p| p.0 == slot) {
        let has = |(_, name): &(String, String)| file_words(name).iter().any(|w| w == word);
        if found.iter().any(has) {
            found.retain(has);
        }
    }
}

impl Sorted {
    /// Замены из библиотеки: только не встроенные ассеты. Слот крыши без своих
    /// совпадений берёт любую крышу из библиотеки.
    pub fn new<'a>(assets: impl IntoIterator<Item = &'a Asset>) -> Self {
        let mut slots: BTreeMap<&'static str, Vec<(String, String)>> = BTreeMap::new();
        let mut roofs = Vec::new();
        let mut frames = Vec::new();
        // Слоты по первому слову: в паках FA 300 000 ассетов, и перебирать для каждого
        // все 262 слота объектов — ещё полсекунды.
        let mut by_head: HashMap<(Kind, &str), Vec<&Slot>> = HashMap::new();
        for kind in [Kind::Floor, Kind::Object, Kind::Wall, Kind::Door, Kind::Roof] {
            for slot in table_of(kind) {
                let heads: BTreeSet<&str> = slot.1.iter().map(|alt| alt[0]).collect();
                for head in heads {
                    by_head.entry((kind, head)).or_default().push(slot);
                }
            }
        }
        for a in assets.into_iter().filter(|a| !a.is_builtin()) {
            let file = file_words(&a.name);
            let head = head_of(&file);
            let in_file = |w: &str| file.iter().any(|f| f == w);
            let named = || (a.key.clone(), a.name.clone());
            if a.kind == Kind::Door && in_file("window") && in_file("frame") {
                frames.push(named());
            }
            for slot in by_head.get(&(a.kind, head)).into_iter().flatten().filter(|slot| suits(slot, a, &file, head)) {
                slots.entry(slot.0).or_default().push(named());
            }
            if a.kind == Kind::Roof && !NEVER.iter().any(|w| in_file(w)) {
                roofs.push(named());
            }
        }
        if !roofs.is_empty() {
            for (slot, _, _) in ROOFS {
                slots.entry(slot).or_insert_with(|| roofs.clone());
            }
        }
        for (slot, v) in &mut slots {
            keep_preferred(slot, v);
            v.sort();
            v.dedup();
        }
        frames.sort();
        Self { slots, frames }
    }

    /// Все свои ассеты слота, по алфавиту ключей; пусто — своих нет.
    pub fn keys(&self, slot: &str) -> Vec<String> {
        self.slots.get(slot).map(|v| v.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default()
    }
}

impl Palette {
    /// Всё встроенное.
    pub fn builtin() -> Self {
        Self::from_sorted(Rc::default(), Box::new(|_| None))
    }

    /// Замены из библиотеки, уже разобранной по слотам.
    pub fn from_sorted(sorted: Rc<Sorted>, measure: Measure) -> Self {
        Self { sorted, measure, sizes: RefCell::default(), visible: None, boxes: RefCell::default(), ends: None, strands: RefCell::default(), shapes: None, opacity: None, alphas: RefCell::default(), rngs: RefCell::default(), base: RefCell::default() }
    }

    /// Замены из списка ассетов: разобрать и собрать.
    #[cfg(test)]
    pub fn from_library(assets: &[Asset], measure: Measure) -> Self {
        Self::from_sorted(Rc::new(Sorted::new(assets)), measure)
    }

    /// Рама под подоконник FA: того же размера (`1x1`, `2x1`, «large»), ближе всех
    /// по материалу и цвету. У FA окно — подоконник и рама, без рамы стоек нет.
    pub fn window_frame(&self, sill: &str) -> Option<String> {
        let file = sill.rsplit(['/', '|']).next().unwrap_or(sill);
        let name = file.rsplit_once('.').map_or(file, |(n, _)| n);
        let words = file_words(name);
        if !words.iter().any(|w| w == "sill") {
            return None;
        }
        let size = words.last()?;
        let large = words.iter().any(|w| w == "large");
        self.sorted
            .frames
            .iter()
            .filter_map(|(key, n)| {
                let f = file_words(n);
                // Узкая рама `Small` — к форточке; наше стекло во весь проём, рама к нему обычная.
                let small = f.iter().any(|w| w == "small");
                (f.last() == Some(size) && f.iter().any(|w| w == "large") == large).then(|| (f.iter().filter(|w| words.contains(w)).count() as i32 - if small { 10 } else { 0 }, key))
            })
            .max_by_key(|(score, key)| (*score, std::cmp::Reverse(*key)))
            .map(|(_, key)| key.clone())
    }

    pub fn with_opacity(mut self, f: Opacity) -> Self {
        self.opacity = Some(f);
        self
    }

    fn alpha(&self, key: &str) -> Option<f32> {
        let f = self.opacity.as_ref()?;
        *self.alphas.borrow_mut().entry(key.to_owned()).or_insert_with(|| f(key))
    }

    /// Пол комнаты, а не накладка. Полы FA непрозрачны от 0,30 (брусчатка, кирпич)
    /// до 0,9, накладки — редкие доски `Flooring_H`, `Shack_Floor_*_B1/B2` — до 0,26.
    /// Трава и земля FA тоже около 0,3 (так они смешиваются), поэтому мерится только
    /// пол комнат. Не смогли измерить — годится.
    fn solid(&self, key: &str) -> bool {
        self.alpha(key).is_none_or(|a| a >= 0.28)
    }

    pub fn with_visible(mut self, f: Box<dyn Fn(&str) -> Option<[f32; 4]>>) -> Self {
        self.visible = Some(f);
        self
    }

    pub fn with_ends(mut self, f: Box<dyn Fn(&str) -> Option<[f32; 4]>>) -> Self {
        self.ends = Some(f);
        self
    }

    /// Концы нити своего ассета, доли холста от середины (кэш: склеп примеряет паутину
    /// в каждой пробной постройке, а картинку раскрывать долго).
    pub fn ends(&self, key: &str) -> Option<[f32; 4]> {
        *self.strands.borrow_mut().entry(key.to_owned()).or_insert_with(|| self.ends.as_ref().and_then(|f| f(key)))
    }

    pub fn with_shapes(mut self, f: ShapeOf) -> Self {
        self.shapes = Some(f);
        self
    }

    /// Форма рисунка — как у окна «Проверка»; без замера — одна рамка.
    pub fn shape(&self, key: &str) -> Option<([f32; 4], Vec<u16>)> {
        self.shapes.as_ref().and_then(|f| f(key)).or_else(|| self.seen(key).map(|b| (b, vec![u16::MAX; crate::library::MASK as usize])))
    }

    pub fn is_empty(&self) -> bool {
        self.sorted.slots.is_empty()
    }

    /// Случайность выбора вариантов: то же зерно — те же варианты.
    pub fn seed(&self, seed: &str) {
        *self.base.borrow_mut() = format!("{seed}/assets");
        self.rngs.borrow_mut().clear();
    }

    /// Встроенный ассет слота — когда библиотека не в деле.
    pub fn builtin_pick(slot: &str) -> Pick {
        let key = format!("{}{slot}", library::BUILTIN);
        // Встроенного под слот нет (дерево осени) — встроенный у близкого слота.
        // Проверка по всем встроенным, а не по размеру объекта: иначе у мха, грязи,
        // глубокой воды и скалы брался «близкий» — трава, земля, мелководье, блоки.
        if !library::is_builtin_key(&key)
            && let Some(near) = NEAR.iter().find(|n| n.0 == slot)
        {
            return Self::builtin_pick(near.1);
        }
        Pick { size: library::builtin_size(&key).unwrap_or([1.0, 1.0]), key, own: false, visible: None, turn: 0.0 }
    }

    /// Ассет под слот: свой, если нашёлся; нет — свой у близкого слота (сухая трава —
    /// просто трава: встроенное пятно на чужой траве режет глаз); иначе встроенный.
    pub fn pick(&self, slot: &str) -> Pick {
        self.pick_toned(slot, "")
    }

    /// Свои ассеты слота в тоне `tone`; нет — близкого к нему слота, нет в тоне — все.
    fn found(&self, slot: &str, tone: &str) -> Option<Cow<'_, [(String, String)]>> {
        let own = |s: &str| self.sorted.slots.get(s).filter(|v| !v.is_empty());
        let near = |s: &str| NEAR.iter().find(|n| n.0 == s).map(|n| n.1);
        let all = own(slot).or_else(|| near(slot).and_then(own)).or_else(|| near(slot).and_then(near).and_then(own))?;
        let tone = tone.to_lowercase();
        // У части FA красный камень зовётся `Red`, а не `Redrock` (ступени).
        let alias = if tone == "redrock" { "red".to_string() } else { tone.clone() };
        let toned: Vec<(String, String)> = if tone.is_empty() { Vec::new() } else { all.iter().filter(|(_, n)| { let w = file_words(n); w.contains(&tone) || w.contains(&alias) }).cloned().collect() };
        Some(if toned.is_empty() { Cow::Borrowed(all.as_slice()) } else { Cow::Owned(toned) })
    }

    /// Земля под слот для больших площадей. У FA одна текстура лежит дважды: в `terrain` —
    /// с высотой в альфе, под смешивание, в `patterns` — сплошная. Поверх тёмного фона
    /// первая гасит снег и песок до серого, поэтому из близнецов берётся вторая.
    pub fn ground_toned(&self, slot: &str, tone: &str) -> String {
        let p = self.pick_toned(slot, tone);
        let stem = |key: &str| library::label(key).to_lowercase();
        if p.own
            && p.key.contains("/terrain/")
            && let Some(found) = self.found(slot, tone)
            && let Some((twin, _)) = found.iter().find(|(k, _)| k.contains("/patterns/") && stem(k) == stem(&p.key))
        {
            return twin.clone();
        }
        p.key
    }

    /// Все варианты слота разом: камни кладки и осыпи берутся сотнями и по размеру, а не по
    /// одному наугад. Размер — самой картинки: мелочь FA обрезана по рисунку, и клетка из
    /// имени её растянула бы. Своих нет ни в слоте, ни рядом — пусто.
    pub fn family(&self, slot: &str, tone: &str) -> Vec<Pick> {
        let Some(found) = self.found(slot, tone) else { return Vec::new() };
        found
            .iter()
            .map(|(key, name)| {
                let size = (self.measure)(key).map(|px| library::picture_size(key, px)).or_else(|| library::size_from_name(name)).unwrap_or([1.0, 1.0]);
                Pick { key: key.to_owned(), size, own: true, visible: None, turn: 0.0 }
            })
            .collect()
    }

    /// Как [`Palette::pick`], но из своих — только те, в имени которых есть слово
    /// `tone` (камень: `slate`, `sandstone`…): так подземелье держит один камень.
    /// Таких нет — из всех.
    pub fn pick_toned(&self, slot: &str, tone: &str) -> Pick {
        let indoor = INDOOR_FLOORS.contains(&slot);
        let Some(found) = self.found(slot, tone) else { return Self::builtin_pick(slot) };
        let mut i = if found.len() > 1 {
            let base = self.base.borrow().clone();
            let mut rngs = self.rngs.borrow_mut();
            let rng = rngs.entry(slot.to_owned()).or_insert_with(|| Rng::new(&format!("{base}/{slot}")));
            rng.int(0, found.len() as i32 - 1) as usize
        } else {
            0
        };
        // Выпала накладка — следующий по списку: мерить все варианты долго (секунды).
        if indoor && let Some(k) = (0..found.len()).map(|step| (i + step) % found.len()).find(|&k| self.solid(&found[k].0)) {
            i = k;
        }
        let (key, name) = &found[i];
        let size = *self.sizes.borrow_mut().entry(key.clone()).or_insert_with(|| {
            let named = library::size_from_name(name).filter(|s| s[0] > 0.0 && s[1] > 0.0);
            let px = (self.measure)(key).map(|px| [(px[0] as f32 / PX_PER_CELL).max(0.25), (px[1] as f32 / PX_PER_CELL).max(0.25)]);
            match (named, px) {
                // Картинка FA обрезана по рисунку (канделябр 180×90 при «1x1», надгробие
                // 180×48): в клетки из имени её растянуло бы. Меньше места из имени и
                // другой формы — берётся как есть, 256 точек на клетку.
                (Some(n), Some(p)) if p[0] <= n[0] + 0.01 && p[1] <= n[1] + 0.01 && ((p[0] / p[1]) / (n[0] / n[1]) - 1.0).abs() > 0.1 => p,
                (Some(n), _) => n,
                (None, Some(p)) => p,
                (None, None) => [1.0, 1.0],
            }
        });
        let visible = *self.boxes.borrow_mut().entry(key.clone()).or_insert_with(|| self.visible.as_ref().and_then(|f| f(key)));
        let visible = visible.map(|[l, t, r, b]| [l * size[0], t * size[1], r * size[0], b * size[1]]);
        Pick { key: key.clone(), size, own: true, visible, turn: turn_of(slot, name) }
    }

    /// Видимая часть своей картинки, доли холста от середины (кэш).
    pub fn seen(&self, key: &str) -> Option<[f32; 4]> {
        *self.boxes.borrow_mut().entry(key.to_owned()).or_insert_with(|| self.visible.as_ref().and_then(|f| f(key)))
    }

    /// Все свои ассеты слота, по алфавиту ключей; пусто — своих нет.
    pub fn keys(&self, slot: &str) -> Vec<String> {
        self.sorted.keys(slot)
    }

    /// Ключ — из того, что даёт под слот [`Palette::pick`]: свой, свой у близкого слота, когда под
    /// этот ничего нет, или встроенный.
    pub fn fits(&self, slot: &str, key: &str) -> bool {
        key == format!("{}{slot}", library::BUILTIN) || self.found(slot, "").is_some_and(|v| v.iter().any(|(k, _)| k == key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(path: &str, kind: Kind) -> Asset {
        Asset::new(format!("pack:fa.dungeondraft_pack|textures/x/{path}"), &format!("FA/{path}"), kind)
    }

    #[test]
    fn strand_ends_are_measured_once() {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = calls.clone();
        let p = Palette::builtin().with_ends(Box::new(move |_| {
            seen.set(seen.get() + 1);
            Some([-0.5, 0.0, 0.5, 0.0])
        }));
        for _ in 0..50 {
            assert_eq!(p.ends("web"), Some([-0.5, 0.0, 0.5, 0.0]));
        }
        assert_eq!(calls.get(), 1, "картинка раскрывается один раз");
    }

    #[test]
    fn coins_are_whole_heaps_not_two_stretched_coins() {
        let a = |n: &str| Asset::new(format!("pack:fa.dungeondraft_pack|textures/x/{n}.webp"), &format!("FA/{n}.webp"), Kind::Object);
        let assets: Vec<Asset> = ["Coin_Pile_Gold_A1_1x1", "Coin_Pile_Gold_A11_1x1", "Coin_Pile_Gold_A25_1x1", "Coin_Pile_Gold_A26_1x1", "Coin_Pile_Gold_A39_1x1", "Treasure_Pile_Gold_A3_1x1"].map(a).to_vec();
        let p = Palette::from_library(&assets, Box::new(fake_measure));
        let keys = p.keys("coins");
        assert_eq!(keys.len(), 2, "{keys:?}");
        assert!(keys.iter().all(|k| k.contains("_A26_") || k.contains("_A39_")), "{keys:?}");
    }

    #[test]
    fn temple_barrels_hold_no_rum() {
        let assets = ["Barrel_Wood_Walnut_C_RUM_1x1.webp", "Barrel_Wood_Walnut_C_1x1.webp"].map(|n| asset(n, Kind::Object)).to_vec();
        let keys = Palette::from_library(&assets, Box::new(fake_measure)).keys("barrel_walnut");
        assert!(keys.len() == 1 && !keys[0].contains("RUM"), "{keys:?}");
    }

    /// Своего под слот нет — берётся свой у близкого, и слот его узнаёт.
    #[test]
    fn a_slot_knows_what_it_borrowed() {
        let p = Palette::from_library(&[asset("Weapon_Rack_Wood_Dark_C1_1x2.webp", Kind::Object)], Box::new(fake_measure));
        let lent = p.pick("weapon_rack_bows");
        assert!(lent.own && p.fits("weapon_rack_bows", &lent.key) && p.fits("weapon_rack", &lent.key), "{lent:?}");
        assert!(p.fits("weapon_rack_bows", "builtin:weapon_rack_bows") && !p.fits("chest", &lent.key));
    }

    /// Самопроверка своего набора: в какие слоты попадает каждый файл папки, кто в двух
    /// слотах сразу и кто ни в одном. `OWN_DIR=папка cargo test own_slots -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn own_slots() {
        let Ok(dir) = std::env::var("OWN_DIR") else { return };
        let mut lib = library::Library::default();
        lib.set_folder(std::path::Path::new(&dir));
        let own: Vec<Asset> = lib.assets.iter().filter(|a| !a.is_builtin() && !a.key.starts_with(library::SET)).cloned().collect();
        let pal = Palette::from_library(&own, Box::new(|_| None));
        for a in &own {
            let file = a.name.rsplit(['/', '\\']).next().unwrap_or(&a.name);
            let mut found: Vec<&str> = Vec::new();
            for table in [FLOORS, OBJECTS, WALLS, PORTALS] {
                found.extend(table.iter().map(|s| s.0).filter(|slot| pal.keys(slot).contains(&a.key)));
            }
            let mark = match found.len() {
                0 => "НИГДЕ ",
                1 => "      ",
                _ => "ДВА+  ",
            };
            println!("{mark}{file:48} {}", found.join(", "));
        }
    }

    #[test]
    fn whole_words_match_and_variants_rotate() {
        let assets = vec![
            asset("Furniture/Bed_Wooden_A_1x2.webp", Kind::Object),
            asset("Furniture/Bedroll_A_1x2.webp", Kind::Object),
            asset("Furniture/Bed_Double_B_2x2.webp", Kind::Object),
            asset("Nature/Tree_Oak_A_3x3.webp", Kind::Object),
            asset("Nature/Oak_Tree_B_3x3.webp", Kind::Object),
            asset("Tables/Coffee_Table_A_2x1.webp", Kind::Object),
            asset("Tables/Fancy_Chair_Red_A_1x1.webp", Kind::Object),
            asset("Terrain/Grass_Green_A.webp", Kind::Floor),
            asset("Terrain/Grass_Dry_B.webp", Kind::Floor),
            asset("Walls/Wall_Timber_A.webp", Kind::Wall),
            asset("Patterns/Roof_Slate_Blue.webp", Kind::Roof),
            asset("Wood_Terrain/Wood_Ashen_Flooring_A.webp", Kind::Floor),
            Asset::new(format!("{}chair", library::BUILTIN), "Встроенные/Стул", Kind::Object),
        ];
        let p = Palette::from_library(&assets, Box::new(|_| Some([512, 768])));
        p.seed("x");
        let bed = p.pick("bed");
        assert!(bed.own && bed.key.contains("Bed_Wooden") && bed.size == [1.0, 2.0], "{bed:?}");
        assert!(p.pick("bed_double").key.contains("Bed_Double"));
        // Стул — «Fancy_Chair», а не встроенный; кофейный столик — не стол.
        assert_eq!(p.pick("chair").key, assets[6].key);
        assert_eq!(p.pick("table"), Pick { key: "builtin:table".into(), size: [2.0, 1.0], own: false, visible: None, turn: 0.0 });
        assert_eq!(p.pick("grass_green").key, assets[7].key);
        assert_eq!(p.pick("grass_dry").key, assets[8].key);
        assert_eq!(p.pick("wall_timber").key, assets[9].key);
        assert_eq!(p.pick("wood_planks").key, assets[11].key);
        // Любая крыша закрывает все слоты крыш.
        assert_eq!(p.pick("roof_thatch").key, assets[10].key);
        let picks: std::collections::HashSet<String> = (0..20).map(|_| p.pick("tree").key).collect();
        assert_eq!(picks.len(), 2);
        assert!(p.fits("tree", &assets[3].key) && p.fits("tree", "builtin:tree") && !p.fits("tree", &assets[0].key));
        // Дуб без слова «tree» первым — тоже дерево: слот знает «oak».
        assert!(p.fits("tree", &assets[4].key));
        // Повторимость по зерну.
        let seq = |s: &str| {
            p.seed(s);
            (0..6).map(|_| p.pick("tree").key).collect::<Vec<_>>()
        };
        assert_eq!(seq("а"), seq("а"));
        assert!(Palette::builtin().is_empty());
    }

    /// Что подберётся из настоящих паков FA: `cargo test --release fa_picks -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fa_picks() {
        let dir = std::path::Path::new(r"E:\D&D\FA_Objects_A_v3.51");
        let mut assets = Vec::new();
        for f in std::fs::read_dir(dir).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "dungeondraft_pack")) {
            assets.extend(library::pack_assets(&f.path()).unwrap_or_default());
        }
        let p = Palette::from_library(&assets, Box::new(|_| None));
        p.seed("проба");
        for table in [FLOORS, OBJECTS, WALLS, PORTALS, ROOFS] {
            for (slot, _, _) in table {
                let n = p.sorted.slots.get(slot).map_or(0, Vec::len);
                if n == 0 && !p.pick(slot).own {
                    println!("{slot:24}     -  ВСТРОЕННЫЙ");
                    continue;
                }
                let names: Vec<String> = (0..3).map(|_| p.pick(slot)).filter(|x| x.own).map(|x| library::label(&x.key)).collect();
                println!("{slot:24} {n:5}  {}", names.join(" | "));
            }
        }
    }

    #[test]
    fn floor_overlays_are_not_floors() {
        let assets = vec![
            asset("Wood/Wood_Ashen_Flooring_A.webp", Kind::Floor),
            asset("Wood/Wood_Ashen_Flooring_B.webp", Kind::Floor),
            asset("Wood/Wood_Ashen_Flooring_H.webp", Kind::Floor),
            asset("Grass/Grass_F.webp", Kind::Floor),
            asset("Grass/Grass_G.webp", Kind::Floor),
        ];
        let alpha = |k: &str| Some(if k.contains("_H") { 0.2 } else if k.contains("Grass_F") { 0.32 } else if k.contains("Grass") { 0.9 } else { 0.83 });
        let p = Palette::from_library(&assets, Box::new(|_| None)).with_opacity(Box::new(alpha));
        assert!((0..20).all(|_| !p.pick("wood_planks").key.contains("_H")));
        // Трава — не пол комнаты: прозрачная трава FA остаётся в деле.
        assert!((0..40).any(|_| p.pick("grass_green").key.contains("Grass_F")));
    }

    #[test]
    fn fa_quirks_are_handled() {
        let assets = vec![
            asset("Beds/Single_Bed_Purple_Blanket_E_1x2.webp", Kind::Object),
            asset("Beds/Arranged_Bed_Wood_Ashen_A1_1x2.webp", Kind::Object),
            asset("Beds/Single_Bed_Ashen_A_1x2.webp", Kind::Object),
            asset("Beds/Arranged_Bed_Wood_Ashen_A6_2x2.webp", Kind::Object),
            asset("Fireplaces/Fireplace_Rounded_Chimney_Stone_Earthy_A_2x2.webp", Kind::Object),
            asset("Fireplaces/Fireplace_Chimneyless_Stone_Slate_B1_1x2.webp", Kind::Object),
            asset("Windows/Window_Sill_Small_Stone_Slate_A1_1x1.webp", Kind::Door),
            asset("Windows/Window_Sill_Stone_Slate_A1_1x1.webp", Kind::Door),
        ];
        let p = Palette::from_library(&assets, Box::new(|_| None));
        // Одеяло — накладка, голый матрас — основа: берётся застеленная кровать.
        assert!((0..10).all(|_| p.pick("bed").key == assets[1].key));
        assert_eq!(p.pick("bed_double").key, assets[3].key);
        let fire = p.pick("fireplace");
        assert_eq!((fire.key.as_str(), fire.turn), (assets[4].key.as_str(), 90.0));
        // Малые подоконники FA стоят торчком и бывают без прозрачности.
        assert_eq!(p.pick("window_stone").key, assets[7].key);
    }

    #[test]
    fn brazier_in_a_room_is_lit() {
        let names = ["Brazier_A_1x1", "Brazier_Blue_A_Lit_1x1", "Brazier_Orange_A_Embers_1x1", "Brazier_Orange_A_Lit_1x1", "Brazier_B_Empty_1x1"];
        let all: Vec<Asset> = names.iter().map(|n| asset(&format!("Braziers/{n}.webp"), Kind::Object)).collect();
        let p = Palette::from_library(&all, Box::new(|_| None));
        assert!((0..20).all(|_| p.pick("brazier").key == all[3].key));
        // Горящей в библиотеке нет — берётся какая есть.
        let p = Palette::from_library(&all[..1], Box::new(|_| None));
        assert_eq!(p.pick("brazier").key, all[0].key);
    }

    #[test]
    fn fa_window_gets_frame_of_its_size_and_material() {
        let assets = vec![
            asset("Windows/Window_Sill_Stone_Slate_A1_1x1.webp", Kind::Door),
            asset("Windows/Window_Sill_Large_Wood_Light_A1_2x1.webp", Kind::Door),
            asset("Windows/Window_Frames/Window_Frame_Wood_Light_A_1x1.webp", Kind::Door),
            asset("Windows/Window_Frames/Window_Frame_Stone_Slate_A_1x1.webp", Kind::Door),
            asset("Windows/Window_Frames/Window_Frame_Large_Wood_Light_A_2x1.webp", Kind::Door),
        ];
        let p = Palette::from_library(&assets, Box::new(|_| None));
        assert_eq!(p.window_frame(&assets[0].key).as_deref(), Some(assets[3].key.as_str()));
        assert_eq!(p.window_frame(&assets[1].key).as_deref(), Some(assets[4].key.as_str()));
        // Рама — не окно, и встроенному окну своя рама не нужна.
        assert!(!p.fits("window_wood", &assets[2].key));
        assert_eq!(p.window_frame("builtin:window_wood"), None);
    }

    #[test]
    fn forest_seasons_pick_fa_colors() {
        let assets = vec![
            asset("Trees/Tree_Tops/Tree_Green_A1_6x6.webp", Kind::Object),
            asset("Trees/Tree_Tops/Tree_Red_A1_6x6.webp", Kind::Object),
            asset("Trees/Tree_Tops/Tree_Multicolor3_A1_6x6.webp", Kind::Object),
            asset("Trees/Pine_Trees/Pine_Blue_A1_4x4.webp", Kind::Object),
            asset("Trees/Bare_Trees/Bare_Tree_Dark_A1_8x9.webp", Kind::Object),
            asset("Trees/Bare_Trees_Shadows/Bare_Tree_Shadow_Dark_A1_8x9.webp", Kind::Object),
        ];
        let p = Palette::from_library(&assets, Box::new(|_| None));
        assert_eq!(p.keys("tree_summer"), vec![assets[0].key.clone()]);
        assert_eq!(p.keys("tree_autumn"), vec![assets[1].key.clone()]);
        assert_eq!(p.keys("tree_bare"), vec![assets[4].key.clone()]);
        assert!(p.keys("tree_magic").contains(&assets[2].key) && p.keys("tree_winter") == vec![assets[3].key.clone()]);
        // Весной своих нет — летние; встроенного осеннего нет — встроенное дерево.
        assert_eq!(p.pick("tree_spring").key, assets[0].key);
        assert_eq!(Palette::builtin_pick("tree_autumn").key, "builtin:tree");
        assert_eq!(Palette::builtin_pick("tree_bare").key, "builtin:tree");
    }

    /// Большой земле — сплошной близнец текстуры: у того, что в `terrain`, в альфе высота.
    #[test]
    fn wide_ground_takes_the_solid_twin() {
        let height = asset("textures/terrain/Snow_C1_01.webp", Kind::Floor);
        let solid = asset("textures/patterns/normal/Snow_C1_01.webp", Kind::Floor);
        let other = asset("textures/patterns/normal/Snow_C1_01_B.webp", Kind::Floor);
        let ground = |assets: &[Asset]| Palette::from_library(assets, Box::new(|_| None)).ground_toned("ruin_snow", "");
        assert_eq!(ground(&[height.clone(), solid.clone()]), solid.key);
        assert_eq!(ground(&[solid.clone(), height.clone()]), solid.key);
        // Близнеца нет — то, что есть: похожая по имени чужая сюда не годится.
        assert_eq!(ground(std::slice::from_ref(&height)), height.key);
        assert!([&height.key, &other.key].contains(&&ground(&[height.clone(), other.clone()])));
        assert_eq!(Palette::builtin().ground_toned("ruin_snow", ""), Palette::builtin_pick("ruin_snow").key);
    }

    #[test]
    fn stumps_for_canopies_come_from_the_library() {
        let assets = vec![asset("Trees/Stumps/Stump_Ashen_A1_4x4.webp", Kind::Object), asset("Logs/Fir_Log_Dark_Stump_A2_3x2.webp", Kind::Object)];
        let p = Palette::from_library(&assets, Box::new(|_| None));
        // Бревно с пнём сбоку — не пень сверху.
        assert_eq!(p.keys("stump"), vec![assets[0].key.clone()]);
        assert!(Palette::builtin().keys("stump").is_empty());
    }

    #[test]
    fn size_comes_from_the_picture_when_the_name_is_silent() {
        let assets = vec![asset("Furniture/Chair.webp", Kind::Object)];
        let p = Palette::from_library(&assets, Box::new(|_| Some([512, 256])));
        assert_eq!(p.pick("chair").size, [2.0, 1.0]);
    }
}

/// Замер для проверок: картинка во столько клеток, сколько в имени (как у FA).
#[cfg(test)]
pub fn fake_measure(key: &str) -> Option<[u32; 2]> {
    let stem = key.rsplit_once('.').map_or(key, |(s, _)| s);
    Some(library::size_from_name(stem).map_or([256, 256], |s| [(s[0] * 256.0) as u32, (s[1] * 256.0) as u32]))
}
