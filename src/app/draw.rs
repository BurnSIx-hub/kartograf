//! Отрисовка карты: общий порядок, предметы, двери и окна.

use super::*;

/// Кэши отрисовки этажа ниже текущего ([`App::draw_below`]): у текущего они в самом
/// `App`, а этаж ниже рисуется каждый кадр — свои, чтобы этажи не вытесняли друг друга.
#[derive(Default)]
pub(super) struct UnderCache {
    /// `App::rev`, при котором сверены стены комнат, и отпечаток маски комнат.
    rev: u64,
    rooms: u64,
    edges: Vec<Segment>,
    relief_look: Option<(u64, std::rc::Rc<crate::relief::Look>)>,
    tree_shade: Option<(u64, Option<std::rc::Rc<Mask>>)>,
    outline_cache: std::collections::HashMap<u64, (egui::TextureHandle, [f32; 2], [f32; 2])>,
    outline_last: std::collections::HashMap<usize, u64>,
    roof_jobs: std::collections::HashMap<u64, super::draw_ground::RoofJob>,
    wall_lines: Option<(u64, std::rc::Rc<WallLines>)>,
    hung: Option<(u64, std::rc::Rc<Vec<(Segment, f32)>>)>,
    props_index: super::prop_index::PropIndex,
}

/// Стены комнат целыми ломаными (за вычетом проёмов) по виду стены, у каждой — рамка.
pub(super) type WallLines = Vec<(map::WallStyle, Vec<(crate::grid::Rect, Vec<[f32; 2]>)>)>;

/// Поставленная стена у стен комнат. `under` — её начало и конец, упёртые в стену комнаты
/// (бортик лестницы, перегородка): такая уходит под стену, поверх она ложилась накладкой до
/// наружной грани. `flip` — она продолжает стену комнаты, но кладкой в другую сторону.
#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
pub(super) struct WallEnds {
    under: [bool; 2],
    flip: bool,
}

/// Смотрит ли верх картинки стены, идущей от `a` к `b`, наружу от комнаты. Не край комнаты — нет ответа.
fn faces_out(a: [f32; 2], b: [f32; 2], rooms: &Mask) -> Option<bool> {
    const OFF: f32 = 0.2;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(1e-6);
    let (n, m) = ([-dy / len * OFF, dx / len * OFF], [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
    let floor = |s: f32| rooms.get(((m[0] + n[0] * s) * mask::RES as f32).floor() as isize, ((m[1] + n[1] * s) * mask::RES as f32).floor() as isize) >= 128;
    match (floor(1.0), floor(-1.0)) {
        (false, true) => Some(true),
        (true, false) => Some(false),
        _ => None,
    }
}

/// Ломаная стены комнаты — верхом картинки наружу: у кладки с уступом или видимой гранью
/// стороны разные, а направление кусков у маски случайное.
fn face_out(line: &mut [[f32; 2]], rooms: &Mask) {
    let long = |s: &&[[f32; 2]]| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]);
    let side = line.windows(2).filter(|s| faces_out(s[0], s[1], rooms).is_some()).max_by(|x, y| long(x).total_cmp(&long(y))).and_then(|s| faces_out(s[0], s[1], rooms));
    if side == Some(false) {
        line.reverse();
    }
}

/// Стена `w` у стен комнат `edges` (`grid` — сетка их рамок).
fn wall_ends(w: &map::Wall, edges: &[Segment], grid: &crate::grid::Grid, rooms: &Mask) -> WallEnds {
    let n = w.points.len();
    if w.closed || n < 2 {
        return WallEnds::default();
    }
    let mut out = WallEnds::default();
    for (end, next) in [(0, 1), (n - 1, n - 2)] {
        let (p, q) = (w.points[end], w.points[next]);
        // Куда стена идёт сама: у начала — от конца внутрь, у конца — наоборот.
        let dir = if end == 0 { [q[0] - p[0], q[1] - p[1]] } else { [p[0] - q[0], p[1] - q[1]] };
        let (mut across, mut along) = (false, false);
        for k in grid.near(crate::grid::grow([p[0], p[1], p[0], p[1]], 0.1)) {
            let (a, b) = edges[k as usize];
            if map::segment_distance(p, a, b) >= 0.06 {
                continue;
            }
            let e = [b[0] - a[0], b[1] - a[1]];
            // Упирается — подходит к краю под углом. Бортик, идущий вдоль стены, остаётся
            // поверх, даже когда дотянут до угла и там касается стены поперёк.
            if (dir[0] * e[1] - dir[1] * e[0]).abs() > 0.5 * dir[0].hypot(dir[1]) * e[0].hypot(e[1]) {
                across = true;
                continue;
            }
            if !along && !w.low && let Some(face) = faces_out(a, b, rooms) {
                out.flip = face != (dir[0] * e[0] + dir[1] * e[1] > 0.0);
            }
            along = true;
        }
        out.under[usize::from(end != 0)] = across && !along;
    }
    out
}

impl App {
    /// Этажи ниже — под текущим, как в Foundry: сквозь пустоту верхнего этажа и дыры
    /// его пола (решётка люка, световой люк) видно, что внизу. Крыша этажа ниже,
    /// больше чем наполовину накрытая полом выше, не рисуется — сквозь люк видна
    /// каюта, а не её крыша. В выгрузке для Foundry пустота снимается пустой: там
    /// нижний этаж показывает сама сцена. Возвращает, нарисован ли хоть один.
    fn draw_below(&mut self, painter: &egui::Painter, canvas: Rect) -> bool {
        let k = self.level;
        if k == 0 || self.underlay != 0 || self.export.as_ref().is_some_and(|e| !e.picture) {
            return false;
        }
        // Какие крыши этажа j накрыты полом этажей выше него (до текущего включительно).
        let hidden: Vec<(Vec<usize>, Vec<usize>)> = (0..k)
            .map(|j| {
                let above: Vec<&Map> = (j + 1..k).map(|a| &self.levels[a]).chain(std::iter::once(&self.map)).collect();
                let m = &self.levels[j];
                let rects = m.roofs.iter().enumerate().filter(|(_, r)| map::under_floor(&r.outline(), &above)).map(|(i, _)| i).collect();
                let outlines = m.outline_roofs.iter().enumerate().filter(|(_, r)| r.pieces.first().and_then(|p| p.rings.first()).is_some_and(|ring| map::under_floor(ring, &above))).map(|(i, _)| i).collect();
                (rects, outlines)
            })
            .collect();
        let sel = self.sel.take();
        let picked = std::mem::take(&mut self.picked);
        let edges_dirty = self.edges_dirty;
        for (j, (rects, outlines)) in hidden.into_iter().enumerate() {
            std::mem::swap(&mut self.map, &mut self.levels[j]);
            let mut c = self.under.remove(&j).unwrap_or_default();
            // Стены комнат — заново, только если маска комнат этого этажа сменилась.
            if c.rev != self.rev || c.edges.is_empty() {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                // Отпечаток, а не все точки: у копии маски он тот же, у правленой — новый.
                (self.map.rooms.w, self.map.rooms.h, self.map.rooms.stamp()).hash(&mut h);
                let rooms = h.finish();
                if rooms != c.rooms || c.rev == 0 {
                    c.edges = self.map.room_edges();
                    c.rooms = rooms;
                }
                c.rev = self.rev;
            }
            std::mem::swap(&mut self.edges, &mut c.edges);
            std::mem::swap(&mut self.relief_look, &mut c.relief_look);
            std::mem::swap(&mut self.tree_shade, &mut c.tree_shade);
            std::mem::swap(&mut self.outline_cache, &mut c.outline_cache);
            std::mem::swap(&mut self.outline_last, &mut c.outline_last);
            std::mem::swap(&mut self.roof_jobs, &mut c.roof_jobs);
            std::mem::swap(&mut self.wall_lines, &mut c.wall_lines);
            std::mem::swap(&mut self.hung, &mut c.hung);
            self.swap_props_index(&mut c.props_index);
            self.edges_dirty = false;
            let keep = (self.map.roofs.clone(), self.map.outline_roofs.clone());
            let mut i = 0;
            self.map.roofs.retain(|_| (!rects.contains(&i), i += 1).0);
            i = 0;
            self.map.outline_roofs.retain(|_| (!outlines.contains(&i), i += 1).0);
            self.underlay = if j == 0 { 1 } else { 2 };
            self.under_level = j + 1;
            self.draw(painter, canvas);
            self.under_level = 0;
            self.underlay = 0;
            (self.map.roofs, self.map.outline_roofs) = keep;
            std::mem::swap(&mut self.edges, &mut c.edges);
            std::mem::swap(&mut self.relief_look, &mut c.relief_look);
            std::mem::swap(&mut self.tree_shade, &mut c.tree_shade);
            std::mem::swap(&mut self.outline_cache, &mut c.outline_cache);
            std::mem::swap(&mut self.outline_last, &mut c.outline_last);
            std::mem::swap(&mut self.roof_jobs, &mut c.roof_jobs);
            std::mem::swap(&mut self.wall_lines, &mut c.wall_lines);
            std::mem::swap(&mut self.hung, &mut c.hung);
            self.swap_props_index(&mut c.props_index);
            self.under.insert(j, c);
            std::mem::swap(&mut self.map, &mut self.levels[j]);
        }
        self.edges_dirty = edges_dirty;
        self.sel = sel;
        self.picked = picked;
        true
    }

