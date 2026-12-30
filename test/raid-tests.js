'use strict';
// Checks for what the minimap works out during a raid: the spawn side and the exits that go with
// it, the path between two true positions, the backpack key, quest requirements done on the way.
const assert = require('assert');
const path = require('path');
const { ExitRules, spawnSide, spawnGuess, sidesWithout, exitNeeds, exitUsable, insideOutline } = require('../src/exits.js');
const { Track, DoubleTap, legAt, thin } = require('../src/track.js');
const { Progress, depth } = require('../src/progress.js');
const { packKeyOf } = require('../src/motion.js');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }
const near = (a, b, eps) => assert.ok(Math.abs(a - b) <= (eps || 1e-6), a + ' !~ ' + b);

// ---- spawn side ---------------------------------------------------------------------------------

const rules = {
  zones: { West: [[0, 0], [10, 0], [0, 400]], East: [[600, 0], [610, 10], [600, 400]] },
  exits: { 'east gate': { entry: ['West'] }, 'west gate': { entry: ['East'] }, 'car': { needs: 'paid', chance: 50 }, 'hatch': { entry: ['West'], needs: 'switch' } },
};

test('spawn side: at a known spawn point it is certain', () => {
  assert.deepStrictEqual(spawnGuess(rules, { x: 3, z: 2 }, 1), { zone: 'West', how: 'spawn' });
  assert.deepStrictEqual(spawnGuess(rules, { x: 598, z: 398 }, 0), { zone: 'East', how: 'spawn' });
});
test('spawn side: moved Woods and Interchange spawns now have exact matches', () => {
  const maps = new ExitRules(require(path.join(__dirname, '..', 'data', 'exit-rules.json')));
  assert.deepStrictEqual(spawnGuess(maps.forMap('Woods'), { x: 81, z: -546 }, 1), { zone: 'Old Station', how: 'spawn' });
  assert.deepStrictEqual(spawnGuess(maps.forMap('Interchange'), { x: -239.6, z: 12 }, 1), { zone: 'MallSE', how: 'spawn' });
});
test('spawn side: a spawn point the data does not know takes the side of the clearly nearest ones, as "likely"', () => {
  // The earlier Woods data had a gap here. Keep this fallback covered even as the file changes.
  const old = { zones: { 'Old Station': [[63, -656]], House: [[352, -546]] } };
  assert.strictEqual(spawnSide(old, { x: 81, z: -546 }, 1), null);
  assert.deepStrictEqual(spawnGuess(old, { x: 81, z: -546 }, 1), { zone: 'Old Station', how: 'near' });
  // 110 m from West, 500 m from East
  assert.deepStrictEqual(spawnGuess(rules, { x: 110, z: 0 }, 2), { zone: 'West', how: 'near' });
});
test('spawn side: no answer when two sides are about as near, or when too much time has passed', () => {
  assert.strictEqual(spawnGuess(rules, { x: 300, z: 200 }, 1), null);
  assert.strictEqual(spawnGuess(rules, { x: 220, z: 0 }, 2), null, '220 m against 380 m is not clear enough');
  assert.strictEqual(spawnGuess(rules, { x: 110, z: 0 }, 60), null, 'a minute later the player could have come from anywhere');
  assert.strictEqual(spawnGuess(rules, { x: 3, z: 2 }, -1), null);
});
test('spawn side: what the player settled for a spawn place wins there, and only there', () => {
  const learned = [{ x: 108, z: 4, zone: 'East' }];
  assert.deepStrictEqual(spawnGuess(rules, { x: 110, z: 0 }, 2, learned), { zone: 'East', how: 'learned' });
  assert.deepStrictEqual(spawnGuess(rules, { x: 3, z: 300 }, 2, learned).how, 'near');
  // two learned places of different sides within reach: neither wins
  assert.deepStrictEqual(spawnGuess(rules, { x: 110, z: 0 }, 2, learned.concat([{ x: 112, z: -3, zone: 'West' }])), { zone: 'West', how: 'near' });
  // a side that no longer exists in the rules is ignored
  assert.deepStrictEqual(spawnGuess(rules, { x: 110, z: 0 }, 2, [{ x: 110, z: 0, zone: 'Gone' }]), { zone: 'West', how: 'near' });
});
test('spawn side: a map with one side needs no position', () => {
  assert.deepStrictEqual(spawnGuess({ zones: { Only: [[0, 0]] }, exits: {} }, { x: 900, z: 900 }, 500), { zone: 'Only', how: 'spawn' });
});
test('exits: "not mine" tells the side when the exit belongs to one side only', () => {
  assert.deepStrictEqual(sidesWithout(rules, 'East Gate'), ['East']);
  assert.deepStrictEqual(sidesWithout(rules, 'car'), []);
  assert.deepStrictEqual(sidesWithout(rules, 'unknown'), []);
  assert.strictEqual(exitUsable(rules, 'east gate', 'East'), false);
});
test('exits: what an exit asks for comes from the rules, else from its name', () => {
  assert.strictEqual(exitNeeds(rules, { key: 'Car', name: 'Some V-Ex' }), 'paid');
  assert.strictEqual(exitNeeds(rules, { key: 'hatch', name: 'Hatch' }), 'switch');
  assert.strictEqual(exitNeeds(rules, { key: 'x_sniper_exit', name: 'Passage (Flare)' }), 'flare');
  assert.strictEqual(exitNeeds(rules, { key: 'woods_secret_minefield', name: 'Railway Bridge' }), 'secret');
  assert.strictEqual(exitNeeds(rules, { key: 'Factory Gate', name: 'Friendship Bridge (Co-Op)', faction: 'shared' }), 'coop');
  {
    // dying or extracting ends the raid for the minimap, although the game keeps it open while you watch your group
    const os = require('os'), fs = require('fs');
    const { FolderReader } = require('../src/logs.js');
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-over-'));
    const pre = '2026.02.10_22-58-57_1.4.0.0.49581 ';
    fs.writeFileSync(path.join(dir, pre + 'application_000.log'),
      '2026-02-10 23:04:29.309|1.4.0.0.49581|Info|application|GameStarted:39.17(39.16) real:55.96(55.96) diff:16.79\n' +
      '2026-02-10 23:28:41.933|1.4.0.0.49581|Debug|application|GC mode switched to Enabled\n');
    fs.writeFileSync(path.join(dir, pre + 'backend_000.log'),
      '2026-02-10 23:03:36.691|1.4.0.0.49581|Info|backend|WebSocketSharp - binary message received: type=Notification, trackingId=aaaaaaaaaaaaaaaaaaaaaaaa, payloadType=userConfirmed, payloadLength=10\n' +
      '2026-02-10 23:17:30.444|1.4.0.0.49581|Info|backend|WebSocketSharp - binary message received: type=Notification, trackingId=aaaaaaaaaaaaaaaaaaaaaaaa, payloadType=userMatchOver, payloadLength=10\n');
    const evs = new FolderReader({ dir, name: 'log_2026.02.10_22-58-57_1.4.0.0.49581' }).readNew().filter((e) => e.kind === 'start' || e.kind === 'end');
    assert.deepStrictEqual(evs.map((e) => e.kind + (e.out ? ':out' : '')), ['start', 'end:out', 'end']);
    assert.strictEqual(new Date(evs[1].t).getMinutes(), 17);
    fs.rmSync(dir, { recursive: true, force: true });
  }
  // an exit for both PMCs and Scavs is not a co-op exit (Ground Zero, 26 Dec: "Nakatani Basement Stairs" was shown as co-op)
  assert.strictEqual(exitNeeds(null, { key: 'Nakatani_stairs_free_exit', name: 'Nakatani Basement Stairs', faction: 'shared' }), null);
  assert.strictEqual(exitNeeds(null, { key: 'Unity_free_exit', name: 'Emercom Checkpoint', faction: 'shared' }), null);
  {
    // exits the public data lists under the wrong map are left out (Ground Zero carried two, 26 Dec)
    const { onMapOnly } = require('../src/data.js');
    const def = { bounds: [[249, -124], [-99, 364]] };
    const m = { extracts: [{ name: 'Emercom Checkpoint', x: 152, z: -97 }, { name: 'Pinewood Basement (Co-Op)', x: -114, z: 66 }, { name: 'UN Roadblock South', x: -528, z: 288 }, { name: 'Scav Bunker', x: 220, z: -706 }], transits: [{ name: 'Streets', x: 230, z: 65 }] };
    const out = onMapOnly(m, def);
    assert.deepStrictEqual(out.extracts.map((e) => e.name), ['Emercom Checkpoint', 'Pinewood Basement (Co-Op)']);
    assert.strictEqual(out.transits.length, 1);
    assert.strictEqual(m.extracts.length, 4); // the data itself is left alone
  }
  assert.strictEqual(exitNeeds(rules, { key: 'east gate', name: 'East Gate' }), null);
  assert.strictEqual(exitNeeds(null, { key: 'a', name: 'Plain' }), null);
});
test('raid clock: the output log tells when the raid runs out, and when the game moves that', () => {
  const os = require('os'), fs = require('fs');
  const { FolderReader } = require('../src/logs.js');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-clock-'));
  const pre = '2026.02.10_22-58-57_1.4.0.0.49581 ';
  const V = '|1.4.0.0.49581|';
  fs.writeFileSync(path.join(dir, pre + 'application_000.log'),
    '2026-02-10 23:40:03.290' + V + 'Info|application|GameStarted:47.33(11.66) real:64.48(12.02) diff:17.15\n');
  // the game's own lines of the Ground Zero raid at 23:40, and of the hideout before it
  const out = path.join(dir, pre + 'output_000.log');
  fs.writeFileSync(out,
    '2026-02-10 21:27:14.481' + V + 'Info|output|GameTimer utcNow:02/10/2026 20:26:51 start:02/10/2026 20:26:51 escape: PastTime:00:00:00 stop:01/01/0001 00:00:00 (startTime:, sessionTime:)\r\n' +
    'UnityEngine.Debug:Log(Object)\r\nEFT.GameTimer:Start(Nullable`1, Nullable`1)\r\n\r\n' +
    '2026-02-10 23:40:03.290' + V + 'Info|output|application|GameStarted:47.33(11.66) real:64.48(12.02) diff:17.15\r\n' + // the output log repeats the other logs
    '2026-02-10 23:40:03.290' + V + 'Info|output|Session time update to:00:30:00 from:00:30:00\r\n' +
    '2026-02-10 23:40:03.290' + V + 'Info|output|Escape dateTime update to:02/10/2026 23:10:03 from:\r\n' +
    'UnityEngine.Debug:Log(Object)\r\nEFT.GameTimer:ChangeSessionTime(TimeSpan)\r\nEFT.GameTimer:Start(Nullable`1, Nullable`1)\r\n\r\n' +
    '2026-02-10 23:40:03.290' + V + 'Info|output|GameTimer utcNow:02/10/2026 22:40:03 start:02/10/2026 22:40:03 escape:02/10/2026 23:10:03 PastTime:00:00:00.0010000 stop:01/01/0001 00:00:00 (startTime:02/10/2026 22:40:03, sessionTime:00:30:00)\r\n' +
    'UnityEngine.Debug:Log(Object)\r\nEFT.GameTimer:Start(Nullable`1, Nullable`1)\r\n\r\n' +
    '2026-02-10 23:40:03.299' + V + 'Info|output|application|TRACE-NetworkGameCreate 6\r\n');
  const reader = new FolderReader({ dir, name: 'log_2026.02.10_22-58-57_1.4.0.0.49581' });
  const evs = reader.readNew();
  assert.deepStrictEqual(evs, [
    { t: new Date(2026, 1, 10, 23, 40, 3, 290).getTime(), kind: 'start' },
    { t: new Date(2026, 1, 10, 23, 40, 3, 290).getTime(), kind: 'clock', endT: new Date(2026, 1, 11, 0, 10, 3, 289).getTime() }, // 30 minutes, less the millisecond already gone
  ]);
  // the end is moved in mid-raid (a line made after the game's pattern: no raid in the logs had one)
  fs.appendFileSync(out, '2026-02-10 23:50:00.000' + V + 'Info|output|Escape dateTime update to:02/10/2026 23:05:03 from:02/10/2026 23:10:03\r\nUnityEngine.Debug:Log(Object)\r\n');
  assert.deepStrictEqual(reader.readNew(), [{ t: new Date(2026, 1, 10, 23, 50, 0, 0).getTime(), kind: 'clock', endT: new Date(2026, 1, 11, 0, 5, 3, 289).getTime() }]);
  // back in the hideout the old clock is gone: a change there says nothing
  fs.appendFileSync(out, '2026-02-11 00:20:00.000' + V + 'Info|output|GameTimer utcNow:02/10/2026 23:20:00 start:02/10/2026 23:20:00 escape: PastTime:00:00:00 stop:01/01/0001 00:00:00 (startTime:, sessionTime:)\r\n' +
    '2026-02-11 00:21:00.000' + V + 'Info|output|Escape dateTime update to:02/10/2026 23:50:00 from:02/10/2026 23:40:00\r\n');
  assert.deepStrictEqual(reader.readNew(), []);
  // a session that is over is read without its output log (the biggest file by far): no clock from it
  assert.deepStrictEqual(new FolderReader({ dir, name: 'log_2026.02.10_22-58-57_1.4.0.0.49581' }, false).readNew().map((e) => e.kind), ['start']);
  fs.rmSync(dir, { recursive: true, force: true });
  // ... which is what reading the whole history does for all but the two newest sessions
  const { LogWatcher } = require('../src/logs.js');
  const logs = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-clocks-'));
  for (const h of [20, 21, 22, 23]) {
    const stamp = '2026.02.10_' + h + '-00-00_1.4.0.0.49581';
    fs.mkdirSync(path.join(logs, 'log_' + stamp));
    fs.writeFileSync(path.join(logs, 'log_' + stamp, stamp + ' application_000.log'), '2026-02-10 ' + h + ':10:00.000' + V + 'Info|application|GameStarted:47.33(11.66) real:64.48(12.02) diff:17.15\n');
    fs.writeFileSync(path.join(logs, 'log_' + stamp, stamp + ' output_000.log'),
      '2026-02-10 ' + h + ':10:00.000' + V + 'Info|output|GameTimer utcNow:02/10/2026 ' + (h - 1) + ':10:00 start:02/10/2026 ' + (h - 1) + ':10:00 escape:02/10/2026 ' + (h - 1) + ':45:00 PastTime:00:00:00 stop:01/01/0001 00:00:00 (startTime:02/10/2026 ' + (h - 1) + ':10:00, sessionTime:00:35:00)\n');
  }
  return new LogWatcher(logs).replay({}).then((res) => {
    assert.deepStrictEqual(res.events.map((e) => new Date(e.t).getHours() + ' ' + e.kind), ['20 start', '21 start', '22 start', '22 clock', '23 start', '23 clock']);
    assert.strictEqual(res.events[5].endT - res.events[4].t, 35 * 60000);
    fs.rmSync(logs, { recursive: true, force: true });
  });
});
test('exits: inside an outline', () => {
  const sq = [[0, 0], [10, 0], [10, 10], [0, 10]];
  assert.ok(insideOutline(sq, 5, 5));
  assert.ok(!insideOutline(sq, 11, 5));
  assert.ok(!insideOutline(null, 0, 0));
});

