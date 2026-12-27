//! Команды ИИ в окне редактора ([`crate::control`], [`crate::mcp`]): что делает
//! каждый инструмент MCP. Правка — как рукой: точка отмены, видна сразу.

use super::*;
use crate::map::{Glow, Label, Path as Road};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;

/// Ответ, которого ждут несколько кадров: картинка, место по координатам, выгрузка.
pub enum Waiting {
    /// Картинка области снимается плитками ([`App::start_picture`]): вернуть её ИИ
    /// (`max_px` — сторона) и/или записать в файл.
    Picture { reply: Sender<Result<Value, String>>, area: [f32; 4], max_px: u32, path: Option<PathBuf>, image: bool, grid: bool, light: Option<Box<(crate::lighting::Scene, crate::lighting::Time)>> },
    Place { reply: Sender<Result<Value, String>> },
    Export { reply: Sender<Result<Value, String>> },
}

/// Готовый ответ или ожидание.
pub(crate) enum Out {
    Done(Result<Value, String>),
    Wait(Waiting),
}

type Res = Result<Value, String>;

fn f(a: &Value, k: &str) -> Option<f32> {
    a.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn need(a: &Value, k: &str) -> Result<f32, String> {
    f(a, k).ok_or(format!("нужно число «{k}»"))
}

fn area_of(a: &Value) -> Option<[f32; 4]> {
    let v = a.get("area")?.as_array()?;
    let n: Vec<f32> = v.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect();
    (n.len() == 4).then(|| [n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])])
}

fn inside(area: Option<[f32; 4]>, p: [f32; 2]) -> bool {
    area.is_none_or(|r| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3])
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Floor => "floor",
        Kind::Wall => "wall",
        Kind::Door => "door",
        Kind::Object => "object",
        Kind::Roof => "roof",
    }
}

/// Вид мелкого рельефа словами команды `small_relief`.
fn dents_json(l: &crate::dents::Look) -> Value {
    let r = |v: f32| (v as f64 * 100.0).round() / 100.0;
    json!({"slope": r(l.slope), "ragged": r(l.rag), "bare": r(l.bare), "stones": r(l.stones), "rim": r(l.lip), "waves": r(l.wave), "shade": r(l.shade)})
}

/// Налитое в ямы: где самое глубокое место, чем, уровень и глубина в футах, сколько клеток.
fn pools_json(m: &Map) -> Value {
    let r = |v: f32| (v as f64 * 100.0).round() / 100.0;
    let ft = crate::dents::FT;
    let one = |p: &crate::pools::Pool| json!({"at": [r(p.at[0]), r(p.at[1])], "liquid": m.materials.get(p.material as usize).map(|x| x.name.clone()), "level": r(p.part()), "surface_ft": r(p.level * ft), "depth_ft": r((p.level - p.low) * ft), "cells": r(p.area())});
    m.dents.iter().flat_map(|d| &d.pools).map(one).collect()
}

impl App {
    /// Кадр управления: досмотреть ожидание, иначе взять следующую команду.
    pub(super) fn control_step(&mut self, ctx: &egui::Context) {
        if self.control.is_none() {
            return;
        }
        if self.control_wait.is_some() {
            self.control_wait_step(ctx);
            return;
        }
        let Some(req) = self.control.as_ref().and_then(|c| c.rx.try_recv().ok()) else { return };
        // Окно «Новая карта» при запуске из MCP ждёт человека — ИИ его снимает.
        self.new_map = None;
        match self.run_tool(&req.tool, &req.args) {
            Out::Done(r) => {
                let _ = req.reply.send(r);
            }
            Out::Wait(w) => {
                self.control_wait = Some(match w {
                    Waiting::Picture { area, max_px, path, image, grid, light, .. } => Waiting::Picture { reply: req.reply, area, max_px, path, image, grid, light },
                    Waiting::Place { .. } => Waiting::Place { reply: req.reply },
                    Waiting::Export { .. } => Waiting::Export { reply: req.reply },
                });
            }
        }
        ctx.request_repaint();
    }

