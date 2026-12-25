//! Земля этажа для 3D ([`crate::scene3d::Ground`]) из карты: рельеф, помосты с лестницами и
//! пандусами, марши лестниц между этажами.
//!
//! Помост на карте — площадка выше пола со стенкой, чья видимая ширина — высота на глаз
//! ([`crate::platform`]). В 3D он — тело этой высоты ([`RISE`]): помосты один в другом —
//! ярусы, каждый на верху того, что под ним. Лестница помоста — ступени той же глубины, что
//! на карте; верхняя — на ступень ниже площадки. Пандус — та же лестница гладким скатом.
//!
//! Лестница-предмет между этажами (ступени из пака, не стремянка и не люк) — марш до пола
//! этажа выше: подступёнок ниже шага фишки 3D Canvas, верх — к тому концу, где наверху пол.

use crate::map::{Map, Prop, Segment};
use crate::platform::{self, Stair, StairGeo, TREAD};
use crate::scene3d::{Block, Cover, Field, Ground, Picture, SAG, STOREY, Skin, Stand, Top};

/// Видимая ширина стенки помоста → его настоящая высота: ступень на карте — 0,08 клетки
/// стенки, на деле — 0,12 (7 дюймов); помост в пять ступеней — 0,6 клетки (3 фута).
pub const RISE: f32 = 1.5;
/// Сетка рельефа: шаг в клетках и предел точек (у огромной карты шаг крупнее).
const FIELD_STEP: f32 = 0.5;
const FIELD_MAX: f32 = 250_000.0;
/// Подступёнок марша между этажами: ниже шага фишки 3D Canvas (треть клетки).
const FLIGHT_RISE: f32 = 0.3;
/// Бока марша.
const FLIGHT_SIDE: [u8; 3] = [92, 80, 68];
/// Пол наверху ищется на столько за концом марша, клетки.
const FLIGHT_PROBE: f32 = 0.35;
/// Верхний конец марша дальше этого от края пола (клетки) — не выход: площадка и проём — до него.
const LANDING: f32 = 1.0;

/// Лестница-предмет, по которой ходят между этажами: марш ступеней — не стремянка и не люк.
/// Бок помоста и его ступеней — как его стенка на 2D-карте ([`crate::scene3d::panel_side`]).
fn panel(c: [u8; 3]) -> Picture {
    Picture { key: crate::scene3d::panel_key(c), size: [64, 128], alpha: false }
}

/// Ключ середины полосы `key` — картинки бока (у стен и круч): `<ключ>#side`.
pub fn side_key(key: &str) -> String {
    format!("{key}#side")
}

pub fn flight_by_name(key: &str) -> bool {
    let k = crate::library::label(key).to_lowercase();
    crate::map::passage_by_name(key) && ["stair", "лестниц"].iter().any(|w| k.contains(w)) && !["ladder", "стремян"].iter().any(|w| k.contains(w))
}

/// Номера предметов этажа `map`, стоящих над маршем этажа `below` (на карте переход рисуют на
/// обоих этажах): в 3D их место — сам марш снизу, видный в дыру. Пролёт из ступеней — целиком,
/// по его середине. `skip` — как у [`ground`].
pub fn over_flight(map: &Map, below: &Map, skip: &dyn Fn(&Prop) -> bool) -> std::collections::HashSet<usize> {
    let under = crate::map::passages(&below.props, &|q| flight_by_name(&q.asset) && !skip(q));
    let above = crate::map::passages(&map.props, &|p| flight_by_name(&p.asset));
    above.into_iter().filter(|(p, _)| under.iter().any(|(q, _)| (q.pos[0] - p.pos[0]).hypot(q.pos[1] - p.pos[1]) < 1.0)).flat_map(|(_, parts)| parts).collect()
}

