// Проверка кнопок у огней модуля «🔥 Kartograf» без Foundry: node tools/switch_test.mjs
// Настоящий foundry/scripts/main.js, а вокруг — холст, где считают, сколько раз спросили «видно ли».
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const OWN = "burn-kartograf";
const hooks = {};
globalThis.Hooks = { on: (n, f) => (hooks[n] ??= []).push(f), once() {} };
globalThis.CONFIG = {};
globalThis.foundry = { utils: {} };
globalThis.ui = { notifications: { warn() {}, info() {} } };
globalThis.game = { i18n: { format: (k) => k }, modules: new Map(), user: { id: "player", isGM: false } };

class Container {
  children = [];
  destroyed = false;
  addChild(c) { this.children.push(c); return c; }
  destroy() { this.destroyed = true; }
}
class Sprite {
  visible = true;
  anchor = { set() {} };
  position = { set() {} };
  static from() { return new Sprite(); }
  on() { return this; }
}
globalThis.PIXI = { Container, Sprite };

const file = process.argv[2] ?? new URL("../foundry/scripts/main.js", import.meta.url);
await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);

const call = (name) => (hooks[name] ?? []).forEach((f) => f());
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Холст 1000×800 точек, камера в `at`; огни — по местам. Видно то, что ближе `sight` к `hero`. */
function scene(lights, { at = [500, 400], k = 1, gm = false, vision = true } = {}) {
  game.user.isGM = gm;
  const s = { asked: 0, hero: { x: at[0], y: at[1] }, sight: 1e9, icons: () => s.controls.children.at(-1).children.map((c) => c.visible) };
  s.controls = new Container();
  globalThis.canvas = {
    ready: true,
    dimensions: { size: 100 },
    screenDimensions: [1000, 800],
    stage: { pivot: { x: at[0], y: at[1] }, scale: { x: k, y: k } },
    tiles: { placeables: [] },
    controls: s.controls,
    scene: { tokenVision: vision, tiles: [], lights: lights.map(([x, y], i) => ({ id: `l${i}`, x, y, hidden: false, flags: { [OWN]: { toggle: true } } })) },
    visibility: { testVisibility: ({ x, y }) => { s.asked++; return Math.hypot(x - s.hero.x, y - s.hero.y) <= s.sight; } },
  };
  // Прочим обработчикам готового холста нужен свой холст, кнопкам — только этот.
  hooks.canvasReady.find((f) => f.name === "rebuildSwitches")();
  return s;
}

const near = [[300, 300], [700, 500]], far = Array.from({ length: 200 }, (_, i) => [5000 + i * 40, 5000]);
const cases = {
  async "игрок идёт — спрашивают только о тех, что на экране, и не каждый кадр"() {
    const s = scene([...near, ...far]);
    await wait(200);
    s.asked = 0;
    const from = performance.now();
    for (let i = 0; i < 25; i++) { call("sightRefresh"); await wait(16); }
    const went = performance.now() - from;
    await wait(200);
    // Раз в 150 мс, первая и последняя сверх того; в каждой проверке — два огня из 202.
    const most = 2 * (Math.ceil(went / 150) + 2);
    assert.ok(s.asked > 0 && s.asked <= most, `спросили ${s.asked} раз, а можно ${most}`);
  },
  async "фишка встала — кнопка в верном состоянии, хотя последний кадр проверку не заслужил"() {
    const s = scene(near);
    await wait(200);
    assert.deepEqual(s.icons(), [true, true]);
    call("sightRefresh");
    s.sight = 0;
    call("sightRefresh");
    await wait(250);
    assert.deepEqual(s.icons(), [false, false]);
  },
  async "дверь открылась — кнопка появляется сразу, без ожидания"() {
    const s = scene(near);
    s.sight = 0;
    await wait(200);
    call("sightRefresh");
    assert.deepEqual(s.icons(), [false, false]);
    await wait(200);
    s.sight = 1e9;
    call("sightRefresh");
    assert.deepEqual(s.icons(), [true, true]);
  },
  async "камеру сдвинули — въехавшая кнопка проверена, уехавшая спрятана"() {
    const s = scene([near[0], [5000, 5000]]);
    assert.deepEqual(s.icons(), [true, false], "за краем экрана кнопки нет");
    await wait(200);
    Object.assign(canvas.stage.pivot, { x: 5000, y: 5000 });
    call("canvasPan");
    await wait(250);
    assert.deepEqual(s.icons(), [false, true]);
    // Въехала, но места не видно.
    s.sight = 100;
    Object.assign(canvas.stage.pivot, { x: 300, y: 300 });
    s.hero = { x: 5000, y: 5000 };
    call("canvasPan");
    await wait(250);
    assert.deepEqual(s.icons(), [false, false]);
  },
  async "край экрана меряют с учётом приближения, и кнопка на самом краю не пропадает"() {
    // Экран 1000×800 при вдвое отдалённой камере — 2000×1600 точек карты.
    assert.deepEqual(scene([[1400, 400], [1510, 400], [1900, 400]], { k: 0.5 }).icons(), [true, true, false]);
    assert.deepEqual(scene([[700, 400], [760, 400], [1100, 400]], { k: 2 }).icons(), [true, true, false]);
    // Экран ниже, чем шире: сверху и снизу свой край.
    assert.deepEqual(scene([[500, -290], [500, 1090], [500, -350], [500, 1150]]).icons(), [true, true, false, false]);
  },
  async "Мастеру видны все, и проверок для него нет"() {
    const s = scene([...near, ...far], { gm: true });
    for (let i = 0; i < 5; i++) { call("sightRefresh"); call("canvasPan"); }
    await wait(200);
    assert.ok(s.icons().every(Boolean));
    assert.equal(s.asked, 0);
  },
  async "у сцены выключено зрение фишек — игроку видны все кнопки, как и двери"() {
    const s = scene([...near, ...far], { vision: false });
    s.sight = 0;
    call("sightRefresh");
    await wait(200);
    assert.ok(s.icons().every(Boolean));
  },
  async "сцену закрыли, пока проверка ждала, — она молчит"() {
    const s = scene(near);
    await wait(200);
    call("sightRefresh");
    call("sightRefresh");
    s.asked = 0;
    canvas.ready = false;
    canvas.visibility = { testVisibility() { throw new Error("холста нет"); } };
    const errors = [];
    const on = (e) => errors.push(e);
    process.on("uncaughtException", on);
    await wait(250);
    process.off("uncaughtException", on);
    assert.deepEqual(errors, []);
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