    /// Окно свёрнуто: `ui` не идёт, команды ИИ — отсюда. Правки карты делаются и так;
    /// снимку, выгрузке и поиску места нужны кадры — окно разворачивается, не отнимая
    /// фокус, и потом сворачивается обратно ([`Self::hide_after_ai`]). Раньше вызов
    /// при свёрнутом окне ждал, пока окно не развернут руками.
    pub(super) fn control_while_minimized(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().minimized) != Some(true) {
            return;
        }
        self.control_step(ctx);
        if (self.control_wait.is_some() || self.export.is_some()) && self.shown_for_ai.is_none() {
            self.shown_for_ai = Some(ctx.input(|i| i.time));
            self.show_window(ctx, false);
        }
    }

    /// Окно развернули для снимка — свернуть, когда полторы секунды нечего ждать:
    /// снимки подряд не мигают окном. Человек сам открыл окно — не трогать.
    pub(super) fn hide_after_ai(&mut self, ctx: &egui::Context) {
        let Some(since) = self.shown_for_ai else { return };
        let now = ctx.input(|i| i.time);
        if self.control_wait.is_some() || self.export.is_some() {
            self.shown_for_ai = Some(now);
        } else if ctx.input(|i| i.viewport().focused) == Some(true) {
            self.shown_for_ai = None;
        } else if now - since >= 1.5 {
            self.shown_for_ai = None;
            self.show_window(ctx, true);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    /// Идёт выгрузка: обычная или мир Boundless.
    pub(crate) fn exporting(&self) -> bool {
        self.export.is_some() || self.big.is_some()
    }

    /// Ошибка, что правка положила в окно ошибки, — в ответ ИИ, а не на экран.
    fn take_error(&mut self) -> Result<(), String> {
        match self.error.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn control_wait_step(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        match self.control_wait.take() {
            Some(Waiting::Picture { reply, area, max_px, path, image, grid, light }) => {
                if self.export.is_some() {
                    self.control_wait = Some(Waiting::Picture { reply, area, max_px, path, image, grid, light });
                } else {
                    let r = match self.picture.take() {
                        Some(mut img) => {
                            if let Some(l) = &light {
                                crate::lighting::apply(&mut img, area, &l.0, l.1);
                            }
                            picture_reply(img, area, max_px, path.as_deref(), image, grid)
                        }
                        None => Err("картинка не снялась".into()),
                    };
                    let _ = reply.send(r);
                }
            }
            Some(Waiting::Place { reply }) => {
                if self.place.busy() {
                    self.control_wait = Some(Waiting::Place { reply });
                } else {
                    let r = self.take_error().map(|_| json!({"done": self.notice.clone().unwrap_or_default(), "width": self.map.width, "height": self.map.height}));
                    let _ = reply.send(r);
                }
            }
            Some(Waiting::Export { reply }) => {
                if self.exporting() {
                    self.control_wait = Some(Waiting::Export { reply });
                } else {
                    let r = self.take_error().map(|_| json!({"done": self.notice.clone().unwrap_or_default(), "timing": self.export_timing.clone()}));
                    let _ = reply.send(r);
                }
            }
            None => {}
        }
    }

    /// Ключ ассета: точный ключ, а нет — первый по имени. Ключ в цвете (`tint:…:ключ`)
    /// годится, если годится сама картинка.
    fn asset_key(&self, name: &str) -> Result<String, String> {
        if let (Some(_), inner) = library::untint(name) {
            self.asset_key(inner)?;
            return Ok(name.to_owned());
        }
        if self.library.assets.iter().any(|a| a.key == name) || name.starts_with(library::BUILTIN) || name.starts_with("set:") {
            return Ok(name.to_owned());
        }
        let low = name.to_lowercase();
        self.library
            .assets
            .iter()
            .find(|a| a.name.to_lowercase() == low)
            .or_else(|| self.library.assets.iter().find(|a| a.name.to_lowercase().contains(&low)))
            .map(|a| a.key.clone())
            .ok_or(format!("нет ассета «{name}» — найдите ключ через find_assets"))
    }

    pub(crate) fn run_tool(&mut self, tool: &str, a: &Value) -> Out {
        let r = match tool {
            "map_info" => {
                let mut info = self.tool_info();
                info["frame"] = self.prof.report();
                // Память масок всех этажей: только куски с точками (пустые и залитые — без неё).
                let masks: usize = std::iter::once(&self.map)
                    .chain(self.levels.iter().enumerate().filter(|(k, _)| *k != self.level).map(|(_, m)| m))
                    .map(|m| m.rooms.bytes() + m.shade.as_ref().map_or(0, |s| s.bytes()) + m.dents.as_ref().map_or(0, |d| d.bytes()) + m.terrain.iter().chain(&m.room_floor).map(|c| c.mask.bytes()).sum::<usize>())
                    .sum();
                info["mask_mb"] = json!((masks as f64 / 1048576.0 * 10.0).round() / 10.0);
                info["textures"] = self.textures.stats();
                info["ground_cache"] = self.ground_cache.stats();
                if a["reset_frames"].as_bool() == Some(true) {
                    self.prof.clear();
                }
                Ok(info)
            }
            "list_prefabs" => Ok(json!({"prefabs": self.prefabs.iter().map(|(_, p)| {
                let s = p.span();
                json!({"name": p.name, "objects": p.props.len(), "span": [(s[0] * 10.0).round() / 10.0, (s[1] * 10.0).round() / 10.0]})
            }).collect::<Vec<_>>()})),
            "save_prefab" => {
                let idx: Vec<usize> = a["indices"].as_array().map(|l| l.iter().filter_map(|v| v.as_u64().map(|v| v as usize)).collect()).unwrap_or_default();
                let name = a["name"].as_str().unwrap_or_default().to_owned();
                self.save_prefab(&name, &idx).map(|p| json!({"saved": p, "objects": idx.len()}))
            }
            "place_prefab" => {
                let name = a["name"].as_str().unwrap_or_default();
                match self.prefabs.iter().position(|(_, p)| p.name == name) {
                    None => Err(format!("префаба «{name}» нет; есть: {}", self.prefabs.iter().map(|(_, p)| p.name.clone()).collect::<Vec<_>>().join(", "))),
                    Some(i) => match (f(a, "x"), f(a, "y")) {
                        (Some(x), Some(y)) => {
                            let keep = self.object_rot;
                            self.object_rot = f(a, "rotation").unwrap_or(0.0);
                            let placed = self.place_prefab(i, [x, y], true);
                            self.object_rot = keep;
                            Ok(json!({"indices": placed}))
                        }
                        _ => Err("нужны x и y — середина префаба".into()),
                    },
                }
            }
            "describe" => Ok(self.tool_describe(a)),
            "check_map" => {
                let (inp, out) = self.check_now();
                let r2 = |v: f64| (v * 100.0).round() / 100.0;
                let issues: Vec<Value> = out
                    .iter()
                    .map(|i| json!({"kind": i.kind.tag(), "text": i.text, "line": i.line(), "at": [r2(i.at[0]), r2(i.at[1])], "objects": i.objects}))
                    .collect();
                Ok(json!({"count": out.len(), "objects": inp.objs.len(), "roofs": inp.houses.len(), "doors": inp.doors.len(), "issues": issues}))
            }
            "find_assets" => self.tool_find(a),
            "add_object" => self.tool_add_object(a),
            "edit_object" => self.tool_edit_object(a),
            "remove" => self.tool_remove(a),
            "paint" => self.tool_paint(a, false),
            "erase" => self.tool_paint(a, true),
            "shade" => self.tool_shade(a),
            "relief" => self.tool_relief(a),
            "small_relief" => self.tool_small_relief(a),
            "add_wall" => self.tool_add_wall(a),
            "add_door" => self.tool_add_door(a),
            "edit_door" => self.tool_edit_door(a),
            "preview_assets" => self.tool_preview_assets(a),
            "batch" => self.tool_batch(a),
            "add_label" => self.tool_add_label(a),
            "add_inspect_zone" => self.tool_add_inspect_zone(a),
            "edit_inspect_zone" => self.tool_edit_inspect_zone(a),
            "edit_label" => self.tool_edit_label(a),
            "add_path" => self.tool_add_path(a),
            "set_wall_style" => self.tool_wall_style(a),
            "edit_roof" => self.tool_edit_roof(a),
            "add_roof" => self.tool_add_roof(a),
            "add_platform" => self.tool_add_platform(a),
            "edit_platform" => self.tool_edit_platform(a),
            "set_scene" => self.tool_set_scene(a),
            "add_level" => self.tool_add_level(a),
            "switch_level" => self.tool_switch_level(a),
            "grow_map" => self.tool_grow_map(a),
            "crop_map" => self.tool_crop_map(a),
            "wow_models" => self.tool_wow_models(a),
            "wow_import" => self.tool_wow_import(a),
            "wow_location" => self.tool_wow_location(a),
            "reload_assets" => {
                if let Some(dir) = self.settings.textures_dir.clone() {
                    self.reread_folder(&dir);
                }
                let count = |k: Kind| self.library.assets.iter().filter(|x| x.kind == k).count();
                Ok(json!({"folder": self.settings.textures_dir, "live": crate::map::live_names(), "objects": count(Kind::Object), "floors": count(Kind::Floor), "walls": count(Kind::Wall), "doors": count(Kind::Door), "library_loading": self.library.loading()}))
            }
            "undo" => {
                let n = a["steps"].as_u64().unwrap_or(1).clamp(1, 50);
                for _ in 0..n {
                    self.undo();
                }
                Ok(json!({"undone": n}))
            }
            "view" | "render_picture" => {
                let area = area_of(a).unwrap_or([0.0, 0.0, self.map.width as f32, self.map.height as f32]);
                let longest = (area[2] - area[0]).max(area[3] - area[1]).max(1.0);
                let (max_px, px, path, image) = if tool == "view" {
                    let max_px = a["max_px"].as_u64().unwrap_or(1024).clamp(128, 2048) as u32;
                    (max_px, (max_px as f32 / longest).floor().max(2.0) as u32, None, true)
                } else {
                    let Some(path) = a["path"].as_str().filter(|p| !p.is_empty()) else { return Out::Done(Err("нужен path — куда записать картинку".into())) };
                    let px = a["px"].as_u64().unwrap_or(70).clamp(10, 300) as u32;
                    (u32::MAX, px, Some(PathBuf::from(path)), false)
                };
                if self.export.is_some() {
                    return Out::Done(Err("идёт выгрузка — подождите".into()));
                }
                // Неверное значение — отказ, а не молча «как днём» (`lighting: true` давал дневной снимок).
                let roofs = match picture_word(a, "roofs", "solid") {
                    Ok("solid") => 1.0,
                    Ok("ghost") => 0.35,
                    Ok("hidden") => 0.0,
                    _ => return Out::Done(Err("roofs: solid, ghost или hidden".into())),
                };
                let time = match picture_word(a, "lighting", "day").and_then(crate::lighting::Time::parse) {
                    Ok(t) => t,
                    Err(e) => return Out::Done(Err(e)),
                };
                // Не `true` и не `false` — отказ: иначе `"false"` отметил бы тайные ходы на картинке игрокам.
                let secrets = match a.get("secrets").filter(|v| !v.is_null()).map(|v| v.as_bool()) {
                    None => true,
                    Some(Some(v)) => v,
                    Some(None) => return Out::Done(Err("secrets: true или false".into())),
                };
                // Вечер и ночь: огни, стены и окна — те же, что уйдут в Foundry.
                let light = (time != crate::lighting::Time::Day).then(|| {
                    let lay = crate::export::layout(&self.map, &self.map.room_edges());
                    let covers = if roofs >= 1.0 { self.roof_outlines() } else { Vec::new() };
                    Box::new((crate::lighting::Scene::new(&lay, self.map.rooms.clone(), covers), time))
                });
                self.start_picture(area, px, roofs, secrets);
                let grid = a["grid"].as_bool().unwrap_or(false);
                return Out::Wait(Waiting::Picture { reply: dummy(), area, max_px, path, image, grid, light });
            }
            "generate" => self.tool_generate(a),
            "build_plan" => self.tool_plan(a),
            "terrain_from_place" => return self.tool_place(a),
            "new_map" => {
                let (w, h) = (a["width"].as_u64().unwrap_or(30) as u32, a["height"].as_u64().unwrap_or(20) as u32);
                self.new_map(w, h);
                Ok(json!({"width": self.map.width, "height": self.map.height}))
            }
            "open_map" => {
                let path = PathBuf::from(a["path"].as_str().unwrap_or_default());
                if self.open_path(&path) { Ok(self.tool_info()) } else { Err(String::new()) }
            }
            "save_map" => {
                let path = a["path"].as_str().map(PathBuf::from).or_else(|| self.path.clone());
                match path {
                    Some(p) if self.save_to(&p) => Ok(json!({"saved": p})),
                    Some(_) => Err(String::new()),
                    None => Err("у карты ещё нет файла — укажите path".into()),
                }
            }
            "export_foundry" => {
                let dir = PathBuf::from(a["dir"].as_str().unwrap_or_default());
                if dir.as_os_str().is_empty() {
                    Err("нужна папка dir".into())
                } else {
                    let px = a["px"].as_u64().unwrap_or(EXPORT_PX as u64).clamp(50, 400) as u32;
                    let name = self.name();
                    let area = a["area"].as_array().filter(|v| v.len() == 4).map(|v| {
                        let at = |i: usize| v[i].as_f64().unwrap_or(0.0).max(0.0);
                        [at(0).floor() as u32, at(1).floor() as u32, at(2).ceil() as u32, at(3).ceil() as u32]
                    });
                    if a["boundless"].as_bool().unwrap_or(false) {
                        if let Err(err) = self.start_boundless(dir, name, px, a["fresh"].as_bool().unwrap_or(false)) {
                            return Out::Done(Err(err));
                        }
                        return Out::Wait(Waiting::Export { reply: dummy() });
                    }
                    match area {
                        Some(area) => {
                            if let Err(err) = self.start_district(dir, name, px, area, false) {
                                return Out::Done(Err(err));
                            }
                        }
                        None => self.start_export(dir, name, px, false),
                    }
                    if let Some(e) = &mut self.export {
                        e.fresh = a["fresh"].as_bool().unwrap_or(false);
                    }
                    return Out::Wait(Waiting::Export { reply: dummy() });
                }
            }
            other => Err(format!("нет инструмента {other}")),
        };
        // Ошибка, что правка положила в окно, — в ответ; пустая — та же ошибка из окна.
        let r = match (r, self.error.take()) {
            (Err(e), Some(w)) if e.is_empty() => Err(w),
            (Err(e), _) => Err(e),
            (Ok(_), Some(w)) => Err(w),
            (Ok(v), None) => Ok(v),
        };
        Out::Done(r)
    }

    fn tool_info(&self) -> Value {
        let m = &self.map;
        json!({
            "width": m.width, "height": m.height,
            "name": self.name(),
            "file": self.path,
            "unsaved": self.dirty,
            "level": self.level, "levels": self.levels.len(),
            "level_names": (0..self.levels.len()).map(|k| self.level_name(k)).collect::<Vec<_>>(),
            "seed": m.seed,
            "scene": {"ambience": m.ambience, "light": m.scene_light, "own_light": m.has_own_light(), "particles": m.particles, "weather": m.weather, "current": m.current, "drift": m.drift,
                "shadows": {"on": m.shadows.on, "angle": m.shadows.angle, "dist": m.shadows.dist, "blur": m.shadows.blur, "opacity": m.shadows.opacity, "fade": m.shadows.fade}},
            "objects": m.props.len(), "walls": m.walls.len(), "doors": m.portals.len(),
            "labels": m.labels.len(), "paths": m.paths.len(), "roofs": m.roofs.len() + m.outline_roofs.len(), "platforms": m.platforms.len(),
            "inspect_zones": m.inspects.len(), "inspect_objects": m.props.iter().filter(|p| p.inspect.is_some()).count(),
            "relief": m.relief.as_ref().map(|r| {
                let (lo, hi) = r.data.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
                json!({"lowest": (lo * 100.0).round() / 100.0, "highest": (hi * 100.0).round() / 100.0, "face": r.face_key(), "ridge": r.ridge_key(), "under": r.under_key(), "natural": r.natural})
            }),
            "small_relief": m.dents.as_ref().map(|d| {
                let mut v = json!({"look": dents_json(&d.look), "soil": d.soil});
                if !d.styles.is_empty() {
                    v["own_looks"] = d.styles.iter().map(|s| json!({"look": dents_json(&s.look), "soil": s.soil})).collect();
                }
                if !d.pools.is_empty() {
                    v["pools"] = pools_json(m);
                }
                v
            }),
            "materials": m.materials.iter().enumerate().map(|(i, x)| {
                let mut j = json!({"index": i, "name": x.name, "texture": match &x.paint { Paint::Texture(t) => Some(t.clone()), Paint::Color(_) => None }});
                if x.rot != 0.0 {
                    j["angle"] = json!(x.rot);
                }
                if !x.seep.is_off() {
                    j["seams"] = if x.seep == map::Seep::High { json!("raised") } else { json!(true) };
                }
                j
            }).collect::<Vec<_>>(),
            "cell": "5 ft (1.524 m); x right, y down, origin top-left",
        })
    }

    fn tool_describe(&self, a: &Value) -> Value {
        let want = |s: &str| a["include"].as_array().is_none_or(|l| l.iter().any(|x| x.as_str() == Some(s)));
        let area = area_of(a);
        let limit = a["limit"].as_u64().unwrap_or(200) as usize;
        let m = &self.map;
        let mut out = serde_json::Map::new();
        let r2 = |v: f32| (v * 100.0).round() / 100.0;
        let asked = |s: &str| a["include"].as_array().is_some_and(|l| l.iter().any(|x| x.as_str() == Some(s)));
        if want("objects") {
            // Видимая часть картинки — только по прямой просьбе (`visible`): картинку ради неё
            // приходится раскрывать. Самопроверке карты по ней видно, сколько места предмет занимает
            // на самом деле: у FA вокруг предмета поля под тень, у своих ассетов холст занят весь.
            let visible = asked("visible");
            let mut boxes: std::collections::HashMap<&str, Option<([f32; 4], Vec<u16>)>> = std::collections::HashMap::new();
            let list: Vec<Value> = m
                .props
                .iter()
                .enumerate()
                .filter(|(_, p)| inside(area, p.pos))
                .take(limit)
                .map(|(i, p)| {
                    let mut row = object_row(i, p);
                    if visible {
                        let seen = boxes.entry(p.asset.as_str()).or_insert_with(|| library::visible_shape(&self.textures.sources, &p.asset));
                        if let Some((v, mask)) = seen {
                            row["vis"] = json!(visible_cells(*v, p));
                            row["mask"] = json!(mask);
                        }
                    }
                    row
                })
                .collect();
            out.insert("objects".into(), json!(list));
        }
        if want("walls") {
            let list: Vec<Value> = m.walls.iter().enumerate().filter(|(_, w)| w.points.iter().any(|&p| inside(area, p))).take(limit).map(|(i, w)| wall_row(i, w)).collect();
            out.insert("walls".into(), json!(list));
            out.insert("room_walls".into(), json!("walls along painted rooms are automatic and not listed; change them by painting/erasing rooms"));
        }
        // Стены по краю закрашенных комнат — только по прямой просьбе: на большой карте их много.
        // Самопроверка карт без крыш (станция, подземелье) узнаёт по ним, что внутри, а что снаружи.
        if asked("room_walls") {
            let list: Vec<Value> = m.room_edges().into_iter().filter(|(p, q)| inside(area, *p) || inside(area, *q)).map(|(p, q)| json!([[r2(p[0]), r2(p[1])], [r2(q[0]), r2(q[1])]])).collect();
            out.insert("room_walls".into(), json!(list));
        }
        if want("doors") {
            let list: Vec<Value> = m.portals.iter().enumerate().filter(|(_, d)| inside(area, d.center())).take(limit).map(|(i, d)| door_json(i, d)).collect();
            out.insert("doors".into(), json!(list));
        }
        if want("inspect_zones") {
            let list: Vec<Value> = m.inspects.iter().enumerate().filter(|(_, z)| inside(area, z.center())).take(limit).map(|(i, z)| inspect_zone_row(i, z)).collect();
            out.insert("inspect_zones".into(), json!(list));
        }
        if want("labels") {
            let list: Vec<Value> = m.labels.iter().enumerate().filter(|(_, l)| inside(area, l.pos)).take(limit).map(|(i, l)| json!({"index": i, "text": l.text, "x": l.pos[0], "y": l.pos[1], "size": l.size})).collect();
            out.insert("labels".into(), json!(list));
        }
        if want("roofs") {
            let list: Vec<Value> = m
                .roofs
                .iter()
                .enumerate()
                .filter(|(_, r)| inside(area, [(r.a[0] + r.b[0]) / 2.0, (r.a[1] + r.b[1]) / 2.0]))
                .take(limit)
                .map(|(i, r)| json!({"index": i, "area": [r.a[0], r.a[1], r.b[0], r.b[1]], "overhang": r.overhang, "shape": format!("{:?}", r.shape).to_lowercase(), "turn": r.turn, "paint": r.paint, "name": library::label(&r.paint), "rail": r.rail}))
                .collect();
            let n = m.roofs.len();
            let mut list = list;
            list.extend(
                m.outline_roofs
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.pieces.first().and_then(|p| p.rings.first()).is_some_and(|ring| ring.iter().any(|&q| inside(area, q))))
                    .take(limit.saturating_sub(list.len()))
                    .map(|(i, r)| {
                        let p = &r.pieces[0];
                        json!({"index": n + i, "points": p.rings[0].iter().map(|q| [r2(q[0]), r2(q[1])]).collect::<Vec<_>>(), "overhang": p.overhang, "shape": form_name(p.form), "paint": p.paint, "name": library::label(&p.paint), "pieces": r.pieces.len()})
                    }),
            );
            out.insert("roofs".into(), json!(list));
        }
        if want("platforms") && !m.platforms.is_empty() {
            let list: Vec<Value> = m
                .platforms
                .iter()
                .enumerate()
                .filter(|(_, p)| p.points.iter().any(|&q| inside(area, q)))
                .take(limit)
                .map(|(i, p)| {
                    let mut row = platform_row(i, p);
                    row["points"] = json!(p.points.iter().map(|q| [r2(q[0]), r2(q[1])]).collect::<Vec<_>>());
                    // Перила — ломаными: через них не пройти (проверка прохода в check.py).
                    if p.rail {
                        let tidy = crate::platform::tidy(&p.points);
                        let lines: Vec<Value> = crate::platform::rails(&tidy, &self.platform_free(i), &p.stairs)
                            .iter()
                            .map(|(l, _)| json!(l.iter().map(|q| [r2(q[0]), r2(q[1])]).collect::<Vec<_>>()))
                            .collect();
                        row["rail_lines"] = json!(lines);
                    }
                    row
                })
                .collect();
            out.insert("platforms".into(), json!(list));
        }
        if want("paths") {
            let list: Vec<Value> = m
                .paths
                .iter()
                .enumerate()
                .filter(|(_, p)| p.points.iter().any(|&q| inside(area, q)))
                .take(limit)
                .map(|(i, p)| json!({"index": i, "material": m.materials.get(p.material).map(|x| x.name.clone()), "width": p.width, "points": p.points}))
                .collect();
            out.insert("paths".into(), json!(list));
        }
        Value::Object(out)
    }

    /// Поиск по словам с ранжированием ([`library::Asset::score`]): то же имя — первым,
    /// слово целиком выше куска чужого слова (`table` ≠ `tablet`), ломаное и особые
    /// ветки паков — ниже, если их не назвали; `exclude` — убрать совсем.
    fn tool_find(&mut self, a: &Value) -> Res {
        let words = library::name_tokens(a["query"].as_str().unwrap_or_default());
        let exclude = library::name_tokens(a["exclude"].as_str().unwrap_or_default());
        let kind = a["kind"].as_str();
        let limit = a["limit"].as_u64().unwrap_or(30).clamp(1, 200) as usize;
        let mut ranked: Vec<(f32, usize)> = self
            .library
            .assets
            .iter()
            .enumerate()
            .filter(|(_, x)| kind.is_none_or(|k| kind_name(x.kind) == k) && (exclude.is_empty() || !x.mentions(&exclude)))
            .filter_map(|(i, x)| Some((x.score(&words)?, i)))
            .collect();
        ranked.sort_by(|p, q| q.0.total_cmp(&p.0).then(p.1.cmp(&q.1)));
        let total = ranked.len();
        let hits: Vec<(String, String, String, Kind)> = ranked
            .into_iter()
            .take(limit)
            .map(|(_, i)| {
                let x = &self.library.assets[i];
                (x.key.clone(), x.name.clone(), x.folder.clone(), x.kind)
            })
            .collect();
        let list: Vec<Value> = hits
            .into_iter()
            .map(|(key, name, folder, kind)| {
                let size = (kind == Kind::Object).then(|| self.asset_size(&key));
                json!({"key": key, "name": name, "folder": folder, "kind": kind_name(kind), "size_cells": size})
            })
            .collect();
        Ok(json!({"assets": list, "found": total, "library_loading": self.library.loading()}))
    }

    fn tool_add_object(&mut self, a: &Value) -> Res {
        let mut asset = self.asset_key(a["asset"].as_str().unwrap_or_default())?;
        if let Some(Some(c)) = color_of(a, "recolor")? {
            asset = library::tint_key(c, &asset);
        }
        let (x, y) = (need(a, "x")?, need(a, "y")?);
        let size = self.asset_size(&asset);
        let light = glow_of(a)?.flatten();
        let layer = layer_of(a)?.flatten();
        let shadow = shadow_of(a)?.flatten();
        let canopy = canopy_of(a)?.flatten();
        let tint = color_of(a, "tint")?.flatten();
        let glow = glow_tune_of(a, None)?.flatten();
        let sunk = sunk_of(a)?.flatten();
        let inspect = inspect_of(a.get("inspect"), None)?.flatten();
        let scale = f(a, "scale").unwrap_or(1.0).clamp(0.05, 20.0);
        let (pos, rot, wall) = self.facing(a, &asset, size, scale, [x, y], 0.0)?;
        self.checkpoint();
        if inspect.is_some() {
            self.ensure_inspect_file();
        }
        self.map.props.push(Prop { asset, pos, size, rot, scale, shadow, light, canopy, layer, tint, open: None, glow, sunk, flip: a["flip"].as_bool().unwrap_or(false), inspect, ground: a["ground"].as_bool().unwrap_or(false) });
        let i = self.map.props.len() - 1;
        self.sel = Some(Sel::Prop(i));
        let p = &self.map.props[i];
        let mut out = json!({"index": i, "x": r3(p.pos[0]), "y": r3(p.pos[1]), "rotation": r3(p.rot), "size_cells": size, "light": glow_name(p.light()), "light_own": p.glow, "shadow": p.casts_shadow(), "tint": p.tint, "recolor": library::untint(&p.asset).0, "wall": wall});
        if let Some(ins) = &p.inspect {
            out["inspect"] = json!(ins);
        }
        Ok(out)
    }

    fn tool_edit_object(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        if i >= self.map.props.len() {
            return Err(format!("объекта {i} нет: их {}", self.map.props.len()));
        }
        let asset = match a["asset"].as_str() {
            Some(n) => Some(self.asset_key(n)?),
            None => None,
        };
        let size = asset.as_deref().map(|k| self.asset_size(k));
        let light = glow_of(a)?;
        let layer = layer_of(a)?;
        let shadow = shadow_of(a)?;
        let canopy = canopy_of(a)?;
        let tint = color_of(a, "tint")?;
        let recolor = color_of(a, "recolor")?;
        let glow = glow_tune_of(a, self.map.props[i].glow.as_ref())?;
        let sunk = sunk_of(a)?;
        let inspect = inspect_of(a.get("inspect"), self.map.props[i].inspect.as_ref())?;
        let now = &self.map.props[i];
        let pos = [f(a, "x").unwrap_or(now.pos[0]), f(a, "y").unwrap_or(now.pos[1])];
        let scale = f(a, "scale").map_or(now.scale, |s| s.clamp(0.05, 20.0));
        let (key, sz, rot0) = (asset.clone().unwrap_or_else(|| now.asset.clone()), size.unwrap_or(now.size), now.rot);
        let (pos, rot, wall) = self.facing(a, &key, sz, scale, pos, rot0)?;
        self.checkpoint();
        if matches!(inspect, Some(Some(_))) {
            self.ensure_inspect_file();
        }
        let p = &mut self.map.props[i];
        p.pos = pos;
        p.rot = rot;
        if let Some(ins) = inspect {
            p.inspect = ins;
        }
        if let Some(g) = light {
            p.light = g;
        }
        if let Some(g) = glow {
            p.glow = g;
        }
        if let Some(s) = sunk {
            p.sunk = s;
        }
        if let Some(f) = a.get("flip").and_then(Value::as_bool) {
            p.flip = f;
        }
        if let Some(g) = a.get("ground").and_then(Value::as_bool) {
            p.ground = g;
        }
        if let Some(s) = shadow {
            p.shadow = s;
        }
        if let Some(c) = canopy {
            p.canopy = c;
        }
        if let Some(t) = tint {
            p.tint = t;
        }
        if let Some(l) = layer {
            p.layer = l;
        }
        p.scale = scale;
        if let (Some(k), Some(sz)) = (asset, size) {
            p.redraw(k, sz);
        }
        match recolor {
            Some(Some(c)) => p.asset = library::tint_key(c, &p.asset),
            Some(None) => p.asset = library::untint(&p.asset).1.to_owned(),
            None => {}
        }
        self.sel = Some(Sel::Prop(i));
        let mut out = json!({"index": i, "x": r3(p.pos[0]), "y": r3(p.pos[1]), "rotation": r3(p.rot), "scale": p.scale, "asset": p.asset, "light": glow_name(p.light()), "light_own": p.glow, "shadow": p.casts_shadow(), "tint": p.tint, "recolor": library::untint(&p.asset).0, "wall": wall});
        if let Some(ins) = &p.inspect {
            out["inspect"] = json!(ins);
        }
        Ok(out)
    }

    /// Где встанет предмет и как повернётся: `look_at` — лицом (`front`) к точке,
    /// `against_wall` — спиной к ближайшей стене, вплотную по видимой части
    /// картинки. Явный `rotation` главнее обоих. Третье — стена, к которой прижат.
    fn facing(&mut self, a: &Value, key: &str, size: [f32; 2], scale: f32, pos: [f32; 2], rot_now: f32) -> Result<([f32; 2], f32, Option<Value>), String> {
        let front = a["front"].as_str().unwrap_or("bottom");
        let base = front_base(front)?;
        let look = point_at(a, "look_at");
        let explicit = f(a, "rotation");
        if a["against_wall"].as_bool() != Some(true) {
            let rot = match (explicit, look) {
                (Some(r), _) => r,
                (None, Some(t)) => look_rotation(pos, t, base).unwrap_or(rot_now),
                (None, None) => rot_now,
            };
            return Ok((pos, rot, None));
        }
        let (seg, half) = self.nearest_wall_face(pos, WALL_REACH).ok_or(format!("в {WALL_REACH} клетках от точки нет стены"))?;
        let rooms = &self.map.rooms;
        let inside = |q: [f32; 2]| rooms.get((q[0] * mask::RES as f32).floor() as isize, (q[1] * mask::RES as f32).floor() as isize) > 127;
        let (p, n) = wall_side(seg, pos, half, look, inside);
        let rot = explicit.unwrap_or_else(|| look_rotation(p, [p[0] + n[0], p[1] + n[1]], base).unwrap_or(rot_now));
        let vb = library::visible_box(&self.textures.sources, key).unwrap_or([-0.5, -0.5, 0.5, 0.5]);
        let back = back_extent(front, vb, size) * scale;
        // `inset` — насколько спинка утоплена в стену: настенная лампа, щиток сидят в ней.
        let inset = f(a, "inset").unwrap_or(0.0).clamp(0.0, 1.0);
        let d = half + back + 0.01 - inset;
        Ok(([p[0] + n[0] * d, p[1] + n[1] * d], rot, Some(json!({"a": seg.0, "b": seg.1, "normal": [r3(n[0]), r3(n[1])]}))))
    }

    /// Контуры крыш этажа: прямоугольные — с выносом, по контуру — внешние кольца.
    pub(super) fn roof_outlines(&self) -> Vec<Vec<[f32; 2]>> {
        let mut out: Vec<Vec<[f32; 2]>> = self
            .map
            .roofs
            .iter()
            .map(|r| {
                let o = r.overhang;
                let (x0, y0, x1, y1) = (r.a[0].min(r.b[0]) - o, r.a[1].min(r.b[1]) - o, r.a[0].max(r.b[0]) + o, r.a[1].max(r.b[1]) + o);
                vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            })
            .collect();
        for r in &self.map.outline_roofs {
            out.extend(r.pieces.iter().filter_map(|p| p.edge_rings().into_iter().next()));
        }
        out
    }

    /// Ближайшая к точке стена — свободная или комнаты — и половина её толщины.
    fn nearest_wall_face(&mut self, p: [f32; 2], reach: f32) -> Option<(Segment, f32)> {
        let edges = self.room_edges().to_vec();
        let mut faces: Vec<(Segment, f32)> = edges.iter().map(|s| (*s, self.map.edge_look(map::edge_key(s)).width / 2.0)).collect();
        for w in &self.map.walls {
            let half = w.style.as_ref().unwrap_or(&self.map.wall_style).width / 2.0;
            faces.extend(w.segments().map(|s| (s, half)));
        }
        faces.into_iter().map(|f| (map::segment_distance(p, f.0.0, f.0.1), f)).filter(|(d, _)| *d <= reach).min_by(|x, y| x.0.total_cmp(&y.0)).map(|(_, f)| f)
    }

    /// Помост: площадка выше пола. Контур — `points`, рамка `area`, круг `circle` (с `area` —
    /// часть круга в рамке) или рамка без круга (`outside_circle` с `area`: ярус за дугой).
    fn tool_add_platform(&mut self, a: &Value) -> Res {
        let mut pl = crate::platform::Platform::new(platform_outline(a)?, f(a, "height").unwrap_or(0.3).clamp(0.02, 1.5));
        if let Some(Some(c)) = color_of(a, "color")? {
            pl.color = c;
        }
        if let Some(Some(c)) = color_of(a, "side")? {
            pl.side = c;
        }
        if let Some(s) = f(a, "strength") {
            pl.strength = s.clamp(0.0, 1.0);
        }
        if let Some(stairs) = stairs_of(a)? {
            pl.stairs = stairs;
        }
        decor_of(a, &mut pl)?;
        self.checkpoint();
        self.map.platforms.push(pl);
        let i = self.map.platforms.len() - 1;
        Ok(platform_row(i, &self.map.platforms[i]))
    }

    fn tool_edit_platform(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        if i >= self.map.platforms.len() {
            return Err(format!("помоста {i} нет: их {}", self.map.platforms.len()));
        }
        let outline = if ["points", "area", "circle", "outside_circle"].iter().any(|k| a.get(*k).is_some()) { Some(platform_outline(a)?) } else { None };
        let (color, side, stairs) = (color_of(a, "color")?, color_of(a, "side")?, stairs_of(a)?);
        let mut decor = self.map.platforms[i].clone();
        // Новый контур — новые рёбра: открытые края прежнего к нему не относятся.
        if let Some(points) = &outline {
            decor.points = points.clone();
            decor.open.clear();
        }
        decor_of(a, &mut decor)?;
        self.checkpoint();
        let pl = &mut self.map.platforms[i];
        if let Some(points) = outline {
            pl.points = points;
        }
        if let Some(h) = f(a, "height") {
            pl.height = h.clamp(0.02, 1.5);
        }
        if let Some(c) = color {
            pl.color = c.unwrap_or_else(crate::platform::light);
        }
        if let Some(c) = side {
            pl.side = c.unwrap_or_else(crate::platform::steel);
        }
        if let Some(s) = f(a, "strength") {
            pl.strength = s.clamp(0.0, 1.0);
        }
        if let Some(stairs) = stairs {
            pl.stairs = stairs;
        }
        (pl.rail, pl.lights, pl.grates, pl.open) = (decor.rail, decor.lights, decor.grates, decor.open);
        Ok(platform_row(i, pl))
    }

    fn tool_remove(&mut self, a: &Value) -> Res {
        let mut idx: Vec<usize> = a["indices"].as_array().map(|l| l.iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect()).unwrap_or_default();
        idx.sort_unstable();
        idx.dedup();
        let what = a["what"].as_str().unwrap_or_default();
        let len = match what {
            "objects" => self.map.props.len(),
            "walls" => self.map.walls.len(),
            "doors" => self.map.portals.len(),
            "labels" => self.map.labels.len(),
            "paths" => self.map.paths.len(),
            "roofs" => self.map.roofs.len() + self.map.outline_roofs.len(),
            "platforms" => self.map.platforms.len(),
            "inspect_zones" => self.map.inspects.len(),
            _ => return Err("what: objects, walls, doors, labels, paths, roofs, platforms или inspect_zones".into()),
        };
        if let Some(&bad) = idx.iter().find(|&&i| i >= len) {
            return Err(format!("{what}: номера {bad} нет, их {len}"));
        }
        self.checkpoint();
        for &i in idx.iter().rev() {
            match what {
                "objects" => drop(self.map.props.remove(i)),
                "walls" => drop(self.map.walls.remove(i)),
                "doors" => drop(self.map.portals.remove(i)),
                "labels" => drop(self.map.labels.remove(i)),
                "roofs" if i >= self.map.roofs.len() => drop(self.map.outline_roofs.remove(i - self.map.roofs.len())),
                "roofs" => drop(self.map.roofs.remove(i)),
                "platforms" => drop(self.map.platforms.remove(i)),
                "inspect_zones" => drop(self.map.inspects.remove(i)),
                _ => drop(self.map.paths.remove(i)),
            }
        }
        self.sel = None;
        self.edges_dirty = true;
        Ok(json!({"removed": idx.len()}))
    }

    /// Пол по прямоугольнику, овалу или многоугольнику. Края — с шагом маски, четверть
    /// клетки: комната [4, 3, 14, 11] стенами встаёт ровно на 4, 14, 3 и 11, а пол
    /// до 9,5 — под стену `add_wall` на 9,5. `feather` — мягкий край: доля пути от края
    /// к середине, на которой сила спадает. У комнаты — только там, где она уже есть
    /// (гравий, песок, мох по полу пещеры, `room_patch`); где кисть добавляет комнату,
    /// край твёрдый — по нему встают стены.
    /// Сила кисти по фигуре `shape` (rect, oval или poly) — у paint, erase и shade.
    fn shape_weights(&self, a: &Value) -> Result<Vec<(usize, f32)>, String> {
        let (mw, mh) = (self.map.rooms.w, self.map.rooms.h);
        let shape = a["shape"].as_str().unwrap_or("rect");
        let weights = match shape {
            "poly" => {
                let pts = points_of(a);
                if pts.len() < 3 {
                    return Err("shape poly: нужны points — хотя бы три точки [x, y]".into());
                }
                mask::poly(mw, mh, &pts)
            }
            "rect" | "oval" => {
                let r = area_of(a).ok_or("нужна area: [x0, y0, x1, y1]")?;
                if shape == "oval" { mask::oval_f(mw, mh, r) } else { mask::rect_f(mw, mh, r) }
            }
            other => return Err(format!("shape «{other}»: rect, oval или poly")),
        };
        if weights.is_empty() {
            return Err("область пустая или вне карты".into());
        }
        Ok(weights)
    }

    /// Тень кистью, как «Тень» в окне: точка темнеет до `level` и не светлеет, сколько ни
    /// води; `level` 0 — стереть тень. Скала вокруг пещеры, пол под нависшим уступом.
    fn tool_shade(&mut self, a: &Value) -> Res {
        let (mw, mh) = (self.map.rooms.w, self.map.rooms.h);
        let mut weights = self.shape_weights(a)?;
        let level = f(a, "level").unwrap_or(0.6).clamp(0.0, 1.0);
        let feather = f(a, "feather").unwrap_or(0.5).clamp(0.0, 1.0);
        mask::soften(mw, mh, &mut weights, feather);
        self.checkpoint();
        if level > 0.0 {
            self.map.shade_paint(&weights, level);
        } else {
            self.map.shade_fade(&weights);
        }
        self.map.prune();
        let cells = (weights.iter().map(|w| w.1).sum::<f32>() / (mask::RES * mask::RES) as f32 * 100.0).round() / 100.0;
        Ok(json!({"cells": cells, "level": level, "feather": feather}))
    }

    fn tool_paint(&mut self, a: &Value, erase: bool) -> Res {
        let (mw, mh) = (self.map.rooms.w, self.map.rooms.h);
        let mut weights = self.shape_weights(a)?;
        let room = !erase && a["target"].as_str() == Some("room");
        let feather = f(a, "feather").unwrap_or(0.0).clamp(0.0, 1.0);
        let hard = if room && feather > 0.0 { weights.clone() } else { Vec::new() };
        mask::soften(mw, mh, &mut weights, feather);
        let area = |weights: &[(usize, f32)]| (weights.iter().map(|w| w.1).sum::<f32>() / (mask::RES * mask::RES) as f32 * 100.0).round() / 100.0;
        if erase {
            self.checkpoint();
            self.map.erase(&weights);
            self.edges_dirty = true;
            return Ok(json!({"erased_cells": area(&weights), "feather": feather}));
        }
        let mut m = self.material_turned(&a["material"], f(a, "angle"))?;
        // Свой «живой» вид: тот же материал, но с выбранным эффектом (или без) — отдельным.
        if let Some(live) = live_of(a)? {
            m = self.map.material_with_live(m, live).ok_or("в карте уже 255 материалов")?;
        }
        // По рисунку нижнего пола: `seams` — true (сперва в швы) или "raised" (сперва на камни).
        let seep = match &a["seams"] {
            Value::Bool(true) => Some(map::Seep::Low),
            Value::Bool(false) => Some(map::Seep::Off),
            Value::String(s) if s == "raised" => Some(map::Seep::High),
            Value::Null => None,
            _ => return Err("seams: true, false или \"raised\"".into()),
        };
        if let Some(seep) = seep {
            m = self.map.material_with_seep(m, seep).ok_or("в карте уже 255 материалов")?;
        }
        // Слой по рисунку комнат не растит: край у него мягкий и за стеной.
        if !hard.is_empty() && !self.map.seeps(m) {
            let rooms = &self.map.rooms;
            weights = room_patch(&hard, &weights, |i| rooms.at(i) > 200);
        }
        let cells = area(&weights);
        if self.map.seeps(m) {
            let strength = f(a, "strength").unwrap_or(0.35).clamp(0.0, 1.0);
            weights.iter_mut().for_each(|w| w.1 *= strength);
            self.checkpoint();
            self.map.paint_seeping(m, &weights);
            return Ok(json!({"material": m, "cells": cells, "seams": if self.map.materials[m].seep == map::Seep::High { json!("raised") } else { json!(true) }, "strength": strength, "feather": feather, "angle": self.map.materials[m].rot}));
        }
        self.checkpoint();
        self.map.paint(if room { Layer::Rooms } else { Layer::Floor }, m, &weights);
        self.edges_dirty = true;
        Ok(json!({"material": m, "cells": cells, "target": if room { "room" } else { "terrain" }, "feather": feather, "angle": self.map.materials[m].rot}))
    }

    /// Рельеф по прямоугольнику, овалу или многоугольнику — как кисть «Рельеф» в окне:
    /// `set` ведёт землю к высоте, `raise`/`lower` — на высоту, `smooth` сглаживает.
    /// Картинки кромок и «настоящий» вид — у рельефа всей карты.
    fn tool_relief(&mut self, a: &Value) -> Res {
        let (mw, mh) = (self.map.rooms.w, self.map.rooms.h);
        let mut probe = self.map.relief.clone().unwrap_or_else(|| crate::relief::Relief::for_cells(self.map.width, self.map.height));
        for (k, slot) in [("face", 0), ("ridge", 1), ("under", 2)] {
            if let Some(s) = a[k].as_str() {
                let key = if s.is_empty() { String::new() } else { self.asset_key(s)? };
                *[&mut probe.face, &mut probe.ridge, &mut probe.under][slot] = key;
            }
        }
        if let Some(n) = a["natural"].as_bool() {
            probe.natural = n;
        }
        let mode = a["mode"].as_str().unwrap_or("set");
        let height = f(a, "height").unwrap_or(1.0);
        let shaped = a.get("area").is_some() || a.get("points").is_some();
        let mut cells = 0.0;
        if shaped {
            let shape = a["shape"].as_str().unwrap_or(if a.get("points").is_some() && a.get("area").is_none() { "poly" } else { "rect" });
            let mut weights = match shape {
                "poly" => {
                    let pts = points_of(a);
                    if pts.len() < 3 {
                        return Err("shape poly: нужны points — хотя бы три точки [x, y]".into());
                    }
                    mask::poly(mw, mh, &pts)
                }
                "rect" | "oval" => {
                    let r = area_of(a).ok_or("нужна area: [x0, y0, x1, y1]")?;
                    if shape == "oval" { mask::oval_f(mw, mh, r) } else { mask::rect_f(mw, mh, r) }
                }
                other => return Err(format!("shape «{other}»: rect, oval или poly")),
            };
            if weights.is_empty() {
                return Err("область пустая или вне карты".into());
            }
            mask::soften(mw, mh, &mut weights, f(a, "feather").unwrap_or(0.0).clamp(0.0, 1.0));
            cells = (weights.iter().map(|w| w.1).sum::<f32>() / (mask::RES * mask::RES) as f32 * 100.0).round() / 100.0;
            let base = probe.clone();
            match mode {
                "smooth" => {
                    for _ in 0..3 {
                        probe.smooth(&weights);
                    }
                }
                "set" | "raise" | "lower" => {
                    for &(i, v) in &weights {
                        let b = base.data[i];
                        probe.data[i] = match mode {
                            "raise" => b + height * v,
                            "lower" => b - height * v,
                            _ => b + (height - b) * v,
                        };
                    }
                }
                other => return Err(format!("mode «{other}»: set, raise, lower или smooth")),
            }
        } else if !["face", "ridge", "under", "natural"].iter().any(|k| a.get(*k).is_some()) {
            return Err("нужна область (area или points) — или картинки кромок face / ridge / under, natural".into());
        }
        self.checkpoint();
        let (lo, hi) = probe.data.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        let summary = json!({"cells": cells, "mode": mode, "height": height, "lowest": (lo * 100.0).round() / 100.0, "highest": (hi * 100.0).round() / 100.0,
            "face": probe.face_key(), "ridge": probe.ridge_key(), "under": probe.under_key(), "natural": probe.natural});
        self.map.relief = Some(probe);
        self.map.prune();
        self.edges_dirty = true;
        Ok(summary)
    }

    /// Мелкий рельеф — как кисть «Ямы и кочки» в окне: мазок по точкам, вид и голая земля.
    fn tool_small_relief(&mut self, a: &Value) -> Res {
        use crate::dents::{self, Brush, Dents, Dig};
        // Мазок мыши, если он идёт, — раньше этого.
        self.end_dents();
        let (text, flag, number) = (Value::is_string, Value::is_boolean, Value::is_number);
        let kinds: [(&str, fn(&Value) -> bool); 10] = [("mode", text), ("preset", text), ("soil", text), ("look", Value::is_object), ("points", Value::is_array), ("separate", flag), ("add", flag), ("only_new", flag), ("size", number), ("depth", number)];
        if let Some((k, _)) = kinds.iter().find(|(k, ok)| !a[*k].is_null() && !ok(&a[*k])) {
            return Err(format!("{k}: значение не того вида — {}", a[*k]));
        }
        if points_of(a).len() != a["points"].as_array().map_or(0, Vec::len) {
            return Err("points: каждая точка — [x, y], два числа в клетках".into());
        }
        if let Some(mode @ ("pour" | "drain")) = a["mode"].as_str() {
            return self.tool_pour(a, mode == "drain");
        }
        if let Some(k) = ["liquid", "level"].iter().find(|k| !a[**k].is_null()) {
            return Err(format!("{k} — только вместе с mode pour"));
        }
        let dig = match a["mode"].as_str().unwrap_or("pit") {
            "pit" => Dig::Pit,
            "hump" => Dig::Hump,
            "ruts" => Dig::Ruts,
            "rough" => Dig::Rough,
            "level" => Dig::Level,
            other => return Err(format!("mode «{other}»: pit, hump, ruts, rough, level, pour или drain")),
        };
        let points = points_of(a);
        let only_new = a["only_new"].as_bool() == Some(true);
        if only_new && (points.is_empty() || dig == Dig::Level) {
            return Err("only_new — вид только этого мазка: нужны points и любой mode, кроме level".into());
        }
        if only_new && !a["look"]["waves"].is_null() {
            return Err("waves — неровность всей земли этажа: вместе с only_new не меняется".into());
        }
        let was = self.dents_look();
        // Названное в look меняется и у ям со своим видом — даже когда у этажа оно уже такое.
        let mut from = was;
        let mut look = was;
        if let Some(name) = a["preset"].as_str() {
            let k = ["normal", "meadow", "gullies", "fresh", "faint"].iter().position(|n| *n == name).ok_or_else(|| format!("preset «{name}»: normal, meadow, gullies, fresh или faint"))?;
            look = dents::PRESETS[k].1;
        }
        if only_new {
            look.wave = was.wave;
        }
        for (k, x) in a["look"].as_object().into_iter().flatten() {
            let (v, old) = match k.as_str() {
                "slope" => (&mut look.slope, &mut from.slope),
                "ragged" => (&mut look.rag, &mut from.rag),
                "bare" => (&mut look.bare, &mut from.bare),
                "stones" => (&mut look.stones, &mut from.stones),
                "rim" => (&mut look.lip, &mut from.lip),
                "waves" => (&mut look.wave, &mut from.wave),
                "shade" => (&mut look.shade, &mut from.shade),
                _ => return Err(format!("look.{k}: такого нет — есть slope, ragged, bare, stones, rim, waves, shade")),
            };
            let x = x.as_f64().filter(|x| (0.0..=1.0).contains(x)).ok_or_else(|| format!("look.{k}: число от 0 до 1, а не {x}"))?;
            (*v, *old) = (x as f32, -1.0);
        }
        let look = look.clamped();
        let soil = match a["soil"].as_str() {
            None => self.dents_soil().to_owned(),
            Some("") => String::new(),
            Some(s) => self.asset_key(s)?,
        };
        if points.is_empty() && ["preset", "look", "soil"].iter().all(|k| a[*k].is_null()) {
            return Err("нужны points — точки мазка [x, y] — или вид: preset, look, soil".into());
        }
        if dig == Dig::Ruts && points.len() == 1 {
            return Err("колеям нужны хотя бы две точки".into());
        }
        for (k, all) in [("size", dents::SIZE), ("depth", dig.depths())] {
            if f(a, k).is_some_and(|v| !all.contains(&v)) && dig != Dig::Level {
                return Err(format!("{k}: у {} от {} до {}", a["mode"].as_str().unwrap_or("pit"), all.start(), all.end()));
            }
        }
        let usual = Brush::default();
        let brush = Brush { dig, size: f(a, "size").unwrap_or(usual.size), depth: f(a, "depth").unwrap_or(usual.depth), add: a["add"].as_bool() == Some(true) };
        let (w, h, r) = (self.map.width as f32, self.map.height as f32, brush.size.clamp(*dents::SIZE.start(), *dents::SIZE.end()));
        if !points.is_empty() && points.iter().all(|p| p[0] < -r || p[1] < -r || p[0] > w + r || p[1] > h + r) {
            return Err(format!("все точки за краем карты {w}×{h}"));
        }
        // Первый мазок со своим видом вида этажа не задаёт.
        let (base, under) = if only_new { (was, self.dents_soil().to_owned()) } else { (look, soil.clone()) };
        let mut d = self.map.dents.clone().unwrap_or_else(|| Dents::for_cells(self.map.width, self.map.height, base, under));
        let own = only_new.then(|| dents::Style::new(look, soil.clone()));
        d.lay_on(&self.map);
        if !only_new {
            // Как в панели: перемена у всего — и у следующих мазков.
            let alike = !a["preset"].is_null();
            if alike || from != was {
                self.from_pools_was(&mut d, "вид", |d| if alike { d.dress(look) } else { d.tune(&from, &look) });
            }
            if !alike {
                self.dents_look = self.dents_look.tuned(&from, &look);
            } else {
                self.dents_look = look;
            }
            if !a["soil"].is_null() {
                d.soil_all(&soil);
                self.dents_soil = soil.clone();
            }
        }
        if a["separate"].as_bool() == Some(true) && dig != Dig::Ruts {
            points.iter().for_each(|p| d.draw(brush, own.as_ref(), &[*p]));
        } else {
            d.draw(brush, own.as_ref(), &points);
        }
        // Высота в точках мазка, футы: по ней видно, сколько уже набралось слоями.
        // Где земли нет (вода, лава, пустота), рельефа не видно — там null.
        let heights: Vec<Option<f64>> = points.iter().take(20).map(|p| dents::on_ground(&self.map, *p).then(|| ((d.lift_at(*p) * dents::FT) as f64 * 10.0).round() / 10.0)).collect();
        // Ничего не поменялось (ровняли ровное, копали у предела) — и шага отмены нет.
        let d = (!d.is_empty()).then_some(d);
        if d != self.map.dents {
            self.checkpoint();
            self.map.dents = d;
            self.rev += 1;
        }
        Ok(json!({"mode": a["mode"].as_str().unwrap_or("pit"), "points": points.len(), "heights": heights, "look": dents_json(&look), "soil": soil, "any": self.map.dents.is_some()}))
    }

    /// «Налить» и «Вылить»: каждая точка — своя яма.
    fn tool_pour(&mut self, a: &Value, drain: bool) -> Res {
        use super::small_relief::Pour;
        use crate::dents::Dents;
        let points = points_of(a);
        if points.is_empty() {
            return Err("нужны points — по точке в каждой яме".into());
        }
        if let Some(k) = ["preset", "look", "soil", "size", "depth", "add", "separate", "only_new"].iter().find(|k| !a[**k].is_null()) {
            return Err(format!("{k} — для мазка, а не для pour и drain"));
        }
        let mut map = self.map.clone();
        let Some(d) = &mut map.dents else { return Err("ям на этаже нет: сначала выкопай их (mode pit)".into()) };
        if drain {
            let had = d.pools.len();
            d.pools.retain(|o| !points.iter().any(|p| o.covers(*p)));
            if d.pools.len() == had {
                return Err("в этих точках ничего не налито".into());
            }
        } else {
            let part = match &a["level"] {
                Value::Null => 0.8,
                v => v.as_f64().filter(|v| (0.0..=1.0).contains(v)).ok_or("level — от 0 (лужа на дне) до 1 (до краёв)")? as f32,
            };
            let (key, own) = match a["liquid"].as_str() {
                None if !a["liquid"].is_null() => return Err("liquid: water, lava, swamp или картинка пола".into()),
                None | Some("water") => self.pour_picture(Pour::Water),
                Some("lava") => self.pour_picture(Pour::Lava),
                Some("swamp") => self.pour_picture(Pour::Swamp),
                Some(k) => (self.asset_key(k)?, true),
            };
            let m = self.liquid(&key);
            if Pour::of(&m).is_none() {
                return Err(format!("«{}» — не вода, не лава и не болото", m.name));
            }
            let m = map.material_index(m).ok_or("в карте уже 255 материалов")?;
            for p in &points {
                if !crate::dents::on_ground(&self.map, *p) {
                    return Err(format!("[{}, {}]: здесь нет земли — вода, лава, пустота или край карты", p[0], p[1]));
                }
                if map.dents.as_ref().is_some_and(|d| d.pools.len() >= crate::pools::MOST && d.pool_at(*p).is_none()) {
                    return Err(format!("на этаже уже {} луж", crate::pools::MOST));
                }
                let mut d = map.dents.take().unwrap_or_else(|| Dents::for_cells(map.width, map.height, Default::default(), String::new()));
                d.lay_on(&map);
                let made = d.pour(*p, m as u8, own, part);
                map.dents = Some(d);
                made.ok_or_else(|| format!("[{}, {}]: не удержится — это не яма или её край где-то открыт", p[0], p[1]))?;
            }
        }
        self.checkpoint();
        self.map = map;
        self.rev += 1;
        Ok(json!({"mode": if drain { "drain" } else { "pour" }, "pools": pools_json(&self.map)}))
    }

    fn tool_add_wall(&mut self, a: &Value) -> Res {
        let points = points_of(a);
        if points.len() < 2 {
            return Err("нужно хотя бы две точки".into());
        }
        self.checkpoint();
        let low = a["low"].as_bool().unwrap_or(false);
        self.map.walls.push(Wall { points, closed: a["closed"].as_bool().unwrap_or(false), bends: Vec::new(), low, style: None });
        self.edges_dirty = true;
        Ok(json!({"index": self.map.walls.len() - 1}))
    }

    /// Картинки проёма по ответу ИИ: `asset` — створка, окно или подоконник, `frame` —
    /// косяк; `""` — без картинки. Не названо — как в окне редактора, но по виду
    /// проёма: окну — подоконник, двери — створка.
    fn door_pictures(&self, a: &Value, kind: PortalKind) -> Result<(Option<String>, Option<String>), String> {
        let pick = |k: &str| -> Result<Option<String>, String> {
            match a[k].as_str() {
                Some("") => Ok(None),
                Some(n) => Ok(Some(self.asset_key(n)?)),
                None => Err(String::new()),
            }
        };
        let window_like = |k: &str| k.contains("window") || k.to_lowercase().contains("sill");
        let asset = match pick("asset") {
            Ok(v) => v,
            Err(e) if !e.is_empty() => return Err(e),
            Err(_) => match kind {
                PortalKind::Opening | PortalKind::Secret => None,
                PortalKind::Window => Some(self.door_asset.clone().filter(|k| window_like(k)).unwrap_or_else(|| format!("{}window_stone", library::BUILTIN))),
                _ => Some(self.door_asset.clone().filter(|k| !window_like(k)).unwrap_or_else(|| library::DEFAULT_DOOR.into())),
            },
        };
        let frame = match pick("frame") {
            Ok(v) => v,
            Err(e) if !e.is_empty() => return Err(e),
            Err(_) => if kind.hidden() { None } else { self.door_frame.clone() },
        };
        Ok((asset, frame))
    }

    /// Проём по отрезку `a`–`b`: оба конца ложатся на ближайшую стену (её линию в
    /// пределах отрезка стены), без привязки к сетке.
    fn door_on_wall(&mut self, a: [f32; 2], b: [f32; 2]) -> Result<([f32; 2], [f32; 2]), String> {
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let (s0, s1) = self
            .all_wall_segments()
            .into_iter()
            .map(|s| (s, map::segment_distance(mid, s.0, s.1)))
            .filter(|(_, d)| *d <= DOOR_REACH)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .ok_or("у середины отрезка нет стены")?
            .0;
        let (dx, dy) = (s1[0] - s0[0], s1[1] - s0[1]);
        let len2 = (dx * dx + dy * dy).max(1e-9);
        let on = |p: [f32; 2]| {
            let t = (((p[0] - s0[0]) * dx + (p[1] - s0[1]) * dy) / len2).clamp(0.0, 1.0);
            [s0[0] + dx * t, s0[1] + dy * t]
        };
        let (mut p, mut q) = (on(a), on(b));
        if ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt() < 0.2 {
            return Err("проём короче 0,2 клетки — концы сошлись на стене".into());
        }
        if (q[0], q[1]) < (p[0], p[1]) {
            std::mem::swap(&mut p, &mut q);
        }
        Ok((p, q))
    }

    fn tool_add_door(&mut self, a: &Value) -> Res {
        let kind = portal_kind(a["kind"].as_str().unwrap_or("door"))?;
        let (asset, frame) = self.door_pictures(a, kind)?;
        let i = if let (Some(pa), Some(pb)) = (point_at(a, "a"), point_at(a, "b")) {
            let (pa, pb) = self.door_on_wall(pa, pb)?;
            let w = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
            let frame = frame.map(|k| library::frame_for_width(&k, w));
            let portal = Portal { a: pa, b: pb, kind, asset, frame };
            let clash = self.map.portals.iter().position(|q| map::segment_distance(q.center(), portal.a, portal.b) < 0.01);
            self.checkpoint();
            let i = match clash {
                Some(i) => {
                    self.map.portals[i] = portal;
                    i
                }
                None => {
                    self.map.portals.push(portal);
                    self.map.portals.len() - 1
                }
            };
            self.sel = Some(Sel::Portal(i));
            i
        } else {
            let p = [need(a, "x").map_err(|_| "нужны x, y — точка у стены — или отрезок a, b".to_owned())?, need(a, "y")?];
            let width = f(a, "width").unwrap_or(if kind == PortalKind::DoubleDoor { 2.0 } else { self.door_width }).clamp(0.5, 8.0);
            // Окно редактора помнит свой выбор: подменить на время и вернуть.
            let was = (self.door_kind, self.door_width, self.door_asset.clone(), self.door_frame.clone());
            (self.door_kind, self.door_width, self.door_asset, self.door_frame) = (kind, width, asset, frame);
            let i = self.place_portal(p);
            (self.door_kind, self.door_width, self.door_asset, self.door_frame) = was;
            i.ok_or("рядом с точкой нет стены")?
        };
        Ok(door_json(i, &self.map.portals[i]))
    }

    /// Проём по номеру: вид, картинки створки и косяка, место по отрезку.
    fn tool_edit_door(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        if i >= self.map.portals.len() {
            return Err(format!("проёма {i} нет: их {}", self.map.portals.len()));
        }
        let kind = match a["kind"].as_str() {
            Some(k) => portal_kind(k)?,
            None => self.map.portals[i].kind,
        };
        let pick = |k: &str| -> Result<Option<Option<String>>, String> {
            match a[k].as_str() {
                None => Ok(None),
                Some("") => Ok(Some(None)),
                Some(n) => Ok(Some(Some(self.asset_key(n)?))),
            }
        };
        let (asset, frame) = (pick("asset")?, pick("frame")?);
        let ends = match (point_at(a, "a"), point_at(a, "b")) {
            (Some(pa), Some(pb)) => Some(self.door_on_wall(pa, pb)?),
            (None, None) => None,
            _ => return Err("отрезок — оба конца: a и b".into()),
        };
        self.checkpoint();
        let d = &mut self.map.portals[i];
        d.kind = kind;
        if let Some((pa, pb)) = ends {
            (d.a, d.b) = (pa, pb);
        }
        if let Some(v) = asset {
            d.asset = v;
        }
        if let Some(v) = frame {
            d.frame = v;
        }
        if matches!(kind, PortalKind::Opening) {
            d.asset = None;
        }
        let w = ((d.b[0] - d.a[0]).powi(2) + (d.b[1] - d.a[1]).powi(2)).sqrt();
        d.frame = d.frame.take().map(|k| library::frame_for_width(&k, w));
        self.sel = Some(Sel::Portal(i));
        self.edges_dirty = true;
        Ok(door_json(i, &self.map.portals[i]))
    }

    /// Лист ассетов: куда смотрит картинка при повороте 0, размер в клетках и где
    /// в ней непрозрачное. Картинка ИИ — в ответ, подробности — JSON.
    fn tool_preview_assets(&mut self, a: &Value) -> Res {
        let keys: Vec<String> = a["assets"].as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        if keys.is_empty() || keys.len() > 16 {
            return Err("assets: от 1 до 16 ключей из find_assets".into());
        }
        let tile = a["tile_px"].as_u64().unwrap_or(192).clamp(64, 512) as u32;
        let mut items = Vec::new();
        let mut info = Vec::new();
        for (n, name) in keys.iter().enumerate() {
            let key = self.asset_key(name)?;
            let size = self.asset_size(&key);
            let img = library::load_rgba(&self.textures.sources, &key).ok_or(format!("{name}: картинка не читается (пак не подключён?)"))?;
            let bbox = crate::sheet::alpha_bbox(&img);
            let r2 = |v: f32| (v * 1000.0).round() / 1000.0;
            info.push(json!({
                "tile": n + 1, "key": key, "name": library::label(&key), "size_cells": size, "pixels": [img.width(), img.height()],
                "alpha_bbox": bbox.map(|b| b.map(r2)),
                // То же в клетках от середины объекта при повороте 0 и масштабе 1.
                "visible_cells": bbox.map(|b| [r2((b[0] - 0.5) * size[0]), r2((b[1] - 0.5) * size[1]), r2((b[2] - 0.5) * size[0]), r2((b[3] - 0.5) * size[1])]),
            }));
            items.push((img, size));
        }
        let sheet = crate::sheet::contact_sheet(&items, tile);
        let mut png = Vec::new();
        sheet.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        use base64::Engine;
        Ok(json!({
            "assets": info,
            "legend": "each tile shows the asset at rotation 0, number top-left; TOP, RIGHT, BOTTOM, LEFT label the sides of the picture and are the values of `front` in add_object / edit_object (most FA furniture faces BOTTOM: its back is drawn at the top); faint lines are the cells it covers",
            "image_png_base64": base64::engine::general_purpose::STANDARD.encode(&png),
        }))
    }

    /// Пачка правок за один вызов: одна точка отмены на каждый тронутый этаж. Ошибка —
    /// вся пачка откатывается и ничего не меняется.
    fn tool_batch(&mut self, a: &Value) -> Res {
        const NOT_IN_BATCH: [&str; 19] = ["batch", "view", "render_picture", "export_foundry", "terrain_from_place", "generate", "build_plan", "new_map", "open_map", "save_map", "grow_map", "crop_map", "add_level", "undo", "reload_assets", "preview_assets", "wow_models", "wow_import", "wow_location"];
        let ops = a["ops"].as_array().ok_or("нужен ops: [{\"tool\": …, \"arguments\": {…}}]")?;
        if ops.is_empty() || ops.len() > 1000 {
            return Err("ops: от 1 до 1000 правок".into());
        }
        let mut list = Vec::new();
        for (k, op) in ops.iter().enumerate() {
            let tool = op["tool"].as_str().ok_or(format!("ops[{k}]: нет tool"))?;
            if NOT_IN_BATCH.contains(&tool) {
                return Err(format!("ops[{k}]: {tool} в batch нельзя — вызовите отдельно"));
            }
            list.push((tool.to_owned(), op.get("arguments").or_else(|| op.get("args")).cloned().unwrap_or(json!({}))));
        }
        self.end_dents();
        let start = self.level;
        let brush = (self.dents_look, self.dents_soil.clone());
        self.batch = Some(Vec::new());
        let mut results = Vec::new();
        let mut failed = None;
        for (k, (tool, args)) in list.iter().enumerate() {
            match self.run_tool(tool, args) {
                Out::Done(Ok(v)) => results.push(v),
                Out::Done(Err(e)) => {
                    failed = Some(format!("ops[{k}] {tool}: {e}"));
                    break;
                }
                Out::Wait(_) => {
                    failed = Some(format!("ops[{k}] {tool}: ждёт кадров — в batch нельзя"));
                    break;
                }
            }
        }
        let touched = self.batch.take().unwrap_or_default();
        if let Some(e) = failed {
            for _ in 0..touched.len() {
                self.undo();
            }
            self.redo.clear();
            self.switch_level(start);
            (self.dents_look, self.dents_soil) = brush;
            return Err(format!("{e} — пачка откатана, карта как была"));
        }
        Ok(json!({"done": results.len(), "results": results, "undo_steps": touched.len()}))
    }

    /// Нарисованная зона осмотра: место, а не предмет.
    fn tool_add_inspect_zone(&mut self, a: &Value) -> Res {
        let points = zone_points(a)?.ok_or("нужен area или points")?;
        let mut inspect = map::Inspect::default();
        inspect_fields(a, &mut inspect)?;
        self.checkpoint();
        self.ensure_inspect_file();
        self.map.inspects.push(map::InspectZone { points, inspect });
        let i = self.map.inspects.len() - 1;
        self.sel = Some(Sel::Inspect(i));
        Ok(inspect_zone_row(i, &self.map.inspects[i]))
    }

    fn tool_edit_inspect_zone(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        if i >= self.map.inspects.len() {
            return Err(format!("зоны осмотра {i} нет: их {}", self.map.inspects.len()));
        }
        let points = zone_points(a)?;
        let mut inspect = self.map.inspects[i].inspect.clone();
        inspect_fields(a, &mut inspect)?;
        self.checkpoint();
        let z = &mut self.map.inspects[i];
        if let Some(p) = points {
            z.points = p;
        }
        z.inspect = inspect;
        self.sel = Some(Sel::Inspect(i));
        Ok(inspect_zone_row(i, &self.map.inspects[i]))
    }

    fn tool_add_label(&mut self, a: &Value) -> Res {
        let text = a["text"].as_str().unwrap_or_default().trim().to_owned();
        if text.is_empty() {
            return Err("пустая надпись".into());
        }
        let mut l = Label::new(text, [need(a, "x")?, need(a, "y")?]);
        if let Some(s) = f(a, "size") {
            l.size = s.clamp(0.2, 20.0);
        }
        self.checkpoint();
        self.map.labels.push(l);
        Ok(json!({"index": self.map.labels.len() - 1}))
    }

    fn tool_edit_label(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        if i >= self.map.labels.len() {
            return Err(format!("подписи {i} нет: их {}", self.map.labels.len()));
        }
        let text = a["text"].as_str().map(|t| t.trim().to_owned());
        if text.as_deref() == Some("") {
            return Err("пустая надпись — удалите её через remove".into());
        }
        self.checkpoint();
        let l = &mut self.map.labels[i];
        if let Some(t) = text {
            l.text = t;
        }
        if let Some(x) = f(a, "x") {
            l.pos[0] = x;
        }
        if let Some(y) = f(a, "y") {
            l.pos[1] = y;
        }
        if let Some(s) = f(a, "size") {
            l.size = s.clamp(0.2, 20.0);
        }
        if let Some(r) = f(a, "rotation") {
            l.rot = r;
        }
        if let Some(g) = a["gm_only"].as_bool() {
            l.gm = g;
        }
        Ok(json!({"index": i, "text": l.text, "x": l.pos[0], "y": l.pos[1], "size": l.size, "rotation": l.rot, "gm_only": l.gm}))
    }

    fn levels_reply(&self) -> Value {
        json!({"level": self.level, "levels": (0..self.levels.len()).map(|k| self.level_name(k)).collect::<Vec<_>>()})
    }

    /// Новый этаж выше или ниже текущего; редактор переходит на него.
    fn tool_add_level(&mut self, a: &Value) -> Res {
        self.add_level(!a["below"].as_bool().unwrap_or(false));
        if let Some(n) = a["name"].as_str() {
            self.map.name = n.to_owned();
        }
        Ok(self.levels_reply())
    }

    /// Поля к карте по краям, на всех этажах; нарисованное сдвигается. Отменить
    /// нельзя: история хранит этаж, а размер у этажей общий.
    fn tool_grow_map(&mut self, a: &Value) -> Res {
        let side = |k: &str| a[k].as_u64().unwrap_or(0).min(map::MAX_SIDE as u64) as u32;
        let (l, t, r, b) = (side("left"), side("top"), side("right"), side("bottom"));
        if l + t + r + b == 0 {
            return Err("нужно хоть одно поле: left, top, right или bottom (клетки)".into());
        }
        let (w, h) = (self.map.width + l + r, self.map.height + t + b);
        if w > map::MAX_SIDE || h > map::MAX_SIDE {
            return Err(format!("карта {w}×{h} — больше {} клеток по стороне", map::MAX_SIDE));
        }
        self.map.grow(l, t, r, b);
        for (k, m) in self.levels.iter_mut().enumerate() {
            if k != self.level || m.width + l + r == w {
                m.grow(l, t, r, b);
            }
        }
        self.undo.clear();
        self.redo.clear();
        self.pour_at = None;
        self.touch();
        self.refresh_below();
        Ok(json!({"width": w, "height": h, "levels": self.levels.len().max(1), "origin": self.map.origin}))
    }

    fn tool_crop_map(&mut self, a: &Value) -> Res {
        let n = |k: &str| a[k].as_u64().map(|v| v.min(map::MAX_SIDE as u64) as u32);
        let (x, y) = (n("x").unwrap_or(0), n("y").unwrap_or(0));
        let (w0, h0) = (self.map.width, self.map.height);
        let (w, h) = (n("width").unwrap_or(w0.saturating_sub(x)), n("height").unwrap_or(h0.saturating_sub(y)));
        if w == 0 || h == 0 || x + w > w0 || y + h > h0 {
            return Err(format!("рамка {x}, {y}, {w}×{h} не внутри карты {w0}×{h0}"));
        }
        self.map = self.map.crop_all(x, y, w, h);
        for m in self.levels.iter_mut().filter(|m| (m.width, m.height) == (w0, h0)) {
            *m = m.crop_all(x, y, w, h);
        }
        // Выделение и начатое рисование держат номера и точки старой карты: после обрезки предметов
        // меньше, и выделенный последней правкой номер роняет отрисовку.
        self.sel = None;
        self.pour_at = None;
        self.picked.clear();
        self.draft.clear();
        self.draft_bends.clear();
        self.wall_join = None;
        self.path_draft.clear();
        self.moving = None;
        self.drag_from = None;
        self.edges_dirty = true;
        self.undo.clear();
        self.redo.clear();
        self.touch();
        self.refresh_below();
        Ok(json!({"width": w, "height": h, "levels": self.levels.len().max(1), "origin": self.map.origin}))
    }

    fn tool_switch_level(&mut self, a: &Value) -> Res {
        if let Some(k) = a["level"].as_u64() {
            let k = k as usize;
            if k >= self.levels.len() {
                return Err(format!("этажей {}: номер от 0 до {}", self.levels.len(), self.levels.len() - 1));
            }
            self.switch_level(k);
        }
        if let Some(n) = a["name"].as_str() {
            self.checkpoint();
            self.map.name = n.to_owned();
        }
        Ok(self.levels_reply())
    }

    /// Живое сцены для «Wild Canvas»: звук места, что летит от крон, погода, течение.
    fn tool_set_scene(&mut self, a: &Value) -> Res {
        use crate::plan::{PARTICLES, PLACES, SCENE_LIGHTS, WEATHERS};
        let pick = |key: &str, list: &[(&str, &str)]| -> Result<Option<String>, String> {
            match a[key].as_str() {
                None => Ok(None),
                Some(v) if list.iter().any(|(k, _)| *k == v) => Ok(Some(v.to_owned())),
                Some(v) => Err(format!("{key} «{v}»: одно из {}", list.iter().map(|(k, _)| format!("«{k}»")).collect::<Vec<_>>().join(", "))),
            }
        };
        let (ambience, particles, weather) = (pick("ambience", &PLACES)?, pick("particles", &PARTICLES)?, pick("weather", &WEATHERS)?);
        let light = pick("light", &SCENE_LIGHTS)?;
        let current = f(a, "current").map(|v| v.clamp(0.0, 3.0));
        let drift = f(a, "drift").map(|v| v.rem_euclid(360.0));
        let pt = |v: &Value| -> Result<[f32; 2], String> {
            match v.as_array().map(|p| p.iter().filter_map(Value::as_f64).collect::<Vec<_>>()) {
                Some(p) if p.len() == 2 => Ok([p[0] as f32, p[1] as f32]),
                _ => Err(format!("точка {v}: нужно [x, y]")),
            }
        };
        // Участки течения: прямоугольник `area` или многоугольник `points`.
        let flows = match a.get("flows").and_then(Value::as_array) {
            None => None,
            Some(list) => Some(
                list.iter()
                    .map(|fl| {
                        let points = if let Some(p) = fl["points"].as_array() {
                            p.iter().map(pt).collect::<Result<Vec<_>, _>>()?
                        } else {
                            let r: Vec<f32> = fl["area"].as_array().map(|v| v.iter().filter_map(Value::as_f64).map(|x| x as f32).collect()).unwrap_or_default();
                            let [x0, y0, x1, y1] = r[..] else { return Err("участок течения: нужен area [x0, y0, x1, y1] или points".to_owned()) };
                            vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                        };
                        if points.len() < 3 {
                            return Err("участок течения: меньше трёх точек".to_owned());
                        }
                        let current = fl["current"].as_f64().ok_or("участок течения: нужен current")? as f32;
                        Ok(map::Flow { points, current: current.clamp(0.0, 3.0), drift: fl["drift"].as_f64().unwrap_or(90.0).rem_euclid(360.0) as f32 })
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        };
        let rails = match a.get("rails").and_then(Value::as_array) {
            None => None,
            Some(list) => Some(
                list.iter()
                    .map(|r| {
                        let pts = r.as_array().ok_or("путь вагонетки — список точек")?.iter().map(pt).collect::<Result<Vec<_>, _>>()?;
                        if pts.len() < 2 { Err("путь вагонетки: меньше двух точек".to_owned()) } else { Ok(pts) }
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        };
        let own_light = a["own_light"].as_bool();
        if own_light.is_some() && self.levels.len() < 2 {
            return Err("own_light: свой свет бывает у этажа, когда их несколько".into());
        }
        let sun = &a["shadows"];
        if !sun.is_null() && !sun.is_object() {
            return Err("shadows: {on, angle, dist, blur, opacity, fade}".into());
        }
        self.checkpoint();
        let m = &mut self.map;
        if let Some(v) = sun["on"].as_bool() {
            m.shadows.on = v;
        }
        if let Some(v) = sun["angle"].as_f64() {
            m.shadows.angle = (v as f32).rem_euclid(360.0);
        }
        if let Some(v) = sun["dist"].as_f64() {
            m.shadows.dist = (v as f32).clamp(0.0, 3.0);
        }
        if let Some(v) = sun["blur"].as_f64() {
            m.shadows.blur = (v as f32).clamp(0.0, 3.0);
        }
        if let Some(v) = sun["opacity"].as_f64() {
            m.shadows.opacity = (v as f32).clamp(0.0, 1.0);
        }
        if let Some(v) = sun["fade"].as_f64() {
            m.shadows.fade = (v as f32).clamp(0.0, 1.0);
        }
        if let Some(v) = ambience {
            m.ambience = v;
        }
        if let Some(own) = own_light {
            self.set_own_light(own);
        }
        let m = &mut self.map;
        if let Some(v) = light {
            m.scene_light = v;
            m.built_light = false;
        }
        if let Some(v) = particles {
            m.particles = v;
        }
        if let Some(v) = weather {
            m.weather = v;
        }
        if let Some(v) = current {
            m.current = v;
        }
        if let Some(v) = drift {
            m.drift = v;
        }
        if let Some(v) = flows {
            m.flows = v;
        }
        if let Some(v) = rails {
            m.rails = v;
        }
        self.share_scene();
        let m = &self.map;
        let flows: Vec<Value> = m.flows.iter().map(|f| json!({"points": f.points, "current": f.current, "drift": f.drift})).collect();
        let s = &m.shadows;
        Ok(json!({"ambience": m.ambience, "light": m.scene_light, "own_light": m.has_own_light(), "particles": m.particles, "weather": m.weather, "current": m.current, "drift": m.drift, "flows": flows, "rails": m.rails,
            "shadows": {"on": s.on, "angle": s.angle, "dist": s.dist, "blur": s.blur, "opacity": s.opacity, "fade": s.fade}}))
    }

    fn tool_add_roof(&mut self, a: &Value) -> Res {
        if a.get("points").is_some_and(|v| !v.is_null()) {
            return self.tool_add_outline_roof(a);
        }
        let r = area_of(a).ok_or("нужна area: [x0, y0, x1, y1] по стенам дома — или points: контур многоугольником")?;
        if r[2] - r[0] < 1.0 || r[3] - r[1] < 1.0 {
            return Err("крыша меньше клетки".into());
        }
        let paint = self.asset_key(a["paint"].as_str().unwrap_or("builtin:roof_metal"))?;
        let shape = roof_shape(a["shape"].as_str().unwrap_or("gable"))?;
        let rail = match a["rail"].as_str() {
            None | Some("") => None,
            Some(k) => Some(self.asset_key(k)?),
        };
        self.checkpoint();
        let mut roof = map::Roof::new([r[0], r[1]], [r[2], r[3]], shape, paint);
        roof.rail = rail;
        if let Some(t) = a["turn"].as_u64() {
            roof.turn = (t % 4) as u8;
        }
        if let Some(o) = f(a, "overhang") {
            roof.overhang = o.clamp(0.0, 2.0);
        }
        self.map.roofs.push(roof);
        Ok(json!({"index": self.map.roofs.len() - 1}))
    }

    /// Крыша по контуру: башня, ротонда, эркер. Контур — по стенам, вынос — наружу
    /// по нормалям рёбер. Шатёр — грани к вершине, вальма — скаты ко всем сторонам.
    fn tool_add_outline_roof(&mut self, a: &Value) -> Res {
        no_outline_rail(a)?;
        let pts = points_of(a);
        if pts.len() < 3 {
            return Err("points: хотя бы три точки [x, y] по стенам".into());
        }
        let paint = self.asset_key(a["paint"].as_str().unwrap_or("builtin:roof_metal"))?;
        let form = roof_form(a["shape"].as_str().unwrap_or("tent"))?;
        // Точки — контур стен; свес хранится отдельно и ложится при отрисовке.
        let overhang = f(a, "overhang").unwrap_or(0.25).clamp(0.0, 2.0);
        let mut piece = map::RoofPiece { rings: vec![pts], form, paint, height: 0.0, eaves: 0.0, down: None, across: false, overhang: Some(overhang) };
        piece.fit_form();
        for _ in 0..a["turn"].as_u64().unwrap_or(0) % 4 {
            piece.turn();
        }
        self.checkpoint();
        self.map.outline_roofs.push(map::OutlineRoof { pieces: vec![piece] });
        let k = self.map.outline_roofs.len() - 1;
        self.sel = Some(Sel::Outline(k, 0));
        Ok(json!({"index": self.map.roofs.len() + k, "shape": form_name(form), "points": self.map.outline_roofs[k].pieces[0].rings[0], "overhang": overhang}))
    }

    /// Крыша по контуру по номеру из describe (после прямоугольных).
    fn tool_edit_outline_roof(&mut self, a: &Value, k: usize) -> Res {
        no_outline_rail(a)?;
        let paint = match a["paint"].as_str() {
            Some(p) => Some(self.asset_key(p)?),
            None => None,
        };
        let form = match a["shape"].as_str() {
            Some(s) => Some(roof_form(s)?),
            None => None,
        };
        let pts = points_of(a);
        if !pts.is_empty() && pts.len() < 3 {
            return Err("points: хотя бы три точки".into());
        }
        self.checkpoint();
        let p = &mut self.map.outline_roofs[k].pieces[0];
        if let Some(v) = paint {
            p.paint = v;
        }
        if let Some(v) = form {
            p.form = v;
            p.fit_form();
        }
        if pts.len() >= 3 {
            // Новые точки — стены: у крыши со старой карты (свес в точках) свес
            // с этого места хранится отдельно.
            p.rings = vec![pts];
            p.overhang = Some(p.overhang.unwrap_or(0.25));
            p.down = None;
            p.fit_form();
        }
        if let Some(o) = f(a, "overhang") {
            if p.overhang.is_none() {
                return Err("у этой крыши свес уже в точках (карта до 0.2.30): передайте вместе с overhang новые points — контур стен".into());
            }
            p.overhang = Some(o.clamp(0.0, 2.0));
        }
        for _ in 0..a["turn"].as_u64().unwrap_or(0) % 4 {
            p.turn();
        }
        self.sel = Some(Sel::Outline(k, 0));
        Ok(json!({"index": self.map.roofs.len() + k, "shape": form_name(p.form), "paint": p.paint, "points": p.rings[0], "overhang": p.overhang}))
    }

    fn tool_edit_roof(&mut self, a: &Value) -> Res {
        let i = a["index"].as_u64().ok_or("нужен index")? as usize;
        let n = self.map.roofs.len();
        if i >= n && i < n + self.map.outline_roofs.len() {
            return self.tool_edit_outline_roof(a, i - n);
        }
        if i >= n {
            return Err(format!("крыши {i} нет: их {}", n + self.map.outline_roofs.len()));
        }
        let paint = match a["paint"].as_str() {
            Some(k) => Some(self.asset_key(k)?),
            None => None,
        };
        let shape = match a["shape"].as_str() {
            None => None,
            Some(s) => Some(roof_shape(s)?),
        };
        let rail = match a["rail"].as_str() {
            None => None,
            Some("") => Some(None),
            Some(k) => Some(Some(self.asset_key(k)?)),
        };
        self.checkpoint();
        let r = &mut self.map.roofs[i];
        if let Some(v) = rail {
            r.rail = v;
        }
        if let Some(p) = paint {
            r.paint = p;
        }
        if let Some(s) = shape {
            r.shape = s;
        }
        if let Some(t) = a["turn"].as_u64() {
            r.turn = (t % 4) as u8;
        }
        if let Some(o) = f(a, "overhang") {
            r.overhang = o.clamp(0.0, 2.0);
        }
        if let Some(q) = area_of(a).filter(|q| q[2] - q[0] >= 1.0 && q[3] - q[1] >= 1.0) {
            (r.a, r.b) = ([q[0], q[1]], [q[2], q[3]]);
        }
        Ok(json!({"index": i, "area": [r.a[0], r.a[1], r.b[0], r.b[1]], "overhang": r.overhang, "shape": format!("{:?}", r.shape).to_lowercase(), "paint": r.paint, "turn": r.turn, "rail": r.rail}))
    }

    fn tool_add_path(&mut self, a: &Value) -> Res {
        let points = points_of(a);
        if points.len() < 2 {
            return Err("нужно хотя бы две точки".into());
        }
        let m = self.material_of(&a["material"])?;
        let mut road = Road::template(m);
        road.points = points;
        if let Some(w) = f(a, "width") {
            road.width = w.clamp(0.2, 40.0);
        }
        if let Some(s) = f(a, "soft") {
            road.soft = s.clamp(0.0, 1.0);
        }
        if let Some(r) = f(a, "rough") {
            road.rough = r.clamp(0.0, 1.0);
        }
        if let Some(b) = a["along"].as_bool() {
            road.along = b;
        }
        self.checkpoint();
        self.map.paths.push(road);
        Ok(json!({"index": self.map.paths.len() - 1, "material": m}))
    }

    /// Вид стен: новых (комнаты, которые закрасят дальше, и свободные стены) или,
    /// с `area`, уже стоящих в области. Стоящие при смене вида новых не меняются.
    fn tool_wall_style(&mut self, a: &Value) -> Res {
        let mut st = self.map.wall_style.clone();
        if let Some(k) = a["asset"].as_str() {
            st.paint = Paint::Texture(self.asset_key(k)?);
            if f(a, "width").is_none() && st.width < 0.3 {
                st.width = 0.35;
            }
        }
        if let Some(c) = a["color"].as_array() {
            let c: Vec<u8> = c.iter().filter_map(|v| v.as_u64().map(|v| v.min(255) as u8)).collect();
            if c.len() != 3 {
                return Err("color: [r, g, b]".into());
            }
            st.paint = Paint::Color([c[0], c[1], c[2]]);
        }
        if let Some(w) = f(a, "width") {
            st.width = w.clamp(0.05, 2.0);
        }
        self.checkpoint();
        self.sel = None;
        let edges = self.room_edges().to_vec();
        let mid = |s: &Segment| [(s.0[0] + s.1[0]) / 2.0, (s.0[1] + s.1[1]) / 2.0];
        let r = if let Some(area) = area_of(a) {
            let pick: Vec<Segment> = edges.iter().filter(|s| inside(Some(area), mid(s))).copied().collect();
            self.map.set_edge_look(&pick, &st);
            let mut n = 0;
            for w in self.map.walls.iter_mut().filter(|w| w.points.iter().all(|&p| inside(Some(area), p))) {
                w.style = Some(st.clone());
                n += 1;
            }
            json!({"room_edges": pick.len(), "walls": n})
        } else {
            // Стоящие остаются какими были: стенам комнат без своего вида он
            // записывается, свободным — тоже.
            let old = self.map.wall_style.clone();
            let bare: Vec<Segment> = edges.iter().filter(|s| !self.map.edge_looks.contains_key(&map::edge_key(s))).copied().collect();
            self.map.set_edge_look(&bare, &old);
            for w in self.map.walls.iter_mut().filter(|w| w.style.is_none()) {
                w.style = Some(old.clone());
            }
            self.map.wall_style = st.clone();
            json!({"for": "new walls"})
        };
        self.edges_dirty = true;
        let paint = match &st.paint {
            Paint::Texture(k) => json!(k),
            Paint::Color(c) => json!(c),
        };
        Ok(json!({"style": {"paint": paint, "width": st.width}, "changed": r}))
    }

    /// Материал с узором, повёрнутым на `angle` градусов по часовой: свой номер в
    /// палитре на каждый угол. Без `angle` номер из палитры остаётся со своим
    /// поворотом, а новый ключ ложится ровно.
    fn material_turned(&mut self, v: &Value, angle: Option<f32>) -> Result<usize, String> {
        let m = self.material_of(v)?;
        let Some(angle) = angle else { return Ok(m) };
        let angle = angle.rem_euclid(360.0);
        if (self.map.materials[m].rot - angle).abs() < 1e-3 {
            return Ok(m);
        }
        let mut mat = self.map.materials[m].clone();
        mat.rot = angle;
        self.map.material_index(mat).ok_or("в карте уже 255 материалов".into())
    }

    /// Материал из ответа ИИ: номер в палитре карты (числом или строкой «40») или
    /// ключ пола из библиотеки.
    fn material_of(&mut self, v: &Value) -> Result<usize, String> {
        // Строка из одних цифр — номер, а не имя: иначе «40» искалось бы в именах
        // ассетов и брало первый попавшийся с «40» в имени.
        let index = match v {
            Value::Number(n) => Some(n.as_u64().unwrap_or(u64::MAX)),
            Value::String(s) if !s.trim().is_empty() && s.trim().bytes().all(|b| b.is_ascii_digit()) => Some(s.trim().parse().unwrap_or(u64::MAX)),
            _ => None,
        };
        match index {
            Some(i) => {
                let i = i as usize;
                if i >= self.map.materials.len() {
                    return Err(format!("материала {i} нет"));
                }
                Ok(i)
            }
            None => {
                let key = self.asset_key(v.as_str().unwrap_or_default())?;
                let mat = Material { name: library::label(&key), paint: Paint::Texture(key), vary: false, live: map::Live::Auto, rot: 0.0, seep: Default::default() };
                self.map.material_index(mat).ok_or("в карте уже 255 материалов".into())
            }
        }
    }

    pub(crate) fn tool_generate(&mut self, a: &Value) -> Res {
        let kind: generate::Kind = serde_json::from_value(a["kind"].clone()).map_err(|_| format!("kind: {}", generate::Kind::ALL.iter().map(|k| serde_json::to_string(k).unwrap_or_default()).collect::<Vec<_>>().join(", ")))?;
        let mut o = generate::Options { kind, seed: a["seed"].as_str().map_or_else(generate::new_seed, str::to_owned), library: self.settings.gen_library, ..Default::default() };
        if let Some(d) = f(a, "density") {
            o.density = d.clamp(0.0, 1.0);
        }
        if let Some(r) = a["rooms"].as_u64() {
            o.rooms = r.clamp(1, 60) as u32;
        }
        if !a["place"].is_null() {
            o.ruin_place = serde_json::from_value(a["place"].clone()).map_err(|_| "place: meadow, snow или desert")?;
        }
        if !a["building"].is_null() {
            o.ruin = serde_json::from_value(a["building"].clone()).map_err(|_| "building: auto, monastery, outpost или temple")?;
        }
        if !a["host"].is_null() {
            o.host = serde_json::from_value(a["host"].clone()).map_err(|_| "host: auto, travelers, hunters, merchants, bandits, soldiers или goblins")?;
        }
        if !a["season"].is_null() {
            o.season = serde_json::from_value(a["season"].clone()).map_err(|_| "season: summer, spring, autumn, winter или magic")?;
        }
        if !a["hills"].is_null() {
            o.hills = serde_json::from_value(a["hills"].clone()).map_err(|_| "hills: auto, none, gentle или cliffs")?;
        }
        // Новая карта — последней: ошибка в просьбе не должна стереть открытую.
        let side = |v: u64| v.min(u32::MAX as u64) as u32;
        let asked = a["width"].as_u64().zip(a["height"].as_u64()).map(|(w, h)| [side(w), side(h)]);
        let size = asked.unwrap_or([self.map.width, self.map.height]);
        let plan = Plan::random(&o, size);
        plan.validate(size)?;
        procgen::has_room(&plan, size)?;
        self.has_assets_for(kind)?;
        if asked.is_some() {
            self.new_map(size[0], size[1]);
        }
        let n = self.generate(&o);
        Ok(json!({"built": n, "seed": o.seed, "width": self.map.width, "height": self.map.height, "note": self.notice.clone()}))
    }

    fn tool_plan(&mut self, a: &Value) -> Res {
        let plan = Plan::from_json(&a["plan"].to_string())?;
        let r = self.build_plan(&plan, true).ok_or(String::new())?;
        Ok(json!({"built": r.count, "warnings": r.warnings, "width": self.map.width, "height": self.map.height}))
    }

    fn tool_place(&mut self, a: &Value) -> Out {
        let (Some(lat), Some(lon)) = (a["lat"].as_f64(), a["lon"].as_f64()) else { return Out::Done(Err("нужны lat и lon".into())) };
        if self.place.busy() {
            return Out::Done(Err("место уже собирается".into()));
        }
        let side = |k: &str, d: u64| a[k].as_u64().unwrap_or(d).clamp(8, map::MAX_SIDE as u64) as u32;
        let cells = [side("width", 40), side("height", 30)];
        self.place.trees = f(a, "trees").unwrap_or(0.0).clamp(0.0, 1.0);
        self.place.error = None;
        self.place.start = Some((lat, lon, cells));
        Out::Wait(Waiting::Place { reply: dummy() })
    }
}

/// Как далеко от точки ищется стена для `against_wall`, в клетках.
const WALL_REACH: f32 = 2.0;

fn r3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// Угол стороны `front` картинки при повороте 0, по часовой от «вправо»: экран, y вниз.
fn front_base(front: &str) -> Result<f32, String> {
    Ok(match front {
        "right" => 0.0,
        "bottom" => 90.0,
        "left" => 180.0,
        "top" => 270.0,
        _ => return Err("front: top, right, bottom или left — сторона картинки в preview_assets".into()),
    })
}

/// Поворот, при котором сторона с углом `base` смотрит из `from` на `to`; точки
/// совпали — `None`.
fn look_rotation(from: [f32; 2], to: [f32; 2], base: f32) -> Option<f32> {
    let (dx, dy) = ((to[0] - from[0]) as f64, (to[1] - from[1]) as f64);
    if dx.hypot(dy) < 1e-6 {
        return None;
    }
    let target = dy.atan2(dx).to_degrees();
    Some((((target - base as f64) % 360.0 + 360.0) % 360.0) as f32)
}

/// Проекция точки на стену и нормаль к ней — в сторону точки. Точка в толще стены
/// (`half` — половина толщины): к `look`, а нет его — внутрь комнаты (`inside`),
/// иначе туда, куда точка чуть сдвинута.
fn wall_side(seg: Segment, p: [f32; 2], half: f32, look: Option<[f32; 2]>, inside: impl Fn([f32; 2]) -> bool) -> ([f32; 2], [f32; 2]) {
    let (a, b) = seg;
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let len = (ex * ex + ey * ey).sqrt().max(1e-6);
    let t = (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / (len * len)).clamp(0.0, 1.0);
    let q = [a[0] + ex * t, a[1] + ey * t];
    let mut n = [-ey / len, ex / len];
    let side = |v: [f32; 2]| (v[0] - q[0]) * n[0] + (v[1] - q[1]) * n[1];
    let s = side(p);
    let (ahead, behind) = (inside([q[0] + n[0] * (half + 0.3), q[1] + n[1] * (half + 0.3)]), inside([q[0] - n[0] * (half + 0.3), q[1] - n[1] * (half + 0.3)]));
    let flip = if s.abs() > half + 0.05 {
        s < 0.0
    } else if let Some(l) = look.filter(|l| side(*l).abs() > 1e-3) {
        side(l) < 0.0
    } else if ahead != behind {
        behind
    } else {
        s < 0.0
    };
    if flip {
        n = [-n[0], -n[1]];
    }
    (q, n)
}

/// Сколько видимой картинки за её серединой со стороны спины (против `front`), в
/// клетках при масштабе 1; `vb` — видимая рамка в долях от середины (−0,5…0,5).
fn back_extent(front: &str, vb: [f32; 4], size: [f32; 2]) -> f32 {
    match front {
        "top" => vb[3] * size[1],
        "right" => -vb[0] * size[0],
        "left" => vb[2] * size[0],
        _ => -vb[1] * size[1],
    }
    .max(0.0)
}

/// Точки `[[x, y], …]` из поля `points`.
/// Контур помоста из ответа ИИ: `points`, либо `circle` (с `area` — часть круга внутри
/// рамки), либо `outside_circle` с `area` (рамка без круга), либо одна рамка `area`.
fn platform_outline(a: &Value) -> Result<Vec<[f32; 2]>, String> {
    use crate::platform as pf;
    let round = |k: &str| -> Result<Option<([f32; 2], f32)>, String> {
        match a.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                let n: Vec<f32> = v.as_array().map(|l| l.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect()).unwrap_or_default();
                if n.len() == 3 && n[2] > 0.1 { Ok(Some(([n[0], n[1]], n[2]))) } else { Err(format!("{k}: [cx, cy, радиус]")) }
            }
        }
    };
    let (area, points) = (area_of(a), points_of(a));
    let out = if points.len() >= 3 {
        pf::tidy(&points)
    } else if let Some((c, r)) = round("circle")? {
        match area {
            Some(rect) => pf::within(&pf::circle(c, r), rect),
            None => pf::circle(c, r),
        }
    } else if let Some((c, r)) = round("outside_circle")? {
        let rect = area.ok_or("outside_circle: нужна и рамка area")?;
        pf::bitten(rect, c, r).ok_or("outside_circle: круг должен резать рамку area ровно в двух местах")?
    } else if let Some([x0, y0, x1, y1]) = area {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    } else {
        return Err("нужен контур помоста: points (от трёх точек), area [x0, y0, x1, y1] или circle [cx, cy, r]".into());
    };
    if out.len() < 3 || pf::area(&out).abs() < 0.05 {
        return Err("контур помоста пуст".into());
    }
    Ok(out)
}

/// Лестницы помоста: нет поля — не трогать, пустой список — убрать.
fn stairs_of(a: &Value) -> Result<Option<Vec<crate::platform::Stair>>, String> {
    let Some(v) = a.get("stairs") else { return Ok(None) };
    let list = v.as_array().ok_or("stairs: список {at: [x, y], width, steps}")?;
    list.iter()
        .map(|s| {
            let at = point_at(s, "at").ok_or("лестница: нужна точка at: [x, y] у края помоста")?;
            Ok(crate::platform::Stair { at, width: f(s, "width").unwrap_or(2.0).clamp(0.4, 12.0), steps: s["steps"].as_u64().unwrap_or(3).clamp(1, 16) as u8, ramp: s["ramp"].as_bool().unwrap_or(false) })
        })
        .collect::<Result<Vec<_>, String>>()
        .map(Some)
}

/// Роспись помоста из ответа ИИ: перила, огоньки, решётки. Нет поля — не трогать.
fn decor_of(a: &Value, pl: &mut crate::platform::Platform) -> Result<(), String> {
    if let Some(v) = a.get("open") {
        let edges = crate::platform::tidy(&pl.points).len();
        let mut open = Vec::new();
        for k in v.as_array().ok_or("open: список номеров рёбер")? {
            let k = k.as_u64().ok_or("open: номера рёбер — целые")? as usize;
            if k >= edges {
                return Err(format!("open: ребра {k} нет, их {edges}"));
            }
            open.push(k);
        }
        open.sort_unstable();
        open.dedup();
        pl.open = open;
    }
    if let Some(v) = a.get("rail") {
        pl.rail = v.as_bool().ok_or("rail: true или false")?;
    }
    match a.get("lights") {
        None => {}
        Some(Value::Bool(true)) => pl.lights = Some(crate::platform::cyan()),
        Some(Value::Bool(false) | Value::Null) => pl.lights = None,
        Some(_) => pl.lights = Some(color_of(a, "lights")?.flatten().ok_or("lights: true, false или [r, g, b]")?),
    }
    if let Some(v) = a.get("grates") {
        let list = v.as_array().ok_or("grates: список {at: [x, y], length}")?;
        pl.grates = list
            .iter()
            .map(|g| {
                let at = point_at(g, "at").ok_or("решётка: нужна точка at: [x, y] у края помоста")?;
                Ok(crate::platform::Grate { at, length: f(g, "length").unwrap_or(3.0).clamp(0.3, 40.0) })
            })
            .collect::<Result<Vec<_>, String>>()?;
    }
    Ok(())
}

/// Помост в ответе: рамка, высота стенки, цвета, лестницы, роспись.
fn platform_row(i: usize, p: &crate::platform::Platform) -> Value {
    let r2 = |v: f32| (v as f64 * 100.0).round() / 100.0;
    let (lo, hi) = p.bounds();
    let stairs: Vec<Value> = p.stairs.iter().map(|s| json!({"at": [r2(s.at[0]), r2(s.at[1])], "width": s.width, "steps": s.steps})).collect();
    let grates: Vec<Value> = p.grates.iter().map(|g| json!({"at": [r2(g.at[0]), r2(g.at[1])], "length": r2(g.length)})).collect();
    json!({"index": i, "corners": p.points.len(), "bounds": [r2(lo[0]), r2(lo[1]), r2(hi[0]), r2(hi[1])], "height": r2(p.height), "color": p.color, "strength": r2(p.strength), "side": p.side, "stairs": stairs, "rail": p.rail, "lights": p.lights, "grates": grates, "open": p.open})
}

/// Осмотр предмета из `inspect`: объект — его поля поверх `now`, true — как есть (или
/// новый), false и null — убрать. Нет поля — не менять (`None`).
fn inspect_of(v: Option<&Value>, now: Option<&map::Inspect>) -> Result<Option<Option<map::Inspect>>, String> {
    match v {
        None => Ok(None),
        Some(Value::Null | Value::Bool(false)) => Ok(Some(None)),
        Some(Value::Bool(true)) => Ok(Some(Some(now.cloned().unwrap_or_default()))),
        Some(obj @ Value::Object(_)) => {
            let mut i = now.cloned().unwrap_or_default();
            inspect_fields(obj, &mut i)?;
            Ok(Some(Some(i)))
        }
        Some(_) => Err("inspect: объект с полями, true или false".into()),
    }
}

/// Поля осмотра из аргументов поверх `i`: только те, что даны.
fn inspect_fields(a: &Value, i: &mut map::Inspect) -> Result<(), String> {
    let s = |k: &str| a.get(k).and_then(Value::as_str);
    if let Some(v) = s("key") {
        if !map::Inspect::key_ok(v) {
            return Err(format!("key «{v}»: 8–64 знака из A–Z a–z 0–9 _ -"));
        }
        i.key = v.to_owned();
    }
    if let Some(v) = s("title") {
        i.title = v.trim().to_owned();
    }
    if let Some(v) = s("text") {
        i.text = v.to_owned();
    }
    if let Some(v) = s("fail").or_else(|| s("text_fail")) {
        i.fail = v.to_owned();
    }
    if let Some(v) = s("gm_note") {
        i.gm_note = v.to_owned();
    }
    if let Some(v) = s("check") {
        i.check = map::InspectCheck::ALL.into_iter().find(|c| c.word() == v).ok_or(format!("check «{v}»: none, roll или passive"))?;
    }
    if let Some(v) = s("skill") {
        i.skill = if v.trim().is_empty() { "prc".into() } else { v.trim().to_owned() };
    }
    if let Some(v) = a.get("dc").and_then(Value::as_f64) {
        i.dc = v.round().clamp(0.0, 40.0) as u8;
    }
    if let Some(v) = s("show").or_else(|| s("visibility")) {
        i.show = map::InspectShow::ALL.into_iter().find(|c| c.word() == v).ok_or(format!("show «{v}»: self, all или chat"))?;
    }
    if let Some(v) = f(a, "range") {
        i.range = v.max(0.0);
    }
    if let Some(v) = s("repeat") {
        i.repeat = map::InspectRepeat::ALL.into_iter().find(|c| c.word() == v).ok_or(format!("repeat «{v}»: remember, always или once"))?;
    }
    if let Some(v) = s("sound") {
        i.sound = v.trim().to_owned();
    }
    if let Some(v) = f(a, "duration") {
        i.duration = v.max(0.0);
    }
    Ok(())
}

/// Контур нарисованной зоны: `area` или `points`; нет ни того, ни другого — `None`.
fn zone_points(a: &Value) -> Result<Option<Vec<[f32; 2]>>, String> {
    if let Some(r) = area_of(a) {
        let (x0, y0, x1, y1) = (r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3]));
        if x1 - x0 < 0.1 || y1 - y0 < 0.1 {
            return Err("area: слишком мала".into());
        }
        return Ok(Some(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]));
    }
    if a.get("points").is_some() {
        let p = points_of(a);
        if p.len() < 3 {
            return Err("points: нужно не меньше трёх точек [x, y]".into());
        }
        return Ok(Some(p));
    }
    Ok(None)
}

fn inspect_zone_row(i: usize, z: &map::InspectZone) -> Value {
    let r2 = |v: f32| (v * 100.0).round() / 100.0;
    let mut row = json!(z.inspect);
    row["index"] = json!(i);
    row["points"] = json!(z.points.iter().map(|p| [r2(p[0]), r2(p[1])]).collect::<Vec<_>>());
    row
}

fn points_of(a: &Value) -> Vec<[f32; 2]> {
    a["points"].as_array().map(|l| l.iter().filter_map(|p| Some([p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32])).collect()).unwrap_or_default()
}

/// Точка `[x, y]` из поля.
fn point_at(a: &Value, k: &str) -> Option<[f32; 2]> {
    let v = a.get(k)?.as_array()?;
    Some([v.first()?.as_f64()? as f32, v.get(1)?.as_f64()? as f32])
}

fn portal_kind(s: &str) -> Result<PortalKind, String> {
    Ok(match s {
        "door" => PortalKind::Door,
        "double" => PortalKind::DoubleDoor,
        "window" => PortalKind::Window,
        "opening" => PortalKind::Opening,
        "secret" => PortalKind::Secret,
        _ => return Err("kind: door, double, window, opening или secret".into()),
    })
}

fn portal_kind_name(k: PortalKind) -> &'static str {
    match k {
        PortalKind::Door => "door",
        PortalKind::DoubleDoor => "double",
        PortalKind::Window => "window",
        PortalKind::Opening => "opening",
        PortalKind::Secret => "secret",
    }
}

fn door_json(i: usize, d: &Portal) -> Value {
    let w = ((d.b[0] - d.a[0]).powi(2) + (d.b[1] - d.a[1]).powi(2)).sqrt();
    json!({"index": i, "a": d.a, "b": d.b, "width": (w * 100.0).round() / 100.0, "kind": portal_kind_name(d.kind), "asset": d.asset, "frame": d.frame})
}

/// Тень из ответа ИИ: нет поля — не трогать; `"auto"` — по имени (плоское без тени).
fn shadow_of(a: &Value) -> Result<Option<Option<bool>>, String> {
    match a.get("shadow") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(Some(*b))),
        Some(v) if v.as_str() == Some("auto") => Ok(Some(None)),
        _ => Err("shadow: true, false или \"auto\"".into()),
    }
}

