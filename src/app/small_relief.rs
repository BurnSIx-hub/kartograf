//! Мелкий рельеф в окне: кисть, панель и рисование ([`crate::dents`], [`crate::dents_gl`]).

use super::*;
use crate::dents::{self, Dents, Dig, Look, Stroke as DigStroke, Style};
use crate::dents_gl::{self, Scene, Soil};
use crate::pools::{self, Pool};

/// Голая земля, когда своей у пака нет, и мёрзлая трава под снегом.
const DIRT: &str = "builtin:dirt";
const FROST: &str = "builtin:grass_frost";

/// Что наливают в ямы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pour {
    Water,
    Lava,
    Swamp,
}

impl Pour {
    pub const ALL: [Pour; 3] = [Pour::Water, Pour::Lava, Pour::Swamp];

    pub fn label(self) -> &'static str {
        match self {
            Pour::Water => "Вода",
            Pour::Lava => "Лава",
            Pour::Swamp => "Болото",
        }
    }

    fn live(self) -> map::Live {
        match self {
            Pour::Water => map::Live::Water,
            Pour::Lava => map::Live::Lava,
            Pour::Swamp => map::Live::Swamp,
        }
    }

    fn color(self) -> Color32 {
        match self {
            Pour::Water => Color32::from_rgb(120, 190, 255),
            Pour::Lava => Color32::from_rgb(255, 150, 80),
            Pour::Swamp => Color32::from_rgb(170, 190, 90),
        }
    }

    /// Встроенная картинка — когда ни на карте, ни в паке подходящей нет.
    fn builtin(self) -> &'static str {
        match self {
            Pour::Water => "builtin:water_shallow",
            Pour::Lava => "builtin:lava",
            Pour::Swamp => "builtin:swamp",
        }
    }

    /// Чем оживает материал — тем и наливается; остальным налить нельзя.
    pub fn of(m: &Material) -> Option<Pour> {
        Pour::ALL.into_iter().find(|p| p.live() == m.live())
    }
}

/// Лужи до череды одинаковых правок. Ползунок ходит туда-сюда, виды перебирают щелчками, а ушедшая
/// вода сама не вернётся: каждая следующая правка считается от того, что было до первой.
pub(super) struct PoolsWas {
    key: u64,
    before: Vec<Pool>,
    after: Vec<Pool>,
}

/// Ползунок, что правит карту: пока его ведут или пишут в нём число — это одна правка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Slide {
    #[default]
    Idle,
    /// Шаг отмены у этого ползунка уже есть.
    On(&'static str),
    /// Посреди движения всё отменили: до отпускания мыши ползунок молчит.
    Off,
}

/// Ползунок от 0 до 1. Число приходит и не круглым — от уровня воды, от ИИ, — а сам ползунок
/// округлил бы его и принял это за правку. `true` — двинул его человек.
fn hundredths(ui: &mut egui::Ui, v: &mut f32, text: &str) -> (bool, egui::Response) {
    let shown = (*v * 100.0).round() / 100.0;
    let mut now = shown;
    let r = ui.add(egui::Slider::new(&mut now, 0.0..=1.0).fixed_decimals(2).text(text));
    let moved = (now - shown).abs() > 1e-4;
    if moved {
        *v = now;
    }
    (moved, r)
}

/// Картинка пола материалом, как он ложится с полки.
fn plain(key: &str) -> Material {
    Material { name: library::label(key), paint: Paint::Texture(key.to_owned()), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() }
}

impl App {
    /// Кисть «Рельеф» рисует мелкий рельеф.
    pub fn small_relief(&self) -> bool {
        self.tool == Tool::Relief && self.relief_small
    }

    /// Крупнее или мельче кисть: колесо и скобки.
    pub(super) fn size_dents(&mut self, k: f32) {
        if self.pouring {
            return;
        }
        self.dents_brush.size = (self.dents_brush.size * k).clamp(*dents::SIZE.start(), *dents::SIZE.end());
    }

    /// Вид мелкого рельефа этажа; где его нет — тот, с каким он появится.
    pub fn dents_look(&self) -> Look {
        self.map.dents.as_ref().map_or(Look { wave: 0.0, ..self.dents_look }, |d| d.look)
    }

    /// Вид следующего мазка. Неровность всей земли — всегда этажа.
    pub fn next_dents_look(&self) -> Look {
        if self.dents_next { Look { wave: self.dents_look().wave, ..self.dents_look } } else { self.dents_look() }
    }

    /// Выбранная руками голая земля этажа; пусто — подбирается под пол.
    pub fn dents_soil(&self) -> &str {
        self.map.dents.as_ref().map_or(&self.dents_soil, |d| &d.soil)
    }

    /// Голая земля следующего мазка.
    pub fn next_dents_soil(&self) -> &str {
        if self.dents_next { &self.dents_soil } else { self.dents_soil() }
    }

