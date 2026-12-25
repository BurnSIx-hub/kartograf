//! История правок и этажи.

use super::*;

/// Сколько памяти можно отдать шагам отмены, байт.
const HISTORY_BYTES: usize = 1 << 30;

/// Сколько своего держит шаг отмены: списки копируются целиком, а маски делят куски с
/// картой — их не считать.
fn step_weight(m: &Map) -> usize {
    use std::mem::size_of;
    // У маски и пустой есть список кусков: на карте 1000×1000 он в сотни килобайт, а у каждой лужи маска своя.
    let lists = m.dents.iter().flat_map(|d| d.masks().map(|(_, m)| m).chain(d.pools.iter().map(|p| &p.shore))).map(Mask::list_bytes).sum::<usize>();
    lists + m.props.len() * size_of::<Prop>() + m.walls.iter().map(|w| size_of::<Wall>() + w.points.len() * 8).sum::<usize>() + m.portals.len() * size_of::<Portal>() + m.paths.iter().map(|p| p.points.len() * 8 + 64).sum::<usize>()
}

/// Шаг отмены: этаж, каким он был, и настройки сцены на всех — правка одного этажа меняет их и у других.
pub(super) struct Step {
    level: usize,
    map: Map,
    scenes: Vec<map::Scene>,
}

impl App {
    /// Запомнить карту перед правкой.
    pub fn checkpoint(&mut self) {
        // Посреди мазка ямы пришла другая правка: мазок закончен — у него шаг отмены свой.
        self.end_dents();
        self.slide = Default::default();
        // В пачке правок (`batch`) этаж запоминается один раз — до первой правки.
        if let Some(seen) = &mut self.batch {
            if seen.contains(&self.level) {
                self.redo.clear();
                self.touch();
                return;
            }
            seen.push(self.level);
        }
        // Сжать правленые куски масок до копии: копия делит с картой все нетронутые
        // куски, и шаг отмены стоит столько, сколько правили, а не вся карта.
        self.map.compact();
        let step = Step { level: self.level, map: self.map.clone(), scenes: self.scenes() };
        self.undo.push(step);
        // Предел — и по числу шагов, и по памяти: списки предметов, стен, дверей
        // копируются в каждый шаг целиком.
        let mut weight: usize = self.undo.iter().map(|s| step_weight(&s.map)).sum();
        while self.undo.len() > HISTORY || (weight > HISTORY_BYTES && self.undo.len() > 1) {
            weight -= step_weight(&self.undo[0].map);
            self.undo.remove(0);
        }
        self.redo.clear();
        self.touch();
    }

    pub(crate) fn touch(&mut self) {
        self.dirty = true;
        self.rev += 1;
        self.edges_dirty = true;
    }

