//! Низкая часть дома, видная с этажа выше. Крыша, что больше чем наполовину под полом
//! второго этажа, сверху не показывается: из-под пола торчал бы её свес. Но у дома с низкой
//! пристройкой под той же крышей вместе со свесом пропадала и кровля над пристройкой, и сверху
//! открывались её комнаты. Поэтому этажу выше достаётся кусок: то, что лежит под открытым небом.

use crate::export::{self, Solid};
use serde_json::{Value, json};

/// У́же этого (клеток) — не пристройка, а свес вдоль стены этажа выше.
const NARROW: f32 = 1.5;

/// Открытое небо над этажом: пустота, что доходит до края карты. Колодец лестницы и двор внутри
/// этажа — не небо: сквозь них смотрят в комнаты.
pub struct Sky {
    floor: Solid,
    open: Vec<bool>,
}

impl Sky {
    /// `floors` — полы всех этажей над крышей до того, с которого смотрят: глядя с третьего,
    /// дом закрывает и пол второго. Нет ни одного — `None`.
    pub fn over<'a>(floors: impl IntoIterator<Item = &'a Solid>) -> Option<Self> {
        let mut floors = floors.into_iter();
        let first = floors.next()?;
        let mut floor = Solid { step: first.step, w: first.w, h: first.h, size: first.size, cells: first.cells.clone() };
        for f in floors.filter(|f| (f.step, f.w, f.h) == (first.step, first.w, first.h)) {
            floor.cells.iter_mut().zip(&f.cells).for_each(|(a, b)| *a |= *b);
        }
        let (w, h) = (floor.w as usize, floor.h as usize);
        let mut open = vec![false; w * h];
        let mut todo: Vec<usize> = (0..w).flat_map(|x| [x, (h.max(1) - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).collect();
        while let Some(i) = todo.pop() {
            if open[i] || floor.cells[i] {
                continue;
            }
            open[i] = true;
            let (x, y) = (i % w, i / w);
            todo.extend([(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten());
        }
        Some(Self { floor, open })
    }

    /// Что из крыши `rect` (точки сцены) видно под небом: `drawn` — есть ли там кровля.
    fn wing(&self, rect: [i64; 4], px: u32, drawn: impl Fn([f64; 2]) -> bool) -> Option<Wing> {
        let s = self.floor.step as i64;
        let (x0, y0) = (rect[0].div_euclid(s).max(0), rect[1].div_euclid(s).max(0));
        let (x1, y1) = (((rect[0] + rect[2] - 1).div_euclid(s) + 1).min(self.floor.w as i64), ((rect[1] + rect[3] - 1).div_euclid(s) + 1).min(self.floor.h as i64));
        let side = ((NARROW * px as f32 / s as f32).ceil() as usize).max(1);
        let (w, h) = ((x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize);
        if w < side || h < side {
            return None;
        }
        let at = |x: usize, y: usize| (y0 as usize + y) * self.floor.w as usize + x0 as usize + x;
        let middle = |from: i64, i: usize| ((from + i as i64) * s) as f64 + s as f64 / 2.0;
        let bare: Vec<bool> = (0..w * h).map(|i| self.open[at(i % w, i / w)] && drawn([middle(x0, i % w), middle(y0, i / w)])).collect();
        // Остаётся то, куда встаёт квадрат в полторы клетки: полоска свеса отпадает.
        let sums = |v: &dyn Fn(usize) -> i32| {
            let mut t = vec![0i32; (w + 1) * (h + 1)];
            for y in 0..h {
                for x in 0..w {
                    t[(y + 1) * (w + 1) + x + 1] = v(y * w + x) + t[y * (w + 1) + x + 1] + t[(y + 1) * (w + 1) + x] - t[y * (w + 1) + x];
                }
            }
            t
        };
        let within = |t: &[i32], [ax, ay, bx, by]: [usize; 4]| t[by * (w + 1) + bx] - t[ay * (w + 1) + bx] - t[by * (w + 1) + ax] + t[ay * (w + 1) + ax];
        let all = sums(&|i| bare[i] as i32);
        let full = (side * side) as i32;
        let cell = |i: usize| (i % w, i / w);
        let fits: Vec<bool> = (0..w * h).map(cell).map(|(x, y)| x + side <= w && y + side <= h && within(&all, [x, y, x + side, y + side]) == full).collect();
        let corners = sums(&|i| fits[i] as i32);
        let near = |x: usize, y: usize, back: usize, on: usize| within(&corners, [(x + 1).saturating_sub(side + back), (y + 1).saturating_sub(side + back), (x + 1 + on).min(w), (y + 1 + on).min(h)]) > 0;
        // На два шага — ещё и под пол: край пола полупрозрачен, и сквозь него видно.
        let keep: Vec<bool> = (0..w * h).map(cell).map(|(x, y)| near(x, y, 0, 0) || self.floor.cells[at(x, y)] && near(x, y, 2, 2)).collect();
        let ids = || (0..w * h).filter(|&i| keep[i]);
        let (lx, hx) = (ids().map(|i| i % w).min()?, ids().map(|i| i % w).max()?);
        let (ly, hy) = (ids().map(|i| i / w).min()?, ids().map(|i| i / w).max()?);
        let (ax, ay) = (((x0 + lx as i64) * s).max(rect[0]), ((y0 + ly as i64) * s).max(rect[1]));
        let (bx, by) = (((x0 + hx as i64 + 1) * s).min(rect[0] + rect[2]), ((y0 + hy as i64 + 1) * s).min(rect[1] + rect[3]));
        let grid = Solid { step: s as u32, w: w as u32, h: h as u32, size: [w as u32 * s as u32, h as u32 * s as u32], cells: keep };
        Some(Wing { rect: [ax, ay, bx - ax, by - ay], from: [x0 * s, y0 * s], grid })
    }
}

/// Кусок крыши под небом: рамка в точках сцены и сетка того, что остаётся, от точки `from`.
struct Wing {
    rect: [i64; 4],
    from: [i64; 2],
    grid: Solid,
}

impl Wing {
    fn has(&self, p: [f64; 2]) -> bool {
        let s = self.grid.step as f64;
        let (x, y) = (((p[0] - self.from[0] as f64) / s).floor(), ((p[1] - self.from[1] as f64) / s).floor());
        x >= 0.0 && y >= 0.0 && x < self.grid.w as f64 && y < self.grid.h as f64 && self.grid.cells[y as usize * self.grid.w as usize + x as usize]
    }

    /// Есть ли кусок ближе `r` точек.
    fn near(&self, p: [f64; 2], r: f64) -> bool {
        [-1.0, 0.0, 1.0].iter().any(|dx| [-1.0, 0.0, 1.0].iter().any(|dy| self.has([p[0] + dx * r, p[1] + dy * r])))
    }
}

/// Рамка тайла `[x, y, ширина, высота]` в точках сцены: `x`, `y` тайла — его середина.
pub fn frame(tile: &Value) -> [i64; 4] {
    let v = |k: &str| tile[k].as_f64().unwrap_or(0.0).round() as i64;
    [v("x") - v("width") / 2, v("y") - v("height") / 2, v("width"), v("height")]
}

/// Крыша `tile` этажа ниже — этажу `level`: тайл куска под небом и его картинка. `load` —
/// картинка крыши (зовётся, только когда кусок есть). Весь дом под полом — `None`.
pub fn over_wing(sky: &Sky, tile: &Value, level: &str, px: u32, load: impl FnOnce() -> Option<image::RgbaImage>) -> Option<(Value, image::RgbaImage)> {
    let rect = frame(tile);
    if rect[2] <= 0 || rect[3] <= 0 {
        return None;
    }
    sky.wing(rect, px, |_| true)?;
    let img = load()?;
    let (kx, ky) = (img.width() as f64 / rect[2] as f64, img.height() as f64 / rect[3] as f64);
    let dot = |p: [f64; 2]| ((((p[0] - rect[0] as f64) * kx).max(0.0) as u32).min(img.width() - 1), (((p[1] - rect[1] as f64) * ky).max(0.0) as u32).min(img.height() - 1));
    let wing = sky.wing(rect, px, |p| {
        let (x, y) = dot(p);
        img.get_pixel(x, y)[3] >= 128
    })?;
    let [x, y, w, h] = wing.rect;
    let (ox, oy) = (((x - rect[0]) as f64 * kx).round() as u32, ((y - rect[1]) as f64 * ky).round() as u32);
    let (iw, ih) = (((w as f64 * kx).round() as u32).clamp(1, img.width() - ox.min(img.width() - 1)), ((h as f64 * ky).round() as u32).clamp(1, img.height() - oy.min(img.height() - 1)));
    let mut out = image::imageops::crop_imm(&img, ox, oy, iw, ih).to_image();
    for (i, j, p) in out.enumerate_pixels_mut() {
        if !wing.has([rect[0] as f64 + ((ox + i) as f64 + 0.5) / kx, rect[1] as f64 + ((oy + j) as f64 + 0.5) / ky]) {
            *p = image::Rgba([0; 4]);
        }
    }
    let mut tile = tile.clone();
    (tile["x"], tile["y"], tile["width"], tile["height"]) = (json!(x + w / 2), json!(y + h / 2), json!(w), json!(h));
    tile["levels"] = json!([level]);
    if let Some(live) = tile["flags"].get_mut(export::LIVE_MODULE).and_then(Value::as_object_mut) {
        // Труба и сливы — только свои; слив висит на самом краю кровли.
        for key in ["chimneys", "scuppers"] {
            if let Some(list) = live.get_mut(key).and_then(Value::as_array_mut) {
                list.retain(|v| wing.near([v[0].as_f64().unwrap_or(f64::MIN), v[1].as_f64().unwrap_or(f64::MIN)], if key == "chimneys" { 0.0 } else { px as f64 * 0.5 }));
                if list.is_empty() {
                    live.remove(key);
                }
            }
        }
        if !live.contains_key("scuppers") {
            live.remove("scupperSize");
        }
        if live.contains_key("outline") {
            let frac = |v: f32, from: i64, o: i64, side: i64| (((v as f64 + (from - o) as f64) / side as f64).clamp(0.0, 1.0) * 1e4).round() / 1e4;
            let rings: Vec<Value> = wing
                .grid
                .loops(px)
                .iter()
                .map(|(ring, hole)| json!({"points": ring.iter().flat_map(|v| [frac(v[0], wing.from[0], x, w), frac(v[1], wing.from[1], y, h)]).collect::<Vec<_>>(), "hole": hole}))
                .collect();
            live.insert("outline".into(), json!(rings));
        }
    }
    // В 3D стоит модель всей крыши: плоскому куску там делать нечего.
    if tile["flags"].get(export::CANVAS3D).is_some() {
        tile["flags"][export::CANVAS3D] = json!({"transparency": 0});
    }
    Some((tile, out))
}

/// Небо над крышами каждого этажа ниже `up`, глядя с `up`: по порядку этажей.
pub fn skies(floors: &[Option<&Solid>], up: usize) -> Vec<Option<Sky>> {
    (0..up).map(|k| Sky::over(floors[k + 1..=up].iter().copied().flatten())).collect()
}

/// Небо над этажом, на котором крыша `tile` лежит, — первым в её `levels`.
pub fn sky_of<'a>(skies: &'a [Option<Sky>], tile: &Value) -> Option<&'a Sky> {
    let own = tile["levels"][0].as_str()?;
    skies.get((0..skies.len()).find(|&k| export::level_id(k) == own)?)?.as_ref()
}

/// Имя картинки куска: рядом с картинкой крыши, с номером этажа, с которого он виден.
pub fn file_name(roof: &str, up: usize) -> String {
    let stem = roof.rsplit_once('.').map_or(roof, |v| v.0);
    format!("{stem}_from_{}.webp", up + 1)
}

/// Куски крыш обычной сцены: крыши этажей ниже, что видны были бы с этажа `up` сквозь его пустоту,
/// но спрятаны как лежащие под его полом. `floors` — полы этажей снизу вверх (`None` — без пустот).
/// Тайлы дописываются в конец — номера прежних не едут.
pub fn into_scene(scene: &mut Value, up: usize, floors: &[Option<&Solid>], px: u32, load: impl Fn(&str) -> Option<image::RgbaImage> + Sync, src: impl Fn(&str, &image::RgbaImage) -> String) {
    let sees = scene["levels"][up]["visibility"]["levels"].clone();
    let level = export::level_id(up);
    let has = |list: &Value, id: &Value| list.as_array().is_some_and(|l| l.contains(id));
    let hidden: Vec<Value> = scene["tiles"].as_array().into_iter().flatten().filter(|t| crate::boundless::is_roof(t) && has(&sees, &t["levels"][0]) && !has(&t["levels"], &json!(level))).cloned().collect();
    if hidden.is_empty() {
        return;
    }
    let skies = skies(floors, up);
    let made = export::par_map(&hidden, |t| {
        let roof = t["texture"]["src"].as_str()?;
        over_wing(sky_of(&skies, t)?, t, &level, px, || load(roof)).map(|(tile, img)| (tile, img, roof.to_owned()))
    });
    let Some(tiles) = scene["tiles"].as_array_mut() else { return };
    for (mut tile, img, roof) in made.into_iter().flatten() {
        tile["texture"]["src"] = json!(src(&roof, &img));
        tile["_id"] = json!(export::doc_id('t', tiles.len()));
        tile["sort"] = json!(tiles.len());
        tiles.push(tile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Пол верхнего этажа: `solid` — прямоугольники в точках, `wells` — дыры в них.
    fn floor(solid: &[[u32; 4]], wells: &[[u32; 4]]) -> Solid {
        let inside = |r: &[[u32; 4]], x: u32, y: u32| r.iter().any(|r| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y));
        Solid::of(&image::RgbaImage::from_fn(2400, 1600, |x, y| image::Rgba([90, 80, 70, if inside(solid, x, y) && !inside(wells, x, y) { 255 } else { 0 }])))
    }

    /// Дом 14×12 клеток со свесом 0,25: труба на западе, слив на западе и на востоке.
    fn house() -> Value {
        json!({"_id": "t", "x": 1200, "y": 800, "width": 1450, "height": 1250, "elevation": 9, "sort": 3, "levels": ["A"], "occlusion": {"modes": [2]}, "texture": {"src": "k/h_roof_1.webp"},
            "flags": {export::LIVE_MODULE: {"chimneys": [[800, 500, 100], [1700, 500, 100]], "scuppers": [[470, 800, 270], [1930, 800, 90]], "scupperSize": 100, "outline": [{"points": [0, 0, 1, 0, 1, 1, 0, 1], "hole": false}]}}})
    }

    fn red() -> Option<image::RgbaImage> {
        Some(image::RgbaImage::from_fn(2900, 2500, |x, y| image::Rgba([(x / 12) as u8, (y / 12) as u8, 0, 255])))
    }

    #[test]
    fn a_low_wing_keeps_its_roof_when_seen_from_above() {
        // Второй этаж — над восточными восемью с половиной клетками, в нём колодец лестницы 2×2.
        let up = floor(&[[1050, 200, 1900, 1400]], &[[1300, 600, 1500, 800]]);
        assert!(up.share(frame(&house())) > 0.5, "крыша сверху прячется целиком");
        let sky = Sky::over([&up]).unwrap();
        let (t, img) = over_wing(&sky, &house(), "B", 100, red).expect("над западной частью крыша нужна");
        let [x, y, w, h] = frame(&t);
        assert_eq!([x, y, h], [475, 175, 1250], "со своим свесом с трёх сторон: {t:#}");
        assert!((1050..1080).contains(&(x + w)), "до стены второго этажа, чуть под пол: {}", x + w);
        assert_eq!((t["levels"].clone(), t["elevation"].clone()), (json!(["B"]), json!(9)));
        let live = &t["flags"][export::LIVE_MODULE];
        assert_eq!((&live["chimneys"], &live["scuppers"]), (&json!([[800, 500, 100]]), &json!([[470, 800, 270]])), "труба и слив — свои");
        let ring = live["outline"][0]["points"].as_array().unwrap();
        assert!(live["outline"].as_array().unwrap().len() == 1 && ring.iter().all(|v| v.as_f64().is_some_and(|v| v <= 0.03 || v >= 0.97)), "{ring:?}");
        // Картинка — то же место крыши, в том же разрешении.
        assert_eq!((img.width(), img.height()), (w as u32 * 2, 2500));
        assert_eq!(img.get_pixel(600, 1200), &image::Rgba([50, 100, 0, 255]));
        assert!(img.enumerate_pixels().all(|(x, _, p)| x >= 1140 || p[3] == 255), "кровля пристройки цела");
    }

    #[test]
    fn an_eave_and_a_stairwell_stay_hidden() {
        // Этаж во весь дом: видны только свесы и колодец — куска нет, картинку крыши не читаем.
        let whole = floor(&[[500, 200, 1900, 1400]], &[[1300, 600, 1700, 1000]]);
        assert!(over_wing(&Sky::over([&whole]).unwrap(), &house(), "B", 100, || panic!("картинка не нужна")).is_none());
        // Дом углом, оба этажа одинаковы: в пустом углу рамки кровли нет, а свес у него — не пристройка.
        let corner = floor(&[[500, 200, 1900, 900], [500, 900, 1200, 1400]], &[]);
        let angle = || {
            let mut img = red()?;
            img.enumerate_pixels_mut().filter(|(x, y, _)| *x > 1500 && *y > 1500).for_each(|(_, _, p)| p[3] = 0);
            Some(img)
        };
        assert!(over_wing(&Sky::over([&corner]).unwrap(), &house(), "B", 100, angle).is_none());
        // Пристройка в клетку с небольшим — тоже ещё не она.
        let almost = floor(&[[600, 200, 1900, 1400]], &[]);
        assert!(over_wing(&Sky::over([&almost]).unwrap(), &house(), "B", 100, red).is_none());
    }

    #[test]
    fn the_piece_is_added_to_the_scene_for_the_upper_floor_only() {
        let (a, b) = (export::level_id(0), export::level_id(1));
        let mut roof = house();
        roof["levels"] = json!([a]);
        let mut shown = roof.clone();
        shown["levels"] = json!([a, b]);
        let up = floor(&[[1100, 200, 1900, 1400]], &[]);
        let build = |sees: Value| {
            let mut scene = json!({"levels": [{"_id": a}, {"_id": b, "visibility": {"levels": sees}}], "tiles": [roof, shown]});
            into_scene(&mut scene, 1, &[None, Some(&up)], 100, |s| { assert_eq!(s, "k/h_roof_1.webp"); red() }, |s, _| file_name(s, 1));
            scene["tiles"].as_array().unwrap().clone()
        };
        let t = build(json!([a]));
        assert_eq!(t.len(), 3, "крыше, что и так видна, кусок не нужен");
        assert_eq!((&t[0], &t[1]), (&roof, &shown));
        assert_eq!((&t[2]["levels"], &t[2]["texture"]["src"], &t[2]["_id"], &t[2]["sort"]), (&json!([b]), &json!("k/h_roof_1_from_2.webp"), &json!(export::doc_id('t', 2)), &json!(2)));
        assert_eq!(build(json!([])).len(), 2, "этаж вниз не смотрит");
    }

    #[test]
    fn from_the_third_floor_the_second_covers_the_first() {
        // Второй этаж — во весь дом, третий — над восточной частью: крыша первого лежит под
        // вторым вся, кусок крыши второго сверху нужен.
        let second = floor(&[[500, 200, 1900, 1400]], &[]);
        let third = floor(&[[1050, 200, 1900, 1400]], &[]);
        let skies = skies(&[None, Some(&second), Some(&third)], 2);
        let roof = |k: usize| {
            let mut r = house();
            r["levels"] = json!([export::level_id(k)]);
            r
        };
        let piece = |k: usize| over_wing(sky_of(&skies, &roof(k)).unwrap(), &roof(k), "C", 100, red);
        assert!(piece(0).is_none(), "свес первого этажа из-под второго не торчит");
        assert!(piece(1).is_some());
        assert!(sky_of(&skies, &roof(2)).is_none(), "своя крыша — не снизу");
    }
}