/// Крона из ответа ИИ: нет поля — не трогать; `"auto"` — по имени (деревья FA, встроенное).
fn canopy_of(a: &Value) -> Result<Option<Option<bool>>, String> {
    match a.get("canopy") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(Some(*b))),
        Some(v) if v.as_str() == Some("auto") => Ok(Some(None)),
        _ => Err("canopy: true, false или \"auto\"".into()),
    }
}

/// Цвет из ответа ИИ (`tint` — умножением, `recolor` — перекраска с узором): нет
/// поля — не трогать; `[r, g, b]` — этот; `null` или `[]` — убрать.
fn color_of(a: &Value, k: &str) -> Result<Option<Option<[u8; 3]>>, String> {
    match a.get(k) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::Array(l)) if l.is_empty() => Ok(Some(None)),
        Some(Value::Array(l)) if l.len() == 3 => {
            let c: Vec<u8> = l.iter().filter_map(|v| v.as_u64().map(|v| v.min(255) as u8)).collect();
            if c.len() == 3 { Ok(Some(Some([c[0], c[1], c[2]]))) } else { Err(format!("{k}: [r, g, b], числа 0..255")) }
        }
        _ => Err(format!("{k}: [r, g, b], числа 0..255; null — убрать")),
    }
}

/// Слово-параметр снимка (`roofs`, `lighting`): нет поля или null — `default`, не строка — отказ.
fn picture_word<'a>(a: &'a Value, k: &str, default: &'a str) -> Result<&'a str, String> {
    match a.get(k).filter(|v| !v.is_null()) {
        None => Ok(default),
        Some(v) => v.as_str().ok_or_else(|| format!("{k}: строка, а не {v}")),
    }
}

