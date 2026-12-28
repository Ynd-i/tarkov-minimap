'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { KEY } = require('../src/motion');
const { DEFAULTS, step, toss } = require('../scripts/lab/world');

const start = Object.freeze({ x: 0, z: 0, yaw: 0, sprintMs: 0 });
const run = KEY.forward | KEY.sprint;
const wall = { x1: -2, x2: 2, z1: 1, z2: 1.01, height: 3 };
function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }

test('mouse sensitivity is the same at rest and in motion, with movement before the turn', () => {
  for (const keys of [0, KEY.forward, KEY.forward | KEY.duck]) {
    const p = step(start, keys, 900);
    near(p.yaw, 90);
    near(p.x, 0);
    near(p.z, keys & KEY.duck ? 0.0825 : keys ? 0.15 : 0);
  }
  const aimed = step(start, KEY.forward | KEY.aim, 100);
  near(aimed.yaw, 4.78);
  near(aimed.z, 0.0885);
  near(step(start, 0, -1000, [], { ...DEFAULTS, k: 0.2 }).yaw, 160);
});

test('sprint changes turning at 150 ms, caps fast turns and narrows diagonals', () => {
  const p = step(step(start, run, 0), run, 100);
  near(p.yaw, 10);
  const q = step(p, run, -200);
  near(q.yaw, 0);
  near(Math.hypot(q.x - p.x, q.z - p.z), 0.15);
  const r = step(q, run | KEY.right, 800);
  near(r.yaw, 21);
  near(Math.hypot(r.x - q.x, r.z - q.z), 0.325);
  near((r.x - q.x) / (r.z - q.z), 0.4);
  near(step(r, KEY.forward, -800).yaw, -59);
});

test('a thin wall stops a held sprint, permits sliding and suppresses sprint until release', () => {
  let p = start;
  for (let i = 0; i < 10; i++) p = step(p, run, 0, [wall]);
  near(p.z, 0.7);
  assert.ok(p.blocked);
  assert.equal(p.sprinting, false);
  p = step(p, run | KEY.right, 1800, [wall]);
  near(p.z, 0.7);
  near(p.x, 0.15 / Math.SQRT2);
  near(p.yaw, -180);
  for (let i = 0; i < 5; i++) p = step(p, run, 0, [wall]);
  near(p.z, -0.05);
  assert.equal(p.blocked, false);
  p = step(p, KEY.forward, 0, [wall]);
  for (let i = 0; i < 4; i++) p = step(p, run, 0, [wall]);
  assert.ok(p.sprinting);
});

test('throw range responds to skill and elevation and follows facing', () => {
  const east = { ...start, yaw: 90 };
  const low = toss(east, 10, 0), mid = toss(east, 45, 0), high = toss(east, 80, 0);
  assert.ok(low.distance < mid.distance && high.distance < mid.distance);
  assert.ok(toss(east, 45, 50).distance > mid.distance);
  near(mid.x, mid.distance);
  near(mid.z, 0);
  near(toss(east, 90, 50).distance, 0);
});

test('throws hit the nearest face, clear low cover, and land on wide boxes', () => {
  const far = { ...wall, z1: 4, z2: 5, height: 9 };
  const stop = toss(start, 0, 0, [far, wall]);
  assert.equal(stop.hit, 'wall');
  near(stop.z, 1);
  assert.equal(toss(start, 45, 0, [{ ...wall, height: 1 }]).hit, 'ground');
  const box = toss(start, 45, 0, [{ ...wall, height: 1, z2: 40 }]);
  assert.equal(box.hit, 'wall');
  assert.ok(box.z > 1 && box.z < toss(start, 45, 0).z);
});

test('moving parallel to a wall stays on its edge and stops in a corner', () => {
  const close = { ...wall, z1: 0.35 };
  const right = { ...wall, x1: 1, x2: 2, z1: -2 };
  let p = step(start, KEY.forward, 900, [close, right]);
  for (let i = 0; i < 8; i++) p = step(p, KEY.forward, 0, [close, right]);
  near(p.z, 0.05);
  near(p.x, 0.7);
  assert.ok(p.blocked);
});
