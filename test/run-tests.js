'use strict';
// Plain-node checks for the parts that are easy to get subtly wrong.  Run: npm test
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const Geo = require('../renderer/geo.js');
const { QuestTracker } = require('../src/quests.js');
const { LogWatcher } = require('../src/logs.js');
const { DataStore, clusterPoints } = require('../src/data.js');
const { ExitRules, spawnSide, spawnPlaces, exitUsable, exitChance, isScavProfile } = require('../src/exits.js');
const { FacingModel, yawOf, quatOfYaw, wrap180, DOUBT, SPRINT_TURN } = require('../src/facing.js');
const { MotionModel, moveKeys, aimKeysOf, controlsOf, shotKeyOf, sprintIsToggle, KEY, PACE, DEFAULTS, SHARE, RING, MARGIN: MG } = require('../src/motion.js');
const W = DEFAULTS.walk, S = DEFAULTS.sprint, G = SHARE.guessed, M = SHARE.measured; // speeds and margin shares before / after measuring

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }
const near = (a, b, eps) => assert.ok(Math.abs(a - b) <= (eps || 1e-6), a + ' !~ ' + b);

test('screenshot names: current format with speed suffix', () => {
  const p = Geo.parseScreenshotName('2026-06-03[23-04]_-122.67, 16.28, -612.82_0.12467, 0.44491, -0.06258, 0.88464_6.48 (0).png');
  assert.deepStrictEqual([p.x, p.y, p.z], [-122.67, 16.28, -612.82]);
  assert.deepStrictEqual(p.q, [0.12467, 0.44491, -0.06258, 0.88464]);
});
test('screenshot names: older format without speed suffix', () => {
  const p = Geo.parseScreenshotName('2025-07-21[23-32]_-0.22, 1.26, 7.22_0.00996, 0.95883, -0.03390, 0.28177 (0).png');
  assert.deepStrictEqual([p.x, p.y, p.z], [-0.22, 1.26, 7.22]);
});
test('screenshot names: other files are ignored', () => {
  assert.strictEqual(Geo.parseScreenshotName('holiday.png'), null);
  assert.strictEqual(Geo.parseScreenshotName('2026-06-03[23-04].png'), null);
});

const defs = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'data', 'maps.fallback.json'), 'utf8'));
const def = (key) => defs.find((g) => g.normalizedName === key).maps.find((m) => m.projection === 'interactive');

test('projection: 180-degree maps put +x left and +z down', () => {
  const pr = Geo.createProjection(def('customs'));
  const a = pr.project(100, 50), b = pr.project(200, 50), c = pr.project(100, 150);
  assert.ok(b[0] < a[0] && Math.abs(b[1] - a[1]) < 1e-9);
  assert.ok(c[1] > a[1] && Math.abs(c[0] - a[0]) < 1e-9);
});
test('projection: round trip through unproject', () => {
  for (const key of ['customs', 'factory', 'the-lab', 'woods']) {
    const pr = Geo.createProjection(def(key));
    const p = pr.project(123.4, -56.7), back = pr.unproject(p[0], p[1]);
    near(back[0], 123.4, 1e-6); near(back[1], -56.7, 1e-6);
  }
});
test('projection: map bounds become an upright rectangle of the right size', () => {
  const d = def('customs'), pr = Geo.createProjection(d), r = pr.rectOf(d.bounds);
  near(r.w, Math.abs(d.bounds[0][0] - d.bounds[1][0]) * d.transform[0], 1e-6);
  near(r.h, Math.abs(d.bounds[0][1] - d.bounds[1][1]) * d.transform[2], 1e-6);
});
test('heading: matches the angle tarkov.dev uses for its own marker', () => {
  // tarkov.dev turns an up-pointing icon by yaw + coordinateRotation (+180 for 90/270 maps)
  for (const key of ['customs', 'factory', 'the-lab']) {
    const d = def(key), pr = Geo.createProjection(d);
    for (const yaw of [0, 37, 90, 200, 315]) {
      const h = (yaw * Math.PI) / 360;
      const ang = Geo.headingAngle(pr, { x: 10, z: 20 }, [0, Math.sin(h), 0, Math.cos(h)]);
      let add = d.coordinateRotation; if (add === 90 || add === 270) add += 180;
      const want = (((yaw + add) % 360) + 360) % 360;
      const got = ((((ang * 180) / Math.PI + 90) % 360) + 360) % 360;
      near(Math.min(Math.abs(got - want), 360 - Math.abs(got - want)), 0, 1e-3);
    }
  }
});
test('heading: pitch does not change the compass direction', () => {
  const pr = Geo.createProjection(def('customs'));
  const flat = Geo.headingAngle(pr, { x: 0.1, z: 0.1 }, [0, 0.38268, 0, 0.92388]);
  const yaw = Math.PI / 4, pitch = 0.4; // yaw about Y, then pitch about local X
  const q = [Math.cos(yaw / 2) * Math.sin(pitch / 2), Math.sin(yaw / 2) * Math.cos(pitch / 2), -Math.sin(yaw / 2) * Math.sin(pitch / 2), Math.cos(yaw / 2) * Math.cos(pitch / 2)];
  near(Geo.headingAngle(pr, { x: 0.1, z: 0.1 }, q), flat, 1e-4);
});

test('floors: dorms on Customs', () => {
  const d = def('customs'), name = (i) => (i < 0 ? 'base' : d.layers[i].name);
  assert.strictEqual(name(Geo.floorForPoint(d, { x: 200, y: 1, z: 160 })), 'base');
  assert.strictEqual(name(Geo.floorForPoint(d, { x: 200, y: 4, z: 160 })), '2nd Floor');
  assert.strictEqual(name(Geo.floorForPoint(d, { x: 200, y: 7, z: 160 })), '3rd Floor');
  assert.strictEqual(name(Geo.floorForPoint(d, { x: -300, y: 4, z: 0 })), 'base'); // same height, open ground
});
test('floors: a ground marker is not on the 2nd floor', () => {
  const d = def('customs'), second = d.layers.findIndex((l) => l.name === '2nd Floor');
  assert.strictEqual(Geo.visibleOnFloor(d, -1, { x: -300, y: 1, z: 0 }), true);
  assert.strictEqual(Geo.visibleOnFloor(d, second, { x: -300, y: 1, z: 0 }), false);
  assert.strictEqual(Geo.visibleOnFloor(d, second, { x: 200, y: 4, z: 160 }), true);
});

