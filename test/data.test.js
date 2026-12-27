'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DataStore, MODES, DATASET_VERSION, dataMode, mapSpawns } = require('../src/data');
const { apiBosses, placesForRolls } = require('../src/bosses');
const { Progress } = require('../src/progress');
const { createProjection } = require('../renderer/geo');
const { build } = require('../scripts/build-plant-times');

const loc = { x: 14, z: 22, y: 1 };
const boss = (spawnChance) => ({
  mob: 'bossKilla', spawnChance, spawnLocations: [{ chance: 0.1, positions: [loc] }],
});
const rates = { regular: 0.55, pve: 0.75, 'pvp-season': 0.3 };
function fixture(t) {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-data-'));
  t.after(() => fs.rmSync(cacheDir, { recursive: true, force: true }));
  const errors = new Set();
  const opts = {
    cacheDir, bundledDir: path.join(__dirname, '..', 'data'),
    fetch: async (url) => {
      const [, mode, part] = new URL(url).pathname.split('/');
      if (!MODES.includes(mode) || errors.has(mode)) throw new Error('unavailable');
      const map = { id: 'm', scenePath: 'maps/end_of_line_preset.bundle', nameId: 'End_of_line',
        name: 'End of the Line', normalizedName: 'end-of-the-line',
        extracts: [{ id: 'exit', position: loc, faction: 'pmc' }], transits: [{ id: 2, position: loc }],
        spawns: [{ position: loc, categories: ['player'], sides: ['all'] }], bosses: [boss(rates[mode])] };
      const task = { id: mode, name: 'Test', objectives: [
        { id: 'known', type: 'mark', zones: [{ map: 'm', position: loc }], plantTime: 12 },
        { id: 'other', type: 'plantItem', zones: [{ map: 'm', position: loc }] },
      ] };
      const data = part === 'maps' ? { maps: { m: map } } : part === 'tasks' ? { tasks: { t: task } } : {};
      return { ok: true, json: async () => ({ data }) };
    },
  };
  const ds = new DataStore(opts);
  ds.loadCached();
  return { ds, errors, opts };
}

test('mode changes and offline restarts retain separate quests, odds, and map markers', async (t) => {
  const { ds, opts } = fixture(t);
  assert.equal(await ds.refresh(), true);
  const cached = new DataStore({ ...opts, fetch: null });
  assert.equal(cached.loadCached(), true);
  assert.equal(cached.isStale(), false);
  assert.deepEqual(['Regular', 'Pve', 'PvpSeason'].map(dataMode), MODES);
  for (const mode of MODES) {
    const bundle = await cached.mapBundle('end-of-the-line', mode);
    assert.equal(bundle.bosses[0].chance, Math.round(100 * rates[mode]));
    assert.equal(bundle.spawns.length, 1);
    assert.equal(cached.dataset(mode).tasks[0].id, mode);
    assert.equal(cached.dataset(mode).version, DATASET_VERSION);
  }
  cached.datasets.regular.version = 6;
  assert.ok(cached.isStale() && cached.hasData());
});

test('failed refresh keeps good data, a seasonal outage cannot block other profiles', async (t) => {
  const { ds, errors } = fixture(t);
  errors.add('pvp-season');
  assert.equal(await ds.refresh(), true);
  assert.match(ds.meta.seasonError, /PvP/);
  assert.equal(ds.dataset('pvp-season'), ds.dataset('regular'));
  errors.clear();
  await ds.refresh();
  assert.equal(ds.meta.seasonError, null);
  const season = ds.dataset('pvp-season');
  errors.add('pvp-season');
  await ds.refresh();
  assert.equal(ds.dataset('pvp-season'), season);
  const before = ds.dataset('regular');
  errors.add('pve');
  assert.equal(await ds.refresh(), false);
  assert.equal(ds.dataset('regular'), before);
});

