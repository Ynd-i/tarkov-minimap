'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { createTracker, turnView, correctPose } = require('../src/tracking');
const { FacingModel, quatOfYaw, MouseWatch } = require('../src/facing');
const { MotionModel, KEY, SPRINT_SIDE } = require('../src/motion');
const { velocityOf } = require('../src/velocity');
const fs = require('node:fs');
const vm = require('node:vm');
const geo = require('../renderer/geo');
const window = { MMGeo: geo };
const document = { createElement: edgeElement, createElementNS: edgeElement };
vm.runInNewContext(fs.readFileSync(require.resolve('../renderer/mapview'), 'utf8'), { window, document, MMFriends: require('../renderer/friends') });

function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }
function setup(k = 0.1, toggle = false) {
  const { motion: m, facing: f } = createTracker({ facing: { k }, motion: { walk: 3, sprint: 6 } }, toggle);
  const shot = (at, yaw, x = 0, z = 0, lag = 0) =>
    correctPose(f, m, { x, z, t: at + lag, q: quatOfYaw(yaw) }, lag);
  shot(0, 0);
  return { m, f, shot };
}

test('split a partial step and rotate only the movement after capture', () => {
  const { m, shot } = setup();
  m.setKeys(KEY.forward, 0);
  m.advance(800);
  const { moved } = shot(250, 90, 0, 0.75, 550);
  near(moved.err, 0);
  near(moved.moved, 0.75);
  near(moved.parts.speed, 0.75 * 0.07);
  near(m.pos.x, 1.65);
  near(m.pos.z, 0.75);
  near(m.run.walk.t, 0.55);
  const next = shot(500, 90, 0.75, 0.75, 400);
  near(next.moved.err, 0);
  near(m.pos.x, 1.65);
});

test('a late shot preserves turns after capture and their timing', () => {
  const { m, f, shot } = setup();
  m.setKeys(KEY.forward, 0);
  turnView(f, m, 900, 600);
  m.advance(900);
  const { moved, turn } = shot(300, 90, 0, 0.9, 600);
  near(turn.off, 90);
  near(f.lastError, 90);
  near(moved.err, 0);
  near(m.pos.x, 0.9);
  near(m.pos.z, 0);
  near(f.yaw(), -180);
});

test('first fix recovers blind steps and a later unknown turn raises doubt', () => {
  const { motion: m, facing: f } = createTracker({});
  m.setKeys(KEY.forward, 0);
  m.advance(500);
  correctPose(f, m, { x: 1, z: 2, t: 500, q: quatOfYaw(90) }, 300);
  near(m.pos.x, 1.9);
  near(m.run.blind, 0);
  turnView(f, m, 500, 600);
  assert.equal(f.heading(), null);
  assert.equal(f.doubt(), 180);
});

test('log pace corrections preserve the pre-fix speed and error', () => {
  const { m } = setup(0.1, true);
  m.setKeys(KEY.forward, 0);
  m.advance(1000);
  m.sync('Sprint', 7, 400);
  const check = m.fix(0, 1.2, 400, false);
  near(check.err, 0);
  near(m.pos.z, 1.2 + 0.6 * 6);
});

test('a consistent series of full rotations refines a settled calibration', () => {
  const f = new FacingModel(0.101);
  f.shot(10, 0, 0);
  for (let i = 1; i <= 3; i++) {
    f.move(i % 2 ? 3600 : -3600, i * 1000 - 500);
    f.shot(10, i * 1000, 0);
    if (i < 3) near(f.k, 0.101);
  }
  near(f.k, 0.1);
  f.move(3600, 3500);
  near(f.shot(10, 4000, 0).off, 0);
  f.clearCalibration();
  assert.equal(f.pairs.length, 0);
  assert.equal(f.fine.length, 0);
  assert.equal(f.lastError, null);
});

test('mixed aim and sprint turns cannot fine tune normal yaw', () => {
  const f = new FacingModel(0.101);
  f.shot(0, 0, 0);
  for (let i = 1; i <= 3; i++) {
    f.move(3600, i * 1000 - 600);
    f.move(30, i * 1000 - 400, 0.5, { aimed: true });
    f.move(-30, i * 1000 - 300, 0.5);
    f.shot(0, i * 1000, 0);
  }
  near(f.k, 0.101);
  assert.equal(f.fine.length, 0);
});

test('changing sensitivity preserves the current view', () => {
  const { f } = setup();
  f.move(600, 500);
  f.rescale(0.5);
  near(f.yaw(), 60);
  f.move(600, 600);
  near(f.yaw(), 90);
  f.shot(90, 1000, 0);
  assert.equal(f.pairs.length, 0);
});