/// Земля этажа `map` и номера предметов, ставших маршами. `high` — этаж не первый: самая глубокая
/// яма в нём не доходит до пола нижнего. `upper` — где пол у этажа выше
/// (этажа выше нет — маршей нет). `picture(key)` — картинка предмета для верха марша (нет —
/// марш без рисунка, цветом); `skip(prop)` — у предмета своя 3D-модель, марш ему не нужен.
pub fn ground(map: &Map, high: bool, upper: Option<&Cover>, picture: &dyn Fn(&str) -> Option<Picture>, skip: &dyn Fn(&Prop) -> bool) -> (Ground, Vec<usize>) {
    // Кручи рельефа — серединой полосы кромки обрыва, как бока стен: середина без кромок.
    let cliff = map.relief.as_ref().filter(|r| !r.is_flat()).and_then(|r| picture(&r.face_key())).map(|p| Picture { key: side_key(&p.key), size: [p.size[0], (p.size[1] / 2).max(1)], alpha: false });
    let (relief, stand) = field(map, high);
    let mut g = Ground { relief, blocks: Vec::new(), cliff, stand };
    for pl in &map.platforms {
        let poly = platform::tidy(&pl.points);
        if poly.len() < 3 || pl.height <= 0.0 {
            continue;
        }
        // Ярус встаёт на то, что под ним: верх — над самой высокой точкой, бока — до самой низкой.
        let under: Vec<f32> = poly.iter().map(|&p| g.at(p)).collect();
        let lo = under.iter().copied().fold(f32::MAX, f32::min);
        let hi = under.iter().copied().fold(f32::MIN, f32::max);
        let top = hi + pl.height * RISE;
        let mut stairs = Vec::new();
        for st in &pl.stairs {
            if let Some(geo) = platform::stair_geo(&poly, st) {
                let foot = g.at(geo.pt(geo.run, 0.0));
                stairs.extend(stair_blocks(&geo, st, top, foot, pl.side));
            }
        }
        g.blocks.push(Block { poly, base: lo, top: Top::Flat(top), side: pl.side, skin: None, face: Some(panel(pl.side)) });
        g.blocks.extend(stairs);
    }
    let mut flights = Vec::new();
    if let Some(up) = upper {
        for (p, parts) in crate::map::passages(&map.props, &|p| flight_by_name(&p.asset) && !skip(p)) {
            // Сложенный из ступеней: картинка одной — на каждую ступень марша.
            let cell = (parts.len() > 1).then(|| map.props[parts[0]].size[1] * map.props[parts[0]].scale);
            if let Some(blocks) = flight(&p, &g, up, picture(&p.asset), cell) {
                g.blocks.extend(blocks);
                flights.extend(parts);
            }
        }
        flights.sort_unstable();
    }
    (g, flights)
}

/// Рельеф карты сеткой высот — ярусы вместе с ямами и кочками; ровный — нет. Второе — как стены
/// стоят над его ямами: те, что на дне ([`crate::dents::Dents::sunken`]), — на рельефе, прочие
/// держатся земли вокруг.
fn field(map: &Map, high: bool) -> (Option<Field>, Option<Stand>) {
    let tiers = map.relief.as_ref().filter(|r| !r.is_flat());
    let dents = map.dents.as_ref().filter(|d| d.layers().any(|l| !l.power.is_empty()));
    if tiers.is_none() && dents.is_none() {
        return (None, None);
    }
    let (w, h) = (map.width as f32, map.height as f32);
    let step = FIELD_STEP.max((w * h / FIELD_MAX).sqrt());
    let (nw, nh) = ((w / step).ceil() as usize + 1, (h / step).ceil() as usize + 1);
    let spot = |k: usize| [((k % nw) as f32 * step).min(w), ((k / nw) as f32 * step).min(h)];
    // Высота мелкого рельефа в узле: с налитым и без него.
    let small: Vec<[f32; 2]> = dents
        .map(|d| {
            // На воде рельефа нет и на картинке: яма у берега не прогибает озеро.
            let every = ((step * crate::mask::RES as f32) as usize).max(1);
            let g = crate::dents::ground(map, [0, 0], [map.rooms.w.div_ceil(every), map.rooms.h.div_ceil(every)], every);
            // Узел сетки — угол четырёх точек карты: вода хоть в одной — берег не проседает, с
            // какой стороны она ни лежит.
            let land = |p: [f32; 2]| {
                let [i, j] = p.map(|v| (v * crate::mask::RES as f32) as usize / every);
                let at = |i: usize, j: usize| g.land[(j.min(g.h - 1) * g.w + i.min(g.w - 1)) * 4];
                let (l, t) = (i.saturating_sub(1), j.saturating_sub(1));
                at(l, t).min(at(i, t)).min(at(l, j)).min(at(i, j)) as f32 / 255.0
            };
            (0..nw * nh)
                .map(|k| {
                    // Налитое — ровной поверхностью: дно под ним видно на картинке.
                    let (p, land) = (spot(k), land(spot(k)));
                    let dry = d.height(p) * land;
                    [if land > 0.5 { d.wet_height(p, dry) } else { dry }, dry]
                })
                .collect()
        })
        .unwrap_or_default();
    let small = (small.iter().any(|v| v[0].abs() >= crate::dents::RISE_3D)).then_some(small);
    if tiers.is_none() && small.is_none() {
        return (None, None);
    }
    let least = if high { SAG } else { f32::MIN };
    let grid = |f: &dyn Fn(usize) -> f32| Field { w: nw, h: nh, step, data: (0..nw * nh).map(f).collect() };
    let tier = |k: usize| tiers.map_or(0.0, |r| r.at(spot(k)));
    let relief = grid(&|k| (tier(k) + small.as_ref().map_or(0.0, |s| s[k][0])).max(least));
    let stand = small.filter(|s| s.iter().any(|v| v[1] <= -crate::dents::RISE_3D)).zip(dents).map(|(s, d)| {
        let walls: Vec<_> = map.walls_by_dents(&map.room_edges()).into_iter().map(|w| w.0).collect();
        let mut held = vec![false; nw * nh];
        for (&((a, b), _), _) in walls.iter().zip(d.sunken(&walls)).filter(|(_, sunk)| !sunk) {
            // Узлы, между которыми лежит ось стены: высота в точке — по четырём соседним.
            let reach = step * 1.5;
            let r = crate::grid::grow(crate::grid::bounds(&[a, b]), reach);
            let span = |lo: f32, hi: f32, n: usize| ((lo / step).ceil().max(0.0) as usize)..(((hi / step).floor().max(-1.0) + 1.0) as usize).min(n);
            for j in span(r[1], r[3], nh) {
                for i in span(r[0], r[2], nw) {
                    held[j * nw + i] |= crate::map::segment_distance([i as f32 * step, j as f32 * step], a, b) <= reach;
                }
            }
        }
        Stand {
            base: grid(&|k| if held[k] { (tier(k) + s[k][1].max(0.0)).max(least) } else { relief.data[k] }),
            sole: grid(&|k| if held[k] { (-s[k][1]).clamp(0.0, crate::dents::FOOTING) } else { 0.0 }),
        }
    });
    (Some(relief), stand)
}

