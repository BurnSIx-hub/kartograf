//! Мелкий рельеф картинкой для «Wild Canvas»: по ней собираются лужи и снег, и тонут фишки.
//! В ней не цвета, а числа, и растянута она на всю сцену:
//!
//! - R — высота земли, футы: `128 + 12,7 · высота`;
//! - G — глубина воды и болота, налитых в ямы, футы: `10 · глубина`; 0 — нет или неизвестна;
//! - B — низины: 0 — вода стечёт, иначе `255 − 20 · h`, где `h` — высота над дном своей низины.
//!
//! Имена и смысл каналов — договор с модулем: менять только вместе с ним.

use crate::dents::FT;
use crate::map::{Live, Map};
use crate::pools::HOLLOW;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Точек на клетку и предел стороны картинки.
const PER_CELL: u32 = 8;
const MOST: u32 = 4096;
/// Ровная земля: такие числа у точки, где рельефа нет.
const FLAT: [u8; 3] = [128, 0, 0];

/// Рельеф этажа в рамке сцены `area` (клетки `[x0, y0, x1, y1)`); `None` — он там ровный. Район —
/// из карты целиком: рваный край ям идёт от их места на ней, и край низины бывает за рамкой. А мир
/// Boundless шире карты: за её краем ровно.
pub fn picture(map: &Map, area: [u32; 4]) -> Option<image::RgbImage> {
    let mut d = map.dents.clone()?;
    d.lay_on(map);
    let per = (MOST / area.into_iter().chain([map.width, map.height, 1]).max()?).clamp(1, PER_CELL) as usize;
    let w = map.width as usize * per;
    let (raw, seen) = d.heights(map, per);
    // Под водой, что нарисована кистью, и в пустоте рельефа не видно.
    let mut land: Vec<f32> = raw.iter().zip(&seen).map(|(h, s)| h * s).collect();
    let mut dots: Vec<[u8; 3]> = land.iter().map(|h| [(128.0 + h * FT * 12.7).round().clamp(0.0, 255.0) as u8, 0, 0]).collect();
    // Налитое: дно низины — его поверхность, и дождь поднимает её от берега вверх.
    let mut lava = Vec::new();
    for p in &d.pools {
        let kind = map.materials.get(p.material as usize).map(|m| m.live());
        p.for_each_point(per, [w, land.len() / w], |k| {
            if seen[k] <= 0.5 {
                return;
            }
            land[k] = land[k].max(p.level);
            if kind == Some(Live::Lava) {
                lava.push(k);
            } else {
                dots[k][1] = ((p.level - raw[k]) * FT * 10.0).round().clamp(1.0, 255.0) as u8;
            }
        });
    }
    for (k, h) in hollows(&land, w, &lava) {
        dots[k][2] = (255.0 - 20.0 * (h * FT).clamp(0.0, 10.0)).round() as u8;
    }
    let [x0, y0, x1, y1] = area.map(|v| v * per as u32);
    let img = image::RgbImage::from_fn(x1 - x0, y1 - y0, |x, y| {
        let (x, y) = ((x0 + x) as usize, (y0 + y) as usize);
        image::Rgb(if x < w { dots.get(y * w + x).copied().unwrap_or(FLAT) } else { FLAT })
    });
    img.pixels().any(|p| p.0 != FLAT).then_some(img)
}

