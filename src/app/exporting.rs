//! Выгрузка: снимки холста плитками, запись файлов, снимки окна.

use super::*;
use crate::shotcache;

impl App {
    /// Начать выгрузку: плитки по размеру холста, камера и выбор запоминаются.
    pub fn start_export(&mut self, dir: PathBuf, name: String, px: u32, quit: bool) {
        let began = crate::plat::Instant::now();
        // Большая карта — мельче: иначе Foundry картинку не покажет.
        let px = export::fit_px(self.map.width, self.map.height, px);
        let (w, h) = (self.map.width * px, self.map.height * px);
        self.notice = None;
        let start_level = self.level;
        let sel = self.sel.take();
        self.switch_level(0);
        // Пни под кронами из библиотеки — только если крон в выгрузке есть.
        let crowns = self.settings.export_canopies && (0..self.levels.len()).any(|k| if k == self.level { &self.map } else { &self.levels[k] }.props.iter().any(|p| p.is_canopy()));
        let stumps = if self.settings.gen_library && crowns { self.library.sorted(true, false).keys("stump") } else { Vec::new() };
        let floor_props = (0..self.levels.len()).map(|k| floor_bound(if k == self.level { &self.map } else { &self.levels[k] }, false, self.settings.export_3d)).collect();
        let prepare = began.elapsed().as_secs_f32();
        self.export = Some(Export {
            floor_props,
            dir,
            stem: export::ascii_name(&name),
            name,
            px,
            tile: [0, 0],
            pad: 0,
            tiles: Vec::new(),
            next: 0,
            image: image::RgbImage::new(w, h),
            done: Vec::new(),
            doing: 0,
            start_level,
            cam: self.cam,
            sel,
            settle: 0,
            asked: false,
            quit,
            canopies: self.settings.export_canopies,
            three_d: self.settings.export_3d,
            view3d: false,
            update: false,
            stumps,
            picture: false,
            secrets: false,
            origin: [0.0, 0.0],
            roof_alpha: 0.0,
            wait: 0,
            wall_pass: 0,
            floor: None,
            floor_white: None,
            wall_shot: None,
            whites: Vec::new(),
            walls: Vec::new(),
            began,
            shots_taken: 0,
            cached: false,
            planned: false,
            missing: Vec::new(),
            prints: None,
            prints_now: Vec::new(),
            cells_total: 0,
            cells_cached: 0,
            planning: 0.0,
            prepare,
            fresh: false,
            district: None,
        });
    }

    /// Выгрузить только район `area` = `[x0, y0, x1, y1]` клеток — отдельной сценой, в полном
    /// разрешении: у огромной карты целиком Foundry покажет лишь 16 точек на клетку.
    /// Снимается район с самой карты; стены, крыши и предметы, что задевают край, идут в
    /// сцену целиком. Сцена и файлы — с клетками района в имени.
    pub fn start_district(&mut self, dir: PathBuf, name: String, px: u32, area: [u32; 4], quit: bool) -> Result<(), String> {
        let (x0, y0) = (area[0].min(self.map.width), area[1].min(self.map.height));
        let (x1, y1) = (area[2].min(self.map.width), area[3].min(self.map.height));
        if x1 <= x0 || y1 <= y0 {
            return Err(format!("район {x0},{y0}–{x1},{y1} пустой: карта {}×{}", self.map.width, self.map.height));
        }
        let (w, h) = (x1 - x0, y1 - y0);
        self.start_export(dir, format!("{name} {x0},{y0}–{x1},{y1}"), px, quit);
        let mut maps = Vec::new();
        let mut edges = Vec::new();
        for k in 0..self.levels.len() {
            let src = if k == self.level { &self.map } else { &self.levels[k] };
            // Мост у края района решает и за лужу под ним: `floor_props` — по всей карте, метим в вырезанном.
            // Карту ради меток копируем, только если такая вещь в районе есть.
            let frame = [x0 as f32, y0 as f32, x1 as f32, y1 as f32];
            let bound: Vec<usize> = self.export.iter().filter_map(|e| e.floor_props.get(k)).flatten().copied().filter(|&i| crate::grid::touch(&crate::grid::bounds(&src.props[i].corners()), &frame)).collect();
            maps.push(if bound.is_empty() {
                src.crop(x0, y0, w, h)
            } else {
                let mut marked = src.clone();
                bound.iter().for_each(|&i| marked.props[i].ground = true);
                marked.crop(x0, y0, w, h)
            });
            edges.push(export::clip_segments(&src.room_edges(), [x0 as f32, y0 as f32, x1 as f32, y1 as f32], [-(x0 as f32), -(y0 as f32)]));
        }
        let px = export::fit_px(w, h, px);
        if let Some(e) = &mut self.export {
            e.px = px;
            e.origin = [x0 as f32, y0 as f32];
            e.image = image::RgbImage::new(w * px, h * px);
            e.district = Some(District { area: [x0, y0, x1, y1], maps, edges });
        }
        Ok(())
    }

    /// Видимая в окне часть карты, целыми клетками: `[x0, y0, x1, y1]`.
    pub(super) fn view_cells(&self) -> [u32; 4] {
        let (a, b) = (self.cam.to_world(self.canvas, self.canvas.min), self.cam.to_world(self.canvas, self.canvas.max));
        let (mw, mh) = (self.map.width as f32, self.map.height as f32);
        let x0 = a[0].floor().clamp(0.0, mw - 1.0) as u32;
        let y0 = a[1].floor().clamp(0.0, mh - 1.0) as u32;
        let x1 = (b[0].ceil().clamp(1.0, mw) as u32).max(x0 + 1);
        let y1 = (b[1].ceil().clamp(1.0, mh) as u32).max(y0 + 1);
        [x0, y0, x1, y1]
    }

    /// Этаж `k` для файлов выгрузки: вся карта или вырезанный район.
    pub(super) fn export_level<'a>(&'a self, e: &'a Export, k: usize) -> &'a Map {
        match &e.district {
            Some(d) => &d.maps[k],
            None if k == self.level => &self.map,
            None => &self.levels[k],
        }
    }

    /// Снять область карты одной картинкой, как её рисует редактор, но без окон,
    /// сетки и выделения: предметы и двери в картинке, этаж текущий. Плитками, как
    /// выгрузка, — размер не упирается в окно. Готовое — в `self.picture`.
    /// `secrets` — отметить ли тайные ходы.
    pub fn start_picture(&mut self, area: [f32; 4], px: u32, roof_alpha: f32, secrets: bool) {
        let px = px.clamp(2, 400);
        let (w, h) = ((((area[2] - area[0]) * px as f32).ceil() as u32).max(1), (((area[3] - area[1]) * px as f32).ceil() as u32).max(1));
        self.picture = None;
        let sel = self.sel.take();
        self.export = Some(Export {
            floor_props: Vec::new(),
            dir: PathBuf::new(),
            name: String::new(),
            stem: String::new(),
            px,
            tile: [0, 0],
            pad: 0,
            tiles: Vec::new(),
            next: 0,
            image: image::RgbImage::new(w, h),
            done: Vec::new(),
            doing: self.level,
            start_level: self.level,
            cam: self.cam,
            sel,
            settle: 0,
            asked: false,
            quit: false,
            canopies: false,
            three_d: false,
            view3d: false,
            update: false,
            stumps: Vec::new(),
            picture: true,
            secrets,
            origin: [area[0], area[1]],
            roof_alpha,
            wait: 0,
            wall_pass: 0,
            floor: None,
            floor_white: None,
            wall_shot: None,
            whites: Vec::new(),
            walls: Vec::new(),
            began: crate::plat::Instant::now(),
            shots_taken: 0,
            cached: false,
            planned: false,
            missing: Vec::new(),
            prints: None,
            prints_now: Vec::new(),
            cells_total: 0,
            cells_cached: 0,
            planning: 0.0,
            prepare: 0.0,
            fresh: false,
            district: None,
        });
    }