// ---- the path between two true positions ---------------------------------------------------------

function walk(track, from, to, t0, t1, steps) {
  for (let i = 1; i <= steps; i++) track.add(from[0] + ((to[0] - from[0]) * i) / steps, from[1] + ((to[1] - from[1]) * i) / steps, t0 + ((t1 - t0) * i) / steps);
}

test('track: the miss at the end of a leg is spread back over the path', () => {
  const tr = new Track();
  tr.start(0, 0, 0, 10);
  walk(tr, [0, 0], [100, 0], 0, 10000, 100);       // the estimate went 100 m east
  const leg = tr.close(100, 10, 10000, 12, true);  // in truth it ended 10 m further north
  near(leg.err, 10); near(leg.len, 100);
  assert.ok(leg.trusted && leg.watched);
  const mid = leg.points[50];
  near(mid.x, 50, 1e-9); near(mid.z, 5, 1e-9); near(mid.y, 11, 1e-9);
  near(mid.slack, 0.5 + 10 * 0.5, 1e-9);
  near(leg.points[10].slack, 0.5 + 10 * 0.1, 1e-9);
  assert.deepStrictEqual([leg.points[0].real, leg.points[0].slack], [true, 0]);
  const end = leg.points[leg.points.length - 1];
  assert.deepStrictEqual([end.x, end.z, end.real, end.slack], [100, 10, true, 0]);
  // the next leg starts at the true position
  assert.deepStrictEqual([tr.from.x, tr.from.z, tr.pts.length], [100, 10, 0]);
});
test('track: a leg that ended far off is not trusted, and points after the true position are left out', () => {
  const tr = new Track();
  tr.start(0, 0, 0);
  walk(tr, [0, 0], [50, 0], 0, 5000, 50);
  tr.add(52, 0, 5600);                              // walked on while the picture was on its way
  const leg = tr.close(50, 30, 5000, null, true);
  assert.strictEqual(leg.trusted, false);
  assert.strictEqual(leg.points.length, 52);
  assert.strictEqual(new Track().close(1, 2, 3, null, true).points.length, 1, 'no start: just the true position');
});
test('trail: a facing that drifted while turning is taken back out of the path', () => {
  // the real walk: 200 m along a curve; the estimate turned 40 degrees too little by the end of it,
  // building up with the turning done
  const N = 400, off = 40, real = [{ x: 0, z: 0 }];
  const tr = new Track(), plain = new Track();
  tr.start(0, 0, 0); plain.start(0, 0, 0);
  let x = 0, z = 0, rx = 0, rz = 0;
  for (let i = 1; i <= N; i++) {
    const f = i / N, yaw = (150 * f * Math.PI) / 180, est = yaw - (off * f * Math.PI) / 180;
    rx += Math.sin(yaw) * 0.5; rz += Math.cos(yaw) * 0.5; real.push({ x: rx, z: rz });
    x += Math.sin(est) * 0.5; z += Math.cos(est) * 0.5;
    tr.add(x, z, i * 100, 1000 + 500 * f); plain.add(x, z, i * 100, 1000 + 500 * f);
  }
  const leg = tr.close(rx, rz, N * 100, null, true, { off, a0: 1000, a1: 1500 });
  const old = plain.close(rx, rz, N * 100, null, true);
  const worst = (path) => Math.max(...real.map((p, i) => Math.hypot(path[i].x - p.x, path[i].z - p.z)));
  assert.strictEqual(leg.path.length, N + 2);
  assert.ok(worst(leg.path) < 0.01, 'the real walk again, off by ' + worst(leg.path));
  assert.ok(worst(old.path) > 5, 'position alone cannot do that: ' + worst(old.path));
  // what quests and the backpack mark go by does not change with it
  assert.deepStrictEqual([leg.points, leg.err, leg.trusted], [old.points, old.err, old.trusted]);
});
test('trail: without a known facing miss the path is the corrected leg; without steps a straight line', () => {
  const go = (look, turned) => { const tr = new Track(); tr.start(0, 0, 0); for (let i = 1; i <= 10; i++) tr.add(i * 5, 0, i * 1000, turned); return tr.close(50, 10, 10000, null, true, look); };
  for (const leg of [go(null, 5), go({ off: 30, a0: 7, a1: 7 }, 7), go({ off: NaN, a0: 0, a1: 9 }, 7)]) assert.strictEqual(leg.path, leg.points);
  const unseen = new Track(); unseen.start(0, 0, 0);
  assert.deepStrictEqual(unseen.close(30, 40, 9000, null, false, { off: 20, a0: 0, a1: 100 }).path.map((p) => [p.x, p.z]), [[0, 0], [30, 40]]);
});
test('trail: thinned to the points it needs, never further off than asked', () => {
  const pts = []; for (let i = 0; i <= 2000; i++) pts.push({ x: i * 0.1, z: 20 * Math.sin(i / 150) });
  const few = thin(pts, 0.4);
  assert.ok(few.length < 60, few.length + ' points');
  assert.deepStrictEqual([few[0], few[few.length - 1]], [pts[0], pts[2000]]);
  for (const p of pts) {
    let best = Infinity;
    for (let i = 1; i < few.length; i++) { const a = few[i - 1], b = few[i], dx = b.x - a.x, dz = b.z - a.z, u = Math.min(1, Math.max(0, ((p.x - a.x) * dx + (p.z - a.z) * dz) / (dx * dx + dz * dz))); best = Math.min(best, Math.hypot(a.x + u * dx - p.x, a.z + u * dz - p.z)); }
    assert.ok(best <= 0.4 + 1e-9);
  }
  // there and back over the same ground is not cut short
  assert.strictEqual(thin([{ x: 0, z: 0 }, { x: 50, z: 0 }, { x: 0, z: 0 }], 0.4).length, 3);
  assert.strictEqual(thin([{ x: 1, z: 1 }], 0.4).length, 1);
});
test('track: where the character was at a moment of a finished leg', () => {
  const tr = new Track();
  tr.start(0, 0, 0);
  walk(tr, [0, 0], [40, 0], 0, 4000, 40);
  const leg = tr.close(40, 4, 10000, null, true);   // stood still from 4 s to 10 s
  near(legAt(leg, 2000).x, 20, 1e-9);
  assert.deepStrictEqual([legAt(leg, 7000).x, legAt(leg, 7000).z, legAt(leg, 7000).real], [40, 4, true], 'standing until the leg ended: the true position');
  assert.strictEqual(legAt(leg, 11000), null);
});
test('backpack key: the game wants it twice within its double-click time', () => {
  const tap = new DoubleTap(360, false);
  assert.strictEqual(tap.press(1000), false);
  assert.strictEqual(tap.press(1200), true);
  assert.strictEqual(tap.press(1300), false, 'a third press starts over');
  assert.strictEqual(tap.press(1900), false, 'too slow');
  assert.strictEqual(tap.press(2100), true);
  assert.strictEqual(new DoubleTap(300, true).press(5), true, 'bound as a single press');
  const control = { DoubleClickTimeout: 0.3, keyBindings: [{ keyName: 'DropBackpack', pressType: 'DoubleClick', variants: [{ keyCode: ['Z'], isAxis: false }, { keyCode: [] }] }] };
  assert.deepStrictEqual(packKeyOf(control), { vks: [90], name: 'Z', double: true, release: false, timeout: 0.3 });
  assert.strictEqual(packKeyOf({ keyBindings: [{ keyName: 'DropBackpack', variants: [{ keyCode: ['LeftControl', 'Z'] }] }] }), null);
  assert.strictEqual(packKeyOf({}), null);
});

