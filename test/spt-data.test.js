'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { importData, readData, normalize } = require('../scripts/lab/spt-data');

const ids = ['bigmap', 'factory4_day', 'factory4_night', 'interchange', 'laboratory', 'labyrinth', 'lighthouse',
  'rezervbase', 'sandbox', 'sandbox_high', 'shoreline', 'tarkovstreets', 'terminal', 'woods'];
const globals = { config: { Stamina: {
  Capacity: 100, SprintDrainRate: 3, BaseRestorationRate: 2, SprintSensitivityLowerLimit: 0.6,
} } };

function location(id) {
  return {
    Enabled: id !== 'factory4_night',
    Scene: { path: id === 'terminal' ? '' : 'maps/' + id + '.bundle' },
    SpawnPointParams: id === 'terminal' ? [] : [
      { Categories: ['Bot'] },
      { Categories: ['Bot', 'Player'], Position: { x: 0, y: -3, z: 2 }, Rotation: 90 },
    ],
  };
}

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'spt-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'cache', 'spt.json');
  fs.writeFileSync(path.join(dir, 'globals.json'), JSON.stringify(globals));
  for (const id of ids) {
    const folder = path.join(dir, 'locations', id);
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(path.join(folder, 'base.json'), JSON.stringify(location(id)));
  }
  return { dir, file };
}

test('local database imports only player poses and keeps variant identities and empty scenes', async t => {
  const { dir, file } = fixture(t);
  t.mock.method(globalThis, 'fetch', () => assert.fail('Unexpected network request'));
  await importData(dir, file);
  const data = readData(file);
  assert.equal(data.source, 'local');
  assert.deepEqual(data.stamina, { capacity: 100, drain: 3, restore: 2, lower: 0.6 });
  assert.deepEqual(data.locations.map(l => l.id), ids);
  assert.deepEqual(data.locations.filter(l => l.map === 'factory').map(l => l.enabled), [true, false]);
  assert.deepEqual(data.locations.filter(l => l.map === 'ground-zero').map(l => l.id), ['sandbox', 'sandbox_high']);
  assert.deepEqual(data.locations.find(l => l.id === 'terminal'), {
    id: 'terminal', map: 'terminal', enabled: true, scene: '', spawns: [],
  });
  assert.deepEqual(data.locations[0], {
    id: 'bigmap', map: 'customs', enabled: true, scene: 'maps/bigmap.bundle', spawns: [{ x: 0, y: -3, z: 2, yaw: 90 }],
  });
});

test('bad input does not replace a working cache and bad caches fail on read', async t => {
  const { dir, file } = fixture(t);
  await importData(dir, file);
  const before = readData(file);
  const woods = location('woods');
  woods.SpawnPointParams[1].Rotation = null;
  fs.writeFileSync(path.join(dir, 'locations/woods/base.json'), JSON.stringify(woods));
  await assert.rejects(importData(dir, file), /woods/);
  assert.deepEqual(readData(file), before);
  before.stamina.lower = 1.5;
  fs.writeFileSync(file, JSON.stringify(before));
  assert.throws(() => readData(file), /stamina/i);
});

test('retain optional stable player IDs without treating arbitrary labels as IDs', async t => {
  const { dir, file } = fixture(t);
  const data = location('woods');
  const spawnId = 'c0dec0de-1234-4321-8000-0123456789ab';
  for (const Id of [spawnId.toUpperCase(), 'Zone', '00000000-0000-0000-0000-000000000000']) {
    data.SpawnPointParams.push({ ...data.SpawnPointParams[1], Id });
  }
  fs.writeFileSync(path.join(dir, 'locations/woods/base.json'), JSON.stringify(data));
  await importData(dir, file);
  const poses = readData(file).locations.find(l => l.id === 'woods').spawns;
  assert.deepEqual(poses.map(p => p.spawnId), [undefined, spawnId, undefined, undefined]);
});

