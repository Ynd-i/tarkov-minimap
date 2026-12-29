'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { overhead } = require('../src/overhead');
const { HALF_WIDTH: R } = require('../src/collisions');
const { startAssist } = require('../src/wall-assist');
const { createGeometry, createPhotoGeometry } = require('../src/map-geometry');
const { KEY, MotionModel } = require('../src/motion');

const limits = { reach: 2 * R, low: 0.45, high: 1.65, steep: 0.3, tolerance: 0.001 };
const origin = { x: 0, z: 0 };

// An exposed edge 5 cm in front of the fix. Its underside shares an
// oppositely wound edge with the exterior wall.
function ledge({ left = -2, right = 2, back = -2, front = 0.05, bottom = 1.15, top = 2.4 } = {}) {
  const points = [back, front].flatMap(z => [
    [left, bottom, z], [right, bottom, z], [right, top, z], [left, top, z],
  ]);
  return [[0,5,4], [0,1,5], [4,5,6], [4,6,7], [0,2,1], [0,3,2],
    [0,4,7], [0,7,3], [1,2,6], [1,6,5], [2,3,7], [2,7,6]].map(face => face.flatMap(i => points[i]));
}

function floor(y = -0.05, left = -4, right = 4) {
  return [[left,y,-4, left,y,4, right,y,4], [left,y,-4, right,y,4, right,y,-4]];
}

function reverse(t) {
  return [...t.slice(0, 3), ...t.slice(6), ...t.slice(3, 6)];
}

function fixture(triangles) {
  return {
    queryFaces(x, z, radius, emit) {
      triangles.forEach((v, id) => {
        if (Math.min(v[0], v[3], v[6]) > x + radius || Math.max(v[0], v[3], v[6]) < x - radius ||
            Math.min(v[2], v[5], v[8]) > z + radius || Math.max(v[2], v[5], v[8]) < z - radius) return;
        emit(id, ...v);
      });
    },
    query(x, z, radius, emit) {
      this.queryFaces(x, z, radius, (id, ...v) => emit(...v));
    },
  };
}

function check(surface = floor(), obstacle = ledge(), transform = v => v) {
  const triangles = [...obstacle, ...surface].map(transform);
  return overhead(fixture(triangles), 0, 0, 0, triangles[0].slice(0, 3), limits);
}

test('a welded overhead edge releases only after the full radius and precision margin', () => {
  const clear = check();
  assert.equal(R, 0.30);
  assert.equal(clear.overhead, true);
  assert.equal(clear(origin, 0, 0.35), false);
  assert.equal(clear({ x: 0, z: 0.30 }, 0, 0.052), true);
  assert.equal(clear(origin, 0.08, 0.36), true);
  assert.equal(clear(origin, 0.10, 0.36), null);
  assert.equal(clear({ x: 0, z: 0.10 }, 0, -0.01), null);
  assert.equal(clear(origin, 0.01, 0), null);
  // Rotation and float32 rounding should preserve the same result.
  const a = 1.31, c = Math.cos(a), s = Math.sin(a);
  const rotated = check(floor(), ledge(), t => [0, 3, 6].flatMap(i => [
    Math.fround(c * t[i] + s * t[i + 2]), t[i + 1], Math.fround(c * t[i + 2] - s * t[i]),
  ]));
  assert.equal(rotated(origin, 0.35 * s, 0.35 * c), false);
  assert.equal(rotated(origin, 0.36 * s, 0.36 * c), true);
});

test('ambiguous edges, unsupported or inverted floors, and low solids remain unassisted', () => {
  assert.equal(overhead({}, 0, 0, 0, [0, 1, 0], limits), null);
  for (const surface of [
    [], floor().map(reverse), floor(-0.15), floor(0.15), floor(-0.05, -4, 0.899),
    [...floor(-0.05, -4, 0.1), ...floor(-0.05, 0.1001, 4)],
  ]) assert.equal(check(surface), null);
  for (const shape of [
    ledge({ bottom: 0.1 }), ledge({ bottom: 0.99 }), ledge({ bottom: 1.65 }),
    ledge({ bottom: -0.25 }), ledge({ front: 0.0009 }), ledge({ front: 0.30 }),
    ledge({ front: -0.01 }), ledge({ right: 0.18 }), ledge({ top: 1.5 }),
    ledge().filter((_, i) => i !== 2), ledge().filter((_, i) => i !== 3),
    ledge().map((v, i) => i === 2 ? reverse(v) : v), [...ledge(), ledge()[2]],
  ]) assert.equal(check(floor(), shape), null);
  assert.ok(check([...floor(-0.05, -4, 0.1), ...floor(-0.05, 0.1, 4)]));
});

