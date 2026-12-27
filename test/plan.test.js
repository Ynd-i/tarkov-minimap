'use strict';
// Plain-node checks for the boss spawn places and the "which map next" tier list.
// Run: node test/plan.test.js
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { bossPlaces, bossList } = require('../src/bosses.js');
const { build: buildBosses } = require('../scripts/build-boss-spawns.js');
const { planMaps, planTraders, standingOf, tierOf } = require('../src/plan.js');
const { DataStore, buildDataset, DATASET_VERSION, DATASET_OLDEST } = require('../src/data.js');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }
const near = (a, b, eps) => assert.ok(Math.abs(a - b) <= (eps || 1e-6), a + ' !~ ' + b);

// ---- boss spawn places ------------------------------------------------------------------------

const point = (zone, cats, x, z, y) => ({ BotZoneName: zone, Categories: cats, Position: { x, y: y || 0, z } });
const boss = (name, chance, zones, more) => Object.assign({ BossName: name, BossChance: chance, BossZone: zones, Time: -1, TriggerName: '', SpawnMode: ['regular', 'pve'] }, more || {});

test('boss build: boss points of a zone are clustered, other zones and plain bot points left alone', () => {
  const { out } = buildBosses({ testmap: {
    Id: 'TestMap',
    SpawnPointParams: [
      point('ZoneA', ['Bot', 'Boss'], 0, 0, 2), point('ZoneA', ['Bot', 'Boss'], 10, 0, 4), // 10 m apart: one place
      point('ZoneA', ['Bot', 'Boss'], 100, 0),                                             // another place
      point('ZoneA', ['Bot'], 300, 300),                                                  // not a boss point
      point('ZoneB', ['Bot', 'Boss'], -50, -50),
      point('', ['Player'], 5, 5),
    ],
    BossLocationSpawn: [boss('bossBully', 39, 'ZoneA')],
  } });
  const list = out.maps.testmap;
  assert.strictEqual(list.length, 1);
  assert.deepStrictEqual([list[0].boss, list[0].chance, list[0].places.length], ['Reshala', 39, 2]);
  assert.deepStrictEqual(list[0].places[0], { x: 5, z: 0, y: 3, zone: 'ZoneA', spread: 5 });
  assert.deepStrictEqual(list[0].places[1], { x: 100, z: 0, y: 0, zone: 'ZoneA' });
});

test('boss build: a zone without boss points falls back to its bot points', () => {
  const { out } = buildBosses({ m: {
    Id: 'm',
    SpawnPointParams: [point('ZoneGas', ['Bot'], 20, 20), point('ZoneGas', ['Player'], 500, 500)],
    BossLocationSpawn: [boss('bossBully', 39, 'ZoneGas,ZoneNowhere')],
  } });
  assert.deepStrictEqual(out.maps.m[0].places, [{ x: 20, z: 20, y: 0, zone: 'ZoneGas' }]);
});

test('boss build: what is no boss, never there or placeless is left out, and said so', () => {
  const { out, dropped } = buildBosses({ m: {
    Id: 'm',
    SpawnPointParams: [point('Z', ['Bot', 'Boss'], 1, 1), point('', ['Bot', 'Boss'], 9, 9)],
    BossLocationSpawn: [
      boss('pmcBEAR', 50, '', { SpawnMode: ['pve'] }),
      boss('gifter', 0, ''),
      boss('bossKolontay', 0, 'Z'),
      boss('bossPartisan', 30, '', { TriggerName: 'botEvent' }),
      boss('bossKnight', 20, 'Z', { SpawnMode: ['pve'] }),
      boss('bossKilla', 49, 'ZoneMissing'),
      boss('bossTagillaAgro', 100, ''), // no zone named: the points without a zone name
    ],
  } });
  assert.deepStrictEqual(out.maps.m.map((e) => e.boss), ['Tagilla']);
  assert.deepStrictEqual(out.maps.m[0].places, [{ x: 9, z: 9, y: 0, zone: '' }]);
  assert.ok(dropped.pmcBEAR && dropped.gifter && dropped.bossPartisan);
  assert.strictEqual(dropped.bossKolontay['chance 0'], 1);
  assert.strictEqual(dropped.bossKnight['not in the regular game'], 1);
  assert.strictEqual(dropped.bossKilla['no spawn point in the files'], 1);
});

