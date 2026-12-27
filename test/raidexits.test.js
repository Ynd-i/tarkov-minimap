'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { FolderReader } = require('../src/logs.js');
const { ScreenshotWatcher } = require('../src/screens.js');
const { character, noteCharacter, noteSpawn, settleSpawn, orderScope, raidExits, routeExits } = require('../src/raidexits.js');
const { visible, shortName } = require('../renderer/exits.js');
const { build } = require('../scripts/build-exit-rules.js');
const { matchPanel, parsePanel } = require('../src/exitpanel.js');
const order = require('../data/exit-order.json');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }
const pmc = '5f0000000000000000aabbd0', scav = '5f0000000000000000aabbd1';
const raid = (over) => ({ sceneT: 1000, startT: 10000, side: 'pmc', zone: null, zoneBy: null, hidden: [], ...over });
const exit = (id, key, faction = 'pmc') => ({ id, key, faction, name: key });
const map = {
  nameId: 'test', sides: ['West', 'East'],
  rules: {
    zones: { West: [[0, 0]], East: [[600, 0]] },
    exits: { dock: { entry: ['East'] }, bridge: { entry: ['West'] }, car: { chance: 50, needs: 'paid' }, closed: { chance: 0 } },
  },
  extracts: [
    exit('d', 'Dock'), exit('b', 'Bridge'), exit('d', 'Scav Dock', 'scav'),
    exit('s', 'Scav Hut', 'scav'), exit('h', 'Hatch', 'shared'), exit('c', 'Car'), exit('x', 'Closed'), exit('u', 'New'),
  ],
};
const info = (r, saved = {}) => raidExits(map, r, saved, order);
const names = (i, show = {}) => map.extracts.filter((e) => visible(e, i, show)).map((e) => e.name);
const event = (ms, type, text) => '2026-02-10 23:40:03.' + ms + '|1.4.0.0.49581|Info|' + type + '|' + text;

test('a first Scav raid needs only the selected base profile and the network creation line', () => {
  const reader = new FolderReader({}), events = [];
  reader.parseApp([
    event('100', 'application', 'CompleteSelectedProfile ProfileId:' + pmc + ' AccountId:1'),
    event('200', 'application', 'TRACE-NetworkGameCreate profileStatus: Profileid: ' + scav + ', Status: Busy, Location: Woods'),
  ], events);
  const r = raid({ side: null }), seen = new Set();
  noteCharacter(r, events[0], seen);
  assert.equal(character(r), null);
  noteCharacter(r, events[1], seen);
  assert.equal(character(r), 'scav');
  assert.deepEqual(names(info(r)), ['Scav Dock', 'Scav Hut', 'Hatch']);
});

test('out-of-order base profiles refine an inference but never override explicit raid evidence', () => {
  const r = raid({ side: null }), seen = new Set();
  const selected = { kind: 'selected', profile: pmc, t: 500 };
  noteCharacter(r, { kind: 'location', profile: scav, t: 3000 }, seen);
  noteCharacter(r, selected, seen);
  assert.equal(character(r), 'scav');
  noteCharacter(r, { kind: 'character', side: 'pmc', profile: pmc, t: 800 }, seen);
  assert.equal(character(r), 'scav', 'a previous scene cannot change the character');
  const other = raid({ side: null });
  noteCharacter(other, { kind: 'character', side: 'pmc', profile: scav, t: 9990 }, seen);
  noteCharacter(other, selected, seen);
  noteCharacter(other, { kind: 'transit', count: 0, profile: scav, t: 10100 }, seen);
  assert.equal(character(other), 'pmc');
});