    /// Сколько шагов можно отменить.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn undo(&mut self) {
        self.end_dents();
        self.still_slide();
        if let Some(step) = self.undo.pop() {
            let back = self.take_step(step);
            self.redo.push(back);
        }
    }

    pub fn redo(&mut self) {
        self.end_dents();
        self.still_slide();
        if let Some(step) = self.redo.pop() {
            let back = self.take_step(step);
            self.undo.push(back);
        }
    }

    /// Отменили, не отпустив ползунок: иначе он тут же вернул бы отменённое.
    fn still_slide(&mut self) {
        if self.slide != small_relief::Slide::Idle {
            self.slide = small_relief::Slide::Off;
        }
    }

    /// Вернуть карту к шагу; ответ — шаг обратно.
    fn take_step(&mut self, step: Step) -> Step {
        // Правка была на другом этаже — сначала туда.
        self.switch_level(step.level);
        let scenes = self.scenes();
        let back = Step { level: step.level, map: std::mem::replace(&mut self.map, step.map), scenes };
        for (k, scene) in step.scenes.into_iter().enumerate().filter(|(k, _)| *k != self.level) {
            self.levels[k].put_scene(scene);
        }
        self.after_history();
        back
    }

    /// Настройки сцены на этажах; у открытого они в его карте.
    fn scenes(&self) -> Vec<map::Scene> {
        self.levels.iter().map(Map::scene).collect()
    }

    /// Все этажи разом, открытый — на своём месте в списке; второе — его номер.
    fn with_floors<R>(&mut self, f: impl FnOnce(&mut [Map], usize) -> R) -> R {
        let at = self.level;
        std::mem::swap(&mut self.map, &mut self.levels[at]);
        let r = f(&mut self.levels, at);
        std::mem::swap(&mut self.map, &mut self.levels[at]);
        r
    }

    /// Перейти на этаж `k`: живая карта уходит на своё место в списке.
    pub fn switch_level(&mut self, k: usize) {
        if k == self.level || k >= self.levels.len() {
            return;
        }
        // Мазок остаётся на своём этаже.
        self.end_dents();
        std::mem::swap(&mut self.map, &mut self.levels[self.level]);
        std::mem::swap(&mut self.map, &mut self.levels[k]);
        self.level = k;
        self.sel = None;
        self.picked.clear();
        self.draft.clear();
        self.draft_bends.clear();
        self.wall_join = None;
        self.path_draft.clear();
        self.moving = None;
        self.pour_at = None;
        self.edges_dirty = true;
        self.material = self.material.min(self.map.materials.len().saturating_sub(1));
        self.refresh_below();
    }

    /// Карта для файла: первый этаж, остальные — в его `levels`.
    pub fn project(&self) -> Map {
        let mut all: Vec<Map> = self.levels.iter().enumerate().map(|(k, m)| if k == self.level { self.map.clone() } else { m.clone() }).collect();
        let mut root = all.remove(0);
        root.levels = all;
        root
    }

    /// Настройки сцены с открытого этажа — на все остальные ([`Map::take_scene`]).
    pub fn share_scene(&mut self) {
        let at = self.level;
        if self.levels.len() > 1 {
            self.with_floors(|all, _| map::part_light(all));
        }
        for (k, other) in self.levels.iter_mut().enumerate() {
            if k != at {
                if self.map.sky != Some(false) {
                    other.keep_sound(&self.map);
                }
                other.take_scene(&self.map);
            }
        }
    }

    /// Открытый этаж построил генератор: чьи теперь звук, погода и свет у сцены ([`map::agree`]).
    /// `owned` — она и до постройки была по нему, `led` — по нему она и шла ([`Self::leads_scene`]).
    pub(super) fn agree_floors(&mut self, owned: bool, led: bool) {
        if self.levels.len() > 1 {
            self.with_floors(|all, at| map::agree(all, owned.then_some(at), led));
        }
    }

    /// Сцена — по открытому этажу ([`map::leads`]).
    pub(super) fn leads_scene(&mut self) -> bool {
        self.with_floors(|all, at| map::leads(all, at))
    }

    /// Свет открытого этажа — свой или, как у прочих, один на сцену.
    pub fn set_own_light(&mut self, own: bool) {
        self.map.own_light = Some(own);
        let shared = self.levels.iter().enumerate().find(|(k, m)| *k != self.level && !m.has_own_light());
        if let Some((_, from)) = shared.filter(|_| !own) {
            self.map.take_light(from);
        }
    }

    /// Новый этаж выше текущего (`above`) или ниже; история правок сбрасывается.
    pub fn add_level(&mut self, above: bool) {
        let mut fresh = self.map.new_level();
        fresh.floor = map::next_floor(&self.levels);
        let at = if above { self.level + 1 } else { self.level };
        self.levels[self.level] = self.map.clone();
        fresh.take_light(&self.levels[map::light_floor(&self.levels.iter().collect::<Vec<_>>())]);
        self.levels.insert(at, fresh);
        self.level = if above { self.level } else { self.level + 1 };
        self.undo.clear();
        self.redo.clear();
        self.switch_level(at);
        self.touch();
    }

    pub fn remove_level(&mut self) {
        if self.levels.len() < 2 {
            return;
        }
        self.end_dents();
        let led = self.leads_scene();
        map::drop_floor(&mut self.levels, self.level);
        if led {
            map::agree(&mut self.levels, None, true);
        }
        // Единственному этажу делить сцену не с кем.
        if let [one] = &mut self.levels[..] {
            (one.own_light, one.own_scene) = (None, None);
        }
        self.level = self.level.min(self.levels.len() - 1);
        self.map = self.levels[self.level].clone();
        self.pour_at = None;
        self.undo.clear();
        self.redo.clear();
        self.sel = None;
        self.edges_dirty = true;
        self.refresh_below();
        self.touch();
    }

    pub(super) fn refresh_below(&mut self) {
        let k = self.level;
        self.below = if k > 0 { self.levels[k - 1].room_edges().into_iter().chain(self.levels[k - 1].walls.iter().flat_map(|w| w.segments().collect::<Vec<_>>())).collect() } else { Vec::new() };
    }

    pub fn level_name(&self, k: usize) -> String {
        let m = if k == self.level { &self.map } else { &self.levels[k] };
        if m.name.trim().is_empty() { format!("Этаж {}", k + 1) } else { m.name.clone() }
    }

    pub(super) fn after_history(&mut self) {
        self.sel = self.sel.filter(|s| self.sel_exists(*s));
        self.material = self.material.min(self.map.materials.len().saturating_sub(1));
        self.draft.clear();
        self.draft_bends.clear();
        self.wall_join = None;
        self.path_draft.clear();
        self.moving = None;
        // Вид ям вернулся прежний — и следующим мазкам он тоже, если не выбран для них нарочно.
        if let Some(d) = self.map.dents.as_ref().filter(|_| !self.dents_next) {
            (self.dents_look, self.dents_soil) = (d.look, d.soil.clone());
        }
        self.touch();
    }

    pub(super) fn sel_exists(&self, s: Sel) -> bool {
        match s {
            Sel::Wall(i) => i < self.map.walls.len(),
            Sel::Edge(..) => true,
            Sel::Portal(i) => i < self.map.portals.len(),
            Sel::Prop(i) => i < self.map.props.len(),
            Sel::Path(i) => i < self.map.paths.len(),
            Sel::Label(i) => i < self.map.labels.len(),
            Sel::Roof(i) => i < self.map.roofs.len(),
            Sel::Outline(i, k) => self.map.outline_roofs.get(i).is_some_and(|r| k < r.pieces.len()),
            Sel::Platform(i) => i < self.map.platforms.len(),
            Sel::PlatformEdge(i, k) => self.map.platforms.get(i).is_some_and(|p| k < crate::platform::tidy(&p.points).len()),
            // Местность после отмены другая: кусок выбирают заново.
            Sel::Ground => false,
            Sel::Inspect(i) => i < self.map.inspects.len(),
        }
    }
}