test('boss build: waves in the same zone are one roll; a roll without a trigger tells more', () => {
  const { out } = buildBosses({ m: {
    Id: 'm',
    SpawnPointParams: [point('F1', ['Bot', 'Boss'], 0, 0), point('B', ['Bot', 'Boss'], 50, 50)],
    BossLocationSpawn: [
      boss('pmcBot', 35, 'F1', { TriggerName: 'interactObject', Time: 600 }),
      boss('pmcBot', 60, 'F1', { Time: 900 }),
      boss('pmcBot', 35, 'F1', { TriggerName: 'interactObject' }),
      boss('pmcBot', 45, 'B', { TriggerName: 'interactObject', Time: 450 }),
      boss('pmcBot', 40, 'B', { TriggerName: 'interactObject' }),
    ],
  } });
  const [f1, b] = out.maps.m;
  assert.deepStrictEqual([f1.boss, f1.chance, f1.trigger, f1.after], ['Raiders', 60, undefined, 900]);
  assert.deepStrictEqual([b.chance, b.trigger, b.after], [45, true, undefined]);
});

test('boss build: a zone that covers a wide area is merged into a handful of places', () => {
  const pts = [];
  for (let i = 0; i < 40; i++) pts.push(point('Wide', ['Bot', 'Boss'], (i % 8) * 60, Math.floor(i / 8) * 60));
  const { out } = buildBosses({ m: { Id: 'm', SpawnPointParams: pts, BossLocationSpawn: [boss('sectantPriest', 44, 'Wide')] } });
  const places = out.maps.m[0].places;
  assert.ok(places.length >= 2 && places.length <= 8, 'places: ' + places.length);
  assert.ok(places.every((p) => p.spread > 0), 'merged places say how far their points spread');
});

const BOSSES = { maps: {
  bigmap: [
    { boss: 'Reshala', chance: 39, places: [{ x: 178, z: 174, y: 1.7, zone: 'ZoneDormitory', spread: 18 }, { x: 201.8, z: -121.5, y: 1.8, zone: 'ZoneScavBase' }] },
    { boss: 'The Goons', chance: 20, places: [{ x: 201.8, z: -121.5, y: 1.8, zone: 'ZoneScavBase' }] },
    { boss: 'Cultists', chance: 20, places: [{ x: 201.8, z: -121.5, y: 1.8, zone: 'ZoneScavBase' }] },
  ],
  laboratory: [
    { boss: 'Raiders', chance: 60, after: 900, places: [{ x: 1, z: 1, y: 0, zone: 'F1' }] },
    { boss: 'Raiders', chance: 45, trigger: true, places: [{ x: 9, z: 9, y: -4, zone: 'B' }] },
  ],
} };

test('boss places: one entry per place, those who share it joined, likeliest first', () => {
  const places = bossPlaces(BOSSES, 'bigmap');
  assert.strictEqual(places.length, 2);
  assert.deepStrictEqual(places[0], { x: 178, y: 1.7, z: 174, zone: 'ZoneDormitory', who: [{ boss: 'Reshala', chance: 39 }], spread: 18, boss: 'Reshala', chance: 39 });
  assert.strictEqual(places[1].boss, 'Reshala / Cultists / The Goons');
  assert.strictEqual(places[1].chance, 39);
  assert.deepStrictEqual(places[1].who.map((w) => w.chance), [39, 20, 20]);
});

test('boss places: the map name is the game\'s own, any case; unknown maps and no data give nothing', () => {
  assert.strictEqual(bossPlaces(BOSSES, ' BigMap ').length, 2);
  assert.deepStrictEqual(bossPlaces(BOSSES, 'Woods'), []);
  assert.deepStrictEqual(bossPlaces(null, 'bigmap'), []);
  assert.deepStrictEqual(bossPlaces({}, 'bigmap'), []);
});

test('boss places: "only on a trigger" and "not before" are carried', () => {
  const [late, trig] = bossPlaces(BOSSES, 'laboratory');
  assert.deepStrictEqual([late.after, late.trigger], [900, undefined]);
  assert.deepStrictEqual([trig.after, trig.trigger], [undefined, true]);
  assert.deepStrictEqual(bossList(BOSSES, 'laboratory'), [{ boss: 'Raiders', chance: 60, places: 2 }]);
});

