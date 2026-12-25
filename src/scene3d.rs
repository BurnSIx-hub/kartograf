//! 3D-сцена из 2D-карты. Карта остаётся одна и рисуется сверху; здесь у её частей появляется
//! высота: пол этажа — плита с картинкой «пол без стен», стены — выдавленные ломаные толщиной
//! из вида стены, над дверью и окном — перемычка, под окном — стена до подоконника, в проёме окна
//! — рама из модели Blender ([`crate::windows3d`]) и стекло, створка двери — отдельный узел на
//! петле. Эту сцену пишет выгрузка в `.glb` для 3D Canvas (`glb`),
//! её же рисует тестовая зона — окно 3D в Картографе (`render3d`).
//!
//! Земля этажа ([`Ground`]) — рельеф и твёрдые тела на полу: помосты, ступени, пандусы, марши
//! лестниц между этажами. Пол ложится на рельеф, стены встают на него; верх тел — та же
//! картинка пола, на ней помост и ступени уже нарисованы сверху. Крыши ([`Roof3`]) — скаты с
//! картинкой крыши из 2D, наложенной сверху.
//!
//! Единицы — клетки: x — вправо, z — вниз по карте (на юг), y — вверх; клетка — 5 футов.
//! Так же лежит сцена 3D Canvas (x и z — точки холста / 1000), поэтому модель не зеркалится.

use crate::map::{PortalKind, Segment};

/// Клеток в футе: клетка — 5 футов.
pub const FOOT: f32 = 0.2;
/// Высота этажа: уровни Foundry в выгрузке идут через 10 футов.
pub const STOREY: f32 = 10.0 * FOOT;
/// Ниже этого пол верхнего этажа не проседает: под ним потолок и пол нижнего.
pub(crate) const SAG: f32 = 1.0 * FOOT - STOREY;
/// Верх дверного и оконного проёма.
pub const DOOR: f32 = 7.0 * FOOT;
/// Подоконник.
pub const SILL: f32 = 3.0 * FOOT;
/// Низкая стена: парапет, зубцы.
pub const LOW: f32 = 3.0 * FOOT;
/// Толщина створки двери.
const LEAF: f32 = 0.08;
/// Толщина стекла.
const GLASS: f32 = 0.03;
/// Проём шире — не дверной проём под перемычкой, а разрыв стены (арка во двор, пролом).
const LINTEL_MAX: f32 = 2.5;
/// Боковая сторона стены: полоса-текстура повторяется по высоте не чаще, чем через столько
/// клеток (полоса высотой в толщину стены слишком мелкая для стороны высотой в этаж).
const SIDE_PERIOD: f32 = 0.5;
/// Створка открывается на четверть оборота.
const SWING: f32 = std::f32::consts::FRAC_PI_2;
/// Как висит створка: зазор у свободного края и отражена ли она по толщине.
///
/// У одиночной зазор — до косяка. Створки двойной сходятся посередине: край чуть за серединой, у
/// модели свой край в 3–4 мм — шов в несколько миллиметров, и, открываясь в одну сторону, они
/// друг друга не задевают. Вторая створка смотрит навстречу первой (повёрнута на 180°), и её лицо
/// оказалось бы с другой стороны стены — она отражена по толщине: у двери одна лицевая сторона.
#[derive(Clone, Copy)]
struct Hang {
    free: f32,
    mirror: bool,
}

const SINGLE: Hang = Hang { free: 0.02, mirror: false };
const LEFT: Hang = Hang { free: -0.002, mirror: false };
const RIGHT: Hang = Hang { free: -0.002, mirror: true };
/// Выше этого фишка не шагает сама (как в 3D Canvas: треть клетки): стенка помоста, обрыв.
pub const STEP: f32 = 1.0 / 3.0;
/// Стена на рельефе дробится на куски не длиннее этого: низ идёт по земле.
const RELIEF_PIECE: f32 = 1.0;
/// Высота порога двери над ямой.
const THRESHOLD: f32 = 0.02;

/// Дерево створок, пока у дверей нет своих моделей.
const WOOD: [u8; 3] = [104, 74, 48];
/// Прутья решёток.
const IRON: [u8; 3] = [92, 94, 100];
/// Стекло окна.
const GLASS_TINT: [u8; 3] = [170, 200, 220];
/// Щипцы и торцы крыш.
const GABLE: [u8; 3] = [112, 92, 72];

/// Чем служит узел: по этому выгрузка ставит метки 3D Canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Floor,
    Wall,
    /// Окно — стекло и рама: сквозь видно, не пройти.
    Glass,
    Door,
    Roof,
}

/// Картинка: ключ, по которому её найдёт выгрузка (ассет или пол этажа), размер и есть ли
/// прозрачность.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub key: String,
    pub size: [u32; 2],
    pub alpha: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// Номер в `Scene3d::pictures`.
    Picture(usize),
    Color([u8; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    Opaque,
    /// Вырез по альфе: дыры пола верхнего этажа.
    Mask,
    /// Полупрозрачное: стекло.
    Blend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub look: Look,
    pub alpha: Alpha,
    pub two_sided: bool,
    /// Узор повторяется плиткой (стены); иначе картинка кладётся один раз (пол этажа).
    pub repeat: bool,
    pub opacity: f32,
    /// Карты к картинке цвета (модели Blender): нормали и ORM — затенение, шероховатость, металл
    /// в каналах R, G, B, как в glTF. Нет — матовое, без мелкого объёма.
    pub maps: Option<Maps>,
}

/// Номера картинок карт в `Scene3d::pictures` (у окна 3D — его картинок).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Maps {
    pub normal: usize,
    pub orm: usize,
}

/// Порядок полей — как в буфере вершин окна 3D (`render3d`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub p: [f32; 3],
    pub n: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub v: Vec<Vertex>,
    pub idx: Vec<u32>,
}

/// Створка двери: `id` — дверь Foundry, к которой она привязана; `swing` — на сколько
/// поворачивается, открываясь (радианы, знак — в какую сторону).
#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    pub id: String,
    pub swing: f32,
}

pub struct Node {
    pub name: String,
    pub part: Part,
    pub storey: usize,
    /// Начало узла; у створки — петля.
    pub at: [f32; 3],
    /// Поворот вокруг вертикали, радианы, как в glTF: ось x узла уходит в (cos, 0, −sin).
    pub yaw: f32,
    /// Куски по материалам: номер в `Scene3d::materials` и сетка.
    pub prims: Vec<(usize, Mesh)>,
    pub door: Option<Door>,
}

#[derive(Default)]
pub struct Scene3d {
    pub nodes: Vec<Node>,
    pub materials: Vec<Material>,
    pub pictures: Vec<Picture>,
}

/// Вид стен этажа: толщина в клетках и текстура-полоса (как в 2D: лежит вдоль стены,
/// высотой в толщину) или цвет.
#[derive(Clone, Debug, PartialEq)]
pub struct WallLook {
    pub width: f32,
    pub strip: Option<Picture>,
    /// Бок стены: середина полосы без кромок. Сама полоса — вид сверху, с узором или
    /// бордюром по краям, и повторённая по высоте она ложилась бы на бок слоёным пирогом.
    pub side: Option<Picture>,
    pub color: [u8; 3],
}

/// Проём, который выгрузка отдаёт Foundry: дверь, двойная, окно или тайный ход. `id` — стена
/// Foundry с этой дверью.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub seg: Segment,
    pub kind: PortalKind,
    pub id: String,
    /// Рисунок двери на карте: по нему вид створки в 3D ([`crate::doors3d::look_of`]).
    pub art: Option<String>,
    /// Стоит в решётке, а не в камне: над ней прутья.
    pub caged: bool,
    /// Сама створка из прутьев.
    pub bars: bool,
}

/// Верх тела: ровный или плоскостью под уклон (пандус).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Top {
    Flat(f32),
    /// Высота `h` в точке `at` и подъём по осям карты: клеток высоты на клетку пути.
    Slope { at: [f32; 2], h: f32, rise: [f32; 2] },
}

impl Top {
    pub fn at(&self, p: [f32; 2]) -> f32 {
        match *self {
            Top::Flat(h) => h,
            Top::Slope { at, h, rise } => h + (p[0] - at[0]) * rise[0] + (p[1] - at[1]) * rise[1],
        }
    }

    /// Подъём по осям карты (у ровного — ноль).
    fn rise(&self) -> [f32; 2] {
        match *self {
            Top::Flat(_) => [0.0, 0.0],
            Top::Slope { rise, .. } => rise,
        }
    }
}

/// Своя картинка верха тела: `origin` — где у неё левый верхний угол, `u` и `v` — её ширина и
/// высота на карте (векторы, клетки). Марш лестницы между этажами несёт рисунок своего предмета.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub picture: Picture,
    pub origin: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
}

impl Skin {
    fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        let d = [p[0] - self.origin[0], p[1] - self.origin[1]];
        let along = |a: [f32; 2]| (d[0] * a[0] + d[1] * a[1]) / (a[0] * a[0] + a[1] * a[1]).max(1e-9);
        [along(self.u), along(self.v)]
    }
}

/// Твёрдое тело на полу этажа: помост, ступень, пандус, ступень марша. Бока — отвесно от
/// `base` до верха; верх — картинка пола этажа (помост и ступени на ней уже нарисованы сверху)
/// или своя (`skin`). Бока — цветом `side` или картинкой `face`: по ширине — повтор через
/// [`PANEL`] клетки пути вдоль края, по высоте — от верха до низа один раз.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub poly: Vec<[f32; 2]>,
    pub base: f32,
    pub top: Top,
    pub side: [u8; 3],
    pub skin: Option<Skin>,
    pub face: Option<Picture>,
}

/// Шаг панелей на боку помоста, клетки пути вдоль края: те же швы, что на 2D-карте.
pub const PANEL: f32 = 0.62;

