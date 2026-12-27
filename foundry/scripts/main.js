// 🔥 Картограф в Foundry. Сам редактор — тот же Rust, что у программы, собранный
// в WebAssembly (pkg/). Здесь только окно: холст поверх Foundry, кнопка в каталоге сцен.
// Игрокам ничего не грузится: wasm подтягивается при первом открытии у Мастера.

const MODULE_ID = "burn-kartograf";
let root = null;
let started = null;

function build() {
  root = document.createElement("div");
  root.id = "kartograf-root";
  root.style.cssText = "position:fixed;inset:0;z-index:2147483000;background:#1b1b1b;display:flex;flex-direction:column";
  root.innerHTML = `
    <div style="display:flex;align-items:center;gap:8px;padding:4px 8px;background:#111;color:#ddd;font:13px sans-serif">
      <span>${tr("Title")}</span><span id="kartograf-status" style="opacity:.6"></span>
      <button type="button" id="kartograf-close" style="margin-left:auto;width:auto;line-height:20px;padding:0 10px">${tr("Close")}</button>
    </div>
    <canvas id="kartograf-canvas" tabindex="0" style="flex:1;width:100%;height:100%;outline:none"></canvas>`;
  document.body.append(root);
  root.querySelector("#kartograf-close").addEventListener("click", close);
  // Клавиши редактора не должны долетать до Foundry (пробел, Delete, стрелки…).
  for (const type of ["keydown", "keyup", "keypress"]) {
    root.addEventListener(type, (e) => e.stopPropagation());
  }
}

// Пока открыт Картограф, сцена Foundry под ним не видна, но рисуется дальше —
// шейдеры, ветер, частицы делят с редактором процессор и видеокарту. Не
// останавливаем её, а реже обновляем: игра, звук и связь идут как шли.
const SCENE_FPS = 8;
let sceneFps = null;

function dimScene() {
  const ticker = canvas?.app?.ticker;
  if (!ticker || sceneFps !== null) return;
  sceneFps = ticker.maxFPS;
  ticker.maxFPS = SCENE_FPS;
}

function wakeScene() {
  const ticker = canvas?.app?.ticker;
  if (ticker && sceneFps !== null) ticker.maxFPS = sceneFps;
  sceneFps = null;
}

export async function open() {
  if (!game.user.isGM) return;
  if (!root) build();
  root.style.display = "flex";
  dimScene();
  restore().catch((err) => console.warn(`${MODULE_ID} | паки не восстановились`, err));
  if (!started) {
    const status = root.querySelector("#kartograf-status");
    status.textContent = tr("Loading");
    const t = performance.now();
    // Настройки и автосейв редактор читает при запуске — сначала список данных.
    started = dataPreload()
      .catch((err) => console.warn(`${MODULE_ID} | данные редактора не подгрузились`, err))
      .then(() => import(`../pkg/kartograf.js`))
      .then((m) => m.default({ module_or_path: `modules/${MODULE_ID}/pkg/kartograf_bg.wasm` }))
      .then(() => { status.textContent = tr("Loaded", { seconds: ((performance.now() - t) / 1000).toFixed(1) }); })
      .catch((err) => { status.textContent = tr("LoadFailed"); console.error(`${MODULE_ID} |`, err); started = null; });
  }
  root.querySelector("#kartograf-canvas").focus();
  return started;
}

export function close() {
  if (root) root.style.display = "none";
  wakeScene();
}

// Выгрузка из Картографа: картинки — в данные Foundry, `.json` — новой сценой
// или поверх уже стоящей. Из Картографа в Foundry её зовёт Rust (plat::to_scene)
// с массивом { path, bytes }; выгрузку программы на ПК, уже лежащую в данных
// Foundry, берёт кнопка «Из выгрузки» в каталоге сцен.
// При обновлении остаётся то, что Мастер сделал в Foundry: поставленное на сцену
// (KEEP) и настройки сцены (KEEP_FIELDS) — имя, меню навигации, тьма и общий
// свет, музыка, заметка, туман. Флаги других модулей тоже остаются.
// Тьма и общий свет берутся из выгрузки в одном случае: на карте сменили «Свет сцены»
// (флаг `light`) — иначе выбор карты не дошёл бы до уже стоящей сцены.
// Области Картографа узнаются по id: свои он нумерует `krtr…`, всё прочее на сцене — Мастера
// (ловушка, телепорт, темнота) или шаблон заклинания: в Foundry 14 он тоже область.
const KEEP = ["tokens", "notes", "sounds", "drawings"];
const OWN = "krt", OWN_REGION = `${OWN}r`, OWN_MODEL = `${OWN}m`;
const CANVAS3D = "levels-3d-preview";
// Зоны осмотра 🔥 Cinema («🔥 Осмотр предметов»): область с этим поведением. Тексты — не в
// сцене, а файлом в INSPECT_STORE данных Foundry (FORMAT.md модуля): сцену получает каждый игрок.
const INSPECT = "burn-cinema.inspect";
const INSPECT_STORE = "burn-inspect-secret";
// Эффект и звук места «Wild Canvas» — его поведения области (с 2026-12; до того — пометки).
const LIVE = "burn-living-map";
const LIVE_BEHAVIORS = [`${LIVE}.effect`, `${LIVE}.place`];
// Мир «Boundless»: этажи — в его манифестах, у сцены только их адреса.
const WORLD = "boundless", WORLD_KEEP = ["walls", "lights", "tiles"];
const KEEP_FIELDS = ["name", "navigation", "navName", "navOrder", "environment", "playlist", "playlistSound", "journal", "journalEntryPage", "fog"];
const FOLDER = "Картограф";
const tr = (key, data) => game.i18n.format(`KARTOGRAF.${key}`, data);

function lastScene() {
  return game.scenes.get(game.settings.get(MODULE_ID, "lastScene"));
}

// Сцена, что окно выгрузки назвало Мастеру: обновляется она, даже если за время выгрузки
// другой Мастер сделал свою и «последней» стала та.
let offeredScene = null;
function offerScene() {
  const scene = lastScene();
  offeredScene = scene?.id ?? null;
  return scene?.name ?? null;
}

export async function toScene(files, update) {
  const FP = foundry.applications.apps.FilePicker.implementation;
  const dirs = new Set();
  for (const f of files) {
    const parts = f.path.split("/").slice(0, -1);
    for (let i = 1; i <= parts.length; i++) dirs.add(parts.slice(0, i).join("/"));
  }
  for (const d of [...dirs].sort((a, b) => a.length - b.length)) {
    try { await FP.createDirectory("data", d); } catch (err) { /* уже есть */ }
  }
  let scene = null;
  for (const f of files) {
    const name = f.path.split("/").pop();
    const dir = f.path.split("/").slice(0, -1).join("/");
    // Файл текстов осмотра — не сцена: ложится в свою папку как есть.
    const secret = dir === INSPECT_STORE;
    if (name.endsWith(".json") && !secret) { scene = JSON.parse(new TextDecoder().decode(f.bytes)); continue; }
    const type = secret ? "application/json" : name.endsWith(".webp") ? "image/webp" : name.endsWith(".jpg") ? "image/jpeg" : "application/octet-stream";
    // В картинке рельефа числа, а не цвета: сжатая с потерями, она врала бы на футы.
    const body = type === "image/webp" && !name.endsWith("_relief.webp") ? await lossy(f.bytes) : f.bytes;
    // Отказ ядро не бросает: false, undefined (слишком большой) или {} (сеть). Без картинки сцена вышла бы битой.
    const r = await FP.upload("data", dir, new File([body], name, { type }), {}, { notify: false });
    if (!r?.path) throw new Error(`${f.path}: Foundry не принял файл`);
  }
  if (!scene) return;
  // Предложенную сцену за время выгрузки удалили — новая, а не чужая последняя.
  return applyScene(scene, update ? (offeredScene ? game.scenes.get(offeredScene) : lastScene()) : null);
}

// Новая сцена — в папку «Картограф», вне меню навигации; поверх старой — её
// содержимое меняется на выгрузку, своё у сцены остаётся (см. KEEP). Потом —
// сундуки и миниатюра. `source` — путь к .json выгрузки: по нему при следующем
// импорте той же выгрузки сцена находится сама. `id` — какой ей быть у новой, `worlds` — см. settleWorld.
async function applyScene(scene, old, { source, id, worlds } = {}) {
  delete scene._id;
  noScripts(scene);
  inspectGate(scene);
  liveGate(scene);
  scene.flags ??= {};
  scene.flags[MODULE_ID] = { ...(scene.flags[MODULE_ID] ?? {}), ...(source ? { source } : {}), live: livingOf(scene) };
  // Свет, что пришёл с картой (см. `relit` в refresh).
  scene.flags[MODULE_ID].lit = litOf(scene);
  let doc;
  if (old) {
    if (!(await dropBaked(old))) return null;
    doc = await refresh(old, scene, worlds);
    ui.notifications.info(tr("SceneUpdated", { name: doc.name }));
  } else {
    const folder = game.folders.find((f) => f.type === "Scene" && f.name === FOLDER) ?? (await Folder.implementation.create({ name: FOLDER, type: "Scene" }));
    Object.assign(scene, { folder: folder.id, navigation: false, ...(id ? { _id: id } : {}) });
    scene.flags[MODULE_ID].chestsPut = [];
    doc = await Scene.implementation.create(scene, { keepEmbeddedIds: true, keepId: !!id });
    ui.notifications.info(tr("SceneCreated", { name: doc.name }));
  }
  await game.settings.set(MODULE_ID, "lastScene", doc.id);
  await inspectStore(doc);
  await chests(doc).catch((err) => console.error(`${MODULE_ID} | сундуки`, err));
  await credits(doc).catch((err) => console.error(`${MODULE_ID} | авторы`, err));
  try {
    const t = await doc.createThumbnail();
    await doc.update({ thumb: t.thumb });
  } catch (err) { console.warn(`${MODULE_ID} | миниатюра`, err); }
  return doc;
}

// Картограф не выгружает поведений-скриптов. Такое поведение в файле — подложенное: оно
// выполнило бы чужой JS у того, кто войдёт в область, и у Мастера тоже. Выбрасываем.
const SCRIPT_BEHAVIORS = ["executeScript"];
function noScripts(scene) {
  let n = 0;
  for (const r of scene.regions ?? []) {
    if (!Array.isArray(r?.behaviors)) continue;
    const kept = r.behaviors.filter((b) => !SCRIPT_BEHAVIORS.includes(b?.type));
    n += r.behaviors.length - kept.length;
    r.behaviors = kept;
  }
  if (n) console.warn(`${MODULE_ID} | выброшено поведений-скриптов из выгрузки: ${n}`);
}

// Без включённого 🔥 Cinema Foundry не создаёт сцену с поведением осмотра вовсе («is not a
// valid type for the RegionBehavior»): такие зоны пропускаются, Мастеру — предупреждение.
// 🔥 Cinema 1.3.0 читал тексты из самой области — с файлом текстов ему показать нечего.
function inspectGate(scene) {
  const zones = (scene.regions ?? []).filter((r) => r.behaviors?.some((b) => b.type === INSPECT));
  if (!zones.length) return;
  const cinema = game.modules.get("burn-cinema");
  if (cinema?.active && CONFIG.RegionBehavior.dataModels[INSPECT]) {
    if (foundry.utils.isNewerVersion("1.3.1", cinema.version)) {
      ui.notifications.warn(tr("CinemaOld", { version: cinema.version }), { permanent: true });
    } else if (foundry.utils.isNewerVersion("1.3.2", cinema.version) && zones.some((r) => r.flags?.[MODULE_ID]?.inspect?.tile)) {
      // Мост осмотра в 3D Canvas работает через открытый API 🔥 Cinema 1.3.2; без него в 3D
      // осмотр молчит, а в 2D всё как было.
      ui.notifications.warn(tr("CinemaOld3D", { version: cinema.version }), { permanent: true });
    }
    return;
  }
  scene.regions = scene.regions.filter((r) => !zones.includes(r));
  ui.notifications.warn(tr("CinemaMissing", { count: zones.length }), { permanent: true });
}

// Без включённого Wild Canvas ядро не знает его поведений и не создало бы сцену. Тогда
// они ложатся старыми пометками области: модуль читает их и сам переводит в поведения,
// когда его включат.
function liveGate(scene) {
  if (LIVE_BEHAVIORS.every((t) => CONFIG.RegionBehavior.dataModels[t])) return;
  for (const r of scene.regions ?? []) {
    const fx = (r.behaviors ?? []).filter((b) => LIVE_BEHAVIORS.includes(b.type));
    if (!fx.length) continue;
    r.behaviors = r.behaviors.filter((b) => !fx.includes(b));
    r.flags ??= {};
    r.flags[LIVE] = Object.assign(r.flags[LIVE] ?? {}, ...fx.map((b) => b.system));
  }
}

// Память осмотров (флаг `inspectSeen` поведения, его ведёт 🔥 Cinema) — состояние игры: при
// обновлении сцены она переходит к зоне с тем же ключом текстов, иначе «один раз» и «помнить
// итог» начались бы заново.
function keepInspectMemory(old, scene) {
  const seen = new Map();
  for (const r of old.regions) {
    for (const b of r.behaviors) {
      const mem = b.type === INSPECT && b.flags?.["burn-cinema"]?.inspectSeen;
      if (mem && b.system?.textKey) seen.set(b.system.textKey, mem);
    }
  }
  if (!seen.size) return;
  for (const r of scene.regions ?? []) {
    for (const b of r.behaviors ?? []) {
      const mem = b.type === INSPECT && seen.get(b.system?.textKey);
      if (mem) foundry.utils.setProperty(b, "flags.burn-cinema.inspectSeen", mem);
    }
  }
}

// Тексты осмотра 🔥 Cinema читает у ГМа один раз, при входе: файл, который программа положила
// потом, он увидел бы только после перезагрузки, и зоны новой сцены показывали бы «Ничего
// примечательного». Перечитываем у себя (тот же модуль хранилища, что у 🔥 Cinema) и у других ГМов.
async function inspectStore(doc) {
  if (!game.modules.get("burn-cinema")?.active) return;
  if (!doc.regions.some((r) => r.behaviors.some((b) => b.type === INSPECT))) return;
  try {
    const api = game.burnCinema?.inspect;
    if (typeof api?.reloadStore === "function") await api.reloadStore();
    else await (await import(foundry.utils.getRoute("modules/burn-cinema/inspect/scripts/store.mjs"))).loadStore?.({ force: true });
  } catch (err) {
    console.warn(`${MODULE_ID} | тексты осмотра не перечитаны`, err);
  }
  const gms = game.users.filter((u) => u.isGM && u.active && u.id !== game.user.id).map((u) => u.id);
  if (gms.length) game.socket.emit("module.burn-cinema", { type: "inspect.storeChanged" }, { recipients: gms });
}

