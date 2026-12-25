//! Самопроверка (`--selftest <папка>`): программа сама тянет мышью, щёлкает и жмёт клавиши
//! через настоящий путь ввода egui, сверяет карту и кладёт снимки в папку.
//! Итог — `report.txt` и код выхода: 0, если всё сошлось.

use crate::app::{App, Sel, TURN_LIFT_PX, Tool, grips, save_png};
use crate::generate::Options;
use crate::library::Kind;
use crate::map::{self, Layer, Map, Paint, PortalKind};
use crate::mask::{self, Brush, Shape as Tip};
use crate::recovery::Recovery;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use std::collections::VecDeque;
use std::path::PathBuf;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
/// Пауза после одиночного щелчка: два щелчка подряд egui иначе сочтёт двойным.
const CLICK_GAP: f64 = 0.45;

pub struct SelfTest {
    dir: PathBuf,
    /// Площадь комнат до изгиба.
    area: f32,
    step: usize,
    /// Пачки событий, по одной на кадр.
    frames: VecDeque<(Modifiers, Vec<Event>)>,
    mods: Modifiers,
    log: Vec<String>,
    passed: u32,
    failed: u32,
    shot: Option<String>,
    resume_at: f64,
    /// Что запомнить до шага, чтобы сверить после.
    scale: f32,
    world: [f32; 2],
    pan: egui::Vec2,
    /// Куда поставить курсор перед снимком.
    hover_at: Option<Pos2>,
    /// Вторая точка сценария (крыша для пипетки).
    spot: [f32; 2],
    /// Ждать чего-то (снимка для окна 3D) не дольше этого времени.
    deadline: f64,
    /// Шагов отмены и высота земли до шага.
    steps: usize,
    held: f32,
    /// Уровни налитого до шага.
    levels: Vec<f32>,
}