// ---- quest requirements done on the way ----------------------------------------------------------

const square = (cx, cz, half) => [[cx - half, cz - half], [cx + half, cz - half], [cx + half, cz + half], [cx - half, cz + half]];
const zone = (cx, cz, half, y) => ({ x: cx, y: y == null ? 0 : y, z: cz, outline: square(cx, cz, half), top: (y || 0) + 2.5, bottom: (y || 0) - 0.5 });
const realLeg = (pts, watched) => ({ t0: pts[0].t, t1: pts[pts.length - 1].t, err: 0, len: 0, trusted: true, watched: watched !== false, points: pts.map((p) => Object.assign({ y: 0, slack: 0, real: true }, p)) });

test('progress: depth inside a zone', () => {
  const z = zone(0, 0, 4);
  near(depth(z, 0, 0), 4); near(depth(z, 3, 0), 1); near(depth(z, 6, 0), -2);
  near(depth({ x: 0, z: 0 }, 1, 0), 1, 1e-9); // no outline: a 2 m circle
});
test('progress: a true position inside a "visit" zone ticks it; outside or on another floor does not', () => {
  const pr = new Progress({});
  pr.setObjectives([{ id: 'v', type: 'visit', points: [zone(100, 100, 4, 0)] }, { id: 'up', type: 'visit', points: [zone(100, 100, 4, 8)] }]);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 106, z: 100, t: 1000 }])), []);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 101, z: 99, t: 2000 }])), [{ id: 'v', how: 'visited', t: 2000 }]);
});
test('progress: the corrected path counts when it is deeper inside than it can be off, else it is only "probably"', () => {
  const run = (errZ) => {
    const tr = new Track();
    tr.start(0, 0, 0, 0);
    walk(tr, [0, 0], [100, 0], 0, 10000, 200);
    const pr = new Progress({});
    pr.setObjectives([{ id: 'v', type: 'visit', points: [zone(10, 0, 4, 0)] }]);
    return pr.leg(tr.close(100, errZ, 10000, 0, true));
  };
  // small miss: 10 m into a 100 m leg the path is off by 0.5 + 2 * 0.1 at most, the zone is 4 m deep
  assert.deepStrictEqual(run(2).map((e) => e.how), ['visited']);
  // big miss (not trusted): the path proves nothing, the true positions at its ends are not in the zone
  assert.deepStrictEqual(run(30), []);
  // a zone in the middle of a leg that ended 8 m off: inside, but not by more than the 4.5 m it can be off
  const tr = new Track();
  tr.start(0, 0, 0, 0);
  walk(tr, [0, 0], [100, 0], 0, 10000, 200);
  const pr = new Progress({});
  pr.setObjectives([{ id: 'v', type: 'visit', points: [zone(50, 4, 4, 0)] }]);
  const evs = pr.leg(tr.close(100, 8, 10000, 0, true));
  assert.deepStrictEqual(evs, [{ id: 'v', how: 'checked', key: '50:4', t: evs[0].t }]);
});
test('progress: planting needs the whole planting time without a movement key, also across screenshots', () => {
  const pr = new Progress({ p: 30 });
  const objs = [{ id: 'p', type: 'plantItem', points: [zone(0, 0, 1.5, 0)] }];
  pr.setObjectives(objs);
  // three legs of 10 s standing in the zone
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0.5, z: 0, t: 0 }, { x: 0.5, z: 0, t: 10000 }])), []);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0.5, z: 0, t: 10000 }, { x: 0.5, z: 0, t: 20000 }])), []);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0.5, z: 0, t: 20000 }, { x: 0.5, z: 0, t: 30000 }])), [{ id: 'p', how: 'planted', t: 30000 }]);
  // moving in between starts the count again
  const pr2 = new Progress({ p: 30 });
  pr2.setObjectives(objs);
  pr2.leg(realLeg([{ x: 0.5, z: 0, t: 0 }, { x: 0.5, z: 0, t: 20000 }]));
  const moved = { t0: 20000, t1: 30000, err: 0.2, len: 4, trusted: true, watched: true, points: [
    { x: 0.5, z: 0, y: 0, t: 20000, slack: 0, real: true }, { x: 1, z: 0, y: 0, t: 20200, slack: 0.5, real: false }, { x: 0.5, z: 0, y: 0, t: 20400, slack: 0.5, real: false }, { x: 0.5, z: 0, y: 0, t: 30000, slack: 0, real: true }] };
  assert.deepStrictEqual(pr2.leg(moved), []);
  assert.deepStrictEqual(pr2.leg(realLeg([{ x: 0.5, z: 0, t: 30000 }, { x: 0.5, z: 0, t: 40000 }])), []);
  assert.deepStrictEqual(pr2.leg(realLeg([{ x: 0.5, z: 0, t: 40000 }, { x: 0.5, z: 0, t: 51000 }])).map((e) => e.how), ['planted']);
  // nobody listened to the keys: standing still cannot be told from walking in a circle
  const pr3 = new Progress({ p: 30 });
  pr3.setObjectives(objs);
  assert.deepStrictEqual(pr3.leg(realLeg([{ x: 0.5, z: 0, t: 0 }, { x: 0.5, z: 0, t: 60000 }], false)), []);
  // a planting time the data does not give: the usual 30 s
  const pr4 = new Progress({});
  pr4.setObjectives(objs);
  assert.deepStrictEqual(pr4.leg(realLeg([{ x: 0, z: 0, t: 0 }, { x: 0, z: 0, t: 25000 }])), []);
  assert.deepStrictEqual(pr4.leg(realLeg([{ x: 0, z: 0, t: 25000 }, { x: 0, z: 0, t: 31000 }])).length, 1);
});
test('progress: stopping at a place a quest item can lie marks that place as probably dealt with', () => {
  const pr = new Progress({});
  pr.setObjectives([{ id: 'i', type: 'findQuestItem', points: [{ x: 10, y: 0, z: 10 }, { x: 80, y: 0, z: 10 }] }]);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 11, z: 10, t: 0 }, { x: 11, z: 10, t: 400 }])), [], 'ran past');
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 11, z: 10, t: 1000 }, { x: 11, z: 10, t: 4000 }])), [{ id: 'i', how: 'checked', key: '10:10', t: 1000 }]);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 40, z: 10, t: 5000 }, { x: 40, z: 10, t: 9000 }])), [], 'stood somewhere else');
});
test('progress: unticking takes back what was seen before', () => {
  const pr = new Progress({});
  pr.setObjectives([{ id: 'v', type: 'visit', points: [zone(0, 0, 4, 0)] }]);
  pr.forget('v', 5000);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0, z: 0, t: 4000 }])), []);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0, z: 0, t: 6000 }])).length, 1);
});
test('progress: kills, hand-overs and the like are left alone', () => {
  const pr = new Progress({});
  pr.setObjectives([{ id: 's', type: 'shoot', points: [zone(0, 0, 50, 0)] }, { id: 'g', type: 'giveItem', points: [] }]);
  assert.deepStrictEqual(pr.leg(realLeg([{ x: 0, z: 0, t: 0 }, { x: 0, z: 0, t: 90000 }])), []);
});

process.on('beforeExit', () => console.log('\n' + n + ' checks passed'));