/// Ключ картинки бока помоста цвета `c` ([`panel_side`]).
pub fn panel_key(c: [u8; 3]) -> String {
    format!("panel_side#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Бок помоста — как его стенка на 2D-карте: от светлого верха к низу темнее, светлая кромка
/// сверху, тёмная линия у пола, шов панели у левого края. Одна панель ([`PANEL`] клетки).
pub fn panel_side(c: [u8; 3]) -> image::RgbaImage {
    let (w, h) = (64u32, 128u32);
    let tone = |k: f32| c.map(|v| (v as f32 * k).round().clamp(0.0, 255.0) as u8);
    image::RgbaImage::from_fn(w, h, |x, y| {
        let f = y as f32 / (h - 1) as f32;
        let rgb = if y < 3 {
            [236, 240, 244]
        } else if y >= h - 4 {
            [24, 28, 34]
        } else if x < 2 {
            tone(0.42)
        } else {
            tone(1.0 - 0.55 * f)
        };
        image::Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

/// Высоты земли по сетке: `w × h` точек через `step` клеток, первая — в левом верхнем углу карты.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub w: usize,
    pub h: usize,
    pub step: f32,
    pub data: Vec<f32>,
}

impl Field {
    fn get(&self, i: isize, j: isize) -> f32 {
        let i = i.clamp(0, self.w as isize - 1) as usize;
        let j = j.clamp(0, self.h as isize - 1) as usize;
        self.data[j * self.w + i]
    }

    /// Высота в точке карты; между точками сетки — по прямой.
    pub fn at(&self, p: [f32; 2]) -> f32 {
        let (x, y) = (p[0] / self.step, p[1] / self.step);
        let (i, j) = (x.floor(), y.floor());
        let (tx, ty) = (x - i, y - j);
        let (i, j) = (i as isize, j as isize);
        let top = self.get(i, j) * (1.0 - tx) + self.get(i + 1, j) * tx;
        let low = self.get(i, j + 1) * (1.0 - tx) + self.get(i + 1, j + 1) * tx;
        top * (1.0 - ty) + low * ty
    }
}

/// Земля этажа над его полом: рельеф и тела на нём. `cliff` — картинка круч рельефа (середина
/// полосы кромки обрыва, как у боков стен); нет — кручи в картинке пола.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    pub relief: Option<Field>,
    pub blocks: Vec<Block>,
    pub cliff: Option<Picture>,
    /// Как стены стоят над ямами; ям нет — стены стоят на `relief`.
    pub stand: Option<Stand>,
}

/// Стена не ныряет в яму: верх, двери и окна держатся земли вокруг (`base`), а низ уходит вниз
/// на `sole` — до дна мелкой ямы, но не глубже фундамента ([`crate::dents::FOOTING`]). Под
/// стеной над глубокой — пустота.
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub base: Field,
    pub sole: Field,
}

impl Ground {
    fn relief_at(&self, p: [f32; 2]) -> f32 {
        self.relief.as_ref().map_or(0.0, |f| f.at(p))
    }

    /// Земля, на которой стоит стена.
    fn wall_base(&self, p: [f32; 2]) -> f32 {
        self.stand.as_ref().map_or_else(|| self.relief_at(p), |s| s.base.at(p))
    }

    /// На сколько стена уходит вниз от [`Self::wall_base`] и пусто ли под ней.
    fn wall_sole(&self, p: [f32; 2]) -> (f32, bool) {
        self.stand.as_ref().map_or((0.0, false), |s| {
            let sole = s.sole.at(p);
            (sole, s.base.at(p) - sole > self.relief_at(p) + 0.02)
        })
    }

    /// Высота земли в точке: верх всего, что там стоит.
    pub fn at(&self, p: [f32; 2]) -> f32 {
        self.blocks.iter().filter(|b| crate::platform::contains(&b.poly, p)).fold(self.relief_at(p), |h, b| h.max(b.top.at(p)))
    }

    /// Куда встанет нога, шагнув в `p` со ступни на высоте `feet`: на самый высокий верх не
    /// выше шага ([`STEP`]); `None` — там тело или земля выше шага (стенка помоста, обрыв).
    pub fn step(&self, p: [f32; 2], feet: f32) -> Option<f32> {
        let reach = feet + STEP + 1e-3;
        let mut h = self.relief_at(p);
        if h > reach {
            return None;
        }
        for b in self.blocks.iter().filter(|b| crate::platform::contains(&b.poly, p)) {
            let t = b.top.at(p);
            if t > reach {
                return None;
            }
            h = h.max(t);
        }
        Some(h)
    }
}

/// Где у этажа есть пол, а где дыра (видно этаж ниже): по точке на `1 / per` клетки.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub w: usize,
    pub h: usize,
    pub per: f32,
    pub data: Vec<bool>,
}

impl Cover {
    /// По прозрачности картинки пола во всю карту `cells`: пол — где она непрозрачна.
    pub fn from_alpha(img: &image::RgbaImage, cells: [f32; 2], per: f32) -> Self {
        let (w, h) = ((cells[0] * per).ceil().max(1.0) as usize, (cells[1] * per).ceil().max(1.0) as usize);
        let (kx, ky) = (img.width() as f32 / (cells[0] * per).max(1e-6), img.height() as f32 / (cells[1] * per).max(1e-6));
        let data = (0..w * h)
            .map(|k| {
                let (i, j) = (k % w, k / w);
                let x = (((i as f32 + 0.5) * kx) as u32).min(img.width().saturating_sub(1));
                let y = (((j as f32 + 0.5) * ky) as u32).min(img.height().saturating_sub(1));
                img.get_pixel(x, y)[3] >= 128
            })
            .collect();
        Self { w, h, per, data }
    }

    /// По полу самой карты, без её картинки: где закрашены местность или пол комнат. Только рядом с
    /// местами `near` (точка и радиус, клетки), дальше — пусто: рисунок спрашивает о поле у лестниц
    /// на каждую правку, а вся большая карта — это десять миллисекунд.
    pub fn of_map(m: &crate::map::Map, near: &[([f32; 2], f32)]) -> Self {
        const PER: f32 = 4.0;
        let (w, h) = (m.width as usize * PER as usize, m.height as usize * PER as usize);
        let mut data = vec![false; w * h];
        let span = |c: f32, r: f32, n: usize| (((c - r) * PER).floor().max(0.0) as usize).min(n)..(((c + r) * PER).ceil().max(0.0) as usize).min(n);
        for &(at, r) in near {
            for j in span(at[1], r, h) {
                for i in span(at[0], r, w) {
                    data[j * w + i] = crate::map::floor_at(m, [(i as f32 + 0.5) / PER, (j as f32 + 0.5) / PER]) >= 128;
                }
            }
        }
        Self { w, h, per: PER, data }
    }

    /// Пол во всю карту `cells` (этаж без дыр).
    pub fn full(cells: [f32; 2], per: f32) -> Self {
        let (w, h) = ((cells[0] * per).ceil().max(1.0) as usize, (cells[1] * per).ceil().max(1.0) as usize);
        Self { w, h, per, data: vec![true; w * h] }
    }

    /// Пол, раздутый на точку: край дыры в картинке — вырез по прозрачности, щели у него нет.
    fn swollen(&self) -> Vec<bool> {
        let (w, h) = (self.w, self.h);
        let at = |i: isize, j: isize| i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h && self.data[j as usize * w + i as usize];
        (0..w * h)
            .map(|k| {
                let (i, j) = ((k % w) as isize, (k / w) as isize);
                at(i, j) || at(i - 1, j) || at(i + 1, j) || at(i, j - 1) || at(i, j + 1)
            })
            .collect()
    }

    /// Есть ли пол в точке карты (за краем — нет).
    pub fn has(&self, p: [f32; 2]) -> bool {
        let (i, j) = ((p[0] * self.per).floor(), (p[1] * self.per).floor());
        if i < 0.0 || j < 0.0 || i as usize >= self.w || j as usize >= self.h {
            return false;
        }
        self.data[j as usize * self.w + i as usize]
    }
}

/// Крыша: скаты и щипцы в клетках сцены, высота — над полом этажа. Картинка крыши из 2D
/// ложится на скаты сверху по рамке `frame` (левый верхний угол, ширина, высота — клетки):
/// uv у скатов уже по ней. `outline` — её контур на карте (кольца): под ним фишка — крыша
/// прячется, как тайл крыши в Foundry.
#[derive(Clone, Debug)]
pub struct Roof3 {
    pub picture: Picture,
    pub frame: [f32; 4],
    pub cover: Mesh,
    pub gables: Mesh,
    pub outline: Vec<Vec<[f32; 2]>>,
}

/// Точка внутри колец (внешний контур и дворы: внутри — в нечётном числе колец).
pub fn inside(rings: &[Vec<[f32; 2]>], p: [f32; 2]) -> bool {
    rings.iter().filter(|r| r.len() >= 3 && crate::platform::contains(r, p)).count() % 2 == 1
}

/// Этаж для построения.
pub struct Storey {
    /// Картинка «пол без стен» во всю карту; на верхних этажах — с дырами.
    pub floor: Option<Picture>,
    /// Сплошные стены — ломаные в клетках, проёмы уже вырезаны (`export::Layout::walls`).
    pub walls: Vec<Vec<[f32; 2]>>,
    /// Низкие стены.
    pub low: Vec<Vec<[f32; 2]>>,
    /// Решётки: прутья во всю высоту и две поперечины.
    pub bars: Vec<Vec<[f32; 2]>>,
    /// Двери, окна, тайные ходы.
    pub openings: Vec<Opening>,
    /// Пустые проёмы (`PortalKind::Opening`): над узким — перемычка.
    pub gaps: Vec<Segment>,
    pub look: WallLook,
    /// Рельеф и тела на полу.
    pub ground: Ground,
    /// Крыши этажа. Выгрузка кладёт их не в общую модель, а каждую в свой тайл крыши.
    pub roofs: Vec<Roof3>,
    /// Где у этажа пол (выше первого): плита пола — только там, дыры в ней настоящие.
    pub cover: Option<Cover>,
    /// Где над этажом крыши ([`Cap`]): стены под ними — с ровным верхом на высоте свеса.
    pub caps: Vec<Cap>,
}

/// Крыша над стенами этажа: её контур сверху (клетки) и высота свеса над полом этажа
/// ([`eave_over`]). Стена под ней кончается ровно на этой высоте, а не по земле: на рельефе
/// иначе стена со стороны подъёма проходила бы сквозь скат, а с другой не доставала бы до него.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cap {
    pub poly: Vec<[f32; 2]>,
    pub eave: f32,
}

impl Cap {
    /// Точка под крышей (с запасом на толщину стены по её краю).
    fn covers(&self, p: [f32; 2]) -> bool {
        crate::platform::contains(&self.poly, p) || self.poly.iter().zip(self.poly.iter().cycle().skip(1)).any(|(&a, &b)| seg_dist(p, a, b) < CAP_EDGE)
    }
}

/// Стена у самого края крыши (без свеса) — тоже под ней.
const CAP_EDGE: f32 = 0.2;

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) };
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

