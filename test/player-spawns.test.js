'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { collect, load, readPlayerSpawns } = require('../scripts/lab/player-spawns');
const { presets, presetFor } = require('../src/geometry-presets');

const modes = ['regular', 'pve', 'pvp-season'];
const position = { x: 2.123456, y: -3.1, z: 8.99999 };
const player = { categories: ['bot', 'Player'], sides: ['scav'], zoneName: 'a', position };
const map = (nameId, scene, spawns = [player]) => ({
  nameId, id: nameId + '-id', scenePath: scene && 'maps/' + scene + '.bundle', spawns,
});
const feeds = maps => Object.fromEntries(modes.map(mode => [mode, JSON.stringify({ data: { maps } })]));
const spt = {
  source: 'local',
  locations: [{ id: 'factory4_night', map: 'factory', enabled: false,
    scene: 'maps/factory_night_preset.bundle', spawns: [{ ...position, yaw: 0 }] }],
};

test('scene filenames select exact variants and safely ignore missing and unknown inputs', () => {
  for (const [stem, preset] of Object.entries(presets)) {
    assert.equal(presetFor('maps/' + stem + '.bundle'), preset);
    assert.equal(presetFor('Maps\\' + stem.toUpperCase() + '.BUNDLE'), preset);
  }
  for (const input of ['', null, undefined, {}, 'maps/other.bundle', 'constructor', 'sandbox_preset.bin']) {
    assert.equal(presetFor(input), null);
  }
});

test('preserve distinct sources and raw player positions, duplicates, sides and unknown headings', () => {
  const entries = [
    { categories: ['bot'] }, player, player, { ...player, sides: ['pmc'] }, { ...player, sides: ['all'] },
    { ...player, sides: ['none'], position: { x: 0, z: 0 } },
  ];
  const { locations } = collect(spt, feeds([map('factory4_night', 'factory_night_preset', entries)]));
  assert.deepEqual(locations.map(l => l.source), ['spt', ...modes]);
  assert.ok(locations.every(l => l.id === 'factory4_night' && l.preset === 'factory-night'));
  assert.equal(locations[0].enabled, false);
  assert.equal(locations[0].spawns[0].yaw, 0);
  for (const { spawns } of locations.slice(1)) {
    assert.deepEqual(spawns.map(p => p.sides[0]), ['scav', 'scav', 'pmc', 'all', 'none']);
    assert.deepEqual(spawns[0], { ...position, yaw: null, sides: ['scav'], categories: player.categories, zoneName: 'a' });
    assert.equal(spawns[4].y, null);
    assert.equal(spawns[4].yaw, null);
  }
});

test('keep variants separate and report empty, unknown, failed and unpublished locations', () => {
  const maps = [
    map('Sandbox_high', 'sandbox_high_preset'), map('End_of_line', 'end_of_line_preset'),
    map('Labyrinth', 'labyrinth_preset'), map('Unknown', null), map('Unused', 'unused_preset'),
    map('Terminal', 'terminal_preset', []),
  ];
  const manifest = { maps: {
    'sandbox-high': { status: 'partial' }, 'end-of-line': { status: 'exported' }, 'the-labyrinth': { status: 'failed' },
    'factory-event': { status: 'exported' }, 'factory-night': { status: 'exported' }, terminal: { status: 'exported' },
  } };
  const { locations, unavailable } = collect(spt, feeds(maps), manifest);
  assert.deepEqual(locations.filter(l => l.source === 'regular').map(l => l.preset),
    ['sandbox-high', 'end-of-line', 'the-labyrinth', null, null, 'terminal']);
  assert.deepEqual(unavailable.filter(l => l.source === 'regular').map(l => l.id),
    ['Labyrinth', 'Unknown', 'Unused', 'Terminal']);
  assert.deepEqual(unavailable.filter(l => !l.source).map(l => l.preset), ['factory-event', 'terminal']);
});

test('invalid player coordinates and incomplete feeds fail before use', () => {
  const bad = { ...player, position: { x: '2', y: 1, z: 2 } };
  assert.throws(() => collect(spt, feeds([map('Woods', 'woods_preset', [bad])])), /regular\/Woods/);
  assert.throws(() => collect(spt, feeds([])), /Empty maps/);
  assert.throws(() => collect(spt, feeds([map('Woods', 'woods_preset', [{}])])), /categories/);
});