/// Мягкое пятно комнатной кистью (гравий, песок, мох по полу пещеры): где комната уже
/// есть (`full`), пятно тает к краю (`soft`); где кисть добавляет комнату — край твёрдый
/// (`hard`), по нему встанут стены, как без `feather`.
fn room_patch(hard: &[(usize, f32)], soft: &[(usize, f32)], full: impl Fn(usize) -> bool) -> Vec<(usize, f32)> {
    let soft: std::collections::HashMap<usize, f32> = soft.iter().copied().collect();
    hard.iter()
        .map(|&(i, v)| (i, if full(i) { soft.get(&i).copied().unwrap_or(0.0) } else { v }))
        .filter(|w| w.1 > 0.0)
        .collect()
}

/// Чем оживает закрашенное (`live` у paint): нет поля — как решит имя картинки.
fn live_of(a: &Value) -> Result<Option<map::Live>, String> {
    let Some(s) = a["live"].as_str() else { return Ok(None) };
    Ok(Some(match s {
        "auto" => map::Live::Auto,
        "off" => map::Live::Off,
        "water" => map::Live::Water,
        "lava" => map::Live::Lava,
        "swamp" => map::Live::Swamp,
        "neon" => map::Live::Neon,
        _ => return Err("live: auto, off, water, lava, swamp или neon".into()),
    }))
}

