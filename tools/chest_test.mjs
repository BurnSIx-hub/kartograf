// Проверка сундуков-тайлов модуля «🔥 Kartograf» без Foundry: node tools/chest_test.mjs
// Настоящий foundry/scripts/main.js, а вокруг — сцена с историей отмены, как у ядра 14.371 (Scene#_pre…DescendantDocuments,
// PlaceablesLayer#undoHistory), и хранилища, как у Gridventory 14.2: свой актёр у тайла, вместе с тайлом он и уходит.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const OWN = "burn-kartograf", L = "defaultLevel0000";
const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
const GONE = { gone: true };
globalThis._del = GONE;
/** Слияние на месте, как у ядра: `_del` убирает ключ. */
function merge(a, b) {
  for (const [k, v] of Object.entries(b)) {
    if (v === GONE) delete a[k];
    else if (plain(v) && plain(a[k])) merge(a[k], v);
    else a[k] = clone(v);
  }
  return a;
}
/** `{ "a.b": 1 }` → `{ a: { b: 1 } }`. */
function expand(d) {
  const out = {};
  for (const [k, v] of Object.entries(d)) {
    const path = k.split("."), last = path.pop();
    path.reduce((o, p) => (o[p] ??= {}), out)[last] = plain(v) && v !== GONE ? expand(v) : v;
  }
  return out;
}
/** Из `a` — только то, что есть в `b`. */
const pick = (a, b) => Object.fromEntries(Object.keys(b).filter((k) => k in a).map((k) => [k, plain(b[k]) && plain(a[k]) ? pick(a[k], b[k]) : clone(a[k])]));
class List extends Array {
  get(id) { return this.find((d) => d.id === id); }
  drop(d) { const i = this.indexOf(d); if (i >= 0) this.splice(i, 1); }
  get contents() { return [...this]; }
  static get [Symbol.species]() { return Array; }
}

const hooks = {}, once = {};
globalThis.Hooks = { on: (n, f) => (hooks[n] ??= []).push(f), once: (n, f) => (once[n] ??= []).push(f) };
// Только обработчики сундуков: прочим нужен холст. У каждого события сундуки — первые.
const call = (name, ...args) => hooks[name][0](...args);
globalThis.CONFIG = {};
globalThis.CONST = { TOKEN_DISPLAY_MODES: {} };
globalThis.ui = { notifications: { warn() {}, info() {} } };
let count = 0;
const nextId = (kind) => `${kind}${count++}`;
globalThis.foundry = { utils: { mergeObject: (a, b) => merge(clone(a), b), deepClone: clone, randomID: () => nextId("r") } };
const gm = { id: "gm", isGM: true }, helper = { id: "helper", isGM: true }, player = { id: "player", isGM: false };
globalThis.game = { i18n: { format: (k) => k } };
const file = process.argv[2] ?? new URL("../foundry/scripts/main.js", import.meta.url);
const { chests, chestsToTiles, seeRealTile } = await import(`data:text/javascript;base64,${readFileSync(file).toString("base64")}`);
/** Дать дойти всему, что обработчики начали и не ждут. */
const settle = () => new Promise((r) => setTimeout(r, 25));
const tick = () => new Promise((r) => setTimeout(r, 1));

function actor(data) {
  const { _id, ...rest } = clone(data);
  const a = { items: [], system: {}, flags: {}, ...rest, id: _id ?? nextId("actor") };
  a.uuid = `Actor.${a.id}`;
  a.toObject = () => clone({ _id: a.id, name: a.name, folder: a.folder, items: a.items, system: a.system, flags: a.flags });
  a.update = async (d) => merge(a, expand(d));
  a.delete = async () => { await tick(); game.actors.drop(a); };
  game.actors.push(a);
  return a;
}
globalThis.Actor = { implementation: {
  create: async (d, o) => { assert.ok(o?.keepEmbeddedIds, "без этого вещи выпали бы из сумок"); await tick(); return actor(d); },
  deleteDocuments: async (ids) => ids.forEach((id) => game.actors.drop(game.actors.get(id))),
  updateDocuments: async (list) => list.forEach(({ _id, ...d }) => merge(game.actors.get(_id), expand(d))),
} };
globalThis.Folder = { implementation: { create: async (d) => ({ id: "folder", ...d }) } };
globalThis.fromUuidSync = (uuid, { strict = true } = {}) => {
  const [kind, id, , inner] = uuid.split(".");
  if (kind === "Compendium" && strict) throw new Error("вложенное в компендиуме сразу не достать");
  return kind === "Scene" ? game.scenes.get(id)?.tiles.get(inner) ?? null : null;
};
const link = (t) => t.flags.gridventory?.storageActorUuid;
const box = (t) => game.actors.get(link(t)?.split(".")[1]);