test('sprint diagonals agree with party velocity and preserve total speed', () => {
  for (const key of [KEY.left, KEY.right]) {
    const { m } = setup();
    m.setKeys(KEY.forward | KEY.sprint | key, 0);
    const initial = velocityOf(m, 0);
    near(Math.hypot(...initial), 3);
    m.advance(150);
    const [x, z] = velocityOf(m, 0);
    near(Math.hypot(x, z), 6);
    near(x / z, key === KEY.right ? SPRINT_SIDE : -SPRINT_SIDE);
    m.advance(1150);
    near(m.pos.x, x + initial[0] * 0.15);
    near(m.pos.z, z + initial[1] * 0.15);
  }
});

test('a fast turn at sprint onset, steady sprint and release have different rates', () => {
  for (const toggle of [true, false]) {
    const { m, f } = setup(0.1, toggle);
    m.setKeys(KEY.forward | KEY.sprint, 1000);
    turnView(f, m, 500, 1100);
    near(f.yaw(), 50);
    m.setKeys(KEY.forward | KEY.sprint | KEY.left, 1200);
    turnView(f, m, 500, 1220);
    near(f.yaw(), 75);
    turnView(f, m, 1500, 1500);
    near(f.yaw(), 117); // capped to 42 degrees in this batch
    m.setKeys(0, 1510);
    turnView(f, m, -500, 1520);
    near(f.yaw(), 67);
  }
});

test('varying sprint fatigue keeps one burst allowance and replays the original factors', () => {
  const { m, f } = setup();
  m.setKeys(KEY.forward | KEY.sprint, 0);
  turnView(f, m, 1000, 200, 0.8);
  turnView(f, m, 1000, 250, 0.6);
  near(f.yaw(), 42 * 0.8 + 21 * 0.6);
  f.replaySprint(150, [], false);
  near(f.yaw(), -160);
  f.replaySprint(150, [], true);
  near(f.yaw(), 42 * 0.8 + 21 * 0.6);
});

test('clear a stuck sprint only for a consistent toggle and walk-like distance', () => {
  for (const [toggle, distance, expected] of [[true, 15, false], [false, 15, true], [true, 27, true], [true, 1, true]]) {
    const { m, f, shot } = setup(0.1, toggle);
    m.setKeys(KEY.forward | KEY.sprint, 0);
    if (toggle) m.setKeys(KEY.forward, 100);
    for (let t = 500; t <= 5500; t += 500) m.advance(t);
    const { moved } = shot(5000, 0, 0, distance, 500);
    assert.equal(m.sprinting(), expected);
    near(moved.said, 0.15 * 3 + 4.85 * 6);
    // The 27 m run also teaches a new sprint speed before replay.
    near(m.pos.z, distance + 0.5 * (expected ? m.speed.sprint : m.speed.walk));
    turnView(f, m, 100, 5500);
    near(f.yaw(), expected ? 5 : 10);
  }
});

test('a sprint tap after a jump runs on and the next one stops', () => {
  const after = (...taps) => {
    const { m } = setup(0.1, { sprintToggle: true, jump: 'release' });
    let t = 0;
    m.setKeys(KEY.forward, t);
    for (const bit of taps) {
      t += 1000;
      m.setKeys(KEY.forward | bit, t);
      m.setKeys(KEY.forward, t + 100);
    }
    m.advance(t + 500);
    return m.atSprintPace();
  };
  assert.equal(after(KEY.sprint, KEY.jump), true);
  assert.equal(after(KEY.sprint, KEY.sprint), false);
  assert.equal(after(KEY.sprint, KEY.jump, KEY.sprint), true);
  assert.equal(after(KEY.sprint, KEY.jump, KEY.sprint, KEY.sprint), false);
  // Only a jump made during this sprint counts.
  assert.equal(after(KEY.jump, KEY.sprint, KEY.sprint), false);
});

test('a late sprint correction also replays a fast flick after the screenshot', () => {
  const { m, f, shot } = setup(0.1, true);
  m.setKeys(KEY.forward | KEY.sprint, 0);
  for (let t = 500; t <= 5000; t += 500) m.advance(t);
  turnView(f, m, 900, 5200);
  near(f.yaw(), 42);
  m.advance(5500);
  const { moved } = shot(5000, 0, 0, 15, 500);
  assert.equal(moved.sprintEnded, true);
  near(m.pos.z, 15.6);
  near(m.pos.x, 0.9);
  near(f.yaw(), 90);
  near(shot(6000, 90, 2.4, 15.6).turn.off, 0);
});

test('crouch-like upright speeds need confirmation', () => {
  const m = new MotionModel({ walk: 1.5 }, () => 0);
  near(m.speed.walk, 3);
  m.fix(0, 0, 0);
  m.setKeys(KEY.forward, 0);
  for (let i = 1; i <= 16; i++) {
    m.advance(1000 * i);
    if (i === 8 || i === 16) m.fix(0, 1.5 * i, 1000 * i);
    near(m.speed.walk, i === 16 ? 1.5 : 3);
  }
  near(new MotionModel({ walk: 1.5, walkConfirmed: true }).speed.walk, 1.5);
});