// Авторы того, что в сцене (флаг `credits` выгрузки: наборы 3D-моделей, ассеты паков, WoW) —
// журнал «Авторы — <сцена>» в папке «Картограф»: его читают и игроки, сцена ссылается на него
// как на свои заметки (если своих заметок у сцены нет). При обновлении сцены журнал тот же.
async function credits(doc) {
  const list = doc.flags?.[MODULE_ID]?.credits;
  if (!Array.isArray(list) || !list.length) return;
  const esc = (s) => String(s ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  const link = (u) => (/^https?:\/\//.test(u ?? "") ? `<a href="${esc(u)}">${esc(u)}</a>` : esc(u));
  const item = (c) => {
    const parts = [c.by, c.license].filter(Boolean).map(esc);
    if (c.url) parts.push(link(c.url));
    return `<li><strong>${esc(c.what)}</strong>${parts.length ? " — " + parts.join(" — ") : ""}${c.note ? `<br><em>${esc(c.note)}</em>` : ""}</li>`;
  };
  const content = `<p>${tr("CreditsIntro")}</p><ul>${list.map(item).join("")}</ul><p>${tr("CreditsOutro")}</p>`;
  const name = tr("CreditsName", { name: doc.name });
  let entry = game.journal.find((j) => j.flags?.[MODULE_ID]?.creditsFor === doc.id);
  if (entry) {
    const page = entry.pages.contents[0];
    if (page) await page.update({ "text.content": content });
    else await entry.createEmbeddedDocuments("JournalEntryPage", [{ name: tr("CreditsPage"), type: "text", text: { content } }]);
    if (entry.name !== name) await entry.update({ name });
  } else {
    const folder = game.folders.find((f) => f.type === "JournalEntry" && f.name === FOLDER) ?? (await Folder.implementation.create({ name: FOLDER, type: "JournalEntry" }));
    entry = await JournalEntry.implementation.create({
      name,
      folder: folder.id,
      ownership: { default: CONST.DOCUMENT_OWNERSHIP_LEVELS.OBSERVER },
      flags: { [MODULE_ID]: { creditsFor: doc.id } },
      pages: [{ name: tr("CreditsPage"), type: "text", text: { content } }],
    });
  }
  if (!doc.journal) await doc.update({ journal: entry.id });
}

// Край карты в 3D Canvas: из-за ямы выгрузка ставит «без земли» (`none`). Ямы не стало — запрет
// уходит вместе с ней, а свой выбор Мастера у карты, где яма уже была, остаётся.
export function mapEdge(scene, mine) {
  const was = mine.flags?.[CANVAS3D]?.mapEdge;
  if (!mine.flags?.[MODULE_ID]?.pit) return;
  const edge = was !== "none" ? was : scene.flags[MODULE_ID]?.pit ? "none" : undefined;
  if (!scene.flags[CANVAS3D]) return;
  if (edge === undefined) delete scene.flags[CANVAS3D].mapEdge;
  else scene.flags[CANVAS3D].mapEdge = edge;
}

// Как «Import Data» у сцены (ClientDocument#importFromJSON), но своё остаётся:
// то, что на сцене поставлено, её настройки и флаги других модулей. Ядро при
// импорте само бережёт id, папку, права, сортировку и «активна».
export async function refresh(old, scene, worlds) {
  const mine = old.toObject();
  // У мира Boundless стены, свет и предметы карты — в манифесте, а на сцене — только поставленное Мастером
  // и остатки стен, которые разрезала его правка: эти каждый раз берутся с карты заново (`moveEdits`).
  const world = !!mine.flags?.[WORLD]?.manifestUrl;
  const pieces = world ? (mine.walls ?? []).filter(isPiece) : [];
  const edits = renewWorld(mine, scene);
  keepInspectMemory(old, scene);
  const kept = Object.fromEntries(KEEP.map((k) => [k, mine[k] ?? []]));
  if (world) for (const k of WORLD_KEEP) kept[k] = (mine[k] ?? []).filter((d) => isStorage(d) || (!d._id?.startsWith(OWN) && !pieces.includes(d)));
  // Хранилища Gridventory — тоже тайлы: и сундуки, и то, что игрок бросил на землю. Добыча осталась бы без них.
  else kept.tiles = (mine.tiles ?? []).filter(isStorage);
  kept.regions = handmade(mine.regions);
  const moves = floorMoves(mine, scene), way = wayOf(old, scene);
  refloor(mine, moves, kept);
  const moved = relocate(way, scene, kept, mine);
  if (kept.tiles) noTwins(scene, kept.tiles.filter(isStorage), way.g1);
  const joined = ["regions", ...WORLD_KEEP].filter((k) => kept[k]).map((k) => [k, [...(scene[k] ?? []), ...kept[k]]]);
  Object.assign(scene, kept, Object.fromEntries(joined));
  // Картинки сундуков спрятал сам модуль: вместо них стоят контейнеры.
  const hidden = mine.flags?.[MODULE_ID]?.chestsPut?.length ?? [...(mine.tokens ?? []).filter(isChestToken), ...(mine.tiles ?? []).filter(isBox)].length;
  moveEdits(edits, worlds, moves, way, scene, { pieces, hidden });
  settleLive(mine, scene);
  dropModel(mine, scene);
  // Полы под шагами, солнце и рельеф — целиком из выгрузки: слитые со старыми, они оставляли полы и ямы
  // убранных этажей и тени от солнца, которого на карте больше нет.
  for (const k of ["surfaces", "shadows", "relief"]) delete mine.flags?.[LIVE]?.[k];
  const relit = lightChanged(mine, scene);
  for (const k of KEEP_FIELDS) if (k in mine && !(k === "environment" && relit)) scene[k] = mine[k];
  // Свои флаги сцены — целиком из выгрузки (иначе остались бы `credits` убранных ассетов); от
  // старой сцены — путь выгрузки, начало карты, если выгрузка его не знает (см. wayOf), и сундуки,
  // что уже стояли.
  const was = mine.flags?.[MODULE_ID] ?? {};
  const own = { ...Object.fromEntries(["source", "origin", "chestsPut"].filter((k) => was[k]).map((k) => [k, was[k]])), ...(scene.flags?.[MODULE_ID] ?? {}) };
  scene.flags = foundry.utils.mergeObject(mine.flags ?? {}, scene.flags ?? {}, { inplace: false });
  scene.flags[MODULE_ID] = own;
  mapEdge(scene, mine);
  const doc = await Scene.implementation.fromImport(scene);
  // Права не чистить: у рисунков пропал бы автор, у фишек — доступ, что Мастер дал игрокам.
  const data = game.scenes.fromCompendium(doc, { clearSort: false, clearOwnership: false });
  for (const k of Scene.implementation.metadata.preserveOnImport) delete data[k];
  catchUp(old, mine, data, moves, way);
  // Негодную сцену ядро не принимает молча: сообщает Мастеру и ничего не возвращает.
  if (!(await old.update(data, { diff: false, recursive: false, noHook: true, [MODULE_ID]: true }))) throw new Error(`сцена «${old.name}» не обновилась`);
  if (moved) console.info(`${MODULE_ID} | «${old.name}»: сдвинуто вслед за картой — ${moved}`);
  return old;
}

// `fromImport` ходит на сервер. Что игрок за это время бросил на землю, на сцене остаётся, а что поднял — не вернётся.
function catchUp(old, mine, data, moves, way) {
  const before = new Set((mine.tiles ?? []).filter(isStorage).map((t) => t._id));
  const now = (old.toObject().tiles ?? []).filter(isStorage), here = new Set(now.map((t) => t._id));
  const late = now.filter((t) => !before.has(t._id));
  refloor({}, moves, { tokens: [], tiles: late });
  relocate(way, {}, { tiles: late, regions: [] }, {});
  data.tiles = [...(data.tiles ?? []).filter((t) => !before.has(t._id) || here.has(t._id)), ...late];
}

// Хранилищем Мастер мог сделать и предмет карты. С новой выгрузкой тот пришёл бы на своё место вторым, а его номер
// мог достаться другому предмету — из двух с одним номером ядро оставило бы один. Сундуки разбирает `chests`.
function noTwins(scene, kept, grid) {
  const file = (t) => t.texture?.src?.split("?")[0];
  // У одноэтажной карты этаж в файле не пишется.
  const floor = (t, k) => !t.levels?.length || !k.levels?.length || t.levels[0] === k.levels[0];
  // Открытому и пустому хранилищу Gridventory меняет картинку — тогда предмет узнаётся по номеру.
  const twin = (t, k) => k._id?.startsWith(OWN) && (t._id === k._id || file(t) === file(k)) && floor(t, k) && Math.abs(t.x - k.x) < grid / 4 && Math.abs(t.y - k.y) < grid / 4;
  const ids = {};
  scene.tiles = (scene.tiles ?? []).filter((t) => {
    const own = !t.flags?.[MODULE_ID]?.chest && kept.find((k) => twin(t, k));
    if (own) ids[t._id] = own._id;
    return !own;
  });
  for (const t of scene.tiles) if (kept.some((k) => k._id === t._id)) t._id = ids[t._id] = `${OWN}t${foundry.utils.randomID(12)}`;
  // Зона осмотра помнит номер своего предмета.
  for (const { flags } of scene.regions ?? []) {
    const look = flags?.[MODULE_ID]?.inspect;
    if (ids[look?.tile]) look.tile = ids[look.tile];
  }
}

// Свет, с которым карта выгружена: общий свет и темнота.
const litOf = (scene) => [!!scene.environment?.globalLight?.enabled, scene.environment?.darknessLevel ?? 0];

// Свет карты с прошлой выгрузки сменился: выбрали другой «Свет сцены» или её освещает теперь другой этаж
// (над пещерой построили улицу). Сцена до 0.2.65 помнит только выбор и звук места, по которому свет ставился.
function lightChanged(mine, scene) {
  const was = mine.flags?.[MODULE_ID] ?? {}, now = scene.flags?.[MODULE_ID] ?? {};
  if ((now.light ?? "") !== (was.light ?? "")) return true;
  if (!now.lit) return false;
  if (was.lit) return !same(was.lit, now.lit);
  const place = was.live?.ambience ?? mine.flags?.[LIVE]?.ambience;
  return !was.light && place !== undefined && /^(forest|town)-/.test(place) !== now.lit[0];
}

// Мир Boundless. Файл программы до 0.2.65 — без версии ядра: ядро сочло бы его старым и собрало этаж
// заново, без манифестов. Правки стен, света, звуков, тайлов и двери со сцены снимаются и возвращаются:
// им ещё надо найти свои вещи на новой карте (`moveEdits`).
const CORE = "14.355";
const WORLD_EDITS = ["wallEdits", "lightEdits", "soundEdits", "tileEdits", "doorStates"];
function renewWorld(mine, scene) {
  const was = mine.flags?.[WORLD] ?? {};
  const edits = Object.fromEntries(WORLD_EDITS.filter((k) => Object.keys(was[k] ?? {}).length).map((k) => [k, was[k]]));
  // Метка «правки запечены» — о прежнем манифесте (`dropBaked`).
  for (const k of [...WORLD_EDITS, "manifestRev"]) delete was[k];
  if (!scene.flags?.[WORLD]) {
    // Карту выгрузили обычной сценой: иначе Boundless так и рисовал бы поверх неё прежний мир.
    if (was.manifestUrl) for (const k of ["enabled", "manifestUrl", "levelId"]) delete was[k];
    return edits;
  }
  if (scene._stats?.coreVersion) return edits;
  scene._stats = { ...scene._stats, coreVersion: CORE };
  if (!scene.levels?.length) scene.levels = [{ _id: "defaultLevel0000", name: scene.name, elevation: { bottom: 0, top: 20 }, background: { color: "#000000" } }];
  return edits;
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// Остаток стены карты, что лёг на сцену обычной стеной (`moveEdits`) и с тех пор не тронут; Мастер поправил
// его — это уже его стена. Метка `piece` — номер стены в манифесте (`of`) и каким остаток был (`line`).
const lineOf = (d) => [...d.c, d.move, d.sight, d.light, d.sound, d.dir, d.door];
const isPiece = (d) => !!d.flags?.[MODULE_ID]?.piece && same(d.flags[MODULE_ID].piece.line, lineOf(d));

// Середина тайла Boundless: x, y у него — левый верхний угол, а с якорем — сам якорь.
const middle = (t) => (t.anchorX == null ? [t.x + t.w / 2, t.y + t.h / 2] : [t.x, t.y]);

// Кто есть кто на новой карте. Сперва — все, кто остался точно на месте и таким же: соседа, который никуда не
// делся, правка пропавшей вещи не займёт. Потом правленым (`v`) — из оставшихся рядом самый похожий, а из таких —
// ближайший. `odds` — насколько вещи разные: 0 — такая же, `Infinity` — точно другая.
function pairUp(was, now, near, tight, odds) {
  const spots = new Map(), found = new Map();
  const spot = ([x, y], i = 0, j = 0) => `${Math.floor(x / near) + i}:${Math.floor(y / near) + j}`;
  for (const n of now) spots.set(spot(n.at), [...(spots.get(spot(n.at)) ?? []), n]);
  const take = (w, reach, most) => {
    let best = null;
    for (let i = -1; i <= 1; i++) for (let j = -1; j <= 1; j++) for (const n of spots.get(spot(w.at, i, j)) ?? []) {
      const far = Math.max(Math.abs(n.at[0] - w.at[0]), Math.abs(n.at[1] - w.at[1])), odd = odds(w, n);
      if (far < reach && odd <= most && (!best || odd < best.odd || (odd === best.odd && far < best.far))) best = { n, far, odd };
    }
    if (!best) return;
    const at = spot(best.n.at);
    spots.set(at, spots.get(at).filter((n) => n !== best.n));
    found.set(w, best.n);
  };
  for (const w of was) take(w, tight, 0);
  for (const w of was) if (w.v !== undefined && !found.has(w)) take(w, near, 1e9);
  return found;
}

// Правку Boundless держит номер вещи в манифесте, а в новом манифесте номера другие. Поэтому вещь ищется
// по месту, куда уехала карта, и правка переходит к ней; вещи на карте больше нет — нет и правки.
// `worlds` — манифесты этажей: `was` — прежние, `now` — новые (`settleWorld`); `pieces` — остатки стен (`isPiece`);
// `hidden` — сколько картинок спрятал модуль, а не Мастер: без прежнего манифеста их не различить, и потерей их не считать.
export function moveEdits(edits, worlds, moves, way, scene, { pieces = [], hidden = 0 } = {}) {
  if (!Object.keys(edits).length) return;
  const out = {}, walls = [];
  const near = way.g1 / 10, tight = way.g1 / 50;
  const close = (a, b) => Math.abs(a[0] - b[0]) < near && Math.abs(a[1] - b[1]) < near;
  const states = edits.doorStates ?? {};
  let lost = 0, blind = 0;
  for (const m of moves) {
    const of = (kind) => Object.entries(edits[kind]?.[m.from] ?? {});
    const was = worlds?.was?.get(m.from), now = m.gone ? null : worlds?.now?.get(m.id);
    if (!was || !now) {
      for (const k of WORLD_EDITS) if (k !== "doorStates") lost += of(k).filter(([, v]) => v || (!was && k !== "tileEdits")).length;
      if (!was) blind += of("tileEdits").filter(([, v]) => !v).length;
      // Открытые и запертые двери: этаж тот же, а какая из них какая — не узнать.
      if (!was && !m.gone) lost += Object.entries(states).filter(([key, v]) => v && key.startsWith(`${m.from}:`)).length;
      continue;
    }
    const set = (kind, key, v) => { ((out[kind] ??= {})[m.id] ??= {})[key] = v; };
    const rows = (k, from = now) => Object.entries(from.sectors ?? {}).flatMap(([sk, s]) => (s[k] ?? []).map((row, i) => ({ sk, i, row })));
    const put = (v) => {
      const [x, y] = way.at(v.x, v.y);
      return { ...v, x, y, ...(typeof v.elevation === "number" ? { elevation: v.elevation + m.shift } : {}) };
    };

    for (const [kind, k] of [["lightEdits", "l"], ["soundEdits", "s"]]) {
      const mine = edits[kind]?.[m.from];
      if (!mine) continue;
      const before = rows(k, was).map((r) => ({ ...r, at: way.to(r.row[0], r.row[1]), v: mine[`${r.sk}:${k}:${r.i}`] }));
      // Файл звука в перенесённой папке зовётся по-прежнему.
      const alike = (a, b) => same(a, b) || (typeof a === "string" && typeof b === "string" && fileOf(a) === fileOf(b));
      const found = pairUp(before, rows(k).map((r) => ({ ...r, at: r.row })), near, tight, (a, b) => a.row.filter((x, n) => n > 1 && !alike(x, b.row[n])).length);
      lost += of(kind).filter(([key, v]) => v && !before.some((w) => `${w.sk}:${k}:${w.i}` === key)).length;
      for (const w of before) {
        if (w.v === undefined) continue;
        const to = found.get(w);
        if (!to) { if (w.v) lost++; continue; }
        const v = w.v && put(w.v);
        set(kind, `${to.sk}:${k}:${to.i}`, v?.path && v.path === w.row[3] ? { ...v, path: to.row[3] } : v);
      }
    }

    // Картинка одной и той же вещи в новой выгрузке может зваться иначе: место и размер важнее.
    if (edits.tileEdits?.[m.from]) {
      const mine = edits.tileEdits[m.from];
      const before = (was.tiles ?? []).map((t, i) => ({ t, at: way.to(...middle(t)), v: mine[`t:${i}`] }));
      const found = pairUp(before, (now.tiles ?? []).map((t, i) => ({ t, i, at: middle(t) })), near, tight, ({ t: a }, { t: b }) =>
        close([b.w, b.h], [a.w * way.k, a.h * way.k]) ? 2 * (fileOf(a.src ?? "") !== fileOf(b.src ?? "")) + ((a.rot ?? 0) !== (b.rot ?? 0)) : Infinity);
      lost += of("tileEdits").filter(([key, v]) => v && !was.tiles?.[key.split(":")[1]]).length;
      for (const w of before) {
        if (w.v === undefined) continue;
        const to = found.get(w);
        if (!to) { if (w.v) lost++; continue; }
        const { v, t } = w;
        const moved = v && { ...put(v), w: v.w * way.k, h: v.h * way.k, src: v.src === t.src ? to.t.src : v.src };
        // Метки вещи — рельсы, дымоходы — в точках сцены: не тронуты — берутся с новой карты.
        if (moved?.flags) moved.flags = Object.fromEntries(Object.entries(moved.flags).map(([k, f]) => [k, same(f, t.flags?.[k]) ? to.t.flags?.[k] : f]).filter(([, f]) => f !== undefined));
        set("tileEdits", `t:${to.i}`, moved);
      }
    }

    // Двери: и правки, и состояние — открыта, заперта. Ключи состояния у Boundless бывали трёх видов.
    const mine = edits.wallEdits?.[m.from] ?? {};
    const state = (sk, i, w) => states[`${m.from}::${sk}_${w}${i}`] ?? states[`${m.from}:${sk}:${w && "w:"}${i}`] ?? states[`${sk}_${w}${i}`];
    const setState = (key, v) => { if (v !== undefined) (out.doorStates ??= {})[`${m.id}::${key}`] = v; };
    const ends = (r) => [way.to(r[0], r[1]), way.to(r[2], r[3])];
    const line = (c) => [...way.at(c[0], c[1]), ...way.at(c[2], c[3])];
    // Правку без отрезка не понимает и сам Boundless.
    const real = (v) => v === null || Array.isArray(v?.c);
    const doors = rows("d");
    for (const { sk, i, row } of rows("d", was)) {
      const v = mine[`${sk}:d:${i}`], open = state(sk, i, "");
      if (!real(v) && open === undefined) continue;
      const [a, b] = ends(row);
      const found = doors.find(({ row: [x0, y0, x1, y1] }) => (close(a, [x0, y0]) && close(b, [x1, y1])) || (close(b, [x0, y0]) && close(a, [x1, y1])));
      if (!found) { if (v) lost++; continue; }
      if (real(v)) set("wallEdits", `${found.sk}:d:${found.i}`, v && { ...v, c: line(v.c) });
      setState(`${found.sk}_${found.i}`, open);
    }

    // Длинную стену манифест режет по границам секторов, а они вместе с картой могли переехать. Правка
    // ложится на ту же часть стены: целый кусок — под его номером, часть куска — кусок гаснет, и всё, что
    // от него осталось, встаёт обычными стенами Foundry.
    const kind = (row) => JSON.stringify(row.slice(4, 9));
    const before = rows("w", was).map(({ sk, i, row }) => ({ key: `${sk}:w:${i}`, v: mine[`${sk}:w:${i}`], kind: kind(row), ends: ends(row), open: state(sk, i, "w"), used: [], hit: false }));
    const cuts = before.filter((b) => real(b.v));
    const full = (span) => span?.[0] === 0 && span[1] === 1;
    // Остаток, что Мастер не трогал, — не убранная часть стены: правка туда не ложится.
    for (const d of pieces) {
      const cut = (d.levels ?? []).includes(m.from) && cuts.find((c) => c.v === null && c.key === d.flags[MODULE_ID].piece.of);
      const span = cut && overlap(cut.ends, ends(d.c), tight);
      if (span) cut.used.push(span);
    }
    const wall = (c, v) => walls.push({
      _id: foundry.utils.randomID(), levels: [m.id], c: c.map(Math.round), move: v.move ?? 20, sight: v.sight ?? 20, light: v.light ?? 20, sound: v.sound ?? 20, dir: v.dir || 0,
      door: v.door || 0, ds: v.ds || 0, ...Object.fromEntries(["doorSound", "threshold", "animation", "flags"].filter((k) => v[k]).map((k) => [k, v[k]]))
    });
    // На одной линии бывает несколько стен: полог палатки — две с разными свойствами. Правка одной другую не
    // трогает, поэтому каждая часть правки (`used`) и каждая часть стены (`parts`) достаётся кому-то один раз:
    // сперва — стене, что осталась как была, потом — такой же, но разрезанной иначе, и лишь затем — стене с
    // другими свойствами, если такой здесь прежде не было: значит, это она и есть, а свойства сменили.
    const after = cuts.length ? rows("w").map((r) => ({ ...r, kind: kind(r.row), own: [[r.row[0], r.row[1]], [r.row[2], r.row[3]]], parts: [] })) : [];
    for (const cut of cuts) cut.near = after.filter((r) => overlap(r.own, cut.ends, tight));
    for (const fits of [
      (cut, r) => cut.kind === r.kind && full(overlap(r.own, cut.ends, tight)) && full(overlap(cut.ends, r.own, tight)),
      (cut, r) => cut.kind === r.kind,
      (cut, r) => cut.kind !== r.kind && !before.some((b) => b.kind === r.kind && overlap(r.own, b.ends, tight))
    ]) for (const cut of cuts) for (const r of cut.near) {
      if (!fits(cut, r)) continue;
      for (const free of gaps(overlap(r.own, cut.ends, tight), r.parts.map((p) => p.span))) {
        const there = overlap(cut.ends, free.map((t) => along(r.own, t)), tight);
        for (const part of there ? gaps(there, cut.used) : []) {
          const span = overlap(r.own, part.map((t) => along(cut.ends, t)), tight);
          if (!span) continue;
          cut.used.push(part);
          cut.hit = true;
          r.parts.push({ cut, span });
        }
      }
    }
    for (const { sk, i, row, own, parts } of after) {
      if (!parts.length) continue;
      parts.sort((a, b) => a.span[0] - b.span[0]);
      // Правка на части куска — той же частью себя: передвинутая стена остаётся там, куда её увели.
      const part = ({ cut, span }) => {
        const [s0, s1] = overlap(cut.ends, span.map((t) => along(own, t)), tight) ?? [0, 1];
        const c = line(cut.v.c), at = (t) => along([[c[0], c[1]], [c[2], c[3]]], t);
        return { ...cut.v, c: [...at(s0), ...at(s1)] };
      };
      const [{ cut, span }] = parts;
      if (parts.length === 1 && full(span)) {
        const v = cut.v && part(parts[0]);
        set("wallEdits", `${sk}:w:${i}`, v && { ...v, c: v.c.map(Math.round) });
        if (v?.door) setState(`${sk}_w${i}`, cut.open);
        continue;
      }
      set("wallEdits", `${sk}:w:${i}`, null);
      const [move, sight, light, sound, dir] = row.slice(4);
      const rest = (t0, t1) => {
        if (t1 <= t0) return;
        wall([...along(own, t0), ...along(own, t1)], { move, sight, light, sound, dir });
        walls.at(-1).flags = { [MODULE_ID]: { piece: { of: `${sk}:w:${i}`, line: lineOf(walls.at(-1)) } } };
      };
      let from = 0;
      for (const p of parts) {
        rest(from, p.span[0]);
        if (p.cut.v) { const v = part(p); wall(v.c, { ...v, ds: p.cut.open ?? v.ds }); }
        from = Math.max(from, p.span[1]);
      }
      rest(from, 1);
    }
    lost += cuts.filter((c) => c.v && !c.hit).length;
  }
  if (scene.flags?.[WORLD]) Object.assign(scene.flags[WORLD], out);
  if (walls.length) scene.walls = [...(scene.walls ?? []), ...walls];
  lost += Math.max(0, blind - hidden);
  if (lost) ui.notifications.warn(tr("EditsLost", { count: lost }), { permanent: true });
}

// Что осталось от отрезка `[с, по]` без занятых кусков; крошки не в счёт.
function gaps(span, taken) {
  let left = span ? [span] : [];
  for (const [a, b] of taken) left = left.flatMap(([x, y]) => [[x, Math.min(y, a)], [Math.max(x, b), y]]);
  return left.filter(([x, y]) => y - x > 1e-6);
}


const along = ([a, b], t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];

// Общая часть двух отрезков на одной прямой — долями первого; нет её — `null`. Меряем по длинному:
// у короткого куска направление грубое, вдали он ушёл бы в сторону. `tight` — точность, точек.
function overlap(one, two, tight) {
  const size = ([a, b]) => Math.hypot(b[0] - a[0], b[1] - a[1]);
  const place = ([a, b], p) => {
    const [x, y, len] = [b[0] - a[0], b[1] - a[1], size([a, b])];
    return { t: ((p[0] - a[0]) * x + (p[1] - a[1]) * y) / len ** 2, off: Math.abs((p[0] - a[0]) * y - (p[1] - a[1]) * x) / len };
  };
  const len = size(one);
  if (len < 1 || size(two) < 1) return null;
  const [long, short] = len >= size(two) ? [one, two] : [two, one];
  if (short.some((p) => place(long, p).off > tight)) return null;
  let [t0, t1] = two.map((p) => Math.min(Math.max(place(one, p).t, 0), 1)).sort((a, b) => a - b);
  if (t0 * len < tight) t0 = 0;
  if ((1 - t1) * len < tight) t1 = 1;
  return (t1 - t0) * len > Math.min(tight, len / 2) ? [t0, t1] : null;
}

// Области, что добавил Мастер. Поведение выключенного модуля ядро не примет — и не обновило бы
// сцену вовсе: оно снимается, сама область остаётся.
function handmade(regions = []) {
  const known = CONFIG.RegionBehavior?.dataModels;
  let lost = 0;
  const own = regions.filter((r) => !r._id?.startsWith(OWN_REGION));
  for (const r of known ? own : []) {
    const all = r.behaviors ?? [];
    r.behaviors = all.filter((b) => b.type in known);
    lost += all.length - r.behaviors.length;
  }
  if (lost) ui.notifications.warn(tr("BehaviorsLost", { count: lost }), { permanent: true });
  return own;
}

// Карту выгрузили без 3D-модели, а на сцене она была: с моделью уходит и запрет 3D Canvas
// рисовать свой пол, стены и двери, иначе в 3D осталась бы пустота.
function dropModel(mine, scene) {
  const model = (s) => (s.tiles ?? []).some((t) => t._id?.startsWith(OWN_MODEL));
  const flags = mine.flags?.[CANVAS3D];
  if (!flags || !model(mine) || model(scene)) return;
  for (const k of ["showSceneWalls", "showSceneDoors", "renderBackground"]) if (flags[k] === false) delete flags[k];
  if (flags.mapEdge === "none" && mine.flags?.[MODULE_ID]?.pit) delete flags.mapEdge;
}

// Этажи сцены снизу вверх. Номер этажа (флаг `floor` уровня) у него один на всю жизнь карты, а id
// уровня — по порядку: добавили погреб — и прежний id первого этажа достался погребу. Сцена
// прежних выгрузок номеров не знает: там номер — порядок снизу. Нет уровней — этаж один.
const floorsOf = (levels) => (levels?.length ? levels.map((l) => ({ id: l._id, floor: l.flags?.[MODULE_ID]?.floor, bottom: l.elevation?.bottom ?? 0, top: l.elevation?.top })) : [{ id: "defaultLevel0000", bottom: 0 }])
  .sort((a, b) => a.bottom - b.bottom)
  .map((l, k) => ({ ...l, floor: l.floor ?? k }));

// Где теперь каждый прежний этаж; `gone` — его больше нет, и он сводится к ближайшему, лучше к нижнему.
function floorMoves(mine, scene) {
  const before = floorsOf(mine.levels), after = floorsOf(scene.levels);
  const same = before.map((b) => after.find((a) => a.floor === b.floor));
  const moves = before.map((b, k) => {
    let to = same[k];
    for (let d = 1; !to && d < before.length; d++) to = same[k - d] ?? same[k + d];
    to ??= after[0];
    return { from: b.id, id: to.id, gone: !same[k], bottom: b.bottom, shift: to.bottom - b.bottom, to };
  });
  // Этаж был один, а стало несколько.
  moves.split = before.length === 1 && after.length > 1;
  return moves;
}

// Поставленное в Foundry остаётся на своём этаже, где бы он теперь ни был.
function refloor(mine, moves, kept) {
  const { split } = moves;
  if (!split && moves.every((m) => m.from === m.id && !m.shift)) return;
  const of = (id) => moves.find((m) => m.from === id);
  const at = (z) => moves.findLast((m) => m.bottom <= z) ?? moves[0];
  // Область может идти через несколько этажей: низ едет со своим, верх — со своим (потолок этажа — ещё
  // его, а не следующего). Крайний этаж убран — область ужимается до оставшихся, убраны все — едет целиком.
  const stretch = ({ bottom, top }, only) => {
    const up = (z, m) => (typeof z === "number" ? z + m.shift : z);
    const whole = (m) => ({ bottom: up(bottom, m), top: up(top, m) });
    if (only) return whole(only);
    const first = typeof bottom === "number" ? Math.max(moves.findLastIndex((m) => m.bottom <= bottom), 0) : 0;
    const last = typeof top === "number" ? Math.max(moves.findLastIndex((m) => m.bottom < top), first) : moves.length - 1;
    const left = moves.slice(first, last + 1).filter((m) => !m.gone);
    if (!left.length) return whole(moves[first]);
    const [low, high] = [left[0], left.at(-1)];
    return {
      bottom: low === moves[first] || typeof bottom !== "number" ? up(bottom, low) : low.to.bottom,
      top: high === moves[last] || typeof top !== "number" ? up(top, high) : high.to.top ?? up(top, high)
    };
  };
  for (const t of kept.tokens) {
    const m = of(t.level) ?? at(t.elevation ?? 0);
    t.level = m.id;
    t.elevation = (t.elevation ?? 0) + m.shift;
    const chest = t.flags?.[MODULE_ID]?.chest;
    if (chest?.level) chest.level = of(chest.level)?.id ?? m.id;
  }
  for (const t of kept.tiles ?? []) {
    const chest = t.flags?.[MODULE_ID]?.chest;
    if (chest?.level) chest.level = (of(chest.level) ?? at(t.elevation ?? 0)).id;
  }
  for (const pit of mine.flags?.[LIVE]?.burrows ?? []) {
    if (pit.level) pit.level = of(pit.level)?.id ?? pit.level;
    else if (split) pit.level = moves[0].id;
  }
  for (const k of Object.keys(kept)) {
    if (k === "tokens") continue;
    for (const d of kept[k]) {
      const was = (d.levels ?? []).map(of).filter(Boolean), left = was.filter((m) => !m.gone);
      // Была на нескольких этажах, и какой-то убрали — остаётся на прочих.
      const own = left.length ? left : was;
      const only = was.length === 1 ? was[0] : null;
      if (own.length) d.levels = [...new Set(own.map((m) => m.id))];
      // Этаж был один, и вещь к нему не привязана: на новых этажах её не было.
      else if (split) d.levels = [moves[0].id];
      if (d.elevation && typeof d.elevation === "object") Object.assign(d.elevation, stretch(d.elevation, only));
      else if (typeof d.elevation === "number") d.elevation += (only ?? at(d.elevation)).shift;
    }
  }
}

// Живое сцены, что задаёт и карта, и Мастер в Foundry: погода, звук места, тени облаков. Справа —
// чем окно сцены «Wild Canvas» заполняет пустое: записанное им при любом сохранении — не выбор Мастера.
const LIVING = { ambience: "", clouds: 0, cloudCover: 0.5 };
const livingOf = (scene) => ({ weather: scene.weather ?? "", ...Object.fromEntries(Object.entries(LIVING).map(([k, plain]) => [k, scene.flags?.[LIVE]?.[k] ?? plain])) });

// Флаг `live` помнит, что из живого пришло с картой. Мастер с тех пор поменял — остаётся его;
// не менял — берётся новое, а чего на карте больше нет, уходит. Сцена до этого флага — как раньше:
// новое с карты поверх, прочее остаётся.
function settleLive(mine, scene) {
  const last = mine.flags?.[MODULE_ID]?.live;
  if (!last) return;
  const now = livingOf(mine);
  if (now.weather !== last.weather) scene.weather = now.weather;
  for (const [k, plain] of Object.entries(LIVING)) {
    if (now[k] !== (last[k] ?? plain)) delete scene.flags?.[LIVE]?.[k];
    else delete mine.flags?.[LIVE]?.[k];
  }
}

// Карта выросла влево или вверх (флаг `origin` — клеток с начала карты) или
// выгружена с другой клеткой: куда уехала точка сцены. `to` — точно, `at` — в целых
// точках, `k` — во сколько раз выросла клетка. Флага нет (выгрузка до 0.2.37) — считаем,
// что карта не росла.
function wayOf(old, scene) {
  const o0 = old.flags?.[MODULE_ID]?.origin ?? [0, 0];
  const o1 = scene.flags?.[MODULE_ID]?.origin ?? o0;
  const g0 = old.grid.size;
  const g1 = scene.grid?.size ?? scene.grid ?? g0;
  const x0 = old.dimensions.sceneX, y0 = old.dimensions.sceneY;
  let x1 = x0, y1 = y0;
  try {
    const d = new foundry.grid.SquareGrid({ size: g1 }).calculateDimensions(scene.width, scene.height, scene.padding ?? 0);
    [x1, y1] = [d.x, d.y];
  } catch (err) { console.warn(`${MODULE_ID} | отступ новой сцены`, err); }
  const [dx, dy] = [o1[0] - o0[0], o1[1] - o0[1]];
  const k = g1 / g0;
  if (!dx && !dy && k === 1 && x0 === x1 && y0 === y1) return { g0, g1, k, still: true, to: (x, y) => [x, y], at: (x, y) => [x, y] };
  const to = (x, y) => [x1 + ((x - x0) / g0 + dx) * g1, y1 + ((y - y0) / g0 + dy) * g1];
  return { g0, g1, k, still: false, to, at: (x, y) => to(x, y).map((v) => Math.round(v)) };
}

// То, что стоит на сцене, едет туда же, куда уехала карта под ним. Возвращает, сколько вещей
// сдвинулось, 0 — ничего не менялось.
function relocate({ still, at, k, g0, g1 }, scene, kept, mine) {
  if (still) return 0;
  let n = 0;
  for (const key of Object.keys(kept)) {
    if (key === "regions") continue;
    for (const d of kept[key]) {
      if (key === "walls") {
        d.c = [...at(d.c[0], d.c[1]), ...at(d.c[2], d.c[3])];
        n++;
      }
      if (typeof d.x !== "number" || typeof d.y !== "number") continue;
      [d.x, d.y] = at(d.x, d.y);
      // Рисунок задан в точках сцены — тянется вместе с клеткой.
      if (key === "drawings" && k !== 1 && d.shape) {
        if (typeof d.shape.width === "number") d.shape.width *= k;
        if (typeof d.shape.height === "number") d.shape.height *= k;
        if (Array.isArray(d.shape.points)) d.shape.points = d.shape.points.map((v) => v * k);
      }
      if (key === "tiles") {
        d.width *= k;
        d.height *= k;
      }
      n++;
    }
  }
  for (const r of kept.regions) {
    for (const s of r.shapes ?? []) moveShape(s, at, k, [g0, g1]);
    r._shapeConstraints &&= r._shapeConstraints.map((c) => movePoints(c, at));
    n++;
  }
  // Норы «Wild Canvas» — тоже на сцене, не на карте.
  const pits = mine.flags?.[LIVE]?.burrows;
  if (Array.isArray(pits) && pits.length) {
    const live = ((scene.flags ??= {})[LIVE] ??= {});
    live.burrows = pits.map((b) => { const [x, y] = at(b.x, b.y); return { ...b, x, y }; });
    n += pits.length;
  }
  return n;
}

const movePoints = (points, at) => points?.flatMap((v, i) => (i % 2 ? [] : at(v, points[i + 1])));

// Фигура области: место — вслед за картой, размеры в точках сцены — вместе с клеткой. Размер
// фишки (`token`, основа излучения) — в клетках, его не трогать; фигура по сетке — номерами клеток.
function moveShape(s, at, k, [g0, g1]) {
  if (s.base) moveShape(s.base, at, k, [g0, g1]);
  if (typeof s.x === "number" && typeof s.y === "number") [s.x, s.y] = at(s.x, s.y);
  if (s.origin) [s.origin.x, s.origin.y] = at(s.origin.x, s.origin.y);
  if (Array.isArray(s.points)) s.points = movePoints(s.points, at);
  if (Array.isArray(s.offsets)) for (const o of s.offsets) {
    const [x, y] = at(o.j * g0, o.i * g0);
    Object.assign(o, { i: Math.round(y / g1), j: Math.round(x / g1) });
  }
  if (k === 1 || s.type === "token") return;
  for (const f of ["width", "height", "radius", "radiusX", "radiusY", "innerWidth", "outerWidth", "length"]) if (typeof s[f] === "number") s[f] *= k;
}

// Выгрузка программы на ПК лежит в данных Foundry (`Data/kartograf/<имя>/`):
// выбираешь её .json — и она становится сценой или обновляет выбранную.
async function fromExport() {
  if (!game.user.isGM) return;
  const FP = foundry.applications.apps.FilePicker.implementation;
  return new FP({
    type: "text",
    current: "kartograf",
    callback: (path) => importExport(path).catch((err) => {
      console.error(`${MODULE_ID} | из выгрузки`, err);
      ui.notifications.error(err.tell ?? tr("ImportFailed"));
    })
  }).render({ force: true });
}

// Путь — от корня данных: `kartograf/Порт_2/Порт.json`. `target` — id сцены,
// которую обновить, "" — новая; не задан — спросить в окне.
async function importExport(path, target) {
  path = decode(path.split("?")[0]).replace(/^\/+/, "");
  if (!path.endsWith(".json")) throw new Error(`${path}: нужен .json выгрузки Картографа`);
  const url = encode(path);
  const scene = await (await fetch(`${url}?v=${Date.now()}`)).json();
  // У одноэтажного мира Boundless нет ни уровней, ни фона: картинку даёт его модуль.
  if (!scene?.levels && !scene?.background && !scene?.flags?.boundless) throw new Error(`${path}: это не сцена`);
  const dir = path.split("/").slice(0, -1).join("/");
  rebase(scene, pathIn(dir));
  if (target === undefined) target = await chooseScene(scene, path);
  if (target === null) return;
  const old = target ? game.scenes.get(target) : null;
  if (target && !old) throw new Error(`сцены ${target} нет`);
  const id = old?.id ?? foundry.utils.randomID();
  const worlds = await settleWorld(scene, dir, id, old);
  return applyScene(scene, old, { source: path, id, worlds });
}

// Пути Foundry: выбранный в окне файл приходит закодированным, а сервер ждёт закодированного.
const decode = (path) => path.split("/").map((s) => { try { return decodeURIComponent(s); } catch { return s; } }).join("/");
const encode = (path) => path.split("/").map(encodeURIComponent).join("/");
// Путь картинки в данных сцены — как есть, кроме знаков, которые в адресе значат другое.
const pathIn = (path) => path.replace(/[%#?]/g, encodeURIComponent);

// Картинки выгрузки — рядом с её .json. Выгрузку, сделанную не прямо в данные
// Foundry (а в папку карты и потом перенесённую), программа пишет без пути или с
// путём своей папки: такие пути переводятся на папку, где .json лежит сейчас.
export function rebase(scene, dir) {
  movePaths(scene, folderOf(scene.levels?.[0]?.background?.src ?? scene.background?.src ?? scene.flags?.[WORLD]?.manifestUrl ?? ""), dir);
}

const folderOf = (path) => path.split("?")[0].split("/").slice(0, -1).join("/");
const MEDIA = /\.(webp|png|jpe?g|webm|mp4|ogg|mp3|svg|glb|gltf)(\?.*)?$/i;

// Пути картинок и звуков из папки `own` — на папку `dir`. `folders` — поля, где путь к папке: у него нет
// расширения.
function movePaths(data, own, dir, folders = []) {
  // Общая папка ассетов выгрузки не в данных Foundry — `../assets/<файл>`: от папки над .json.
  const up = folderOf(dir);
  const move = (s) => {
    if (s.startsWith("../")) return up ? `${up}/${s.slice(3)}` : s.slice(3);
    if (!s.includes("/")) return `${dir}/${s}`;
    if (own && own !== dir && s.startsWith(`${own}/`)) return dir + s.slice(own.length);
    return s;
  };
  const walk = (v) => {
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === "object") { for (const k of Object.keys(v)) v[k] = walk(v[k]); return v; }
    return typeof v === "string" && MEDIA.test(v) ? move(v) : v;
  };
  for (const k of folders) if (data[k]) data[k] = move(data[k]);
  walk(data);
}

// Мир Boundless: земля, стены и предметы этажа — в манифесте рядом с .json сцены, и пути в нём свои.
// Сцене — его копия (`scenes/<id сцены>_<номер>_<имя>`) с путями нынешней папки: свой манифест программа при
// следующей выгрузке перепишет, а по прежнему ещё искать вещи, которые Мастер правил (`moveEdits`).
// Правки держатся за номера вещей, поэтому файл, в который смотрит сцена — эта или её дубль, — не
// переписывается: не дойдёт обновление до конца — у сцены всё по-прежнему.
// В адресе и в самой копии — одна метка времени: по ней видно, что файл тот самый, а Boundless, который
// держит прочитанное в памяти, не покажет прежнюю карту. Возвращает манифесты этажей, прежние и новые.
const COPIES = "scenes";
const COPY = new RegExp(`/${COPIES}/[A-Za-z0-9]{16}_\\d+_[^/]+$`);
const fileOf = (url) => url.split("?")[0].split("/").pop();

export async function settleWorld(scene, dir, id, old) {
  const flags = [scene, ...(scene.levels ?? [])].map((d) => d.flags?.[WORLD]).filter((f) => f?.manifestUrl);
  if (!flags.length) return;
  const stamp = Date.now(), fresh = new Map();
  for (const name of new Set(flags.map((f) => fileOf(f.manifestUrl)))) {
    const manifest = await readManifest(`${dir}/${name}?v=${stamp}`);
    if (!manifest) throw Object.assign(new Error(`${dir}/${name}: манифеста нет`), { tell: tr("WorldLost", { name }) });
    fresh.set(name, manifest);
  }
  const was = new Map();
  for (const [level, url] of old ? manifestUrls(old.toObject()) : []) {
    const manifest = url && (await formerWorld(url, dir, fresh, stamp));
    if (manifest) was.set(level, manifest);
  }
  const now = new Map(manifestUrls(scene).filter(([, url]) => url).map(([level, url]) => [level, fresh.get(fileOf(url))]));
  const taken = new Set([old, ...game.scenes].flatMap((s) => [s, ...(s?.levels ?? [])]).map((d) => d?.flags?.[WORLD]?.manifestUrl).filter(Boolean).map((url) => decode(fileOf(url))));
  let turn = 0;
  while ([...fresh.keys()].some((name) => taken.has(`${id}_${turn}_${name}`))) turn++;
  const FP = foundry.applications.apps.FilePicker.implementation;
  try { await FP.createDirectory("data", `${dir}/${COPIES}`); } catch (err) { /* уже есть */ }
  for (const [name, manifest] of fresh) {
    rebaseWorld(manifest, pathIn(dir));
    manifest.kartograf = { v: stamp };
    const r = await FP.upload("data", `${dir}/${COPIES}`, new File([JSON.stringify(manifest)], `${id}_${turn}_${name}`, { type: "application/json" }), {}, { notify: false });
    if (!r?.path) throw new Error(`${dir}/${name}: Foundry не принял файл`);
  }
  for (const f of flags) f.manifestUrl = `${pathIn(dir)}/${COPIES}/${id}_${turn}_${fileOf(f.manifestUrl)}?v=${stamp}`;
  return { was, now };
}

// Манифест, по которому Мастер правил сцену; не узнать — `null`, и правки снимаются с предупреждением:
// по чужим номерам они легли бы на другие стены.
async function formerWorld(url, dir, fresh, stamp) {
  const [path, query] = url.split("?");
  if (COPY.test(path)) {
    // Папку выгрузки могли перенести вместе с копиями.
    const manifest = (await readManifest(`${path}?v=${stamp}`)) ?? (await readManifest(`${dir}/${COPIES}/${fileOf(path)}?v=${stamp}`));
    const v = new URLSearchParams(query).get("v");
    return v && manifest?.kartograf?.v !== Number(v) ? null : manifest;
  }
  // Сцена, поставленная до 0.2.65, смотрит в саму выгрузку, а там уже новая карта. Прежняя — если повезёт, в
  // памяти Boundless; но если Foundry открыли уже после выгрузки, и в памяти новая.
  const next = [...fresh].find(([name]) => decode(path) === `${dir}/${name}`)?.[1];
  if (!next) return readManifest(url);
  const held = globalThis.Boundless?.manifestCache?.get?.(url);
  return held && !same(thingsOf(held), thingsOf(next)) ? held : null;
}
const thingsOf = (m) => [Object.entries(m.sectors ?? {}).map(([k, s]) => [k, s.w, s.d, s.l, s.s]), (m.tiles ?? []).map((t) => [t.x, t.y, t.w, t.h])];

// Манифест каждого этажа: свой, а у нижнего, если своего нет, — общий.
const manifestUrls = (scene) => (scene.levels?.length ? scene.levels : [{ _id: "defaultLevel0000" }])
  .map((l, k) => [l._id, l.flags?.[WORLD]?.manifestUrl ?? (k ? null : scene.flags?.[WORLD]?.manifestUrl)]);

async function readManifest(url) {
  const [path, query] = url.split("?");
  const r = await fetch(foundry.utils.getRoute(encode(decode(path))) + (query ? `?${query}` : ""));
  return r.ok ? r.json() : null;
}

// «Bake edits» в Boundless вписывает правки в саму копию карты, а новая карта о них не знает: они пропали бы
// молча. `false` — Мастер передумал обновлять.
export async function dropBaked(old) {
  if (!old.flags?.[WORLD]?.manifestRev) return true;
  return (await foundry.applications.api.DialogV2.wait({
    window: { title: tr("BakedTitle") },
    content: `<p>${tr("BakedAsk")}</p>`,
    buttons: [
      { action: "ok", label: tr("BakedDrop"), icon: "fa-solid fa-check" },
      { action: "cancel", label: tr("Cancel"), icon: "fa-solid fa-xmark", default: true }
    ],
    rejectClose: false
  })) === "ok";
}

/** Манифест — под папку `dir`; `false` — он уже оттуда. */
export function rebaseWorld(manifest, dir) {
  const own = folderOf(manifest.pyramidBaseUrl ?? "");
  if (own === dir) return false;
  movePaths(manifest, own, dir, ["pyramidBaseUrl", "foregroundPyramidBaseUrl"]);
  return true;
}

// Окно: обновить сцену или сделать новую. Сама предлагается сцена, сделанная из
// этой же выгрузки, — потом сцена с тем же именем. null — отмена.
async function chooseScene(scene, path) {
  // По имени — только среди сцен Картографа: ручную сцену с тем же именем обновление затёрло бы.
  const same = game.scenes.find((s) => s.flags?.[MODULE_ID]?.source === path) ?? game.scenes.find((s) => s.name === scene.name && s.flags?.[MODULE_ID]);
  const esc = foundry.utils.escapeHTML ?? ((s) => s);
  const opts = game.scenes.contents.slice().sort((a, b) => a.name.localeCompare(b.name, "ru"))
    .map((s) => `<option value="${s.id}"${s === same ? " selected" : ""}>${esc(s.name)}${s.folder ? ` — ${esc(s.folder.name)}` : ""}</option>`).join("");
  const content = `<p>${tr("Export")} <b>${esc(path)}</b></p>
    <div class="form-group"><label>${tr("Target")}</label><select name="target"><option value=""${same ? "" : " selected"}>${tr("NewScene", { folder: FOLDER })}</option>${opts}</select></div>
    <p class="hint">${tr("UpdateHint")}${scene.flags?.[WORLD] ? ` ${tr("UpdateHintWorld")}` : ""}</p>`;
  const res = await foundry.applications.api.DialogV2.wait({
    window: { title: tr("ImportTitle") },
    position: { width: 520 },
    content,
    buttons: [
      { action: "ok", label: tr("Confirm"), icon: "fa-solid fa-check", default: true, callback: (e, button) => button.form.elements.target.value },
      { action: "cancel", label: tr("Cancel"), icon: "fa-solid fa-xmark" }
    ],
    rejectClose: false
  });
  return res === "cancel" || res == null ? null : res;
}

// WebP из wasm — без потерь: libwebp в браузерную сборку не входит. Сжимает с
// потерями сам браузер, с тем же качеством, что программа (88): фон 4200×2800
// весил 11,7 МБ. Прозрачность кодировщик браузера держит без потерь. Не вышло
// (браузер не умеет WebP, картинка больше холста) или вышло не легче — как было.
const WEBP_QUALITY = 0.88;

async function lossy(bytes) {
  try {
    const bmp = await createImageBitmap(new Blob([bytes], { type: "image/webp" }), { premultiplyAlpha: "none", colorSpaceConversion: "none" });
    const c = new OffscreenCanvas(bmp.width, bmp.height);
    c.getContext("2d").drawImage(bmp, 0, 0);
    bmp.close();
    const blob = await c.convertToBlob({ type: "image/webp", quality: WEBP_QUALITY });
    return blob.type === "image/webp" && blob.size < bytes.length ? blob : bytes;
  } catch (err) {
    console.warn(`${MODULE_ID} | WebP не сжался, кладу без потерь`, err);
    return bytes;
  }
}

// Сундук с сокровищем приходит тайлом с пометкой `chest` (картинки открытого и
// пустого). С Gridventory он становится контейнером: щелчок открывает, внутрь
// Мастер кладёт добычу. Без Gridventory остаётся картинкой.
// Контейнер — тоже тайл: содержимое Gridventory держит в своём актёре, которого в списке не видно.
// До 0.2.65 контейнером был токен; стоящие токены модуль меняет на тайлы вместе с добычей (`tokenToTile`).
// Сундук, уже стоящий на том же месте (сцену обновили), не трогается — с добычей. Место на карте
// (`at`, клетки от её начала) помнит он сам: Мастер передвинул сундук — второй не появится. В мире
// Boundless сундуки — тайлы манифестов, а не сцены.
const CHEST_SFX_OPEN = `modules/${MODULE_ID}/sounds/chest-open.mp3`;
const CHEST_SFX_CLOSE = `modules/${MODULE_ID}/sounds/chest-close.mp3`;

// Тайл, связанный с хранилищем Gridventory: и сундук карты, и то, что поставили игрок или Мастер.
const isStorage = (t) => !!t.flags?.gridventory?.storageActorUuid;
// Сундук карты — тайл-контейнер.
const isBox = (t) => !!t.flags?.[MODULE_ID]?.chest && isStorage(t);
// Сундук-токен; без нашей метки его ставил скрипт — узнаётся по звуку.
const isChestToken = (k) => !!(k.flags?.[MODULE_ID]?.chest || k.flags?.gridventory?.storage?.sounds?.open === CHEST_SFX_OPEN);
const boxId = (t) => t.flags.gridventory.storageActorUuid.split(".").pop();
const boxOf = (t) => game.actors.get(boxId(t));

export async function chests(scene) {
  // Метка тайла из выгрузки — картинки `{ open, empty }`; метка контейнера — этаж и место `{ level, at }`, у прежних
  // сборок — `{ level }` или `true`.
  // Снизу вверх: прежние сборки ставили все сундуки на нижний этаж, и безэтажный токен достаётся нижнему тайлу.
  const marked = [...chestTiles(scene), ...(await worldChests(scene))].sort((a, b) => a.elevation - b.elevation);
  // Места и этажи сундуков карты, что на сцене уже стояли. Есть в списке, а контейнера нет — его убрал Мастер, и
  // обновление его не вернёт. Списка нет вовсе — сцену ставил модуль до 0.2.65.
  const put = scene.flags?.[MODULE_ID]?.chestsPut;
  const gv = game.modules.get("gridventory");
  const api = gv?.active ? gv.api : null;
  const grid = scene.grid.size;
  const taken = new Set();
  const spotOf = spotsOf(scene);
  // Стоящие: `x`, `y` — левый верхний угол.
  const stand = [
    ...scene.tiles.filter(isBox).map((t) => ({ doc: t, id: t.id, x: t.x - t.width / 2, y: t.y - t.height / 2, dead: !boxOf(t) })),
    ...scene.tokens.filter(isChestToken).map((k) => ({ doc: k, id: k.id, x: k.x, y: k.y, token: true }))
  ].map((k) => ({ ...k, at: k.doc.flags[MODULE_ID]?.chest?.at, level: k.doc.flags[MODULE_ID]?.chest?.level }));
  const near = (a, b) => Array.isArray(a) && Math.abs(a[0] - b[0]) < 0.25 && Math.abs(a[1] - b[1]) < 0.25;
  const all = marked.map((t) => ({ t, spot: spotOf(t), floor: floorOf(scene, t.level) }));
  // Сначала — все, кто помнит своё место: иначе передвинутый сошёл бы за соседа, на чьё место встал.
  for (const c of all) {
    c.box = stand.find((k) => !taken.has(k.id) && near(k.at, c.spot) && (k.level ?? c.t.level) === c.t.level);
    if (c.box) taken.add(c.box.id);
  }
  for (const c of all) {
    if (c.box) continue;
    const x = Math.round(c.t.x - c.t.width / 2), y = Math.round(c.t.y - c.t.height / 2);
    // Сундук после обновления сцены мог сдвинуться вслед за картой с округлением — допуск в четверть клетки.
    // Сундуки прежних сборок не помнят этаж (в метке `true`) — их узнаём по месту; новые — по месту и этажу.
    // Один контейнер — за один тайл: сундуки друг над другом на разных этажах иначе сочлись бы одним.
    const here = stand.filter((k) => !taken.has(k.id) && Math.abs(k.x - x) < grid / 4 && Math.abs(k.y - y) < grid / 4);
    c.box = here.find((k) => k.level && k.level === c.t.level) ?? here.find((k) => !k.level || !c.t.level);
    if (c.box) taken.add(c.box.id);
    else c.out = c.t.off || !!put?.some((g) => near(g, c.spot) && g[2] === c.floor);
  }
  // Хранилища у сундука нет (сцену принесли из другого мира) — его не открыть: на его место встанет новый. Но если
  // добыча ещё в самом тайле (`loot`: при ввозе сцены не разложилась), сундук остаётся, а она ложится в хранилище.
  for (const c of all) if (c.box?.dead) {
    const { loot } = c.box.doc.flags[MODULE_ID];
    if (loot) await newBox(loot, c.box.doc).catch((err) => console.error(`${MODULE_ID} | добыча сундука`, err));
    else if (api?.createLootPile) [c.dead, c.box] = [c.box.id, null];
  }
  // Без списка не понять, убрал сундук Мастер или его только что добавили на карту, — спросить, один раз.
  const lone = all.filter((c) => !c.box && !c.out && !c.dead);
  let sure = !!put || !lone.length;
  if (!sure && api?.createLootPile) {
    const answer = await askChests(lone.length);
    sure = answer !== null;
    if (answer !== "put") for (const c of lone) c.out = true;
  }
  let failed = 0, closed = 0;
  for (const c of all) {
    const { t, spot } = c;
    if (c.box || c.out) {
      c.done = true;
    } else if (!api?.createLootPile) {
      closed++;
    } else {
      const made = await putBox(api, scene, t, { level: t.level, at: spot }, {
        type: "container", closed: true, pickupable: false, deleteWhenEmpty: false,
        visuals: { closedImg: t.src, openImg: t.open, emptyImg: t.empty, lockedImg: t.src, defaultImg: t.src },
        sounds: { open: CHEST_SFX_OPEN, close: CHEST_SFX_CLOSE }
      });
      c.done = made.ok;
      // Не вышло — тайл остаётся, как был: сундук не пропадёт с карты.
      if (!c.done) {
        console.warn(`${MODULE_ID} | сундук не создан`, made);
        failed++;
      }
    }
  }
  const moved = all.filter((c) => c.box && !near(c.box.at, c.spot));
  for (const [kind, list] of [["Token", moved.filter((c) => c.box.token)], ["Tile", moved.filter((c) => !c.box.token)]]) {
    if (list.length) await scene.updateEmbeddedDocuments(kind, list.map((c) => ({ _id: c.box.id, [`flags.${MODULE_ID}.chest`]: { level: c.box.level ?? c.t.level, at: c.spot } })), { isUndo: true });
  }
  const done = all.filter((c) => c.done);
  const tiles = done.flatMap((c) => [c.t.id, c.dead]).filter(Boolean);
  // `isUndo` — мимо истории слоя: Ctrl+Z вернул бы картинку поверх сундука.
  if (tiles.length) await scene.deleteEmbeddedDocuments("Tile", tiles, { isUndo: true });
  // Картинку мира Boundless убирает сам Boundless — в этой сцене, а не в манифесте.
  const changes = Object.fromEntries(done.filter((c) => c.t.key).map((c) => [`flags.${WORLD}.tileEdits.${c.t.level}.${c.t.key}`, null]));
  // Сундука больше нет на карте — и помнить о нём незачем.
  const seen = done.map((c) => [...c.spot, c.floor]);
  if (sure && JSON.stringify(seen) !== JSON.stringify(put)) changes[`flags.${MODULE_ID}.chestsPut`] = seen;
  if (Object.keys(changes).length) await scene.update(changes);
  if (api?.createLootPile) await chestsToTiles(scene);
  if (closed) ui.notifications.info(tr("NeedGridventory"));
  if (failed) ui.notifications.warn(tr("ChestFailed", { n: failed }));
}

// Место на карте — где сундук нарисован, даже если его картинку Мастер передвинул правкой Boundless (`home`).
function spotsOf(scene) {
  const grid = scene.grid.size, origin = scene.flags?.[MODULE_ID]?.origin ?? [0, 0];
  const { sceneX = 0, sceneY = 0 } = scene.dimensions ?? {};
  return ({ home, x, y }) => [((home?.[0] ?? x) - sceneX) / grid - origin[0], ((home?.[1] ?? y) - sceneY) / grid - origin[1]].map((v) => Math.round(v * 100) / 100);
}

// Контейнер-тайл на месте `t` (см. chestTiles); `chest` — наша метка, `more` — содержимое. `ok` — тайл стоит.
async function putBox(api, scene, t, chest, storage, more = {}) {
  const half = scene.grid.size / 2, { tile } = t, name = tile.name || tr("Chest");
  const made = await api.createLootPile({
    sceneId: scene.id,
    // Серединой тайла Gridventory 14.2 берёт это место плюс полклетки, каким бы большим тайл ни был.
    position: { x: t.x - half, y: t.y - half },
    elevation: t.elevation,
    name,
    tileOverrides: { ...tile, name, flags: { ...tile.flags, [MODULE_ID]: { ...tile.flags?.[MODULE_ID], chest } } },
    storage, ...more
  }).catch((error) => ({ ok: false, error }));
  if (made?.ok === false || !made?.data?.tileId) {
    // Gridventory до 14.2 ставит только токены.
    await scene.tokens.get(made?.data?.tokenId)?.delete({ isUndo: true });
    return { ...made, ok: false, error: made?.error ?? "Gridventory не поставил тайл: нужна версия 14.2 или новее" };
  }
  // Ставил другой Мастер (Gridventory поручает это активному) — тайл мог сюда ещё не дойти.
  const doc = scene.tiles.get(made.data.tileId);
  const off = Object.fromEntries(["x", "y", "width", "height"].filter((k) => doc && Math.abs(doc[k] - t[k]) > 0.5).map((k) => [k, Math.round(t[k])]));
  if (Object.keys(off).length) await doc.update(off, { animate: false, isUndo: true });
  return { ...made, ok: true };
}

// Сундуки-токены сцены становятся тайлами, добыча и замок — с ними. Не вышло — токен стоит, как стоял.
// Запуски идут по очереди: два разом поставили бы на каждый токен по тайлу.
let turning = Promise.resolve();
export function chestsToTiles(scene) {
  const run = turning.then(() => turnChests(scene));
  turning = run.catch(() => {});
  return run;
}

async function turnChests(scene) {
  const gv = game.modules.get("gridventory"), out = { done: 0, failed: 0 };
  // Тайл ставит активный Мастер. Другой ждал бы его ответа, а не дождался — добыча осталась бы и в токене, и в тайле.
  if (game.user !== game.users.activeGM || !gv?.active || !gv.api?.createLootPile) return out;
  for (const k of scene.tokens.filter(isChestToken)) {
    const ok = await tokenToTile(gv.api, scene, k).catch((err) => { console.error(`${MODULE_ID} | сундук остался токеном`, err); return false; });
    // `null` — Мастер сделал из сундука что-то своё.
    if (ok !== null) out[ok ? "done" : "failed"]++;
  }
  return out;
}

async function tokenToTile(api, scene, k) {
  const storage = api.getStorageConfig?.(k), actor = k.actor;
  if (!actor || !storage?.enabled || storage.type !== "container") return null;
  // Без нашей метки — только сундук прежних сборок: своему контейнеру Мастер мог просто выбрать наш звук.
  const placed = game.actors.get(k.actorId)?.flags?.gridventory?.systemRole === "lootPrototype";
  if (!k.flags?.[MODULE_ID]?.chest && !placed && !legacyChest(...chestFlags(k))) return null;
  // Сундук времён Item Piles мог быть связан со своим актёром; с общим на несколько фишек — это уже не просто сундук.
  const shared = () => game.scenes.some((s) => s.tokens.some((o) => o.uuid !== k.uuid && o.actorId === k.actorId));
  if (k.actorLink && (!game.actors.get(k.actorId)?.flags?.[MODULE_ID]?.chest || shared())) return null;
  const grid = scene.grid.size, own = actor.toObject(), was = k.toObject(), { src, scaleX = 1, scaleY = 1, tint, fit } = was.texture;
  const width = k.width * grid, height = k.height * grid, x = k.x + width / 2, y = k.y + height / 2;
  const { [MODULE_ID]: mark, gridventory: gvFlags, ...flags } = was.flags;
  // `from` — чей это тайл: перевод могли оборвать на полпути (страницу перезагрузили), и токен тогда ещё стоит.
  const chest = { level: mark?.chest?.level ?? was.level ?? null, at: mark?.chest?.at ?? spotsOf(scene)({ x, y }), from: k.id };
  let tile = scene.tiles.find((t) => isBox(t) && t.flags[MODULE_ID].chest.from === k.id && boxOf(t));
  const fresh = !tile;
  if (fresh) {
    // Тень «Wild Canvas» у предметов карты — по этой метке: токену она не полагалась.
    if (scene.flags?.[LIVE]?.shadows) flags[LIVE] ??= { shadow: 1 };
    const put = await putBox(api, scene, {
      x, y, width, height, elevation: was.elevation ?? 0,
      // Поверх прочих тайлов: стоял он и на ковре.
      tile: { name: was.name, sort: Math.max(0, ...scene.tiles.map((t) => t.sort ?? 0)) + 1, width, height, rotation: was.rotation ?? 0, hidden: !!was.hidden, ...(was.level ? { levels: [was.level] } : {}), texture: { src, scaleX, scaleY, fit: fit ?? "fill", ...(tint ? { tint } : {}) }, occlusion: { modes: [] }, flags }
    }, chest, storage, { items: own.items, currency: own.system?.currency });
    tile = put.ok && scene.tiles.get(put.data.tileId);
    if (!tile || !boxOf(tile)) throw new Error(put.error ?? "Gridventory не создал тайл");
  }
  const box = boxOf(tile);
  // Размер сетки и раскладка монет — у прежнего хранилища; остальные его метки — о служебном актёре.
  const kept = Object.fromEntries(["cols", "rows", "coinLayout"].map((f) => [f, gvFlags?.[f] ?? own.flags?.gridventory?.[f]]).filter(([, v]) => v != null));
  if (Object.keys(kept).length) await box.update({ "flags.gridventory": kept }, { gvSkipRefresh: true });
  // Сверяем с тем, что в токене сейчас: пока ставился тайл, игрок мог взять вещь или положить.
  if (!scene.tokens.get(k.id) || !sameLoot(k.actor.toObject(), box.toObject())) {
    // Вместе с тайлом Gridventory уберёт и новое хранилище. Тайл прошлого раза — не трогать: где добыча верная, видно только Мастеру.
    if (fresh) await tile.delete({ isUndo: true });
    throw new Error("содержимое не сошлось");
  }
  // Мимо истории слоя: Ctrl+Z вернул бы токен со второй такой же добычей.
  await k.delete({ isUndo: true });
  // Свой актёр такого сундука больше ни на что не нужен.
  const base = game.actors.get(was.actorId);
  if (base?.flags?.[MODULE_ID]?.chest && !shared()) await base.delete();
  return true;
}

// Те же вещи, в тех же сумках, в том же числе, и столько же монет — в сундуке и в каждой сумке.
export function sameLoot(a, b) {
  const coins = (d) => Object.entries(d.system?.currency ?? {}).filter(([, v]) => v).map(([k, v]) => `${k} ${v}`).sort();
  const list = (d) => (d.items ?? []).map((i) => `${i._id} ${i.system?.quantity ?? 1} ${i.system?.container ?? ""} ${coins(i)}`).sort();
  return same(list(a), list(b)) && same(coins(a), coins(b));
}

// Новое хранилище по данным прежнего — под тайл `tile`. Мимо истории слоя: Ctrl+Z вернул бы связь с прежним.
async function newBox(data, tile) {
  const { _id, ...own } = data;
  const box = await Actor.implementation.create(foundry.utils.mergeObject(own, { flags: { gridventory: { linkedTileUuid: tile.uuid } } }), { keepEmbeddedIds: true });
  await tile.update({ "flags.gridventory.storageActorUuid": box.uuid, ...(tile.flags[MODULE_ID].loot ? { [`flags.${MODULE_ID}.loot`]: _del } : {}) }, { isUndo: true });
}

// Хранилище сундука-тайла — отдельный актёр. Копия делила бы его с оригиналом: взяли тут — пропало там, а удалили
// один — опустел и другой.
async function ownBox(tile) {
  const box = boxOf(tile), home = box?.flags.gridventory?.linkedTileUuid;
  if (!box || home === tile.uuid) return;
  const first = home && fromUuidSync(home, { strict: false });
  if (first && isBox(first) && boxOf(first) === box) await newBox(box.toObject(), tile);
  else await box.update({ "flags.gridventory.linkedTileUuid": tile.uuid });
}

// Вместе с тайлом Gridventory удаляет и хранилище, а Ctrl+Z возвращает один тайл — добычу вернуть нам.
const dropped = new Map();
Hooks.on("preDeleteTile", (tile, options) => {
  // Сундук подняли: вещи ушли к игроку, и возвращать с тайлом нечего.
  const box = !options?.gvSkipCascadeActorDelete && isBox(tile) && boxOf(tile);
  if (box) dropped.set(box.id, box.toObject());
});
Hooks.on("createTile", (tile, options, userId) => {
  if (userId !== game.user.id || !isBox(tile)) return;
  // Сундук поставил модуль: Ctrl+Z на слое тайлов убрал бы его вместе с добычей.
  if (options?.gvKeepStorageLink) {
    const { scene, tiles } = globalThis.canvas ?? {};
    if (tiles?.history && scene === tile.parent) tiles.history = tiles.history.filter((e) => e.type !== "create" || e.data.length > 1 || e.data[0]._id !== tile.id);
    return;
  }
  // Вернули удалённый (его хранилище могло ещё не уйти с сервера) — или вставили сундук с другой сцены.
  const was = dropped.get(boxId(tile)), box = boxOf(tile);
  const back = was && (!box || box.flags.gridventory?.linkedTileUuid === tile.uuid);
  (back ? newBox(was, tile) : ownBox(tile)).catch((err) => console.error(`${MODULE_ID} | добыча сундука`, err));
});

// Копия сцены — со своими хранилищами. В компендиум они не едут (это актёры мира): добычу везёт сам тайл (`loot`),
// а в мире она снова ложится в хранилище.
async function ownBoxes(scene) {
  if (scene.pack) {
    const list = scene.tiles.filter((t) => isBox(t) && boxOf(t)).map((t) => ({ _id: t.id, [`flags.${MODULE_ID}.loot`]: boxOf(t).toObject() }));
    if (list.length) await scene.updateEmbeddedDocuments("Tile", list);
    return;
  }
  for (const t of scene.tiles.filter(isBox)) {
    const { loot } = t.flags[MODULE_ID];
    await (loot ? newBox(loot, t) : ownBox(t)).catch((err) => console.error(`${MODULE_ID} | добыча сундука`, err));
  }
}
Hooks.on("createScene", (scene, options, userId) => {
  if (userId === game.user.id && game.user.isGM) ownBoxes(scene).catch((err) => console.error(`${MODULE_ID} | сундуки копии`, err));
});
// Сцену заменили целиком: «Import Data» или повторная выгрузка папки в компендиум. После своего обновления (`refresh`)
// сундуки разбирает `chests`.
Hooks.on("updateScene", (scene, changes, options, userId) => {
  if (!changes.tiles || options?.[MODULE_ID] || userId !== game.user.id || !game.user.isGM) return;
  ownBoxes(scene).catch((err) => console.error(`${MODULE_ID} | сундуки сцены`, err));
});
// От удалённой сцены хранилища остались бы навсегда, невидимые.
Hooks.on("deleteScene", (scene) => {
  if (scene.pack || game.user !== game.users.activeGM) return;
  const used = new Set(game.scenes.contents.flatMap((s) => (s === scene ? [] : s.tiles.filter(isBox).map((t) => boxOf(t)?.id))));
  const lost = [...new Set(scene.tiles.filter(isBox).map(boxOf).filter((a) => a?.flags.gridventory?.systemRole === "tileStorage" && !used.has(a.id)).map((a) => a.id))];
  if (lost.length) Actor.implementation.deleteDocuments(lost).catch((err) => console.error(`${MODULE_ID} | сундуки удалённой сцены`, err));
});

// "put", "skip"; окно закрыли — `null`: сундуки не ставятся, а при следующем обновлении вопрос будет снова.
const askChests = (count) => foundry.applications.api.DialogV2.wait({
  window: { title: tr("ChestsTitle") },
  content: `<p>${tr("ChestsAsk", { count })}</p>`,
  buttons: [
    { action: "put", label: tr("ChestsPut"), icon: "fa-solid fa-check", default: true },
    { action: "skip", label: tr("ChestsSkip"), icon: "fa-solid fa-xmark" }
  ],
  rejectClose: false
});

// Сундуки сцены в одном виде: `x`, `y` — середина, `id` — тайл сцены, `key` — тайл мира Boundless, `tile` — каким
// тайлом быть контейнеру. Копия контейнера, что Мастер вставил рядом, — просто картинка: место (`at`) у неё чужое.
const chestTiles = (scene) => scene.tiles.filter((t) => t.flags?.[MODULE_ID]?.chest && typeof t.flags[MODULE_ID].chest === "object" && !isBox(t) && !t.flags[MODULE_ID].chest.at).map((t) => ({
  id: t.id, x: t.x, y: t.y, width: t.width, height: t.height, rotation: t.rotation ?? 0, elevation: Number(t.elevation) || 0,
  // Этаж: уровень тайла, а нет его — тот, на полу которого лежит высота тайла.
  level: [...(t.levels ?? [])][0] ?? levelAt(scene, Number(t.elevation) || 0)?.id ?? null,
  src: t.texture.src, open: t.flags[MODULE_ID].chest.open, empty: t.flags[MODULE_ID].chest.empty,
  tile: (({ _id, ...own }) => own)(t.toObject())
}));

async function worldChests(scene) {
  const world = scene.flags?.[WORLD];
  if (!world?.enabled) return [];
  const out = [];
  for (const [k, level] of [...scene.levels].entries()) {
    const url = level.flags?.[WORLD]?.manifestUrl ?? (k ? null : world.manifestUrl);
    if (!url) continue;
    const manifest = await readManifest(url);
    // Без манифеста сундуков «нет» — и память об убранных стёрлась бы.
    if (!manifest) throw new Error(`${url}: манифеста нет`);
    for (const [n, own] of (manifest.tiles ?? []).entries()) {
      const chest = own.flags?.[MODULE_ID]?.chest;
      if (!chest) continue;
      // Картинку Мастер мог передвинуть или убрать (`off`) правкой Boundless; у сундука-контейнера её убрал модуль.
      const edit = world.tileEdits?.[level.id]?.[`t:${n}`];
      const t = { ...own, ...edit }, [x, y] = middle(t);
      out.push({
        key: `t:${n}`, off: edit === null, home: middle(own), level: level.id, x, y, width: t.w, height: t.h, elevation: Number(t.elevation) || 0,
        src: t.src, open: chest.open, empty: chest.empty,
        tile: {
          width: t.w, height: t.h, rotation: t.rot ?? 0, sort: t.sort ?? 0, levels: [level.id], occlusion: { modes: [] }, flags: t.flags,
          texture: { src: t.src, scaleX: t.scaleX ?? 1, scaleY: t.scaleY ?? 1, fit: "fill", ...(t.tint ? { tint: t.tint } : {}) }
        }
      });
    }
  }
  return out;
}

const floorOf = (scene, level) => floorsOf([...(scene.levels ?? [])].map((l) => ({ _id: l.id, elevation: l.elevation, flags: l.flags }))).find((l) => l.id === level)?.floor ?? 0;

async function chestFolder() {
  return game.folders.find((f) => f.type === "Actor" && f.name === FOLDER) ?? (await Folder.implementation.create({ name: FOLDER, type: "Actor" }));
}

// Сундуки прошлых версий лежат в корне актёров — убрать их в папку «Картограф».
// Свои узнаём по метке актёра, по токенам-сундукам на сценах или по звуку открытия
// из модуля — так находятся и сундуки удалённых сцен.
async function tidyChestActors() {
  if (game.user !== game.users.activeGM) return;
  const ours = (a) => a.flags?.[MODULE_ID]?.chest || a.flags?.["item-piles"]?.data?.openSound === CHEST_SFX_OPEN || a.flags?.gridventory?.storage?.sounds?.open === CHEST_SFX_OPEN;
  const ids = new Set(game.actors.filter(ours).map((a) => a.id));
  for (const s of game.scenes) for (const k of s.tokens) if (k.flags?.[MODULE_ID]?.chest && k.actorId) ids.add(k.actorId);
  // Общий служебный актёр Gridventory («Gridventory Loot») — не сундук Картографа, хоть токены-сундуки и ссылаются на него.
  const system = (a) => a.flags?.gridventory?.systemRole || a.flags?.gridventory?.hiddenSystemActor;
  const loose = [...ids].map((id) => game.actors.get(id)).filter((a) => a && !a.folder && !system(a));
  if (!loose.length) return;
  const folder = await chestFolder();
  // Метка — «актёр только для сундука», он уходит вместе с токеном. Один наш звук этого не значит: его мог выбрать Мастер.
  const sure = (a) => a.flags?.[MODULE_ID]?.chest || a.flags?.["item-piles"]?.data?.openSound === CHEST_SFX_OPEN || game.scenes.some((s) => s.tokens.some((k) => k.actorId === a.id && k.flags?.[MODULE_ID]?.chest));
  await Actor.implementation.updateDocuments(loose.map((a) => ({ _id: a.id, folder: folder.id, ...(sure(a) ? { [`flags.${MODULE_ID}.chest`]: true } : {}) })));
}
Hooks.once("ready", () => tidyChestActors().catch((err) => console.error(`${MODULE_ID} | папка сундуков`, err)));

// Сундуки времён Item Piles переводит сам Gridventory при первом входе Мастера, и контейнер
// выходит переносным: игрок унёс бы сундук с карты целиком. Наши закрепляются двумя путями:
// в самой записи перевода (порядок `ready` у модулей не важен) и один раз при входе — те, что
// перевели раньше, чем обновили Картограф. Переносимость, которую Мастер включил потом, остаётся.
// Наш сундук — с данными Item Piles и нашей меткой или нашим звуком открытия; новые сундуки и
// контейнеры, что игрок унёс и поставил, данных Item Piles не несут.
const legacyChest = (...flags) => flags.some((f) => f?.["item-piles"]?.data)
  && flags.some((f) => f?.[MODULE_ID]?.chest || f?.["item-piles"]?.data?.openSound === CHEST_SFX_OPEN);
const chestFlags = (doc) => (doc.documentName === "Token" ? [doc.flags, doc.actorLink ? null : doc.delta?._source?.flags, doc.actor?.flags] : [doc.flags]);

// Только пока перевод не закончен: после него то же изменение — уже выбор Мастера.
const migrating = () => game.settings.settings.has("gridventory.worldMigrationVersion") && !(game.settings.get("gridventory", "worldMigrationVersion") >= 1);

function pinMigrated(doc, changes) {
  if (!migrating()) return;
  const next = foundry.utils.getProperty(changes, "flags.gridventory.storage");
  if (next?.type !== "container" || next.pickupable === false || doc.flags?.gridventory?.storage) return;
  if (legacyChest(...chestFlags(doc))) next.pickupable = false;
}
Hooks.on("preUpdateActor", pinMigrated);
Hooks.on("preUpdateToken", pinMigrated);

async function pinChests() {
  if (game.user !== game.users.activeGM || !game.modules.get("gridventory")?.active || game.settings.get(MODULE_ID, "chestsPinned")) return;
  const loose = (flags) => flags?.gridventory?.storage?.type === "container" && flags.gridventory.storage.pickupable !== false;
  const pin = "flags.gridventory.storage.pickupable";
  const actors = game.actors.filter((a) => legacyChest(a.flags) && loose(a.flags)).map((a) => ({ _id: a.id, [pin]: false }));
  if (actors.length) await Actor.implementation.updateDocuments(actors);
  for (const scene of game.scenes) {
    const updates = [];
    for (const k of scene.tokens) {
      if (!legacyChest(...chestFlags(k))) continue;
      const own = { ...(loose(k.flags) ? { [pin]: false } : {}), ...(!k.actorLink && loose(k.delta?._source?.flags) ? { [`delta.${pin}`]: false } : {}) };
      if (Object.keys(own).length) updates.push({ _id: k.id, ...own });
    }
    if (updates.length) await scene.updateEmbeddedDocuments("Token", updates);
  }
  await game.settings.set(MODULE_ID, "chestsPinned", true);
}
Hooks.once("ready", () => pinChests().catch((err) => console.error(`${MODULE_ID} | старые сундуки`, err)));

// «Видно ли сундук» Gridventory спрашивает с подставным предметом: `id` — «tile:…», а у документа нет `getFlag`.
// SUtils ждёт настоящий документ и роняет проверку, Gridventory ошибку глотает — и щелчок по сундуку молчит.
// Отдаём дальше сам тайл. С libWrapper — через него: иначе он жалуется Мастеру на конфликт с теми, кто
// обернул проверку до нас (Boundless).
const SEE = "CONFIG.Canvas.groups.visibility.groupClass.prototype.testVisibility";
export function seeRealTile(proto, wrapper = globalThis.libWrapper) {
  const real = (options) => {
    const o = options?.object;
    const tile = typeof o?.id === "string" && o.id.startsWith("tile:") && !o.document?.getFlag && canvas.tiles?.get(o.id.slice(5));
    return tile ? { ...options, object: tile } : options;
  };
  if (wrapper?.register) {
    wrapper.register(MODULE_ID, SEE, function (wrapped, points, options) {
      return wrapped(points, real(options));
    }, "WRAPPER");
    return;
  }
  const test = proto.testVisibility;
  proto.testVisibility = function (points, options) {
    return test.call(this, points, real(options));
  };
}
Hooks.once("ready", () => {
  if (game.modules.get("gridventory")?.active) seeRealTile(CONFIG.Canvas.groups.visibility.groupClass.prototype);
});

// Паутина — тайл с пометкой `web`: нить между двумя стенами угла. Как бельё
// у «Wild Canvas»: концы (по длинной стороне тайла) стоят — они прицеплены к
// стенам, середина едва колышется, у каждой своя фаза.
const WEB_FRAG = `
varying vec2 vTextureCoord;
uniform sampler2D uSampler;
uniform vec4 inputSize;
uniform vec4 outputFrame;
uniform vec4 inputClamp;
uniform vec2 uA, uB;
uniform float uAmp, uTime, uPhase;
void main() {
  vec2 pos = vTextureCoord * inputSize.xy + outputFrame.xy;
  vec2 ab = uB - uA;
  float len2 = max(dot(ab, ab), 1.0);
  float u = clamp(dot(pos - uA, ab) / len2, 0.0, 1.0);
  vec2 n = vec2(-ab.y, ab.x) / sqrt(len2);
  float bow = sin(3.14159265 * u);
  float w = 0.75 * sin(uTime * 0.9 + uPhase - u * 1.6) + 0.25 * sin(uTime * 2.1 + u * 5.0 + uPhase * 2.0);
  vec2 src = pos - n * uAmp * bow * w - normalize(ab) * uAmp * 0.3 * bow * sin(uTime * 0.7 + uPhase);
  vec2 tc = (src - outputFrame.xy) * inputSize.zw;
  float inside = step(inputClamp.x, tc.x) * step(tc.x, inputClamp.z) * step(inputClamp.y, tc.y) * step(tc.y, inputClamp.w);
  gl_FragColor = texture2D(uSampler, tc) * inside;
}`;
// Размах — доля клетки на всю длину нити: на 10 % сильнее первой версии.
const WEB_AMP = 0.022;
const webs = new Map();
let webTicking = false;

function phaseOf(id) {
  return [...id].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 1000, 7) / 1000 * Math.PI * 2;
}

function rebuildWebs() {
  for (const w of webs.values()) unhook(w);
  webs.clear();
  for (const tile of canvas.tiles?.placeables ?? []) {
    if (!tile.document.flags?.[MODULE_ID]?.web) continue;
    webs.set(tile.id, { tile, phase: phaseOf(tile.id), filter: null });
  }
  if (webs.size && !webTicking) {
    canvas.app.ticker.add(breathe);
    webTicking = true;
  }
}

function unhook(w) {
  const mesh = w.tile.mesh;
  if (w.filter && mesh && !mesh.destroyed) mesh.filters = (mesh.filters ?? []).filter((f) => f !== w.filter);
  w.filter = null;
}

/** Концы нити на экране: из пометки (доли холста от середины, их нашёл
 *  Картограф по рисунку), иначе — вдоль длинной стороны тайла. */
function webEnds(tile) {
  const d = tile.document;
  const s = d.shape ?? d;
  const rad = ((s.rotation ?? d.rotation) * Math.PI) / 180;
  const [c, sn] = [Math.cos(rad), Math.sin(rad)];
  const flag = d.flags[MODULE_ID].web;
  let e = Array.isArray(flag) ? flag : (d.width >= d.height ? [-0.5, 0, 0.5, 0] : [0, -0.5, 0, 0.5]);
  // Отражённый тайл: концы найдены на картинке, а она отражена — отражаются и они.
  const sx = Math.sign(d.texture?.scaleX ?? 1) || 1, sy = Math.sign(d.texture?.scaleY ?? 1) || 1;
  const at = (fx, fy) => {
    const [lx, ly] = [fx * sx * d.width, fy * sy * d.height];
    return { x: s.x + lx * c - ly * sn, y: s.y + lx * sn + ly * c };
  };
  const [p, q] = [at(e[0], e[1]), at(e[2], e[3])];
  const m = tile.mesh.parent.worldTransform;
  return { a: m.apply(p), b: m.apply(q), len: Math.hypot(q.x - p.x, q.y - p.y) };
}

function breathe() {
  if (!webs.size || !canvas.ready) {
    canvas.app?.ticker.remove(breathe);
    webTicking = false;
    return;
  }
  const t = performance.now() / 1000;
  const grid = canvas.dimensions.size;
  for (const w of webs.values()) {
    const mesh = w.tile.mesh;
    if (!mesh || mesh.destroyed) continue;
    if (!w.filter) {
      w.filter = new PIXI.Filter(undefined, WEB_FRAG, { uA: new Float32Array(2), uB: new Float32Array(2), uAmp: 0, uTime: 0, uPhase: w.phase });
      w.filter.resolution = canvas.app.renderer.resolution;
      mesh.filters = [...(mesh.filters ?? []), w.filter];
    }
    const { a, b, len } = webEnds(w.tile);
    const zoom = mesh.parent.worldTransform.a;
    const amp = WEB_AMP * Math.max(len, grid) * zoom;
    const u = w.filter.uniforms;
    u.uA[0] = a.x; u.uA[1] = a.y; u.uB[0] = b.x; u.uB[1] = b.y;
    u.uAmp = amp;
    u.uTime = t;
    w.filter.padding = Math.ceil(amp * 1.6) + 2;
  }
}

// Огонь — источник света с пометкой `toggle`: у него кнопка, как у двери.
// Мастер гасит и зажигает сам, игрок — через Мастера (сокет): обновлять свет
// игрокам Foundry не даёт. Кнопку игрок видит, только если видит само место.
const SOCKET = `module.${MODULE_ID}`;
// Поле зрения идущей фишки Foundry пересчитывает каждый кадр, а «видно ли» — вопрос дорогой: его
// оборачивают другие модули. Двести кнопок съедали треть кадра, поэтому спрашиваем раз в столько миллисекунд.
const SWITCH_EVERY = 150;
let switches = null;
let switchTimer = null;
let switchesSeen = 0;

function lightIcon(doc) {
  return doc.hidden ? "icons/svg/light-off.svg" : "icons/svg/light.svg";
}

async function toggleLight(sceneId, lightId) {
  const doc = game.scenes.get(sceneId)?.lights.get(lightId);
  if (!doc?.flags?.[MODULE_ID]?.toggle) return;
  await doc.update({ hidden: !doc.hidden });
}

function requestToggle(doc) {
  if (game.user.isGM) return toggleLight(doc.parent.id, doc.id);
  if (!game.users.activeGM) return ui.notifications.warn(tr("NoGM"));
  game.socket.emit(SOCKET, { action: "light", scene: doc.parent.id, light: doc.id });
}

function rebuildSwitches() {
  if (switches && !switches.destroyed) switches.destroy({ children: true });
  switches = null;
  if (!canvas.ready || !canvas.scene) return;
  // Только огни открытого этажа: чужие кнопки висели бы в пустоте и посреди чужих комнат.
  const level = canvas.level?.id;
  const here = (l) => !level || typeof l.includedInLevel !== "function" || l.includedInLevel(level);
  const lights = canvas.scene.lights.filter((l) => l.flags?.[MODULE_ID]?.toggle && here(l));
  if (!lights.length) return;
  switches = new PIXI.Container();
  switches.sortableChildren = false;
  const size = Math.round(canvas.dimensions.size * 0.4);
  for (const doc of lights) {
    const icon = PIXI.Sprite.from(lightIcon(doc));
    icon.anchor.set(0.5);
    icon.width = icon.height = size;
    icon.position.set(doc.x, doc.y);
    icon.alpha = doc.hidden ? 0.55 : 0.9;
    icon.eventMode = "static";
    icon.cursor = "pointer";
    icon.lightDoc = doc;
    icon.on("pointerdown", (e) => { e.stopPropagation(); requestToggle(doc); });
    switches.addChild(icon);
  }
  canvas.controls.addChild(switches);
  refreshSwitches();
}

/** Кнопки видны Мастеру всегда, игроку — там, где он видит. За краем экрана кнопка спрятана, и о ней не спрашивают. */
function refreshSwitches() {
  clearTimeout(switchTimer);
  switchTimer = null;
  if (!switches || switches.destroyed || !canvas.ready) return;
  switchesSeen = performance.now();
  const { pivot, scale } = canvas.stage;
  // Три клетки запаса: пока камера едет, кнопка у края уже проверена, а не возникает на глазах.
  const [w, h] = canvas.screenDimensions.map((side) => side / 2 / scale.x + 3 * canvas.dimensions.size);
  // Сцена без зрения фишек: игрок видит всё, как и двери.
  const all = game.user.isGM || !canvas.scene.tokenVision;
  for (const icon of switches.children) {
    const { x, y } = icon.lightDoc;
    const near = Math.abs(x - pivot.x) <= w && Math.abs(y - pivot.y) <= h;
    icon.visible = all || (near && canvas.visibility?.testVisibility({ x, y }, { tolerance: 2 }) === true);
  }
}

/** Фишка идёт или камера едет: проверить сразу, а дальше — не чаще положенного. Последняя проверка будет всегда. */
function sightMoved() {
  if (!switches || game.user.isGM || switchTimer) return;
  const left = switchesSeen + SWITCH_EVERY - performance.now();
  if (left <= 0) refreshSwitches();
  else switchTimer = setTimeout(refreshSwitches, left);
}

// Файлы с диска Мастера (паки Dungeondraft) — через окно браузера. Rust читает их
// кусками и синхронно (plat::web::RangeFile): кусок файла отдаётся blob-ссылкой
// синхронному запросу. Иначе пришлось бы держать в памяти пак целиком, а FA — 4–5 ГБ.
const files = new Map();
const picked = [];

// Выбранные паки помнятся между запусками: окно `showOpenFilePicker` отдаёт ручку
// файла, она хранится в IndexedDB, а при следующем открытии браузер лишь спрашивает
// разрешение на чтение. Где этого окна нет — обычное, и паки выбирают заново.
function db() {
  return new Promise((ok, no) => {
    const r = indexedDB.open(MODULE_ID, 1);
    r.onupgradeneeded = () => r.result.createObjectStore("packs");
    r.onsuccess = () => ok(r.result);
    r.onerror = () => no(r.error);
  });
}

async function keep(name, handle) {
  const d = await db();
  await new Promise((ok, no) => {
    const t = d.transaction("packs", "readwrite");
    t.objectStore("packs").put(handle, name);
    t.oncomplete = ok;
    t.onerror = () => no(t.error);
  });
}

async function kept() {
  const d = await db();
  return new Promise((ok, no) => {
    const out = [];
    const c = d.transaction("packs").objectStore("packs").openCursor();
    c.onsuccess = () => {
      const cur = c.result;
      if (!cur) return ok(out);
      out.push([cur.key, cur.value]);
      cur.continue();
    };
    c.onerror = () => no(c.error);
  });
}

// Бывает, что окно `showOpenFilePicker` есть, а читать выбранный файл браузер не даёт
// (`getFile` → NotAllowedError) — так во встроенном браузере приложения Claude.
// Тогда раз и навсегда для этого браузера переходим на обычное окно выбора файла.
const NO_FSA_KEY = `${MODULE_ID}.noFileSystemAccess`;
function fsaUsable() {
  if (!window.showOpenFilePicker) return false;
  try { return localStorage.getItem(NO_FSA_KEY) !== "1"; } catch { return true; }
}
function fsaBlocked() {
  try { localStorage.setItem(NO_FSA_KEY, "1"); } catch { /* не запомнится — спросим снова */ }
}

async function unkeep(name) {
  const d = await db();
  await new Promise((ok, no) => {
    const t = d.transaction("packs", "readwrite");
    t.objectStore("packs").delete(name);
    t.oncomplete = ok;
    t.onerror = () => no(t.error);
  });
}

// Паки и своя папка, выбранные раньше: зовётся из нажатия кнопки, чтобы браузер мог
// спросить разрешение.
async function restore() {
  if (!fsaUsable()) return;
  for (const [name, h] of await kept()) {
    if (files.has(name)) continue;
    try {
      let p = await h.queryPermission({ mode: "read" });
      if (p === "prompt") p = await h.requestPermission({ mode: "read" });
      if (p !== "granted") continue;
      if (h.kind === "directory") {
        if (![...files.keys()].some((k) => k.startsWith(`/${h.name}/`))) await openFolderHandle(h);
        continue;
      }
      files.set(name, await h.getFile());
      picked.push(name);
    } catch (err) {
      console.warn(`${MODULE_ID} | пак ${name} не открылся`, err);
    }
  }
}

async function pickHandles(accept, multiple) {
  const types = [{ description: "Пак Dungeondraft", accept: { "application/octet-stream": accept.split(",") } }];
  try {
    return await window.showOpenFilePicker({ multiple, types });
  } catch (err) {
    // Длинное расширение браузер может не принять в фильтр — тогда без фильтра.
    if (err.name === "TypeError") return window.showOpenFilePicker({ multiple });
    throw err;
  }
}

function pick(accept, multiple) {
  if (fsaUsable()) {
    pickHandles(accept, multiple)
      .then(async (handles) => {
        for (const h of handles) {
          const f = await h.getFile();
          files.set(f.name, f);
          picked.push(f.name);
          keep(f.name, h).catch((err) => console.warn(`${MODULE_ID} | пак не запомнился`, err));
        }
      })
      .catch((err) => {
        if (err.name === "AbortError") return;
        if (err.name !== "NotAllowedError" && err.name !== "SecurityError") {
          console.error(`${MODULE_ID} | выбор пака`, err);
          return;
        }
        console.warn(`${MODULE_ID} | браузер не даёт читать файлы из нового окна выбора — дальше обычное окно`, err);
        fsaBlocked();
        // Пока жест пользователя ещё действует, сразу открываем обычное окно; иначе просим нажать ещё раз.
        if (navigator.userActivation?.isActive) pickInput(accept, multiple);
        else ui.notifications?.warn(tr("PickerPack"));
      });
    return;
  }
  pickInput(accept, multiple);
}

function pickInput(accept, multiple) {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = accept;
  input.multiple = multiple;
  input.addEventListener("change", () => {
    for (const f of input.files) {
      files.set(f.name, f);
      picked.push(f.name);
    }
  });
  input.click();
}

function readSync(name, offset, size) {
  const f = files.get(name);
  if (!f) throw new Error(`${name}: файл не выбран`);
  const url = URL.createObjectURL(f.slice(offset, offset + size));
  try {
    const x = new XMLHttpRequest();
    x.open("GET", url, false);
    x.overrideMimeType("text/plain; charset=x-user-defined");
    x.send();
    const s = x.responseText;
    const out = new Uint8Array(s.length);
    for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0xff;
    return out;
  } finally {
    URL.revokeObjectURL(url);
  }
}

// Своя папка картинок — выбранная в окне браузера папка с диска Мастера. Файлы
// ложатся в тот же список, что паки, под путём `/<папка>/<путь внутри>`: Rust
// читает их так же кусками, браузер так же раскрывает. Ручка папки, как у паков,
// помнится в IndexedDB (ключ `dir:<имя>`); где нового окна нет — обычное окно
// выбора папки, и её выбирают заново.
const IMAGE_EXTS = ["png", "jpg", "jpeg", "webp"];
const isImage = (name) => IMAGE_EXTS.includes(name.split(".").pop().toLowerCase());

async function walkDir(handle, prefix, out) {
  for await (const [name, h] of handle.entries()) {
    if (h.kind === "directory") await walkDir(h, `${prefix}/${name}`, out);
    else if (isImage(name)) out.push([`${prefix}/${name}`, await h.getFile()]);
  }
}

/** Папка выбрана: прежнюю своя папку убрать, файлы новой — в список. */
function takeFolder(root, entries) {
  for (const k of [...files.keys()]) if (k.startsWith("/")) files.delete(k);
  for (const [path, f] of entries) files.set(path, f);
  picked.push(`dir:/${root}`);
}

async function forgetFolders() {
  for (const [name] of await kept()) if (name.startsWith("dir:")) await unkeep(name);
}

async function openFolderHandle(h) {
  const entries = [];
  await walkDir(h, `/${h.name}`, entries);
  takeFolder(h.name, entries);
}

function pickFolder() {
  if (fsaUsable() && window.showDirectoryPicker) {
    window.showDirectoryPicker({ mode: "read" })
      .then(async (h) => {
        await openFolderHandle(h);
        await forgetFolders();
        keep(`dir:${h.name}`, h).catch((err) => console.warn(`${MODULE_ID} | папка не запомнилась`, err));
      })
      .catch((err) => {
        if (err.name === "AbortError") return;
        console.warn(`${MODULE_ID} | новое окно выбора папки не сработало — обычное`, err);
        if (err.name === "NotAllowedError" || err.name === "SecurityError") fsaBlocked();
        if (navigator.userActivation?.isActive) pickFolderInput();
        else ui.notifications?.warn(tr("PickerFolder"));
      });
    return;
  }
  pickFolderInput();
}

function pickFolderInput() {
  const input = document.createElement("input");
  input.type = "file";
  input.webkitdirectory = true;
  input.addEventListener("change", () => {
    const all = [...input.files];
    if (!all.length) return;
    const root = all[0].webkitRelativePath.split("/")[0];
    takeFolder(root, all.filter((f) => isImage(f.name)).map((f) => [`/${f.webkitRelativePath}`, f]));
  });
  input.click();
}

// Файлы редактора — настройки, автосейв, карты, объединённые объекты — лежат в
// данных Foundry, в папке `kartograf-editor`: переживают и закрытую вкладку, и
// другой браузер. Rust видит их как `/kartograf-editor/…` и работает синхронно
// (`plat::fs`): список и мелкие `.json` подгружаются до запуска редактора, крупное
// читается по запросу синхронным запросом, запись уходит на сервер в фоне — по
// одной за раз на файл, последняя версия побеждает. Удалить файл Foundry не даёт:
// удалённый остаётся пустым, а пустой считается несуществующим.
const DATA = "kartograf-editor";
const data = new Map(); // путь без «/» → байты; null — есть на сервере, ещё не прочитан
const uploads = new Map();
const madeDirs = new Set();

const dataPath = (p) => (p.startsWith(`/${DATA}/`) ? p.slice(1) : null);

// Foundry принимает файлы только знакомых видов (`CONST.UPLOADABLE_FILE_EXTENSIONS`),
// `.karta` среди них нет. Карта — JSON, на сервере она `<имя>.karta.json`; Rust
// видит прежнее имя.
const uploadable = (p) => p.includes(".") && p.split(".").pop().toLowerCase() in CONST.UPLOADABLE_FILE_EXTENSIONS;
const onServer = (p) => (uploadable(p) ? p : `${p}.json`);
function fromServer(p) {
  const inner = p.endsWith(".json") ? p.slice(0, -5) : null;
  return inner && inner.split("/").pop().includes(".") && !uploadable(inner) ? inner : p;
}
const urlOf = (p) => `${foundry.utils.getRoute(onServer(p).split("/").map(encodeURIComponent).join("/"))}?t=${Date.now()}`;

function fetchSync(path) {
  const x = new XMLHttpRequest();
  x.open("GET", urlOf(path), false);
  x.overrideMimeType("text/plain; charset=x-user-defined");
  x.send();
  if (x.status !== 200) return new Uint8Array(0);
  const s = x.responseText;
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0xff;
  return out;
}

// ----- сеть для «Местности по координатам» -----
// Сборка места в wasm идёт одним куском на главном потоке, а сеть там — только
// синхронным запросом, который вешает окно. Поэтому всё, что ей заведомо нужно
// (выгрузка OSM, плитки снимка, слои), сперва качается здесь фоном, по шесть
// запросов разом, а сборка берёт готовое из `netCache`. Чего заранее не узнать
// (докачка неполных контуров), она тянет синхронно.
const NET_PARALLEL = 6;
// Скачанное держится в памяти вкладки: повторная сборка того же места не ходит
// в сеть. Старое вытесняется — плитка ≈20 КБ, 600 штук ≈12 МБ.
const NET_KEEP = 600;
const netCache = new Map();
let netJob = { done: 0, total: 0 };

function netKeep(url, bytes) {
  netCache.delete(url);
  netCache.set(url, bytes);
  while (netCache.size > NET_KEEP) netCache.delete(netCache.keys().next().value);
}

function netPrefetch(urls) {
  const all = [...new Set(urls)];
  const todo = all.filter((u) => !netCache.has(u));
  const job = { done: all.length - todo.length, total: all.length };
  netJob = job;
  let next = 0;
  const worker = async () => {
    while (next < todo.length) {
      const url = todo[next++];
      try {
        const r = await fetch(url);
        // Отказ не держим: сборка спросит ещё раз и скажет, что не так.
        if (r.ok) netKeep(url, new Uint8Array(await r.arrayBuffer()));
      } catch (err) {
        console.warn(`${MODULE_ID} | не скачалось ${url}`, err);
      }
      job.done++;
    }
  };
  for (let k = 0; k < NET_PARALLEL; k++) worker();
}

// Плитки карты выбора места и поиск: по одному адресу, фоном, по восемь разом.
// Последнее спрошенное — первым: карту тащат, и нужны те плитки, что видны сейчас.
const GET_PARALLEL = 8;
const getQueue = [];
const gotList = [];
let getActive = 0;

function netGet(url) {
  getQueue.push(url);
  getPump();
}

function getPump() {
  while (getActive < GET_PARALLEL && getQueue.length) {
    const url = getQueue.pop();
    getActive++;
    fetch(url)
      .then(async (r) => {
        if (!r.ok) throw new Error(`${r.status}`);
        const bytes = new Uint8Array(await r.arrayBuffer());
        // Плитки снимка пригодятся и сборке места.
        if (url.includes("/World_Imagery/")) netKeep(url, bytes);
        gotList.push([url, bytes]);
      })
      .catch((err) => gotList.push([url, String(err?.message ?? err)]))
      .finally(() => {
        getActive--;
        getPump();
      });
  }
}

function netFetch(url) {
  const hit = netCache.get(url);
  if (hit) return hit;
  const x = new XMLHttpRequest();
  x.open("GET", url, false);
  x.overrideMimeType("text/plain; charset=x-user-defined");
  x.send();
  const s = x.responseText;
  if (x.status !== 200) throw new Error(`${x.status} ${s.slice(0, 200)}`.trim());
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0xff;
  netKeep(url, out);
  return out;
}

async function dataPreload() {
  const FP = foundry.applications.apps.FilePicker.implementation;
  const walk = async (dir) => {
    let r;
    try { r = await FP.browse("data", dir); } catch { return; }
    madeDirs.add(dir);
    for (const f of r.files) {
      const p = fromServer(decodeURIComponent(f));
      if (!data.has(p)) data.set(p, null);
    }
    for (const d of r.dirs) await walk(decodeURIComponent(d));
  };
  await walk(DATA);
  // Настройки и описания копий автосейва нужны редактору сразу при запуске.
  await Promise.all([...data.entries()].filter(([p, b]) => b === null && p.endsWith(".json")).map(async ([p]) => {
    try {
      const r = await fetch(urlOf(p));
      data.set(p, r.ok ? new Uint8Array(await r.arrayBuffer()) : new Uint8Array(0));
    } catch {
      data.set(p, new Uint8Array(0));
    }
  }));
}

function dataGet(p) {
  if (!data.has(p)) return null;
  let b = data.get(p);
  if (b === null) { b = fetchSync(p); data.set(p, b); }
  return b.length ? b : null;
}

async function upload(p, bytes) {
  const FP = foundry.applications.apps.FilePicker.implementation;
  const parts = onServer(p).split("/");
  const name = parts.pop();
  for (let i = 1; i <= parts.length; i++) {
    const d = parts.slice(0, i).join("/");
    if (madeDirs.has(d)) continue;
    try { await FP.createDirectory("data", d); } catch { /* уже есть */ }
    madeDirs.add(d);
  }
  const type = name.endsWith(".json") ? "application/json" : name.endsWith(".png") ? "image/png" : "application/octet-stream";
  // Отказ Foundry не бросает, а возвращает false, undefined или {} (сеть) — принятый файл всегда с `path`.
  const r = await FP.upload("data", parts.join("/"), new File([bytes], name, { type }), {}, { notify: false });
  if (!r?.path) throw new Error(r?.message ?? "Foundry не принял файл");
}

function dataPut(p, bytes) {
  data.set(p, bytes);
  const u = uploads.get(p) ?? { busy: false, again: false };
  uploads.set(p, u);
  u.again = true;
  if (u.busy) return;
  u.busy = true;
  (async () => {
    while (u.again) {
      u.again = false;
      try {
        await upload(p, data.get(p) ?? new Uint8Array(0));
      } catch (err) {
        console.error(`${MODULE_ID} | ${p} не записался`, err);
        ui.notifications?.error(tr("WriteFailed", { path: p }));
      }
    }
    u.busy = false;
  })();
}

/** Файл по пути Rust: из данных Foundry или из выбранной папки. */
function readAny(path) {
  const p = dataPath(path);
  if (p) return dataGet(p);
  const f = files.get(path);
  return f ? readSync(path, 0, f.size) : null;
}

function treeOf(dir) {
  const prefix = dir.endsWith("/") ? dir : `${dir}/`;
  const out = [];
  const p = dataPath(prefix);
  if (p !== null) {
    for (const [k, b] of data) if (k.startsWith(p) && (b === null || b.length)) out.push(`/${k}`);
  } else {
    for (const k of files.keys()) if (k.startsWith(prefix)) out.push(k);
  }
  return out;
}

// Замок окна для автосейва: живая вкладка раз в несколько секунд отмечается в
// localStorage. Копия, чья отметка давно не обновлялась, — от закрытой вкладки.
const ALIVE = `${MODULE_ID}.alive.`;
const ALIVE_EVERY = 5000;
const ALIVE_STALE = 20000;
const holding = new Map();

function hold(id) {
  const beat = () => { try { localStorage.setItem(ALIVE + id, String(Date.now())); } catch { /* без отметки — копию предложат вернуть */ } };
  beat();
  holding.set(id, setInterval(beat, ALIVE_EVERY));
  // Отметки давно закрытых вкладок не копятся.
  try {
    for (let i = localStorage.length - 1; i >= 0; i--) {
      const k = localStorage.key(i);
      if (k?.startsWith(ALIVE) && Date.now() - Number(localStorage.getItem(k)) > 86400000) localStorage.removeItem(k);
    }
  } catch { /* нет хранилища */ }
}

function alive(id) {
  try { return Date.now() - Number(localStorage.getItem(ALIVE + id) ?? 0) < ALIVE_STALE; } catch { return false; }
}

function release(id) {
  clearInterval(holding.get(id));
  holding.delete(id);
  try { localStorage.removeItem(ALIVE + id); } catch { /* нет хранилища */ }
}

// Картинки из паков раскрывает браузер: `createImageBitmap` работает вне основного
// потока и быстрее декодера в wasm. Миниатюры библиотеки — вперёд крупных картинок
// карты, иначе на большой карте библиотека ждёт сотни раскрытий. Готовое забирает
// кадр редактора (`kartografTakeDecoded`).
const decodeQueue = { thumbs: [], full: [] };
const decoded = [];
let decoding = 0;
const DECODE_AT_ONCE = 6;

let blurs = null;
/** Умеет ли холст браузера размывать (`ctx.filter`). */
function canBlur() {
  if (blurs === null) {
    try {
      const g = new OffscreenCanvas(1, 1).getContext("2d");
      g.filter = "blur(2px)";
      blurs = g.filter === "blur(2px)";
    } catch {
      blurs = false;
    }
  }
  return blurs;
}

function pumpDecode() {
  while (decoding < DECODE_AT_ONCE) {
    const job = decodeQueue.thumbs.shift() ?? decodeQueue.full.shift();
    if (!job) return;
    decoding++;
    decodeOne(job).finally(() => { decoding--; pumpDecode(); });
  }
}

// Тень (`blur` > 0) — как `shadow_image` в Rust: силуэт картинки не крупнее `side`,
// чёрный, размытый, с полями 3r+1. Три прохода ящика радиуса r — это почти Гаусс
// с σ = √(r(r+1)). Вместо размера картинки отдаём [поле, ширина силуэта].
async function decodeOne({ key, thumb, name, offset, size, side, blur, ppcBase }) {
  try {
    const f = files.get(name);
    if (!f) throw new Error(`${name}: файл не выбран`);
    const bmp = await createImageBitmap(f.slice(offset, offset + size), { premultiplyAlpha: "none", colorSpaceConversion: "none" });
    const ow = bmp.width, oh = bmp.height;
    const k = Math.min(1, side / Math.max(ow, oh, 1));
    const w = Math.max(1, Math.round(ow * k)), h = Math.max(1, Math.round(oh * k));
    if (blur > 0) {
      const ppc = w / Math.max(ow / ppcBase, 1e-3);
      const r = Math.min(64, Math.max(1, Math.round((blur * ppc) / 2)));
      const pad = 3 * r + 1;
      const pw = w + 2 * pad, ph = h + 2 * pad;
      const canvas = new OffscreenCanvas(pw, ph);
      const g = canvas.getContext("2d", { willReadFrequently: true });
      g.filter = `brightness(0) blur(${Math.sqrt(r * (r + 1)).toFixed(2)}px)`;
      g.drawImage(bmp, pad, pad, w, h);
      bmp.close();
      decoded.push({ key, thumb, w: pw, h: ph, ow: pad, oh: w, data: g.getImageData(0, 0, pw, ph).data });
      return;
    }
    const canvas = new OffscreenCanvas(w, h);
    const g = canvas.getContext("2d", { willReadFrequently: true });
    g.imageSmoothingQuality = "high";
    g.drawImage(bmp, 0, 0, w, h);
    bmp.close();
    decoded.push({ key, thumb, w, h, ow, oh, data: g.getImageData(0, 0, w, h).data });
  } catch (err) {
    console.warn(`${MODULE_ID} | картинка не раскрылась: ${key}`, err);
    decoded.push({ key, thumb, data: null });
  }
}

// --- Марш между этажами в 3D Canvas ---------------------------------------------------------
// Лестницу маршем (у области перехода метка `stairs` из выгрузки) в 3D Canvas проходят ногами,
// без вопроса «Move Up?»: снизу фишка поднимается по ступеням и, дойдя до пола этажа выше,
// оказывается на его уровне; сверху, шагнув в проём над маршем, — на уровне ниже, на ступени под
// собой (3D Canvas не пускает фишку ниже пола показанного уровня, спуститься сама она не может).
// Без 3D Canvas — как в ядре: область спрашивает.

/** 3D Canvas рисует сцену у этого клиента. */
function walking3d() {
  return !!game.Levels3DPreview?._active;
}

/** В сцене есть марш из выгрузки Картографа. */
function stairsScene(scene) {
  return !!scene?.regions?.some((r) => r.getFlag(MODULE_ID, "stairs"));
}

/** Фишка на марше: в его области, то есть и в проёме над ним. */
function onStairs(doc) {
  return [...(doc.regions ?? [])].some((r) => r.getFlag(MODULE_ID, "stairs"));
}

/** Уровень, на полу которого стоит высота `elevation`: самый высокий с низом не выше её. */
function levelAt(scene, elevation) {
  let best = null;
  for (const l of scene.levels ?? []) {
    const bottom = l.elevation?.bottom;
    if (!Number.isFinite(bottom) || bottom > elevation + 0.01) continue;
    if (!best || bottom > best.elevation.bottom) best = l;
  }
  return best;
}

/** Высота земли 3D Canvas под фишкой (луч вниз от её макушки); не нашлось — нет. */
function groundUnder(doc) {
  const L = game.Levels3DPreview;
  const c = doc.getCenterPoint?.(doc._source) ?? doc.object?.center;
  if (!L?.interactionManager || !c) return null;
  const hit = L.interactionManager.computeSightCollision({ x: c.x, y: c.y, z: doc._source.elevation + 1 }, { x: c.x, y: c.y, z: -100000 }, "move");
  if (!hit) return null;
  const d = canvas.scene.dimensions;
  return Math.round(((hit.y * L.factor) / (d.size / d.distance)) * 100) / 100;
}

/** Перевести фишку на уровень `to` на высоту `elevation`, когда её шаг доиграл; Мастеру — и вид
 * (ему ядро вид не переключает, как у области «Сменить уровень»). */
async function toLevel(doc, to, elevation) {
  const from = doc._source.level;
  await doc.object?.movementAnimationPromise;
  if (doc._source.level !== from) return;
  await doc.move({ elevation, level: to.id, action: doc.movementAction }, { animate: false, constrainOptions: { ignoreWalls: true } });
  const scene = doc.parent;
  if (game.user.isGM && scene.isView && canvas.level?.id === from && doc._source.level === to.id) await scene.view({ level: to.id, controlledTokens: [doc.id] });
}

/** Области перехода над маршем в 3D Canvas не спрашивают: обработчик ядра берётся из `events`
 * поведения в момент события, его и обернуть. Сверху вход в проём — спуск на уровень ниже. */
function quietStairs() {
  const cls = CONFIG.RegionBehavior?.dataModels?.changeLevel;
  const IN = CONST.REGION_EVENTS?.TOKEN_MOVE_IN;
  const orig = cls?.events?.[IN];
  if (!orig || orig.kartografStairs) return;
  const wrapped = async function (event) {
    if (!walking3d() || !this.region?.getFlag(MODULE_ID, "stairs")) return orig.call(this, event);
    const doc = event.data?.token;
    if (!event.user?.isSelf || !doc) return;
    const scene = doc.parent;
    const here = scene.levels.get(doc._source.level);
    const bottom = here?.elevation?.bottom;
    if (!Number.isFinite(bottom)) return;
    const lower = [...scene.levels].filter((l) => Number.isFinite(l.elevation?.bottom) && l.elevation.bottom < bottom && (!this.region.levels?.size || this.region.levels.has(l.id))).sort((a, b) => b.elevation.bottom - a.elevation.bottom)[0];
    // Снизу — подъём ногами: уровень сменит `followStairs`, когда ступни дойдут до пола наверху.
    if (!lower) return;
    // Как ядро: шаг — на паузу, иначе он, доигрывая, вернёт фишку на её уровень.
    doc.pauseMovement?.();
    const ground = groundUnder(doc);
    await toLevel(doc, lower, ground !== null && ground < bottom ? ground : doc._source.elevation);
  };
  wrapped.kartografStairs = true;
  cls.events[IN] = wrapped;
}

/** Фишка, которую подвинул этот клиент, поднялась по маршу до пола этажа выше — на его уровень
 * (после хода: посреди него ядро смену уровня отбрасывает). */
function followStairs(doc, movement, operation, user) {
  if (!user?.isSelf || movement?.pending?.waypoints?.length || !walking3d()) return;
  const scene = doc.parent;
  if (!stairsScene(scene)) return;
  // На самом марше (в проёме над ним) — ещё не наверху: сверху сюда входят, спускаясь.
  if (onStairs(doc)) return;
  // Высота — конечная: `doc.elevation` ещё едет вслед за шагом, и этаж менялся бы на шаг позже.
  const feet = doc._source.elevation;
  const to = levelAt(scene, feet);
  const here = scene.levels.get(doc._source.level);
  if (!to || !here || to.elevation.bottom <= here.elevation.bottom) return;
  toLevel(doc, to, feet).catch((err) => console.warn(`${MODULE_ID} | уровень по маршу`, err));
}

/** dnd5e проверяет падение сразу после хода, а этаж меняется, когда шаг доиграл: сойдя с марша,
 * фишка уже на высоте верхнего пола, но ещё на нижнем этаже — и над ней мелькало «Falling». В сценах
 * с маршем такая проверка ждёт смены этажа. Сменился или фишка пошла дальше — новый ход проверят
 * отдельно; нет — фишка и правда висит, система решает по тому же ходу. На самом марше ждать нечего. */
function calmStairs() {
  const proto = CONFIG.Token?.documentClass?.prototype;
  const orig = proto?.updateFalling;
  if (typeof orig !== "function" || orig.kartografStairs) return;
  const wrapped = async function (movement) {
    const scene = this.parent, from = this._source.level;
    const here = scene?.levels?.get(from), to = stairsScene(scene) ? levelAt(scene, this._source.elevation) : null;
    if (!here || !to || to.elevation.bottom <= here.elevation.bottom || onStairs(this)) return orig.call(this, movement);
    const step = this.movement?.id;
    await this.object?.movementAnimationPromise;
    for (let i = 0; i < 20 && this._source.level === from; i++) await new Promise((done) => setTimeout(done, 50));
    if (this._source.level === from && this.movement?.id === step) return orig.call(this, movement);
  };
  wrapped.kartografStairs = true;
  proto.updateFalling = wrapped;
}

for (const hook of ["init", "ready"]) {
  Hooks.once(hook, quietStairs);
  Hooks.once(hook, calmStairs);
}
Hooks.on("moveToken", followStairs);

// --- Плоские вещи в 3D Canvas ----------------------------------------------------------------
// Вещь без своей 3D-модели 3D Canvas кладёт картинкой ровно на высоту пола, а вещи друг на друге —
// все на одну: пол и нижняя вещь просвечивают сквозь верхнюю клочьями. Высотой их не развести (в 2D
// вещь выше нуля легла бы поверх фишек), поэтому порядок — сдвигом глубины: вещь ближе пола, а
// лежащая на другой — ближе её. Вещь на дне ямы (метка `sunk` из выгрузки, футы) в 2D тоже на
// нуле — ниже она пропала бы под картинкой этажа, — а в 3D ложится на дно.

/** Порядок плоских вещей `items` ({elevation, sort, x, y, w, h} — середина и полурамка): слой 1 —
 * на полу, у лежащей на другой той же высоты — на один выше. */
export function flatLayers(items) {
  const order = items.map((_, i) => i).sort((a, b) => items[a].sort - items[b].sort || a - b);
  const layer = new Array(items.length).fill(1);
  order.forEach((i, k) => {
    const a = items[i];
    for (let q = 0; q < k; q++) {
      const j = order[q], b = items[j];
      if (layer[j] < layer[i] || a.elevation !== b.elevation) continue;
      if (Math.abs(a.x - b.x) < a.w + b.w && Math.abs(a.y - b.y) < a.h + b.h) layer[i] = Math.min(layer[j] + 1, FLAT_LAYERS);
    }
  });
  return layer;
}
/** Больше слоёв в одной куче не бывает; без предела густые заросли вылезли бы сквозь стену. */
const FLAT_LAYERS = 24;

/** На сколько футов вещь ниже своей высоты: дно ямы. */
const sunk = (t) => Number(t.tile.document.flags?.[MODULE_ID]?.sunk) || 0;

/** Разложить плоские вещи сцены Картографа по слоям. `false` — часть тайлов ещё грузится. */
function layFlat() {
  const L = game.Levels3DPreview;
  if (!walking3d() || !canvas.scene?.flags?.[MODULE_ID]) return true;
  const all = Object.values(L.tiles ?? {});
  // Материал карты PBR у нескольких тайлов общий — такие не трогаем.
  const flat = all.filter((t) => t?.isPlane && !t._planePBR && t.mesh?.material);
  const layers = flatLayers(flat.map((t) => {
    const d = t.tile.document, a = (d.rotation * Math.PI) / 180;
    const [c, s] = [Math.abs(Math.cos(a)), Math.abs(Math.sin(a))], [w, h] = [Math.abs(d.width) / 2, Math.abs(d.height) / 2];
    return { elevation: d.elevation + sunk(t), sort: d.sort, x: t.center2d.x, y: t.center2d.y, w: w * c + h * s, h: w * s + h * c };
  }));
  const feet = canvas.dimensions.size / canvas.dimensions.distance / L.factor;
  flat.forEach((t, i) => {
    // Выделенный тайл 3D Canvas держит в своей повёрнутой группе: высота там другая. Опустим,
    // когда выделение снимут.
    if (t.mesh.parent === L.scene) t.mesh.position.y = t.center.y + sunk(t) * feet;
    const m = t.mesh.material, units = -8 * layers[i];
    if (m.polygonOffset && m.polygonOffsetUnits === units) return;
    Object.assign(m, { polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: units, needsUpdate: true });
  });
  return all.every((t) => t?._loaded);
}

let flatTimer = null;
/** Тайлы 3D Canvas грузятся после хука — разложить, когда готовы, и ещё раз, пока что-то едет. */
function layFlatSoon(tries = 40) {
  if (!walking3d()) return;
  clearTimeout(flatTimer);
  flatTimer = setTimeout(() => { if (!layFlat() && tries > 0) layFlatSoon(tries - 1); }, 250);
}
Hooks.on("3DCanvasSceneReady", () => layFlatSoon());
for (const hook of ["createTile", "updateTile", "deleteTile", "controlTile"]) Hooks.on(hook, () => layFlatSoon());

// --- Низ сцены: яма и этажи под этажом --------------------------------------------------------
// Самым низом 3D Canvas считает фон показанного этажа: кладёт на его высоту землю вокруг карты и не
// пускает ниже фишку. Дно ямы (метка `pit` сцены из выгрузки, футы) ниже фона — фишка висела бы над
// ямой, а в 2D фон закрыл бы стоящую на дне; поэтому у этажа с ямой фон опущен до дна. А под этажом,
// сквозь который видны нижние, земля легла бы крышкой на них: её стелет `createTable`, и на это
// время фон — на полу нижнего из видимых.

/** Высота фона показанного этажа: его пол, у нижнего этажа с ямой — её дно. */
function floorHeight() {
  const base = canvas.level?.elevation?.base ?? 0;
  const pit = Number(canvas.scene?.flags?.[MODULE_ID]?.pit) || 0;
  return base === 0 ? Math.min(0, pit) : base;
}

function lowerFloor() {
  const floor = canvas.primary?.background;
  if (!floor || !canvas.scene?.flags?.[MODULE_ID]?.pit) return;
  floor.elevation = floorHeight();
  canvas.primary.sortDirty = true;
}
Hooks.on("canvasReady", lowerFloor);

// Картинки земли у новой выгрузки зовутся так же, а Boundless держит прочитанные в памяти, пока открыта та же
// сцена: после обновления под новыми стенами оставалась бы прежняя земля. Забыть их — у каждого, кто смотрит.
let seenWorld = null;
export function freshWorld() {
  const scene = canvas.scene;
  if (!scene) return;
  const now = [scene, ...(scene.levels ?? [])].map((d) => d.flags?.[WORLD]?.manifestUrl ?? "").join("|");
  if (seenWorld?.id === scene.id && seenWorld.now !== now) globalThis.Boundless?.clearSceneCache?.();
  seenWorld = { id: scene.id, now };
}
Hooks.on("canvasInit", freshWorld);

// Погода Foundry — одна на сцену и идёт на каждом этаже: в руднике под посёлком валил снег. Ядро гасит её
// лишь под раскрытой крышей. Этаж, что целиком под полом верхнего и без улицы, выгрузка помечает
// (`indoors`), и слой погоды на нём не рисуется. Этаж сменили — холст собирается заново, и хук тоже.
export function weatherByFloor() {
  if (canvas.weather) canvas.weather.visible = !canvas.level?.flags?.[MODULE_ID]?.indoors;
}
Hooks.on("canvasReady", weatherByFloor);

// Общий свет Foundry — тоже один на сцену: под дневной улицей светло было и в пещере. Этажу со своим светом
// выгрузка пишет, горит ли на нём общий (`light`); насколько там темно — её область «Свет этажа». Ядро
// настраивает свет заново при каждой смене тьмы, этажа и настроек сцены — и каждый раз зовёт этот хук.
export function lightByFloor() {
  const own = canvas.level?.flags?.[MODULE_ID]?.light;
  if (typeof own === "boolean") canvas.environment?.globalLightSource?.initialize({ disabled: !own });
}
Hooks.on("initializeCanvasEnvironment", lightByFloor);

Hooks.once("3DCanvasReady", (L) => {
  const lay = L?.createTable;
  if (typeof lay !== "function") return;
  // Землю могут застелить дважды подряд: высоту возвращает та постройка, что закончила последней.
  let laying = 0;
  L.createTable = async function (...args) {
    const scene = canvas.scene, floor = canvas.primary?.background;
    // Только сцена с моделью из выгрузки: без неё 3D Canvas нижних этажей и не рисует.
    const ours = scene?.flags?.[MODULE_ID] && scene.flags[CANVAS3D]?.renderBackground === false;
    const below = [...(canvas.level?.visibility?.levels ?? [])].map((id) => scene.levels.get(id)?.elevation?.base).filter(Number.isFinite);
    if (!ours || !floor || !below.length) return lay.apply(this, args);
    laying++;
    floor.elevation = Math.min(floor.elevation, ...below);
    try {
      return await lay.apply(this, args);
    } finally {
      const now = canvas.primary?.background;
      if (!--laying && now) now.elevation = floorHeight();
    }
  };
});

// --- Осмотр 🔥 Cinema в 3D Canvas -------------------------------------------------------------
// 🔥 Cinema ловит мышь на 2D-холсте, а 3D Canvas его прячет и ловит мышь своим. Мост — на холсте
// 3D Canvas: предмет с осмотром ищется лучом по его модели (флаг зоны `inspect.tile` из
// выгрузки; стена или пол ближе — загорожен), мимо моделей — точка пола под курсором. Дальше —
// открытый API 🔥 Cinema: наведение, осмотр, а подпись и плашка встают над верхом модели и идут
// за камерой. Подсветка — золотой контур зоны на полу: 2D-подсветки 🔥 Cinema в 3D не видно.

/** Что нужно мосту от 🔥 Cinema; чего-то нет (модуль старее) — в 3D осмотра нет, как и было. */
const LOOK_API = ["zoneAt", "zoneOf", "inspectZone", "hover", "setAnchor", "reposition", "closePlaque"];
const look = { el: null, on: false, hover: null, move: null, down: null, ray: null, ring: null, loop: 0 };

function lookApi() {
  const api = game.burnCinema?.inspect;
  return api && (api.apiVersion ?? 0) >= 1 && LOOK_API.every((k) => typeof api[k] === "function") ? api : null;
}

/** Футы над нулём сцены → высота 3D Canvas. */
function lookY(feet) {
  const d = canvas.scene.dimensions;
  return (feet * d.size) / (d.distance * game.Levels3DPreview.factor);
}

/** Модель предмета зоны в 3D Canvas (тайл из флага выгрузки), если видна. */
function lookModel(region) {
  const id = region.getFlag(MODULE_ID, "inspect")?.tile;
  const mesh = id ? game.Levels3DPreview?.tiles?.[id]?.mesh : null;
  return mesh?.visible === false ? null : mesh ?? null;
}

/** Точка 3D → экран; за камерой — далеко за краем (плашка уйдёт, а не закроется). */
function lookScreen(v) {
  const r = look.el.getBoundingClientRect();
  const p = v.clone().project(game.Levels3DPreview.camera);
  if (p.z > 1) return { x: -10000, y: -10000 };
  return { x: r.left + ((p.x + 1) / 2) * r.width, y: r.top + ((1 - p.y) / 2) * r.height };
}

/** Пол зоны: низ модели предмета, иначе пол показанного этажа. */
function lookFloor(region) {
  const T = game.Levels3DPreview.THREE;
  const mesh = lookModel(region);
  if (mesh) {
    const box = new T.Box3().setFromObject(mesh);
    if (!box.isEmpty()) return { box, y: box.min.y };
  }
  return { box: null, y: lookY(canvas.level?.elevation?.bottom ?? 0) };
}

/** Где на экране подпись и плашка зоны: над верхом модели, у места — над серединой на полу. */
function lookAnchor(region) {
  if (!look.on || !look.el) return null;
  const T = game.Levels3DPreview.THREE;
  const { box, y } = lookFloor(region);
  let top, bottom;
  if (box) {
    const c = box.getCenter(new T.Vector3());
    top = new T.Vector3(c.x, box.max.y, c.z);
    bottom = new T.Vector3(c.x, box.min.y, c.z);
  } else {
    const b = region.bounds;
    if (!b) return null;
    const f = game.Levels3DPreview.factor;
    top = bottom = new T.Vector3((b.x + b.width / 2) / f, y, (b.y + b.height / 2) / f);
  }
  return { top: lookScreen(top), bottom: lookScreen(bottom) };
}

/** Можно ли сейчас осматривать: слой фишек, мышь не тащит камеру или фишку, под ней не фишка.
 * `pressed` — нажатие: кнопка уже зажата, это не протяжка. */
function lookEligible(ev, pressed = false) {
  const im = game.Levels3DPreview?.interactionManager;
  if (!look.on || !canvas.ready || canvas.activeLayer !== canvas.tokens) return false;
  if ((ev.buttons && !pressed) || im?.draggable || im?._tokenDrag) return false;
  return im?.currentHover?.embeddedName !== "Token";
}

/** Зона под курсором и точка сцены: модель предмета лучом (если её не загораживает стена или
 * пол), иначе зона под точкой пола, которую видит 3D Canvas. */
function lookAt(ev) {
  const L = game.Levels3DPreview, api = lookApi(), T = L.THREE;
  const r = look.el.getBoundingClientRect();
  const ndc = new T.Vector2(((ev.clientX - r.left) / r.width) * 2 - 1, -((ev.clientY - r.top) / r.height) * 2 + 1);
  const ray = (look.ray ??= new T.Raycaster());
  ray.setFromCamera(ndc, L.camera);
  const floor = L.interactionManager.findMouseIntersect(ev);
  const near = floor?.intersectData?.distance ?? Infinity;
  let best = null;
  for (const region of canvas.scene.regions) {
    const mesh = lookModel(region);
    const hit = mesh && ray.intersectObject(mesh, true)[0];
    if (!hit || hit.distance > near + 1e-3 || (best && hit.distance >= best.distance)) continue;
    // С точкой 🔥 Cinema проверит и туман: игрок не осмотрит предмет, которого не видит.
    const point = { x: hit.point.x * L.factor, y: hit.point.z * L.factor };
    const zone = api.zoneOf(region, { point });
    if (zone) best = { zone, distance: hit.distance, point };
  }
  if (best) return best;
  if (!floor?.point) return null;
  const point = { x: floor.point.x * L.factor, y: floor.point.z * L.factor };
  const zone = api.zoneAt(point);
  return zone ? { zone, point } : null;
}

/** Золотой контур зоны на её полу (и заливка, чуть видная вокруг модели). */
function lookRing(zone) {
  const L = game.Levels3DPreview, T = L?.THREE;
  if (look.ring) {
    look.ring.parent?.remove(look.ring);
    look.ring.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); });
    look.ring = null;
  }
  if (!zone || !T) return;
  const y = lookFloor(zone.region).y + 0.002;
  const group = new T.Group();
  for (const poly of zone.region.polygons ?? []) {
    const pts = [];
    for (let i = 0; i + 1 < poly.points.length; i += 2) pts.push(new T.Vector3(poly.points[i] / L.factor, y, poly.points[i + 1] / L.factor));
    if (pts.length < 3) continue;
    const line = new T.LineLoop(new T.BufferGeometry().setFromPoints(pts), new T.LineBasicMaterial({ color: 0xffe2a0, transparent: true, depthTest: false }));
    // Плоская фигура лежит в XY: поворот на 90° вокруг X кладёт её на пол (y → z).
    const fill = new T.Mesh(new T.ShapeGeometry(new T.Shape(pts.map((p) => new T.Vector2(p.x, p.z)))), new T.MeshBasicMaterial({ color: 0xf3c76b, transparent: true, opacity: 0.12, depthWrite: false, side: T.DoubleSide }));
    fill.rotation.x = Math.PI / 2;
    fill.position.y = y;
    line.renderOrder = fill.renderOrder = 999;
    group.add(fill, line);
  }
  group.traverse((o) => Object.assign(o.userData, { noIntersect: true, ignoreHover: true, ignoreIntersect: true }));
  L.scene.add(group);
  look.ring = group;
}

