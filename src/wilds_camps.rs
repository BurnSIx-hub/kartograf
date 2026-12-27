//! Лагеря: у каждого хозяина свой. Путники встали на ночь у повозки, охотники разделывают добычу,
//! торговцы сдвинули возы, разбойники сидят на награбленном, солдаты окопались и поставили шатры
//! рядами, гоблины свалили всё в кучу вокруг тотема.
//!
//! Вещи стоят не поодиночке, а уголками ([`Bit`]): палатка со спальниками и мешком у входа, кухня,
//! коновязь, плац. Уголок примеряется к земле целиком и встаёт туда, где из него помещается больше.

use super::*;
use crate::plan::Host;

/// Навес на столбах: в него заходят с любой стороны.
const ROUND: u8 = 4;

/// Вещь уголка.
#[derive(Clone, Copy)]
struct Bit {
    slot: &'static str,
    /// Где она: вправо и вперёд от середины уголка; вперёд — к костру.
    at: P,
    /// Поворот от «низом картинки вперёд».
    turn: f32,
    scale: f32,
    how: How,
    /// Без неё уголка нет.
    key: bool,
    /// Лежит на другой вещи уголка или внутри неё: сама места не занимает и без неё не ставится.
    on: Option<&'static str>,
    /// Вход в палатку: сторона картинки, как у [`Prop::open`].
    open: Option<u8>,
}

fn bit(slot: &'static str, x: f32, y: f32) -> Bit {
    Bit { slot, at: [x, y], turn: 0.0, scale: 1.0, how: How::Firm, key: false, on: None, open: None }
}

impl Bit {
    fn turn(self, turn: f32) -> Self {
        Self { turn, ..self }
    }
    fn scale(self, scale: f32) -> Self {
        Self { scale, ..self }
    }
    fn flat(self) -> Self {
        Self { how: How::Flat, ..self }
    }
    fn there(self) -> Self {
        Self { how: How::There, ..self }
    }
    fn key(self) -> Self {
        Self { key: true, ..self }
    }
    fn on(self, slot: &'static str) -> Self {
        Self { on: Some(slot), ..self }
    }
    fn open(self, side: u8) -> Self {
        Self { open: Some(side), ..self }
    }
}

/// Где вещь уголка встала бы: место, поворот, чем занята земля и свободный пятачок перед входом.
struct Stand {
    at: P,
    rot: f32,
    quad: Quad,
    porch: Option<Quad>,
}

/// Палатка входом к костру и то, что в ней: в Foundry полог гаснет, и видно, как там живут.
fn tent(slot: &'static str, bed: &'static str) -> Vec<Bit> {
    let mut v = match slot {
        "camp_tent" => vec![bit(bed, -0.42, 0.0).scale(0.8), bit(bed, 0.42, 0.05).scale(0.8)],
        "camp_tent_long" => vec![bit(bed, -0.42, -0.05).scale(0.85), bit(bed, 0.42, 0.0).scale(0.85), bit("camp_backpack", 0.0, -0.85).scale(0.5)],
        _ => vec![
            bit("camp_fur", 0.0, 0.1).scale(0.9),
            bit(bed, -0.85, -0.5).scale(0.9),
            bit(bed, 0.85, -0.5).scale(0.9),
            bit("camp_lantern", 0.0, -1.0).scale(0.45),
            bit("camp_backpack", -0.75, 0.75).scale(0.5),
            bit("camp_clothes", 0.8, 0.75).scale(0.6),
        ],
    };
    v.iter_mut().for_each(|b| b.on = Some(slot));
    v.push(bit(slot, 0.0, 0.0).key().open(2));
    v
}

/// Кострище: у паков есть большое, в каменном кругу.
fn pit() -> &'static str {
    if asset("camp_fire_big").own { "camp_fire_big" } else { "ruin_fire" }
}

fn pit_scale() -> f32 {
    if pit() == "ruin_fire" { 1.1 } else { 0.85 }
}

fn with(mut a: Vec<Bit>, b: &[Bit]) -> Vec<Bit> {
    a.extend_from_slice(b);
    a
}