    /// Развернуть свёрнутое окно (или свернуть обратно), не отнимая фокус.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn show_window(&self, ctx: &egui::Context, minimized: bool) {
        if !crate::plat::show_quietly(self.window_code, minimized) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(minimized));
        }
    }

    /// Шаг выгрузки до отрисовки кадра: поставить камеру на плитку и, когда
    /// картинки догрузились, попросить снимок.
    pub(super) fn export_step(&mut self, ctx: &egui::Context) {
        if self.export.is_none()
            && let Some((dir, px)) = self.export_args.clone()
            && self.frame >= 10
            && self.pending_plan.is_none()
            && self.pending_osm.is_none()
            && !self.place.busy()
            && !self.library.loading()
            && self.textures.idle()
            && self.canvas.width() > 100.0
        {
            self.export_args = None;
            let name = self.name();
            self.start_export(dir, name, px, true);
        }
        let ppp = ctx.pixels_per_point();
        let canvas = self.canvas;
        let idle = self.textures.idle() && !self.library.loading() && !self.outline_pending;
        let Some(e) = &mut self.export else { return };
        ctx.request_repaint();
        if e.asked {
            return;
        }
        if e.tile == [0, 0] {
            // Окно только что развернули для снимка: дать ему принять размер.
            e.wait += 1;
            if e.wait < 3 {
                return;
            }
            // Плитки — по холсту развёрнутого окна. Кэш — если в окно влезает кусок.
            let room = [canvas.width(), canvas.height()].map(|v| ((v * ppp).floor() as u32).saturating_sub(2).max(64));
            // Мелкий рельеф смотрит на нарисованное вокруг: край плитки без полей не сошёлся бы
            // с соседней.
            let dented = std::iter::once(&self.map).chain(&self.levels).any(|m| m.dents.is_some());
            e.pad = if dented { e.px.min(room[0].min(room[1]).saturating_sub(shotcache::CELL) / 2) } else { 0 };
            e.tile = room.map(|v| v - 2 * e.pad);
            e.cached = !e.picture && cfg!(not(target_arch = "wasm32")) && e.tile[0] >= shotcache::CELL && e.tile[1] >= shotcache::CELL;
        }
        if !e.planned {
            self.plan_pass(ppp);
            if self.export.as_ref().is_some_and(|e| e.tiles.is_empty()) {
                // Весь проход нашёлся в кэше: снимать нечего.
                self.pass_done();
                return;
            }
        }
        let Some(e) = &mut self.export else { return };
        let [tx, ty] = e.tiles[e.next];
        // Начало плитки ложится на целый пиксель экрана: плитки стыкуются без шва.
        let origin = [(canvas.min.x * ppp).ceil(), (canvas.min.y * ppp).ceil()];
        let scale = e.px as f32 / ppp;
        let at = [tx, ty].map(|v| (v as f32 - e.pad as f32) / e.px as f32);
        let world = [e.origin[0] + at[0], e.origin[1] + at[1]];
        self.cam.scale = scale;
        self.cam.pan = vec2(origin[0] / ppp - canvas.min.x - world[0] * scale, origin[1] / ppp - canvas.min.y - world[1] * scale);
        // Подряд: миниатюра пола пришла — всё «загружено», а полную картинку закажет только
        // рисование этого же кадра, и снимок вышел бы смазанным.
        e.settle = if idle { e.settle + 1 } else { 0 };
        if e.settle >= 3 {
            e.asked = true;
            e.shots_taken += 1;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }
    }

    /// Кэш снимков на диске (у программы, не в браузере): открывается при первой выгрузке.
    #[cfg(not(target_arch = "wasm32"))]
    fn shot_store(&mut self) -> &shotcache::Store {
        let dir = self.data_dir.join("cache").join("shots");
        self.shot_store.get_or_insert_with(|| shotcache::Store::open(dir))
    }

    /// Что общего у всех кусков прохода, кроме карты: программа, картинки, проход снимка,
    /// точки на клетку, масштаб окна.
    fn shot_salt(&mut self, e: &Export, ppp: f32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let mut used = self.map.used_assets();
        // Угловых кусков в карте нет — их добавляет рисование по текстуре стены.
        for wall in self.map.wall_textures() {
            if let Some(c) = self.wall_corners(&wall) {
                used.extend(c.pieces.iter().flatten().map(|p| p.key.clone()));
            }
        }
        if self.map.dents.is_some() {
            used.extend(self.dents_soils().0.into_iter().flat_map(|s| s.0));
        }
        let keys = used.iter().map(String::as_str).chain(e.stumps.iter().map(String::as_str));
        (shotcache::program_stamp(), shotcache::assets_stamp(keys, &self.textures.sources)).hash(&mut h);
        (e.shot() as u8, e.pass(), e.void(), e.px, ppp.to_bits(), shotcache::CELL, e.canopies, &e.stumps, e.solid()).hash(&mut h);
        // Проёмы в стенах над маршами режет этаж ниже — в отпечатке карты этого этажа их нет.
        for gap in self.flight_exits().iter() {
            (gap.a.map(f32::to_bits), gap.b.map(f32::to_bits)).hash(&mut h);
        }
        // Кладку стены разворачивает и подсовывает под соседнюю то, что у её конца: у дальних
        // кусков той же стены в отпечатке этого нет.
        let ends = self.wall_ends();
        for (wall, ends) in self.map.walls.iter().zip(ends.iter()).filter(|(_, ends)| **ends != Default::default()) {
            ends.hash(&mut h);
            wall.points.iter().for_each(|p| p.map(f32::to_bits).hash(&mut h));
        }
        // Что из плоского осталось рисунком пола: решает мост или помост рядом, а не сама вещь.
        if let Some(bound) = e.floor_props.get(self.level) {
            for p in self.map.props.iter().enumerate().filter(|(i, _)| bound.contains(i)).map(|(_, p)| p) {
                (&p.asset, p.pos.map(f32::to_bits)).hash(&mut h);
            }
        }
        // Стёкла подоконников и пни берутся из библиотеки: другая библиотека — другие.
        self.library.assets.len().hash(&mut h);
        for a in &self.library.assets {
            a.key.hash(&mut h);
        }
        h.finish()
    }

    /// Разложить проход на плитки. С кэшем: отпечаток каждого куска картинки, найденные на
    /// диске куски — сразу в картинку, плитки — только там, где куска нет.
    fn plan_pass(&mut self, ppp: f32) {
        let Some(mut e) = self.export.take() else { return };
        e.planned = true;
        let (w, h) = (e.image.width(), e.image.height());
        let tile = e.tile;
        // Плитки окна — их левые верхние точки в картинке.
        let grid: Vec<[u32; 2]> = (0..h.div_ceil(tile[1])).flat_map(|ty| (0..w.div_ceil(tile[0])).map(move |tx| [tx * tile[0], ty * tile[1]])).collect();
        #[cfg(not(target_arch = "wasm32"))]
        if e.cached {
            use shotcache::CELL;
            let started = crate::plat::Instant::now();
            let (nx, ny) = (w.div_ceil(CELL), h.div_ceil(CELL));
            if e.prints.as_ref().map(|p| p.0) != Some(e.doing) {
                e.prints = Some((e.doing, shotcache::Prints::new(&self.map, &mut self.chunk_memo)));
            }
            let salt = self.shot_salt(&e, ppp);
            let px = e.px as f32;
            let o = e.origin;
            let prints = &e.prints.as_ref().expect("отпечатки этажа").1;
            e.prints_now = (0..ny * nx)
                .map(|c| {
                    let (i, j) = (c % nx, c / nx);
                    let (x0, y0, x1, y1) = (i * CELL, j * CELL, ((i + 1) * CELL).min(w), ((j + 1) * CELL).min(h));
                    prints.cell([o[0] + x0 as f32 / px, o[1] + y0 as f32 / px, o[0] + x1 as f32 / px, o[1] + y1 as f32 / px], salt)
                })
                .collect();
            // Куски с диска — сразу в картинку, полосами по потокам: полоса кусков —
            // свои строки картинки, потоки друг другу не мешают.
            let fps = std::mem::take(&mut e.prints_now);
            let store = self.shot_store();
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
            let row = (w * 3) as usize;
            let raw: &mut [u8] = &mut e.image;
            let mut per: Vec<Vec<(u32, &mut [u8])>> = (0..threads).map(|_| Vec::new()).collect();
            for (j, band) in raw.chunks_mut(row * CELL as usize).enumerate() {
                per[j % threads].push((j as u32, band));
            }
            let fps_ref = &fps;
            let fresh = e.fresh;
            let missing: Vec<u32> = std::thread::scope(|s| {
                let jobs: Vec<_> = per
                    .into_iter()
                    .map(|list| {
                        s.spawn(move || {
                            let mut miss = Vec::new();
                            for (j, band) in list {
                                let ch = (CELL).min(h - j * CELL);
                                for i in 0..nx {
                                    let c = j * nx + i;
                                    let cw = CELL.min(w - i * CELL);
                                    match (!fresh).then(|| store.load(fps_ref[c as usize], cw, ch)).flatten() {
                                        Some(rgb) => {
                                            let line = (cw * 3) as usize;
                                            for y in 0..ch as usize {
                                                let at = y * row + (i * CELL * 3) as usize;
                                                band[at..at + line].copy_from_slice(&rgb[y * line..(y + 1) * line]);
                                            }
                                        }
                                        None => miss.push(c),
                                    }
                                }
                            }
                            miss
                        })
                    })
                    .collect();
                jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
            });
            e.prints_now = fps;
            e.missing = vec![false; (nx * ny) as usize];
            for &c in &missing {
                e.missing[c as usize] = true;
            }
            // Недостающее — плитками от недостающих кусков; если так выходит не меньше
            // плиток, чем сеткой окна (первая выгрузка), — сеткой.
            let spots = shotcache::cover(&e.missing, [nx, ny], [w, h], tile);
            let miss = &e.missing;
            e.tiles = if spots.len() < grid.len() { spots } else { grid.into_iter().filter(|o| shotcache::touches_missing(miss, [nx, ny], [w, h], *o, tile)).collect() };
            e.cells_total += nx * ny;
            e.cells_cached += nx * ny - missing.len() as u32;
            e.planning += started.elapsed().as_secs_f32();
            self.export = Some(e);
            return;
        }
        e.tiles = grid;
        e.missing.clear();
        self.export = Some(e);
    }

    /// Снимок пришёл: вырезать плитку в большую картинку; последняя — записать файлы.
    pub(super) fn export_tile(&mut self, ctx: &egui::Context, shot: &egui::ColorImage) {
        let ppp = ctx.pixels_per_point();
        let canvas = self.canvas;
        let Some(e) = &mut self.export else { return };
        let [x0, y0] = e.tiles[e.next];
        let (ox, oy) = ((canvas.min.x * ppp).ceil() as usize + e.pad as usize, (canvas.min.y * ppp).ceil() as usize + e.pad as usize);
        let w = e.tile[0].min(e.image.width() - x0);
        let h = e.tile[1].min(e.image.height() - y0);
        let [sw, sh] = shot.size;
        let iw = e.image.width() as usize;
        let raw: &mut [u8] = &mut e.image;
        for y in 0..h as usize {
            let sy = oy + y;
            if sy >= sh {
                break;
            }
            let at = ((y0 as usize + y) * iw + x0 as usize) * 3;
            for x in 0..(w as usize).min(sw.saturating_sub(ox)) {
                let c = shot.pixels[sy * sw + ox + x];
                raw[at + x * 3..at + x * 3 + 3].copy_from_slice(&[c.r(), c.g(), c.b()]);
            }
        }
        let Some(e) = &mut self.export else { return };
        e.next += 1;
        e.asked = false;
        e.settle = 0;
        if e.next < e.tiles.len() {
            return;
        }
        self.pass_done();
    }

    /// Снятые куски, которых не было в кэше, — на диск. Кусок мог лечь на две плитки,
    /// поэтому — когда снят весь проход.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_missing(&mut self) {
        use shotcache::CELL;
        if !self.export.as_ref().is_some_and(|e| e.cached && e.missing.iter().any(|&m| m)) {
            return;
        }
        // Выгрузка — на время в сторону: куски уходят в очередь записи по одному, а не
        // копятся все разом (у большой карты — тысячи кусков, сотни мегабайт).
        let Some(mut e) = self.export.take() else { return };
        let missing = std::mem::take(&mut e.missing);
        let prints = std::mem::take(&mut e.prints_now);
        let (iw, ih) = (e.image.width(), e.image.height());
        let nx = iw.div_ceil(CELL);
        let store = self.shot_store();
        for (c, _) in missing.iter().enumerate().filter(|m| *m.1) {
            let (cx, cy) = ((c as u32 % nx) * CELL, (c as u32 / nx) * CELL);
            let (cw, ch) = (CELL.min(iw - cx), CELL.min(ih - cy));
            let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
            for y in cy..cy + ch {
                let at = ((y * iw + cx) * 3) as usize;
                rgb.extend_from_slice(&e.image.as_raw()[at..at + (cw * 3) as usize]);
            }
            store.save(prints[c], cw, ch, rgb);
        }
        self.export = Some(e);
    }

    /// Проход снят: следующий проход, следующий этаж или запись файлов.
    fn pass_done(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.save_missing();
        let Some(e) = &mut self.export else { return };
        e.next = 0;
        e.planned = false;
        e.asked = false;
        e.settle = 0;
        // Только картинка: вернуть камеру и выбор, файлов не писать.
        if e.picture {
            let Some(e) = self.export.take() else { return };
            self.cam = e.cam;
            self.sel = e.sel;
            self.picture = Some(e.image);
            return;
        }
        // Этаж снимается в несколько проходов: с тайлами — пол без стен, стены на
        // чёрном и на белом; верхний этаж — ещё раз на белой пустоте.
        let (shots, at) = (e.shots(), e.wall_pass as usize);
        if at + 1 < shots.len() {
            let fresh = image::RgbImage::new(e.image.width(), e.image.height());
            let shot = std::mem::replace(&mut e.image, fresh);
            match shots[at] {
                Shot::Whole | Shot::Floor => e.floor = Some(shot),
                Shot::White => e.floor_white = Some(shot),
                Shot::WallsBlack | Shot::WallsWhite => e.wall_shot = Some(shot),
            }
            e.wall_pass += 1;
            return;
        }
        // Последний проход: в `image` возвращается первый снимок этажа.
        if let Some(floor) = e.floor.take() {
            let last = std::mem::replace(&mut e.image, floor);
            match (shots[at], e.wall_shot.take()) {
                (Shot::WallsWhite, Some(black)) => e.walls.push([black, last]),
                (Shot::White, _) => e.floor_white = Some(last),
                _ => {}
            }
        }
        let white = e.floor_white.take();
        e.whites.push(white);
        e.wall_pass = 0;
        // Этаж снят — следующий, пока не кончатся.
        if e.doing + 1 < self.levels.len() {
            let fresh = image::RgbImage::new(e.image.width(), e.image.height());
            e.done.push(std::mem::replace(&mut e.image, fresh));
            e.doing += 1;
            let k = e.doing;
            self.switch_level(k);
            return;
        }
        let Some(mut e) = self.export.take() else { return };
        let last = std::mem::replace(&mut e.image, image::RgbImage::new(1, 1));
        e.done.push(last);
        self.switch_level(e.start_level);
        self.cam = e.cam;
        self.sel = e.sel.take();
        // Снимок для окна 3D: файлов нет, сцена — в окно.
        #[cfg(not(target_arch = "wasm32"))]
        if e.view3d {
            self.finish_view3d(&e);
            return;
        }
        let shot_s = e.began.elapsed().as_secs_f32();
        let result = self.write_export(&e);
        if self.big.is_some() {
            self.big_next(result);
            return;
        }
        if let Some(t) = &mut self.export_timing {
            let r = |s: f32| (s * 100.0).round() / 100.0;
            t["shots"] = serde_json::json!(e.shots_taken);
            t["shooting"] = serde_json::json!(r(shot_s - e.planning));
            t["planning"] = serde_json::json!(r(e.planning));
            t["prepare"] = serde_json::json!(r(e.prepare));
            t["cells"] = serde_json::json!(e.cells_total);
            t["cells_cached"] = serde_json::json!(e.cells_cached);
            t["total"] = serde_json::json!(r(e.began.elapsed().as_secs_f32()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(store) = &self.shot_store {
            store.prune(shotcache::DISK_LIMIT);
        }
        match &result {
            Ok(msg) => self.notice = Some(msg.clone()),
            Err(err) => self.error = Some(format!("Выгрузка не удалась: {err}")),
        }
        if e.quit {
            match result {
                Ok(msg) => println!("{msg}"),
                Err(err) => eprintln!("{err}"),
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(store) = &self.shot_store {
                store.flush(std::time::Duration::from_secs(20));
            }
            self.recovery.close();
            std::process::exit(0);
        }
    }

    /// Картинка, сцена Foundry и Universal VTT рядом друг с другом; у нескольких
    /// этажей — картинка и `.dd2vtt` на каждый, сцена одна, этажи в ней — уровни.
    pub(super) fn write_export(&mut self, e: &Export) -> Result<String, String> {
        // Файлы копятся здесь: программа пишет их на диск, модуль отдаёт Foundry.
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let mut laps = Laps::new();
        // Кэш — и крышам, и сжатию фона и стен в потоках (им — своя копия ручки).
        #[cfg(not(target_arch = "wasm32"))]
        let cache: Option<shotcache::Store> = Some(self.shot_store().clone());
        #[cfg(target_arch = "wasm32")]
        let cache: Option<shotcache::Store> = None;
        let n = e.done.len();
        // Имена файлов — латиницей: кириллицу Foundry превращает в длинные `%D0%9A…`.
        let base = if e.stem.is_empty() { export::ascii_name(&e.name) } else { e.stem.clone() };
        let stem = |k: usize| if n == 1 { base.clone() } else { format!("{}_{}", base, k + 1) };
        // Картинки ассетов — по одной на ассет, по его имени, в общей папке, как библиотека FA.
        let mut shelf = Shelf::new(export::shared_dir(&e.dir));
        let mut srcs = Vec::new();
        let mut layouts = Vec::new();
        // Контуры палаток по картинке — один раз на картинку.
        let mut hulls: std::collections::HashMap<String, Vec<[f32; 2]>> = std::collections::HashMap::new();
        // Фон верхнего этажа, где на нём есть пустота, — с прозрачностью: в Foundry
        // сквозь неё виден этаж ниже. Закрашенный целиком — сплошной, как у первого.
        let mut open: Vec<Option<image::RgbaImage>> = Vec::new();
        let mut bg_paths: Vec<PathBuf> = Vec::new();
        // Фон этажа сжимается в своём потоке, пока рисуются крыши и тайлы: у большой карты
        // это десятки секунд. WebP вышел или JPEG — видно, когда поток закончил.
        let mut bg_jobs: Vec<Pending<Result<(Vec<u8>, &'static str), String>>> = Vec::new();
        // Кусок мира для Boundless: фон и стены идут в его пирамиду, своих файлов у куска нет.
        let chunk = self.big.is_some();
        // Предметы с 3D-моделью (полки WoW и CC0): их тайлам — модель 3D Canvas рядом со сценой.
        #[cfg(not(target_arch = "wasm32"))]
        let models3d = if e.three_d && e.canopies && !chunk {
            let keys: Vec<String> = (0..n).flat_map(|k| self.export_level(e, k).props.iter().filter(|p| p.own_tile() || (p.is_canopy() && map::name_traits(&p.asset).model)).map(|p| p.asset.clone()).collect::<Vec<_>>()).collect();
            self.models_for(keys)
        } else {
            Default::default()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut model_srcs: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        // Сколько тайлов-предметов вышло моделями и сколько из них — модели WoW.
        let mut modelled = (0usize, 0usize);
        for (k, img) in e.done.iter().enumerate() {
            let holes = e.whites.get(k).and_then(|w| w.as_ref()).and_then(|white| export::floor_from_pair(img, white, e.px));
            let job = match &holes {
                _ if chunk => Pending::Ready(Ok((Vec::new(), "webp"))),
                Some(rgba) => {
                    let (rgba, cache) = (rgba.clone(), cache.clone());
                    Pending::spawn(move || encode_cached(cache, "floor-rgba-88", rgba.dimensions().into(), rgba.as_raw(), || Ok(export::layer_bytes(&rgba, 88.0))))
                }
                None => {
                    let (img, cache) = (img.clone(), cache.clone());
                    Pending::spawn(move || encode_cached(cache, "floor-rgb-88", img.dimensions().into(), img.as_raw(), || background_bytes(&img)))
                }
            };
            bg_jobs.push(job);
            open.push(holes);
            let map = self.export_level(e, k);
            // Вырез воды под мостом — по нарисованному: рамка картинки, по разу на картинку.
            let sources = &self.textures.sources;
            let boxes = std::cell::RefCell::new(std::collections::HashMap::new());
            let seen = |key: &str| *boxes.borrow_mut().entry(key.to_owned()).or_insert_with(|| library::visible_box(sources, key));
            let edges = match &e.district {
                Some(d) => d.edges[k].clone(),
                None => map.room_edges(),
            };
            let mut lay = export::layout_seen(map, &edges, &seen);
            // Стены палаток — по нарисованному пологу, а не по полям картинки.
            let mut tents = Vec::new();
            for p in map.props.iter().filter(|p| map::awning_by_name(&p.asset)) {
                if !hulls.contains_key(&p.asset) {
                    let hull = self.textures.bytes(&p.asset).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| export::alpha_hull(&i.to_rgba8())).unwrap_or_default();
                    hulls.insert(p.asset.clone(), hull);
                }
                tents.extend(export::tent_walls(p, Some(&hulls[&p.asset])));
            }
            lay.tents = tents;
            // Зона осмотра предмета — по контуру нарисованного, как полог палатки.
            for z in lay.inspects.iter_mut() {
                let Some(p) = z.prop.and_then(|i| map.props.get(i)) else { continue };
                if !hulls.contains_key(&p.asset) {
                    let hull = self.textures.bytes(&p.asset).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| export::alpha_hull(&i.to_rgba8())).unwrap_or_default();
                    hulls.insert(p.asset.clone(), hull);
                }
                z.outline = export::inspect_outline(p, Some(&hulls[&p.asset]), seen(&p.asset));
            }
            if e.district.is_some() {
                lay.clip_to(map.width as f32, map.height as f32);
            }
            // С марша лестницы этажа ниже — выход в стене края дыры.
            if k > 0 {
                let cover = covers_of(open[k].as_ref(), [map.width as f32, map.height as f32]);
                open_flight_exits(self.export_level(e, k - 1), &cover, &mut lay);
            }
            layouts.push(lay);
            laps.lap("layout");
        }
        export::unique_inspect_keys(&mut layouts);
        // Створки — отдельными картинками рядом со сценой: Foundry их двигает.
        let mut leaves = std::collections::HashMap::new();
        for key in layouts.iter().flat_map(|l| l.portals.iter()).filter_map(|p| p.leaf.clone()) {
            if leaves.contains_key(&key) {
                continue;
            }
            // Foundry вращает створку вокруг левого конца картинки, а петля у FA
            // и у встроенных нарисована справа: створка уходит отражённой.
            let img = image::DynamicImage::ImageRgba8(self.textures.rgba(&key)?).fliph();
            let width = img.width();
            let src = shelf.put(&format!("{}_leaf", export::asset_stem(&key)), export::webp_bytes(&img.to_rgba8(), 90.0), &mut files);
            leaves.insert(key, export::LeafFile { src, width });
        }
        laps.lap("leaves");
        // Крыши — картинками по одной, рядом со сценой.
        let mut roof_tiles: Vec<Vec<export::RoofTile>> = Vec::new();
        let mut roof_count = 0;
        let mut canopies: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        // Слой стен каждого этажа (он же для Universal VTT) и его файл.
        let mut wall_layers: std::collections::HashMap<usize, image::RgbaImage> = std::collections::HashMap::new();
        let mut foregrounds: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
        let mut wall_paths: std::collections::HashMap<usize, PathBuf> = std::collections::HashMap::new();
        let mut wall_jobs: Vec<(usize, Pending<Result<(image::RgbaImage, Vec<u8>, &'static str), String>>)> = Vec::new();
        let store = cache.as_ref();
        for k in 0..n {
            let map = self.export_level(e, k);
            let mut tiles = Vec::new();
            // Кусок мира для Boundless берёт крыши с целого этажа: на обрезке карты дом у края куска
            // выходил двумя половинами — без труб и пристроек другой, — и открывалась одна из них.
            let cut = e.district.as_ref().filter(|_| chunk).map(|d| d.area);
            let house_map = if cut.is_some() { self.whole_level(k) } else { map };
            let mut pics = self.roof_pictures(house_map, e.px, store, cut.map(|a| a.map(|v| v as f32)))?;
            let rects = house_map.roofs.len();
            let p = e.px as f32;
            // 3D: земля этажа под крышами и предметами — рельеф и помосты (марши здесь не нужны).
            let ground3d = (e.three_d && !chunk).then(|| crate::ground3d::ground(map, k > 0, None, &|_| None, &|_| true).0);
            // Скат — через наружный край стен этажа.
            let wall = storey_style(map).width / 2.0;
            // Порядок тайлов — порядок в редакторе: крыши по контуру, над ними прямоугольные
            // по номеру. Башенка и плоская крыша на доме по контуру уходили под его кровлю.
            // Крыши по контуру (из OSM) — тоже по одной. Крышное над ними (свод ангара,
            // купол, шатёр) — в их картинке: отдельным тайлом оно висело бы над комнатой.
            for (idx, r) in house_map.outline_roofs.iter().enumerate() {
                let Some(pic) = pics.remove(&(rects + idx)) else { continue };
                let smoke = smoke_spots(&on_roof(house_map, |q| r.contains(q)), p);
                roof_count += 1;
                let file = e.dir.join(format!("{}_roof_{roof_count}.webp", stem(k)));
                let mut model = export::RoofTile::default();
                if let Some(g) = &ground3d {
                    let clip = ([0.0, 0.0], [map.width as f32, map.height as f32]);
                    if let Some(roof) = crate::roof3d::outline(r, crate::scene3d::eave_over(g, &outline_poly(r)), roof_picture(&pic), pic.frame(), clip) {
                        roof_model(&mut model, &roof, &pic.bytes, e.dir.join(format!("{}_roof_{roof_count}_3d.glb", stem(k))), &mut files)?;
                    }
                }
                files.push((file.clone(), pic.bytes));
                tiles.push(export::RoofTile {
                    model: model.model,
                    model_base: model.model_base,
                    src: export::foundry_src(&file),
                    rect: [(pic.origin[0] * p).round() as i64, (pic.origin[1] * p).round() as i64, (pic.size[0] as f32 * p / pic.ppc).round() as i64, (pic.size[1] as f32 * p / pic.ppc).round() as i64],
                    rotation: 0.0,
                    shelter: true,
                    fade: true,
                    leaves: false,
                    low: false,
                    wind: 1.0,
                    rope: false,
                    web: None,
                    chest: None,
                    living: None,
                    scuppers: Vec::new(),
                    chimneys: smoke,
                    outline: roofs::outline(r).into_iter().map(|(ring, hole)| (ring.iter().map(|v| [v[0] * p, v[1] * p]).collect(), hole)).collect(),
                    surface: roofs::eaves(r).into_iter().map(|(ring, hole)| (ring.iter().map(|v| [v[0] * p, v[1] * p]).collect(), hole)).collect(),
                    ..Default::default()
                });
            }
            for (ri, r) in house_map.roofs.iter().enumerate() {
                let Some(pic) = pics.remove(&ri) else { continue };
                let fixtures = r.fixtures();
                let smoke = smoke_spots(&on_roof(house_map, |q| r.contains(q)), p);
                roof_count += 1;
                let file = e.dir.join(format!("{}_roof_{roof_count}.webp", stem(k)));
                let mut tile = export::RoofTile { src: export::foundry_src(&file), rect: [(pic.origin[0] * p).round() as i64, (pic.origin[1] * p).round() as i64, (pic.size[0] as f32 * p / pic.ppc).round() as i64, (pic.size[1] as f32 * p / pic.ppc).round() as i64], rotation: 0.0, shelter: true, fade: true, leaves: false, low: false, wind: 1.0, rope: false, web: None, chest: None, living: None, scuppers: fixtures.iter().filter(|f| f.0.contains("Scupper")).map(|f| [f.1[0] * p, f.1[1] * p, f.2]).collect(), chimneys: smoke, surface: vec![(r.outline().iter().map(|v| [v[0] * p, v[1] * p]).collect(), false)], ..Default::default() };
                if let Some(g) = &ground3d {
                    let roof = crate::roof3d::rect(r, crate::scene3d::eave_over(g, &r.outline()), wall, roof_picture(&pic), pic.frame());
                    roof_model(&mut tile, &roof, &pic.bytes, e.dir.join(format!("{}_roof_{roof_count}_3d.glb", stem(k))), &mut files)?;
                }
                files.push((file.clone(), pic.bytes));
                tiles.push(tile);
            }
            if let Some([x0, y0, ..]) = cut {
                tiles.iter_mut().for_each(|t| t.shift([-((x0 * e.px) as i64), -((y0 * e.px) as i64)]));
            }
            laps.lap("roofs");
            // Кроны — один файл на вид дерева, выше токенов, как крыши.
            for (i, prop) in map.props.iter().enumerate().filter(|(_, p)| e.canopies && !p.in_ground() && (p.is_canopy() || map::bush_by_name(&p.asset) || map::awning_by_name(&p.asset) || map::line_by_name(&p.asset))) {
                // Подкрашенная крона — свой файл: та же картинка в другом цвете. В мире Boundless
                // отражённая — тоже свой файл: отражать тайлы он не умеет.
                let mirror = chunk && prop.flip;
                let look = prop.tint.map_or_else(|| prop.asset.clone(), |t| format!("{}#{t:?}", prop.asset));
                let look = if mirror { format!("{look}#fx") } else { look };
                if !canopies.contains_key(&look) {
                    let mut img = image::DynamicImage::ImageRgba8(self.textures.rgba(&prop.asset)?);
                    if mirror {
                        img = img.fliph();
                    }
                    if let Some(t) = prop.tint {
                        let mut rgba = img.to_rgba8();
                        for p in rgba.pixels_mut() {
                            for c in 0..3 {
                                p[c] = (p[c] as u16 * t[c] as u16 / 255) as u8;
                            }
                        }
                        img = image::DynamicImage::ImageRgba8(rgba);
                    }
                    // В родном разрешении, как в паке; огромное — не больше 4096 точек.
                    let img = if img.width().max(img.height()) > 4096 { img.resize(4096, 4096, image::imageops::FilterType::Lanczos3) } else { img };
                    // Имя — по ассету; подкрашенная крона — с тоном.
                    let name = match prop.tint {
                        Some([r, g, b]) => format!("{}_t{r:02x}{g:02x}{b:02x}", export::asset_stem(&prop.asset)),
                        None => export::asset_stem(&prop.asset),
                    };
                    let name = if mirror { format!("{name}_fx") } else { name };
                    let src = shelf.put(&name, export::webp_bytes(&img.to_rgba8(), 88.0), &mut files);
                    canopies.insert(look.clone(), src);
                }
                let size = [prop.size[0] * prop.scale, prop.size[1] * prop.scale];
                let mut tile = export::canopy_tile(canopies[&look].clone(), prop.pos, size, prop.rot, e.px);
                tile.flip = prop.flip && !mirror;
                tile.fade = !map::is_bare_tree(&prop.asset);
                // Навес не качается, но держит дождь; куст и крона — под ветром.
                tile.shelter = !prop.is_canopy() && map::awning_by_name(&prop.asset);
                tile.low = tile.shelter;
                // Бельё колышется, но не гаснет: оно выше голов, и листья с него не летят.
                if map::line_by_name(&prop.asset) {
                    tile.fade = false;
                    tile.leaves = false;
                    tile.rope = true;
                }
                // Куст ниже кроны и жёстче: лишь колышется. Он по колено: лежит на
                // земле под токенами и не гаснет, как крона над головой.
                if map::bush_by_name(&prop.asset) {
                    tile.wind = 0.35;
                    tile.ground = true;
                    tile.fade = false;
                    tile.order = Some((prop.layer(), i));
                }
                // Дерево с моделью: в 2D крона над токенами, в 3D модель стоит на земле.
                #[cfg(not(target_arch = "wasm32"))]
                if prop.is_canopy()
                    && let Some(found) = models3d.get(&prop.asset)
                {
                    set_model(&mut tile, &prop.asset, size, found, &e.dir, &mut model_srcs, &mut files)?;
                    tile.model_base = Some(ground3d.as_ref().map_or(0.0, |g| g.at(prop.pos)));
                    tile.prop = Some(i);
                    modelled.0 += 1;
                    if self.on_wow_shelf(&prop.asset) {
                        modelled.1 += 1;
                    }
                }
                tiles.push(tile);
            }
            // Паутина и сундуки — тайлами на полу: паутину покачивает, сундук
            // открывается. Картинка — одна на ассет.
            // Остальные предметы — тоже тайлами, в родном разрешении картинки,
            // по слою: кто выше, тот позже.
            // Крышное над крышей уже в её картинке — и над прямоугольной, и по контуру.
            let baked = |p: &Prop| (map::ON_ROOF..map::ABOVE_ROOFS).contains(&p.layer()) && (map.roofs.iter().any(|r| r.contains(p.pos)) || map.outline_roofs.iter().any(|r| r.contains(p.pos)));
            let mut items: Vec<(usize, &Prop)> = map.props.iter().enumerate().filter(|&(i, p)| e.canopies && e.own_tile(k, i, p) && !baked(p) && !p.with_walls()).collect();
            items.sort_by_key(|(_, p)| p.layer());
            // Что на чём стоит (подсвечник на столе) — по моделям: высота тайла в 3D Canvas.
            #[cfg(not(target_arch = "wasm32"))]
            let rests = if models3d.is_empty() {
                vec![0.0; items.len()]
            } else {
                let rest: Vec<super::props3d::Rest> = items
                    .iter()
                    .map(|(_, p)| super::props3d::Rest::new(p, models3d.get(&p.asset).map(|(m, _)| m.clone())))
                    .collect();
                super::props3d::rests(&rest)
            };
            // Лестницы над маршем этажа ниже: в 3D на их месте сам марш.
            let over_flight = if ground3d.is_some() && k > 0 { crate::ground3d::over_flight(map, self.export_level(e, k - 1), &has_model) } else { Default::default() };
            for (idx, (i, prop)) in items.into_iter().enumerate() {
                let size = [prop.size[0] * prop.scale, prop.size[1] * prop.scale];
                // Картинка — одна на ассет и без тени (тень рисует «Wild Canvas» по пометке
                // плитки); предмет в воде — только сухой верх, своя картинка на ватерлинию.
                let sunk = prop.sunk();
                // Мир Boundless: отражать тайлы он не умеет — отражённый предмет кладётся своей
                // картинкой, точки на ней (концы гамака и паутины, ось крана) отражаются следом.
                // Механизм, ветроуказатель и колонку «Wild Canvas» рисует по раскладке картинки
                // из пака: их картинка прежняя, в манифест идёт `scaleX` −1, и меш Boundless
                // отражает сам «Wild Canvas» — раскладка отражается вместе с ним.
                let mirror = chunk && prop.flip && map::living_by_name(&prop.asset).is_none();
                let mut save = |key: &str, files: &mut Vec<(PathBuf, Vec<u8>)>| -> Result<String, String> {
                    let slot = format!("{key}{}{}", if sunk > 0.0 { format!("#dry{sunk:.3}") } else { String::new() }, if mirror { "#fx" } else { "" });
                    if let Some(src) = canopies.get(&slot) {
                        return Ok(src.clone());
                    }
                    let name = if sunk > 0.0 { format!("{}_dry{:02}", export::asset_stem(key), (sunk * 100.0).round() as u32) } else { export::asset_stem(key) };
                    let name = if mirror { format!("{name}_fx") } else { name };
                    let src = shelf.put(&name, self.asset_webp(key, sunk, mirror)?, files);
                    canopies.insert(slot, src.clone());
                    Ok(src)
                };
                let src = save(&prop.asset, &mut files)?;
                let mut tile = export::canopy_tile(src.clone(), prop.pos, size, prop.rot, e.px);
                tile.prop = Some(i);
                tile.order = Some((prop.layer(), i));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    // Клетка — 5 футов.
                    tile.rest = rests[idx] * 5.0;
                }
                // 3D: предмет на помосте или склоне — на их высоте (3D Canvas так же поднимает фишку).
                // Лестница над маршем этажа ниже в 3D не видна: там сам марш (в 2D она на месте).
                if let Some(g) = &ground3d {
                    tile.rest += g.at(prop.pos) * 5.0;
                    tile.hide3d = tile.prop.is_some_and(|i| over_flight.contains(&i));
                }
                #[cfg(target_arch = "wasm32")]
                let _ = idx;
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(found) = models3d.get(&prop.asset) {
                    set_model(&mut tile, &prop.asset, size, found, &e.dir, &mut model_srcs, &mut files)?;
                    modelled.0 += 1;
                    if self.on_wow_shelf(&prop.asset) {
                        modelled.1 += 1;
                    }
                }
                tile.flip = prop.flip && !mirror;
                tile.fade = false;
                tile.leaves = false;
                tile.item = true;
                tile.shadow = map.shadows.on && prop.carries_shadow();
                tile.above = prop.layer() >= map::ON_ROOF;
                tile.hover = map::hover_by_name(&prop.asset);
                tile.afloat = map::afloat_by_name(&prop.asset) && map.on_water(prop.pos);
                tile.swing = if map::swing_by_name(&prop.asset) { library::strand_ends(&self.textures.sources, &prop.asset) } else { None };
                (tile.slew, tile.rail) = export::machine(house_map, prop, cut.map_or([0.0; 2], |[x0, y0, ..]| [x0 as f32, y0 as f32]), e.px);
                tile.tint = prop.tint;
                if mirror {
                    // Стрела крана смотрит вверх по картинке и после отражения — меняется лишь ось.
                    tile.swing = tile.swing.map(export::mirror_ends);
                    tile.slew = tile.slew.map(|[ax, ay, arc]| [1.0 - ax, ay, arc]);
                }
                if !(map::web_by_name(&prop.asset) || map::chest_variants(&prop.asset).is_some() || map::speaker_by_name(&prop.asset)) {
                    tiles.push(tile);
                    continue;
                }
                if let Some(living) = map::living_by_name(&prop.asset) {
                    tile.living = Some(living);
                    tile.layout = map::live_layout(&prop.asset).map(|(_, layout)| layout);
                    tiles.push(tile);
                    continue;
                }
                match map::chest_variants(&prop.asset) {
                    // Нет открытого или пустого в библиотеке — тот же закрытый.
                    Some((open, empty)) => {
                        let open = save(&open, &mut files).unwrap_or_else(|_| src.clone());
                        let empty = save(&empty, &mut files).unwrap_or_else(|_| open.clone());
                        tile.chest = Some((open, empty));
                    }
                    None => tile.web = Some(library::strand_ends(&self.textures.sources, &prop.asset).map(|e| if mirror { export::mirror_ends(e) } else { e })),
                }
                tiles.push(tile);
            }
            // Куст — среди вещей на полу, а не под ними всеми: лужа со слоем пола — под ним.
            tiles.sort_by_key(|t| t.order);
            laps.lap("tiles");
            // Стены этажа — слоем во всю сцену, в `foreground` уровня: ядро держит его на
            // верхе этажа, над мебелью и токенами и под крышами. В нём же тень стен,
            // окна, косяки и слой «над стенами».
            if let Some([black, white]) = e.walls.get(k) {
                let layer = export::layer_from_pair(black, white);
                if chunk {
                    wall_jobs.push((k, Pending::Ready(Ok((layer, Vec::new(), "webp")))));
                } else if export::opaque_box(&layer, 8).is_some() {
                    let cache = cache.clone();
                    wall_jobs.push((k, Pending::spawn(move || {
                        let (bytes, ext) = encode_cached(cache, "walls-rgba-90", layer.dimensions().into(), layer.as_raw(), || Ok(export::layer_bytes(&layer, 90.0)))?;
                        Ok((layer, bytes, ext))
                    })));
                }
            }
            roof_tiles.push(tiles);
            laps.lap("walls");
        }
        // Сжатое в потоках — в файлы.
        for (k, job) in wall_jobs {
            let (layer, bytes, ext) = job.join()??;
            let file = e.dir.join(format!("{}_walls.{ext}", stem(k)));
            files.push((file.clone(), bytes));
            foregrounds.insert(k, export::foundry_src(&file));
            wall_paths.insert(k, file);
            wall_layers.insert(k, layer);
        }
        laps.lap("walls_wait");
        for (k, job) in bg_jobs.into_iter().enumerate() {
            let (bytes, ext) = job.join()??;
            let img_path = e.dir.join(format!("{}.{ext}", stem(k)));
            files.push((img_path.clone(), bytes));
            bg_paths.push(img_path.clone());
            srcs.push(export::foundry_src(&img_path));
        }
        laps.lap("background_wait");
        // Верхний этаж с пустотой — куском, где на нём нарисовано, а не во всю сцену: стена по
        // гребню над замком в 140×110 клеток занимает малую долю сцены, а слой во всю сцену —
        // сотни мегабайт видеопамяти у каждого игрока. Фон и стены режутся по одной рамке
        // (у уровня они кладутся по общим `textures`); кусок почти во всю сцену не режется.
        let mut pieces: std::collections::HashMap<usize, ([u32; 2], [u32; 4])> = std::collections::HashMap::new();
        for k in 1..n {
            let Some(bg) = open[k].as_ref() else { continue };
            let size = [bg.width(), bg.height()];
            let walls = wall_layers.get(&k);
            let Some(piece) = export::level_piece_box(&[export::opaque_box(bg, 8), walls.and_then(|l| export::opaque_box(l, 8))], size, 4) else { continue };
            if piece[2] as u64 * piece[3] as u64 * 4 > size[0] as u64 * size[1] as u64 * 3 {
                continue;
            }
            let cut = |img: &image::RgbaImage| image::imageops::crop_imm(img, piece[0], piece[1], piece[2], piece[3]).to_image();
            let (bytes, ext) = export::layer_bytes(&cut(bg), 88.0);
            let path = e.dir.join(format!("{}.{ext}", stem(k)));
            files.retain(|(p, _)| p != &bg_paths[k]);
            files.push((path.clone(), bytes));
            srcs[k] = export::foundry_src(&path);
            if let (Some(layer), Some(old)) = (walls, wall_paths.get(&k)) {
                let (bytes, ext) = export::layer_bytes(&cut(layer), 90.0);
                let path = e.dir.join(format!("{}_walls.{ext}", stem(k)));
                files.retain(|(p, _)| p != old);
                files.push((path.clone(), bytes));
                foregrounds.insert(k, export::foundry_src(&path));
            }
            pieces.insert(k, (size, piece));
        }
        let levels: Vec<export::SceneLevel> = (0..n)
            .map(|k| export::SceneLevel { name: if n == 1 { e.name.clone() } else { self.level_name(k) }, image_src: srcs[k].clone(), layout: &layouts[k], roofs: std::mem::take(&mut roof_tiles[k]) })
            .collect();
        let layers: Vec<export::LevelLayers> = (0..n).map(|k| export::LevelLayers { foreground: foregrounds.remove(&k), solid: open[k].as_ref().map(export::Solid::of) }).collect();
        let mut scene = export::foundry_layered(self.export_level(e, self.level), &e.name, &levels, &layers, e.px, &leaves);
        export::mark_floors(&mut scene, (0..n).map(|k| self.export_level(e, k)));
        let scene_px = [scene["width"].as_u64().unwrap_or(0) as u32, scene["height"].as_u64().unwrap_or(0) as u32];
        // Крыша низкой части дома, видная со второго этажа; у мира Boundless — когда собран весь пол.
        if !chunk {
            let mut cut: Vec<(PathBuf, Vec<u8>)> = Vec::new();
            let drawn: std::collections::HashMap<String, usize> = files.iter().enumerate().map(|(i, f)| (export::foundry_src(&f.0), i)).collect();
            let floors: Vec<Option<&export::Solid>> = layers.iter().map(|l| l.solid.as_ref()).collect();
            for up in (1..n).filter(|&k| floors[k].is_some()) {
                let made = std::cell::RefCell::new(&mut cut);
                crate::wings::into_scene(
                    &mut scene,
                    up,
                    &floors,
                    e.px,
                    |src| Some(image::load_from_memory(&files[*drawn.get(src)?].1).ok()?.to_rgba8()),
                    |src, img| {
                        let path = files[drawn[src]].0.with_file_name(crate::wings::file_name(src.rsplit('/').next().unwrap_or(src), up));
                        let name = export::foundry_src(&path);
                        made.borrow_mut().push((path, export::webp_bytes(img, 88.0)));
                        name
                    },
                );
            }
            files.extend(cut);
        }
        for (k, (size, piece)) in &pieces {
            scene["levels"][*k]["textures"] = export::level_piece_textures(scene_px, *size, *piece);
        }
        // 3D-модель карты для 3D Canvas: полы этажей с их картинкой, стены, проёмы, створки.
        if e.three_d && !chunk {
            let (bytes, bounds) = self.model_3d(e, &layouts, &open)?;
            let path = e.dir.join(format!("{base}_3d.glb"));
            let src = export::foundry_src(&path);
            files.push((path, bytes));
            export::model_tile(&mut scene, &src, bounds, e.px, n);
            laps.lap("3d");
        }
        // Тени предметов рисует «Wild Canvas»: солнце — у сцены.
        let shadows = &self.export_level(e, self.level).shadows;
        if shadows.on {
            scene["flags"][export::LIVE_MODULE]["shadows"] = export::shadow_flags(shadows);
        }
        if n > 1 {
            export::level_surfaces(&mut scene, (0..n).map(|k| self.export_level(e, k)));
            export::floor_lights(&mut scene, (0..n).map(|k| self.export_level(e, k)));
            export::mark_indoors(&mut scene, (0..n).map(|k| self.export_level(e, k)), &open.iter().map(|o| o.as_ref().is_none_or(|o| export::Solid::of(o).covers())).collect::<Vec<_>>());
        }
        // Ямы, бугры и глубина налитого — числами: у мира Boundless их пишет [`Self::big_next`].
        if !chunk {
            let made = self.relief_files(n, e.district.as_ref().map_or([0, 0, self.map.width, self.map.height], |d| d.area), |k| e.dir.join(format!("{}_relief.webp", stem(k))));
            export::relief_flag(&mut scene, &made.iter().map(|f| Some(export::foundry_src(&f.as_ref()?.0))).collect::<Vec<_>>(), self.level);
            files.extend(made.into_iter().flatten());
            laps.lap("relief");
        }
        // Пути картинок — с меткой содержимого: Foundry не покажет прежнюю под тем же именем.
        let mut tags: std::collections::HashMap<String, String> = files.iter().map(|(p, b)| (export::foundry_src(p), export::content_tag(b))).collect();
        tags.extend(shelf.tags.clone());
        export::tag_sources(&mut scene, &tags);
        // Район: модуль Foundry видит, какой кусок карты в сцене.
        if let Some(d) = &e.district {
            scene["flags"][export::OWN_MODULE]["district"] = serde_json::json!(d.area);
        }
        // Сцена открывается на том этаже, что открыт в редакторе: у корабля — палуба, а не трюм.
        if n > 1 {
            scene["initialLevel"] = serde_json::json!(export::level_id(self.level));
        }
        // Авторы всего, что в сцене: в сцену (модуль Foundry делает из них журнал) и файлом рядом.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut credited = String::new();
        #[cfg(not(target_arch = "wasm32"))]
        if !chunk {
            let mut used: std::collections::BTreeSet<String> = (0..n).flat_map(|k| self.export_level(e, k).used_assets()).collect();
            if !models3d.is_empty() {
                self.with_matched(&mut used);
            }
            let credits = self.credits_for(&used);
            if !credits.is_empty() {
                scene["flags"][export::OWN_MODULE]["credits"] = serde_json::to_value(&credits).unwrap_or_default();
                files.push((e.dir.join(format!("{base}_credits.txt")), super::props3d::credits_text(&e.name, &credits).into_bytes()));
                credited = format!("; авторы ({}) — в {base}_credits.txt", credits.len());
            }
        }
        let scene_path = e.dir.join(format!("{base}.json"));
        files.push((scene_path, serde_json::to_string_pretty(&scene).unwrap_or_default().into_bytes()));
        // Тексты осмотра — не в сцене: в файл рядом с данными Foundry. Кусок мира Boundless
        // их не пишет: в нём только часть зон, и файл карты потерял бы остальные.
        let inspected = if chunk { String::new() } else { self.inspect_texts(e, &layouts, &mut files) };
        laps.lap("scene");
        #[cfg(not(target_arch = "wasm32"))]
        if chunk {
            let skip: std::collections::HashSet<&PathBuf> = bg_paths.iter().chain(wall_paths.values()).chain(std::iter::once(&files.last().expect("сцена").0)).collect();
            // Крыша на краю куска нарисована и у соседа: файл пишет тот, в чьём куске её середина.
            let [ox, oy, x1, y1] = e.district.as_ref().map_or([0.0; 4], |d| own_area(d.area, [self.map.width, self.map.height], e.px));
            let alien: std::collections::HashSet<&str> = scene["tiles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| crate::boundless::is_roof(t))
                .filter(|t| {
                    let (x, y) = (t["x"].as_f64().unwrap_or(0.0) + ox, t["y"].as_f64().unwrap_or(0.0) + oy);
                    x < ox || x >= x1 || y < oy || y >= y1
                })
                .filter_map(|t| t["texture"]["src"].as_str()?.split('?').next())
                .collect();
            for (path, bytes) in files.iter().filter(|(p, _)| !skip.contains(p) && !alien.contains(export::foundry_src(p).as_str())) {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|x| format!("{}: {x}", d.display()))?;
                }
                std::fs::write(path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
            }
            self.big_chunk(e, &scene, &wall_layers, &open, &files)?;
            laps.lap("chunk");
            self.export_timing = Some(laps.json());
            return Ok(String::new());
        }
        // Universal VTT — для других VTT; модулю он не нужен, сцена создаётся сразу.
        #[cfg(not(target_arch = "wasm32"))]
        {
            use base64::Engine;
            // В Universal VTT тайлов нет: предметы, ушедшие в тайлы, впечатываются
            // в его картинку.
            let mut flats: Vec<image::RgbImage> = Vec::new();
            let sources = &self.textures.sources;
            for k in 0..n {
                let map = self.export_level(e, k);
                // Прозрачности в нём нет: в пустоте и дырах верхнего этажа — картинка этажа
                // ниже, как его видно в Foundry (у самого нижнего — серая пустота).
                let mut flat = match (&open[k], k.checked_sub(1).and_then(|b| flats.get(b))) {
                    (Some(rgba), Some(under)) => export::over_image(rgba, under),
                    (Some(rgba), None) => export::over_color(rgba, [38, 38, 38]),
                    (None, _) => e.done[k].clone(),
                };
                // Крыш в Universal VTT нет — нет и крышного.
                let mut items: Vec<&Prop> = map.props.iter().enumerate().filter(|&(i, p)| e.canopies && e.own_tile(k, i, p) && !p.with_walls() && !(map::ON_ROOF..map::ABOVE_ROOFS).contains(&p.layer())).map(|(_, p)| p).collect();
                items.sort_by_key(|p| p.layer());
                let p = e.px as f32;
                // Тень предмета в фоне больше не лежит — впечатывается вместе с ним.
                let shade = |prop: &Prop| map.shadows.on && prop.carries_shadow();
                let size_of = |prop: &Prop| [prop.size[0] * prop.scale, prop.size[1] * prop.scale];
                let slot_of = |prop: &Prop| {
                    let look = if prop.flip { format!("{}#fx", prop.asset) } else { prop.asset.clone() };
                    if shade(prop) { format!("{look}#тень{k}|{:.0}|{:.3}", prop.rot.rem_euclid(360.0), prop.scale) } else { look }
                };
                // Партиями: картинки партии (тень — размытием) считают потоки, потом потоки же
                // впечатывают их полосами картинки, по порядку слоёв. У города тысячи предметов
                // со своим поворотом: помнить картинку каждого — гигабайты.
                let mut i = 0;
                while i < items.len() {
                    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
                    let mut reps: Vec<&Prop> = Vec::new();
                    let mut ids = Vec::new();
                    let mut j = i;
                    while j < items.len() {
                        let s = slot_of(items[j]);
                        let id = match index.get(&s) {
                            Some(&id) => id,
                            None if reps.len() >= 96 => break,
                            None => {
                                index.insert(s, reps.len());
                                reps.push(items[j]);
                                reps.len() - 1
                            }
                        };
                        ids.push(id);
                        j += 1;
                    }
                    let pics = export::par_map(&reps, |prop: &&Prop| {
                        let raw = library::load_rgba(sources, &prop.asset)?;
                        Some(export::flat_item(prop, raw, shade(prop).then_some(&map.shadows)))
                    });
                    let batch = &items[i..j];
                    let w = flat.width();
                    let raw: &mut [u8] = &mut flat;
                    export::par_bands(raw, w as usize * 3, |y0, band| {
                        let rows = y0 as u32..y0 as u32 + (band.len() / (w as usize * 3)) as u32;
                        for (prop, &id) in batch.iter().zip(&ids) {
                            if let Some((pic, grow)) = &pics[id] {
                                let size = size_of(prop);
                                export::stamp_rows(band, w, rows.clone(), pic, [prop.pos[0] * p, prop.pos[1] * p], [size[0] * grow[0] * p, size[1] * grow[1] * p], prop.rot, prop.tint);
                            }
                        }
                    });
                    i = j;
                }
                // Стены — поверх предметов, как в редакторе.
                if let Some(layer) = wall_layers.get(&k) {
                    export::stamp_layer(&mut flat, layer, [0, 0]);
                }
                let mut jpg = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 90).encode_image(&flat).map_err(|x| x.to_string())?;
                flats.push(flat);
                let uv = export::dd2vtt(map, e.px, &base64::engine::general_purpose::STANDARD.encode(&jpg), &layouts[k]);
                files.push((e.dir.join(format!("{}.dd2vtt", stem(k))), uv.to_string().into_bytes()));
            }
            laps.lap("uvtt");
            // Для сверки кэша снимков: снятое без сжатия (WebP с потерями шумит по всей
            // картинке от малейшей разницы во входе). Только по переменной окружения.
            if std::env::var_os("KARTOGRAF_EXPORT_RAW").is_some() {
                for (k, img) in e.done.iter().enumerate() {
                    files.push((e.dir.join(format!("raw_{k}.png")), png_bytes(img)));
                }
                for (k, [black, white]) in e.walls.iter().enumerate() {
                    files.push((e.dir.join(format!("raw_{k}_walls_black.png")), png_bytes(black)));
                    files.push((e.dir.join(format!("raw_{k}_walls_white.png")), png_bytes(white)));
                }
            }
            std::fs::create_dir_all(&e.dir).map_err(|x| x.to_string())?;
            for (path, bytes) in &files {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|x| format!("{}: {x}", d.display()))?;
                }
                std::fs::write(path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::plat::to_scene(&files, e.update)?;
        }
        laps.lap("write");
        self.export_timing = Some(laps.json());
        let walls: usize = layouts.iter().flat_map(|l| l.walls.iter()).map(|l| l.len().saturating_sub(1)).sum();
        let (w, h) = (e.done[0].width(), e.done[0].height());
        let models = match modelled {
            (0, _) => String::new(),
            (all, 0) => format!(", предметов моделями 3D {all}"),
            (all, wow) => format!(", предметов моделями 3D {all} (WoW — {wow}: только для своего стола)"),
        };
        Ok(format!(
            "{} {}: {}{}картинка {w}×{h}, стен {walls}, крыш {roof_count}, проёмов {}, огней {}{models}{credited}{inspected}",
            if cfg!(target_arch = "wasm32") { "На сцену —" } else { "Выгружено в" },
            e.dir.display(),
            e.district.as_ref().map_or_else(String::new, |d| format!("район {},{}–{},{}, ", d.area[0], d.area[1], d.area[2], d.area[3])),
            if n > 1 { format!("этажей {n}, ") } else { String::new() },
            layouts.iter().map(|l| l.portals.len()).sum::<usize>(),
            layouts.iter().map(|l| l.lights.len()).sum::<usize>()
        ))
    }

    /// Случайная часть имени файла текстов осмотра карты (`Map::inspect_file`): с первого
    /// этажа, у которого она есть; пусто — ещё нет.
    pub(super) fn inspect_file_name(&self) -> String {
        let level = |k: usize| if k == self.level { &self.map } else { &self.levels[k] };
        (0..self.levels.len().max(1)).map(level).map(|m| m.inspect_file.clone()).find(|f| f.len() == 32 && f.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or_default()
    }

    /// Имя файла текстов осмотра — у первого этажа; нет — заводится (128 бит случайности).
    pub(super) fn ensure_inspect_file(&mut self) -> String {
        let name = self.inspect_file_name();
        if !name.is_empty() {
            return name;
        }
        let name = map::random_hex(16);
        if self.level == 0 || self.levels.is_empty() {
            self.map.inspect_file = name.clone();
        } else {
            self.levels[0].inspect_file = name.clone();
        }
        name
    }

    /// Тексты зон осмотра (🔥 Cinema) — файлом `kartograf-<32 hex>.json` прямо в
    /// `burn-inspect-secret/` данных Foundry (FORMAT.md модуля): в сцене и в папке карты их
    /// получил бы каждый игрок. Имя файла у карты одно (`Map::inspect_file`), в сцене его нет.
    /// Зон не осталось — файл пишется пустым, старые тексты не висят. Строка — в отчёт.
    fn inspect_texts(&mut self, e: &Export, layouts: &[export::Layout], files: &mut Vec<(PathBuf, Vec<u8>)>) -> String {
        let zones: Vec<&export::InspectOut> = layouts.iter().flat_map(|l| l.inspects.iter()).collect();
        if zones.is_empty() && self.inspect_file_name().is_empty() {
            return String::new();
        }
        let file = format!("kartograf-{}.json", self.ensure_inspect_file());
        let body = serde_json::to_string_pretty(&export::inspect_store(&zones)).unwrap_or_default().into_bytes();
        let count = if zones.is_empty() { String::new() } else { format!("; зон осмотра {}", zones.len()) };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = e;
            files.push((PathBuf::from(export::INSPECT_STORE).join(&file), body));
            count
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let root = export::data_root(&e.dir);
            let dir = root.as_ref().map_or_else(|| e.dir.join(export::INSPECT_STORE), |r| r.join(export::INSPECT_STORE));
            let keys: std::collections::HashSet<&str> = zones.iter().map(|z| z.inspect.key.as_str()).collect();
            export::purge_inspect_keys(&dir, &file, &keys);
            files.push((dir.join(&file), body));
            if zones.is_empty() {
                return count;
            }
            let warn = match &root {
                None => format!(" — тексты в {}: эту папку Foundry не видит, файл нужно положить в Data/{}/", dir.display(), export::INSPECT_STORE),
                Some(r) => match export::module_version(r, "burn-cinema") {
                    None => " — модуля 🔥 Cinema в данных Foundry нет, без него зоны не работают".to_owned(),
                    Some(v) if !export::version_at_least(&v, [1, 3, 1]) => format!(" — нужен 🔥 Cinema 1.3.1, а стоит {v}"),
                    Some(_) => " (работают, если в мире включён 🔥 Cinema)".to_owned(),
                },
            };
            format!("{count}{warn}")
        }
    }

    /// Картинка ассета для общей папки: WebP пака как есть, если его не перекрашивали и
    /// он не в воде; иначе — заново (перекраска, сухой верх), не больше 4096 точек.
    /// `mirror` — отражённая слева направо (мир Boundless: отражать тайлы он не умеет).
    /// 3D-модель карты (`.glb`) и её рамка в клетках. Пол этажа — его снимок «пол без стен»
    /// (верхний — с дырами); стены — из раскладки выгрузки, вид — самый частый у стен этажа;
    /// `id` створки — концы её стены-двери в точках сцены и этаж: по ним модуль Foundry
    /// поворачивает створку вслед за дверью.
    fn model_3d(&self, e: &Export, layouts: &[export::Layout], open: &[Option<image::RgbaImage>]) -> Result<(Vec<u8>, [[f32; 3]; 2]), String> {
        /// Больше Foundry и видеокарты игроков не потянут: длинная сторона картинки пола.
        const MAX_SIDE: u32 = 8192;
        let shrink = |w: u32, h: u32| -> Option<(u32, u32)> {
            let k = MAX_SIDE as f32 / w.max(h) as f32;
            (k < 1.0).then(|| (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1)))
        };
        let mut pics: std::collections::HashMap<String, (Vec<u8>, &'static str)> = std::collections::HashMap::new();
        let mut floors = Vec::new();
        for (k, img) in e.done.iter().enumerate() {
            let key = format!("floor_{}", k + 1);
            let (w, h) = img.dimensions();
            let alpha = open[k].is_some();
            let bytes = match &open[k] {
                Some(rgba) => {
                    let small = shrink(w, h).map(|(sw, sh)| image::imageops::resize(rgba, sw, sh, image::imageops::FilterType::Triangle));
                    (export::webp_bytes(small.as_ref().unwrap_or(rgba), 88.0), "image/webp")
                }
                None => {
                    let small = shrink(w, h).map(|(sw, sh)| image::imageops::resize(img, sw, sh, image::imageops::FilterType::Triangle));
                    let mut out = Vec::new();
                    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode_image(small.as_ref().unwrap_or(img)).map_err(|x| format!("пол этажа {}: {x}", k + 1))?;
                    (out, "image/jpeg")
                }
            };
            pics.insert(key.clone(), bytes);
            floors.push(Some(crate::scene3d::Picture { key, size: [w, h], alpha }));
        }
        let map = self.export_level(e, 0);
        let cells = [map.width as f32, map.height as f32];
        let covers: Vec<Option<crate::scene3d::Cover>> = (0..e.done.len()).map(|k| (k > 0).then(|| covers_of(open[k].as_ref(), cells))).collect();
        let mut walls = std::collections::HashMap::new();
        let (storeys, _) = self.storeys_3d(e, layouts, floors, &covers, &mut walls);
        for (key, rgba) in walls {
            pics.insert(key, (export::webp_bytes(&rgba, 90.0), "image/webp"));
        }
        let mut scene = crate::scene3d::build(cells, &storeys);
        // Створки дверей и окна — модели Blender: их картинки (цвет в цвете двери или окна, карты,
        // стекло) — по ключу.
        for pic in &scene.pictures {
            if let Some(img) = crate::doors3d::picture(&pic.key).or_else(|| crate::windows3d::picture(&pic.key)) {
                let bytes = if crate::doors3d::is_map(&pic.key) || crate::windows3d::is_map(&pic.key) { export::webp_lossless(&img) } else { export::webp_bytes(&img, 90.0) };
                pics.insert(pic.key.clone(), (bytes, "image/webp"));
            }
        }
        let images = scene.pictures.iter().map(|pic| pics.remove(&pic.key).ok_or_else(|| format!("3D: нет картинки {}", pic.key))).collect::<Result<Vec<_>, _>>()?;
        let bounds = scene.bounds().ok_or("3D: модель пустая")?;
        // Начало модели — середина её рамки: 3D Canvas ставит начало в середину тайла, а Foundry
        // считает рамку тайла от его середины (якорь 0,5) — по этой рамке 3D Canvas и ищет, обо
        // что идёт фишка. Модель от угла карты требовала тайл со сдвигом на полкарты, и в дальней
        // половине карты ступени и пол для хода пропадали.
        let mid = [(bounds[0][0] + bounds[1][0]) / 2.0, (bounds[0][2] + bounds[1][2]) / 2.0];
        for n in &mut scene.nodes {
            n.at[0] -= mid[0];
            n.at[2] -= mid[1];
        }
        Ok((crate::glb::write(&scene, &images, &e.name)?, bounds))
    }

    /// Этажи 3D-сцены по разбору выгрузки: стены, проёмы, вид стен и земля — рельеф, помосты,
    /// марши лестниц к этажу выше ([`crate::ground3d`]); пол даёт `floors`, где у этажа пол —
    /// `covers` (у первого не нужен). Картинки — в `pics` по ключу: полоса стены и её середина
    /// без кромок (`#side`) для боков, рисунок лестницы на марше. Ещё — номера предметов, ставших
    /// маршами, по этажам. Крыш здесь нет: их кладёт тот, у кого их картинки.
    pub(super) fn storeys_3d(&self, e: &Export, layouts: &[export::Layout], floors: Vec<Option<crate::scene3d::Picture>>, covers: &[Option<crate::scene3d::Cover>], pics: &mut std::collections::HashMap<String, image::RgbaImage>) -> (Vec<crate::scene3d::Storey>, Vec<Vec<usize>>) {
        let p = e.px as f32;
        let n = floors.len();
        let mut storeys = Vec::new();
        let mut flights = Vec::new();
        for (k, floor) in floors.into_iter().enumerate() {
            let map = self.export_level(e, k);
            let style = storey_style(map);
            let (strip, side, color) = match &style.paint {
                map::Paint::Texture(t) => match self.textures.rgba(t) {
                    Ok(rgba) => {
                        let alpha = rgba.pixels().any(|px| px[3] < 250);
                        let size = [rgba.width(), rgba.height()];
                        let mid = side_band(&rgba);
                        let (sw, sh) = (mid.width(), mid.height());
                        let side_key = crate::ground3d::side_key(t);
                        let side_alpha = mid.pixels().any(|px| px[3] < 250);
                        pics.entry(side_key.clone()).or_insert(mid);
                        pics.entry(t.clone()).or_insert(rgba);
                        (Some(crate::scene3d::Picture { key: t.clone(), size, alpha }), Some(crate::scene3d::Picture { key: side_key, size: [sw, sh], alpha: side_alpha }), [74, 64, 56])
                    }
                    Err(_) => (None, None, [74, 64, 56]),
                },
                map::Paint::Color(c) => (None, None, *c),
            };
            let lay = &layouts[k];
            let at = |v: [f32; 2]| [(v[0] * p).round() as i64, (v[1] * p).round() as i64];
            let openings = lay
                .portals
                .iter()
                .map(|po| {
                    let (a, b) = (at(po.seg.0), at(po.seg.1));
                    crate::scene3d::Opening { seg: po.seg, kind: po.kind, id: format!("{k}:{},{},{},{}", a[0], a[1], b[0], b[1]), art: po.leaf.clone().or_else(|| po.sill.clone()), caged: po.caged, bars: po.bars }
                })
                .collect();
            let gaps = map.portals.iter().filter(|q| q.kind == PortalKind::Opening).map(|q| (q.a, q.b)).collect();
            // Земля: рельеф, помосты, марши к этажу выше. Лестница со своей 3D-моделью — моделью.
            let picture = |key: &str| self.textures.rgba(key).ok().map(|img| crate::scene3d::Picture { key: key.to_owned(), size: [img.width(), img.height()], alpha: false });
            let upper = if k + 1 < n { covers.get(k + 1).and_then(|c| c.as_ref()) } else { None };
            let (ground, up) = crate::ground3d::ground(map, k > 0, upper, &picture, &has_model);
            // Рисунок лестницы на ступенях — на сплошной подложке: вырез по прозрачности съел бы ступени.
            for b in &ground.blocks {
                if let Some(sk) = &b.skin
                    && !pics.contains_key(&sk.picture.key)
                    && let Ok(img) = self.textures.rgba(&sk.picture.key)
                {
                    pics.insert(sk.picture.key.clone(), solid_under(img));
                }
            }
            // Бока помостов — их стенкой с 2D-карты, кручи — серединой полосы кромки обрыва.
            for b in &ground.blocks {
                if b.face.is_some() {
                    pics.entry(crate::scene3d::panel_key(b.side)).or_insert_with(|| crate::scene3d::panel_side(b.side));
                }
            }
            if let Some(cl) = &ground.cliff
                && !pics.contains_key(&cl.key)
                && let Some(r) = map.relief.as_ref()
                && let Ok(img) = self.textures.rgba(&r.face_key())
            {
                pics.insert(cl.key.clone(), side_band(&img));
            }
            flights.push(up);
            let mut walls = lay.walls.clone();
            walls.extend(facades(map, lay));
            let cover = covers.get(k).cloned().flatten().filter(|_| k > 0);
            let caps = roof_caps(map, &ground);
            storeys.push(crate::scene3d::Storey { floor, walls, low: lay.low.clone(), bars: lay.bars.clone(), openings, gaps, look: crate::scene3d::WallLook { width: style.width, strip, side, color }, ground, roofs: Vec::new(), cover, caps });
        }
        (storeys, flights)
    }

    fn asset_webp(&self, key: &str, sunk: f32, mirror: bool) -> Result<Vec<u8>, String> {
        if sunk <= 0.0 && !mirror && !key.starts_with(library::TINT) {
            let raw = self.textures.bytes(key)?;
            if raw.len() > 12 && &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
                return Ok(raw);
            }
        }
        let mut img = self.textures.rgba(key)?;
        if img.width().max(img.height()) > 4096 {
            img = image::DynamicImage::ImageRgba8(img).resize(4096, 4096, image::imageops::FilterType::Lanczos3).to_rgba8();
        }
        if sunk > 0.0 {
            img = export::dry_part(&img, sunk);
        }
        if mirror {
            image::imageops::flip_horizontal_in_place(&mut img);
        }
        Ok(export::webp_bytes(&img, 90.0))
    }

    /// Снимать окно можно: окно 3D, если его ждут, уже легло.
    fn shot_settled(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.view3d_settled();
        #[cfg(target_arch = "wasm32")]
        true
    }

    /// `--shot файл.png`: снять окно, когда оно устоялось, и выйти.
    pub(super) fn screenshots(&mut self, ctx: &egui::Context) {
        // Снимок пипетки — ей, остальные — выгрузке, самопроверке, `--shot`.
        let (picks, images): (Vec<_>, Vec<_>) = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot { image, user_data, .. } => Some((user_data.data.as_ref().is_some_and(|d| d.downcast_ref::<pick::PickShot>().is_some()), image.clone())),
                    _ => None,
                })
                .partition(|(pick, _)| *pick)
        });
        let images: Vec<_> = images.into_iter().map(|(_, image)| image).collect();
        if let Some((_, image)) = picks.first() {
            self.pick_shot_taken(ctx, image);
        }
        if self.export.as_ref().is_some_and(|e| e.asked) {
            if let Some(image) = images.first() {
                self.export_tile(ctx, image);
            }
            ctx.request_repaint();
            return;
        }
        if let Some(test) = &mut self.test {
            for image in &images {
                test.screenshot(image);
            }
            return;
        }
        let Some(path) = &self.shot else { return };
        if let Some(image) = images.first() {
            if let Err(e) = save_png(path, image) {
                eprintln!("снимок не сохранён: {e}");
            }
            self.recovery.close();
            std::process::exit(0);
        } else if !self.shot_asked && self.frame >= 10 && !self.library.loading() && self.textures.idle() && self.export.is_none() && self.shot_settled() {
            self.shot_asked = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint();
    }
}

