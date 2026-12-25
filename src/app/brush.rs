//! Кисти и протяжки: пол, рельеф, стены комнат.

use super::*;

/// Пол новой комнаты в палитре карты `map`: под ним рисунка нет, и ложиться «в швы» ему не во что.
pub(super) fn plain_floor(map: &mut Map, material: usize) -> usize {
    map.material_with_seep(material, map::Seep::Off).unwrap_or(material)
}

impl App {
    /// Кисти «Клетки» и «Овал»: прямоугольник клеток или овал в нём.
    pub fn paint(&mut self, a: (i32, i32), b: (i32, i32)) {
        let mut probe = self.map.clone();
        if self.tool == Tool::Relief {
            let (w, h) = (probe.rooms.w, probe.rooms.h);
            let mut weights = if self.brush.shape == Tip::Oval { mask::oval(w, h, a, b) } else { mask::cells(w, h, a, b) };
            mask::soften(w, h, &mut weights, 1.0 - self.brush.hardness);
            let base = probe.relief.clone().unwrap_or_else(|| self.new_relief());
            let c = [(a.0.min(b.0) + a.0.max(b.0) + 1) as f32 / 2.0, (a.1.min(b.1) + a.1.max(b.1) + 1) as f32 / 2.0];
            self.relief_target = base.at(c);
            probe.relief = Some(self.sculpt(&base, &weights));
            if self.relief_fills() {
                probe.paint(Layer::Floor, self.material, &weights);
            }
            probe.prune();
            if probe != self.map {
                self.checkpoint();
                self.map = probe;
            }
            return;
        }
        if self.tool == Tool::Shade {
            let (w, h) = (probe.rooms.w, probe.rooms.h);
            let mut weights = if self.brush.shape == Tip::Oval { mask::oval(w, h, a, b) } else { mask::cells(w, h, a, b) };
            mask::soften(w, h, &mut weights, self.shade_soft);
            if self.shade_erase {
                probe.shade_fade(&weights);
            } else {
                probe.shade_paint(&weights, self.shade_level);
            }
            probe.prune();
            if probe != self.map {
                self.checkpoint();
                self.map = probe;
            }
            return;
        }
        if self.brush_erase && matches!(self.tool, Tool::Floor | Tool::Dungeon) {
            let (w, h) = (probe.rooms.w, probe.rooms.h);
            let weights = if self.brush.shape == Tip::Oval { mask::oval(w, h, a, b) } else { mask::cells(w, h, a, b) };
            if self.tool == Tool::Floor {
                probe.fade_material(self.material, &weights);
            } else {
                probe.erase_rooms(&weights);
            }
            probe.prune();
            if probe != self.map {
                self.checkpoint();
                self.map = probe;
            }
            return;
        }
        if self.seeping() {
            let (w, h) = (probe.rooms.w, probe.rooms.h);
            let mut weights = if self.brush.shape == Tip::Oval { mask::oval(w, h, a, b) } else { mask::cells(w, h, a, b) };
            weights.iter_mut().for_each(|w| w.1 *= self.seep_flow);
            self.checkpoint();
            self.map.paint_seeping(self.material, &weights);
            self.map.prune();
            return;
        }
        let (layer, material) = match self.tool {
            Tool::Erase => (Layer::Floor, None),
            // Пол комнаты — в палитре той карты, на которой рисуется.
            Tool::Dungeon => (Layer::Rooms, Some(plain_floor(&mut probe, self.material))),
            _ => (Layer::Floor, Some(self.material)),
        };
        let changed = if self.brush.shape == Tip::Oval {
            probe.paint_oval(layer, a, b, material)
        } else {
            probe.paint_rect(layer, a, b, material)
        };
        if changed {
            self.checkpoint();
            self.map = probe;
        }
    }

    /// Кладёт ли кисть пол по рисунку нижнего ([`map::Seep`]).
    pub(super) fn seeping(&self) -> bool {
        self.tool == Tool::Floor && !self.brush_erase && self.map.seeps(self.material)
    }

