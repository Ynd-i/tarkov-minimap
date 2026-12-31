'use strict';
// The offline builders of data/boss-spawns.json, exit-rules.json and plant-times.json.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { apiBosses } = require('../scripts/lib/bosses');
const { build: buildBosses } = require('../scripts/build-boss-spawns');
const { build: buildExits } = require('../scripts/build-exit-rules');
const { build: buildTimes } = require('../scripts/build-plant-times');

const near = (a, b, eps) => assert.ok(Math.abs(a - b) <= (eps || 1e-6), a + ' !~ ' + b);

// ---- boss spawn places ------------------------------------------------------------------------

const point = (zone, cats, x, z, y) => ({ BotZoneName: zone, Categories: cats, Position: { x, y: y || 0, z } });
const boss = (name, chance, zones, more) => Object.assign({ BossName: name, BossChance: chance, BossZone: zones, Time: -1, TriggerName: '', SpawnMode: ['regular', 'pve'] }, more || {});
const loc = { x: 14, z: 22, y: 1 };
const apiBoss = (spawnChance) => ({
  mob: 'bossKilla', spawnChance, spawnLocations: [{ chance: 0.1, positions: [loc] }],
});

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

test('boss chances use the map roll, skip invalid places, and distinguish floors and triggers', () => {
  const b = apiBoss(0.375);
  b.spawnLocations[0].positions.push({ ...loc, y: 6 }, null, { x: NaN, y: 2, z: 4 });
  const list = apiBosses({ bosses: [apiBoss(0), apiBoss(2), { ...b, mob: 'pmcBEAR' }, { ...b, spawnTrigger: 'switch' },
    { ...b, mob: 'ExUsecFree', spawnTime: 150 }, { ...b, mob: 'bossPartisan', spawnLocations: [] }] });
  assert.deepEqual(list.map((r) => [r.boss, r.chance, r.trigger, r.after]),
    [['Killa', 37.5, true, undefined], ['Rogues', 37.5, undefined, 150]]);
  assert.deepEqual(list[0].places.map((p) => p.y), [1, 6]);
  assert.deepEqual(apiBosses({ bosses: [] }), []);
  assert.equal(apiBosses({}), undefined);
});

test('updated coordinates require an unambiguous per-map match for every old spawn id', () => {
  const old = (Id, x, Infiltration) => ({ Id, Position: { x, z: 0 }, Infiltration, Categories: ['Player'], Sides: ['Pmc'] });
  const now = (zoneName, x) => ({ zoneName, position: { x, z: 0 }, categories: ['player'], sides: ['pmc'] });
  const files = { test: { SpawnPointParams: [old('a', 0, 'West'), old('b', 600, 'East')] } };
  const zones = (spawns) => buildExits(files, { t: { nameId: 'Test', spawns } }).maps.test.zones;
  assert.deepEqual(zones([now('b', 520), now('a', 100)]), { West: [[100, 0]], East: [[520, 0]] });
  for (const points of [[now('a', 100)], [now('a', 100), now('a', 105), now('b', 520)], [now('a', 600), now('b', 520)]]) {
    assert.deepEqual(zones(points), zones([]));
  }
});

test('plant times merge both sources', () => {
  const quest = (id) => ({ q: { conditions: { AvailableForFinish: [{ id, plantTime: 20 }] } } });
  assert.deepEqual(buildTimes(quest('a'), quest('b')).times, { a: 20, b: 20 });
});