/// Работа в своём потоке (у программы) или сразу (в браузере потоков нет).
enum Pending<T> {
    Ready(T),
    Thread(std::thread::JoinHandle<T>),
}

impl<T: Send + 'static> Pending<T> {
    fn spawn(f: impl FnOnce() -> T + Send + 'static) -> Self {
        if cfg!(target_arch = "wasm32") { Self::Ready(f()) } else { Self::Thread(std::thread::spawn(f)) }
    }

    fn join(self) -> Result<T, String> {
        match self {
            Self::Ready(v) => Ok(v),
            Self::Thread(h) => h.join().map_err(|_| "поток выгрузки упал".to_owned()),
        }
    }
}

/// Плоские вещи этажа ([`Prop::flat_thing`]), которые остаются рисунком пола, — номера предметов.
/// Тайл поверх картинки пола накрыл бы то, что в ней нарисовано выше вещи: мост над кувшинкой,
/// часть земли над лужей. А в 3D лист лежит ровно, на одной высоте: на склоне и на краю помоста он
/// ушёл бы в землю или повис. `view3d` — снимок окна 3D: там плоское в полу всё, с прозрачностью.
/// Лежащее под оставшейся вещью остаётся тоже: иначе его тайл накрыл бы её.
pub(super) fn floor_bound(map: &Map, view3d: bool, three_d: bool) -> std::collections::HashSet<usize> {
    let mut flats: Vec<usize> = (0..map.props.len()).filter(|&i| map.props[i].flat_thing()).collect();
    if flats.is_empty() || view3d {
        return flats.into_iter().collect();
    }
    let ground = three_d.then(|| crate::ground3d::ground(map, false, None, &|_| None, &|_| true).0).filter(|g| g.relief.is_some() || !g.blocks.is_empty());
    let order = |i: usize| (map.props[i].layer(), i);
    // Рамка по осям — первой: на огромной карте таких пар миллионы.
    let shape = |i: usize| {
        let quad = map.props[i].corners();
        (order(i), crate::grid::bounds(&quad), quad)
    };
    let mut drawn: Vec<_> = (0..map.props.len()).filter(|&i| map.props[i].in_ground() || map::name_traits(&map.props[i].asset).bridge).map(shape).collect();
    flats.sort_by_key(|&i| std::cmp::Reverse(order(i)));
    let mut out = std::collections::HashSet::new();
    for i in flats {
        let (at, frame, quad) = shape(i);
        if drawn.iter().any(|(o, near, q)| *o > at && crate::grid::touch(near, &frame) && quads_overlap(&quad, q)) || ground.as_ref().is_some_and(|g| !lies_flat(g, &quad)) {
            out.insert(i);
            drawn.push((at, frame, quad));
        }
    }
    out
}

