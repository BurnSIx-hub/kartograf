//! Повороты стен. Полоса с текстурой, срезанная на прямом углу по диагонали, режет
//! камни как попало: куски наложены друг на друга, а не поворачивают. У паков FA к
//! стенам нарисованы готовые углы (`Wall_…_Corner_A_1x1`) в том же масштабе и по той же
//! осевой, что и сама полоса, — на угол кладётся такой кусок, а полоса до него обрезается.

use super::*;

/// Угловой кусок: руки холста идут вправо и вниз, осевые пересекаются в его середине.
#[derive(Clone, Debug)]
pub(super) struct Corner {
    pub key: String,
    /// Докуда от середины рука непрозрачна, в точках картинки: дальше ложится полоса.
    pub arm: f32,
    /// Сторона холста, в точках картинки.
    pub side: f32,
    /// Левее и выше этого холст пуст: рисуется только занятая часть, иначе при
    /// сглаживании у пустого края проступал волосок от противоположного.
    pub lo: f32,
}

/// Углы одной текстуры стены.
pub(super) struct Corners {
    /// `[верхом полосы наружу угла, верхом внутрь]`: у многих стен стороны разные
    /// (выступы, карниз), и кусок берётся под то, как идёт полоса.
    pub pieces: [Option<Corner>; 2],
    /// Высота картинки самой стены, в точках: ею полоса растянута на ширину стены.
    pub height: f32,
    /// Где вдоль картинки стены (доли длины) кладка ниже всего — там полосу и режут у
    /// угла: у стен «камень через один» обрубленный высокий камень было видно. Пусто —
    /// стена ровной толщины.
    pub cuts: Vec<f32>,
    /// Первый высокий камень картинки, в долях ширины: им кончается свободный конец.
    pub block: Option<(f32, f32)>,
}

/// Участок ленты с подогнанной кладкой: координата картинки `u0 + (d - from) * per`.
pub(super) struct Run {
    pub from: f32,
    pub to: f32,
    pub u0: f32,
    pub per: f32,
}

/// Во сколько раз участок кладки можно растянуть или сжать, подгоняя низкое место к углу.
pub(super) const STRETCH: f32 = 1.3;

