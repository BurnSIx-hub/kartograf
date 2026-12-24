//! Мир для модуля Boundless (SweetyHake, Foundry v14): огромная карта одной сценой,
//! которую модуль подгружает по частям. Формат — по исходникам Boundless 1.1.0–1.1.2
//! (документа нет):
//!
//! - пирамида плиток `{z}/{x}_{y}.webp`: на уровне `z` мир — 2^z × 2^z плиток по
//!   `tilePx` точек; модуль берёт уровень по масштабу (`⌈log2(worldPx·scale/tilePx)⌉`);
//! - вторая пирамида той же сетки — стены поверх фишек (1.1.2): `foregroundPyramidBaseUrl`,
//!   `foregroundMaxZoomZ`, `foregroundTiles` `{"z": ["x_y", …]}` — какие плитки есть
//!   (прозрачных нет); модуль кладёт их на верх этажа, под крыши;
//! - манифест уровня: `worldPx`, `tilePx`, `maxZoomZ`, `simGrid` × `simGrid` секторов по
//!   `simSectorPx`; в секторе `"sx_sy"` — стены `w` `[x1, y1, x2, y2, move, sight, light,
//!   sound, dir]`, двери `d` `[x1, y1, x2, y2, door, ds]`, свет `l` `[x, y, dim, bright,
//!   color, alpha, anim]`, звуки `s`, номера тайлов `t` и домов `o`;
//! - дом-оверлей `{cx, cy, w, h, rot, roof}`: крышу модуль кладёт сам и открывает у фишки
//!   (1.1.0 — с уровня z5, 1.1.1+ — с масштаба [`ROOF_SCALE`]); ниже уровня
//!   [`World::roof_z`] крыши запечены в плитки;
//! - сцена: размер мира, флаг `boundless` `{enabled, manifestUrl}`.
//!
//! Мир собирается из обычной выгрузки: картинка пола со стенами, картинка стен, файлы
//! крыш и сцена JSON со стенами, светом и тайлами.

use serde_json::{Value, json};

/// Уровень, с которого Boundless ставит мебель домов при любом масштабе от 0,45
/// (`zOffset + 5`), и наименьший верх мира: в 1.1.0 с него же клались крыши.
pub const ROOF_Z: u32 = 5;

/// С этого масштаба (при клетке 100 точек) Boundless 1.1.1+ кладёт крыши домов сам
/// (`_shouldMountRoofs`: `scale · клетка / 100 ≥ 0,24`) — от уровня пирамиды это уже не зависит.
pub const ROOF_SCALE: f64 = 0.24;

/// При отдалении Boundless (1.3.3) держит крыши и горящие под ними лампы чуть дольше — до этого
/// масштаба (`_shouldMountRoofs`).
pub const LAMP_SCALE: f64 = 0.21;

/// Сторона маски крыш всего мира: Boundless растягивает её на мир и по ней гасит свет
/// под крышами издалека. Своей у него — по прямоугольникам домов, у Картографа крыши любой формы.
pub const ROOF_MASK: u32 = 2048;

/// Маска крыш мира: белое там, где крыша, по прозрачности её картинки.
pub struct RoofMask {
    img: image::RgbaImage,
    scale: f64,
    any: bool,
}

impl RoofMask {
    pub fn new(world: &World) -> Self {
        Self { img: image::RgbaImage::new(ROOF_MASK, ROOF_MASK), scale: ROOF_MASK as f64 / world.side as f64, any: false }
    }

    /// Крыша куска: середина — в точках куска, `offset` — начало куска в мире.
    pub fn add(&mut self, roof: &BakedRoof, offset: [f64; 2]) {
        let s = self.scale;
        let (w, h) = ((roof.size[0] * s).round().max(1.0) as u32, (roof.size[1] * s).round().max(1.0) as u32);
        let pic = image::imageops::resize(&roof.image, w, h, image::imageops::FilterType::Triangle);
        let (x0, y0) = (((roof.center[0] + offset[0]) * s - w as f64 / 2.0).round() as i64, ((roof.center[1] + offset[1]) * s - h as f64 / 2.0).round() as i64);
        for (x, y, p) in pic.enumerate_pixels() {
            let (gx, gy) = (x0 + x as i64, y0 + y as i64);
            if gx < 0 || gy < 0 || gx >= ROOF_MASK as i64 || gy >= ROOF_MASK as i64 || p[3] == 0 {
                continue;
            }
            let q = self.img.get_pixel_mut(gx as u32, gy as u32);
            *q = image::Rgba([255, 255, 255, q[3].max(p[3])]);
            self.any = true;
        }
    }

    /// Картинка маски; крыш нет — `None`.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        self.any.then(|| webp(&self.img))
    }
}

/// Наибольшая сторона куска мира, что снимается за раз, в точках: кусок — обычный
/// район выгрузки, со всеми слоями в памяти (около гигабайта).
pub const CHUNK_PX: u32 = 8192;

/// Размеры мира: сторона (плитка × 2^maxZoomZ, карта — в левом верхнем углу), плитка
/// (целое число клеток), верхний уровень пирамиды, сетка секторов, уровень кусков (на
/// `chunk_z` кусок — одна плитка, выше он режется сам, ниже — плитки собираются с диска)
/// и уровень крыш: ниже `roof_z` крыши запечены в плитки, с него — их кладёт Boundless,
/// а стены лежат ещё и второй пирамидой, поверх фишек.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct World {
    pub side: u32,
    pub tile: u32,
    pub max_z: u32,
    pub sim: u32,
    pub sector: u32,
    pub cell_px: u32,
    pub chunk_z: u32,
    pub roof_z: u32,
}

impl World {
    /// Мир под картинку `w`×`h` точек при `px` точках на клетку. Сектор — около 25 клеток.
    pub fn new(w: u32, h: u32, px: u32) -> Self {
        let need = w.max(h).max(1);
        let px = px.max(1);
        // Плитка — около 1/32 стороны: тогда верхний уровень — z5, и крыши открываются
        // вблизи («Иерихон_2», 6000 точек: плитка 512 дала бы z4 — крыши запечены
        // навсегда). Целым числом клеток — тогда куски мира кончаются на границе клеток.
        let target = (need / 32).clamp(128, 1024);
        let tile = ((target as f64 / px as f64).round() as u32).max(1) * px;
        // Маленькая карта (меньше ~40 клеток) уровня z5 не набрала бы: дома Boundless ставит с z5,
        // мебель под крышами — тоже, и её не было бы совсем. Такой мир достраивается пустыми плитками.
        let mut max_z = 0;
        while tile << max_z < need || max_z < ROOF_Z {
            max_z += 1;
        }
        let side = tile << max_z;
        let sim = side.div_ceil(px * 25).max(1);
        let mut c = 0;
        while c < max_z && tile << (c + 1) <= CHUNK_PX {
            c += 1;
        }
        Self { side, tile, max_z, sim, sector: side.div_ceil(sim), cell_px: px, chunk_z: max_z - c, roof_z: roof_level(max_z, px) }
    }

    /// С какого уровня пирамиды под мебелью домов уже нет запечённой крыши: не ниже
    /// [`ROOF_Z`] (так мебель ставит сам Boundless) и уровня крыш.
    pub fn inside_z(&self) -> u32 {
        self.roof_z.max(ROOF_Z)
    }

    /// С какого уровня стоит крыша нижнего этажа, видная сверху: она держит свет ламп своего дома, и нужна,
    /// пока они горят, — иначе лампа светит на крышу, запечённую в плитки. Издали Boundless гасит лампы
    /// домов, только если у открытого этажа есть свои крыши (`own`): ниже [`LAMP_SCALE`]. Нет — горят всегда.
    pub fn lid_z(&self, own: bool) -> u32 {
        if !own {
            return 0;
        }
        let z = (self.max_z as f64 + (LAMP_SCALE * 100.0 / self.cell_px as f64).log2() - 1e-9).ceil();
        z.clamp(0.0, self.roof_z as f64) as u32
    }

    /// Сторона куска в точках.
    pub fn chunk_px(&self) -> u32 {
        self.tile << (self.max_z - self.chunk_z)
    }

    /// Сторона куска в клетках.
    pub fn chunk_cells(&self) -> u32 {
        self.chunk_px() / self.cell_px
    }

    fn sector_of(&self, x: f64, y: f64) -> (u32, u32) {
        let k = |v: f64| ((v.max(0.0) / self.sector as f64) as u32).min(self.sim - 1);
        (k(x), k(y))
    }

    /// Секторы, которые задевает картинка с серединой `at` (поворот — градусы). Boundless берёт
    /// тайлы и крыши только из видимых секторов: широкая, записанная в один сектор середины,
    /// пропадала, когда смотришь на её край.
    fn sectors_under(&self, at: [f64; 2], [w, h]: [f64; 2], rot: f64) -> std::collections::BTreeSet<(u32, u32)> {
        let (sin, cos) = rot.to_radians().sin_cos();
        let (rx, ry) = ((w * cos).abs() / 2.0 + (h * sin).abs() / 2.0, (w * sin).abs() / 2.0 + (h * cos).abs() / 2.0);
        let (a, b) = (self.sector_of(at[0] - rx, at[1] - ry), self.sector_of(at[0] + rx, at[1] + ry));
        (a.1..=b.1).flat_map(|sy| (a.0..=b.0).map(move |sx| (sx, sy))).collect()
    }
}

