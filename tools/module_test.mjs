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
globalThis.game = { scenes: { fromCompendium: (doc) => clone(doc) }, i18n: { format: (k) => k } };

const file = process.argv[2] ?? new URL("../foundry/scripts/main.js", import.meta.url);
const { refresh, weatherByFloor } = await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);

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