test('batched helper messages retain sample time and older helpers still work', () => {
  const w = new MouseWatch(null);
  const events = [];
  for (const name of ['turning', 'move', 'keys']) w.on(name, (v, t) => events.push([name, v, t]));
  for (const line of ['s 1 101', 'd -31 132', 'k 17 158', 'd 12']) w.report(line);
  assert.deepEqual(events.slice(0, 3), [['turning', true, 101], ['move', -31, 132], ['keys', 17, 158]]);
  assert.equal(events[3][1], 12);
  assert.ok(events[3][2] > 158);
});

test('main coalesces turns and the arrow follows projected movement on every bundled map', () => {
  const source = fs.readFileSync(require.resolve('../main'), 'utf8');
  const queue = [], messages = [];
  const ctx = { state: { player: {} }, quatOfYaw, setImmediate: f => queue.push(f), send: (type, msg) => messages.push(msg) };
  vm.runInNewContext(source.slice(source.indexOf('let yawTimer'), source.indexOf('let moveTimer')), ctx);
  const { m: motion, f: facing } = setup();
  facing.on('yaw', ctx.pushYaw);
  const view = Object.create(window.MMMapView.prototype);
  Object.assign(view, { player: { x: 2, z: 3 }, playerEl: { style: {}, classList: { remove() {} } },
    opts: { rotate: true }, liveFrame: 1 });
  let t = 0;
  for (const map of require('../data/maps.fallback.json').flatMap(group => group.maps)) {
    view.proj = geo.createProjection(map);
    for (const delta of [900, 899, 2, 899, 900]) {
      turnView(facing, motion, delta - 1, t += 10);
      turnView(facing, motion, 1, t += 10);
      assert.equal(queue.length, 1);
      queue.shift()();
      view.setLiveFacing(messages.pop().q);
      const yaw = facing.yaw() * Math.PI / 180;
      const [x, y] = view.proj.project(2, 3);
      const [u, v] = view.proj.project(2 + Math.sin(yaw), 3 + Math.cos(yaw));
      const direction = Math.atan2(v - y, u - x);
      near(Math.cos(view.heading - direction), 1);
      near(view.theta + view.heading, -Math.PI / 2);
    }
    view.player.q = null;
    view.applyFollow(false);
    assert.equal(view.heading, null);
  }
});

test('a live trail projects each saved point once and resets on the next fix', () => {
  const view = Object.create(window.MMMapView.prototype);
  const list = [];
  let calls = 0;
  Object.assign(view, {
    vec: { createSVGPoint: () => ({}) },
    estLine: { points: {
      get numberOfItems() { return list.length; },
      getItem: i => list[i], appendItem: p => list.push(p),
      clear: () => { list.length = 0; }, removeItem: i => list.splice(i, 1),
    } },
    proj: { project(x, z) { calls++; return [2 * x, -z]; } },
    live: [],
  });
  for (let i = 1; i <= 500; i++) {
    view.live.push([i, i]);
    view.updateLiveLine([0, 0], [2 * i, -i]);
  }
  view.updateLiveLine([0, 0], [1001, -501]);
  assert.equal(calls, 501);
  assert.equal(list.length, 502);
  assert.deepEqual(list.at(-1), { x: 1001, y: -501 });
  view.live = [];
  view.liveCount = null;
  view.updateLiveLine([100, 0], [201, -2]);
  assert.deepEqual(list, [{ x: 200, y: -0 }, { x: 201, y: -2 }]);
});

test('compact raids show the age of an old fix or a wide ring until a fresh fix arrives', () => {
  const source = fs.readFileSync(require.resolve('../renderer/app'), 'utf8');
  const now = 1000000, fix = { hidden: true };
  const S = { player: { t: now - 44999, r: 9.9 }, settings: { locked: true, compact: true, show: { clock: false } },
    map: { key: 'factory', detectedKey: 'factory' }, raid: { key: 'factory', startT: now - 300000 } };
  const ctx = { S, Date: { now: () => now }, $: id => id === 'raid-fix' ? fix : {} };
  vm.runInNewContext(source.slice(source.indexOf('function raidHere('), source.indexOf('function fmtDist(')) +
    source.slice(source.indexOf('function updateAge('), source.indexOf('function updateHint(')), ctx);
  const read = () => { ctx.updateAge(); return fix.hidden ? '' : fix.textContent; };
  assert.equal(read(), '');
  S.player = { t: now - 45000 };
  assert.equal(read(), 'Fix 45s ago');
  S.player = { t: now - 5000, r: 10 };
  assert.equal(read(), 'Fix 5s ago · ring 10 m');
  S.player = { t: now };
  assert.equal(read(), '');
  S.player = { t: now - 77000, r: 13.6 };
  assert.equal(read(), 'Fix 1m 17s ago · ring 14 m');
  for (const [obj, key, value] of [[S.settings, 'locked', false], [S.settings, 'compact', false],
    [S.map, 'key', 'customs'], [S.raid, 'endT', now], [S.raid, 'startT', null],
    [S, 'player', null], [S, 'player', { t: NaN, r: 20 }], [S, 'player', { t: now + 1000, r: 20 }]]) {
    const saved = obj[key];
    obj[key] = value;
    assert.equal(read(), '', key);
    obj[key] = saved;
  }
});