test('scene and co-op markers add separate diagnostics while retaining gaps in public coverage', () => {
  const marker = { ...position, yaw: 315, level: 17, pathId: '9007199254740993' };
  const ordinary = feeds([map('factory4_day', 'factory_day_preset')]);
  const event = { scene: 'maps/factory_event_preset.bundle', missingScenes: 0,
    standard: [marker], coop: [{ ...marker, pathId: '42' }] };
  const withMarkers = manifest => collect(spt, ordinary, manifest, JSON.stringify({
    version: 1, unity: 'test', levels: 2, maps: { 'factory-event': event },
  }));
  const result = withMarkers();
  assert.deepEqual(result.locations.slice(-2).map(l => [l.source, l.preset, l.spawns[0].pathId]),
    [['scene', 'factory-event', marker.pathId], ['scene-coop', 'factory-event', '42']]);
  assert.equal(result.sources.scene.sha256, result.sources['scene-coop'].sha256);
  assert.ok(result.unavailable.some(l => l.preset === 'factory-event' && l.reason === 'no published player records'));
  assert.throws(() => withMarkers({ maps: { 'factory-event': { unity: 'different' } } }), /do not match/);
  event.standard[0].yaw = null;
  assert.throws(withMarkers, /Invalid player spawn/);
  event.scene = 'maps/factory_night_preset.bundle';
  assert.throws(withMarkers, /Invalid marker group/);
});

test('zone evidence remains separate from player records and requires a complete matching layout', () => {
  const marker = { ...position, yaw: 270, level: 2, pathId: '4', zone: 'Scav zone',
    spawnId: 'abcd1234-1111-2222-3333-111122223333', delay: 0, radius: 20, categoryMask: 3 };
  const ordinary = feeds([map('factory4_night', 'factory_night_preset')]);
  function read(override = {}, missingScenes = 0) {
    const row = { scene: 'maps/factory_night_preset.bundle', standard: [], coop: [],
      zoneMarkers: [{ ...marker, ...override }], missingScenes };
    return collect(spt, ordinary, null, JSON.stringify({
      version: 1, unity: 'test', levels: 1, maps: { 'factory-night': row },
    })).locations;
  }
  const [legacy, ...publicModes] = read();
  assert.deepEqual(legacy.zoneMarkers, [marker]);
  assert.deepEqual(legacy.spawns, spt.locations[0].spawns);
  assert.equal(publicModes.length, 3);
  assert.ok(publicModes.every(l => l.zoneMarkers === undefined && l.spawns.length === 1));
  assert.equal(read({}, 1)[0].zoneMarkers, undefined);
  for (const bad of [{ spawnId: 'label' }, { zone: ' ' }, { delay: null }, { radius: 0 },
    { level: -1 }, { pathId: 'invalid' }, { categoryMask: 2 }]) assert.throws(() => read(bad), /Invalid zone/);
});

test('explicit fetch caches the three map feeds, offline runs are read-only and failures preserve output', async t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'spawn-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const file = path.join(root, 'lab/player-spawns.json');
  fs.mkdirSync(path.dirname(file));
  const variants = {
    bigmap: 'customs', factory4_day: 'factory', factory4_night: 'factory', interchange: 'interchange',
    laboratory: 'the-lab', labyrinth: 'the-labyrinth', lighthouse: 'lighthouse', rezervbase: 'reserve',
    sandbox: 'ground-zero', sandbox_high: 'ground-zero', shoreline: 'shoreline',
    tarkovstreets: 'streets-of-tarkov', terminal: 'terminal', woods: 'woods',
  };
  fs.writeFileSync(path.join(root, 'lab/spt.json'), JSON.stringify({
    source: 'local', stamina: { capacity: 100, drain: 4, restore: 5, lower: 0.5 },
    locations: Object.entries(variants).map(([id, name]) => ({ id, map: name, scene: '', enabled: true, spawns: [] })),
  }));
  const urls = [];
  let online = true;
  t.mock.method(globalThis, 'fetch', async url => {
    urls.push(url);
    return online ? Response.json({ data: { maps: [map('Woods', 'woods_preset')] } }) : new Response('', { status: 503 });
  });
  await assert.rejects(load({ root }), /--fetch/);
  assert.equal(urls.length, 0);
  const data = await load({ root, download: true, write: true });
  assert.deepEqual(urls, modes.map(m => 'https://json.tarkov.dev/' + m + '/maps'));
  assert.deepEqual(readPlayerSpawns(file), data);
  online = false;
  assert.deepEqual(await load({ root }), data);
  assert.equal(urls.length, 3);
  await assert.rejects(load({ root, download: true, write: true }), /503/);
  assert.deepEqual(readPlayerSpawns(file), data);
  data.locations.at(-1).spawns[0].yaw = 'north';
  fs.writeFileSync(file, JSON.stringify(data));
  assert.throws(() => readPlayerSpawns(file), /Invalid player spawn/);
  await load({ root });
  assert.throws(() => readPlayerSpawns(file), /Invalid player spawn/);
});
