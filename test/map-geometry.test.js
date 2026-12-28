'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { createGeometry } = require('../src/map-geometry');
const { createTracker, correctPose } = require('../src/tracking');
const { quatOfYaw } = require('../src/facing');
const { KEY, MotionModel } = require('../src/motion');
const { velocityOf } = require('../src/velocity');
const { startAssist, wallAssist } = require('../src/wall-assist');

function wall(x, z, u, v, lo = 0, hi = 2) {
  return [[x,lo,z, u,lo,v, u,hi,v], [x,lo,z, u,hi,v, x,hi,z]];
}

function fixture(triangles, y = 0) {
  return createGeometry({ query(x, z, r, callback) {
    for (const t of triangles) callback(...t);
  } }, y);
}

const origin = { x: 0, z: 0 };
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-6, a + ' expected ' + b);

function floor(lo = -5, hi = 5, y = 0) {
  return [[-5,y,lo, -5,y,hi, 5,y,lo], [5,y,hi, 5,y,lo, -5,y,hi]];
}

function runState() {
  return { len: 0, blind: 0, parts: { speed: 0, turn: 0 } };
}

test('ordinary starts retain normal wall guidance, unsupported and embedded starts have none', () => {
  const normal = fixture([...floor(), ...wall(-5, 0.5, 5, 0.5)]);
  const assist = startAssist(normal, 0, 0);
  assert.equal(assist.pending, undefined);
  assert.deepEqual(assist.guide(origin, 0, 0.3, runState()), wallAssist(normal).guide(origin, 0, 0.3, runState()));
  const rear = wall(-5, -0.1, 5, -0.1);
  assert.equal(startAssist(null, 0, 0), null);
  assert.equal(startAssist(fixture(rear), 0, 0), null);
  assert.equal(startAssist(fixture([...floor(), ...wall(-5, 0, 5, 0)]), 0, 0), null);
  const rounded = Math.fround(3.3);
  const onWall = fixture([...floor(), ...wall(-5, rounded, 5, rounded)]);
  assert.equal(startAssist(onWall, 0, 3.3), null);
  assert.equal(startAssist(onWall, 0, rounded - 0.0009), null);
  assert.equal(startAssist(onWall, 0, rounded + 0.0011).pending, true);
  // A low box passes through the center. A tall box has its first upward
  // facing surface above the body. Neither is merely a radius overlap.
  for (const height of [0.8, 2]) {
    const box = fixture([...floor(), ...rear, ...floor(-1, 1, height)]);
    assert.equal(startAssist(box, 0, 0), null);
  }
});

test('an outward departure leaves the fix and the clearing step untouched, then permits wall contacts', () => {
  const g = fixture([...floor(), ...wall(-5, -0.1, 5, -0.1)]);
  const assist = startAssist(g, 0, 0), run = runState();
  assert.equal(g.startable(0, 0), false);
  assert.equal(assist.pending, true);
  run.assist = assist.guide(origin, 0, 0.15, run);
  assert.deepEqual(run.assist, { x: 0, z: 0, pending: true });
  run.len += 0.15;
  run.assist = assist.guide({ x: 0, z: 0.15 }, 0, 0.15, run);
  assert.deepEqual(run.assist, { x: 0, z: 0, pending: false });
  assert.equal(g.startable(0, 0.3), true);
  const back = assist.guide({ x: 0, z: 0.3 }, 0, -0.25, run);
  assert.equal(back.contact, true);
  near(back.z, 0.15);
});

test('inward motion, a reversal before clearance or a second obstruction ends the attempt', () => {
  const rear = wall(-5, -0.1, 5, -0.1);
  const assist = startAssist(fixture([...floor(), ...rear]), 0, 0);
  const done = { x: 0, z: 0, done: true };
  // This long step would finish clear on the far side of the wall.
  assert.deepEqual(assist.guide(origin, 0, -0.5, runState()), done);
  const run = runState();
  run.assist = assist.guide(origin, 0, 0.1, run);
  run.assist = assist.guide({ x: 0, z: 0.1 }, 0, -0.05, run);
  assert.deepEqual(run.assist, done);
  assert.deepEqual(assist.guide({ x: 0, z: 0.05 }, 0, 0.3, run), done);
  // Moving away from one corner face while approaching the other is unsafe.
  const corner = fixture([...floor(), ...rear, ...wall(0.1, -5, 0.1, 5)]);
  assert.deepEqual(startAssist(corner, 0, 0).guide(origin, 0.05, 0.15, runState()), done);
  const spare = fixture([...floor(), ...rear, ...wall(-5, 0.45, 5, 0.45)]);
  assert.deepEqual(startAssist(spare, 0, 0).guide(origin, 0, 0.3, runState()), done);
});

test('a departure requires continuous support and center clearance across triangle seams', () => {
  const rear = wall(-5, -0.1, 5, -0.1);
  const tryStep = triangles => startAssist(fixture([...triangles, ...rear]), 0, 0).guide(origin, 0, 0.25, runState());
  assert.equal(tryStep([...floor(-5, 0.04), ...floor(0.04, 5)]).pending, false);
  assert.equal(tryStep([...floor(-5, 0.04), ...floor(0.05, 5)]).done, true);
  assert.equal(tryStep([...floor(), ...floor(0.04, 0.05, 0.9)]).done, true);
});