function lookHover(zone) {
  if (zone?.behavior.id === look.hover?.behavior.id) return;
  look.hover = zone;
  lookApi()?.hover(zone, { element: look.el });
  lookRing(zone);
}

/** Раз в кадр: наведение по последнему движению мыши, плашка и подпись — за камерой, контур мерцает. */
function lookFrame() {
  look.loop = 0;
  if (!look.on) return;
  const api = lookApi();
  if (api && look.move) {
    const ev = look.move;
    look.move = null;
    lookHover(lookEligible(ev) ? lookAt(ev)?.zone ?? null : null);
  }
  api?.reposition();
  if (look.ring) {
    const a = 0.55 + 0.35 * Math.sin(performance.now() / 200);
    look.ring.traverse((o) => { if (o.material) o.material.opacity = o.isLine ? a : 0.12 * a; });
  }
  look.loop = requestAnimationFrame(lookFrame);
}

/** Нажатие: зона под ним — сразу, не дожидаясь кадра с наведением. */
function lookDown(ev) {
  if (ev.button !== 0 || !look.on || !lookApi()) return;
  look.down = { x: ev.clientX, y: ev.clientY, t: performance.now(), zone: lookEligible(ev, true) ? lookAt(ev)?.zone ?? null : null };
}

/** Щелчок (не протяжка камеры) по той же зоне, что под нажатием, — осмотр; мимо — закрыть плашку. */
function lookUp(ev) {
  const d = look.down;
  look.down = null;
  const api = lookApi();
  if (!look.on || !api || !d || ev.button !== 0) return;
  if (Math.hypot(ev.clientX - d.x, ev.clientY - d.y) > 6 || performance.now() - d.t > 700) return;
  const hit = lookEligible(ev) ? lookAt(ev) : null;
  if (!hit || !d.zone || hit.zone.behavior.id !== d.zone.behavior.id) return api.closePlaque();
  api.inspectZone(hit.zone, { point: hit.point, event: ev }).catch((err) => console.error(`${MODULE_ID} | осмотр в 3D`, err));
}

