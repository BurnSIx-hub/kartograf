//! Русло реки мелким рельефом: берег срезан до воды, под водой мель, а посередине глубина, что на
//! изгибе уходит к внешнему берегу; у внутреннего намыло отмель. Воды здесь нет — её нальют, когда
//! вся земля готова (`wear.rs`), и урез ляжет туда, где берег до неё спускается.

use super::*;
use crate::dents::{Brush as Spade, Dents, Dig, FT, Look, Style};
use crate::mask::{self, Mask};

/// Насколько вода ниже берега, футы.
const DOWN: f32 = 1.2;
/// Глубина отмели, мели, стрежня поверх мели и омута поверх стрежня, футы.
const BEACH: f32 = 0.9;
const SHELF: f32 = 2.3;
const RUN: f32 = 3.2;
const POOL: f32 = 2.4;
/// Шаг точек русла, клетки.
const STEP: f32 = 0.4;

/// Скорость течения, клеток в секунду.
const SPEED: f32 = 0.5;
/// Вид вырытого: край ровный, как у воды, дно голое.
pub(super) const LOOK: Look = Look { slope: 0.78, rag: 0.28, bare: 0.9, stones: 0.12, lip: 0.0, wave: 0.0, shade: 0.5 };

/// Мост с проломом: воду под ним видно.
pub(super) fn broken(asset: &str) -> bool {
    let name = asset.to_lowercase();
    ["ruin", "broken", "разруш"].iter().any(|w| name.contains(w))
}

/// Русло на карте: что от него нужно остальной сборке.
#[derive(Clone)]
pub(in crate::procgen) struct Bed {
    /// Линия воды и половина ширины до верха берега.
    pub line: Vec<P>,
    pub half: f32,
    /// Куда лить и до какой высоты, клетки.
    pub at: P,
    pub level: f32,
}

impl Bed {
    pub fn far(&self, q: P) -> f32 {
        self.nearest(q).1 - self.half
    }

    /// Ближайший отрезок русла и сколько до него.
    fn nearest(&self, q: P) -> (usize, f32) {
        let far = self.line.windows(2).map(|s| map::segment_distance(q, s[0], s[1])).enumerate();
        far.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, f32::INFINITY))
    }

    /// Куда река течёт: у каждого участка между целыми мостами своё направление. Шов у участков
    /// в Foundry виден, а мост его прячет.
    pub(super) fn flows(&self, blank: Mask, bridges: &[P]) -> Vec<map::Flow> {
        let mut cuts: Vec<usize> = bridges.iter().map(|q| self.nearest(*q)).filter(|n| n.1 < self.half).map(|n| n.0).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut parts: Vec<Mask> = vec![blank; cuts.len() + 1];
        let [w, h] = [parts[0].w, parts[0].h];
        for j in 0..h {
            for i in 0..w {
                let (k, far) = self.nearest(mask::sample_pos(i as isize, j as isize));
                if far < self.half + 0.6 {
                    parts[cuts.partition_point(|c| *c <= k)].set(i, j, 255);
                }
            }
        }
        let ends: Vec<usize> = [0].into_iter().chain(cuts.iter().copied()).chain([self.line.len() - 1]).collect();
        let way = |k: usize| {
            let (a, b) = (self.line[ends[k]], self.line[ends[k + 1]]);
            (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees().rem_euclid(360.0)
        };
        let ring = |part: &Mask| {
            let loops = mask::join(mask::contour(part)).into_iter().map(|l| crate::export::simplify(&l, true, 0.08));
            loops.max_by_key(|l| l.len()).filter(|l| l.len() >= 4)
        };
        parts.iter().enumerate().filter_map(|(k, part)| Some(map::Flow { points: ring(part)?, current: SPEED, drift: way(k) })).collect()
    }
}

/// Точка русла: место, поперечная (влево по ходу) и изгиб, −1…1: больше нуля — река сворачивает
/// к поперечной, и внутренний берег там.
struct Knot {
    at: P,
    across: P,
    bend: f32,
}

