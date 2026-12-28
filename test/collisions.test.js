'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { KEY } = require('../src/motion');
const { createTracker, turnView, correctPose } = require('../src/tracking');
const { quatOfYaw } = require('../src/facing');
const { velocityOf } = require('../src/velocity');
const { constrain, wallsAt } = require('../src/collisions');

const wall = { x1: -2, x2: 2, z1: 1, z2: 1.01, y1: 0, y2: 2 };
const running = KEY.forward | KEY.sprint;
function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }
function setup(walls, toggle = false) {
  const { motion: m, facing: f } = createTracker({ facing: { k: 0.1 } }, toggle);
  const shot = (at, x, z, lag = 0, obstacles = walls) =>
    correctPose(f, m, { x, z, t: at + lag, q: quatOfYaw(0) }, lag, obstacles).moved;
  shot(0, 0, 0);
  return { m, f, shot };
}

test('filter obstacles by detected map and last observed floor', () => {
  const config = { maps: { test: [wall] } };
  assert.deepEqual(wallsAt(config, 'test', 0), [wall]);
  assert.deepEqual(wallsAt(config, 'test', 2), []);
  assert.deepEqual(wallsAt(config, 'test', undefined), []);
  assert.deepEqual(wallsAt(config, 'elsewhere', 1), []);
});

test('sweep to the closest wall, slide, and stop at a corner in either order', () => {
  const right = { x1: 1.8, x2: 2.2, z1: 0.2, z2: 1.5 };
  for (const walls of [[wall, right], [right, wall]]) {
    const p = constrain({ x: 0, z: 0 }, 3, 3, walls);
    near(p.x, 1.5);
    near(p.z, 0.7);
    assert.equal(constrain(p, -1, -2, walls), null);
  }
  const back = constrain({ x: -1, z: 4 }, 0, -6, [wall]);
  near(back.z, 1.31);
  assert.equal(constrain({ x: 0, z: 1 }, 0, 1, [wall]), null);
  assert.equal(constrain({ x: 2.4, z: 0 }, 0, 6, [wall]), null);
});

test('a rounded fix on the contact face still blocks forward motion', () => {
  const { m, shot } = setup([{ ...wall, z1: 1.2, z2: 1.3 }]);
  shot(100, 0, 0.9);
  m.setKeys(KEY.forward, 100);
  m.advance(600);
  near(m.pos.z, 0.9);
  near(velocityOf(m, 0)[1], 0);
  assert.ok(m.estimate().r > 0);
});

test('a sprint confirmed by the game log can end on contact', () => {
  const { m, f } = setup([wall], true);
  m.setKeys(KEY.forward, 0);
  m.advance(100);
  m.sync('Sprint', 7, 100);
  m.fix(0, 0.3, 100, true, false, [wall]);
  assert.equal(m.atSprintPace(), true);
  turnView(f, m, 100, 200);
  near(m.pos.z, 0.7);
  near(f.yaw(), 10);
  assert.equal(m.sprinting(), false);
});

test('contact affects party velocity and a new sprint tap rearms after turning away', () => {
  const { m, f } = setup([wall], true);
  m.setKeys(running, 0);
  m.setKeys(KEY.forward, 100);
  m.advance(300);
  near(m.pos.z, 0.7);
  assert.deepEqual(velocityOf(m, f.yaw()), [0, 0]);
  assert.equal(m.sprinting(), false);
  m.setKeys(KEY.forward | KEY.right, 300);
  const [vx, vz] = velocityOf(m, f.yaw());
  near(vx, 3 / Math.SQRT2);
  near(vz, 0);
  turnView(f, m, 1800, 400);
  near(f.yaw(), -180);
  m.setKeys(running, 400);
  m.advance(800);
  near(m.pos.z, 0.7 - 0.45 - 0.25 * 6.5);
  assert.equal(m.atSprintPace(), true);
  m.reset();
  f.reset();
  correctPose(f, m, { x: 0, z: 0, t: 800, q: quatOfYaw(0) }, 0);
  m.setKeys(KEY.forward, 800);
  m.advance(1800);
  near(m.pos.z, 3);
});

test('split a clipped interval around capture, preserving the old error and applying the new floor', () => {
  const { m, shot } = setup([wall]);
  m.setKeys(KEY.forward, 0);
  m.advance(1000);
  const before = shot(100, 0, 0.3, 900);
  near(before.err, 0);
  near(before.moved, 0.3);
  assert.equal(before.collided, false);
  near(m.pos.z, 0.7);
  const after = shot(600, 0, 0.8, 400, []);
  near(after.err, 0.1);
  near(after.moved, 0.4);
  assert.equal(after.collided, true);
  near(m.pos.z, 2);
  assert.equal(shot(500, 0, 0), null);
  m.advance(1500);
  near(m.pos.z, 3.5);
});

test('time spent pressing into a wall cannot train walking speed', () => {
  const { m, shot } = setup([{ ...wall, z1: 12.3, z2: 13 }]);
  m.setKeys(KEY.forward, 0);
  for (let t = 500; t <= 6000; t += 500) m.advance(t);
  const check = shot(6000, 0, 12);
  near(check.err, 0);
  near(check.moved, 12);
  near(m.speed.walk, 3);
  assert.equal(m.measured().walk, null);
});

test('a late fix can remove a predicted collision before the next sprint turn', () => {
  const { m, f, shot } = setup([wall]);
  m.setKeys(running, 0);
  for (let t = 50; t <= 500; t += 50) m.advance(t);
  assert.equal(m.sprinting(), false);
  shot(100, 0, 0.3, 400, []);
  near(m.pos.z, 0.45 + 0.35 * 6.5);
  turnView(f, m, 100, 500);
  near(f.yaw(), 5);
});

test('delayed contact corrections respect the sprint release and later turns', () => {
  function route(initial, corrected, delay) {
    const { m, f, shot } = setup(initial);
    m.setKeys(running, 0);
    for (let t = 50; t <= 500; t += 50) {
      if (t === 300 || t === 450) turnView(f, m, 100, t);
      else m.advance(t);
      if (t === 400) m.setKeys(KEY.forward, t);
      if (t === 100 + delay) shot(100, 0, 0.3, delay, corrected);
    }
    assert.equal(m.sprinting(), false);
    return [m.pos.x, m.pos.z, f.yaw()];
  }
  for (const [from, to] of [[[wall], []], [[], [wall]]]) {
    const now = route(from, to, 0), late = route(from, to, 400);
    late.forEach((v, i) => near(v, now[i]));
  }
});
