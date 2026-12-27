'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { KEY } = require('../src/motion');
const { constrain } = require('../src/collisions');
const { step } = require('../scripts/lab/world');
const { boxes, route } = require('../scripts/lab/map-routes');

function walk(start, walls) {
  let pose = { ...start, sprintMs: 0 };
  for (let i = 0; i < 40; i++) pose = step(pose, KEY.forward, 0, walls);
  return pose;
}

test('diagonal fencing blocks crossings without filling its entire bounding box', () => {
  const walls = boxes([[-5, 5, 5, -5]]);
  for (const x of [-3, -1, 0, 1, 3]) {
    const hit = constrain({ x, z: -6 }, 0, 12, walls);
    assert.ok(hit && hit.z < -x);
    assert.ok(hit.z >= -x - 0.96);
  }
  assert.equal(constrain({ x: -4, z: -4 }, 0, 6, walls), null);
});

test('a 1.1 m break remains passable between two strokes', () => {
  const walls = boxes([[0, -6, 0, -0.55], [0, 0.55, 0, 6]]);
  const start = { x: -3, z: 0, yaw: 90 };
  assert.ok(walk(start, walls).x > 2.99);
  assert.equal(constrain(start, 6, 0, walls), null);
  const side = { ...start, z: 1 };
  assert.ok(walk(side, walls).blocked);
  assert.equal(constrain(side, 6, 0, walls).x, -0.4);
});

test('choose a clear side and friend spawn, clip long fences and reach the selected wall', () => {
  const layer = { map: 'example', layer: 'ground',
    segments: [[0, -800, 0, 800], [-2, -1, -2, 1], [3, 3, 5, 3], [40, 4, 50, 4]] };
  const { start, friend, walls, segments, target, count } = route(layer);
  assert.deepEqual(target, layer.segments[0]);
  assert.deepEqual(start, { x: 4, z: 0, yaw: -90 });
  assert.ok(walls.every(w => friend.x < w.x1 - 0.3 || friend.x > w.x2 + 0.3 ||
    friend.z < w.z1 - 0.3 || friend.z > w.z2 + 0.3));
  assert.deepEqual(segments[0], [0, -16, 0, 16]);
  assert.equal(segments.length, 3);
  assert.equal(walk(start, walls).x, 0.4);
  assert.equal(count, 4);
  assert.notDeepEqual(route(layer, 1).target, target);
  assert.throws(() => route(layer, count), RangeError);
  assert.throws(() => route({ ...layer, segments: [] }), /No clear approach/);
});