test('End of the Line resolves from both log formats and yields to a published drawing', async (t) => {
  const { ds } = fixture(t);
  await ds.refresh();
  const key = 'end-of-the-line';
  assert.equal(ds.resolveScene('maps/end_of_line_preset.bundle').key, key);
  assert.equal(ds.resolveNameId('end_of_line').key, key);
  const b = await ds.mapBundle(key, 'regular');
  assert.ok(b.def.grid && b.svg.includes('25 m grid'));
  assert.equal(b.extracts.length, 1);
  assert.equal(b.transits.length, 1);
  const proj = createProjection(b.def);
  const rect = proj.rectOf(b.def.bounds);
  const [u, v] = proj.project(loc.x, loc.z);
  assert.ok(Math.abs((u - rect.u0) / rect.w * 350 - (125 - loc.x)) < 0.001);
  assert.ok(Math.abs((v - rect.v0) / rect.h * 300 - (150 + loc.z)) < 0.001);
  ds.setMapDefs([{ normalizedName: key, maps: [{ ...b.def, projection: 'interactive', tilePath: 'tiles' }] }]);
  assert.equal(ds.mapDefs.length, 1);
  assert.equal((await ds.mapBundle(key, 'regular')).def.grid, false);
});

test('boss chances use the map roll, skip invalid places, and distinguish floors and triggers', () => {
  const b = boss(0.375);
  b.spawnLocations[0].positions.push({ ...loc, y: 6 }, null, { x: NaN, y: 2, z: 4 });
  const list = apiBosses({ bosses: [boss(0), boss(2), { ...b, mob: 'pmcBEAR' }, { ...b, spawnTrigger: 'switch' },
    { ...b, mob: 'ExUsecFree', spawnTime: 150 }, { ...b, mob: 'bossPartisan', spawnLocations: [] }] });
  const places = placesForRolls(list);
  assert.equal(places.length, 2);
  assert.deepEqual(places[0].who, [{ boss: 'Killa', chance: 37.5, trigger: true }, { boss: 'Rogues', chance: 37.5, after: 150 }]);
  assert.deepEqual(apiBosses({ bosses: [] }), []);
  assert.equal(apiBosses({}), undefined);
});

test('an explicit empty boss list wins over offline markers and map variants stay distinct', async (t) => {
  const { ds } = fixture(t);
  await ds.refresh();
  const m = ds.dataset('regular').maps.m;
  delete m.bosses;
  assert.ok((await ds.mapBundle('end-of-the-line', 'regular')).bosses.length);
  m.bosses = [];
  assert.deepEqual((await ds.mapBundle('end-of-the-line', 'regular')).bosses, []);
  ds.datasets.regular.maps.second = { ...m, normalizedName: 'end-of-the-line-alt', id: 'second', extracts: [], transits: [],
    bosses: apiBosses({ bosses: [boss(0.8)] }) };
  const variant = await ds.mapBundle('end-of-the-line', 'regular', 'second');
  assert.equal(variant.bosses[0].chance, 80);
  assert.equal(variant.extracts.length, 1);
});

test('new PMC starts draw without inventing a spawn side', () => {
  const rules = { zones: { East: [[1, 2], [20, 20]], West: [[20, 20]] } };
  const places = mapSpawns([[1, 2], [20, 20], [90, 90]], rules);
  assert.deepEqual(places.map((p) => p.zone), ['East', '', '']);
  assert.deepEqual(mapSpawns([], rules), []);
  assert.deepEqual(mapSpawns(undefined, rules).map((p) => p.zone), ['East', 'East', 'West']);
});

test('timers from the feed take precedence and unverified durations never clear markers', async (t) => {
  const { ds } = fixture(t);
  await ds.refresh();
  const objectives = (times) => ds.mapQuests('regular', 'end-of-the-line', times)[0].objectives;
  const [known, missing] = objectives({ known: 99 });
  assert.equal(known.plantTime, 12);
  assert.equal(missing.editableTime, true);
  const run = (o, seconds) => {
    const pr = new Progress();
    pr.setObjectives([o]);
    const p = { ...loc, real: true, slack: 0 };
    return pr.leg({ watched: true, err: 0, points: [{ ...p, t: 0 }, { ...p, t: 1000 * seconds }] });
  };
  assert.deepEqual(run(known, 11), []);
  assert.equal(run(known, 12)[0].how, 'planted');
  assert.equal(run(missing, 31)[0].how, 'checked');
  assert.equal(run(objectives({ other: 15 })[1], 15)[0].how, 'planted');
  const quest = (id) => ({ q: { conditions: { AvailableForFinish: [{ id, plantTime: 20 }] } } });
  assert.deepEqual(build(quest('a'), quest('b')).times, { a: 20, b: 20 });
});