/// Земля под всей вещью ровная и на нулевой высоте: точки сеткой через полклетки.
fn lies_flat(g: &crate::scene3d::Ground, quad: &[[f32; 2]; 4]) -> bool {
    let [a, b, _, d] = *quad;
    let steps = |to: [f32; 2]| (((to[0] - a[0]).hypot(to[1] - a[1]) * 2.0).ceil() as usize).clamp(2, 24);
    let (nu, nv) = (steps(b), steps(d));
    (0..=nu).all(|u| {
        (0..=nv).all(|v| {
            let (u, v) = (u as f32 / nu as f32, v as f32 / nv as f32);
            g.at([a[0] + (b[0] - a[0]) * u + (d[0] - a[0]) * v, a[1] + (b[1] - a[1]) * u + (d[1] - a[1]) * v]).abs() < 1e-3
        })
    })
}

/// Рамки двух картинок заходят друг на друга (касание краем — нет).
fn quads_overlap(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
    const TOUCH: f32 = 0.02;
    [a, b].iter().all(|q| {
        [(0, 1), (1, 2)].iter().all(|&(i, j)| {
            let (dx, dy) = (q[j][0] - q[i][0], q[j][1] - q[i][1]);
            let len = dx.hypot(dy).max(1e-6);
            let span = |r: &[[f32; 2]; 4]| r.iter().map(|p| (p[0] * dx + p[1] * dy) / len).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            a0 + TOUCH < b1 && b0 + TOUCH < a1
        })
    })
}

