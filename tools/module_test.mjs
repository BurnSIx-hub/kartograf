// Проверка обновления сцены модулем «🔥 Kartograf» без Foundry: node tools/module_test.mjs
// Настоящий `refresh` из foundry/scripts/main.js, а вместо ядра — заглушки ровно тех вызовов, что ему нужны.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const LIVE = "burn-living-map", OWN = "burn-kartograf";
const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
/** Как `foundry.utils.mergeObject` с `inplace: false`: вложенные объекты сливаются, прочее — поверх. */
function merge(a, b) {
  const out = clone(a);
  for (const [k, v] of Object.entries(b)) out[k] = plain(v) && plain(out[k]) ? merge(out[k], v) : clone(v);
  return out;
}

const hooks = {};
// Первый обработчик события: у сундуков он первый и есть.
globalThis.Hooks = { on: (name, f) => (hooks[name] ??= f), once() {} };
globalThis.CONFIG = {};
globalThis.foundry = {
  utils: { mergeObject: (a, b) => merge(a, b), deepClone: clone, randomID: () => "random" },
  grid: { SquareGrid: class { calculateDimensions() { return { x: 0, y: 0 }; } } },
};
globalThis.Scene = { implementation: { fromImport: async (s) => s, metadata: { preserveOnImport: ["_id"] } } };
/** Как ядро: без `clearOwnership: false` вложенное теряет автора и права. */
function fromCompendium(doc, { clearOwnership = true } = {}) {
  const wipe = (v) => {
    if (Array.isArray(v)) v.forEach(wipe);
    else if (plain(v)) { delete v.author; delete v.ownership; Object.values(v).forEach(wipe); }
    return v;
  };
  return clearOwnership ? wipe(clone(doc)) : clone(doc);
}
const warned = [];
globalThis.ui = { notifications: { warn: (m) => warned.push(m), info() {} } };
globalThis.game = { scenes: { fromCompendium }, i18n: { format: (k) => k }, modules: new Map(), user: { id: "gm", isGM: true } };
game.users = { activeGM: game.user };

const file = process.argv[2] ?? new URL("../foundry/scripts/main.js", import.meta.url);
const { toScene, refresh, weatherByFloor, lightByFloor, chests, chestsToTiles, sameLoot, rebase, rebaseWorld, settleWorld, dropBaked, freshWorld } = await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);

/** Сцена, что уже стоит в мире. */
function standing(data) {
  const src = { name: "Дом", weather: "", grid: { size: 100 }, regions: [], tokens: [], ...data };
  return { ...clone(src), regions: [], dimensions: { sceneX: 0, sceneY: 0 }, toObject: () => clone(src), async update(d, how) { this.now = clone(d); this.how = how; return this; } };
}
async function updated(old, fresh, worlds) {
  const doc = standing(old);
  await refresh(doc, { name: "Дом", weather: "", width: 1000, height: 1000, grid: { size: 100 }, regions: [], ...clone(fresh) }, worlds);
  return doc.now;
}

const memory = { weather: "", ambience: "town-1", clouds: null, cloudCover: null };
const twoFloors = { surfaces: { w: 2, h: 1, cells: "oo", levels: { a: { cells: "oo" }, b: { cells: "ss" } } }, shadows: { on: true, angle: 45 }, ambience: "town-1" };
const cases = {
  async "с карты ушли этаж и солнце — уходят и со сцены"() {
    for (const live of [memory, undefined]) {
      const now = await updated({ flags: { [OWN]: { live }, [LIVE]: twoFloors } }, { flags: { [OWN]: { live: memory }, [LIVE]: { surfaces: { w: 2, h: 1, cells: "rr" }, ambience: "town-1" } } });
      assert.deepEqual(now.flags[LIVE].surfaces, { w: 2, h: 1, cells: "rr" });
      assert.equal("shadows" in now.flags[LIVE], false);
    }
  },
  async "ямы сровняли, этаж убрали — прежнего рельефа на сцене нет"() {
    const both = { v: 1, src: "kartograf/x/x_1_relief.webp?v=1", levels: { a: { src: "kartograf/x/x_1_relief.webp?v=1" }, b: { src: "kartograf/x/x_2_relief.webp?v=1" } } };
    const one = { v: 1, src: "kartograf/x/x_relief.webp?v=2" };
    for (const came of [one, undefined]) {
      const now = await updated({ flags: { [OWN]: { live: memory }, [LIVE]: { relief: both, ambience: "town-1" } } }, { flags: { [OWN]: { live: memory }, [LIVE]: { ...(came && { relief: came }), ambience: "town-1" } } });
      assert.deepEqual(now.flags[LIVE].relief, came);
    }
  },
  async "на карте не осталось полов — шаги молчат"() {
    const now = await updated({ flags: { [OWN]: { live: memory }, [LIVE]: twoFloors } }, { flags: { [OWN]: { live: memory } } });
    assert.equal(now.flags[LIVE]?.surfaces, undefined);
    assert.equal(now.flags[LIVE]?.shadows, undefined);
  },
  async "новое солнце приходит целиком, без остатков прежнего"() {
    const now = await updated({ flags: { [LIVE]: { shadows: { on: true, angle: 45, old: 1 } } } }, { flags: { [LIVE]: { shadows: { on: true, angle: 90 } } } });
    assert.deepEqual(now.flags[LIVE].shadows, { on: true, angle: 90 });
  },
  async "настройки Мастера и других модулей остаются"() {
    const mine = { ...twoFloors, ambience: "tavern", weatherPower: 0.7, hour: 21, burrows: [{ x: 5, y: 6 }] };
    const now = await updated({ weather: "rain", flags: { [OWN]: { live: memory }, [LIVE]: mine, other: { keep: 1 } } }, { flags: { [OWN]: { live: memory }, [LIVE]: { ambience: "town-1", surfaces: twoFloors.surfaces } } });
    const f = now.flags[LIVE];
    assert.deepEqual([f.ambience, f.weatherPower, f.hour, f.burrows, now.weather, now.flags.other], ["tavern", 0.7, 21, [{ x: 5, y: 6 }], "rain", { keep: 1 }]);
    assert.deepEqual(f.surfaces, twoFloors.surfaces);
  },
  async "не тронутый Мастером звук места меняется вслед за картой"() {
    const now = await updated({ flags: { [OWN]: { live: memory }, [LIVE]: { ambience: "town-1" } } }, { weather: "snow", flags: { [OWN]: { live: memory }, [LIVE]: { ambience: "forest-winter" } } });
    assert.deepEqual([now.flags[LIVE].ambience, now.weather], ["forest-winter", "snow"]);
  },
  async "пустое, что записало окно сцены, — не выбор Мастера"() {
    const saved = { ambience: "", clouds: 0, cloudCover: 0.5 };
    const came = { ambience: "town-1", clouds: 0.6, cloudCover: 0.4 };
    // Память и прежняя, с `null`, и нынешняя, с начальными значениями.
    for (const live of [{ weather: "", ambience: null, clouds: null, cloudCover: null }, { weather: "", ...saved }]) {
      const now = await updated({ flags: { [OWN]: { live }, [LIVE]: saved } }, { flags: { [OWN]: { live: { weather: "", ...came } }, [LIVE]: came } });
      assert.deepEqual(now.flags[LIVE], came);
    }
    // А выключил то, что было на карте, — остаётся выключенным.
    const off = await updated({ flags: { [OWN]: { live: { weather: "", ...came } }, [LIVE]: saved } }, { flags: { [OWN]: { live: { weather: "", ...came } }, [LIVE]: came } });
    assert.deepEqual(off.flags[LIVE], saved);
  },
  async "погоды нет только на этаже с пометкой, и она возвращается"() {
    const weather = { visible: true };
    const on = (flags) => { globalThis.canvas = { weather, level: { flags } }; weatherByFloor(); return weather.visible; };
    assert.deepEqual([on({ [OWN]: { indoors: true } }), on({}), on({ [OWN]: { indoors: true } }), on(undefined)], [false, true, false, true]);
  },
  async "общий свет — свой у этажа с пометкой, у прочих — как настроило ядро"() {
    const set = (flags) => { const got = []; globalThis.canvas = { environment: { globalLightSource: { initialize: (d) => got.push(d) } }, level: { flags } }; lightByFloor(); return got; };
    assert.deepEqual([set({ [OWN]: { light: false } }), set({ [OWN]: { light: true } }), set({ [OWN]: {} }), set(undefined)], [[{ disabled: true }], [{ disabled: false }], [], []]);
  },
};

/** Документы внутри других: список с поиском по id, как у ядра. */
class Docs extends Array { get(id) { return this.find((d) => d.id === id); } }
const docs = (...list) => Docs.from(list);
/** Документ: `toObject` отдаёт его данные. */
const doc = (id, data) => ({ id, ...data, toObject() { return { _id: id, ...clone(data) }; } });