    /// Выходы с лестниц этажа ниже в стенах рисуемого этажа: выгрузка в них стену размыкает
    /// ([`super::exporting::open_flight_exits`]), и рисунок обязан — иначе фишка шла бы сквозь
    /// нарисованный камень. Раз на правку.
    pub(super) fn flight_exits(&mut self) -> std::rc::Rc<Vec<map::Portal>> {
        let k = if self.under_level > 0 { self.under_level - 1 } else { self.level };
        if let Some((rev, gaps)) = self.exits.get(&k)
            && *rev == self.rev
        {
            return gaps.clone();
        }
        let below = k.checked_sub(1).and_then(|b| self.levels.get(b));
        let flights = below.map(|m| map::passages(&m.props, &|p| crate::ground3d::flight_by_name(&p.asset))).unwrap_or_default();
        let gaps = if flights.is_empty() {
            Vec::new()
        } else {
            let mut segs = self.room_edges().to_vec();
            segs.extend(self.map.walls.iter().filter(|w| !w.low).flat_map(|w| w.segments().collect::<Vec<_>>()));
            let segs = map::cut_portals(&segs, &self.map.portals);
            // Пол нужен у концов марша и чуть дальше ([`crate::ground3d::flight_exit`]).
            let ends: Vec<([f32; 2], f32)> = flights.iter().map(|(p, _)| (p.pos, (p.size[0].hypot(p.size[1]) * p.scale) / 2.0 + 1.0)).collect();
            let up = crate::scene3d::Cover::of_map(&self.map, &ends);
            let gap = |(p, parts): &(Prop, Vec<usize>)| crate::ground3d::flight_exit(p, parts.len() > 1, &up, &segs);
            flights.iter().filter_map(gap).map(|(a, b)| map::Portal { a, b, kind: PortalKind::Opening, asset: None, frame: None }).collect()
        };
        let gaps = std::rc::Rc::new(gaps);
        self.exits.insert(k, (self.rev, gaps.clone()));
        gaps
    }