/// Уровень крыш мира: первый уровень пирамиды, который Boundless 1.1.1+ показывает только при
/// масштабе от [`ROOF_SCALE`], то есть уже со своими крышами. Уровень `z = ⌈log2(2^max_z · s)⌉`
/// виден при `s ∈ (2^(z−1−max_z), 2^(z−max_z)]`, порог при клетке `px` точек — `0,24 · 100 / px`.
/// Ниже — крыши запечены: там их Boundless не кладёт. Совпадали бы с z5 только у мира z0–z6:
/// у «Иерихона_2» (z0–z5) при масштабе 0,26–0,47 стояли и запечённые крыши, и его.
fn roof_level(max_z: u32, px: u32) -> u32 {
    let need = ROOF_SCALE * 100.0 / px.max(1) as f64;
    let z = (max_z as f64 + 1.0 + need.log2() - 1e-9).ceil();
    z.clamp(0.0, max_z as f64) as u32
}

/// Отрезок, обрезанный по прямоугольнику (Лианг — Барски); ничего не осталось — `None`.
fn clip(p: [f64; 2], q: [f64; 2], r: [f64; 4]) -> Option<([f64; 2], [f64; 2])> {
    let d = [q[0] - p[0], q[1] - p[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (num, den) in [(p[0] - r[0], -d[0]), (r[2] - p[0], d[0]), (p[1] - r[1], -d[1]), (r[3] - p[1], d[1])] {
        if den.abs() < 1e-12 {
            if num < 0.0 {
                return None;
            }
        } else {
            let t = num / den;
            if den < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 < t1 - 1e-9).then(|| ([p[0] + d[0] * t0, p[1] + d[1] * t0], [p[0] + d[0] * t1, p[1] + d[1] * t1]))
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Якорь едущего тайла: `[x, y, anchorX, anchorY]`. Boundless (1.3.3, `getVirtualTileBounds`)
/// снимает тайл, когда за экраном круг вокруг его якоря, а радиус — диагональ картинки на долю до её
/// дальнего края. С якорем посередине вагонетка пропадала, едва её начало уходило за экран. Якорь
/// ставится у пути, за картинкой, — так, чтобы круг накрыл весь путь `path` с полудиагональю тайла и
/// был поменьше; «Wild Canvas» возвращает его в середину, когда меш встал. `size` — со знаком
/// отражения, `c` — середина тайла. Пути хватает и обычного круга — `None`.
fn far_anchor(c: [f64; 2], size: [f64; 2], rot: f64, path: &[[f64; 2]]) -> Option<[f64; 4]> {
    let (w, h) = (size[0].abs(), size[1].abs());
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let diag = w.hypot(h);
    let reach = |p: [f64; 2]| path.iter().map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(0.0, f64::max) + diag / 2.0;
    let far = reach(c);
    if far <= diag / 2.0 + 1.0 {
        return None;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let mut best: Option<(f64, [f64; 4])> = None;
    for a in 0..72 {
        let (dy, dx) = (a as f64 * std::f64::consts::PI / 36.0).sin_cos();
        for k in 1..=120 {
            let d = far * 3.0 * k as f64 / 120.0;
            let (u, v) = (d * (dx * cos + dy * sin), d * (dy * cos - dx * sin));
            let out = (u.abs() / w).max(v.abs() / h);
            let radius = diag * (0.5 + out);
            // Якорь внутри картинки «Wild Canvas» считает обычным и не возвращает.
            if out <= 0.5 || best.is_some_and(|b| b.0 <= radius) {
                continue;
            }
            let p = [c[0] + d * dx, c[1] + d * dy];
            if radius >= reach(p) {
                best = Some((radius, [p[0], p[1], 0.5 + u / size[0], 0.5 + v / size[1]]));
            }
        }
    }
    best.map(|b| b.1)
}

/// Крыша ли тайл сцены: у Картографа крыша — поверхность (`occlusion.modes` с 2).
pub fn is_roof(tile: &Value) -> bool {
    tile["occlusion"]["modes"].as_array().is_some_and(|m| m.iter().any(|v| v.as_u64() == Some(2)))
}

/// Манифест уровня из сцены JSON обычной выгрузки. `pyramid` — путь к пирамиде от
/// данных Foundry.
pub fn manifest(scene: &Value, world: &World, pyramid: &str) -> Value {
    let mut sectors: std::collections::BTreeMap<(u32, u32), serde_json::Map<String, Value>> = Default::default();
    let mut push = |s: (u32, u32), key: &str, v: Value| {
        sectors.entry(s).or_default().entry(key.to_owned()).or_insert_with(|| json!([])).as_array_mut().unwrap().push(v);
    };
    let num = |v: &Value, d: f64| v.as_f64().unwrap_or(d);
    // Стены — по секторам, длинная режется на куски: модуль берёт стены секторов вокруг фишки.
    for w in scene["walls"].as_array().into_iter().flatten() {
        let c: Vec<f64> = w["c"].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
        if c.len() != 4 {
            continue;
        }
        let door = w["door"].as_u64().unwrap_or(0);
        if door > 0 {
            let s = world.sector_of((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
            push(s, "d", json!([c[0], c[1], c[2], c[3], door, w["ds"].as_u64().unwrap_or(0)]));
            continue;
        }
        let tail = [num(&w["move"], 20.0), num(&w["sight"], 20.0), num(&w["light"], 20.0), num(&w["sound"], 20.0), num(&w["dir"], 0.0)];
        let (a, b) = world.sector_of(c[0].min(c[2]), c[1].min(c[3]));
        let (e, f) = world.sector_of(c[0].max(c[2]), c[1].max(c[3]));
        for sy in b..=f {
            for sx in a..=e {
                let sz = world.sector as f64;
                let rect = [sx as f64 * sz, sy as f64 * sz, (sx + 1) as f64 * sz, (sy + 1) as f64 * sz];
                if let Some((p, q)) = clip([c[0], c[1]], [c[2], c[3]], rect) {
                    let mut row = vec![r1(p[0]), r1(p[1]), r1(q[0]), r1(q[1])];
                    row.extend(tail);
                    push((sx, sy), "w", json!(row));
                }
            }
        }
    }
    for l in scene["lights"].as_array().into_iter().flatten() {
        let c = &l["config"];
        let (x, y) = (num(&l["x"], 0.0), num(&l["y"], 0.0));
        let mut tuple = vec![json!(x), json!(y), json!(num(&c["dim"], 0.0)), json!(num(&c["bright"], 0.0)), c["color"].clone(), json!(num(&c["alpha"], 0.5)), json!(c["animation"]["type"].as_str().unwrap_or(""))];
        // Скорость и сила анимации, окраска, затухание, яркость: Boundless 1.1.0 из записи берёт только
        // вид анимации (скорость и сила у него всегда 3). Девятое поле — объект, как у его собственной
        // запекалки (высота восьмым, `null` — по умолчанию); живые огни по нему доводит «Wild Canvas».
        let mut extra = serde_json::Map::new();
        for (k, v) in [("speed", &c["animation"]["speed"]), ("intensity", &c["animation"]["intensity"]), ("coloration", &c["coloration"]), ("attenuation", &c["attenuation"]), ("luminosity", &c["luminosity"])] {
            if v.is_number() {
                extra.insert(k.into(), v.clone());
            }
        }
        if !extra.is_empty() {
            tuple.push(Value::Null);
            tuple.push(Value::Object(extra));
        }
        push(world.sector_of(x, y), "l", Value::Array(tuple));
    }
    for s in scene["sounds"].as_array().into_iter().flatten() {
        let (x, y) = (num(&s["x"], 0.0), num(&s["y"], 0.0));
        push(
            world.sector_of(x, y),
            "s",
            json!([x, y, num(&s["radius"], 20.0), s["path"], num(&s["volume"], 0.6), s["walls"].as_bool().unwrap_or(true), s["easing"].as_bool().unwrap_or(true), num(&s["darkness"]["min"], 0.0), num(&s["darkness"]["max"], 1.0)]),
        );
    }
    // Тайлы и крыши. У Foundry 14 x, y тайла — середина; у Boundless тайл без anchor —
    // от левого верхнего угла, дом — от середины.
    let mut tiles = Vec::new();
    let mut overlays = serde_json::Map::new();
    let all: Vec<&Value> = scene["tiles"].as_array().into_iter().flatten().collect();
    // Рамки крыш (Foundry 14: середина и размер): что под крышей, ниже уровня крыш не видно.
    let roof_rects: Vec<[f64; 4]> = all.iter().filter(|t| is_roof(t)).map(|t| [num(&t["x"], 0.0), num(&t["y"], 0.0), num(&t["width"], 0.0), num(&t["height"], 0.0)]).collect();
    let under_roof = |x: f64, y: f64| roof_rects.iter().any(|r| (x - r[0]).abs() <= r[2] / 2.0 && (y - r[1]).abs() <= r[3] / 2.0);
    for t in all {
        let (x, y, w, h) = (num(&t["x"], 0.0), num(&t["y"], 0.0), num(&t["width"], 0.0), num(&t["height"], 0.0));
        let src = t["texture"]["src"].clone();
        let rot = num(&t["rotation"], 0.0);
        if is_roof(t) {
            let id = overlays.len();
            let mut ov = json!({"cx": x, "cy": y, "w": w, "h": h, "rot": rot, "roof": src});
            if t["flags"].is_object() {
                ov["flags"] = t["flags"].clone();
            }
            overlays.insert(id.to_string(), ov);
            for s in world.sectors_under([x, y], [w, h], rot) {
                push(s, "o", json!(id));
            }
            continue;
        }
        let id = tiles.len();
        let mut tile = json!({
            "src": src, "x": x - w / 2.0, "y": y - h / 2.0, "w": w, "h": h, "rot": rot,
            "elevation": num(&t["elevation"], 0.0), "sort": num(&t["sort"], 0.0),
            "occlusionMode": t["occlusion"]["modes"].clone(), "occludedAlpha": num(&t["occlusion"]["alpha"], 0.0),
            "restrictsLight": t["restrictions"]["light"].as_bool().unwrap_or(false), "restrictsWeather": t["restrictions"]["weather"].as_bool().unwrap_or(false)
        });
        // Флаги Wild Canvas: крона качается, гамак ходит, дирижабль парит.
        if t["flags"].is_object() {
            tile["flags"] = t["flags"].clone();
        }
        // Подкрашенный предмет: цвет Boundless кладёт сам. Отражения он не знает — отражённое
        // Картограф для него кладёт своей картинкой (`app::exporting`), а механизм,
        // ветроуказатель и колонку — с `scaleX` −1: их меш отражает «Wild Canvas».
        if let Some(tint) = t["texture"]["tint"].as_str() {
            tile["tint"] = json!(tint);
        }
        if num(&t["texture"]["scaleX"], 1.0) < 0.0 {
            tile["scaleX"] = json!(-1);
        }
        // Мебель в доме: ниже уровня крыш крыша запечена в плитки, и тайл лёг бы поверх неё.
        if under_roof(x, y) {
            tile["minZ"] = json!(world.inside_z());
        }
        // Секторы, где тайл бывает: стоит — под собой, едет по рельсам — ещё и все вдоль пути. Из прочих
        // Boundless его не берёт, и вагонетка пропадала на полпути.
        let mut at = world.sectors_under([x, y], [w, h], rot);
        let path: Vec<[f64; 2]> = t["flags"][crate::export::LIVE_MODULE]["rail"]["path"].as_array().into_iter().flatten().filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?])).collect();
        if path.len() > 1 {
            let flip = if tile["scaleX"].is_number() { -1.0 } else { 1.0 };
            if let Some([ax, ay, u, v]) = far_anchor([x, y], [w * flip, h], rot, &path) {
                let fine = |v: f64| (v * 1e6).round() / 1e6;
                (tile["x"], tile["y"]) = (json!(fine(ax)), json!(fine(ay)));
                (tile["anchorX"], tile["anchorY"]) = (json!(fine(u)), json!(fine(v)));
            }
            let m = w.hypot(h) / 2.0;
            let sz = world.sector as f64;
            for s in path.windows(2) {
                let (a, b) = (world.sector_of(s[0][0].min(s[1][0]) - m, s[0][1].min(s[1][1]) - m), world.sector_of(s[0][0].max(s[1][0]) + m, s[0][1].max(s[1][1]) + m));
                for sy in a.1..=b.1 {
                    for sx in a.0..=b.0 {
                        let rect = [sx as f64 * sz - m, sy as f64 * sz - m, (sx + 1) as f64 * sz + m, (sy + 1) as f64 * sz + m];
                        if clip(s[0], s[1], rect).is_some() {
                            at.insert((sx, sy));
                        }
                    }
                }
            }
        }
        tiles.push(tile);
        for s in at {
            push(s, "t", json!(id));
        }
    }
    // Крыши этажей ниже, видные отсюда ([`show_roofs_above`]): тайлом этого этажа. Ниже уровня крыш
    // они запечены в плитки своего этажа, и тайл ложится поверх такой же картинки — ради света ламп.
    let lid_z = world.lid_z(!overlays.is_empty());
    for t in scene["above"].as_array().into_iter().flatten() {
        let (x, y, w, h, rot) = (num(&t["x"], 0.0), num(&t["y"], 0.0), num(&t["width"], 0.0), num(&t["height"], 0.0), num(&t["rotation"], 0.0));
        let id = tiles.len();
        let mut tile = json!({
            "src": t["texture"]["src"], "x": x - w / 2.0, "y": y - h / 2.0, "w": w, "h": h, "rot": rot,
            "elevation": num(&t["elevation"], 0.0), "sort": num(&t["sort"], 0.0), "minZ": lid_z,
            "occlusionMode": t["occlusion"]["modes"], "occludedAlpha": num(&t["occlusion"]["alpha"], 0.0),
            "restrictsLight": t["restrictions"]["light"].as_bool().unwrap_or(false), "restrictsWeather": t["restrictions"]["weather"].as_bool().unwrap_or(false)
        });
        if t["flags"].is_object() {
            tile["flags"] = t["flags"].clone();
        }
        tiles.push(tile);
        for s in world.sectors_under([x, y], [w, h], rot) {
            push(s, "t", json!(id));
        }
    }
    let sectors: serde_json::Map<String, Value> = sectors.into_iter().map(|((x, y), v)| (format!("{x}_{y}"), Value::Object(v))).collect();
    json!({
        "worldPx": world.side, "tilePx": world.tile, "maxZoomZ": world.max_z,
        "simGrid": world.sim, "simSectorPx": world.sector,
        "pyramidBaseUrl": pyramid,
        "bounds": {"x": 0, "y": 0, "w": world.side, "h": world.side},
        "sectors": sectors, "overlays": overlays, "tiles": tiles
    })
}

/// Сцена для Boundless: размер мира, сетка и свет сцены выгрузки, флаг модуля. Стен,
/// света и тайлов в ней нет — их подгружает модуль из манифеста.
///
/// Многоэтажная (`scene["levels"]` — уровни Foundry 14 из выгрузки): у каждого уровня свой
/// манифест в `flags.boundless.manifestUrl`, картинок уровня нет — их даёт пирамида.
///
/// `live` — области (вода, звуки мест, потолки, переходы между этажами) и флаги сцены обычной
/// выгрузки всей карты: Wild Canvas оживляет их и в сцене Boundless; оттуда же погода, свет и этажи
/// (что сквозь этаж видно, решает вся карта: в одном куске пол бывает сплошным, а в другом — нет).
///
/// `_stats` — как у обычной выгрузки: файл без версии ядро при обновлении сцены мигрирует как старый,
/// собирает этаж заново, и все этажи пропадали.
pub fn scene(scene: &Value, world: &World, manifests: &[String], live: &Value) -> Value {
    let mut out = json!({
        "name": format!("{} (Boundless)", scene["name"].as_str().unwrap_or("Картограф")),
        "width": world.side, "height": world.side, "padding": 0,
        "grid": scene["grid"], "tokenVision": true,
        "environment": if live["environment"].is_object() { &live["environment"] } else { &scene["environment"] },
        "weather": live["weather"].as_str().unwrap_or_default(),
        "backgroundColor": "#000000",
        "flags": {"boundless": {"enabled": true, "manifestUrl": manifests.first()}}
    });
    if let Some(flags) = live["flags"].as_object() {
        for (k, v) in flags.iter().filter(|(k, _)| k.as_str() != "boundless") {
            out["flags"][k] = v.clone();
        }
    }
    if let Some(regions) = live["regions"].as_array().filter(|r| !r.is_empty()) {
        out["regions"] = json!(regions);
    }
    let levels = [live, scene].into_iter().find_map(|s| s["levels"].as_array().filter(|l| !l.is_empty() && l.len() == manifests.len()));
    if let Some(levels) = levels {
        let docs: Vec<Value> = levels
            .iter()
            .zip(manifests)
            .map(|(lv, url)| {
                let mut doc = json!({"_id": lv["_id"], "name": lv["name"], "elevation": lv["elevation"], "background": {"color": "#000000"}, "flags": {"boundless": {"manifestUrl": url}}});
                if !lv["visibility"].is_null() {
                    doc["visibility"] = lv["visibility"].clone();
                }
                for (k, v) in lv["flags"].as_object().into_iter().flatten() {
                    doc["flags"][k] = v.clone();
                }
                doc
            })
            .collect();
        out["levels"] = json!(docs);
        out["_stats"] = json!({"coreVersion": "14.355"});
        if !scene["initialLevel"].is_null() {
            out["initialLevel"] = scene["initialLevel"].clone();
        }
    }
    out
}

/// Вдвое меньше: среднее квадрата 2×2.
fn half(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
    let mut out = image::RgbaImage::new(w, h);
    let src = img.as_raw();
    let sw = img.width() as usize;
    let dst: &mut [u8] = &mut out;
    crate::export::par_bands(dst, w as usize * 4, |y0, band| {
        for (row, line) in band.chunks_mut(w as usize * 4).enumerate() {
            let y = (y0 + row) * 2;
            for x in 0..w as usize {
                for c in 0..4 {
                    let at = |yy: usize, xx: usize| src[(yy * sw + xx) * 4 + c] as u32;
                    line[x * 4 + c] = ((at(y, 2 * x) + at(y, 2 * x + 1) + at(y + 1, 2 * x) + at(y + 1, 2 * x + 1) + 2) / 4) as u8;
                }
            }
        }
    });
    out
}

/// Крыша для запекания: картинка, середина и размер в точках мира.
pub struct BakedRoof {
    pub image: image::RgbaImage,
    pub center: [f64; 2],
    pub size: [f64; 2],
}

fn webp(img: &image::RgbaImage) -> Vec<u8> {
    crate::export::layer_bytes(img, 88.0).0
}

/// Пустая плитка: там, где карты нет (мир — квадрат 2^z плиток), модуль всё равно её спросит.
pub fn empty_tile(world: &World) -> Vec<u8> {
    webp(&image::RgbaImage::new(world.tile, world.tile))
}

/// Плитки куска мира: уровни от `max_z` до `chunk_z`. `plain` — кусок (`chunk_px` ×
/// `chunk_px`, лишнее за картой прозрачно) без крыш, `t0` — его левая верхняя плитка на
/// `max_z`. Уровни ниже [`World::roof_z`] — с крышами. Если кусок кончается выше них
/// (`chunk_z >= roof_z`), его плитка `chunk_z` с крышами — вторым: из неё соберутся
/// нижние уровни.
pub fn chunk_tiles(plain: image::RgbaImage, roofs: &[BakedRoof], world: &World, t0: [u32; 2]) -> (Vec<(String, Vec<u8>)>, Option<Vec<u8>>) {
    let mut roofed = plain.clone();
    for roof in roofs {
        let (w, h) = (roof.size[0].round().max(1.0) as u32, roof.size[1].round().max(1.0) as u32);
        let pic = if roof.image.dimensions() == (w, h) { roof.image.clone() } else { image::imageops::resize(&roof.image, w, h, image::imageops::FilterType::Triangle) };
        image::imageops::overlay(&mut roofed, &pic, (roof.center[0] - w as f64 / 2.0).round() as i64, (roof.center[1] - h as f64 / 2.0).round() as i64);
    }
    let mut out = Vec::new();
    let (mut a, mut b) = (plain, roofed);
    for z in (world.chunk_z..=world.max_z).rev() {
        let img = if z < world.roof_z { &b } else { &a };
        let m = 1u32 << (z - world.chunk_z);
        let shift = world.max_z - z;
        let cells: Vec<(u32, u32)> = (0..m).flat_map(|y| (0..m).map(move |x| (x, y))).collect();
        let t = world.tile;
        let bytes = crate::export::par_map(&cells, |&(x, y)| Some(webp(&image::imageops::crop_imm(img, x * t, y * t, t, t).to_image())));
        for ((x, y), bytes) in cells.into_iter().zip(bytes) {
            out.push((format!("{z}/{}_{}.webp", (t0[0] >> shift) + x, (t0[1] >> shift) + y), bytes.unwrap_or_default()));
        }
        if z > world.chunk_z {
            if z > world.roof_z {
                a = half(&a);
            }
            b = half(&b);
        }
    }
    let low = (world.chunk_z >= world.roof_z).then(|| webp(&b));
    (out, low)
}

/// Уровни ниже `chunk_z` — из плиток уровня выше на диске, по четыре в одну. `pyr` —
/// пирамида, `roofed` — плитки с крышами тех уровней, что в пирамиде без них. Нет
/// плитки — прозрачная.
#[cfg(not(target_arch = "wasm32"))]
pub fn merge_down(pyr: &std::path::Path, roofed: &std::path::Path, world: &World) -> Result<(), String> {
    let t = world.tile;
    let load = |dir: &std::path::Path, z: u32, x: u32, y: u32| -> image::RgbaImage {
        std::fs::read(dir.join(z.to_string()).join(format!("{x}_{y}.webp"))).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgba8()).unwrap_or_else(|| image::RgbaImage::new(t, t))
    };
    let merge = |from: &std::path::Path, to: &std::path::Path, z: u32| -> Result<(), String> {
        let n = 1u32 << z;
        let dir = to.join(z.to_string());
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let cells: Vec<(u32, u32)> = (0..n).flat_map(|y| (0..n).map(move |x| (x, y))).collect();
        let done = crate::export::par_map(&cells, |&(x, y)| {
            let mut big = image::RgbaImage::new(2 * t, 2 * t);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                image::imageops::replace(&mut big, &load(from, z + 1, 2 * x + dx, 2 * y + dy), (dx * t) as i64, (dy * t) as i64);
            }
            std::fs::write(dir.join(format!("{x}_{y}.webp")), webp(&half(&big))).ok()
        });
        if done.iter().any(Option::is_none) { Err(format!("{}: не записалось", dir.display())) } else { Ok(()) }
    };
    for z in (0..world.chunk_z).rev() {
        if z >= world.roof_z {
            merge(pyr, pyr, z)?;
            merge(roofed, roofed, z)?;
        } else {
            merge(if z + 1 >= world.roof_z { roofed } else { pyr }, pyr, z)?;
        }
    }
    Ok(())
}

/// Есть ли в картинке хоть одна не прозрачная точка.
fn any_alpha(img: &image::RgbaImage) -> bool {
    img.as_raw().chunks_exact(4).any(|p| p[3] != 0)
}

/// Плитки стен куска для второй пирамиды (поверх фишек): уровни от `max_z` до
/// `max(chunk_z, roof_z)`, только непрозрачные. Ниже уровня крыш стены — лишь в основной
/// пирамиде: там крыши запечены, и стены легли бы поверх них. `walls` — картинка стен
/// куска (`chunk_px` × `chunk_px`), `t0` — как у [`chunk_tiles`].
pub fn chunk_wall_tiles(walls: image::RgbaImage, world: &World, t0: [u32; 2]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let low = world.chunk_z.max(world.roof_z);
    let mut img = walls;
    for z in (low..=world.max_z).rev() {
        let m = 1u32 << (z - world.chunk_z);
        let shift = world.max_z - z;
        let t = world.tile;
        let cells: Vec<(u32, u32)> = (0..m).flat_map(|y| (0..m).map(move |x| (x, y))).collect();
        let bytes = crate::export::par_map(&cells, |&(x, y)| {
            let tile = image::imageops::crop_imm(&img, x * t, y * t, t, t).to_image();
            any_alpha(&tile).then(|| webp(&tile))
        });
        for ((x, y), bytes) in cells.into_iter().zip(bytes) {
            if let Some(bytes) = bytes {
                out.push((format!("{z}/{}_{}.webp", (t0[0] >> shift) + x, (t0[1] >> shift) + y), bytes));
            }
        }
        if z > low {
            img = half(&img);
        }
    }
    out
}

/// Уровни стен от `roof_z` до `chunk_z` (не включая) — из плиток уровня выше на диске,
/// по четыре в одну. Нет ни одной из четырёх или вышла прозрачная — плитки нет.
#[cfg(not(target_arch = "wasm32"))]
pub fn merge_walls(fg: &std::path::Path, world: &World) -> Result<(), String> {
    let t = world.tile;
    let load = |z: u32, x: u32, y: u32| std::fs::read(fg.join(z.to_string()).join(format!("{x}_{y}.webp"))).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgba8());
    for z in (world.roof_z..world.chunk_z).rev() {
        let n = 1u32 << z;
        let dir = fg.join(z.to_string());
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let cells: Vec<(u32, u32)> = (0..n).flat_map(|y| (0..n).map(move |x| (x, y))).collect();
        let done = crate::export::par_map(&cells, |&(x, y)| {
            let mut big = image::RgbaImage::new(2 * t, 2 * t);
            let mut any = false;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                if let Some(part) = load(z + 1, 2 * x + dx, 2 * y + dy) {
                    image::imageops::replace(&mut big, &part, (dx * t) as i64, (dy * t) as i64);
                    any = true;
                }
            }
            let small = half(&big);
            if !any || !any_alpha(&small) {
                return Some(());
            }
            std::fs::write(dir.join(format!("{x}_{y}.webp")), webp(&small)).ok()
        });
        if done.iter().any(Option::is_none) {
            return Err(format!("{}: не записалось", dir.display()));
        }
    }
    Ok(())
}