function lookMove(ev) {
  look.move = ev;
}

function lookLeave() {
  look.move = null;
  lookHover(null);
}

/** Мост включён, пока 3D Canvas рисует сцену и 🔥 Cinema умеет нужное; выключен — 🔥 Cinema
 * снова сам, по 2D-холсту. */
function lookSync() {
  const api = lookApi();
  const el = game.Levels3DPreview?.renderer?.domElement ?? null;
  const on = !!api && !!el && walking3d() && !!canvas.ready;
  if (el && el !== look.el) {
    for (const [type, fn] of [["pointermove", lookMove], ["pointerdown", lookDown], ["pointerup", lookUp], ["pointerleave", lookLeave]]) {
      look.el?.removeEventListener(type, fn);
      el.addEventListener(type, fn);
    }
    look.el = el;
  }
  lookHover(null);
  if (on === look.on) return;
  look.on = on;
  if (on) {
    api.setAnchor(lookAnchor);
    look.loop ||= requestAnimationFrame(lookFrame);
  } else {
    api?.setAnchor(null);
  }
}

Hooks.once("ready", lookSync);
Hooks.on("canvasReady", lookSync);
Hooks.on("3DCanvasSceneReady", lookSync);
// Хук зовут до того, как 3D Canvas откроется или закроется.
Hooks.on("3DCanvasToggleMode", () => setTimeout(lookSync, 0));
Hooks.on("canvasTearDown", () => {
  look.on = false;
  lookHover(null);
  lookApi()?.setAnchor(null);
});