/// Высота свеса крыши с контуром `poly` над полом этажа: верх стен ([`STOREY`]) над самой высокой
/// точкой рельефа под ней — ни одна стена под крышей не выйдет сквозь скат. Стена над ямой стоит
/// выше её дна — считается и она.
pub fn eave_over(ground: &Ground, poly: &[[f32; 2]]) -> f32 {
    let Some(f) = ground.relief.as_ref().filter(|_| !poly.is_empty()) else { return STOREY };
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in poly {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let at = |p: [f32; 2]| f.at(p).max(ground.wall_base(p));
    let mut top = poly.iter().map(|&p| at(p)).fold(f32::MIN, f32::max);
    let step = 0.25;
    let (nx, ny) = (((hi[0] - lo[0]) / step).ceil() as usize, ((hi[1] - lo[1]) / step).ceil() as usize);
    for j in 0..=ny.min(4000) {
        for i in 0..=nx.min(4000) {
            let p = [(lo[0] + i as f32 * step).min(hi[0]), (lo[1] + j as f32 * step).min(hi[1])];
            if crate::platform::contains(poly, p) {
                top = top.max(at(p));
            }
        }
    }
    STOREY + top
}

impl Scene3d {
    fn picture(&mut self, p: &Picture) -> usize {
        if let Some(i) = self.pictures.iter().position(|q| q.key == p.key) {
            return i;
        }
        self.pictures.push(p.clone());
        self.pictures.len() - 1
    }

    fn material(&mut self, m: Material) -> usize {
        if let Some(i) = self.materials.iter().position(|q| *q == m) {
            return i;
        }
        self.materials.push(m);
        self.materials.len() - 1
    }

    /// Рамка всей сцены в клетках: `[min, max]` по x, y, z (с поворотом и сдвигом узлов).
    pub fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for n in &self.nodes {
            let (s, c) = n.yaw.sin_cos();
            for (_, m) in &n.prims {
                for v in &m.v {
                    let p = [n.at[0] + c * v.p[0] + s * v.p[2], n.at[1] + v.p[1], n.at[2] - s * v.p[0] + c * v.p[2]];
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
            }
        }
        (lo[0] <= hi[0]).then_some([lo, hi])
    }
}

/// Как ложится текстура на стену: длина повтора вдоль на верхе и на сторонах, по высоте — на
/// сторонах (в клетках); `from` — с какой длины повтора начинается стена.
#[derive(Clone, Copy)]
struct Tiling {
    top: f32,
    side_u: f32,
    side_v: f32,
    from: f32,
}

impl Tiling {
    fn of(look: &WallLook) -> Self {
        let width = look.width.max(0.01);
        let aspect = |p: &Option<Picture>| p.as_ref().map(|p| p.size[0] as f32 / p.size[1].max(1) as f32);
        let top = aspect(&look.strip).unwrap_or(1.0);
        let side = aspect(&look.side).unwrap_or(top);
        let side_v = width.max(SIDE_PERIOD);
        Self { top: width * top, side_u: side_v * side, side_v, from: 0.0 }
    }
}

/// Стена кусками: верх (вид сверху, как на 2D-карте) и бока с торцами — у них разные картинки.
#[derive(Default)]
struct Shell {
    top: Mesh,
    side: Mesh,
}

impl Shell {
    /// Всё одной сеткой — для створки и стекла, у них один материал.
    fn into_one(mut self) -> Mesh {
        let base = self.top.v.len() as u32;
        self.top.v.extend(self.side.v);
        self.top.idx.extend(self.side.idx.into_iter().map(|i| i + base));
        self.top
    }
}

/// Построить 3D-сцену карты `size` (клетки) по этажам снизу вверх.
pub fn build(size: [f32; 2], storeys: &[Storey]) -> Scene3d {
    let mut s = Scene3d::default();
    for (k, st) in storeys.iter().enumerate() {
        let y0 = k as f32 * STOREY;
        let y1 = y0 + STOREY;

        // Пол — плита во всю карту с картинкой этажа (дыры верхнего этажа — вырезом по альфе).
        let floor_mat = match &st.floor {
            Some(p) => {
                let look = Look::Picture(s.picture(p));
                s.material(Material { look, alpha: if p.alpha { Alpha::Mask } else { Alpha::Opaque }, two_sided: true, repeat: false, opacity: 1.0, maps: None })
            }
            None => s.material(Material { look: Look::Color([96, 90, 84]), alpha: Alpha::Opaque, two_sided: true, repeat: false, opacity: 1.0, maps: None }),
        };
        // На рельефе пол — сетка высот (кручи — своей картинкой), выше первого этажа — плита
        // там, где пол есть, иначе плита во всю карту.
        let mut prims = Vec::new();
        let relief = st.ground.relief.as_ref();
        match (relief, st.cover.as_ref().filter(|_| k > 0)) {
            (Some(f), cover) => {
                let cliff = st.ground.cliff.as_ref().map(|p| {
                    let pic = s.picture(p);
                    let mat = s.material(Material { look: Look::Picture(pic), alpha: Alpha::Opaque, two_sided: true, repeat: true, opacity: 1.0, maps: None });
                    (mat, p.size[0] as f32 / p.size[1].max(1) as f32)
                });
                let (gentle, steep) = field_mesh(f, size, y0, cliff.map(|c| c.1), cover);
                prims.push((floor_mat, gentle));
                if !steep.idx.is_empty() {
                    prims.push((cliff.map_or(floor_mat, |c| c.0), steep));
                }
            }
            (None, Some(c)) => prims.push((floor_mat, holed_mesh(c, size, y0))),
            (None, None) => {
                let mut m = Mesh::default();
                let (w, h) = (size[0], size[1]);
                quad(&mut m, [[0.0, y0, 0.0], [w, y0, 0.0], [w, y0, h], [0.0, y0, h]], [0.0, 1.0, 0.0], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
                prims.push((floor_mat, m));
            }
        }
        s.nodes.push(Node { name: format!("floor_{}", k + 1), part: Part::Floor, storey: k, at: [0.0; 3], yaw: 0.0, prims, door: None });
        blocks_node(&mut s, k, &st.ground.blocks, size, y0, floor_mat);
        // Низ стен и створок — по земле: на рельефе стена стоит на склоне, над ямой — висит.
        let base = |p: [f32; 2]| st.ground.wall_base(p);
        let sole = |p: [f32; 2]| st.ground.wall_sole(p);
        let piece = if st.ground.stand.is_some() { RELIEF_PIECE / 2.0 } else { RELIEF_PIECE };
        let fine = |line: &[[f32; 2]]| if relief.is_some() { subdivide(line, piece) } else { line.to_vec() };

        // Стены, перемычки и подоконники — одна сетка этажа.
        let look = &st.look;
        let tiling = Tiling::of(look);
        let half = look.width.max(0.02) / 2.0;
        let wall_mat = match &look.strip {
            Some(p) => {
                let pic = s.picture(p);
                s.material(Material { look: Look::Picture(pic), alpha: if p.alpha { Alpha::Mask } else { Alpha::Opaque }, two_sided: false, repeat: true, opacity: 1.0, maps: None })
            }
            None => s.material(Material { look: Look::Color(look.color), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None }),
        };
        let side_mat = match &look.side {
            Some(p) => {
                let pic = s.picture(p);
                s.material(Material { look: Look::Picture(pic), alpha: if p.alpha { Alpha::Mask } else { Alpha::Opaque }, two_sided: false, repeat: true, opacity: 1.0, maps: None })
            }
            None => wall_mat,
        };
        // Верх стен под крышей — ровно на её свесе (над полом этажа), прочих — по земле.
        let cap = |p: [f32; 2]| st.caps.iter().filter(|c| c.covers(p)).map(|c| y0 + c.eave).reduce(f32::max);
        let top = WallTop { cap: &cap, ..y1.into() };
        let rooted = |top| WallTop { sole: &sole, ..top };
        let mut walls = Shell::default();
        let secrets: Vec<Segment> = st.openings.iter().filter(|o| o.kind == PortalKind::Secret).map(|o| o.seg).collect();
        let (lines, starts) = through_secrets(&st.walls, &secrets);
        for (line, from) in &lines {
            extrude(&mut walls, &fine(line), half, y0, rooted(top), Tiling { from: *from, ..tiling }, &base);
        }
        let mut starts = starts.into_iter();
        for line in &st.low {
            extrude(&mut walls, &fine(line), half, y0, rooted((y0 + LOW).into()), tiling, &base);
        }
        let mut irons = Shell::default();
        for s in st.bars.iter().flat_map(|l| l.windows(2)) {
            grate(&mut irons, (s[0], s[1]), y0, rooted(y1.into()), tiling, &base);
        }
        for g in &st.gaps {
            if dist(g.0, g.1) <= LINTEL_MAX {
                extrude(&mut walls, &fine(&[g.0, g.1]), half, y0 + DOOR, top, tiling, &base);
            }
        }

        let wood = s.material(Material { look: Look::Color(WOOD), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None });
        let glass = s.material(Material { look: Look::Color(GLASS_TINT), alpha: Alpha::Blend, two_sided: true, repeat: true, opacity: 0.3, maps: None });
        // Рамы окон этажа — по материалу (вид и цвет), стёкла — одной сеткой: узлов немного, а у
        // каждого один кусок (метки 3D Canvas).
        let mut frames: Vec<(usize, Mesh)> = Vec::new();
        let mut panes: Option<(usize, Mesh)> = None;
        for (i, o) in st.openings.iter().enumerate() {
            let (a, b) = o.seg;
            // Створка — на земле у петли.
            let foot = |p: [f32; 2]| y0 + base(p);
            // Над дверью — перемычка, в решётке — те же прутья.
            match o.kind {
                PortalKind::Door | PortalKind::DoubleDoor if o.caged => grate(&mut irons, (a, b), y0 + DOOR, y1.into(), tiling, &base),
                PortalKind::Door | PortalKind::DoubleDoor => extrude(&mut walls, &fine(&[a, b]), half, y0 + DOOR, top, tiling, &base),
                _ => {}
            }
            // Под дверью над ямой — порог на том же фундаменте.
            if matches!(o.kind, PortalKind::Door | PortalKind::DoubleDoor) && [a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], b].iter().any(|&p| sole(p).0 > 0.0) {
                extrude(&mut walls, &fine(&[a, b]), half, y0, rooted((y0 + THRESHOLD).into()), tiling, &base);
            }
            match o.kind {
                PortalKind::Door => {
                    let look = if o.bars { Leaf::Bars } else { Leaf::Art(crate::doors3d::look_of(o.art.as_deref())) };
                    let node = leaf(&mut s, format!("door_{}_{}", k + 1, i + 1), k, (a, b), SINGLE, foot(a), DOOR, (wood, look), Door { id: o.id.clone(), swing: SWING });
                    s.nodes.push(node);
                }
                PortalKind::DoubleDoor => {
                    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                    let look = if o.bars { Leaf::Bars } else { Leaf::Art(crate::doors3d::look_of(o.art.as_deref())) };
                    let node = leaf(&mut s, format!("door_{}_{}a", k + 1, i + 1), k, (a, mid), LEFT, foot(a), DOOR, (wood, look), Door { id: format!("{}_a", o.id), swing: SWING });
                    s.nodes.push(node);
                    let node = leaf(&mut s, format!("door_{}_{}b", k + 1, i + 1), k, (b, mid), RIGHT, foot(b), DOOR, (wood, look), Door { id: format!("{}_b", o.id), swing: -SWING });
                    s.nodes.push(node);
                }
                // Тайный ход снаружи неотличим от стены: створка — кусок этой же стены, её
                // толщины и высоты, и кладка на ней продолжает соседние куски.
                PortalKind::Secret => {
                    let mut m = Shell::default();
                    let tall = cap(a).map_or(STOREY, |c| (c - foot(a)).max(0.05));
                    let from = starts.next().unwrap_or(0.0);
                    let len = dist(a, b);
                    let along = |p: [f32; 2]| sole([a[0] + (b[0] - a[0]) * p[0] / len.max(1e-6), a[1] + (b[1] - a[1]) * p[0] / len.max(1e-6)]);
                    extrude(&mut m, &fine(&[[0.0, 0.0], [len, 0.0]]), half, 0.0, WallTop { sole: &along, ..tall.into() }, Tiling { from, ..tiling }, &|_| 0.0);
                    let prims = if side_mat == wall_mat { vec![(wall_mat, m.into_one())] } else { vec![(wall_mat, m.top), (side_mat, m.side)] };
                    let yaw = (a[1] - b[1]).atan2(b[0] - a[0]);
                    s.nodes.push(Node { name: format!("secret_{}_{}", k + 1, i + 1), part: Part::Door, storey: k, at: [a[0], foot(a), a[1]], yaw, prims, door: Some(Door { id: o.id.clone(), swing: SWING }) });
                }
                PortalKind::Window => {
                    extrude(&mut walls, &fine(&[a, b]), half, y0, rooted((y0 + SILL).into()), tiling, &base);
                    extrude(&mut walls, &fine(&[a, b]), half, y0 + DOOR, top, tiling, &base);
                    let look = crate::windows3d::look_of(o.art.as_deref());
                    // Малое окно — посередине проёма, по бокам — стена.
                    let (a, b) = match dist(a, b) {
                        l if look.small && l > crate::windows3d::SMALL + 0.1 => {
                            let t = (1.0 - crate::windows3d::SMALL / l) / 2.0;
                            let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                            for side in [[a, at(t)], [at(1.0 - t), b]] {
                                extrude(&mut walls, &side, half, y0 + SILL, (y0 + DOOR).into(), tiling, &base);
                            }
                            (at(t), at(1.0 - t))
                        }
                        _ => (a, b),
                    };
                    let (len, tall) = (dist(a, b), DOOR - SILL);
                    match (crate::windows3d::frame(look, len, tall, half), crate::windows3d::glass_part(len, tall)) {
                        (Some(f), Some(g)) => {
                            let at = |m: &Mesh| placed((a, b), y0 + SILL, [base(a), base(b)], m);
                            let mat = baked(&mut s, f.pictures, f.material, false);
                            match frames.iter_mut().find(|(m, _)| *m == mat) {
                                Some((_, m)) => append(m, at(&f.mesh)),
                                None => frames.push((mat, at(&f.mesh))),
                            }
                            let mat = baked(&mut s, g.pictures, g.material, true);
                            append(&mut panes.get_or_insert_with(|| (mat, Mesh::default())).1, at(&g.mesh));
                        }
                        // Без моделей — стекло плитой.
                        _ => {
                            let mut pane = Shell::default();
                            extrude(&mut pane, &[a, b], GLASS / 2.0, y0 + SILL, (y0 + DOOR).into(), tiling, &base);
                            s.nodes.push(Node { name: format!("window_{}_{}", k + 1, i + 1), part: Part::Glass, storey: k, at: [0.0; 3], yaw: 0.0, prims: vec![(glass, pane.into_one())], door: None });
                        }
                    }
                }
                PortalKind::Opening => {
                    if dist(a, b) <= LINTEL_MAX {
                        extrude(&mut walls, &fine(&[a, b]), half, y0 + DOOR, top, tiling, &base);
                    }
                }
            }
        }
        for (j, (mat, m)) in frames.into_iter().enumerate() {
            s.nodes.push(Node { name: format!("window_{}_frame{}", k + 1, j + 1), part: Part::Glass, storey: k, at: [0.0; 3], yaw: 0.0, prims: vec![(mat, m)], door: None });
        }
        if let Some((mat, m)) = panes {
            s.nodes.push(Node { name: format!("window_{}_glass", k + 1), part: Part::Glass, storey: k, at: [0.0; 3], yaw: 0.0, prims: vec![(mat, m)], door: None });
        }
        let prims = if side_mat == wall_mat { vec![(wall_mat, walls.into_one())] } else { vec![(wall_mat, walls.top), (side_mat, walls.side)] };
        let prims: Vec<(usize, Mesh)> = prims.into_iter().filter(|(_, m)| !m.idx.is_empty()).collect();
        if !prims.is_empty() {
            s.nodes.push(Node { name: format!("walls_{}", k + 1), part: Part::Wall, storey: k, at: [0.0; 3], yaw: 0.0, prims, door: None });
        }
        if !irons.side.idx.is_empty() {
            let iron = s.material(Material { look: Look::Color(IRON), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None });
            s.nodes.push(Node { name: format!("bars_{}", k + 1), part: Part::Wall, storey: k, at: [0.0; 3], yaw: 0.0, prims: vec![(iron, irons.into_one())], door: None });
        }
        for (i, r) in st.roofs.iter().enumerate() {
            let node = roof_node(&mut s, k, i, r, y0);
            s.nodes.push(node);
        }
    }
    s
}

/// Узел крыши: скаты с её картинкой (прозрачное вне крыши — вырезом), щипцы — цветом. Обе
/// стороны: из-под свеса и из комнаты видна изнанка.
fn roof_node(s: &mut Scene3d, k: usize, i: usize, r: &Roof3, y0: f32) -> Node {
    let pic = s.picture(&r.picture);
    let cover = s.material(Material { look: Look::Picture(pic), alpha: if r.picture.alpha { Alpha::Mask } else { Alpha::Opaque }, two_sided: true, repeat: false, opacity: 1.0, maps: None });
    let gable = s.material(Material { look: Look::Color(GABLE), alpha: Alpha::Opaque, two_sided: true, repeat: true, opacity: 1.0, maps: None });
    let prims = [(cover, r.cover.clone()), (gable, r.gables.clone())].into_iter().filter(|(_, m)| !m.idx.is_empty()).collect();
    Node { name: format!("roof_{}_{}", k + 1, i + 1), part: Part::Roof, storey: k, at: [0.0, y0, 0.0], yaw: 0.0, prims, door: None }
}

/// Крыша для своего тайла в выгрузке: сцена из одного узла в рамке картинки крыши (середина
/// рамки — в нуле, низ крыши — на нуле) и рамка самой крыши в клетках над полом этажа. 3D Canvas
/// растягивает модель по тайлу картинки, поэтому по углам рамки — по точке без площади: рамка
/// модели равна рамке картинки, даже где крыша её не заполняет.
pub fn roof_scene(r: &Roof3) -> Option<(Scene3d, [[f32; 3]; 2])> {
    let mut s = Scene3d::default();
    let node = roof_node(&mut s, 0, 0, r, 0.0);
    s.nodes.push(node);
    let [lo, hi] = s.bounds()?;
    let [fx, fz, fw, fh] = r.frame;
    let (cx, cz) = (fx + fw / 2.0, fz + fh / 2.0);
    let n = &mut s.nodes[0];
    for (_, m) in &mut n.prims {
        for v in &mut m.v {
            v.p = [v.p[0] - cx, v.p[1] - lo[1], v.p[2] - cz];
        }
    }
    if let Some((_, m)) = n.prims.first_mut() {
        let b = m.v.len() as u32;
        for (x, z) in [(fx, fz), (fx + fw, fz + fh)] {
            m.v.push(Vertex { p: [x - cx, 0.0, z - cz], n: [0.0, 1.0, 0.0], uv: [0.0, 0.0] });
        }
        m.idx.extend([b, b, b + 1]);
    }
    Some((s, [lo, hi]))
}

/// Круча рельефа: треугольник сетки высот круче этого (косинус наклона) — бок обрыва.
const STEEP: f32 = 0.6;
/// Треугольник рядом с кручей с таким перепадом (в клетках) — тоже круча: иначе в борту обрыва
/// оставались бы вырезы с картинкой пола.
const STEEP_EDGE: f32 = 0.15;
/// Картинка кручи повторяется по высоте через столько клеток.
const CLIFF_PERIOD: f32 = 1.0;

/// Пол на рельефе: сетка высот поля во всю карту, картинка пола — по рамке карты. С картинкой
/// круч (`cliff` — отношение её сторон) кручи отдельно: по ширине — вдоль склона, по высоте —
/// по высоте, а не растянутый сверху пол.
///
/// `cover` — где у верхнего этажа пол: дыры в нём настоящие, как в [`holed_mesh`].
fn field_mesh(f: &Field, size: [f32; 2], y0: f32, cliff: Option<f32>, cover: Option<&Cover>) -> (Mesh, Mesh) {
    let mut m = Mesh::default();
    let mut steep = Mesh::default();
    let h = |i: isize, j: isize| f.get(i, j);
    for j in 0..f.h {
        for i in 0..f.w {
            let (x, z) = ((i as f32 * f.step).min(size[0]), (j as f32 * f.step).min(size[1]));
            let (ii, jj) = (i as isize, j as isize);
            let n = norm3([-(h(ii + 1, jj) - h(ii - 1, jj)) / (2.0 * f.step), 1.0, -(h(ii, jj + 1) - h(ii, jj - 1)) / (2.0 * f.step)]);
            m.v.push(Vertex { p: [x, y0 + h(ii, jj), z], n, uv: [x / size[0].max(1e-6), z / size[1].max(1e-6)] });
        }
    }
    // Клетка сетки над дырой пропущена, а у края дыры выложена точками карты пола.
    let solid = cover.map(|c| (c, c.swollen()));
    let mut patches = Mesh::default();
    let mut whole = |i: usize, j: usize| {
        let Some((c, solid)) = &solid else { return true };
        let span = |k: usize, n: usize| ((k as f32 * f.step * c.per).floor() as usize).min(n)..(((k + 1) as f32 * f.step * c.per).ceil() as usize).min(n);
        let (across, down) = (span(i, c.w), span(j, c.h));
        let full = across.len() * down.len();
        let there: Vec<(usize, usize)> = down.flat_map(|v| across.clone().map(move |u| (u, v))).filter(|&(u, v)| solid[v * c.w + u]).collect();
        if there.len() == full {
            return true;
        }
        let inside = |v: f32, k: usize, n: f32| v.clamp(k as f32 * f.step, (k + 1) as f32 * f.step).min(n);
        for (u, v) in there {
            let [x0, x1] = [u, u + 1].map(|u| inside(u as f32 / c.per, i, size[0]));
            let [z0, z1] = [v, v + 1].map(|v| inside(v as f32 / c.per, j, size[1]));
            if x1 - x0 < 1e-4 || z1 - z0 < 1e-4 {
                continue;
            }
            let p = |x: f32, z: f32| [x, y0 + f.at([x, z]), z];
            let uv = |x: f32, z: f32| [x / size[0].max(1e-6), z / size[1].max(1e-6)];
            quad(&mut patches, [p(x0, z0), p(x1, z0), p(x1, z1), p(x0, z1)], [0.0, 1.0, 0.0], [uv(x0, z0), uv(x1, z0), uv(x1, z1), uv(x0, z1)]);
        }
        false
    };
    // Треугольники сетки и нормаль каждого.
    let mut tris: Vec<([u32; 3], [f32; 3])> = Vec::with_capacity(f.w * f.h * 2);
    for j in 0..f.h.saturating_sub(1) {
        for i in 0..f.w.saturating_sub(1) {
            if !whole(i, j) {
                continue;
            }
            let a = (j * f.w + i) as u32;
            let (b, c, d) = (a + 1, a + 1 + f.w as u32, a + f.w as u32);
            // Лицом вверх: x — вправо, z — на юг. Клетка режется по той диагонали, где высоты ближе:
            // по одной и той же край ямы на двух бортах из четырёх шёл бы пилой.
            let y = |k: u32| m.v[k as usize].p[1];
            let halves = if (y(a) - y(c)).abs() <= (y(b) - y(d)).abs() { [[a, d, c], [a, c, b]] } else { [[a, d, b], [d, c, b]] };
            for t in halves {
                let p = t.map(|i| m.v[i as usize].p);
                let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
                let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
                let n = norm3([e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]]);
                tris.push((t, if n[1] < 0.0 { n.map(|v| -v) } else { n }));
            }
        }
    }
    let edges = |t: &[u32; 3]| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].map(|(a, b)| (a.min(b), a.max(b)));
    let rim: std::collections::HashSet<(u32, u32)> = match cliff {
        Some(_) => tris.iter().filter(|(_, n)| n[1] < STEEP).flat_map(|(t, _)| edges(t)).collect(),
        None => Default::default(),
    };
    for (t, n) in tris {
        let p = t.map(|i| m.v[i as usize].p);
        let drop = p.iter().fold(f32::MIN, |h, q| h.max(q[1])) - p.iter().fold(f32::MAX, |l, q| l.min(q[1]));
        match cliff.filter(|_| n[1] < STEEP || drop > STEEP_EDGE && edges(&t).iter().any(|e| rim.contains(e))) {
            // Круча: по ширине — по той оси карты, вдоль которой склон тянется.
            Some(aspect) => {
                let along = |q: [f32; 3]| if n[0].abs() > n[2].abs() { q[2] } else { q[0] };
                let uv = p.map(|q| [along(q) / (CLIFF_PERIOD * aspect), -(q[1] - y0) / CLIFF_PERIOD]);
                tri(&mut steep, p, n, uv);
            }
            None => m.idx.extend(t),
        }
    }
    let base = m.v.len() as u32;
    m.v.extend(patches.v);
    m.idx.extend(patches.idx.into_iter().map(|i| i + base));
    (m, steep)
}