/** Сцена; `seen` — открыта у Мастера, и слой пишет историю. */
function newScene(id, { pack, tiles = [] } = {}) {
  const s = { id, pack, uuid: `Scene.${id}`, grid: { size: 100 }, dimensions: { sceneX: 0, sceneY: 0 }, flags: { [OWN]: { chestsPut: [] } }, levels: [{ id: L, elevation: { bottom: 0 }, flags: {} }], tiles: new List(), tokens: new List() };
  const store = (type, data, o) => { if (globalThis.canvas?.scene === s && !o.isUndo) canvas.tiles.history.push(clone({ type, data })); };
  const make = (data) => {
    const { _id, ...rest } = clone(data);
    const t = { ...rest, id: _id ?? nextId("tile"), parent: s };
    t.uuid = `Scene.${id}.Tile.${t.id}`;
    t.toObject = () => { const { id: _id, parent, uuid, ...own } = t; return clone({ _id, ...own }); };
    t.update = async (d, o = {}) => { await tick(); store("update", [{ _id: t.id, ...pick(t.toObject(), expand(d)) }], o); return merge(t, expand(d)); };
    t.delete = (o = {}) => s.remove([t.id], o);
    s.tiles.push(t);
    return t;
  };
  tiles.forEach(make);
  s.create = async (list, o = {}, user = "gm") => {
    await tick();
    const made = [];
    for (const data of list.map(clone)) {
      // Копию на той же сцене Gridventory отвязывает сам.
      if (!o.isUndo && !o.keepId && !o.gvKeepStorageLink && link(data) && s.tiles.some((t) => link(t) === link(data))) data.flags.gridventory.storageActorUuid = null;
      if (!o.keepId) delete data._id;
      data._id ??= nextId("tile");
      store("create", [{ _id: data._id }], o);
      made.push(make(data));
    }
    for (const t of made) call("createTile", t, o, user);
    return made;
  };
  s.remove = async (ids, o = {}) => {
    const list = ids.map((i) => s.tiles.get(i)).filter(Boolean);
    for (const t of list) call("preDeleteTile", t, o, "gm");
    await tick();
    store("delete", list.map((t) => t.toObject()), o);
    for (const t of list) s.tiles.drop(t);
    for (const t of list) if (box(t)?.flags.gridventory?.systemRole === "tileStorage" && !s.tiles.some((x) => link(x) === link(t))) box(t).delete();
  };
  s.deleteEmbeddedDocuments = (_, ids, o) => s.remove(ids, o);
  s.updateEmbeddedDocuments = async (kind, list, o) => { for (const { _id, ...d } of list) await s[kind === "Tile" ? "tiles" : "tokens"].get(_id).update(d, o); };
  s.update = async (d) => merge(s, expand(d));
  game.scenes.push(s);
  return s;
}
const view = (s) => (globalThis.canvas = { scene: s, tiles: { history: [] } });
async function undo() {
  const e = canvas.tiles.history.pop(), s = canvas.scene;
  if (e?.type === "create") await s.remove(e.data.map((d) => d._id), { isUndo: true });
  if (e?.type === "delete") await s.create(e.data, { isUndo: true, keepId: true });
  if (e?.type === "update") for (const { _id, ...d } of e.data) await s.tiles.get(_id)?.update(d, { isUndo: true });
  await settle();
}