/// Низины земли `land` со строкой в `w` точек: точка и её высота над дном своей. Вода уходит на
/// ровную землю (высота — ноль) и за край карты, где земля считается ровной. Две ямы в одной
/// низине полнятся каждая от своего дна, а выше перемычки между ними вода общая, и счёт — от того
/// дна, что ниже. Где стоит лава (`lava`), лужам не место.
fn hollows(land: &[f32], w: usize, lava: &[usize]) -> Vec<(usize, f32)> {
    let h = land.len() / w.max(1);
    let near = |k: usize| {
        let (x, y) = (k % w, k / w);
        [(x > 0).then(|| k - 1), (x + 1 < w).then(|| k + 1), (y > 0).then(|| k - w), (y + 1 < h).then(|| k + w)].into_iter().flatten()
    };
    // До какой высоты вода поднимется, прежде чем уйдёт.
    let order = |v: f32| ((v + 16.0) * 1e6) as u32;
    let mut brim = vec![f32::MAX; land.len()];
    let mut heap = BinaryHeap::new();
    for (k, &here) in land.iter().enumerate() {
        let edge = k % w == 0 || k % w == w - 1 || k < w || k + w >= land.len();
        if here == 0.0 || edge {
            brim[k] = here.max(0.0);
            if here != 0.0 || near(k).any(|n| land[n] != 0.0) {
                heap.push(Reverse((order(brim[k]), k as u32)));
            }
        }
    }
    while let Some(Reverse((_, k))) = heap.pop() {
        for n in near(k as usize) {
            if brim[n] == f32::MAX {
                brim[n] = land[n].max(brim[k as usize]);
                heap.push(Reverse((order(brim[n]), n as u32)));
            }
        }
    }
    // Снизу вверх: точка — в той яме, куда с неё стекает, а новая яма — там, где ниже никого.
    let mut wet: Vec<u32> = (0..land.len()).filter(|&k| brim[k] - land[k] > 1e-4).map(|k| k as u32).collect();
    wet.sort_unstable_by(|&a, &b| land[a as usize].total_cmp(&land[b as usize]).then(a.cmp(&b)));
    const NONE: u32 = u32::MAX;
    let mut pit = vec![NONE; land.len()];
    let mut pits: Vec<Pit> = Vec::new();
    for &k in &wet {
        let k = k as usize;
        let mut own = NONE;
        for n in near(k).filter(|&n| pit[n] != NONE) {
            let other = last(&mut pits, pit[n], |p| &mut p.joined);
            if own == NONE || other == own {
                own = other;
                continue;
            }
            // Перемычка: дальше яма одна.
            let (deep, shallow) = if pits[own as usize].floor <= pits[other as usize].floor { (own, other) } else { (other, own) };
            let p = &mut pits[shallow as usize];
            (p.joined, p.over, p.rim) = (deep, deep, land[k]);
            if land[k] - p.floor <= HOLLOW {
                p.same = deep;
            }
            own = deep;
        }
        if own == NONE {
            own = pits.len() as u32;
            pits.push(Pit { floor: land[k], joined: own, same: own, over: own, rim: f32::MAX });
        }
        pit[k] = own;
    }
    let mut dry = vec![false; pits.len()];
    for &k in lava.iter().filter(|&&k| pit[k] != NONE) {
        dry[last(&mut pits, pit[k], |p| &mut p.same) as usize] = true;
    }
    wet.iter()
        .filter_map(|&k| {
            let k = k as usize;
            let mut p = last(&mut pits, pit[k], |p| &mut p.same) as usize;
            // Земля вровень с перемычкой — общая: иначе ровная полка делилась бы пополам по тому,
            // какая её точка на волос ниже.
            while !dry[p] && pits[p].rim - land[k] <= HOLLOW {
                let over = pits[p].over;
                p = last(&mut pits, over, |p| &mut p.same) as usize;
            }
            let floor = pits[p].floor;
            (!dry[p] && brim[k] - floor > HOLLOW).then(|| (k, land[k] - floor))
        })
        .collect()
}

/// Яма низины: дно и ямы, в которые она влилась. Сама на себя — ни в какую.
struct Pit {
    floor: f32,
    /// Выше перемычки: дальше вода общая.
    joined: u32,
    /// Не яма, а неровность чужого дна.
    same: u32,
    /// В какую яму влилась и на какой высоте была перемычка.
    over: u32,
    rim: f32,
}