    /// Как поставленные стены ложатся к стенам комнат ([`WallEnds`]) — раз на правку тех и других.
    pub(super) fn wall_ends(&mut self) -> std::rc::Rc<Vec<WallEnds>> {
        use std::hash::{Hash, Hasher};
        let k = if self.under_level > 0 { self.under_level - 1 } else { self.level };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.map.rooms.w, self.map.rooms.h, self.map.rooms.stamp()).hash(&mut h);
        for w in &self.map.walls {
            (w.closed, w.low, w.points.len()).hash(&mut h);
            for p in &w.points {
                p.map(f32::to_bits).hash(&mut h);
            }
        }
        let key = h.finish();
        if let Some((was, ends)) = self.wall_ends.get(&k)
            && *was == key
        {
            return ends.clone();
        }
        let edges = if self.map.walls.is_empty() { Vec::new() } else { self.room_edges().to_vec() };
        let grid = crate::grid::Grid::new(&edges.iter().map(|s| crate::grid::bounds(&[s.0, s.1])).collect::<Vec<_>>(), 8.0);
        let ends = std::rc::Rc::new(self.map.walls.iter().map(|w| wall_ends(w, &edges, &grid, &self.map.rooms)).collect::<Vec<_>>());
        self.wall_ends.insert(k, (key, ends.clone()));
        ends
    }

    /// Стена для рисования — без проёмов карты и выходов с лестниц `exits`.
    fn cut_drawn(&self, segs: &[Segment], exits: &[map::Portal], width: f32) -> Vec<Segment> {
        let cut = map::cut_portals_wide(segs, &self.map.portals, width / 2.0);
        if exits.is_empty() { cut } else { map::cut_portals_wide(&cut, exits, width / 2.0) }
    }

    /// Стены комнат по всей карте целыми ломаными — раз на правку комнат, проёмов или
    /// вида стен, а не каждый кадр. Окно берёт из них свои по рамкам.
    fn full_wall_lines(&mut self) -> std::rc::Rc<WallLines> {
        let exits = self.flight_exits();
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.map.rooms.w, self.map.rooms.h, self.map.rooms.stamp()).hash(&mut h);
        for p in self.map.portals.iter().chain(exits.iter()) {
            (p.a.map(f32::to_bits), p.b.map(f32::to_bits), std::mem::discriminant(&p.kind)).hash(&mut h);
        }
        self.map.edge_looks.hash(&mut h);
        for st in self.map.wall_looks.iter().chain(std::iter::once(&self.map.wall_style)) {
            st.width.to_bits().hash(&mut h);
            match &st.paint {
                Paint::Color(c) => (0u8, c).hash(&mut h),
                Paint::Texture(k) => (1u8, k).hash(&mut h),
            }
        }
        let key = h.finish();
        if let Some((k, lines)) = &self.wall_lines
            && *k == key
        {
            return lines.clone();
        }
        let mut looks: Vec<(map::WallStyle, Vec<Segment>)> = Vec::new();
        for s in self.room_edges().to_vec() {
            let st = self.map.edge_look(map::edge_key(&s));
            match looks.iter_mut().find(|l| l.0 == st) {
                Some(l) => l.1.push(s),
                None => looks.push((st, vec![s])),
            }
        }
        let out: WallLines = looks
            .into_iter()
            .map(|(st, segs)| {
                let cut = self.cut_drawn(&segs, &exits, st.width);
                let lines = mask::join(cut).into_iter().filter(|l| !l.is_empty()).map(|mut l| {
                    face_out(&mut l, &self.map.rooms);
                    (crate::grid::bounds(&l), l)
                });
                let lines = lines.collect();
                (st, lines)
            })
            .collect();
        let rc = std::rc::Rc::new(out);
        self.wall_lines = Some((key, rc.clone()));
        rc
    }

    /// Стены над глубокими ямами (под ними пусто) и отпечаток того, из чего они собраны: раз на
    /// правку стен или рельефа. Рвут их только проёмы и выходы с лестниц: у двери есть порог, у
    /// окна — подоконник.
    pub(super) fn hung_walls(&mut self) -> (u64, std::rc::Rc<Vec<(Segment, f32)>>) {
        use std::hash::{Hash, Hasher};
        // В её отпечатке — комнаты, проёмы, выходы и толщины.
        self.full_wall_lines();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.wall_lines.as_ref().map(|w| w.0).hash(&mut h);
        let style = self.map.wall_style.width;
        for w in &self.map.walls {
            (w.points.len(), w.closed, w.low, w.is_decor(), w.style.as_ref().map_or(style, |s| s.width).to_bits()).hash(&mut h);
            w.points.iter().for_each(|p| p.map(f32::to_bits).hash(&mut h));
            w.bends.iter().for_each(|b| b.to_bits().hash(&mut h));
        }
        if let Some(d) = &self.map.dents {
            d.masks().for_each(|(k, m)| (k, m.stamp()).hash(&mut h));
        }
        let key = h.finish();
        if let Some((k, walls)) = &self.hung
            && *k == key
        {
            return (key, walls.clone());
        }
        self.room_edges();
        let exits = self.flight_exits();
        let walls = self.map.walls_by_dents(&self.edges);
        let walls = std::rc::Rc::new(self.map.dents.as_ref().map_or_else(Vec::new, |d| {
            let sunk = d.sunken(&walls.iter().map(|w| w.0).collect::<Vec<_>>());
            let openings: Vec<map::Portal> = self.map.portals.iter().filter(|p| p.kind == PortalKind::Opening).cloned().collect();
            let (openings, exits) = (&openings, &exits);
            let hung = |low: bool| {
                let these = walls.iter().zip(&sunk).filter(move |(w, sunk)| w.1 == low && !**sunk).map(|(w, _)| w.0);
                d.undermined(these).into_iter().flat_map(move |(s, half)| {
                    let cut = map::cut_portals_wide(&[s], openings, half);
                    (if low { cut } else { map::cut_portals_wide(&cut, exits, half) }).into_iter().map(move |s| (s, half)).collect::<Vec<_>>()
                })
            };
            hung(false).chain(hung(true)).map(|(s, half)| (s, self.map.wall_face(s, half))).collect::<Vec<_>>()
        }));
        self.hung = Some((key, walls.clone()));
        (key, walls)
    }

    pub(super) fn draw(&mut self, painter: &egui::Painter, canvas: Rect) {
        let cam = self.cam;
        let s = cam.scale;
        let (mw, mh) = (self.map.width as i32, self.map.height as i32);
        let map_rect = cam.map_rect(canvas, self.map.width, self.map.height);
        // Ручки, рамки, сетка, подписи — только у текущего этажа, не у видного под ним.
        let ui = self.underlay == 0;
        if ui {
            self.outline_pending = false;
        }
        // Пустота: где на этаже ничего не нарисовано. В выгрузке верхнего этажа она
        // снимается чёрной и белой — по разнице снимков фон там выходит прозрачным.
        // В окне и на картинке под пустотой — этажи ниже ([`App::draw_below`]).
        let void = match self.export.as_ref().and_then(|e| e.void()) {
            Some(true) => Color32::WHITE,
            Some(false) => Color32::BLACK,
            None => Color32::from_gray(38),
        };
        let t = crate::plat::Instant::now();
        let below = ui && self.draw_below(painter, canvas);
        if below {
            self.prof.add("below", t);
        }
        if !below && self.underlay != 2 {
            painter.rect_filled(map_rect, 0.0, void);
        }
        // Образец под картой — виден там, где ещё ничего не нарисовано.
        self.draw_trace(painter, canvas, false);

        // Рисуется только видимая часть: на большой карте при сильном приближении
        // остальное всё равно за краем окна.
        let (tl, br) = (cam.to_world(canvas, canvas.min), cam.to_world(canvas, canvas.max));
        let view = Rect::from_min_max(pos2(tl[0], tl[1]), pos2(br[0], br[1]));
        let (x0, x1) = ((tl[0].floor() as i32).max(0), (br[0].ceil() as i32).min(mw));
        let (y0, y1) = ((tl[1].floor() as i32).max(0), (br[1].ceil() as i32).min(mh));

        // Пол: местность, затем пол комнат, обрезанный по самим комнатам.
        let t = crate::plat::Instant::now();
        let terrain = std::mem::take(&mut self.map.terrain);
        let room_floor = std::mem::take(&mut self.map.room_floor);
        for (k, coat) in terrain.iter().enumerate() {
            self.draw_coat(painter, canvas, coat, &terrain[k + 1..], &terrain[..k], None, view, 0x1000 + k as u64);
        }
        let rooms = std::mem::replace(&mut self.map.rooms, Mask::new(0, 0));
        for (k, coat) in room_floor.iter().enumerate() {
            self.draw_coat(painter, canvas, coat, &room_floor[k + 1..], &room_floor[..k], Some(&rooms), view, 0x2000 + k as u64);
        }
        self.map.terrain = terrain;
        self.map.room_floor = room_floor;
        self.map.rooms = rooms;
        self.prof.add("ground", t);

        let t = crate::plat::Instant::now();
        let relief = self.relief_look();
        self.prof.add("relief", t);

        // Дороги и реки — поверх пола.
        let t = crate::plat::Instant::now();
        let paths = std::mem::take(&mut self.map.paths);
        // Дороги, которых больше нет, — из кэша вон.
        let under = self.under_level as u32;
        self.path_cache.retain(|(level, i), _| *level != under || (*i as usize) < paths.len());
        for (i, path) in paths.iter().enumerate() {
            self.draw_path(painter, canvas, path, i as u32);
        }
        self.map.paths = paths;
        self.prof.add("paths", t);

        // Мелкий рельеф: ямы, кочки, колеи — на всей земле, вместе с дорогами. Он меняет то, что
        // уже нарисовано, поэтому — сразу за полом и до всего, что на полу стоит.
        let t = crate::plat::Instant::now();
        self.draw_dents(painter, canvas, view);
        self.prof.add("small relief", t);
        let t = crate::plat::Instant::now();

        // Затемнение ярусов и их тени — поверх пола и дорог.
        if let Some(look) = &relief {
            let black = Material { name: String::new(), paint: Paint::Color([10, 14, 26]), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() };
            self.draw_mask(painter, canvas, &black, &look.dark, &[], &[], None, view, 0x3000);
        }

        // По кромкам ярусов полосы — осыпь под обрывом, гребни уступов, стенки
        // обрывов — поверх затемнения: стенка не тонет в тени нижнего яруса.
        // Гребень под дорогой гаснет: тропа идёт через уступ.
        if let Some(look) = &relief {
            let (face, ridge, under) = self.map.relief.as_ref().map(|r| (r.face_key(), r.ridge_key(), r.under_key())).unwrap_or_default();
            for (e, fade) in look.edges.iter().zip(&look.fade).filter(|(e, _)| e.kind == crate::relief::EdgeKind::Cliff) {
                let inner = e.width.iter().map(|w| w * 0.85).collect::<Vec<_>>();
                let outer = e.width.iter().map(|w| w * 0.85 + crate::relief::UNDER_WIDTH * (0.5 + 0.5 * (w / 1.2).min(1.0))).collect::<Vec<_>>();
                self.draw_relief_strip(painter, canvas, &under, e, &inner, &outer, fade, view);
            }
            for (e, fade) in look.edges.iter().zip(&look.fade).filter(|(e, _)| e.kind == crate::relief::EdgeKind::Ridge) {
                // Трава кромки — на верхнем ярусе, у полос гребня она в верхней пятой части.
                let inner = vec![-0.16; e.points.len()];
                self.draw_relief_strip(painter, canvas, &ridge, e, &inner, &e.width, fade, view);
            }
            for (e, fade) in look.edges.iter().zip(&look.fade).filter(|(e, _)| e.kind == crate::relief::EdgeKind::Cliff) {
                // Кромка чуть заходит на высокий ярус: рваный верх полосы ложится на край.
                let inner = vec![-0.12; e.points.len()];
                self.draw_relief_strip(painter, canvas, &face, e, &inner, &e.width, fade, view);
            }
        }

        self.prof.add("relief", t);
        // Помосты — на полу: нарисованная тень и тени крон ложатся и на них.
        let t = crate::plat::Instant::now();
        self.draw_platforms(painter, canvas);
        self.prof.add("platforms", t);

        // Нарисованная тень — поверх пола и дорог.
        let t = crate::plat::Instant::now();
        if let Some(shade) = self.map.shade.take() {
            let black = Material { name: String::new(), paint: Paint::Color([0, 0, 0]), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() };
            self.draw_mask(painter, canvas, &black, &shade, &[], &[], None, view, 0x4000);
            self.map.shade = Some(shade);
        }
        // Тени крон — там же: на полу, под предметами и стенами.
        if let Some(trees) = self.tree_shade() {
            let black = Material { name: String::new(), paint: Paint::Color([0, 0, 0]), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() };
            self.draw_mask(painter, canvas, &black, &trees, &[], &[], None, view, 0x5000);
        }
        self.prof.add("shade", t);

        let exporting = self.export.is_some();
        // Проходы выгрузки с тайлами: пол без стен — или одни стены (с их тенью,
        // окнами, косяками и слоем «над стенами») на чёрном и на белом.
        let pass = self.export.as_ref().and_then(|e| e.pass());
        let (floor_only, walls_only) = (pass == Some(0), matches!(pass, Some(1 | 2)));
        if walls_only {
            painter.rect_filled(canvas, 0.0, if pass == Some(1) { Color32::BLACK } else { Color32::WHITE });
        }
        // Протянутая заливка — рамкой, пока кнопку не отпустили.
        if let (Some(a), Some(p)) = (self.drag_from, self.hover.filter(|_| !exporting && ui)) {
            let b = self.drag_corner(a, cam.cell(canvas, p), painter.ctx().input(|i| i.modifiers.shift));
            let r = Rect::from_min_max(
                cam.to_screen(canvas, [a.0.min(b.0) as f32, a.1.min(b.1) as f32]),
                cam.to_screen(canvas, [a.0.max(b.0) as f32 + 1.0, a.1.max(b.1) as f32 + 1.0]),
            );
            let blue = Color32::from_rgb(120, 180, 255);
            if self.brush.shape == Tip::Oval {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, blue.gamma_multiply(0.4)), egui::StrokeKind::Inside);
                let n = 72;
                let pts: Vec<Pos2> = (0..n)
                    .map(|k| {
                        let t = k as f32 / n as f32 * std::f32::consts::TAU;
                        r.center() + vec2(t.cos() * r.width() / 2.0, t.sin() * r.height() / 2.0)
                    })
                    .collect();
                painter.add(Shape::closed_line(pts, Stroke::new(2.0, blue)));
            } else {
                painter.rect_stroke(r.intersect(map_rect), 0.0, Stroke::new(2.0, blue), egui::StrokeKind::Inside);
            }
            let (w, h) = ((a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1);
            painter.text(r.right_bottom() + vec2(6.0, 4.0), egui::Align2::LEFT_TOP, format!("{w}×{h}"), egui::FontId::proportional(13.0), blue);
        }

        // Сетка. На мелком масштабе она сливается в сплошной фон — тогда её нет.
        // В выгрузке сетки нет: её рисует сам VTT.
        if s >= 10.0 && !exporting && ui && self.settings.grid {
            let grid = Stroke::new(1.0, Color32::from_black_alpha(60));
            for x in x0..=x1 {
                painter.line_segment([cam.to_screen(canvas, [x as f32, y0 as f32]), cam.to_screen(canvas, [x as f32, y1 as f32])], grid);
            }
            for y in y0..=y1 {
                painter.line_segment([cam.to_screen(canvas, [x0 as f32, y as f32]), cam.to_screen(canvas, [x1 as f32, y as f32])], grid);
            }
        }
        if !exporting && ui {
            painter.rect_stroke(map_rect, 0.0, Stroke::new(1.0, Color32::from_gray(90)), egui::StrokeKind::Outside);
        }

        // Стены этажа ниже — пунктиром, чтобы верхний лёг на них.
        if !self.below.is_empty() && !exporting && ui {
            let ghost = Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 220, 140, 120));
            for (a, b) in &self.below {
                painter.add(Shape::dashed_line(&[cam.to_screen(canvas, *a), cam.to_screen(canvas, *b)], ghost, 6.0, 4.0));
            }
        }

        // Объекты — под стенами, как мебель у стены; что выше слоем — позже.
        let shadows = self.map.shadows.clone();
        if !walls_only {
            self.draw_props(painter, canvas, view, exporting, i16::MIN..map::ABOVE_WALLS, 1.0);
        }

        // Стены комнат и нарисованные вручную — за вычетом проёмов. Тени стен
        // ложатся и на объекты у стены.
        let t = crate::plat::Instant::now();
        let style = self.map.wall_style.clone();
        let mut looks: Vec<(map::WallStyle, Vec<Segment>)> = Vec::new();
        let te = crate::plat::Instant::now();
        // Стены и проёмы — только у окна, с запасом на тень (как поле куска в кэше
        // снимков) и толщину: на карте OSM 1000×1000 все стены города за кадр — 200 мс.
        let reach = (4.0 + 3.0 * (shadows.dist + shadows.blur)).min(32.0) + style.width.max(1.0);
        let near_view = |b: crate::grid::Rect| b[2] >= view.min.x - reach && b[0] <= view.max.x + reach && b[3] >= view.min.y - reach && b[1] <= view.max.y + reach;
        let exits = self.flight_exits();
        let room_edges: Vec<Segment> = self.room_edges().iter().copied().filter(|s| near_view(crate::grid::bounds(&[s.0, s.1]))).collect();
        let wall_seen: Vec<bool> = self.map.walls.iter().map(|w| {
            let pts: Vec<[f32; 2]> = w.segments().flat_map(|s| [s.0, s.1]).collect();
            !pts.is_empty() && near_view(crate::grid::bounds(&pts))
        }).collect();
        self.prof.add("walls_edges", te);
        let te = crate::plat::Instant::now();
        for &s in &room_edges {
            let st = self.map.edge_look(map::edge_key(&s));
            match looks.iter_mut().find(|l| l.0 == st) {
                Some(l) => l.1.push(s),
                None => looks.push((st, vec![s])),
            }
        }
        for l in &mut looks {
            l.1 = self.cut_drawn(&l.1, &exits, l.0.width);
        }
        self.prof.add("walls_looks", te);
        let te = crate::plat::Instant::now();
        if shadows.on && !floor_only {
            // Стена под крышей своей тени не даёт: её накрывает тень крыши, а вдвоём они
            // чернили двери и всё у стены на теневой стороне дома.
            let roofs = if self.roof_view == RoofView::Hidden && self.export.is_none() { Vec::new() } else { self.map.roofs.clone() };
            // Крыши у середины отрезка — из сетки их рамок: стен и крыш в городе тысячи.
            let roofs_grid = crate::grid::Grid::new(&roofs.iter().map(|r| crate::grid::bounds(&r.outline())).collect::<Vec<_>>(), 8.0);
            let open = |segs: &[Segment]| -> Vec<Segment> {
                // Середина — чуть в обе стороны от стены: стена на стыке двух крыш
                // (перегородка) тоже под крышей, хоть ни одна её не накрывает целиком.
                segs.iter()
                    .copied()
                    .filter(|s| {
                        let m = [(s.0[0] + s.1[0]) / 2.0, (s.0[1] + s.1[1]) / 2.0];
                        let (dx, dy) = (s.1[0] - s.0[0], s.1[1] - s.0[1]);
                        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                        let n = [-dy / l * 0.1, dx / l * 0.1];
                        !roofs_grid.near(crate::grid::grow([m[0], m[1], m[0], m[1]], 0.2)).into_iter().map(|k| &roofs[k as usize]).any(|r| r.contains(m) || r.contains([m[0] + n[0], m[1] + n[1]]) || r.contains([m[0] - n[0], m[1] - n[1]]))
                    })
                    .collect()
            };
            // Стены, разрезанные проёмами, что не под крышей, и склейка в ломаные — один раз
            // за кадр: слоёв тени до десяти, и каждый считал всё это заново.
            let walls_cut: Vec<(f32, Vec<Segment>)> = self
                .map
                .walls
                .iter()
                .zip(&wall_seen)
                .filter(|(_, seen)| **seen)
                .map(|(w, _)| {
                    let width = w.style.as_ref().map_or(style.width, |s| s.width);
                    (width, self.cut_drawn(&w.segments().collect::<Vec<_>>(), if w.low { &[] } else { &exits }, width))
                })
                .collect();
            let open_lines: Vec<(f32, Vec<Vec<[f32; 2]>>)> = looks.iter().map(|(st, edges)| (st.width, mask::join(open(edges)))).chain(walls_cut.iter().map(|(width, segs)| (*width, mask::join(open(segs))))).collect();
            for sh in shadows.layers() {
                for (width, lines) in &open_lines {
                    self.draw_wall_shadow_lines(painter, canvas, lines, *width, &sh);
                }
            }
            // У подножия — с обеих сторон и под крышей тоже: два слоя, узкий
            // потемнее и широкий посветлее, — край тает мягко.
            if shadows.ao > 0.0 {
                let all_lines: Vec<(f32, Vec<Vec<[f32; 2]>>)> = looks.iter().map(|(st, edges)| (st.width, mask::join(edges.clone()))).chain(walls_cut.iter().map(|(width, segs)| (*width, mask::join(segs.clone())))).collect();
                for (blur, part) in [(0.45, 0.55), (1.1, 0.45)] {
                    let sh = map::Shadows { dist: 0.0, blur, opacity: shadows.ao * part, fade: 0.0, ..shadows.clone() };
                    for (width, lines) in &all_lines {
                        self.draw_wall_shadow_lines(painter, canvas, lines, *width, &sh);
                    }
                }
            }
        }
        if let Some(Sel::Edge(key, whole)) = self.sel {
            let width = self.map.edge_look(key).width;
            for (a, b) in self.edge_run(key, whole) {
                painter.line_segment([cam.to_screen(canvas, a), cam.to_screen(canvas, b)], Stroke::new(width * s + 6.0, Color32::from_rgb(120, 180, 255)));
            }
        }
        self.prof.add("walls_shadow", te);
        let te = crate::plat::Instant::now();
        let walls = self.map.walls.clone();
        let ends = self.wall_ends();
        for first in [true, false] {
            if !first && !floor_only {
                let full = self.full_wall_lines();
                for (st, lines) in full.iter() {
                    let seen: Vec<Vec<[f32; 2]>> = lines.iter().filter(|(b, _)| near_view(*b)).map(|(_, l)| l.clone()).collect();
                    if !seen.is_empty() {
                        self.draw_wall_lines(painter, canvas, st, &seen, None);
                    }
                }
            }
            for (i, wall) in walls.iter().enumerate().filter(|(i, _)| wall_seen[*i] && (ends[*i].under != [false; 2]) == first) {
                let mut segs: Vec<Segment> = wall.segments().collect();
                let own = wall.style.as_ref().unwrap_or(&style);
                // Открытый конец ленты продлён на полширины — у упёртого он выглядывал бы
                // за стену там, где камень в ней уже: рисуем такой конец на полширины короче.
                let back = |from: [f32; 2], to: [f32; 2]| {
                    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                    let k = (own.width / 2.0 / (dx * dx + dy * dy).sqrt().max(1e-6)).min(0.5);
                    [from[0] + dx * k, from[1] + dy * k]
                };
                let under = ends[i].under;
                if under[0] && let Some(s) = segs.first_mut() {
                    s.0 = back(s.0, s.1);
                }
                if under[1] && let Some(s) = segs.last_mut() {
                    s.1 = back(s.1, s.0);
                }
                if self.sel == Some(Sel::Wall(i)) {
                    for (a, b) in &segs {
                        painter.line_segment([cam.to_screen(canvas, *a), cam.to_screen(canvas, *b)], Stroke::new(own.width * s + 6.0, Color32::from_rgb(120, 180, 255)));
                    }
                }
                if ends[i].flip {
                    segs = segs.iter().rev().map(|&(a, b)| (b, a)).collect();
                }
                if !floor_only {
                    let free = match under {
                        [true, false] => wall.points.last(),
                        [false, true] => wall.points.first(),
                        _ => None,
                    };
                    self.draw_walls(painter, canvas, own, &self.cut_drawn(&segs, if wall.low { &[] } else { &exits }, own.width), free.copied());
                }
            }
        }

        self.prof.add("walls_draw", te);
        let te = crate::plat::Instant::now();
        let portals: Vec<(usize, map::Portal)> = self.map.portals.iter().cloned().enumerate().filter(|(_, p)| near_view(crate::grid::bounds(&[p.a, p.b]))).collect();
        // Проём меряется по своей стене: у городской стены карты камень, а у домов
        // за ней фахверк — по общему виду косяки и подоконники домов раздувало.
        let edges = room_edges.clone();
        // Стена и отрезок у проёма — из сетки рамок (первый по номеру, как перебором):
        // проёмов и отрезков в городе тысячи, и перебор всех со всеми шёл каждый кадр.
        let (walls_grid, edges_grid) = if portals.is_empty() {
            Default::default()
        } else {
            // Стена без отрезков — без рамки (нечисла): сетку не растягивает, проверяется всегда.
            let wall_boxes: Vec<crate::grid::Rect> = walls
                .iter()
                .map(|w| {
                    let pts: Vec<[f32; 2]> = w.segments().flat_map(|s| [s.0, s.1]).collect();
                    if pts.is_empty() { [f32::NAN; 4] } else { crate::grid::bounds(&pts) }
                })
                .collect();
            let edge_boxes: Vec<crate::grid::Rect> = edges.iter().map(|s| crate::grid::bounds(&[s.0, s.1])).collect();
            (crate::grid::Grid::new(&wall_boxes, 8.0), crate::grid::Grid::new(&edge_boxes, 8.0))
        };
        for (i, portal) in portals.iter().map(|(i, p)| (*i, p)) {
            let c = portal.center();
            let near = crate::grid::grow([c[0], c[1], c[0], c[1]], 0.1);
            let own = walls_grid
                .near(near)
                .into_iter()
                .map(|k| &walls[k as usize])
                .find(|w| !w.low && w.distance(c) < 0.06)
                .map(|w| w.style.clone().unwrap_or_else(|| style.clone()))
                .or_else(|| edges_grid.near(near).into_iter().map(|k| edges[k as usize]).find(|s| map::segment_distance(c, s.0, s.1) < 0.06).map(|s| self.map.edge_look(map::edge_key(&s))))
                .unwrap_or_else(|| style.clone());
            if !floor_only {
                self.draw_portal(painter, canvas, portal, &own);
            }
            if self.sel == Some(Sel::Portal(i)) {
                painter.line_segment([cam.to_screen(canvas, portal.a), cam.to_screen(canvas, portal.b)], Stroke::new(3.0, Color32::from_rgb(120, 180, 255)));
            }
        }
        self.prof.add("walls_portals", te);
        self.prof.add("walls", t);

        // Изгиб: какую стену возьмёт протяжка и куда ляжет дуга стены комнаты.
        let blue = Color32::from_rgb(120, 180, 255);
        match self.bending {
            Some(Bend::Room { a, b, h }) if ui => {
                let q: Vec<Pos2> = map::arc_points(a, b, h).iter().map(|&p| cam.to_screen(canvas, p)).collect();
                painter.add(Shape::line(q, Stroke::new(3.0, blue)));
            }
            Some(_) => {}
            None if !ui => {}
            None => {
                let keys = painter.ctx().input(|i| i.modifiers.command && i.modifiers.shift);
                if keys && let Some(h) = self.hover.filter(|p| canvas.contains(*p)) {
                    let target = self.bend_target(cam.to_world(canvas, h));
                    if let Some(t) = target {
                        let (a, b) = self.bend_chord(t);
                        let k = match t {
                            Bend::Wall { wall, seg } => self.map.walls[wall].bend(seg),
                            Bend::Room { .. } => 0.0,
                        };
                        let q: Vec<Pos2> = map::arc_points(a, b, k).iter().map(|&p| cam.to_screen(canvas, p)).collect();
                        painter.add(Shape::line(q, Stroke::new(3.0, blue)));
                    }
                }
            }
        }

        // Группа выбранных и рамка выбора.
        if !exporting {
            let green = Color32::from_rgb(140, 220, 160);
            for &k in &self.picked {
                if let Some(p) = self.map.props.get(k) {
                    let q: Vec<Pos2> = p.corners().iter().map(|&c| cam.to_screen(canvas, c)).collect();
                    painter.add(Shape::closed_line(q, Stroke::new(1.5, green)));
                }
            }
            if let (Some(a), Some(h)) = (self.band_from, self.hover.filter(|_| ui)) {
                let r = Rect::from_two_pos(cam.to_screen(canvas, a), h);
                painter.rect(r, 0.0, Color32::from_rgba_unmultiplied(140, 220, 160, 25), Stroke::new(1.0, green), egui::StrokeKind::Middle);
            }
        }

        // Ручки выбранного объекта — поверх стен и всего остального.
        if let Some(Sel::Prop(i)) = self.sel
            && matches!(self.tool, Tool::Select | Tool::Object)
        {
            let (corners, turn) = grips(&self.map.props[i], TURN_LIFT_PX / s);
            let q: Vec<Pos2> = corners.iter().map(|&p| cam.to_screen(canvas, p)).collect();
            painter.add(Shape::closed_line(q.clone(), Stroke::new(1.5, blue)));
            let t = cam.to_screen(canvas, turn);
            painter.line_segment([q[0].lerp(q[1], 0.5), t], Stroke::new(1.5, blue));
            painter.circle(t, GRIP_PX * 0.8, Color32::from_gray(30), Stroke::new(2.0, blue));
            for c in q {
                painter.rect(Rect::from_center_size(c, vec2(GRIP_PX * 1.6, GRIP_PX * 1.6)), 2.0, Color32::from_gray(30), Stroke::new(2.0, blue), egui::StrokeKind::Middle);
            }
        }

        // Призрак того, что поставит щелчок.
        let hover = self.hover.filter(|p| canvas.contains(*p) && ui);
        match (self.tool, hover) {
            (Tool::Object, Some(h)) if self.object_prefab.is_some() => {
                let w = cam.to_world(canvas, h);
                let alt = painter.ctx().input(|i| i.modifiers.alt);
                let at = self.snap_pos(w, alt);
                if let Some((_, pf)) = self.object_prefab.and_then(|i| self.prefabs.get(i)) {
                    for ghost in pf.placed(at, self.object_rot) {
                        self.draw_prop(painter, canvas, &ghost, Color32::from_white_alpha(150));
                    }
                }
            }
            (Tool::Object, Some(h)) => {
                if let Some(asset) = self.object_asset.clone() {
                    let w = cam.to_world(canvas, h);
                    let alt = painter.ctx().input(|i| i.modifiers.alt);
                    let pos = self.snap_pos(w, alt);
                    let size = self.asset_size(&asset);
                    let ghost = Prop { asset, pos, size, rot: self.object_rot, scale: self.object_scale, shadow: None, light: None, canopy: None, layer: self.object_layer, tint: None, open: None, glow: None, sunk: None, flip: self.mirror_held, inspect: None, ground: false };
                    self.draw_prop(painter, canvas, &ghost, Color32::from_white_alpha(150));
                }
            }
            (Tool::Scatter, Some(h)) => {
                let alt = painter.ctx().input(|i| i.modifiers.alt);
                let color = if alt { Color32::from_rgb(255, 130, 110) } else { Color32::from_rgb(140, 220, 160) };
                painter.circle_stroke(h, self.scatter.radius * s, Stroke::new(1.5, color));
            }
            (Tool::Relief, Some(h)) if self.relief_small => self.dents_cursor(painter, h),
            (Tool::Dungeon | Tool::Floor | Tool::Erase | Tool::Shade | Tool::Relief, Some(h)) if !self.brush.shape.drags() => {
                // Контур кисти: куда ляжет мазок.
                let r = self.brush.radius * s;
                let alt = painter.ctx().input(|i| i.modifiers.alt);
                let erase = self.tool == Tool::Erase || (self.tool == Tool::Shade && alt) || (self.tool == Tool::Relief && ((self.relief_mode == ReliefMode::Lower) != alt));
                let color = if erase { Color32::from_rgb(255, 130, 110) } else { Color32::from_rgb(120, 180, 255) };
                let stroke = Stroke::new(1.5, color);
                match self.brush.shape {
                    Tip::Square => {
                        painter.rect_stroke(Rect::from_center_size(h, vec2(2.0 * r, 2.0 * r)), 0.0, stroke, egui::StrokeKind::Middle);
                    }
                    _ => {
                        painter.circle_stroke(h, r, stroke);
                    }
                }
                if self.brush.hardness < 0.95 {
                    let inner = (r * self.brush.hardness).max(2.0);
                    painter.circle_stroke(h, inner, Stroke::new(1.0, color.gamma_multiply(0.5)));
                }
            }
            (Tool::Wall, Some(h)) => {
                let (alt, shift) = painter.ctx().input(|i| (i.modifiers.alt, i.modifiers.shift));
                painter.circle_stroke(cam.to_screen(canvas, self.wall_point(h, alt, shift)), 6.0, Stroke::new(1.5, Color32::from_rgb(255, 200, 90)));
            }
            _ => {}
        }

        // Слой «над стенами» — между стенами и крышами.
        if !floor_only {
            self.draw_props(painter, canvas, view, exporting, map::ABOVE_WALLS..map::ON_ROOF, 1.0);
        }

        // Крыши — над всем, что в доме; тень их ложится и в выгрузку, а сами
        // они уходят в Foundry отдельными тайлами.
        // Картинка для ИИ и превью — с крышами, какие ей заказали; выгрузка — без них
        // (крыши уходят в Foundry тайлами).
        let roof_alpha = match &self.export {
            Some(e) if e.picture => e.roof_alpha,
            Some(_) => 0.0,
            None => self.roof_alpha(),
        };
        self.joined_rects.clear();
        let t = crate::plat::Instant::now();
        // Скрытые крыши — только в редакторе: в выгрузку они идут всегда, с тенями.
        if (self.roof_view != RoofView::Hidden || exporting) && !walls_only {
            let roofs = self.map.roofs.clone();
            if shadows.on {
                for (i, r) in roofs.iter().enumerate() {
                    self.draw_roof_shadow(painter, canvas, r, &shadows, &roofs, i);
                }
            }
            if roof_alpha > 0.0 {
                // Порядок — как у тайлов выгрузки: крыши по контуру, над ними прямоугольные
                // по номеру. Раньше шатёр апсиды ложился поверх кровли алтаря, а в Foundry — под неё.
                let pics = self.draw_outline_roofs(painter, canvas, view, roof_alpha, shadows.light());
                if let Some(Sel::Outline(i, k)) = self.sel
                    && let Some(piece) = self.map.outline_roofs.get(i).and_then(|r| r.pieces.get(k))
                {
                    for ring in &piece.rings {
                        let q: Vec<Pos2> = ring.iter().map(|&p| cam.to_screen(canvas, p)).collect();
                        painter.add(Shape::closed_line(q, Stroke::new(2.0, Color32::from_rgb(120, 180, 255))));
                    }
                }
                for (i, r) in roofs.iter().enumerate() {
                    if let Some((tex, at)) = pics.get(&i) {
                        painter.image(*tex, *at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha((roof_alpha * 255.0).round() as u8));
                    } else if !self.joined_rects.contains(&i) {
                        self.draw_roof(painter, canvas, r, roof_alpha, shadows.light());
                    }
                    if self.sel == Some(Sel::Roof(i)) {
                        let q: Vec<Pos2> = r.outline().iter().map(|&p| cam.to_screen(canvas, p)).collect();
                        painter.add(Shape::closed_line(q, Stroke::new(2.0, Color32::from_rgb(120, 180, 255))));
                    }
                }
            }
        }
        self.prof.add("roofs", t);
        if let (Some(a), Some(p)) = (self.roof_from, self.hover.filter(|_| !exporting && ui)) {
            let b = cam.cell(canvas, p);
            // Без привязки рамка — от точки нажатия до курсора, не по клеткам.
            let r = match self.roof_from_w {
                Some(w0) => Rect::from_two_pos(cam.to_screen(canvas, w0), p),
                None => Rect::from_min_max(
                    cam.to_screen(canvas, [a.0.min(b.0) as f32, a.1.min(b.1) as f32]),
                    cam.to_screen(canvas, [a.0.max(b.0) as f32 + 1.0, a.1.max(b.1) as f32 + 1.0]),
                ),
            };
            painter.rect_stroke(r, 0.0, Stroke::new(2.0, Color32::from_rgb(255, 200, 90)), egui::StrokeKind::Inside);
            if self.platform_mode && self.platform_oval {
                painter.add(Shape::ellipse_stroke(r.center(), r.size() / 2.0, Stroke::new(2.0, Color32::from_rgb(255, 200, 90))));
            }
        }
        if !exporting && ui && ((self.tool == Tool::Roof && self.platform_mode) || self.tool == Tool::Select) {
            self.draw_platform_marks(painter, canvas);
        }
        if !exporting && ui && self.tool == Tool::Select {
            self.draw_ground_marks(painter, canvas);
        }

        // Крышное — поверх крыш и тает вместе с ними: скрытые крыши — нет и его;
        // в выгрузке его нет в картинке, оно запечено в тайлы крыш.
        let on_roof = if self.roof_view == RoofView::Hidden && !exporting { 0.0 } else { roof_alpha };
        if !walls_only {
            self.draw_props(painter, canvas, view, exporting, map::ON_ROOF..map::ABOVE_ROOFS, on_roof);
            self.draw_props(painter, canvas, view, exporting, map::ABOVE_ROOFS..i16::MAX, 1.0);
        }

        // Свет (L) — поверх всего нарисованного, под образцом, подписями и ручками.
        #[cfg(not(target_arch = "wasm32"))]
        if self.light_view && !exporting && ui {
            self.draw_light(painter, canvas, view);
        }

        // Образец поверх нарисованного — полупрозрачный, под подписями и ручками.
        self.draw_trace(painter, canvas, true);

        // Подписи — поверх всего, с тёмной каймой, чтобы читались на любом полу.
        for (i, label) in self.map.labels.clone().iter().enumerate() {
            // Подписи этажа ниже не видны: названия его комнат легли бы на палубу сверху.
            if (exporting && label.gm) || walls_only || !ui {
                continue;
            }
            self.draw_label(painter, canvas, label);
            if self.sel == Some(Sel::Label(i)) && !exporting {
                let [hw, hh] = label.half_extent();
                let (sn, cs) = label.rot.to_radians().sin_cos();
                let q: Vec<Pos2> = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
                    .iter()
                    .map(|[x, y]| cam.to_screen(canvas, [label.pos[0] + x * cs - y * sn, label.pos[1] + x * sn + y * cs]))
                    .collect();
                painter.add(Shape::closed_line(q, Stroke::new(1.5, Color32::from_rgb(120, 180, 255))));
            }
        }

        // Зоны осмотра — только в редакторе: в картинку карты и в выгрузку не идут.
        if !exporting && ui && !walls_only {
            self.draw_inspects(painter, canvas);
        }

        // Выбранная дорога — осевой линией; начатая — линией до курсора.
        if let Some(Sel::Path(i)) = self.sel
            && !exporting
            && let Some(p) = self.map.paths.get(i)
        {
            let line: Vec<Pos2> = p.curve().iter().map(|&q| cam.to_screen(canvas, q)).collect();
            painter.add(Shape::line(line, Stroke::new(2.0, Color32::from_rgb(120, 180, 255))));
            for q in &p.points {
                painter.circle_stroke(cam.to_screen(canvas, *q), 4.0, Stroke::new(1.5, Color32::from_rgb(120, 180, 255)));
            }
        }
        if !self.path_draft.is_empty() && ui {
            let mut pts = self.path_draft.clone();
            if let (Some(h), false) = (hover, self.path_free) {
                let (alt, shift) = painter.ctx().input(|i| (i.modifiers.alt, i.modifiers.shift));
                pts.push(self.path_point(h, alt, shift));
            }
            let line: Vec<Pos2> = map::smooth_line(&pts).iter().map(|&q| cam.to_screen(canvas, q)).collect();
            let gold = Color32::from_rgb(255, 200, 90);
            painter.add(Shape::line(line, Stroke::new((self.path_style.width * s).max(3.0), gold.gamma_multiply(0.35))));
            if !self.path_free {
                for q in &self.path_draft {
                    painter.circle_filled(cam.to_screen(canvas, *q), 4.0, gold);
                }
            }
        }

        // Начатая стена и отрезок до курсора.
        let outer = (style.width * s).max(3.0);
        if !self.draft.is_empty() && ui {
            let mut points: Vec<Pos2> = self.draft.iter().map(|&p| cam.to_screen(canvas, p)).collect();
            if let Some(h) = hover {
                let (alt, shift) = painter.ctx().input(|i| (i.modifiers.alt, i.modifiers.shift));
                points.push(cam.to_screen(canvas, self.wall_point(h, alt, shift)));
            }
            painter.add(Shape::line(points.clone(), Stroke::new(outer * 0.6, Color32::from_rgb(255, 200, 90))));
            for p in &points[..self.draft.len()] {
                painter.circle_filled(*p, 4.0, Color32::from_rgb(255, 200, 90));
            }
        }

        // Метки окна «Проверка».
        if ui && !exporting {
            self.draw_check_marks(painter, canvas);
        }
        // Линейка (R) — поверх всего.
        if self.ruler && ui && !exporting {
            self.draw_ruler(painter, canvas);
        }
    }

    /// Картинка, натянутая на четыре угла (в клетках).
    /// Края картинки — на полтекселя внутрь: текстуры повторяются (полам это нужно),
    /// и на краю спрайта сэмплер подмешивал противоположный край — тонкие полоски.
    pub(super) fn quad(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, corners: [[f32; 2]; 4], uv: [Pos2; 4], tint: Color32) -> bool {
        // Картинка — того размера, что не мельче её места на экране: вдали — миниатюра.
        let need = self.screen_need(&corners, &uv);
        let Some((tex, _)) = self.textures.get_sized(key, need) else { return false };
        let [tw, th] = tex.size().map(|v| v.max(2) as f32);
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for (p, uv) in corners.iter().zip(uv) {
            let uv = pos2((0.5 + uv.x * (tw - 1.0)) / tw, (0.5 + uv.y * (th - 1.0)) / th);
            mesh.vertices.push(egui::epaint::Vertex { pos: self.cam.to_screen(canvas, *p), uv, color: tint });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));
        true
    }

    /// Сколько точек экрана придётся на всю картинку по большей стороне, если её часть
    /// `uv` натянута на углы `corners` (клетки).
    pub(super) fn screen_need(&self, corners: &[[f32; 2]; 4], uv: &[Pos2; 4]) -> f32 {
        let px = self.cam.scale * self.canvas_ppp.max(1.0);
        let along = |a: usize, b: usize| {
            let len = (corners[b][0] - corners[a][0]).hypot(corners[b][1] - corners[a][1]) * px;
            let span = (uv[b].x - uv[a].x).abs().max((uv[b].y - uv[a].y).abs()).max(1e-3);
            len / span
        };
        along(0, 1).max(along(1, 2))
    }

    /// Цвет, в который красится низ предмета под водой: по среднему цвету того, что налито
    /// под ним (криожидкость — бирюза, болото — бурое), и полупрозрачный — вода видна сквозь него.
    /// `clear` — насколько предмет виден сквозь воду: у лежащего на дне воды над ним больше.
    fn wet_tint(&mut self, at: [f32; 2], tint: Color32, clear: f32) -> Color32 {
        let key = self.map.material_under(at).and_then(|m| self.map.materials.get(m)).and_then(|m| match &m.paint {
            Paint::Texture(k) => Some(k.clone()),
            Paint::Color(_) => None,
        });
        let tone = match key {
            Some(k) => match self.water_tones.get(&k) {
                Some(t) => *t,
                None => {
                    let found = self.textures.bytes(&k).ok().and_then(|b| library::decode_tinted(&k, &b).ok()).map(|img| {
                        let (mut sum, mut n) = ([0u64; 3], 0u64);
                        for p in img.pixels().step_by(7) {
                            (0..3).for_each(|c| sum[c] += p[c] as u64);
                            n += 1;
                        }
                        [0, 1, 2].map(|c| (sum[c] / n.max(1)) as u8)
                    });
                    match found {
                        Some(t) => {
                            self.water_tones.insert(k, t);
                            t
                        }
                        None => [70, 110, 125],
                    }
                }
            },
            None => [70, 110, 125],
        };
        let mean = (tone[0] as f32 + tone[1] as f32 + tone[2] as f32) / 3.0;
        let part = |c: usize, base: u8| ((tone[c] as f32 / mean.max(1.0) * 0.8).min(1.0) * base as f32).round() as u8;
        Color32::from_rgba_unmultiplied(part(0, tint.r()), part(1, tint.g()), part(2, tint.b()), (tint.a() as f32 * clear).round() as u8)
    }

    /// Предмет, часть которого под водой (`sunk` — доля от низа картинки): низ — в цвете
    /// воды и полупрозрачный, верх — как есть, по ватерлинии тёмная полоска, что сходит на нет
    /// книзу. `dry` — рисовать ли сухой верх: в выгрузке с тайлами он уходит своим тайлом,
    /// в картинке карты остаётся низ, и вода «Wild Canvas» идёт поверх него.
    pub(super) fn draw_prop_in_water(&mut self, painter: &egui::Painter, canvas: Rect, prop: &Prop, tint: Color32, dry: bool) -> bool {
        let c = prop.corners();
        let line = 1.0 - prop.sunk();
        let band = (line + 0.045).min(1.0);
        let at = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let row = |v: f32| (at(c[0], c[3], v), at(c[1], c[2], v));
        let (wet, dark) = (self.wet_tint(prop.pos, tint, if prop.sunk() >= 1.0 { 0.64 } else { 0.78 }), tint.gamma_multiply(1.0));
        let dusk = Color32::from_rgba_unmultiplied((dark.r() as f32 * 0.5) as u8, (dark.g() as f32 * 0.55) as u8, (dark.b() as f32 * 0.6) as u8, dark.a());
        let need = self.screen_need(&c, &[pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)]);
        let Some((tex, _)) = self.textures.get_sized(&prop.asset, need) else { return false };
        let [tw, th] = tex.size().map(|v| v.max(2) as f32);
        let mut mesh = egui::Mesh::with_texture(tex.id());
        let cam = self.cam;
        let mut strip = |v0: f32, v1: f32, c0: Color32, c1: Color32| {
            let ((l0, r0), (l1, r1)) = (row(v0), row(v1));
            let base = mesh.vertices.len() as u32;
            for (p, u, v, color) in [(l0, 0.0, v0, c0), (r0, 1.0, v0, c0), (r1, 1.0, v1, c1), (l1, 0.0, v1, c1)] {
                let uv = pos2((0.5 + u * (tw - 1.0)) / tw, (0.5 + v * (th - 1.0)) / th);
                mesh.vertices.push(egui::epaint::Vertex { pos: cam.to_screen(canvas, p), uv, color });
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        };
        if dry && line > 0.0 {
            strip(0.0, line, tint, tint);
        }
        if band > line {
            strip(line, band, dusk, wet);
        }
        if band < 1.0 {
            strip(band, 1.0, wet, wet);
        }
        painter.add(Shape::mesh(mesh));
        true
    }

    pub(super) fn draw_prop(&mut self, painter: &egui::Painter, canvas: Rect, prop: &Prop, tint: Color32) {
        let c = prop.corners();
        let full = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
        let drawn = if prop.sunk() > 0.0 { self.draw_prop_in_water(painter, canvas, prop, tint, true) } else { self.quad(painter, canvas, &prop.asset, c, full, tint) };
        if !drawn {
            // Картинка ещё грузится или не нашлась.
            let q: Vec<Pos2> = c.iter().map(|&p| self.cam.to_screen(canvas, p)).collect();
            let color = if self.textures.failed(&prop.asset, false) { Color32::from_rgb(200, 60, 60) } else { Color32::from_gray(140) };
            painter.add(Shape::convex_polygon(q, Color32::from_black_alpha(60), Stroke::new(1.0, color)));
        }
    }

    /// Дверь — картинкой вдоль проёма или простой плашкой; окно — светлой полосой.
    /// Картинка вдоль отрезка `s`→`e`: длина — отрезок, толщина — по пропорциям
    /// картинки (у FA холст створки 1×1 с доской посередине). Правый край картинки
    /// (петля створки) — у `e`. `false` — картинка ещё не готова.
    pub(super) fn draw_along(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, s: [f32; 2], e: [f32; 2]) -> bool {
        self.draw_across(painter, canvas, key, s, e, None)
    }

    /// Как `draw_along`, но картинка отражена поперёк: та же сторона смотрит туда же.
    pub(super) fn draw_mirrored(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, s: [f32; 2], e: [f32; 2]) -> bool {
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let Some((_, px)) = self.textures.get(key, false) else { return false };
        let half = len * px[1] as f32 / px[0].max(1) as f32 / 2.0;
        let (nx, ny) = (-dy / len * half, dx / len * half);
        let c = [[s[0] + nx, s[1] + ny], [e[0] + nx, e[1] + ny], [e[0] - nx, e[1] - ny], [s[0] - nx, s[1] - ny]];
        let flipped = [pos2(0.0, 1.0), pos2(1.0, 1.0), pos2(1.0, 0.0), pos2(0.0, 0.0)];
        self.quad(painter, canvas, key, c, flipped, Color32::WHITE)
    }

    /// Картинка, нарисованная стоя, вдоль отрезка: её высота идёт по отрезку.
    pub(super) fn draw_turned(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, s: [f32; 2], e: [f32; 2], thick: f32) -> bool {
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            return false;
        }
        let (nx, ny) = (-dy / len * thick / 2.0, dx / len * thick / 2.0);
        let c = [[s[0] + nx, s[1] + ny], [e[0] + nx, e[1] + ny], [e[0] - nx, e[1] - ny], [s[0] - nx, s[1] - ny]];
        let turned = [pos2(0.0, 0.0), pos2(0.0, 1.0), pos2(1.0, 1.0), pos2(1.0, 0.0)];
        self.quad(painter, canvas, key, c, turned, Color32::WHITE)
    }

    /// То же, но толщина холста поперёк отрезка задана (`thick`, клетки).
    pub(super) fn draw_across(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, s: [f32; 2], e: [f32; 2], thick: Option<f32>) -> bool {
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let Some((_, px)) = self.textures.get(key, false) else { return false };
        let half = thick.unwrap_or(len * px[1] as f32 / px[0].max(1) as f32) / 2.0;
        let (nx, ny) = (-dy / len * half, dx / len * half);
        let c = [[s[0] + nx, s[1] + ny], [e[0] + nx, e[1] + ny], [e[0] - nx, e[1] - ny], [s[0] - nx, s[1] - ny]];
        let full = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
        self.quad(painter, canvas, key, c, full, Color32::WHITE)
    }

    /// Толщина холста подоконника поперёк стены: видимая доска — чуть толще стены,
    /// как в Dungeondraft. Нарисована FA под свои стены, у нас они тоньше.
    pub(super) fn sill_thick(&mut self, key: &str, wall_width: f32) -> f32 {
        wall_width * 1.1 / self.band(key)
    }

    /// Доля холста поперёк, занятая рисунком (подоконник, косяк, полоса стены).
    pub(super) fn band(&mut self, key: &str) -> f32 {
        let [t, b] = self.band_edges(key);
        (b - t).max(0.05)
    }

    /// Верх и низ рисунка поперёк холста, доли 0..1.
    /// Пока картинка раскрывается в фоне — весь холст, без запоминания: раскрытая, она
    /// принесёт и видимую часть. Раньше её считали прямо в кадре, раскрывая картинку
    /// второй раз: город 90×90 открывался с кадром в 12 секунд.
    fn band_edges(&mut self, key: &str) -> [f32; 2] {
        if let Some(b) = self.window_bands.get(key) {
            return *b;
        }
        let v = match library::known_box(key) {
            Some(v) => v,
            None => {
                // Заказать картинку (если ещё нет) и подождать её.
                #[cfg(not(target_arch = "wasm32"))]
                if self.textures.get(key, false).is_none() && !self.textures.failed(key, false) {
                    return [0.0, 1.0];
                }
                library::visible_box(&self.textures.sources, key)
            }
        };
        let b = v.map_or([0.0, 1.0], |[_, t, _, b]| [t + 0.5, (b + 0.5).max(t + 0.55)]);
        self.window_bands.insert(key.to_owned(), b);
        b
    }

    /// Только рисунок холста (без пустых полей и бледной тени FA вокруг) вдоль
    /// отрезка, толщиной `visible` клеток поперёк. Растянутый целиком холст тянул
    /// за собой тень: у косяков и подоконников — тёмные «хвостики» за стеной.
    pub(super) fn draw_band(&mut self, painter: &egui::Painter, canvas: Rect, key: &str, s: [f32; 2], e: [f32; 2], visible: f32) -> bool {
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 || self.textures.get(key, false).is_none() {
            return false;
        }
        let [v0, v1] = self.band_edges(key);
        let (nx, ny) = (-dy / len * visible / 2.0, dx / len * visible / 2.0);
        let c = [[s[0] + nx, s[1] + ny], [e[0] + nx, e[1] + ny], [e[0] - nx, e[1] - ny], [s[0] - nx, s[1] - ny]];
        let uv = [pos2(0.0, v0), pos2(1.0, v0), pos2(1.0, v1), pos2(0.0, v1)];
        self.quad(painter, canvas, key, c, uv, Color32::WHITE)
    }

    /// Проём: косяк в свой размер посередине, затем створка, две створки или окно.
    /// В выгрузке створок нет — они уходят в Foundry отдельной картинкой.
    pub(super) fn draw_portal(&mut self, painter: &egui::Painter, canvas: Rect, p: &Portal, wall: &map::WallStyle) {
        let wall_width = wall.width;
        let (dx, dy) = (p.b[0] - p.a[0], p.b[1] - p.a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let mid = p.center();
        if p.own_window() {
            // В разрезе стены подоконник FA и рама поверх, по всей длине проёма.
            let key = p.asset.clone().unwrap_or_default();
            let thick = self.sill_thick(&key, wall_width);
            let sill = thick * self.band(&key);
            if !self.draw_band(painter, canvas, &key, p.a, p.b, sill) {
                let (nx, ny) = (-uy * wall_width * 0.3, ux * wall_width * 0.3);
                let q = [[p.a[0] + nx, p.a[1] + ny], [p.b[0] + nx, p.b[1] + ny], [p.b[0] - nx, p.b[1] - ny], [p.a[0] - nx, p.a[1] - ny]];
                let q: Vec<Pos2> = q.iter().map(|&w| self.cam.to_screen(canvas, w)).collect();
                painter.add(Shape::convex_polygon(q, Color32::from_rgb(150, 196, 220), Stroke::new(1.5, Color32::from_rgb(20, 16, 13))));
            } else {
                if let Some(f) = p.frame.clone() {
                    let visible = thick * self.band(&f);
                    self.draw_band(painter, canvas, &f, p.a, p.b, visible);
                }
                // Само окно — стекло с переплётом поверх подоконника.
                if self.glass_pool.0 != self.library.assets.len() {
                    self.glass_pool = (self.library.assets.len(), std::rc::Rc::new(library::glass_pool(&self.library.assets)));
                }
                let pool = self.glass_pool.1.clone();
                let glass = self.window_glass.entry((key.clone(), len >= 1.5)).or_insert_with(|| library::window_glass_in(&pool, &key, len)).clone();
                if let Some(g) = glass {
                    // Часть стёкол FA нарисована стоя: такое кладётся вдоль проёма
                    // поворотом, иначе ложилось поперёк стены, ребром.
                    let standing = self.textures.get(&g, false).is_some_and(|(_, px)| px[1] > px[0]);
                    if standing {
                        self.draw_turned(painter, canvas, &g, p.a, p.b, thick);
                    } else {
                        self.draw_across(painter, canvas, &g, p.a, p.b, Some(thick));
                    }
                }
            }
            return;
        }
        if let Some(f) = p.frame.clone() {
            let size = self.asset_size(&f);
            // Косяк подобран под целую ширину; проём уже или шире — стойки те же,
            // меняется просвет между ними.
            let along = (size[0] + len - len.round()).max(len);
            let (hx, hy) = (ux * along / 2.0, uy * along / 2.0);
            // Стойки косяка ровно в толщину стены. Рисунок занимает не весь холст
            // поперёк (у FA — две пятых), и холст растягивается так, чтобы в стену
            // попала видимая часть: иначе стойки выходили тоньше стены и она торчала.
            // У стен FA камень тоже не во всю полосу — стойка по видимой стене.
            let seen = match wall.paint.clone() {
                Paint::Texture(w) => self.band(&w),
                Paint::Color(_) => 1.0,
            };
            self.draw_band(painter, canvas, &f, [mid[0] - hx, mid[1] - hy], [mid[0] + hx, mid[1] + hy], wall_width * seen);
        }
        let rect_around = |half: f32| {
            let (nx, ny) = (-uy * half, ux * half);
            [[p.a[0] + nx, p.a[1] + ny], [p.b[0] + nx, p.b[1] + ny], [p.b[0] - nx, p.b[1] - ny], [p.a[0] - nx, p.a[1] - ny]]
        };
        let edge = Stroke::new(1.5, Color32::from_rgb(20, 16, 13));
        let to_screen = |c: [[f32; 2]; 4], cam: &Camera| c.iter().map(|&w| cam.to_screen(canvas, w)).collect::<Vec<_>>();
        let plain = |painter: &egui::Painter, cam: &Camera, half: f32, color: Color32| {
            painter.add(Shape::convex_polygon(to_screen(rect_around(half), cam), color, edge));
        };
        let exporting = self.export.is_some();
        // В выгрузке двери — тайлы Foundry, в картинке их нет; в картинке области — есть.
        let leaves_out = exporting && !self.export.as_ref().is_some_and(|e| e.picture);
        let secrets_out = exporting && !self.export.as_ref().is_some_and(|e| e.secrets);
        match p.kind {
            PortalKind::Opening => {}
            PortalKind::Door | PortalKind::DoubleDoor if leaves_out => {}
            PortalKind::Door => {
                // Петля (правый край картинки) — у начала проёма: там её повесит и Foundry.
                let key = p.asset.clone();
                if !key.is_some_and(|k| self.draw_along(painter, canvas, &k, p.b, p.a)) {
                    plain(painter, &self.cam, wall_width * 0.35, Color32::from_rgb(132, 92, 54));
                }
            }
            PortalKind::DoubleDoor => {
                // Створки на петлях у краёв проёма, сходятся посередине.
                // Вторая — отражение первой: поворот на 180° показывал её другой стороной.
                let key = p.asset.clone().unwrap_or_else(|| library::DEFAULT_DOOR.into());
                self.draw_along(painter, canvas, &key, mid, p.a);
                self.draw_mirrored(painter, canvas, &key, mid, p.b);
            }
            PortalKind::Window => {
                let key = p.asset.clone();
                if !key.is_some_and(|k| self.draw_along(painter, canvas, &k, p.a, p.b)) {
                    plain(painter, &self.cam, wall_width * 0.3, Color32::from_rgb(150, 196, 220));
                }
            }
            // Тайный ход виден только ведущему: пунктир по стене и буква S, как на картах
            // подземелий. Есть в редакторе и на картинке ведущему, в выгрузку не попадает.
            PortalKind::Secret if secrets_out => {}
            PortalKind::Secret => {
                let pts: Vec<Pos2> = to_screen(rect_around(wall_width * 0.5 + 0.08), &self.cam);
                let mut ring = pts.clone();
                ring.push(pts[0]);
                // Клетка на экране: на крупной картинке тонкий пунктир теряется.
                let cell = self.cam.to_screen(canvas, [mid[0] + 1.0, mid[1]]).x - self.cam.to_screen(canvas, mid).x;
                painter.extend(Shape::dashed_line(&ring, Stroke::new((cell * 0.05).max(1.5), ACCENT), (cell * 0.16).max(5.0), (cell * 0.12).max(4.0)));
                let at = self.cam.to_screen(canvas, mid);
                painter.circle(at, cell * 0.32, Color32::from_rgb(20, 16, 13), Stroke::new((cell * 0.05).max(1.5), ACCENT));
                painter.text(at, egui::Align2::CENTER_CENTER, "S", egui::FontId::proportional(cell * 0.46), ACCENT);
            }
        }
    }
}

