'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { capsuleSupport } = require('../scripts/lab/spawn-surface');
const { retryCandidates } = require('../scripts/lab/spawn-support');
const { checkPreset, reviewFlags } = require('../scripts/lab/check-export-spawns');

const p = { x: 0, y: 0, z: 0, yaw: 123 };
const ranges = [[0, 2]];

// The upper ledge stops short of the footprint, with terrain below.
// A rounded foot can touch the sloped face without intersecting the edge.
function solid({ back = -0.8, front = 0.18, bottom = -0.4, height = 0.7, slope = 0.125 } = {}) {
  const high = x => height + x * slope;
  const points = [back, front].flatMap(z => [
    [-0.8, bottom, z], [1, bottom, z], [1, high(1), z], [-0.8, high(-0.8), z],
  ]);
  return [[0,2,1], [0,3,2], [4,5,6], [4,6,7], [0,4,7], [0,7,3],
    [1,2,6], [1,6,5], [0,1,5], [0,5,4], [2,3,7], [2,7,6]].map(face => face.flatMap(i => points[i]));
}

function ground(y = 0.1, right = 3) {
  return [[-3,y,-3, -3,y,3, right,y,3], [-3,y,-3, right,y,3, right,y,-3]];
}

function index(shell = solid(), terrain = ground(), extra = []) {
  const triangles = [...terrain, ...shell, ...extra];
  return {
    queryFaces(x, z, r, fn) { triangles.forEach((v, i) => fn(i, ...v)); },
    query(x, z, r, fn) { triangles.forEach(v => fn(...v)); },
  };
}

test('the rounded foot is tangent to the inclined surface at full radius', () => {
  for (const slope of [-0.15, 0, 0.125]) {
    const hit = capsuleSupport(index(solid({ slope })), p, ranges);
    assert.equal(hit.basis, 'capsuleSupport');
    assert.ok(Math.abs(hit.surfaceY - 0.7) < 1e-10);
    assert.ok(Math.abs(hit.y - (0.7 + 0.30 * (Math.hypot(slope, 1) - 1))) < 1e-10);
    assert.ok(Math.abs(hit.terrainY - 0.1) < 1e-10);
    assert.equal(hit.shellFaces, 12);
  }
});

test('rejects holes, duplicate faces, inverted shells, hovering props and seams', () => {
  const flip = t => [...t.slice(0, 3), ...t.slice(6), ...t.slice(3, 6)];
  for (const shell of [
    solid().slice(1), solid().map(flip), [...solid(), solid()[0]], solid({ bottom: 0.01 }),
    solid({ height: 1.65 }), solid({ height: 0.4 }), solid({ back: -3 }),
    solid({ front: 0.10, back: -0.08 }), solid({ slope: 1.05 }),
  ]) assert.equal(capsuleSupport(index(shell), p, ranges), null);
  for (const terrain of [ground(0.26), ground(0.02, 0.2999), ground().map(flip), ground(-0.6)]) {
    assert.equal(capsuleSupport(index(solid(), terrain), p, ranges), null);
  }
  assert.equal(capsuleSupport(index(), p, []), null);
  assert.equal(capsuleSupport(index(), p, [[0, 1], [1, 2]]), null);
  assert.equal(capsuleSupport({}, p, ranges), null);
});

test('off-center intrusions, a second surface and distant roofs veto a raised pose', () => {
  for (const extra of [
    [[0.299,0.68,0, 0.3,1,0, 0.32,1,0]],
    [[-0.1,1.5,0.29, 0.1,1.51,0.29, -0.1,1.52,0.28]],
    ground(0.74), ground(80), solid({ height: 0.65, bottom: -0.35 }),
  ]) assert.equal(capsuleSupport(index(solid(), ground(), extra), p, ranges), null);
});

test('an offline scene retry preserves the raw overlap, horizontal position, yaw and public population', () => {
  const map = index();
  const scene = { source: 'scene-coop', preset: 'factory', id: 'factory', missingScenes: 0, spawns: [p] };
  const rows = checkPreset(map, [scene]), [row] = rows[0].records;
  assert.equal(row.status, 'overlap');
  assert.equal(row.startable, false);
  assert.equal(row.pending, false);
  const retry = checkPreset(map, retryCandidates(map, rows, ranges));
  const [pose] = retry[0].records;
  assert.equal(pose.status, 'scored');
  assert.equal(pose.referenceStartable, true);
  assert.deepEqual([pose.x, pose.z, pose.yaw], [p.x, p.z, p.yaw]);
  assert.deepEqual(pose.reported, { ...p, status: 'overlap' });
  assert.equal(reviewFlags(rows, retry).capsuleSupport, 1);
  assert.equal(row.y, p.y);
  assert.equal(row.status, 'overlap');
  assert.equal(row.walks[0].departure, undefined);
  for (const change of [{ borrowedFrom: 'other' }, { missingScenes: 1 }, { source: 'spt' }, { source: 'regular' }]) {
    assert.deepEqual(retryCandidates(map, [{ ...rows[0], ...change }], ranges), []);
  }
  pose.referenceStartable = false;
  assert.equal(reviewFlags(rows, retry).unresolved, 1);
});