test('rejects enclosing ceilings, separate pieces, thin posts and side intrusions in the swept strip', () => {
  const add = triangles => check([...floor(), ...triangles]);
  assert.equal(add(floor(3.0)), null);
  assert.equal(add(ledge({ bottom: -2, top: 4, front: 3 })), null);
  assert.equal(add(ledge({ left: 0.1, right: 0.2, back: -0.2, front: -0.1, bottom: 1.1, top: 1.2 })), null);
  assert.equal(add(ledge({ left: 0.2, right: 0.3, back: 0.65, front: 0.66, bottom: -1 })), null);
  assert.equal(add([[-5,0.2,0.8999, 5,0.2,0.8999, 0,0.2,4]]), null);
  assert.equal(add([[0.4499,-3,-4, 0.4499,-3,4, 0.4499,4,0]]), null);
  assert.ok(add([[0.4501,-3,-4, 0.4501,-3,4, 0.4501,4,0]]));
  assert.ok(add([[-5,0.2,0.9001, 5,0.2,0.9001, 0,0.2,4]]));
});

test('pending overhead motion never moves the fix, and a rewind can abandon a released walk', () => {
  let calls = 0;
  const geometry = {
    startable: () => false, departure: () => check(),
    constrain: () => { calls++; return { x: 0, z: 0.35 }; },
  };
  const assist = startAssist(geometry, 0, 0);
  const run = { len: 0, blind: 0, parts: { speed: 0, turn: 0 } };
  const first = assist.guide(origin, 0, 0.15, run);
  assert.deepEqual(first, { x: 0, z: 0, pending: true });
  const partial = { ...run, len: 0.15, assist: first };
  const released = assist.guide({ x: 0, z: 0.15 }, 0, 0.25, partial);
  assert.deepEqual(released, { x: 0, z: 0, pending: false });
  assert.equal(calls, 0);
  const back = assist.guide({ x: 0, z: 0.4 }, 0, -0.1, { ...run, len: 0.4, assist: released });
  assert.equal(back.contact, true);
  assert.ok(Math.abs(back.z - 0.05) < 1e-8);
  const done = { x: 0, z: 0, done: true };
  assert.deepEqual(assist.guide({ x: 0, z: 0.15 }, 0, -0.01, partial), done);
  assert.deepEqual(assist.guide(origin, 0, 0.61, run), done);
  assert.deepEqual(assist.guide(origin, 0, 0.40, { ...run, blind: 1 }), done);
  assert.deepEqual(assist.guide(origin, 0, 0.40, run, true), done);
  assert.equal(calls, 1);
});

test('a camera above an unusable underside needs a proven exit on a lower floor in range', () => {
  const camera = Object.freeze({ x: 0, y: 1.55, z: 0 });
  const index = fixture([...floor(), ...ledge()]);
  const g = createPhotoGeometry(index, camera);
  assert.ok(Math.abs(g.floorY + 0.05) < 1e-8);
  assert.equal(startAssist(g, 0, 0).overhead, true);
  assert.equal(camera.y, 1.55);
  const higher = createPhotoGeometry(index, { ...camera, y: 2 });
  assert.ok(Math.abs(higher.floorY - 1.15) < 1e-8);
  assert.equal(startAssist(higher, 0, 0), null);
  const blocked = createPhotoGeometry(fixture([...floor(), ...ledge(), ...ledge({ front: 0.5 })]), camera);
  assert.ok(Math.abs(blocked.floorY - 1.15) < 1e-8);
  assert.equal(startAssist(blocked, 0, 0), null);
  const plain = createPhotoGeometry(fixture([...floor(), ...floor(1.15).map(reverse)]), camera);
  assert.ok(Math.abs(plain.floorY - 1.15) < 1e-8);
  assert.equal(plain.startable(0, 0), true);
});

test('real motion can back out from under an edge, then contact that same side on return', () => {
  const geometry = createGeometry(fixture([...floor(), ...ledge()]), 0);
  const assist = startAssist(geometry, 0, 0);
  assert.equal(geometry.startable(0, 0), false);
  assert.equal(assist.overhead, true);
  const m = new MotionModel({ walk: 3 }, () => 180);
  m.fix(0, 0, 0, true, false, assist);
  m.setKeys(KEY.back, 0);
  for (const t of [50, 100, 150]) {
    m.advance(t);
    assert.equal(m.run.assist.pending, t < 150);
    assert.equal(m.estimate().z, m.pos.z);
  }
  assert.ok(geometry.startable(m.pos.x, m.pos.z));
  m.setKeys(KEY.forward, 150);
  m.advance(200);
  assert.ok(m.run.assist.contact);
  assert.ok(Math.abs(m.estimate().z - 0.35) < 1e-8);
  assert.ok(Math.abs(m.pos.z - 0.30) < 1e-8);
  const fix = m.fix(0, 0.03, 10, true, false, startAssist(geometry, 0, 0.03));
  assert.ok(fix.err < 1e-8);
  assert.ok(m.run.assist.contact);
  assert.ok(Math.abs(m.estimate().z - 0.35) < 1e-8);
});