impl App {
    /// Зоны осмотра: нарисованные — янтарным контуром (с инструментом «Осмотр» — ярче, у
    /// выбранной — ручки вершин), предметы с осмотром — рамкой и лупой при «Осмотре» или выборе.
    fn draw_inspects(&self, painter: &egui::Painter, canvas: Rect) {
        let cam = &self.cam;
        let amber = Color32::from_rgb(243, 199, 107);
        let on = self.tool == Tool::Inspect;
        let ink = if on { amber } else { amber.gamma_multiply(0.55) };
        let blue = Color32::from_rgb(120, 180, 255);
        let glass = |c: Pos2, r: f32, color: Color32| {
            painter.circle_stroke(c, r, Stroke::new(2.0, color));
            painter.line_segment([c + vec2(r * 0.7, r * 0.7), c + vec2(r * 1.6, r * 1.6)], Stroke::new(2.5, color));
        };
        for (i, z) in self.map.inspects.iter().enumerate() {
            if z.points.len() < 3 {
                continue;
            }
            let sel = self.sel == Some(Sel::Inspect(i));
            let pts: Vec<Pos2> = z.points.iter().map(|&p| cam.to_screen(canvas, p)).collect();
            let mut ring = pts.clone();
            ring.push(pts[0]);
            let color = if sel { blue } else { ink };
            if on || sel {
                painter.add(Shape::closed_line(pts.clone(), Stroke::new(2.0, color)));
            } else {
                painter.extend(Shape::dashed_line(&ring, Stroke::new(1.5, color), 6.0, 4.0));
            }
            let c = cam.to_screen(canvas, z.center());
            glass(c + vec2(-5.0, -5.0), 5.0, color);
            if (on || sel) && !z.inspect.title.is_empty() {
                painter.text(c + vec2(0.0, 12.0), egui::Align2::CENTER_TOP, &z.inspect.title, egui::FontId::proportional(12.0), color);
            }
            if sel {
                for p in &pts {
                    painter.circle_filled(*p, 4.0, blue);
                }
            }
        }
        for (i, p) in self.map.props.iter().enumerate() {
            if p.inspect.is_none() || !(on || self.sel == Some(Sel::Prop(i))) {
                continue;
            }
            let q: Vec<Pos2> = p.corners().iter().map(|&w| cam.to_screen(canvas, w)).collect();
            let mut ring = q.clone();
            ring.push(q[0]);
            painter.extend(Shape::dashed_line(&ring, Stroke::new(1.5, amber), 6.0, 4.0));
            glass(cam.to_screen(canvas, p.pos) + vec2(-5.0, -5.0), 5.0, amber);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Комната 6×6 клеток от (2, 2) на карте 12×12.
    fn room() -> Map {
        let mut m = Map::new(12, 12);
        let r = mask::RES;
        for j in 0..m.rooms.h {
            for i in 0..m.rooms.w {
                m.rooms.set(i, j, if (2 * r..8 * r).contains(&i) && (2 * r..8 * r).contains(&j) { 255 } else { 0 });
            }
        }
        m
    }

    fn ends(m: &Map, points: &[[f32; 2]], low: bool) -> WallEnds {
        let edges = m.room_edges();
        let grid = crate::grid::Grid::new(&edges.iter().map(|s| crate::grid::bounds(&[s.0, s.1])).collect::<Vec<_>>(), 8.0);
        wall_ends(&map::Wall { points: points.to_vec(), closed: false, bends: Vec::new(), low, style: None }, &edges, &grid, &m.rooms)
    }

    #[test]
    fn room_walls_turn_their_top_outward() {
        let m = room();
        // Левая стена: вниз — верх картинки наружу, вверх — внутрь; посреди комнаты и вне её ответа нет.
        assert_eq!(faces_out([2.0, 3.0], [2.0, 7.0], &m.rooms), Some(true));
        assert_eq!(faces_out([2.0, 7.0], [2.0, 3.0], &m.rooms), Some(false));
        assert_eq!(faces_out([5.0, 3.0], [5.0, 7.0], &m.rooms), None);
        assert_eq!(faces_out([10.0, 3.0], [10.0, 7.0], &m.rooms), None);
        // Ломаная разворачивается целиком, а правильная остаётся как есть.
        let good = [[8.0, 2.0], [2.0, 2.0], [2.0, 8.0]];
        for mut line in [good, [good[2], good[1], good[0]]] {
            face_out(&mut line, &m.rooms);
            assert_eq!(line, good);
        }
    }

    #[test]
    fn a_partition_ends_under_the_wall_it_meets() {
        let m = room();
        // Перегородка упёрлась обоими концами в стены комнаты, вторая — одним.
        assert_eq!(ends(&m, &[[5.0, 2.0], [5.0, 8.0]], false).under, [true, true]);
        assert_eq!(ends(&m, &[[5.0, 2.0], [5.0, 5.0]], false).under, [true, false]);
        // Бортик вдоль стены до угла: поперечная стена его не прячет.
        assert_eq!(ends(&m, &[[2.0, 2.0], [2.0, 5.0]], true).under, [false, false]);
        // Замкнутая и сама по себе — поверх.
        assert_eq!(ends(&m, &[[9.0, 9.0], [11.0, 9.0]], false).under, [false, false]);
    }

    #[test]
    fn a_wall_going_on_from_a_room_keeps_its_side() {
        let m = room();
        // Стена продолжает левую стену комнаты вниз: верх картинки — с той же стороны, что у комнаты,
        // в какую бы сторону стену ни вели.
        assert!(!ends(&m, &[[2.0, 8.0], [2.0, 11.0]], false).flip);
        assert!(ends(&m, &[[2.0, 11.0], [2.0, 8.0]], false).flip);
        assert!(!ends(&m, &[[2.0, 11.0], [2.0, 8.0]], true).flip, "бортик сторон не различает");
    }
}