/** Gridventory: `during` — что успели, пока он ставит тайл; `skew` — ставит не туда; `asToken` — прежний, без тайлов. */
const gridventory = ({ during, skew = 0, asToken, fails } = {}) => game.modules.set("gridventory", { active: true, api: {
  getStorageConfig: (k) => k.storage,
  async createLootPile({ sceneId, position, elevation, tileOverrides, storage, items = [], currency = {} }) {
    if (fails) return { ok: false, error: "нет места" };
    const s = game.scenes.get(sceneId);
    if (asToken) return { ok: true, data: { tokenId: token(s, items).id } };
    const a = actor({ items, system: { currency }, flags: { gridventory: { systemRole: "tileStorage", storage } } });
    await during?.();
    const [t] = await s.create([{ ...tileOverrides, width: tileOverrides.width + skew, x: position.x + 50 + skew, y: position.y + 50, elevation, flags: { ...tileOverrides.flags, gridventory: { storageActorUuid: a.uuid } } }], { gvKeepStorageLink: true });
    await a.update({ "flags.gridventory.linkedTileUuid": t.uuid });
    return { ok: true, data: { tileId: t.id } };
  }
} });
function token(s, items, { flags = { [OWN]: { chest: { level: L, at: [3.5, 1.5] } } }, own = {}, actorId = "proto", actorLink = false } = {}) {
  const data = { x: 300, y: 100, width: 1, height: 1, elevation: 0, level: L, actorId, actorLink, texture: { src: "chest.webp" }, flags };
  const inside = { items: clone(items), system: { currency: { gp: 100 } }, flags: own };
  const k = { ...clone(data), id: nextId("token"), storage: { enabled: true, type: "container" }, actor: { ...inside, toObject: () => clone(inside) }, toObject: () => clone(data) };
  k.uuid = `Scene.${s.id}.Token.${k.id}`;
  k.delete = async (o) => { assert.ok(o?.isUndo, "Ctrl+Z вернул бы токен со второй добычей"); await tick(); s.tokens.drop(k); };
  s.tokens.push(k);
  return k;
}
const thing = (name) => ({ _id: name, name, system: { quantity: 1 } });
/** Стоящий сундук с вещью `name` на `x`. */
async function chest(s, x, name) {
  const a = actor({ items: [thing(name)], flags: { gridventory: { systemRole: "tileStorage" } } });
  const [t] = await s.create([{ x, y: 150, width: 100, height: 100, elevation: 0, levels: [L], flags: { [OWN]: { chest: { level: L, at: [x / 100, 1.5] } }, gridventory: { storageActorUuid: a.uuid } } }], { gvKeepStorageLink: true });
  await a.update({ "flags.gridventory.linkedTileUuid": t.uuid });
  return t;
}
const picture = (x) => ({ x, y: 150, width: 100, height: 100, elevation: 0, levels: [L], texture: { src: "chest.webp" }, flags: { [OWN]: { chest: { open: "o", empty: "e" } } } });
/** Что лежит в сундуках сцены: по списку вещей на тайл, `null` — хранилища нет. */
const inside = (s) => s.tiles.contents.map((t) => box(t)?.items.map((i) => i.name) ?? null);
const reset = () => {
  Object.assign(game, { user: gm, users: { activeGM: gm }, actors: new List(), scenes: new List(), folders: new List(), modules: new Map() });
  globalThis.canvas = undefined;
  gridventory();
};