/// Проходы с маршей этажа ниже (`below`) на этаж выше: в его стенах края дыры над верхним концом
/// каждой лестницы — проём во всю её ширину ([`crate::ground3d::flight_exit`]). Иначе фишка,
/// поднявшись по маршу (в 3D) или областью «Сменить уровень» (в 2D), стоит в запертой дыре.
pub(super) fn open_flight_exits(below: &Map, up: &crate::scene3d::Cover, lay: &mut export::Layout) {
    let walls: Vec<map::Segment> = lay.walls.iter().chain(&lay.bars).flat_map(|l| l.windows(2).map(|w| (w[0], w[1]))).collect();
    let gaps: Vec<map::Segment> = map::passages(&below.props, &|p| crate::ground3d::flight_by_name(&p.asset)).iter().filter_map(|(p, parts)| crate::ground3d::flight_exit(p, parts.len() > 1, up, &walls)).collect();
    export::open_walls(lay, &gaps);
}

/// Бок стены или кручи — середина полосы: без кромок и бордюра вида сверху.
pub(super) fn side_band(strip: &image::RgbaImage) -> image::RgbaImage {
    image::imageops::crop_imm(strip, 0, strip.height() / 4, strip.width(), (strip.height() / 2).max(1)).to_image()
}

/// Вид стен этажа в 3D — самый частый у краёв комнат, иначе у нарисованных, иначе вид карты.
pub(super) fn storey_style(map: &Map) -> &map::WallStyle {
    let mut votes: std::collections::HashMap<u8, usize> = std::collections::HashMap::new();
    for v in map.edge_looks.values() {
        *votes.entry(*v).or_default() += 1;
    }
    votes.into_iter().max_by_key(|&(i, c)| (c, std::cmp::Reverse(i))).and_then(|(i, _)| map.wall_looks.get(i as usize)).or_else(|| map.walls.iter().find_map(|w| w.style.as_ref())).unwrap_or(&map.wall_style)
}

/// Контур крыши по контуру сверху — наружное кольцо её первого куска (весь дом).
pub(super) fn outline_poly(r: &map::OutlineRoof) -> Vec<[f32; 2]> {
    r.pieces.first().and_then(|k| k.rings.first()).cloned().unwrap_or_default()
}

/// Крыши этажа над его стенами: контур и высота свеса — та же, что у 3D-крыш.
pub(super) fn roof_caps(map: &Map, ground: &crate::scene3d::Ground) -> Vec<crate::scene3d::Cap> {
    let rect = map.roofs.iter().map(|r| r.outline());
    let outline = map.outline_roofs.iter().map(outline_poly);
    rect.chain(outline).filter(|p| p.len() >= 3).map(|poly| crate::scene3d::Cap { eave: crate::scene3d::eave_over(ground, &poly), poly }).collect()
}

/// У предмета своя 3D-модель (`.glb` рядом с картинкой на полке).
pub(super) fn has_model(p: &Prop) -> bool {
    std::path::Path::new(&p.asset).with_extension("glb").is_file()
}

/// Картинка на сплошной подложке её же среднего цвета (по непрозрачному).
fn solid_under(mut img: image::RgbaImage) -> image::RgbaImage {
    let (mut sum, mut n) = ([0.0f64; 3], 0.0f64);
    for p in img.pixels().filter(|p| p[3] > 200) {
        for c in 0..3 {
            sum[c] += p[c] as f64;
        }
        n += 1.0;
    }
    let base = if n > 0.0 { sum.map(|v| v / n) } else { [110.0, 100.0, 90.0] };
    for p in img.pixels_mut() {
        let a = p[3] as f64 / 255.0;
        for c in 0..3 {
            p[c] = (p[c] as f64 * a + base[c] * (1.0 - a)).round() as u8;
        }
        p[3] = 255;
    }
    img
}