    fn new_dents(&self) -> Dents {
        Dents::for_cells(self.map.width, self.map.height, Look { wave: 0.0, ..self.dents_look }, self.dents_soil.clone())
    }

    /// Правка `f`, от которой меняются лужи: повторная — от тех, что были до первой. `what` — что
    /// правят, кроме неё ничего не поменялось.
    pub(super) fn from_pools_was<T>(&mut self, d: &mut Dents, what: impl std::hash::Hash, f: impl FnOnce(&mut Dents) -> T) -> T {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        what.hash(&mut h);
        for (k, m) in d.masks() {
            (k, m.stamp()).hash(&mut h);
        }
        let key = h.finish();
        if let Some(was) = self.pools_was.take_if(|w| w.key == key && w.after == d.pools) {
            d.pools = was.before;
        }
        let before = d.pools.clone();
        d.lay_on(&self.map);
        let out = f(d);
        self.pools_was = Some(PoolsWas { key, before, after: d.pools.clone() });
        out
    }

    /// Сменить вид у всего, что есть, и у следующих мазков: `alike` — сделать всё одинаковым,
    /// иначе меняется только то, что отличается от прежнего вида этажа. Шаг отмены — дело
    /// вызывающего: ползунок ведут, а шаг один.
    pub fn set_dents_look(&mut self, look: Look, alike: bool) {
        let (was, look) = (self.dents_look(), look.clamped());
        self.dents_look = if alike { look } else { self.dents_look.tuned(&was, &look) };
        if self.map.dents.is_none() && look.wave > 0.0 {
            self.map.dents = Some(self.new_dents());
        }
        if let Some(mut d) = self.map.dents.take() {
            self.from_pools_was(&mut d, "вид", |d| if alike { d.dress(look) } else { d.tune(&d.look.clone(), &look) });
            self.map.dents = Some(d);
        }
        self.drop_flat_dents();
        self.rev += 1;
    }

    /// Вид выбран в панели: у всего или только у следующих мазков — смотря по переключателю.
    pub fn choose_dents_look(&mut self, look: Look, alike: bool) {
        if self.dents_next { self.dents_look = look.clamped() } else { self.set_dents_look(look, alike) }
    }

    /// Ровная земля без мазков — не рельеф: этаж снова без него, а вид остаётся у кисти.
    fn drop_flat_dents(&mut self) {
        if let Some(d) = self.map.dents.take_if(|d| d.is_empty())
            && !self.dents_next
        {
            (self.dents_look, self.dents_soil) = (d.look, d.soil);
        }
    }

    /// Голая земля в ямах — во всех или только в следующих; пусто — снова подбирать под пол.
    pub fn set_dents_soil(&mut self, key: String) {
        if !self.dents_next && self.map.dents.as_ref().is_some_and(|d| d.soil != key || d.styles.iter().any(|s| s.soil != key)) {
            self.checkpoint();
            if let Some(d) = &mut self.map.dents {
                d.soil_all(&key);
            }
        }
        self.dents_soil = key;
    }

    pub(super) fn begin_dents(&mut self, w: [f32; 2]) {
        if self.pouring {
            self.pour_into(w, self.relief_alt);
            return;
        }
        let mut brush = self.dents_brush;
        if self.relief_alt {
            brush.dig = brush.dig.alt();
        }
        // Ровнять нечего — и шага отмены не нужно.
        if brush.dig == Dig::Level && self.map.dents.as_ref().is_none_or(|d| d.untouched()) {
            return;
        }
        // Мазок может выйти пустым: тогда и отменённое вернётся, и карта не «изменена».
        self.end_dents();
        let before = (std::mem::take(&mut self.redo), self.dirty);
        self.checkpoint();
        self.dents_before = Some(before);
        let mut d = self.map.dents.take().unwrap_or_else(|| self.new_dents());
        d.lay_on(&self.map);
        let own = self.dents_next.then(|| Style::new(self.dents_look, self.dents_soil.clone()));
        self.dents_stroke = Some(DigStroke::begin(&mut d, brush, own.as_ref(), w));
        self.map.dents = Some(d);
        self.stroke_last = Some(w);
    }

    pub(super) fn dents_to(&mut self, w: [f32; 2]) {
        // Посреди мазка могли отменить правку или сменить этаж: чужое поле мазок не трогает.
        match (&mut self.dents_stroke, &mut self.map.dents) {
            (Some(s), Some(d)) if s.fits(d) => s.to(d, w),
            _ => {
                self.dents_stroke = None;
                self.stroke_last = None;
            }
        }
    }