/// Лестница помоста: ступени от края наружу (верхняя — на ступень ниже площадки) или пандус.
fn stair_blocks(g: &StairGeo, st: &Stair, top: f32, foot: f32, side: [u8; 3]) -> Vec<Block> {
    if st.ramp {
        let k = (top - foot) / g.run.max(1e-3);
        return vec![Block { poly: g.outline().to_vec(), base: foot, top: Top::Slope { at: g.o, h: top, rise: [-g.nrm[0] * k, -g.nrm[1] * k] }, side, skin: None, face: Some(panel(side)) }];
    }
    let n = st.steps.clamp(1, 16) as usize;
    (0..n)
        .map(|k| {
            let (s0, s1) = (k as f32 * TREAD, (k + 1) as f32 * TREAD);
            let h = foot + (top - foot) * (n - k) as f32 / (n + 1) as f32;
            Block { poly: vec![g.pt(s0, -1.0), g.pt(s0, 1.0), g.pt(s1, 1.0), g.pt(s1, -1.0)], base: foot, top: Top::Flat(h), side, skin: None, face: Some(panel(side)) }
        })
        .collect()
}

/// Марш на карте: низ, направление подъёма, поперёк, длина и полуширина.
struct Run {
    bottom: [f32; 2],
    fwd: [f32; 2],
    across: [f32; 2],
    len: f32,
    hw: f32,
}

impl Run {
    fn pt(&self, t: f32, x: f32) -> [f32; 2] {
        [self.bottom[0] + self.fwd[0] * t + self.across[0] * x, self.bottom[1] + self.fwd[1] * t + self.across[1] * x]
    }
}

/// Марш лестницы-предмета: вдоль длинной стороны картинки, наверх — к концу, за которым наверху
/// пол (не понять — к верху картинки).
/// `steps` — пролёт из ступеней ([`crate::map::passages`]): ход у него вдоль высоты картинки, даже
/// когда он шире, чем длинный.
fn run(p: &Prop, steps: bool, up: &Cover) -> Option<Run> {
    let (w, h) = (p.size[0] * p.scale, p.size[1] * p.scale);
    if w.min(h) < 0.1 {
        return None;
    }
    let (s, c) = p.rot.to_radians().sin_cos();
    // Оси картинки на карте: x — вправо по ней, y — вниз (как у `map::prop_rect`).
    let (ux, uy) = ([c, s], [-s, c]);
    let (along, len, wide, across) = if steps || h >= w { (uy, h, w, ux) } else { (ux, w, h, uy) };
    let end = |sgn: f32| [p.pos[0] + along[0] * sgn * (len / 2.0 + FLIGHT_PROBE), p.pos[1] + along[1] * sgn * (len / 2.0 + FLIGHT_PROBE)];
    // Куда подъём: к концу с полом наверху; у картинки «вдоль x» без подсказки — вправо.
    let dir = match (up.has(end(-1.0)), up.has(end(1.0))) {
        (false, true) => 1.0,
        (true, false) => -1.0,
        _ if along == ux => 1.0,
        _ => -1.0,
    };
    let fwd = [along[0] * dir, along[1] * dir];
    let bottom = [p.pos[0] - fwd[0] * len / 2.0, p.pos[1] - fwd[1] * len / 2.0];
    Some(Run { bottom, fwd, across, len, hw: wide / 2.0 })
}