/// Конец цепочки ям от `p`; пройденное укорачивается.
fn last(pits: &mut [Pit], mut p: u32, link: impl Fn(&mut Pit) -> &mut u32) -> u32 {
    loop {
        let next = *link(&mut pits[p as usize]);
        if next == p {
            return p;
        }
        let far = *link(&mut pits[next as usize]);
        *link(&mut pits[p as usize]) = far;
        p = far;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dents::{Brush, Dents, Dig, Look};
    use crate::map::Layer;

    fn by_name(m: &Map, name: &str) -> usize {
        m.materials.iter().position(|x| x.name == name).unwrap_or_else(|| panic!("нет материала {name}"))
    }

    /// Луг 32×20 с ровным краем ям.
    fn meadow() -> Map {
        let mut m = Map::new(32, 20);
        let grass = by_name(&m, "Трава");
        m.paint_rect(Layer::Floor, (0, 0), (31, 19), Some(grass));
        m.dents = Some(Dents::for_cells(32, 20, Look { rag: 0.0, lip: 0.0, ..Look::default() }, String::new()));
        m
    }

    fn dig(m: &mut Map, dig: Dig, size: f32, depth: f32, line: &[[f32; 2]]) {
        m.dents.as_mut().unwrap().draw(Brush { dig, size, depth, add: true }, None, line);
    }

    fn pour(m: &mut Map, p: [f32; 2], what: &str, part: f32) {
        let k = by_name(m, what) as u8;
        m.dents.as_mut().unwrap().pour(p, k, false, part).unwrap();
    }

    /// Картинка всей карты.
    fn whole(m: &Map) -> Option<image::RgbImage> {
        picture(m, [0, 0, m.width, m.height])
    }

    /// Высота, глубина налитого и высота над дном своей низины в точке карты, футы.
    fn at(img: &image::RgbImage, p: [f32; 2]) -> (f32, f32, Option<f32>) {
        let [r, g, b] = img.get_pixel((p[0] * 8.0) as u32, (p[1] * 8.0) as u32).0;
        ((r as f32 - 128.0) / 12.7, g as f32 / 10.0, (b > 0).then(|| (255.0 - b as f32) / 20.0))
    }

    fn close(a: f32, b: f32, gap: f32) {
        assert!((a - b).abs() <= gap, "{a} вместо {b}");
    }

    #[test]
    fn a_pit_counts_from_its_bottom_and_a_mound_stays_dry() {
        let mut m = meadow();
        assert!(whole(&m).is_none(), "ровному этажу картинка не нужна");
        dig(&mut m, Dig::Pit, 6.0, 5.0, &[[8.0, 10.0]]);
        dig(&mut m, Dig::Hump, 6.0, 5.0, &[[22.0, 10.0]]);
        let img = whole(&m).unwrap();
        assert_eq!(img.dimensions(), (32 * 8, 20 * 8));
        assert_eq!(img.get_pixel(2, 2).0, FLAT);
        let (deep, _, over) = at(&img, [8.0, 10.0]);
        close(deep, -5.0, 0.3);
        close(over.unwrap(), 0.0, 0.1);
        // Над дном — ровно на столько, на сколько склон выше дна; низина — вся яма до краёв.
        let bottom = img.pixels().map(|p| p.0[0]).min().unwrap();
        let (mut top, mut all, mut own) = (0.0f32, 0, 0);
        for (x, y, p) in img.enumerate_pixels().filter(|(.., p)| p.0[2] > 0) {
            assert!(x < 16 * 8 && p.0[0] <= 128, "лужа вне ямы: {x}, {y}");
            let h = (255.0 - p.0[2] as f32) / 20.0;
            let whole = (p.0[0] - bottom) as f32 / 12.7;
            // Карман у рваного края — своя ямка, и дно у неё выше.
            assert!(h < whole + 0.13, "{h} над дном, а яма здесь — {whole}");
            (top, all, own) = (top.max(h), all + 1, own + ((h - whole).abs() > 0.13) as usize);
        }
        assert!(top > 4.5 && own * 5 < all, "до краёв — {top}, карманов {own} из {all}");
        let (high, _, dry) = at(&img, [22.0, 10.0]);
        assert!(high > 3.0 && dry.is_none(), "{high}, {dry:?}");
    }

    #[test]
    fn a_crater_on_a_hill_holds_rain_and_pits_keep_their_own_bottoms() {
        let mut m = meadow();
        // Холм широкий: рваный край кисти не прорвёт стенку кратера.
        dig(&mut m, Dig::Hump, 8.0, 8.0, &[[5.0, 7.0], [9.0, 7.0], [9.0, 13.0], [5.0, 13.0], [7.0, 10.0]]);
        dig(&mut m, Dig::Pit, 3.0, 4.0, &[[7.0, 10.0]]);
        // Большая неглубокая низина, в ней две ямки разной глубины.
        dig(&mut m, Dig::Pit, 9.0, 2.0, &[[20.0, 10.0], [27.0, 10.0]]);
        dig(&mut m, Dig::Pit, 3.0, 5.0, &[[20.0, 10.0]]);
        dig(&mut m, Dig::Pit, 3.0, 2.5, &[[27.0, 10.0]]);
        let img = whole(&m).unwrap();
        let (high, _, over) = at(&img, [7.0, 10.0]);
        assert!(high > 1.0, "кратер не на холме: {high}");
        close(over.unwrap(), 0.0, 0.6);
        assert_eq!(at(&img, [7.0, 6.5]).2, None, "со склона холма вода стечёт");
        let (deep, shallow) = (at(&img, [20.0, 10.0]), at(&img, [27.0, 10.0]));
        assert!(shallow.0 - deep.0 > 1.5, "{deep:?} {shallow:?}");
        close(deep.2.unwrap(), 0.0, 0.6);
        close(shallow.2.unwrap(), 0.0, 0.6);
        // Полка вокруг них одна: слева и справа мокнет разом, без границы посередине.
        let shelf: Vec<_> = [[17.5, 10.0], [23.5, 10.0], [29.5, 10.0]].iter().map(|&p| at(&img, p)).collect();
        for s in &shelf {
            close(s.2.unwrap(), s.0 - deep.0, 0.7);
        }
    }

    #[test]
    fn a_shelf_between_two_pits_has_no_border() {
        for rag in [0.0, 0.55] {
            let mut m = meadow();
            m.dents.as_mut().unwrap().look.rag = rag;
            dig(&mut m, Dig::Pit, 9.0, 2.0, &[[10.0, 6.0], [20.0, 6.0], [20.0, 10.0], [10.0, 10.0], [10.0, 14.0], [20.0, 14.0]]);
            // Мелкая ямка выше по карте, глубокая — ниже.
            dig(&mut m, Dig::Pit, 3.0, 2.0, &[[10.0, 6.0]]);
            dig(&mut m, Dig::Pit, 3.0, 5.0, &[[20.0, 14.0]]);
            let img = whole(&m).unwrap();
            // Соседние точки полки: сама она почти ровная, и счёт над дном на ней скакать не должен.
            let shelf = |p: &image::Rgb<u8>| p.0[2] > 0 && (98..=107).contains(&p.0[0]);
            let (mut pairs, mut jumps) = (0usize, 0usize);
            for (x, y, p) in img.enumerate_pixels().filter(|(.., p)| shelf(p)) {
                for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                    let Some(q) = img.get_pixel_checked(nx, ny).filter(|q| shelf(q) && q.0[0].abs_diff(p.0[0]) <= 1) else { continue };
                    pairs += 1;
                    jumps += (q.0[2].abs_diff(p.0[2]) > 25) as usize;
                }
            }
            assert!(pairs > 1000 && jumps * 100 < pairs, "край {rag}: скачков {jumps} из {pairs}");
        }
    }

    #[test]
    fn poured_water_and_swamp_have_depth_and_lava_does_not() {
        let mut m = meadow();
        dig(&mut m, Dig::Pit, 6.0, 8.0, &[[5.0, 10.0]]);
        dig(&mut m, Dig::Pit, 6.0, 6.0, &[[15.0, 10.0]]);
        dig(&mut m, Dig::Pit, 6.0, 6.0, &[[26.0, 10.0]]);
        pour(&mut m, [5.0, 10.0], "Мелководье", 0.5);
        pour(&mut m, [15.0, 10.0], "Болото", 1.0);
        pour(&mut m, [26.0, 10.0], "Лава", 0.5);
        let deep: Vec<f32> = m.dents.as_ref().unwrap().pools.iter().map(|p| (p.level - p.low) * FT).collect();
        let img = whole(&m).unwrap();
        close(at(&img, [5.0, 10.0]).1, deep[0], 0.2);
        close(at(&img, [15.0, 10.0]).1, deep[1], 0.2);
        assert!(deep[1] > 4.5, "{deep:?}");
        let lava = at(&img, [26.0, 10.0]);
        assert_eq!((lava.1, lava.2), (0.0, None), "у лавы нет ни глубины, ни луж");
        assert!(lava.0 < -5.0);
        // Над водой низина считается от её поверхности: дождь поднимает воду от берега.
        let shore = img.enumerate_pixels().filter(|(x, y, p)| *x < 10 * 8 && *y == 80 && p.0[1] == 0 && p.0[2] > 0).map(|(.., p)| p.0[2]).max().unwrap();
        assert!(shore > 235, "{shore}");
        // А без воды в ней дождю мокнуть с самого дна.
        m.dents.as_mut().unwrap().pools.clear();
        let dry = whole(&m).unwrap();
        assert_eq!(at(&dry, [5.0, 10.0]).1, 0.0);
        close(at(&dry, [5.0, 10.0]).2.unwrap(), 0.0, 0.1);
    }

    #[test]
    fn a_river_over_a_pit_hides_it_and_the_frame_does_not_drain_one() {
        let mut m = meadow();
        dig(&mut m, Dig::Pit, 6.0, 5.0, &[[0.0, 10.0]]);
        dig(&mut m, Dig::Pit, 6.0, 5.0, &[[20.0, 10.0]]);
        let img = whole(&m).unwrap();
        close(at(&img, [0.1, 10.0]).2.unwrap(), 0.0, 0.15);
        let water = by_name(&m, "Мелководье");
        m.paint_rect(Layer::Floor, (14, 4), (26, 16), Some(water));
        let img = whole(&m).unwrap();
        assert_eq!(img.get_pixel(20 * 8, 10 * 8).0, FLAT, "под рекой рельефа не видно");
    }

    #[test]
    fn a_district_is_a_piece_of_the_whole_picture() {
        let mut m = meadow();
        m.dents.as_mut().unwrap().look.rag = 0.8;
        dig(&mut m, Dig::Pit, 8.0, 6.0, &[[12.0, 10.0], [18.0, 10.0]]);
        pour(&mut m, [12.0, 10.0], "Мелководье", 0.4);
        let all = whole(&m).unwrap();
        let part = picture(&m, [10, 6, 16, 14]).unwrap();
        assert_eq!(part, image::imageops::crop_imm(&all, 80, 48, 48, 64).to_image());
        assert!(picture(&m, [0, 0, 4, 4]).is_none(), "в ровном районе картинка не нужна");
        // Мир Boundless — квадрат шире карты: ямы на своих клетках, за краем карты ровно.
        let world = picture(&m, [0, 0, 64, 64]).unwrap();
        assert_eq!(world.dimensions(), (512, 512));
        assert_eq!(image::imageops::crop_imm(&world, 0, 0, 256, 160).to_image(), all);
        assert!(world.enumerate_pixels().all(|(x, y, p)| x < 256 && y < 160 || p.0 == FLAT));
    }

    #[test]
    fn a_wavy_meadow_and_a_huge_map_fit() {
        let mut m = meadow();
        m.dents.as_mut().unwrap().look.wave = 1.0;
        let img = whole(&m).unwrap();
        let (dry, low) = img.pixels().fold((0, 0), |(a, b), p| if p.0[2] == 0 { (a + 1, b) } else { (a, b + 1) });
        assert!(dry > 0 && low > 0, "у волн есть и впадины, и гребни: {dry} и {low}");
        let mut m = Map::new(1000, 700);
        let grass = by_name(&m, "Трава");
        m.paint_rect(Layer::Floor, (0, 0), (999, 699), Some(grass));
        m.dents = Some(Dents::for_cells(1000, 700, Look { rag: 0.0, lip: 0.0, wave: 0.0, ..Look::default() }, String::new()));
        dig(&mut m, Dig::Pit, 6.0, 5.0, &[[900.5, 600.5]]);
        let img = whole(&m).unwrap();
        assert_eq!(img.dimensions(), (4000, 2800));
        // Яма — на своём месте (по дну: край у кисти неровный), а вокруг ровно.
        let low = img.pixels().map(|p| p.0[0]).min().unwrap();
        let (mut sum, mut n) = ([0.0f64; 2], 0.0);
        for (x, y, p) in img.enumerate_pixels().filter(|(.., p)| p.0 != FLAT) {
            let at = [(x as f64 + 0.5) / 4.0, (y as f64 + 0.5) / 4.0];
            assert!((at[0] - 900.5).abs() < 6.0 && (at[1] - 600.5).abs() < 6.0, "рельеф вне ямы: {at:?}");
            if p.0[0] <= low + 2 {
                (sum, n) = ([sum[0] + at[0], sum[1] + at[1]], n + 1.0);
            }
        }
        close((sum[0] / n) as f32, 900.5, 0.4);
        close((sum[1] / n) as f32, 600.5, 0.4);
        let [r, _, b] = img.get_pixel(3602, 2402).0;
        close((r as f32 - 128.0) / 12.7, -5.0, 0.3);
        assert!(b > 250, "{b}");
    }
}