/// Картинка крыши для её 3D-скатов (с прозрачностью: вне крыши — пусто).
fn roof_picture(pic: &RoofPic) -> crate::scene3d::Picture {
    crate::scene3d::Picture { key: "roof".into(), size: pic.size, alpha: true }
}

/// Крыша в 3D — своя модель у её тайла: скаты с её картинкой (`bytes`, WebP), файл `path`. Низ
/// модели — над полом этажа ([`export::RoofTile::model_base`]): тайл крыши в 2D висит выше.
fn roof_model(tile: &mut export::RoofTile, roof: &crate::scene3d::Roof3, bytes: &[u8], path: PathBuf, files: &mut Vec<(PathBuf, Vec<u8>)>) -> Result<(), String> {
    let Some((scene, [lo, hi])) = crate::scene3d::roof_scene(roof) else { return Ok(()) };
    let glb = crate::glb::write(&scene, &[(bytes.to_vec(), "image/webp")], "roof")?;
    tile.model = Some((export::foundry_src(&path), hi[1] - lo[1]));
    tile.model_base = Some(lo[1]);
    files.push((path, glb));
    Ok(())
}

/// Тайлу предмета — его модель: `.glb` в общей папке ассетов (одна на вид предмета, `srcs`) и
/// высота в клетках при рамке `size`.
#[cfg(not(target_arch = "wasm32"))]
fn set_model(
    tile: &mut export::RoofTile,
    key: &str,
    size: [f32; 2],
    (model, file): &(std::sync::Arc<crate::model3d::Model3d>, PathBuf),
    dir: &Path,
    srcs: &mut std::collections::HashMap<String, String>,
    files: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let src = match srcs.get(key) {
        Some(s) => s.clone(),
        None => {
            let bytes = std::fs::read(file).map_err(|x| format!("{}: {x}", file.display()))?;
            let tag = export::content_tag(&bytes);
            let path = export::shared_dir(dir).join(format!("{}_{}.glb", export::asset_stem(key), &tag[..tag.len().min(8)]));
            let s = export::asset_src(&path);
            files.push((path, bytes));
            srcs.insert(key.to_owned(), s.clone());
            s
        }
    };
    let tall = model.bounds().map_or(0.1, |[lo, hi]| (hi[1] - lo[1]).max(0.01)) * super::props3d::fit(model, size)[1];
    tile.model = Some((src, tall));
    Ok(())
}

/// Где у этажа пол для 3D: по прозрачности его картинки с дырами, без дыр — везде.
pub(super) fn covers_of(holes: Option<&image::RgbaImage>, cells: [f32; 2]) -> crate::scene3d::Cover {
    const PER: f32 = 4.0;
    match holes {
        Some(img) => crate::scene3d::Cover::from_alpha(img, cells, PER),
        None => crate::scene3d::Cover::full(cells, PER),
    }
}

/// Стены домов из OSM: такой дом на карте — одна крыша по контуру, и в 3D она висела бы в
/// воздухе. Контур — стеной до верха этажа, если стены этажа идут вдоль него меньше чем на
/// половине длины. Крыши, поставленные руками (прямоугольные и со своим свесом), не трогаются:
/// без стен под ними — навес.
fn facades(map: &Map, lay: &export::Layout) -> Vec<Vec<[f32; 2]>> {
    const NEAR: f32 = 0.4;
    const STEP: f32 = 0.5;
    let segs: Vec<([f32; 2], [f32; 2])> = lay.walls.iter().chain(&lay.low).flat_map(|l| l.windows(2).map(|w| (w[0], w[1]))).chain(lay.portals.iter().map(|p| p.seg)).collect();
    let near = |q: [f32; 2]| segs.iter().any(|&(a, b)| map::segment_distance(q, a, b) < NEAR);
    let rings: Vec<Vec<[f32; 2]>> = map.outline_roofs.iter().filter_map(|r| r.pieces.first().filter(|p| p.overhang.is_none())?.rings.first().cloned()).collect();
    let mut out = Vec::new();
    for ring in rings.into_iter().filter(|r| r.len() >= 3) {
        let (mut all, mut seen) = (0usize, 0usize);
        for e in 0..ring.len() {
            let (a, b) = (ring[e], ring[(e + 1) % ring.len()]);
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / STEP).ceil().max(1.0) as usize;
            for t in 0..n {
                let f = (t as f32 + 0.5) / n as f32;
                all += 1;
                seen += near([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]) as usize;
            }
        }
        if seen * 2 < all {
            let mut closed = ring.clone();
            closed.push(ring[0]);
            out.push(closed);
        }
    }
    out
}

/// PNG без потерь (сверка кэша снимков).
#[cfg(not(target_arch = "wasm32"))]
fn png_bytes(img: &image::RgbImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

/// Сжатая картинка по отпечатку её точек: та же картинка (правка не задела этот слой —
/// мебель и деревья в Foundry тайлы, фон и стены от них не меняются) — те же байты с
/// диска. Сжатие слоя стен большой карты — десятки секунд.
fn encode_cached(cache: Option<shotcache::Store>, kind: &str, size: [u32; 2], raw: &[u8], encode: impl FnOnce() -> Result<(Vec<u8>, &'static str), String>) -> Result<(Vec<u8>, &'static str), String> {
    let key = cache.as_ref().map(|_| shotcache::content_key(kind, size, raw));
    if let (Some(c), Some(k)) = (&cache, key)
        && let Some(blob) = c.load_blob(k)
        && let Some((&code, bytes)) = blob.split_first()
    {
        return Ok((bytes.to_vec(), match code {
            0 => "webp",
            1 => "jpg",
            _ => "png",
        }));
    }
    let (bytes, ext) = encode()?;
    if let (Some(c), Some(k)) = (&cache, key) {
        let mut blob = Vec::with_capacity(bytes.len() + 1);
        blob.push(match ext {
            "webp" => 0,
            "jpg" => 1,
            _ => 2,
        });
        blob.extend_from_slice(&bytes);
        c.save_blob(k, &blob);
    }
    Ok((bytes, ext))
}

/// Фон этажа без пустоты: WebP, а не вышел (велик или libwebp не справился) — JPEG.
fn background_bytes(img: &image::RgbImage) -> Result<(Vec<u8>, &'static str), String> {
    use image::buffer::ConvertBuffer;
    if img.width().max(img.height()) <= export::WEBP_MAX_SIDE
        && let Some(webp) = export::try_webp(&img.convert(), 88.0)
    {
        return Ok((webp, "webp"));
    }
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 90).encode_image(img).map_err(|x| x.to_string())?;
    Ok((jpg, "jpg"))
}

/// Время частей выгрузки: каждая отметка прибавляет к своей части время с прошлой.
struct Laps {
    at: crate::plat::Instant,
    parts: Vec<(&'static str, f32)>,
}

impl Laps {
    fn new() -> Self {
        Self { at: crate::plat::Instant::now(), parts: Vec::new() }
    }

    fn lap(&mut self, part: &'static str) {
        let s = self.at.elapsed().as_secs_f32();
        self.at = crate::plat::Instant::now();
        match self.parts.iter_mut().find(|p| p.0 == part) {
            Some(p) => p.1 += s,
            None => self.parts.push((part, s)),
        }
    }

    fn json(&self) -> serde_json::Value {
        serde_json::Value::Object(self.parts.iter().map(|(k, s)| (k.to_string(), serde_json::json!((s * 100.0).round() / 100.0))).collect())
    }
}

/// Дымоходы среди крышного (ключ, середина в клетках, поворот, размер): середина
/// и большая сторона в точках сцены — «Wild Canvas» пускает над ними дым.
fn smoke_spots(mine: &[(String, [f32; 2], f32, [f32; 2])], px: f32) -> Vec<[f32; 3]> {
    mine.iter().filter(|m| map::smokes_by_name(&m.0)).map(|m| [m.1[0] * px, m.1[1] * px, m.3[0].max(m.3[1]) * px]).collect()
}

/// Общая папка ассетов выгрузки: картинка кладётся по имени ассета; имя уже занято другой
/// картинкой (другой пак, обновлённый ассет) — к нему метка содержимого. Та же картинка,
/// что уже лежит на диске, не пишется заново.
struct Shelf {
    dir: PathBuf,
    /// Путь в сцене → метка содержимого (для `?v=`).
    tags: std::collections::HashMap<String, String>,
    /// Имя#метка → путь в сцене: в одной выгрузке картинка кладётся раз.
    placed: std::collections::HashMap<String, String>,
    /// Имя → метка картинки, что легла под ним в этой выгрузке.
    used: std::collections::HashMap<String, String>,
}

impl Shelf {
    fn new(dir: PathBuf) -> Self {
        Self { dir, tags: Default::default(), placed: Default::default(), used: Default::default() }
    }

    fn put(&mut self, name: &str, bytes: Vec<u8>, files: &mut Vec<(PathBuf, Vec<u8>)>) -> String {
        let tag = export::content_tag(&bytes);
        let key = format!("{name}#{tag}");
        if let Some(src) = self.placed.get(&key) {
            return src.clone();
        }
        // Что лежит на диске под этим путём: та же картинка, другая или ничего.
        let disk = |p: &std::path::Path| -> Option<bool> {
            if cfg!(target_arch = "wasm32") {
                return None;
            }
            std::fs::read(p).ok().map(|old| old == bytes)
        };
        let plain = self.dir.join(format!("{name}.webp"));
        let clash = self.used.get(name).is_some_and(|t| *t != tag) || disk(&plain) == Some(false);
        let path = if clash { self.dir.join(format!("{name}_{tag}.webp")) } else { plain };
        if !clash {
            self.used.insert(name.to_owned(), tag.clone());
        }
        let src = export::asset_src(&path);
        if disk(&path) != Some(true) {
            files.push((path, bytes));
        }
        self.tags.insert(src.clone(), tag);
        self.placed.insert(key, src.clone());
        src
    }
}

/// Картинка крыши для Foundry: WebP, левый верхний угол в клетках, точек на клетку, размер.
/// Размер 0 — у крыши картинки нет (контур целиком за краем карты).
pub(super) struct RoofPic {
    pub(super) bytes: Vec<u8>,
    pub(super) origin: [f32; 2],
    pub(super) ppc: f32,
    pub(super) size: [u32; 2],
}

impl RoofPic {
    /// Рамка картинки на карте: левый верхний угол, ширина, высота — клетки.
    pub(super) fn frame(&self) -> [f32; 4] {
        [self.origin[0], self.origin[1], self.size[0] as f32 / self.ppc, self.size[1] as f32 / self.ppc]
    }

    fn to_blob(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bytes.len() + 20);
        for v in [self.origin[0], self.origin[1], self.ppc] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.size[0].to_le_bytes());
        out.extend_from_slice(&self.size[1].to_le_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }

    fn from_blob(b: &[u8]) -> Option<Self> {
        let f = |i: usize| b.get(i..i + 4).and_then(|s| s.try_into().ok());
        Some(Self {
            origin: [f32::from_le_bytes(f(0)?), f32::from_le_bytes(f(4)?)],
            ppc: f32::from_le_bytes(f(8)?),
            size: [u32::from_le_bytes(f(12)?), u32::from_le_bytes(f(16)?)],
            bytes: b.get(20..)?.to_vec(),
        })
    }
}

/// Что рисует работа над крышами: группу врезанных друг в друга, одну прямоугольную или
/// одну по контуру.
enum RoofJob {
    Group(usize),
    Rect(usize),
    Outline(usize),
}

/// Что крыша несёт на себе (слой «На крыше»): ключ, середина, поворот, размер.
type OnRoof = Vec<(String, [f32; 2], f32, [f32; 2])>;

fn on_roof(map: &Map, contains: impl Fn([f32; 2]) -> bool) -> OnRoof {
    map.props.iter().filter(|p| (map::ON_ROOF..map::ABOVE_ROOFS).contains(&p.layer()) && contains(p.pos)).map(|p| (p.asset.clone(), p.pos, p.rot, [p.size[0] * p.scale, p.size[1] * p.scale])).collect()
}

impl App {
    /// Картинки крыш этажа по номеру крыши (прямоугольные, затем по контуру со сдвигом на
    /// число прямоугольных). Крыши, что врезаются друг в друга, рисуются одной группой;
    /// картинка у каждой своя — только то, что у неё видно поверх соседей. Рисуют и
    /// сжимают потоки; работа с тем же отпечатком (крыша, её соседи по тени, вклеенное,
    /// покрытия, свет) берётся из кэша на диске. `area` — только крыши, что задевают эти клетки.
    pub(super) fn roof_pictures(&self, map: &Map, px: u32, store: Option<&shotcache::Store>, area: Option<[f32; 4]>) -> Result<std::collections::HashMap<usize, RoofPic>, String> {
        use std::collections::{HashMap, HashSet};
        use std::hash::Hash;
        let light = map.shadows.light();
        let snow = map.weather == "snow";
        let clip = ([0.0, 0.0], [map.width as f32, map.height as f32]);
        let p = px as f32;
        let mut seen = HashMap::new();
        let climbs = super::draw_ground::climb_rects(&map.props, &self.textures.sources, &mut seen);
        let groups = roofs::raster_groups(&map.roofs, &map.outline_roofs);
        let grouped: HashSet<usize> = groups.iter().flatten().copied().collect();
        let rects = map.roofs.len();
        let touches = roofs::near_area(&map.roofs, &map.outline_roofs, &groups, area);
        let mut need: HashSet<usize> = (0..rects + map.outline_roofs.len()).filter(|&id| touches(id)).collect();
        for g in &groups {
            if g.iter().any(|id| need.contains(id)) {
                need.extend(g);
            }
        }
        let mine_rect: Vec<OnRoof> = map.roofs.iter().enumerate().map(|(i, r)| if need.contains(&i) { on_roof(map, |q| r.contains(q)) } else { Vec::new() }).collect();
        let mine_outline: Vec<OnRoof> = map.outline_roofs.iter().enumerate().map(|(i, r)| if need.contains(&(rects + i)) { on_roof(map, |q| r.contains(q)) } else { Vec::new() }).collect();

        // Покрытия и всё, что вклеивается, — заранее, по разу: дальше крыши рисуют потоки.
        let mut covers: HashMap<String, (image::RgbaImage, [f32; 2])> = HashMap::new();
        let mut solids: HashMap<String, image::RgbaImage> = HashMap::new();
        let solid = |key: &str, solids: &mut HashMap<String, image::RgbaImage>| -> Result<(), String> {
            if !solids.contains_key(key) {
                let bytes = self.textures.bytes(key)?;
                solids.insert(key.to_owned(), roofs::solid_cover(library::decode_tinted(key, &bytes)?));
            }
            Ok(())
        };
        let item = |key: &str, covers: &mut HashMap<String, (image::RgbaImage, [f32; 2])>| -> Result<(), String> {
            if !covers.contains_key(key) {
                let bytes = self.textures.bytes(key)?;
                covers.insert(key.to_owned(), (library::decode_tinted(key, &bytes)?, [roofs::PARAPET_TILE, roofs::PARAPET]));
            }
            Ok(())
        };
        for &id in groups.iter().flatten().filter(|id| need.contains(id)) {
            solid(if id < rects { &map.roofs[id].paint } else { &map.outline_roofs[id - rects].pieces[0].paint }, &mut solids)?;
        }
        for (ri, r) in map.roofs.iter().enumerate().filter(|(i, _)| need.contains(i)) {
            if !covers.contains_key(&r.paint) {
                let bytes = self.textures.bytes(&r.paint)?;
                let img = image::load_from_memory(&bytes).map_err(|x| format!("{}: {x}", library::label(&r.paint)))?.to_rgba8();
                let tile = roofs::tile_cells([img.width(), img.height()]);
                covers.insert(r.paint.clone(), (img, tile));
            }
            for pk in r.parapet().into_iter().map(str::to_owned).chain(r.fixtures().iter().map(|f| f.0.to_owned())).chain(mine_rect[ri].iter().map(|m| m.0.clone())) {
                item(&pk, &mut covers)?;
            }
        }
        for (idx, r) in map.outline_roofs.iter().enumerate().filter(|(i, _)| need.contains(&(rects + i))) {
            for piece in &r.pieces {
                solid(&piece.paint, &mut solids)?;
            }
            for m in &mine_outline[idx] {
                item(&m.0, &mut covers)?;
            }
        }
        let casters = roofs::Casters::new(&map.outline_roofs, &map.props);

        // Крыша — в родном разрешении покрытия (256 на клетку), не в мелком масштабе
        // сцены: Foundry растянет тайл сам. Огромная — не больше 8192 точек. Дома из OSM —
        // в масштабе сцены (их сотни); заданная руками крыша по контуру — как прямоугольная.
        let fine = |span: f32| p.max(library::PX_PER_CELL.min(8192.0 / span.max(1.0)));
        let rect_ppc = |r: &map::Roof| fine((r.b[0] - r.a[0]).max(r.b[1] - r.a[1]) + 2.0 * r.overhang + 1.5);
        let outline_ppc = |r: &map::OutlineRoof| {
            let (lo, hi) = r.bounds();
            if r.pieces.iter().any(|k| k.overhang.is_some()) { fine((hi[0] - lo[0]).max(hi[1] - lo[1]) + 1.5) } else { p }
        };
        let group_ppc: Vec<f32> = groups
            .iter()
            .map(|group| {
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for &id in group {
                    let (a, b) = if id < rects { (map.roofs[id].outline()[0], map.roofs[id].outline()[2]) } else { map.outline_roofs[id - rects].bounds() };
                    (lo, hi) = ([lo[0].min(a[0]), lo[1].min(a[1])], [hi[0].max(b[0]), hi[1].max(b[1])]);
                }
                fine((hi[0] - lo[0]).max(hi[1] - lo[1]) + 1.5)
            })
            .collect();
        let items_of = |id: usize| -> Vec<roofs::Fixture> {
            if id < rects {
                let mut items: Vec<roofs::Fixture> = map.roofs[id].fixtures().iter().map(|f| (&covers[f.0].0, f.1, f.2, [1.0, 1.0])).collect();
                items.extend(mine_rect[id].iter().map(|m| (&covers[&m.0].0, m.1, m.2, m.3)));
                items
            } else {
                mine_outline[id - rects].iter().map(|m| (&covers[&m.0].0, m.1, m.2, m.3)).collect()
            }
        };

        // Отпечатки работ: всё, от чего зависит картинка.
        let sources = &self.textures.sources;
        let fp = |job: &RoofJob| -> u128 {
            let mut h = shotcache::Twin::new();
            (shotcache::program_stamp(), px, light.map(f32::to_bits), snow, map.width, map.height).hash(&mut h);
            let mut keys: Vec<String> = Vec::new();
            let mut member = |id: usize, h: &mut shotcache::Twin| {
                if id < rects {
                    let r = &map.roofs[id];
                    serde_json::to_vec(r).unwrap_or_default().hash(h);
                    keys.push(r.paint.clone());
                    keys.extend(r.parapet().map(str::to_owned));
                    keys.extend(r.fixtures().iter().map(|f| f.0.to_owned()));
                    for m in &mine_rect[id] {
                        (&m.0, m.1.map(f32::to_bits), m.2.to_bits(), m.3.map(f32::to_bits)).hash(h);
                        keys.push(m.0.clone());
                    }
                } else {
                    let r = &map.outline_roofs[id - rects];
                    serde_json::to_vec(r).unwrap_or_default().hash(h);
                    keys.extend(r.pieces.iter().map(|k| k.paint.clone()));
                    for m in &mine_outline[id - rects] {
                        (&m.0, m.1.map(f32::to_bits), m.2.to_bits(), m.3.map(f32::to_bits)).hash(h);
                        keys.push(m.0.clone());
                    }
                }
            };
            match *job {
                RoofJob::Group(g) => {
                    (1u8, group_ppc[g].to_bits()).hash(&mut h);
                    for &id in &groups[g] {
                        member(id, &mut h);
                    }
                }
                RoofJob::Rect(ri) => {
                    (2u8, rect_ppc(&map.roofs[ri]).to_bits()).hash(&mut h);
                    member(ri, &mut h);
                    for c in &climbs {
                        c.map(f32::to_bits).hash(&mut h);
                    }
                }
                RoofJob::Outline(idx) => {
                    let r = &map.outline_roofs[idx];
                    (3u8, outline_ppc(r).to_bits()).hash(&mut h);
                    member(rects + idx, &mut h);
                    let near = casters.near(idx, r.bounds());
                    for (rings, z) in &near.houses {
                        z.to_bits().hash(&mut h);
                        for q in rings.iter().flatten() {
                            q.map(f32::to_bits).hash(&mut h);
                        }
                    }
                    for c in &near.crowns {
                        (c.pos.map(f32::to_bits), c.d.to_bits(), c.bare).hash(&mut h);
                    }
                }
            }
            shotcache::assets_stamp(keys.iter().map(String::as_str), sources).hash(&mut h);
            h.finish128()
        };
        // У работы — крыши, что она отдаёт: место в группе и номер. Из группы куску нужны не все.
        let mut jobs: Vec<(RoofJob, Vec<(usize, usize)>)> = (0..groups.len()).map(|g| (RoofJob::Group(g), groups[g].iter().copied().enumerate().collect())).collect();
        jobs.extend((0..rects).filter(|i| !grouped.contains(i)).map(|i| (RoofJob::Rect(i), vec![(0, i)])));
        jobs.extend((0..map.outline_roofs.len()).filter(|i| !grouped.contains(&(rects + i))).map(|i| (RoofJob::Outline(i), vec![(0, rects + i)])));
        jobs.iter_mut().for_each(|(_, ids)| ids.retain(|&(_, id)| touches(id)));
        jobs.retain(|(_, ids)| !ids.is_empty());

        let mut out: HashMap<usize, RoofPic> = HashMap::new();
        let mut todo: Vec<(RoofJob, Vec<(usize, usize)>, u128)> = Vec::new();
        let slot = |f: u128, j: usize| -> u128 { f ^ (j as u128 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835) };
        for (job, ids) in jobs {
            let f = fp(&job);
            let cached: Option<Vec<RoofPic>> = store.and_then(|s| ids.iter().map(|&(j, _)| s.load_blob(slot(f, j)).and_then(|b| RoofPic::from_blob(&b))).collect());
            match cached {
                Some(pics) => out.extend(ids.into_iter().map(|(_, id)| id).zip(pics)),
                None => todo.push((job, ids, f)),
            }
        }

        let encode = |img: &image::RgbaImage, origin: [f32; 2], ppc: f32| RoofPic { bytes: export::webp_bytes(img, 88.0), origin, ppc, size: [img.width(), img.height()] };
        let none = || RoofPic { bytes: Vec::new(), origin: [0.0, 0.0], ppc: 1.0, size: [0, 0] };
        let run = |job: &RoofJob| -> Vec<RoofPic> {
            match *job {
                RoofJob::Group(g) => {
                    let ppc = group_ppc[g];
                    let imgs = roofs::render_joined_of(&map.roofs, &map.outline_roofs, &groups[g], &|k| touches(groups[g][k]), &|k: &str| solids.get(k), ppc, light, clip, snow);
                    imgs.into_iter()
                        .map(|(k, mut img, origin)| {
                            let id = groups[g][k];
                            if id >= rects && img.width() <= 1 {
                                return none();
                            }
                            roofs::paste_fixtures(&mut img, origin, ppc, &items_of(id));
                            encode(&img, origin, ppc)
                        })
                        .collect()
                }
                RoofJob::Rect(ri) => {
                    let r = &map.roofs[ri];
                    let (tex, tile) = &covers[&r.paint];
                    let parapet = r.parapet().map(|k| &covers[k].0);
                    let ppc = rect_ppc(r);
                    let (img, origin) = roofs::render(r, tex, *tile, ppc, light, parapet, &climbs, &items_of(ri), snow);
                    vec![encode(&img, origin, ppc)]
                }
                RoofJob::Outline(idx) => {
                    let r = &map.outline_roofs[idx];
                    let ppc = outline_ppc(r);
                    let near = casters.near(idx, r.bounds());
                    let (mut img, origin) = roofs::render_outline(r, &|k: &str| solids.get(k), ppc, light, clip, &near);
                    if img.width() <= 1 {
                        return vec![none()];
                    }
                    roofs::paste_fixtures(&mut img, origin, ppc, &items_of(rects + idx));
                    vec![encode(&img, origin, ppc)]
                }
            }
        };
        // Потоки берут работы по одной: группа врезки бывает в разы дольше одиночной крыши.
        let done = std::sync::Mutex::new(Vec::new());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 6).min(todo.len().max(1));
        if cfg!(target_arch = "wasm32") || threads <= 1 {
            for (job, ids, f) in &todo {
                done.lock().map_err(|_| "поток крыш упал".to_owned())?.push((ids.clone(), *f, run(job)));
            }
        } else {
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| {
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some((job, ids, f)) = todo.get(i) else { break };
                            let pics = run(job);
                            if let Ok(mut d) = done.lock() {
                                d.push((ids.clone(), *f, pics));
                            }
                        }
                    });
                }
            });
        }
        for (ids, f, pics) in done.into_inner().map_err(|_| "поток крыш упал".to_owned())? {
            for ((j, id), pic) in ids.into_iter().zip(pics) {
                if let Some(s) = store {
                    s.save_blob(slot(f, j), &pic.to_blob());
                }
                out.insert(id, pic);
            }
        }
        out.retain(|_, pic| pic.size[0] > 0);
        Ok(out)
    }
}