/// Марш лестницы-предмета до пола этажа выше. Ступени несут рисунок предмета. Между верхней
/// ступенью и краем пола этажа выше (дыра обычно шире лестницы) — площадка: иначе в щель
/// провалилась бы нога и фишка 3D Canvas.
fn flight(p: &Prop, g: &Ground, up: &Cover, picture: Option<Picture>, cell: Option<f32>) -> Option<Vec<Block>> {
    let r = run(p, cell.is_some(), up)?;
    let (w, h) = (p.size[0] * p.scale, p.size[1] * p.scale);
    let (s, c) = p.rot.to_radians().sin_cos();
    let (ux, uy) = ([c, s], [-s, c]);
    let base = g.at(r.bottom);
    let n = (STOREY / FLIGHT_RISE).ceil() as usize;
    let tread = r.len / n as f32;
    let skin = picture.map(|picture| {
        let corner = [p.pos[0] - ux[0] * w / 2.0 - uy[0] * h / 2.0, p.pos[1] - ux[1] * w / 2.0 - uy[1] * h / 2.0];
        let (origin, u) = if p.flip { ([corner[0] + ux[0] * w, corner[1] + ux[1] * w], [-ux[0] * w, -ux[1] * w]) } else { (corner, [ux[0] * w, ux[1] * w]) };
        Skin { picture, origin, u, v: [uy[0] * h, uy[1] * h] }
    });
    let hw = r.hw;
    let mut blocks: Vec<Block> = (0..n)
        .map(|i| {
            let (t0, t1) = (i as f32 * tread, (i + 1) as f32 * tread);
            // Камень ступени — у верха картинки: он ложится на верхний край проступи.
            let skin = match (&skin, cell) {
                (Some(s), Some(cell)) => Some(Skin { picture: s.picture.clone(), origin: r.pt(t1, -hw), u: [r.across[0] * hw * 2.0, r.across[1] * hw * 2.0], v: [-r.fwd[0] * cell, -r.fwd[1] * cell] }),
                _ => skin.clone(),
            };
            Block { poly: vec![r.pt(t0, -hw), r.pt(t0, hw), r.pt(t1, hw), r.pt(t1, -hw)], base, top: Top::Flat(base.max(STOREY * (i + 1) as f32 / n as f32)), side: FLIGHT_SIDE, skin, face: None }
        })
        .collect();
    if let Some(gap) = (0..=(LANDING / 0.05) as usize).map(|k| k as f32 * 0.05).find(|&t| up.has(r.pt(r.len + t, 0.0)))
        && gap > 0.02
    {
        // Чуть ниже пола наверху: край пола заходит на площадку, а мерцать им незачем.
        let (t0, t1) = (r.len, r.len + gap);
        blocks.push(Block { poly: vec![r.pt(t0, -hw), r.pt(t0, hw), r.pt(t1, hw), r.pt(t1, -hw)], base, top: Top::Flat(STOREY - 0.02), side: FLIGHT_SIDE, skin: None, face: None });
    }
    Some(blocks)
}

