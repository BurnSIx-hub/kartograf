//! Земля вокруг руин и на их полах: дороги, ручей, пруд, песок и снег, а потом всё, что
//! выросло или намело после обвала. Чем именно — решает место.

use super::plans::{Floor, Form, Spare, side_of};
use super::*;

/// Не дальше этого от стены намело снега или песка.
const DRIFT: f32 = 0.75;

impl Site<'_> {
    /// Наружу от рамки здания на `side`: точка на расстоянии `out`, `along` — доля стороны.
    fn beside(&self, side: usize, out: f32, along: f32) -> P {
        let f = self.frame;
        let (x, y) = (f[0] + (f[2] - f[0]) * along, f[1] + (f[3] - f[1]) * along);
        match side {
            0 => [f[0] - out, y],
            1 => [x, f[1] - out],
            2 => [f[2] + out, y],
            _ => [x, f[3] + out],
        }
    }

    /// Дальше от здания, чем на `out`: рамка с полем.
    fn away(&self, q: P, out: f32) -> bool {
        let f = self.frame;
        q[0] < f[0] - out || q[1] < f[1] - out || q[0] > f[2] + out || q[1] > f[3] + out
    }

    /// Сторона с самым широким полем, кроме `not`.
    fn widest(&self, spare: Spare, not: &[usize]) -> (usize, f32) {
        (0..4).filter(|i| !not.contains(i)).map(|i| (i, spare[i])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
    }

    pub(super) fn lane(&mut self, line: &[P], keep: f32) {
        self.lanes.extend(line.windows(2).map(|w| (w[0], w[1], keep)));
    }

    /// Дороги, ручей и пруд: сперва линии — от них сторонится всё остальное.
    fn routes(&mut self, d: &mut Dice, spare: Spare) {
        let Some(&(door, out)) = self.plan.entries.first() else { return };
        let front = side_of(out);
        // Парадный вход бывает и в глубине рамки: дорога ведёт от него до края карты.
        let run = 2.5 + if out[0].abs() > 0.5 { if out[0] > 0.0 { self.w - door[0] } else { door[0] } } else if out[1] > 0.0 { self.h - door[1] } else { door[1] };
        let side = [-out[1], out[0]];
        let start = add(door, out, 1.4);
        let mut end = add(add(door, out, run.max(3.0)), side, d.f(-0.45, 0.45) * run);
        // Поперёк хода — в пределах здания: сбоку может идти ручей.
        let k = if out[0].abs() > 0.5 { 1 } else { 0 };
        end[k] = end[k].clamp(self.frame[k] + 1.0, self.frame[k + 2] - 1.0);
        let mut line = vec![add(door, out, -1.6)];
        line.extend(super::super::road(&mut d.0, start, end, (run * 0.07).min(1.4)));
        self.lane(&line, 0.85);
        if let Some(&(other, away)) = self.plan.entries.get(1)
            && away == out
        {
            let (a, b) = (add(door, out, 3.0), add(other, out, 1.9));
            let trail = vec![a, add(mix(a, b, 0.5), out, d.f(0.3, 0.8)), b, add(other, out, -0.4)];
            self.lane(&trail, 0.7);
            self.trails.push(trail);
        }
        // У гостя дорогу к двери приведёт хозяйка карты.
        if self.guest {
            return;
        }
        self.road = line;
        let siege = self.siege.map(|s| side_of(s.1));
        let not: Vec<usize> = [Some(front), siege].into_iter().flatten().collect();
        let (side, wide) = self.widest(spare, &not);
        match self.place {
            RuinPlace::Meadow if wide > 4.8 && d.chance(0.85) => {
                let mid = (wide * 0.52).max(2.9);
                let sway = (mid - 2.7).clamp(0.2, 1.6);
                let length = if side % 2 == 0 { self.h } else { self.w };
                let n = (length / 3.6).ceil() as i32;
                let k = (side + 1) % 2;
                let ph = d.f(0.0, TAU);
                self.stream = (0..=n + 1)
                    .map(|i| {
                        let mut q = self.beside(side, mid + sway * (i as f32 * 1.05 + ph).sin() + d.gauss(0.12), 0.0);
                        q[k] = -1.5 + (length + 3.0) * i as f32 / (n + 1) as f32;
                        q
                    })
                    .collect();
                let line = self.stream.clone();
                self.lane(&line, 1.4);
            }
            RuinPlace::Snow if wide > 6.0 => {
                let rad = (wide * 0.5 - 0.7).min(3.6);
                let at = self.beside(side, wide * 0.5, d.f(0.15, 0.85));
                self.pond = Some((at, rad));
                self.busy.push((at, rad * 1.25));
                // Тропа к лунке — от дороги вокруг здания.
                let f = self.frame;
                let corner = [(f[0] - 1.8, f[1] - 1.8), (f[2] + 1.8, f[1] - 1.8), (f[2] + 1.8, f[3] + 1.8), (f[0] - 1.8, f[3] + 1.8)].map(|(x, y)| [x, y]);
                let from = add(door, out, (run * 0.4).clamp(2.6, 5.0));
                let near = corner.into_iter().filter(|c| self.on_map(*c, 0.3)).min_by(|a, b| (gap(*a, from) + gap(*a, at)).total_cmp(&(gap(*b, from) + gap(*b, at))));
                if let Some(c) = near {
                    let shore = mix(at, c, (rad * 0.55 / gap(at, c)).min(0.5));
                    let line = vec![from, d.by(mix(from, c, 0.55), 0.3), c, d.by(mix(c, shore, 0.5), 0.3), shore];
                    if line.windows(2).all(|w| self.spots.iter().all(|s| seg(s.at, w[0], w[1]) > 0.9)) {
                        self.lane(&line, 0.6);
                        self.trails.push(line);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn land(&mut self, d: &mut Dice, spare: Spare) {
        self.routes(d, spare);
        let area = self.w * self.h;
        let (base, over, per, size): (_, &[&'static str], _, _) = match self.place {
            RuinPlace::Meadow => ("ruin_meadow", &["ruin_grass", "ruin_grass", "ruin_grass_rough", "ruin_grass_rough"], 34.0, (1.3, 4.2)),
            RuinPlace::Snow => ("ruin_snow", &["ruin_snow_fresh", "ruin_snow_fresh", "ruin_snow_grassy", "ruin_snow_trod", "ruin_snow_rocky"], 43.0, (1.4, 4.0)),
            RuinPlace::Desert => ("ruin_sand", &["ruin_sand_b", "ruin_sand_b", "ruin_sand_b", "ruin_sand"], 50.0, (1.5, 4.5)),
        };
        if !self.guest {
            let ground = self.mat(base, "");
            let (w, h) = (self.m.width as i32, self.m.height as i32);
            self.m.paint_rect(Layer::Floor, (0, 0), (w - 1, h - 1), Some(ground));
        }
        for _ in 0..if self.guest { 0 } else { (area / per) as i32 } {
            let (mat, at) = (self.mat(d.of(over), ""), d.within(self.whole()));
            let (rad, stretch) = (d.f(size.0, size.1), d.f(0.8, 1.7));
            self.blob(d, mat, at, rad, stretch, 0.87);
        }
        self.floors();
        match self.place {
            RuinPlace::Meadow => self.overgrow(d),
            RuinPlace::Snow => self.snowed(d),
            RuinPlace::Desert => self.sanded(d),
        }
        self.channel(d);
    }

    fn floors(&mut self) {
        let areas = self.plan.areas.clone();
        for (form, role) in &areas {
            let (slot, tone) = (self.look.floor)(*role);
            let mat = self.mat(slot, tone);
            self.paint(mat, form, if *role == Floor::Basin { 0.06 } else { 0.0 });
        }
    }

    /// Точки стен через `step` клеток: место, ход, высота и толстая ли.
    fn along(&self, step: usize) -> Vec<(P, P, f32, bool)> {
        self.spots.iter().step_by(step).map(|s| (s.at, s.way, self.rise(s), s.th > THIN)).collect()
    }

    /// В жилом углу, в бассейне и в раскопе пол чистый.
    fn kept(&self, q: P) -> bool {
        self.at_home(q, 0.6) || self.dug(q) || self.plan.areas.iter().any(|(f, r)| *r == Floor::Basin && f.has(q))
    }

    /// Точка на полу здания, не в чистом месте.
    fn on_floor(&self, d: &mut Dice) -> Option<P> {
        (0..12).map(|_| d.within(self.frame)).find(|&q| self.indoors(q) && !self.kept(q))
    }

    fn floor_size(&self) -> f32 {
        let f = self.frame;
        (f[2] - f[0]) * (f[3] - f[1])
    }

    /// Луг: трава съела полы у павших стен и в щелях плит, где пробоина — земля.
    fn overgrow(&mut self, d: &mut Dice) {
        let (g1, g2, dirt) = (self.mat("ruin_meadow", ""), self.mat("ruin_grass", ""), self.mat("ruin_dirt", ""));
        if self.stream.len() > 1 {
            let (line, water) = (self.stream.clone(), self.mat("ruin_water", ""));
            self.strip(line.clone(), dirt, 4.2, 0.8, 0.6);
            self.strip(line, water, 2.5, 0.35, 0.45);
        }
        for (at, _, h, thick) in self.along(3) {
            if !thick || h < 0.0 {
                continue;
            }
            if h < LOW {
                let (mat, q, rad) = (*d.of(&[g2, g1, dirt, g1]), d.by(at, 0.3), d.f(0.7, 1.5));
                self.blob(d, mat, q, rad, 1.0, 0.5);
            } else if h > 0.3 && d.chance(0.5) {
                let (mat, q, rad) = (*d.of(&[g2, g1]), d.by(at, 0.5), d.f(0.35, 0.8));
                self.blob(d, mat, q, rad, 1.0, 0.6);
            }
        }
        for _ in 0..(self.floor_size() * (0.07 + 0.11 * self.ruin)) as i32 {
            if let Some(q) = self.on_floor(d) {
                let (mat, rad, stretch) = (*d.of(&[g2, g1, g1, dirt]), *d.of(&[0.35, 0.5, 0.7, 0.9, 1.3]), d.f(0.7, 1.5));
                self.blob(d, mat, q, rad, stretch, 0.6);
            }
        }
        // Сад расползся на мостовую вокруг.
        for (form, role) in self.plan.areas.clone() {
            if role != Floor::Garth {
                continue;
            }
            let r = form.frame();
            for _ in 0..((r[2] - r[0] + r[3] - r[1]) * 1.6) as i32 {
                let q = if d.chance(0.5) { [d.f(r[0], r[2]), *d.of(&[r[1], r[3]])] } else { [*d.of(&[r[0], r[2]]), d.f(r[1], r[3])] };
                let (mat, rad) = (*d.of(&[g2, g1]), d.f(0.4, 0.9));
                self.blob(d, mat, q, rad, 1.0, 0.55);
            }
        }
        // В бассейне — вода до самых бортов: трава с берега её не затягивает.
        let (slot, tone) = (self.look.floor)(Floor::Basin);
        let water = self.mat(slot, tone);
        for (form, role) in self.plan.areas.clone() {
            if role == Floor::Basin {
                self.paint(water, &form, 0.06);
            }
        }
        self.garden("ruin_cobble", "earthy");
        for hit in self.hits.clone() {
            self.blob(d, dirt, add(hit.at, hit.to, 1.0), hit.rad * 1.15, 1.0, 0.85);
        }
        self.track(self.road.clone(), dirt, 1.7, 0.8, 0.6);
        for t in self.trails.clone() {
            self.track(t, dirt, 1.1, 0.85, 0.7);
        }
    }

    /// Дорожки крест-накрест через сад — от прохода к проходу аркады.
    fn garden(&mut self, slot: &'static str, tone: &'static str) {
        let mat = self.mat(slot, tone);
        for (form, role) in self.plan.areas.clone() {
            if role == Floor::Garth {
                let r = form.frame();
                let c = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
                self.strip(vec![[c[0], r[1] - 0.3], [c[0], r[3] + 0.3]], mat, 1.1, 0.4, 0.6);
                self.strip(vec![[r[0] - 0.3, c[1]], [r[2] + 0.3, c[1]]], mat, 1.1, 0.4, 0.6);
            }
        }
    }

    /// Языки наноса по полу и вдоль стен, гуще с наветренной стороны.
    fn drifts(&mut self, d: &mut Dice, fresh: &[usize], thin: &[usize], per: f32) {
        let wind = self.look.wind[1].atan2(self.look.wind[0]);
        for _ in 0..(self.floor_size() / per) as i32 {
            if let Some(q) = self.on_floor(d) {
                let (mat, len, wide, a) = (*d.of(fresh), d.f(1.2, 3.2), d.f(0.7, 1.7), wind + d.gauss(0.5));
                self.tongue(d, mat, q, len, wide, a);
            }
        }
        for (at, way, h, thick) in self.along(5) {
            let side = d.sign();
            let n = [-way[1] * side, way[0] * side];
            if h >= LOW && thick && !self.kept(add(at, n, 1.0)) && d.chance(0.55 - 0.44 * dot(n, self.look.wind)) {
                let (mat, wide) = (*d.of(fresh), d.f(0.6, 1.15));
                self.tongue(d, mat, add(add(at, n, DRIFT), way, -0.6), 1.3, wide, way[1].atan2(way[0]));
            } else if (0.0..LOW).contains(&h) && !self.kept(at) {
                let (mat, len, wide, a) = (*d.of(thin), d.f(0.8, 1.6), d.f(0.7, 1.4), d.f(0.0, TAU));
                self.tongue(d, mat, at, len, wide, a);
            }
        }
    }

    /// Намёты и барханы на просторе: по одному на `per` клеток карты.
    fn waves(&mut self, d: &mut Dice, per: f32, level: (f32, f32)) {
        let angle = self.look.wind[1].atan2(self.look.wind[0]);
        // Полумесяц выгнут против ветра, вершина — в тени.
        let angle = if self.place == RuinPlace::Desert { angle + PI } else { angle };
        let mut done: Vec<(P, f32)> = Vec::new();
        for _ in 0..(self.w * self.h / per) as i32 {
            for _ in 0..30 {
                let (q, rad) = (d.within(self.whole()), d.f(2.2, 3.4));
                if !self.away(q, rad * 0.35) || done.iter().any(|&(p, r)| gap(p, q) < (r + rad) * 0.8) || self.pond.is_some_and(|p| gap(p.0, q) < p.1 + rad * 0.8) {
                    continue;
                }
                let (a, v) = (angle + d.gauss(0.1), d.f(level.0, level.1));
                self.barkhan(d, q, rad, a, v);
                done.push((q, rad));
                break;
            }
        }
    }

    /// Снег: лёг и на полы, камень виден там, где сдуло и натоптано.
    fn snowed(&mut self, d: &mut Dice) {
        let (s0, s1, trod, rocky) = (self.mat("ruin_snow", ""), self.mat("ruin_snow_fresh", ""), self.mat("ruin_snow_trod", ""), self.mat("ruin_snow_rocky", ""));
        for _ in 0..(self.floor_size() / 24.0) as i32 {
            if let Some(q) = self.on_floor(d) {
                let (mat, rad, stretch) = (*d.of(&[s0, s1, s1]), d.f(1.1, 2.2), d.f(0.9, 1.6));
                if !self.at_home(q, rad + 0.4) {
                    self.blob(d, mat, q, rad, stretch, 0.9);
                }
            }
        }
        self.drifts(d, &[s1, s1, s0], &[s0, rocky, s1], 11.0);
        for hit in self.hits.clone() {
            self.blob(d, rocky, add(hit.at, hit.to, 1.0), hit.rad * 1.15, 1.0, 0.85);
        }
        self.track(self.road.clone(), trod, 2.1, 0.8, 0.6);
        for t in self.trails.clone() {
            self.track(t, trod, 1.2, 0.85, 0.6);
        }
        if let Some((c, rad)) = self.pond {
            let shore = blob(d, c, [rad, rad * 1.12], 36, 0.2);
            let wide: Vec<P> = shore.iter().map(|q| add(c, [q[0] - c[0], q[1] - c[1]], 1.2)).collect();
            self.paint(s1, &Form::Poly(wide), 0.5);
            let ice = self.mat("ruin_ice", "");
            self.paint(ice, &Form::Poly(shore.clone()), 0.06);
            for i in (0..36).step_by(2) {
                // Снег лежит вдоль берега, где шире, где уже, — и нигде не лезет на лёд пальцами.
                let (mat, out, wide) = (*d.of(&[s1, s1, s0]), d.f(1.1, 1.18), d.f(0.7, 1.3));
                let bank = [0, 1, 2, 3].map(|j| shore[(i + j) % 36]).map(|q| add(c, [q[0] - c[0], q[1] - c[1]], out));
                self.strip(bank.to_vec(), mat, wide, 0.7, 0.6);
            }
        }
        self.waves(d, 160.0, (0.08, 0.1));
    }

    /// Песок: угол здания под дюной, языки по полам; где копали — раскоп с чистой плиткой.
    fn sanded(&mut self, d: &mut Dice) {
        let (s0, s1) = (self.mat("ruin_sand", ""), self.mat("ruin_sand_b", ""));
        let paved = (self.look.floor)(Floor::Open);
        let stone = self.mat(paved.0, paved.1);
        // Мостовая перед входом уходит под песок.
        let road = self.road.clone();
        self.track(road.clone(), s1, 1.6, 0.85, 0.7);
        self.track(road.iter().take(4).copied().collect(), stone, 2.6, 0.35, 0.6);
        for q in road.iter().take(5).copied().collect::<Vec<_>>() {
            for _ in 0..2 {
                let (at, wide, a) = (d.by(q, 0.8), d.f(0.6, 1.2), d.f(-0.6, 0.6) + self.look.wind[1].atan2(self.look.wind[0]));
                if !self.indoors(at) {
                    self.tongue(d, s0, at, 1.8, wide, a);
                }
            }
        }
        for (c, rad) in self.bury.clone() {
            let form = Form::Poly(blob(d, c, [rad * 1.02; 2], 18, 0.14));
            self.paint(s0, &form, 0.7);
        }
        self.drifts(d, &[s0, s0, s1], &[s0], 11.0);
        // Заносы по углам: несколько широких языков рядом.
        for _ in 0..(self.floor_size() / 42.0) as i32 {
            let Some(c) = self.on_floor(d) else { continue };
            for _ in 0..3 {
                let (q, len, wide, a) = (d.by(c, 0.5), d.f(1.6, 2.8), d.f(1.1, 2.2), self.look.wind[1].atan2(self.look.wind[0]) + d.gauss(0.7));
                if !self.kept(q) {
                    self.tongue(d, s0, q, len, wide, a);
                }
            }
        }
        self.excavate();
        self.waves(d, 140.0, (0.09, 0.14));
    }

    /// Раскоп: борта, растресканное дно и открытый пол здания.
    fn excavate(&mut self) {
        if self.pit.is_empty() {
            return;
        }
        let n = self.pit.len() as f32;
        let c = self.pit.iter().fold([0.0, 0.0], |c, q| [c[0] + q[0] / n, c[1] + q[1] / n]);
        let bed: Vec<P> = self.pit.iter().map(|q| mix(c, *q, 0.93)).collect();
        let sand = self.mat("ruin_pit", "");
        self.paint(sand, &Form::Poly(bed.clone()), 0.0);
        let (w, h) = (self.m.rooms.w, self.m.rooms.h);
        let inside = mask::poly(w, h, &bed);
        for (form, role) in self.plan.areas.clone() {
            let at: Vec<(usize, f32)> = inside.iter().filter(|(i, _)| form.has(mask::sample_pos((i % w) as isize, (i / w) as isize))).copied().collect();
            if !at.is_empty() {
                let (slot, tone) = (self.look.floor)(role);
                let mat = self.mat(slot, tone);
                self.m.paint(Layer::Floor, mat, &at);
            }
        }
        let mut relief = self.m.relief.clone().unwrap_or_else(|| crate::relief::Relief::for_cells(self.m.width, self.m.height));
        let face = asset("ruin_pit_face");
        if face.own {
            relief.face = face.key;
        }
        relief.natural = true;
        for (i, v) in mask::poly(w, h, &self.pit) {
            relief.data[i] -= v;
        }
        self.m.relief = Some(relief);
    }

    /// Жёлоб через весь храм: вода, лёд или сухое дно, с одного борта — тень.
    fn channel(&mut self, d: &mut Dice) {
        let Some((a, b)) = self.plan.channel else { return };
        let (slot, tone) = (self.look.floor)(Floor::Basin);
        let mat = self.mat(slot, tone);
        self.strip(vec![a, b], mat, 0.62, 0.12, 0.08);
        let l = gap(a, b).max(0.1);
        // Тень — от того борта, что ближе к солнцу.
        let n = [(b[1] - a[1]) / l, (a[0] - b[0]) / l];
        let n = if dot(n, SUN) > 0.0 { [-n[0], -n[1]] } else { n };
        for (near, far, level) in [(0.32, 0.1, 0.6), (0.1, -0.32, 0.22)] {
            self.shade(&[add(a, n, near), add(b, n, near), add(b, n, far), add(a, n, far)], level, 0.05);
        }
        if self.place != RuinPlace::Meadow {
            let drift = self.mat(if self.place == RuinPlace::Snow { "ruin_snow_fresh" } else { "ruin_sand" }, "");
            for _ in 0..2 {
                let (q, angle) = (mix(a, b, d.f(0.25, 0.8)), d.f(0.0, TAU));
                self.tongue(d, drift, q, 1.2, 0.9, angle);
            }
        }
    }

    // ----- что выросло и намело -----

    pub(super) fn nature(&mut self, d: &mut Dice, spare: Spare) {
        match self.place {
            RuinPlace::Meadow => self.meadow(d),
            RuinPlace::Snow => self.frost(d),
            RuinPlace::Desert => self.desert(d, spare),
        }
    }

    /// Длина толстых стен, что ещё стоят: по ней считают плющ.
    fn standing(&self) -> f32 {
        self.spots.iter().filter(|s| s.th > THIN && self.rise(s) > 0.35).count() as f32 * 0.25
    }

    /// Край карты ближе — деревьев больше: поле боя, а не лес, посередине.
    fn rim(&self, q: P) -> f32 {
        let e = q[0].min(q[1]).min(self.w - q[0]).min(self.h - q[1]);
        if e < 3.0 { 1.0 } else { 0.3 }
    }

    /// Деревья на просторе: по одному на `per` клеток, не ближе `far` к стенам.
    fn grove(&mut self, d: &mut Dice, slots: &[&'static str], per: f32, far: f32, scale: (f32, f32)) {
        let free = if self.guest { 0.0 } else { (self.w * self.h - self.floor_size()).max(0.0) };
        for _ in 0..(free / per).round() as i32 {
            let slot = *d.of(slots);
            let around = [-0.6, -0.6, self.w + 0.6, self.h + 0.6];
            if let Some(q) = self.seek(d, 1.9, around, 60, |s, q| if s.near(q).0 < far || s.indoors(q) { 0.0 } else { s.rim(q) }) {
                let k = d.f(scale.0, scale.1);
                self.tree(d, slot, q, k);
            }
        }
    }

    /// Мелочь россыпью: `per` клеток карты на штуку, `keep` — зазор до стен, `like` — где чаще.
    fn scatter(&mut self, d: &mut Dice, slots: &[&'static str], per: f32, keep: f32, scale: (f32, f32), like: impl Fn(&Self, P) -> f32) {
        for _ in 0..(self.w * self.h / per) as i32 {
            let slot = *d.of(slots);
            let f = self.fam(slot);
            if f.is_empty() {
                continue;
            }
            let p = d.of(&f).clone();
            let (at, turn, k) = (d.within(self.whole()), d.turn(), d.f(scale.0, scale.1));
            if self.near(at).0 > keep && d.chance(like(self, at)) && self.free(at, 0.3) {
                self.put(&p, at, turn, k, |q| q.ground = true);
            }
        }
    }

    /// Кусты, валуны: стоят, занимают место.
    fn plant(&mut self, d: &mut Dice, slots: &[&'static str], count: i32, wide: f32, scale: (f32, f32), like: impl Fn(&Self, P) -> f32) {
        for _ in 0..count {
            let slot = *d.of(slots);
            let Some(p) = self.one(d, slot) else { continue };
            let k = d.f(scale.0, scale.1);
            let rad = p.size[0].max(p.size[1]) * k * wide;
            if let Some(q) = self.seek(d, rad, self.whole(), 10, &like) {
                let turn = d.turn();
                self.put(&p, q, turn, k, |_| {});
                self.busy.push((q, rad));
            }
        }
    }

    fn meadow(&mut self, d: &mut Dice) {
        let area = self.w * self.h;
        self.grove(d, &["ruin_tree"], 62.0, 3.4, (0.75, 1.0));
        // Молодые деревья проросли и внутри, где кровли давно нет.
        let young: Vec<Pick> = self.fam("ruin_tree").iter().filter(|p| p.size[0].max(p.size[1]) <= 4.0).cloned().collect();
        for _ in 0..(1.0 + self.floor_size() * 0.004 * (0.5 + self.ruin)) as i32 {
            if young.is_empty() {
                break;
            }
            if let Some(q) = self.seek(d, 1.3, self.frame, 60, |s, q| if s.indoors(q) && s.near(q).0 > 1.2 && !s.at_home(q, 1.4) && !s.kept(q) { 1.0 } else { 0.0 }) {
                let (p, turn, k) = (d.of(&young).clone(), d.turn(), d.f(0.7, 1.0));
                self.put(&p, q, turn, k, |_| {});
                self.busy.push((q, 1.1));
            }
        }
        self.plant(d, &["ruin_rock"], (area / 230.0) as i32, 0.4, (0.6, 0.9), |s, q| if s.near(q).0 > 1.4 && !s.indoors(q) { 1.0 } else { 0.0 });
        self.banks(d);
        self.plant(d, &["ruin_bush"], (area / 14.0) as i32, 0.32, (0.6, 0.95), |s, q| match s.near(q).0 {
            n if n < DRIFT || s.kept(q) => 0.0,
            n if n < 1.3 => 1.0,
            _ if s.indoors(q) => 0.08,
            _ => 0.25,
        });
        self.feet(d, &[("ruin_tuft", 1.0), ("ruin_weed", 1.0), ("ruin_long_grass", 0.75), ("ruin_fern", 0.4), ("ruin_weed", 1.0)], 0.75);
        self.scatter(d, &["ruin_tuft", "ruin_tuft", "ruin_weed", "ruin_long_grass"], 4.6, 0.6, (0.7, 1.1), |s, q| if s.kept(q) { 0.0 } else if s.indoors(q) { 0.45 } else { 1.0 });
        // Цветы — полянами одного цвета; в саду обители их больше.
        let garth: Vec<[f32; 4]> = self.plan.areas.iter().filter(|a| a.1 == Floor::Garth).map(|a| a.0.frame()).collect();
        for i in 0..(area / 220.0).ceil() as i32 {
            let slot = *d.of(&["ruin_flower_white", "ruin_flower_yellow"]);
            let f = self.fam(slot);
            let within = if i < 3 { garth.first().copied().unwrap_or(self.whole()) } else { self.whole() };
            let at = self.seek(d, 0.6, within, 30, |s, q| if s.near(q).0 > 1.0 && (i < 3 || !s.indoors(q)) { 1.0 } else { 0.0 });
            let (Some(c), false) = (at, f.is_empty()) else { continue };
            for _ in 0..22 {
                let (p, q, turn, k) = (d.of(&f).clone(), [c[0] + d.gauss(0.8), c[1] + d.gauss(0.65)], d.turn(), d.f(0.8, 1.15));
                if self.stream.windows(2).all(|w| seg(q, w[0], w[1]) > 1.4) {
                    self.put(&p, q, turn, k, |q| {
                        q.shadow = Some(false);
                        q.ground = true;
                    });
                }
            }
        }
        let tall = self.standing();
        self.climb(d, "ruin_ivy", (tall * 0.16) as i32);
        self.climb(d, "ruin_vine", (tall * 0.24) as i32);
    }

    /// Берега ручья: осока и мшистые камни у самой воды.
    fn banks(&mut self, d: &mut Dice) {
        let mut taken: Vec<P> = Vec::new();
        for w in self.stream.clone().windows(2) {
            let l = gap(w[0], w[1]).max(0.1);
            let n = [-(w[1][1] - w[0][1]) / l, (w[1][0] - w[0][0]) / l];
            for _ in 0..(l * 1.7) as i32 {
                let slot = *d.of(&["ruin_long_grass", "ruin_long_grass", "ruin_rock_small"]);
                let q = add(mix(w[0], w[1], d.f(0.0, 1.0)), n, d.sign() * d.f(1.2, 1.75));
                let f = self.fam(slot);
                if f.is_empty() || taken.iter().any(|t| gap(*t, q) < 0.55) || self.busy.iter().any(|b| gap(b.0, q) < b.1) {
                    continue;
                }
                taken.push(q);
                let (p, turn) = (d.of(&f).clone(), d.turn());
                let k = if p.size[0].max(p.size[1]) > 1.2 { d.f(0.45, 0.8) } else { 1.0 };
                self.put(&p, q, turn, k, |p| p.ground = true);
            }
        }
    }

    fn frost(&mut self, d: &mut Dice) {
        let area = self.w * self.h;
        self.skirt(d, "ruin_snow_edge", 0.95);
        self.ridges(d, "ruin_snow_heap", 13.0, (0.5, 0.85));
        self.crest(d, "ruin_snow_edge", "ruin_snow_cap");
        self.caps(d, "ruin_snow_cap", 0.35, 0.44, false);
        self.caps(d, "ruin_snow_cap", -0.1, 0.5, true);
        // Ельник островками: рядом с большой — поменьше.
        let free = if self.guest { 0.0 } else { (area - self.floor_size()).max(0.0) };
        for _ in 0..(free / 190.0).ceil() as i32 {
            let around = [-0.6, -0.6, self.w + 0.6, self.h + 0.6];
            let Some(c) = self.seek(d, 1.8, around, 80, |s, q| if s.near(q).0 < 3.2 || s.indoors(q) { 0.0 } else { s.rim(q) }) else { continue };
            let k = d.f(0.85, 1.0);
            self.tree(d, "ruin_fir_large", c, k);
            for slot in ["ruin_fir_medium", "ruin_fir_large", "ruin_fir_small", "ruin_fir_medium"].into_iter().take(d.int(1, 4) as usize) {
                let near = [c[0] - 5.0, c[1] - 5.0, c[0] + 5.0, c[1] + 5.0];
                if let Some(q) = self.seek(d, 1.2, near, 30, |s, q| if s.near(q).0 < 2.4 || s.indoors(q) { 0.0 } else { 1.0 }) {
                    let k = d.f(0.85, 1.0);
                    self.tree(d, slot, q, k);
                }
            }
        }
        for _ in 0..(free / 330.0).ceil() as i32 {
            let Some(c) = self.seek(d, 1.2, self.whole(), 60, |s, q| if s.near(q).0 < 2.6 || s.indoors(q) { 0.0 } else { 1.0 }) else { continue };
            for i in 0..d.int(2, 4) {
                let near = [c[0] - 2.8, c[1] - 2.8, c[0] + 2.8, c[1] + 2.8];
                let slot = if i == 0 { "ruin_boulder_snow" } else { "ruin_rock_snow" };
                if let Some(q) = self.seek(d, 1.0, near, 20, |s, q| if s.near(q).0 < 1.6 || s.indoors(q) { 0.0 } else { 1.0 }) {
                    let turn = d.turn();
                    self.set(d, slot, q, turn, 1.0, 1.0, |_| {});
                }
            }
        }
        if let Some(q) = self.seek(d, 1.7, self.whole(), 40, |s, q| if s.near(q).0 < 3.0 || s.indoors(q) || !s.on_map(q, 2.0) { 0.0 } else { 1.0 })
            && !self.fam("ruin_log_snow").is_empty()
        {
            let turn = d.turn();
            self.set(d, "ruin_log_snow", q, turn, 1.0, 1.6, |_| {});
        }
        self.plant(d, &["ruin_bush_snow", "ruin_plant_snow", "ruin_plant_snow"], (area / 40.0) as i32, 0.35, (0.65, 1.0), |s, q| match s.near(q).0 {
            n if n < 0.9 || s.at_home(q, 0.6) => 0.0,
            n if n < 1.6 => 0.9,
            _ => 0.4,
        });
        self.feet(d, &[("ruin_plant_snow", 0.8), ("ruin_grass_snow", 1.0), ("ruin_grass_snow", 1.0)], 0.35);
    }

    fn desert(&mut self, d: &mut Dice, spare: Spare) {
        let area = self.w * self.h;
        self.skirt(d, "ruin_sand_edge", 1.0);
        self.ridges(d, "ruin_sand_mound", 26.0, (0.6, 0.85));
        self.dunes(d);
        // Валуны по краям, с засыпанными камнями рядом.
        let free = (area - self.floor_size()).max(0.0);
        for _ in 0..(free / 240.0).ceil() as i32 {
            let Some(c) = self.seek(d, 1.2, self.whole(), 60, |s, q| if s.near(q).0 < 2.6 || s.indoors(q) || s.buried(q) { 0.0 } else { s.rim(q) }) else { continue };
            for slot in ["ruin_boulder_sand", "ruin_rock_sand", "ruin_rock_buried", "ruin_rock_sand"].into_iter().take(d.int(1, 4) as usize) {
                let near = [c[0] - 2.8, c[1] - 2.8, c[0] + 2.8, c[1] + 2.8];
                if let Some(q) = self.seek(d, 1.05, near, 20, |s, q| if s.near(q).0 < 1.8 || s.indoors(q) || s.buried(q) { 0.0 } else { 1.0 }) {
                    let turn = d.turn();
                    self.set(d, slot, q, turn, 1.0, 1.05, |_| {});
                }
            }
        }
        // Сухая трава и полынь — куртинами, а не ровным посевом.
        for i in 0..(area / 160.0).ceil() as i32 {
            let Some(c) = self.seek(d, 0.8, self.whole(), 40, |s, q| if s.near(q).0 < 1.4 || s.buried(q) { 0.0 } else if s.indoors(q) { 0.1 } else { 1.0 }) else { continue };
            for _ in 0..d.int(3, 7) {
                let q = [c[0] + d.gauss(1.5), c[1] + d.gauss(1.1)];
                let slot = if d.chance(0.5) { "ruin_grass_sand" } else { "ruin_sage" };
                let f: Vec<Pick> = self.fam(slot).iter().filter(|p| p.size[0].max(p.size[1]) <= 2.2).cloned().collect();
                if !f.is_empty() && self.near(q).0 > 0.8 && self.free(q, 0.4) {
                    let (p, turn, k) = (d.of(&f).clone(), d.turn(), d.f(0.5, 0.85));
                    self.put(&p, q, turn, k, |_| {});
                    self.busy.push((q, 0.4));
                }
            }
            // У каждой третьей — кактусы.
            for _ in 0..if i % 3 == 0 && !self.fam("ruin_cactus").is_empty() { d.int(2, 3) } else { 0 } {
                let q = [c[0] + d.gauss(1.1), c[1] + d.gauss(1.0)];
                if self.near(q).0 > 1.0 && self.free(q, 0.5) && !self.indoors(q) {
                    let (turn, k) = (d.turn(), d.f(0.8, 1.1));
                    self.set(d, "ruin_cactus", q, turn, k, 0.5, |_| {});
                }
            }
        }
        // Пальмы растут, где есть вода: у колодца лагеря или одна-две на просторе.
        let water = self.plan.items.iter().chain(&self.extra).find(|i| i.slot == "ruin_well" && !self.indoors(i.at)).map(|i| i.at);
        let within = water.map_or(self.whole(), |c| [c[0] - 4.2, c[1] - 4.2, c[0] + 4.2, c[1] + 4.2]);
        if water.is_some() || self.widest(spare, &[]).1 > 5.0 {
            for _ in 0..if water.is_some() { 3 } else { 2 } {
                if let Some(q) = self.seek(d, 1.2, within, 40, |s, q| if s.near(q).0 < 2.8 || s.indoors(q) || !s.on_map(q, 0.6) { 0.0 } else { 1.0 }) {
                    let k = d.f(0.75, 0.95);
                    self.tree(d, "ruin_palm", q, k);
                }
            }
        }
        self.feet(d, &[("ruin_sage", 0.5), ("ruin_grass_sand", 0.35)], 0.16);
    }

    /// Дюны на засыпанном углу: кучи по кромке заноса; где стена ныряет в песок — куча
    /// поверх неё, чтобы не обрывалась срезом.
    fn dunes(&mut self, d: &mut Dice) {
        let big = self.fam("ruin_sand_heap");
        if big.is_empty() {
            return;
        }
        let mut heaps = Vec::new();
        for (c, rad) in self.bury.clone() {
            // Гребнями по кромке: к середине гребня кучи выше, между гребнями — пусто.
            let ridges = (rad * 0.7).round().max(2.0);
            for i in 0..ridges as i32 {
                let (a0, out) = (TAU * (i as f32 + d.f(-0.25, 0.25)) / ridges, rad * d.f(0.68, 0.98));
                let n = d.int(1, 4);
                for j in 0..n {
                    let e = (j as f32 + 0.5) / n as f32;
                    let a = a0 + (e - 0.5) * n as f32 * 1.15 / out;
                    let q = d.by(add(c, ray(a), out), 0.12);
                    let taken = self.busy.iter().any(|b| b.1 < 3.5 && gap(b.0, q) < b.1 + 0.8);
                    if taken || self.dug(q) || self.pit.iter().any(|p| gap(*p, q) < 1.2) || self.lanes.iter().any(|l| seg(q, l.0, l.1) < 1.8) || !self.on_map(q, 0.4) {
                        continue;
                    }
                    let (p, k, turn) = (d.of(&big).clone(), d.f(0.5, 0.65) + 0.3 * (PI * e).sin(), facing(ray(a)) + 90.0 + d.gauss(14.0));
                    let turn = if p.size[0] >= p.size[1] { turn + 90.0 } else { turn };
                    self.put(&p, q, turn, k, |q| q.ground = true);
                    heaps.push((q, 1.1));
                }
            }
            self.busy.append(&mut heaps);
        }
        for r in 0..self.runs.len() {
            let (len, base) = (self.runs[r].len(), self.runs[r].base);
            let mut last = None;
            let mut t = 0.0;
            while t < len {
                let (at, way) = self.runs[r].at(t);
                let under = self.buried(at) && self.height(at, base) < 0.0 && self.plan.gaps.iter().all(|g| gap(at, g.0) >= g.1 / 2.0);
                if last == Some(!under) && !self.dug(at) {
                    let p = d.of(&big).clone();
                    let (k, turn) = (2.1 * d.f(0.9, 1.15) / p.size[0].max(p.size[1]), facing(way) + d.gauss(20.0));
                    self.put(&p, add(at, way, if under { 0.2 } else { -0.2 }), turn, k, |q| q.layer = Some(map::ABOVE_WALLS));
                }
                last = Some(under);
                t += 0.25;
            }
        }
    }
}