test('map labels avoid the clock, the exit strip and clipped names beyond the view', () => {
  const view = Object.create(window.MMMapView.prototype);
  const exit = (u, v, lblW) => {
    const lbl = { style: {}, classList: { toggle(cls, on) { lbl[cls] = on; } } };
    return { kind: 'extract', u, v, lbl, lblW, prio: 1 };
  };
  const gate = exit(234, 24, 40), outside = exit(254, 156, 80), low = exit(95, 207, 48);
  Object.assign(view, { root: { clientWidth: 240, clientHeight: 240 }, opts: {}, def: {}, friends: [],
    items: [exit(173, 16, 104), gate, outside, low], proj: {}, edgesEl: {}, toScreen: (x, y) => ({ x, y }) });
  view.placeLabels();
  assert.equal(gate.lbl['mm-up'], true);
  view.setOverlays({ width: 40, height: 16 }, 0);
  assert.equal(gate.lbl['mm-hide'], false);
  assert.equal(gate.lbl['mm-up'], false);
  assert.equal(outside.lbl['mm-hide'], true);
  view.setOverlays({ width: 40, height: 16 }, 16);
  assert.equal(low.lbl['mm-up'], true);
  view.setOverlays({ width: 0, height: 0 }, 0, { x0: 50, x1: 140, y0: 211, y1: 238 });
  assert.equal(low.lbl['mm-up'], true);
  assert.equal(gate.lbl['mm-up'], true);
  const ex = exit(90, 14, 28);
  ex.ex = 2;
  view.items = [ex];
  view.setOverlays({ width: 40, height: 16 }, 0, { x0: 104, x1: 183, y0: 9, y1: 21 });
  assert.equal(ex.lbl['mm-hide'], false);
  assert.match(ex.lbl.style.transform, /\+ -\d+px/, 'move left when the right side is occupied');
});

test('a crowded corner keeps the short squad tag and its age in the nearest free space', () => {
  const view = Object.create(window.MMMapView.prototype);
  const name = { style: {} };
  Object.assign(view, { root: { clientWidth: 240, clientHeight: 240 }, opts: {}, items: [], edgesEl: {} });
  view.toScreen = (x, y) => ({ x, y });
  view.friends = [{ u: 0, v: 0, label: 'A1 Alexandra 15s ago', labelWidth: 102, edge: 'A1 15s ago', shortWidth: 41, name }];
  const placed = [{ x0: 41, x1: 240, y0: 0, y1: 17 }, { x0: 15, x1: 52, y0: 23, y1: 53 },
    { x0: 6, x1: 56, y0: 60, y1: 78 }];
  view.placeLabels(placed);
  assert.equal(name.hidden, false);
  assert.equal(name.textContent, 'A1 15s ago');
  assert.deepEqual(placed.at(-1), { x0: 53, x1: 94, y0: 18, y1: 30 });
  view.placeLabels([{ x0: 0, x1: 240, y0: 0, y1: 240 }]);
  assert.equal(name.hidden, true);
});

test('a numbered exit clears a crowded edge instead of covering an arrow', () => {
  const view = Object.create(window.MMMapView.prototype);
  const lbl = { style: {}, classList: { toggle(cls, on) { lbl[cls] = on; } } };
  Object.assign(view, { root: { clientWidth: 240, clientHeight: 240 }, opts: {}, def: {}, friends: [],
    items: [{ kind: 'extract', u: 235, v: 24, lbl, lblW: 28, ex: 2 }], toScreen: (x, y) => ({ x, y }),
    infoWidth: 199, infoHeight: 17, edgesEl: {} });
  view.placeLabels([{ x0: 186, x1: 223, y0: 23, y1: 53 },
    { x0: 180, x1: 234, y0: 59, y1: 77 }, { x0: 180, x1: 234, y0: 84, y1: 102 }]);
  assert.equal(lbl['mm-hide'], false);
  assert.equal(lbl.style.transform, 'translateX(calc(-50% + -66px))');
  assert.equal(lbl.style.top, '-6px');
});

function edgeElement() {
  return {
    children: [], style: { setProperty() {} }, classList: { add() {}, toggle() {} }, setAttribute() {},
    get textContent() { return this.children.map(child => child.textContent ?? child).join(''); },
    set textContent(text) { this.children = text ? [text] : []; },
    appendChild(child) { this.children.push(child); },
    append(...parts) { this.children.push(...parts); },
  };
}