/// Мир для Boundless кусками: каждый кусок — район выгрузки ([`App::start_district`]);
/// его плитки сразу ложатся в пирамиду, стены, свет и тайлы — в общий манифест. Всей
/// карты в памяти нет: у 1000×1000 при 100 точках на клетку она была бы 30 ГБ.
pub(super) struct BigJob {
    dir: PathBuf,
    name: String,
    px: u32,
    fresh: bool,
    world: crate::boundless::World,
    queue: std::collections::VecDeque<[u32; 4]>,
    total: usize,
    done: std::collections::HashSet<(u32, u32)>,
    /// По этажам: что в манифест и маска крыш.
    gather: Vec<crate::boundless::Gather>,
    mask: Vec<crate::boundless::RoofMask>,
    /// По этажам: где пол сплошной, и есть ли в нём пустота.
    floors: Vec<(export::Solid, bool)>,
    /// Области и флаги Wild Canvas всей карты (вода по кускам резалась бы по швам).
    live: serde_json::Value,
    meta: serde_json::Value,
    began: crate::plat::Instant,
}

impl App {
    /// Начать мир для Boundless: куски — районы по `chunk_cells` клеток.
    pub fn start_boundless(&mut self, dir: PathBuf, name: String, px: u32, fresh: bool) -> Result<(), String> {
        if cfg!(target_arch = "wasm32") {
            return Err("мир для Boundless пишет только программа".into());
        }
        let (w, h) = (self.map.width, self.map.height);
        let world = crate::boundless::World::new(w * px, h * px, px);
        let cc = world.chunk_cells();
        let n = 1u32 << world.chunk_z;
        let mut queue = std::collections::VecDeque::new();
        for cy in 0..n {
            for cx in 0..n {
                let (x0, y0) = (cx * cc, cy * cc);
                if x0 < w && y0 < h {
                    queue.push_back([x0, y0, (x0 + cc).min(w), (y0 + cc).min(h)]);
                }
            }
        }
        let total = queue.len();
        // Плитки стен пишутся только непрозрачные: прежние от прошлой выгрузки остались бы.
        #[cfg(not(target_arch = "wasm32"))]
        for k in 0..self.levels.len().max(1) {
            let fg = dir.join(wall_pyramid_name(&export::ascii_name(&name), k));
            if fg.is_dir() {
                std::fs::remove_dir_all(&fg).map_err(|x| format!("{}: {x}", fg.display()))?;
            }
        }
        let levels = self.levels.len().max(1);
        // Сетка пола — 8 точек, как у обычной выгрузки; у огромной карты крупнее: не больше 4096 на сторону.
        let step = (w.max(h) * px).div_ceil(4096).max(8);
        self.big = Some(BigJob {
            dir,
            name,
            px,
            fresh,
            world,
            queue,
            total,
            done: Default::default(),
            gather: (0..levels).map(|_| Default::default()).collect(),
            mask: (0..levels).map(|_| crate::boundless::RoofMask::new(&world)).collect(),
            floors: (0..levels).map(|_| (export::Solid::empty(w * px, h * px, step), false)).collect(),
            live: serde_json::Value::Null,
            meta: serde_json::Value::Null,
            began: crate::plat::Instant::now(),
        });
        self.big_next(Ok(String::new()));
        Ok(())
    }

    /// Этаж `k` целиком, даже когда выгружается его кусок.
    fn whole_level(&self, k: usize) -> &Map {
        if k == self.level || self.levels.is_empty() { &self.map } else { &self.levels[k] }
    }

    /// Картинки рельефа этажей для «Wild Canvas» ([`crate::lowland`]) в рамке сцены `area`, клетки.
    fn relief_files(&self, n: usize, area: [u32; 4], path: impl Fn(usize) -> PathBuf) -> Vec<Option<(PathBuf, Vec<u8>)>> {
        (0..n).map(|k| Some((path(k), export::webp_numbers(&crate::lowland::picture(self.whole_level(k), area)?)))).collect()
    }

    /// Живое Wild Canvas мира Boundless — по всей карте сразу: вода, звуки мест и потолки (области),
    /// флаги сцены, солнце, погода и этажи. `floors` — пол этажей, собранный из кусков; он же
    /// возвращается вторым.
    fn big_live(&self, name: &str, px: u32, floors: Vec<(export::Solid, bool)>) -> (serde_json::Value, Vec<export::LevelLayers>) {
        let sources = &self.textures.sources;
        let boxes = std::cell::RefCell::new(std::collections::HashMap::new());
        let seen = |key: &str| *boxes.borrow_mut().entry(key.to_owned()).or_insert_with(|| library::visible_box(sources, key));
        let n = floors.len();
        let layouts: Vec<export::Layout> = (0..n)
            .map(|k| {
                let m = self.whole_level(k);
                export::layout_seen(m, &m.room_edges(), &seen)
            })
            .collect();
        let levels: Vec<export::SceneLevel> = layouts.iter().enumerate().map(|(k, lay)| export::SceneLevel { name: if n == 1 { name.to_owned() } else { self.level_name(k) }, image_src: String::new(), layout: lay, roofs: Vec::new() }).collect();
        let whole: Vec<bool> = floors.iter().map(|f| f.0.covers()).collect();
        let layers: Vec<export::LevelLayers> = floors.into_iter().map(|(solid, open)| export::LevelLayers { foreground: None, solid: open.then_some(solid) }).collect();
        let mut full = export::foundry_layered(&self.map, name, &levels, &layers, px, &Default::default());
        export::mark_floors(&mut full, (0..n).map(|k| self.whole_level(k)));
        if self.map.shadows.on {
            full["flags"][export::LIVE_MODULE]["shadows"] = export::shadow_flags(&self.map.shadows);
        }
        if n > 1 {
            export::level_surfaces(&mut full, (0..n).map(|k| self.whole_level(k)));
            export::floor_lights(&mut full, (0..n).map(|k| self.whole_level(k)));
            export::mark_indoors(&mut full, (0..n).map(|k| self.whole_level(k)), &whole);
        }
        (serde_json::json!({"regions": full["regions"], "flags": full["flags"], "weather": full["weather"], "environment": full["environment"], "levels": full["levels"]}), layers)
    }

