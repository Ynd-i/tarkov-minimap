'use strict';
// Plain-node checks for the quest route: order, choice of quests, what to bring.
// Run: node test/route.test.js
const assert = require('assert');
const { buildRoute, planRoute, rankQuests, bringList, setExit } = require('../src/route.js');
const { buildDataset } = require('../src/data.js');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }
const P = (x, z) => ({ x, y: 0, z });
const obj = (id, pts, more) => Object.assign({ id, type: 'visit', text: id, optional: false, points: pts }, more || {});
const task = (id, objectives, rep, xp) => ({ id, name: 'quest ' + id, trader: 'T', xp: xp || 0, rep: rep ? [{ trader: 'T', standing: rep }] : [], objectives });
const names = (r) => r.stops.map((s) => s.objs.map((o) => o.id).sort().join('+'));

test('order: from the spawn through all stops to the exit', () => {
  const tasks = [task('a', [obj('far', [P(300, 0)])]), task('b', [obj('near', [P(100, 0)])]), task('c', [obj('mid', [P(200, 0)])])];
  const r = buildRoute({ tasks, start: P(0, 0), exits: [{ id: 'e', name: 'E', x: 400, z: 0 }] });
  assert.deepStrictEqual(names(r), ['near', 'mid', 'far']);
  assert.deepStrictEqual(r.stops.map((s) => s.leg), [100, 100, 100]);
  assert.strictEqual(r.exit.id, 'e'); assert.strictEqual(r.total, 400);
});

test('order: another spawn turns the way round', () => {
  const tasks = [task('a', [obj('far', [P(300, 0)])]), task('b', [obj('near', [P(100, 0)])])];
  assert.deepStrictEqual(names(buildRoute({ tasks, start: P(400, 0), exits: [] })), ['far', 'near']);
});

test('order: matches trying every order, and the approximate way comes close on many stops', () => {
  let seed = 7; const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const all = (l) => (l.length < 2 ? [l] : l.flatMap((v, i) => all(l.filter((_, j) => j !== i)).map((r) => [v, ...r])));
  const d = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
  for (let k = 0; k < 8; k++) {
    const pts = Array.from({ length: 6 }, (_, i) => P(i * 130 + rnd() * 60, rnd() * 900));
    const start = P(rnd() * 800, rnd() * 900), exits = [{ id: 'x', x: 0, z: 0 }, { id: 'y', x: 800, z: 900 }];
    const r = buildRoute({ tasks: pts.map((p, i) => task('t' + i, [obj('o' + i, [p])])), start, exits });
    const best = Math.min(...all(pts).map((o) => o.reduce((s, p, i) => s + d(i ? o[i - 1] : start, p), 0) + Math.min(...exits.map((e) => d(e, o[5])))));
    assert.ok(Math.abs(r.cost - best) < 1e-6, r.cost + ' vs ' + best);
  }
  const line = Array.from({ length: 14 }, (_, i) => P(i * 100, 0));
  const long = buildRoute({ tasks: line.map((p, i) => task('t' + i, [obj('o' + i, [p])])), start: P(-100, 0), exits: [] });
  assert.strictEqual(Math.round(long.cost), 1400);
});

test('stops: places close together are one stop, named after the place on the map', () => {
  const tasks = [task('a', [obj('r1', [P(0, 0)]), obj('r2', [P(20, 10)])]), task('b', [obj('x', [P(300, 0)])])];
  const r = buildRoute({ tasks, start: P(-50, 0), exits: [], labels: [{ text: 'Dorms', x: 30, z: 0 }] });
  assert.deepStrictEqual(names(r), ['r1+r2', 'x']);
  assert.deepStrictEqual(r.stops.map((s) => s.name), ['Dorms', 'quest b']);
});

test('places: where any of several will do, the one on the way is taken', () => {
  const tasks = [task('a', [obj('goal', [P(400, 0)])]), task('b', [obj('truck', [P(-500, 0), P(200, 10), P(0, 700)])])];
  const r = buildRoute({ tasks, start: P(0, 0), exits: [] });
  assert.deepStrictEqual(names(r), ['truck', 'goal']);
  assert.strictEqual(r.stops[0].x, 200);
});

test('order: a quest item is found before it is placed', () => {
  const tasks = [task('a', [obj('put', [P(100, 0)], { type: 'plantQuestItem', qid: 'q' }), obj('find', [P(300, 0)], { type: 'findQuestItem', qid: 'q' })])];
  assert.deepStrictEqual(names(buildRoute({ tasks, start: P(0, 0), exits: [] })), ['find', 'put']);
});

test('done and optional requirements are no stops; nothing to do gives an empty route', () => {
  const tasks = [task('a', [obj('x', [P(1, 1)]), obj('y', [P(200, 1)], { optional: true })])];
  const r = planRoute({ tasks, done: ['x'], start: null, exits: [{ id: 'e', x: 0, z: 0 }] });
  assert.deepStrictEqual([r.stops, r.exit, r.quests], [[], null, []]);
});