function edgeView() {
  const view = Object.create(window.MMMapView.prototype);
  const lbl = { style: {}, classList: { toggle(cls, on) { lbl[cls] = on; } } };
  const gate = { kind: 'extract', ex: 2, lbl, lblW: 28 };
  const friend = { name: { style: {} }, label: 'K4 Kai 56s ago', labelWidth: 75, edge: 'K4 56s ago', shortWidth: 45 };
  Object.assign(view, { root: { clientWidth: 240, clientHeight: 240 }, opts: { follow: true, show: {} }, def: {},
    player: { x: 120, z: 120 }, friends: [friend], items: [gate], proj: { project: (x, z) => [x, z] },
    toScreen: (x, y) => ({ x, y }), edgesEl: edgeElement(), edgeCtx: { measureText: () => ({ width: 45 }) } });
  view.infoHeight = 17; view.infoWidth = 199; view.insetBottom = 16;
  function check(x, y, gx, gy, arrows) {
    friend.u = friend.x = x; friend.v = friend.z = y;
    gate.u = gate.x = gx; gate.v = gate.z = gy;
    view.placeLabels();
    assert.deepEqual([friend.name.hidden, lbl['mm-hide']], [arrows, arrows]);
    if (arrows) assert.match(view.edgesEl.textContent, /^K4 56s agoEX2 \d+$/);
    else assert.equal(view.edgesEl.textContent, '');
  }
  return { view, gate, lbl, check };
}

test('squad tags and numbered exits switch to arrows outside the inset frame', () => {
  const { view, gate, lbl, check } = edgeView();
  check(4.9, 3.3, 235, 24, true);
  check(15, 32, 225, 209, false);
  check(14, 120, 226, 120, true);
  check(120, 31, 120, 210, true);
  view.opts.show.edges = false;
  check(4.9, 3.3, 235, 24, false);
  view.opts.show.edges = true;
  view.player = null;
  check(4.9, 3.3, 235, 24, false);

  view.player = { x: 120, z: 120 };
  view.friends = [];
  gate.ex = 0;
  for (const kind of ['extract', 'quest', 'pack']) {
    gate.kind = kind;
    view.placeLabels();
    assert.equal(view.edgesEl.textContent, '', kind);
    assert.equal(lbl['mm-hide'], false, kind);
  }
});

test('floor and lock controls move covered tags to clear arrows until the controls disappear', () => {
  const { view, check } = edgeView();
  view.insetBottom = 0;
  check(40, 220, 200, 220, false);
  const floor = { x0: 6, x1: 95, y0: 212, y1: 234 };
  const lock = { x0: 130, x1: 235, y0: 212, y1: 235 };
  view.setOverlays({}, 0, floor, lock);
  assert.equal(view.edgesEl.textContent, 'K4 56s agoEX2 128');
  for (const arrow of view.edgesEl.children) {
    assert.ok(parseFloat(arrow.style.top) + 9 <= floor.y0 - 4, arrow.textContent);
  }
  view.setOverlays({}, 0);
  check(40, 220, 200, 220, false);
});

test('a numbered exit fits a narrow gap beside the floor control on a full map', () => {
  const { view, gate } = edgeView();
  view.friends = [];
  Object.assign(gate, { x: 120, u: 120, z: 420, v: 420 });
  view.setOverlays({}, 0, { x0: 6, x1: 87, y0: 212, y1: 234 });
  view.placeLabels([{ x0: 0, x1: 240, y0: 0, y1: 200 }, { x0: 145, x1: 240, y0: 200, y1: 240 }]);
  assert.equal(view.edgesEl.textContent, 'EX2 300');
});

test('four squad dots at the edges of a short map leave all eight exit arrows readable', () => {
  const { view } = edgeView();
  view.root.clientHeight = 190;
  view.insetBottom = 0;
  view.player.z = 95;
  view.friends = [[5, 115.9], [235, 115.9], [5, 74.1], [235, 74.1]].map(([x, z], i) =>
    ({ x, z, u: x, v: z, edge: 'F' + (i + 1) + ' 117', name: {} }));
  view.items = Array.from({ length: 8 }, (_, i) =>
    ({ kind: 'extract', ex: i + 1, x: 420 + i, u: 420 + i, z: 95, v: 95 }));
  view.placeLabels();
  assert.deepEqual(view.edgesEl.children.map(e => e.textContent), [
    'F1 117', 'F2 117', 'F3 117', 'F4 117',
    'EX1 300', 'EX2 301', 'EX3 302', 'EX4 303', 'EX5 304', 'EX6 305', 'EX7 306', 'EX8 307',
  ]);
  assert.equal(view.edgesEl.children.at(-1).children[0].style.transform, 'rotate(0deg)');
});