impl Stage<'_> {
    /// Картинка под слот: ткань у лагеря одного цвета.
    fn cloth(&mut self, slot: &str) -> Pick {
        if self.neat && slot == "camp_tent" {
            if self.drill.is_none() {
                self.drill = Some(self.toned(slot));
            }
            return self.drill.clone().unwrap_or_else(|| pick_of(slot));
        }
        self.toned(slot)
    }

    fn toned(&self, slot: &str) -> Pick {
        match self.tones.iter().find(|t| slot.starts_with(t.0)) {
            Some((_, tone)) => asset_toned(slot, tone),
            None => pick_of(slot),
        }
    }

    /// Места, где примерить уголок: на луче `a` ± `spread` от `c`, лицом к нему.
    fn spots(&mut self, c: P, r: (f32, f32), a: f32, spread: f32) -> Vec<(P, P)> {
        (0..40)
            .map(|i| {
                let k = i as f32 / 39.0;
                let way = a + self.d.f(-spread, spread) * (0.1 + 0.9 * k);
                let face = way + PI + self.d.gauss(if self.neat { 0.0 } else { 0.1 });
                (add(c, ray(way), self.d.f(r.0, r.1)), ray(face))
            })
            .collect()
    }

    /// Ровно в `at`, лицом в `face`; занято — до `by` клеток в сторону.
    fn spot(&mut self, at: P, face: P, by: f32) -> Vec<(P, P)> {
        (0..24).map(|i| (add(at, ray(self.d.f(0.0, TAU)), by * i as f32 / 23.0), face)).collect()
    }

    /// Уголок у костра `c`, к нему — вытоптанная тропка.
    fn corner(&mut self, c: P, r: (f32, f32), a: f32, spread: f32, bits: &[Bit]) -> Option<(P, P)> {
        // Не там, где задумано, так где найдётся: без кухни или клетки лагерь чужой.
        let got = [spread, 1.3, PI].into_iter().find_map(|spread| {
            let spots = self.spots(c, r, a, spread);
            self.nook(&spots, bits)
        })?;
        self.tread(add(c, [got.0[0] - c[0], got.0[1] - c[1]], 0.35), got.0);
        Some(got)
    }

    /// Поставить уголок на лучшее из мест.
    fn nook(&mut self, spots: &[(P, P)], bits: &[Bit]) -> Option<(P, P)> {
        let picks: Vec<Option<Pick>> = bits.iter().map(|b| (!missing(b.slot)).then(|| self.cloth(b.slot))).collect();
        if bits.iter().zip(&picks).any(|(b, p)| b.key && p.is_none()) {
            return None;
        }
        let whole = picks.iter().flatten().count();
        let mut best: Option<(usize, Vec<Option<Stand>>, (P, P))> = None;
        for &(o, f) in spots {
            let Some(set) = self.trial(o, f, bits, &picks) else { continue };
            let n = set.iter().flatten().count();
            if best.as_ref().is_none_or(|b| n > b.0) {
                best = Some((n, set, (o, f)));
            }
            if n == whole {
                break;
            }
        }
        let (_, set, spot) = best?;
        for ((b, pick), stand) in bits.iter().zip(&picks).zip(set) {
            let (Some(pick), Some(s)) = (pick, stand) else { continue };
            drop_as(self.m, b.slot, pick, s.at, s.rot, b.scale);
            if let Some(q) = self.m.props.last_mut() {
                q.open = b.open;
                q.ground |= b.how == How::Flat && b.on.is_none();
            }
            if b.on.is_none() && b.how != How::Flat {
                self.taken.push(s.quad);
            }
            self.taken.extend(s.porch);
        }
        Some(spot)
    }

    /// Как уголок лёг бы в `o` лицом в `f`; `None` — главной вещи тут не встать.
    fn trial(&mut self, o: P, f: P, bits: &[Bit], picks: &[Option<Pick>]) -> Option<Vec<Option<Stand>>> {
        // Левша или правша: уголки не должны быть одинаковы.
        let hand = if self.neat { 1.0 } else { self.d.sign() };
        let u = [f[1] * hand, -f[0] * hand];
        let local = |a: P| [u[0] * a[0] + f[0] * a[1], u[1] * a[0] + f[1] * a[1]];
        let mut set: Vec<Option<Stand>> = bits.iter().map(|_| None).collect();
        let mut held: Vec<Quad> = Vec::new();
        for (k, (b, pick)) in bits.iter().zip(picks).enumerate() {
            let Some(pick) = pick.as_ref().filter(|_| b.on.is_none()) else { continue };
            let sway = if self.neat || b.key { 0.0 } else { 1.0 };
            let rot = facing(f) + b.turn * hand + self.d.gauss(5.0 * sway) + pick.turn;
            let shape = staging::outline(pick, b.slot, rot, b.scale).0;
            let away = b.at[0].hypot(b.at[1]).max(0.1);
            // Тесно — чуть дальше от середины уголка.
            for push in [0.0, 0.2, 0.45] {
                let l = local([b.at[0] * (1.0 + push / away), b.at[1] * (1.0 + push / away)]);
                let at = [o[0] + l[0] + self.d.f(-0.05, 0.05) * sway, o[1] + l[1] + self.d.f(-0.05, 0.05) * sway];
                let quad = shape.map(|c| [at[0] + c[0], at[1] + c[1]]);
                let porch = b.open.filter(|s| *s < ROUND).map(|side| porch(at, &quad, rot, side));
                let flat = b.how == How::Flat;
                let clear = |q: &Quad| held.iter().all(|h| apart(h, q));
                let inside = self.yard.is_none_or(|(o, r)| quad.iter().all(|q| gap(*q, o) < r));
                // Плоское ложится под своё, но не поверх чужой палатки.
                let over = flat && !self.taken.iter().all(|t| apart(t, &quad));
                let ok = inside && !over && self.fits(&quad, b.how) && (flat || clear(&quad)) && porch.as_ref().is_none_or(|p| clear(p) && self.taken.iter().all(|t| apart(t, p)) && p.iter().all(|c| self.on_map(*c, 0.1)));
                if ok {
                    if !flat {
                        held.push(quad);
                    }
                    held.extend(porch);
                    set[k] = Some(Stand { at, rot, quad, porch });
                    break;
                }
                if b.key {
                    return None;
                }
            }
        }
        for (k, (b, pick)) in bits.iter().zip(picks).enumerate() {
            let (Some(pick), Some(under)) = (pick, b.on) else { continue };
            let Some(i) = bits.iter().position(|q| q.slot == under && q.on.is_none()) else { continue };
            let Some(at) = set[i].as_ref().map(|s| s.at) else { continue };
            let l = local([b.at[0] - bits[i].at[0], b.at[1] - bits[i].at[1]]);
            let at = [at[0] + l[0], at[1] + l[1]];
            let rot = facing(f) + b.turn * hand + self.d.gauss(if self.neat { 1.0 } else { 5.0 }) + pick.turn;
            let quad = staging::outline(pick, b.slot, rot, b.scale).0.map(|c| [at[0] + c[0], at[1] + c[1]]);
            set[k] = Some(Stand { at, rot, quad, porch: None });
        }
        Some(set)
    }

    /// Вытоптано от `a` до `b`: здесь ходят весь день.
    fn tread(&mut self, a: P, b: P) {
        let n = (gap(a, b) / 0.55).ceil().max(1.0);
        let spots: Vec<(P, f32)> = (0..=n as i32).map(|i| (add(mix(a, b, i as f32 / n), ray(self.d.f(0.0, TAU)), self.d.f(0.0, 0.2)), self.d.f(0.45, 0.75))).collect();
        let weights = blobs(self.m, &spots, 0.15, 0.55);
        let k = super::super::soil(self.m, soils(self.season).road);
        self.m.paint(Layer::Floor, k, &weights);
    }

    /// Костёр: что над ним висит и на чём вокруг сидят. С проходом к воротам.
    fn fire(&mut self, c: P, gate: f32, over: &[Bit], seats: &[&'static str]) {
        self.trod(c, 3.0);
        // Зола и гарь.
        self.soil(c, 1.15, "wild_field", 0.6);
        self.dig(Dig::Pit, 1.5, 0.4, &[c]);
        let bits = with(vec![bit(pit(), 0.0, 0.0).scale(pit_scale()).there().key()], over);
        let f = ray(gate + self.d.f(-0.4, 0.4));
        self.nook(&[(c, f)], &bits);
        let n = seats.len() as f32;
        for (i, seat) in seats.iter().enumerate() {
            let a = gate + TAU * (i as f32 + 1.0) / (n + 1.0);
            let scale = if *seat == "camp_log" { 0.8 } else { 0.95 };
            if let Some(at) = self.ring(seat, c, (1.75, 2.1), a, 0.3, Turn::Across, scale)
                && self.d.chance(0.6)
            {
                let by = add(mix(c, at, 0.72), ray(a + PI / 2.0), self.d.f(-0.6, 0.6));
                let turn = self.d.turn();
                let (slot, scale) = *self.d.of(&[("camp_bowl", 0.36), ("camp_ration", 0.7), ("camp_bowl", 0.36)]);
                self.put(slot, by, turn, scale, How::Flat);
            }
        }
    }

    /// Простой костёр, вокруг `n` брёвен.
    pub(super) fn hearth(&mut self, c: P, gate: f32, n: usize) {
        self.fire(c, gate, &[], &vec!["camp_log"; n]);
    }

    /// Частокол по линии `shape(угол)` от `c`, с проёмом у ворот и там, где земля не даёт.
    fn stakes(&mut self, c: P, shape: &dyn Fn(f32) -> f32, gate: f32, gap_by: f32, holes: &[i32]) {
        // Встроенный: у паков стены из кольев нет, доска вместо неё — забор, а не укрепление.
        let style = WallStyle { paint: Paint::Texture(format!("{}wall_stakes", crate::library::BUILTIN)), width: 0.4 };
        let mut run: Vec<P> = Vec::new();
        let n = 44;
        for i in 0..=n {
            let a = gate + gap_by + (TAU - 2.0 * gap_by) * i as f32 / n as f32;
            let sway = if self.neat { 0.0 } else { self.d.f(-0.1, 0.1) };
            let q = add(c, ray(a), shape(a) + sway);
            let ok = !holes.contains(&i) && self.on_map(q, 0.5) && !self.steep(q, 0.4) && self.shore(q) > 0.6 && self.lanes.iter().all(|(l, half)| Self::far(l, q) > half + 0.3);
            if ok {
                run.push(q);
            }
            if ok && i < n {
                continue;
            }
            let line = std::mem::take(&mut run);
            if line.len() < 4 {
                continue;
            }
            for s in line.windows(2) {
                let l = gap(s[0], s[1]).max(0.1);
                let o = [-(s[1][1] - s[0][1]) / l * 0.22, (s[1][0] - s[0][0]) / l * 0.22];
                self.taken.push([add(s[0], o, 1.0), add(s[1], o, 1.0), add(s[1], o, -1.0), add(s[0], o, -1.0)]);
            }
            self.m.walls.push(Wall { points: line, closed: false, bends: Vec::new(), low: false, style: Some(style.clone()) });
        }
    }

    /// Мелочь россыпью: между вещами, а не на палатках и не в костре.
    fn litter(&mut self, slot: &str, c: P, r: f32, n: i32, scale: (f32, f32)) {
        let kinds = if missing(slot) { Vec::new() } else { small(slot) };
        for _ in 0..if kinds.is_empty() { 0 } else { n } {
            let pick = self.d.of(&kinds).clone();
            let scale = self.d.f(scale.0, scale.1) * (1.5 / pick.size[0].max(pick.size[1])).min(1.0);
            for _ in 0..8 {
                let at = add(c, ray(self.d.f(0.0, TAU)), r * self.d.f(0.05, 1.0).sqrt());
                let rot = self.d.turn();
                if self.put_pick(slot, &pick, at, rot, scale, How::Firm) {
                    if let Some(q) = self.m.props.last_mut() {
                        q.ground = true;
                    }
                    break;
                }
            }
        }
    }

    /// Факел у точки.
    fn torch(&mut self, at: P) {
        let turn = self.d.turn();
        // Факел на палке сверху — точка; у кого есть повозка, у того и жаровня.
        let slot = if self.neat || missing("camp_torch") { "brazier" } else { "camp_torch" };
        let scale = Self::within(slot, 1.0) * if slot == "brazier" { 0.8 } else { 1.5 };
        // Ворота с одним огнём кривы: занято или косогор — встанет чуть в стороне.
        for k in 0..13 {
            let shift = if k == 0 { 0.0 } else { 0.3 * (1 + (k - 1) / 6) as f32 };
            if self.put(slot, add(at, ray(k as f32 * PI / 3.0), shift), turn, scale, How::Firm) {
                break;
            }
        }
    }

    pub(super) fn camp(&mut self, place: &Place, host: Host) {
        let (c, gate, r) = (place.at, place.face[1].atan2(place.face[0]), place.half[0]);
        match host {
            Host::Auto | Host::Travelers => self.travelers(c, gate, r),
            Host::Hunters => self.hunters(c, gate, r),
            Host::Merchants => self.merchants(c, gate, r),
            Host::Bandits => self.bandits(c, gate, r),
            Host::Soldiers => self.soldiers(c, gate, r),
            Host::Goblins => self.goblins(c, gate, r),
        }
        self.tones.clear();
        self.drill = None;
        self.yard = None;
        self.neat = false;
    }

    /// Дрова: колода с топором, чурбаки, поленница.
    fn wood(&mut self, c: P, r: (f32, f32), a: f32) {
        let stump = Self::within("stump", 1.0);
        self.corner(c, r, a, 0.6, &[
            bit("stump", 0.0, 0.0).scale(stump).key(),
            bit("wild_axe", 0.05, 0.1).turn(35.0).scale(0.9).on("stump"),
            bit("camp_chop", -0.2, -1.25).scale(0.9),
            bit("ruin_firewood", 1.05, 0.3).scale(0.9),
            bit("ruin_firewood", -0.95, 0.45).turn(70.0).scale(0.75),
        ]);
    }

    /// Встали на ночь: повозка, пара палаток, котелок над огнём, бельё на верёвке.
    fn travelers(&mut self, c: P, gate: f32, r: f32) {
        let s = self.d.sign();
        self.tones = vec![("camp_tent", *self.d.of(&["tan", "olive", "green"])), ("camp_bed", *self.d.of(&["beige", "brown", "green"]))];
        self.fire(c, gate, &[bit("camp_tripod", 0.0, 0.0).turn(20.0).on(pit()), bit("camp_pot", 0.0, 0.0).scale(0.62).on(pit())], &["camp_log", "camp_log", "camp_bench"]);
        let back = gate + PI;
        self.corner(c, (3.7, 4.2), back - 0.55 * s, 0.35, &with(tent("camp_tent_long", "camp_bedroll"), &[bit("camp_backpack", 1.45, 0.9).scale(0.6), bit("camp_clothes", -1.35, 0.95).scale(0.55)]));
        self.corner(c, (3.5, 4.0), back + 0.6 * s, 0.35, &with(tent("camp_tent", "camp_bedroll"), &[bit("camp_crate", 1.55, -0.2).scale(0.85), bit("camp_sack", 1.45, 0.65).scale(0.8)]));
        let cart = if self.season == Season::Winter && !missing("ruin_cart_snow") { "ruin_cart_snow" } else { "camp_cart" };
        let cart = if r > 4.7 && self.d.chance(0.6) { "camp_wagon" } else { cart };
        self.corner(c, (r - 1.4, r - 0.7), gate - 1.25 * s, 0.4, &[
            bit(cart, 0.0, 0.0).turn(90.0).key(),
            bit("camp_barrel", -1.0, 1.55).scale(0.85),
            bit("camp_crate", -1.9, 1.4).scale(0.9),
            bit("camp_sack", -0.2, 1.5).scale(0.85),
            bit("camp_basket", 0.6, 1.45).scale(0.8),
        ]);
        self.wood(c, (3.3, r - 0.6), gate + 1.2 * s);
        self.corner(c, (r - 1.2, r - 0.4), back, 1.4, &[
            bit("camp_line", 0.0, 0.0).turn(90.0).key(),
            bit("camp_post", -1.42, 0.0).on("camp_line"),
            bit("camp_post", 1.42, 0.0).on("camp_line"),
            bit("camp_water", 0.5, 0.75).scale(0.6),
            bit("camp_basket", -0.5, 0.75).scale(0.7),
        ]);
        // Кто-то спит прямо у огня.
        self.corner(c, (2.7, 3.2), gate + 0.8 * s, 0.5, &[bit("camp_bedroll", 0.0, 0.0).turn(90.0).key(), bit("camp_backpack", -1.2, 0.0).scale(0.55)]);
    }

    /// Промысел: навесы, вертел с кабаном, шкуры на рамах, мишень для луков.
    fn hunters(&mut self, c: P, gate: f32, r: f32) {
        let s = self.d.sign();
        self.tones = vec![("camp_tent", "olive"), ("camp_bed", *self.d.of(&["brown", "green", "beige"]))];
        self.fire(c, gate, &[bit("camp_spit", 0.0, 0.0).turn(75.0).on(pit())], &["camp_log", "camp_fur", "camp_log"]);
        let back = gate + PI;
        let lean = [
            bit("camp_bed_fur", -0.8, 0.35).on("camp_lean").scale(0.9),
            bit("camp_bed_fur", 0.35, 0.4).on("camp_lean").scale(0.9),
            bit("camp_lean", 0.0, 0.0).key().open(2),
            bit("camp_backpack", 1.75, 0.8).scale(0.6),
        ];
        self.corner(c, (3.4, 4.0), back - 0.5 * s, 0.35, &lean);
        self.corner(c, (3.7, 4.2), back + 0.65 * s, 0.35, &with(tent("camp_tent_long", "camp_bed_fur"), &[bit("camp_quiver", 1.4, 0.9).scale(0.7), bit("camp_skull", -1.4, 1.0).scale(0.7)]));
        // Разделка: растянутая шкура, мездра в ведре, кровь на земле.
        if let Some((at, _)) = self.corner(c, (r - 1.7, r - 0.9), gate + 1.3 * s, 0.4, &[
            bit("camp_spot", 0.2, 0.9).scale(0.9).flat(),
            bit("camp_hide_frame", 0.0, 0.0).key(),
            bit("camp_guts", 1.35, 1.35).scale(0.6),
            bit("camp_hide", -0.6, 1.75).scale(0.65),
            bit("camp_blood", 0.75, 1.3).scale(0.8).flat(),
            bit("camp_hide_roll", 2.1, 0.2).scale(0.8),
        ]) {
            self.litter("camp_blood", at, 1.4, 2, (0.4, 0.7));
        }
        self.corner(c, (r - 1.2, r - 0.5), gate + 2.1 * s, 0.4, &[bit("camp_hide_rack", 0.0, 0.0).key(), bit("camp_fish_rack", 0.0, 0.95)]);
        // Мишень — к лесу, спиной к лагерю никто не стоит.
        if let Some((at, f)) = self.corner(c, (r - 0.8, r - 0.1), gate - 1.35 * s, 0.4, &[bit("camp_target", 0.0, 0.0).key()]) {
            let turn = facing(f);
            for i in 0..3 {
                let by = add(add(at, f, 0.45 + 0.25 * i as f32), [f[1], -f[0]], self.d.f(-0.7, 0.7));
                let aim = turn + self.d.gauss(25.0);
                self.put("camp_arrow", by, aim, 0.7, How::Flat);
            }
        }
        self.corner(c, (3.3, r - 0.8), gate - 0.75 * s, 0.4, &[bit("weapon_rack_bows", 0.0, 0.0).key(), bit("camp_quiver", 0.95, 0.15).scale(0.75), bit("camp_trap", -1.1, 0.1).scale(0.8)]);
        self.wood(c, (3.2, r - 0.6), gate + 0.75 * s);
    }

    /// Обоз: гружёные возы по кругу, шатёр купца, товар под навесом, коновязь.
    fn merchants(&mut self, c: P, gate: f32, r: f32) {
        let s = self.d.sign();
        let cloth = *self.d.of(&["red", "blue", "green"]);
        self.tones = vec![("camp_tent", cloth), ("camp_bed", "beige"), ("camp_rug", *self.d.of(&["red", "blue", "green"])), ("rug", cloth)];
        self.fire(c, gate, &[bit("camp_tripod", 0.0, 0.0).on(pit()), bit("camp_pot", 0.0, 0.0).scale(0.62).on(pit())], &["camp_bench", "camp_log", "camp_bench"]);
        let back = gate + PI;
        // Шатёр хозяина: ковёр у входа, стол с бумагами.
        self.corner(c, (4.3, 4.9), back, 0.3, &with(tent("camp_tent_big", "camp_bedroll"), &[
            bit("rug", 0.0, 2.6).scale(0.7),
            bit("camp_table", 2.35, 1.3).turn(90.0),
            bit("camp_papers", 2.35, 1.3).turn(90.0).scale(0.85).on("camp_table"),
            bit("camp_stool", 3.2, 1.3).turn(90.0).scale(0.8),
            bit("chest", -2.1, 1.2).scale(0.85),
        ]));
        // Возы бок к костру, товар снят на землю.
        let goods: [[(&str, f32); 4]; 3] = [[("camp_rug_roll", 0.9), ("camp_rug_roll", 0.9), ("camp_basket", 0.85), ("camp_crate", 0.95)], [("camp_barrel", 0.95), ("camp_barrel", 0.95), ("camp_crate", 0.95), ("camp_sack", 0.85)], [("camp_basket", 0.85), ("camp_basket", 0.85), ("camp_sack", 0.85), ("camp_crate_bread", 0.9)]];
        for (a, load) in [1.25 * s, -1.25 * s, -2.2 * s].into_iter().zip(goods) {
            let cart = if self.d.chance(0.5) { "camp_wagon_load" } else { "camp_wagon" };
            let mut bits = vec![bit(cart, 0.0, 0.0).turn(90.0).key()];
            bits.extend(load.iter().enumerate().map(|(i, (slot, k))| bit(slot, -2.0 + 0.95 * i as f32, 1.6 + 0.25 * (i % 2) as f32).scale(*k)));
            if let Some((at, _)) = self.corner(c, (r - 2.4, r - 1.8), back + a, 0.35, &bits) {
                self.dig(Dig::Ruts, 1.6, 0.35, &[at, mix(at, add(c, ray(gate), r), 0.55), add(c, ray(gate), r + 0.5)]);
            }
        }
        // Навес над товаром.
        self.corner(c, (3.4, r - 1.6), gate + 0.95 * s, 0.45, &[
            bit("camp_crate", -0.95, 0.3).scale(0.9).on("camp_tarp"),
            bit("camp_barrel", 0.0, 0.35).scale(0.9).on("camp_tarp"),
            bit("camp_basket", 0.9, 0.4).scale(0.9).on("camp_tarp"),
            bit("camp_tarp", 0.0, 0.0).key().open(ROUND),
            bit("camp_rug_roll", -0.5, 1.35).turn(80.0).scale(0.9),
            bit("camp_basket", 0.75, 1.35).scale(0.85),
        ]);
        self.horses(c, r, gate - 0.9 * s);
        for a in [0.6, -0.6] {
            self.torch(add(c, ray(gate + a), r - 0.6));
        }
        self.wood(c, (3.2, r - 0.8), back + 0.95 * s);
    }

    /// Коновязь: поилка, кормушка, сено и сёдла; самих лошадей нет — их ставят фишками.
    fn horses(&mut self, c: P, r: f32, a: f32) {
        if let Some((at, _)) = self.corner(c, (r - 1.7, r - 0.9), a, 0.5, &[
            bit("camp_hay_loose", 0.2, 0.6).scale(0.8).flat(),
            bit("camp_trough", -0.95, 0.0).key(),
            bit("camp_feed", 1.05, 0.0),
            bit("camp_hay", -0.1, -1.0).scale(0.95),
            bit("camp_hay", 1.6, -0.95).turn(12.0).scale(0.9),
            bit("camp_saddle", -1.9, 1.05).scale(0.85),
            bit("camp_saddle", -2.0, 0.2).scale(0.85),
        ]) {
            // У поилки всегда мокро.
            self.soil(at, 1.5, "wild_field", 0.5);
            self.dig(Dig::Rough, 1.7, 0.4, &[at]);
        }
    }

    /// Засада: рогатки у входа, частокол со спины, добыча, клетка и стол с картами.
    fn bandits(&mut self, c: P, gate: f32, r: f32) {
        let s = self.d.sign();
        self.tones = vec![("camp_tent", *self.d.of(&["olive", "leather", "tan"])), ("camp_bed", *self.d.of(&["black", "brown", "green"]))];
        // Кольев на весь круг не хватило: брешь заставлена рогаткой.
        let hole = if self.d.chance(0.5) { self.d.int(9, 14) } else { self.d.int(29, 34) };
        if r > 5.8 {
            self.stakes(c, &|_| r - 0.5, gate, 0.75, &[hole, hole + 1, hole + 2]);
            self.ring("camp_spikes", c, (r - 0.6, r - 0.4), gate + 0.75 + (TAU - 1.5) * (hole as f32 + 1.0) / 44.0, 0.05, Turn::In, 0.9);
            self.yard = Some((c, r - 0.75));
        } else {
            self.spikes(c, r, gate);
        }
        for a in [-0.5, 0.5] {
            self.ring("camp_spikes", c, (r - 0.5, r), gate + a, 0.12, Turn::In, 0.9);
            self.torch(add(c, ray(gate + a * 0.95), r - 1.6));
        }
        self.fire(c, gate, &[bit("camp_tripod", 0.0, 0.0).on(pit()), bit("camp_pot", 0.0, 0.0).scale(0.62).on(pit())], &["camp_log", "camp_log", "camp_log"]);
        let back = gate + PI;
        self.corner(c, (3.8, 4.3), back + 0.1 * s, 0.25, &with(tent("camp_tent_big", "camp_bed_fur"), &[bit("camp_skull", 1.75, 1.75).scale(0.7), bit("camp_bone_spike", -1.75, 1.75).scale(0.8)]));
        self.corner(c, (3.6, r - 1.6), back - 1.05 * s, 0.3, &with(tent("camp_tent_long", "camp_bedroll"), &[bit("camp_barrel", 1.45, 0.6).scale(0.85)]));
        self.corner(c, (3.5, r - 1.6), back + 1.15 * s, 0.3, &with(tent("camp_tent", "camp_bedroll"), &[bit("camp_sack", 1.4, 0.2).scale(0.85)]));
        // Добыча свалена у шатра главаря.
        let chest = if missing("treasure_chest") { "chest" } else { "treasure_chest" };
        if let Some((at, _)) = self.corner(c, (3.0, r - 1.3), back + 0.62 * s, 0.5, &[
            bit(chest, 0.0, 0.0).scale(0.9).key(),
            bit("camp_loot", 1.0, 0.1).scale(0.7).flat(),
            bit("camp_crate", -1.05, -0.1).scale(0.9),
            bit("camp_rug_roll", 0.1, -0.95).turn(85.0).scale(0.8),
            bit("camp_sack", -0.9, 0.8).scale(0.8),
        ]) {
            self.litter("coins", at, 1.1, 2, (0.5, 0.7));
        }
        // Пленник.
        if self.corner(c, (r - 2.1, r - 1.5), gate + 1.45 * s, 0.4, &[
            bit("camp_hay_loose", 0.0, 0.0).scale(0.55).on("camp_cage"),
            bit("camp_cage", 0.0, 0.0).key(),
            bit("camp_bowl", 0.2, 1.35).scale(0.36).flat(),
            bit("camp_stocks", 1.75, 0.3),
        ])
        .is_none()
        {
            self.corner(c, (r - 2.1, r - 1.5), gate + 1.45 * s, 0.7, &[bit("camp_wagon_jail", 0.0, 0.0).turn(90.0).key()]);
        }
        // Карты и выпивка.
        self.corner(c, (3.0, r - 1.6), gate - 1.35 * s, 0.4, &[
            bit("camp_table", 0.0, 0.0).key(),
            bit("camp_cards", -0.35, 0.0).scale(0.5).on("camp_table"),
            bit("camp_bowl", 0.4, 0.05).scale(0.34).on("camp_table"),
            bit("camp_stool", -0.45, 0.85).scale(0.8),
            bit("camp_stool", 0.45, -0.85).scale(0.8),
            bit("camp_barrel", 1.55, -0.1).scale(0.85),
        ]);
        self.ring("weapon_rack", c, (3.0, r - 1.2), gate - 0.8 * s, 0.4, Turn::Across, 1.0);
        self.litter("bones", add(c, ray(gate + 0.4 * s), 2.6), 0.8, 2, (0.5, 0.7));
    }

    /// Рогатки кругом, где на частокол нет места.
    fn spikes(&mut self, c: P, r: f32, gate: f32) {
        for k in 0..6 {
            self.ring("camp_spikes", c, (r - 0.3, r + 0.2), gate + 0.9 + (TAU - 1.8) * k as f32 / 5.0, 0.12, Turn::In, 0.85);
        }
    }

    /// Дозор на тесной поляне: костёр, палатки дугой, стяг, стойка с оружием.
    fn patrol(&mut self, c: P, gate: f32, r: f32) {
        let (s, back) = (self.d.sign(), gate + PI);
        self.fire(c, gate, &[bit("camp_tripod", 0.0, 0.0).on(pit()), bit("camp_pot", 0.0, 0.0).scale(0.62).on(pit())], &["camp_bench", "camp_bench", "camp_log"]);
        for a in [0.0, -0.85, 0.85] {
            self.corner(c, (3.5, 3.9), back + a, 0.12, &with(tent("camp_tent", "camp_bedroll"), &[bit("camp_backpack", 0.62, 1.25).scale(0.5)]));
        }
        self.ring("camp_banner", c, (2.7, 3.6), gate + 0.75 * s, 0.3, Turn::Any, 1.0);
        self.ring("weapon_rack", c, (3.0, r - 0.8), gate + 1.35 * s, 0.4, Turn::Across, 1.0);
        self.corner(c, (3.0, r - 0.8), gate - 1.35 * s, 0.4, &[bit("camp_crate", 0.0, 0.0).scale(0.9).key(), bit("camp_barrel", 1.05, 0.1).scale(0.85), bit("camp_sack", -0.95, 0.15).scale(0.8)]);
        for a in [-0.5, 0.5] {
            self.torch(add(c, ray(gate + a), r - 0.7));
        }
        self.spikes(c, r, gate);
    }

    /// Походный лагерь: ров и частокол карре, улица от ворот к шатру командира, палатки в ряд.
    fn soldiers(&mut self, c: P, gate: f32, r: f32) {
        self.neat = true;
        let cloth = *self.d.of(&["tan", "blue", "red", "olive"]);
        let wool = match cloth {
            "tan" => "beige",
            "olive" => "green",
            k => k,
        };
        self.tones = vec![("camp_tent", cloth), ("camp_pavilion", cloth), ("camp_bed", wool), ("camp_banner", if cloth == "blue" { "blue" } else { "red" })];
        if r < 7.4 {
            return self.patrol(c, gate, r);
        }
        let (f, u) = (ray(gate), ray(gate + PI / 2.0));
        let side = r - 2.2;
        // Карре со срезанными углами.
        let shape = move |a: f32| (side / (a - gate).cos().abs().max((a - gate).sin().abs())).min(r - 1.2);
        let gap_by = 0.3;
        // Ров снаружи частокола; у ворот, дороги и на склоне — перемычка.
        let ring = (0..=52).map(|i| gate + gap_by + 0.1 + (TAU - 2.0 * gap_by - 0.2) * i as f32 / 52.0).map(|a| add(c, ray(a), shape(a) + 1.15));
        let free = |q: &P| self.on_map(*q, 0.3) && !self.steep(*q, 0.7) && self.shore(*q) > 0.8 && self.lanes.iter().all(|(l, half)| Self::far(l, *q) > half + 0.9);
        let ring: Vec<Option<P>> = ring.map(|q| free(&q).then_some(q)).collect();
        for run in ring.split(|q| q.is_none()).filter(|run| run.len() > 5) {
            let line: Vec<P> = run.iter().flatten().copied().collect();
            let bare: Vec<(P, f32)> = line.iter().map(|q| (*q, self.d.f(0.55, 0.8))).collect();
            let weights = blobs(self.m, &bare, 0.15, 0.6);
            let k = super::super::soil(self.m, "wild_field");
            self.m.paint(Layer::Floor, k, &weights);
            self.dig(Dig::Pit, 1.3, 1.2, &line);
        }
        self.trod(c, 3.2);
        self.stakes(c, &shape, gate, gap_by, &[]);
        self.yard = Some((c, r - 1.2));
        let at = |x: f32, y: f32| add(add(c, u, x), f, y);
        // Улица остаётся свободной.
        let street = (vec![at(0.0, side + 1.0), at(0.0, -side + 5.0)], 0.75);
        self.lanes.push(street);
        self.tread(at(0.0, side), at(0.0, -side + 3.2));
        for x in [-1.55, 1.55] {
            self.torch(at(x, side - 0.6));
            self.ring("camp_spikes", at(x * 1.9, side + 1.9), (0.0, 0.4), 0.0, PI, Turn::In, 0.85);
        }
        // Шатёр командира: стяг, карта на столе.
        let back = -side + 2.3;
        let chief = with(tent("camp_tent_big", "camp_bed_fur"), &[
            bit("camp_banner", 2.5, 1.2).turn(-35.0),
            bit("camp_table", -2.6, 0.9).turn(90.0),
            bit("camp_map", -2.6, 0.9).turn(90.0).scale(0.8).on("camp_table"),
            bit("camp_crate", 2.4, -0.4).scale(0.9),
            bit("chest", 2.4, 0.4).scale(0.85),
        ]);
        let spots = self.spot(at(0.0, back), f, 0.5);
        self.nook(&spots, &chief);
        // Палатки рядами вдоль улицы.
        let mut y = side - 2.0;
        while y > back + 2.6 {
            for x in [-1.0, 1.0f32] {
                let row = with(tent("camp_tent", "camp_bedroll"), &[bit("camp_backpack", 0.62, 1.25).scale(0.5)]);
                let spots = self.spot(at(x * 2.45, y), [-u[0] * x, -u[1] * x], 0.25);
                self.nook(&spots, &row);
            }
            y -= 2.25;
        }
        // За рядами: кухня с одной стороны, оружие и плац — с другой.
        let hand = self.d.sign();
        let out = |k: f32| [u[0] * k, u[1] * k];
        let back_of = |x: f32, y: f32| at(x * (side - 1.05), y);
        let spots = self.spot(back_of(hand, side * 0.3), out(-hand), 0.6);
        if let Some((q, _)) = self.nook(&spots, &[
            bit(pit(), 0.0, 0.0).scale(pit_scale() * 0.9).key(),
            bit("camp_tripod", 0.0, 0.0).scale(0.9).on(pit()),
            bit("camp_pot", 0.0, 0.0).scale(0.6).on(pit()),
            bit("camp_table", -1.75, 0.0).turn(90.0),
            bit("camp_crate_bread", -1.75, -0.35).scale(0.6).on("camp_table"),
            bit("camp_ham", -1.7, 0.45).scale(0.5).on("camp_table"),
            bit("camp_barrel", 1.3, -0.35).scale(0.85),
            bit("camp_sack", 1.25, 0.5).scale(0.8),
            bit("camp_water", -0.95, 0.75).scale(0.55),
        ]) {
            self.soil(q, 1.1, "wild_field", 0.5);
        }
        let spots = self.spot(back_of(hand, -side * 0.45), out(-hand), 0.7);
        self.nook(&spots, &[
            bit("camp_forge", 0.0, 0.0).scale(0.85).key(),
            bit("camp_anvil", -1.35, 0.35).scale(0.8),
            bit("camp_grindstone", 1.4, 0.1).scale(0.85),
            bit("camp_crate_tools", 1.4, -0.85).scale(0.8),
        ]);
        let spots = self.spot(back_of(-hand, side * 0.35), out(hand), 0.6);
        self.nook(&spots, &[bit("weapon_rack_spears", -1.1, -0.2).key(), bit("weapon_rack", 1.1, -0.2), bit("camp_quiver", 0.0, 0.2).scale(0.7)]);
        let spots = self.spot(back_of(-hand, -side * 0.4), out(hand), 0.7);
        if let Some((q, _)) = self.nook(&spots, &[bit("camp_dummy", -1.0, 0.0).key(), bit("camp_dummy", 1.0, 0.1), bit("camp_target", 0.0, -0.75)]) {
            self.soil(q, 1.2, soils(self.season).road, 0.5);
        }
        self.lanes.pop();
    }

    /// Становище: кожаные шатры вразнобой, большой огонь с котлом, тотем, барабаны и кости.
    fn goblins(&mut self, c: P, gate: f32, r: f32) {
        let s = self.d.sign();
        self.tones = vec![("camp_tent", "leather"), ("camp_bed", "black")];
        let back = gate + PI;
        self.trod(c, 3.8);
        self.soil(c, 1.6, "wild_field", 0.7);
        self.dig(Dig::Pit, 2.2, 0.45, &[c]);
        let f = ray(gate);
        self.nook(&[(c, f)], &[bit(pit(), 0.0, 0.0).scale(1.1).there().key(), bit("camp_cauldron", 0.0, 0.0).scale(0.95).on(pit())]);
        for a in [0.9, 2.2, 4.0, 5.3] {
            let slot = *self.d.of(&["camp_log", "camp_fur", "camp_log"]);
            self.ring(slot, c, (2.2, 2.7), gate + a, 0.4, Turn::Across, 0.85);
        }
        // Тотем напротив входа, по бокам барабаны.
        self.corner(c, (3.6, 4.2), back, 0.3, &[
            bit("camp_totem", 0.0, 0.0).scale(1.05).key(),
            bit("camp_drum", -1.45, 0.45),
            bit("camp_drum", 1.4, 0.55).scale(0.9),
            bit("camp_bone_spike", -1.2, -0.7),
            bit("camp_bone_spike", 1.2, -0.75),
            bit("camp_skull", 0.0, 1.3).scale(0.75),
        ]);
        for (i, a) in [0.95, -0.95, 1.95, -1.9].into_iter().enumerate() {
            let slot = if i == 0 { "camp_tent_big" } else if i == 1 { "camp_tent_long" } else { "camp_tent" };
            let near = if i == 0 { (4.4, r - 0.9) } else { (3.9, r - 0.9) };
            let junk = [*self.d.of(&["camp_skull", "camp_sack"]), *self.d.of(&["camp_barrel", "camp_crate"])];
            let wide = if i == 0 { 1.9 } else if i == 1 { 1.45 } else { 1.35 };
            self.corner(c, near, back + a * s, 0.35, &with(tent(slot, "camp_bed_fur"), &[bit(junk[0], wide, 1.0).scale(0.75), bit(junk[1], -wide - 0.05, 0.5).turn(30.0).scale(0.8)]));
        }
        self.corner(c, (r - 1.9, r - 1.0), gate + 1.05 * s, 0.4, &[
            bit("camp_hay_loose", 0.0, 0.0).scale(0.55).on("camp_cage"),
            bit("camp_cage", 0.0, 0.0).key(),
            bit("bones", 1.4, 0.7).scale(0.6).flat(),
        ]);
        self.corner(c, (r - 1.8, r - 0.9), gate - 1.05 * s, 0.4, &[
            bit("camp_spot", 0.0, 0.8).scale(0.9).flat(),
            bit("camp_hide_frame", 0.0, 0.0).key(),
            bit("camp_guts", 1.4, 1.1).scale(0.6),
            bit("camp_blood", 0.3, 1.4).scale(0.9).flat(),
        ]);
        // Колья — где придётся: стены гоблины не достроят.
        for k in 0..7 {
            let a = gate + 0.55 + (TAU - 1.1) * (k as f32 + self.d.f(0.1, 0.9)) / 7.0;
            self.ring("camp_spikes", c, (r - 0.2, r + 0.3), a, 0.15, Turn::In, 0.85);
        }
        for a in [-0.5, 0.5] {
            self.torch(add(c, ray(gate + a), r - 0.9));
        }
        let at = add(c, ray(gate + 0.7 * s), 3.2);
        self.litter("bones", at, 1.6, 4, (0.45, 0.75));
        self.litter("arena_bones", add(c, ray(back - 0.5 * s), 3.0), 1.6, 3, (0.4, 0.6));
        self.dig(Dig::Rough, 2.6, 0.45, &[add(c, ray(gate + 1.9 * s), 3.2), add(c, ray(gate - 1.7 * s), 3.4)]);
    }
}

/// Свободный пятачок перед входом.
fn porch(at: P, quad: &Quad, rot: f32, side: u8) -> Quad {
    let d = ray((rot + [-90.0, 0.0, 90.0, 180.0][side as usize % 4]).to_radians());
    let n = [-d[1], d[0]];
    let edge = quad.iter().map(|c| dot([c[0] - at[0], c[1] - at[1]], d)).fold(0.0, f32::max);
    let q = |x: f32, y: f32| add(add(at, d, edge + y), n, x);
    [q(-0.4, 0.05), q(0.4, 0.05), q(0.4, 0.6), q(-0.4, 0.6)]
}