test('local PMC exit setup identifies the character, without mistaking the Scav mask for a list', () => {
  const reader = new FolderReader({}), events = [];
  const message = '[exfiltration] PMC scav exits applied (' + pmc + '): mask is 0, no scav exits';
  reader.parseOutput([event('110', 'output', message), event('120', 'output', 'application|' + message),
    event('121', 'output', message.replace(pmc, 'broken')), 'CommonAssets.Scripts.Game.ExfiltrationController:EligiblePoints(Profile, Int32)'], events);
  assert.equal(events.length, 1);
  const r = raid({ side: null });
  noteSpawn(r, { x: 2, z: 0, t: 11000 });
  assert.equal(settleSpawn(r, map), false);
  noteCharacter(r, events[0], new Set());
  assert.equal(settleSpawn(r, map), true);
  assert.deepEqual([character(r), r.zone, info(r).listed], ['pmc', 'West', false]);
  assert.deepEqual(names(info(r)), ['Bridge', 'Hatch', 'Car', 'New']);
  assert.deepEqual(names(info(r), { shared: false, exitsExtra: false }), ['Bridge', 'New']);
});

test('both local and online transits bypass spawn filtering and saved orders', () => {
  const reader = new FolderReader({}), events = [];
  reader.parseApp([
    event('200', 'application', '[Transit] Flag:Common, RaidId:test, Count:1, Locations:Woods -> Factory ->'),
    event('201', 'application', '[Transit] \x60' + pmc + '\x60 Count:2, EventPlayer:False'),
  ], events);
  assert.deepEqual(events.map((e) => e.count), [1, 2]);
  assert.equal(events[1].profile, pmc);
  for (const ev of events) {
    const r = raid({ zone: 'West' });
    noteCharacter(r, ev, new Set());
    noteSpawn(r, { x: 0, z: 0, t: 11000 });
    assert.equal(settleSpawn(r, map), false);
    const i = info(r, { exitOrder: { test: { West: { bridge: 1 }, '*': { dock: 1 } } } });
    assert.equal(i.zone, null);
    assert.deepEqual(names(i), ['Dock', 'Bridge', 'Hatch', 'Car', 'New']);
    assert.equal(orderScope(map, r, []), null);
  }
});

test('only the earliest opening fix settles a spawn, including one just before the start line', () => {
  const r = raid({ startT: null });
  assert.equal(noteSpawn(r, { x: 0, z: 0, t: 900 }), false);
  noteSpawn(r, { x: 600, z: 0, t: 9900 });
  assert.equal(settleSpawn(r, map), false);
  r.startT = 10000;
  assert.equal(settleSpawn(r, map), true);
  assert.equal(r.zone, 'East');
  assert.equal(noteSpawn(r, { x: 0, z: 0, t: 12000 }), false);
  assert.deepEqual(names(info(r)), ['Dock', 'Hatch', 'Car', 'New']);
  const late = raid();
  noteSpawn(late, { x: 0, z: 0, t: 35000 });
  assert.equal(settleSpawn(late, map, [{ x: 1, z: 0, zone: 'West' }]), false);
  assert.equal(info(late).zone, null);
});

test('ambiguous positions keep both sides and cannot pick a distant learned correction', () => {
  const r = raid();
  noteSpawn(r, { x: 300, z: 0, t: 29000 });
  assert.equal(settleSpawn(r, map, [{ x: 205, z: 0, zone: 'West' }]), false);
  assert.ok(names(info(r)).includes('Dock') && names(info(r)).includes('Bridge'));
  assert.equal(noteSpawn(r, { x: 0, z: 0, t: 10500 }), true, 'an earlier fix arrived out of order');
  assert.equal(settleSpawn(r, map), true);
  assert.equal(r.zone, 'West');
  r.zone = null;
  r.zoneBy = 'user';
  assert.equal(settleSpawn(r, map), false, 'the player chose all sides');
});

test('the first screenshot after start is only spawn evidence, the most recent still locates the player', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-spawn-')), watcher = new ScreenshotWatcher(dir);
  try {
    const t = Date.now() - 15000;
    for (const [x, offset] of [[5, -2000], [600, 1000], [0, 9000]]) {
      const file = path.join(dir, '2026-12-27[11-34]_' + x + ', 1, 0_0, 0, 0, 1.png');
      fs.writeFileSync(file, '');
      fs.utimesSync(file, new Date(t + offset), new Date(t + offset));
    }
    const received = [];
    watcher.on('first', (p) => received.push(['spawn', p.x]));
    watcher.on('position', (p) => received.push(['player', p.x]));
    watcher.start(t);
    assert.deepEqual(received, [['spawn', 600], ['player', 0]]);
  } finally { watcher.stop(); fs.rmSync(dir, { recursive: true, force: true }); }
});