/// Какие плитки стен есть: `{"z": ["x_y", …]}` по файлам на диске (`foregroundTiles` манифеста).
/// Плиток нет — `None`.
#[cfg(not(target_arch = "wasm32"))]
pub fn wall_index(fg: &std::path::Path, world: &World) -> Option<Value> {
    let mut out = serde_json::Map::new();
    for z in world.roof_z..=world.max_z {
        let Ok(rd) = std::fs::read_dir(fg.join(z.to_string())) else { continue };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".webp").map(str::to_owned)).collect();
        if names.is_empty() {
            continue;
        }
        names.sort();
        out.insert(z.to_string(), json!(names));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// Точки сцены во флагах Wild Canvas у тайла — дымоходы, сливы, путь по рельсам — со
/// сдвигом куска в мир. Рамка крыши (`outline`) и концы гамака — доли тайла, их не трогать.
/// Только `get_mut`: `v["ключ"]` на запись вставляет пустое значение, и у каждого тайла
/// появлялись `chimneys: null`, `rail: {path: null}`, `scuppers: null`.
fn shift_live(v: &mut Value, offset: [f64; 2]) {
    let Some(live) = v.get_mut("flags").and_then(|f| f.get_mut(crate::export::LIVE_MODULE)).and_then(Value::as_object_mut) else {
        return;
    };
    let mv = |p: &mut Value| {
        if let Some(a) = p.as_array_mut().filter(|a| a.len() >= 2) {
            a[0] = json!(a[0].as_f64().unwrap_or(0.0) + offset[0]);
            a[1] = json!(a[1].as_f64().unwrap_or(0.0) + offset[1]);
        }
    };
    for key in ["chimneys", "scuppers"] {
        for p in live.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {
            mv(p);
        }
    }
    for p in live.get_mut("rail").and_then(|r| r.get_mut("path")).and_then(Value::as_array_mut).into_iter().flatten() {
        mv(p);
    }
}