test('quests: start, finish, fail', () => {
  const t = new QuestTracker();
  t.apply({ t: 1, type: 'started', id: 'a' }, 'Regular');
  t.apply({ t: 2, type: 'started', id: 'b' }, 'Regular');
  t.apply({ t: 3, type: 'finished', id: 'a' }, 'Regular');
  t.apply({ t: 4, type: 'failed', id: 'b' }, 'Regular');
  t.apply({ t: 5, type: 'started', id: 'c' }, 'Pve');
  assert.deepStrictEqual([...t.activeIds('Regular', {})], []);
  assert.deepStrictEqual([...t.activeIds('Pve', {})], ['c']);
  assert.deepStrictEqual([...t.completedIds('Regular')], ['a']);
});
test('quests: re-accepting a finished quest means a wipe, but only for regular quests', () => {
  const t = new QuestTracker();
  t.known = new Set(['a', 'b', 'r']); t.restartable = new Set(['r']);
  t.apply({ t: 1, type: 'started', id: 'a' }, 'Regular');
  t.apply({ t: 2, type: 'started', id: 'b' }, 'Regular');
  t.apply({ t: 3, type: 'started', id: 'daily' }, 'Regular');
  t.apply({ t: 4, type: 'started', id: 'daily' }, 'Regular'); // repeatable: not a wipe
  t.apply({ t: 5, type: 'started', id: 'r' }, 'Regular');
  t.apply({ t: 6, type: 'started', id: 'r' }, 'Regular');     // restartable: not a wipe
  assert.strictEqual(t.activeIds('Regular', {}).size, 4);
  t.apply({ t: 7, type: 'finished', id: 'a' }, 'Regular');
  t.apply({ t: 9, type: 'started', id: 'a' }, 'Regular');     // wipe
  assert.deepStrictEqual([...t.activeIds('Regular', {})], ['a']);
});
test('quests: manual choices win until the game says otherwise', () => {
  const t = new QuestTracker();
  t.apply({ t: 10, type: 'started', id: 'a' }, 'Regular');
  const manual = { a: { on: false, t: 20 }, z: { on: true, t: 20 } };
  assert.deepStrictEqual([...t.activeIds('Regular', manual)].sort(), ['z']);
  t.apply({ t: 30, type: 'finished', id: 'z' }, 'Regular');
  t.apply({ t: 31, type: 'started', id: 'a' }, 'Regular');
  assert.deepStrictEqual([...t.activeIds('Regular', manual)], ['a']);
  assert.deepStrictEqual(manual, {}); // stale corrections are dropped
});
test('quests: the same chat message is only counted once', () => {
  const t = new QuestTracker();
  t.known = new Set(['a']);
  t.apply({ t: 1, type: 'started', id: 'a', msgId: 'm1' }, 'Regular');
  t.apply({ t: 2, type: 'started', id: 'x', msgId: 'm2' }, 'Regular');
  assert.strictEqual(t.apply({ t: 3, type: 'started', id: 'a', msgId: 'm1' }, 'Regular'), false);
  assert.strictEqual(t.activeIds('Regular', {}).size, 2);
});

test('quests: a quest whose follow-up was accepted later counts as finished', () => {
  const t = new QuestTracker();
  t.needs = new Map([['b', ['a']], ['c', ['b']], ['e', ['d']]]);
  t.apply({ t: 1, type: 'started', id: 'a' }, 'Regular'); // its "finished" message is missing
  t.apply({ t: 5, type: 'started', id: 'c' }, 'Regular'); // needs b, which needs a
  t.apply({ t: 6, type: 'started', id: 'd' }, 'Regular');
  assert.deepStrictEqual([...t.activeIds('Regular', {})].sort(), ['c', 'd']);
  assert.ok(t.completedIds('Regular').has('a'));
  // a follow-up recorded *before* the quest was accepted proves nothing (left-over from an older character)
  const u = new QuestTracker();
  u.needs = t.needs;
  u.apply({ t: 1, type: 'started', id: 'e' }, 'Regular');
  u.apply({ t: 9, type: 'started', id: 'd' }, 'Regular');
  assert.deepStrictEqual([...u.activeIds('Regular', {})].sort(), ['d', 'e']);
  // and a manual tick still wins
  assert.ok(t.activeIds('Regular', { a: { on: true, t: 50 } }).has('a'));
});

test('logs: session mode, map and quest messages, including text appended later', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-logs-'));
  const stamp = '2026.01.02_3-04-05_1.0.0.0.1';
  const f = path.join(dir, 'log_' + stamp);
  fs.mkdirSync(f);
  const L = (t, cat, msg) => '2026-01-02 ' + t + '|1.0.0.0.1|Info|' + cat + '|' + msg + '\r\n';
  const msg = (id, type, n) => L('03:05:0' + n + '.000', 'push-notifications', 'Got notification | ChatMessageReceived') +
    JSON.stringify({ type: 'new_message', message: { _id: 'm' + n, type, templateId: id + ' description' } }, null, 2) + '\r\n';
  const app = path.join(f, stamp + ' application_000.log'), push = path.join(f, stamp + ' push-notifications_000.log');
  fs.writeFileSync(app, '\ufeff' + L('03:04:10.000', 'application', 'Session mode: Pve') + L('03:06:00.000', 'application', 'scene preset path:maps/woods_preset.bundle rcid:woods.scenespreset.asset'));
  const whole = msg('5936d90786f7742b1420ba5b', 10, 1);
  fs.writeFileSync(push, whole + msg('5936da9e86f7742d65037edf', 12, 2).slice(0, 150)); // second message cut off mid-write
  const w = new LogWatcher(dir);
  return w.replay().then((res) => {
    assert.deepStrictEqual(res.events.map((e) => e.kind + ':' + (e.mode || e.scene || e.type)), ['mode:Pve', 'quest:started', 'scene:maps/woods_preset.bundle']);
    fs.writeFileSync(push, whole + msg('5936da9e86f7742d65037edf', 12, 2));
    fs.appendFileSync(app, L('03:07:00.000', 'application', "TRACE-NetworkGameCreate profileStatus: 'Profileid: 5f0000000000000000aabbd1, Status: Busy, Location: Woods, Sid: y'") +
      L('03:07:01.000', 'application', 'Sound settings:') + '{"InvertedXAxis":false,"MouseSensitivity":0.7,"MouseAimingSensitivity":0.5}\r\n' +
      L('03:08:00.000', 'application', 'GameStarted:63.71(11.34) real:80.66(12.06) diff:16.95') +
      L('03:09:30.250', 'application', 'Reason:PacketsQueue, Position:(-58.670, 1.346, 56.035), SpeedLimit:7, CurrentState:Sprint, StrengthSummaryLevel:0, WalkSpeedLimit:1') +
      L('03:20:00.000', 'application', 'GC mode switched to Enabled'));
    const more = w.poll();
    assert.deepStrictEqual(more.map((e) => e.kind + ':' + (e.type || e.nameId || e.value || e.state || '')), ['quest:finished', 'location:Woods', 'sens:0.7', 'start:', 'pos:Sprint', 'end:']);
    assert.deepStrictEqual([more[4].x, more[4].y, more[4].z, more[4].limit], [-58.67, 1.346, 56.035, 7]);
    assert.strictEqual(more[4].t, new Date(2026, 0, 2, 3, 9, 30, 250).getTime());
    assert.strictEqual(more[0].id, '5936da9e86f7742d65037edf');
    assert.strictEqual(more[1].profile, '5f0000000000000000aabbd1');
    assert.deepStrictEqual(w.poll(), []);
    fs.rmSync(dir, { recursive: true, force: true });
  });
});