/** Сцена с двумя этажами под сундуки; `put` — какие уже стояли, `undefined` — ставил прежний модуль. */
function chestScene(put) {
  const L = "defaultLevel0000", U = "kartografLevel01";
  globalThis.CONST = { TOKEN_DISPLAY_MODES: {} };
  const tile = (id, x, y, lv = L) => doc(id, { x, y, width: 100, height: 100, elevation: lv === L ? 0 : 10, levels: [lv], texture: {}, flags: { [OWN]: { chest: {} } } });
  const scene = {
    id: "s", grid: { size: 100 }, dimensions: {}, flags: { [OWN]: put ? { chestsPut: put } : {} }, tokens: docs(), tiles: docs(), gone: [],
    levels: [{ id: L, elevation: { bottom: 0 }, flags: { [OWN]: { floor: 4 } } }, { id: U, elevation: { bottom: 10 }, flags: { [OWN]: { floor: 7 } } }],
    async updateEmbeddedDocuments(_, list) { for (const u of list) this.tokens.get(u._id).flags[OWN].chest = u[`flags.${OWN}.chest`]; },
    async deleteEmbeddedDocuments(_, ids) { this.gone.push(...ids); this.tiles = this.tiles.filter((t) => !ids.includes(t.id)); },
    async update(d) { this.flags[OWN].chestsPut = d[`flags.${OWN}.chestsPut`]; },
  };
  return { scene, made: [], tile, L, U };
}
/** Gridventory ставит хранилище тайлом, а содержимое держит в своём актёре. `spoil` портит то, что в него легло. */
function withGridventory(made, scene, spoil = (items) => items) {
  game.actors = docs();
  let n = 0;
  game.modules.set("gridventory", { active: true, api: { getStorageConfig: (k) => k.storage, createLootPile: async ({ position, elevation, tileOverrides, storage, items, currency, tokenOverrides }) => {
    assert.equal(tokenOverrides, undefined, "с ними вышел бы токен");
    const { levels, flags, ...rest } = tileOverrides, x = position.x + scene.grid.size / 2, y = position.y + scene.grid.size / 2, id = `new${n++}`;
    const own = { items: spoil(clone(items ?? [])), system: { currency: currency ?? {} }, flags: { gridventory: { storage } } };
    game.actors.push({ ...doc(`box-${id}`, own), async update(d) { Object.assign(this.flags.gridventory, d["flags.gridventory"]); } });
    scene.tiles.push({ ...doc(id, { ...rest, x, y, elevation, levels, flags: { ...flags, gridventory: { storageActorUuid: `Actor.box-${id}` } } }), async delete() { scene.tiles = scene.tiles.filter((t) => t !== this); } });
    made.push([x, levels?.[0]]);
    return { ok: true, data: { tileId: id } };
  } } });
}