/// Данные сцен кусков в одну: сдвиг куска в мир и только своё — середина вещи в
/// `own` = `[x0, y0, x1, y1)` (у шва двух кусков стена, лампа, крыша — одна). Крыши — все
/// свои: у Картографа крыша — тайл-поверхность ([`is_roof`]).
#[derive(Default)]
pub struct Gather {
    walls: Vec<Value>,
    lights: Vec<Value>,
    sounds: Vec<Value>,
    tiles: Vec<Value>,
    /// Крыши этажей ниже, видные с этого ([`show_roofs_above`]).
    above: Vec<Value>,
}

/// Крыши, видные с этажей выше, — и этим этажам. Свои дома нижнего этажа Boundless (1.3.3,
/// `hideRoofsForUpperView`) при взгляде сверху убирает, и под ним открывались комнаты. Решает, как
/// в обычной выгрузке, видимость уровней (`levels` — уровни сцены) и пол: `hidden(этаж, рамка)` —
/// крыша почти вся под ним. Зовётся, когда собраны все куски: пол нужен целиком. Возвращает
/// спрятанные — `(этаж, крыша)`: над низкой частью такого дома нужен её кусок ([`crate::wings`]).
pub fn show_roofs_above(gather: &mut [Gather], levels: &Value, hidden: impl Fn(usize, [i64; 4]) -> bool) -> Vec<(usize, Value)> {
    let mut under = Vec::new();
    for up in 1..gather.len() {
        let sees = |k: usize| levels[up]["visibility"]["levels"].as_array().is_some_and(|v| v.contains(&levels[k]["_id"]));
        let mut seen = Vec::new();
        for (k, g) in gather.iter().enumerate().take(up) {
            if !sees(k) {
                continue;
            }
            for t in g.tiles.iter().filter(|t| is_roof(t)) {
                if hidden(up, crate::wings::frame(t)) {
                    under.push((up, t.clone()));
                } else {
                    seen.push(t.clone());
                }
            }
        }
        gather[up].above = seen;
    }
    under
}