test('a list read this raid wins over spawn, zero chance and previous numbers, including for routes', () => {
  const r = raid({ zone: 'West', listedSide: 'pmc', listed: { d: 1, x: 2, c: 3 } });
  const i = info(r, { exitOrder: { test: { West: { bridge: 1 } } } });
  assert.deepEqual(names(i), ['Dock', 'Car', 'Closed']);
  assert.equal(i.chance.x, undefined, 'do not label a confirmed exit as 0%');
  assert.deepEqual(routeExits(map.extracts, i).map((e) => e.name), ['Dock', 'Closed']);
  assert.equal(orderScope(map, r, [map.extracts[0]]), null, 'conflicting scan must not teach the West side');
  r.hidden = ['d', 'x', 'c'];
  assert.deepEqual(routeExits(map.extracts, info(r)), [], 'no fallback to missing exits');
  r.sideOverride = 'scav';
  assert.deepEqual(info(r).numbers, {});
  assert.deepEqual(routeExits(map.extracts, info(r)), []);
});

test('Scav lists are per raid and never inherited by PMCs with a matching exit id', () => {
  const rows = parsePanel(['EXFIL01 Scav Dock', 'EXFIL02 Scav Hut']).rows;
  const list = matchPanel(rows, map.extracts, []);
  assert.equal(list.faction, 'scav');
  assert.equal(list.sure, true);
  const r = raid({ side: null, listedSide: list.faction, listed: { d: 1, s: 2 } });
  assert.deepEqual(names(info(r)), ['Scav Dock', 'Scav Hut']);
  assert.deepEqual(names(info(r), { exitsUnlisted: true }), ['Scav Dock', 'Scav Hut', 'Hatch']);
  assert.equal(orderScope(map, r, list.exits), null);
  r.sideOverride = 'pmc';
  assert.equal(info(r).listed, false);
  assert.ok(!names(info(r)).includes('Scav Dock'));
});

test('a mixed PMC and Scav scan cannot become the raid list when the character is unknown', () => {
  const rows = parsePanel(['EXFIL01 Bridge', 'EXFIL02 Scav Hut']).rows;
  const m = matchPanel(rows, map.extracts, []);
  assert.equal(m.exits.length, 2);
  assert.equal(m.sure, false);
  const shared = matchPanel(parsePanel(['EXFIL01 Hatch']).rows, map.extracts, []);
  assert.equal(shared.sure, true);
  assert.equal(shared.faction, null);
});

test('one physical exit uses its character-specific spawn rule and matches a single screenshot row', () => {
  const at = { x: -267.04, y: -1.53, z: 219.48, name: 'Sewer River' };
  const shared = { ...exit('alt', 'E2_vent', 'shared'), ...at };
  const pmcExit = { ...exit('d', 'Dock'), ...at };
  const extracts = [shared, pmcExit, map.extracts[1]];
  const here = { ...map, extracts };
  const choices = (r) => extracts.filter((e) => visible(e, raidExits(here, r, {}, order), {})).map((e) => e.id);
  assert.deepEqual(choices(raid({ zone: 'East' })), ['d']);
  assert.deepEqual(choices(raid({ zone: 'West' })), ['b']);
  assert.deepEqual(choices(raid({ side: 'scav' })), ['alt']);
  assert.deepEqual(choices(raid({ zone: 'West', listed: { d: 1 } })), ['d']);
  const rows = parsePanel(['EXFIL01 Sewer River']).rows;
  const read = () => matchPanel(rows, extracts, [], { faction: 'pmc' });
  assert.equal(read().sure, true);
  assert.equal(read().exits[0].id, 'd');
  shared.y++;
  assert.equal(read().sure, false, 'the same name on another floor stays ambiguous');
});