Hooks.once("init", () => {
  window.kartografDecode = (key, thumb, name, offset, size, side, blur = 0, ppcBase = 256) => {
    if (blur > 0 && !canBlur()) return false;
    (thumb ? decodeQueue.thumbs : decodeQueue.full).push({ key, thumb, name, offset, size, side, blur, ppcBase });
    pumpDecode();
    return true;
  };
  window.kartografTakeDecoded = () => decoded.splice(0);
  window.kartografDecoding = () => decoding + decodeQueue.thumbs.length + decodeQueue.full.length;
  window.kartografPick = pick;
  window.kartografTakePicked = () => picked.splice(0);
  window.kartografFileSize = (name) => files.get(name)?.size;
  window.kartografReadSync = readSync;
  window.kartografPickFolder = pickFolder;
  window.kartografRead = readAny;
  window.kartografWrite = (path, bytes) => {
    const p = dataPath(path);
    if (!p) throw new Error(`${path}: писать можно только в данные редактора`);
    dataPut(p, bytes.slice());
  };
  window.kartografRemove = (path) => {
    const p = dataPath(path);
    if (p && data.has(p)) dataPut(p, new Uint8Array(0));
  };
  window.kartografExists = (path) => {
    const p = dataPath(path);
    return p ? data.has(p) && (data.get(p) === null || data.get(p).length > 0) : files.has(path);
  };
  window.kartografTree = treeOf;
  window.kartografFetch = netFetch;
  window.kartografNetPrefetch = netPrefetch;
  window.kartografNetState = () => [netJob.done, netJob.total];
  window.kartografGet = netGet;
  window.kartografGot = () => gotList.splice(0);
  window.kartografHold = hold;
  window.kartografAlive = alive;
  window.kartografRelease = release;
  game.settings.register(MODULE_ID, "lastScene", { scope: "world", config: false, type: String, default: "" });
  // Сундуки Item Piles, переведённые Gridventory раньше, уже закреплены (pinChests).
  game.settings.register(MODULE_ID, "chestsPinned", { scope: "world", config: false, type: Boolean, default: false });
  window.kartografLastScene = offerScene;
  window.kartografToScene = (files, update) => {
    toScene(files, update).catch((err) => { console.error(`${MODULE_ID} | на сцену`, err); ui.notifications.error(tr("SceneFailed")); });
  };
  // `takeFolder(имя, [[путь, File]…])` — своя папка без окна выбора (для проверок и макросов).
  // `importExport(путь к .json, id сцены | "")` — сцена из выгрузки без окна (для проверок и макросов).
  game.modules.get(MODULE_ID).api = { open, close, chests, chestsToTiles, rebuildWebs, rebuildSwitches, toggleLight, takeFolder, fromExport, importExport };
});