/** Уровень сцены: `k` — по счёту снизу, `floor` — номер этажа карты (у прежних выгрузок его нет). */
const level = (k, floor, multi = true) => ({
  _id: k ? `kartografLevel${String(k).padStart(2, "0")}` : "defaultLevel0000",
  elevation: multi ? { bottom: k * 10, top: k * 10 + 9 } : { bottom: 0, top: 20 },
  flags: floor === undefined ? {} : { [OWN]: { floor } },
});
Object.assign(cases, {
  async "области Мастера и шаблоны остаются, свои — из выгрузки"() {
    const trap = { _id: "Abc123", name: "Ловушка", shapes: [], levels: [], elevation: { bottom: null, top: null }, behaviors: [{ type: "teleportToken" }] };
    const spell = { _id: "Def456", name: "Огненный шар", shapes: [], levels: [], elevation: { bottom: null, top: null }, behaviors: [], flags: { core: { MeasuredTemplate: true } } };
    const now = await updated({ regions: [{ _id: "krtrOLD", name: "Вода" }, trap, spell] }, { regions: [{ _id: "krtrNEW", name: "Вода" }] });
    assert.deepEqual(now.regions.map((r) => r._id), ["krtrNEW", "Abc123", "Def456"]);
    assert.deepEqual(now.regions[1], trap);
  },
  async "поведение выключенного модуля не роняет обновление"() {
    globalThis.CONFIG = { RegionBehavior: { dataModels: { teleportToken: {} } } };
    const now = await updated({ regions: [{ _id: "Abc123", behaviors: [{ type: "off.thing" }, { type: "teleportToken" }] }] }, {});
    globalThis.CONFIG = {};
    assert.deepEqual([now.regions[0].behaviors, warned.length], [[{ type: "teleportToken" }], 1]);
  },
  async "карта выросла, клетка другая — области едут и тянутся вслед"() {
    const shapes = [
      { type: "rectangle", x: 100, y: 200, width: 300, height: 100 },
      { type: "polygon", points: [0, 0, 100, 0, 100, 100], origin: { x: 50, y: 50 } },
      { type: "emanation", base: { type: "token", x: 100, y: 100, width: 2, height: 1 }, radius: 100 },
      { type: "grid", offsets: [{ i: 1, j: 2 }], origin: null },
    ];
    const now = await updated({ regions: [{ _id: "Abc123", shapes, levels: [], elevation: { bottom: null, top: null } }] }, { grid: { size: 50 }, flags: { [OWN]: { origin: [1, 2] } } });
    assert.deepEqual(now.regions[0].shapes, [
      { type: "rectangle", x: 100, y: 200, width: 150, height: 50 },
      { type: "polygon", points: [50, 100, 100, 100, 100, 150], origin: { x: 75, y: 125 } },
      { type: "emanation", base: { type: "token", x: 100, y: 150, width: 2, height: 1 }, radius: 50 },
      { type: "grid", offsets: [{ i: 3, j: 3 }], origin: null },
    ]);
  },
  async "под домом появился погреб — всё остаётся на своём этаже"() {
    const old = {
      levels: [level(0, undefined, false)],
      tokens: [{ _id: "t", level: "defaultLevel0000", elevation: 5, flags: { [OWN]: { chest: { level: "defaultLevel0000" } } } }],
      notes: [{ _id: "n", levels: [], elevation: 0 }], sounds: [{ _id: "s", levels: ["defaultLevel0000"], elevation: 0 }],
      regions: [{ _id: "Abc123", shapes: [], levels: [], elevation: { bottom: 0, top: null } }],
      // Сундук-контейнер остаётся с добычей, прочие тайлы — из выгрузки.
      tiles: [{ _id: "box", x: 1, y: 2, elevation: 0, levels: ["defaultLevel0000"], flags: { [OWN]: { chest: { level: "defaultLevel0000" } }, gridventory: { storageActorUuid: "Actor.b" } } }, { _id: "krtt1", levels: [] }],
      flags: { [LIVE]: { burrows: [{ x: 5, y: 6, level: "defaultLevel0000" }] } },
    };
    const now = await updated(old, { levels: [level(0, 1), level(1, 0)] });
    const up = "kartografLevel01";
    assert.deepEqual([now.tokens[0].level, now.tokens[0].elevation, now.tokens[0].flags[OWN].chest.level], [up, 15, up]);
    assert.deepEqual(now.tiles.map((t) => [t._id, t.elevation, t.levels, t.flags[OWN].chest.level]), [["box", 10, [up], up]]);
    assert.deepEqual([now.notes[0], now.sounds[0]], [{ _id: "n", levels: [up], elevation: 10 }, { _id: "s", levels: [up], elevation: 10 }]);
    assert.deepEqual([now.regions[0].levels, now.regions[0].elevation, now.flags[LIVE].burrows], [[up], { bottom: 10, top: null }, [{ x: 5, y: 6, level: up }]]);
  },
  async "хранилища Gridventory на сцене остаются, а предмет карты под ними не двоится"() {
    const L = "defaultLevel0000", at = (_id, x, more = {}) => ({ _id, x, y: 50, width: 100, height: 100, elevation: 0, levels: [L], texture: { src: "k/barrel.webp?v=1" }, ...more });
    const box = { flags: { gridventory: { storageActorUuid: "Actor.b" } } }, chest = { flags: { [OWN]: { chest: {} } } };
    // Брошенное игроком; бочка карты, из которой Мастер сделал хранилище; тайл Мастера без хранилища — как и раньше, уходит.
    const mine = [at("pile", 900, box), at("krttA", 100, box), at("own", 700)];
    // Бочка — на том же месте; её прежний номер достался другому предмету; вторая бочка, сундук и этаж выше — свои.
    const came = [at("krttZ", 110, { texture: { src: "k/barrel.webp?v=2" } }), at("krttA", 300), at("krttC", 100, chest), at("krttU", 100, { levels: ["kartografLevel01"] }), at("krttD", 100, { texture: { src: "k/lamp.webp" } })];
    const now = await updated({ levels: [level(0, 0), level(1, 1)], tiles: mine }, { levels: [level(0, 0), level(1, 1)], tiles: came });
    assert.deepEqual(now.tiles.map((t) => [t._id, t.x]), [["krttrandom", 300], ["krttC", 100], ["krttU", 100], ["krttD", 100], ["pile", 900], ["krttA", 100]]);
    // Одноэтажная карта: этаж в файле не назван.
    const flat = await updated({ tiles: mine }, { tiles: [{ ...came[0], levels: undefined }] });
    assert.deepEqual(flat.tiles.map((t) => t._id), ["pile", "krttA"]);
    // Открытому хранилищу Gridventory сменил картинку. Осмотр бочки — теперь на хранилище, а лампы — на её новом номере.
    const open = [at("krttA", 100, { ...box, texture: { src: "k/open.webp" } })], look = (_id, tile) => ({ _id, levels: [], shapes: [], flags: { [OWN]: { inspect: { prop: 1, tile } } } });
    assert.deepEqual((await updated({ tiles: open }, { tiles: [at("krttA", 100)] })).tiles.map((t) => t._id), ["krttA"]);
    const seen = await updated({ tiles: mine }, { tiles: [came[0], at("krttA", 300)], regions: [look("krtr1", "krttZ"), look("krtr2", "krttA"), look("krtr3", "krttQ"), { _id: "krtr4", levels: [], shapes: [] }] });
    assert.deepEqual(seen.regions.map((r) => r.flags?.[OWN].inspect.tile), ["krttA", "krttrandom", "krttQ", undefined]);
    // И в мире Boundless, где свои тайлы карты — в манифестах.
    const flags = { boundless: { enabled: true, manifestUrl: "k/a.json" } };
    const world = await updated({ levels: [level(0, 0)], tiles: mine, flags }, { levels: [level(0, 0)], flags });
    assert.deepEqual(world.tiles.map((t) => t._id), ["pile", "krttA", "own"]);
  },
  async "пока сцена обновлялась, игрок бросил вещь и поднял другую — так и остаётся"() {
    const L = "defaultLevel0000", pile = (_id, x) => ({ _id, x, y: 50, width: 50, height: 50, elevation: 0, levels: [L], flags: { gridventory: { storageActorUuid: `Actor.${_id}` } } });
    const tiles = [pile("taken", 100), pile("stays", 300)], doc = standing({}), scene = Scene.implementation, was = scene.fromImport;
    doc.toObject = () => clone({ name: "Дом", weather: "", grid: { size: 100 }, regions: [], tokens: [], levels: [level(0, undefined, false)], tiles });
    // Своя картинка Мастера без хранилища уходит и теперь.
    scene.fromImport = async (s) => (tiles.splice(0, 1), tiles.push(pile("thrown", 500), { _id: "own", x: 1, y: 1 }), s);
    await refresh(doc, { name: "Дом", weather: "", width: 1000, height: 1000, grid: { size: 50 }, regions: [], levels: [level(0, 1), level(1, 0)], tiles: [{ _id: "krttA", x: 0, y: 0 }], flags: { [OWN]: { origin: [1, 0] } } });
    scene.fromImport = was;
    assert.equal(doc.how[OWN], true, "сундуки после своего обновления разбирает `chests`, а не `updateScene`");
    const up = ["kartografLevel01"];
    assert.deepEqual(doc.now.tiles.map((t) => [t._id, t.x, t.width, t.elevation, t.levels]), [["krttA", 0, undefined, undefined, undefined], ["stays", 200, 25, 10, up], ["thrown", 300, 25, 10, up]]);
  },
  async "картинка рельефа уходит в Foundry как есть, а прочие сжимаются"() {
    const sent = {}, bytes = new Uint8Array(100);
    foundry.applications = { apps: { FilePicker: { implementation: { createDirectory: async () => {}, upload: async (_, dir, f) => { sent[f.name] = f.size; return { path: `${dir}/${f.name}` }; } } } } };
    globalThis.createImageBitmap = async () => ({ width: 1, height: 1, close() {} });
    globalThis.OffscreenCanvas = class { getContext() { return { drawImage() {} }; } async convertToBlob({ type }) { return new Blob([new Uint8Array(10)], { type }); } };
    await toScene(["x.webp", "x_1_relief.webp", "x_boundless_relief.webp", "x.ogg"].map((n) => ({ path: `kartograf/x/${n}`, bytes })), false);
    assert.deepEqual(sent, { "x.webp": 10, "x_1_relief.webp": 100, "x_boundless_relief.webp": 100, "x.ogg": 100 });
  },
  async "этажа больше нет — фишка на ближайшем, а прочие не тронуты"() {
    const old = { levels: [level(0, 0), level(1, 1), level(2, 2)], tokens: [{ _id: "a", level: "kartografLevel02", elevation: 20 }, { _id: "b", level: "defaultLevel0000", elevation: 0 }] };
    const now = await updated(old, { levels: [level(0, 0), level(1, 1)] });
    assert.deepEqual(now.tokens, [{ _id: "a", level: "kartografLevel01", elevation: 10 }, { _id: "b", level: "defaultLevel0000", elevation: 0 }]);
    // Осталась одна комната без уровней (мир Boundless): всё — на ней.
    const flat = await updated(old, { levels: undefined });
    assert.deepEqual(flat.tokens.map((t) => [t.level, t.elevation]), [["defaultLevel0000", 0], ["defaultLevel0000", 0]]);
  },
  async "область через несколько этажей ужимается до оставшихся, а не пропадает"() {
    const L = ["defaultLevel0000", "kartografLevel01", "kartografLevel02"];
    /** Область `[низ, верх]` на этажах `on` после того, как из трёх этажей остались `floors`. */
    const after = async (floors, range, on = []) => {
      const region = { _id: "Abc123", shapes: [], levels: on.map((k) => L[k]), elevation: { bottom: range[0], top: range[1] } };
      const now = await updated({ levels: [level(0, 0), level(1, 1), level(2, 2)], regions: [region] }, { levels: floors.map((f, k) => level(k, f)) });
      const { levels, elevation: e } = now.regions[0];
      return [[e.bottom, e.top], levels.map((id) => L.indexOf(id))];
    };
    // Верхний убран: потолок первого этажа — его, а не следующего.
    assert.deepEqual(await after([0], [0, 10]), [[0, 10], []]);
    assert.deepEqual(await after([0], [5, 10]), [[5, 10], []]);
    assert.deepEqual(await after([0, 1], [5, 24]), [[5, 19], []]);
    // Средний убран.
    assert.deepEqual(await after([0, 2], [5, 14], [0, 1]), [[5, 9], [0]]);
    assert.deepEqual(await after([0, 2], [12, 25], [1, 2]), [[10, 15], [1]]);
    assert.deepEqual(await after([0, 2], [0, 29]), [[0, 19], []]);
    assert.deepEqual(await after([0, 2], [12, 15]), [[2, 5], []]);
    // Нижний убран, а между прочими встал новый.
    assert.deepEqual(await after([1, 3, 2], [5, 25]), [[0, 25], []]);
    // Без края — без края.
    assert.deepEqual(await after([0, 2], [12, null], [1, 2]), [[10, null], [1]]);
    assert.deepEqual(await after([0], [null, 14]), [[null, 9], []]);
    assert.deepEqual(await after([0], [null, null], [0, 1, 2]), [[null, null], [0]]);
  },
  async "этажи те же — ничего не сдвинулось"() {
    const token = { _id: "a", level: "kartografLevel01", elevation: 12 };
    for (const was of [[level(0), level(1)], [level(0, 0), level(1, 1)]]) {
      const now = await updated({ levels: was, tokens: [token], notes: [{ _id: "n", levels: [], elevation: 0 }] }, { levels: [level(0, 0), level(1, 1)] });
      assert.deepEqual([now.tokens[0], now.notes[0]], [token, { _id: "n", levels: [], elevation: 0 }]);
    }
  },
  async "автор рисунка и права на фишку остаются"() {
    const now = await updated({ drawings: [{ _id: "d", author: "игрок" }], tokens: [{ _id: "t", delta: { ownership: { игрок: 3 } } }] }, {});
    assert.deepEqual([now.drawings[0].author, now.tokens[0].delta.ownership], ["игрок", { игрок: 3 }]);
  },
  async "без 3D-модели 3D Canvas снова рисует сцену сам"() {
    const D3 = "levels-3d-preview", hidden = { showSceneWalls: false, showSceneDoors: false, renderBackground: false };
    const old = { tiles: [{ _id: "krtmX" }], flags: { [OWN]: { pit: true }, [D3]: { ...hidden, mapEdge: "none", mine: 1 } } };
    assert.deepEqual((await updated(old, { tiles: [], flags: { [OWN]: {} } })).flags[D3], { mine: 1 });
    assert.deepEqual((await updated(old, { tiles: [{ _id: "krtmX" }], flags: { [OWN]: { pit: true }, [D3]: { ...hidden, mapEdge: "none" } } })).flags[D3], { ...hidden, mapEdge: "none", mine: 1 });
    // Моделей Картографа не было — выбор Мастера.
    assert.deepEqual((await updated({ tiles: [], flags: { [D3]: hidden } }, { tiles: [] })).flags[D3], hidden);
  },
  "перенесённая выгрузка: пути моделей тоже переписаны"() {
    const scene = { levels: [{ background: { src: "a/b/x.webp?v=1" } }], tiles: [{ flags: { m: { model3d: "a/b/x_3d.glb" } } }], flags: { [LIVE]: { relief: { v: 1, src: "a/b/x_relief.webp?v=1", levels: { a: { src: "a/b/x_relief.webp?v=1" } } } } } };
    rebase(scene, "kartograf/x");
    assert.deepEqual(scene.flags[LIVE].relief, { v: 1, src: "kartograf/x/x_relief.webp?v=1", levels: { a: { src: "kartograf/x/x_relief.webp?v=1" } } });
    assert.deepEqual([scene.levels[0].background.src, scene.tiles[0].flags.m.model3d], ["kartograf/x/x.webp?v=1", "kartograf/x/x_3d.glb"]);
  },
  async "мир Boundless: этажи с манифестами остаются, правки по номерам — нет"() {
    const W = "boundless", url = (k) => ({ [W]: { manifestUrl: `k/a_${k}.json` } });
    const was = { [W]: { enabled: true, manifestUrl: "k/a_0.json", fog: 1, tileEdits: { defaultLevel0000: { "t:3": null } }, doorStates: { d: 1 } } };
    const now = await updated({ flags: was }, { flags: { [W]: { enabled: true, manifestUrl: "k/b.json" } }, levels: [{ ...level(0, 0), flags: url(0) }, { ...level(1, 1), flags: url(1) }] });
    assert.deepEqual([now._stats.coreVersion, now.levels.map((l) => l.flags[W].manifestUrl)], ["14.355", ["k/a_0.json", "k/a_1.json"]]);
    assert.deepEqual(now.flags[W], { enabled: true, manifestUrl: "k/b.json", fog: 1 });
    // Этаж один, и в файле его нет вовсе: без него ядро оставило бы сцену без этажей.
    const one = await updated({ flags: was }, { flags: { [W]: { enabled: true, manifestUrl: "k/b.json" } } });
    assert.deepEqual([one._stats.coreVersion, one.levels.map((l) => l._id)], ["14.355", ["defaultLevel0000"]]);
    // Версию файла и обычную сцену не трогаем.
    assert.equal((await updated({}, { flags: { [W]: {} }, _stats: { coreVersion: "14.400" } }))._stats.coreVersion, "14.400");
    assert.equal((await updated({}, {}))._stats, undefined);
  },
  "мир Boundless перенесли: пути в манифесте — под новую папку"() {
    const world = (d) => ({ pyramidBaseUrl: `${d}x_pyramid`, foregroundPyramidBaseUrl: `${d}x_walls`, roofMaskUrl: `${d}x_roofmask.webp`, overlays: { 0: { roof: `${d}r.webp?v=1` } }, sectors: { "0_0": { w: [[1, 2]], s: [[5, 5, 20, `${d}fire.ogg`]] } } });
    const there = world("new/x/");
    there.tiles = [{ src: "kartograf/assets/box.webp" }];
    const m = { ...world("old/x/"), tiles: [{ src: "kartograf/assets/box.webp" }] };
    assert.equal(rebaseWorld(m, "new/x"), true);
    assert.deepEqual(m, there);
    assert.equal(rebaseWorld(m, "new/x"), false, "второй раз не переписывается");
    // Выгрузка вне данных Foundry: пути без папки, общие картинки — рядом.
    const loose = { ...world(""), tiles: [{ src: "../assets/box.webp" }] };
    rebaseWorld(loose, "new/x");
    assert.deepEqual(loose, { ...world("new/x/"), tiles: [{ src: "new/assets/box.webp" }] });
    const scene = { flags: { boundless: { manifestUrl: "old/x/x.json" }, m: { sound: "old/x/a.ogg" } }, levels: [{ background: { color: "#000000" } }] };
    rebase(scene, "new/x");
    assert.equal(scene.flags.m.sound, "new/x/a.ogg");
  },
  async "убранный Мастером сундук не возвращается, пока он на том же месте карты"() {
    const { scene, made, tile, L, U } = chestScene([]);
    const list = () => scene.flags[OWN].chestsPut;
    // Сцену обновили: картинки сундуков — снова с карты, контейнеры — прежние.
    const fresh = (...tiles) => { scene.tiles = docs(...scene.tiles.filter((t) => t.flags.gridventory), ...tiles); };
    const three = () => fresh(tile("A", 150, 150, U), tile("B", 150, 150), tile("C", 350, 150));
    three();
    // Без Gridventory сундук — картинка: его не ставили, и помнить нечего.
    game.modules.delete("gridventory");
    await chests(scene);
    assert.deepEqual([made.length, list()], [0, []]);
    withGridventory(made, scene);
    await chests(scene);
    assert.deepEqual([made.splice(0), list()], [[[150, L], [350, L], [150, U]], [[1.5, 1.5, 4], [3.5, 1.5, 4], [1.5, 1.5, 7]]]);
    assert.deepEqual([[...scene.tiles].map((t) => t.id), scene.tokens.length], [["new0", "new1", "new2"], 0], "картинок и токенов не осталось");
    // Убрали верхний и правый: над убранным, на том же месте другого этажа, — свой сундук, он стоит.
    scene.tiles = scene.tiles.filter((t) => t.x === 150 && t.levels[0] === L);
    three();
    await chests(scene);
    assert.deepEqual([made, list().length], [[], 3]);
    // Отменили удаление — и сундук снова просто стоит. С карты сундук убрали, а потом вернули — это новый.
    fresh(tile("A", 150, 150, U));
    await chests(scene);
    assert.deepEqual([made, list()], [[], [[1.5, 1.5, 7]]]);
    fresh(tile("C", 350, 150));
    await chests(scene);
    assert.deepEqual([made.splice(0), list()], [[[350, L]], [[3.5, 1.5, 4]]]);
    // Копия контейнера, что Мастер вставил рядом: Gridventory связь снял, место в метке — чужое. Это картинка.
    scene.tiles.push(doc("copy", { ...scene.tiles.at(-1).toObject(), x: 950, flags: { [OWN]: { chest: { level: L, at: [3.5, 1.5] } } } }));
    fresh(tile("C", 350, 150), scene.tiles.get("copy"));
    await chests(scene);
    assert.deepEqual([made, list(), !!scene.tiles.get("copy")], [[], [[3.5, 1.5, 4]], true]);
    // Не осталось ни одного — забыты все.
    fresh();
    await chests(scene);
    assert.deepEqual(list(), []);
    game.modules.delete("gridventory");
    // Память переживает обновление сцены.
    assert.deepEqual((await updated({ flags: { [OWN]: { chestsPut: [[1, 1, 0]] } } }, { flags: { [OWN]: {} } })).flags[OWN], { chestsPut: [[1, 1, 0]] });
  },
  async "сцену ставил прежний модуль — о сундуках, которых нет, спросит один раз"() {
    const asked = [];
    let answer;
    foundry.applications = { api: { DialogV2: { wait: async (d) => { asked.push(d.buttons.map((b) => b.action)); return answer; } } } };
    const run = async (reply, stand = true) => {
      answer = reply;
      const { scene, made, tile } = chestScene(undefined);
      withGridventory(made, scene);
      const fresh = () => scene.tiles.push(tile("A", 150, 150), tile("B", 350, 150));
      scene.tokens = docs({ id: "a", x: 100, y: 100, flags: { [OWN]: { chest: true } } }, ...(stand ? [] : [{ id: "b", x: 300, y: 100, flags: { [OWN]: { chest: true } } }]));
      fresh();
      asked.length = 0;
      await chests(scene);
      const first = [asked.length, made.splice(0).length, scene.flags[OWN].chestsPut?.length, scene.gone.splice(0).length];
      fresh();
      await chests(scene);
      return [first, [asked.length, made.length]];
    };
    assert.deepEqual(await run("put"), [[1, 1, 2, 2], [1, 0]], "поставить");
    assert.deepEqual(await run("skip"), [[1, 0, 2, 2], [1, 0]], "не ставить — и больше не спрашивать");
    assert.deepEqual(await run(null), [[1, 0, undefined, 2], [2, 0]], "окно закрыли — спросит снова");
    assert.deepEqual(await run("skip", false), [[0, 0, 2, 2], [0, 0]], "все на месте — и вопроса нет");
    game.modules.delete("gridventory");
  },
  async "сундук мира Boundless становится контейнером, а его картинка в сцене гаснет"() {
    const made = [], L = "defaultLevel0000", U = "kartografLevel01", asked = [];
    const box = (x, y) => ({ src: "k/chest.webp", x, y, w: 100, h: 50, rot: 90, elevation: 10, tint: "#ff0000", flags: { [OWN]: { chest: { open: "k/o.webp", empty: "k/e.webp" } } } });
    globalThis.fetch = async (url) => { asked.push(url); return { ok: true, json: async () => ({ tiles: url.startsWith("k/b") ? [{ src: "k/table.webp" }, box(100, 200), box(300, 200)] : [] }) }; };
    foundry.utils.getRoute = (p) => p;
    game.modules.set("gridventory", { active: true, api: { createLootPile: async (d) => { made.push(d); return { ok: true, data: { tileId: "new" } }; } } });
    game.actors = docs(doc("b", {}));
    const url = (u) => ({ boundless: { manifestUrl: u } });
    const scene = {
      id: "s", grid: { size: 100 }, dimensions: {}, tokens: docs(), flags: { boundless: { enabled: true, manifestUrl: "k/a.json?v=1" }, [OWN]: { chestsPut: [] } },
      levels: [{ id: L, elevation: { bottom: 0 }, flags: url("k/a.json?v=1") }, { id: U, elevation: { bottom: 10 }, flags: url("k/b.json?v=1") }],
      // Второй уже стоит контейнером: заново не ставится, а картинка под ним гаснет.
      tiles: docs({ id: "t", x: 0, y: 0, width: 100, height: 50, flags: { [OWN]: { chest: { level: U, at: [3.5, 2.25] } }, gridventory: { storageActorUuid: "Actor.b" } } }), updateEmbeddedDocuments: async () => {}, deleteEmbeddedDocuments: async () => { throw new Error("тайлов сцены нет"); },
      async update(d) { this.now = d; },
    };
    await chests(scene);
    assert.deepEqual([asked, made.length], [["k/a.json?v=1", "k/b.json?v=1"], 1]);
    const t = made[0].tileOverrides;
    // Место — середина картинки минус полклетки: так его читает Gridventory.
    assert.deepEqual([made[0].position, t.levels, made[0].elevation, t.rotation, t.width, t.height, t.texture.tint, made[0].storage.visuals.openImg], [{ x: 100, y: 175 }, [U], 10, 90, 100, 50, "#ff0000", "k/o.webp"]);
    assert.deepEqual([t.flags[OWN].chest, made[0].tokenOverrides], [{ level: U, at: [1.5, 2.25] }, undefined]);
    assert.deepEqual(scene.now, { [`flags.boundless.tileEdits.${U}.t:1`]: null, [`flags.boundless.tileEdits.${U}.t:2`]: null, [`flags.${OWN}.chestsPut`]: [[1.5, 2.25, 1], [3.5, 2.25, 1]] });
    // Без Gridventory новый сундук остаётся картинкой, а стоящий контейнером — контейнером.
    game.modules.delete("gridventory");
    scene.now = null;
    await chests(scene);
    assert.deepEqual([made.length, scene.now], [1, { [`flags.boundless.tileEdits.${U}.t:2`]: null, [`flags.${OWN}.chestsPut`]: [[3.5, 2.25, 1]] }]);
  },
  async "передвинутый сундук не появляется второй раз"() {
    const made = [], changed = [], gone = [];
    game.actors = docs(doc("b", {}));
    game.modules.set("gridventory", { active: true, api: { createLootPile: async (d) => { made.push(d.position); return { ok: true, data: { tileId: "new" } }; } } });
    const chest = (at) => ({ [OWN]: { chest: { level: "defaultLevel0000", ...(at ? { at } : {}) } } });
    const tile = (id, x, y, flags = { [OWN]: { chest: {} } }) => doc(id, { x, y, width: 100, height: 100, elevation: 0, levels: ["defaultLevel0000"], texture: {}, flags });
    const box = { gridventory: { storageActorUuid: "Actor.b" } };
    await chests({
      id: "s", grid: { size: 100 }, dimensions: { sceneX: 0, sceneY: 0 }, flags: { [OWN]: { origin: [1, 0], chestsPut: [] } },
      // a — передвинут на место b, b — передвинут прочь, c — прежний, ещё токеном, места не помнит.
      tiles: docs(tile("A", 150, 150), tile("B", 350, 150), tile("C", 550, 150), tile("D", 750, 150), tile("a", 350, 150, { ...chest([0.5, 1.5]), ...box }), tile("b", 950, 950, { ...chest([2.5, 1.5]), ...box })),
      tokens: docs({ id: "c", x: 500, y: 100, flags: chest() }),
      updateEmbeddedDocuments: async (kind, u, how) => changed.push(kind, ...u, how), deleteEmbeddedDocuments: async (_, ids) => gone.push(...ids), async update() {},
    });
    game.modules.delete("gridventory");
    assert.deepEqual([made, gone], [[{ x: 700, y: 100 }], ["A", "B", "C", "D"]]);
    assert.deepEqual(changed, ["Token", { _id: "c", [`flags.${OWN}.chest`]: { level: "defaultLevel0000", at: [4.5, 1.5] } }, { isUndo: true }], "метку Ctrl+Z не снимет");
  },
  async "сундук-токен становится тайлом со всей добычей, а не вышло — остаётся токеном"() {
    const L = "defaultLevel0000", storage = { enabled: true, type: "container", closed: true, locked: true };
    const loot = [{ _id: "bag", name: "Мешок", system: { quantity: 1 } }, { _id: "gem", name: "Рубин", system: { quantity: 3, container: "bag" } }];
    const run = async ({ spoil, link = false, cfg = storage, sound = false, others = [] } = {}) => {
      const { scene, made } = chestScene([]);
      withGridventory(made, scene, spoil);
      const open = "modules/burn-kartograf/sounds/chest-open.mp3";
      scene.flags[LIVE] = { shadows: { on: true } };
      const own = doc("a1", { items: loot, system: { currency: { gp: 30, sp: 0 } }, flags: { [OWN]: { chest: true }, gridventory: { cols: 8, rows: 6 }, ...(sound && { "item-piles": { data: { openSound: open } } }) } });
      const base = { ...own, async delete() { game.actors = game.actors.filter((a) => a !== this); } };
      game.actors.push(base);
      const flags = sound ? { gridventory: { storage: { sounds: { open } } } } : { [OWN]: { chest: { level: L, at: [9.5, 9.5] } }, gridventory: { storage: {} } };
      const k = { ...doc("k", { x: 300, y: 100, width: 2, height: 1, rotation: 90, elevation: 0, level: L, hidden: true, actorId: "a1", actorLink: link, texture: { src: "k/closed.webp", scaleX: 1, scaleY: 1 }, flags }), uuid: "Scene.s.Token.k", documentName: "Token", actor: own, storage: cfg, async delete() { scene.tokens = scene.tokens.filter((t) => t !== this); } };
      scene.tokens.push(k);
      game.scenes = [{ tokens: others }, scene];
      const out = await chestsToTiles(scene);
      game.scenes = { fromCompendium };
      return { out, scene, tile: scene.tiles[0], box: game.actors.find((a) => a.id.startsWith("box")), base: game.actors.get("a1") };
    };
    const good = await run();
    assert.deepEqual([good.out, good.scene.tokens.length, good.scene.tiles.length], [{ done: 1, failed: 0 }, 0, 1]);
    const { x, y, width, height, rotation, hidden, levels, flags } = good.tile;
    assert.deepEqual({ x, y, width, height, rotation, hidden, levels }, { x: 400, y: 150, width: 200, height: 100, rotation: 90, hidden: true, levels: [L] });
    assert.deepEqual([flags[OWN].chest, flags[LIVE]], [{ level: L, at: [9.5, 9.5], from: "k" }, { shadow: 1 }], "место на карте — прежнее, хоть сундук и передвинут");
    assert.deepEqual([good.box.items, good.box.system.currency, good.box.flags.gridventory], [loot, { gp: 30, sp: 0 }, { storage, cols: 8, rows: 6 }]);
    assert.equal(good.base, undefined, "свой актёр прежнего сундука больше не нужен");
    // Без нашей метки, времён Item Piles: место — где стоит.
    assert.deepEqual((await run({ sound: true })).tile.flags[OWN].chest, { level: L, at: [4, 1.5], from: "k" });
    // Пропала вещь — новый тайл убран, прежний сундук цел.
    const error = console.error;
    console.error = () => {};
    const bad = await run({ spoil: (items) => items.slice(1) });
    console.error = error;
    assert.deepEqual([bad.out, bad.scene.tokens.length, bad.scene.tiles.length, !!bad.base], [{ done: 0, failed: 1 }, 1, 0, true]);
    // Связан со своим актёром — тоже сундук; с общим на две фишки, или Мастер сделал из него торговца — не трогать.
    const other = { uuid: "Scene.x.Token.o", actorId: "a1" };
    const asIs = async (o) => { const { out, scene } = await run(o); return [out.done, out.failed, scene.tokens.length]; };
    assert.deepEqual([await asIs({ link: true }), await asIs({ link: true, others: [other] }), await asIs({ cfg: { ...storage, type: "merchant" } })], [[1, 0, 0], [0, 0, 1], [0, 0, 1]]);
    assert.ok((await run({ others: [other] })).base, "актёр нужен другой фишке");
    game.modules.delete("gridventory");
  },
  async "добыча сверяется по вещам, числу, сумкам и монетам"() {
    const a = { items: [{ _id: "1", system: { quantity: 2 } }, { _id: "2", system: { container: "1", currency: { gp: 9 } } }], system: { currency: { gp: 5, sp: 0 } } };
    const change = (f) => { const b = clone(a); f(b); return sameLoot(a, b); };
    assert.deepEqual([
      change((b) => b.items.reverse()), change((b) => delete b.system.currency.sp), change((b) => (b.items[0].system.quantity = 1)),
      change((b) => (b.items[1].system.container = null)), change((b) => (b.system.currency.gp = 4)), change((b) => b.items.pop()), change((b) => (b.items[1].system.currency.gp = 8))
    ], [true, true, false, false, false, false, false]);
  },
  async "у копии сцены сундуки свои, а с удалённой сценой уходят и её хранилища"() {
    const actor = (id, home) => ({ ...doc(id, { name: "Сундук", items: [{ _id: "i" }], flags: { gridventory: { systemRole: "tileStorage", linkedTileUuid: home } } }), uuid: `Actor.${id}` });
    const tile = (scene, id, box) => ({ ...doc(id, { flags: { [OWN]: { chest: {} }, gridventory: { storageActorUuid: `Actor.${box}` } } }), uuid: `Scene.${scene}.Tile.${id}`, async update(d) { this.flags.gridventory.storageActorUuid = d["flags.gridventory.storageActorUuid"]; } });
    const one = { tiles: docs(tile("1", "t", "a")) }, two = { tiles: docs(tile("2", "t", "a"), { ...doc("p", { flags: {} }) }) }, gone = [];
    game.actors = docs(actor("a", "Scene.1.Tile.t"));
    game.scenes = { fromCompendium, contents: [one, two] };
    game.user = { id: "gm", isGM: true };
    game.users = { activeGM: game.user };
    globalThis.fromUuidSync = (u) => [...one.tiles, ...two.tiles].find((t) => t.uuid === u);
    globalThis.Actor = { implementation: {
      create: async (d) => { const a = { ...doc("b", d), uuid: "Actor.b" }; game.actors.push(a); return a; },
      deleteDocuments: async (ids) => gone.push(...ids),
    } };
    hooks.createScene(two, {}, "gm");
    await new Promise((r) => setTimeout(r));
    const link = (s) => s.tiles[0].flags.gridventory.storageActorUuid;
    assert.deepEqual([link(one), link(two), game.actors.get("b").flags.gridventory.linkedTileUuid, game.actors.get("b").items], ["Actor.a", "Actor.b", "Scene.2.Tile.t", [{ _id: "i" }]]);
    hooks.deleteScene(two);
    // Хранилище, на которое смотрит ещё одна сцена, остаётся.
    game.scenes.contents = [one, { tiles: docs(tile("3", "t", "a")) }];
    hooks.deleteScene(one);
    assert.deepEqual(gone, ["b"]);
    // Сундук удалили и отменили: тайл вернулся с прежней связью, а хранилища уже нет.
    const t = one.tiles[0];
    hooks.preDeleteTile(t);
    game.actors = docs();
    hooks.createTile(t, {}, "gm");
    await new Promise((r) => setTimeout(r));
    assert.deepEqual([link(one), game.actors[0].items], ["Actor.b", [{ _id: "i" }]]);
    // Обычный новый контейнер и чужой тайл — мимо.
    game.actors = docs();
    hooks.createTile(tile("1", "z", "never"), {}, "gm");
    hooks.createTile(t, {}, "other");
    await new Promise((r) => setTimeout(r));
    assert.equal(game.actors.length, 0);
    game.scenes = { fromCompendium };
  },
});