test('only a numbered exit can move off a full frame, clear of the clock and bottom strip', () => {
  const { view, gate } = edgeView();
  view.friends = [];
  Object.assign(gate, { x: 420, u: 420, z: 120, v: 120 });
  view.items.push({ kind: 'quest', x: 500, u: 500, z: 120, v: 120 });
  view.placeLabels();
  const [exit] = view.edgesEl.children;
  assert.deepEqual([exit.style.left, exit.style.top], ['225px', '120px']);
  const occupied = { x0: 0, x1: 240, y0: 22, y1: 210 };
  view.placeLabels([occupied]);
  assert.equal(view.edgesEl.textContent, '');
  view.infoWidth = 70;
  view.placeLabels([occupied]);
  assert.equal(view.edgesEl.textContent, 'EX2 300');
  const { left, top } = view.edgesEl.children[0].style;
  assert.ok(parseFloat(left) + 9 <= 170 && parseFloat(top) - 9 >= 0 && parseFloat(top) + 9 <= 22);
  const upper = { x0: 0, x1: 240, y0: 0, y1: 182 }, lower = { x0: 0, x1: 240, y0: 200, y1: 224 };
  view.placeLabels([upper, lower]);
  assert.equal(view.edgesEl.textContent, '', 'the arrow would touch a reserved box');
  view.placeLabels([upper, { ...lower, x0: 143 }, { ...lower, x1: 143, y0: 203 }]);
  assert.equal(view.edgesEl.textContent, 'EX2 300');
  assert.ok(parseFloat(view.edgesEl.children[0].style.left) < 143, 'the arrow fits left of the lower box');
});

test('panning the player to the edge keeps visible squad tags and exit numbers on the map', () => {
  const { view, check } = edgeView();
  view.opts.follow = false;
  view.player = { x: 7, z: 198 };
  check(11, 45, 9, 135, false);
  view.player = { x: 15, z: 120 };
  check(13, 120, 9, 135, false);
  view.opts.follow = true;
  view.player = { x: 120, z: 120 };
  check(13, 120, 9, 135, true);
});

test('panning one pixel inside the frame keeps the visible name and exit number beside their dots', () => {
  const { view, check } = edgeView();
  view.opts.follow = false;
  view.player = { x: 16, z: 190 };
  check(2, 133, 1, 45, false);
  assert.equal(view.friends[0].name.textContent, 'K4 Kai 56s ago');
});

test('a stale arrow and its age clear a live teammate at the edge', () => {
  const { view } = edgeView();
  view.items = [];
  const [old] = view.friends;
  const live = { ...old, name: { style: {} }, label: 'B2 Bert ▼ 42 m', edge: 'B2▼ 42', v: 120, z: 120 };
  view.friends.push(live);
  Object.assign(old, { stale: true, v: 120, z: 120 });
  for (const [x, other, clearance] of [[5, 19, 15], [-22, 43, 12]]) {
    old.u = old.x = x;
    live.u = live.x = other;
    view.placeLabels();
    assert.equal(view.edgesEl.textContent, 'K4 56s ago');
    assert.equal(live.name.hidden, false);
    const y = parseFloat(view.edgesEl.children[0].style.top);
    assert.ok(Math.abs(y - 120) >= clearance, `arrow at y=${y} covers B2 at x=${other}`);
  }
});

test('a panned squad arrow keeps its age clear of a numbered exit dot', () => {
  const { view, gate, lbl } = edgeView();
  view.opts.follow = false;
  Object.assign(view.friends[0], { u: -22, x: -22, v: 120.5, z: 120.5 });
  Object.assign(gate, { u: 43, x: 43, v: 120.5, z: 120.5 });
  view.placeLabels();
  assert.equal(view.edgesEl.textContent, 'K4 56s ago');
  assert.equal(lbl['mm-hide'], false);
  const y = parseFloat(view.edgesEl.children[0].style.top);
  assert.ok(Math.abs(y - 120.5) >= 12, `age at y=${y} covers EX2`);
  gate.v = gate.z = 160;
  view.placeLabels();
  assert.equal(view.edgesEl.children[0].style.top, '120.5px');
});

test('panned offscreen arrows clear the player and stay near their markers', () => {
  const { view, check } = edgeView();
  view.opts.follow = false;
  view.player = { x: 16, z: 120.5 };
  check(-22, 120.5, -22, 35, true);
  const [friend, exit] = view.edgesEl.children;
  assert.equal(friend.children[0].style.transform, 'rotate(180deg)');
  assert.equal(friend.style.left, '15px');
  assert.ok(Math.abs(parseFloat(friend.style.top) - 120.5) >= 18, 'the arrow overlaps the player');
  const y = parseFloat(exit.style.top);
  assert.ok(Math.abs(y - 35) < Math.abs(y - 120.5), 'the exit arrow belongs closer to the exit than the player');
  view.player = { x: 120, z: 120.5 };
  check(-22, 120.5, -22, 35, true);
  assert.equal(view.edgesEl.children[0].style.top, '120.5px');
});