    pub(super) fn end_dents(&mut self) {
        self.stroke_last = None;
        let Some(s) = self.dents_stroke.take() else { return };
        let before = self.dents_before.take();
        let Some(d) = self.map.dents.as_mut().filter(|d| s.fits(d)) else { return };
        // Карту могли сохранить посреди мазка: конец его в файл не попал.
        self.dirty = true;
        // Мазок впустую — отменять нечего: его шаг, а он последний, снимается.
        if !s.end(d) {
            self.undo.pop();
            if let Some(before) = before {
                (self.redo, self.dirty) = before;
            }
        }
        self.drop_flat_dents();
        self.rev += 1;
    }

    /// Переключатель вверху кисти «Рельеф»: ярусы по 5 футов или мелкие неровности.
    pub(super) fn relief_switch(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.relief_small, false, "Ярусы").on_hover_text("Плато, обрывы и склоны ступенями по 5 футов");
            ui.selectable_value(&mut self.relief_small, true, "Ямы и кочки").on_hover_text("Мелкий рельеф: ямы, кочки, колеи, неровная земля. На ходьбу и обзор в Foundry не влияет");
        });
        ui.separator();
    }

    /// Ползунок `name` сдвинули: первый раз за движение — шаг отмены. `false` — не слушать его:
    /// посреди движения всё отменили.
    fn slide_step(&mut self, name: &'static str) -> bool {
        match self.slide {
            Slide::Off => false,
            Slide::On(n) if n == name => true,
            _ => {
                self.checkpoint();
                self.slide = Slide::On(name);
                true
            }
        }
    }

    pub(super) fn dents_panel(&mut self, ui: &mut egui::Ui) {
        let (pressed, held) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_down() || i.pointer.any_released()));
        let writing = ui.memory(|m| m.focused().is_some());
        if pressed || !held && (!writing || self.slide == Slide::Off) {
            self.slide = Slide::Idle;
        }
        self.relief_switch(ui);
        ui.horizontal_wrapped(|ui| {
            for dig in Dig::ALL {
                if ui.selectable_label(!self.pouring && self.dents_brush.dig == dig, dig.label()).on_hover_text(dig.hint()).clicked() {
                    (self.pouring, self.dents_brush.dig) = (false, dig);
                }
            }
            if ui.selectable_label(self.pouring, "Налить").on_hover_text("Вода, лава или болото в яму: берег сам повторит её форму. Alt — вылить").clicked() {
                self.pouring = true;
            }
        });
        if self.pouring {
            self.pour_panel(ui);
            self.dents_failure(ui);
            return;
        }
        let b = &mut self.dents_brush;
        if b.dig.stacks() {
            ui.horizontal(|ui| {
                ui.label("Мазок:");
                ui.selectable_value(&mut b.add, true, "слоями").on_hover_text("Каждый мазок копает глубже или насыпает выше. Предел — 10 футов вниз и вверх");
                let to = if b.dig == Dig::Hump { "до высоты" } else { "до глубины" };
                ui.selectable_value(&mut b.add, false, to).on_hover_text("Земля доходит до числа на ползунке и дальше не меняется: удобно расширять готовое");
            });
        }
        ui.add(egui::Slider::new(&mut b.size, dents::SIZE).logarithmic(true).fixed_decimals(1).text("размер, кл."));
        let depth = match b.dig {
            Dig::Pit | Dig::Ruts => Some("глубина, фт"),
            Dig::Hump => Some("высота, фт"),
            Dig::Rough => Some("сила"),
            Dig::Level => None,
        };
        if let Some(text) = depth {
            // Колеям глубоко не бывает, а у ямы её глубина остаётся.
            let own = b.depth.clamp(*b.dig.depths().start(), *b.dig.depths().end());
            let mut now = own;
            ui.add(egui::Slider::new(&mut now, b.dig.depths()).fixed_decimals(1).text(text));
            if (now - own).abs() > 1e-3 {
                b.depth = now;
            }
        }
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Вид менять:");
            ui.selectable_value(&mut self.dents_next, false, "у всего").on_hover_text("И у того, что уже стоит, и у следующих мазков");
            ui.selectable_value(&mut self.dents_next, true, "у следующих").on_hover_text("Готовое останется как есть, новый вид — только у следующих мазков");
        });
        let was = self.next_dents_look();
        let mut look = was;
        let mut picked = false;
        ui.horizontal_wrapped(|ui| {
            for (name, preset) in dents::PRESETS {
                let label = ui.selectable_label(was.same_pits(&preset), name);
                let label = if self.dents_next { label } else { label.on_hover_text("Вид всех ям и кочек, а с ним и неровность всей земли") };
                if label.clicked() {
                    look = if self.dents_next { Look { wave: was.wave, ..preset } } else { preset };
                    picked = true;
                }
            }
        });
        let mut slid = None;
        for (v, text, hint) in [
            (&mut look.slope, "склоны", "Слева крутые, справа пологие"),
            (&mut look.rag, "рваный край", ""),
            (&mut look.bare, "голая земля", "Сколько травы сошло на дне и склонах"),
            (&mut look.stones, "камешки", "На дне ям"),
            (&mut look.lip, "валик по краю", "Выброшенная из ямы земля"),
            (&mut look.shade, "тени", ""),
        ] {
            let (moved, r) = hundredths(ui, v, text);
            if moved {
                slid = Some(text);
            }
            if !hint.is_empty() {
                r.on_hover_text(hint);
            }
        }
        // Вид следующих мазков на карте ничего не меняет — и отменять нечего; и вид ям, которых нет.
        let shown = !self.dents_next && (self.map.dents.is_some() || picked && look.wave > 0.0);
        if picked {
            if shown {
                self.checkpoint();
            }
            self.choose_dents_look(look, true);
        } else if let Some(name) = slid
            && (!shown || self.slide_step(name))
        {
            self.choose_dents_look(look, false);
        }

        ui.horizontal(|ui| {
            let own = self.next_dents_soil().to_owned();
            // Длинное имя вытолкнуло бы «×» за край панели; целиком оно в подсказке.
            let full = if own.is_empty() { "под пол карты".to_owned() } else { library::label(&own) };
            let name = if full.chars().count() > 20 { full.chars().take(19).chain(['…']).collect() } else { full.clone() };
            if ui.button(format!("Земля в ямах: {name}")).on_hover_text(format!("{full}\nЩелчок откроет полку полов; пол, выбранный на ней, ляжет на дно ям")).clicked() {
                self.browse = Kind::Floor;
                self.prefab_shelf = false;
            }
            if !own.is_empty() && ui.small_button("×").on_hover_text("Снова подбирать под пол карты").clicked() {
                self.set_dents_soil(String::new());
            }
        });

        ui.separator();
        let mut look = self.dents_look();
        let (moved, r) = hundredths(ui, &mut look.wave, "неровность всей земли");
        if moved && self.slide_step("неровность") {
            self.set_dents_look(look, false);
        }
        r.on_hover_text("И там, где кистью не водили. В домах, на воде и на досках её нет");
        self.dents_failure(ui);
    }

    fn dents_failure(&self, ui: &mut egui::Ui) {
        if self.dents_gl.bare() {
            ui.colored_label(Color32::from_rgb(255, 150, 120), "Видеокарта не смогла нарисовать пустоту под стенами. Поможет свежий драйвер.");
        }
        if self.dents_gl.dry() {
            ui.colored_label(Color32::from_rgb(255, 150, 120), "Видеокарта не смогла нарисовать воду в ямах. Поможет свежий драйвер.");
        }
        if self.dents_failed() {
            ui.colored_label(Color32::from_rgb(255, 150, 120), "Видеокарта не смогла нарисовать мелкий рельеф. Поможет свежий драйвер.");
        }
    }

    fn pour_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for p in Pour::ALL {
                ui.selectable_value(&mut self.pour, p, p.label());
            }
        });
        let chosen = self.poured();
        let mut part = chosen.map_or(self.pour_part, |k| self.map.dents.as_ref().map_or(0.0, |d| d.pools[k].part()));
        let (moved, r) = hundredths(ui, &mut part, "уровень");
        if moved && (chosen.is_none() || self.slide_step("уровень")) {
            self.set_pour_part(part);
        }
        self.pour_rects = [r.rect, Rect::NOTHING];
        r.on_hover_text("Слева лужа на дне, справа до краёв. Меняет последнюю яму, по которой щёлкнули");
        // Два пруда могли слиться в один — номер у него уже другой.
        if let Some((d, k)) = self.map.dents.as_ref().zip(self.poured()) {
            let p = &d.pools[k];
            ui.label(format!("Глубина {} фт", format!("{:.1}", (p.level - p.low) * dents::FT).replace('.', ",")));
            let r = ui.button("Вылить");
            self.pour_rects[1] = r.rect;
            if r.clicked() {
                self.checkpoint();
                self.drain(p_at(&self.map, k));
            }
        } else {
            ui.label("Щелчок по яме нальёт в неё.");
        }
        ui.separator();
        ui.horizontal(|ui| {
            let own = self.pour_pictures[self.pour as usize].clone();
            let full = if own.is_empty() { "подбирается сама".to_owned() } else { library::label(&own) };
            let name = if full.chars().count() > 20 { full.chars().take(19).chain(['…']).collect() } else { full.clone() };
            if ui.button(format!("Картинка: {name}")).on_hover_text(format!("{full}\nЩелчок откроет полку полов: вода, лава или болото, выбранные на ней, нальются в следующую яму")).clicked() {
                self.browse = Kind::Floor;
                self.prefab_shelf = false;
            }
            if !own.is_empty() && ui.small_button("×").on_hover_text("Снова подбирать саму").clicked() {
                self.pour_pictures[self.pour as usize].clear();
            }
        });
    }

    /// Номер налитого, что правит ползунок.
    pub fn poured(&self) -> Option<usize> {
        self.map.dents.as_ref()?.pool_at(self.pour_at?)
    }

    /// Уровень следующей лужи и той, в которую щёлкнули последней.
    pub fn set_pour_part(&mut self, part: f32) {
        self.pour_part = part.clamp(0.0, 1.0);
        let (Some(at), Some(mut d)) = (self.pour_at, self.map.dents.take_if(|d| self.pour_at.is_some_and(|p| d.pool_at(p).is_some()))) else { return };
        // Уровень правят у одной лужи и при одном виде земли.
        let look = std::iter::once(&d.look).chain(d.styles.iter().map(|s| &s.look)).flat_map(|l| [l.slope, l.rag, l.lip, l.wave].map(f32::to_bits)).collect::<Vec<_>>();
        self.from_pools_was(&mut d, ("уровень", at.map(f32::to_bits), look), |d| d.pool_at(at).and_then(|k| d.set_level(k, part)));
        self.map.dents = Some(d);
        self.rev += 1;
    }

    fn drain(&mut self, p: [f32; 2]) {
        if let Some(d) = &mut self.map.dents {
            // Место остаётся выбранным: вернут отменой — ползунок снова её.
            d.pools.retain(|o| !o.covers(p));
            self.rev += 1;
        }
    }

    /// Чем наливать: картинка, выбранная руками, та, что уже есть на карте, из пака её пола —
    /// или встроенная.
    pub fn pour_picture(&self, what: Pour) -> (String, bool) {
        let own = &self.pour_pictures[what as usize];
        if own.is_empty() { (auto_liquid(&self.map, &self.library.assets, what), false) } else { (own.clone(), true) }
    }

    /// Картинка материалом, который и правда жидкость: на карте она может быть оживлена руками, и
    /// по самой картинке этого не узнать.
    pub(super) fn liquid(&self, key: &str) -> Material {
        let live = |m: &&Material| matches!(&m.paint, Paint::Texture(t) if t == key) && Pour::of(m).is_some();
        self.map.materials.iter().find(live).cloned().unwrap_or_else(|| plain(key))
    }

    /// Жидкость с полки или пипеткой: ею и нальётся следующая яма. `false` — это не жидкость.
    pub(super) fn take_liquid(&mut self, m: &Material) -> bool {
        let (Some(what), Paint::Texture(key)) = (Pour::of(m), &m.paint) else { return false };
        (self.pouring, self.pour) = (true, what);
        self.pour_pictures[what as usize] = key.clone();
        true
    }

    /// Щелчок «Налить»: в пустую яму — налить, в налитую тем же — выбрать её для ползунка, с
    /// Alt — вылить.
    pub fn pour_into(&mut self, w: [f32; 2], drain: bool) -> bool {
        self.end_dents();
        self.notice = None;
        let there = self.map.dents.as_ref().and_then(|d| d.pool_at(w));
        if drain {
            if there.is_some() {
                self.checkpoint();
                self.drain(w);
            }
            return there.is_some();
        }
        let (key, own) = self.pour_picture(self.pour);
        let there = there.and_then(|k| self.map.dents.as_ref()?.pools.get(k)).map(|p| (p.at, p.part(), p.material as usize));
        // Картинку не выбирали — любая вода уже та самая, иначе щелчок перекрасил бы чужой пруд.
        let same = |m: &Material| if own { matches!(&m.paint, Paint::Texture(t) if *t == key) } else { Pour::of(m) == Some(self.pour) };
        if let Some((at, ..)) = there.filter(|t| self.map.materials.get(t.2).is_some_and(same)) {
            self.pour_at = Some(at);
            return true;
        }
        if self.map.dents.is_none() || !dents::on_ground(&self.map, w) {
            self.notice = Some("Налить некуда: здесь нет ямы".to_owned());
            return false;
        }
        if there.is_none() && self.map.dents.as_ref().is_some_and(|d| d.pools.len() >= pools::MOST) {
            self.notice = Some(format!("На этаже уже {} луж, больше не поместится", pools::MOST));
            return false;
        }
        let mut map = self.map.clone();
        // Другая жидкость в налитой яме стоит там же, где прежняя.
        let part = there.map_or(self.pour_part, |t| t.1);
        let Some(m) = map.material_index(self.liquid(&key)) else {
            self.notice = Some("В карте уже 255 материалов, жидкость не добавить".to_owned());
            return false;
        };
        let made = map.dents.take().and_then(|mut d| {
            d.lay_on(&map);
            let k = d.pour(w, m as u8, own, part)?;
            let at = d.pools[k].at;
            map.dents = Some(d);
            Some(at)
        });
        if made.is_none() {
            self.notice = Some("Здесь не удержится: это не яма или её край где-то открыт".to_owned());
            return false;
        }
        self.checkpoint();
        self.map = map;
        self.pour_at = made;
        self.rev += 1;
        true
    }

    /// Сколько раз рельеф нарисован на экране (для самопроверки).
    pub fn dents_shown(&self) -> usize {
        self.dents_gl.shown()
    }

    /// Видеокарта не собрала шейдер мелкого рельефа.
    pub fn dents_failed(&self) -> bool {
        self.dents_gl.broken()
    }

    /// Круг под курсором: куда ляжет яма или где пройдут колеи. Рядом — высота земли под ним: в
    /// слоях иначе не видно, сколько уже вырыто.
    pub(super) fn dents_cursor(&self, painter: &egui::Painter, h: Pos2) {
        let alt = painter.ctx().input(|i| i.modifiers.alt);
        let note = |r: f32, text: &str, color: Color32| {
            let at = h + vec2(r + 8.0, 0.0);
            let font = egui::FontId::proportional(14.0);
            painter.text(at + vec2(1.0, 1.0), egui::Align2::LEFT_CENTER, text, font.clone(), Color32::from_black_alpha(200));
            painter.text(at, egui::Align2::LEFT_CENTER, text, font, color);
        };
        if self.pouring {
            let color = if alt { Color32::from_rgb(255, 130, 110) } else { self.pour.color() };
            painter.circle_stroke(h, 6.0, Stroke::new(1.5, color));
            let w = self.cam.to_world(painter.clip_rect(), h);
            if let Some(d) = &self.map.dents
                && let Some(k) = d.pool_at(w)
            {
                let deep = (d.pools[k].level - d.lift_at(w)).max(0.0) * dents::FT;
                note(6.0, &format!("глубина {deep:.1} фт").replace('.', ","), color);
            }
            return;
        }
        let b = self.dents_brush;
        let dig = if alt { b.dig.alt() } else { b.dig };
        let color = match dig {
            Dig::Level => Color32::from_rgb(255, 130, 110),
            Dig::Hump => Color32::from_rgb(140, 220, 160),
            _ => Color32::from_rgb(120, 180, 255),
        };
        let r = b.size / 2.0 * self.cam.scale;
        painter.circle_stroke(h, r, Stroke::new(1.5, color));
        let lift = self.map.dents.as_ref().map_or(0.0, |d| d.lift_at(self.cam.to_world(painter.clip_rect(), h)));
        if let Some(text) = height_text(lift) {
            note(r, &text, color);
        }
    }

    /// Голая земля этажа, без повторов: картинки под травой и камнем, под снегом, выбрана ли
    /// руками. И которая из них у вида этажа и у каждого своего.
    pub(super) fn dents_soils(&mut self) -> (Vec<([String; 2], bool)>, Vec<usize>) {
        let names: Vec<String> = match &self.map.dents {
            Some(d) => std::iter::once(&d.soil).chain(d.styles.iter().map(|s| &s.soil)).cloned().collect(),
            None => Vec::new(),
        };
        let mut all: Vec<String> = Vec::new();
        let slots = names
            .into_iter()
            .map(|n| {
                all.iter().position(|o| *o == n).unwrap_or_else(|| {
                    all.push(n);
                    all.len() - 1
                })
            })
            .collect();
        (all.into_iter().map(|own| if own.is_empty() { (self.auto_dents_soils(), false) } else { ([own.clone(), own], true) }).collect(), slots)
    }

    /// Земля под пол карты: под травой и камнем, под снегом.
    fn auto_dents_soils(&mut self) -> [String; 2] {
        let key = dents::ground_print(&self.map) ^ self.library.assets.len() as u64;
        // Посреди мазка пола земля прежняя: подбирать её каждый кадр по всей карте дорого.
        if let Some((k, s)) = self.dents_auto.get(&self.under_level)
            && (*k == key || self.stroke_last.is_some())
        {
            return s.clone();
        }
        let s = auto_soils(&self.map, &self.library.assets);
        self.dents_auto.insert(self.under_level, (key, s.clone()));
        s
    }

    /// Мелкий рельеф на уже нарисованной земле этажа.
    pub(super) fn draw_dents(&mut self, painter: &egui::Painter, canvas: Rect, view: Rect) {
        self.dents_gl.sweep(painter);
        // Проходы «одни стены» землю закрашивают: рельеф на ней — впустую.
        if self.map.dents.is_none() || matches!(self.export.as_ref().and_then(|e| e.pass()), Some(1 | 2)) {
            return;
        }
        let (keys, slots) = self.dents_soils();
        let k = self.cam.scale * self.canvas_ppp.max(1.0) / PX_PER_CELL;
        let mut picture = |key: &str, spare: &str| {
            // Картинки нет на этом компьютере — в ямах простая земля и вода, а не пустое место.
            let key = if self.textures.failed(key, false) || self.textures.failed(key, true) { spare } else { key };
            let (t, px) = self.textures.get_scaled(key, k)?;
            Some((t.id(), px.map(|v| (v as f32 / PX_PER_CELL).max(MIN_TILE))))
        };
        // Заказать надо все сразу, а рисовать — когда пришли все.
        let soils: Vec<_> = keys.iter().map(|(k, own)| (picture(&k[0], DIRT), picture(&k[1], DIRT), *own)).collect();
        let Some(soils) = soils.into_iter().map(|(soil, frost, own)| Some(Soil { soil: soil?, frost: frost?, own })).collect::<Option<Vec<_>>>() else { return };
        // Картинки налитого — по порядку материалов.
        let mut poured: Vec<u8> = self.map.dents.iter().flat_map(|d| &d.pools).map(|p| p.material).collect();
        poured.sort_unstable();
        poured.dedup();
        let pictures: Vec<_> = poured
            .iter()
            .map(|&m| {
                let m = self.map.materials.get(m as usize);
                let spare = m.and_then(Pour::of).unwrap_or(Pour::Water).builtin();
                match m.map(|x| &x.paint) {
                    Some(Paint::Texture(key)) => picture(key, spare),
                    _ => picture(spare, spare),
                }
            })
            .collect();
        let Some(pictures) = pictures.into_iter().collect::<Option<Vec<_>>>() else { return };
        let ground_key = dents::ground_print(&self.map);
        let (hung_key, hung) = self.hung_walls();
        // Тень стен на карте выключена — нет её и на дне ямы.
        let cast = if self.map.shadows.on { (self.map.shadows.opacity * 0.9).min(0.7) } else { 0.0 };
        let origin = self.cam.to_world(canvas, Pos2::ZERO);
        let map = &self.map;
        let Some(d) = &map.dents else { return };
        let liquids = poured.iter().zip(pictures).map(|(&m, picture)| dents_gl::Liquid { picture, rect: d.pool_rect(m).unwrap_or_default() }).collect();
        self.dents_gl.paint(
            painter,
            self.under_level,
            Scene {
                dents: d,
                ground_key,
                ground: &|at, size, step| dents::ground(map, at, size, step),
                origin,
                scale: self.cam.scale,
                view: [view.min.x, view.min.y, view.max.x, view.max.y],
                sun: dents_gl::sun(map.shadows.angle),
                soils,
                slots,
                pools: d.pool_table(&map.materials, &poured),
                liquids,
                hung: &hung,
                hung_key,
                cast,
            },
        );
    }
}