Hooks.on("canvasReady", rebuildWebs);
for (const h of ["createTile", "updateTile", "deleteTile"]) Hooks.on(h, () => setTimeout(rebuildWebs, 0));
Hooks.on("canvasReady", rebuildSwitches);
for (const h of ["createAmbientLight", "updateAmbientLight", "deleteAmbientLight"]) Hooks.on(h, () => setTimeout(rebuildSwitches, 0));
for (const h of ["sightRefresh", "canvasPan"]) Hooks.on(h, sightMoved);
Hooks.once("ready", () => {
  game.socket.on(SOCKET, (msg, userId) => {
    // Переключает один Мастер — активный, чтобы не дважды. Просить может тот, у кого эта сцена открыта.
    if (msg?.action !== "light" || game.user !== game.users.activeGM) return;
    if (game.users.get(userId)?.viewedScene !== msg.scene) return;
    toggleLight(msg.scene, msg.light);
  });
});

Hooks.on("renderSceneDirectory", (app, html) => {
  if (!game.user.isGM) return;
  const el = html instanceof HTMLElement ? html : html[0];
  if (el.querySelector(".kartograf-open")) return;
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "kartograf-open";
  btn.innerHTML = `<i class="fa-solid fa-map"></i> ${tr("Name")}`;
  btn.addEventListener("click", () => open());
  const imp = document.createElement("button");
  imp.type = "button";
  imp.className = "kartograf-import";
  imp.innerHTML = `<i class="fa-solid fa-file-import"></i> ${tr("FromExport")}`;
  imp.dataset.tooltip = tr("FromExportHint");
  imp.addEventListener("click", () => fromExport());
  const header = el.querySelector(".directory-header .header-actions") ?? el.querySelector(".directory-header") ?? el;
  header.append(btn, imp);
});