/// Выход с марша лестницы `p` на пол этажа выше: стена этажа выше (край дыры), в которую
/// упирается верхний конец марша не дальше [`LANDING`], — её отрезок во всю ширину марша. Его
/// выгрузка вырезает проёмом: поднявшись, фишка выходит на пол, а не стоит в запертой дыре.
/// `steps` — как у [`run`].
pub fn flight_exit(p: &Prop, steps: bool, up: &Cover, walls: &[Segment]) -> Option<Segment> {
    let r = run(p, steps, up)?;
    let cross = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    // Где луч вдоль подъёма от верхнего конца (сдвинутый поперёк на `x`) встречает прямую стены.
    let meet = |x: f32, a: [f32; 2], e: [f32; 2]| -> Option<([f32; 2], f32, f32)> {
        let o = r.pt(r.len, x);
        let den = cross(r.fwd, e);
        if den.abs() < 1e-6 {
            return None;
        }
        let wv = [a[0] - o[0], a[1] - o[1]];
        let (t, u) = (cross(wv, e) / den, cross(wv, r.fwd) / den);
        Some(([o[0] + r.fwd[0] * t, o[1] + r.fwd[1] * t], t, u))
    };
    let mut best: Option<(f32, Segment)> = None;
    for &(a, b) in walls {
        let e = [b[0] - a[0], b[1] - a[1]];
        let el = e[0].hypot(e[1]);
        // Только поперёк подъёма.
        if el < 1e-4 || (e[0] * r.fwd[0] + e[1] * r.fwd[1]).abs() / el > 0.35 {
            continue;
        }
        let Some((_, t, u)) = meet(0.0, a, e) else { continue };
        if !(-0.1..=LANDING).contains(&t) || !(-0.05..=1.05).contains(&u) || best.is_some_and(|(bt, _)| bt <= t) {
            continue;
        }
        if let (Some((pa, ..)), Some((pb, ..))) = (meet(-r.hw, a, e), meet(r.hw, a, e)) {
            best = Some((t, (pa, pb)));
        }
    }
    best.map(|(_, s)| s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Platform;
    use crate::scene3d::STEP;

    fn map(w: u32, h: u32) -> Map {
        let mut m = Map::new(w, h);
        m.props.clear();
        m
    }

    fn none(_: &str) -> Option<Picture> {
        None
    }

    fn no(_: &Prop) -> bool {
        false
    }

    #[test]
    fn a_dais_stands_its_height_and_its_steps_climb_a_step_at_a_time() {
        let mut m = map(12, 12);
        let mut pl = Platform::new(vec![[3.0, 3.0], [9.0, 3.0], [9.0, 7.0], [3.0, 7.0]], 0.4);
        pl.stairs.push(Stair { at: [6.0, 7.0], width: 2.0, steps: 4, ramp: false });
        m.platforms.push(pl);
        let (g, _) = ground(&m, false, None, &none, &no);
        let top = 0.4 * RISE;
        assert!((g.at([6.0, 5.0]) - top).abs() < 1e-5);
        assert_eq!(g.at([1.0, 1.0]), 0.0);
        // Помост выше шага: с пола на него не шагнуть.
        assert!(g.step([6.0, 5.0], 0.0).is_none());
        // По ступеням снизу вверх: каждая не выше шага.
        let mut feet = 0.0;
        let mut y = 7.0 + 4.0 * TREAD + 0.2;
        while y > 6.5 {
            y -= 0.1;
            feet = g.step([6.0, y], feet).expect("ступень не выше шага");
        }
        assert!((feet - top).abs() < 1e-5, "поднялись на помост: {feet}");
    }

    #[test]
    fn a_pit_by_the_shore_dips_the_meadow_and_not_the_lake() {
        use crate::dents::{Brush, Dents, Dig, Look};
        use crate::map::{Layer, Paint};
        let mut m = map(12, 12);
        let of = |m: &Map, id: &str| m.materials.iter().position(|x| matches!(&x.paint, Paint::Texture(t) if t == &format!("builtin:{id}")));
        let (grass, water) = (of(&m, "grass_green"), of(&m, "water_deep"));
        assert!(grass.is_some() && water.is_some());
        m.paint_rect(Layer::Floor, (0, 0), (5, 11), grass);
        m.paint_rect(Layer::Floor, (6, 0), (11, 11), water);
        let mut d = Dents::for_cells(12, 12, Look::default(), String::new());
        d.draw(Brush { dig: Dig::Pit, size: 3.0, depth: 4.0, add: false }, None, &[[6.0, 3.0], [6.0, 9.0]]);
        m.dents = Some(d);
        let (g, _) = ground(&m, false, None, &none, &no);
        assert!(g.at([5.0, 6.0]) < -0.2, "луг просел: {}", g.at([5.0, 6.0]));
        assert_eq!(g.at([7.0, 6.0]), 0.0, "вода ровная");
    }

    #[test]
    fn poured_water_lies_flat_in_its_pit() {
        use crate::dents::{Brush, Dents, Dig, Look};
        let mut m = map(12, 12);
        let grass = m.materials.iter().position(|x| matches!(&x.paint, crate::map::Paint::Texture(t) if t == "builtin:grass_green"));
        m.paint_rect(crate::map::Layer::Floor, (0, 0), (11, 11), grass);
        let mut d = Dents::for_cells(12, 12, Look::default(), String::new());
        d.draw(Brush { dig: Dig::Pit, size: 5.0, depth: 6.0, add: false }, None, &[[6.0, 6.0]]);
        d.pour([6.0, 6.0], 0, false, 0.7).unwrap();
        let (at, level) = (d.pools[0].at, d.pools[0].level);
        m.dents = Some(d);
        let (g, _) = ground(&m, false, None, &none, &no);
        let wet = |p| m.dents.as_ref().unwrap().pool_at(p).is_some();
        let spots: Vec<[f32; 2]> = (0..40).map(|k| [4.0 + k as f32 * 0.1, 6.0]).filter(|&p| wet([p[0] - 0.3, 6.0]) && wet([p[0] + 0.3, 6.0])).collect();
        assert!(spots.len() > 10 && level < -0.05, "{} точек, уровень {level}", spots.len());
        for p in spots.iter().chain([&at]) {
            assert!((g.at(*p) - level).abs() < 0.03, "{p:?}: {} вместо {level}", g.at(*p));
        }
    }

    #[test]
    fn a_deep_pit_upstairs_holds_things_on_its_floor() {
        use crate::dents::{Brush, Dents, Dig, Look};
        let mut m = map(12, 12);
        let grass = m.materials.iter().position(|x| matches!(&x.paint, crate::map::Paint::Texture(t) if t == "builtin:grass_green"));
        m.paint_rect(crate::map::Layer::Floor, (0, 0), (11, 11), grass);
        let mut d = Dents::for_cells(12, 12, Look::default(), String::new());
        d.draw(Brush { dig: Dig::Pit, size: 5.0, depth: 10.0, add: false }, None, &[[6.0, 6.0]]);
        m.dents = Some(d);
        let at = |high| ground(&m, high, None, &none, &no).0.at([6.0, 6.0]);
        assert!(at(false) < SAG - 0.05 && at(true) == SAG, "внизу {}, наверху {}", at(false), at(true));
        const { assert!(SAG + STOREY > 0.1, "дно верхней ямы выше пола нижнего этажа") };
    }

    #[test]
    fn walls_keep_level_over_pits() {
        use crate::dents::{Brush, Dents, Dig, FOOTING, Look};
        let mut m = map(20, 12);
        let grass = m.materials.iter().position(|x| matches!(&x.paint, crate::map::Paint::Texture(t) if t == "builtin:grass_green"));
        m.paint_rect(crate::map::Layer::Floor, (0, 0), (19, 11), grass);
        assert!(ground(&m, false, None, &none, &no).0.stand.is_none());
        let mut d = Dents::for_cells(20, 12, Look::default(), String::new());
        let mut dig = |dig, depth, x| d.draw(Brush { dig, size: 4.0, depth, add: false }, None, &[[x, 6.0]]);
        dig(Dig::Pit, 6.0, 4.0);
        dig(Dig::Pit, 1.5, 10.0);
        dig(Dig::Hump, 2.0, 16.0);
        m.dents = Some(d);
        // Через ямы — стена, ещё одна — вся на дне глубокой.
        m.walls.push(crate::map::Wall { points: vec![[0.5, 6.0], [19.5, 6.0]], closed: false, bends: Vec::new(), low: false, style: None });
        let g = ground(&m, false, None, &none, &no).0;
        let stand = g.stand.as_ref().expect("есть ямы");
        let at = |x: f32| (g.at([x, 6.0]), stand.base.at([x, 6.0]), stand.sole.at([x, 6.0]));
        let (deep, shallow, hump) = (at(4.0), at(10.0), at(16.0));
        assert!(deep.0 < -1.0 && deep.1 == 0.0 && deep.2 == FOOTING, "над глубокой — висит: {deep:?}");
        assert!(shallow.0 < -0.2 && shallow.1 == 0.0 && (shallow.1 - shallow.2 - shallow.0).abs() < 1e-4, "в мелкой — до дна: {shallow:?}");
        assert!(hump.0 > 0.2 && hump.1 == hump.0 && hump.2 == 0.0, "на кочке — на ней: {hump:?}");
        // Держаться не на чем — стена стоит на дне, и крыша над ней там же.
        m.walls[0].points = vec![[3.5, 6.0], [4.5, 6.0]];
        let g = ground(&m, false, None, &none, &no).0;
        let stand = g.stand.as_ref().unwrap();
        let bottom = g.at([4.0, 6.0]);
        assert!(bottom < -1.0 && stand.base.at([4.0, 6.0]) == bottom && stand.sole.at([4.0, 6.0]) == 0.0);
        let roof = [[3.6, 5.6], [4.4, 5.6], [4.4, 6.4], [3.6, 6.4]];
        assert!(crate::scene3d::eave_over(&g, &roof) < STOREY - 0.9);
        // А над висящей — на её высоте, хоть под всей крышей яма.
        m.walls[0].points = vec![[0.5, 6.0], [19.5, 6.0]];
        let g = ground(&m, false, None, &none, &no).0;
        assert!((crate::scene3d::eave_over(&g, &roof) - STOREY).abs() < 1e-4);
    }

    #[test]
    fn a_tier_inside_a_tier_stands_on_it() {
        let mut m = map(12, 12);
        m.platforms.push(Platform::new(vec![[2.0, 2.0], [10.0, 2.0], [10.0, 10.0], [2.0, 10.0]], 0.08));
        m.platforms.push(Platform::new(vec![[4.0, 4.0], [8.0, 4.0], [8.0, 8.0], [4.0, 8.0]], 0.08));
        let (g, _) = ground(&m, false, None, &none, &no);
        assert!((g.at([6.0, 6.0]) - 2.0 * 0.08 * RISE).abs() < 1e-5);
        assert!((g.blocks[1].base - 0.08 * RISE).abs() < 1e-5, "бока второго — до верха первого");
        // Ярусы по ступени — шагом.
        assert!(g.step([6.0, 6.0], 0.08 * RISE).is_some());
    }

    #[test]
    fn a_ramp_is_one_smooth_slope_from_the_edge_to_the_floor() {
        let mut m = map(12, 12);
        let mut pl = Platform::new(vec![[3.0, 3.0], [9.0, 3.0], [9.0, 7.0], [3.0, 7.0]], 0.4);
        pl.stairs.push(Stair { at: [6.0, 7.0], width: 2.0, steps: 3, ramp: true });
        m.platforms.push(pl);
        let (g, _) = ground(&m, false, None, &none, &no);
        assert_eq!(g.blocks.len(), 2);
        let run = 3.0 * TREAD;
        let at = |s: f32| g.at([6.0, 7.0 + s]);
        assert!((at(0.01) - 0.6).abs() < 0.02 && (at(run / 2.0) - 0.3).abs() < 0.02 && at(run - 0.01) < 0.02, "{} {} {}", at(0.01), at(run / 2.0), at(run - 0.01));
    }

    #[test]
    fn a_flight_climbs_to_the_floor_above_towards_the_end_with_floor_up_there() {
        let mut m = map(10, 10);
        m.props.push(Prop { asset: "Stairs_Stone_A_2x4".into(), pos: [5.0, 5.0], size: [2.0, 4.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
        // Наверху пол только к югу от марша (y > 7): подъём — на юг, хотя картинка смотрит на север.
        let cover = Cover { w: 10, h: 10, per: 1.0, data: (0..100).map(|k| k / 10 >= 7).collect() };
        let (g, flights) = ground(&m, false, Some(&cover), &none, &no);
        assert_eq!(flights, vec![0]);
        assert!(g.at([5.0, 6.9]) > STOREY - 0.31 && g.at([5.0, 3.1]) < 0.31, "{} {}", g.at([5.0, 6.9]), g.at([5.0, 3.1]));
        // Снизу до верха — шагами.
        let mut feet = 0.0;
        let mut y = 2.8;
        while y < 6.95 {
            y += 0.1;
            feet = g.step([5.0, y], feet).expect("ступень марша не выше шага");
        }
        assert!((feet - STOREY).abs() < 1e-4 && STOREY / 7.0 < STEP);
        // Без этажа выше марша нет.
        assert!(ground(&m, false, None, &none, &no).1.is_empty());
    }

    #[test]
    fn a_flight_reaches_the_floor_edge_by_a_landing_and_its_wall_opens_over_the_top() {
        let mut m = map(12, 10);
        // Марш 2×1 с запада на восток (x 4..6), дыра наверху шире: x 3.5..6.5, y 3..7.
        m.props.push(Prop { asset: "Stairs_Stone_A_2x1".into(), pos: [5.0, 5.0], size: [2.0, 1.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
        let cover = Cover { w: 48, h: 40, per: 4.0, data: (0..48 * 40).map(|k| !((14..26).contains(&(k % 48)) && (12..28).contains(&(k / 48)))).collect() };
        let (g, _) = ground(&m, false, Some(&cover), &none, &no);
        // От верхней ступени до края пола — площадка чуть ниже пола: нога не проваливается.
        let mut feet = 0.0;
        let mut x = 3.6;
        while x < 6.4 {
            x += 0.1;
            feet = g.step([x, 5.0], feet).expect("марш и площадка — не выше шага");
        }
        assert!(feet > STOREY - 0.05, "у края пола — на высоте пола: {feet}");
        // Стены края дыры наверху: выход — восточная, во всю ширину марша.
        let walls = [([3.5, 3.0], [6.5, 3.0]), ([6.5, 3.0], [6.5, 7.0]), ([6.5, 7.0], [3.5, 7.0]), ([3.5, 7.0], [3.5, 3.0])];
        let gap = flight_exit(&m.props[0], false, &cover, &walls).expect("выход");
        let (lo, hi) = (gap.0[1].min(gap.1[1]), gap.0[1].max(gap.1[1]));
        assert!((gap.0[0] - 6.5).abs() < 1e-4 && (gap.1[0] - 6.5).abs() < 1e-4 && (lo - 4.5).abs() < 1e-4 && (hi - 5.5).abs() < 1e-4, "{gap:?}");
        // Проём режет стену в раскладке выгрузки.
        let mut lay = crate::export::layout(&Map::new(12, 10), &[]);
        lay.walls = vec![vec![[3.5, 3.0], [6.5, 3.0], [6.5, 7.0], [3.5, 7.0], [3.5, 3.0]]];
        crate::export::open_walls(&mut lay, &[gap]);
        let east: Vec<_> = lay.walls.iter().flat_map(|l| l.windows(2).map(|w| (w[0], w[1]))).filter(|(a, b)| (a[0] - 6.5).abs() < 1e-4 && (b[0] - 6.5).abs() < 1e-4).collect();
        assert!(east.iter().all(|(a, b)| a[1].max(b[1]) <= 4.5 + 1e-4 || a[1].min(b[1]) >= 5.5 - 1e-4) && east.len() == 2, "{east:?}");
        // Стена далеко от верхнего конца — не выход.
        assert!(flight_exit(&m.props[0], false, &cover, &[([9.0, 3.0], [9.0, 7.0])]).is_none());
    }

    fn stairs(asset: &str, pos: [f32; 2], size: [f32; 2]) -> Prop {
        Prop { asset: asset.into(), pos, size, rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false }
    }

    /// Пролёт из двенадцати ступеней вниз от `top`, в ряду — `lanes` бок о бок.
    fn steps(top: [f32; 2], lanes: usize) -> Vec<Prop> {
        (0..12).flat_map(|j| (0..lanes).map(move |i| stairs("Stairs_Stone_A_F_1x1", [top[0] + i as f32, top[1] + j as f32 * 0.19], [1.0, 1.0]))).collect()
    }

    #[test]
    fn two_stairs_side_by_side_climb_the_way_each_of_them_does() {
        // Две лестницы 2×1 вплотную, подъём на восток: вместе они квадрат, но марша — два.
        let mut m = map(12, 10);
        m.props = vec![stairs("Stairs_Stone_A_2x1", [5.0, 4.5], [2.0, 1.0]), stairs("Stairs_Stone_A_2x1", [5.0, 5.5], [2.0, 1.0])];
        let cover = Cover { w: 48, h: 40, per: 4.0, data: (0..48 * 40).map(|k| !((14..26).contains(&(k % 48)) && (12..28).contains(&(k / 48)))).collect() };
        let (g, flights) = ground(&m, false, Some(&cover), &none, &no);
        assert_eq!(flights, vec![0, 1]);
        for y in [4.5, 5.5] {
            assert!(g.at([5.9, y]) > STOREY - 0.31 && g.at([4.1, y]) < 0.5, "{} {}", g.at([5.9, y]), g.at([4.1, y]));
        }
    }

    #[test]
    fn a_flight_wider_than_long_still_climbs_along_its_steps() {
        let mut m = map(12, 12);
        // Четыре ступени в ряд: пролёт 4 × 2,28 от y = 4 вниз, пол наверху — севернее.
        m.props = steps([4.0, 4.5], 4);
        let cover = Cover { w: 12, h: 12, per: 1.0, data: (0..144).map(|k| k / 12 < 4).collect() };
        let (g, flights) = ground(&m, false, Some(&cover), &none, &no);
        assert_eq!(flights.len(), 48);
        for x in [3.7, 5.5, 7.3] {
            assert!(g.at([x, 4.1]) > STOREY - 0.31 && g.at([x, 6.2]) < 0.31, "{x}: {} {}", g.at([x, 4.1]), g.at([x, 6.2]));
        }
        // Выход — в северной стене, во всю ширину.
        let joined = crate::map::passages(&m.props, &|_| true);
        assert_eq!(joined.len(), 1);
        let gap = flight_exit(&joined[0].0, true, &cover, &[([2.0, 4.0], [10.0, 4.0]), ([8.0, 2.0], [8.0, 9.0])]).expect("выход");
        assert!((gap.0[1] - 4.0).abs() < 1e-3 && ((gap.0[0] - gap.1[0]).abs() - 4.0).abs() < 1e-3, "{gap:?}");
    }

    #[test]
    fn every_step_over_a_flight_below_hides() {
        let (mut up, mut below) = (map(12, 12), map(12, 12));
        up.props = steps([5.0, 4.5], 2);
        up.props.push(stairs("Stairs_Stone_A_F_1x1", [10.0, 10.0], [1.0, 1.0]));
        up.props.push(stairs("Barrel_A_1x1", [5.5, 5.0], [1.0, 1.0]));
        below.props = vec![stairs("Stairs_Wood_A_2x3", [5.5, 5.3], [2.0, 3.0])];
        // Весь пролёт, но не лестница в стороне и не бочка.
        assert_eq!(over_flight(&up, &below, &no), (0..24).collect());
        assert!(over_flight(&up, &below, &|_| true).is_empty(), "у нижней лестницы своя модель — марша нет");
    }

    #[test]
    fn a_ladder_or_a_hatch_is_not_a_flight() {
        assert!(flight_by_name("x/Stairs_Wood_A_2x3.webp") && flight_by_name("Лестница каменная"));
        assert!(!flight_by_name("x/Ladder_Wood_1x3.webp") && !flight_by_name("x/Floor_Hatch_A_1x1.webp") && !flight_by_name("builtin:stairs_shade"));
    }
}