/// Пол верхнего этажа там, где он есть (`cover`), прямоугольниками: дыры — настоящие, лучи 3D
/// Canvas (ход фишки по маршу, взгляд вниз) проходят в них, а не упираются в плиту.
fn holed_mesh(c: &Cover, size: [f32; 2], y0: f32) -> Mesh {
    let (w, h) = (c.w, c.h);
    let solid = c.swollen();
    let cell = 1.0 / c.per;
    let mut m = Mesh::default();
    let mut emit = |i0: usize, i1: usize, j0: usize, j1: usize| {
        let (x0, x1) = (i0 as f32 * cell, (i1 as f32 * cell).min(size[0]));
        let (z0, z1) = (j0 as f32 * cell, (j1 as f32 * cell).min(size[1]));
        let uv = |x: f32, z: f32| [x / size[0].max(1e-6), z / size[1].max(1e-6)];
        quad(&mut m, [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], [0.0, 1.0, 0.0], [uv(x0, z0), uv(x1, z0), uv(x1, z1), uv(x0, z1)]);
    };
    // Отрезки пола по строкам; одинаковые отрезки соседних строк — один прямоугольник.
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    for j in 0..=h {
        let mut runs = Vec::new();
        if j < h {
            let mut i = 0;
            while i < w {
                if solid[j * w + i] {
                    let i0 = i;
                    while i < w && solid[j * w + i] {
                        i += 1;
                    }
                    runs.push((i0, i));
                } else {
                    i += 1;
                }
            }
        }
        let mut next = Vec::new();
        for (i0, i1, j0) in open.drain(..) {
            if runs.contains(&(i0, i1)) {
                next.push((i0, i1, j0));
            } else {
                emit(i0, i1, j0, j);
            }
        }
        for (i0, i1) in runs {
            if !next.iter().any(|o| (o.0, o.1) == (i0, i1)) {
                next.push((i0, i1, j));
            }
        }
        open = next;
    }
    m
}

/// Тела на полу этажа одним узлом: верх — картинкой пола (или своей), бока — цветом тела.
fn blocks_node(s: &mut Scene3d, k: usize, blocks: &[Block], size: [f32; 2], y0: f32, floor_mat: usize) {
    let mut by_mat: Vec<(usize, Mesh)> = Vec::new();
    let put = |mat: usize, by_mat: &mut Vec<(usize, Mesh)>| -> usize {
        match by_mat.iter().position(|(m, _)| *m == mat) {
            Some(i) => i,
            None => {
                by_mat.push((mat, Mesh::default()));
                by_mat.len() - 1
            }
        }
    };
    for b in blocks {
        let poly = crate::platform::tidy(&b.poly);
        if poly.len() < 3 {
            continue;
        }
        let top_mat = match &b.skin {
            Some(sk) => {
                let pic = s.picture(&sk.picture);
                s.material(Material { look: Look::Picture(pic), alpha: if sk.picture.alpha { Alpha::Mask } else { Alpha::Opaque }, two_sided: false, repeat: false, opacity: 1.0, maps: None })
            }
            None => floor_mat,
        };
        let side_mat = match &b.face {
            Some(p) => {
                let pic = s.picture(p);
                s.material(Material { look: Look::Picture(pic), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None })
            }
            None => s.material(Material { look: Look::Color(b.side), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None }),
        };
        let uv = |p: [f32; 2]| match &b.skin {
            Some(sk) => sk.uv(p),
            None => [p[0] / size[0].max(1e-6), p[1] / size[1].max(1e-6)],
        };
        let rise = b.top.rise();
        let up = norm3([-rise[0], 1.0, -rise[1]]);
        let at = |p: [f32; 2], y: f32| [p[0], y0 + y, p[1]];
        let t = put(top_mat, &mut by_mat);
        for [i, j, l] in crate::platform::triangulate(&poly) {
            let (a, c, d) = (poly[i], poly[j], poly[l]);
            tri(&mut by_mat[t].1, [at(a, b.top.at(a)), at(c, b.top.at(c)), at(d, b.top.at(d))], up, [uv(a), uv(c), uv(d)]);
        }
        let sd = put(side_mat, &mut by_mat);
        let nrm = crate::platform::normals(&poly);
        let mut run = 0.0;
        for e in 0..poly.len() {
            let (a, c) = (poly[e], poly[(e + 1) % poly.len()]);
            let (ha, hc) = (b.top.at(a), b.top.at(c));
            let len = dist(a, c);
            let (u0, u1) = (run, run + len);
            run = u1;
            if ha.max(hc) - b.base < 1e-3 {
                continue;
            }
            let n = [nrm[e][0], 0.0, nrm[e][1]];
            // Картинка бока — панелями вдоль края, по высоте — от верха до низа один раз.
            let (u0, u1, va, vc) = match b.face {
                Some(_) => (u0 / PANEL, u1 / PANEL, 1.0, 1.0),
                None => (u0, u1, ha - b.base, hc - b.base),
            };
            quad(&mut by_mat[sd].1, [at(a, b.base), at(c, b.base), at(c, hc), at(a, ha)], n, [[u0, va], [u1, vc], [u1, 0.0], [u0, 0.0]]);
        }
    }
    let prims: Vec<(usize, Mesh)> = by_mat.into_iter().filter(|(_, m)| !m.idx.is_empty()).collect();
    if !prims.is_empty() {
        s.nodes.push(Node { name: format!("ground_{}", k + 1), part: Part::Floor, storey: k, at: [0.0; 3], yaw: 0.0, prims, door: None });
    }
}

/// Ломаная с кусками не длиннее `piece`.
fn subdivide(line: &[[f32; 2]], piece: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(line.len());
    for (i, &p) in line.iter().enumerate() {
        if i > 0 {
            let q = line[i - 1];
            let n = (dist(q, p) / piece).ceil().max(1.0) as usize;
            for t in 1..n {
                let f = t as f32 / n as f32;
                out.push([q[0] + (p[0] - q[0]) * f, q[1] + (p[1] - q[1]) * f]);
            }
        }
        out.push(p);
    }
    out
}

fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// Треугольник лицом по `n` (как [`quad`]).
pub(crate) fn tri(m: &mut Mesh, p: [[f32; 3]; 3], n: [f32; 3], uv: [[f32; 2]; 3]) {
    let base = m.v.len() as u32;
    for k in 0..3 {
        m.v.push(Vertex { p: p[k], n, uv: uv[k] });
    }
    let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    if c[0] * n[0] + c[1] * n[1] + c[2] * n[2] >= 0.0 {
        m.idx.extend([base, base + 1, base + 2]);
    } else {
        m.idx.extend([base, base + 2, base + 1]);
    }
}

/// Из чего створка.
#[derive(Clone, Copy)]
enum Leaf {
    /// Прутья в раме: камера, опускная решётка.
    Bars,
    /// Модель по рисунку двери.
    Art(crate::doors3d::DoorLook),
}