test('panned arrows point from the player to an offscreen friend and an exit under the clock', () => {
  const { view, check } = edgeView();
  view.opts.follow = false;
  view.player = { x: -34, z: 10 };
  check(-14, 10, 90, 10, true);
  const [friend, exit] = view.edgesEl.children;
  assert.equal(friend.children[0].style.transform, 'rotate(0deg)');
  assert.equal(exit.children[0].style.transform, 'rotate(0deg)');
  assert.equal(friend.style.left, '15px');
  assert.ok(parseFloat(friend.style.top) > 32, 'the arrow clears the corner where the player would be clamped');

  view.setOverlays({ width: 195, height: 16 }, 16, { x0: 5, x1: 142, y0: 103, y1: 210 });
  view.player = { x: -34, z: 120.5 };
  check(120, 120.5, 90, 10, true); // the exit panel covers a friend at the centre of the frame
  assert.equal(view.edgesEl.children[0].children[0].style.transform, 'rotate(0deg)');
});

test('a solo pan reveals an exit and moves an obscured number to the edge only once', () => {
  const view = Object.create(window.MMMapView.prototype);
  const lbl = { style: {}, classList: { toggle(cls, on) { lbl[cls] = on; } } };
  const gate = { kind: 'extract', u: 200, v: 0, lbl, lblW: 26, ex: 2 };
  const tiles = { update() {} };
  Object.assign(view, { root: { clientWidth: 240, clientHeight: 240 }, opts: { show: {} }, def: {}, friends: [],
    items: [gate], proj: geo.createProjection({}), edgesEl: edgeElement(), world: { style: { setProperty() {} } },
    edgeCtx: { measureText: () => ({ width: 45 }) }, baseTiles: tiles, floorTiles: tiles, theta: 0, s: 1, cu: 0, cv: 0 });
  view.placeLabels();
  assert.equal(lbl['mm-hide'], true);
  view.centerOnGame(200, 0);
  assert.equal(lbl['mm-hide'], false);

  view.setOverlays({ width: 180, height: 16 }, 0);
  view.player = { x: 200, z: 0 };
  gate.u = gate.x = 310; gate.v = -115; gate.z = 115;
  assert.equal(view.markerInView({ x: 230, y: 5 }, 240, 240), false);
  view.placeLabels();
  assert.equal(lbl['mm-hide'], true, 'the edge arrow already carries this exit number');
  assert.match(view.edgesEl.textContent, /^EX2 \d+$/);
  view.opts.show.edges = false;
  view.placeLabels();
  assert.equal(lbl['mm-hide'], false);
});

test('local walls use the map projection once and disappear across floors or outside the last fix', () => {
  const view = Object.create(window.MMMapView.prototype);
  let d, calls = 0;
  Object.assign(view, {
    wallPath: { style: {}, setAttribute(k, v) { d = v; }, removeAttribute() { d = null; } },
    opts: { show: { walls: true } }, proj: { project(x, z) { calls++; return [2 * z, 3 * x]; } },
    def: { layers: [] }, player: { x: 1, z: 2 }, floor: -1,
  });
  view.setWalls({ x: 0, y: 1.5, z: 0, radius: 16, lines: [1, 2, 3, 4, -1, 5, 1, 5] });
  assert.equal(d, 'M 4 3 L 8 9 M 10 -3 L 10 3');
  assert.equal(view.wallPath.style.display, '');
  view.floor = 2;
  view.placeWalls();
  assert.equal(view.wallPath.style.display, 'none');
  view.floor = -1;
  view.player.z = 17;
  view.placeWalls();
  assert.equal(view.wallPath.style.display, 'none');
  view.player.z = 1;
  view.placeWalls();
  assert.equal(view.wallPath.style.display, '');
  view.opts.show.walls = false;
  view.placeWalls();
  assert.equal(view.wallPath.style.display, 'none');
  view.setWalls(null);
  assert.equal(d, null);
  assert.equal(calls, 4);
});

test('markers fit the shorter side of each map view and recover at close zoom', () => {
  const view = Object.create(window.MMMapView.prototype);
  const style = { '--marker-scale': 1, '--glyph-scale': 1, '--label-scale': 1, setProperty(key, value) { this[key] = value; } };
  view.root = { style, classList: { toggle() {} } };
  view.proj = geo.createProjection({ transform: [0.25, 0, 0.25, 0] });
  function resize(w, h, ppm) {
    view.root.clientWidth = w;
    view.root.clientHeight = h;
    view.s = ppm / view.proj.unitsPerMeter;
    view.sizeMarkers();
    assert.equal(view.ppm, ppm);
    assert.ok(style['--glyph-scale'] >= 0.75 && style['--glyph-scale'] <= 1);
    assert.ok(style['--label-scale'] >= 0.9 && style['--label-scale'] <= 1);
    return style['--marker-scale'];
  }
  assert.equal(resize(340, 322, 1), 1); // default window, toolbar and status visible
  const locked = resize(240, 240, 1);
  assert.ok(locked < 0.75 && locked > 0.6);
  assert.equal(resize(500, 240, 1), locked);
  assert.equal(resize(240, 500, 1), locked);
  assert.equal(resize(240, 190, 1), 0.6); // minimum window, unlocked
  assert.equal(resize(240, 110, 0.25), 0.6); // route preview
  const closer = resize(240, 240, 3);
  assert.ok(closer > locked && closer < 1);
  assert.equal(resize(240, 240, 4), 1);
  assert.equal(resize(240, 240, 1), locked);
  assert.equal(resize(800, 600, 0.25), 1);
});

