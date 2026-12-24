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

globalThis.Hooks = { on() {}, once() {} };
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
globalThis.game = { scenes: { fromCompendium }, i18n: { format: (k) => k }, modules: new Map() };

const file = process.argv[2] ?? new URL("../foundry/scripts/main.js", import.meta.url);
const { refresh, weatherByFloor, lightByFloor, chests, rebase, rebaseWorld } = await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);

/** Сцена, что уже стоит в мире. */
function standing(data) {
  const src = { name: "Дом", weather: "", grid: { size: 100 }, regions: [], tokens: [], ...data };
  return { ...clone(src), regions: [], dimensions: { sceneX: 0, sceneY: 0 }, toObject: () => clone(src), async update(d) { this.now = clone(d); } };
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

/** Сцена с двумя этажами под сундуки; `put` — какие уже стояли, `undefined` — ставил прежний модуль. */
function chestScene(put) {
  const L = "defaultLevel0000", U = "kartografLevel01";
  globalThis.CONST = { TOKEN_DISPLAY_MODES: {} };
  const tile = (id, x, y, lv = L) => ({ id, x, y, width: 100, height: 100, elevation: lv === L ? 0 : 10, levels: [lv], texture: {}, _source: {}, flags: { [OWN]: { chest: {} } } });
  const scene = {
    id: "s", grid: { size: 100 }, dimensions: {}, flags: { [OWN]: put ? { chestsPut: put } : {} }, tokens: [], gone: [],
    levels: [{ id: L, elevation: { bottom: 0 }, flags: { [OWN]: { floor: 4 } } }, { id: U, elevation: { bottom: 10 }, flags: { [OWN]: { floor: 7 } } }],
    async updateEmbeddedDocuments(_, list) { for (const u of list) this.tokens.find((t) => t.id === u._id).flags[OWN].chest = u[`flags.${OWN}.chest`]; },
    async deleteEmbeddedDocuments(_, ids) { this.gone.push(...ids); },
    async update(d) { this.flags[OWN].chestsPut = d[`flags.${OWN}.chestsPut`]; },
  };
  return { scene, made: [], tile, L, U };
}
function withGridventory(made, scene) {
  game.modules.set("gridventory", { active: true, api: { createLootPile: async ({ position: { x, y }, tokenOverrides: { level, flags } }) => {
    made.push([x, level]);
    scene.tokens.push({ id: `new${scene.tokens.length}`, x, y, level, flags });
    return { ok: true };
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
      flags: { [LIVE]: { burrows: [{ x: 5, y: 6, level: "defaultLevel0000" }] } },
    };
    const now = await updated(old, { levels: [level(0, 1), level(1, 0)] });
    const up = "kartografLevel01";
    assert.deepEqual([now.tokens[0].level, now.tokens[0].elevation, now.tokens[0].flags[OWN].chest.level], [up, 15, up]);
    assert.deepEqual([now.notes[0], now.sounds[0]], [{ _id: "n", levels: [up], elevation: 10 }, { _id: "s", levels: [up], elevation: 10 }]);
    assert.deepEqual([now.regions[0].levels, now.regions[0].elevation, now.flags[LIVE].burrows], [[up], { bottom: 10, top: null }, [{ x: 5, y: 6, level: up }]]);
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
    const scene = { levels: [{ background: { src: "a/b/x.webp?v=1" } }], tiles: [{ flags: { m: { model3d: "a/b/x_3d.glb" } } }] };
    rebase(scene, "kartograf/x");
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
    scene.tiles = [tile("A", 150, 150, U), tile("B", 150, 150), tile("C", 350, 150)];
    // Без Gridventory сундук — картинка: его не ставили, и помнить нечего.
    game.modules.delete("gridventory");
    await chests(scene);
    assert.deepEqual([made.length, list()], [0, []]);
    withGridventory(made, scene);
    await chests(scene);
    assert.deepEqual([made.splice(0), list()], [[[100, L], [300, L], [100, U]], [[1.5, 1.5, 4], [3.5, 1.5, 4], [1.5, 1.5, 7]]]);
    // Убрали верхний и правый: над убранным, на том же месте другого этажа, — свой сундук, он стоит.
    scene.tokens = scene.tokens.filter((t) => t.x === 100 && t.level === L);
    await chests(scene);
    assert.deepEqual([made, list().length], [[], 3]);
    // Отменили удаление — и сундук снова просто стоит. С карты сундук убрали, а потом вернули — это новый.
    scene.tiles = [tile("A", 150, 150, U)];
    await chests(scene);
    assert.deepEqual([made, list()], [[], [[1.5, 1.5, 7]]]);
    scene.tiles = [tile("C", 350, 150)];
    await chests(scene);
    assert.deepEqual([made.splice(0), list()], [[[300, L]], [[3.5, 1.5, 4]]]);
    // Не осталось ни одного — забыты все.
    scene.tiles = [];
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
      scene.tiles = [tile("A", 150, 150), tile("B", 350, 150)];
      scene.tokens = [{ id: "a", x: 100, y: 100, flags: { [OWN]: { chest: true } } }, ...(stand ? [] : [{ id: "b", x: 300, y: 100, flags: { [OWN]: { chest: true } } }])];
      asked.length = 0;
      await chests(scene);
      const first = [asked.length, made.splice(0).length, scene.flags[OWN].chestsPut?.length, scene.gone.splice(0).length];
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
    game.modules.set("gridventory", { active: true, api: { createLootPile: async (d) => { made.push(d); return { ok: true }; } } });
    const url = (u) => ({ boundless: { manifestUrl: u } });
    const scene = {
      id: "s", grid: { size: 100 }, dimensions: {}, tiles: [], flags: { boundless: { enabled: true, manifestUrl: "k/a.json?v=1" }, [OWN]: { chestsPut: [] } },
      levels: [{ id: L, elevation: { bottom: 0 }, flags: url("k/a.json?v=1") }, { id: U, elevation: { bottom: 10 }, flags: url("k/b.json?v=1") }],
      // Второй уже стоит контейнером: заново не ставится, а картинка под ним гаснет.
      tokens: [{ id: "t", x: 0, y: 0, flags: { [OWN]: { chest: { level: U, at: [3.5, 2.25] } } } }], updateEmbeddedDocuments: async () => {}, deleteEmbeddedDocuments: async () => { throw new Error("тайлов сцены нет"); },
      async update(d) { this.now = d; },
    };
    await chests(scene);
    assert.deepEqual([asked, made.length], [["k/a.json?v=1", "k/b.json?v=1"], 1]);
    const t = made[0].tokenOverrides;
    assert.deepEqual([made[0].position, t.level, t.elevation, t.rotation, t.width, t.height, t.texture.tint, made[0].storage.visuals.openImg], [{ x: 100, y: 200 }, U, 10, 90, 1, 0.5, "#ff0000", "k/o.webp"]);
    assert.deepEqual(scene.now, { [`flags.boundless.tileEdits.${U}.t:1`]: null, [`flags.boundless.tileEdits.${U}.t:2`]: null, [`flags.${OWN}.chestsPut`]: [[1.5, 2.25, 1], [3.5, 2.25, 1]] });
    // Без Gridventory новый сундук остаётся картинкой, а стоящий контейнером — контейнером.
    game.modules.delete("gridventory");
    scene.now = null;
    await chests(scene);
    assert.deepEqual([made.length, scene.now], [1, { [`flags.boundless.tileEdits.${U}.t:2`]: null, [`flags.${OWN}.chestsPut`]: [[3.5, 2.25, 1]] }]);
  },
  async "передвинутый сундук не появляется второй раз"() {
    const made = [], changed = [], gone = [];
    game.modules.set("gridventory", { active: true, api: { createLootPile: async (d) => { made.push(d.position); return { ok: true }; } } });
    const chest = (at) => ({ [OWN]: { chest: { level: "defaultLevel0000", ...(at ? { at } : {}) } } });
    const tile = (id, x, y) => ({ id, x, y, width: 100, height: 100, elevation: 0, levels: ["defaultLevel0000"], texture: {}, _source: {}, flags: { [OWN]: { chest: {} } } });
    globalThis.CONST = { TOKEN_DISPLAY_MODES: {} };
    await chests({
      id: "s", grid: { size: 100 }, dimensions: { sceneX: 0, sceneY: 0 }, flags: { [OWN]: { origin: [1, 0], chestsPut: [] } },
      // a — передвинут на место b, b — передвинут прочь, c — прежний, места не помнит.
      tiles: [tile("A", 150, 150), tile("B", 350, 150), tile("C", 550, 150), tile("D", 750, 150)],
      tokens: [{ id: "a", x: 300, y: 100, flags: chest([0.5, 1.5]) }, { id: "b", x: 900, y: 900, flags: chest([2.5, 1.5]) }, { id: "c", x: 500, y: 100, flags: chest() }],
      updateEmbeddedDocuments: async (_, u) => changed.push(...u), deleteEmbeddedDocuments: async (_, ids) => gone.push(...ids), async update() {},
    });
    game.modules.delete("gridventory");
    assert.deepEqual([made, gone], [[{ x: 700, y: 100 }], ["A", "B", "C", "D"]]);
    assert.deepEqual(changed, [{ _id: "c", [`flags.${OWN}.chest`]: { level: "defaultLevel0000", at: [4.5, 1.5] } }]);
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
    assert.deepEqual([two.wallEdits[GROUND], two.walls, two.doorStates], [{ "0_0:w:0": null }, [doc([0, 0, 2500, 0]), doc([3000, 40, 2500, 40], { dir: 1, door: 1, ds: 1 })], undefined]);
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
    assert.equal((await rebuilt({ doorStates: { [`${GROUND}::0_0_0`]: 1 } }, {}, { [GROUND]: now })).lost, 0);
  },
  async "стены, свет и тайлы, что Мастер поставил в мире Boundless, остаются и едут за картой"() {
    const docs = { walls: [{ _id: "mine", c: [0, 0, 100, 0], levels: [GROUND] }, { _id: "krtw0000000000", c: [0, 0, 9, 9] }], lights: [{ _id: "lamp", x: 100, y: 100, elevation: 0 }], tiles: [{ _id: "box", x: 100, y: 100, width: 100, height: 60, elevation: 0 }] };
    const got = await rebuilt({}, {}, {}, { docs, grown: 1, size: 50 });
    assert.deepEqual([got.walls, got.lights, got.tiles], [[{ _id: "mine", c: [50, 0, 100, 0], levels: [GROUND] }], [{ _id: "lamp", x: 100, y: 50, elevation: 0 }], [{ _id: "box", x: 100, y: 50, width: 50, height: 30, elevation: 0 }]]);
    // У обычной сцены стены и свет — с карты.
    assert.equal((await updated({ walls: [{ _id: "mine", c: [0, 0, 1, 1] }] }, {})).walls, undefined);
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