/// Участки между углами так, чтобы кладка у каждого угла начиналась в низком месте
/// (`cuts`): между двумя углами рисунок чуть тянется, `repeat` — его шаг по длине.
pub(super) fn runs(turns: &[Turn], closed: bool, total: f32, repeat: f32, cuts: &[f32]) -> Vec<Run> {
    if turns.is_empty() || cuts.is_empty() {
        return Vec::new();
    }
    // Начало участка берёт свой срез по месту угла: соседние стены не близнецы.
    let pick = |t: &Turn| ((t.pos[0] * 7.0 + t.pos[1] * 13.0).round() as i64).rem_euclid(cuts.len() as i64) as usize;
    let between = |a: &Turn, from: f32, to: f32| {
        let want = (to - from) / repeat;
        let first = pick(a);
        // Начало — со среза по месту угла (соседние стены не близнецы), конец — в низком
        // месте через сколько-то целых картинок. С этим срезом тянуть пришлось бы сильно —
        // берётся другой; у короткой стенки, где не годится никакой, рисунок в своём размере.
        let mut best: Option<(f32, f32, f32)> = None;
        for i in 0..cuts.len() {
            let u0 = cuts[(first + i) % cuts.len()];
            for &c in cuts {
                let k = (want - (c - u0)).floor();
                for len in [c - u0 + k, c - u0 + k + 1.0] {
                    let stretch = (len / want).max(want / len);
                    if len > 0.0 && best.is_none_or(|b| stretch < b.0) {
                        best = Some((stretch, u0, len));
                    }
                }
            }
            if best.is_some_and(|b| b.0 <= 1.1) {
                break;
            }
        }
        match best.filter(|b| b.0 <= STRETCH) {
            Some((_, u0, len)) => Run { from, to, u0, per: len / (to - from).max(1e-6) },
            None => Run { from, to, u0: cuts[first], per: 1.0 / repeat },
        }
    };
    let mut out = Vec::new();
    for (k, a) in turns.iter().enumerate() {
        let next = turns.get(k + 1).map(|b| (b.at, b.reach)).or_else(|| closed.then(|| (turns[0].at + total, turns[0].reach)));
        let from = a.at + a.reach;
        match next {
            Some((at, reach)) if at - reach - from > 1e-3 => out.push(between(a, from, at - reach)),
            Some(_) => {}
            // Открытая лента за последним углом.
            None => out.push(Run { from, to: total, u0: cuts[pick(a)], per: 1.0 / repeat }),
        }
    }
    if let (false, Some(first)) = (closed, turns.first()) {
        let to = first.at - first.reach;
        out.push(Run { from: 0.0, to, u0: cuts[pick(first)] - to / repeat, per: 1.0 / repeat });
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// Прямой угол ленты.
#[derive(Debug)]
pub(super) struct Turn {
    /// Где по длине ленты.
    pub at: f32,
    pub pos: [f32; 2],
    /// Верх полосы (`v = 0`, левый ряд ленты) смотрит наружу угла.
    pub outer: bool,
    /// Направления к углу и от него.
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Сколько по длине вокруг угла занимает кусок.
    pub reach: f32,
}

fn normal(d: [f32; 2]) -> [f32; 2] {
    [-d[1], d[0]]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// Прямые углы ленты с осевой `points` (точка и длина до неё), где обеим рукам куска
/// хватает прямого участка. `reach` — сколько займёт кусок при такой стороне полосы;
/// `None` — куска нет, угол остаётся скосом.
pub(super) fn turns(points: &[([f32; 2], f32)], closed: bool, reach: impl Fn(bool) -> Option<f32>) -> Vec<Turn> {
    let n = if closed { points.len().saturating_sub(1) } else { points.len() };
    if n < 3 {
        return Vec::new();
    }
    let total = points[points.len() - 1].1;
    let dir = |a: usize, b: usize| {
        let (p, q) = (points[a].0, points[b].0);
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        [dx / l, dy / l]
    };
    // Вершины, где лента вообще поворачивает: точки на прямой участок не рвут.
    let bends: Vec<(usize, [f32; 2], [f32; 2])> = (0..n)
        .filter(|&i| closed || (i > 0 && i + 1 < n))
        .filter_map(|i| {
            let (from, to) = (dir((i + n - 1) % n, i), dir(i, (i + 1) % n));
            (dot(from, to) < 0.9999).then_some((i, from, to))
        })
        .collect();
    let sharp = |from: [f32; 2], to: [f32; 2]| dot(from, to).abs() < 0.03;
    let found: Vec<Option<Turn>> = bends
        .iter()
        .map(|&(i, from, to)| {
            if !sharp(from, to) {
                return None;
            }
            let outer = dot(normal(from), to) < 0.0;
            Some(Turn { at: points[i].1, pos: points[i].0, outer, from, to, reach: reach(outer)? })
        })
        .collect();
    let m = bends.len();
    // Длина прямого участка от изгиба `k` до соседнего `j` (или до конца открытой).
    let room = |k: usize, forward: bool| -> (f32, f32) {
        let at = points[bends[k].0].1;
        let next = if forward { (k + 1 < m).then(|| k + 1).or(closed.then_some(0)) } else { k.checked_sub(1).or(closed.then(|| m - 1)) };
        match next {
            Some(j) => {
                let other = points[bends[j].0].1;
                let len = if forward { (other - at).rem_euclid(total) } else { (at - other).rem_euclid(total) };
                // Единственный изгиб замкнутой ленты: участок — вся она.
                (if j == k { total } else { len }, found[j].as_ref().map_or(0.0, |t| t.reach))
            }
            None => (if forward { total - at } else { at }, 0.0),
        }
    };
    let fits: Vec<bool> = (0..m)
        .map(|k| {
            found[k].as_ref().is_some_and(|t| {
                [true, false].into_iter().all(|forward| {
                    let (len, other) = room(k, forward);
                    len + 1e-3 >= t.reach + other
                })
            })
        })
        .collect();
    found.into_iter().zip(fits).filter_map(|(t, ok)| t.filter(|_| ok)).collect()
}

/// Где по длине ленты лежат угловые куски: по порядку, чтобы отрезок находил свои сразу.
/// Угол в начале замкнутой ленты занимает и её конец.
pub(super) fn under_pieces(turns: &[Turn], closed: bool, total: f32) -> Vec<(f32, f32)> {
    let shifts: &[f32] = if closed { &[-1.0, 0.0, 1.0] } else { &[0.0] };
    let mut gaps: Vec<(f32, f32)> = shifts
        .iter()
        .flat_map(|&k| turns.iter().map(move |t| (t.at + k * total - t.reach, t.at + k * total + t.reach)))
        .filter(|g| g.1 > 0.0 && g.0 < total)
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps
}

/// Что остаётся от отрезка `from..to` мимо угловых кусков.
pub(super) fn outside(from: f32, to: f32, gaps: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut left = Vec::new();
    let mut at = from;
    for &(a, b) in &gaps[gaps.partition_point(|g| g.1 <= from)..] {
        if a >= to {
            break;
        }
        if a - at > 1e-4 {
            left.push((at, a));
        }
        at = at.max(b);
    }
    if to - at > 1e-4 {
        left.push((at, to));
    }
    left
}

/// Участок кладки, в который попала точка `d`, и на сколько её сдвинуть (у замкнутой
/// участок может заходить за начало). `laid` — по порядку начал.
pub(super) fn run_at(laid: &[Run], d: f32, total: f32) -> Option<(&Run, f32)> {
    [0.0, total, -total].into_iter().find_map(|k| {
        let r = &laid[laid.partition_point(|r| r.from - 1e-3 <= d + k).checked_sub(1)?];
        (d + k <= r.to + 1e-3).then_some((r, k))
    })
}

/// Четыре угла картинки куска на углу `turn`, по часовой от левого верхнего: часть
/// холста от `from` до `to`, отсчитанных от его середины.
pub(super) fn quad(turn: &Turn, from: f32, to: f32) -> [[f32; 2]; 4] {
    // Руки угла — назад по участку к нему и вперёд по участку от него. «Вправо» холста
    // ложится на ту из них, от которой другая — на четверть по часовой («вниз»).
    let (a, b) = ([-turn.from[0], -turn.from[1]], turn.to);
    let x = if dot(normal(a), b) > 0.0 { a } else { b };
    let y = normal(x);
    [(from, from), (to, from), (to, to), (from, to)].map(|(u, v)| [turn.pos[0] + x[0] * u + y[0] * v, turn.pos[1] + x[1] * u + y[1] * v])
}

/// Строки картинки: средняя непрозрачность и яркость по столбцам `xs`.
fn rows(img: &image::RgbaImage, xs: std::ops::Range<u32>, y: i64) -> (f32, f32) {
    if y < 0 || y >= img.height() as i64 {
        return (0.0, 0.0);
    }
    let (mut a, mut l, mut n) = (0.0, 0.0, 0.0);
    for x in xs.step_by(3) {
        let p = img.get_pixel(x.min(img.width() - 1), y as u32);
        let alpha = p[3] as f32 / 255.0;
        a += alpha;
        l += alpha * (p[0] as f32 + p[1] as f32 + p[2] as f32) / 765.0;
        n += 1.0;
    }
    (a / f32::max(n, 1.0), l / f32::max(n, 1.0))
}

/// Толщина рисунка стены в каждом столбце.
fn thickness(wall: &image::RgbaImage) -> Vec<u32> {
    let h = wall.height();
    (0..wall.width())
        .map(|x| {
            let solid = |y: &u32| wall.get_pixel(x, *y)[3] > 128;
            (0..h).find(solid).map_or(0, |top| (top..h).rev().find(solid).map_or(0, |bottom| bottom + 1 - top))
        })
        .collect()
}

/// Начало и конец первого высокого камня, в долях ширины (конец может уйти за 1 —
/// рисунок повторяется). `None` — кладка ровная, резать можно где угодно.
pub(super) fn tall_block(wall: &image::RgbaImage) -> Option<(f32, f32)> {
    let (w, h) = (wall.width(), wall.height());
    let thick = thickness(wall);
    let max = thick.iter().copied().max()?;
    let min = thick.iter().copied().filter(|&t| t > max / 2).min()?;
    if max - min < max / 6 {
        return None;
    }
    let tall = |x: u32| thick[(x % w) as usize] > min + (max - min) / 2;
    let start = (0..w).find(|&x| !tall(x))?;
    let mut from = None;
    for x in start + 1..=start + w {
        match (tall(x), from) {
            (true, None) => from = Some(x),
            (false, Some(f)) if x - f > h / 6 => return Some((f as f32 / w as f32, x as f32 / w as f32)),
            (false, Some(_)) => from = None,
            _ => {}
        }
    }
    None
}

/// Низкие места кладки вдоль стены, в долях длины картинки.
pub(super) fn cut_points(wall: &image::RgbaImage) -> Vec<f32> {
    let (w, h) = (wall.width(), wall.height());
    let thick = thickness(wall);
    let max = thick.iter().copied().max().unwrap_or(0);
    let Some(min) = thick.iter().copied().filter(|&t| t > max / 2).min() else { return Vec::new() };
    if max - min < max / 6 {
        return Vec::new();
    }
    let low = |x: u32| thick[(x % w) as usize] > max / 2 && thick[(x % w) as usize] <= min + (max - min) / 4;
    // Отсчёт с высокого места, чтобы низкий кусок на стыке картинки не порвался.
    let Some(start) = (0..w).find(|&x| !low(x)) else { return Vec::new() };
    let mut out = Vec::new();
    let mut run = 0;
    for x in start + 1..=start + w {
        if low(x) {
            run += 1;
        } else {
            if run > h / 6 {
                out.push(((x as f32 - run as f32 / 2.0) / w as f32).fract());
            }
            run = 0;
        }
    }
    out
}

/// Как стоит кусок относительно полосы `wall`: верх полосы наружу угла или внутрь — и
/// докуда его рука непрозрачна. Имена `In`/`Out` у разных наборов значат разное,
/// поэтому сторона сверяется по самой картинке: поперечник верхней руки с поперечником
/// полосы, прямым и перевёрнутым.
pub(super) fn read_piece(piece: &image::RgbaImage, wall: &image::RgbaImage) -> Option<(bool, f32, f32)> {
    let (side, height) = (piece.width(), wall.height());
    let c = side / 2;
    let strip: Vec<(f32, f32)> = (0..height).map(|y| rows(wall, 0..wall.width(), y as i64)).collect();
    let thick = strip.iter().filter(|r| r.0 > 0.5).count() as u32;
    let solid = |x: u32| (0..piece.height()).filter(|&y| piece.get_pixel(x, y)[3] >= 250).count() as u32 * 2 >= thick;
    let arm = (c..side).rev().find(|&x| solid(x))? + 1 - c;
    if thick == 0 || arm < side / 8 {
        return None;
    }
    let window = c + arm * 7 / 10..c + arm * 19 / 20;
    let top = c as i64 - height as i64 / 2;
    let (mut same, mut flipped) = (0.0, 0.0);
    for y in 0..height {
        let p = rows(piece, window.clone(), top + y as i64);
        let (s, f) = (strip[y as usize], strip[(height - 1 - y) as usize]);
        same += (p.0 - s.0).abs() + (p.1 - s.1).abs();
        flipped += (p.0 - f.0).abs() + (p.1 - f.1).abs();
    }
    let lo = piece.enumerate_pixels().filter(|p| p.2[3] > 8).map(|p| p.0.min(p.1)).min()?;
    Some((same <= flipped, arm as f32, lo.saturating_sub(1) as f32))
}

/// Ключи угловых кусков стены `wall` — из её же пака, а нет там — из любого.
fn piece_keys(assets: &[library::Asset], wall: &str) -> Vec<(String, bool)> {
    let (_, inner) = library::untint(wall);
    let (pack, path) = inner.split_once('|').unwrap_or(("", inner));
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(n, _)| n);
    ["_Corner_In_A_1x1", "_Corner_Out_A_1x1", "_Corner_A_1x1"]
        .iter()
        .filter_map(|tail| {
            let name = format!("{stem}{tail}");
            let mut same = assets.iter().filter(|a| a.name == name);
            let found = same.clone().find(|a| !pack.is_empty() && a.key.starts_with(pack)).or_else(|| same.next())?;
            // Цвет стены (`tint:`) — и её углам.
            let tint = &wall[..wall.len() - inner.len()];
            Some((format!("{tint}{}", found.key), *tail == "_Corner_A_1x1"))
        })
        .collect()
}

impl App {
    /// Сколько ассетов в библиотеке и картинок в подключённых паках: сменилось — всё, что
    /// запомнено о картинках, искать заново.
    pub(super) fn library_stamp(&self) -> [usize; 2] {
        [self.library.assets.len(), self.textures.sources.read().map_or(0, |s| s.len())]
    }

    /// Углы стены с текстурой `key` — раз на текстуру, пока не сменились паки.
    pub(super) fn wall_corners(&mut self, key: &str) -> Option<std::rc::Rc<Corners>> {
        let stamp = self.library_stamp();
        // Пока паки подключаются один за другим, искать углы заново после каждого — рывки.
        if self.corner_cache.0 != stamp && !self.library.loading() {
            self.corner_cache = (stamp, Default::default());
        }
        if let Some(found) = self.corner_cache.1.get(key) {
            return found.clone();
        }
        let keys = piece_keys(&self.library.assets, key);
        // Не прочлась сама стена — углов нет, и это тоже запоминается: искать их каждый кадр —
        // перебирать всю библиотеку. Подключится её пак — сменится и отметка библиотеки.
        let wall = if keys.is_empty() { None } else { self.textures.rgba(key).ok() };
        let found = wall.and_then(|wall| {
            let read: Vec<(Corner, bool, bool)> = keys
                .into_iter()
                .filter_map(|(key, plain)| {
                    let img = self.textures.rgba(&key).ok()?;
                    let (outer, arm, lo) = read_piece(&img, &wall)?;
                    Some((Corner { key, arm, side: img.width() as f32, lo }, outer, plain))
                })
                .collect();
            // Кусок своей стороны; нет такого — простой `Corner_A`, он почти симметричен.
            let pick = |want: bool| read.iter().find(|r| r.1 == want).or_else(|| read.iter().find(|r| r.2)).map(|r| r.0.clone());
            let pieces = [pick(true), pick(false)];
            pieces.iter().any(Option::is_some).then(|| std::rc::Rc::new(Corners { pieces, height: wall.height() as f32, cuts: cut_points(&wall), block: tall_block(&wall) }))
        });
        self.corner_cache.1.insert(key.to_owned(), found.clone());
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Осевая из вершин: каждая сторона — с точками через клетку, как у стен комнат.
    fn line(corners: &[[f32; 2]]) -> Vec<([f32; 2], f32)> {
        let mut out = vec![(corners[0], 0.0)];
        for w in corners.windows(2) {
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let l = (dx * dx + dy * dy).sqrt();
            let steps = l.ceil() as usize;
            let start = out[out.len() - 1].1;
            for k in 1..=steps {
                let t = k as f32 / steps as f32;
                out.push(([w[0][0] + dx * t, w[0][1] + dy * t], start + l * t));
            }
        }
        out
    }

    #[test]
    fn square_room_turns_at_every_corner() {
        let room = line(&[[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0], [0.0, 0.0]]);
        let t = turns(&room, true, |_| Some(0.4));
        assert_eq!(t.len(), 4);
        // Обход по часовой на экране: левый ряд ленты — внутри комнаты.
        assert!(t.iter().all(|t| !t.outer));
        let back = line(&[[0.0, 0.0], [0.0, 3.0], [4.0, 3.0], [4.0, 0.0], [0.0, 0.0]]);
        assert!(turns(&back, true, |_| Some(0.4)).iter().all(|t| t.outer));
        // Полоса обрезана по обе стороны каждого угла, и у начала замкнутой — тоже.
        let total = room[room.len() - 1].1;
        let left = outside(0.0, total, &under_pieces(&t, true, total));
        assert!((left.iter().map(|(s, e)| e - s).sum::<f32>() - (total - 8.0 * 0.4)).abs() < 1e-3);
        assert!(left.iter().all(|&(s, e)| s > 0.3999 && e < total - 0.3999));
    }

    #[test]
    fn no_piece_where_it_does_not_fit_or_the_bend_is_not_square() {
        // Ступенька в полклетки: двум кускам по 0,4 там тесно.
        let step = line(&[[0.0, 0.0], [3.0, 0.0], [3.0, 0.5], [6.0, 0.5]]);
        assert!(turns(&step, false, |_| Some(0.4)).is_empty());
        assert_eq!(turns(&step, false, |_| Some(0.2)).len(), 2);
        let slant = line(&[[0.0, 0.0], [3.0, 0.0], [5.0, 2.0]]);
        assert!(turns(&slant, false, |_| Some(0.4)).is_empty());
        // Куска этой стороны нет — угол остаётся скосом.
        let bend = line(&[[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]]);
        assert!(turns(&bend, false, |outer| outer.then_some(0.4)).is_empty());
    }

    #[test]
    fn piece_arms_follow_the_wall() {
        // Угол «вверх, потом вправо»: руки идут вниз и вправо — холст без поворота.
        let t = turns(&line(&[[1.0, 4.0], [1.0, 1.0], [4.0, 1.0]]), false, |_| Some(0.4));
        let q = quad(&t[0], -0.5, 0.5);
        assert!((q[0][0] - 0.5).abs() < 1e-5 && (q[0][1] - 0.5).abs() < 1e-5 && (q[2][0] - 1.5).abs() < 1e-5);
        // Угол «вправо, потом вниз»: руки влево и вниз — четверть по часовой.
        let t = turns(&line(&[[0.0, 1.0], [3.0, 1.0], [3.0, 4.0]]), false, |_| Some(0.4));
        let q = quad(&t[0], -0.5, 0.5);
        assert!((q[0][0] - 3.5).abs() < 1e-5 && (q[0][1] - 0.5).abs() < 1e-5, "{q:?}");
    }

    #[test]
    fn courses_start_low_at_every_corner() {
        // Камень через один: 16 точек высокий, 8 низкий (сверху 4 пустых).
        let wall = image::RgbaImage::from_fn(48, 12, |x, y| image::Rgba([90, 90, 90, if x % 24 >= 16 && y < 4 { 0 } else { 255 }]));
        let cuts = cut_points(&wall);
        assert_eq!(cuts, vec![20.0 / 48.0, 44.0 / 48.0]);
        let (from, to) = tall_block(&wall).unwrap();
        assert!(to > from && cuts.iter().all(|&c| !(from..to).contains(&c)), "{from} {to}");
        assert!(cut_points(&image::RgbaImage::from_pixel(48, 12, image::Rgba([90, 90, 90, 255]))).is_empty());
        let room = line(&[[0.0, 0.0], [5.0, 0.0], [5.0, 3.0], [0.0, 3.0], [0.0, 0.0]]);
        let t = turns(&room, true, |_| Some(0.4));
        let total = room[room.len() - 1].1;
        let laid = runs(&t, true, total, 1.3, &cuts);
        assert_eq!(laid.len(), 4);
        for r in &laid {
            for u in [r.u0, r.u0 + (r.to - r.from) * r.per] {
                assert!(cuts.iter().any(|c| ((u - c) - (u - c).round()).abs() < 1e-3), "{u}");
            }
            // Растяжка небольшая.
            assert!((r.per * 1.3 - 1.0).abs() < 0.35, "{}", r.per * 1.3);
        }
    }

    #[test]
    fn a_short_wall_between_corners_is_not_squeezed() {
        // Длинная картинка с одним-двумя низкими местами и стенки от полуклетки: тянуть
        // до низкого места пришлось бы в разы.
        for cuts in [&[0.1][..], &[0.05, 0.52], &[0.9, 0.95]] {
            for k in 1..80 {
                let side = k as f32 * 0.25;
                let room = line(&[[0.0, 0.0], [side, 0.0], [side, side], [0.0, side], [0.0, 0.0]]);
                let t = turns(&room, true, |_| Some(0.1));
                let total = room[room.len() - 1].1;
                for repeat in [1.3, 6.0] {
                    for r in runs(&t, true, total, repeat, cuts) {
                        let stretch = r.per * repeat;
                        assert!((1.0 / STRETCH - 1e-3..=STRETCH + 1e-3).contains(&stretch), "{side} {repeat} {cuts:?}: {stretch}");
                    }
                }
            }
        }
    }

    #[test]
    fn piece_side_is_read_from_the_picture() {
        // Полоса 8 точек: верхняя половина светлая, нижняя тёмная.
        let shade = |v: u8| image::Rgba([v, v, v, 255]);
        let wall = image::RgbaImage::from_fn(32, 8, |_, y| shade(if y < 4 { 220 } else { 40 }));
        // Угол холста 32: руки вправо и вниз, светлое — снаружи (сверху и слева).
        let piece = |light_outside: bool| {
            image::RgbaImage::from_fn(32, 32, |x, y| {
                let (x, y) = (x as i32 - 16, y as i32 - 16);
                if x < -4 || y < -4 || (x >= 4 && y >= 4) {
                    return image::Rgba([0, 0, 0, 0]);
                }
                shade(if (x.min(y) < 0) == light_outside { 220 } else { 40 })
            })
        };
        assert_eq!(read_piece(&piece(true), &wall), Some((true, 16.0, 11.0)));
        assert_eq!(read_piece(&piece(false), &wall).map(|r| r.0), Some(false));
    }
}
