'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { createGeometry } = require('../src/map-geometry');
const { HALF_WIDTH } = require('../src/collisions');
const { KEY, MotionModel } = require('../src/motion');
const { startAssist } = require('../src/wall-assist');

// The origin is inside the box. Its nearest face is 10 cm to the north.
function box({ left = -0.45, right = 0.45, bottom = -0.04, top = 1, back = -0.8, front = 0.1 } = {}) {
  const points = [back, front].flatMap(z => [
    [left, bottom, z], [right, bottom, z], [right, top, z], [left, top, z],
  ]);
  return [[0,2,1], [0,3,2], [4,5,6], [4,6,7], [0,4,7], [0,7,3],
    [1,2,6], [1,6,5], [0,1,5], [0,5,4], [2,3,7], [2,7,6]].map(face => face.flatMap(i => points[i]));
}

function floor(y = -0.05, left = -4, right = 4, back = -4, front = 4) {
  return [[left,y,back, left,y,front, right,y,front], [left,y,back, right,y,front, right,y,back]];
}

function reverse(t) {
  return [...t.slice(0, 3), ...t.slice(6), ...t.slice(3, 6)];
}

function fixture(triangles, indexed = true) {
  const index = {
    queryFaces(x, z, radius, emit) {
      triangles.forEach((v, id) => {
        if (Math.min(v[0], v[3], v[6]) > x + radius || Math.max(v[0], v[3], v[6]) < x - radius ||
            Math.min(v[2], v[5], v[8]) > z + radius || Math.max(v[2], v[5], v[8]) < z - radius) return;
        emit(id, ...v);
      });
    },
    query(x, z, radius, emit) {
      index.queryFaces(x, z, radius, (id, ...v) => emit(...v));
    },
  };
  return createGeometry(indexed ? index : { query: index.query }, 0);
}

const scene = (surface = floor(), obstacle = box()) => fixture([...surface, ...obstacle]);
const start = g => startAssist(g, 0, 0);
const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b);

function tracker(g) {
  const motion = new MotionModel({ walk: 3 }, () => 0);
  motion.fix(0, 0, 0, false, false, start(g));
  motion.setKeys(KEY.forward, 0);
  return motion;
}

test('a grounded box needs the full 30 cm of clearance before guidance can resume', () => {
  const g = scene(), assist = start(g);
  assert.equal(HALF_WIDTH, 0.30);
  assert.equal(g.startable(0, 0), false);
  assert.equal(assist.pending, true);
  const run = { len: 0, blind: 0, parts: { speed: 0, turn: 0 } };
  for (const z of [0.09, 0.11, 0.399, 0.401]) {
    run.assist = assist.guide({ x: 0, z: run.len }, 0, z - run.len, run);
    run.len = z;
    assert.deepEqual(run.assist, { x: 0, z: 0, pending: z < 0.4 });
    assert.equal(g.startable(0, z), z > 0.4);
  }
  // The box is still in the ordinary sweep when the player turns back.
  const back = assist.guide({ x: 0, z: run.len }, 0, -0.15, run);
  assert.equal(back.contact, true);
  close(run.len - 0.15 + back.z, 0.4);
});

test('input must leave by the nearest side without turning back or deepening another contact', () => {
  const assist = start(scene()), run = { len: 0, blind: 0, parts: { speed: 0, turn: 0 } };
  assert.equal(assist.guide({ x: 0, z: 0 }, 0.4, 0.1, run).done, true);
  const corner = start(scene(floor(), box({ right: 0.18 })));
  assert.equal(corner.guide({ x: 0, z: 0 }, -0.01, 0.15, run).done, true);
  run.assist = assist.guide({ x: 0, z: 0 }, 0, 0.15, run);
  run.len = 0.15;
  run.assist = assist.guide({ x: 0, z: 0.15 }, 0, -0.05, run);
  assert.deepEqual(run.assist, { x: 0, z: 0, done: true });
  assert.equal(assist.guide({ x: 0, z: 0.1 }, 0, 0.4, run).done, true);
});

test('ground must be continuous, upward-facing, and close to the underside across the reachable footprint', () => {
  assert.ok(start(scene([...floor(-0.05, -4, 0.2), ...floor(-0.05, 0.2, 4)])).pending);
  assert.ok(start(scene(floor(-0.089))).pending);
  for (const invalid of [
    [], floor().map(reverse), floor(-0.091), floor(-0.94), floor(0.23),
    floor(-0.05, -0.015, 0.015), floor(-0.05, -4, 0.899),
    [...floor(-0.05, -4, 0.2), ...floor(-0.05, 0.201, 4)],
    [...floor(-0.05, -4, 0.2), ...floor(-0.05, 0.2, 4).map(reverse)],
  ]) assert.equal(start(scene(invalid)), null);
});