/// Самое глубокое место налитого.
fn p_at(map: &Map, k: usize) -> [f32; 2] {
    map.dents.as_ref().and_then(|d| d.pools.get(k)).map_or([-1.0; 2], |p| p.at)
}

/// Картинка жидкости: та, что уже есть на карте; у пола из пака — из того же пака; иначе
/// встроенная. Мутная и глубокая — только если других нет: сквозь них не видно дна ямы.
fn auto_liquid(map: &Map, assets: &[library::Asset], what: Pour) -> String {
    let texture = |i: usize| match map.materials.get(i).map(|m| &m.paint) {
        Some(Paint::Texture(k)) => Some(k.clone()),
        _ => None,
    };
    let fits = |k: &String| Pour::of(&plain(k)) == Some(what);
    let poured = map.dents.iter().flat_map(|d| &d.pools).map(|p| p.material as usize);
    let used = poured.chain(map.terrain.iter().chain(&map.room_floor).filter(|c| !c.mask.is_empty()).map(|c| c.material as usize)).chain(map.paths.iter().map(|p| p.material));
    if let Some(k) = used.filter_map(texture).find(fits) {
        return k;
    }
    let main = dents_gl::main_material(map).and_then(texture);
    let pack = main.as_deref().and_then(|m| m.split_once('|')).map(|(p, _)| p).filter(|p| p.starts_with("pack:"));
    let own = |a: &&library::Asset| a.kind == Kind::Floor && a.key.split_once('|').map(|(p, _)| p) == pack && fits(&a.key);
    let found = pack.and_then(|_| {
        assets.iter().filter(own).min_by_key(|a| {
            let m = plain(&a.key);
            (m.murky() || m.deep(), a.name.len(), a.name.clone())
        })
    });
    found.map_or_else(|| what.builtin().to_owned(), |a| a.key.clone())
}