impl SelfTest {
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            area: 0.0,
            step: 0,
            frames: VecDeque::new(),
            mods: Modifiers::NONE,
            log: Vec::new(),
            passed: 0,
            failed: 0,
            shot: None,
            resume_at: 0.5,
            scale: 0.0,
            world: [0.0, 0.0],
            pan: egui::Vec2::ZERO,
            hover_at: None,
            spot: [0.0, 0.0],
            deadline: 0.0,
            steps: 0,
            held: 0.0,
            levels: Vec::new(),
        }
    }

    /// Подменяет ввод: живые мышь и клавиатура не должны мешать сценарию.
    pub fn feed(&mut self, raw: &mut egui::RawInput) {
        raw.events.retain(|e| matches!(e, Event::Screenshot { .. }));
        raw.focused = true;
        if let Some((mods, events)) = self.frames.pop_front() {
            self.mods = mods;
            raw.events.push(Event::ModifiersChanged(mods));
            raw.events.extend(events);
        } else {
            raw.events.push(Event::ModifiersChanged(self.mods));
        }
    }

    pub fn screenshot(&mut self, image: &egui::ColorImage) {
        if let Some(name) = self.shot.take() {
            let path = self.dir.join(format!("{name}.png"));
            match save_png(&path, image) {
                Ok(()) => self.log.push(format!("      снимок {name}.png")),
                Err(e) => self.check(&format!("снимок {name}"), false, &e),
            }
        }
    }

    /// Пишет отчёт и отдаёт код выхода.
    pub fn finish(&self) -> i32 {
        let mut text = self.log.join("\n");
        text.push_str(&format!("\n\nпройдено {}, не пройдено {}\n", self.passed, self.failed));
        let _ = std::fs::write(self.dir.join("report.txt"), text);
        (self.failed > 0) as i32
    }

    fn check(&mut self, what: &str, ok: bool, detail: &str) {
        if ok {
            self.passed += 1;
            self.log.push(format!("  ok  {what}"));
        } else {
            self.failed += 1;
            self.log.push(format!("FAIL  {what}: {detail}"));
        }
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: mods };
        self.frames.push_back((mods, vec![ev(true), ev(false)]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
    }

    fn click(&mut self, p: Pos2) {
        self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(p)]));
        self.frames.push_back((Modifiers::NONE, vec![Self::button(p, PointerButton::Primary, true)]));
        self.frames.push_back((Modifiers::NONE, vec![Self::button(p, PointerButton::Primary, false)]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    /// Щелчок с зажатыми клавишами (Shift, Ctrl).
    fn click_with(&mut self, p: Pos2, mods: Modifiers) {
        self.frames.push_back((mods, vec![Event::PointerMoved(p)]));
        self.frames.push_back((mods, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: mods }]));
        self.frames.push_back((mods, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: mods }]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    /// Нажать или отпустить клавишу (A держат, пока ставят отражённым).
    fn hold(&mut self, key: Key, pressed: bool) {
        self.frames.push_back((Modifiers::NONE, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]));
    }

    /// Выгрузка для Foundry в папку `foundry` рядом с отчётом.
    #[cfg(not(target_arch = "wasm32"))]
    fn send(&mut self, app: &mut App, mut args: serde_json::Value) {
        args["dir"] = serde_json::json!(self.dir.join("foundry"));
        args["px"] = serde_json::json!(50);
        if let crate::app::tools::Out::Done(Err(err)) = app.run_tool("export_foundry", &args) {
            self.check("выгрузка началась", false, &err);
        }
    }

    /// Выгрузка ещё идёт: `true` — шаг сценария повторится.
    #[cfg(not(target_arch = "wasm32"))]
    fn sent(&mut self, app: &App, now: f64) -> bool {
        let wait = app.exporting() && now < self.deadline;
        if wait {
            self.step -= 1;
            self.resume_at = now + 0.1;
        }
        wait
    }

    /// Окно 3D; пропало посреди сценария — это провал, а не конец сценария.
    #[cfg(not(target_arch = "wasm32"))]
    fn window3d(&mut self, app: &App) -> Option<crate::app::Probe3d> {
        let p = app.view3d_probe();
        if p.is_none() {
            let step = self.step.saturating_sub(1);
            self.check("окно 3D открыто", false, &format!("шаг {step}: окна нет"));
        }
        p
    }

    /// Клавиша в окне 3D зажата: ждать, пока фишка не придёт (`there` — место и высота ступней), но
    /// не дольше `deadline`. За кадр она проходит не больше, чем за 0,05 с, и на занятом компьютере
    /// по часам не успела бы. `true` — ещё идёт, шаг сценария повторится.
    #[cfg(not(target_arch = "wasm32"))]
    fn walking(&mut self, app: &App, now: f64, there: impl Fn([f32; 2], f32) -> bool) -> bool {
        let Some(p) = self.window3d(app) else { return false };
        let arrived = p.token.is_some_and(|t| there(t, p.feet));
        if arrived || now >= self.deadline {
            return false;
        }
        self.step -= 1;
        self.resume_at = now + 0.1;
        true
    }

    fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton) {
        self.drag_with(from, to, button, Modifiers::NONE);
    }

    /// Нажать, провести и держать; отпускает [`Self::let_go`].
    fn press_and_drag(&mut self, from: Pos2, to: Pos2) {
        self.drag(from, to, PointerButton::Primary);
        // Последние два кадра протяжки — отпускание кнопки.
        self.frames.truncate(self.frames.len() - 2);
    }

    fn let_go(&mut self, p: Pos2) {
        self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(p)]));
        self.frames.push_back((Modifiers::NONE, vec![Self::button(p, PointerButton::Primary, false)]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    /// Протяжка с зажатыми клавишами.
    fn drag_with(&mut self, from: Pos2, to: Pos2, button: PointerButton, mods: Modifiers) {
        self.frames.push_back((mods, vec![Event::PointerMoved(from)]));
        self.frames.push_back((mods, vec![Self::button(from, button, true)]));
        for i in 1..=6 {
            let p = from + (to - from) * (i as f32 / 6.0);
            self.frames.push_back((mods, vec![Event::PointerMoved(p)]));
        }
        self.frames.push_back((mods, vec![Self::button(to, button, false)]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    fn wheel(&mut self, p: Pos2, notches: f32) {
        self.wheel_with(p, notches, Modifiers::NONE);
    }

    fn wheel_with(&mut self, p: Pos2, notches: f32, mods: Modifiers) {
        let turn = Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, notches), phase: egui::TouchPhase::Move, modifiers: mods };
        self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(p)]));
        self.frames.push_back((mods, vec![turn]));
        self.frames.push_back((Modifiers::NONE, vec![]));
    }

    fn snap(&mut self, ctx: &egui::Context, name: &str) {
        self.shot = Some(name.to_owned());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
    }

    /// Один шаг сценария за вызов. `false` — сценарий закончен.
    pub fn tick(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        if !self.frames.is_empty() || self.shot.is_some() {
            return true;
        }
        let now = ctx.input(|i| i.time);
        // Пока читаются паки и грузятся картинки, сценарий стоит.
        if now < self.resume_at || app.library.loading() || !app.textures.idle() {
            return true;
        }
        let at = |app: &App, w: [f32; 2]| app.cam.to_screen(app.canvas, w);
        let cell = |app: &App, x: f32, y: f32| at(app, [x + 0.5, y + 0.5]);
        // Контур стены: прямоугольник по узлам, последний щелчок — в первый узел.
        const NODES: [[f32; 2]; 5] = [[2.0, 2.0], [9.0, 2.0], [9.0, 7.0], [2.0, 7.0], [2.0, 2.0]];
        let step = self.step;
        self.step += 1;
        match step {
            0 => {
                let map_rect = app.cam.map_rect(app.canvas, app.map.width, app.map.height);
                self.check("карта видна целиком", app.canvas.contains_rect(map_rect), &format!("холст {:?}, карта {map_rect:?}", app.canvas));
                // Первая часть сценария — кистью «Клетки», как было до круглых кистей.
                app.brush.shape = Tip::Cells;
                self.key(Key::F, Modifiers::NONE);
                let (a, b) = (cell(app, 2.0, 2.0), cell(app, 8.0, 6.0));
                self.drag(a, b, PointerButton::Primary);
            }
            1 => {
                let n = app.map.floor_count();
                self.check("протяжка закрасила 7×5 клеток", n == 35 && app.map.floor_at(2, 2) == 1 && app.map.floor_at(8, 6) == 1, &format!("закрашено {n}"));
                self.check("правка отмечена", app.dirty, "карта не помечена изменённой");
                self.key(Key::W, Modifiers::NONE);
            }
            2..=6 => {
                let p = at(app, NODES[step - 2]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            7 => {
                let ok = app.map.walls.len() == 1 && app.map.walls[0].closed && app.map.walls[0].points.len() == 4 && app.draft.is_empty();
                self.check("щелчок по первой вершине замкнул стену из 4 вершин", ok, &format!("стены {:?}, черновик {:?}", app.map.walls, app.draft));
                self.key(Key::Z, CTRL);
            }
            8 => {
                self.check("Ctrl+Z убрал стену", app.map.walls.is_empty(), &format!("стен {}", app.map.walls.len()));
                self.key(Key::Y, CTRL);
            }
            9 => {
                self.check("Ctrl+Y вернул стену", app.map.walls.len() == 1, &format!("стен {}", app.map.walls.len()));
                let p = app.canvas.center();
                self.scale = app.cam.scale;
                self.world = app.cam.to_world(app.canvas, p);
                let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
                self.wheel_with(p, 2.0, ctrl);
            }
            10 => {
                let after = app.cam.to_world(app.canvas, app.canvas.center());
                let still = (after[0] - self.world[0]).abs() < 0.01 && (after[1] - self.world[1]).abs() < 0.01;
                self.check("Ctrl с колесом приблизил карту", app.cam.scale > self.scale * 1.2, &format!("{} → {}", self.scale, app.cam.scale));
                self.check("точка под курсором осталась на месте", still, &format!("{:?} → {after:?}", self.world));
                self.pan = app.cam.pan;
                let c = app.canvas.center();
                self.drag(c, c + vec2(120.0, 60.0), PointerButton::Middle);
            }
            11 => {
                let moved = app.cam.pan - self.pan;
                self.check("средняя кнопка сдвинула карту", moved.x > 60.0 && moved.y > 30.0 && app.map.floor_count() == 35, &format!("сдвиг {moved:?}"));
                self.key(Key::Home, Modifiers::NONE);
            }
            12 => {
                let file = self.dir.join("проверка.karta");
                let before = app.map.clone();
                let saved = app.save_to(&file);
                self.check("карта сохранилась", saved && !app.dirty, &format!("{:?}", app.error));
                app.map = Map::new(5, 5);
                let opened = app.open_path(&file);
                self.check("сохранённая карта открылась такой же", opened && app.map == before, &format!("{:?}", app.error));
                self.key(Key::X, Modifiers::NONE);
                self.resume_at = now + 0.2;
            }
            13 => {
                self.check("клавиша X — инструмент выбора", app.tool == Tool::Select, &format!("{:?}", app.tool));
                let p = at(app, [5.5, 2.05]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            14 => {
                self.check("щелчок у стены выбрал её", app.sel == Some(Sel::Wall(0)), &format!("{:?}", app.sel));
                self.key(Key::Delete, Modifiers::NONE);
            }
            15 => {
                self.check("Delete удалил стену", app.map.walls.is_empty(), &format!("стен {}", app.map.walls.len()));
                self.key(Key::Z, CTRL);
            }
            16 => {
                self.check("Ctrl+Z вернул удалённую стену", app.map.walls.len() == 1, &format!("стен {}", app.map.walls.len()));
                // Открытая стена: две вершины и Enter.
                self.key(Key::W, Modifiers::NONE);
            }
            17 | 18 => {
                let p = at(app, [[12.0, 4.0], [20.0, 4.0]][step - 17]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            19 => {
                self.key(Key::Enter, Modifiers::NONE);
            }
            20 => {
                let ok = app.map.walls.len() == 2 && !app.map.walls[1].closed && app.map.walls[1].points == vec![[12.0, 4.0], [20.0, 4.0]];
                self.check("Enter закончил открытую стену", ok, &format!("{:?}", app.map.walls.last()));
                self.snap(ctx, "карта");
            }
            21 => {
                // Кисть подземелья: пол комнаты, стены встают сами.
                self.key(Key::D, Modifiers::NONE);
                let (a, b) = (cell(app, 12.0, 10.0), cell(app, 17.0, 14.0));
                self.drag(a, b, PointerButton::Primary);
            }
            22 => {
                let n = app.map.count(Layer::Rooms);
                let edges = app.map.room_edges();
                self.check("кисть подземелья: комната 6×5 и четыре стены вокруг", n == 30 && edges.len() == 4, &format!("клеток {n}, стен {}", edges.len()));
                let (a, b) = (cell(app, 15.0, 13.0), cell(app, 20.0, 16.0));
                self.drag(a, b, PointerButton::Primary);
            }
            23 => {
                let edges = app.map.room_edges();
                let total: f32 = edges.iter().map(|(a, b)| (b[0] - a[0]).abs() + (b[1] - a[1]).abs()).sum();
                self.check("пристроенная комната: стена между ними исчезла, обвод 32 клетки", total == 32.0 && app.map.count(Layer::Rooms) == 48, &format!("обвод {total}, клеток {}", app.map.count(Layer::Rooms)));

                // Свои текстуры: пол и стены из папки.
                let dir = self.dir.join("текстуры");
                let _ = std::fs::create_dir_all(&dir);
                let floor = dir.join("плитка.png");
                let wall = dir.join("кирпич.png");
                let tile = image::RgbaImage::from_fn(64, 64, |x, y| if (x / 16 + y / 16) % 2 == 0 { image::Rgba([150, 140, 120, 255]) } else { image::Rgba([110, 100, 86, 255]) });
                let brick = image::RgbaImage::from_fn(64, 32, |x, y| if y % 16 == 0 || (x + (y / 16) * 16) % 32 == 0 { image::Rgba([60, 50, 44, 255]) } else { image::Rgba([150, 70, 50, 255]) });
                let wrote = tile.save(&floor).is_ok() && brick.save(&wall).is_ok();
                app.set_textures_dir(dir.clone());
                // Две картинки папки, встроенные текстуры, объекты, стены и двери и
                // наборы своей папки (`set:`), если она есть рядом с программой.
                let sets = app.library.assets.iter().filter(|a| a.key.starts_with(crate::library::SET)).count();
                let builtin = crate::library::BUILTIN_TEXTURES.len() + crate::library::BUILTIN_OBJECTS.len() + crate::library::BUILTIN_WALLS.len() + crate::library::BUILTIN_PORTALS.len() + crate::library::BUILTIN_ROOFS.len() + sets;
                self.check("папка текстур прочиталась", wrote && app.library.assets.len() == 2 + builtin, &format!("ассетов {}", app.library.assets.len()));
                app.use_floor_texture(&floor.to_string_lossy());
                // Вид всех стен: с выбранной стеной текстура легла бы только на неё.
                app.sel = None;
                app.use_wall_paint(Paint::Texture(wall.to_string_lossy().into_owned()));
                let (a, b) = (cell(app, 3.0, 10.0), cell(app, 8.0, 16.0));
                self.drag(a, b, PointerButton::Primary);
            }
            24 => {
                // Своя текстура встаёт в палитру сразу за встроенными.
                let own = map::builtin_materials().len();
                let textured = (0..app.map.height as i32).flat_map(|y| (0..app.map.width as i32).map(move |x| (x, y))).filter(|&(x, y)| app.map.room_at(x, y) == own as u8 + 1).count();
                let is_tex = matches!(app.map.materials.get(own).map(|m| &m.paint), Some(Paint::Texture(k)) if !k.starts_with(crate::library::BUILTIN));
                self.check("пол своей текстурой: 6×7 клеток", is_tex && textured == 42, &format!("клеток {textured}, материалы {:?}", app.map.materials.len()));
                self.check("стены своей текстурой", matches!(app.map.wall_style.paint, Paint::Texture(_)), "стены не сменили вид");
                let key = app.library.assets[0].key.clone();
                let ok = app.textures.get(&key, false).is_some();
                self.check("текстура загрузилась в видеокарту", ok, "картинка не прочиталась");
                // Настройка запомнилась.
                let saved = std::fs::read_to_string(app.data_dir.join("settings.json")).unwrap_or_default();
                self.check("папка текстур записана в настройки", saved.contains("текстуры"), &saved);

                // Автосейв: копия есть, а после «падения» её находит следующий запуск.
                app.autosave(now, true);
                self.check("автосейв сделал копию", app.recovery.has_copy(), "копии нет");
                let before = app.map.clone();
                app.recovery.drop_lock();
                let next = Recovery::new(&app.data_dir);
                let found = next.orphans();
                self.check("следующий запуск нашёл несохранённую карту", found.len() == 1, &format!("{found:?}"));
                if let Some(o) = found.first() {
                    let restored = app.restore(o);
                    self.check("карта из копии та же", restored && app.map == before && app.dirty, &format!("{:?}", app.error));
                    self.check("возвращённая копия убрана", next.orphans().is_empty(), "копия осталась");
                }
            }
            25 => {
                // Генератор: то же зерно — та же карта; отмена возвращает прежнее.
                let before = app.map.rooms.clone();
                let opt = Options { rooms: 9, seed: "проверка".into(), ..Default::default() };
                app.material = map::builtin_materials().len();
                let n = app.generate(&opt);
                let first = app.map.rooms.clone();
                self.check("генератор расставил комнаты", n >= 5 && app.map.count(Layer::Rooms) > 60, &format!("комнат {n}"));
                app.undo();
                self.check("Ctrl+Z после генерации вернул прежнее", app.map.rooms == before, "комнаты не те");
                app.generate(&opt);
                self.check("то же зерно — то же подземелье", app.map.rooms == first, "карта другая");
                app.generator = Some(opt);
                self.snap(ctx, "подземелье");
            }
            26 => {
                // Пак Dungeondraft с объектом и дверью: тем же устройством, что настоящие.
                app.generator = None;
                app.undo();
                let png = |img: image::RgbaImage| {
                    let mut out = std::io::Cursor::new(Vec::new());
                    let _ = img.write_to(&mut out, image::ImageFormat::Png);
                    out.into_inner()
                };
                let barrel = image::RgbaImage::from_fn(256, 256, |x, y| {
                    let d = ((x as f32 - 128.0).powi(2) + (y as f32 - 128.0).powi(2)).sqrt();
                    if d < 100.0 { image::Rgba([120, 80, 40, 255]) } else if d < 112.0 { image::Rgba([50, 40, 30, 255]) } else { image::Rgba([0, 0, 0, 0]) }
                });
                let table = image::RgbaImage::from_fn(512, 256, |x, y| if (16..496).contains(&x) && (16..240).contains(&y) { image::Rgba([170, 130, 80, 255]) } else { image::Rgba([0, 0, 0, 0]) });
                let door = image::RgbaImage::from_fn(256, 64, |x, y| if y < 6 || y > 57 || x < 6 || x > 249 { image::Rgba([40, 30, 20, 255]) } else { image::Rgba([150, 100, 60, 255]) });
                let pack = self.dir.join("Проверка.dungeondraft_pack");
                crate::pck::write_test_pack(
                    &pack,
                    "TEST01",
                    &[
                        ("pack.json", b"{}".to_vec()),
                        ("textures/objects/Barrels/Barrel_Test_1x1.png", png(barrel)),
                        ("textures/objects/Tables/Table_Test_2x1.png", png(table)),
                        ("textures/portals/Doors/Door_Test_1x1.png", png(door)),
                    ],
                );
                app.add_pack(pack);
            }
            27 => {
                // Из пака — не встроенное и не из наборов своей папки.
                let from_pack = |k: Kind| app.library.assets.iter().filter(|a| a.kind == k && !a.is_builtin() && !a.key.starts_with(crate::library::SET)).count();
                let (objects, doors) = (from_pack(Kind::Object), from_pack(Kind::Door));
                self.check("пак прочитан: 2 объекта и дверь", objects == 2 && doors == 1, &format!("объектов {objects}, дверей {doors}, паки {:?}", app.library.packs));
                // Бочка есть и в «Киберпанке» (токсичная) — ищется тестовая.
                let found = app.library.filter(Kind::Object, "barrel test").len();
                self.check("поиск по имени нашёл бочку", found == 1, &format!("найдено {found}"));
                // Дверь из пака — в верхнюю стену комнаты 12..18 × 10..15.
                let door = app.library.assets[app.library.filter(Kind::Door, "")[0]].key.clone();
                app.door_asset = Some(door);
                self.key(Key::O, Modifiers::NONE);
                let p = at(app, [13.4, 10.1]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            28 => {
                let ok = app.map.portals.len() == 1 && app.map.portals[0].a == [13.0, 10.0] && app.map.portals[0].b == [14.0, 10.0] && app.map.portals[0].asset.is_some();
                self.check("дверь встала в стену ровно в клетку", ok, &format!("{:?}", app.map.portals));
                let cut = map::cut_portals(&app.map.room_edges(), &app.map.portals);
                let length = |s: &[map::Segment]| s.iter().map(|(a, b)| (b[0] - a[0]).abs() + (b[1] - a[1]).abs()).sum::<f32>();
                self.check("в стене проём под дверь", (length(&app.map.room_edges()) - length(&cut) - 1.0).abs() < 1e-4, "стена не прервалась");
                app.door_kind = PortalKind::Window;
                app.door_width = 2.0;
                let p = at(app, [17.0, 16.9]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            29 => {
                let w = app.map.portals.get(1).cloned();
                let ok = w.as_ref().is_some_and(|w| w.kind == PortalKind::Window && w.a == [16.0, 17.0] && w.b == [18.0, 17.0]);
                self.check("окно в две клетки встало в нижнюю стену", ok, &format!("{w:?}"));
                // Объекты: бочка по щелчку, привязка к полуклетке.
                let barrel = app.library.assets[app.library.filter(Kind::Object, "barrel test")[0]].key.clone();
                app.object_asset = Some(barrel);
                self.key(Key::P, Modifiers::NONE);
                let p = at(app, [14.2, 12.3]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            30 => {
                let p = app.map.props.first().cloned();
                self.check("бочка встала по сетке, 1×1 по размеру картинки", p.as_ref().is_some_and(|p| p.pos == [14.0, 12.5] && p.size == [1.0, 1.0]), &format!("{p:?}"));
                // Первым на «table» был столик «Киберпанка» 1×1 — нужен тестовый 2×1.
                let table = app.library.assets[app.library.filter(Kind::Object, "table test")[0]].key.clone();
                app.object_asset = Some(table);
                let p = at(app, [15.6, 13.4]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            31 => {
                let t = app.map.props.get(1).cloned();
                self.check("стол 2×1", t.as_ref().is_some_and(|t| t.size == [2.0, 1.0]), &format!("{t:?}"));
                // Колесо в «Выборе» поворачивает выбранное, 15° за щелчок (как в Dungeondraft).
                app.set_tool(Tool::Select);
                self.wheel(at(app, [15.6, 13.4]), 6.0);
            }
            32 => {
                self.check("колесо повернуло выбранный стол на 90°", app.map.props[1].rot == 90.0, &format!("{}", app.map.props[1].rot));
                // Выбор и перетаскивание бочки на две клетки вправо.
                self.key(Key::V, Modifiers::NONE);
                let (a, b) = (at(app, [14.0, 12.5]), at(app, [16.0, 11.5]));
                self.drag(a, b, PointerButton::Primary);
            }
            33 => {
                let pos = app.map.props[0].pos;
                self.check("бочку перетащили", pos == [16.0, 11.5] && app.sel == Some(Sel::Prop(0)), &format!("{pos:?}, {:?}", app.sel));
                self.key(Key::Z, CTRL);
            }
            34 => {
                self.check("Ctrl+Z вернул бочку на место", app.map.props[0].pos == [14.0, 12.5], &format!("{:?}", app.map.props[0].pos));
                let file = self.dir.join("с дверями.karta");
                let before = app.map.clone();
                let ok = app.save_to(&file) && app.open_path(&file) && app.map == before;
                self.check("двери и объекты сохраняются в карту", ok, &format!("{:?}", app.error));
            }
            35 => {
                // Крупнее, чтобы на снимке были видны двери. После открытия карта уже вписана.
                let p = at(app, [15.0, 13.0]);
                app.cam.zoom_at(app.canvas, p, 2.0);
                self.resume_at = now + 0.3;
            }
            36 => {
                self.snap(ctx, "двери и объекты");
            }
            37 => {
                // Кисти: круг, спрей, мягкий край, ластик кругом.
                self.key(Key::Home, Modifiers::NONE);
                app.set_tool(Tool::Dungeon);
                app.material = 0;
                app.brush = Brush { shape: Tip::Circle, radius: 2.0, hardness: 1.0, flow: 1.0 };
                self.scale = app.map.rooms.area();
            }
            38 => {
                let (a, b) = (at(app, [23.0, 4.0]), at(app, [27.0, 4.0]));
                self.drag(a, b, PointerButton::Primary);
            }
            39 => {
                let grown = app.map.rooms.area() - self.scale;
                let capsule = 4.0 * 4.0 + std::f32::consts::PI * 4.0;
                self.check("круглая кисть: мазок-капсула нужной площади", (grown - capsule).abs() < 3.0, &format!("прибавилось {grown:.1} кл., ждали {capsule:.1}"));
                let round = app.map.room_edges().iter().any(|(a, b)| a[0] != b[0] && a[1] != b[1]);
                self.check("стена вокруг круглого мазка скруглена", round, "все стены прямые");
                // Спрей мягкой кистью травой по полу двора.
                app.set_tool(Tool::Floor);
                app.material = 3;
                app.brush = Brush { shape: Tip::Spray, radius: 2.0, hardness: 0.3, flow: 0.6 };
                let (a, b) = (at(app, [4.0, 4.0]), at(app, [8.0, 5.0]));
                self.drag(a, b, PointerButton::Primary);
            }
            40 => {
                let grass = app.map.terrain.iter().find(|c| c.material == 3);
                let soft = grass.is_some_and(|c| c.mask.values().any(|v| v > 20 && v < 230));
                self.check("спрей лёг травой с мягкими краями", soft, &format!("слоёв местности {}", app.map.terrain.len()));
                self.check("мазок — одна правка: Ctrl+Z его снимет", { app.undo(); let gone = !app.map.terrain.iter().any(|c| c.material == 3); app.redo(); gone }, "отмена не сняла спрей");
                // Ластик кругом поперёк капсулы.
                // «Сперва в швы» и «Разнообразие» вместе: обычного такого пола в палитре нет.
                let (map, chosen, steps) = (app.map.clone(), app.material, app.undo_len());
                if let Some(k) = app.map.material_with_seep(chosen, crate::map::Seep::Low) {
                    app.map.materials[k].vary = !app.map.materials[k].vary;
                    app.material = k;
                    app.set_tool(Tool::Dungeon);
                    app.paint((1, 1), (3, 3));
                    let known = app.map.room_floor.iter().all(|c| (c.material as usize) < app.map.materials.len());
                    let back = crate::map::Map::from_json(&app.map.to_json());
                    self.check("комната полом «в швы» — обычным полом, и карта открывается", known && app.map.room_at(2, 2) > 0 && back.is_ok(), &format!("материал в палитре: {known}, {:?}", back.err()));
                    app.set_tool(Tool::Floor);
                    app.material = k;
                    let before = app.undo_len();
                    app.use_floor_texture("builtin:marble_проба");
                    let seeps = app.map.materials[app.material].seep == crate::map::Seep::Low;
                    self.check("новый пол с полки ложится так же и одним шагом отмены", seeps && app.undo_len() == before + 1, &format!("в швы {seeps}, шагов {}", app.undo_len() - before));
                }
                while app.undo_len() > steps {
                    app.undo();
                }
                (app.map, app.material) = (map, chosen);
                app.set_tool(Tool::Erase);
                app.brush = Brush { shape: Tip::Circle, radius: 0.75, hardness: 1.0, flow: 1.0 };
                self.scale = app.map.rooms.area();
                let (a, b) = (at(app, [25.0, 0.5]), at(app, [25.0, 7.5]));
                self.drag(a, b, PointerButton::Primary);
            }
            41 => {
                let left = app.map.rooms.area();
                self.check("ластик прорезал капсулу", left < self.scale - 4.0, &format!("{:.1} → {left:.1}", self.scale));
                let file = self.dir.join("кисти.karta");
                let before = app.map.clone();
                let ok = app.save_to(&file) && app.open_path(&file) && app.map == before;
                let size = std::fs::metadata(&file).map_or(0, |m| m.len());
                self.check("карта с масками сохраняется и открывается", ok && size < 200_000, &format!("{size} байт, {:?}", app.error));
                app.set_tool(Tool::Floor);
                app.brush = Brush { shape: Tip::Circle, radius: 2.0, hardness: 0.3, flow: 1.0 };
                self.hover_at = Some(at(app, [16.0, 3.0]));
            }
            42 => {
                if let Some(p) = self.hover_at.take() {
                    self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(p)]));
                    self.frames.push_back((Modifiers::NONE, vec![]));
                    // Этот же шаг ещё раз — уже со снимком.
                    self.step -= 1;
                    return true;
                }
                self.snap(ctx, "кисти");
            }
            43 => {
                // Свободная фигура, как рисуют от руки: дуга, крюк, перемычка поперёк
                // и квадратная пристройка. Во внутренних углах раньше торчали шипы.
                app.new_map(30, 20);
                app.set_tool(Tool::Dungeon);
                app.material = 0;
                // Дуга, как ведёт рука, перемычка поперёк неё и квадратная пристройка.
                let arc: Vec<[f32; 2]> = (0..=60).map(|k| {
                    let a = (150.0 + k as f32 * 4.5f32).to_radians();
                    [14.0 + 5.5 * a.cos(), 10.0 + 5.0 * a.sin()]
                }).collect();
                let strokes: [(Tip, f32, Vec<[f32; 2]>); 3] = [
                    (Tip::Circle, 1.5, arc),
                    (Tip::Circle, 1.0, vec![[9.0, 8.0], [15.5, 9.5]]),
                    (Tip::Square, 1.5, vec![[22.5, 14.0], [25.0, 14.0]]),
                ];
                for (shape, radius, path) in strokes {
                    app.brush = Brush { shape, radius, hardness: 0.8, flow: 1.0 };
                    app.begin_stroke(path[0]);
                    for &w in &path[1..] {
                        app.stroke_to(w);
                    }
                    app.end_stroke();
                }
                // Излом стены там, где она не идёт по сетке: плавный изгиб — мелкие.
                let mut worst = 0.0f32;
                for line in mask::join(app.map.room_edges()) {
                    for k in 1..line.len().saturating_sub(1) {
                        let (a, b, c) = (line[k - 1], line[k], line[k + 1]);
                        let grid = |p: [f32; 2], q: [f32; 2]| p[0] == q[0] || p[1] == q[1];
                        if grid(a, b) && grid(b, c) {
                            continue;
                        }
                        let (d1, d2) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
                        let cos = (d1[0] * d2[0] + d1[1] * d2[1]) / ((d1[0].hypot(d1[1]) * d2[0].hypot(d2[1])).max(1e-9));
                        worst = worst.max(cos.clamp(-1.0, 1.0).acos().to_degrees());
                    }
                }
                self.check("у свободной фигуры стены без шипов", worst < 50.0, &format!("самый резкий излом {worst:.0}°"));
                let square = app.map.room_edges().iter().filter(|(a, b)| (a[0] == b[0] || a[1] == b[1]) && ((b[0] - a[0]).abs() + (b[1] - a[1]).abs()) > 2.0).count();
                self.check("квадратная кисть оставила прямые стены", square >= 4, &format!("длинных прямых {square}"));
                let c = app.canvas;
                app.cam.fit(c, 30, 20);
                app.cam.zoom_at(c, app.cam.to_screen(c, [17.0, 10.0]), 1.4);
            }
            44 => self.snap(ctx, "от руки"),
            45 => {
                // Изгиб: верхняя стена комнаты наружу, нарисованная стена вниз.
                app.new_map(20, 12);
                app.set_tool(Tool::Dungeon);
                app.brush.shape = Tip::Cells;
                app.material = 0;
                app.paint((2, 2), (8, 6));
                app.map.walls.push(map::Wall { points: vec![[12.0, 3.0], [18.0, 3.0]], closed: false, bends: Vec::new(), low: false, style: None });
                let c = app.canvas;
                app.cam.fit(c, 20, 12);
                self.area = app.map.rooms.area();
                let bend = Modifiers { ctrl: true, shift: true, command: true, ..Modifiers::NONE };
                let (a, b) = (at(app, [5.0, 2.0]), at(app, [5.0, 0.5]));
                self.drag_with(a, b, PointerButton::Primary, bend);
            }
            46 => {
                let grown = app.map.rooms.area() - self.area;
                // Хорда 7, прогиб 1,5: сегмент круга около 7,4 клетки.
                self.check("Ctrl+Shift выгнул стену комнаты наружу", (grown - 7.4).abs() < 1.0 && app.map.room_at(5, 1) == 1, &format!("приросло {grown:.2}, пол {}", app.map.room_at(5, 1)));
                let bend = Modifiers { ctrl: true, shift: true, command: true, ..Modifiers::NONE };
                let (a, b) = (at(app, [15.0, 3.0]), at(app, [15.0, 5.0]));
                self.drag_with(a, b, PointerButton::Primary, bend);
            }
            47 => {
                let h = app.map.walls[0].bend(0);
                self.check("нарисованная стена выгнулась вниз на 2 клетки", h == -2.0, &format!("прогиб {h}"));
                // Ручки: бочка вдвое больше за угол, потом поворот за верхнюю ручку.
                let barrel = app.library.assets[app.library.filter(Kind::Object, "barrel test")[0]].key.clone();
                app.object_asset = Some(barrel);
                app.object_rot = 0.0;
                app.object_scale = 1.0;
                app.place_prop([5.0, 9.5], false);
                app.set_tool(Tool::Select);
                let prop = app.map.props[0].clone();
                let c = prop.corners()[2];
                let far = [prop.pos[0] + (c[0] - prop.pos[0]) * 2.0, prop.pos[1] + (c[1] - prop.pos[1]) * 2.0];
                let (a, b) = (at(app, c), at(app, far));
                self.drag(a, b, PointerButton::Primary);
            }
            48 => {
                let p = app.map.props[0].clone();
                self.check("угловая ручка увеличила бочку вдвое", p.scale == 2.0 && p.pos == [5.0, 9.5], &format!("размер {}, место {:?}", p.scale, p.pos));
                let (_, turn) = grips(&p, TURN_LIFT_PX / app.cam.scale);
                let (a, b) = (at(app, turn), at(app, [p.pos[0] + 3.0, p.pos[1]]));
                self.drag(a, b, PointerButton::Primary);
            }
            49 => {
                let r = app.map.props[0].rot;
                self.check("верхняя ручка повернула бочку на 90°", r == 90.0, &format!("поворот {r}"));
                self.snap(ctx, "изгиб и ручки");
            }
            50 => {
                // Колесо у кисти меняет её размер, а не масштаб карты (как в Dungeondraft).
                app.set_tool(Tool::Dungeon);
                app.brush = Brush { shape: Tip::Circle, radius: 2.0, hardness: 0.8, flow: 1.0 };
                self.area = app.cam.scale;
                let p = at(app, [10.0, 6.0]);
                self.wheel(p, 2.0);
            }
            51 => {
                let (r, same) = (app.brush.radius, app.cam.scale == self.area);
                self.check("колесо увеличило кисть, карта на месте", (r - 3.125).abs() < 1e-3 && same, &format!("радиус {r}, масштаб {} → {}", self.area, app.cam.scale));
                // Alt с колесом — размер выбранной бочки (сейчас 2).
                app.set_tool(Tool::Select);
                app.sel = Some(Sel::Prop(0));
                let alt = Modifiers { alt: true, ..Modifiers::NONE };
                let p = at(app, [10.0, 6.0]);
                self.wheel_with(p, -2.0, alt);
            }
            52 => {
                let s = app.map.props[0].scale;
                self.check("Alt с колесом уменьшил бочку, карта на месте", (s - 2.0 / 1.21).abs() < 1e-3 && app.cam.scale == self.area, &format!("размер {s}"));
                // Двойная дверь с косяком: встроенный косяк подбирается под ширину.
                app.new_map(20, 12);
                app.set_tool(Tool::Dungeon);
                app.brush.shape = Tip::Cells;
                app.paint((2, 2), (9, 7));
                app.door_kind = PortalKind::DoubleDoor;
                app.door_width = 2.0;
                app.door_asset = Some(format!("{}door_wood_iron", crate::library::BUILTIN));
                app.door_frame = Some(format!("{}frame_stone_1", crate::library::BUILTIN));
                app.place_portal([5.0, 2.0]);
                app.door_kind = PortalKind::Opening;
                app.door_width = 1.0;
                app.place_portal([2.0, 4.5]);
                let d = app.map.portals.first().cloned();
                let ok = d.as_ref().is_some_and(|d| d.kind == PortalKind::DoubleDoor && d.a == [4.0, 2.0] && d.b == [6.0, 2.0] && d.frame.as_deref() == Some("builtin:frame_stone_2"));
                self.check("двойная дверь в две клетки с каменным косяком на две", ok, &format!("{d:?}"));
                let o = app.map.portals.get(1).cloned();
                self.check("пустой проём без створки, косяк на клетку", o.as_ref().is_some_and(|o| o.kind == PortalKind::Opening && o.asset.is_none() && o.frame.as_deref() == Some("builtin:frame_stone_1")), &format!("{o:?}"));
                // Объединение: бочка и ящик — в один объект.
                let key = |name: &str| format!("{}{name}", crate::library::BUILTIN);
                app.object_rot = 0.0;
                app.object_scale = 1.0;
                app.object_asset = Some(key("barrel"));
                app.place_prop([4.0, 4.0], false);
                app.object_asset = Some(key("crate"));
                app.place_prop([5.0, 4.0], false);
                app.picked = vec![0, 1];
                app.bake_picked();
                let p = app.map.props.first().cloned();
                let ok = app.map.props.len() == 1 && p.as_ref().is_some_and(|p| std::path::Path::new(&p.asset).is_file() && (p.size[0] - 2.0).abs() < 0.05 && p.pos == [4.5, 4.0]);
                self.check("бочка и ящик объединились в один объект 2×1", ok, &format!("{p:?}, {:?}", app.error));
                // Разброс: мазок по полу насыпает мешки и бочки, не вплотную.
                app.set_tool(Tool::Scatter);
                app.scatter.set = vec![key("sacks"), key("barrel")];
                app.scatter.radius = 1.5;
                app.scatter.density = 1.5;
                app.scatter.spacing = 0.9;
                let (a, b) = (at(app, [12.0, 9.0]), at(app, [18.0, 9.0]));
                self.drag(a, b, PointerButton::Primary);
            }
            53 => {
                let n = app.map.props.len() - 1;
                let set = &app.scatter.set;
                let pts: Vec<&map::Prop> = app.map.props.iter().filter(|p| set.contains(&p.asset)).collect();
                let tight = pts.iter().enumerate().any(|(i, p)| pts[i + 1..].iter().any(|q| ((p.pos[0] - q.pos[0]).powi(2) + (p.pos[1] - q.pos[1]).powi(2)).sqrt() < 0.3));
                self.check("разброс насыпал объекты из набора, не друг на друга", n >= 4 && pts.len() == n && !tight, &format!("насыпано {n}, вплотную {tight}"));
                let c = app.canvas;
                app.cam.fit(c, 20, 12);
                self.resume_at = now + 0.3;
            }
            54 => self.snap(ctx, "двери, объединение, разброс"),
            55 => {
                // Дорога от руки и круглая комната протяжкой рамки.
                app.new_map(20, 12);
                app.set_tool(Tool::Dungeon);
                app.brush.shape = Tip::Oval;
                app.paint((2, 2), (8, 8));
                app.set_tool(Tool::Path);
                app.material = 2;
                let pts = [[1.0, 10.5], [6.0, 9.0], [12.0, 10.0], [19.0, 4.0]].map(|w| at(app, w));
                self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(pts[0])]));
                self.frames.push_back((Modifiers::NONE, vec![Self::button(pts[0], PointerButton::Primary, true)]));
                for k in 0..3 {
                    for i in 1..=6 {
                        let p = pts[k] + (pts[k + 1] - pts[k]) * (i as f32 / 6.0);
                        self.frames.push_back((Modifiers::NONE, vec![Event::PointerMoved(p)]));
                    }
                }
                self.frames.push_back((Modifiers::NONE, vec![Self::button(pts[3], PointerButton::Primary, false)]));
                self.frames.push_back((Modifiers::NONE, vec![]));
            }
            56 => {
                let round = app.map.room_at(5, 5) != 0 && app.map.room_at(2, 2) == 0 && app.map.room_at(5, 2) != 0;
                self.check("овал протяжкой — круглая комната 7×7", round, &format!("углы {} середина {}", app.map.room_at(2, 2), app.map.room_at(5, 5)));
                let p = app.map.paths.first().cloned();
                let ok = app.map.paths.len() == 1 && p.as_ref().is_some_and(|p| p.points.len() >= 8 && p.material == 2 && p.distance([12.0, 10.0]) < 0.6);
                self.check("протяжка «Дорогой» положила плавную дорогу", ok, &format!("{:?}", p.map(|p| (p.points.len(), p.material))));
                app.sel = None;
                self.resume_at = now + 0.3;
            }
            57 => self.snap(ctx, "круглая комната и дорога"),
            58 => {
                // Тень кистью, подпись, второй этаж.
                app.set_tool(Tool::Shade);
                app.brush.shape = Tip::Cells;
                app.shade_level = 0.6;
                app.paint((10, 1), (13, 3));
                let dark = app.map.shade.as_ref().map_or(0, |m| m.get(11 * mask::RES as isize, 2 * mask::RES as isize));
                self.check("тень 60% легла прямоугольником", dark == 153, &format!("{dark}"));
                // Рельеф: жёсткий прямоугольник — плато с обрывом, мазок «Опустить» — ложбина.
                app.set_tool(Tool::Relief);
                app.relief_mode = crate::app::ReliefMode::Raise;
                app.relief_height = 2.0;
                app.brush.hardness = 1.0;
                // Внутри карты 20×12: на клетках 20–24 и 30–34 рамка и мазок с
                // 10 ноября ложились за край, и проверка ни разу не проходила.
                app.paint((15, 1), (18, 4));
                let top = app.map.relief.as_ref().map_or(0.0, |r| r.at([17.0, 3.0]));
                let cliffs = app.map.relief.as_ref().map_or(0, |r| crate::relief::edges(r).iter().filter(|e| e.kind == crate::relief::EdgeKind::Cliff).count());
                self.check("«Рельеф» рамкой поднял плато на 2 яруса с обрывом", (top - 2.0).abs() < 0.05 && cliffs > 0, &format!("высота {top}, обрывов {cliffs}"));
                app.relief_mode = crate::app::ReliefMode::Lower;
                app.brush.shape = Tip::Circle;
                app.brush.flow = 1.0;
                app.brush.radius = 1.5;
                app.brush.hardness = 0.3;
                app.begin_stroke([13.0, 9.0]);
                app.stroke_to([17.0, 9.0]);
                app.stroke_to([17.0, 9.0]);
                app.end_stroke();
                let low = app.map.relief.as_ref().map_or(0.0, |r| r.at([15.0, 9.0]));
                self.check("мазок «Опустить» — ложбина не глубже 2 клеток", (-2.05..-1.0).contains(&low), &format!("{low}"));
                // Кромки с полки уходят в рельеф карты; «Заливать полом» кладёт пол под поднятое.
                let snow = format!("{}wall_ridge_snow", crate::library::BUILTIN);
                app.set_relief_strip(crate::library::Strip::Ridge, snow.clone());
                let strip = app.map.relief.as_ref().is_some_and(|r| r.ridge == snow) && app.relief_strips[1] == snow;
                app.set_relief_strip(crate::library::Strip::Ridge, String::new());
                let back = app.map.relief.as_ref().is_some_and(|r| r.ridge.is_empty());
                self.check("кромка рельефа с полки: гребень сменился и вернулся встроенным", strip && back, &format!("{strip} {back}"));
                let before = app.map.floor_at(11, 6);
                app.material = 1.min(app.map.materials.len() - 1);
                app.relief_fill = true;
                app.relief_mode = crate::app::ReliefMode::Raise;
                app.brush.shape = Tip::Cells;
                app.brush.hardness = 1.0;
                app.paint((10, 5), (12, 7));
                let filled = app.map.floor_at(11, 6);
                app.relief_fill = false;
                self.check("«Заливать полом»: под поднятым — выбранный пол", filled == app.material as u8 + 1 && filled != before, &format!("было {before}, стало {filled}"));
                app.set_tool(Tool::Text);
                app.label_style.text = "Колодец".into();
                let p = at(app, [15.0, 7.0]);
                self.click(p);
                self.resume_at = now + CLICK_GAP;
            }
            59 => {
                let l = app.map.labels.first().cloned();
                self.check("щелчок «Подписью» поставил подпись", l.as_ref().is_some_and(|l| l.text == "Колодец" && (l.pos[0] - 15.0).abs() < 0.6), &format!("{l:?}"));
                app.add_level(true);
                let up = app.level == 1 && app.levels.len() == 2 && app.map.labels.is_empty();
                app.set_tool(Tool::Dungeon);
                app.brush.shape = Tip::Cells;
                app.paint((3, 3), (6, 6));
                app.switch_level(0);
                let below = app.map.labels.len() == 1 && app.levels[1].room_at(4, 4) != 0;
                // Отмена правки второго этажа сама переводит на него.
                app.undo();
                let undone = app.level == 1 && app.map.room_at(4, 4) == 0;
                app.redo();
                let proj = app.project();
                self.check("второй этаж: свой пол, отмена переходит на этаж, в файле два этажа", up && below && undone && proj.levels.len() == 1 && proj.levels[0].room_at(4, 4) != 0, &format!("up {up} below {below} undone {undone}"));
                app.sel = None;
                self.resume_at = now + 0.3;
            }
            60 => self.snap(ctx, "второй этаж поверх первого"),
            61 => {
                // Крыши: протяжка рамкой ставит двускатную над домом, вторая — шатёр.
                app.switch_level(0);
                app.set_tool(Tool::Dungeon);
                app.brush.shape = Tip::Cells;
                app.paint((10, 5), (16, 9));
                app.set_tool(Tool::Roof);
                // Панель «Крыши» другой ширины — холст сдвинется; точки — после кадра.
                self.resume_at = now + 0.2;
                self.world = [-1.0, 0.0];
            }
            62 if self.world[0] < 0.0 => {
                self.world = [0.0, 0.0];
                let (a, b) = (at(app, [10.5, 5.5]), at(app, [16.5, 9.5]));
                self.drag(a, b, PointerButton::Primary);
                self.step -= 1;
            }
            62 => {
                let r = app.map.roofs.first().cloned();
                let ok = r.as_ref().is_some_and(|r| r.a == [10.0, 5.0] && r.b == [17.0, 10.0] && r.shape == map::RoofShape::Gable);
                self.check("протяжка «Крышей» поставила двускатную над домом", ok, &format!("{r:?}"));
                // Шатёр рядом, слуховое разнообразие покрытий — черепица и сланец.
                app.roof_style.shape = map::RoofShape::Tent;
                app.roof_style.paint = format!("{}roof_slate_blue", crate::library::BUILTIN);
                app.place_roof((2, 2), (5, 5));
                app.roof_style.shape = map::RoofShape::Hip;
                app.roof_style.paint = format!("{}roof_thatch", crate::library::BUILTIN);
                app.place_roof((7, 1), (16, 3));
                // С инструментом стен крыши полупрозрачны и не мешают выбрать стену.
                app.set_tool(Tool::Wall);
                let ghost = app.roof_alpha() < 1.0 && !matches!(app.pick([12.0, 7.0]), Some(Sel::Roof(_)));
                app.set_tool(Tool::Select);
                let solid = matches!(app.pick([12.0, 7.0]), Some(Sel::Roof(0)));
                self.check("крыша видна в «Выборе» и прозрачна для стен", ghost && solid, &format!("ghost {ghost} solid {solid}"));
                // Крыша OSM у правого края: Г-образный дом вальмой и шатёр-часть на нём.
                let slate = format!("{}roof_slate_blue", crate::library::BUILTIN);
                let piece = |ring: Vec<[f32; 2]>, form, height| map::RoofPiece { rings: vec![ring], form, paint: slate.clone(), height, eaves: 1.0, down: None, across: false, overhang: None };
                let house = vec![[17.0, 4.0], [20.0, 4.0], [20.0, 11.0], [18.5, 11.0], [18.5, 8.0], [17.0, 8.0]];
                let tower = vec![[17.5, 5.0], [19.5, 5.0], [19.5, 7.0], [17.5, 7.0]];
                app.map.outline_roofs.push(map::OutlineRoof { pieces: vec![piece(house, map::RoofForm::Pitched, 2.0), piece(tower, map::RoofForm::Spire, 4.0)] });
                let n = app.map.outline_roofs.len() - 1;
                let picked = (app.pick([19.5, 10.0]), app.pick([18.5, 6.0]));
                app.set_tool(Tool::Wall);
                let through = app.pick([19.5, 10.0]);
                app.set_tool(Tool::Roof);
                let ok = picked == (Some(Sel::Outline(n, 0)), Some(Sel::Outline(n, 1))) && !matches!(through, Some(Sel::Outline(..)));
                self.check("крыша OSM и её часть выбираются, для стен прозрачны", ok, &format!("{picked:?} {through:?}"));
                // Вид меняется, односкатная получает скат, R его поворачивает.
                app.sel = Some(Sel::Outline(n, 0));
                app.rotate();
                let still = app.map.outline_roofs[n].pieces[0].clone();
                app.map.outline_roofs[n].pieces[0].form = map::RoofForm::Shed;
                app.map.outline_roofs[n].pieces[0].fit_form();
                let d0 = app.map.outline_roofs[n].pieces[0].down;
                app.rotate();
                let d1 = app.map.outline_roofs[n].pieces[0].down;
                // Самая длинная сторона — правая (7 клеток): скат от неё влево, после R — вверх.
                let near = |d: Option<[f32; 2]>, e: [f32; 2]| d.is_some_and(|d| (d[0] - e[0]).abs() < 1e-4 && (d[1] - e[1]).abs() < 1e-4);
                let ok = still.form == map::RoofForm::Pitched && !still.across && near(d0, [-1.0, 0.0]) && near(d1, [0.0, -1.0]);
                self.check("вальма не вертится, у односкатной скат от длинной стороны и R его поворачивает", ok, &format!("{d0:?} → {d1:?}"));
                app.map.outline_roofs[n].pieces[0] = still;
                // Delete на части убирает только её, на доме — крышу целиком; правка откатывается.
                app.sel = Some(Sel::Outline(n, 1));
                app.delete_selected();
                let parts = app.map.outline_roofs.get(n).map(|r| r.pieces.len());
                app.sel = Some(Sel::Outline(n, 0));
                app.delete_selected();
                let gone = app.map.outline_roofs.len() == n;
                app.undo();
                app.undo();
                let back = app.map.outline_roofs.get(n).map(|r| r.pieces.len());
                self.check("Delete убирает часть крыши OSM или крышу целиком, отмена возвращает", parts == Some(1) && gone && back == Some(2), &format!("{parts:?} {gone} {back:?}"));
                // На снимке — выбранная крыша OSM и её панель.
                app.sel = Some(Sel::Outline(n, 0));
                self.resume_at = now + 0.4;
            }
            63 => self.snap(ctx, "крыши"),
            64 => {
                app.sel = None;
                // Стрелка ячейки «Кисть» открывает её режимы.
                let h = (app.canvas.height() / 7.0).floor();
                self.click(egui::pos2(56.0, app.canvas.top() + h * 1.5));
                self.resume_at = now + CLICK_GAP;
            }
            65 => {
                self.check("стрелка открыла режимы кисти", app.fly == Some(1), &format!("{:?}", app.fly));
                self.snap(ctx, "режимы кисти");
            }
            66 => {
                // Вторая строка списка — «Местность».
                let h = (app.canvas.height() / 7.0).floor();
                self.click(egui::pos2(130.0, app.canvas.top() + h + 36.0));
                self.resume_at = now + CLICK_GAP;
            }
            67 => {
                self.check("режим выбран, список закрылся, ячейка помнит его", app.tool == Tool::Floor && app.fly.is_none() && app.group_last[1] == Tool::Floor, &format!("{:?} {:?}", app.tool, app.fly));
                let h = (app.canvas.height() / 7.0).floor();
                self.click(egui::pos2(40.0, app.canvas.top() + h * 0.5));
                self.resume_at = now + CLICK_GAP;
            }
            68 => {
                self.check("щелчок по ячейке выбрал её инструмент", app.tool == Tool::Select, &format!("{:?}", app.tool));
                let h = (app.canvas.height() / 7.0).floor();
                self.click(egui::pos2(40.0, app.canvas.top() + h * 1.5));
                self.resume_at = now + CLICK_GAP;
            }
            69 => {
                self.check("ячейка вернула последний режим", app.tool == Tool::Floor, &format!("{:?}", app.tool));
                app.set_tool(Tool::Object);
                app.query = "сундук".into();
                self.resume_at = now + 0.3;
            }
            70 => {
                // Три сундука лежат в библиотеке одной миниатюрой, щелчок открывает шторку.
                self.click(app.first_thumb.center());
                self.resume_at = now + CLICK_GAP;
            }
            71 => {
                let n = app.drawer.as_ref().map_or(0, |d| d.0.len());
                self.check("шторка показала варианты сундука", n == 3, &format!("{n}"));
                self.snap(ctx, "шторка вариантов");
            }
            72 => {
                if app.drawer.is_some() {
                    // Вторая миниатюра шторки: поля рамки, первая миниатюра и середина второй.
                    let r = app.drawer_area;
                    self.click(egui::pos2(r.left() + 8.0 + 96.0 + 4.0 + 48.0, r.top() + 8.0 + 48.0));
                }
                self.resume_at = now + CLICK_GAP;
            }
            73 => {
                let got = app.object_asset.clone().unwrap_or_default();
                self.check("вариант из шторки выбран, шторка закрылась", got.contains("chest") && app.drawer.is_none(), &got);
                app.query.clear();
            }
            74 => {
                // Свой свет предмета: лампа со своим радиусом и ритмом — раздел в панели раскрыт.
                app.set_tool(Tool::Select);
                app.checkpoint();
                let w = app.cam.to_world(app.canvas, app.canvas.center());
                let own = map::GlowTune { radius: Some(4.0), animation: Some("pulse".into()), speed: Some(2), ..Default::default() };
                app.map.props.push(map::Prop {
                    asset: format!("{}street_lamp", crate::library::BUILTIN),
                    pos: [w[0].floor() + 0.5, w[1].floor() + 0.5],
                    size: [1.0, 1.0],
                    rot: 0.0,
                    scale: 1.0,
                    shadow: None,
                    light: Some(map::Glow::Alarm),
                    canopy: None,
                    layer: None,
                    tint: None,
                    open: None,
                    glow: Some(own),
                    sunk: None,
                    flip: false,
                    inspect: None,
                    ground: false,
                });
                app.sel = Some(Sel::Prop(app.map.props.len() - 1));
                self.resume_at = now + 0.3;
            }
            75 => {
                let shine = app.map.props.last().and_then(|p| p.shine());
                let ok = shine.as_ref().is_some_and(|s| s.dim == 4.0 && s.animation == "pulse" && s.tempo == (2, 8) && s.color == "#ff3020");
                self.check("свой свет лампы: радиус 4 и пульс на скорости 2, цвет и сила — от вида «тревога»", ok, &format!("{shine:?}"));
                self.snap(ctx, "свой свет");
            }
            76 => {
                // Тот же предмет наполовину в воде.
                if let Some(p) = app.map.props.last_mut() {
                    p.sunk = Some(0.5);
                }
                self.resume_at = now + 0.2;
            }
            77 => {
                let p = app.map.props.last();
                self.check("предмет в воде: тени нет, сухой верх — своим тайлом", p.is_some_and(|p| !p.casts_shadow() && p.own_tile() && p.sunk() == 0.5), "");
                self.snap(ctx, "под водой");
            }
            78 => {
                // Меню «Биом»: свет сцены рядом со звуком места.
                self.click(app.biome_button.center());
                self.resume_at = now + CLICK_GAP;
            }
            79 => {
                self.check("кнопка «Биом» на месте", app.biome_button.is_positive(), &format!("{:?}", app.biome_button));
                self.snap(ctx, "свет сцены");
            }
            80 => {
                // Второй щелчок по кнопке закрывает меню.
                self.click(app.biome_button.center());
                self.resume_at = now + CLICK_GAP;
            }
            81 => {
                // Помост: инструмент «Крыша» в режиме помоста ставит его рамкой — на свободном
                // месте внизу слева, где нет крыш.
                app.set_tool(Tool::Roof);
                app.platform_mode = true;
                app.sel = None;
                let (x, y) = (3.0, 9.0);
                self.world = [x, y];
                let (a, b) = (cell(app, x - 1.0, y - 1.0), cell(app, x + 2.0, y + 1.0));
                self.drag(a, b, PointerButton::Primary);
            }
            82 => {
                let got = app.map.platforms.first().map(|p| p.bounds());
                let [x, y] = self.world;
                let ok = app.map.platforms.len() == 1 && got == Some(([x - 1.0, y - 1.0], [x + 3.0, y + 2.0]));
                self.check("рамка в режиме помоста поставила помост 4×3 клетки", ok, &format!("{got:?}, помостов {}", app.map.platforms.len()));
                self.snap(ctx, "помост");
            }
            83 => self.key(Key::Z, CTRL),
            84 => {
                self.check("Ctrl+Z убрал помост", app.map.platforms.is_empty(), &format!("помостов {}", app.map.platforms.len()));
                // Снова рамка: новый помост сразу выбран.
                let (a, b) = (cell(app, 2.0, 8.0), cell(app, 5.0, 10.0));
                self.drag(a, b, PointerButton::Primary);
            }
            85 => {
                let ok = app.map.platforms.len() == 1 && app.sel == Some(Sel::Platform(0));
                self.check("новый помост сразу выбран", ok, &format!("{:?}, помостов {}", app.sel, app.map.platforms.len()));
                // Кнопка «＋ лестница» — и щелчок под нижним краем.
                app.platform_put = Some(crate::app::PlatformPut::Stair);
                self.click(at(app, [4.0, 11.3]));
            }
            86 => {
                let st = app.map.platforms.first().map(|p| p.stairs.clone()).unwrap_or_default();
                let down = app.map.platforms.first().and_then(|p| st.first().and_then(|s| crate::platform::stair_geo(&p.points, s))).map(|g| g.nrm);
                let ok = st.len() == 1 && down.is_some_and(|n| (n[1] - 1.0).abs() < 1e-4) && app.platform_put.is_none();
                self.check("щелчок у нижнего края поставил лестницу вниз", ok, &format!("{st:?} {down:?}"));
                self.click(at(app, [9.5, 10.0]));
            }
            87 => {
                self.check("щелчок мимо помоста снял выбор", app.sel.is_none(), &format!("{:?}", app.sel));
                self.click(at(app, [3.0, 9.0]));
            }
            88 => {
                self.check("щелчок по помосту выбрал его", app.sel == Some(Sel::Platform(0)), &format!("{:?}", app.sel));
                self.drag(at(app, [3.0, 9.0]), at(app, [5.0, 9.0]), PointerButton::Primary);
            }
            89 => {
                let p = app.map.platforms.first();
                let ok = p.is_some_and(|p| p.bounds() == ([4.0, 8.0], [8.0, 11.0]) && p.stairs.first().is_some_and(|s| (s.at[0] - 6.0).abs() < 1e-4));
                self.check("протяжка за выбранный помост сдвинула его с лестницей на 2 клетки", ok, &format!("{:?}", p.map(|p| (p.bounds(), p.stairs.clone()))));
                app.platform_put = Some(crate::app::PlatformPut::Grate);
                self.click(at(app, [6.0, 7.8]));
            }
            90 => {
                let n = app.map.platforms.first().map_or(0, |p| p.grates.len());
                self.check("щелчок у верхнего края положил решётку", n == 1, &format!("решёток {n}"));
                if let Some(p) = app.map.platforms.first_mut() {
                    p.rail = true;
                    p.lights = Some(crate::platform::cyan());
                }
                self.snap(ctx, "помост с перилами");
            }
            91 => self.key(Key::Delete, Modifiers::NONE),
            92 => {
                self.check("Delete убрал выбранный помост", app.map.platforms.is_empty(), &format!("помостов {}", app.map.platforms.len()));
                app.platform_mode = false;
                // Префаб: два предмета рядом, выбранные группой, — кнопкой «Сохранить префабом».
                if let Some(b) = app.map.props.first().cloned() {
                    app.map.props.push(crate::map::Prop { pos: [4.0, 10.0], ..b.clone() });
                    app.map.props.push(crate::map::Prop { pos: [5.5, 10.0], rot: 90.0, ..b });
                }
                let n = app.map.props.len();
                let idx = vec![n.saturating_sub(2), n.saturating_sub(1)];
                let saved = app.save_prefab("Проба набора", &idx);
                let file = saved.as_ref().ok().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().into_owned());
                self.check("выбранное сохранилось префабом с именем файла латиницей", n >= 2 && file.as_deref() == Some("Proba_nabora.json") && app.prefabs.iter().any(|(_, p)| p.name == "Проба набора" && p.props.len() == 2), &format!("{saved:?}"));
                // На полке — вкладка «Префабы»; щелчок по префабу берёт инструмент «Объект».
                app.prefab_shelf = true;
                app.object_prefab = app.prefabs.iter().position(|(_, p)| p.name == "Проба набора");
                app.set_tool(Tool::Object);
                app.picked.clear();
                self.world = [n as f32, 0.0];
                self.click(cell(app, 3.0, 9.0));
            }
            93 => {
                let before = self.world[0] as usize;
                let ok = app.map.props.len() == before + 2 && app.picked.len() == 2;
                self.check("щелчок поставил префаб целиком, набор выбран группой", ok, &format!("предметов {} (было {before}), выбрано {}", app.map.props.len(), app.picked.len()));
                self.snap(ctx, "префаб");
            }
            94 => self.key(Key::Z, CTRL),
            95 => {
                let before = self.world[0] as usize;
                self.check("Ctrl+Z убрал префаб одним шагом", app.map.props.len() == before, &format!("предметов {}", app.map.props.len()));
                app.object_prefab = None;
                app.prefab_shelf = false;
                // Образец поверх карты и эскиз в окошке: пурпурная клетка 4×4 на всю карту.
                let pic = self.dir.join("образец.png");
                let img = image::RgbaImage::from_fn(64, 64, |x, y| if (x / 16 + y / 16) % 2 == 0 { image::Rgba([230, 40, 200, 255]) } else { image::Rgba([40, 200, 230, 255]) });
                let _ = img.save(&pic);
                let path = pic.to_string_lossy().into_owned();
                app.map.trace = Some(crate::map::Trace { opacity: 0.4, ..crate::map::Trace::new(path.clone(), app.map.width) });
                app.map.sketch = path;
                app.sketch_open = true;
                self.resume_at = now + 1.0;
            }
            96 => {
                let path = app.map.sketch.clone();
                app.ref_pic(ctx, &path);
                self.resume_at = now + 0.5;
            }
            97 => {
                let path = app.map.sketch.clone();
                self.check("образец и эскиз загрузились", app.ref_pic(ctx, &path).is_some_and(|(_, s)| s == [64, 64]), &path);
                self.snap(ctx, "образец и эскиз");
            }
            98 => {
                app.map.trace = None;
                app.map.sketch.clear();
                app.set_tool(Tool::Dungeon);
                self.resume_at = now + 0.3;
            }
            99 => self.snap(ctx, "кисть подземелья"),
            100 => {
                app.set_tool(Tool::Relief);
                app.relief_strip = Some(crate::library::Strip::Face);
                app.browse = crate::library::Kind::Wall;
                app.relief_fill = true;
                self.resume_at = now + 0.3;
            }
            101 => {
                let found = app.filtered().to_vec();
                let shelf = found.iter().map(|&i| app.library.assets[i].key.clone()).collect::<Vec<_>>();
                let ok = !shelf.is_empty() && shelf.iter().all(|k| crate::library::Strip::Face.fits(k));
                self.check("кромка «стенка обрыва»: на полке стен только стенки", ok, &format!("{shelf:?}"));
                self.snap(ctx, "рельеф: кромки");
            }
            102 => {
                app.relief_strip = None;
                app.relief_fill = false;
                app.set_tool(Tool::Select);
            }
            103 => {
                // «Выбор» берёт всё: кусок местности и помост. Трава на всю карту, пруд 2×2.
                app.new_map(20, 12);
                app.set_tool(Tool::Select);
                let (w, h) = (app.map.rooms.w, app.map.rooms.h);
                app.map.paint(crate::map::Layer::Floor, 3, &crate::mask::cells(w, h, (0, 0), (19, 11)));
                app.map.paint(crate::map::Layer::Floor, 5, &crate::mask::cells(w, h, (8, 4), (9, 5)));
                let i = app.place_platform((14, 7), (16, 9));
                app.sel = None;
                self.world = [i as f32, 0.0];
                self.resume_at = now + 0.3;
            }
            104 => self.click(at(app, [8.5, 4.5])),
            105 => {
                let r = app.ground_sel().map(|g| g.cells());
                self.check("щелчок по пруду выбрал кусок местности", app.sel == Some(Sel::Ground) && r == Some([8.0, 4.0, 10.0, 6.0]), &format!("{:?} {r:?}", app.sel));
                self.snap(ctx, "кусок местности");
                // Правая ручка рамки — вширь на 2 клетки.
                self.drag(at(app, [10.0, 5.0]), at(app, [12.0, 5.0]), PointerButton::Primary);
            }
            106 => {
                let r = app.ground_sel().map(|g| g.cells());
                let water = |app: &App, x: f32, y: f32| ground_share(app, 5, x, y);
                let ok = r == Some([8.0, 4.0, 12.0, 6.0]) && water(app, 11.5, 4.5) == 255 && water(app, 12.5, 4.5) == 0;
                self.check("ручка растянула пруд до 4×2", ok, &format!("{r:?}, вода {} / {}", water(app, 11.5, 4.5), water(app, 12.5, 4.5)));
                self.snap(ctx, "пруд растянут");
                // За тело — вниз на 3 клетки.
                self.drag(at(app, [9.0, 5.0]), at(app, [9.0, 8.0]), PointerButton::Primary);
            }
            107 => {
                let r = app.ground_sel().map(|g| g.cells());
                let ok = r == Some([8.0, 7.0, 12.0, 9.0]) && ground_share(app, 5, 9.0, 7.5) == 255 && ground_share(app, 5, 9.0, 4.5) == 0 && ground_share(app, 3, 9.0, 4.5) == 255;
                self.check("протяжка сдвинула пруд, на старом месте трава", ok, &format!("{r:?}"));
                self.key(Key::Z, CTRL);
            }
            108 => {
                let ok = ground_share(app, 5, 11.5, 4.5) == 255 && ground_share(app, 5, 9.0, 7.5) == 0 && app.sel.is_none();
                self.check("Ctrl+Z вернул пруд на место и снял выбор", ok, &format!("{:?}", app.sel));
                self.click(at(app, [15.5, 8.5]));
            }
            109 => {
                let i = self.world[0] as usize;
                self.check("щелчок «Выбором» по помосту выбрал его", app.sel == Some(Sel::Platform(i)), &format!("{:?}", app.sel));
                self.drag(at(app, [15.5, 8.5]), at(app, [15.5, 6.5]), PointerButton::Primary);
            }
            110 => {
                let b = app.map.platforms.first().map(|p| p.bounds());
                self.check("«Выбор» тащит помост", b == Some(([14.0, 5.0], [17.0, 8.0])), &format!("{b:?}"));
                // Бордюр: «Стена» с галочкой ставит низкую тонкую стенку.
                app.set_tool(Tool::Wall);
                app.wall_low = true;
                self.click(at(app, [2.0, 2.0]));
                self.click(at(app, [6.0, 2.0]));
                self.key(Key::Enter, Modifiers::NONE);
            }
            111 => {
                let w = app.map.walls.last();
                let ok = w.is_some_and(|w| w.low && w.style.as_ref().is_some_and(|s| s.width <= crate::app::CURB_WIDTH + 1e-6) && w.points == vec![[2.0, 2.0], [6.0, 2.0]]);
                self.check("«Стена» с галочкой «Бордюр» поставила низкую тонкую стенку", ok, &format!("{:?}", w.map(|w| (w.low, w.style.clone(), w.points.clone()))));
                app.wall_low = false;
                self.snap(ctx, "бордюр");
            }
            112 => {
                // Щелчок по стенке помоста (нижний край, y = 8, стенка 0,25 наружу) — выбран край.
                app.set_tool(Tool::Select);
                app.sel = None;
                self.click(at(app, [15.5, 8.12]));
            }
            113 => {
                let i = self.world[0] as usize;
                let bottom = app.map.platforms.get(i).map(|p| crate::platform::tidy(&p.points)).and_then(|p| (0..p.len()).find(|&k| p[k][1] == 8.0 && p[(k + 1) % p.len()][1] == 8.0));
                let ok = bottom.is_some_and(|k| app.sel == Some(Sel::PlatformEdge(i, k)));
                self.check("щелчок по стенке помоста выбрал этот край", ok, &format!("{:?}, нижний край {bottom:?}", app.sel));
                self.snap(ctx, "край помоста");
            }
            114 => self.key(Key::Delete, Modifiers::NONE),
            115 => {
                let i = self.world[0] as usize;
                let open = app.map.platforms.get(i).map(|p| p.open.clone()).unwrap_or_default();
                let free = if i < app.map.platforms.len() { app.platform_free(i) } else { Vec::new() };
                let ok = open.len() == 1 && free.get(open[0]) == Some(&false) && free.iter().filter(|&&f| f).count() == 3 && matches!(app.sel, Some(Sel::PlatformEdge(..)));
                self.check("Delete убрал стенку только у этого края, помост на месте", ok, &format!("open {open:?}, free {free:?}, {:?}", app.sel));
                self.snap(ctx, "край без стенки");
            }
            116 => self.key(Key::Z, CTRL),
            117 => {
                let i = self.world[0] as usize;
                let open = app.map.platforms.get(i).map(|p| p.open.clone()).unwrap_or_default();
                self.check("Ctrl+Z вернул стенку", open.is_empty(), &format!("{open:?}"));
                // Стена без привязки и ровная линия с Shift, как в Paint.
                app.new_map(20, 12);
                app.set_tool(Tool::Wall);
                app.settings.snap = false;
                self.resume_at = now + 0.3;
            }
            118 => {
                self.click(at(app, [2.3, 2.6]));
                let shift = Modifiers { shift: true, ..Modifiers::NONE };
                self.click_with(at(app, [6.7, 3.1]), shift);
                self.key(Key::Enter, Modifiers::NONE);
            }
            119 => {
                let pts = app.map.walls.first().map(|w| w.points.clone()).unwrap_or_default();
                let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.03 && (a[1] - b[1]).abs() < 0.03;
                let ok = pts.len() == 2 && near(pts[0], [2.3, 2.6]) && near(pts[1], [6.7, 2.6]) && pts[0][1] == pts[1][1];
                self.check("без привязки стена встала где щёлкнули, Shift выровнял её по горизонтали", ok, &format!("{pts:?}"));
                // S — привязка, G — сетка (как в Dungeondraft).
                self.key(Key::S, Modifiers::NONE);
                self.key(Key::G, Modifiers::NONE);
            }
            120 => {
                self.check("S включил привязку, G спрятал сетку", app.settings.snap && !app.settings.grid, &format!("привязка {}, сетка {}", app.settings.snap, app.settings.grid));
                self.key(Key::G, Modifiers::NONE);
                // Ctrl у конца стены — продолжить её.
                let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
                let end = app.map.walls.first().map_or([6.7, 2.6], |w| w.points[1]);
                self.click_with(at(app, end), ctrl);
                self.click(at(app, [7.0, 5.0]));
                self.key(Key::Enter, Modifiers::NONE);
            }
            121 => {
                let w = app.map.walls.first().map(|w| w.points.clone()).unwrap_or_default();
                let ok = app.settings.grid && app.map.walls.len() == 1 && w.len() == 3 && w[2] == [7.0, 5.0];
                self.check("Ctrl у конца продолжил ту же стену, новая вершина — на узле", ok, &format!("стен {}, {w:?}", app.map.walls.len()));
                // R — линейка: протяжка меряет и ничего не ставит.
                self.key(Key::R, Modifiers::NONE);
                self.drag(at(app, [2.5, 8.5]), at(app, [6.5, 8.5]), PointerButton::Primary);
            }
            122 => {
                let text = app.ruler_line.map(|(a, b)| crate::app::ruler_text(a, b));
                let ok = app.ruler && text.as_deref() == Some("4.0 кл. · 20 фт") && app.map.walls.len() == 1;
                self.check("R — линейка: 4 клетки, 20 футов, карта не тронута", ok, &format!("{text:?}"));
                self.snap(ctx, "линейка");
            }
            123 => {
                self.key(Key::Escape, Modifiers::NONE);
                // L — свет поверх вида.
                app.map.props.push(crate::map::Prop { asset: format!("{}campfire", crate::library::BUILTIN), pos: [12.0, 6.0], size: [1.0, 1.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
                app.touch();
                self.key(Key::L, Modifiers::NONE);
                self.resume_at = now + 0.5;
            }
            124 => {
                self.check("Escape убрал линейку, L включил свет", !app.ruler && app.light_view, &format!("линейка {}, свет {}", app.ruler, app.light_view));
                self.snap(ctx, "свет");
            }
            125 => {
                self.key(Key::L, Modifiers::NONE);
                // X — «Выбор» и обратно к прежнему инструменту.
                app.set_tool(Tool::Wall);
                self.key(Key::X, Modifiers::NONE);
            }
            126 => {
                let first = app.tool;
                self.key(Key::X, Modifiers::NONE);
                self.world = [if first == Tool::Select { 1.0 } else { 0.0 }, 0.0];
            }
            127 => {
                let ok = self.world[0] == 1.0 && app.tool == Tool::Wall && !app.light_view;
                self.check("X — «Выбор», второй X — обратно к стене; L выключил свет", ok, &format!("{:?}", app.tool));
                // 7 — слой «над стенами» для новых; зажатая A — отражённым.
                let barrel = app.library.assets[app.library.filter(Kind::Object, "barrel test")[0]].key.clone();
                app.object_asset = Some(barrel);
                app.set_tool(Tool::Object);
                self.key(Key::Num7, Modifiers::NONE);
                self.hold(Key::A, true);
                self.click(at(app, [10.0, 9.0]));
                self.hold(Key::A, false);
            }
            128 => {
                let p = app.map.props.last().cloned();
                let ok = p.as_ref().is_some_and(|p| p.layer == Some(crate::map::ABOVE_WALLS) && p.flip);
                self.check("7 — слой над стенами, A — отражённый объект", ok, &format!("{:?}", p.map(|p| (p.layer, p.flip))));
                // Alt с кистью пола стирает этот пол.
                app.set_tool(Tool::Floor);
                app.brush.shape = Tip::Cells;
                app.material = 3;
                app.paint((2, 9), (5, 10));
                let alt = Modifiers { alt: true, ..Modifiers::NONE };
                self.drag_with(at(app, [2.5, 9.5]), at(app, [3.5, 9.5]), PointerButton::Primary, alt);
            }
            129 => {
                let at_cell = |x: i32, y: i32| app.map.floor_at(x, y);
                let ok = at_cell(2, 9) == 0 && at_cell(3, 9) == 0 && at_cell(4, 9) == 4 && at_cell(2, 10) == 4;
                self.check("Alt с кистью пола стёр её только под протяжкой", ok, &format!("{} {} {} {}", at_cell(2, 9), at_cell(3, 9), at_cell(4, 9), at_cell(2, 10)));
                self.snap(ctx, "управление Dungeondraft");
            }
            130 => {
                // «Проверка»: бочка за краем карты попадает в список, щелчок по строке ведёт к ней.
                let barrel = app.library.assets[app.library.filter(Kind::Object, "barrel test")[0]].key.clone();
                let w = app.map.width as f32;
                app.map.props.push(crate::map::Prop { asset: barrel, pos: [w - 0.1, 4.0], size: [1.0, 1.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
                app.touch();
                app.set_tool(Tool::Wall);
                app.check.open = true;
                self.resume_at = now + 0.3;
            }
            131 => {
                if app.check_busy() {
                    self.step -= 1;
                    self.resume_at = now + 0.2;
                    return true;
                }
                let k = app.map.props.len() - 1;
                let edge = app.check.issues.iter().position(|i| i.kind == crate::check::Kind::Edge && i.objects == [k]);
                self.check("«Проверка»: бочка за краем карты в списке", edge.is_some(), &format!("{:?}", app.check.issues.iter().map(|i| i.line()).collect::<Vec<_>>()));
                if let Some(i) = edge {
                    app.goto_issue(i);
                }
                self.resume_at = now + 0.3;
            }
            132 => {
                let k = app.map.props.len() - 1;
                let mid = app.cam.to_world(app.canvas, app.canvas.center());
                let ok = app.tool == Tool::Select && app.sel == Some(Sel::Prop(k)) && (mid[0] - app.map.width as f32).abs() < 0.5;
                self.check("щелчок по строке: предмет выбран, карта на нём", ok, &format!("{:?} {:?} {mid:?}", app.tool, app.sel));
                self.snap(ctx, "проверка");
            }
            133 => {
                app.check.open = false;
                // Пипетка: свой пол в углу карты, кисть пола с другим материалом.
                let (w, h) = (app.map.width as i32, app.map.height as i32);
                let m = app.map.materials.len() - 1;
                app.map.paint_rect(Layer::Floor, (w - 3, h - 3), (w - 1, h - 1), Some(m));
                app.touch();
                self.world = [w as f32 - 1.5, h as f32 - 1.5];
                app.set_tool(Tool::Floor);
                app.material = 0;
                app.pick_color = false;
                self.key(Key::Home, Modifiers::NONE);
                self.key(Key::I, Modifiers::NONE);
                self.resume_at = now + 0.3;
            }
            134 => {
                let free = app.pick(self.world).is_none();
                self.check("I — пипетка, взята с кисти пола", app.tool == Tool::Pick && app.pick_from == Tool::Floor && free, &format!("{:?} с {:?}, под точкой {:?}", app.tool, app.pick_from, app.pick(self.world)));
                self.click(at(app, self.world));
                self.resume_at = now + CLICK_GAP;
            }
            135 => {
                let m = app.map.materials.len() - 1;
                self.check("пипетка взяла пол под курсором и вернула кисть", app.tool == Tool::Floor && app.material == m, &format!("{:?}, материал {} из {}", app.tool, app.material, app.map.materials.len()));
                // Цвет: кисть с картинкой, щелчок по тому же полу перекрашивает её картинку.
                let t = app.map.materials.iter().position(|x| matches!(x.paint, Paint::Texture(_)) && !texture_key(&x.paint).starts_with(crate::library::TINT));
                self.check("у карты есть пол с картинкой", t.is_some(), "");
                app.material = t.unwrap_or(0);
                self.area = app.material as f32;
                app.pick_color = true;
                self.key(Key::I, Modifiers::NONE);
                self.resume_at = now + 0.3;
            }
            136 => {
                self.snap(ctx, "пипетка цвет");
            }
            137 => {
                self.click(at(app, self.world));
                self.resume_at = now + CLICK_GAP;
            }
            138 => {
                if app.pick_busy() {
                    self.step -= 1;
                    self.resume_at = now + 0.1;
                    return true;
                }
                let before = texture_key(&app.map.materials[self.area as usize].paint);
                let after = app.map.materials.get(app.material).map(|x| texture_key(&x.paint)).unwrap_or_default();
                let (color, inner) = crate::library::untint(&after);
                let ok = app.tool == Tool::Floor && color.is_some() && inner == before && app.notice.as_deref().is_some_and(|n| n.contains("в цвет"));
                self.check("пипетка с цветом перекрасила картинку кисти", ok, &format!("{:?}: {before} → {after}; {:?}", app.tool, app.notice));
                self.snap(ctx, "пипетка");
            }
            139 => {
                // Крыша: с «Выбором» крыши видны — пипетка берёт покрытие и ведёт к «Крыше».
                let i = app.place_roof_rect([13.0, 1.0], [17.0, 3.0]);
                self.area = i as f32;
                app.roof_style.paint = "другое покрытие".into();
                app.sel = None;
                app.set_tool(Tool::Select);
                app.pick_color = false;
                self.spot = [15.0, 2.0];
                self.key(Key::I, Modifiers::NONE);
                self.resume_at = now + 0.3;
            }
            140 => {
                self.check("под точкой — крыша", app.pick(self.spot) == Some(Sel::Roof(self.area as usize)), &format!("{:?}", app.pick(self.spot)));
                self.click(at(app, self.spot));
                self.resume_at = now + CLICK_GAP;
            }
            141 => {
                let key = app.map.roofs[self.area as usize].paint.clone();
                self.check("пипетка взяла покрытие крыши, инструмент «Крыша»", app.tool == Tool::Roof && app.roof_style.paint == key, &format!("{:?} {} / {key}", app.tool, app.roof_style.paint));
                // Цвет: выбранная крыша перекрашивается цветом пола в углу.
                app.set_tool(Tool::Select);
                app.sel = Some(Sel::Roof(self.area as usize));
                app.pick_color = true;
                self.key(Key::I, Modifiers::NONE);
                self.resume_at = now + 0.3;
            }
            142 => {
                self.click(at(app, self.world));
                self.resume_at = now + CLICK_GAP;
            }
            143 => {
                if app.pick_busy() {
                    self.step -= 1;
                    self.resume_at = now + 0.1;
                    return true;
                }
                let key = app.map.roofs[self.area as usize].paint.clone();
                let (color, inner) = crate::library::untint(&key);
                // Образец новых крыш перекрашен тем же цветом; узор — прежнее покрытие.
                let ok = app.tool == Tool::Select && color.is_some() && !inner.starts_with(crate::library::TINT) && key == app.roof_style.paint;
                self.check("пипетка с цветом перекрасила выбранную крышу", ok, &format!("{:?}: {key}; {:?}", app.tool, app.notice));
                self.snap(ctx, "пипетка крыша");
            }
            // «Предметы из WoW»: окно открывается всегда; с клиентом игры (переменная
            // KARTOGRAF_WOW_CLIENT — папка WoW 1.x–3.x) — поиск, вид сверху и перенос на полку.
            #[cfg(not(target_arch = "wasm32"))]
            144 => {
                app.wow.open = true;
                if let Ok(dir) = std::env::var("KARTOGRAF_WOW_CLIENT") {
                    match app.wow_client_now(Some(dir.into())) {
                        Ok(_) => {
                            app.wow.query = "scarletmonastery statue paladin".into();
                            app.wow.picked = crate::app::wow_import::search(&app.wow.models, &app.wow.query).first().map(|m| (*m).clone());
                        }
                        Err(e) => self.check("клиент WoW открылся", false, &e),
                    }
                }
                self.resume_at = now + 0.6;
            }
            #[cfg(not(target_arch = "wasm32"))]
            145 => {
                if app.wow.client.is_some() {
                    let preview = app.wow.preview.as_ref().map(|(m, r)| (m.clone(), r.as_ref().map(|(_, c)| *c).map_err(Clone::clone)));
                    self.check("WoW: вид сверху выбранной модели", matches!(preview, Some((_, Ok(c))) if c[0] > 0.3 && c[1] > 0.2), &format!("{preview:?}"));
                } else {
                    self.check("окно «Предметы из WoW» без клиента открыто", app.wow.open, "");
                }
                // Снимок — кадром позже: окно до него должно остаться открытым.
                self.snap(ctx, "предметы из WoW");
                self.resume_at = now + 0.5;
            }
            #[cfg(not(target_arch = "wasm32"))]
            146 => {
                if let Some(client) = app.wow.client.clone() {
                    let picked: Vec<String> = app.wow.picked.iter().cloned().collect();
                    let (done, errors) = app.wow_put_on_shelf(&client, &picked);
                    let key = done.first().and_then(|d| d["key"].as_str()).unwrap_or_default().to_owned();
                    let shelved = app.library.assets.iter().any(|a| a.key == key && a.folder.starts_with("WoW/") && a.kind == Kind::Object);
                    self.check("WoW: модель на полке под «WoW/…»", shelved && errors.is_empty(), &format!("{key} {errors:?}"));
                }
                app.wow.open = false;
            }
            // Здание целиком: трактир Голдшира — подвал, зал и верхний этаж, стены, предметы.
            #[cfg(not(target_arch = "wasm32"))]
            147 => {
                if let Some(client) = app.wow.client.clone() {
                    let path = "World\\wmo\\Azeroth\\Buildings\\GoldshireInn\\GoldshireInn.wmo";
                    let opt = crate::wow::location::Options { ppc: 48.0, ..Default::default() };
                    match app.wow_build_now(&client, path, &opt) {
                        Ok(b) => {
                            let ok = b.levels == 3 && b.walls > 20 && b.objects > 20 && b.tiles > 0;
                            self.check("WoW: трактир Голдшира — три этажа, стены, предметы", ok, &format!("этажей {}, стен {}, предметов {}, кусков {}", b.levels, b.walls, b.objects, b.tiles));
                            app.library.set_wow(&app.data_dir.join("wow"));
                            app.reset_doc(b.map, None);
                            app.switch_level(1);
                            self.resume_at = now + 1.0;
                        }
                        Err(e) => self.check("WoW: трактир Голдшира собрался", false, &e),
                    }
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            148 => {
                if app.wow.client.is_some() {
                    self.snap(ctx, "здание из WoW");
                }
            }
            // Тестовая зона 3D: комната с дверью на севере. Облёт мышью, фишка двойным
            // щелчком, шаг до стены, дверь по E, выход в неё.
            #[cfg(not(target_arch = "wasm32"))]
            149 => {
                let mut map = Map::new(12, 10);
                map.paint_rect(Layer::Rooms, (2, 2), (9, 7), Some(0));
                map.portals.push(map::Portal { a: [5.0, 2.0], b: [7.0, 2.0], kind: PortalKind::Door, asset: None, frame: None });
                // Ящик с полки CC0 (картинка и модель рядом) — в углу комнаты.
                match test_crate(&app.data_dir.join("cc0").join("Проба")) {
                    Ok((png, size)) => {
                        app.library.set_cc0(&app.data_dir.join("cc0"));
                        map.props.push(map::Prop { asset: png.to_string_lossy().into_owned(), pos: [3.5, 6.5], size, rot: 30.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
                    }
                    Err(e) => self.check("ящик CC0 для 3D собрался", false, &e),
                }
                app.reset_doc(map, None);
                app.start_view3d();
                self.deadline = now + 30.0;
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            150 => {
                let probe = app.view3d_probe().filter(|p| p.painted >= 3 && p.rect.width() > 100.0);
                let Some(p) = probe else {
                    if now < self.deadline {
                        self.step = 150;
                        self.resume_at = now + 0.1;
                    } else {
                        self.check("окно 3D открылось", false, "за 30 секунд не нарисовало кадра");
                        self.step = 999;
                    }
                    return true;
                };
                self.check("окно 3D открылось и рисует", p.error.is_none(), &format!("{:?}", p.error));
                self.check("ящик с полки CC0 стоит в 3D моделью", p.props == 1 && p.modelled == 1, &format!("предметов {}, моделями {}", p.props, p.modelled));
                self.scale = p.yaw;
                let c = p.rect.center();
                self.drag(c, c + vec2(120.0, 0.0), PointerButton::Primary);
            }
            #[cfg(not(target_arch = "wasm32"))]
            151 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("протяжка в окне 3D повернула камеру", p.yaw < self.scale - 0.5, &format!("{} → {}", self.scale, p.yaw));
                let c = p.rect.center();
                self.drag(c + vec2(120.0, 0.0), c, PointerButton::Primary);
            }
            #[cfg(not(target_arch = "wasm32"))]
            152 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("обратная протяжка вернула камеру", (p.yaw - self.scale).abs() < 0.05, &format!("{} → {}", self.scale, p.yaw));
                let c = p.rect.center();
                self.click(c);
                self.click(c);
            }
            #[cfg(not(target_arch = "wasm32"))]
            153 => {
                let Some(p) = self.window3d(app) else { return true };
                let at = p.token.unwrap_or([-1.0, -1.0]);
                self.check("двойной щелчок поставил фишку посреди комнаты", (at[0] - 6.0).abs() < 0.3 && (at[1] - 5.0).abs() < 0.3, &format!("{:?}", p.token));
                self.hold(Key::W, true);
                self.world = at;
                self.deadline = now + 10.0;
                self.resume_at = now + 1.2;
            }
            #[cfg(not(target_arch = "wasm32"))]
            154 => {
                // Упёрлась: дошла до двери и больше не движется.
                let last = std::mem::replace(&mut self.world, app.view3d_probe().and_then(|p| p.token).unwrap_or_default());
                if self.walking(app, now, |t, _| t[1] < 3.0 && t == last) {
                    return true;
                }
                self.hold(Key::W, false);
                self.frames.push_back((Modifiers::NONE, vec![]));
            }
            #[cfg(not(target_arch = "wasm32"))]
            155 => {
                let Some(p) = self.window3d(app) else { return true };
                let at = p.token.unwrap_or_default();
                self.check("W довела фишку до закрытой двери, не сквозь неё", at[1] > 2.2 && at[1] < 3.0 && (at[0] - 6.0).abs() < 0.2, &format!("{at:?}"));
                self.key(Key::E, Modifiers::NONE);
            }
            #[cfg(not(target_arch = "wasm32"))]
            156 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("E открыла дверь у фишки", p.open == 1, &format!("открыто {}", p.open));
                self.hold(Key::W, true);
                self.deadline = now + 10.0;
                self.resume_at = now + 0.8;
            }
            #[cfg(not(target_arch = "wasm32"))]
            157 => {
                if self.walking(app, now, |t, _| t[1] < 1.7) {
                    return true;
                }
                self.hold(Key::W, false);
                self.frames.push_back((Modifiers::NONE, vec![]));
                self.resume_at = now + 0.6;
            }
            #[cfg(not(target_arch = "wasm32"))]
            158 => {
                let Some(p) = self.window3d(app) else { return true };
                let at = p.token.unwrap_or_default();
                self.check("фишка вышла в открытую дверь", at[1] < 1.8, &format!("{at:?}"));
                self.snap(ctx, "тестовая зона 3D");
            }
            // Окно наборов 3D-моделей: ящик из «Пробы» на полке, его автор — в описании набора.
            #[cfg(not(target_arch = "wasm32"))]
            159 => {
                let dir = app.data_dir.join("cc0").join("Проба");
                let info = serde_json::json!({"name": "Проба", "by": "самопроверка Картографа", "license": "CC0 1.0", "url": "https://example.org"});
                let _ = std::fs::write(dir.join("pack.json"), info.to_string());
                app.open_models_window();
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            160 => {
                let used: std::collections::BTreeSet<String> = app.map.props.iter().map(|p| p.asset.clone()).collect();
                let credits = app.credits_for(&used);
                self.check("автор ящика с полки CC0 — из описания набора", credits.first().is_some_and(|c| c.by == "самопроверка Картографа"), &format!("{credits:?}"));
                self.snap(ctx, "наборы 3D-моделей");
                app.close_models_window();
            }
            // Тестовая зона 3D, этап 4: помост с лестницей в восточной части комнаты и
            // двускатная крыша над ней. Фишка встаёт на помост, сходит по ступеням A и
            // поднимается обратно D.
            #[cfg(not(target_arch = "wasm32"))]
            161 => {
                let mut map = Map::new(14, 10);
                map.paint_rect(Layer::Rooms, (2, 2), (11, 7), Some(0));
                let mut pl = crate::platform::Platform::new(vec![[6.0, 2.0], [12.0, 2.0], [12.0, 8.0], [6.0, 8.0]], 0.4);
                pl.stairs.push(crate::platform::Stair { at: [6.0, 5.0], width: 2.0, steps: 3, ramp: false });
                map.platforms.push(pl);
                map.roofs.push(map::Roof::new([2.0, 2.0], [12.0, 8.0], map::RoofShape::Gable, crate::library::DEFAULT_ROOF.into()));
                app.reset_doc(map, None);
                // Окно с прошлой карты ещё открыто и давно нарисовало кадры. Закрытое, оно
                // не видно пробе: пока идёт снимок, окна не обрабатываются, и иначе шаг 162
                // проверял бы прошлую сцену, а не новую (снимок за краем экрана с --aside — секунды).
                app.close_view3d();
                app.start_view3d();
                self.deadline = now + 30.0;
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            162 => {
                let probe = app.view3d_probe().filter(|p| p.painted >= 3 && p.rect.width() > 100.0);
                let Some(p) = probe else {
                    if now < self.deadline {
                        self.step = 162;
                        self.resume_at = now + 0.1;
                    } else {
                        self.check("окно 3D с помостом открылось", false, &format!("за 30 секунд не нарисовало кадра; {:?}", app.error));
                        self.step = 999;
                    }
                    return true;
                };
                self.check("в 3D есть крыша дома", p.roofs == 1 && p.error.is_none(), &format!("крыш {}, {:?}", p.roofs, p.error));
                let c = p.rect.center();
                self.click(c);
                self.click(c);
            }
            #[cfg(not(target_arch = "wasm32"))]
            163 => {
                let Some(p) = self.window3d(app) else { return true };
                let rise = 0.4 * crate::ground3d::RISE;
                self.check("двойной щелчок поставил фишку на помост", p.storey == 0 && (p.feet - rise).abs() < 1e-3 && p.token.is_some_and(|t| t[0] > 6.0), &format!("{:?}, ступни {}", p.token, p.feet));
                self.hold(Key::A, true);
                self.deadline = now + 10.0;
                self.resume_at = now + 1.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            164 => {
                if self.walking(app, now, |t, feet| t[0] < 4.7 && feet.abs() < 1e-3) {
                    return true;
                }
                self.hold(Key::A, false);
                self.frames.push_back((Modifiers::NONE, vec![]));
            }
            #[cfg(not(target_arch = "wasm32"))]
            165 => {
                let Some(p) = self.window3d(app) else { return true };
                // Фишки нет — не «на полу»: иначе [0, 0] и ступни 0 сошли бы за спуск.
                self.check("A свела фишку с помоста по ступеням на пол", p.feet.abs() < 1e-3 && p.token.is_some_and(|t| t[0] < 4.8), &format!("{:?}, ступни {}", p.token, p.feet));
                self.hold(Key::D, true);
                self.deadline = now + 10.0;
                self.resume_at = now + 1.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            166 => {
                if self.walking(app, now, |t, _| t[0] > 6.1) {
                    return true;
                }
                self.hold(Key::D, false);
                self.frames.push_back((Modifiers::NONE, vec![]));
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            167 => {
                let Some(p) = self.window3d(app) else { return true };
                let rise = 0.4 * crate::ground3d::RISE;
                self.check("D подняла фишку по ступеням обратно на помост", (p.feet - rise).abs() < 1e-3 && p.token.is_some_and(|t| t[0] > 6.0), &format!("{:?}, ступни {}", p.token, p.feet));
                self.snap(ctx, "помост и лестница в 3D");
            }
            // Этап 5, правка в 3D: ящик посреди комнаты. Tab — правка, щелчок выбирает ящик (и на
            // карте), протяжка переносит, E вертит, Delete убирает, Ctrl+Z возвращает; с полки
            // «Объекта» щелчок по полу ставит новый. Снимок не нужен — ящик в 3D живой.
            #[cfg(not(target_arch = "wasm32"))]
            168 => {
                let mut map = Map::new(12, 10);
                map.paint_rect(Layer::Rooms, (2, 2), (9, 7), Some(0));
                match test_crate(&app.data_dir.join("cc0").join("Проба")) {
                    Ok((png, size)) => {
                        app.library.set_cc0(&app.data_dir.join("cc0"));
                        map.props.push(map::Prop { asset: png.to_string_lossy().into_owned(), pos: [6.0, 5.0], size, rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: None, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
                    }
                    Err(e) => self.check("ящик CC0 для правки в 3D собрался", false, &e),
                }
                app.reset_doc(map, None);
                app.set_tool(Tool::Select);
                app.start_view3d();
                self.deadline = now + 30.0;
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            169 => {
                let probe = app.view3d_probe().filter(|p| p.painted >= 3 && p.rect.width() > 100.0 && p.spots.len() == 1);
                let Some(p) = probe else {
                    if now < self.deadline {
                        self.step = 169;
                        self.resume_at = now + 0.1;
                    } else {
                        self.check("окно 3D с ящиком для правки открылось", false, "за 30 секунд не нарисовало кадра");
                        self.step = 999;
                    }
                    return true;
                };
                // Щелчок в пустой угол — окно 3D ловит клавиши; Tab — правка.
                self.click(p.rect.min + vec2(20.0, 20.0));
                self.key(Key::Tab, Modifiers::NONE);
            }
            #[cfg(not(target_arch = "wasm32"))]
            170 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("Tab включил правку в окне 3D", p.edit, "");
                let spot = p.spots.first().map_or(p.rect.center(), |s| s.2);
                self.click(spot);
            }
            #[cfg(not(target_arch = "wasm32"))]
            171 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("щелчок в 3D выбрал ящик и на карте", app.sel == Some(Sel::Prop(0)) && app.level == 0, &format!("{:?}", app.sel));
                let spot = p.spots.first().map_or(p.rect.center(), |s| s.2);
                self.drag(spot, spot + vec2(140.0, 0.0), PointerButton::Primary);
            }
            #[cfg(not(target_arch = "wasm32"))]
            172 => {
                let Some(p) = self.window3d(app) else { return true };
                let pos = app.map.props.first().map_or([0.0; 2], |q| q.pos);
                let moved = p.spots.first().is_some_and(|s| s.2.x > p.rect.center().x + 60.0);
                self.check("протяжка в 3D перенесла ящик на карте вправо, в 3D он там же, снимок не нужен", pos[0] > 6.9 && (pos[1] - 5.0).abs() < 0.3 && moved && !p.stale, &format!("{pos:?}, на экране {:?}, снять заново: {}", p.spots, p.stale));
                self.key(Key::E, Modifiers::NONE);
            }
            #[cfg(not(target_arch = "wasm32"))]
            173 => {
                let rot = app.map.props.first().map_or(-1.0, |q| q.rot);
                self.check("E в правке повернула ящик на 15°", (rot - 15.0).abs() < 1e-3, &format!("{rot}"));
                self.key(Key::Delete, Modifiers::NONE);
            }
            #[cfg(not(target_arch = "wasm32"))]
            174 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("Delete в правке убрал ящик — с карты и из 3D", app.map.props.is_empty() && p.props == 0, &format!("на карте {}, в 3D {}", app.map.props.len(), p.props));
                self.key(Key::Z, Modifiers::COMMAND);
            }
            #[cfg(not(target_arch = "wasm32"))]
            175 => {
                let Some(p) = self.window3d(app) else { return true };
                self.check("Ctrl+Z вернул ящик повёрнутым, в 3D — тоже", app.map.props.len() == 1 && p.props == 1 && app.map.props[0].rot == 15.0, &format!("на карте {}, в 3D {}", app.map.props.len(), p.props));
                // С полки «Объекта» — щелчок по полу левее середины ставит второй ящик.
                app.set_tool(Tool::Object);
                app.object_asset = app.map.props.first().map(|q| q.asset.clone());
                app.object_prefab = None;
                self.click(p.rect.center() - vec2(160.0, 0.0));
            }
            #[cfg(not(target_arch = "wasm32"))]
            176 => {
                let Some(p) = self.window3d(app) else { return true };
                let second = app.map.props.get(1).map(|q| q.pos);
                self.check("щелчок по полу в правке поставил предмет с полки, в 3D он моделью", app.map.props.len() == 2 && p.props == 2 && p.modelled == 2 && second.is_some_and(|q| q[0] < 5.5), &format!("{second:?}, в 3D {} / моделями {}", p.props, p.modelled));
                self.snap(ctx, "правка в 3D");
                // «Осмотр» (J) в правке 3D: щелчок по первому ящику делает его осматриваемым, как на холсте.
                app.set_tool(Tool::Inspect);
                let spot = p.spots.iter().find(|s| s.1 == 0).map_or(p.rect.center(), |s| s.2);
                self.click(spot);
            }
            // Этап 6, зоны осмотра (🔥 Cinema): протяжка «Осмотром» по пустому месту рисует зону,
            // щелчок по предмету делает его осматриваемым; зону тащат, Delete убирает, Ctrl+Z возвращает.
            #[cfg(not(target_arch = "wasm32"))]
            177 => {
                let first = app.map.props.first().and_then(|q| q.inspect.as_ref()).is_some();
                self.check("щелчок «Осмотром» в 3D сделал ящик осматриваемым и выбрал его", first && app.sel == Some(Sel::Prop(0)) && app.tool == Tool::Inspect, &format!("{:?}, {:?}", app.sel, app.tool));
                app.set_tool(Tool::Select);
                app.close_view3d();
                let mut map = Map::new(12, 10);
                map.props.push(map::Prop { asset: crate::library::TREE.into(), pos: [8.0, 5.0], size: [2.0, 2.0], rot: 0.0, scale: 1.0, shadow: None, light: None, canopy: Some(false), layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false });
                app.reset_doc(map, None);
                app.set_tool(Tool::Inspect);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            178 => {
                let (a, b) = (at(app, [1.5, 1.5]), at(app, [3.5, 3.5]));
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + CLICK_GAP;
            }
            #[cfg(not(target_arch = "wasm32"))]
            179 => {
                let z = app.map.inspects.first().map(|z| z.points.clone());
                let rect = z.as_ref().is_some_and(|p| p.len() == 4 && (p[0][0] - 1.5).abs() < 0.3 && (p[2][1] - 3.5).abs() < 0.3);
                let file = app.map.inspect_file.len() == 32;
                self.check("протяжка «Осмотром» нарисовала зону, у карты — имя файла текстов", rect && app.sel == Some(Sel::Inspect(0)) && file, &format!("{z:?}, выбрано {:?}, файл {}", app.sel, app.map.inspect_file));
                self.click(at(app, [8.0, 5.0]));
                self.resume_at = now + CLICK_GAP;
            }
            #[cfg(not(target_arch = "wasm32"))]
            180 => {
                let on = app.map.props.first().and_then(|p| p.inspect.clone());
                self.check("щелчок «Осмотром» по предмету сделал его осматриваемым и выбрал", on.as_ref().is_some_and(|i| map::Inspect::key_ok(&i.key)) && app.sel == Some(Sel::Prop(0)), &format!("{on:?}, выбрано {:?}", app.sel));
                if let Some(i) = app.map.props[0].inspect.as_mut() {
                    i.title = "Старый дуб".into();
                    i.text = "В дупле — свёрток.".into();
                    i.check = map::InspectCheck::Roll;
                }
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            181 => self.snap(ctx, "осмотр в редакторе"),
            #[cfg(not(target_arch = "wasm32"))]
            182 => {
                let (a, b) = (at(app, [2.5, 2.5]), at(app, [4.5, 2.5]));
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + CLICK_GAP;
            }
            #[cfg(not(target_arch = "wasm32"))]
            183 => {
                let x0 = app.map.inspects.first().map_or(0.0, |z| z.points[0][0]);
                self.check("протяжка за зону сдвинула её на две клетки", (x0 - 3.5).abs() < 0.3 && app.sel == Some(Sel::Inspect(0)), &format!("левый край {x0}, выбрано {:?}", app.sel));
                self.key(Key::Delete, Modifiers::NONE);
            }
            #[cfg(not(target_arch = "wasm32"))]
            184 => {
                self.check("Delete убрал выбранную зону", app.map.inspects.is_empty(), &format!("зон {}", app.map.inspects.len()));
                self.key(Key::Z, Modifiers::COMMAND);
            }
            #[cfg(not(target_arch = "wasm32"))]
            185 => {
                let back = app.map.inspects.first().map_or(0.0, |z| z.points[0][0]);
                self.check("Ctrl+Z вернул зону на новое место", app.map.inspects.len() == 1 && (back - 3.5).abs() < 0.3, &format!("зон {}, левый край {back}", app.map.inspects.len()));
                app.set_tool(Tool::Select);
            }
            186 => {
                // Руины: своё место и постройка в окне, то же зерно — та же карта.
                app.reset_doc(Map::new(36, 28), None);
                let opt = Options { kind: crate::generate::Kind::Ruins, ruin_place: crate::plan::RuinPlace::Desert, ruin: crate::plan::RuinKind::Temple, seed: "руины".into(), density: 0.5, ..Default::default() };
                app.generate(&opt);
                let first = (app.map.props.clone(), app.map.walls.clone());
                self.check("руины встали", !first.0.is_empty() && !first.1.is_empty(), &format!("предметов {}, стен {}", first.0.len(), first.1.len()));
                app.generate(&opt);
                self.check("то же зерно — те же руины", app.map.props == first.0 && app.map.walls == first.1, "карта другая");
                // Просьба с ошибкой открытую карту не стирает.
                #[cfg(not(target_arch = "wasm32"))]
                for (key, wrong) in [("place", serde_json::json!("forest")), ("building", serde_json::json!("mill")), ("width", serde_json::json!(5000)), ("width", serde_json::json!(4)), ("kind", serde_json::json!("jarl"))] {
                    let mut ask = serde_json::json!({"kind": "ruins", "width": 20, "height": 20});
                    ask[key] = wrong;
                    let refused = app.tool_generate(&ask).is_err();
                    self.check("просьба с ошибкой карту не тронула", refused && app.map.width == 36 && app.map.props == first.0, key);
                }
                app.generator = Some(opt);
                self.resume_at = now + 0.5;
            }
            187 => self.snap(ctx, "руины"),
            188 => {
                // Осыпь — часть земли: отметка видна в панели предмета.
                app.generator = None;
                let i = app.map.props.iter().position(|p| p.in_ground());
                self.check("у руин есть предметы-земля", i.is_some(), "ни одного");
                app.sel = i.map(Sel::Prop);
                self.resume_at = now + 0.3;
            }
            189 => self.snap(ctx, "часть земли"),
            190 => self.floors_and_the_scene(app),
            191 => {
                // Ямы и кочки: кистью «Рельеф» во втором её виде, настоящей мышью.
                app.reset_doc(Map::new(20, 12), None);
                app.map.paint_rect(Layer::Floor, (0, 0), (19, 11), app.map.materials.iter().position(|m| matches!(&m.paint, Paint::Texture(t) if t == "builtin:grass_green")));
                app.set_tool(Tool::Relief);
                app.relief_small = true;
                app.brush.shape = Tip::Cells;
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Pit, size: 1.6, depth: 2.0, add: false };
                // Новая карта ещё не вписана в окно: мышь — когда камера встанет.
                self.resume_at = now + 0.3;
            }
            192 => {
                let (a, b) = (at(app, [4.0, 4.0]), at(app, [6.0, 4.0]));
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + 0.3;
            }
            193 => {
                let h = app.map.dents.as_ref().map_or(0.0, |d| d.height([5.0, 4.0]));
                self.check("«Рельеф», «Яма»: протяжка вырыла яму, а ярусов не тронула", h < -0.2 && app.map.relief.is_none(), &format!("высота {h}, ярусы {}", app.map.relief.is_some()));
                let (a, b) = (at(app, [12.0, 4.0]), at(app, [13.0, 4.0]));
                self.drag_with(a, b, PointerButton::Primary, Modifiers::ALT);
                self.resume_at = now + 0.3;
            }
            194 => {
                let h = app.map.dents.as_ref().map_or(0.0, |d| d.height([12.5, 4.0]));
                self.check("Alt у «Ямы» — кочка", h > 0.2, &format!("высота {h}"));
                self.key(Key::Z, Modifiers::COMMAND);
                self.key(Key::CloseBracket, Modifiers::NONE);
            }
            195 => {
                let at_ = |p| app.map.dents.as_ref().map_or(0.0, |d| d.height(p));
                self.check("Ctrl+Z убрал кочку и оставил яму", at_([12.5, 4.0]) == 0.0 && at_([5.0, 4.0]) < -0.2, &format!("{} и {}", at_([12.5, 4.0]), at_([5.0, 4.0])));
                self.check("скобка меняет размер кисти ям", (app.dents_brush.size - 2.0).abs() < 0.01, &format!("{}", app.dents_brush.size));
                // Щелчок по полу на полке — земля в ямах, а не пол под кистью.
                let floors = app.map.materials.len();
                app.use_floor_texture("builtin:mud");
                self.check("пол с полки — земля в ямах", app.dents_soil() == "builtin:mud" && app.map.materials.len() == floors && app.small_relief(), app.dents_soil());
                app.set_dents_soil(String::new());
                app.set_dents_look(crate::dents::PRESETS[0].1, true);
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Ruts, size: 1.4, depth: 1.5, add: false };
                let (a, b) = (at(app, [2.0, 9.0]), at(app, [17.0, 7.5]));
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + 0.4;
            }
            196 => {
                let worn = app.map.dents.as_ref().map_or(0, |d| d.worn.values().filter(|&v| v > 200).count());
                self.check("«Колеи» вытоптали два следа", worn > 1000 && !app.dents_failed(), &format!("точек {worn}, рисование сломано: {}", app.dents_failed()));
                // «Вид менять: у следующих»: готовое остаётся как есть.
                app.dents_next = true;
                app.choose_dents_look(crate::dents::PRESETS[3].1, true);
                self.resume_at = now + 0.3;
            }
            197 => self.snap(ctx, "мелкий рельеф"),
            198 => {
                // Двумя мазками — до самого предела: такой её увидит и 3D.
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Pit, size: 3.0, depth: 5.0, add: true };
                let (a, b) = (at(app, [13.0, 4.0]), at(app, [15.0, 4.0]));
                self.drag(a, b, PointerButton::Primary);
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            199 => {
                use crate::dents::{Look, PRESETS};
                let looks = |app: &App| {
                    app.map.dents.as_ref().map(|d| {
                        let at = |x: isize, y: isize| match d.whose.as_ref().map_or(0, |m| m.get(x * crate::dents::PER as isize, y * crate::dents::PER as isize)) {
                            0 => d.look,
                            k => d.styles[k as usize - 1].look,
                        };
                        (at(5, 4), at(14, 4))
                    })
                };
                let (old, new) = looks(app).unwrap_or_default();
                self.check("«У следующих»: новая яма своего вида, прежняя — какой была", old.same_pits(&PRESETS[0].1) && new.same_pits(&PRESETS[3].1), &format!("{old:?}, {new:?}"));
                app.dents_next = false;
                app.checkpoint();
                app.choose_dents_look(Look { bare: 0.2, ..app.dents_look() }, false);
                let both = looks(app).unwrap_or_default();
                app.undo();
                self.check("«У всего» меняет обе, и это отменяется", both.0.bare == 0.2 && both.1.bare == 0.2 && both.1.slope == new.slope && looks(app) == Some((old, new)), &format!("{both:?}"));
                // Те же ямы в 3D: земля проседает, а вид собирается без сбоев.
                app.start_view3d();
                self.deadline = now + 15.0;
                self.resume_at = now + 0.5;
            }
            #[cfg(not(target_arch = "wasm32"))]
            200 => {
                let ready = app.view3d_probe().is_some_and(|p| p.painted >= 3 && p.rect.width() > 100.0 && p.error.is_none());
                if !ready && now < self.deadline {
                    self.step = 200;
                    self.resume_at = now + 0.2;
                    return true;
                }
                self.check("ямы открылись в 3D", ready, "окно 3D не собралось");
                self.resume_at = now + 1.0;
            }
            #[cfg(not(target_arch = "wasm32"))]
            201 => self.snap(ctx, "мелкий рельеф в 3D"),
            #[cfg(not(target_arch = "wasm32"))]
            202 => app.close_view3d(),
            #[cfg(not(target_arch = "wasm32"))]
            203 => {
                // Слоями: мазок по готовой яме копает дальше, кочка в неё — засыпает.
                app.reset_doc(Map::new(20, 12), None);
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Pit, size: 3.0, depth: 3.0, add: true };
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            204 => {
                self.drag(at(app, [4.5, 4.0]), at(app, [6.5, 4.0]), PointerButton::Primary);
                self.drag(at(app, [4.8, 4.4]), at(app, [6.0, 4.4]), PointerButton::Primary);
                self.drag_with(at(app, [12.0, 4.0]), at(app, [14.0, 4.0]), PointerButton::Primary, Modifiers::ALT);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            205 => self.snap(ctx, "мелкий рельеф слоями"),
            #[cfg(not(target_arch = "wasm32"))]
            206 => {
                let (at_, over) = (|p| app.map.dents.as_ref().map_or(0.0, |d| d.lift_at(p)), app.map.dents.as_ref().map_or(0, |d| d.over.len()));
                let (pit, mound) = (at_([5.4, 4.2]), at_([13.0, 4.0]));
                self.check("слоями: два мазка — яма в 6 футов, Alt рядом — бугор в 3", (pit + 1.2).abs() < 0.03 && (mound - 0.6).abs() < 0.03 && over > 0, &format!("яма {pit}, бугор {mound} кл., слоёв сверху {over}"));
                self.drag_with(at(app, [4.5, 4.0]), at(app, [6.5, 4.0]), PointerButton::Primary, Modifiers::ALT);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            207 => {
                let pit = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([5.4, 4.2]));
                self.check("бугор поверх ямы засыпал её наполовину", (pit + 0.6).abs() < 0.03, &format!("{pit}"));
                // «До глубины»: ровно число с ползунка, что бы там ни накопали.
                app.dents_brush.add = false;
                app.dents_brush.depth = 4.0;
                self.drag(at(app, [4.5, 4.2]), at(app, [6.5, 4.2]), PointerButton::Primary);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            208 => {
                let pit = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([5.4, 4.2]));
                self.check("«До глубины» ставит ровно 4 фута", (pit + 0.8).abs() < 0.03 && !app.dents_failed(), &format!("{pit}, рисование сломано: {}", app.dents_failed()));
            }
            #[cfg(not(target_arch = "wasm32"))]
            209 => {
                // Посреди мазка слоями — отмена с клавиатуры: мазок закончен и отменён, а кнопка ещё нажата.
                app.dents_brush.add = true;
                self.steps = app.undo_len();
                self.held = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([5.4, 4.2]));
                self.press_and_drag(at(app, [4.6, 4.2]), at(app, [6.2, 4.2]));
                self.key(Key::Z, Modifiers::COMMAND);
                self.let_go(at(app, [6.6, 4.2]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            210 => {
                let pit = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([5.4, 4.2]));
                self.check("отмена посреди мазка убирает его, и только его", (pit - self.held).abs() < 0.01 && app.undo_len() == self.steps, &format!("{pit} вместо {}, шагов {} вместо {}", self.held, app.undo_len(), self.steps));
                // Посреди мазка — на другой этаж.
                app.add_level(true);
                app.switch_level(0);
                self.steps = app.undo_len();
                self.press_and_drag(at(app, [4.6, 4.2]), at(app, [6.2, 4.2]));
                self.key(Key::PageUp, Modifiers::NONE);
                self.let_go(at(app, [6.6, 4.2]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            211 => {
                let up = app.map.dents.is_none();
                let level = app.level;
                app.switch_level(0);
                let pit = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([5.4, 4.2]));
                self.check("мазок остался на своём этаже", level == 1 && up && (pit - self.held + 0.8).abs() < 0.03 && app.undo_len() == self.steps + 1, &format!("этаж {level}, наверху чисто: {up}, яма {pit} после {}, шагов {} после {}", self.held, app.undo_len(), self.steps));
                // До предела и ещё раз: вхолостую шага отмены нет.
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Pit, size: 2.0, depth: 10.0, add: true };
                self.click(at(app, [12.0, 9.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            212 => {
                self.steps = app.undo_len();
                self.click(at(app, [12.0, 9.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            213 => {
                let pit = app.map.dents.as_ref().map_or(0.0, |d| d.lift_at([12.0, 9.0]));
                self.check("щелчок у предела не оставляет пустого шага отмены", (pit + 2.0).abs() < 0.03 && app.undo_len() == self.steps, &format!("{pit}, шагов {} вместо {}", app.undo_len(), self.steps));
                // Земли с такой картинкой на этом компьютере нет: ямы видны на простой.
                self.steps = app.dents_shown();
                app.set_dents_soil("pack:нет такого|Floors/нет.webp".into());
                self.deadline = now + 8.0;
                self.resume_at = now + 0.5;
            }
            #[cfg(not(target_arch = "wasm32"))]
            214 => {
                let shown = app.dents_shown();
                if shown < self.steps + 3 && now < self.deadline {
                    ctx.request_repaint();
                    self.step = 214;
                    self.resume_at = now + 0.1;
                    return true;
                }
                self.check("без картинки земли ямы всё равно видны", shown >= self.steps + 3, &format!("кадров с рельефом {} после {}", shown, self.steps));
            }
            #[cfg(not(target_arch = "wasm32"))]
            215 => {
                // Новая карта — вид кисти прежней не тянется следом.
                app.reset_doc(Map::new(20, 12), None);
                self.check("новая карта — земля в ямах снова под пол", app.next_dents_soil().is_empty(), app.next_dents_soil());
                // «Налить»: вырыть яму и налить в неё, всё мышью.
                app.map.paint_rect(Layer::Floor, (0, 0), (19, 11), app.map.materials.iter().position(|m| matches!(&m.paint, Paint::Texture(t) if t == "builtin:grass_green")));
                app.set_tool(Tool::Relief);
                app.relief_small = true;
                app.dents_brush = crate::dents::Brush { dig: crate::dents::Dig::Pit, size: 4.0, depth: 6.0, add: false };
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            216 => {
                let (a, b) = (at(app, [5.0, 6.0]), at(app, [10.0, 6.0]));
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            217 => {
                self.steps = app.undo_len();
                (app.pouring, app.pour) = (true, crate::app::small_relief::Pour::Water);
                app.set_pour_part(0.8);
                self.click(at(app, [7.5, 6.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            218 => {
                let got = app.map.dents.as_ref().and_then(|d| d.pools.first()).map(|p| (p.area(), app.map.materials[p.material as usize].live()));
                // Клеток, где вырыто хоть на полфута: вода — внутри ямы и заняла её почти всю.
                let dug = app.map.dents.as_ref().map_or(0, |d| (0..80 * 48).filter(|k| d.lift_at([(k % 80) as f32 / 4.0 + 0.125, (k / 80) as f32 / 4.0 + 0.125]) < -0.1).count()) as f32 / 16.0;
                let ok = got.is_some_and(|(area, live)| area > dug * 0.7 && area < dug * 1.02 && live == crate::map::Live::Water);
                self.check("«Налить»: щелчок наполнил яму водой одним шагом отмены", ok && app.poured().is_some() && app.undo_len() == self.steps + 1, &format!("{got:?} в яме на {dug}, шагов {} после {}", app.undo_len(), self.steps));
                // Мимо ямы воде не удержаться.
                app.notice = None;
                self.click(at(app, [16.0, 2.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            219 => {
                let pools = app.map.dents.as_ref().map_or(0, |d| d.pools.len());
                self.check("«Налить» мимо ямы — подсказка и ни шага отмены", pools == 1 && app.notice.is_some() && app.undo_len() == self.steps + 1, &format!("налитого {pools}, {:?}, шагов {}", app.notice, app.undo_len()));
                self.click(at(app, [7.5, 6.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            220 => {
                let of = |app: &App| app.map.dents.as_ref().and_then(|d| d.pools.first()).map_or((0.0, 0.0), |p| (p.level, p.area()));
                let was = of(app);
                self.check("щелчок по налитому выбирает его и ничего не меняет", app.poured().is_some() && app.undo_len() == self.steps + 1, &format!("{:?}, шагов {}", app.poured(), app.undo_len()));
                app.set_pour_part(0.3);
                let low = of(app);
                self.check("ползунок опускает уровень, и берег сходится", low.0 < was.0 - 0.1 && low.1 < was.1 - 1.0 && low.1 > 0.5, &format!("{was:?} → {low:?}"));
                app.set_pour_part(0.8);
                // Ползунок вида туда и обратно: вода возвращается, какой была.
                let look = app.dents_look();
                for k in 1..=20 {
                    app.set_dents_look(crate::dents::Look { wave: 1.0 - (k as f32 - 10.0).abs() / 10.0, slope: k as f32 / 20.0, ..look }, false);
                }
                app.set_dents_look(look, false);
                let back = of(app);
                self.check("вид земли туда и обратно воду не спускает", (back.0 - was.0).abs() < 1e-3 && (back.1 - was.1).abs() < 0.05, &format!("{was:?} → {back:?}"));
                // Пруд другой картинкой: щелчок без выбранной картинки его только выбирает.
                let (map, dirty) = (app.map.clone(), app.undo_len());
                let other = crate::map::Material { name: "Озеро".into(), paint: Paint::Texture("builtin:water_deep".into()), vary: false, live: crate::map::Live::Water, rot: 0.0, seep: Default::default() };
                if let (Some(m), Some(d)) = (app.map.material_index(other), &mut app.map.dents) {
                    d.pools[0].material = m as u8;
                    let shallow = crate::map::Material { name: "Вода".into(), paint: Paint::Texture("builtin:water_shallow".into()), vary: false, live: crate::map::Live::Auto, rot: 0.0, seep: Default::default() };
                    app.map.material_index(shallow);
                    let chosen = app.pour_into([7.5, 6.0], false);
                    let kept = app.map.dents.as_ref().is_some_and(|d| d.pools[0].material == m as u8);
                    self.check("щелчок по чужому пруду картинку не меняет", chosen && kept && app.undo_len() == dirty, &format!("выбран {chosen}, прежний {kept}, шагов {}", app.undo_len()));
                }
                app.map = map;
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            221 => self.snap(ctx, "налитое"),
            #[cfg(not(target_arch = "wasm32"))]
            222 => {
                self.click_with(at(app, [7.5, 6.0]), Modifiers::ALT);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            223 => {
                let pools = app.map.dents.as_ref().map_or(9, |d| d.pools.len());
                self.check("Alt в режиме «Налить» выливает, а яма остаётся", pools == 0, &format!("налитого {pools}"));
                self.key(Key::Z, Modifiers::COMMAND);
                self.resume_at = now + 0.3;
            }
            #[cfg(not(target_arch = "wasm32"))]
            224 => {
                let pools = app.map.dents.as_ref().map_or(0, |d| d.pools.len());
                self.check("Ctrl+Z возвращает вылитое", pools == 1 && !app.dents_failed(), &format!("налитого {pools}, рисование сломано: {}", app.dents_failed()));
                // Лава с полки полов — ею и нальётся; трава с полки — нет.
                app.use_floor_texture("builtin:lava");
                app.use_floor_texture("builtin:grass_green");
                self.check("жидкость с полки — то, что наливают", app.pouring && app.pour == crate::app::small_relief::Pour::Lava && app.pour_picture(app.pour) == ("builtin:lava".into(), true), &format!("{:?}", app.pour));
                self.click(at(app, [7.5, 6.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            225 => {
                let live: Vec<_> = app.map.dents.iter().flat_map(|d| &d.pools).map(|p| app.map.materials[p.material as usize].live()).collect();
                self.check("другая жидкость заменяет налитое", live == [crate::map::Live::Lava], &format!("{live:?}"));
                // То же командами нейросети: ошибка не оставляет следа.
                let run = |app: &mut App, v: serde_json::Value| match app.run_tool("small_relief", &v) {
                    crate::app::tools::Out::Done(r) => r,
                    crate::app::tools::Out::Wait(_) => Err("команда ждёт".into()),
                };
                let steps = app.undo_len();
                let miss = run(app, serde_json::json!({"mode": "pour", "points": [[7.5, 6.0], [16.0, 2.0]]}));
                let clean = miss.is_err() && app.undo_len() == steps && app.map.dents.iter().flat_map(|d| &d.pools).count() == 1;
                let fill = run(app, serde_json::json!({"mode": "pour", "points": [[7.5, 6.0]], "liquid": "swamp", "level": 1.0}));
                let full = app.map.dents.iter().flat_map(|d| &d.pools).map(|p| (app.map.materials[p.material as usize].live(), p.part() > 0.98)).collect::<Vec<_>>();
                let dry = run(app, serde_json::json!({"mode": "drain", "points": [[7.5, 6.0]]}));
                let left = app.map.dents.iter().flat_map(|d| &d.pools).count();
                self.check("команда наливает и выливает, ошибка следа не оставляет", clean && fill.is_ok() && full == [(crate::map::Live::Swamp, true)] && dry.is_ok() && left == 0, &format!("{miss:?}; {fill:?}; {full:?}; {dry:?}; осталось {left}"));
            }
            // Ползунок уровня настоящей мышью: две ямы с низкой перемычкой, вода в каждой своя.
            #[cfg(not(target_arch = "wasm32"))]
            226 => {
                app.new_map(20, 12);
                let grass = app.map.materials.iter().position(|m| texture_key(&m.paint) == "builtin:grass_green");
                app.map.paint_rect(crate::map::Layer::Floor, (0, 0), (19, 11), grass);
                app.run_tool("small_relief", &serde_json::json!({"points": [[6.0, 6.0], [8.8, 6.0]], "separate": true, "size": 3.0, "depth": 6.0}));
                (app.tool, app.relief_small, app.pouring, app.pour) = (Tool::Relief, true, true, crate::app::small_relief::Pour::Water);
                app.set_pour_part(0.25);
                self.click(at(app, [6.0, 6.0]));
                self.click(at(app, [8.8, 6.0]));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            227 => {
                self.check("две ямы — две лужи, выбрана вторая", pools_of(app).len() == 2 && app.poured() == Some(1), &format!("{:?}, выбрана {:?}", pools_of(app), app.poured()));
                // Число не круглое, как от ИИ: сам по себе ползунок ничего не правит.
                app.set_pour_part(0.2537);
                self.steps = app.undo_len();
                self.levels = pools_of(app);
                self.resume_at = now + 0.5;
            }
            #[cfg(not(target_arch = "wasm32"))]
            228 => {
                self.check("нетронутый ползунок ничего не меняет", app.undo_len() == self.steps && pools_of(app) == self.levels, &format!("шагов {} после {}, {:?}", app.undo_len(), self.steps, pools_of(app)));
                let (a, b) = pour_slider(app, 0.25, 1.0);
                self.drag(a, b, PointerButton::Primary);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            229 => {
                self.check("ползунок до краёв: два пруда слились одним шагом отмены", pools_of(app).len() == 1 && app.poured() == Some(0) && app.undo_len() == self.steps + 1, &format!("{:?}, шагов {} после {}", pools_of(app), app.undo_len(), self.steps));
                self.key(Key::Z, Modifiers::COMMAND);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            230 => {
                self.check("Ctrl+Z возвращает оба пруда", pools_of(app) == self.levels && app.undo_len() == self.steps, &format!("{:?}, шагов {}", pools_of(app), app.undo_len()));
                // Отмена, пока ползунок ещё держат.
                let (a, b) = pour_slider(app, 0.25, 0.9);
                self.press_and_drag(a, b);
                self.key(Key::Z, Modifiers::COMMAND);
                self.let_go(b + vec2(-3.0, 0.0));
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            231 => {
                self.check("отменённое посреди движения ползунок не возвращает", pools_of(app) == self.levels && app.undo_len() == self.steps, &format!("{:?}, шагов {} после {}", pools_of(app), app.undo_len(), self.steps));
                self.click(app.pour_rects[1].center());
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            232 => {
                self.check("«Вылить» осушает выбранную яму", pools_of(app).len() == 1 && app.poured().is_none() && app.undo_len() == self.steps + 1, &format!("{:?}, шагов {}", pools_of(app), app.undo_len()));
                self.key(Key::Z, Modifiers::COMMAND);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            233 => {
                self.check("вылитое вернулось и снова выбрано", pools_of(app) == self.levels && app.poured() == Some(1), &format!("{:?}, выбрана {:?}", pools_of(app), app.poured()));
                // Мазок впустую: ровняют ровное. Отменённое остаётся, карта — «без изменений».
                (app.pouring, app.dents_brush.dig, app.dirty) = (false, crate::dents::Dig::Level, false);
                self.drag(at(app, [16.0, 2.0]), at(app, [18.0, 2.0]), PointerButton::Primary);
                self.resume_at = now + 0.4;
            }
            #[cfg(not(target_arch = "wasm32"))]
            234 => {
                let (steps, dirty) = (app.undo_len(), app.dirty);
                app.redo();
                self.check("пустой мазок не портит ни отмены, ни повтора", steps == self.steps && !dirty && pools_of(app).len() == 1, &format!("шагов {steps} после {}, изменена: {dirty}, {:?}", self.steps, pools_of(app)));
                app.undo();
                // Вода видна пипетке раньше травы под ней.
                (app.pick_from, app.tool) = (Tool::Relief, Tool::Pick);
                app.pick_texture([8.8, 6.0]);
                self.check("пипетка над водой берёт воду", app.pouring && app.pour == crate::app::small_relief::Pour::Water, &format!("{:?}, {:?}", app.pour, app.notice));
                // Команды нейросети: чужое не трогают, ошибок не глотают.
                let run = |app: &mut App, v: serde_json::Value| match app.run_tool("small_relief", &v) {
                    crate::app::tools::Out::Done(r) => r,
                    crate::app::tools::Out::Wait(_) => Err("команда ждёт".into()),
                };
                let bad = [
                    serde_json::json!({"points": [[3, 3]], "only_new": "true"}),
                    serde_json::json!({"points": [[3, 3]], "depth": "5"}),
                    serde_json::json!({"points": [[3, 3]], "depth": -4}),
                    serde_json::json!({"points": [[3, 3], [4]]}),
                    serde_json::json!({"look": {"slopes": 0.3}}),
                    serde_json::json!({"look": {"slope": 7}}),
                ];
                let silent: Vec<String> = bad.iter().filter(|v| run(app, (*v).clone()).is_ok()).map(|v| v.to_string()).collect();
                self.check("на неверные числа и поля команда отвечает ошибкой", silent.is_empty(), &silent.join(", "));
                let named = run(app, serde_json::json!({"points": [[3.0, 3.0]], "only_new": true, "look": {"bare": 0.9}}));
                let floor = app.dents_look().bare;
                let all = run(app, serde_json::json!({"look": {"bare": floor}}));
                let styles: Vec<f32> = app.map.dents.iter().flat_map(|d| &d.styles).map(|s| s.look.bare).collect();
                self.check("названное в look доходит и до ям со своим видом", named.is_ok() && all.is_ok() && styles.iter().all(|b| *b == floor), &format!("{named:?}; {all:?}; {styles:?} и {floor}"));
                app.new_map(20, 12);
                let grass = app.map.materials.iter().position(|m| texture_key(&m.paint) == "builtin:grass_green");
                app.map.paint_rect(crate::map::Layer::Floor, (0, 0), (19, 11), grass);
                let was = app.dents_look();
                let own = run(app, serde_json::json!({"points": [[5.0, 5.0]], "only_new": true, "look": {"bare": 0.9}}));
                self.check("only_new на ровном этаже вида этажа не задаёт", own.is_ok() && app.dents_look() == was, &format!("{own:?}; {was:?} → {:?}", app.dents_look()));
            }
            // Рельеф уходит с картой в Foundry: карта целиком, район и мир Boundless — в одну папку.
            #[cfg(not(target_arch = "wasm32"))]
            235 => {
                app.new_map(20, 12);
                let grass = app.map.materials.iter().position(|m| texture_key(&m.paint) == "builtin:grass_green");
                app.map.paint_rect(crate::map::Layer::Floor, (0, 0), (19, 11), grass);
                dig_at(app, [6.0, 5.0]);
                self.deadline = now + 90.0;
                self.send(app, serde_json::json!({}));
            }
            #[cfg(not(target_arch = "wasm32"))]
            236 => {
                if !self.sent(app, now) {
                    app.add_level(true);
                    let grass = app.map.materials.iter().position(|m| texture_key(&m.paint) == "builtin:grass_green");
                    app.map.paint_rect(crate::map::Layer::Floor, (0, 0), (19, 11), grass);
                    dig_at(app, [14.0, 7.0]);
                    self.send(app, serde_json::json!({"area": [3, 2, 17, 10]}));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            237 => {
                if !self.sent(app, now) {
                    self.send(app, serde_json::json!({"boundless": true}));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            238 => {
                if !self.sent(app, now) {
                    let got = reliefs(&self.dir.join("foundry"));
                    // Начало рамки и размер — в клетках карты: у района своя, у мира Boundless — весь его квадрат.
                    let want = ["мир: 1 и 2, ямы 6 5 и 14 7", "район: 1 и 2, ямы 3 3 и 11 5", "сцена: одна, яма 6 5"];
                    self.check("рельеф в выгрузке: свой файл у карты, района и мира, ямы на своих клетках", got == want, &format!("{got:?}, ошибка: {:?}", app.error));
                }
            }
            _ => {
                // Дыра в номерах шагов или лишний выход оборвали бы сценарий молча.
                if cfg!(not(target_arch = "wasm32")) {
                    self.check("сценарий дошёл до последнего шага", step == LAST + 1, &format!("кончился на шаге {step}, а последний — {LAST}"));
                }
                return false;
            }
        }
        true
    }

    /// Звук, погода и свет у сцены одни, а этажи строят, убирают и отменяют.
    fn floors_and_the_scene(&mut self, app: &mut App) {
        use crate::generate::Kind as Build;
        use crate::plan::{RuinPlace, Season};
        let build = |app: &mut App, kind, season| {
            app.generate(&Options { kind, season, ruin_place: RuinPlace::Snow, seed: "этажи".into(), ..Default::default() });
        };
        // Звук, погода, свет, звук в комнатах и «только на этом этаже» — снизу вверх.
        let floors = |app: &App| {
            let mut root = app.project();
            let rest = std::mem::take(&mut root.levels);
            std::iter::once(root).chain(rest).map(|m| format!("{} {} {} {} {:?}", m.ambience, m.weather, m.scene_light, m.indoor, m.own_light)).collect::<Vec<_>>()
        };
        let light = |app: &mut App, light: &str| {
            app.checkpoint();
            app.map.scene_light = light.into();
            app.share_scene();
        };
        app.new_map(30, 24);
        build(app, Build::Cave, Season::Summer);
        let lone = floors(app);
        app.add_level(true);
        let bare = floors(app);
        build(app, Build::Forest, Season::Winter);
        let built = floors(app);
        app.undo();
        let undone = floors(app);
        app.redo();
        self.check("лес над пещерой: отмена и повтор меняют сцену на обоих этажах", undone == bare && floors(app) == built, &format!("{bare:?} → {built:?}, отмена {undone:?}, повтор {:?}", floors(app)));
        light(app, "dim");
        app.switch_level(0);
        let before = floors(app);
        build(app, Build::Forest, Season::Summer);
        app.undo();
        self.check("отмена постройки возвращает свет сцены и другим этажам", floors(app) == before, &format!("{before:?} → {:?}", floors(app)));
        // Команды нейросети в браузерной сборке не живут.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let failed = serde_json::json!({"ops": [{"tool": "set_scene", "arguments": {"own_light": false, "light": "day", "ambience": "town-1"}}, {"tool": "remove", "arguments": {}}]});
            app.run_tool("batch", &failed);
            self.check("пачка с ошибкой не оставляет на других этажах чужой сцены", floors(app) == before, &format!("{before:?} → {:?}", floors(app)));
        }
        app.switch_level(1);
        app.remove_level();
        self.check("лес убрали — в пещере ни его снега, ни звука", floors(app).iter().map(|f| f.replace("dim", "")).collect::<Vec<_>>() == lone, &format!("{lone:?} → {:?}", floors(app)));

        app.new_map(30, 24);
        build(app, Build::Ruins, Season::Summer);
        app.add_level(true);
        build(app, Build::Forest, Season::Summer);
        app.switch_level(0);
        build(app, Build::Cave, Season::Summer);
        let now = floors(app);
        self.check("руины в снегу стали пещерой — над ней летний лес", now[1].trim_end() == "forest-summer    None" && now[0].starts_with("forest-summer  "), &format!("{now:?}"));

        app.new_map(30, 24);
        build(app, Build::Cave, Season::Summer);
        light(app, "dark");
        app.add_level(true);
        build(app, Build::Forest, Season::Summer);
        let lit = crate::export::scene_light(&app.map);
        self.check("лес над тёмной пещерой — дневной", lit == (true, 0.0) && app.levels[0].scene_light == "dark", &format!("{lit:?}, {:?}", floors(app)));
    }
}

/// Яма с серединой в точке `p`.
#[cfg(not(target_arch = "wasm32"))]
fn dig_at(app: &mut App, p: [f32; 2]) {
    app.run_tool("small_relief", &serde_json::json!({"points": [p], "size": 3.0, "depth": 6.0}));
}

/// Рельеф каждой сцены из папки выгрузки: чья она, какие этажи и где на них яма (клетки).
#[cfg(not(target_arch = "wasm32"))]
fn reliefs(dir: &std::path::Path) -> Vec<String> {
    // Середина самых низких точек; картинки рельефа — по восемь точек на клетку.
    let pit = |src: &serde_json::Value| {
        let name = src.as_str()?.split('?').next()?.rsplit('/').next()?;
        let img = image::open(dir.join(name)).ok()?.to_rgb8();
        let low = img.pixels().map(|p| p.0[0]).min()?;
        let (sum, n) = img.enumerate_pixels().filter(|(.., p)| p.0[0] <= low + 6).fold(([0.0, 0.0], 0.0), |(s, n), (x, y, _)| ([s[0] + x as f32 + 0.5, s[1] + y as f32 + 0.5], n + 1.0));
        Some(format!("{:.0} {:.0}", sum[0] / n / 8.0, sum[1] / n / 8.0))
    };
    let mut out: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")).filter_map(|f| {
        let scene: serde_json::Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
        let flags = &scene["flags"];
        let relief = flags[crate::export::LIVE_MODULE].get("relief")?;
        let who = if flags["boundless"].is_object() { "мир" } else if flags[crate::export::OWN_MODULE].get("district").is_some() { "район" } else { "сцена" };
        let Some(levels) = relief["levels"].as_object() else { return Some(format!("{who}: одна, яма {}", pit(&relief["src"])?)) };
        let pits: Vec<_> = scene["levels"].as_array()?.iter().filter_map(|l| pit(&levels.get(l["_id"].as_str()?)?["src"])).collect();
        Some(format!("{who}: 1 и 2, ямы {}", pits.join(" и ")))
    }).collect();
    out.sort();
    out
}

/// Уровни налитого.
#[cfg(not(target_arch = "wasm32"))]
fn pools_of(app: &App) -> Vec<f32> {
    app.map.dents.iter().flat_map(|d| &d.pools).map(|p| p.level).collect()
}

/// Точки на ползунке уровня: от числа до числа. Сама дорожка — слева, дальше число и подпись.
#[cfg(not(target_arch = "wasm32"))]
fn pour_slider(app: &App, from: f32, to: f32) -> (Pos2, Pos2) {
    let r = app.pour_rects[0];
    let at = |v: f32| pos2(r.left() + 7.0 + v * 106.0, r.center().y);
    (at(from), at(to))
}

/// Последний шаг сценария: новый шаг — новое число.
const LAST: usize = 238;

/// Ящик 1×0,6×0,7 клетки: вид сверху и модель рядом, как их кладёт перенос набора CC0.
/// Картинка и размер в клетках.
#[cfg(not(target_arch = "wasm32"))]
fn test_crate(dir: &std::path::Path) -> Result<(PathBuf, [f32; 2]), String> {
    use crate::scene3d::{Alpha, Look, Material, Mesh, Vertex};
    let (x, y, z) = (0.5, 0.7, 0.3);
    let mut mesh = Mesh::default();
    let faces: [([f32; 3], [[f32; 3]; 4]); 5] = [
        ([0.0, 1.0, 0.0], [[-x, y, -z], [x, y, -z], [x, y, z], [-x, y, z]]),
        ([0.0, 0.0, 1.0], [[-x, 0.0, z], [x, 0.0, z], [x, y, z], [-x, y, z]]),
        ([0.0, 0.0, -1.0], [[x, 0.0, -z], [-x, 0.0, -z], [-x, y, -z], [x, y, -z]]),
        ([1.0, 0.0, 0.0], [[x, 0.0, z], [x, 0.0, -z], [x, y, -z], [x, y, z]]),
        ([-1.0, 0.0, 0.0], [[-x, 0.0, -z], [-x, 0.0, z], [-x, y, z], [-x, y, -z]]),
    ];
    for (n, q) in faces {
        let base = mesh.v.len() as u32;
        mesh.v.extend(q.iter().map(|&p| Vertex { p, n, uv: [0.0, 0.0] }));
        mesh.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let material = Material { look: Look::Color([150, 100, 50]), alpha: Alpha::Opaque, two_sided: true, repeat: true, opacity: 1.0, maps: None };
    let m = crate::model3d::Model3d { parts: vec![crate::model3d::Part3 { mesh, material }], images: Vec::new(), tops: Default::default() };
    let (img, cells) = crate::model3d::top_view(&m, 64.0)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let png = dir.join(format!("Crate_Test_{:.2}x{:.2}.png", cells[0], cells[1]));
    img.save(&png).map_err(|e| e.to_string())?;
    std::fs::write(png.with_extension("glb"), m.write_glb("Crate_Test")?).map_err(|e| e.to_string())?;
    Ok((png, cells))
}

/// Ключ картинки пола; у сплошного цвета — пусто.
fn texture_key(paint: &Paint) -> String {
    match paint {
        Paint::Texture(k) => k.clone(),
        Paint::Color(_) => String::new(),
    }
}

/// Доля слоя материала `material` в точке `x`, `y` (клетки).
fn ground_share(app: &App, material: u8, x: f32, y: f32) -> u8 {
    let m = &app.map;
    let p = (y * mask::RES as f32) as usize * m.rooms.w + (x * mask::RES as f32) as usize;
    m.terrain.iter().find(|c| c.material == material).map_or(0, |c| c.mask.at(p))
}