test('side-specific orders never spill into unknown spawns, other characters or other sides', () => {
  const saved = { exitOrder: { test: { West: { bridge: 1 }, '*': { car: 1 } } }, exitOrderAt: { test: { '*': 100 } } };
  assert.deepEqual(names(info(raid({ zone: 'West' }), saved)), ['Bridge']);
  for (const r of [raid(), raid({ zone: 'East' }), raid({ side: 'scav' }), raid({ side: null })]) assert.deepEqual(info(r, saved).numbers, {});
  assert.equal(orderScope(map, raid(), []), null);
  assert.equal(orderScope(map, raid({ zone: 'West', zoneBy: 'near' }), [map.extracts[1]]), null);
  assert.equal(orderScope(map, raid({ zone: 'West' }), [map.extracts[1]]), 'West');
  const gz = { nameId: 'sandbox', sides: [], extracts: [exit('em', 'Unity_free_exit', 'shared')] };
  assert.deepEqual(raidExits(gz, raid(), {}, order).numbers, { em: 2 });
  assert.deepEqual(raidExits(gz, raid({ side: 'scav' }), {}, order).numbers, {});
  assert.equal(orderScope(gz, raid(), []), '*');
});

test('an outdated or contradictory saved scan cannot narrow a new raid to its surviving rows', () => {
  const r = raid({ zone: 'West' });
  for (const key of ['removed', 'dock', 'scav hut', 'closed']) {
    const saved = { exitOrder: { test: { West: { bridge: 1, [key]: 2 } } }, exitOrderAt: { test: { West: 100 } } };
    assert.deepEqual(names(info(r, saved)), names(info(r)));
  }
  const one = { ...map, sides: [] };
  const saved = { exitOrder: { test: { '*': { bridge: 1, removed: 2 } } }, exitOrderAt: { test: { '*': 100 } } };
  assert.deepEqual(raidExits(one, raid(), saved, order).numbers, {});
  assert.equal(orderScope(one, raid(), [exit('x', 'closed')]), null);
  assert.deepEqual(info(raid({ ...r, listed: { b: 1, removed: 2 } })).numbers, {});
});

test('short labels distinguish similar exit names', () => {
  for (const pair of [['Gate 0', 'Gate 3'], ['UN Roadblock North', 'UN Roadblock South'], ['Scav Hut', 'Scav House'],
    ['Railroad to Port', 'Railroad to Reserve'], ['Klimov Shopping Mall Exfil', 'Klimov Street (Flare)'], ['Sewer Manhole', 'Sewer River']]) {
    assert.notEqual(shortName(pair[0]), shortName(pair[1]));
  }
  assert.equal(shortName('Path to Shoreline'), 'Shoreline');
  assert.equal(shortName('Exit to Railway'), 'Exit to Railway');
  assert.notEqual(shortName('Passage to Shoreline'), shortName('Path to Shoreline'));
  assert.equal(shortName('Hole in the Fence'), 'Hole in Fence');
  assert.equal(shortName('Gate Near Medblock'), 'Medblock');
});

test('updated coordinates require an unambiguous per-map match for every old spawn id', () => {
  const old = (Id, x, Infiltration) => ({ Id, Position: { x, z: 0 }, Infiltration, Categories: ['Player'], Sides: ['Pmc'] });
  const now = (zoneName, x) => ({ zoneName, position: { x, z: 0 }, categories: ['player'], sides: ['pmc'] });
  const files = { test: { SpawnPointParams: [old('a', 0, 'West'), old('b', 600, 'East')] } };
  const zones = (spawns) => build(files, { t: { nameId: 'Test', spawns } }).maps.test.zones;
  assert.deepEqual(zones([now('b', 520), now('a', 100)]), { West: [[100, 0]], East: [[520, 0]] });
  for (const points of [[now('a', 100)], [now('a', 100), now('a', 105), now('b', 520)], [now('a', 600), now('b', 520)]]) {
    assert.deepEqual(zones(points), zones([]));
  }
});

console.log('\n' + n + ' checks passed');