const rules = new ExitRules(JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'data', 'exit-rules.json'), 'utf8')));
test('exits: the spawn side is settled only when no other side is within running distance', () => {
  const customs = rules.forMap('bigmap');
  const [bx, bz] = customs.zones['Boiler Tanks'][0], [cx, cz] = customs.zones.Customs[0];
  assert.strictEqual(spawnSide(customs, { x: bx + 3, z: bz - 2 }, 5), 'Boiler Tanks');
  assert.strictEqual(spawnSide(customs, { x: cx, z: cz }, 0), 'Customs');
  assert.strictEqual(spawnSide(customs, { x: bx, z: bz }, 600), null);      // ten minutes in: could have come from anywhere
  assert.strictEqual(spawnSide(customs, { x: 5000, z: 5000 }, 5), null);    // nowhere near a spawn point
  assert.strictEqual(spawnSide(customs, { x: bx, z: bz }, undefined), null);
  assert.strictEqual(spawnSide(rules.forMap('factory4_day'), { x: 0, z: 0 }, 900), 'Factory'); // one side only
  assert.strictEqual(spawnSide(null, { x: 0, z: 0 }, 1), null);
});
test('exits: spawn points of one spot become one place on the map', () => {
  const made = spawnPlaces({ zones: { A: [[0, 0], [4, 3], [-3, 2], [200, 0], [204, 2]], B: [[10, 0], [500, 500]] } });
  assert.deepStrictEqual(made, [
    { x: 0.3, z: 1.7, zone: 'A' }, { x: 202, z: 1, zone: 'A' },   // five points, two spots
    { x: 10, z: 0, zone: 'B' }, { x: 500, z: 500, zone: 'B' },     // the other side is kept apart even when close
  ]);
  assert.deepStrictEqual(spawnPlaces(null), []);
  const woods = spawnPlaces(rules.forMap('Woods'));
  assert.strictEqual(new Set(woods.map((s) => s.zone)).size, 2);
  assert.ok(woods.length >= 20 && woods.length <= 40);              // 140 listed points, a few dozen spots
});
test('exits: each side keeps its own exits, unknown exits are never hidden', () => {
  const customs = rules.forMap('BigMap');
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_crossroads', 'Boiler Tanks'), true);
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_crossroads', 'Customs'), false);
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_zb1011', 'Customs'), true);
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_zb1011', 'Boiler Tanks'), false);
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_auto', 'Customs'), true);          // car exit: both sides
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_rail_milbase', 'Customs'), null);  // not in the rules
  assert.strictEqual(exitUsable(customs, 'ex_customs_pmc_crossroads', null), null);         // side unknown
  assert.strictEqual(exitChance(customs, 'ex_customs_pmc_gasstation'), 50);
  assert.strictEqual(exitChance(customs, 'ex_customs_pmc_crossroads'), null);
  const woods = rules.forMap('Woods');
  assert.strictEqual(exitUsable(woods, 'Outskirts', 'Old Station'), true);
  assert.strictEqual(exitUsable(woods, 'Outskirts', 'House'), false);
});
test('exits: the Scav is the character whose id is the PMC id plus one', () => {
  const seen = new Set(['5f0000000000000000aabbd0', '5f0000000000000000aabbd1', '6a00000000000000000000ff']);
  assert.strictEqual(isScavProfile('5f0000000000000000aabbd1', seen), true);
  assert.strictEqual(isScavProfile('5f0000000000000000aabbd0', seen), false);
  assert.strictEqual(isScavProfile('6a00000000000000000000ff', seen), false);
  assert.strictEqual(isScavProfile('6a0000000000000000000100', seen), true);  // carries over the last digits
  assert.strictEqual(isScavProfile('not-an-id', seen), false);
});