test('rejects open, inverted, duplicated and ambiguous shells without weakening the radius', () => {
  const open = box().slice(1), reversed = box();
  reversed[0] = reverse(reversed[0]);
  for (const invalid of [
    open, reversed, [...box(), box()[0]], box({ top: 1.8 }), box({ right: 0.1005 }),
    box({ front: 0.0005 }), box({ left: -0.25, right: 0.25 }),
  ]) assert.equal(start(scene(floor(), invalid)), null);
  assert.equal(start(fixture([...floor(), ...box()], false)), null);
});

test('the actual ground sets head height and a ceiling cannot hide an enclosing solid', () => {
  assert.equal(start(scene(floor(-0.95), box({ bottom: -0.94, top: 1.63 }))), null);
  assert.equal(start(scene(floor(-0.10), box({ bottom: -0.09, top: 1.61 }))), null);
  const outside = box({ left: -3, right: 3, bottom: -2, top: 2.5, back: -3, front: 3 });
  const ceiling = box({ left: -4, right: 4, bottom: 1.9, top: 2.15, back: -4, front: 4 });
  assert.equal(start(scene([...floor(), ...outside])), null);
  assert.equal(start(scene([...floor(), ...outside, ...ceiling])), null);
  assert.equal(start(scene([...floor(), ...ceiling])), null);
  assert.equal(start(scene([...floor(), ...floor(1.9).map(reverse), ...outside])), null);
  const roof = box({ left: -4, right: 4, bottom: 3, top: 3.5, back: -4, front: 4 });
  assert.ok(start(scene([...floor(), ...roof])).pending);
  for (const bottom of [-3, -0.05, 0, 0.2]) {
    for (const top of [3.5, 4]) {
      const enclosing = box({ left: -3, right: 3, bottom, top, back: -3, front: 3 });
      assert.equal(start(scene([...floor(), ...floor(-1.5), ...enclosing, ...roof])), null);
    }
  }
});

test('another wall or a shelf intruding off center prevents a departure', () => {
  const add = triangles => start(scene([...floor(), ...triangles]));
  assert.equal(add(floor(1, 0.125, 0.27, 0.25, 0.5)), null);
  assert.equal(add(floor(1, -0.2, 0.2, -0.2999, -0.25)), null);
  assert.equal(add(floor(1, -0.2, 0.2, 0.8999, 1.1)), null);
  assert.equal(add(box({ left: 0.13, right: 0.25, bottom: 0.3, top: 0.8, back: 0.42, front: 0.55 })), null);
  // Both ends of the triangle are outside the search square. Its interior
  // still cuts the reachable body band, just above the lower clipping plane.
  assert.equal(add([[-5,0.3001,0.24, 5,0.3001,0.24, 0,0.3001,5]]), null);
  assert.ok(add(floor(1, -0.2, 0.2, -0.5, -0.3001)).pending);
  assert.ok(add(floor(1, -0.2, 0.2, 0.9001, 1.1)).pending);
});

test('guidance after departure still responds to a different wall and preserves the key-only path', () => {
  const g = scene([...floor(), ...box({ back: 1.2, front: 1.4 })]);
  const m = tracker(g);
  for (let t = 50; t <= 400; t += 50) {
    m.advance(t);
    if (t <= 150) close(m.estimate().z, m.pos.z);
  }
  assert.equal(m.run.assist.contact, true);
  close(m.estimate().z, 0.9);
  close(m.pos.z, 1.2);
});

test('a delayed fix rewinds through departure and re-entry without leaking a later contact', () => {
  const g = scene(), m = tracker(g);
  for (let t = 50; t <= 150; t += 50) m.advance(t);
  assert.equal(m.run.assist.pending, false);
  m.setKeys(KEY.back, 150);
  m.advance(200);
  close(m.estimate().z, 0.4);
  close(m.pos.z, 0.3);
  const check = m.fix(0, 0.06, 20, false, false, startAssist(g, 0, 0.06));
  close(check.err, 0);
  assert.equal(check.assisted, undefined);
  assert.equal(m.run.assist.pending, false);
  assert.equal(m.run.assist.contact, true);
  close(m.estimate().z, 0.4);
  close(m.pos.z, 0.3);
});