/// Створка от петли `hinge` до `to` высотой `tall` на земле `y0`, висящая по `hang`: узел с
/// началом на петле, сетка вдоль его оси x — так её поворачивают вокруг петли. Модель двери
/// ([`crate::doors3d`]) по виду `look`, растянутая по проёму, или прутья; дверь без модели —
/// доска толщиной [`LEAF`] материалом `mat` (она с обеих сторон одинакова).
#[allow(clippy::too_many_arguments)]
fn leaf(s: &mut Scene3d, name: String, storey: usize, (hinge, to): Segment, hang: Hang, y0: f32, tall: f32, (mat, look): (usize, Leaf), door: Door) -> Node {
    let (dx, dz) = (to[0] - hinge[0], to[1] - hinge[1]);
    let len = dx.hypot(dz).max(0.01);
    if let Leaf::Art(l) = look
        && let Some(p) = crate::doors3d::leaf_part(l, len, tall, hang.free, hang.mirror)
    {
        let material = baked(s, p.pictures, p.material, false);
        return Node { name, part: Part::Door, storey, at: [hinge[0], y0, hinge[1]], yaw: (-dz).atan2(dx), prims: vec![(material, p.mesh)], door: Some(door) };
    }
    let mut m = Shell::default();
    let tiling = Tiling { top: 1.0, side_u: 1.0, side_v: 1.0, from: 0.0 };
    // Чуть короче проёма и ниже притолоки: не трётся о косяк, когда поворачивается.
    let (x0, x1, top) = (0.02, len - hang.free, tall - 0.02);
    let mat = if let Leaf::Bars = look {
        grate(&mut m, ([x0, 0.0], [x1, 0.0]), 0.0, top.into(), tiling, &|_| 0.0);
        for x in [x0, x1 - STILE] {
            extrude(&mut m, &[[x, 0.0], [x + STILE, 0.0]], STILE / 2.0, 0.0, top.into(), tiling, &|_| 0.0);
        }
        s.material(Material { look: Look::Color(IRON), alpha: Alpha::Opaque, two_sided: false, repeat: true, opacity: 1.0, maps: None })
    } else {
        extrude(&mut m, &[[x0, 0.0], [x1, 0.0]], LEAF / 2.0, 0.0, top.into(), tiling, &|_| 0.0);
        mat
    };
    Node { name, part: Part::Door, storey, at: [hinge[0], y0, hinge[1]], yaw: (-dz).atan2(dx), prims: vec![(mat, m.into_one())], door: Some(door) }
}

/// Материал модели из Blender: картинка цвета и две карты по ключам `pictures` (у первой —
/// прозрачность `alpha`), остальное — `m`.
fn baked(s: &mut Scene3d, pictures: [(String, [u32; 2]); 3], m: Material, alpha: bool) -> usize {
    let [base, normal, orm] = pictures;
    let base = s.picture(&Picture { key: base.0, size: base.1, alpha });
    let [normal, orm] = [normal, orm].map(|(key, size)| s.picture(&Picture { key, size, alpha: false }));
    s.material(Material { look: Look::Picture(base), maps: Some(Maps { normal, orm }), ..m })
}

/// Сетка в осях проёма `a`–`b` (x — вдоль, y — вверх, z — поперёк, как у узла створки) — на
/// место: низ на высоте `y`, поднятый землёй у концов проёма `lift` (на рельефе — по склону).
fn placed((a, b): Segment, y: f32, lift: [f32; 2], m: &Mesh) -> Mesh {
    let len = dist(a, b).max(1e-6);
    let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let z = [-d[1], d[0]];
    let v = m
        .v
        .iter()
        .map(|v| {
            let up = y + lift[0] + (lift[1] - lift[0]) * (v.p[0] / len).clamp(0.0, 1.0);
            let p = [a[0] + d[0] * v.p[0] + z[0] * v.p[2], up + v.p[1], a[1] + d[1] * v.p[0] + z[1] * v.p[2]];
            Vertex { p, n: [d[0] * v.n[0] + z[0] * v.n[2], v.n[1], d[1] * v.n[0] + z[1] * v.n[2]], uv: v.uv }
        })
        .collect();
    Mesh { v, idx: m.idx.clone() }
}

fn append(to: &mut Mesh, m: Mesh) {
    let base = to.v.len() as u32;
    to.v.extend(m.v);
    to.idx.extend(m.idx.into_iter().map(|i| i + base));
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn unit(v: [f32; 2]) -> [f32; 2] {
    let l = v[0].hypot(v[1]);
    if l < 1e-9 { [0.0, 0.0] } else { [v[0] / l, v[1] / l] }
}

/// Нормаль влево по ходу (в плоскости x–z).
fn left(d: [f32; 2]) -> [f32; 2] {
    [d[1], -d[0]]
}

/// Стены `walls` так, чтобы кладка шла сквозь тайные ходы `secrets`, не выдавая их швом: каждая —
/// с длиной, с которой начинать её картинку; вторым — то же для створок, от первого конца хода.
/// Стену за ходом для этого можно развернуть: выдавленной она одинакова с обоих концов.
#[allow(clippy::type_complexity)]
fn through_secrets(walls: &[Vec<[f32; 2]>], secrets: &[Segment]) -> (Vec<(Vec<[f32; 2]>, f32)>, Vec<f32>) {
    const NEAR: f32 = 0.02;
    let long = |l: &[[f32; 2]]| l.windows(2).map(|s| dist(s[0], s[1])).sum::<f32>();
    let mut lines: Vec<(Vec<[f32; 2]>, f32)> = walls.iter().map(|l| (l.clone(), 0.0)).collect();
    // Стены, чьё начало уже выбрано соседним ходом.
    let mut set = vec![false; lines.len()];
    let ends = |l: &[[f32; 2]], p: [f32; 2]| match (l.first(), l.last()) {
        (Some(&f), Some(&e)) if l.len() > 1 && dist(f, e) > NEAR => [dist(f, p) < NEAR, dist(e, p) < NEAR],
        _ => [false; 2],
    };
    let starts = secrets
        .iter()
        .map(|&(a, b)| {
            let near = |lines: &[(Vec<[f32; 2]>, f32)], p: [f32; 2]| lines.iter().position(|l| ends(&l.0, p) != [false; 2]);
            let from = near(&lines, a).map_or(0.0, |i| {
                if ends(&lines[i].0, a)[0] && !set[i] {
                    lines[i].0.reverse();
                }
                set[i] = true;
                lines[i].1 + if ends(&lines[i].0, a)[1] { long(&lines[i].0) } else { 0.0 }
            });
            if let Some(j) = near(&lines, b).filter(|&j| !set[j]) {
                if ends(&lines[j].0, b)[1] {
                    lines[j].0.reverse();
                }
                (lines[j].1, set[j]) = (from + dist(a, b), true);
            }
            from
        })
        .collect();
    (lines, starts)
}

/// Выдавить ломаную в стену толщиной `2·half` от `y0` до `y1`: стороны, верх и торцы у
/// свободных концов; на изломах — скос (углы без щелей и нахлёстов). Замкнутая — если первая
/// точка совпадает с последней. `base` поднимает стену в точке оси (земля на рельефе).
/// Верх выдавливаемой стены над полом: `y` (поверх земли в точке) или, где `cap` даёт высоту, —
/// ровно она (стена под крышей). `sole` — на сколько низ уходит под `y0` и пусто ли под ним
/// ([`Ground::wall_sole`]).
#[derive(Clone, Copy)]
struct WallTop<'a> {
    y: f32,
    cap: &'a dyn Fn([f32; 2]) -> Option<f32>,
    sole: &'a dyn Fn([f32; 2]) -> (f32, bool),
}

fn no_cap(_: [f32; 2]) -> Option<f32> {
    None
}

fn no_sole(_: [f32; 2]) -> (f32, bool) {
    (0.0, false)
}

impl From<f32> for WallTop<'static> {
    fn from(y: f32) -> Self {
        WallTop { y, cap: &no_cap, sole: &no_sole }
    }
}

fn extrude(m: &mut Shell, line: &[[f32; 2]], half: f32, y0: f32, top: WallTop, t: Tiling, base: &dyn Fn([f32; 2]) -> f32) {
    let y1 = top.y;
    let mut pts: Vec<[f32; 2]> = Vec::with_capacity(line.len());
    for &p in line {
        if pts.last().is_none_or(|&q| dist(q, p) > 1e-5) {
            pts.push(p);
        }
    }
    let closed = pts.len() > 2 && dist(pts[0], pts[pts.len() - 1]) < 1e-4;
    if closed {
        pts.pop();
    }
    let n = pts.len();
    if n < 2 || y1 <= y0 {
        return;
    }
    let dir = |i: usize, j: usize| unit([pts[j][0] - pts[i][0], pts[j][1] - pts[i][1]]);
    // Сдвиг влево у каждой вершины: на концах — по нормали отрезка, на изломе — по биссектрисе,
    // длиной, чтобы стороны остались на `half` от оси (не длиннее трёх толщин у острых углов).
    let offs: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let prev = if i > 0 { Some(dir(i - 1, i)) } else if closed { Some(dir(n - 1, 0)) } else { None };
            let next = if i + 1 < n { Some(dir(i, i + 1)) } else if closed { Some(dir(n - 1, 0)) } else { None };
            match (prev, next) {
                (Some(a), Some(b)) => {
                    let (na, nb) = (left(a), left(b));
                    let mut mid = unit([na[0] + nb[0], na[1] + nb[1]]);
                    if mid == [0.0, 0.0] {
                        mid = na;
                    }
                    let k = half / (mid[0] * na[0] + mid[1] * na[1]).max(1.0 / 3.0);
                    [mid[0] * k, mid[1] * k]
                }
                (Some(a), None) | (None, Some(a)) => {
                    let l = left(a);
                    [l[0] * half, l[1] * half]
                }
                (None, None) => [0.0, 0.0],
            }
        })
        .collect();
    let l = |i: usize| [pts[i][0] + offs[i][0], pts[i][1] + offs[i][1]];
    let r = |i: usize| [pts[i][0] - offs[i][0], pts[i][1] - offs[i][1]];
    // Подъём точек оси: обе стороны стены в точке — на одной высоте, верх ровный поперёк.
    let lift: Vec<f32> = pts.iter().map(|&p| base(p)).collect();
    // Верх в точке оси: под крышей — её свес (не ниже низа стены), иначе — над землёй.
    let tops: Vec<Option<f32>> = pts.iter().enumerate().map(|(i, &p)| (top.cap)(p).map(|e| e.max(y0 + lift[i] + 0.05))).collect();
    let soles: Vec<(f32, bool)> = pts.iter().map(|&p| (top.sole)(p)).collect();
    let at = |p: [f32; 2], i: usize, y: f32| {
        let h = if y == y1 && let Some(c) = tops[i] { c } else { y + lift[i] };
        [p[0], if y == y0 { h - soles[i].0 } else { h }, p[1]]
    };
    let deep = |i: usize| (y1 - y0 + soles[i].0) / t.side_v;
    let segs = if closed { n } else { n - 1 };
    let mut run = t.from;
    for s in 0..segs {
        let (i, j) = (s, (s + 1) % n);
        let d = dir(i, j);
        let nl = left(d);
        let len = dist(pts[i], pts[j]);
        let (u0, u1) = (run, run + len);
        run = u1;
        let (su0, su1) = (u0 / t.side_u, u1 / t.side_u);
        let (vi, vj) = (deep(i), deep(j));
        quad(&mut m.side, [at(l(i), i, y0), at(l(j), j, y0), at(l(j), j, y1), at(l(i), i, y1)], [nl[0], 0.0, nl[1]], [[su0, vi], [su1, vj], [su1, 0.0], [su0, 0.0]]);
        quad(&mut m.side, [at(r(j), j, y0), at(r(i), i, y0), at(r(i), i, y1), at(r(j), j, y1)], [-nl[0], 0.0, -nl[1]], [[su1, vj], [su0, vi], [su0, 0.0], [su1, 0.0]]);
        // Подошва видна только там, где под стеной пусто.
        if soles[i].1 || soles[j].1 {
            let across = 2.0 * half / t.side_v;
            quad(&mut m.side, [at(l(i), i, y0), at(l(j), j, y0), at(r(j), j, y0), at(r(i), i, y0)], [0.0, -1.0, 0.0], [[su0, 0.0], [su1, 0.0], [su1, across], [su0, across]]);
        }
        let (tu0, tu1) = (u0 / t.top, u1 / t.top);
        quad(&mut m.top, [at(l(i), i, y1), at(l(j), j, y1), at(r(j), j, y1), at(r(i), i, y1)], [0.0, 1.0, 0.0], [[tu0, 0.0], [tu1, 0.0], [tu1, 1.0], [tu0, 1.0]]);
    }
    if !closed {
        let w = 2.0 * half / t.side_u;
        let h = deep(0);
        let d0 = dir(0, 1);
        quad(&mut m.side, [at(r(0), 0, y0), at(l(0), 0, y0), at(l(0), 0, y1), at(r(0), 0, y1)], [-d0[0], 0.0, -d0[1]], [[0.0, h], [w, h], [w, 0.0], [0.0, 0.0]]);
        let d1 = dir(n - 2, n - 1);
        let e = n - 1;
        let h = deep(e);
        quad(&mut m.side, [at(l(e), e, y0), at(r(e), e, y0), at(r(e), e, y1), at(l(e), e, y1)], [d1[0], 0.0, d1[1]], [[0.0, h], [w, h], [w, 0.0], [0.0, 0.0]]);
    }
}