test('a pending guide caches the local geometry and expires after one body diameter of motion', () => {
  let queries = 0;
  const g = createGeometry({ query(x, z, r, add) {
    queries++;
    for (const t of [...floor(), ...wall(-5, -0.1, 5, -0.1)]) add(...t);
  } }, 0);
  const assist = startAssist(g, 0, 0), before = queries, run = runState();
  for (let i = 0; i < 59; i++) {
    run.assist = assist.guide({ x: run.len, z: 0 }, 0.01, 0, run);
    run.len += 0.01;
    assert.equal(run.assist.pending, true);
  }
  assert.equal(assist.guide({ x: run.len, z: 0 }, 0, 0.25, run).done, true);
  assert.equal(assist.guide({ x: run.len, z: 0 }, 0.01, 0, run).done, true);
  assert.equal(queries, before);
});

test('jumping, unknown heading or accumulated uncertainty cancels a pending guide', () => {
  const assist = startAssist(fixture([...floor(), ...wall(-5, -0.1, 5, -0.1)]), 0, 0);
  const run = runState();
  assert.equal(assist.guide(origin, 0, 0.3, run, true).done, true);
  assert.equal(assist.guide(origin, 0, 0.3, { ...run, blind: 0.01 }).done, true);
  assert.equal(assist.guide(origin, 0, 0.3, { ...run, parts: { speed: 1, turn: 1 } }).done, true);
});

test('rewinding to a pending step forgets later assistance and replays without changing key-only movement', () => {
  const g = fixture([...floor(), ...wall(-5, -0.1, 5, -0.1), ...wall(-5, 0.65, 5, 0.65)]);
  const motion = new MotionModel({ walk: 3 }, () => 0);
  motion.fix(0, 0, 0, false, false, startAssist(g, 0, 0));
  motion.setKeys(KEY.forward, 0);
  motion.advance(50);
  assert.equal(motion.run.assist.pending, true);
  motion.advance(100);
  assert.equal(motion.run.assist.pending, false);
  motion.advance(150);
  motion.advance(200);
  near(motion.estimate().z, 0.35);
  near(motion.pos.z, 0.6);
  const check = motion.fix(0, 0.15, 50, false, false, startAssist(g, 0, 0.15));
  assert.equal(check.assisted, undefined);
  near(check.err, 0);
  near(motion.estimate().z, 0.35);
  near(motion.pos.z, 0.6);
  assert.equal(motion.run.assist.contact, true);
});

test('stops at the face in both directions and keeps tangential motion', () => {
  const g = fixture(wall(-5, 1, 5, 1));
  const stop = g.constrain(origin, 2, 4);
  near(stop.z, 0.7);
  near(stop.x, 2);
  assert.equal(g.constrain(stop, 0, -1), null);
  assert.equal(g.constrain(stop, -2, 0), null);
  near(g.constrain({ x: 0, z: 2 }, 0, -5).z, 1.3);
  near(g.constrain(stop, 0, 0.1).z, 0.7);
});

test('diagonal collision follows the wall rather than a staircase of boxes', () => {
  const g = fixture(wall(-4, 6, 6, -4));
  const hit = g.constrain(origin, 0, 4);
  near(hit.x + hit.z, 2 - 0.3 * Math.SQRT2);
  near(hit.z - hit.x, 4);
  const corner = fixture([...wall(-5, 1, 5, 1), ...wall(2, 5, 2, -5)]);
  const end = corner.constrain(origin, 4, 4);
  near(end.x, 1.7); near(end.z, 0.7);
});

test('keeps a traversable gap and sweeps around the end of a wall', () => {
  const g = fixture([...wall(-5, 1, -0.5, 1), ...wall(0.5, 1, 5, 1)]);
  assert.equal(g.constrain(origin, 0, 4), null);
  const out = g.constrain({ x: 0.35, z: 0 }, 0, 1);
  assert.ok(out.x < 0.35 && out.z < 1);
  assert.ok(!g.overlaps(out.x, out.z));
  assert.equal(g.overlaps(0, 1), false);
  assert.equal(g.overlaps(0.25, 1), true);
  assert.equal(g.constrain({ x: 0.25, z: 1 }, -0.25, 0), null);
});

test('filters walkable slopes, steps, overhead obstacles and other floors', () => {
  const triangles = [[-4,-1,0, 4,-1,0, 0,2,6], [0,0,0, 0,0,0, 0,5,0],
    ...wall(-5, 1, 5, 1, 0, 0.3), ...wall(-5, 2, 5, 2, 2.1, 6)];
  assert.equal(fixture(triangles).constrain(origin, 0, 4), null);
  near(fixture(triangles, 3).constrain(origin, 0, 4).z, 1.7);
  assert.throws(() => fixture(triangles, NaN));
});