test('boss places: the bundled file has the well-known ones where the map says they are', () => {
  const real = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'data', 'boss-spawns.json'), 'utf8'));
  const rules = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'data', 'exit-rules.json'), 'utf8'));
  assert.deepStrictEqual(Object.keys(real.maps).sort(), Object.keys(rules.maps).sort(), 'the same map keys as the exit rules');
  const customs = bossPlaces(real, 'bigmap');
  // the three-storey dorms on Customs stand around x 180, z 150 (the map's own "Dorms" label)
  assert.ok(customs.some((p) => /Reshala/.test(p.boss) && Math.hypot(p.x - 180, p.z - 150) < 60), 'Reshala at the dorms');
  assert.ok(bossPlaces(real, 'Interchange').every((p) => p.boss === 'Killa' && p.chance > 0));
  assert.ok(bossPlaces(real, 'Woods').some((p) => p.boss === 'Shturman'));
  assert.ok(bossPlaces(real, 'TarkovStreets').some((p) => p.boss === 'Kaban'));
  assert.deepStrictEqual(bossPlaces(real, 'Sandbox'), [], 'no boss on Ground Zero under level 21');
  for (const list of Object.values(real.maps)) {
    for (const roll of list) {
      assert.ok(roll.boss && roll.chance > 0 && roll.chance <= 100 && roll.places.length > 0);
      for (const p of roll.places) assert.ok([p.x, p.y, p.z].every(Number.isFinite), JSON.stringify(p));
    }
  }
});

// ---- the tier list ----------------------------------------------------------------------------

const MAPS = [
  { key: 'customs', name: 'Customs', ids: ['mC'] },
  { key: 'woods', name: 'Woods', ids: ['mW'] },
  { key: 'factory', name: 'Factory', ids: ['mF', 'mFn'] },
  { key: 'shoreline', name: 'Shoreline', ids: ['mS'] },
];
const obj = (id, maps, more) => Object.assign({ id, type: 'visit', text: 'Do ' + id, optional: false, count: 0, maps }, more || {});
const task = (id, trader, standing, xp, objectives, more) => Object.assign({
  id, name: 'Task ' + id, trader, level: 1, kappa: false, xp,
  rep: standing ? [{ trader, standing }] : [], repOwn: standing || 0, objectives,
}, more || {});
const TASKS = [
  task('a', 'Prapor', 0.05, 10000, [obj('a1', ['mC']), obj('a2', ['mC'])]),
  task('b', 'Therapist', 0.03, 8000, [obj('b1', ['mC']), obj('b2', ['mW'])]),
  task('c', 'Prapor', 0.02, 30000, [obj('c1', ['mW']), obj('c2', [], { type: 'giveItem' })]),
  task('d', 'Skier', 0, 5000, [obj('d1', ['mF'])]),
  task('e', 'Jaeger', 0.1, 9000, [obj('e1', ['mS'])]),                       // not in progress
  task('f', 'Peacekeeper', 0.04, 7000, [obj('f1', ['mFn'], { optional: true }), obj('f2', [])]), // only optional work on a map
  task('g', 'Ragman', 0.01, 100, [obj('g1', [], { zones: [{ map: 'mS', x: 0, y: 0, z: 0 }] }), obj('g2', [], { locs: [{ map: 'mS', pts: [[1, 2, 3]] }] })]),
];
const ACTIVE = ['a', 'b', 'c', 'd', 'f', 'g'];

test('plan: one entry per map with open work, the best standing first', () => {
  const plan = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [] });
  assert.deepStrictEqual(plan.map((m) => m.key), ['customs', 'woods', 'shoreline', 'factory']);
  const customs = plan[0];
  // a counts in full (0.05), b half (0.015): 100 x 0.065 + (10000 + 4000) / 100000
  near(customs.score, 6.64, 1e-9);
  near(customs.rep, 0.08, 1e-9);
  assert.strictEqual(customs.xp, 18000);
  assert.strictEqual(customs.finishable, 1);
  assert.strictEqual(customs.by, 'standing');
  // woods: b half (0.015) + c in full (0.02; its hand-in belongs to no map)
  near(plan[1].score, 100 * 0.035 + (4000 + 30000) / 100000, 1e-9);
  // zones and item places put a requirement on a map just like its map list does
  assert.deepStrictEqual(plan[2].tasks.map((t) => [t.id, t.open, t.total]), [['g', 2, 2]]);
  // no standing: experience alone, far behind
  near(plan[3].score, 0.05, 1e-9);
});

test('plan: tiers are relative to the best map', () => {
  const plan = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [] });
  assert.deepStrictEqual(plan.map((m) => m.tier), ['S', 'A', 'C', 'C']); // 100 %, 58 %, 15 %, 1 %
  assert.deepStrictEqual([tierOf(8, 10), tierOf(7.9, 10), tierOf(5.5, 10), tierOf(3, 10), tierOf(2.9, 10), tierOf(0, 0)], ['S', 'A', 'A', 'B', 'C', 'C']);
});