    /// Кусок снят: дальше следующий, а кончились — нижние уровни, манифест и сцена.
    pub(super) fn big_next(&mut self, result: Result<String, String>) {
        if let Err(err) = result {
            self.big = None;
            self.error = Some(format!("Мир для Boundless не собрался: {err}"));
            return;
        }
        let Some(job) = &mut self.big else { return };
        if let Some(area) = job.queue.pop_front() {
            let (dir, name, px, fresh) = (job.dir.clone(), job.name.clone(), job.px, job.fresh);
            self.notice = Some(format!("Boundless: кусок {} из {}", job.total - job.queue.len(), job.total));
            match self.start_district(dir, name, px, area, false) {
                Ok(()) => {
                    if let Some(e) = &mut self.export {
                        e.fresh = fresh;
                    }
                }
                Err(err) => self.big_next(Err(err)),
            }
            return;
        }
        let Some(mut job) = self.big.take() else { return };
        let (mut live, floors) = self.big_live(&job.name, job.px, std::mem::take(&mut job.floors));
        let base = export::ascii_name(&job.name);
        // Сцена мира — весь его квадрат, а не карта в углу.
        let cells = job.world.side / job.world.cell_px;
        let made = self.relief_files(floors.len(), [0, 0, cells, cells], |k| job.dir.join(format!("{base}_boundless_relief{}.webp", if k == 0 { String::new() } else { format!("_{}", k + 1) })));
        // Метка содержимого в адресе: иначе Foundry показал бы прежнюю картинку под тем же именем.
        let srcs: Vec<_> = made.iter().map(|f| f.as_ref().map(|(p, bytes)| format!("{}?v={}", export::foundry_src(p), export::content_tag(bytes)))).collect();
        export::relief_flag(&mut live, &srcs, self.level);
        if let Some(err) = made.into_iter().flatten().find_map(|(p, bytes)| std::fs::write(&p, bytes).err().map(|x| format!("{}: {x}", p.display()))) {
            self.error = Some(format!("Мир для Boundless не собрался: {err}"));
            return;
        }
        let under = crate::boundless::show_roofs_above(&mut job.gather, &live["levels"], |up, rect| floors[up].solid.as_ref().is_some_and(|s| s.share(rect) > 0.5));
        job.live = live;
        match Self::big_wings(&mut job, &floors, &under).and_then(|()| Self::big_finish(job)) {
            Ok(msg) => self.notice = Some(msg),
            Err(err) => self.error = Some(format!("Мир для Boundless не собрался: {err}")),
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(store) = &self.shot_store {
            store.prune(shotcache::DISK_LIMIT);
        }
    }

    /// Снятый кусок — в пирамиды этажей (плитки от верхнего уровня до уровня кусков) и в
    /// их манифесты. Пол верхнего этажа — с пустотой: сквозь неё виден этаж ниже.
    #[cfg(not(target_arch = "wasm32"))]
    fn big_chunk(&mut self, e: &Export, scene: &serde_json::Value, walls: &std::collections::HashMap<usize, image::RgbaImage>, open: &[Option<image::RgbaImage>], files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
        use image::buffer::ConvertBuffer;
        let (map_w, map_h) = (self.map.width, self.map.height);
        let Some(job) = &mut self.big else { return Ok(()) };
        let d = e.district.as_ref().ok_or("кусок без района")?;
        let [x0, y0, x1, y1] = d.area;
        if e.px != job.px {
            return Err(format!("кусок снят при {} точках на клетку, а мир — при {}", e.px, job.px));
        }
        let world = job.world;
        let px = job.px;
        let n = e.done.len().min(job.gather.len());
        let multi = n > 1;
        let by_src: std::collections::HashMap<String, &Vec<u8>> = files.iter().map(|(p, b)| (export::foundry_src(p), b)).collect();
        let base = export::ascii_name(&job.name);
        let t0 = [x0 * px / world.tile, y0 * px / world.tile];
        let at = (t0[0] >> (world.max_z - world.chunk_z), t0[1] >> (world.max_z - world.chunk_z));
        let own = own_area([x0, y0, x1, y1], [map_w, map_h], px);
        let (ox, oy) = (own[0], own[1]);
        for k in 0..n {
            let level = multi.then(|| export::level_id(k));
            let on_level = |t: &&serde_json::Value| level.as_deref().is_none_or(|id| t["levels"].get(0).and_then(serde_json::Value::as_str).is_none_or(|first| first == id));
            let part = [x0 * px, y0 * px, x1 * px, y1 * px];
            job.floors[k].0.put(open.get(k).and_then(|o| o.as_ref()), part);
            job.floors[k].1 |= open.get(k).is_some_and(|o| o.is_some());
            let mut plain = image::RgbaImage::new(world.chunk_px(), world.chunk_px());
            match open.get(k).and_then(|o| o.as_ref()) {
                Some(rgba) => image::imageops::replace(&mut plain, rgba, 0, 0),
                None => {
                    let floor: image::RgbaImage = e.done[k].convert();
                    image::imageops::replace(&mut plain, &floor, 0, 0);
                }
            }
            if let Some(layer) = walls.get(&k) {
                image::imageops::overlay(&mut plain, layer, 0, 0);
                // Стены — ещё и второй пирамидой: Boundless кладёт её поверх фишек, под крыши.
                let mut only = image::RgbaImage::new(world.chunk_px(), world.chunk_px());
                image::imageops::replace(&mut only, layer, 0, 0);
                let fg = job.dir.join(wall_pyramid_name(&base, k));
                for (rel, bytes) in crate::boundless::chunk_wall_tiles(only, &world, t0) {
                    let path = fg.join(rel);
                    if let Some(d) = path.parent() {
                        std::fs::create_dir_all(d).map_err(|x| format!("{}: {x}", d.display()))?;
                    }
                    std::fs::write(&path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
                }
            }
            // Крыши этажа — все, что задевают кусок (у шва — в обоих): каждая впечатывается целиком.
            let roofs: Vec<crate::boundless::BakedRoof> = scene["tiles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| crate::boundless::is_roof(t))
                .filter(on_level)
                .filter_map(|t| {
                    let src = t["texture"]["src"].as_str()?.split('?').next()?;
                    let image = image::load_from_memory(by_src.get(src)?).ok()?.to_rgba8();
                    Some(crate::boundless::BakedRoof { image, center: [t["x"].as_f64()?, t["y"].as_f64()?], size: [t["width"].as_f64()?, t["height"].as_f64()?] })
                })
                .collect();
            for roof in &roofs {
                job.mask[k].add(roof, [ox, oy]);
            }
            let (tiles, low) = crate::boundless::chunk_tiles(plain, &roofs, &world, t0);
            let pyr = job.dir.join(pyramid_name(&base, k));
            for (rel, bytes) in tiles {
                let path = pyr.join(rel);
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|x| format!("{}: {x}", d.display()))?;
                }
                std::fs::write(&path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
            }
            if let Some(bytes) = low {
                let dir = job.dir.join(format!("{}_roofed", pyramid_name(&base, k))).join(world.chunk_z.to_string());
                std::fs::create_dir_all(&dir).map_err(|x| format!("{}: {x}", dir.display()))?;
                std::fs::write(dir.join(format!("{}_{}.webp", at.0, at.1)), bytes).map_err(|x| x.to_string())?;
            }
            job.gather[k].add(scene, [ox, oy], own, level.as_deref());
        }
        job.done.insert(at);
        if job.meta.is_null() {
            job.meta = serde_json::json!({"name": job.name, "grid": scene["grid"], "environment": scene["environment"], "levels": scene["levels"], "initialLevel": scene["initialLevel"]});
        }
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn big_chunk(&mut self, _e: &Export, _scene: &serde_json::Value, _walls: &std::collections::HashMap<usize, image::RgbaImage>, _open: &[Option<image::RgbaImage>], _files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
        Err("мир для Boundless пишет только программа".into())
    }

    /// Крыши низких частей домов — этажам выше: кусок спрятанной крыши своим файлом рядом с ней.
    #[cfg(not(target_arch = "wasm32"))]
    fn big_wings(job: &mut BigJob, floors: &[export::LevelLayers], under: &[(usize, serde_json::Value)]) -> Result<(), String> {
        let floors: Vec<Option<&export::Solid>> = floors.iter().map(|l| l.solid.as_ref()).collect();
        for up in (1..floors.len()).filter(|&k| floors[k].is_some()) {
            let mine: Vec<&serde_json::Value> = under.iter().filter(|u| u.0 == up).map(|u| &u.1).collect();
            if mine.is_empty() {
                continue;
            }
            let skies = crate::wings::skies(&floors, up);
            let dir = &job.dir;
            let made = export::par_map(&mine, |t| -> Result<Option<serde_json::Value>, String> {
                let Some(name) = t["texture"]["src"].as_str().and_then(|s| s.split('?').next()?.rsplit('/').next()) else { return Ok(None) };
                let Some(sky) = crate::wings::sky_of(&skies, t) else { return Ok(None) };
                let load = || Some(image::load_from_memory(&std::fs::read(dir.join(name)).ok()?).ok()?.to_rgba8());
                let Some((mut tile, img)) = crate::wings::over_wing(sky, t, &export::level_id(up), job.px, load) else { return Ok(None) };
                let path = dir.join(crate::wings::file_name(name, up));
                let bytes = export::webp_bytes(&img, 88.0);
                tile["texture"]["src"] = serde_json::json!(format!("{}?v={}", export::foundry_src(&path), export::content_tag(&bytes)));
                std::fs::write(&path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
                Ok(Some(tile))
            });
            for tile in made {
                if let Some(tile) = tile? {
                    job.gather[up].add_above(tile);
                }
            }
        }
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn big_wings(_job: &mut BigJob, _floors: &[export::LevelLayers], _under: &[(usize, serde_json::Value)]) -> Result<(), String> {
        Ok(())
    }

    /// Пустые куски (за картой), нижние уровни, манифесты этажей и сцена.
    #[cfg(not(target_arch = "wasm32"))]
    fn big_finish(job: BigJob) -> Result<String, String> {
        let world = job.world;
        let base = export::ascii_name(&job.name);
        // Мир — квадрат 2^z плиток, карта — в его углу: за картой плитки пустые, но
        // модуль их спросит.
        let empty = crate::boundless::empty_tile(&world);
        let n = 1u32 << world.chunk_z;
        let mut blank = 0;
        let mut urls = Vec::new();
        let mut counts = [0usize; 5];
        let count = |m: &serde_json::Value, k: &str| m["sectors"].as_object().map_or(0, |s| s.values().map(|v| v[k].as_array().map_or(0, |a| a.len())).sum::<usize>());
        for k in 0..job.gather.len() {
            let pyr = job.dir.join(pyramid_name(&base, k));
            let roofed = job.dir.join(format!("{}_roofed", pyramid_name(&base, k)));
            for cy in 0..n {
                for cx in 0..n {
                    if job.done.contains(&(cx, cy)) {
                        continue;
                    }
                    for z in world.chunk_z..=world.max_z {
                        let m = 1u32 << (z - world.chunk_z);
                        let dir = pyr.join(z.to_string());
                        std::fs::create_dir_all(&dir).map_err(|x| format!("{}: {x}", dir.display()))?;
                        for j in 0..m {
                            for i in 0..m {
                                std::fs::write(dir.join(format!("{}_{}.webp", cx * m + i, cy * m + j)), &empty).map_err(|x| x.to_string())?;
                                blank += 1;
                            }
                        }
                    }
                }
            }
            crate::boundless::merge_down(&pyr, &roofed, &world)?;
            if roofed.is_dir() {
                std::fs::remove_dir_all(&roofed).map_err(|x| format!("{}: {x}", roofed.display()))?;
            }
            let suffix = if k == 0 { String::new() } else { format!("_{}", k + 1) };
            let mpath = job.dir.join(format!("{base}_boundless{suffix}.json"));
            let mut manifest = crate::boundless::manifest(&job.gather[k].scene(), &world, &export::foundry_src(&pyr));
            // Стены поверх фишек (Boundless 1.1.2): только непрозрачные плитки, с уровня крыш.
            let fg = job.dir.join(wall_pyramid_name(&base, k));
            if fg.is_dir() {
                crate::boundless::merge_walls(&fg, &world)?;
                if let Some(index) = crate::boundless::wall_index(&fg, &world) {
                    manifest["foregroundPyramidBaseUrl"] = serde_json::json!(export::foundry_src(&fg));
                    manifest["foregroundMaxZoomZ"] = serde_json::json!(world.max_z);
                    manifest["foregroundTiles"] = index;
                }
            }
            // Маска крыш — одной картинкой: иначе Boundless строит её по прямоугольникам домов.
            if let Some(bytes) = job.mask[k].bytes() {
                let path = job.dir.join(format!("{base}_roofmask{suffix}.webp"));
                std::fs::write(&path, bytes).map_err(|x| format!("{}: {x}", path.display()))?;
                manifest["roofMaskUrl"] = serde_json::json!(export::foundry_src(&path));
            }
            std::fs::write(&mpath, manifest.to_string()).map_err(|x| format!("{}: {x}", mpath.display()))?;
            urls.push(export::foundry_src(&mpath));
            for (c, v) in counts.iter_mut().zip([count(&manifest, "w"), count(&manifest, "d"), count(&manifest, "l"), manifest["tiles"].as_array().map_or(0, |a| a.len()), manifest["overlays"].as_object().map_or(0, |a| a.len())]) {
                *c += v;
            }
        }
        let scene = crate::boundless::scene(&job.meta, &world, &urls, &job.live);
        let spath = job.dir.join(format!("{base}_boundless_scene.json"));
        std::fs::write(&spath, serde_json::to_string_pretty(&scene).unwrap_or_default()).map_err(|x| format!("{}: {x}", spath.display()))?;
        Ok(format!(
            "Мир для Boundless — в {}: {}×{} точек, плитка {}, уровни z0–z{}, {}кусков {} (пустых плиток {blank}), стен {}, дверей {}, огней {}, тайлов {}, домов {}; {:.0} с",
            job.dir.display(),
            world.side,
            world.side,
            world.tile,
            world.max_z,
            if urls.len() > 1 { format!("этажей {}, ", urls.len()) } else { String::new() },
            job.total,
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            job.began.elapsed().as_secs_f32()
        ))
    }

    #[cfg(target_arch = "wasm32")]
    fn big_finish(_job: BigJob) -> Result<String, String> {
        Err("мир для Boundless пишет только программа".into())
    }
}

/// Своё куска `area` (клетки) в точках мира `[x0, y0, x1, y1)`: вещь — того куска, где её середина;
/// у правого и нижнего края карты — и на самой кромке.
fn own_area([x0, y0, x1, y1]: [u32; 4], [map_w, map_h]: [u32; 2], px: u32) -> [f64; 4] {
    let far = |v: u32, edge: u32| if v >= edge { f64::INFINITY } else { (v * px) as f64 };
    [(x0 * px) as f64, (y0 * px) as f64, far(x1, map_w), far(y1, map_h)]
}

/// Папка пирамиды этажа `k`: у первого — `<имя>_pyramid`, у остальных — с номером.
#[cfg(not(target_arch = "wasm32"))]
fn pyramid_name(base: &str, k: usize) -> String {
    if k == 0 { format!("{base}_pyramid") } else { format!("{base}_pyramid_{}", k + 1) }
}

/// Папка пирамиды стен этажа `k` (поверх фишек): `<имя>_walls`, у остальных этажей — с номером.
#[cfg(not(target_arch = "wasm32"))]
fn wall_pyramid_name(base: &str, k: usize) -> String {
    if k == 0 { format!("{base}_walls") } else { format!("{base}_walls_{}", k + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(asset: &str, pos: [f32; 2], size: [f32; 2], rot: f32) -> Prop {
        Prop { asset: format!("pack:fa|textures/objects/{asset}.webp"), pos, size, rot, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false }
    }

    fn kept(m: &Map, three_d: bool) -> Vec<usize> {
        let mut out: Vec<usize> = floor_bound(m, false, three_d).into_iter().collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn a_rug_is_a_tile_unless_the_floor_picture_has_something_over_it() {
        const RUG: &str = "Rug_Rectangle_C1_Colorable_3x2";
        let mut m = Map::new(20, 20);
        m.props = vec![
            thing(RUG, [3.0, 3.0], [3.0, 2.0], 0.0),                   // сам по себе
            thing(RUG, [10.0, 3.0], [3.0, 2.0], 0.0),                  // край под мостом
            thing(RUG, [12.5, 4.5], [3.0, 2.0], 0.0),                  // на нём — часть земли
            thing("Bridge_Wood_A_2x6", [9.0, 6.0], [2.0, 6.0], 0.0),
            Prop { ground: true, ..thing("Rock_Pile_A_1x1", [13.5, 5.0], [1.0, 1.0], 0.0) },
            thing(RUG, [9.0, 14.0], [3.0, 2.0], 0.0),                  // мост не достаёт
            Prop { layer: Some(300), ..thing(RUG, [9.0, 7.0], [3.0, 2.0], 0.0) }, // поверх моста
        ];
        assert_eq!(kept(&m, false), [1, 2]);
        // Лежащее под оставшимся ковром остаётся с ним: его тайл лёг бы сверху.
        m.props.insert(0, thing(RUG, [11.5, 2.0], [2.0, 1.0], 0.0));
        assert_eq!(kept(&m, false), [0, 2, 3]);
        assert_eq!(floor_bound(&m, true, false).len(), 6, "в окне 3D в полу всё плоское");
        // Мебель и утопленное сюда не попадают.
        m.props = vec![thing("Barrel_Wood_Dark_A_1x1", [9.0, 6.0], [1.0, 1.0], 0.0), thing("Shadow_Colorable_Circle_Full", [9.0, 6.0], [1.0, 1.0], 0.0), thing("Bridge_Wood_A_2x6", [9.0, 6.0], [2.0, 6.0], 0.0)];
        assert!(floor_bound(&m, true, true).is_empty());
    }

    #[test]
    fn in_3d_a_rug_on_a_platform_edge_stays_in_the_floor() {
        const RUG: &str = "Rug_Rectangle_C1_Colorable_3x2";
        let mut m = Map::new(20, 20);
        m.platforms.push(crate::platform::Platform::new(vec![[5.0, 5.0], [9.0, 5.0], [9.0, 9.0], [5.0, 9.0]], 0.4));
        m.props = vec![thing(RUG, [4.0, 7.0], [3.0, 2.0], 0.0), thing(RUG, [7.0, 7.0], [3.0, 2.0], 0.0), thing(RUG, [14.0, 7.0], [3.0, 2.0], 0.0)];
        assert_eq!(kept(&m, true), [0, 1], "край помоста и сам помост; на ровном полу — тайл");
        assert!(kept(&m, false).is_empty(), "без 3D высоты нет");
    }

    #[test]
    fn frames_overlap_by_area_not_by_touch() {
        let q = |pos, size, rot| thing("a", pos, size, rot).corners();
        let a = q([5.0, 5.0], [4.0, 2.0], 0.0);
        assert!(quads_overlap(&a, &q([6.0, 5.5], [1.0, 1.0], 0.0)), "внутри");
        assert!(!quads_overlap(&a, &q([8.0, 5.0], [2.0, 2.0], 0.0)), "встык");
        assert!(!quads_overlap(&a, &q([7.8, 6.8], [2.0, 2.0], 45.0)), "рамки по осям задевают, а сами — нет");
        assert!(quads_overlap(&a, &q([7.5, 6.0], [2.0, 2.0], 45.0)));
    }

    #[test]
    fn a_flight_opens_the_bars_around_its_well_too() {
        let mut below = Map::new(12, 10);
        below.props.push(Prop { asset: "Stairs_Stone_A_2x1".into(), ..thing("", [5.0, 5.0], [2.0, 1.0], 0.0) });
        let cover = crate::scene3d::Cover { w: 48, h: 40, per: 4.0, data: (0..48 * 40).map(|k| !((14..26).contains(&(k % 48)) && (12..28).contains(&(k / 48)))).collect() };
        let ring = vec![vec![[3.5, 3.0], [6.5, 3.0], [6.5, 7.0], [3.5, 7.0], [3.5, 3.0]]];
        let shut = |lines: &[Vec<[f32; 2]>]| lines.iter().flat_map(|l| l.windows(2)).any(|w| map::segment_distance([6.5, 5.0], w[0], w[1]) < 0.1);
        let mut lay = export::layout(&Map::new(12, 10), &[]);
        (lay.walls, lay.bars) = (Vec::new(), ring.clone());
        open_flight_exits(&below, &cover, &mut lay);
        assert!(!shut(&lay.bars) && !lay.bars.is_empty() && lay.walls.is_empty(), "{:?}", lay.bars);
        (lay.walls, lay.bars) = (ring, Vec::new());
        open_flight_exits(&below, &cover, &mut lay);
        assert!(!shut(&lay.walls) && !lay.walls.is_empty() && lay.bars.is_empty(), "{:?}", lay.walls);
    }
}