/// Свет из ответа ИИ: нет поля — не трогать; `auto` — по имени; иначе свой.
/// Свой свет из ответа ИИ (`light_radius`, `light_color`, `light_animation`, `light_speed`,
/// `light_intensity`) поверх того, что у предмета уже есть: нет поля — не трогать, `null` — как у вида.
fn glow_tune_of(a: &Value, now: Option<&map::GlowTune>) -> Result<Option<Option<map::GlowTune>>, String> {
    if ["light_radius", "light_color", "light_animation", "light_speed", "light_intensity"].iter().all(|k| a.get(*k).is_none()) {
        return Ok(None);
    }
    let mut t = now.cloned().unwrap_or_default();
    match a.get("light_radius") {
        None => {}
        Some(Value::Null) => t.radius = None,
        Some(v) => t.radius = Some(v.as_f64().filter(|r| (0.2..=30.0).contains(r)).ok_or("light_radius: клетки, 0.2..30; null — как у вида света")? as f32),
    }
    if let Some(c) = color_of(a, "light_color")? {
        t.color = c;
    }
    match a.get("light_animation") {
        None => {}
        Some(Value::Null) => t.animation = None,
        Some(Value::String(s)) if s == "auto" => t.animation = None,
        Some(Value::String(s)) if s == "none" => t.animation = Some(String::new()),
        Some(Value::String(s)) if map::LIGHT_ANIMATIONS.contains(&s.as_str()) => t.animation = Some(s.clone()),
        _ => return Err(format!("light_animation: none (ровно), auto или {}", map::LIGHT_ANIMATIONS.join(", "))),
    }
    let whole = |k: &str, lo: u64, hi: u64| -> Result<Option<Option<u8>>, String> {
        match a.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(v) => v.as_u64().filter(|n| (lo..=hi).contains(n)).map(|n| Some(Some(n as u8))).ok_or(format!("{k}: целое {lo}..{hi}; null — как у вида света")),
        }
    };
    if let Some(v) = whole("light_speed", 0, 10)? {
        t.speed = v;
    }
    if let Some(v) = whole("light_intensity", 1, 10)? {
        t.intensity = v;
    }
    Ok(Some((!t.is_empty()).then_some(t)))
}