test('choice: the best tiers make the way, a lower one joins only when it is near', () => {
  const tasks = [
    task('top', [obj('t', [P(500, 0)])], 0.75), task('onway', [obj('w', [P(250, 20)])], 0.01), task('off', [obj('o', [P(250, 600)])], 0.01), task('kill', [obj('k', [])], 0.01),
  ];
  const go = (picks) => planRoute({ tasks, start: P(0, 0), exits: [], picks });
  const r = go({});
  assert.deepStrictEqual(names(r), ['w', 't']);
  const q = Object.fromEntries(r.quests.map((x) => [x.id, x]));
  assert.deepStrictEqual([q.top.tier, q.onway.tier, q.top.in, q.onway.in, q.off.in, q.kill.in], ['S', 'C', true, true, false, true]);
  assert.ok(q.off.detour > 100);
  assert.deepStrictEqual(names(go({ off: 'in', top: 'out', onway: 'out' })), ['o']);
  assert.ok(!go({ kill: 'out' }).quests.find((x) => x.id === 'kill').in);
});

test('tiers: fixed steps of standing and experience', () => {
  const q = Object.fromEntries(rankQuests([task('s', [], 0.75), task('a', [], 0.25), task('x', [], 0, 65000), task('b', [], 0.1, 3000), task('c', [], 0.03, 3000)]).map((x) => [x.id, x.tier]));
  assert.deepStrictEqual(q, { s: 'S', a: 'A', x: 'A', b: 'B', c: 'C' });
});

test('choice: with no place for the best quests the next tier makes the way', () => {
  const r = planRoute({ tasks: [task('kill', [obj('k', [])], 0.1), task('low', [obj('l', [P(900, 0)])], 0.01)], start: P(0, 0), exits: [] });
  assert.deepStrictEqual(names(r), ['l']);
});

test('exit: kept while it can be used, replaced when it cannot', () => {
  const a = { id: 'a', name: 'A', x: 110, z: 0 }, b = { id: 'b', name: 'B', x: 400, z: 0 };
  const r = buildRoute({ tasks: [task('t', [obj('o', [P(100, 0)])])], start: P(0, 0), exits: [b] });
  assert.strictEqual(setExit(r, [a, b]).exit.id, 'b');
  assert.strictEqual(setExit(r, [a]).exit.id, 'a');
  assert.strictEqual(r.total, 110);
});

test('bring: markers add up, a key counts once, each knows its stops', () => {
  const tasks = [
    task('a', [obj('m1', [P(0, 0)], { bring: { items: ['ms'], n: 1, keys: [['key']] } })]),
    task('b', [obj('m2', [P(300, 0)], { bring: { items: ['ms'], n: 2, keys: [['key']] } }), obj('old', [P(0, 0)], { bring: { items: ['x'], n: 1 } })]),
    task('c', [obj('kill', [], { bring: { gear: ['gun'], from: 21, to: 4 } })]),
  ];
  const r = buildRoute({ tasks, done: ['old'], start: P(-10, 0), exits: [] });
  const b = bringList(tasks, ['old'], r.stops);
  assert.deepStrictEqual(b.items, [{ key: 'i:ms', ids: ['ms'], n: 3, stops: [1, 2] }]);
  assert.deepStrictEqual(b.keys, [{ key: 'k:key', ids: ['key'], n: 1, stops: [1, 2] }]);
  assert.deepStrictEqual(b.gear, [{ task: 'c', obj: 'kill', ids: ['gun'], from: 21, to: 4 }]);
});

test('data set: what a requirement asks for is kept', () => {
  const ds = buildDataset({ maps: { maps: {} }, traders: {}, tasks: { tasks: { t: { id: 't', name: 't', objectives: [
    { id: 'm', type: 'mark', count: 1, markerItem: 'ms', requiredKeys: [['k1', 'k2']] },
    { id: 'g', type: 'giveItem', count: 3, items: ['no'] },
    { id: 's', type: 'shoot', count: 5, usingWeapon: ['w'], wearing: [[{ id: 'h', name: 'H' }]], timeFromHour: 21, timeUntilHour: 4 },
    { id: 'd', type: 'shoot', count: 5, timeFromHour: 0, timeUntilHour: 0 },
  ] } } } });
  const o = Object.fromEntries(ds.tasks[0].objectives.map((x) => [x.id, x.bring]));
  assert.deepStrictEqual(o, { m: { items: ['ms'], n: 1, keys: [['k1', 'k2']] }, g: undefined, s: { gear: ['w', 'h'], from: 21, to: 4 }, d: undefined });
});

process.on('beforeExit', () => console.log('\n' + n + ' checks passed'));