test('only centered Scav spheres carry zone evidence and incomplete neighbours stay visible', () => {
  const props = { Center: { x: 0, y: 0, z: 0 }, Radius: 50 };
  const marker = { ...location('woods').SpawnPointParams[1], Sides: ['Savage'], BotZoneName: 'Camp',
    DelayToCanSpawnSec: 3, ColliderParams: { _parent: 'SpawnSphereParams', _props: props } };
  const variations = [{}, { Sides: ['Pmc'] }, { Sides: ['Savage', 'Pmc'] }, { DelayToCanSpawnSec: -1 },
    { ColliderParams: { ...marker.ColliderParams, _parent: 'SpawnBoxParams' } },
    { ColliderParams: { ...marker.ColliderParams, _props: { ...props, Center: { x: 1, y: 0, z: 0 } } } },
    { ColliderParams: { ...marker.ColliderParams, _props: { ...props, Radius: 0 } } }];
  const { spawns } = normalize('woods', { SpawnPointParams: variations.map(v => ({ ...marker, ...v })) });
  assert.equal(spawns.length, variations.length);
  assert.ok(spawns.every(p => p.zoneName === 'Camp'));
  assert.deepEqual(spawns[0].scav, { radius: 50, delay: 3, categories: ['Bot', 'Player'] });
  assert.ok(spawns.slice(1).every(p => p.scav === undefined));
});

test('unnamed Scav evidence requires explicit empty fields and a positive integer core', () => {
  const marker = { ...location('woods').SpawnPointParams[1], Sides: ['Savage'], CorePointId: 7,
    Infiltration: '', BotZoneName: '', DelayToCanSpawnSec: 4, ColliderParams: { _parent: 'SpawnSphereParams',
      _props: { Radius: 50, Center: { x: 0, y: 0, z: 0 } } } };
  const cases = [{}, { Sides: ['Pmc'] }, { BotZoneName: undefined }, { Infiltration: undefined },
    { Infiltration: 'West' }, { CorePointId: 0 }, { CorePointId: -1 }, { CorePointId: 0.5 }, { CorePointId: '7' }];
  const { spawns } = normalize('woods', { SpawnPointParams: cases.map(v => ({ ...marker, ...v })) });
  assert.deepEqual(spawns.map(p => p.core), [7, 7, 7, 7, 7, 0, undefined, undefined, undefined]);
  assert.equal(spawns[0].zoneName, '');
  assert.equal(spawns[0].coreSize, undefined);
  const withBot = CorePointId => normalize('woods', {
    SpawnPointParams: [marker, { CorePointId, Categories: ['Bot'] }],
  }).spawns[0].coreSize;
  assert.equal(withBot(7), 2);
  assert.equal(withBot(0), 1);
  assert.equal(withBot(undefined), undefined);
  assert.deepEqual(spawns[0].scav, { radius: 50, delay: 4, categories: ['Bot', 'Player'] });
  assert.ok(spawns.slice(1).every(p => p.scav === undefined));
  assert.ok(spawns.every(p => p.x === 0 && p.y === -3 && p.z === 2 && p.yaw === 90));
});

test('explicit fetch reads a single pinned SPT revision and rejects missing files', async t => {
  const { file } = fixture(t);
  const rev = 'fe74b07c6361e2c6d1532dc21ba1c3b981d88d93';
  const base = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/' + rev +
    '/Libraries/SPTarkov.Server.Assets/SPT_Data/database/';
  let offline = false;
  t.mock.method(globalThis, 'fetch', async url => {
    if (offline) return new Response(null, { status: 404 });
    assert.ok(url.startsWith(base));
    if (url === base + 'globals.json') return Response.json(globals);
    const [, id] = url.slice(base.length).match(/^locations\/([a-z0-9_]+)\/base\.json$/);
    return Response.json(location(id));
  });
  await importData('--fetch', file);
  assert.equal(readData(file).source, rev);
  offline = true;
  await assert.rejects(importData('--fetch', file), /404/);
  assert.equal(readData(file).source, rev);
});