/// Доля предмета под водой (`sunk`): нет поля — не трогать; `null` и 0 — весь над водой.
fn sunk_of(a: &Value) -> Result<Option<Option<f32>>, String> {
    match a.get("sunk") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => match v.as_f64() {
            Some(s) if (0.0..=1.0).contains(&s) => Ok(Some((s > 0.0).then_some(s as f32))),
            _ => Err("sunk: доля предмета под водой, 0..1 от низа картинки; null — весь над водой".into()),
        },
    }
}

fn glow_of(a: &Value) -> Result<Option<Option<Glow>>, String> {
    let Some(s) = a["light"].as_str() else { return Ok(None) };
    let g = match s {
        "auto" => None,
        "off" => Some(Glow::Off),
        "campfire" => Some(Glow::Campfire),
        "fireplace" => Some(Glow::Fireplace),
        "brazier" => Some(Glow::Brazier),
        "candle" => Some(Glow::Candle),
        "lamp" => Some(Glow::Lamp),
        "arcane" => Some(Glow::Arcane),
        "neon" => Some(Glow::Neon),
        "alarm" => Some(Glow::Alarm),
        _ => return Err("light: auto, off, campfire, fireplace, brazier, candle, lamp, arcane, alarm или neon".into()),
    };
    Ok(Some(g))
}