const cases = {
  async "удалили два сундука — два Ctrl+Z возвращают оба с добычей"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона"), b = await chest(s, 350, "Меч");
    view(s);
    await a.delete();
    await b.delete();
    await undo();
    assert.deepEqual([inside(s), canvas.tiles.history.length], [[["Меч"]], 1]);
    await undo();
    assert.deepEqual([inside(s), game.actors.length], [[["Меч"], ["Корона"]], 2]);
  },
  async "отменили сразу, пока хранилище ещё не ушло, — добыча цела"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона"), store = box(a), data = a.toObject();
    call("preDeleteTile", a);
    s.tiles.drop(a);
    await s.create([data], { isUndo: true, keepId: true });
    game.actors.drop(store);
    await settle();
    assert.deepEqual(inside(s), [["Корона"]]);
  },
  async "сундук подняли, а Мастер нажал Ctrl+Z, — второй такой же добычи нет"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона");
    view(s);
    // Gridventory убирает тайл, пока вещи ещё в хранилище, и только потом — его.
    const store = box(a);
    await s.remove([a.id], { gvSkipCascadeActorDelete: true });
    game.actors.drop(store);
    await undo();
    assert.deepEqual([inside(s), game.actors.length], [[null], 0]);
  },
  async "сундук, вставленный на другую сцену, — со своей добычей"() {
    const s = newScene("s"), z = newScene("z"), a = await chest(s, 150, "Корона");
    const [copy] = await z.create([a.toObject()]);
    await settle();
    assert.notEqual(link(copy), link(a));
    await copy.delete();
    await settle();
    assert.deepEqual([inside(s), inside(z), game.actors.length], [[["Корона"]], [], 1]);
    // Вырезали: ядро ставит на новую сцену с тем же номером и только потом убирает с прежней.
    await z.create([a.toObject()], { keepId: true });
    await a.delete();
    await settle();
    assert.deepEqual([inside(s), inside(z), game.actors.length], [[], [["Корона"]], 1]);
  },
  async "сундук вставил другой Мастер — добычей займётся его Foundry"() {
    const s = newScene("s"), z = newScene("z"), a = await chest(s, 150, "Корона");
    const [copy] = await z.create([a.toObject()], {}, "helper");
    await settle();
    assert.equal(link(copy), link(a));
  },
  async "токен стал тайлом — Ctrl+Z не уберёт сундук и не вернёт токен"() {
    const s = newScene("s");
    token(s, [thing("Меч")]);
    view(s);
    // Прежняя правка Мастера в истории остаётся.
    canvas.tiles.history.push({ type: "create", data: [{ _id: "мой" }] });
    gridventory({ skew: 7 });
    assert.deepEqual(await chestsToTiles(s), { done: 1, failed: 0 });
    assert.deepEqual([inside(s), s.tokens.length, canvas.tiles.history], [[["Меч"]], 0, [{ type: "create", data: [{ _id: "мой" }] }]]);
    const { x, y, width } = s.tiles[0];
    assert.deepEqual([x, y, width], [350, 150, 100], "встал не туда или другого размера — поправлен");
    await undo();
    assert.deepEqual(inside(s), [["Меч"]]);
  },
  async "пока сундук переводится, добычу тронули — токен цел, лишнего нет"() {
    for (const touch of [(items) => items.splice(0), (items) => items.push(thing("Кольцо"))]) {
      reset();
      const s = newScene("s"), k = token(s, [thing("Меч")]);
      gridventory({ during: async () => touch(k.actor.items) });
      const out = await chestsToTiles(s);
      await settle();
      assert.deepEqual([out, s.tokens.length, s.tiles.length, game.actors.length], [{ done: 0, failed: 1 }, 1, 0, 0]);
      gridventory();
      assert.deepEqual(await chestsToTiles(s), { done: 1, failed: 0 }, "в другой раз — выйдет");
    }
  },
  async "перевод оборвался, когда тайл уже стоял, — второго не будет"() {
    const s = newScene("s"), k = token(s, [thing("Меч")]), remove = k.delete;
    k.delete = async () => { throw new Error("связь пропала"); };
    assert.deepEqual(await chestsToTiles(s), { done: 0, failed: 1 });
    k.delete = remove;
    assert.deepEqual([await chestsToTiles(s), inside(s), s.tokens.length], [{ done: 1, failed: 0 }, [["Меч"]], 0]);
    // А если из оставшегося токена вещь уже взяли — ничего не удаляем: решит Мастер.
    reset();
    const z = newScene("z"), q = token(z, [thing("Меч")]);
    q.delete = async () => { throw new Error("связь пропала"); };
    await chestsToTiles(z);
    q.actor.toObject = () => ({ items: [], system: { currency: { gp: 100 } } });
    assert.deepEqual([await chestsToTiles(z), inside(z), z.tokens.length], [{ done: 0, failed: 1 }, [["Меч"]], 1]);
  },
  async "два перевода разом — тайл один"() {
    const s = newScene("s");
    token(s, [thing("Меч")]);
    assert.deepEqual(await Promise.all([chestsToTiles(s), chestsToTiles(s)]), [{ done: 1, failed: 0 }, { done: 0, failed: 0 }]);
    assert.deepEqual(inside(s), [["Меч"]]);
  },
  async "переводит только активный Мастер"() {
    const s = newScene("s");
    token(s, [thing("Меч")]);
    for (const user of [helper, player]) {
      game.user = user;
      assert.deepEqual([await chestsToTiles(s), s.tokens.length], [{ done: 0, failed: 0 }, 1]);
    }
  },
  async "Gridventory без тайлов — сундуки не множатся"() {
    const s = newScene("s"), k = token(s, [thing("Меч")]);
    gridventory({ asToken: true });
    for (let n = 0; n < 2; n++) assert.deepEqual([await chestsToTiles(s), [...s.tokens]], [{ done: 0, failed: 1 }, [k]]);
    await s.create([picture(150)]);
    await chests(s);
    assert.deepEqual([s.tiles.length, s.tokens.length], [1, 1], "картинка с карты осталась");
  },
  async "сундук не создан — его картинка остаётся на карте"() {
    const s = newScene("s", { tiles: [picture(150)] });
    gridventory({ fails: true });
    await chests(s);
    assert.deepEqual([s.tiles.length, s.flags[OWN].chestsPut], [1, []]);
    gridventory();
    view(s);
    await chests(s);
    assert.deepEqual([inside(s), s.flags[OWN].chestsPut, canvas.tiles.history], [[[]], [[1.5, 1.5, 0]], []], "и Ctrl+Z картинку поверх сундука не вернёт");
    assert.equal(s.tiles[0].name, "KARTOGRAF.Chest");
  },
  async "сундук, что поставил другой Мастер, мог ещё не дойти — это не провал"() {
    const s = newScene("s", { tiles: [picture(150)] });
    game.modules.set("gridventory", { active: true, api: { createLootPile: async () => ({ ok: true, data: { tileId: "далеко" } }) } });
    game.user = helper;
    await chests(s);
    assert.deepEqual([s.tiles.length, s.flags[OWN].chestsPut], [0, [[1.5, 1.5, 0]]]);
  },
  async "у сундука нет хранилища — на его место встаёт новый"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона");
    game.actors.drop(box(a));
    // Без Gridventory заменить нечем: сундук остаётся.
    await s.create([picture(150)]);
    game.modules.delete("gridventory");
    await chests(s);
    assert.deepEqual([...s.tiles], [a]);
    gridventory();
    await s.create([picture(150)]);
    await chests(s);
    assert.deepEqual([inside(s), s.tiles.get(a.id)], [[[]], undefined]);
  },
  async "переведённый сундук — поверх ковра и с прежним именем"() {
    const s = newScene("s", { tiles: [{ _id: "rug", x: 350, y: 150, width: 300, height: 300, elevation: 0, sort: 5, flags: {} }, { _id: "old", x: 0, y: 0, width: 1, height: 1, flags: {} }] }), k = token(s, [thing("Меч")]), was = k.toObject;
    k.toObject = () => ({ ...was(), name: "Сундук барона" });
    assert.deepEqual(await chestsToTiles(s), { done: 1, failed: 0 });
    assert.deepEqual([s.tiles.at(-1).sort, s.tiles.at(-1).name], [6, "Сундук барона"]);
  },
  async "контейнер Мастера с нашим звуком остаётся токеном, а сундук прежних сборок переводится"() {
    const open = `modules/${OWN}/sounds/chest-open.mp3`, flags = { gridventory: { storage: { sounds: { open } } } };
    const s = newScene("s"), his = token(s, [thing("Укус")], { actorId: "mimic", flags });
    // Метку ему поставила прежняя версия модуля — за один звук.
    actor({ _id: "mimic", items: [thing("Укус")], flags: { [OWN]: { chest: true }, ...flags } });
    actor({ _id: "loot", flags: { gridventory: { systemRole: "lootPrototype" } } });
    token(s, [thing("Меч")], { actorId: "loot", flags });
    assert.deepEqual([await chestsToTiles(s), [...s.tokens], inside(s), !!game.actors.get("mimic")], [{ done: 1, failed: 0 }, [his], [["Меч"]], true]);
  },
  async "раскладка монет и размер сетки — прежние, лишний актёр уходит, чужой остаётся"() {
    const s = newScene("s"), grid = { cols: 8, rows: 6, coinLayout: { main: { x: 1 } } };
    // Свой актёр сундука (с меткой), актёр без метки, и связанный с токеном, но без метки: из него Мастер сделал своё.
    actor({ _id: "ours", flags: { [OWN]: { chest: true } } });
    actor({ _id: "alien" });
    actor({ _id: "his" });
    token(s, [thing("Меч")], { actorId: "ours", own: { gridventory: { ...grid, systemRole: "lootPrototype" } } });
    token(s, [thing("Щит")], { actorId: "alien" });
    token(s, [thing("Лук")], { actorId: "his", actorLink: true });
    assert.deepEqual(await chestsToTiles(s), { done: 2, failed: 0 });
    const { linkedTileUuid, storage, ...kept } = box(s.tiles[0]).flags.gridventory;
    assert.deepEqual([kept, linkedTileUuid], [{ ...grid, systemRole: "tileStorage" }, s.tiles[0].uuid]);
    assert.deepEqual([...["ours", "alien", "his"].map((id) => !!game.actors.get(id)), s.tokens.length], [false, true, true, 1]);
  },
  async "сцена в компендиум и обратно — с добычей"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона");
    const pack = newScene("p", { pack: "world.maps", tiles: [a.toObject()] });
    game.scenes.drop(pack);
    call("createScene", pack, {}, "gm");
    await settle();
    // Мир другой: ни прежней сцены, ни её хранилищ.
    game.scenes.drop(s);
    game.actors.length = 0;
    const back = newScene("b", { tiles: pack.tiles.map((t) => t.toObject()) });
    call("createScene", back, {}, "gm");
    await settle();
    assert.deepEqual([inside(back), "loot" in back.tiles[0].flags[OWN], box(back.tiles[0]).flags.gridventory.linkedTileUuid], [[["Корона"]], false, back.tiles[0].uuid]);
    // Удалили копию из компендиума — хранилища мира ни при чём, даже когда сцены с ними в мире не видно.
    game.scenes.drop(back);
    call("deleteScene", { pack: "world.maps", tiles: back.tiles });
    await settle();
    assert.equal(game.actors.length, 1);
  },
  async "сцену заменили целиком — сундуки со своей добычей, в компендиуме она снова в тайле"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона");
    // Повторная выгрузка в компендиум («слить») и «Import Data» в другую сцену: ядро её обновляет, а не создаёт.
    const pack = newScene("p", { pack: "world.maps", tiles: [a.toObject()] }), z = newScene("z", { tiles: [a.toObject()] });
    game.scenes.drop(pack);
    // Имя сменили, обновил сцену другой Мастер или сам модуль — не наше дело.
    call("updateScene", z, { name: "Дом" }, {}, "gm");
    call("updateScene", z, { tiles: [] }, {}, "helper");
    call("updateScene", z, { tiles: [] }, { [OWN]: true }, "gm");
    await settle();
    assert.equal(link(z.tiles[0]), link(a));
    for (const scene of [pack, z]) call("updateScene", scene, { tiles: [] }, {}, "gm");
    await settle();
    assert.deepEqual([pack.tiles[0].flags[OWN].loot.items[0].name, link(z.tiles[0]) === link(a), inside(z)], ["Корона", false, [["Корона"]]]);
    await z.tiles[0].delete();
    await settle();
    assert.deepEqual(inside(s), [["Корона"]]);
  },
  async "один сундук при ввозе не разложился — прочие целы, а его добычу вернёт обновление карты"() {
    const own = (x, name) => ({ x, y: 150, width: 100, height: 100, elevation: 0, levels: [L], flags: { [OWN]: { chest: { level: L, at: [x / 100, 1.5] }, loot: { _id: name, items: [thing(name)], system: { currency: {} }, flags: { gridventory: { systemRole: "tileStorage" } } } }, gridventory: { storageActorUuid: `Actor.${name}` } } });
    const s = newScene("s", { tiles: [own(150, "Корона"), own(350, "Меч")] }), { create } = Actor.implementation;
    const broken = (n) => (Actor.implementation.create = async (...a) => { if (!n--) throw new Error("сервер отказал"); return create(...a); });
    broken(0);
    call("createScene", s, {}, "gm");
    await settle();
    assert.deepEqual([inside(s), s.tiles.map((t) => "loot" in t.flags[OWN])], [[null, ["Меч"]], [true, false]]);
    const again = async () => { await s.create([picture(150), picture(350)]); await chests(s); };
    broken(0);
    await again();
    assert.deepEqual([inside(s), "loot" in s.tiles[0].flags[OWN]], [[null, ["Меч"]], true], "снова не вышло — ждёт следующего раза");
    Actor.implementation.create = create;
    await again();
    assert.deepEqual([inside(s), "loot" in s.tiles[0].flags[OWN]], [[["Корона"], ["Меч"]], false]);
  },
  async "чужой адрес хранилища не мешает прочим сундукам копии"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона"), b = await chest(s, 350, "Меч");
    box(a).flags.gridventory.linkedTileUuid = "Compendium.world.maps.Scene.x.Tile.y";
    const copy = newScene("c", { tiles: [a.toObject(), b.toObject()] });
    call("createScene", copy, {}, "gm");
    await settle();
    assert.deepEqual([box(copy.tiles[0]).flags.gridventory.linkedTileUuid, link(copy.tiles[1]) === link(b), inside(copy)], [copy.tiles[0].uuid, false, [["Корона"], ["Меч"]]]);
  },
  async "сцену копирует и удаляет один клиент, а не все сразу"() {
    const s = newScene("s"), a = await chest(s, 150, "Корона"), copy = newScene("c", { tiles: [a.toObject()] });
    game.user = helper;
    call("createScene", copy, {}, "gm");
    game.user = player;
    call("createScene", copy, {}, "player");
    await settle();
    assert.equal(link(copy.tiles[0]), link(a));
    game.scenes.drop(copy);
    call("deleteScene", s);
    await settle();
    assert.equal(game.actors.length, 1, "не активный Мастер хранилищ не удаляет");
    game.user = gm;
    // Обычный актёр мира, к которому Мастер привязал сундук, — не хранилище.
    box(a).flags.gridventory.systemRole = "sharedStorage";
    call("deleteScene", s);
    await settle();
    assert.equal(game.actors.length, 1);
    box(a).flags.gridventory.systemRole = "tileStorage";
    call("deleteScene", s);
    await settle();
    assert.equal(game.actors.length, 0);
  },
  async "контейнер Мастера с нашим звуком — не актёр сундука"() {
    const open = `modules/${OWN}/sounds/chest-open.mp3`, s = newScene("s");
    actor({ _id: "his", flags: { gridventory: { storage: { sounds: { open } } } } });
    actor({ _id: "old", flags: { "item-piles": { data: { openSound: open } } } });
    actor({ _id: "worn" });
    token(s, [], { actorId: "worn" });
    for (const f of once.ready) await Promise.resolve().then(f).catch(() => {});
    await settle();
    const mark = (id) => !!game.actors.get(id).flags[OWN]?.chest;
    assert.deepEqual([mark("his"), mark("old"), mark("worn")], [false, true, true]);
    assert.ok(["his", "old", "worn"].every((id) => game.actors.get(id).folder), "в папку сундуков — все");
  },
  async "видимость сундука проверяют по настоящему тайлу"() {
    // Чужая проверка, как у SUtils: зовёт `getFlag` у документа.
    const proto = { testVisibility: (points, { object } = {}) => { object?.document?.getFlag("sweetyutilities", "tokens"); return object ?? null; } };
    const fake = { id: "tile:box", document: { flags: {} } }, tile = { id: "box", document: { getFlag() {} } }, token = { id: "hero", document: { getFlag() {} } };
    const was = globalThis.canvas;
    globalThis.canvas = { tiles: { get: (id) => (id === "box" ? tile : undefined) } };
    try {
      assert.throws(() => proto.testVisibility({}, { object: fake }), "без подмены проверка падает");
      seeRealTile(proto);
      assert.equal(proto.testVisibility({}, { tolerance: 5, object: fake }), tile);
      assert.equal(proto.testVisibility({}, { object: token }), token, "остальное — как было");
      assert.equal(proto.testVisibility({}), null);
      // С libWrapper — через него, а не подменой в обход.
      const own = proto.testVisibility, calls = [];
      seeRealTile(proto, { register: (...a) => calls.push(a) });
      assert.equal(proto.testVisibility, own, "метод не тронут");
      const [[id, path, wrap, type]] = calls;
      assert.deepEqual([id, path.split(".").at(-1), type], [OWN, "testVisibility", "WRAPPER"]);
      assert.equal(wrap.call({}, (points, o) => [points, o.tolerance, o.object], 7, { tolerance: 5, object: fake })[2], tile);
      assert.deepEqual(wrap.call({}, (...a) => a, 7, undefined), [7, undefined], "без предмета — как было");
    } finally { globalThis.canvas = was; }
  },
};

const quiet = console.error, warn = console.warn;
console.error = console.warn = () => {};
let failed = 0;
for (const [name, run] of Object.entries(cases)) {
  try {
    reset();
    await run();
    console.log(`  ok  ${name}`);
  } catch (err) {
    failed++;
    console.log(`FAIL  ${name}: ${err.stack}`);
  }
}
Object.assign(console, { error: quiet, warn });
console.log(`пройдено ${Object.keys(cases).length - failed}, не пройдено ${failed}`);
process.exit(failed ? 1 : 0);