test('facing: yaw of a screenshot quaternion', () => {
  near(yawOf(quatOfYaw(37)), 37, 1e-6);
  near(yawOf(quatOfYaw(-120)), -120, 1e-6);
  near(yawOf([0.12467, 0.44491, -0.06258, 0.88464]), 53.4, 0.5);
  assert.strictEqual(yawOf([0.70711, 0, 0, 0.70711]), null); // straight up: no compass direction
});
test('facing: degrees per mouse count are measured from two screenshots, then the arrow follows the mouse', () => {
  const m = new FacingModel(null);
  const K = 0.045; // true degrees per count
  let t = 100000, yaw = 10;
  const turn = (deg, ms) => { m.move(Math.round(deg / K), t + ms / 2); yaw = wrap180(yaw + deg); t += ms; };
  m.shot(yaw, t);
  assert.strictEqual(m.yaw(), null);                 // not measured yet
  turn(90, 5000); m.shot(yaw, t);                    // a quarter turn, 5 s apart
  near(m.k, K, 1e-4);
  turn(-140, 3000);
  near(wrap180(m.yaw() - yaw), 0, 0.2);              // follows the mouse without a new screenshot
  turn(400, 60000); m.shot(yaw, t);                  // more than a full turn: agrees with the estimate, so it refines it
  near(m.k, K, 1e-4);
  near(wrap180(m.yaw() - yaw), 0, 1e-6);
});
test('facing: a pair that proves nothing is ignored', () => {
  const m = new FacingModel(null);
  m.shot(0, 1000);
  m.move(900, 2000); m.move(-880, 2500);             // looked left and right, ended where it started
  m.shot(1, 6000);
  assert.strictEqual(m.k, null);
  m.move(2000, 7000);
  m.shot(-89, 9000);                                 // mouse went right, heading went left: a turn of more than half a circle
  assert.strictEqual(m.k, null);
});
test('facing: movement that arrives after the screenshot was taken counts from that screenshot', () => {
  const m = new FacingModel(0.05);
  m.move(100, 9000);            // before the picture
  m.move(200, 9950);            // after the picture was taken (the file shows up a moment later)
  m.shot(40, 10000);
  near(m.yaw(), 40 + 200 * 0.05, 1e-9);
});
test('facing: turning while the screenshot is taken teaches nothing, and one odd pair cannot replace a stored value', () => {
  const m = new FacingModel(null);
  m.shot(0, 10000);
  for (let i = 0; i < 40; i++) m.move(50, 10100 + i * 50);   // still turning when the second picture is taken
  m.shot(90, 12050);
  assert.strictEqual(m.k, null);
  const stored = new FacingModel(0.045);
  stored.shot(0, 1000);
  stored.move(1800, 2000);
  stored.shot(90, 4000);                                     // this pair alone says 0.05
  near(stored.k, 0.045, 1e-12);
});
test('facing: a settled turning speed is not dragged down by aiming, and follows a real change', () => {
  const K = 0.0856;
  const play = (m, k, pairs, t0) => {                        // pairs of screenshots 11 s apart, turning by k per count
    let t = t0, yaw = 0;
    m.shot(yaw, t);
    for (const net of pairs) { m.move(net, t + 3000); yaw = wrap180(yaw + k * net); t += 11000; m.shot(yaw, t); }
    return t;
  };
  // a fight: five turns in a row made while aiming (0.5 / 0.7 of the usual speed), hip turns before
  const m = new FacingModel(K);
  let t = play(m, K, [900, -1200, 700], 100000);
  t = play(m, K * 0.5 / 0.7, [800, -1000, 1100, -900, 700], t + 20000);
  near(m.k, K, 1e-12);                                       // unmoved: pairs that fit the usual speed are still around
  // through a scope for a long while: ten turns at a third of the speed, nothing else
  t = play(m, K / 3, [2000, -2500, 1800, -2200, 2400, -1900, 2100, -2300, 1700, -2600], t + 20000);
  near(m.k, K, 1e-12);
  // the mouse was set twice as fast: every pair now says so, and none fits the old value any more
  const n = new FacingModel(K);
  play(n, 2 * K, [500, -700, 600, -450], 100000);
  near(n.k, 2 * K, 1e-9);
  // ... or half as fast: taken as well, but only once nothing speaks for the old value
  const h = new FacingModel(K);
  t = play(h, K / 2, [1500, -2000, 1700, -1400], 100000);
  near(h.k, K, 1e-12);                                       // four pairs are not yet beyond doubt
  for (let i = 0; i < 26; i++) t = play(h, K / 2, [1600, -1800], t + 1000);
  near(h.k, K / 2, 1e-9);
});
test('facing: the heading to move along, how far it may be off, and how the last estimate compared', () => {
  const m = new FacingModel(null);
  assert.strictEqual(m.heading(), null); assert.strictEqual(m.doubt(), 180);   // no screenshot yet
  assert.strictEqual(m.shot(20, 1000), null);
  assert.strictEqual(m.heading(), 20); assert.strictEqual(m.doubt(), 5);       // not measured, but the mouse has not moved
  m.move(30, 1500);
  assert.strictEqual(m.heading(), 20);
  m.move(500, 2000);
  assert.strictEqual(m.heading(), null);                                       // turned by an unknown amount
  const k = new FacingModel(0.05);
  k.shot(0, 1000);
  near(k.doubt(), 3, 1e-9);
  k.move(1800, 3000);                                                          // a quarter turn right
  near(k.heading(), 90, 1e-9);
  near(k.doubt(), DOUBT.base + DOUBT.net * 90 + DOUBT.travel * 90, 1e-9);      // a stored value is a settled one
  k.move(-1800, 5000);                                                         // and back: the turn cancels, the travel stays
  near(k.doubt(), DOUBT.base + DOUBT.travel * 180, 1e-9);
  k.move(1000, 8000);
  const check = k.shot(56, 12000);                                             // predicted 50, really 56
  near(check.turned, 50, 1e-9); near(check.off, 6, 1e-9);
});
test('facing: pressing the key right after the turn is fine; several unclear pairs together still tell', () => {
  // as recorded in a real raid: the mouse stops a third of a second before the file appears
  const m = new FacingModel(null);
  m.shot(76, 10000);
  for (let i = 0; i < 8; i++) m.move(-99, 10600 + i * 50);   // a turn that ends 350 ms before the next file
  m.shot(76 - 67.8, 11300);
  near(m.k, 67.8 / 792, 1e-9);
  // no single clean pair: each has much more back-and-forth than net turn, but they agree
  const K = 0.0856;
  const v = new FacingModel(null);
  let t = 100000, yaw = 0;
  v.shot(yaw, t);
  for (const [net, extra] of [[1024, 1200], [-1500, 900], [2500, 1500], [-700, 800]]) {
    v.move(extra, t + 1000); v.move(-extra, t + 2000); v.move(net, t + 3000);
    yaw = wrap180(yaw + K * net); t += 11000;
    v.shot(yaw, t);
  }
  near(v.k, K, 1e-6);
  assert.strictEqual(v.obs.length >= 3, true);
  // one pair of them alone would not have been enough
  const one = new FacingModel(null);
  one.shot(0, 1000); one.move(1200, 2000); one.move(-1200, 3000); one.move(1024, 4000); one.shot(K * 1024, 12000);
  assert.strictEqual(one.k, null);
});
test('facing: while sprinting the mouse turns the view half as far', () => {
  const m = new FacingModel(0.08);
  m.shot(0, 1000);
  m.move(500, 2000);                 // standing: 40 degrees
  m.move(500, 3000, SPRINT_TURN);    // sprinting: 20 degrees
  near(m.yaw(), 60, 1e-9);
  assert.strictEqual(SPRINT_TURN, 0.5);
});
test('facing: aiming turns the view by the measured part of the plain speed', () => {
  const m = new FacingModel(0.085); m.setAim(0.5 / 0.7); m.shot(0, 1000);
  near(m.aim, 0.478, 0.001);
  // a full circle while aiming took 8860 counts in the measured test, one while not aiming 4235
  m.move(8860 / 4, 3000, m.aim, { aimed: true });
  near(m.yaw(), 90, 1);
  m.setAim(0); assert.strictEqual(m.aim, null);
  m.setAim(undefined); assert.strictEqual(m.aim, null);
});

test('facing: a sprint turns the view no faster than the limit, however the mouse reports arrive', () => {
  const K = 0.08, max = 400;
  const spin = (each, gap, lumps) => {
    const m = new FacingModel(K); m.shot(0, 0);
    let sum = 0, last = 0;
    m.on('yaw', (y) => { sum += wrap180(y - last); last = y; });
    for (let i = 1; i <= 40; i++) m.move(each, 1000 + Math.ceil(i / lumps) * lumps * gap, 0.5, { max });
    return { sum, A: m.A * K };
  };
  // 40 reports 25 ms apart = one second; 500 counts each would be 800 degrees: only the limit goes through
  const fast = spin(500, 25, 1);
  assert.ok(fast.sum >= 390 && fast.sum <= 441, 'turned ' + fast.sum);
  near(fast.A, fast.sum, 1e-6);                                   // what did not turn the view is not counted as turning either
  // the same mouse, but the reports come three at a time
  const lumpy = spin(500, 25, 3);
  assert.ok(Math.abs(lumpy.sum - fast.sum) <= 45, 'lumps ' + lumpy.sum);
  // below the limit nothing is lost, also not in lumps
  near(spin(100, 25, 1).sum, 160, 1e-6);
  near(spin(100, 25, 3).sum, 160, 1e-6);
  // without a limit, or before the turning speed is known, everything counts
  const free = new FacingModel(K); free.shot(0, 0); free.move(500, 1000, 0.5); near(free.yaw(), 20, 1e-9);
  const young = new FacingModel(null); young.shot(0, 0); young.move(5000, 1000, 0.5, { max }); near(young.C, 2500, 1e-9);
});