/// Высота земли у курсора, футы; ровная — без подписи.
fn height_text(cells: f32) -> Option<String> {
    let ft = (cells * dents::FT * 10.0).round() / 10.0;
    let end = if cells.abs() > dents::LIMIT - 0.01 { " — предел" } else { "" };
    (ft != 0.0).then(|| format!("{}{:.1} фт{end}", if ft < 0.0 { "−" } else { "+" }, ft.abs()).replace('.', ","))
}

/// Земля под травой, камнем и снегом: та, что уже есть на карте; у пола из пака — земля того
/// же пака; иначе встроенная.
fn auto_soils(map: &Map, assets: &[library::Asset]) -> [String; 2] {
    let texture = |i: usize| match map.materials.get(i).map(|m| &m.paint) {
        Some(Paint::Texture(k)) => Some(k.clone()),
        _ => None,
    };
    let word = |name: &str| ["dirt", "soil", "earth", "mud", "земл", "почв", "гряз"].iter().any(|w| name.to_lowercase().starts_with(w));
    let used = map.terrain.iter().chain(&map.room_floor).filter(|c| !c.mask.is_empty()).map(|c| c.material as usize).chain(map.paths.iter().map(|p| p.material));
    let laid = used.filter_map(texture).find(|k| word(&library::label(k)) && dents::kind(&Material { name: String::new(), paint: Paint::Texture(k.clone()), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() }).is_some());
    let main = dents_gl::main_material(map).and_then(texture);
    let soil = laid.or_else(|| {
        let (pack, _) = main.as_deref()?.split_once('|').filter(|(p, _)| p.starts_with("pack:"))?;
        let own = |a: &&library::Asset| a.kind == Kind::Floor && word(&a.name) && a.key.split_once('|').is_some_and(|(p, _)| p == pack);
        // Самое короткое имя — просто земля, а не «земля с костями».
        assets.iter().filter(own).min_by_key(|a| (a.name.len(), a.name.clone())).map(|a| a.key.clone())
    });
    let soil = soil.unwrap_or_else(|| DIRT.to_owned());
    // Под инеем мёрзлой травы не видно — там сразу земля.
    let frosty = main.as_deref().is_some_and(|k| k.to_lowercase().contains("frost"));
    let snow = if frosty || main.as_deref().is_some_and(|k| k.starts_with("pack:")) { soil.clone() } else { FROST.to_owned() };
    [soil, snow]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Layer, Map};

    fn floor(m: &mut Map, key: &str, a: (i32, i32), b: (i32, i32)) {
        let i = m.material_index(Material { name: String::new(), paint: Paint::Texture(key.into()), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() });
        m.paint_rect(Layer::Floor, a, b, i);
    }

    #[test]
    fn the_cursor_tells_how_deep_it_is() {
        assert_eq!(height_text(-0.9).as_deref(), Some("−4,5 фт"));
        assert_eq!(height_text(0.3).as_deref(), Some("+1,5 фт"));
        assert_eq!(height_text(-2.0).as_deref(), Some("−10,0 фт — предел"));
        assert_eq!(height_text(-0.004), None, "ровная земля");
    }

    #[test]
    fn bare_ground_comes_from_the_map_then_from_the_same_pack_then_built_in() {
        let asset = |key: &str, inner: &str| library::Asset::new(key.into(), inner, Kind::Floor);
        let shelf = [
            asset("pack:B|textures/Dirt_A.webp", "textures/Dirt_A.webp"),
            asset("pack:A|textures/Dirt_Bones_A_01.webp", "textures/Dirt_Bones_A_01.webp"),
            asset("pack:A|textures/Dirt_A_01.webp", "textures/Dirt_A_01.webp"),
            asset("pack:A|textures/Grassy_Dirt.webp", "textures/Grassy_Dirt.webp"),
        ];
        let mut m = Map::new(10, 10);
        assert_eq!(auto_soils(&m, &shelf), [DIRT, FROST], "пустая карта — встроенные");
        floor(&mut m, "pack:A|textures/Grass_A.webp", (0, 0), (9, 9));
        assert_eq!(auto_soils(&m, &shelf)[0], "pack:A|textures/Dirt_A_01.webp");
        floor(&mut m, "pack:A|textures/Dirt_Bones_A_01.webp", (0, 0), (2, 2));
        assert_eq!(auto_soils(&m, &shelf)[0], "pack:A|textures/Dirt_Bones_A_01.webp", "земля, что уже лежит на карте");
        let mut m = Map::new(10, 10);
        floor(&mut m, "builtin:snow", (0, 0), (9, 9));
        assert_eq!(auto_soils(&m, &shelf), [DIRT, FROST]);
        let mut m = Map::new(10, 10);
        floor(&mut m, "builtin:grass_frost", (0, 0), (9, 9));
        assert_eq!(auto_soils(&m, &shelf), [DIRT, DIRT]);
    }
}