test('plan: quests of a map are sorted by standing, then experience, and carry what is left to do', () => {
  const tasks = TASKS.concat([task('h', 'Mechanic', 0.05, 20000, [obj('h1', ['mC'])])]);
  const customs = planMaps({ tasks, maps: MAPS, active: ACTIVE.concat('h'), done: [] })[0];
  assert.deepStrictEqual(customs.tasks.map((t) => t.id), ['h', 'a', 'b']);
  const a = customs.tasks[1];
  assert.deepStrictEqual([a.rep, a.repOwn, a.xp, a.open, a.total, a.share, a.finishHere], [0.05, 0.05, 10000, 2, 2, 1, true]);
  assert.deepStrictEqual(a.objectives, [{ id: 'a1', text: 'Do a1' }, { id: 'a2', text: 'Do a2' }]);
  const b = customs.tasks[2];
  assert.deepStrictEqual([b.open, b.total, b.share, b.finishHere], [1, 1, 0.5, false]);
});

test('plan: requirements ticked off are out; a map with nothing left drops off the list', () => {
  const plan = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: new Set(['a1', 'b1', 'd1']) });
  assert.deepStrictEqual(plan.map((m) => m.key), ['woods', 'customs', 'shoreline']);
  const customs = plan[1];
  assert.deepStrictEqual(customs.tasks.map((t) => [t.id, t.open, t.total]), [['a', 1, 2]]);
  // b's remaining map work is now all on Woods: it counts in full there
  const b = plan[0].tasks.find((t) => t.id === 'b');
  assert.deepStrictEqual([b.share, b.finishHere], [1, true]);
  assert.deepStrictEqual(planMaps({ tasks: TASKS, maps: MAPS, active: ['a'], done: ['a1', 'a2'] }), []);
});

test('plan: quests not in progress and optional requirements do not count', () => {
  const plan = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [] });
  assert.ok(!plan.some((m) => m.tasks.some((t) => t.id === 'e' || t.id === 'f')));
  assert.deepStrictEqual(planMaps({ tasks: TASKS, maps: MAPS, active: [], done: [] }), []);
  assert.deepStrictEqual(planMaps({}), []);
});

test('plan: filters - one trader, and only quests that pay standing', () => {
  const prapor = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [], trader: 'Prapor' });
  assert.deepStrictEqual(prapor.map((m) => [m.key, m.tasks.map((t) => t.id)]), [['customs', ['a']], ['woods', ['c']]]);
  // a quest of another trader that pays standing with the wanted one is kept too
  const cross = TASKS.concat([task('x', 'Skier', 0, 0, [obj('x1', ['mS'])], { rep: [{ trader: 'Prapor', standing: 0.02 }, { trader: 'Skier', standing: -0.05 }] })]);
  assert.ok(planMaps({ tasks: cross, maps: MAPS, active: ACTIVE.concat('x'), done: [], trader: ['Prapor'] }).some((m) => m.tasks.some((t) => t.id === 'x')));
  assert.strictEqual(standingOf(cross[cross.length - 1]), 0.02, 'standing lost with another trader is not subtracted');
  const paying = planMaps({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [], onlyRep: true });
  assert.ok(!paying.some((m) => m.key === 'factory'), 'the quest without standing is gone, and its map with it');
});

test('plan: traders with open work, most standing first', () => {
  assert.deepStrictEqual(planTraders({ tasks: TASKS, maps: MAPS, active: ACTIVE, done: [], trader: 'Skier', onlyRep: true }), [
    { trader: 'Prapor', tasks: 2, rep: 0.07 },
    { trader: 'Therapist', tasks: 1, rep: 0.03 },
    { trader: 'Ragman', tasks: 1, rep: 0.01 },
    { trader: 'Skier', tasks: 1, rep: 0 },
  ]);
});

// ---- the data set: rewards, and caches from before them --------------------------------------