test('facing: a big miss at a screenshot is explained when another reading of the mouse fits', () => {
  const K = 0.08;
  const make = () => { const m = new FacingModel(K); m.setAim(0.5 / 0.7); m.shot(0, 1000); return m; };
  // 1500 counts while the keys said "sprinting": 60 degrees expected, but the view turned 120
  let m = make(); m.move(1500, 3000, SPRINT_TURN);
  let c = m.shot(120, 12000, 0);
  near(c.off, 60, 1e-9); assert.strictEqual(c.why, 'sprint-off');
  // 1500 counts while not sprinting: 120 expected, the view turned 60: half speed throughout
  m = make(); m.move(1500, 3000);
  assert.strictEqual(m.shot(60, 12000, 0).why, 'sprint-on');
  // ... or 86: the aiming sensitivity (0.5 / 0.7 of the plain one)
  m = make(); m.move(1500, 3000);
  assert.strictEqual(m.shot(120 * m.aim, 12000, 0).why, 'aim');
  // the keys said aiming, the view turned at full speed
  m = make(); m.move(1500, 3000, m.aim, { aimed: true });
  near(m.yaw(), 120 * m.aim, 1e-9);
  assert.strictEqual(m.shot(120, 12000, 0).why, 'aim-off');
  // turning at 400 degrees a second while the picture was taken: its moment is not known that exactly
  m = make(); for (let t = 11700; t <= 12200; t += 25) m.move(125, t);
  c = m.shot(160, 12000, 0);                                       // 130 expected: 30 off, and no other reading fits
  near(c.off, 30, 1e-9); assert.strictEqual(c.why, 'timing');
  // a small miss needs no explanation, a big one that nothing explains says so
  m = make(); m.move(1000, 3000);
  assert.strictEqual(m.shot(70, 12000, 0).why, undefined);
  m = make(); m.move(1000, 3000);
  assert.strictEqual(m.shot(-150, 12000, 0).why, 'unknown');
  m = make(); m.move(1000, 3000);
  assert.strictEqual(m.shot(-150, 60000, 0).why, 'gap');
});
test('facing: a new game sensitivity rescales the measurement', () => {
  const m = new FacingModel(0.04);
  m.rescale(0.35 / 0.7);
  near(m.k, 0.02, 1e-12);
});