    /// Слой лёг не туда — на камни вместо швов: перевернуть его целиком, вместе с нарисованным.
    pub(super) fn flip_seep(&mut self) {
        let Some(m) = self.map.materials.get(self.material).cloned() else { return };
        let seep = match m.seep {
            map::Seep::Off => return,
            map::Seep::Low => map::Seep::High,
            map::Seep::High => map::Seep::Low,
        };
        self.checkpoint();
        self.map.materials[self.material].seep = seep;
    }

    /// Класть выбранный пол сперва в швы нижнего (или наоборот) либо обычным краем. Уже
    /// нарисованное не меняется: у такого слоя свой номер в палитре.
    pub(super) fn set_seep(&mut self, seep: map::Seep) {
        let mut probe = self.map.clone();
        let Some(i) = probe.material_with_seep(self.material, seep) else {
            self.error = Some("В карте уже 255 материалов — больше не помещается.".into());
            return;
        };
        if probe.materials.len() != self.map.materials.len() {
            self.checkpoint();
            self.map = probe;
        }
        self.material = i;
    }

    /// Второй угол рамки; с Shift у овала — квадрат, чтобы вышел круг.
    pub(super) fn drag_corner(&self, a: (i32, i32), b: (i32, i32), shift: bool) -> (i32, i32) {
        if !(shift && self.brush.shape == Tip::Oval) {
            return b;
        }
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs());
        (a.0 + n * if b.0 < a.0 { -1 } else { 1 }, a.1 + n * if b.1 < a.1 { -1 } else { 1 })
    }

    /// Один отпечаток кисти в точке карты. В пределах мазка точка получает самую
    /// большую силу из легших на неё отпечатков, а не их сумму: иначе мягкие края
    /// соседних отпечатков складываются, середина края выпирает, а углы квадратной
    /// кисти проседают. Докладывается только прибавка: слои смешиваются через
    /// множитель (1 − сила), и прибавка `(new − old) / (1 − old)` даёт ровно `new`.
    pub(super) fn dab(&mut self, w: [f32; 2]) {
        let mut brush = self.brush;
        if self.tool == Tool::Shade {
            brush.hardness = 1.0 - self.shade_soft;
        }
        // И кладёт такой слой, и стирает его один ползунок.
        if self.tool == Tool::Floor && self.map.seeps(self.material) {
            brush.flow = self.seep_flow;
        }
        let mut weights = mask::dab(self.map.rooms.w, self.map.rooms.h, &brush, w, self.dabs);
        self.dabs = self.dabs.wrapping_add(1);
        weights.retain_mut(|(i, v)| {
            let old = self.stroke_max.get(i).copied().unwrap_or(0.0);
            if *v <= old {
                return false;
            }
            self.stroke_max.insert(*i, *v);
            *v = if old >= 1.0 { 0.0 } else { (*v - old) / (1.0 - old) };
            *v > 0.0
        });
        if self.tool == Tool::Relief {
            let base = match &self.relief_base {
                Some(b) => b.clone(),
                None => return,
            };
            let mut relief = self.map.relief.take().unwrap_or_else(|| base.clone());
            if self.relief_mode == ReliefMode::Smooth {
                relief.smooth(&weights);
            } else {
                // Высота — от того, что было до мазка, по полной силе отпечатка:
                // сколько ни води, плато не выше заданного.
                let raw: Vec<(usize, f32)> = weights.iter().map(|&(i, _)| (i, self.stroke_max.get(&i).copied().unwrap_or(0.0))).collect();
                let done = self.sculpt(&base, &raw);
                for &(i, _) in &raw {
                    relief.data[i] = done.data[i];
                }
            }
            self.map.relief = Some(relief);
            if self.relief_fills() {
                self.map.paint(Layer::Floor, self.material, &weights);
            }
            return;
        }
        match self.tool {
            Tool::Shade if self.shade_erase => self.map.shade_fade(&weights),
            Tool::Shade => {
                // Темнеет до уровня по полной силе отпечатка, а не по прибавке.
                let raw: Vec<(usize, f32)> = weights.iter().map(|&(i, _)| (i, self.stroke_max.get(&i).copied().unwrap_or(0.0))).collect();
                self.map.shade_paint(&raw, self.shade_level);
            }
            Tool::Erase => self.map.erase(&weights),
            // Alt, как в Dungeondraft: кисть пола стирает свой материал, подземелья — комнаты.
            Tool::Floor if self.brush_erase => self.map.fade_material(self.material, &weights),
            Tool::Dungeon if self.brush_erase => self.map.erase_rooms(&weights),
            Tool::Dungeon => {
                let m = plain_floor(&mut self.map, self.material);
                self.map.paint(Layer::Rooms, m, &weights);
            }
            _ if self.seeping() => self.map.paint_seeping(self.material, &weights),
            _ => self.map.paint(Layer::Floor, self.material, &weights),
        }
        self.edges_dirty = true;
    }

    /// Ровный рельеф во всю карту с выбранными полосами кромок.
    pub(super) fn new_relief(&self) -> crate::relief::Relief {
        let mut r = crate::relief::Relief::for_cells(self.map.width, self.map.height);
        for s in library::Strip::ALL {
            *r.strip(s) = self.relief_strips[s as usize].clone();
        }
        r
    }

    /// Заливает ли кисть рельефа полом: «Сгладить» высот не создаёт — не заливает.
    fn relief_fills(&self) -> bool {
        self.relief_fill && self.relief_mode != ReliefMode::Smooth && self.material < self.map.materials.len()
    }

    /// Какой полосе кромки ярусов ждут картинку с полки. У «Ям и кочек» полос нет.
    pub(super) fn strip_wanted(&self) -> Option<library::Strip> {
        self.relief_strip.filter(|_| self.tool == Tool::Relief && !self.relief_small)
    }

    /// Полоса кромки с полки: в образец нового рельефа и в рельеф карты, если он есть.
    pub fn set_relief_strip(&mut self, s: library::Strip, key: String) {
        self.relief_strips[s as usize] = key.clone();
        if self.map.relief.as_mut().is_some_and(|r| *r.strip(s) != key) {
            self.checkpoint();
            if let Some(r) = &mut self.map.relief {
                *r.strip(s) = key;
            }
        }
    }

    /// Высоты после мазка по весам `weights` поверх `base` — по режиму кисти.
    pub(super) fn sculpt(&self, base: &crate::relief::Relief, weights: &[(usize, f32)]) -> crate::relief::Relief {
        let mut r = base.clone();
        let mode = match (self.relief_mode, self.relief_alt) {
            (ReliefMode::Raise, true) => ReliefMode::Lower,
            (ReliefMode::Lower, true) => ReliefMode::Raise,
            (m, _) => m,
        };
        match mode {
            ReliefMode::Smooth => {
                for _ in 0..3 {
                    r.smooth(weights);
                }
            }
            _ => {
                for &(i, v) in weights {
                    let b = base.data[i];
                    r.data[i] = match mode {
                        ReliefMode::Raise => b + self.relief_height * v,
                        ReliefMode::Lower => b - self.relief_height * v,
                        _ => b + (self.relief_target - b) * v,
                    };
                }
            }
        }
        r
    }

    /// Начало мазка: одна правка в истории на весь мазок.
    pub fn begin_stroke(&mut self, w: [f32; 2]) {
        if self.small_relief() {
            self.begin_dents(w);
            return;
        }
        self.checkpoint();
        if self.tool == Tool::Relief {
            let base = self.map.relief.clone().unwrap_or_else(|| self.new_relief());
            self.relief_target = base.at(w);
            self.relief_base = Some(base);
        }
        self.stroke_last = Some(w);
        self.stroke_tip = w;
        self.stroke_max.clear();
        self.dab(w);
    }

    /// Ведение мазка: отпечатки через равные промежутки, чтобы след был сплошным
    /// при любой скорости мыши.
    pub fn stroke_to(&mut self, w: [f32; 2]) {
        if self.dents_stroke.is_some() {
            self.dents_to(w);
            return;
        }
        let Some(last) = self.stroke_last else { return };
        self.stroke_tip = w;
        let gap = (self.brush.radius * if self.brush.shape == Tip::Spray { 0.8 } else { 0.3 }).max(0.08);
        let (dx, dy) = (w[0] - last[0], w[1] - last[1]);
        let d = (dx * dx + dy * dy).sqrt();
        let n = (d / gap).floor() as usize;
        for k in 1..=n {
            let t = k as f32 * gap / d;
            self.dab([last[0] + dx * t, last[1] + dy * t]);
        }
        if n > 0 {
            let t = n as f32 * gap / d;
            self.stroke_last = Some([last[0] + dx * t, last[1] + dy * t]);
        }
    }

    pub fn end_stroke(&mut self) {
        if self.dents_stroke.is_some() {
            self.end_dents();
            return;
        }
        if let Some(last) = self.stroke_last {
            // Последний отпечаток — под курсором, иначе мазок короче, чем вели.
            // Спрей не добиваем: лишнее пятно в конце заметно.
            let tip = self.stroke_tip;
            if self.brush.shape != Tip::Spray && (tip[0] - last[0]).abs() + (tip[1] - last[1]).abs() > 1e-3 {
                self.dab(tip);
            }
            self.stroke_last = None;
            self.relief_base = None;
            self.map.prune();
            self.edges_dirty = true;
            // Карту могли сохранить посреди мазка: конец его в файл не попал.
            self.dirty = true;
            // Правка началась с первым отпечатком, а карта менялась до последнего: всё, что
            // посчитано «раз на правку», пересчитать.
            self.rev += 1;
        }
    }

    /// Стены вокруг комнат; пересчитываются, только когда комнаты менялись.
    pub fn room_edges(&mut self) -> &[Segment] {
        if self.edges_dirty {
            let edges = self.map.room_edges();
            self.map.sync_edge_looks(&edges);
            self.edges = edges;
            self.edges_dirty = false;
        }
        &self.edges
    }

    /// Отрезки выбранной стены комнаты: прямой участок или весь её контур.
    pub(super) fn edge_run(&self, key: (i32, i32), whole: bool) -> Vec<Segment> {
        for line in mask::join(self.edges.clone()) {
            let Some(k) = line.windows(2).position(|p| map::edge_key(&(p[0], p[1])) == key) else { continue };
            let seg = |i: usize| (line[i], line[i + 1]);
            if whole {
                return (0..line.len() - 1).map(seg).collect();
            }
            let dir = |p: [f32; 2], q: [f32; 2]| {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                [dx / l, dy / l]
            };
            let d0 = dir(line[k], line[k + 1]);
            let same = |i: usize| {
                let e = dir(line[i], line[i + 1]);
                d0[0] * e[0] + d0[1] * e[1] > 0.9995
            };
            let (mut s, mut e) = (k, k);
            while s > 0 && same(s - 1) {
                s -= 1;
            }
            while e + 2 < line.len() && same(e + 1) {
                e += 1;
            }
            return (s..=e).map(seg).collect();
        }
        Vec::new()
    }

    /// Все стоящие стены — в один вид.
    pub(super) fn apply_wall_style_to_all(&mut self) {
        self.checkpoint();
        let st = self.map.wall_style.clone();
        let edges = self.room_edges().to_vec();
        self.map.set_edge_look(&edges, &st);
        for w in &mut self.map.walls {
            w.style = None;
        }
    }

    /// Вид бордюра: вид стены (своей или общий), но не толще [`CURB_WIDTH`].
    pub(super) fn curb_style(&self, own: Option<&map::WallStyle>) -> map::WallStyle {
        let st = own.cloned().unwrap_or_else(|| self.map.wall_style.clone());
        map::WallStyle { width: st.width.min(CURB_WIDTH), ..st }
    }

    /// Поставить начатую стену на карту. Из одной точки стены не бывает. Продолжение
    /// стены (Ctrl у её конца) заменяет её; слитая с ней другая стена убирается.
    pub fn finish_wall(&mut self, closed: bool) {
        let points = std::mem::take(&mut self.draft);
        let mut bends = std::mem::take(&mut self.draft_bends);
        let (join, merge) = (self.wall_join.take(), self.wall_merge.take());
        if points.len() < 2 {
            return;
        }
        self.checkpoint();
        let closed = closed && points.len() >= 3;
        bends.resize(if closed { points.len() } else { points.len() - 1 }, 0.0);
        let bends = if bends.iter().all(|&b| b == 0.0) { Vec::new() } else { bends };
        let mut join = join.filter(|&i| i < self.map.walls.len());
        if let Some(j) = merge.filter(|&j| j < self.map.walls.len() && Some(j) != join) {
            self.map.walls.remove(j);
            join = join.map(|i| if i > j { i - 1 } else { i });
        }
        match join {
            Some(i) => {
                let w = &mut self.map.walls[i];
                (w.points, w.closed, w.bends) = (points, closed, bends);
                self.sel = Some(Sel::Wall(i));
            }
            None => {
                // Бордюр — низкий и тонкий; вид — как у всех стен, только тоньше.
                let style = self.wall_low.then(|| self.curb_style(None));
                self.map.walls.push(Wall { closed, points, bends, low: self.wall_low, style });
                self.sel = Some(Sel::Wall(self.map.walls.len() - 1));
            }
        }
    }

    /// Конец нарисованной (незамкнутой) стены у точки: номер стены и начало ли это.
    pub(super) fn wall_end_at(&self, p: [f32; 2]) -> Option<(usize, bool)> {
        let near = |q: [f32; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) <= PICK;
        self.map.walls.iter().enumerate().filter(|(_, w)| !w.closed && w.points.len() >= 2).find_map(|(i, w)| {
            if near(w.points[w.points.len() - 1]) {
                Some((i, false))
            } else if near(w.points[0]) {
                Some((i, true))
            } else {
                None
            }
        })
    }

    /// Ctrl у конца стены, как в Dungeondraft: без начатой стены — продолжить эту
    /// (её вершины уходят в черновик, щёлкнутый конец — последним); с начатой —
    /// слить с этой и закончить. Свой же второй конец — замкнуть.
    pub(super) fn join_wall_at(&mut self, p: [f32; 2]) {
        let Some((i, at_start)) = self.wall_end_at(p) else { return };
        // Прогибы по ходу: при обратном ходе порядок обратный и знак другой.
        let oriented = |w: &Wall, reverse: bool| -> (Vec<[f32; 2]>, Vec<f32>) {
            let n = w.points.len() - 1;
            let bends: Vec<f32> = (0..n).map(|k| w.bend(k)).collect();
            if reverse { (w.points.iter().rev().copied().collect(), bends.iter().rev().map(|b| -b).collect()) } else { (w.points.clone(), bends) }
        };
        if self.draft.is_empty() {
            let (pts, bends) = oriented(&self.map.walls[i], at_start);
            self.draft = pts;
            self.draft_bends = bends;
            self.wall_join = Some(i);
            return;
        }
        if self.wall_join == Some(i) {
            self.finish_wall(true);
            return;
        }
        let (pts, bends) = oriented(&self.map.walls[i], !at_start);
        // Последняя вершина начатой уже на этом конце — соединительного отрезка нет.
        let skip = usize::from(self.draft.last().is_some_and(|l| (l[0] - pts[0][0]).hypot(l[1] - pts[0][1]) < 1e-3));
        self.draft_bends.resize(self.draft.len() - 1, 0.0);
        if skip == 0 {
            self.draft_bends.push(0.0);
        }
        self.draft_bends.extend(bends);
        self.draft.extend(pts.into_iter().skip(skip));
        self.wall_merge = Some(i);
        self.finish_wall(false);
    }
}