function smallView(items, height = 240) {
  const view = Object.create(window.MMMapView.prototype);
  for (const it of items) {
    if (it.lblW) it.lbl = { style: {}, classList: { toggle(cls, on) { it.lbl[cls] = on; } } };
  }
  return Object.assign(view, { root: { clientWidth: 240, clientHeight: height }, opts: { show: {} }, def: {}, friends: [],
    proj: {}, edgesEl: {}, items, toScreen: (x, y) => ({ x, y }), iconScale: 0.6, glyphScale: 0.75, labelScale: 0.9 });
}

test('small map labels slide clear of spawns and edge arrows without losing the destination', () => {
  const quest = { kind: 'quest', u: 120, v: 120, lblW: 60 };
  const view = smallView([quest]);
  const at = () => [quest.lbl['mm-hide'], quest.lbl['mm-up'], quest.lbl.style.transform];
  view.placeLabels();
  assert.deepEqual(at(), [false, false, '']);
  const spawn = { kind: 'spawn', u: 145, v: 130 };
  view.items.push(spawn);
  view.placeLabels();
  assert.deepEqual(at(), [false, false, 'translateX(calc(-50% + -12px))']);
  spawn.u = 120;
  view.placeLabels();
  assert.deepEqual(at(), [false, true, '']);
  const arrow = { x0: 90, x1: 150, y0: 100, y1: 114 };
  view.placeLabels([arrow]);
  assert.deepEqual(at(), [false, false, ''], 'a name over a spawn beats no name');
  arrow.y1 = 150;
  view.placeLabels([arrow]);
  assert.equal(quest.lbl['mm-hide'], true);
  view.target = quest;
  view.placeLabels([arrow]);
  assert.equal(quest.lbl['mm-hide'], false);
  quest.u = -5;
  view.placeLabels();
  assert.equal(quest.lbl['mm-hide'], true);
});

test('small markers leave names closer to their dots and the space around them', () => {
  const boxes = scale => {
    const view = smallView([{ kind: 'extract', u: 120, v: 120, lblW: 40 }]);
    Object.assign(view, { iconScale: scale, labelScale: Math.max(0.9, scale) });
    const placed = [];
    view.placeLabels(placed);
    return placed;
  };
  const [[dot, name], [smallDot, smallName]] = [boxes(1), boxes(0.6)];
  assert.deepEqual({ ...dot }, { x0: 114, x1: 126, y0: 114, y1: 126 });
  assert.deepEqual({ ...name }, { x0: 98, x1: 142, y0: 125, y1: 139 });
  assert.ok(smallDot.x1 - smallDot.x0 < 8);
  assert.ok(smallName.y0 < name.y0 && smallName.y0 > 120);
  assert.ok(smallName.x1 - smallName.x0 < name.x1 - name.x0);
});

test('a crowded exit at the right edge of a short map keeps its number inside', () => {
  const exit = { kind: 'extract', u: 235, v: 90, ex: 1, lblW: 26 };
  const view = smallView([exit], 190);
  const placed = [{ x0: 210, x1: 240, y0: 68, y1: 85 }, { x0: 210, x1: 240, y0: 95, y1: 112 }];
  view.placeLabels(placed);
  assert.equal(exit.lbl['mm-hide'], false);
  const name = placed.at(-1);
  assert.ok(name.x0 >= 0 && name.x1 <= 240 && name.y0 >= 0 && name.y1 <= 190);
  for (const b of placed.slice(0, 2)) assert.ok(name.x1 <= b.x0 || name.x0 >= b.x1 || name.y1 <= b.y0 || name.y0 >= b.y1);
});

test('edge arrows on a small map shrink with the markers and stay inside it', () => {
  const { view, gate } = edgeView();
  view.friends = [];
  Object.assign(gate, { x: 420, u: 420, z: 120, v: 120 });
  view.placeLabels();
  assert.equal(view.edgesEl.children[0].style.left, '225px');
  Object.assign(view, { iconScale: 0.6, labelScale: 0.9 });
  view.placeLabels();
  assert.equal(view.edgesEl.children[0].style.left, '228px');
  assert.match(view.edgesEl.children[0].children[1].style.transform, /-100% - 9px/);
});
