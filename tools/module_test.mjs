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
  utils: { mergeObject: (a, b) => merge(a, b), deepClone: clone },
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
const { refresh, weatherByFloor, chests, rebase } = await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);

/** Сцена, что уже стоит в мире. */
function standing(data) {
  const src = { name: "Дом", weather: "", grid: { size: 100 }, regions: [], tokens: [], ...data };
  return { ...clone(src), regions: [], dimensions: { sceneX: 0, sceneY: 0 }, toObject: () => clone(src), async update(d) { this.now = clone(d); } };
}
async function updated(old, fresh) {
  const doc = standing(old);
  await refresh(doc, { name: "Дом", weather: "", width: 1000, height: 1000, grid: { size: 100 }, regions: [], ...clone(fresh) });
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
};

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
  async "передвинутый сундук не появляется второй раз"() {
    const made = [], changed = [], gone = [];
    game.modules.set("gridventory", { active: true, api: { createLootPile: async (d) => { made.push(d.position); return { ok: true }; } } });
    const chest = (at) => ({ [OWN]: { chest: { level: "defaultLevel0000", ...(at ? { at } : {}) } } });
    const tile = (id, x, y) => ({ id, x, y, width: 100, height: 100, elevation: 0, levels: ["defaultLevel0000"], texture: {}, _source: {}, flags: { [OWN]: { chest: {} } } });
    globalThis.CONST = { TOKEN_DISPLAY_MODES: {} };
    await chests({
      id: "s", grid: { size: 100 }, dimensions: { sceneX: 0, sceneY: 0 }, flags: { [OWN]: { origin: [1, 0] } },
      // a — передвинут на место b, b — передвинут прочь, c — прежний, места не помнит.
      tiles: [tile("A", 150, 150), tile("B", 350, 150), tile("C", 550, 150), tile("D", 750, 150)],
      tokens: [{ id: "a", x: 300, y: 100, flags: chest([0.5, 1.5]) }, { id: "b", x: 900, y: 900, flags: chest([2.5, 1.5]) }, { id: "c", x: 500, y: 100, flags: chest() }],
      updateEmbeddedDocuments: async (_, u) => changed.push(...u), deleteEmbeddedDocuments: async (_, ids) => gone.push(...ids),
    });
    game.modules.delete("gridventory");
    assert.deepEqual([made, gone], [[{ x: 700, y: 100 }], ["A", "B", "C", "D"]]);
    assert.deepEqual(changed, [{ _id: "c", [`flags.${OWN}.chest`]: { level: "defaultLevel0000", at: [4.5, 1.5] } }]);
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