// hold `keys` for `seconds`, the way the program does it: one step every 50 ms
function hold(m, keys, seconds, clock) {
  m.setKeys(keys, clock.t);
  for (let i = 0; i < Math.round(seconds * 20); i++) { clock.t += 50; m.advance(clock.t); }
  m.setKeys(0, clock.t);
}
// the same without letting go at the end
function press(m, keys, seconds, clock) {
  m.setKeys(keys, clock.t);
  for (let i = 0; i < Math.round(seconds * 20); i++) { clock.t += 50; m.advance(clock.t); }
}
test('motion: holding forward moves along the facing, sideways keys move across it', () => {
  let yaw = 0;
  const m = new MotionModel(null, () => yaw);
  const c = { t: 1000 };
  m.fix(100, 200, c.t);
  hold(m, KEY.forward | KEY.sprint, 10, c);          // sprint "north" (+z)
  near(m.estimate().x, 100, 1e-6); near(m.estimate().z, 200 + 10 * S, 1e-6);
  yaw = 90;
  hold(m, KEY.forward, 5, c);                        // run "east" (+x)
  near(m.estimate().x, 100 + 5 * W, 1e-6);
  yaw = 0;
  hold(m, KEY.right, 2, c);                          // strafe right while facing north: +x
  near(m.estimate().x, 100 + 7 * W, 1e-6);
  hold(m, KEY.forward | KEY.back, 3, c);             // opposite keys cancel
  hold(m, KEY.sprint, 3, c);                         // sprint alone moves nothing
  near(m.estimate().z, 200 + 10 * S, 1e-6);
  const before = m.estimate();
  hold(m, KEY.forward | KEY.right, 4, c);            // diagonal: same speed, split between both
  near(Math.hypot(m.estimate().x - before.x, m.estimate().z - before.z), 4 * W, 1e-6);
  near(m.estimate().r, MG.base + MG.speed * G * (10 * S + 11 * W), 1e-6); // nothing measured yet: the wider share of the way
});
test('motion: no position before the first fix; without a facing only the margin grows', () => {
  let yaw = null;
  const m = new MotionModel(null, () => yaw);
  const c = { t: 0 };
  hold(m, KEY.forward, 5, c);
  assert.strictEqual(m.estimate(), null);
  m.fix(0, 0, c.t);
  assert.strictEqual(m.estimate().r, 0);
  hold(m, KEY.forward, 5, c);                        // moving, but which way is not known
  near(m.estimate().z, 0, 1e-9); near(m.estimate().x, 0, 1e-9);
  near(m.estimate().r, MG.base + MG.blind * 5 * W, 1e-6);
  yaw = 0;
  m.fix(0, 0, c.t, false);
  m.setKeys(KEY.forward, c.t);
  c.t += 60000; m.advance(c.t);                      // nobody watched for a minute: not a minute of running north
  near(m.estimate().z, 0, 1e-9);
  assert.ok(m.estimate().r > 150);
  m.setKeys(0, c.t);
  m.fix(0, 500, c.t);                                // and nothing is learned from it
  assert.deepStrictEqual(m.measured(), { walk: null, sprint: null });
});
test('motion: sprint and run speed are measured from two fixes with a straight run in between', () => {
  const m = new MotionModel(null, () => 30);
  const c = { t: 0 };
  const dir = [Math.sin(Math.PI / 6), Math.cos(Math.PI / 6)];
  m.fix(0, 0, c.t);
  hold(m, KEY.forward | KEY.sprint, 10, c);
  const check = m.fix(dir[0] * 61, dir[1] * 61, c.t); // really covered 61 m in those 10 s
  near(check.moved, 10 * S, 1e-6); near(check.err, Math.abs(10 * S - 61), 1e-6); near(check.secs, 10, 1e-9);
  near(m.speed.sprint, 6.1, 1e-6);
  near(m.estimate().x, dir[0] * 61, 1e-9);           // and the estimate starts again from the fix
  hold(m, KEY.forward, 8, c);
  m.fix(dir[0] * (61 + 20), dir[1] * (61 + 20), c.t);
  near(m.speed.walk, 2.5, 1e-6);
  assert.deepStrictEqual(Object.keys(m.measured()), ['walk', 'sprint']);
  hold(m, KEY.forward, 10, c);
  near(m.estimate().r, MG.base + MG.speed * M * 25, 1e-6);            // a measured speed: the narrower share of the way
});
test('motion: runs that prove nothing are ignored', () => {
  let yaw = 0;
  const m = new MotionModel(null, () => yaw);
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  hold(m, KEY.forward | KEY.sprint, 5, c); yaw = 90; hold(m, KEY.forward | KEY.sprint, 5, c);  // a corner in the middle
  m.fix(30, 30, c.t);
  yaw = 0;
  hold(m, KEY.forward | KEY.sprint, 10, c);
  m.fix(30 + 50, 30 + 20, c.t);                      // ended up somewhere the keys do not explain
  hold(m, KEY.forward | KEY.sprint, 5, c); hold(m, KEY.forward, 5, c);
  m.fix(80, 50 + 45, c.t);                           // half sprint, half run: cannot be split
  hold(m, KEY.forward | KEY.sprint, 10, c);
  m.fix(80, 95 + 30, c.t);                           // ran into a wall: 3 m/s is not a sprint
  hold(m, KEY.forward | KEY.sprint, 2, c);
  m.fix(80, 125 + 12, c.t);                          // too short to tell
  near(m.speed.sprint, S, 1e-9); near(m.speed.walk, W, 1e-9);
  assert.deepStrictEqual(m.measured(), { walk: null, sprint: null });
  // a "sprint" barely faster than the measured running speed means the pace was misread
  const m2 = new MotionModel({ walk: 4 }, () => 0);
  const c2 = { t: 0 };
  m2.fix(0, 0, c2.t);
  hold(m2, KEY.forward | KEY.sprint, 10, c2);
  m2.fix(0, 45, c2.t);
  assert.strictEqual(m2.measured().sprint, null);
});
test('motion: tap-to-sprint switches on with a tap, off with a second tap or when forward is let go', () => {
  const m = new MotionModel(null, () => 0, true);
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  press(m, KEY.forward, 2, c);                       // run 2 s
  press(m, KEY.forward | KEY.sprint, 0.1, c);        // tap Shift...
  press(m, KEY.forward, 4.9, c);                     // ...and keep sprinting with only forward held
  near(m.estimate().z, 2 * W + 5 * S, 1e-6);
  press(m, KEY.forward | KEY.sprint, 0.1, c);        // second tap: back to running
  press(m, KEY.forward, 1.9, c);
  near(m.estimate().z, 4 * W + 5 * S, 1e-6);
  press(m, KEY.forward | KEY.sprint, 0.1, c); press(m, KEY.forward, 0.9, c);   // sprint again for 1 s
  press(m, 0, 1, c);                                 // stop
  press(m, KEY.forward, 2, c);                       // forward again: running, the sprint did not survive the stop
  near(m.estimate().z, 6 * W + 6 * S, 1e-6);
  press(m, KEY.sprint, 0.1, c); press(m, 0, 0.5, c); // a tap while standing still, long before moving: nothing
  press(m, KEY.forward, 1, c);
  near(m.estimate().z, 7 * W + 6 * S, 1e-6);
  press(m, 0, 1, c);
  press(m, KEY.sprint, 0.1, c);                      // Shift a moment before forward: sprint forward
  press(m, KEY.forward | KEY.sprint, 0.05, c); press(m, KEY.forward, 0.95, c);
  near(m.estimate().z, 7 * W + 7 * S, 1e-6);
  assert.strictEqual(sprintIsToggle({ keyBindings: [{ keyName: 'Sprint', pressType: 'Press' }] }), true);
  assert.strictEqual(sprintIsToggle({ keyBindings: [{ keyName: 'Sprint', pressType: 'Continuous' }] }), false);
  assert.strictEqual(sprintIsToggle({}), false);
});
test('motion: a sprint longer than the stamina lasts widens the margin and is not used for measuring', () => {
  const m = new MotionModel(null, () => 0);
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  hold(m, KEY.forward | KEY.sprint, 10, c);
  near(m.estimate().r, MG.base + MG.speed * G * 10 * S, 1e-6);
  m.fix(0, 60, c.t, false);
  hold(m, KEY.forward | KEY.sprint, 10, c);          // no rest in between: 20 s in one breath
  near(m.estimate().r, MG.base + MG.speed * G * 10 * S + MG.breath * 5 * (S - W), 0.3);
  m.fix(0, 120, c.t, false);
  c.t += 60000;                                      // a minute's rest
  hold(m, KEY.forward | KEY.sprint, 30, c);
  near(m.estimate().r, MG.base + MG.speed * G * 30 * S + MG.breath * 15 * (S - W), 0.3);
  m.fix(0, 120 + 190, c.t);                          // would read as 6.3 m/s, but half of it may have been run
  assert.deepStrictEqual(m.measured(), { walk: null, sprint: null });
});
test('motion: a fix that arrives late is put at the moment it belongs to', () => {
  const m = new MotionModel({ walk: 4, sprint: 6 }, () => 0);
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  hold(m, KEY.forward, 10, c);
  near(m.estimate().z, 40, 1e-6);
  const check = m.fix(0, 30, 8000);                  // "at 8 s you were at 30 m", heard at 10 s
  near(check.moved, 32, 1e-6); near(check.err, 2, 1e-6);
  near(m.speed.walk, 3.875, 1e-6);                   // 30 m in 8 s, next to the stored 4 m/s
  near(m.estimate().z, 30 + 2 * 3.875, 1e-6);        // plus the two seconds run since
  assert.strictEqual(m.fix(0, 10, 5000), null);      // older than what is already known
  assert.strictEqual(m.fix(0, 10, -30000), null);    // from before the keys were watched
  near(m.estimate().z, 37.75, 1e-6);
});
test('motion: the less certain the facing, the wider the margin', () => {
  let doubt = 0;
  const m = new MotionModel({ walk: 4, sprint: 6 }, { yaw: () => 0, doubt: () => doubt });
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  hold(m, KEY.forward, 10, c);
  near(m.estimate().r, MG.base + MG.speed * M * 40, 1e-6);
  m.fix(0, 40, c.t, false);
  doubt = 60;
  hold(m, KEY.forward, 10, c);
  near(m.estimate().r, MG.base + (MG.speed * M + MG.turn) * 40, 1e-6); // 60 degrees off: the whole distance, by its weight
});
test('motion: aiming is followed from its button, tap or hold, and ends as in the game', () => {
  const W = KEY.forward, SH = KEY.sprint, AIM = KEY.aim;
  let t = 0; const seen = [];
  const m = new MotionModel({ walk: 4, sprint: 6 }, () => 0, { sprintToggle: true, walk: 'press', jump: 'release', aim: 'press' });
  m.on('unsure', (why) => seen.push(why));
  const keys = (k, quiet) => { t += 100; m.setKeys(k, t, quiet); };
  const go = (s) => { const z = m.estimate() ? m.estimate().z : 0; for (let i = 0; i < s * 10; i++) { t += 100; m.advance(t); } return m.estimate().z - z; };
  keys(0); m.fix(0, 0, t);
  assert.ok(!m.aiming());
  keys(AIM); assert.ok(m.aiming()); keys(0); assert.ok(m.aiming());                  // a tap raises the sight...
  keys(W); near(go(1), 4 * PACE.aim, 1e-6); assert.ok(m.moving());
  keys(W | AIM); keys(W); assert.ok(!m.aiming()); near(go(1), 4, 1e-6);              // ...the next one lowers it
  keys(W | AIM); keys(W); assert.ok(m.aiming());
  keys(W | SH); assert.ok(m.sprinting() && !m.aiming()); keys(W);                    // sprinting lowers it for good
  near(go(1), 6, 1e-6);
  keys(W | AIM); assert.ok(m.aiming() && !m.sprinting()); keys(W);                   // aiming ends the sprint
  near(go(1), 4 * PACE.aim, 1e-6);
  t += 100; m.lower(t); assert.ok(!m.aiming());                                      // the inventory came up
  keys(W | AIM, true); assert.ok(!m.aiming()); keys(W, true);                        // not a press: the window came and went
  // a sprint also ends the slow walk
  keys(W | KEY.walk); keys(W); near(go(1), 4 * PACE.slow, 1e-6);
  keys(W | SH); keys(W); near(go(1), 6, 1e-6);
  assert.deepStrictEqual(seen, []);
  keys(W | SH); keys(W); near(go(1), 4, 1e-6);                                       // second tap: off, at full walking pace
  assert.deepStrictEqual(seen, ['sprint']);
  keys(W | KEY.jump); keys(W); assert.deepStrictEqual(seen, ['sprint', 'jump']);
  keys(W | AIM); keys(W); m.reset(); assert.ok(!m.aiming());
  // aiming by holding the button
  const h = new MotionModel(null, () => 0, { aim: 'hold' });
  h.setKeys(AIM, 100); assert.ok(h.aiming()); h.setKeys(0, 200); assert.ok(!h.aiming());
  // not followed: the button does nothing
  const n = new MotionModel(null, () => 0, {}); n.setKeys(AIM, 100); assert.ok(!n.aiming()); assert.strictEqual(n.pace(false), 1);
});