const RAW = {
  maps: { maps: { mC: { id: 'mC', nameId: 'bigmap', normalizedName: 'customs', name: 'mapname', extracts: [], transits: [] } } },
  traders: { p: { id: 'p', name: 'tp' }, s: { id: 's', name: 'ts' } },
  tasks: { questItems: {}, tasks: {
    q1: {
      id: 'q1', name: 'n1', trader: 'p', experience: 18500, objectives: [{ id: 'o1', type: 'visit', description: 'd1', maps: ['mC'], zones: [{ map: 'mC', position: { x: 1, y: 2, z: 3 } }] }],
      finishRewards: { traderStanding: [{ standing: 0.15, trader: 'p' }, { standing: -0.15, trader: 's' }], items: [] },
    },
    q2: { id: 'q2', name: 'n2', trader: 's', objectives: [{ id: 'o2', type: 'giveItem', description: 'd2', maps: [] }], finishRewards: { traderStanding: [] } },
  } },
  mapsEn: { mapname: 'Customs' }, tasksEn: { n1: 'First', n2: 'Second', d1: 'Go there', d2: 'Hand over' }, tradersEn: { tp: 'Prapor', ts: 'Skier' },
};

test('data set: a task carries its experience and the trader standing it pays', () => {
  const ds = buildDataset(RAW);
  assert.strictEqual(ds.version, DATASET_VERSION);
  const [q1, q2] = ds.tasks;
  assert.deepStrictEqual([q1.xp, q1.repOwn], [18500, 0.15]);
  assert.deepStrictEqual(q1.rep, [{ trader: 'Prapor', standing: 0.15 }, { trader: 'Skier', standing: -0.15 }]);
  assert.deepStrictEqual([q2.xp, q2.rep, q2.repOwn], [0, [], 0]);
});

function storeWith(dataset, fetchedAt) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-plan-'));
  fs.writeFileSync(path.join(dir, 'meta.json'), JSON.stringify({ fetchedAt: fetchedAt == null ? Date.now() : fetchedAt, lang: 'en' }));
  for (const mode of ['regular', 'pve']) fs.writeFileSync(path.join(dir, 'dataset_' + mode + '.json'), JSON.stringify(dataset));
  const ds = new DataStore({ cacheDir: dir, bundledDir: path.join(__dirname, '..', 'data'), fetch: null, lang: 'en' });
  const loaded = ds.loadCached();
  fs.rmSync(dir, { recursive: true, force: true });
  return { ds, loaded };
}

test('data set: a fresh cache loads and is current; mapQuests and the plan carry the rewards', () => {
  const { ds, loaded } = storeWith(buildDataset(RAW));
  assert.ok(loaded && !ds.outdated() && !ds.isStale());
  const [q] = ds.mapQuests('regular', 'customs');
  assert.deepStrictEqual([q.id, q.xp, q.repOwn, q.rep.length], ['q1', 18500, 0.15, 2]);
  const plan = ds.planFor('regular', ['q1', 'q2'], []);
  assert.deepStrictEqual(plan.map((m) => [m.key, m.name, m.tier, m.by, m.rep, m.tasks[0].id]), [['customs', 'Customs', 'S', 'standing', 0.15, 'q1']]);
  assert.deepStrictEqual(ds.planFor('regular', ['q1'], new Set(['o1'])), []);
  assert.deepStrictEqual(ds.planTraders('regular', ['q1', 'q2'], []), [{ trader: 'Prapor', tasks: 1, rep: 0.15 }]);
});

test('data set: a cache from before the rewards still loads, but asks for one fresh download', () => {
  const old = buildDataset(RAW);
  old.version = DATASET_OLDEST;
  for (const t of old.tasks) { delete t.xp; delete t.rep; delete t.repOwn; }
  const { ds, loaded } = storeWith(old);
  assert.ok(loaded && ds.hasData(), 'the app still starts with it, offline too');
  assert.ok(ds.outdated() && ds.isStale(), 'and fetches fresh data at the next chance');
  const [q] = ds.mapQuests('regular', 'customs');
  assert.deepStrictEqual([q.xp, q.rep, q.repOwn], [0, [], 0]);
  // without rewards the list is by the number of quests that can be moved forward
  const plan = ds.planFor('regular', ['q1'], []);
  assert.deepStrictEqual(plan.map((m) => [m.key, m.by, m.score, m.tier, m.rep]), [['customs', 'tasks', 1, 'S', 0]]);
});

test('data set: a cache older than that is not used', () => {
  const ancient = buildDataset(RAW);
  ancient.version = DATASET_OLDEST - 1;
  const { ds, loaded } = storeWith(ancient);
  assert.ok(!loaded && !ds.hasData() && ds.isStale());
});

process.on('beforeExit', () => console.log('\n' + n + ' checks passed'));