impl Gather {
    /// `level` — id этажа: берётся то, у чего он первым в `levels` (тайл виден и с этажей
    /// выше, но лежит на своём); у карты в один этаж `levels` нет — `None`.
    pub fn add(&mut self, scene: &Value, offset: [f64; 2], own: [f64; 4], level: Option<&str>) {
        let on_level = |v: &Value| level.is_none_or(|id| v["levels"].get(0).and_then(Value::as_str).is_none_or(|first| first == id));
        let mine = |x: f64, y: f64| x >= own[0] && x < own[2] && y >= own[1] && y < own[3];
        let shift = |v: &mut Value, kx: &str, ky: &str| {
            if let Some(x) = v[kx].as_f64() {
                v[kx] = json!(x + offset[0]);
            }
            if let Some(y) = v[ky].as_f64() {
                v[ky] = json!(y + offset[1]);
            }
        };
        for w in scene["walls"].as_array().into_iter().flatten().filter(|v| on_level(v)) {
            let Some(c) = w["c"].as_array().filter(|c| c.len() == 4) else { continue };
            let c: Vec<f64> = c.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
            let c = [c[0] + offset[0], c[1] + offset[1], c[2] + offset[0], c[3] + offset[1]];
            if !mine((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0) {
                continue;
            }
            let mut w = w.clone();
            w["c"] = json!(c);
            self.walls.push(w);
        }
        for (list, out) in [(&scene["lights"], &mut self.lights), (&scene["sounds"], &mut self.sounds), (&scene["tiles"], &mut self.tiles)] {
            for v in list.as_array().into_iter().flatten().filter(|v| on_level(v)) {
                let mut v = v.clone();
                shift(&mut v, "x", "y");
                shift_live(&mut v, offset);
                if mine(v["x"].as_f64().unwrap_or(f64::NAN), v["y"].as_f64().unwrap_or(f64::NAN)) {
                    out.push(v);
                }
            }
        }
    }

    /// Кусок крыши этажа ниже — этому этажу.
    pub fn add_above(&mut self, tile: Value) {
        self.above.push(tile);
    }

    /// Собранное — сценой для [`manifest`].
    pub fn scene(&self) -> Value {
        json!({"walls": self.walls, "lights": self.lights, "sounds": self.sounds, "tiles": self.tiles, "above": self.above})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_is_a_whole_number_of_tiles_and_reaches_the_roof_level() {
        // King's Cross: 16 000 × 16 256 при 64 на клетку — плитка 8 клеток, кусок 128.
        let w = World::new(16000, 16256, 64);
        assert_eq!((w.tile, w.max_z, w.side, w.chunk_z, w.chunk_px(), w.chunk_cells()), (512, 5, 16384, 1, 8192, 128));
        assert!(w.max_z >= ROOF_Z, "крыши должны открываться");
        // «Иерихон_2»: 6000 × 4400 при 100 — плитка 2 клетки, мир одним куском.
        let j = World::new(6000, 4400, 100);
        assert_eq!((j.tile, j.max_z, j.side, j.chunk_z, j.chunk_cells()), (200, 5, 6400, 0, 64));
        // 1000×1000 при 100 — плитка 10 клеток, кусок 80 клеток (8000 точек), куски — z4.
        let big = World::new(100_000, 100_000, 100);
        assert_eq!((big.tile, big.max_z, big.side, big.chunk_z, big.chunk_cells()), (1000, 7, 128_000, 4, 80));
        assert!(big.sector * big.sim >= big.side);
        // 16×12 клеток: плитка в клетку, мир 32 клетки — z5 есть, лишнее — пустые плитки.
        let small = World::new(1600, 1200, 100);
        assert_eq!((small.tile, small.max_z, small.side, small.chunk_z), (100, ROOF_Z, 3200, 0));
    }

    #[test]
    fn roofs_are_baked_until_boundless_lays_its_own() {
        // Boundless 1.1.1+ кладёт крыши с масштаба 0,24 (при клетке 100), уровень z виден при
        // масштабе (2^(z−1−max_z), 2^(z−max_z)]: без запечённых крыш — уровни, у которых
        // и нижний край не ниже порога, а предыдущий уже заходит под него.
        let j = World::new(6000, 4400, 100);
        assert_eq!((j.max_z, j.roof_z, j.inside_z()), (5, 4, ROOF_Z), "«Иерихон_2»: z4 уже без крыш, мебель — с z5");
        let d = World::new(10000, 10000, 100);
        assert_eq!((d.max_z, d.roof_z), (6, 5), "«Осушенное дно»: как было в 1.1.0");
        let big = World::new(100_000, 100_000, 100);
        assert_eq!((big.max_z, big.roof_z, big.inside_z()), (7, 6, 6), "1000×1000: z5 при 0,125–0,25 — ещё без крыш Boundless");
        let kx = World::new(16000, 16256, 64);
        assert_eq!((kx.max_z, kx.roof_z), (5, 5), "клетка 64: порог 0,375");
        for (max_z, px) in [(5, 100), (6, 100), (7, 100), (7, 140), (5, 64), (6, 200)] {
            let z = roof_level(max_z, px);
            let low = |z: u32| 2f64.powi(z as i32 - 1 - max_z as i32) * px as f64 / 100.0;
            assert!(low(z) >= ROOF_SCALE - 1e-9, "z{z} мира z0–z{max_z} при {px} виден и без крыш Boundless");
            assert!(z == 0 || low(z - 1) < ROOF_SCALE, "z{} мира z0–z{max_z} при {px} можно было не запекать", z - 1);
        }
    }

    #[test]
    fn a_lower_roof_stands_while_the_lamps_under_it_burn() {
        // Как Boundless ведёт уровень (`_computeTargetZ`) и лампы: и то и другое помнит прежнее.
        let step = |max_z: u32, px: u32, s: f64, (z, lamps): (u32, bool)| {
            let (exact, z) = (max_z as f64 + s.log2(), z as f64);
            let mut to = exact.ceil();
            if to == z + 1.0 && exact < z + 0.08 || to == z - 1.0 && exact > z - 1.08 {
                to = z;
            }
            (to.clamp(0.0, max_z as f64) as u32, s * px as f64 / 100.0 >= if lamps { 0.21 } else { 0.24 })
        };
        let world = |max_z: u32, px: u32| World { side: 128, tile: 1, max_z, sim: 1, sector: 128, cell_px: px, chunk_z: 0, roof_z: roof_level(max_z, px) };
        for max_z in 5..=8 {
            for px in [50, 64, 70, 80, 90, 100, 120, 128, 140, 150, 160, 180, 200, 256] {
                // Все состояния — и от плавной смены масштаба, и от прыжка камеры: где лампы горят, нужна крыша.
                let (mut low, mut seen, mut todo) = (max_z, std::collections::HashSet::new(), vec![(max_z, true)]);
                while let Some(at) = todo.pop() {
                    if !seen.insert(at) {
                        continue;
                    }
                    for i in 0..=6000 {
                        let to = step(max_z, px, 2f64.powf(-i as f64 / 1000.0), at);
                        if to.1 {
                            low = low.min(to.0);
                        }
                        if !seen.contains(&to) {
                            todo.push(to);
                        }
                    }
                }
                assert_eq!(world(max_z, px).lid_z(true), low, "мир z0–z{max_z}, клетка {px}");
                assert_eq!(world(max_z, px).lid_z(false), 0, "без своих крыш лампы горят при любом масштабе");
            }
        }
        // «На ступень ниже уровня крыш» — не правило: при клетке 90 и 180 нужно на две.
        assert_eq!([100, 90, 180].map(|px| (world(6, px).roof_z, world(6, px).lid_z(true))), [(5, 4), (6, 4), (5, 3)]);
    }

    #[test]
    fn walls_over_tokens_start_at_the_roof_level_and_skip_empty_tiles() {
        // Мир одним куском, плитка 4 точки, z0–z5, крыши кладёт Boundless с z4; стена — в углу.
        let world = World { side: 128, tile: 4, max_z: 5, sim: 1, sector: 128, cell_px: 4, chunk_z: 0, roof_z: 4 };
        let mut walls = image::RgbaImage::new(128, 128);
        for x in 0..3 {
            walls.put_pixel(x, 1, image::Rgba([40, 30, 20, 255]));
        }
        let names: Vec<String> = chunk_wall_tiles(walls, &world, [0, 0]).into_iter().map(|f| f.0).collect();
        assert_eq!(names, vec!["5/0_0.webp".to_owned(), "4/0_0.webp".to_owned()], "ниже z4 крыши запечены — стен поверх них нет");
    }

    #[test]
    fn low_wall_levels_are_merged_from_chunks_and_listed() {
        // Куски — z5, плитка 8 точек, z0–z6, крыши — с z3: z6 и z5 даёт кусок, z4 и z3 — слияние.
        let world = World { side: 512, tile: 8, max_z: 6, sim: 1, sector: 512, cell_px: 8, chunk_z: 5, roof_z: 3 };
        let dir = std::env::temp_dir().join(format!("kartograf_blw_{}", std::process::id()));
        let fg = dir.join("walls");
        for (cx, cy) in [(0u32, 0u32), (3, 0)] {
            let mut walls = image::RgbaImage::new(16, 16);
            if (cx, cy) == (0, 0) {
                for x in 0..16 {
                    walls.put_pixel(x, 2, image::Rgba([40, 30, 20, 255]));
                }
            }
            for (rel, b) in chunk_wall_tiles(walls, &world, [cx * 2, cy * 2]) {
                let p = fg.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, b).unwrap();
            }
        }
        merge_walls(&fg, &world).unwrap();
        let index = wall_index(&fg, &world).expect("стены есть");
        assert_eq!(index, json!({"3": ["0_0"], "4": ["0_0"], "5": ["0_0"], "6": ["0_0", "1_0"]}), "пустой кусок плиток не дал");
        assert!(!fg.join("2").exists(), "ниже уровня крыш стен нет");
        assert!(wall_index(&dir.join("нет"), &world).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn walls_are_cut_by_sectors_and_tiles_move_to_their_corner() {
        let world = World { side: 1000, tile: 500, max_z: 1, sim: 2, sector: 500, cell_px: 100, chunk_z: 0, roof_z: 1 };
        let scene = json!({
            "walls": [
                {"c": [100, 100, 900, 100]},
                {"c": [400, 400, 450, 450], "door": 1, "ds": 0},
                {"c": [600, 600, 700, 600], "move": 20, "sight": 0, "light": 0, "sound": 10}
            ],
            "lights": [
                {"x": 700, "y": 200, "config": {"dim": 30, "bright": 15, "color": "#ffc870", "alpha": 0.35, "animation": {"type": "torch"}}},
                {"x": 300, "y": 200, "config": {"dim": 120, "bright": 60, "color": "#ffd890", "alpha": 0.5, "coloration": 2, "attenuation": 0.7, "luminosity": 0, "animation": {"type": "revolving", "speed": 3, "intensity": 6}}}
            ],
            "tiles": [
                {"x": 250, "y": 750, "width": 100, "height": 50, "rotation": 90, "texture": {"src": "k/tree.webp"}, "occlusion": {"modes": [1], "alpha": 0}},
                {"x": 800, "y": 800, "width": 200, "height": 100, "texture": {"src": "k/roof_1.webp"}, "occlusion": {"modes": [2], "alpha": 0}},
                {"x": 780, "y": 790, "width": 50, "height": 50, "texture": {"src": "k/table.webp", "tint": "#a0c0ff"}, "occlusion": {"modes": [1], "alpha": 0}},
                {"x": 150, "y": 150, "width": 100, "height": 100, "texture": {"src": "k/fan.webp", "scaleX": -1}, "occlusion": {"modes": [], "alpha": 0}}
            ]
        });
        let m = manifest(&scene, &world, "k/pyramid");
        let s = &m["sectors"];
        assert_eq!(s["0_0"]["w"][0], json!([100.0, 100.0, 500.0, 100.0, 20.0, 20.0, 20.0, 20.0, 0.0]), "стена через два сектора — двумя кусками");
        assert_eq!(s["1_0"]["w"][0], json!([500.0, 100.0, 900.0, 100.0, 20.0, 20.0, 20.0, 20.0, 0.0]));
        assert_eq!(s["0_0"]["d"][0], json!([400.0, 400.0, 450.0, 450.0, 1, 0]));
        assert_eq!(s["1_1"]["w"][0], json!([600.0, 600.0, 700.0, 600.0, 20.0, 0.0, 0.0, 10.0, 0.0]), "низкая стена — со своими свойствами");
        assert_eq!(s["1_0"]["l"][0], json!([700.0, 200.0, 30.0, 15.0, "#ffc870", 0.35, "torch"]));
        // маяк: скорость, сила и окраска — девятым полем, высота восьмым остаётся по умолчанию
        assert_eq!(
            s["0_0"]["l"][0],
            json!([300.0, 200.0, 120.0, 60.0, "#ffd890", 0.5, "revolving", null, {"speed": 3, "intensity": 6, "coloration": 2, "attenuation": 0.7, "luminosity": 0}])
        );
        assert_eq!(m["tiles"][0]["x"], 200.0);
        assert_eq!(m["tiles"][0]["y"], 725.0);
        assert_eq!(s["0_1"]["t"], json!([0]));
        assert_eq!(m["overlays"]["0"], json!({"cx": 800.0, "cy": 800.0, "w": 200.0, "h": 100.0, "rot": 0.0, "roof": "k/roof_1.webp"}));
        assert_eq!(s["1_1"]["o"], json!([0]));
        assert_eq!(m["tiles"].as_array().unwrap().len(), 3, "крыша — домом, а не тайлом");
        assert_eq!(m["tiles"][1]["minZ"], json!(ROOF_Z), "стол в доме — только с уровня крыш");
        assert!(m["tiles"][0].get("minZ").is_none(), "дерево не под крышей — видно всегда");
        assert_eq!(m["tiles"][1]["tint"], "#a0c0ff", "цвет подкрашенного предмета");
        assert!(m["tiles"][0].get("tint").is_none());
        assert_eq!(m["tiles"][2]["scaleX"], json!(-1), "отражённый механизм: меш отражает «Wild Canvas»");
        assert!(m["tiles"][0].get("scaleX").is_none() && m["tiles"][1].get("scaleX").is_none());
    }

    #[test]
    fn a_cart_is_kept_for_the_whole_track() {
        // Путь через четыре сектора, вагонетка в начале: повёрнутая, отражённая и простая.
        let world = World { side: 4000, tile: 500, max_z: 3, sim: 4, sector: 1000, cell_px: 100, chunk_z: 0, roof_z: 3 };
        let path = json!([[500, 300], [500, 2500], [900, 2900], [3300, 2900]]);
        let cart = |rot: f64, flip: f64| json!({"x": 500, "y": 300, "width": 100, "height": 160, "rotation": rot, "texture": {"src": "k/cart.webp", "scaleX": flip}, "occlusion": {"modes": []}, "flags": {"burn-living-map": {"rail": {"path": path, "lag": 0}}}});
        let scene = json!({"tiles": [cart(0.0, 1.0), cart(37.0, 1.0), cart(90.0, -1.0),
            {"x": 500, "y": 300, "width": 100, "height": 160, "texture": {"src": "k/crate.webp"}, "occlusion": {"modes": []}},
            {"x": 500, "y": 300, "width": 100, "height": 160, "texture": {"src": "k/cart.webp"}, "occlusion": {"modes": []}, "flags": {"burn-living-map": {"rail": {"path": [[500, 300], [500, 300.4]], "lag": 0}}}}]});
        let m = manifest(&scene, &world, "k/p");
        for (i, rot) in [(0usize, 0.0f64), (1, 37.0), (2, 90.0)] {
            let t = &m["tiles"][i];
            let n = |k: &str| t[k].as_f64().unwrap();
            let (w, h, sx) = (n("w"), n("h"), t["scaleX"].as_f64().unwrap_or(1.0));
            // «Wild Canvas» возвращает середину по якорю.
            let (u, v) = ((0.5 - n("anchorX")) * w * sx, (0.5 - n("anchorY")) * h);
            let (sin, cos) = rot.to_radians().sin_cos();
            let c = [n("x") + u * cos - v * sin, n("y") + u * sin + v * cos];
            assert!((c[0] - 500.0).abs() < 0.01 && (c[1] - 300.0).abs() < 0.01, "середина прежняя: {c:?}");
            assert!([n("anchorX"), n("anchorY")].iter().any(|a| !(0.0..=1.0).contains(a)), "якорь — за картинкой");
            // Круг отсечения Boundless накрывает вагонетку в любой точке пути.
            let (ax, ay) = (if sx < 0.0 { 1.0 - n("anchorX") } else { n("anchorX") }, n("anchorY"));
            let radius = w.hypot(h) * ax.max(1.0 - ax).max(ay).max(1.0 - ay);
            for p in path.as_array().unwrap() {
                let d = (p[0].as_f64().unwrap() - n("x")).hypot(p[1].as_f64().unwrap() - n("y"));
                assert!(d + w.hypot(h) / 2.0 <= radius + 0.01, "точка {p} вне круга {radius}");
            }
            assert!(radius < 4500.0, "круг — не на полмира: {radius}");
        }
        let has = |x: u32, y: u32, i: usize| m["sectors"][format!("{x}_{y}")]["t"].as_array().is_some_and(|l| l.iter().filter(|v| **v == json!(i)).count() == 1);
        for s in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (3, 2)] {
            assert!(has(s.0, s.1, 0) && has(s.0, s.1, 1), "сектор {s:?} знает вагонетку");
        }
        assert!(!has(2, 0, 0) && !has(1, 0, 0), "сектор в стороне от пути — нет");
        assert!(has(0, 0, 3) && !has(0, 1, 3), "ящик — только в своём");
        for i in [3, 4] {
            assert!(m["tiles"][i].get("anchorX").is_none(), "стоит на месте — якорь обычный");
            assert_eq!(m["tiles"][i]["x"], 450.0);
        }
    }

    #[test]
    fn what_floors_show_comes_from_the_whole_map() {
        // В первом куске пол второго этажа сплошной — этажей под ним не видно; на всей карте видны.
        let level = |id: &str, more: Value| {
            let mut l = json!({"_id": id, "name": id, "elevation": {"bottom": 0, "top": 9}});
            l.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            l
        };
        let chunk = json!({"name": "Дом", "levels": [level("L0", json!({})), level("L1", json!({}))], "initialLevel": "L1"});
        let live = json!({"levels": [level("L0", json!({"flags": {"burn-kartograf": {"indoors": true}}})), level("L1", json!({"visibility": {"levels": ["L0"]}}))]});
        let s = super::scene(&chunk, &World::new(1000, 1000, 100), &["k/a.json".into(), "k/b.json".into()], &live);
        assert_eq!(s["levels"][1]["visibility"]["levels"], json!(["L0"]));
        assert_eq!(s["levels"][0]["flags"], json!({"boundless": {"manifestUrl": "k/a.json"}, "burn-kartograf": {"indoors": true}}));
        assert_eq!(s["initialLevel"], "L1");
    }

    #[test]
    fn roofs_are_baked_below_the_roof_level_only() {
        // Мир одним куском, 6 уровней по 4 точки: z0..z4 — с крышей, z5 — без.
        let world = World { side: 128, tile: 4, max_z: 5, sim: 1, sector: 128, cell_px: 4, chunk_z: 0, roof_z: 5 };
        let plain = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 255, 255]));
        let roof = BakedRoof { image: image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])), center: [4.0, 4.0], size: [8.0, 8.0] };
        let (files, low) = chunk_tiles(plain, &[roof], &world, [0, 0]);
        assert!(low.is_none(), "кусок дошёл до z0 сам");
        assert_eq!(files.len(), (0..=5).map(|z| 1usize << (2 * z)).sum::<usize>());
        let px = |name: &str| {
            let b = &files.iter().find(|f| f.0 == format!("{name}.webp")).unwrap().1;
            image::load_from_memory(b).unwrap().to_rgba8().get_pixel(0, 0).0
        };
        assert!(px("5/0_0")[2] > 200 && px("5/0_0")[0] < 40, "z5 — без крыши: {:?}", px("5/0_0"));
        assert!(px("4/0_0")[0] > 200, "z4 — с крышей: {:?}", px("4/0_0"));
        assert!(px("0/0_0")[2] > 200, "z0 — весь мир, крыша мелкая");
    }

    #[test]
    fn low_levels_are_merged_from_chunks_with_roofs_from_their_own_chain() {
        // Плитка 8 точек (у меньшей WebP мешает цвет соседей в блоке 2×2), z0..z6, куски —
        // z5 (по 2×2 плитки z6): 32×32 куска. Крыша — в первом куске: на z5 её нет, на z4 и ниже есть.
        let world = World { side: 512, tile: 8, max_z: 6, sim: 1, sector: 512, cell_px: 8, chunk_z: 5, roof_z: 5 };
        let dir = std::env::temp_dir().join(format!("kartograf_bl_{}", std::process::id()));
        let (pyr, roofed) = (dir.join("pyr"), dir.join("roofed"));
        for cy in 0..32u32 {
            for cx in 0..32u32 {
                let plain = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 255, 255]));
                let roofs = if (cx, cy) == (0, 0) { vec![BakedRoof { image: image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255])), center: [8.0, 8.0], size: [16.0, 16.0] }] } else { Vec::new() };
                let (files, low) = chunk_tiles(plain, &roofs, &world, [cx * 2, cy * 2]);
                for (rel, b) in files {
                    let p = pyr.join(rel);
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, b).unwrap();
                }
                let p = roofed.join("5").join(format!("{cx}_{cy}.webp"));
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, low.expect("кусок выше уровня крыш отдаёт свою плитку с крышей")).unwrap();
            }
        }
        merge_down(&pyr, &roofed, &world).unwrap();
        let px = |z: u32, x: u32, y: u32| image::load_from_memory(&std::fs::read(pyr.join(z.to_string()).join(format!("{x}_{y}.webp"))).unwrap()).unwrap().to_rgba8().get_pixel(0, 0).0;
        assert!(px(5, 0, 0)[2] > 200 && px(5, 0, 0)[0] < 40, "z5 — без крыши");
        assert!(px(4, 0, 0)[0] > 100, "z4 — из кусков с крышей: {:?}", px(4, 0, 0));
        assert!(px(4, 1, 0)[2] > 200, "соседняя плитка z4 — без крыши");
        assert_eq!((0..=6).filter(|z| pyr.join(z.to_string()).join("0_0.webp").exists()).count(), 7, "все уровни на месте");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_roof_mask_follows_the_roof_picture_in_world_coordinates() {
        let world = World { side: 4096, tile: 512, max_z: 3, sim: 1, sector: 4096, cell_px: 64, chunk_z: 0, roof_z: 3 };
        let mut mask = RoofMask::new(&world);
        assert!(mask.bytes().is_none(), "крыш нет — маски нет");
        // Крыша 400×400 в куске со сдвигом 2048: в маске (половина мира) — 200×200 у середины.
        let mut pic = image::RgbaImage::new(400, 400);
        for (x, _, p) in pic.enumerate_pixels_mut() {
            *p = image::Rgba([90, 60, 40, if x < 200 { 255 } else { 0 }]);
        }
        mask.add(&BakedRoof { image: pic, center: [200.0, 200.0], size: [400.0, 400.0] }, [2048.0, 2048.0]);
        let img = image::load_from_memory(&mask.bytes().unwrap()).unwrap().to_rgba8();
        assert!(img.get_pixel(1030, 1100)[3] > 200, "левая половина крыши — в маске");
        assert!(img.get_pixel(1170, 1100)[3] < 30, "прозрачная половина — нет");
        assert!(img.get_pixel(500, 500)[3] < 30);
    }

    #[test]
    fn floors_get_their_own_things_and_manifests() {
        let scene = json!({
            "name": "Дом",
            "walls": [{"c": [0, 0, 100, 0], "levels": ["L0"]}, {"c": [0, 50, 100, 50], "levels": ["L1"]}],
            "lights": [{"x": 10, "y": 10, "levels": ["L1"], "config": {}}],
            "tiles": [{"x": 20, "y": 20, "width": 10, "height": 10, "levels": ["L0", "L1"], "texture": {"src": "k/t.webp"}}],
            "levels": [{"_id": "L0", "name": "Низ", "elevation": {"bottom": 0, "top": 9}, "background": {"src": "a.webp"}},
                       {"_id": "L1", "name": "Верх", "elevation": {"bottom": 10, "top": 19}, "visibility": {"levels": ["L0"]}, "background": {"src": "b.webp"}}],
            "initialLevel": "L1"
        });
        let own = [0.0, 0.0, f64::INFINITY, f64::INFINITY];
        let (mut low, mut up) = (Gather::default(), Gather::default());
        low.add(&scene, [0.0, 0.0], own, Some("L0"));
        up.add(&scene, [0.0, 0.0], own, Some("L1"));
        let (l, u) = (low.scene(), up.scene());
        assert_eq!((l["walls"].as_array().unwrap().len(), u["walls"].as_array().unwrap().len()), (1, 1));
        assert_eq!((l["lights"].as_array().unwrap().len(), u["lights"].as_array().unwrap().len()), (0, 1));
        assert_eq!((l["tiles"].as_array().unwrap().len(), u["tiles"].as_array().unwrap().len()), (1, 0), "тайл лежит на своём этаже, хоть виден и сверху");
        let world = World::new(1000, 1000, 100);
        let live = json!({"flags": {"burn-living-map": {"ambience": "town-1"}}, "regions": [{"name": "Вода"}], "weather": "snow", "environment": {"darknessLevel": 0.5}});
        let s = super::scene(&scene, &world, &["k/a.json".into(), "k/b.json".into()], &live);
        assert_eq!((s["flags"]["burn-living-map"]["ambience"].as_str(), s["regions"][0]["name"].as_str()), (Some("town-1"), Some("Вода")), "живое — в сцене");
        assert_eq!((s["weather"].as_str(), s["environment"]["darknessLevel"].as_f64()), (Some("snow"), Some(0.5)), "погода и свет карты — в сцене");
        assert_eq!(s["flags"]["boundless"]["manifestUrl"], "k/a.json");
        assert_eq!(s["levels"][1]["flags"]["boundless"]["manifestUrl"], "k/b.json");
        assert_eq!(s["levels"][1]["visibility"]["levels"], json!(["L0"]), "сверху виден низ");
        assert!(s["levels"][0]["background"].get("src").is_none(), "картинки этажа нет — её даёт пирамида");
        assert_eq!(s["initialLevel"], "L1");
        assert_eq!(s["_stats"]["coreVersion"], "14.355", "без версии ядро при обновлении собирает этажи заново");
        let ground = json!({"levels": [{"_id": "L0", "name": "Низ"}]});
        let floor = super::scene(&json!({"name": "X"}), &world, &["k/a.json".into()], &ground);
        assert_eq!((floor["levels"][0]["_id"].as_str(), floor["_stats"]["coreVersion"].as_str()), (Some("L0"), Some("14.355")), "этаж один — тоже уровнем");
        let one = super::scene(&json!({"name": "X"}), &world, &["k/a.json".into()], &Value::Null);
        assert!(one.get("levels").is_none() && one.get("_stats").is_none() && one["flags"]["boundless"]["manifestUrl"] == "k/a.json");
    }

    #[test]
    fn wide_roofs_and_tiles_are_listed_in_every_sector_they_touch() {
        let world = World { side: 3000, tile: 500, max_z: 3, sim: 3, sector: 1000, cell_px: 100, chunk_z: 0, roof_z: 3 };
        let scene = json!({"tiles": [
            {"x": 1500, "y": 500, "width": 1200, "height": 300, "occlusion": {"modes": [2]}, "texture": {"src": "k/roof.webp"}},
            {"x": 1500, "y": 1500, "width": 1200, "height": 100, "rotation": 90, "occlusion": {"modes": [1]}, "texture": {"src": "k/tree.webp"}},
            {"x": 2500, "y": 2500, "width": 100, "height": 100, "occlusion": {"modes": [1]}, "texture": {"src": "k/box.webp"}}
        ]});
        let m = manifest(&scene, &world, "k/p");
        let at = |list: &str, i: usize| m["sectors"].as_object().unwrap().iter().filter(|(_, v)| v[list].as_array().is_some_and(|l| l.contains(&json!(i)))).map(|(k, _)| k.clone()).collect::<Vec<_>>();
        assert_eq!(at("o", 0), ["0_0", "1_0", "2_0"], "крыша в три сектора видна у любого края");
        assert_eq!(at("t", 0), ["1_0", "1_1", "1_2"], "повёрнутый — по своему настоящему размаху");
        assert_eq!(at("t", 1), ["2_2"], "мелкий — в своём");
    }

    #[test]
    fn a_lower_roof_is_seen_from_the_floor_above() {
        let roof = |x: i64| json!({"x": x, "y": 500, "width": 300, "height": 200, "elevation": 9, "sort": 7, "levels": ["L0"], "occlusion": {"modes": [2]}, "restrictions": {"light": true, "weather": true},
            "texture": {"src": format!("k/roof_{x}.webp")}, "flags": {"burn-living-map": {"chimneys": [[x, 500, 30]]}}});
        let scene = json!({"tiles": [
            roof(300), roof(1700),
            {"x": 300, "y": 500, "width": 50, "height": 50, "levels": ["L0"], "occlusion": {"modes": [1]}, "texture": {"src": "k/table.webp"}},
            {"x": 300, "y": 520, "width": 50, "height": 50, "levels": ["L1"], "occlusion": {"modes": [1]}, "texture": {"src": "k/kite.webp"}}
        ]});
        let build = |levels: Value| {
            let mut g = [Gather::default(), Gather::default()];
            for (k, g) in g.iter_mut().enumerate() {
                g.add(&scene, [0.0, 0.0], [0.0, 0.0, f64::INFINITY, f64::INFINITY], Some(&format!("L{k}")));
            }
            // Пол этажа выше накрыл второй дом.
            let under = show_roofs_above(&mut g, &levels, |up, r| {
                assert_eq!((up, r[1], r[2], r[3]), (1, 400, 300, 200), "рамка — от левого верхнего угла");
                r[0] == 1550
            });
            assert!(under.iter().all(|(up, t)| *up == 1 && t["x"] == 1700.0), "спрятанная — на вырезку");
            let world = World { side: 3000, tile: 500, max_z: 5, sim: 3, sector: 1000, cell_px: 100, chunk_z: 0, roof_z: 4 };
            g.map(|g| manifest(&g.scene(), &world, "k/p"))
        };
        let [low, up] = build(json!([{"_id": "L0"}, {"_id": "L1", "visibility": {"levels": ["L0"]}}]));
        assert_eq!((low["overlays"].as_object().unwrap().len(), low["tiles"].as_array().unwrap().len()), (2, 1), "внизу — всё, как было");
        let t = up["tiles"].as_array().unwrap();
        assert_eq!((t.len(), up["overlays"].as_object().unwrap().len()), (2, 0), "сверху — своя вещь и крыша, что не под полом");
        assert!(t[0].get("minZ").is_none(), "вещь над чужой крышей — не под ней");
        assert_eq!((t[1]["src"].as_str(), &t[1]["x"], &t[1]["y"], &t[1]["elevation"], &t[1]["minZ"]), (Some("k/roof_300.webp"), &json!(150.0), &json!(400.0), &json!(9.0), &json!(0)), "своих крыш наверху нет — лампы внизу не гаснут");
        assert_eq!((&t[1]["restrictsWeather"], &t[1]["flags"]["burn-living-map"]["chimneys"][0][0]), (&json!(true), &json!(300.0)));
        assert_eq!(up["sectors"]["0_0"]["t"], json!([0, 1]));
        let own = json!({"x": 1500, "y": 1500, "width": 300, "height": 200, "elevation": 19, "occlusion": {"modes": [2]}, "texture": {"src": "k/roof_2.webp"}});
        let m = manifest(&json!({"above": [scene["tiles"][0]], "tiles": [own]}), &World { side: 3000, tile: 500, max_z: 5, sim: 3, sector: 1000, cell_px: 100, chunk_z: 0, roof_z: 4 }, "k/p");
        assert_eq!((m["overlays"].as_object().unwrap().len(), &m["tiles"][0]["minZ"]), (1, &json!(3)), "своя крыша наверху — лампы гаснут издали");
        let [_, shut] = build(json!([{"_id": "L0"}, {"_id": "L1"}]));
        assert_eq!(shut["tiles"].as_array().unwrap().len(), 1, "сплошной этаж вниз не смотрит");
    }

    #[test]
    fn live_points_of_a_chunk_move_into_the_world_and_reach_the_manifest() {
        let scene = json!({"tiles": [
            {"x": 50, "y": 50, "width": 100, "height": 100, "occlusion": {"modes": [2]}, "texture": {"src": "k/r.webp"},
             "flags": {"burn-living-map": {"chimneys": [[60, 40, 30]], "outline": [{"points": [0.1, 0.2], "hole": false}]}}},
            {"x": 300, "y": 300, "width": 50, "height": 50, "occlusion": {"modes": [1]}, "texture": {"src": "k/tree.webp"},
             "flags": {"burn-living-map": {"wind": 1, "rail": {"path": [[10, 20], [30, 40]], "lag": 0}}}}
        ]});
        let mut g = Gather::default();
        g.add(&scene, [1000.0, 2000.0], [0.0, 0.0, f64::INFINITY, f64::INFINITY], None);
        let world = World { side: 4096, tile: 512, max_z: 3, sim: 1, sector: 4096, cell_px: 64, chunk_z: 0, roof_z: 3 };
        let m = manifest(&g.scene(), &world, "k/p");
        let ov = &m["overlays"]["0"];
        assert_eq!(ov["flags"]["burn-living-map"]["chimneys"], json!([[1060.0, 2040.0, 30]]), "труба — в мире");
        assert_eq!(ov["flags"]["burn-living-map"]["outline"][0]["points"], json!([0.1, 0.2]), "рамка — доли, не сдвигается");
        let tile = &m["tiles"][0];
        assert_eq!(tile["flags"]["burn-living-map"]["wind"], 1);
        assert_eq!(tile["flags"]["burn-living-map"]["rail"]["path"], json!([[1010.0, 2020.0], [1030.0, 2040.0]]));
        let keys = |v: &Value| v["flags"]["burn-living-map"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>());
        assert_eq!(keys(tile), Some(vec!["rail".to_owned(), "wind".to_owned()]), "пустых пометок не прибавилось");
        assert_eq!(keys(ov), Some(vec!["chimneys".to_owned(), "outline".to_owned()]));
    }
}