test('motion: what the game logs about the pace overrides the guess from the keys', () => {
  const m = new MotionModel({ walk: 4, sprint: 6 }, () => 0, true);
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  press(m, KEY.forward, 2, c);                       // taken for running...
  near(m.estimate().z, 8, 1e-6);
  m.sync('Sprint', 7, 1000);                         // ...but the game says it was a sprint at 1 s
  m.fix(0, 4, 1000, false);
  near(m.estimate().z, 4 + 6, 1e-6);                 // so the second since counts as sprinting
  press(m, KEY.forward, 1, c);
  near(m.estimate().z, 16, 1e-6);
  press(m, KEY.forward | KEY.sprint, 0.1, c); press(m, KEY.forward, 0.9, c);   // a tap: back to running
  m.sync('Sprint', 7, c.t - 2000);                   // an older line does not undo the tap
  press(m, KEY.forward, 1, c);
  near(m.estimate().z, 16 + 4 + 4, 1e-6);
  // the speed the game allows is an upper bound for what is measured
  m.fix(0, 0, c.t, false);
  press(m, 0, 0.1, c);
  press(m, KEY.forward | KEY.sprint, 0.1, c); press(m, KEY.forward, 9.9, c);
  m.fix(0, 75, c.t);
  near(m.speed.sprint, 6, 1e-9);                     // 7.5 m/s is more than the 7 the game allows
});

test('motion: the speeds are worked out from many mixed stretches together', () => {
  let yaw = 0;
  const m = new MotionModel(null, () => yaw);
  const c = { t: 0 };
  let x = 0, z = 0;
  m.fix(0, 0, c.t);
  for (let i = 0; i < 18; i++) {
    yaw = (i * 50) % 360;
    const run = 3 + (i % 4), sprint = 2 + (i % 3);     // seconds of each: no stretch is one pace only
    hold(m, KEY.forward, run, c); hold(m, KEY.forward | KEY.sprint, sprint, c);
    let d = 2.0 * run + 7.0 * sprint;                  // really 2 m/s and 7 m/s
    if (i === 6) d *= 0.4;                             // once held up at a wall
    x += Math.sin((yaw * Math.PI) / 180) * d; z += Math.cos((yaw * Math.PI) / 180) * d;
    m.fix(x, z, c.t);
    if (i < 14) assert.deepStrictEqual(m.measured(), { walk: null, sprint: null });  // fifteen stretches are needed
  }
  near(m.speed.walk, 2.0, 0.03); near(m.speed.sprint, 7.0, 0.03);
  // speeds that already fit are left alone: nothing is gained by chasing small differences
  const n = new MotionModel({ walk: 2.1, sprint: 6.8 }, () => 0);
  const d = { t: 0 };
  let far = 0;
  n.fix(0, 0, d.t);
  for (let i = 0; i < 18; i++) {
    hold(n, KEY.forward, 4, d); hold(n, KEY.forward | KEY.sprint, 3, d);
    far += 2.0 * 4 + 7.0 * 3;
    n.fix(0, far, d.t);
  }
  near(n.speed.walk, 2.1, 1e-9); near(n.speed.sprint, 6.8, 1e-9);
});
test('motion: the ring is sized by how the recent estimates turned out', () => {
  // n stretches of 10 s straight ahead; the truth drifts `side` metres sideways in each of them
  const run = (side, n) => {
    const m = new MotionModel({ walk: 3 }, () => 0);
    const c = { t: 0 };
    let x = 0, z = 0, r = null;
    m.fix(0, 0, c.t);
    for (let i = 0; i < n; i++) {
      hold(m, KEY.forward, 10, c);
      r = m.estimate().r;
      x += side; z += 30;
      m.fix(x, z, c.t);
    }
    return { m, r };
  };
  const cautious = MG.base + MG.speed * SHARE.measured * 30;
  near(run(0, RING.min - 1).r, cautious, 1e-6);                    // too few checks: the size the keys give
  const good = run(0, 20);                                          // every estimate was right on
  near(good.m.scale, RING.range[0], 1e-9);
  near(good.r, Math.max(RING.floor, RING.range[0] * cautious), 1e-6);
  const bad = run(6, 20);                                           // each one 6 m beside the truth
  assert.ok(bad.m.scale > 1.3 && bad.m.scale <= RING.range[1]);
  assert.ok(bad.r >= 5.9 && bad.r < 7);                             // the ring has grown to just hold the miss
  // the recent checks are kept with the measured speeds, so a restart starts where it left off
  const again = new MotionModel({ walk: 3, ring: bad.m.ratios }, () => 0);
  near(again.scale, bad.m.scale, 1e-9);
});
test('motion: a fix tells how far and which way the keys were off', () => {
  const m = new MotionModel({ walk: 3 }, () => 0);                  // facing +Z
  const c = { t: 0 };
  m.fix(0, 0, c.t);
  hold(m, KEY.forward, 10, c);
  const check = m.fix(15, 15, c.t);                                 // really went 21 m, half-right of where the keys said
  near(check.said, 30, 1e-6); near(check.went, Math.hypot(15, 15), 1e-6); near(Math.abs(check.bend), 45, 1e-6);
});
test('motion: crouching, lying down and the slow walk are followed from their keys', () => {
  const ctl = { sprintToggle: true, duck: 'release', prone: 'release', walk: 'press', jump: 'release' };
  const m = new MotionModel({ walk: 4, sprint: 6 }, () => 0, ctl);
  const c = { t: 0 };
  const tap = (key, also) => { press(m, key | (also || 0), 0.1, c); press(m, also || 0, 0, c); };
  let z = 0;
  const ran = (metres) => { z += metres; near(m.estimate().z, z, 1e-6); };
  m.fix(0, 0, c.t);
  tap(KEY.duck); press(m, KEY.forward, 2, c);                  // crouch, then move
  ran(2 * 4 * PACE.crouch);
  near(m.estimate().r, MG.base + MG.speed * M * z + MG.stance * 2 * 4 * (1 - PACE.crouch), 1e-6);   // a guessed pace: the margin takes the difference
  tap(KEY.duck, KEY.forward); press(m, KEY.forward, 2, c);     // up again (the tap itself is still crouched)
  ran(0.1 * 4 * PACE.crouch + 2 * 4);
  tap(KEY.prone, KEY.forward); press(m, KEY.forward, 2, c);    // lie down and crawl
  ran(0.1 * 4 + 2 * 4 * PACE.prone);
  tap(KEY.duck, KEY.forward); press(m, KEY.forward, 1, c);     // crouch key while lying: up
  ran(0.1 * 4 * PACE.prone + 1 * 4 * PACE.crouch);
  tap(KEY.walk, KEY.forward); press(m, KEY.forward, 1, c);     // slow walk on top of the crouch
  ran(0.1 * 4 * PACE.crouch * PACE.slow + 1 * 4 * PACE.crouch * PACE.slow);
  press(m, KEY.forward | KEY.sprint, 0.1, c); press(m, KEY.forward, 0.9, c);   // a sprint gets up and ignores the slow walk
  ran(6);
  press(m, 0, 1, c);
  press(m, KEY.forward, 1, c);                                 // afterwards: upright, and the slow walk is over
  ran(4);
  tap(KEY.walk, KEY.forward); tap(KEY.walk, KEY.forward); tap(KEY.duck, KEY.forward); tap(KEY.jump, KEY.forward);   // slow walk on and off; crouch; a jump gets up
  press(m, KEY.forward, 1, c);
  ran(0.1 * 4 * PACE.slow + 0.1 * 4 + 0.1 * 4 + 0.1 * 4 * PACE.crouch + 4);              // (slow walk acts on the way down, crouch and jump on the way up)
  // keys that come and go with the pointer (inventory opened with Ctrl held) are not taps
  m.setKeys(KEY.duck | KEY.forward, c.t); c.t += 500; m.advance(c.t); z += 2;
  m.setKeys(0, c.t, true);
  press(m, KEY.forward, 1, c);
  ran(4);
  // nothing is measured from a run at a guessed pace
  m.fix(0, 0, c.t, false);
  tap(KEY.duck); press(m, KEY.forward, 10, c);
  m.fix(0, 30, c.t);
  near(m.speed.walk, 4, 1e-9);
  // the game's log names lying down
  m.sync('ProneIdle', 0.6, c.t);
  press(m, KEY.forward, 1, c);
  near(m.estimate().z, 30 + 4 * PACE.prone, 1e-6);
  m.sync('Run', 4.6, c.t);
  press(m, KEY.forward, 1, c);
  near(m.estimate().z, 30 + 4 * PACE.prone + 4, 1e-6);
});