/// Вид крыши по контуру из ответа ИИ.
fn roof_form(s: &str) -> Result<map::RoofForm, String> {
    Ok(match s {
        "gable" => map::RoofForm::Gabled,
        "hip" => map::RoofForm::Pitched,
        "shed" => map::RoofForm::Shed,
        "flat" => map::RoofForm::Flat,
        "tent" => map::RoofForm::Spire,
        "dome" => map::RoofForm::Dome,
        "vault" => map::RoofForm::Round,
        _ => return Err("shape: tent, hip, gable, shed, flat, dome или vault".into()),
    })
}

fn form_name(f: map::RoofForm) -> &'static str {
    match f {
        map::RoofForm::Gabled => "gable",
        map::RoofForm::Pitched => "hip",
        map::RoofForm::Shed => "shed",
        map::RoofForm::Flat => "flat",
        map::RoofForm::Spire => "tent",
        map::RoofForm::Dome => "dome",
        map::RoofForm::Round => "vault",
        map::RoofForm::Rows => "rows",
    }
}

/// Контур, раздвинутый наружу на `d` клеток по нормалям рёбер (вершины — по
/// биссектрисе, у острых углов вынос не больше тройного).
fn roof_shape(s: &str) -> Result<map::RoofShape, String> {
    Ok(match s {
        "gable" => map::RoofShape::Gable,
        "hip" => map::RoofShape::Hip,
        "shed" => map::RoofShape::Shed,
        "flat" => map::RoofShape::Flat,
        "tent" => map::RoofShape::Tent,
        _ => return Err("shape: gable, hip, shed, flat или tent".into()),
    })
}