// --- Правки Boundless ---
const GROUND = "defaultLevel0000", UPPER = "kartografLevel01";
/** Сцена-мир с правками `edits` и манифестом `was` обновляется до `now`; `grown` — клеток слева, `size` — новая клетка. */
async function rebuilt(edits, was, now, { grown = 0, size = 100, docs = {}, levels, fresh = levels } = {}) {
  warned.length = 0;
  const world = (more) => ({ flags: { [OWN]: { origin: [0, 0] }, boundless: { enabled: true, manifestUrl: "k/a.json", ...more } }, _stats: { coreVersion: "14.355" } });
  const got = await updated({ ...world(edits), ...docs, levels }, { ...world(), levels: fresh, grid: { size }, flags: { ...world().flags, [OWN]: { origin: [grown, 0] } } }, was && { was: new Map(Object.entries(was)), now: new Map(Object.entries(now)) });
  const { enabled, manifestUrl, ...left } = got.flags.boundless;
  assert.deepEqual([enabled, manifestUrl], [true, "k/a.json"]);
  return { ...left, walls: got.walls ?? [], lights: got.lights ?? [], tiles: got.tiles ?? [], lost: warned.length };
}
const wall = (...c) => [...c, 20, 20, 20, 20, 0];
/** Остаток стены карты `0_0:w:0`, что лёг на сцену сам по себе. */
const rest = (...c) => ({ _id: "random", levels: [GROUND], c, move: 20, sight: 20, light: 20, sound: 20, dir: 0, door: 0, ds: 0, flags: { [OWN]: { piece: { of: "0_0:w:0", line: wall(...c).concat(0) } } } });
const edit = (c, more = {}) => ({ c, move: 20, sight: 20, light: 20, sound: 20, dir: 0, door: 0, ds: 0, doorSound: "", threshold: null, animation: null, ...more });
Object.assign(cases, {
  async "правки Boundless находят свои вещи под новыми номерами"() {
    const lamp = [150, 150, 20, 10, "#ffaa00", 0.5, "torch"], twin = [150, 150, 40, 20, "#0000ff", 0.5, ""];
    const chair = { src: "k/chair.webp", x: 200, y: 200, w: 100, h: 50 }, desk = { ...chair, src: "k/desk.webp" };
    const was = { sectors: { "0_0": { w: [wall(0, 0, 300, 0), wall(0, 0, 0, 300)], d: [[300, 0, 400, 0, 1, 0]], l: [twin, lamp], s: [[500, 500, 20, "a.ogg"]] } }, tiles: [chair, desk] };
    // Карта выросла на клетку влево, перед каждой вещью встала новая, а дверь нарисовали в другую сторону.
    const by = ([x, y, ...r]) => [x + 100, y, ...r], byLine = ([a, b, c, d, ...r]) => [a + 100, b, c + 100, d, ...r];
    const s = was.sectors["0_0"];
    const now = {
      sectors: { "0_0": { w: [wall(9, 9, 99, 9), ...s.w.map(byLine)], d: [[0, 0, 9, 9, 1, 0], [500, 0, 400, 0, 1, 0]], l: [[1, 1, 20, 10, null, 0.5, ""], ...s.l.map(by)], s: [[1, 1, 20, "b.ogg"], ...s.s.map(by)] } },
      tiles: [{ ...chair, x: 0 }, { ...desk, x: 300 }, { ...chair, x: 300, src: "k2/chair.webp" }]
    };
    const seat = { src: "k/chair.webp", x: 260, y: 230, w: 100, h: 50, anchorX: 0.5, anchorY: 0.5, elevation: 0 };
    const got = await rebuilt({
      wallEdits: { [GROUND]: { "0_0:w:0": null, "0_0:w:1": edit([10, 0, 10, 300], { sight: 0 }), "0_0:d:0": edit([300, 10, 400, 10], { door: 2 }) } },
      lightEdits: { [GROUND]: { "0_0:l:1": { x: 160, y: 170, dim: 5, elevation: 6 } } }, soundEdits: { [GROUND]: { "0_0:s:0": null } },
      tileEdits: { [GROUND]: { "t:0": seat, "t:1": null } }, doorStates: { [`${GROUND}::0_0_0`]: 1 }
    }, { [GROUND]: was }, { [GROUND]: now }, { grown: 1 });
    assert.deepEqual(got, {
      wallEdits: { [GROUND]: { "0_0:w:1": null, "0_0:w:2": edit([110, 0, 110, 300], { sight: 0 }), "0_0:d:1": edit([400, 10, 500, 10], { door: 2 }) } },
      lightEdits: { [GROUND]: { "0_0:l:2": { x: 260, y: 170, dim: 5, elevation: 6 } } }, soundEdits: { [GROUND]: { "0_0:s:1": null } },
      tileEdits: { [GROUND]: { "t:2": { ...seat, x: 360, src: "k2/chair.webp" }, "t:1": null } }, doorStates: { [`${GROUND}::0_0_1`]: 1 }, walls: [], lights: [], tiles: [], lost: 0
    });
  },
  async "стену разрезало по другим секторам — правка на той же её части"() {
    // Стена в 30 клеток была цела, правка — на всей; теперь она в двух секторах.
    const long = { "0_0": { w: [wall(0, 0, 3000, 0)] } }, halves = { "0_0": { w: [wall(0, 0, 2500, 0)] }, "1_0": { w: [wall(2500, 0, 3000, 0)] } };
    const one = await rebuilt({ wallEdits: { [GROUND]: { "0_0:w:0": edit([0, 30, 3000, 30], { door: 1 }) } }, doorStates: { [`${GROUND}::0_0_w0`]: 1 } }, { [GROUND]: { sectors: long } }, { [GROUND]: { sectors: halves } });
    assert.deepEqual(one.wallEdits[GROUND], { "0_0:w:0": edit([0, 30, 2500, 30], { door: 1 }), "1_0:w:0": edit([2500, 30, 3000, 30], { door: 1 }) });
    assert.deepEqual([one.doorStates, one.walls], [{ [`${GROUND}::0_0_w0`]: 1, [`${GROUND}::1_0_w0`]: 1 }, []]);
    // И наоборот: правили половину, а стена срослась. Остаток — обычными стенами, правая половина открыта дверью.
    const two = await rebuilt({ wallEdits: { [GROUND]: { "1_0:w:0": edit([3000, 40, 2500, 40], { door: 1, dir: 1 }) } }, doorStates: { [`${GROUND}::1_0_w0`]: 1 } }, { [GROUND]: { sectors: halves } }, { [GROUND]: { sectors: long } });
    const doc = (c, more) => ({ _id: "random", levels: [GROUND], c, move: 20, sight: 20, light: 20, sound: 20, dir: 0, door: 0, ds: 0, ...more });
    assert.deepEqual([two.wallEdits[GROUND], two.walls, two.doorStates], [{ "0_0:w:0": null }, [rest(0, 0, 2500, 0), doc([3000, 40, 2500, 40], { dir: 1, door: 1, ds: 1 })], undefined]);
    // Соседка по той же прямой и поперечная — ни при чём.
    const cross = { "0_0": { w: [wall(0, 0, 2500, 0), wall(2500, 0, 2600, 0), wall(2500, -100, 2500, 100)] } };
    const three = await rebuilt({ wallEdits: { [GROUND]: { "0_0:w:0": null } } }, { [GROUND]: { sectors: cross } }, { [GROUND]: { sectors: cross } });
    assert.deepEqual([three.wallEdits[GROUND], three.walls], [{ "0_0:w:0": null }, []]);
  },
  async "этажи переехали — правки едут со своим, а с убранного уходят"() {
    const lamp = { sectors: { "0_0": { l: [[150, 150, 20, 10, null, 0.5, ""]] } }, tiles: [] }, on = { lightEdits: { [GROUND]: { "0_0:l:0": { x: 150, y: 190, elevation: 6 } } } };
    // Под домом появился погреб.
    const up = await rebuilt(on, { [GROUND]: lamp }, { [GROUND]: lamp, [UPPER]: lamp }, { levels: [level(0, 0, false)], fresh: [level(0, 1), level(1, 0)] });
    assert.deepEqual([up.lightEdits, up.lost], [{ [UPPER]: { "0_0:l:0": { x: 150, y: 190, elevation: 16 } } }, 0]);
    const off = await rebuilt(on, { [GROUND]: lamp, [UPPER]: lamp }, { [GROUND]: lamp }, { levels: [level(0, 0), level(1, 1)], fresh: [level(0, 1)] });
    assert.deepEqual([off.lightEdits, off.lost], [undefined, 1]);
  },
  async "вещи нет на новой карте или прежнего манифеста не осталось — правка снята, и об этом сказано"() {
    const was = { sectors: { "0_0": { w: [wall(0, 0, 300, 0), wall(0, 300, 300, 300)], d: [], l: [], s: [] } }, tiles: [{ src: "k/a.webp", x: 0, y: 0, w: 100, h: 100 }] };
    const now = { sectors: { "0_0": { w: [wall(0, 0, 300, 0)] } }, tiles: [{ src: "k/a.webp", x: 0, y: 0, w: 200, h: 200 }] };
    const edits = { wallEdits: { [GROUND]: { "0_0:w:1": edit([0, 310, 300, 310]) } }, tileEdits: { [GROUND]: { "t:0": null } } };
    const got = await rebuilt(edits, { [GROUND]: was }, { [GROUND]: now });
    assert.deepEqual([got.wallEdits, got.tileEdits, got.lost], [undefined, undefined, 1]);
    // Убранного и с карты нет — терять нечего.
    assert.equal((await rebuilt({ tileEdits: edits.tileEdits }, { [GROUND]: was }, { [GROUND]: now })).lost, 0);
    assert.equal((await rebuilt({ tileEdits: edits.tileEdits }, {}, { [GROUND]: now })).lost, 1, "что было убрано, уже не узнать");
    assert.equal((await rebuilt({ doorStates: { [`${GROUND}::0_0_0`]: 1, [`${GROUND}::0_0_1`]: 0 } }, {}, { [GROUND]: now })).lost, 1, "открытая дверь закрылась");
  },
  async "стены, свет и тайлы, что Мастер поставил в мире Boundless, остаются и едут за картой"() {
    const docs = { walls: [{ _id: "mine", c: [0, 0, 100, 0], levels: [GROUND] }, { _id: "krtw0000000000", c: [0, 0, 9, 9] }], lights: [{ _id: "lamp", x: 100, y: 100, elevation: 0 }], tiles: [{ _id: "box", x: 100, y: 100, width: 100, height: 60, elevation: 0 }] };
    const got = await rebuilt({}, {}, {}, { docs, grown: 1, size: 50 });
    assert.deepEqual([got.walls, got.lights, got.tiles], [[{ _id: "mine", c: [50, 0, 100, 0], levels: [GROUND] }], [{ _id: "lamp", x: 100, y: 50, elevation: 0 }], [{ _id: "box", x: 100, y: 50, width: 50, height: 30, elevation: 0 }]]);
    // У обычной сцены стены и свет — с карты.
    assert.equal((await updated({ walls: [{ _id: "mine", c: [0, 0, 1, 1] }] }, {})).walls, undefined);
  },
});