test('motion: movement keys come from the game\'s control settings', () => {
  assert.deepStrictEqual(moveKeys({}), [[87], [83], [65], [68], [160], [], [], [], []]);
  const control = {
    axisBindings: [
      { axisName: 'MoveX', pairs: [{ positive: { keyCode: ['RightArrow'] }, negative: { keyCode: ['LeftArrow'] } }, { positive: { keyCode: [] }, negative: { keyCode: [] } }] },
      { axisName: 'MoveY', pairs: [{ positive: { keyCode: ['UpArrow'] }, negative: { keyCode: ['DownArrow'] } }, { positive: { keyCode: ['W'] }, negative: { keyCode: [] } }] },
      { axisName: 'TurnX', pairs: [{ positive: { isAxis: true, keyCode: [] }, negative: { isAxis: true, keyCode: [] } }] },
    ],
    keyBindings: [
      { keyName: 'Sprint', variants: [{ keyCode: ['Mouse4'] }, { keyCode: ['D', 'LeftAlt'] }], pressType: 'Press' },
      { keyName: 'Jump', variants: [{ keyCode: ['Space'] }, { keyCode: [] }], pressType: 'Release' },
      { keyName: 'Duck', variants: [{ keyCode: ['LeftControl'] }], pressType: 'Release' },
      { keyName: 'Prone', variants: [{ keyCode: ['V'] }], pressType: 'Continuous' },
      { keyName: 'Walk', variants: [{ keyCode: ['CapsLock'] }], pressType: 'DoubleClick' },
      { keyName: 'NextWalkPose', variants: [{ keyCode: ['LeftControl'], isAxis: true }] },
      { keyName: 'Inventory', variants: [{ keyCode: ['Tab'] }], pressType: 'Press' },
    ],
  };
  assert.deepStrictEqual(moveKeys(control), [[38, 87], [40], [37], [39], [6], [162], [86], [20], [32]]);
  assert.deepStrictEqual(controlsOf(control), { sprintToggle: true, duck: 'release', prone: 'hold', walk: null, jump: 'release', aim: null });
  assert.deepStrictEqual(controlsOf({}), { sprintToggle: false, duck: null, prone: null, walk: null, jump: null, aim: null });
  const aim = (pressType, ...codes) => ({ keyBindings: [{ keyName: 'Aim', pressType, variants: codes.map((c) => ({ keyCode: c })) }] });
  assert.deepStrictEqual([controlsOf(aim('Press', ['Mouse1'])).aim, aimKeysOf(aim('Press', ['Mouse1'], []))], ['press', [2]]);
  assert.deepStrictEqual([controlsOf(aim('Continuous', ['Mouse1'], ['K'])).aim, aimKeysOf(aim('Continuous', ['Mouse1'], ['K']))], ['hold', [2, 75]]);
  assert.deepStrictEqual(aimKeysOf(aim('Press', ['LeftAlt', 'Mouse1'])), []);        // two keys at once
  assert.deepStrictEqual(aimKeysOf(aim('DoubleClick', ['Mouse1'])), []);
  assert.deepStrictEqual([aimKeysOf({}), aimKeysOf(null)], [[], []]);
  // the screenshot key, for automatic screenshots: one plain key or nothing
  const shot = (variants) => shotKeyOf({ keyBindings: [{ keyName: 'MakeScreenshot', variants }] });
  assert.deepStrictEqual(shot([{ keyCode: ['Pause'] }, { keyCode: [] }]), { vk: 19, name: 'Pause' });
  assert.deepStrictEqual(shot([{ keyCode: ['Print'] }]), { vk: 44, name: 'Print' });
  assert.deepStrictEqual(shot([{ keyCode: ['LeftControl', 'P'] }, { keyCode: ['F11'] }]), { vk: 122, name: 'F11' });
  assert.strictEqual(shot([{ keyCode: ['LeftControl', 'P'] }]), null);
  assert.strictEqual(shot([{ keyCode: ['Mouse3'] }]), null);
  assert.strictEqual(shotKeyOf({}), null);
});

test('data: nearby item spawns collapse into one place', () => {
  const c = clusterPoints([{ x: 0, y: 0, z: 0 }, { x: 1, y: 0.2, z: 1 }, { x: 50, y: 0, z: 0 }], 4);
  assert.strictEqual(c.length, 2);
});
test('data: map variants resolve to the map that draws them', () => {
  const ds = new DataStore({ cacheDir: os.tmpdir(), bundledDir: path.join(__dirname, '..', 'data'), fetch: null });
  ds.setMapDefs(defs);
  assert.strictEqual(ds.keyForApiMap({ normalizedName: 'customs' }), 'customs');
  assert.strictEqual(ds.keyForApiMap({ normalizedName: 'night-factory' }), 'factory');
  assert.strictEqual(ds.keyForApiMap({ normalizedName: 'ground-zero-21' }), 'ground-zero');
  assert.strictEqual(ds.keyForApiMap({ normalizedName: 'ground-zero-tutorial' }), 'ground-zero');
  assert.strictEqual(ds.keyForApiMap({ normalizedName: 'no-such-map' }), null);
});

process.on('beforeExit', () => console.log('\n' + n + ' checks passed'));
