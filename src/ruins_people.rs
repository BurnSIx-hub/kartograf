//! Вещи в руинах и люди при них: что осталось от хозяев (колонны, алтарь, могилы, балки
//! кровли), что принесла осада и кто приходил потом — путники с костром, искатели с лопатами.

use super::plans::{Floor, Item, Spare, side_of};
use super::*;

/// Угол, где укрылись путники: вершина, куда от неё внутрь, сколько места в помещении.
#[derive(Clone, Copy)]
pub(super) struct Home {
    at: P,
    inward: P,
    /// Насколько тесно: 1 — вся стоянка по мерке, меньше — сжата.
    tight: f32,
}

impl Site<'_> {
    /// Самый целый угол помещения; почти целый не нашёлся — стоянки в стенах нет.
    pub(super) fn settle(&mut self) {
        let Some((a, inward, h)) = self.shelter() else { return };
        let side = (a[2] - a[0]).min(a[3] - a[1]);
        if h < 0.42 || side < 3.4 {
            return;
        }
        let at = [if inward[0] > 0.0 { a[0] } else { a[2] }, if inward[1] > 0.0 { a[1] } else { a[3] }];
        self.home = Some(Home { at, inward, tight: (side / 5.0).clamp(0.74, 1.0) });
    }

    /// Точка стоянки: `u`, `v` — от угла внутрь.
    fn in_home(&self, h: Home, u: f32, v: f32) -> P {
        [h.at[0] + h.inward[0] * u * h.tight, h.at[1] + h.inward[1] * v * h.tight]
    }

    /// Место стоянки с полем `pad`.
    pub(super) fn at_home(&self, q: P, pad: f32) -> bool {
        self.home.is_some_and(|h| {
            let (u, v) = ((q[0] - h.at[0]) * h.inward[0], (q[1] - h.at[1]) * h.inward[1]);
            let far = 4.6 * h.tight + pad;
            u > -0.4 && v > -0.4 && u < far && v < far
        })
    }

    // ----- осада и пески -----

    /// Пролом: осада била туда, где перед стеной больше поля. Возвращает место и сторону врага.
    pub(super) fn breach(&mut self, d: &mut Dice, spare: Spare) -> Option<(P, P)> {
        let front = self.plan.entries.first().map(|e| side_of(e.1));
        let &(at, out) = self.plan.breaches.iter().max_by(|a, b| {
            let v = |s: P| spare[side_of(s)] - if Some(side_of(s)) == front { 6.0 } else { 0.0 };
            v(a.1).total_cmp(&v(b.1))
        })?;
        let side = [-out[1], out[0]];
        let at = add(at, side, d.f(-1.2, 1.2));
        // Било снаружи — и валилось внутрь.
        self.hits.push(Hit { at, rad: d.f(2.2, 2.7), force: 1.7, to: [-out[0], -out[1]] });
        Some((at, out))
    }

    /// Песок занёс угол здания, дальний от входа. Где он глубок — там и копали.
    pub(super) fn sandfall(&mut self, d: &mut Dice, spare: Spare) {
        let f = self.frame;
        let (w, h) = (f[2] - f[0], f[3] - f[1]);
        let size = w.min(h);
        let door = self.plan.entries.first().map_or([0.0, 0.0], |e| e.0);
        let siege = self.siege.map(|s| s.0);
        let mut best: Option<(f32, P, P)> = None;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let c = [if sx < 0.0 { f[0] } else { f[2] }, if sy < 0.0 { f[1] } else { f[3] }];
            // Угол рамки бывает пустым: заносит угол стен.
            let Some(s) = self.spots.iter().filter(|s| s.th > THIN).min_by(|a, b| gap(a.at, c).total_cmp(&gap(b.at, c))) else { return };
            let score = gap(s.at, door) + siege.map_or(0.0, |b| gap(s.at, b) * 0.4) - gap(s.at, c) * 0.8 + d.f(0.0, 3.0);
            // Рядом нужно поле: дюне — лечь, искателям — встать лагерем.
            let room = |i: usize| spare[i].min(9.0);
            let score = score + room(if sx < 0.0 { 0 } else { 2 }) + room(if sy < 0.0 { 1 } else { 3 });
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, s.at, [sx, sy]));
            }
        }
        let Some((_, corner, out)) = best else { return };
        let rad = (size * 0.4).clamp(2.2, 7.4) * d.f(0.9, 1.05);
        let c = add(corner, out, rad * 0.2);
        self.bury.push((c, rad));
        if rad > 4.6 {
            // Раскоп — на самом углу: по нему искатели и поняли, что под песком здание.
            let at = add(corner, out, rad * 0.04);
            let size = [d.f(2.9, 3.5), d.f(2.7, 3.2)];
            // У края карты — чуть в глубину, целиком на карте.
            let inside = |v: f32, r: f32, all: f32| if all > 2.0 * r + 2.0 { v.clamp(r + 1.0, all - r - 1.0) } else { v };
            let at = [inside(at[0], size[0], self.w), inside(at[1], size[1], self.h)];
            self.pit = blob(d, at, size, 16, 0.13);
            let (w, h) = (self.w, self.h);
            self.pit.iter_mut().for_each(|q| *q = [q[0].clamp(0.6, w - 0.6), q[1].clamp(0.6, h - 0.6)]);
        }
    }

    // ----- что осталось от хозяев -----

    pub(super) fn furnish(&mut self, d: &mut Dice) {
        if let Some(h) = self.home {
            let c = self.in_home(h, 2.3, 2.2);
            self.busy.push((c, 2.5 * h.tight));
        }
        self.pillars(d);
        for i in 0..self.plan.items.len() {
            let Item { slot, at, face, claim } = self.plan.items[i];
            // Под завалом и под песком вещи не видно.
            let hit = self.hits.iter().map(|h| gap(h.at, at) / h.rad).fold(9.0, f32::min);
            if self.buried(at) || hit < 0.5 || !self.on_map(at, 0.2) {
                continue;
            }
            // Алтарь, за который не зайти, — глухой угол: такой не ставится.
            if slot == "ruin_altar" && self.corks(at, 0.7) {
                continue;
            }
            let (scale, tilt) = if slot == "ruin_urn" { (1.2, d.turn()) } else { (1.0, d.gauss(2.0)) };
            self.set(d, slot, at, facing(face) + tilt, scale, claim, |_| {});
        }
        self.tombs(d);
        self.timbers(d);
        // В сухом бассейне — тот, кто шёл сюда за водой.
        if self.place == RuinPlace::Desert
            && let Some(r) = self.plan.areas.iter().find(|a| a.1 == Floor::Basin).map(|a| a.0.frame())
        {
            let c = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
            if !self.buried(c) {
                let (q, turn) = (d.by(c, 0.3), d.turn());
                self.set(d, "ruin_camel", q, turn, 1.0, 1.4, |_| {});
            }
        }
    }

    /// Колонны: у пролома рухнули от удара, прочие стоят; стволы не лежат на стенах.
    fn pillars(&mut self, d: &mut Dice) {
        let all: Vec<(P, bool, bool)> = self.plan.columns.iter().map(|c| (c.at, c.big, c.arcade)).collect();
        let drums = self.fam("ruin_drum");
        let long: Vec<&Pick> = drums.iter().filter(|p| p.size[1] >= 2.5).collect();
        let short: Vec<&Pick> = drums.iter().filter(|p| p.size[1] < 2.5).collect();
        for &(at, big, arcade) in &all {
            if self.bury.iter().any(|b| gap(at, b.0) < b.1 * 0.95) && !self.dug(at) {
                continue;
            }
            if arcade {
                if self.height(at, 0.5) > LOW {
                    self.set(d, "ruin_column", at, 0.0, 1.0, 0.0, |q| q.layer = Some(map::ABOVE_WALLS));
                }
                continue;
            }
            let near = self.hits.iter().min_by(|a, b| (gap(at, a.at) / a.rad).total_cmp(&(gap(at, b.at) / b.rad))).cloned();
            let (from, close) = near.map_or((add(at, d.within([-1.0, -1.0, 1.0, 1.0]), 1.0), 9.0), |h| (h.at, gap(at, h.at) / h.rad));
            self.busy.push((at, 0.55));
            if close > 1.35 && !d.chance(0.3 * self.ruin) {
                self.set(d, if big { "ruin_column" } else { "ruin_column_slim" }, at, 0.0, 1.0, 0.0, |_| {});
                continue;
            }
            let (turn, size) = (d.f(0.0, 90.0), if big { 0.85 } else { 0.8 });
            self.set(d, "ruin_stub", at, turn, size, 0.0, |_| {});
            // Ствол лёг от удара; занято — рядом с этой стороной.
            let a0 = (at[1] - from[1]).atan2(at[0] - from[0]);
            let clear = |s: &Self, a: f32| {
                [1.0, 1.8, 2.6, 3.4, 4.2].iter().all(|&k| {
                    let q = add(at, ray(a), k);
                    s.near(q).0 > 0.8 && !s.at_home(q, 0.3) && all.iter().all(|c| c.0 == at || gap(c.0, q) > 0.68) && s.plan.items.iter().all(|i| gap(i.at, q) > i.claim + 0.4) && s.busy.iter().all(|b| b.0 == at || gap(b.0, q) > b.1 * 0.9)
                })
            };
            let Some(a) = [0.0, 0.2, -0.2, 0.4, -0.4, 0.6, -0.6, 0.85, -0.85, 1.1, -1.1, 1.4, -1.4, 1.9, -1.9, 2.5, -2.5].iter().map(|e| a0 + e).find(|&a| clear(self, a)) else { continue };
            for (from, off) in [(&long, 1.9), (&short, 3.6)] {
                if from.is_empty() || !big && off > 2.0 && d.chance(0.4) {
                    continue;
                }
                let (p, q) = ((*d.of(from)).clone(), add(at, ray(a), off));
                let rot = a.to_degrees() + 90.0 + d.gauss(4.0);
                self.put(&p, q, rot, 1.0, |_| {});
                self.busy.push((q, 0.8));
            }
        }
    }

    /// Ряды могил: камень в головах, перед ним холмик.
    fn tombs(&mut self, d: &mut Dice) {
        let Some((r, face)) = self.plan.graves.as_ref().map(|g| (g.area, g.face)) else { return };
        let mound = self.mat(match self.place { RuinPlace::Meadow => "ruin_dirt", RuinPlace::Snow => "ruin_snow_rocky", RuinPlace::Desert => "ruin_sand_b" }, "");
        let along = [-face[1], face[0]];
        let c = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
        let half = |v: P| ((r[2] - r[0]) * v[0].abs() + (r[3] - r[1]) * v[1].abs()) / 2.0;
        let (deep, wide) = (half(face), half(along));
        let (rows, cols) = (((deep * 2.0 + 0.7) / 1.95) as i32, ((wide * 2.0) / 1.35) as i32);
        for j in 0..rows.max(1) {
            for i in 0..cols {
                let q = add(add(c, face, 0.3 - deep + 1.95 * j as f32), along, 0.7 - wide + 1.35 * i as f32);
                let q = d.by(q, 0.12);
                if d.chance(0.14) || self.buried(q) || self.hits.iter().any(|h| gap(h.at, q) < h.rad * 0.45) || !self.free(q, 0.4) || !self.clear(q, 0.15) {
                    continue;
                }
                let grave = add(q, face, 0.85);
                let size = if face[0].abs() > 0.5 { [0.8, 0.45] } else { [0.45, 0.8] };
                let form = plans::Form::Poly(blob(d, grave, size, 11, 0.2));
                self.paint(mound, &form, 0.6);
                let tilt = d.gauss(8.0);
                self.set(d, "ruin_tomb", q, facing(face) + tilt, 1.0, 0.0, |_| {});
                self.busy.push((add(q, face, 0.5), 0.8));
            }
        }
    }

    /// Балки и доски кровли — там, где она была.
    fn timbers(&mut self, d: &mut Dice) {
        let debris = if self.place == RuinPlace::Snow { "ruin_debris_snow" } else { "ruin_debris" };
        let rooms: Vec<[f32; 4]> = self.plan.rooms.iter().filter(|r| r.roofed).map(|r| r.area).collect();
        for a in rooms {
            let (w, h) = (a[2] - a[0], a[3] - a[1]);
            let want = (w * h / 34.0 * (0.6 + self.ruin)).ceil() as i32;
            for _ in 0..want {
                for _ in 0..30 {
                    let (q, turn) = (d.within(a), d.f(0.0, 180.0));
                    let k = (w.min(h) * 0.24).min(0.9);
                    let dir = ray(turn.to_radians());
                    let ends = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|t| add(q, dir, t * k));
                    if k < 0.45 || !ends.iter().all(|e| e[0] > a[0] && e[1] > a[1] && e[0] < a[2] && e[1] < a[3] && self.free(*e, 0.3)) || self.buried(q) || self.dug(q) {
                        continue;
                    }
                    let f = self.fam("ruin_beam");
                    if f.is_empty() {
                        break;
                    }
                    let p = d.of(&f).clone();
                    self.put(&p, q, turn, k, |_| {});
                    self.busy.extend(ends.map(|e| (e, 0.45)));
                    break;
                }
            }
        }
        // Навес лёг целиком: доски вдоль стены и балки поверх.
        let Some(r) = self.plan.shed else { return };
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let long = w > h;
        let n = (w.max(h) / 2.1).round().max(1.0);
        for i in 0..n as i32 {
            let k = (i as f32 + 0.5) / n;
            let q = if long { [r[0] + w * k, (r[1] + r[3]) / 2.0] } else { [(r[0] + r[2]) / 2.0, r[1] + h * k] };
            if self.buried(q) || !self.free(q, 0.6) {
                continue;
            }
            let f: Vec<Pick> = self.fam(debris).iter().filter(|p| (1.5..=3.2).contains(&p.size[0].max(p.size[1]))).cloned().collect();
            if !f.is_empty() {
                let (p, at, turn) = (d.of(&f).clone(), d.by(q, 0.2), d.turn());
                self.put(&p, at, turn, 1.0, |_| {});
            }
            let beams = self.fam("ruin_beam");
            if !beams.is_empty() && d.chance(0.75) {
                let (p, at, turn) = (d.of(&beams).clone(), d.by(q, 0.35), if long { 0.0 } else { 90.0 } + d.gauss(28.0));
                self.put(&p, at, turn, 0.7, |_| {});
            }
            self.busy.push((q, 1.2));
        }
    }

    // ----- кто был после -----

    pub(super) fn people(&mut self, d: &mut Dice, spare: Spare) {
        self.hearth(d);
        self.battle(d);
        self.seekers(d, spare);
        if self.place == RuinPlace::Snow {
            self.fishing(d);
            let tracks = self.fam("ruin_tracks");
            for line in std::iter::once(self.road.clone()).chain(self.trails.clone()) {
                if tracks.is_empty() || line.len() < 2 {
                    continue;
                }
                let run = Run::new(line, 1.0, 1.0);
                let mut t = 0.6;
                while t < run.len() {
                    let (at, way) = run.at(t);
                    let (p, q) = (d.of(&tracks).clone(), [at[0] + d.gauss(0.12), at[1] + d.gauss(0.1)]);
                    self.put(&p, q, facing([-way[0], -way[1]]), 1.0, |q| {
                        q.shadow = Some(false);
                        q.ground = true;
                    });
                    t += 1.25;
                }
            }
        }
    }

    /// Стоянка в уцелевшем углу: костёр, две лежанки головой к стене, дрова, мешок.
    fn hearth(&mut self, d: &mut Dice) {
        let Some(h) = self.home else { return };
        let small = h.tight < 0.8;
        let fire = self.in_home(h, 2.5, 2.4);
        self.set(d, "ruin_fire", fire, 0.0, 1.0, 0.6, |_| {});
        // Лежанка вдоль стены и вторая — по другую сторону огня, ногами к нему.
        let (a, ra) = (self.in_home(h, 1.9, 0.75), 90.0 + d.gauss(4.0));
        self.set(d, "ruin_bedroll", a, ra, 1.0, 0.0, |_| {});
        if !small {
            let (b, rb) = (self.in_home(h, 4.0, 1.5), d.gauss(6.0));
            self.set(d, "ruin_bedroll_other", b, rb, 1.0, 0.0, |_| {});
        }
        let (q, r) = (self.in_home(h, 0.75, 2.3), d.gauss(8.0));
        if !self.fam("ruin_firewood").is_empty() && self.clear(q, 0.4) {
            self.set(d, "ruin_firewood", q, r, 1.0, 0.0, |_| {});
        }
        let (q, r) = (self.in_home(h, 3.7, 3.5), d.turn());
        self.set(d, "ruin_backpack", q, r, 1.0, 0.0, |_| {});
    }

    /// Следы осады у пролома: камнемёт в поле, ядра, стрелы, павшие, баллиста во дворе.
    fn battle(&mut self, d: &mut Dice) {
        let Some((at, out)) = self.siege else { return };
        let side = [-out[1], out[0]];
        let inward = [-out[0], -out[1]];
        // Камнемёт стреляет от верха картинки: лицом — от стены.
        for far in [6.6, 5.6, 4.8] {
            let q = add(at, out, far);
            if self.on_map(q, 1.6) && self.free(q, 1.5) && !self.fam("ruin_catapult").is_empty() {
                let turn = facing(out) + d.gauss(4.0);
                self.set(d, "ruin_catapult", q, turn, 1.0, 2.3, |_| {});
                let heap = add(add(q, side, d.sign() * 3.0), out, 0.4);
                for o in [[-0.5, -0.3], [0.2, -0.1], [-0.2, 0.4], [0.6, 0.5]] {
                    let turn = d.turn();
                    self.set(d, "ruin_ammo", add(heap, o, 1.0), turn, 1.0, 0.0, |_| {});
                }
                self.busy.push((heap, 0.9));
                break;
            }
        }
        // Ядра, что долетели.
        for (a, b) in [(-3.0, 1.2), (-5.8, -0.8), (2.2, -1.3), (-2.6, -2.8)] {
            let q = d.by(add(add(at, out, a), side, b), 0.4);
            if self.free(q, 0.4) && self.near(q).0 > 0.9 {
                let turn = d.turn();
                self.set(d, "ruin_ammo", q, turn, 1.0, 0.4, |_| {});
            }
        }
        for (a, b) in [(2.2, -2.8), (3.0, 1.7), (2.0, 3.5), (-3.2, -4.0)] {
            let (q, turn) = (add(add(at, out, a), side, b), d.turn());
            if self.near(q).0 > 0.9 && self.free(q, 0.3) && self.on_map(q, 1.6) && !self.fam("ruin_arrows").is_empty() {
                self.set(d, "ruin_arrows", q, turn, 1.0, 0.0, |_| {});
            }
        }
        let bones = if self.place == RuinPlace::Desert { "ruin_bones_old" } else { "ruin_bones" };
        for (a, b) in [(2.3, 0.6), (-3.6, 0.9), (-7.0, 2.4)] {
            let q = d.by(add(add(at, out, a), side, b), 0.3);
            if self.near(q).0 < 1.1 || !self.free(q, 0.8) || self.at_home(q, 0.5) || self.fam(bones).is_empty() {
                continue;
            }
            let turn = d.turn();
            self.set(d, bones, q, turn, 0.5, 1.0, |_| {});
            // Щит и клинок отлетели в разные стороны.
            let a = d.f(0.0, TAU);
            for (slot, k, e) in [("ruin_shield", 1.3, 0.0), ("ruin_weapon", 1.4, 2.4)] {
                let (p, turn) = (add(q, ray(a + e), k), d.turn());
                if self.near(p).0 > 0.8 && self.clear(p, 0.3) {
                    self.set(d, slot, p, turn, 1.0, 0.5, |_| {});
                }
            }
        }
        // Баллиста целит в пролом.
        for far in [7.4, 6.4, 8.6] {
            let q = add(add(at, inward, far), side, d.f(-1.0, 1.0));
            if self.indoors(q) && self.near(q).0 > 1.7 && self.free(q, 1.4) && !self.corks(q, 1.1) && !self.fam("ruin_ballista").is_empty() {
                let turn = facing([q[0] - at[0], q[1] - at[1]]);
                self.set(d, "ruin_ballista", q, turn, 1.0, 1.4, |_| {});
                break;
            }
        }
        // Обоз, что не доехал: телега и бочки у стены двора.
        let snow = self.place == RuinPlace::Snow;
        if snow && let Some(q) = self.seek(d, 1.6, self.frame, 60, |s, q| if s.indoors(q) && s.near(q).0 > 1.7 && !s.at_home(q, 1.0) && !s.corks(q, 1.1) { 1.0 } else { 0.0 }) {
            let turn = d.turn();
            self.set(d, "ruin_cart_snow", q, turn, 1.0, 1.7, |_| {});
            for slot in ["ruin_barrel_snow", "ruin_barrel_snow", "ruin_box_snow", "ruin_barrel_broken"] {
                let near = [q[0] - 3.4, q[1] - 3.4, q[0] + 3.4, q[1] + 3.4];
                if let Some(q) = self.seek(d, 0.45, near, 20, |s, q| if s.indoors(q) && s.near(q).0 > 0.95 && !s.corks(q, 0.4) { 1.0 } else { 0.0 }) {
                    let turn = d.turn();
                    self.set(d, slot, q, turn, 1.0, 0.45, |_| {});
                }
            }
        }
    }

    /// Лунка на пруду и сани на берегу.
    fn fishing(&mut self, d: &mut Dice) {
        let Some((c, rad)) = self.pond else { return };
        // Тропа к лунке; не вышла — лунка с той стороны, где здание.
        let f = self.frame;
        let home = [(f[0] + f[2]) / 2.0, (f[1] + f[3]) / 2.0];
        let shore = self.trails.iter().filter_map(|t| t.last()).copied().find(|s| gap(*s, c) < rad).or_else(|| Some(mix(c, home, rad * 0.55 / gap(c, home).max(0.1))));
        let hole = shore.map_or(c, |s| mix(s, c, 0.45));
        self.set(d, "ruin_hole", hole, 0.0, 1.0, 1.1, |q| {
            q.shadow = Some(false);
            q.ground = true;
        });
        for _ in 0..3 {
            let (q, turn) = (add(c, ray(d.f(0.0, TAU)), rad * d.f(0.35, 0.65)), d.turn());
            if gap(q, hole) > 1.6 && !self.fam("ruin_crack").is_empty() {
                self.set(d, "ruin_crack", q, turn, 1.0, 0.0, |q| {
                    q.shadow = Some(false);
                    q.ground = true;
                });
            }
        }
        if let Some(s) = shore {
            let a = (s[1] - c[1]).atan2(s[0] - c[0]);
            for e in [0.55, -0.55, 0.9, -0.9, 1.3, -1.3, 1.7, -1.7] {
                let q = add(c, ray(a + e), rad + 1.9);
                if self.on_map(q, 1.0) && self.clear(q, 0.9) && self.near(q).0 > 1.4 && self.lanes.iter().all(|l| seg(q, l.0, l.1) > 1.0) && !self.fam("ruin_sled").is_empty() {
                    let turn = facing(ray(a)) + d.gauss(15.0);
                    self.set(d, "ruin_sled", q, turn, 1.0, 1.3, |_| {});
                    break;
                }
            }
        }
    }

    /// Искатели: в раскопе лопаты и лестница, поодаль шатры, колодец, ящики; от лагеря тропа.
    fn seekers(&mut self, d: &mut Dice, spare: Spare) {
        if self.pit.is_empty() {
            return;
        }
        let n = self.pit.len();
        let c = self.pit.iter().fold([0.0, 0.0], |c, q| [c[0] + q[0] / n as f32, c[1] + q[1] / n as f32]);
        // Лагерь — на свободном месте у раскопа, снаружи и не на дороге.
        let front = self.plan.entries.first().map(|e| side_of(e.1));
        let mut camp = None;
        for wide in [3.6, 2.6] {
            for _ in 0..400 {
                let q = add(c, ray(d.f(0.0, TAU)), d.f(6.5, 15.0));
                if self.on_map(q, wide) && self.near(q).0 > wide && !self.indoors(q) && !self.buried(q) && self.free(q, wide) {
                    camp = Some((q, wide));
                    break;
                }
            }
            if camp.is_some() {
                break;
            }
        }
        // Кто копал — и бросил инструмент; стенки раскопа и стены не заняты.
        let floor = |s: &Self, d: &mut Dice, rad: f32| (0..60).map(|_| add(c, [d.f(-2.4, 2.4), d.f(-2.2, 2.2)], 1.0)).find(|&q| s.dug(q) && s.near(q).0 > rad && s.pit.iter().all(|p| gap(*p, q) > rad) && s.free(q, 0.4) && s.clear(q, 0.35));
        for (slot, rad) in [("ruin_shovel", 0.8), ("ruin_pick", 0.8), ("ruin_basket", 0.8), ("ruin_shovel", 0.8)] {
            if let Some(q) = floor(self, d, rad) {
                let turn = d.turn();
                self.set(d, slot, q, turn, 1.0, 0.5, |_| {});
            }
        }
        let toward = camp.map_or(self.beside_pit(c, front, spare), |k| k.0);
        // Лестница и тачка — со стороны лагеря, где нет стены.
        let a0 = (toward[1] - c[1]).atan2(toward[0] - c[0]);
        let edge = |s: &Self, a: f32| (0..60).map(|i| add(c, ray(a), i as f32 * 0.1)).find(|q| !s.dug(*q));
        for e in [0.0, 0.35, -0.35, 0.7, -0.7, 1.05, -1.05, 1.5, -1.5] {
            let Some(q) = edge(self, a0 + e) else { continue };
            if self.near(q).0 < 1.2 || !self.on_map(q, 0.6) {
                continue;
            }
            let v = ray(a0 + e);
            if !self.fam("ruin_ladder").is_empty() {
                // Что бросили у самой лестницы — убрать: на неё и встают.
                let foot = add(q, v, -0.25);
                let tools = [self.fam("ruin_shovel"), self.fam("ruin_pick"), self.fam("ruin_basket")];
                self.m.props.retain(|p| gap(p.pos, foot) > 1.3 || !tools.iter().flat_map(|f| f.iter()).any(|t| t.key == p.asset));
                self.set(d, "ruin_ladder", foot, facing(v), 1.0, 0.8, |_| {});
            }
            let (b, turn) = (add(add(q, v, 1.5), [-v[1], v[0]], 1.3), d.turn());
            if self.near(b).0 > 1.2 && self.on_map(b, 1.2) && !self.fam("ruin_barrow").is_empty() {
                self.set(d, "ruin_barrow", b, turn, 1.0, 0.9, |_| {});
            }
            if let Some((k, _)) = camp {
                let from = add(q, v, 0.6);
                let line = vec![from, d.by(mix(from, k, 0.5), 0.5), k];
                if line.windows(2).all(|w| self.spots.iter().all(|s| seg(s.at, w[0], w[1]) > 0.8)) {
                    let mat = self.mat("ruin_sand_b", "");
                    self.strip(line.clone(), mat, 1.1, 0.85, 0.7);
                    self.lane(&line[..2], 0.6);
                }
            }
            break;
        }
        self.busy.push((c, 3.6));
        let Some((k, wide)) = camp else { return };
        self.set(d, "ruin_fire_cold", k, 0.0, 1.0, 0.7, |_| {});
        let ring: Vec<(&'static str, f32, f32)> = if wide > 3.0 { vec![("ruin_tent", 2.9, 1.7), ("ruin_tent", 2.7, 1.5), ("ruin_well", 3.4, 1.3), ("ruin_crate", 2.2, 1.0)] } else { vec![("ruin_tent", 2.3, 1.4), ("ruin_crate", 1.9, 1.0)] };
        for (slot, far, rad) in ring {
            if slot == "ruin_tent" && self.fam(slot).is_empty() {
                continue;
            }
            for _ in 0..40 {
                let a = d.f(0.0, TAU);
                let q = add(k, ray(a), far);
                if !self.on_map(q, rad + 0.1) || self.near(q).0 < rad + 0.6 || !self.free(q, rad) || !self.clear(q, rad * 0.9) {
                    continue;
                }
                // Шатёр — пологом к огню.
                let turn = if slot == "ruin_tent" { facing([k[0] - q[0], k[1] - q[1]]) + d.gauss(6.0) } else { d.gauss(8.0) };
                self.set(d, slot, q, turn, 1.0, rad, |_| {});
                if slot == "ruin_crate" {
                    for o in [[0.95, 0.25], [0.35, 1.0]] {
                        let turn = d.gauss(9.0);
                        if self.on_map(add(q, o, 1.0), 1.1) {
                            self.set(d, slot, add(q, o, 1.0), turn, 1.0, 0.6, |_| {});
                        }
                    }
                }
                if slot == "ruin_well" {
                    self.extra.push(Item { slot, at: q, face: [0.0, 1.0], claim: rad });
                    // Ведро — с той стороны колодца, где карта не кончается.
                    let (turn, by) = (d.turn(), if q[0] + 2.1 < self.w { 1.35 } else { -1.35 });
                    self.set(d, "ruin_bucket", add(q, [by, 0.7], 1.0), turn, 1.0, 0.4, |_| {});
                }
                break;
            }
        }
    }

    /// Куда от раскопа идти наружу, если лагеря нет.
    fn beside_pit(&self, c: P, front: Option<usize>, spare: Spare) -> P {
        let side = (0..4).filter(|i| Some(*i) != front).max_by(|a, b| spare[*a].total_cmp(&spare[*b])).unwrap_or(3);
        add(c, [[-1.0, 0.0], [0.0, -1.0], [1.0, 0.0], [0.0, 1.0]][side], 8.0)
    }

    /// Предметы, о которых просит план: у стоянки, у входа или где есть место.
    pub(super) fn asked(&mut self, d: &mut Dice, names: &[String], warn: &mut Vec<String>) {
        let c = self.home.map_or_else(|| self.plan.entries.first().map_or([self.w / 2.0, self.h / 2.0], |e| e.0), |h| h.at);
        for name in names {
            let Some(id) = plan::object_id(name) else { continue };
            let p = asset(id);
            let rad = p.size[0].max(p.size[1]) / 2.0;
            let at = [6.0, 12.0, 60.0].into_iter().find_map(|far| self.seek(d, rad, [c[0] - far, c[1] - far, c[0] + far, c[1] + far], 160, |s, q| if s.on_map(q, rad) && s.near(q).0 > rad + 0.5 && !s.buried(q) { 1.0 } else { 0.0 }));
            let Some(q) = at else {
                warn.push(format!("руины: объект «{}» не поместился", library::label(&key(id))));
                continue;
            };
            let k = natural(&p, 1.0);
            self.put(&p, q, 0.0, k, |_| {});
            self.busy.push((q, rad));
        }
    }
}