/// Слой из ответа ИИ: нет поля — не трогать; `auto` — по имени; иначе свой.
fn layer_of(a: &Value) -> Result<Option<Option<i16>>, String> {
    let v = &a["layer"];
    if v.is_null() {
        return Ok(None);
    }
    if let Some(n) = v.as_i64() {
        return Ok(Some(Some(n.clamp(0, 1000) as i16)));
    }
    let l = match v.as_str().unwrap_or_default() {
        "auto" => None,
        "floor" => Some(100),
        "low" => Some(200),
        "normal" => Some(map::LAYER_DEFAULT),
        "high" => Some(400),
        "above_walls" => Some(map::ABOVE_WALLS),
        "on_roof" => Some(map::ON_ROOF),
        "above_roofs" => Some(map::ABOVE_ROOFS),
        _ => return Err("layer: auto, floor, low, normal, high, above_walls, on_roof или above_roofs".into()),
    };
    Ok(Some(l))
}

/// Как светит объект — словом для ИИ; не светит — `null`.
/// Перила рисуются только по краю прямоугольной крыши: у крыши по контуру `rail`
/// не молчаливо теряется, а отклоняется с подсказкой.
fn no_outline_rail(a: &Value) -> Result<(), String> {
    match a["rail"].as_str() {
        Some(k) if !k.is_empty() => Err("rail — только у прямоугольной крыши (area): перила по контуру не рисуются. Край крыши по контуру огородите низкой стеной на этаже выше или возьмите area".into()),
        _ => Ok(()),
    }
}

/// Предмет в `describe`. `canopy` — уходит ли тайлом над фишками (кроны, паруса): проверке
/// карты такое не наложение на палубу под ним.
fn object_row(i: usize, p: &map::Prop) -> Value {
    let r2 = |v: f32| (v * 100.0).round() / 100.0;
    let mut row = object_row_base(i, p, r2);
    // Свой свет — только у кого он есть: у большинства предметов строка остаётся короткой.
    if let Some(own) = &p.glow {
        row["light_own"] = json!(own);
    }
    if p.sunk() > 0.0 {
        row["sunk"] = json!((p.sunk() as f64 * 100.0).round() / 100.0);
    }
    if let Some(ins) = &p.inspect {
        row["inspect"] = json!(ins);
    }
    row
}

fn object_row_base(i: usize, p: &map::Prop, r2: impl Fn(f32) -> f32) -> Value {
    json!({"index": i, "asset": p.asset, "name": library::label(&p.asset), "x": r2(p.pos[0]), "y": r2(p.pos[1]), "w": r2(p.size[0] * p.scale), "h": r2(p.size[1] * p.scale), "rotation": p.rot, "layer": p.layer(), "light": glow_name(p.light()), "shadow": p.casts_shadow(), "canopy": p.is_canopy(), "tint": p.tint, "recolor": library::untint(&p.asset).0, "flip": p.flip, "ground": p.in_ground()})
}

/// Видимая часть предмета в клетках от его центра, до поворота: лево, верх, право, низ
/// (`visible` — доли холста от середины, `library::visible_box`).
fn visible_cells(visible: [f32; 4], p: &map::Prop) -> [f32; 4] {
    let r2 = |v: f32| (v * 100.0).round() / 100.0;
    let (w, h) = (p.size[0] * p.scale, p.size[1] * p.scale);
    [r2(visible[0] * w), r2(visible[1] * h), r2(visible[2] * w), r2(visible[3] * h)]
}

/// Стена в `describe`; `low` — фальшборт, парапет: держит шаг, взгляд идёт поверх.
fn wall_row(i: usize, w: &map::Wall) -> Value {
    json!({"index": i, "points": w.points, "closed": w.closed, "low": w.low})
}

fn glow_name(g: Option<Glow>) -> Option<String> {
    g.filter(|g| *g != Glow::Off).map(|g| format!("{g:?}").to_lowercase())
}

/// Готовая картинка: в файл (по расширению — PNG, JPEG или WebP) и/или ИИ в ответ.
fn picture_reply(img: image::RgbImage, area: [f32; 4], max_px: u32, path: Option<&std::path::Path>, with_image: bool, grid: bool) -> Res {
    let mut out = json!({"area": area, "pixels": [img.width(), img.height()], "px_per_cell": img.width() as f32 / (area[2] - area[0]).max(1e-3)});
    // В файл сетка идёт сразу; ИИ — после уменьшения, чтобы цифры читались.
    let img = if grid && !with_image {
        let (g, m) = crate::sheet::ruler(&img, area);
        out["grid_margin_px"] = json!(m);
        g
    } else {
        img
    };
    if let Some(p) = path {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let bytes = match ext.as_str() {
            "webp" => crate::export::webp_bytes(&image::DynamicImage::ImageRgb8(img.clone()).to_rgba8(), 90.0),
            "jpg" | "jpeg" => {
                let mut v = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut v, 90).encode_image(&img).map_err(|e| e.to_string())?;
                v
            }
            _ => {
                let mut v = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).map_err(|e| e.to_string())?;
                v
            }
        };
        std::fs::write(p, bytes).map_err(|e| format!("{}: {e}", p.display()))?;
        out["saved"] = json!(p);
    }
    if with_image {
        let k = (max_px as f32 / img.width().max(img.height()) as f32).min(1.0);
        let img = if k < 1.0 { image::imageops::resize(&img, ((img.width() as f32 * k) as u32).max(1), ((img.height() as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle) } else { img };
        let ppc = img.width() as f32 / (area[2] - area[0]).max(1e-3);
        let img = if grid {
            let (g, m) = crate::sheet::ruler(&img, area);
            // Точка (px, py) картинки — клетка (area.x0 + (px - left) / ppc, area.y0 + (py - top) / ppc).
            out["grid_margin_px"] = json!(m);
            g
        } else {
            img
        };
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        use base64::Engine;
        out["image_png_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(&png));
        out["pixels"] = json!([img.width(), img.height()]);
        out["px_per_cell"] = json!(ppc);
    }
    Ok(out)
}

/// Заглушка: настоящий адресат ответа подставляется в `control_step`.
fn dummy() -> Sender<Result<Value, String>> {
    std::sync::mpsc::channel().0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_turns_the_front_side_to_the_point() {
        let rot = |p: [f32; 2], t: [f32; 2], front: &str| look_rotation(p, t, front_base(front).unwrap()).unwrap();
        assert!((rot([5.28, 14.85], [6.05, 15.45], "bottom") - 307.9).abs() < 0.1, "кресло слева от стола");
        assert!((rot([6.82, 14.85], [6.05, 15.45], "bottom") - 52.1).abs() < 0.1, "кресло справа");
        assert!((rot([17.28, 8.5], [16.55, 8.5], "bottom") - 90.0).abs() < 1e-3, "стул");
        assert!(rot([3.02, 8.75], [5.35, 8.75], "right").abs() < 1e-3, "камин");
        assert!((rot([19.25, 3.55], [22.0, 0.8], "top") - 45.0).abs() < 1e-3, "телескоп");
        assert_eq!(look_rotation([1.0, 1.0], [1.0, 1.0], 90.0), None);
        assert!(front_base("front").is_err());
    }

    #[test]
    fn against_a_diagonal_wall_the_back_touches_its_face() {
        // Стена под 45°, шкаф 2×1 с видимой глубиной 0,5 клетки (спинка — верх картинки).
        let seg: Segment = ([0.0, 4.0], [4.0, 0.0]);
        let (q, n) = wall_side(seg, [2.6, 2.6], 0.2, None, |_| false);
        assert!((q[0] - 2.0).abs() < 1e-4 && (q[1] - 2.0).abs() < 1e-4, "{q:?}");
        assert!(n[0] > 0.7 && n[1] > 0.7, "нормаль к точке: {n:?}");
        let back = back_extent("bottom", [-0.5, -0.25, 0.5, 0.25], [2.0, 1.0]);
        assert!((back - 0.25).abs() < 1e-6);
        let rot = look_rotation(q, [q[0] + n[0], q[1] + n[1]], front_base("bottom").unwrap()).unwrap();
        assert!((rot - 315.0).abs() < 1e-3, "фасад от стены: {rot}");
        // Точка прямо на стене: сторона — к look_at, а без него — внутрь комнаты.
        let (_, n2) = wall_side(seg, [2.0, 2.0], 0.2, Some([0.0, 0.0]), |_| false);
        assert!(n2[0] < 0.0 && n2[1] < 0.0);
        let (_, n3) = wall_side(seg, [2.0, 2.0], 0.2, None, |p| p[0] + p[1] < 4.0);
        assert!(n3[0] < 0.0 && n3[1] < 0.0, "внутрь комнаты: {n3:?}");
        // Точка в толще стены, чуть снаружи, — всё равно внутрь комнаты.
        let (_, n4) = wall_side(seg, [2.05, 2.05], 0.2, None, |p| p[0] + p[1] < 4.0);
        assert!(n4[0] < 0.0 && n4[1] < 0.0, "из толщи стены — в комнату: {n4:?}");
        assert_eq!(back_extent("right", [-0.3, -0.5, 0.5, 0.5], [1.0, 1.0]), 0.3);
    }

    #[test]
    fn picture_words_refuse_what_is_not_a_word() {
        assert_eq!(picture_word(&json!({}), "lighting", "day"), Ok("day"));
        assert_eq!(picture_word(&json!({"lighting": null}), "lighting", "day"), Ok("day"));
        assert_eq!(picture_word(&json!({"lighting": "night"}), "lighting", "day"), Ok("night"));
        assert!(picture_word(&json!({"lighting": true}), "lighting", "day").is_err(), "true — не ночь и не день");
    }

    #[test]
    fn room_patch_is_soft_inside_the_room_and_hard_where_it_adds_one() {
        // Полоса из пяти точек: 0–2 уже комната, 3–4 — нет. Мягкий край тает к обоим концам.
        let hard: Vec<(usize, f32)> = (0..5).map(|i| (i, 1.0)).collect();
        let soft = vec![(0, 0.2), (1, 0.6), (2, 1.0), (3, 0.6), (4, 0.2)];
        let w = room_patch(&hard, &soft, |i| i < 3);
        assert_eq!(w, vec![(0, 0.2), (1, 0.6), (2, 1.0), (3, 1.0), (4, 1.0)], "в комнате — мягко, за ней — твёрдо");
        // Точка, которую мягкий край обнулил, внутри комнаты пропадает, а не красится в полную силу.
        let w = room_patch(&[(0, 1.0), (1, 1.0)], &[(1, 0.5)], |_| true);
        assert_eq!(w, vec![(1, 0.5)]);
    }

    #[test]
    fn paint_live_overrides_the_name() {
        assert_eq!(live_of(&json!({"live": "off"})), Ok(Some(map::Live::Off)), "пол киберпанка без неона");
        assert_eq!(live_of(&json!({"live": "water"})), Ok(Some(map::Live::Water)));
        assert_eq!(live_of(&json!({})), Ok(None), "не названо — по имени картинки");
        assert!(live_of(&json!({"live": "fire"})).is_err());
    }

    #[test]
    fn outline_roof_refuses_a_rail_instead_of_dropping_it() {
        assert!(no_outline_rail(&json!({"points": [[0, 0], [2, 0], [2, 2]], "rail": "Доски"})).is_err());
        assert!(no_outline_rail(&json!({"points": [[0, 0], [2, 0], [2, 2]], "rail": ""})).is_ok(), "пустая строка — снять перила, не ошибка");
        assert!(no_outline_rail(&json!({"points": [[0, 0], [2, 0], [2, 2]]})).is_ok());
    }

    #[test]
    fn describe_tells_canopies_and_low_walls() {
        let prop = |asset: &str, canopy: Option<bool>| map::Prop { asset: asset.into(), pos: [1.0, 1.0], size: [14.0, 3.0], rot: 180.0, scale: 1.0, shadow: None, light: None, canopy, layer: None, tint: None, open: None, glow: None, sunk: None, flip: false, inspect: None, ground: false };
        assert_eq!(object_row(0, &prop("objects/Sail_Yard_Light_Tan_A1_14x3.webp", Some(true)))["canopy"], json!(true), "парус, отмеченный кроной");
        assert_eq!(object_row(1, &prop("objects/Crate_Wood_Dark_A_1x1.webp", None))["canopy"], json!(false));
        // Видимая часть — в клетках: холст 2×1 в масштабе 1,5, картинка занимает его середину.
        let wide = map::Prop { size: [2.0, 1.0], scale: 1.5, ..prop("objects/Crate_Wood_Dark_A_1x1.webp", None) };
        assert_eq!(visible_cells([-0.4, -0.25, 0.3, 0.5], &wide), [-1.2, -0.38, 0.9, 0.75]);
        let mut wall = map::Wall { points: vec![[0.0, 0.0], [3.0, 0.0]], closed: false, bends: vec![], low: true, style: None };
        assert_eq!(wall_row(2, &wall)["low"], json!(true), "фальшборт");
        wall.low = false;
        assert_eq!(wall_row(2, &wall)["low"], json!(false));
    }

    #[test]
    fn roof_outline_grows_outwards_either_way_round() {
        let sq = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let g = map::grow_ring(&sq, 0.25);
        assert!((g[0][0] + 0.25).abs() < 1e-5 && (g[0][1] + 0.25).abs() < 1e-5, "{g:?}");
        assert!((g[2][0] - 2.25).abs() < 1e-5 && (g[2][1] - 2.25).abs() < 1e-5);
        let back: Vec<[f32; 2]> = sq.iter().rev().copied().collect();
        let h = map::grow_ring(&back, 0.25);
        assert!((h[3][0] + 0.25).abs() < 1e-5 && (h[3][1] + 0.25).abs() < 1e-5, "в обратном обходе — тоже наружу: {h:?}");
        // Восьмиугольник: вершины уходят от середины на d / cos(22,5°).
        let oct: Vec<[f32; 2]> = (0..8).map(|k| { let t = std::f32::consts::FRAC_PI_4 * k as f32 + std::f32::consts::FRAC_PI_8; [5.0 + 3.0 * t.cos(), 5.0 + 3.0 * t.sin()] }).collect();
        let o = map::grow_ring(&oct, 0.3);
        let r = ((o[0][0] - 5.0).powi(2) + (o[0][1] - 5.0).powi(2)).sqrt();
        assert!((r - (3.0 + 0.3 / (std::f32::consts::FRAC_PI_8).cos())).abs() < 1e-3, "{r}");
        assert!(roof_form("tent").is_ok() && roof_form("pyramid").is_err());
    }
}