// --- Копия мира у сцены ---
const files = new Map();
/** Данные Foundry в памяти: `refuse(имя)` — сервер файл не принял. */
function disk({ refuse = () => false } = {}) {
  const plainly = (p) => p.split("/").map(decodeURIComponent).join("/");
  foundry.utils.getRoute = (p) => p;
  foundry.applications = { apps: { FilePicker: { implementation: {
    createDirectory: async () => {},
    upload: async (_, dir, file) => { if (refuse(file.name)) return false; files.set(`${dir}/${file.name}`, await file.text()); return { path: `${dir}/${file.name}` }; },
  } } } };
  globalThis.fetch = async (url) => { const text = files.get(plainly(url.split("?")[0])); return { ok: text !== undefined, json: async () => JSON.parse(text) }; };
}
const ID = "abcdefgh12345678";
/** Выгрузка мира в папку `dir`: стены этажей. */
function exported(dir, ...floors) {
  const name = (k) => `x_boundless${k ? `_${k + 1}` : ""}.json`;
  floors.forEach((w, k) => files.set(`${dir}/${name(k)}`, JSON.stringify({ pyramidBaseUrl: `${dir}/x_pyramid`, sectors: { "0_0": { w } }, tiles: [] })));
  return { flags: { boundless: { enabled: true, manifestUrl: `${dir}/${name(0)}` } }, levels: floors.map((_, k) => ({ ...level(k, k), flags: { boundless: { manifestUrl: `${dir}/${name(k)}` } } })) };
}
const placed = (scene) => ({ ...clone(scene), toObject: () => clone(scene) });
const lines = (m) => m?.sectors["0_0"].w.map((r) => r.slice(0, 4).join());
/** Что Boundless нарисует по адресам этой сцены. */
const drawn = (scene) => scene.levels.map((l) => lines(JSON.parse(files.get(decodeURI(l.flags.boundless.manifestUrl).split("?")[0]))));
const A = [wall(1, 1, 3, 1), wall(5, 5, 9, 5)], B = [wall(7, 7, 8, 7), ...A], UP = [wall(2, 2, 4, 2)];
Object.assign(cases, {
  async "обновление мира сорвалось — у сцены и у её дубля карта прежняя, повтор переносит правки верно"() {
    files.clear();
    game.scenes = Object.assign([], { fromCompendium });
    const old = exported("k/a", A, UP);
    disk();
    await settleWorld(old, "k/a", ID, null);
    const stands = placed(old), twin = placed(old);
    game.scenes = Object.assign([stands, twin], { fromCompendium });
    disk({ refuse: (name) => name.includes("_2.json") });
    await assert.rejects(settleWorld(exported("k/a", B, UP), "k/a", ID, stands));
    assert.deepEqual(drawn(stands), [lines({ sectors: { "0_0": { w: A } } }), ["2,2,4,2"]]);
    disk();
    const next = exported("k/a", B, UP), worlds = await settleWorld(next, "k/a", ID, stands);
    assert.deepEqual([lines(worlds.was.get(GROUND)), lines(worlds.now.get(GROUND))], [["1,1,3,1", "5,5,9,5"], ["7,7,8,7", "1,1,3,1", "5,5,9,5"]]);
    // Дубль смотрит в прежний файл: ни это, ни следующее обновление его не трогают.
    game.scenes[0] = placed(next);
    await settleWorld(exported("k/a", UP, UP), "k/a", ID, game.scenes[0]);
    assert.deepEqual([drawn(twin)[0], drawn(next)[0]], [["1,1,3,1", "5,5,9,5"], ["7,7,8,7", "1,1,3,1", "5,5,9,5"]]);
    game.scenes = { fromCompendium };
  },
  async "прежняя карта узнаётся и в перенесённой папке, а чужую за неё не принять"() {
    game.scenes = Object.assign([], { fromCompendium });
    const former = async (scene, dir) => lines((await settleWorld(exported(dir, B), dir, ID, placed(scene))).was.get(GROUND));
    // Папку перенесли целиком, с копиями; в имени — знаки, которые в адресе значат другое.
    files.clear(); disk();
    const old = exported("k/A#1", A);
    await settleWorld(old, "k/A#1", ID, null);
    assert.match(old.flags.boundless.manifestUrl, /^k\/A%231\/scenes\//);
    for (const [p, text] of [...files]) { files.delete(p); files.set(p.replace("k/A#1/", "k/новая/"), text); }
    assert.deepEqual(await former(old, "k/новая"), ["1,1,3,1", "5,5,9,5"]);
    // Файл по адресу сцены — от другого обновления: номера в нём не те.
    files.clear(); disk();
    const kept = exported("k/b", A);
    await settleWorld(kept, "k/b", ID, null);
    const later = clone(kept);
    for (const f of [later, ...later.levels]) f.flags.boundless.manifestUrl = f.flags.boundless.manifestUrl.replace(/v=\d+/, "v=5");
    assert.equal(await former(later, "k/b"), undefined);
    // Сцену ставил прежний модуль: она смотрит в саму выгрузку, где уже новая карта. Папка со словом `scenes` — не копия.
    const legacy = exported("worlds/w/scenes/Порт", A);
    assert.equal(await former(legacy, "worlds/w/scenes/Порт"), undefined);
    const url = legacy.levels[0].flags.boundless.manifestUrl, held = (w) => { globalThis.Boundless = { manifestCache: new Map([[url, { sectors: { "0_0": { w } } }]]) }; };
    held(A);
    assert.deepEqual(await former(legacy, "worlds/w/scenes/Порт"), ["1,1,3,1", "5,5,9,5"], "прежняя осталась в памяти Boundless");
    held(B);
    assert.equal(await former(legacy, "worlds/w/scenes/Порт"), undefined, "в памяти уже новая");
    delete globalThis.Boundless;
    game.scenes = { fromCompendium };
  },
  async "мир заменили обычной сценой — Boundless его больше не рисует, а поставленное Мастером остаётся"() {
    warned.length = 0;
    const W = { enabled: true, manifestUrl: "k/a.json", levelId: GROUND, chunkedFog: true, manifestRev: 5, wallEdits: { [GROUND]: { "0_0:w:0": null } } };
    const walls = [{ _id: "mine", c: [0, 0, 100, 0], levels: [GROUND] }, rest(5, 5, 9, 5)];
    const now = await updated({ flags: { boundless: W }, walls }, { walls: [{ _id: "krtw1", c: [1, 1, 2, 2] }], lights: [{ _id: "krtl1" }] });
    assert.deepEqual([now.flags.boundless, now.walls.map((w) => w._id), now.lights.map((l) => l._id), warned.length], [{ chunkedFog: true }, ["krtw1", "mine"], ["krtl1"], 1]);
    // Картинки сундуков прятал сам модуль — это не потерянные правки Мастера.
    const said = async (put, ...keys) => {
      warned.length = 0;
      await updated({ flags: { boundless: { ...W, wallEdits: {}, tileEdits: { [GROUND]: Object.fromEntries(keys.map((k) => [k, null])) } }, [OWN]: { chestsPut: put } } }, {});
      return warned.length;
    };
    assert.deepEqual([await said([[1, 1, 0], [2, 2, 0]], "t:0", "t:5"), await said([[1, 1, 0]], "t:0", "t:5")], [0, 1]);
  },
  async "свет сцены идёт за картой, если на карте он сменился, иначе остаётся настройка Мастера"() {
    const env = (on, dark = 0) => ({ darknessLevel: dark, globalLight: { enabled: on } });
    const lit = async (was, now, mine = env(false, 0.7)) => (await updated({ environment: mine, flags: { [OWN]: was } }, { environment: env(...now.lit), flags: { [OWN]: now } })).environment;
    const kept = env(false, 0.7);
    // Была одна пещера, сверху построили улицу; и наоборот.
    assert.deepEqual(await lit({ light: "", lit: [false, 0] }, { light: "", lit: [true, 0] }), env(true));
    assert.deepEqual(await lit({ light: "", lit: [true, 0] }, { light: "", lit: [false, 0] }), env(false));
    assert.deepEqual(await lit({ light: "", lit: [true, 0] }, { light: "", lit: [true, 0] }), kept);
    assert.deepEqual(await lit({ light: "day", lit: [true, 0] }, { light: "dim", lit: [true, 0.5] }), env(true, 0.5));
    // Прежний модуль света не помнил: судим по звуку места, с которым карта пришла.
    assert.deepEqual(await lit({ live: { ambience: "cave-1" } }, { light: "", lit: [true, 0] }), env(true));
    assert.deepEqual(await lit({ live: { ambience: "town-1" } }, { light: "", lit: [true, 0] }), kept);
    assert.deepEqual(await lit({}, { light: "", lit: [true, 0] }), kept);
  },
  async "правки запечены в мир — без согласия Мастера сцена не обновляется"() {
    let asked = 0, answer;
    foundry.applications = { api: { DialogV2: { wait: async () => { asked++; return answer; } } } };
    const baked = { flags: { boundless: { manifestRev: 5 } } };
    assert.deepEqual([await dropBaked({ flags: {} }), asked], [true, 0]);
    for (const [a, go] of [["ok", true], ["cancel", false], [null, false]]) { answer = a; assert.equal(await dropBaked(baked), go); }
  },
  "сцена та же, а мир новый — Boundless забывает прежние картинки земли"() {
    let forgot = 0;
    globalThis.Boundless = { clearSceneCache: () => forgot++ };
    const show = (id, ...urls) => { canvas = { scene: { id, flags: {}, levels: urls.map((manifestUrl) => ({ flags: { boundless: { manifestUrl } } })) } }; freshWorld(); return forgot; };
    globalThis.canvas = {};
    assert.deepEqual([show("a", "x?v=1", "y?v=1"), show("a", "x?v=1", "y?v=1"), show("a", "x?v=1", "y?v=2"), show("b", "z"), show("b", "z")], [0, 0, 1, 1, 1]);
    delete globalThis.Boundless;
  },
  async "две стены на одной линии: правка одной не задевает другую"() {
    // Полог палатки: изнутри видно, снаружи нет.
    const line = [100, 100, 200, 100], inner = [...line, 20, 10, 10, 10, 2], outer = [...line, 20, 20, 20, 20, 1];
    const world = (...w) => ({ [GROUND]: { sectors: { "0_0": { w } } } });
    const after = async (edits, now, was = world(inner, outer)) => { const r = await rebuilt({ wallEdits: { [GROUND]: edits } }, was, now); return [r.wallEdits?.[GROUND], r.walls, r.lost]; };
    const door = edit(line, { door: 1 });
    assert.deepEqual(await after({ "0_0:w:1": null }, world(inner, outer)), [{ "0_0:w:1": null }, [], 0]);
    assert.deepEqual(await after({ "0_0:w:0": null, "0_0:w:1": door }, world(outer, inner)), [{ "0_0:w:1": null, "0_0:w:0": door }, [], 0]);
    // Убранную убрали и с карты — вторая цела. Свойства одинокой стены сменили — это всё та же стена.
    assert.deepEqual(await after({ "0_0:w:1": null }, world(inner)), [undefined, [], 0]);
    assert.deepEqual(await after({ "0_0:w:0": null }, world(outer), world(inner)), [{ "0_0:w:0": null }, [], 0]);
    // Одинаковые, внахлёст: убрана одна, вторая закрывает своё.
    const twins = world(wall(0, 0, 1000, 0), wall(500, 0, 1500, 0));
    assert.deepEqual(await after({ "0_0:w:0": null }, twins, twins), [{ "0_0:w:0": null }, [], 0]);
    // Правка без отрезка Boundless не понимает: не роняет обновление и не переносится.
    assert.deepEqual(await after({ "0_0:w:0": { door: 1 } }, world(inner)), [undefined, [], 0]);
  },
  async "остаток разрезанной стены — всё ещё стена карты"() {
    const halves = { [GROUND]: { sectors: { "0_0": { w: [wall(0, 0, 2500, 0)] }, "1_0": { w: [wall(2500, 0, 3000, 0)] } } } }, whole = { [GROUND]: { sectors: { "0_0": { w: [wall(0, 0, 3000, 0)] } } } }, none = { [GROUND]: { sectors: {} } };
    const cut = { wallEdits: { [GROUND]: { "0_0:w:0": null } } }, left = rest(0, 0, 2500, 0);
    const one = await rebuilt({ wallEdits: { [GROUND]: { "1_0:w:0": null } } }, halves, whole);
    assert.deepEqual([one.wallEdits, one.walls], [cut.wallEdits, [left]]);
    const next = async (now, walls = [left]) => { const r = await rebuilt(cut, whole, now, { docs: { walls } }); return [r.wallEdits?.[GROUND], r.walls, r.lost]; };
    assert.deepEqual(await next(whole), [{ "0_0:w:0": null }, [left], 0], "карта та же — и остаток тот же");
    assert.deepEqual(await next(halves), [{ "1_0:w:0": null }, [], 0], "разрезало обратно — остаток снова на карте");
    assert.deepEqual(await next(none), [undefined, [], 0], "стены на карте нет — нет и остатка");
    // Остаток, что Мастер поправил или убрал, — его дело.
    const door = { ...left, door: 1 };
    assert.deepEqual(await next(halves, [door]), [{ "0_0:w:0": null, "1_0:w:0": null }, [door], 0]);
    assert.deepEqual(await next(halves, []), [{ "0_0:w:0": null, "1_0:w:0": null }, [], 0]);
  },
  async "правка вещи, которой больше нет, не ложится на соседку"() {
    const fire = [150, 150, 40, 20, "#ff8800", 0.5, "torch"], glow = [150, 150, 10, 5, "#0000ff", 0.2, ""], by = (l, d) => [l[0] + d, ...l.slice(1)];
    const lamps = (...l) => ({ [GROUND]: { sectors: { "0_0": { l } } } }), off = (k) => ({ lightEdits: { [GROUND]: { [`0_0:l:${k}`]: null } } });
    const lit = async (edits, was, now) => (await rebuilt(edits, was, now)).lightEdits?.[GROUND];
    assert.equal(await lit(off(0), lamps(fire, glow), lamps(glow)), undefined);
    assert.deepEqual(await lit(off(1), lamps(fire, by(fire, 8)), lamps(fire, by(fire, 8))), { "0_0:l:1": null }, "одинаковые лампы рядом");
    // Лампу на карте перекрасили и сдвинули на волос — это она же.
    assert.deepEqual(await lit(off(0), lamps(fire), lamps(by([...fire.slice(0, 4), "#ffffff", 0.5, "torch"], 5))), { "0_0:l:0": null });
    const box = { src: "k/crate.webp", x: 100, y: 100, w: 100, h: 100 }, cloth = { ...box, src: "k/cloth.webp" };
    const tiles = (...t) => ({ [GROUND]: { sectors: {}, tiles: t } }), gone = (k) => ({ tileEdits: { [GROUND]: { [`t:${k}`]: null } } });
    assert.equal((await rebuilt(gone(0), tiles(box, cloth), tiles(cloth))).tileEdits, undefined);
    assert.deepEqual((await rebuilt(gone(1), tiles(box, { ...box, x: 106 }), tiles(box, { ...box, x: 106 }))).tileEdits, gone(1).tileEdits);
  },
  async "передвинутая тележка едет по рельсам новой карты, а звук играет из новой папки"() {
    const live = (x) => ({ [LIVE]: { rail: { path: [[x, 150], [x + 750, 150]] } }, other: { a: 1 } });
    const cart = (x) => ({ src: "k/cart.webp", x: x - 50, y: 100, w: 100, h: 100, flags: live(x) }), tune = (d) => ({ "0_0": { s: [[100, 100, 20, `${d}/fire.ogg`]] } });
    const moved = { ...cart(150), x: 160, anchorX: 0.5, anchorY: 0.5, y: 150, flags: { ...live(150), other: { a: 2 } } };
    const got = await rebuilt({ tileEdits: { [GROUND]: { "t:0": moved } }, soundEdits: { [GROUND]: { "0_0:s:0": { x: 100, y: 100, path: "old/fire.ogg" } } } },
      { [GROUND]: { sectors: tune("old"), tiles: [cart(150)] } }, { [GROUND]: { sectors: { "0_0": { s: [[600, 100, 20, "new/fire.ogg"]] } }, tiles: [cart(650)] } }, { grown: 5 });
    assert.deepEqual(got.tileEdits[GROUND]["t:0"], { ...moved, x: 660, flags: { ...live(650), other: { a: 2 } } });
    assert.deepEqual(got.soundEdits[GROUND], { "0_0:s:0": { x: 600, y: 100, path: "new/fire.ogg" } });
  },
  async "картинку сундука Мастер убрал или передвинул до Gridventory — так и остаётся"() {
    const { scene, made, U } = chestScene([]);
    const box = (x) => ({ src: "k/chest.webp", x, y: 100, w: 100, h: 100, flags: { [OWN]: { chest: {} } } });
    foundry.utils.getRoute = (p) => p;
    let ok = true;
    globalThis.fetch = async () => ({ ok, json: async () => ({ tiles: [box(100), box(300), box(500)] }) });
    scene.flags.boundless = { enabled: true, tileEdits: { [U]: { "t:0": null, "t:1": { ...box(300), x: 900 } } } };
    scene.levels[1].flags.boundless = { manifestUrl: "k/b.json" };
    // Манифест не прочёлся — о сундуках не судим, память цела.
    ok = false;
    scene.flags[OWN].chestsPut = [[9, 9, 7]];
    withGridventory(made, scene);
    await assert.rejects(chests(scene));
    assert.deepEqual([made, scene.flags[OWN].chestsPut], [[], [[9, 9, 7]]]);
    ok = true;
    await chests(scene);
    assert.deepEqual([made, scene.flags[OWN].chestsPut], [[[950, U], [550, U]], [[1.5, 1.5, 7], [3.5, 1.5, 7], [5.5, 1.5, 7]]]);
    game.modules.delete("gridventory");
  },
});

let failed = 0;
for (const [name, run] of Object.entries(cases)) {
  try {
    await run();
    console.log(`  ok  ${name}`);
  } catch (err) {
    failed++;
    console.log(`FAIL  ${name}: ${err.message}`);
  }
}
console.log(`пройдено ${Object.keys(cases).length - failed}, не пройдено ${failed}`);
process.exit(failed ? 1 : 0);