test('the query window follows a long trip and can rewind', () => {
  let queries = 0;
  const g = createGeometry({ query(x, z, r, add) {
    queries++;
    if (Math.abs(22 - z) < r) for (const t of wall(-2, 22, 2, 22)) add(...t);
  } }, 0);
  for (let i = 0; i < 200; i++) assert.equal(g.constrain({ x: 0, z: i / 10 }, 0, 0.1), null);
  near(g.constrain({ x: 0, z: 20 }, 0, 3).z, 21.7);
  assert.equal(g.constrain(origin, 0, 3), null);
  assert.ok(queries > 1 && queries < 15);
});

test('outlines clip long walls to a circle and cap the query radius', () => {
  const radii = [];
  const g = createGeometry({ query(x, z, r, add) {
    radii.push(r);
    for (const t of wall(-1000, -4, 1000, -4)) add(...t);
  } }, 0);
  assert.deepEqual(g.outlines(10, -4), [-6, -4, 26, -4]);
  assert.deepEqual(g.outlines(10, -4, 1000), [-22, -4, 42, -4]);
  const clipped = g.outlines(10.123, 0.456, 8);
  assert.equal(clipped.length, 4);
  for (let i = 0; i < 4; i += 2) {
    const r = Math.hypot(clipped[i] - 10.123, clipped[i + 1] - 0.456);
    assert.ok(r <= 8 && r > 7.98);
  }
  assert.deepEqual(g.outlines(10, 0, 3), []);
  assert.deepEqual(g.outlines(10, 0, 0), []);
  assert.deepEqual(g.outlines(NaN, 0), []);
  assert.deepEqual(radii, [16, 32, 8, 3]);
});

test('outlines deduplicate reversed and nearly identical edges and skip tiny pieces', () => {
  const a = [-1,0.5,2, 1,0.5,2, 1,1.5,2];
  const reversed = [1,1.5,2.001, 1,0.5,2.001, -1,0.5,2.001];
  const g = fixture([...Array(10000).fill(a), reversed, ...wall(1, 0, 1.02, 0)]);
  assert.deepEqual(g.outlines(0, 0), [-1, 2, 1, 2]);
});

test('outlines preserve doorways, ignore ramps and draw only the current floor', () => {
  const triangles = [[-4,-1,0, 4,-1,0, 0,2,6], ...wall(-5, 1, -0.5, 1),
    ...wall(0.5, 1, 5, 1), ...wall(-5, 2, 5, 2, 3, 5)];
  const lines = fixture(triangles).outlines(0, 0);
  assert.ok(lines.includes(-0.5) && lines.includes(0.5));
  for (let i = 0; i < lines.length; i += 4) {
    assert.ok(lines[i + 2] <= -0.5 || lines[i] >= 0.5);
    assert.equal(lines[i + 1], 1);
    assert.equal(lines[i + 3], 1);
  }
  const upper = fixture(triangles, 3);
  assert.equal(upper.floorY, 3);
  const upstairs = upper.outlines(0, 0);
  assert.ok(upstairs.length && upstairs.every((v, i) => i % 2 === 0 || v === 2));
});

test('a dense overlay retains the nearest 4096 unique segments even if seen last', () => {
  const triangles = [];
  for (let i = 0; i < 10000; i++) {
    const x = (i % 100) / 10, z = 10 - Math.floor(i / 100) / 10;
    triangles.push([x,0.5,z, x+0.1,0.5,z, x+0.1,1.5,z]);
  }
  const lines = fixture(triangles).outlines(0, 0);
  assert.equal(lines.length, 4096 * 4);
  assert.deepEqual(lines.slice(0, 4), [0, 0.1, 0.1, 0.1]);
  assert.ok(!lines.includes(10));
});

test('drawing outlines and changing the result leave the cached solver untouched', () => {
  let queries = 0;
  const g = createGeometry({ query(x, z, r, add) {
    queries++;
    for (const t of wall(-5, 1, 5, 1)) add(...t);
  } }, 0);
  const before = g.constrain(origin, 0, 2);
  near(before.z, 0.7);
  const lines = g.outlines(10, 10);
  assert.ok(lines.length);
  lines.fill(0);
  assert.deepEqual(g.constrain(origin, 0, 2), before);
  assert.equal(queries, 2);
});

test('live fixes, delayed replay, sprint, and party velocity use the same geometry', () => {
  const { motion, facing } = createTracker({ facing: { k: 0.1 } }, { sprintToggle: false });
  const triangles = wall(-4, 1, 4, 1);
  const shot = (at, z, lag, y) => correctPose(facing, motion,
    { x: 0, z, t: at + lag, q: quatOfYaw(0) }, lag, fixture(triangles, y)).moved;
  shot(0, 0, 0, 0);
  motion.setKeys(KEY.forward | KEY.sprint, 0);
  for (let t = 50; t <= 500; t += 50) motion.advance(t);
  near(motion.pos.z, 0.7);
  assert.equal(motion.sprinting(), false);
  assert.deepEqual(velocityOf(motion, 0), [0, 0]);
  // The earlier screenshot was upstairs and supersedes the predicted hit.
  const check = shot(100, 0.3, 400, 4);
  assert.equal(check.collided, false);
  near(motion.pos.z, 0.45 + 0.35 * 6.5);
  assert.equal(motion.sprinting(), true);
});