/// Толщина стойки решётчатой створки.
const STILE: f32 = 0.07;

/// Решётка на отрезке: прутья через четверть клетки от `y0` до `top`, снизу и сверху поперечины.
fn grate(m: &mut Shell, (a, b): Segment, y0: f32, top: WallTop, t: Tiling, base: &dyn Fn([f32; 2]) -> f32) {
    const ROD: f32 = 0.028;
    let len = dist(a, b);
    if len < 0.05 {
        return;
    }
    let n = (len / 0.25).round().max(1.0) as i32;
    let at = |d: f32| [a[0] + (b[0] - a[0]) * d / len, a[1] + (b[1] - a[1]) * d / len];
    for k in 0..n {
        let d = (k as f32 + 0.5) * len / n as f32;
        extrude(m, &[at((d - ROD).max(0.0)), at((d + ROD).min(len))], ROD, y0, top, t, base);
    }
    for y in [y0 + 0.1, top.y - 0.2] {
        extrude(m, &[a, b], ROD * 1.4, y, (y + 0.07).into(), t, base);
    }
}

/// Четырёхугольник с нормалью `n`: обход вершин подбирается так, чтобы лицевая сторона
/// смотрела по `n` (glTF: лицо — обход против часовой, если смотреть на него).
pub(crate) fn quad(m: &mut Mesh, p: [[f32; 3]; 4], n: [f32; 3], uv: [[f32; 2]; 4]) {
    let base = m.v.len() as u32;
    for k in 0..4 {
        m.v.push(Vertex { p: p[k], n, uv: uv[k] });
    }
    let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    if c[0] * n[0] + c[1] * n[1] + c[2] * n[2] >= 0.0 {
        m.idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    } else {
        m.idx.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: f32) -> WallLook {
        WallLook { width, strip: None, side: None, color: [70, 60, 50] }
    }

    fn storey(walls: Vec<Vec<[f32; 2]>>, openings: Vec<Opening>) -> Storey {
        Storey { floor: None, walls, low: Vec::new(), bars: Vec::new(), openings, gaps: Vec::new(), look: plain(0.25), ground: Ground::default(), roofs: Vec::new(), cover: None, caps: Vec::new() }
    }

    /// Пол этажа по карте: местность и комнаты с полом есть, дыра в них и край карты — пусто.
    /// По нему рисунок решает, куда выходит лестница, как выгрузка — по холсту этажа.
    #[test]
    fn the_cover_of_a_map_is_its_floor_without_holes() {
        let mut m = crate::map::Map::new(8, 6);
        let mut mask = crate::mask::Mask::for_cells(8, 6);
        let r = crate::mask::RES;
        for j in 0..mask.h {
            for i in 0..mask.w {
                let hole = (3 * r..5 * r).contains(&i) && (2 * r..4 * r).contains(&j);
                mask.set(i, j, if hole { 0 } else { 255 });
            }
        }
        m.terrain = vec![crate::map::Coat { material: 0, mask }];
        let c = Cover::of_map(&m, &[([4.0, 3.0], 9.0)]);
        assert!(c.has([1.0, 1.0]) && c.has([7.9, 5.9]) && c.has([2.9, 3.0]) && c.has([5.1, 3.0]));
        assert!(!c.has([4.0, 3.0]) && !c.has([3.1, 2.1]) && !c.has([4.9, 3.9]), "дыра");
        assert!(!c.has([-0.1, 1.0]) && !c.has([8.1, 1.0]) && !c.has([1.0, 6.1]), "край карты");
        // Рядом с лестницей ответ тот же, вдали не считается, место за краем карты не роняет.
        let c = Cover::of_map(&m, &[([6.0, 3.0], 1.5), ([-20.0, 40.0], 2.0)]);
        assert!(c.has([5.1, 3.0]) && c.has([7.4, 4.4]) && !c.has([4.6, 3.0]) && !c.has([1.0, 1.0]));
    }

    /// Все треугольники сетки смотрят лицом по нормалям своих вершин.
    fn faces_follow_normals(m: &Mesh) -> bool {
        m.idx.chunks(3).all(|t| {
            let p = |k: usize| m.v[t[k] as usize].p;
            let (a, b, c) = (p(0), p(1), p(2));
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let x = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let n = m.v[t[0] as usize].n;
            x[0] * n[0] + x[1] * n[1] + x[2] * n[2] > 0.0
        })
    }

    #[test]
    fn a_wall_is_a_box_of_its_thickness_and_a_storey_high() {
        let s = build([4.0, 4.0], &[storey(vec![vec![[1.0, 2.0], [3.0, 2.0]]], Vec::new())]);
        let walls = s.nodes.iter().find(|n| n.part == Part::Wall).unwrap();
        let m = &walls.prims[0].1;
        let (lo, hi) = m.v.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), v| ([0, 1, 2].map(|k| lo[k].min(v.p[k])), [0, 1, 2].map(|k| hi[k].max(v.p[k]))));
        assert_eq!(lo, [1.0, 0.0, 1.875]);
        assert_eq!(hi, [3.0, STOREY, 2.125]);
        assert!(faces_follow_normals(m));
        // Две стороны, верх и два торца.
        assert_eq!(m.idx.len(), 5 * 6);
    }

    #[test]
    fn bars_are_rods_with_gaps_and_the_cell_door_has_no_stone_above() {
        let door = Opening { seg: ([2.0, 1.0], [3.0, 1.0]), kind: PortalKind::Door, id: "w9".into(), art: None, caged: true, bars: true };
        let with = |o: Opening| build([4.0, 4.0], &[Storey { bars: vec![vec![[0.0, 1.0], [2.0, 1.0]], vec![[3.0, 1.0], [4.0, 1.0]]], ..storey(Vec::new(), vec![o]) }]);
        let s = with(door.clone());
        assert!(!s.nodes.iter().any(|n| n.name == "walls_1"), "над дверью камеры — каменная перемычка");
        let bars = s.nodes.iter().find(|n| n.name == "bars_1").expect("решётка");
        // Между прутьями на высоте глаз пусто: ни одной грани в середине просвета.
        let mesh = &bars.prims[0].1;
        let solid = |x: f32| mesh.idx.chunks(3).any(|f| {
            let p: Vec<[f32; 3]> = f.iter().map(|&i| mesh.v[i as usize].p).collect();
            let (lo, hi) = (p.iter().map(|v| v[0]).fold(f32::MAX, f32::min), p.iter().map(|v| v[0]).fold(f32::MIN, f32::max));
            let (y0, y1) = (p.iter().map(|v| v[1]).fold(f32::MAX, f32::min), p.iter().map(|v| v[1]).fold(f32::MIN, f32::max));
            lo < x && hi > x && y0 < STOREY / 2.0 && y1 > STOREY / 2.0
        });
        assert!(solid(0.125) && !solid(0.25) && solid(0.375));
        // Сама створка — тоже прутья: в просвете между ними пусто.
        let leaf = &s.nodes.iter().find(|n| n.part == Part::Door).expect("створка").prims[0].1;
        let closed = |x: f32| leaf.idx.chunks(3).any(|f| {
            let xs = f.iter().map(|&i| leaf.v[i as usize].p[0]);
            let ys = f.iter().map(|&i| leaf.v[i as usize].p[1]);
            let (lo, hi) = (xs.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max));
            let (y0, y1) = (ys.clone().fold(f32::MAX, f32::min), ys.fold(f32::MIN, f32::max));
            lo < x && hi > x && y0 < DOOR / 2.0 && y1 > DOOR / 2.0
        });
        assert!(closed(0.05) && !closed(0.26) && !closed(0.5) && !closed(0.74), "створка камеры глухая");
        assert!(faces_follow_normals(leaf));
        // Двойная дверь в решётке — так же, а дверь в камне рядом с решёткой — под перемычкой.
        let stone = |o: Opening| with(o).nodes.iter().any(|n| n.name == "walls_1");
        assert!(!stone(Opening { kind: PortalKind::DoubleDoor, ..door.clone() }), "над двойной дверью в решётке — камень");
        assert!(stone(Opening { caged: false, ..door }), "над дверью в камне нет перемычки");
    }

    #[test]
    fn a_corner_is_mitred_without_a_gap() {
        let s = build([4.0, 4.0], &[storey(vec![vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]]], Vec::new())]);
        let m = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        // Внешний угол — на четверть толщины снаружи по обеим осям, внутренний — внутри.
        let has = |x: f32, z: f32| m.v.iter().any(|v| (v.p[0] - x).abs() < 1e-5 && (v.p[2] - z).abs() < 1e-5);
        assert!(has(3.125, 0.875), "внешний угол");
        assert!(has(2.875, 1.125), "внутренний угол");
        assert!(faces_follow_normals(m));
    }

    #[test]
    fn a_closed_room_has_no_end_caps() {
        let ring = vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0], [1.0, 1.0]];
        let s = build([4.0, 4.0], &[storey(vec![ring], Vec::new())]);
        let m = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        // Четыре отрезка по три грани, без торцов.
        assert_eq!(m.idx.len(), 4 * 3 * 6);
        assert!(faces_follow_normals(m));
    }

    #[test]
    fn a_door_gets_a_lintel_and_a_leaf_on_its_hinge() {
        let door = Opening { seg: ([2.0, 1.0], [3.0, 1.0]), kind: PortalKind::Door, id: "w7".into(), art: None, caged: false, bars: false };
        let s = build([4.0, 4.0], &[storey(vec![vec![[0.0, 1.0], [2.0, 1.0]], vec![[3.0, 1.0], [4.0, 1.0]]], vec![door])]);
        let leaf = s.nodes.iter().find(|n| n.part == Part::Door).unwrap();
        assert_eq!(leaf.at, [2.0, 0.0, 1.0]);
        assert_eq!(leaf.door.as_ref().unwrap().id, "w7");
        assert!(leaf.yaw.abs() < 1e-6, "створка вдоль оси x");
        let [lo, hi] = s.bounds().unwrap();
        assert_eq!(hi[1], STOREY);
        assert!(lo[0] <= 0.0 && hi[0] >= 4.0);
        // Перемычка над проёмом: в сетке стен есть верх двери.
        let walls = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        assert!(walls.v.iter().any(|v| (v.p[1] - DOOR).abs() < 1e-6 && (2.0..=3.0).contains(&v.p[0])));
    }

    /// Вершины узла на месте в сцене (поворот вокруг вертикали и сдвиг).
    fn placed(n: &Node) -> Vec<[f32; 3]> {
        let (s, c) = n.yaw.sin_cos();
        n.prims.iter().flat_map(|(_, m)| m.v.iter()).map(|v| [n.at[0] + c * v.p[0] + s * v.p[2], n.at[1] + v.p[1], n.at[2] - s * v.p[0] + c * v.p[2]]).collect()
    }

    #[test]
    fn a_secret_door_is_a_piece_of_the_wall_and_its_masonry_runs_through() {
        // Стена 0…3, тайный ход 3…4,5 и стена дальше, записанная задом наперёд.
        let seg = ([3.0, 2.0], [4.5, 2.0]);
        let walls = vec![vec![[0.0, 2.0], [3.0, 2.0]], vec![[9.0, 2.0], [4.5, 2.0]]];
        let (lines, starts) = through_secrets(&walls, &[seg]);
        assert_eq!((lines[0].1, starts.clone(), lines[1].1), (0.0, vec![3.0], 4.5), "кладка идёт насквозь");
        assert_eq!(lines[1].0[0], [4.5, 2.0], "стена за ходом начинается от него");
        let door = Opening { seg, kind: PortalKind::Secret, id: "s".into(), art: None, bars: false, caged: false };
        let s = build([10.0, 4.0], &[storey(walls, vec![door])]);
        let node = |n: &str| s.nodes.iter().find(|x| x.name == n).unwrap();
        let (leaf, wall) = (node("secret_1_1"), node("walls_1"));
        assert_eq!(leaf.prims[0].0, wall.prims[0].0, "из того же камня");
        let span = |m: &Mesh, k: usize| m.v.iter().map(|v| v.p[k]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let m = &leaf.prims[0].1;
        assert_eq!(span(m, 1), (0.0, STOREY), "высотой со стену");
        assert!((span(m, 2).1 - 0.125).abs() < 1e-5, "и толщиной с неё");
        // Картинка не размазана: по длине и по высоте стороны она меняется.
        let side: Vec<&Vertex> = m.v.iter().filter(|v| v.n[2].abs() > 0.9).collect();
        let uv = |k: usize| side.iter().map(|v| v.uv[k]).fold(f32::MIN, f32::max) - side.iter().map(|v| v.uv[k]).fold(f32::MAX, f32::min);
        assert!(uv(0) > 0.3 && uv(1) > 0.3, "{} {}", uv(0), uv(1));
        assert!(faces_follow_normals(m));
        // Без хода стены начинаются с нуля, как прежде.
        assert!(through_secrets(&[vec![[0.0, 0.0], [1.0, 0.0]]], &[]).0.iter().all(|l| l.1 == 0.0));
    }

    #[test]
    fn a_leaf_along_the_map_y_axis_turns_to_face_it() {
        let door = Opening { seg: ([1.0, 1.0], [1.0, 2.0]), kind: PortalKind::Door, id: "w1".into(), art: None, caged: false, bars: false };
        let s = build([4.0, 4.0], &[storey(Vec::new(), vec![door])]);
        let leaf = s.nodes.iter().find(|n| n.part == Part::Door).unwrap();
        // Створка от петли (1, 1) вниз по карте до (1, 2): после поворота узла она там и лежит.
        assert!((leaf.yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        let pts = placed(leaf);
        // Толщина — доски створки с железом поверх (петли, кольцо).
        assert!(pts.iter().all(|p| p[2] > 0.95 && p[2] < 2.0 && (p[0] - 1.0).abs() <= 0.1), "{pts:?}");
    }

    #[test]
    fn a_double_door_swings_both_leaves_the_same_way() {
        let door = Opening { seg: ([0.0, 1.0], [2.0, 1.0]), kind: PortalKind::DoubleDoor, id: "w3".into(), art: None, caged: false, bars: false };
        let s = build([4.0, 4.0], &[storey(Vec::new(), vec![door])]);
        let leaves: Vec<&Node> = s.nodes.iter().filter(|n| n.part == Part::Door).collect();
        assert_eq!(leaves.len(), 2);
        assert_eq!(leaves[0].door.as_ref().unwrap().id, "w3_a");
        assert_eq!(leaves[1].at, [2.0, 0.0, 1.0]);
        // Вторая смотрит навстречу первой и поворачивается в обратную сторону: обе — в одну сторону стены.
        assert!((leaves[1].yaw.abs() - std::f32::consts::PI).abs() < 1e-5);
        assert_eq!(leaves[0].door.as_ref().unwrap().swing, -leaves[1].door.as_ref().unwrap().swing);
        // Закрытые створки сходятся посередине швом в несколько миллиметров, не заходя друг на друга.
        let (a, b) = (placed(leaves[0]), placed(leaves[1]));
        let seam = b.iter().map(|p| p[0]).fold(f32::MAX, f32::min) - a.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        assert!(seam > 0.0005 && seam < 0.006, "шов {seam}");
        // Открытые — обе по одну сторону стены (z < 1): поворот на `swing` вокруг петли.
        let open = |n: &Node| {
            let (s, c) = (n.yaw + n.door.as_ref().unwrap().swing).sin_cos();
            n.prims.iter().flat_map(|(_, m)| m.v.iter()).map(|v| n.at[2] - s * v.p[0] + c * v.p[2]).sum::<f32>() / n.prims[0].1.v.len() as f32
        };
        assert!(open(leaves[0]) < 0.8 && open(leaves[1]) < 0.8, "{} {}", open(leaves[0]), open(leaves[1]));
        // Лицом (петли, кольцо) — в одну сторону: середина сетки по толщине у обеих по одну сторону
        // стены и на том же расстоянии.
        let face = |pts: &[[f32; 3]]| pts.iter().map(|p| p[2] - 1.0).sum::<f32>() / pts.len() as f32;
        assert!(face(&a).abs() > 1e-3 && (face(&a) - face(&b)).abs() < 1e-3, "{} {}", face(&a), face(&b));
    }

    #[test]
    fn a_window_has_a_sill_a_lintel_and_glass_between() {
        let win = Opening { seg: ([1.0, 1.0], [2.0, 1.0]), kind: PortalKind::Window, id: "w2".into(), art: None, caged: false, bars: false };
        let s = build([4.0, 4.0], &[storey(Vec::new(), vec![win])]);
        let glass = s.nodes.iter().find(|n| n.part == Part::Glass && s.materials[n.prims[0].0].alpha == Alpha::Blend).unwrap();
        assert!(glass.prims[0].1.v.iter().all(|v| (SILL - 1e-5..=DOOR + 1e-5).contains(&v.p[1]) && (v.p[2] - 1.0).abs() < 1e-5 && (1.0 - 1e-5..=2.0 + 1e-5).contains(&v.p[0])), "стекло во весь проём посередине стены");
        assert!(s.materials[glass.prims[0].0].maps.is_some(), "у стекла рябь и пятна");
        // Рама (модель окна) — в проёме: от подоконника до верха, откосы до лица стены (толщина
        // 0,25), подоконник чуть выступает.
        let frame = s.nodes.iter().find(|n| n.part == Part::Glass && s.materials[n.prims[0].0].alpha == Alpha::Opaque).unwrap();
        let m = &frame.prims[0].1;
        assert!(m.v.iter().all(|v| (SILL - 1e-4..=DOOR + 1e-4).contains(&v.p[1]) && (1.0 - 1e-4..=2.0 + 1e-4).contains(&v.p[0])));
        let (z0, z1) = m.v.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v.p[2]), h.max(v.p[2])));
        assert!(z0 < 1.0 - 0.125 && z0 > 1.0 - 0.2 && z1 > 1.0 + 0.125 && z1 < 1.2, "{z0} {z1}");
        assert!(faces_follow_normals(m), "на место — без отражения");

        // Малое окно FA — посередине проёма, по бокам до верха проёма — стена.
        let art = "pack:FA|textures/portals/Windows/Window_Sills/Window_Sill_Small_Stone_Slate_A1_1x1.webp";
        let small = Opening { seg: ([1.0, 1.0], [2.0, 1.0]), kind: PortalKind::Window, id: "w3".into(), art: Some(art.into()), caged: false, bars: false };
        let s = build([4.0, 4.0], &[storey(Vec::new(), vec![small])]);
        let frame = s.nodes.iter().find(|n| n.part == Part::Glass && s.materials[n.prims[0].0].alpha == Alpha::Opaque).unwrap();
        let (x0, x1) = frame.prims[0].1.v.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v.p[0]), h.max(v.p[0])));
        assert!((x0 - 1.25).abs() < 1e-3 && (x1 - 1.75).abs() < 1e-3, "{x0} {x1}");
        let walls = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        assert!(walls.v.iter().any(|v| (v.p[0] - 1.25).abs() < 1e-4 && (v.p[1] - DOOR).abs() < 1e-4), "стена сбоку до верха проёма");
        let walls = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        assert!(walls.v.iter().any(|v| (v.p[1] - SILL).abs() < 1e-6));
        assert!(walls.v.iter().any(|v| (v.p[1] - DOOR).abs() < 1e-6));
    }

    #[test]
    fn upper_storeys_stand_a_storey_higher_and_their_floor_keeps_its_holes() {
        let mut up = storey(vec![vec![[1.0, 1.0], [2.0, 1.0]]], Vec::new());
        up.floor = Some(Picture { key: "floor_2".into(), size: [400, 400], alpha: true });
        let s = build([4.0, 4.0], &[storey(Vec::new(), Vec::new()), up]);
        let floor2 = s.nodes.iter().find(|n| n.name == "floor_2").unwrap();
        assert!(floor2.prims[0].1.v.iter().all(|v| v.p[1] == STOREY));
        assert_eq!(s.materials[floor2.prims[0].0].alpha, Alpha::Mask);
        let [_, hi] = s.bounds().unwrap();
        assert_eq!(hi[1], 2.0 * STOREY);
    }

    /// Луч сверху вниз в точке `p` попадает в сетку.
    fn hits_from_above(m: &Mesh, p: [f32; 2]) -> bool {
        m.idx.chunks(3).any(|t| {
            let q = [0, 1, 2].map(|k| m.v[t[k] as usize].p);
            let s = |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (p[1] - a[2]) - (b[2] - a[2]) * (p[0] - a[0]);
            let (d1, d2, d3) = (s(q[0], q[1]), s(q[1], q[2]), s(q[2], q[0]));
            (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
        })
    }

    #[test]
    fn an_upper_floor_has_real_holes_where_its_picture_has_them() {
        // Второй этаж 8×6, дыра 2×3 клетки над маршем: x 3..5, y 1..4.
        let cover = Cover { w: 32, h: 24, per: 4.0, data: (0..32 * 24).map(|k| !((12..20).contains(&(k % 32)) && (4..16).contains(&(k / 32)))).collect() };
        let mut up = storey(Vec::new(), Vec::new());
        up.cover = Some(cover.clone());
        // У первого этажа та же карта пола ничего не режет.
        let mut ground = storey(Vec::new(), Vec::new());
        ground.cover = Some(cover);
        let s = build([8.0, 6.0], &[ground, up]);
        let floor = |name: &str| s.nodes.iter().find(|n| n.name == name).unwrap().prims[0].1.clone();
        let (f1, f2) = (floor("floor_1"), floor("floor_2"));
        assert!(hits_from_above(&f1, [4.0, 2.5]));
        assert!(!hits_from_above(&f2, [4.0, 2.5]), "в дыре луч проходит вниз");
        assert!(hits_from_above(&f2, [1.0, 1.0]) && hits_from_above(&f2, [7.5, 5.5]) && hits_from_above(&f2, [4.0, 5.0]));
        // Край дыры раздут на точку карты пола: у самого края пол есть, глубже — нет.
        assert!(hits_from_above(&f2, [2.9, 2.5]) && !hits_from_above(&f2, [3.4, 2.5]));
        assert!(faces_follow_normals(&f2));
        assert!(f2.v.iter().all(|v| v.p[1] == STOREY && (v.uv[0] - v.p[0] / 8.0).abs() < 1e-6 && (v.uv[1] - v.p[2] / 6.0).abs() < 1e-6));
        // Прямоугольниками, а не по точке: вокруг одной дыры — горстка.
        assert!(f2.idx.len() / 6 <= 4, "{} прямоугольников", f2.idx.len() / 6);
    }

    #[test]
    fn a_cliff_wears_its_own_picture_upright_and_gentle_ground_the_floor() {
        // Ровно, потом обрыв в клетку высотой на полклетки пути, потом ровно.
        let f = Field { w: 9, h: 3, step: 0.5, data: (0..27).map(|k| if k % 9 >= 5 { 1.0 } else { 0.0 }).collect() };
        let mut st = storey(Vec::new(), Vec::new());
        st.ground.relief = Some(f);
        st.ground.cliff = Some(Picture { key: "cliff#side".into(), size: [512, 128], alpha: false });
        let s = build([4.0, 1.0], &[st]);
        let node = s.nodes.iter().find(|n| n.name == "floor_1").unwrap();
        assert_eq!(node.prims.len(), 2);
        let (mat, steep) = &node.prims[1];
        assert!(matches!(s.materials[*mat].look, Look::Picture(i) if s.pictures[i].key == "cliff#side"));
        // Круча — от низа до верха, по высоте картинка на клетку: v от 0 до −1.
        let (lo, hi) = steep.v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.p[1]), hi.max(v.p[1])));
        assert!(lo.abs() < 1e-6 && (hi - 1.0).abs() < 1e-6);
        assert!(steep.v.iter().all(|v| (v.uv[1] + v.p[1]).abs() < 1e-5));
        assert!(faces_follow_normals(steep));
        // Ровное — картинкой пола; без картинки круч всё — одной сеткой.
        assert!(!node.prims[0].1.idx.is_empty());
        let mut plain = storey(Vec::new(), Vec::new());
        plain.ground.relief = Some(Field { w: 9, h: 3, step: 0.5, data: (0..27).map(|k| if k % 9 >= 5 { 1.0 } else { 0.0 }).collect() });
        assert_eq!(build([4.0, 1.0], &[plain]).nodes.iter().find(|n| n.name == "floor_1").unwrap().prims.len(), 1);
    }

    #[test]
    fn an_upper_floor_with_pits_keeps_its_holes() {
        // Дыра над маршем x 3..5, y 1..4; яма в другом углу и мелкая у самой дыры.
        let cover = Cover { w: 32, h: 24, per: 4.0, data: (0..32 * 24).map(|k| !((12..20).contains(&(k % 32)) && (4..16).contains(&(k / 32)))).collect() };
        let pits = Field { w: 33, h: 25, step: 0.25, data: (0..33 * 25).map(|k| if (24..30).contains(&(k % 33)) && (10..20).contains(&(k / 33)) { -1.0 } else if (4..11).contains(&(k % 33)) { -0.2 } else { 0.0 }).collect() };
        let mut up = storey(Vec::new(), Vec::new());
        up.cover = Some(cover.clone());
        up.ground.relief = Some(pits.clone());
        let mut ground = storey(Vec::new(), Vec::new());
        ground.cover = Some(cover);
        ground.ground.relief = Some(pits);
        let s = build([8.0, 6.0], &[ground, up]);
        let floor = |name: &str| s.nodes.iter().find(|n| n.name == name).unwrap().prims.iter().map(|p| p.1.clone()).collect::<Vec<_>>();
        let (f1, f2) = (floor("floor_1"), floor("floor_2"));
        let hits = |f: &[Mesh], p: [f32; 2]| f.iter().any(|m| hits_from_above(m, p));
        assert!(hits(&f1, [4.0, 2.5]) && !hits(&f2, [4.0, 2.5]), "дыра — только наверху");
        assert!(!hits(&f2, [3.4, 1.4]) && !hits(&f2, [4.6, 3.6]));
        for p in [[1.0, 1.0], [2.9, 2.5], [5.1, 2.5], [4.0, 0.9], [4.0, 4.1], [6.7, 3.6], [7.9, 5.9]] {
            assert!(hits(&f2, p), "пол в {p:?}");
        }
        assert!(f2.iter().all(faces_follow_normals));
    }

    #[test]
    fn a_slanting_edge_of_a_pit_is_cut_along_it_both_ways() {
        // Край ямы наискосок, в одну сторону и в другую: круча — ровная полоса, без зубцов,
        // то есть у обеих карт одинаковая.
        let steep = |mirror: bool| {
            let h = |i: usize, j: usize| if (if mirror { 8 - i } else { i }) + j > 8 { -1.0 } else { 0.0 };
            let f = Field { w: 9, h: 9, step: 0.5, data: (0..81).map(|k| h(k % 9, k / 9)).collect() };
            let (_, m) = field_mesh(&f, [4.0, 4.0], 0.0, Some(4.0), None);
            assert!(faces_follow_normals(&m));
            m.idx.len() / 3
        };
        assert_eq!(steep(false), steep(true));
    }

    #[test]
    fn a_dais_side_is_panels_along_the_edge_and_dark_at_the_foot() {
        let mut st = storey(Vec::new(), Vec::new());
        let face = Picture { key: panel_key([98, 106, 116]), size: [64, 128], alpha: false };
        st.ground.blocks.push(Block { poly: vec![[1.0, 1.0], [3.48, 1.0], [3.48, 2.0], [1.0, 2.0]], base: 0.0, top: Top::Flat(0.6), side: [98, 106, 116], skin: None, face: Some(face) });
        let s = build([4.0, 4.0], &[st]);
        let g = s.nodes.iter().find(|n| n.name == "ground_1").unwrap();
        let (mat, sides) = g.prims.iter().find(|(m, _)| matches!(s.materials[*m].look, Look::Picture(i) if s.pictures[i].key.starts_with("panel_side#"))).unwrap();
        assert!(s.materials[*mat].repeat);
        // Северный край 2,48 клетки — четыре панели; низ — v = 1, верх — 0.
        assert!(sides.v.iter().any(|v| (v.uv[0] - 4.0).abs() < 1e-4));
        assert!(sides.v.iter().all(|v| (v.p[1] < 1e-6) == ((v.uv[1] - 1.0).abs() < 1e-6)));
        // Картинка: светлая кромка сверху, тёмная линия у пола, к полу темнее.
        let img = panel_side([98, 106, 116]);
        let luma = |y: u32| img.get_pixel(32, y).0[..3].iter().map(|&c| c as u32).sum::<u32>();
        assert!(luma(1) > luma(10) && luma(10) > luma(100) && luma(100) > luma(126));
    }

    #[test]
    fn the_sides_get_their_own_picture_when_there_is_one() {
        let strip = Picture { key: "stone".into(), size: [1024, 256], alpha: false };
        let side = Picture { key: "stone#side".into(), size: [1024, 128], alpha: false };
        let look = WallLook { width: 0.25, strip: Some(strip), side: Some(side), color: [0; 3] };
        let st = Storey { floor: None, walls: vec![vec![[0.0, 1.0], [2.0, 1.0]]], low: Vec::new(), bars: Vec::new(), openings: Vec::new(), gaps: Vec::new(), look, ground: Ground::default(), roofs: Vec::new(), cover: None, caps: Vec::new() };
        let s = build([4.0, 4.0], &[st]);
        let walls = s.nodes.iter().find(|n| n.part == Part::Wall).unwrap();
        assert_eq!(walls.prims.len(), 2);
        let (top, sides) = (&walls.prims[0], &walls.prims[1]);
        assert!(top.1.v.iter().all(|v| v.n == [0.0, 1.0, 0.0]), "верх — только верх");
        assert!(sides.1.v.iter().all(|v| v.n[1] == 0.0), "бока и торцы");
        assert_eq!(s.materials[sides.0].look, Look::Picture(1));
        // Бок: по высоте повтор через полклетки, по длине — в пропорции своей картинки (8 : 1).
        let umax = sides.1.v.iter().map(|v| v.uv[0]).fold(f32::MIN, f32::max);
        assert!((umax - 2.0 / (0.5 * 8.0)).abs() < 1e-5, "{umax}");
    }

    #[test]
    fn the_wall_strip_lies_along_the_top_like_on_the_2d_map() {
        let look = WallLook { width: 0.25, strip: Some(Picture { key: "stone".into(), size: [1024, 256], alpha: false }), side: None, color: [0; 3] };
        let st = Storey { floor: None, walls: vec![vec![[0.0, 1.0], [2.0, 1.0]]], low: Vec::new(), bars: Vec::new(), openings: Vec::new(), gaps: Vec::new(), look, ground: Ground::default(), roofs: Vec::new(), cover: None, caps: Vec::new() };
        let s = build([4.0, 4.0], &[st]);
        let walls = s.nodes.iter().find(|n| n.part == Part::Wall).unwrap();
        let m = &walls.prims[0].1;
        // Верх: полоса высотой в толщину (0,25) и длиной в четыре толщины — на 2 клетки два повтора.
        let top: Vec<&Vertex> = m.v.iter().filter(|v| v.n == [0.0, 1.0, 0.0]).collect();
        let umax = top.iter().map(|v| v.uv[0]).fold(f32::MIN, f32::max);
        assert!((umax - 2.0).abs() < 1e-5, "{umax}");
        assert!(top.iter().all(|v| v.uv[1] == 0.0 || v.uv[1] == 1.0));
        assert!(s.materials[walls.prims[0].0].repeat);
    }

    #[test]
    fn a_block_stands_on_the_floor_and_wears_the_floor_picture_on_top() {
        let mut st = storey(Vec::new(), Vec::new());
        st.ground.blocks.push(Block { poly: vec![[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]], base: 0.0, top: Top::Flat(0.6), side: [90, 90, 90], skin: None, face: None });
        let s = build([4.0, 4.0], &[st]);
        let floor_mat = s.nodes.iter().find(|n| n.name == "floor_1").unwrap().prims[0].0;
        let g = s.nodes.iter().find(|n| n.name == "ground_1").unwrap();
        let top = &g.prims.iter().find(|(m, _)| *m == floor_mat).unwrap().1;
        assert!(top.v.iter().all(|v| (v.p[1] - 0.6).abs() < 1e-6 && (v.uv[0] - v.p[0] / 4.0).abs() < 1e-6 && (v.uv[1] - v.p[2] / 4.0).abs() < 1e-6));
        assert!(faces_follow_normals(top));
        let sides = &g.prims.iter().find(|(m, _)| *m != floor_mat).unwrap().1;
        assert_eq!(sides.idx.len(), 4 * 6);
        assert!(faces_follow_normals(sides));
        // Бока смотрят наружу.
        assert!(sides.v.iter().all(|v| (v.p[0] - 2.0) * v.n[0] + (v.p[2] - 1.5) * v.n[2] > 0.0));
    }

    #[test]
    fn a_wall_over_a_deep_pit_hangs_with_a_sole() {
        // Яма в клетку глубиной посередине стены 0..8; фундамент — 0,4 клетки.
        let field = |f: &dyn Fn(f32) -> f32| Field { w: 17, h: 9, step: 0.5, data: (0..17 * 9).map(|k| f((k % 17) as f32 * 0.5)).collect() };
        let pit = |x: f32| if (3.0..=5.0).contains(&x) { 1.0 } else { 0.0 };
        let mut st = storey(vec![vec![[0.0, 2.0], [8.0, 2.0]]], Vec::new());
        st.ground.relief = Some(field(&|x| -pit(x)));
        st.ground.stand = Some(Stand { base: field(&|_| 0.0), sole: field(&|x| pit(x) * 0.4) });
        let faces = |st: &Storey| {
            let s = build([8.0, 4.0], std::slice::from_ref(st));
            let mut all = Mesh::default();
            for (_, m) in &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims {
                assert!(faces_follow_normals(m));
                append(&mut all, m.clone());
            }
            all
        };
        let m = faces(&st);
        let ys = |x: f32| m.v.iter().filter(|v| (v.p[0] - x).abs() < 1e-4).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.p[1]), hi.max(v.p[1])));
        assert_eq!(ys(1.0), (0.0, STOREY));
        assert_eq!(ys(4.0), (-0.4, STOREY), "верх ровный, низ — на фундаменте");
        let sole: Vec<f32> = m.v.iter().filter(|v| v.n[1] < -0.5).map(|v| v.p[0]).collect();
        assert!(!sole.is_empty() && sole.iter().all(|x| (2.5..=5.5).contains(x)), "подошва — только над ямой: {sole:?}");
        // Мелкая яма: стена достаёт до дна, снизу её не видно.
        st.ground.relief = Some(field(&|x| -pit(x) * 0.3));
        st.ground.stand = Some(Stand { base: field(&|_| 0.0), sole: field(&|x| pit(x) * 0.3) });
        assert!(faces(&st).v.iter().all(|v| v.n[1] > -0.5));
    }

    #[test]
    fn on_relief_the_floor_follows_the_ground_and_walls_stand_on_it() {
        // Земля поднимается к востоку на четверть клетки на клетку.
        let f = Field { w: 5, h: 5, step: 1.0, data: (0..25).map(|k| (k % 5) as f32 * 0.25).collect() };
        let mut st = storey(vec![vec![[0.0, 2.0], [4.0, 2.0]]], Vec::new());
        st.ground.relief = Some(f);
        let s = build([4.0, 4.0], &[st]);
        let floor = &s.nodes.iter().find(|n| n.name == "floor_1").unwrap().prims[0].1;
        assert_eq!(floor.v.len(), 25);
        assert!(faces_follow_normals(floor));
        let walls = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        let span = |x: f32| walls.v.iter().filter(|v| (v.p[0] - x).abs() < 1e-4).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.p[1]), hi.max(v.p[1])));
        assert_eq!(span(0.0), (0.0, STOREY));
        assert_eq!(span(4.0), (1.0, 1.0 + STOREY));
        assert!((Ground { relief: s_field(), blocks: Vec::new(), cliff: None, stand: None }.at([2.0, 1.0]) - 0.5).abs() < 1e-6);
    }

    fn s_field() -> Option<Field> {
        Some(Field { w: 5, h: 5, step: 1.0, data: (0..25).map(|k| (k % 5) as f32 * 0.25).collect() })
    }

    #[test]
    fn under_a_roof_on_a_slope_walls_end_level_at_its_eave() {
        // Дом 0..3 по x на склоне к востоку (0,25 на клетку), крыша со свесом 0,25; стена сада — вне.
        let mut st = storey(vec![vec![[0.0, 1.0], [3.0, 1.0], [3.0, 3.0], [0.0, 3.0], [0.0, 1.0]], vec![[3.0, 3.5], [4.0, 3.5]]], Vec::new());
        st.ground.relief = s_field();
        let poly = vec![[-0.25, 0.75], [3.25, 0.75], [3.25, 3.25], [-0.25, 3.25]];
        let eave = eave_over(&st.ground, &poly);
        assert!((eave - (STOREY + 0.8125)).abs() < 1e-4, "свес — над самой высокой землёй под крышей: {eave}");
        st.caps = vec![Cap { poly, eave }];
        let s = build([4.0, 4.0], &[st]);
        let walls = &s.nodes.iter().find(|n| n.part == Part::Wall).unwrap().prims[0].1;
        let tops = |inside: bool| walls.v.iter().filter(|v| v.p[1] > 1.0 && (v.p[2] < 3.3) == inside).map(|v| v.p[1]).fold((f32::MAX, f32::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
        let (lo, hi) = tops(true);
        assert!((hi - eave).abs() < 1e-4 && (lo - eave).abs() < 1e-4, "верх дома ровный, на свесе: {lo}..{hi}");
        // Низ — по земле: на западе на нуле, на востоке выше.
        assert!(walls.v.iter().any(|v| v.p[1].abs() < 1e-4) && walls.v.iter().any(|v| (v.p[1] - 0.75).abs() < 1e-4));
        // Стена сада не под крышей — верх по земле.
        let (glo, ghi) = tops(false);
        assert!((glo - (STOREY + 0.75)).abs() < 1e-4 && (ghi - (STOREY + 1.0)).abs() < 1e-4, "{glo}..{ghi}");
        // Без рельефа свес — просто верх стен.
        assert_eq!(eave_over(&Ground::default(), &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]), STOREY);
    }

    #[test]
    fn a_roof_for_its_own_tile_fills_the_picture_frame_from_zero_up() {
        let r = crate::map::Roof::new([1.0, 1.0], [5.0, 4.0], crate::map::RoofShape::Gable, "x".into());
        let roof = crate::roof3d::rect(&r, STOREY, 0.0, Picture { key: "roof".into(), size: [10, 10], alpha: true }, [0.5, 0.5, 5.0, 4.0]);
        let (scene, [lo, hi]) = roof_scene(&roof).unwrap();
        let [a, b] = scene.bounds().unwrap();
        assert!((a[0] + 2.5).abs() < 1e-4 && (b[0] - 2.5).abs() < 1e-4 && (a[2] + 2.0).abs() < 1e-4 && (b[2] - 2.0).abs() < 1e-4, "{a:?} {b:?}");
        assert!(a[1].abs() < 1e-6 && (b[1] - (hi[1] - lo[1])).abs() < 1e-5);
        // Свес ниже верха стен, конёк выше.
        assert!(lo[1] < STOREY && hi[1] > STOREY);
    }
}