/// Русло ровными шагами.
fn knots(line: &[P]) -> Vec<Knot> {
    let fine = map::smooth_line(line);
    let mut even = vec![fine[0]];
    let mut left = STEP;
    for s in fine.windows(2) {
        let long = gap(s[0], s[1]);
        while left <= long {
            even.push(mix(s[0], s[1], left / long.max(1e-4)));
            left += STEP;
        }
        left -= long;
    }
    let n = even.len();
    let at = |k: isize| even[k.clamp(0, n as isize - 1) as usize];
    let way = |k: isize, by: isize| {
        let (a, b) = (at(k - by), at(k + by));
        (b[1] - a[1]).atan2(b[0] - a[0])
    };
    // Изгиб — на длине в пару ширин реки: мелкие виляния глубину не водят.
    let by = (2.4 / STEP) as isize;
    (0..n as isize)
        .map(|k| {
            let a = way(k, 2);
            let turn = way(k + by, by) - way(k - by, by);
            let turn = (turn + PI).rem_euclid(TAU) - PI;
            Knot { at: at(k), across: [-a.sin(), a.cos()], bend: (turn / 0.7).clamp(-1.0, 1.0) }
        })
        .collect()
}

/// Вырыть русло `line` шириной воды `width` в `dug`.
pub(super) fn carve(m: &Map, p: &Plan, line: &[P], width: f32, soil: String, dug: &mut Dents) -> Bed {
    let knots = knots(line);
    let seed = Rng::new(&format!("{}/местность/русло", p.seed)).int(0, 1 << 20) as u32;
    let own = Style::new(LOOK, soil);
    // Шум вдоль русла: у каждого берега свой.
    let sway = |k: usize, side: u32, size: f32| fbm([k as f32 * STEP, side as f32 * 37.0], size, seed) * 2.0 - 1.0;
    let half = width / 2.0;
    let off = |k: usize, by: f32| add(knots[k].at, knots[k].across, by);
    let mut dig = |size: f32, depth: f32, add: bool, points: &[P]| dug.draw(Spade { dig: Dig::Pit, size, depth, add }, Some(&own), points);
    // Отмель у внутреннего берега: вода до неё не достаёт.
    for side in [-1.0f32, 1.0] {
        let mut run: Vec<P> = Vec::new();
        for (k, q) in knots.iter().enumerate() {
            if q.bend * side > 0.35 {
                run.push(off(k, side * (half - 0.2 + 0.7 * q.bend.abs())));
            } else {
                let done = std::mem::take(&mut run);
                if done.len() as f32 * STEP > 2.0 {
                    dig(1.9, BEACH, false, &done);
                }
            }
        }
        if run.len() as f32 * STEP > 2.0 {
            dig(1.9, BEACH, false, &run);
        }
    }
    // Мель от берега до берега; берега — каждый со своими заливчиками.
    let body: Vec<P> = knots.iter().map(|q| q.at).collect();
    dig((width - 1.2).min(5.0), SHELF, false, &body);
    for (n, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let edge: Vec<P> = (0..knots.len()).map(|k| off(k, side * (half - 1.1 + 0.55 * sway(k, n as u32, 5.0) - 0.25 * (knots[k].bend * side).max(0.0)))).collect();
        dig(2.2, SHELF, false, &edge);
    }
    // Стрежень прижимается к внешнему берегу.
    let deep: Vec<P> = (0..knots.len()).map(|k| off(k, -knots[k].bend * width * 0.2 + 0.4 * sway(k, 5, 7.0))).collect();
    dig(width * 0.48, RUN, true, &deep);
    // Омуты — на самых крутых изгибах.
    let mut last = f32::NEG_INFINITY;
    for k in 0..knots.len() {
        let b = knots[k].bend.abs();
        let (lo, hi) = (k.saturating_sub(8), (k + 8).min(knots.len() - 1));
        if b < 0.45 || (lo..=hi).any(|i| knots[i].bend.abs() > b) || k as f32 * STEP - last < 7.0 {
            continue;
        }
        last = k as f32 * STEP;
        let (a, z) = (k.saturating_sub(3), (k + 3).min(knots.len() - 1));
        dig(width * 0.34, POOL, true, &[deep[a], deep[k], deep[z]]);
    }
    // Лить — в середину карты: концы русла за её краем.
    let mid = [m.width as f32 / 2.0, m.height as f32 / 2.0];
    let at = deep.iter().copied().min_by(|a, b| gap(*a, mid).total_cmp(&gap(*b, mid))).unwrap_or(mid);
    Bed { line: body, half: half + 0.8, at, level: -DOWN / FT }
}
