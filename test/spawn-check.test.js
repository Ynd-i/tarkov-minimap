'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { checkSpawns } = require('../scripts/lab/spawn-check');

const spawn = (x, y, z, yaw = 0) => ({ x, y, z, yaw });
const factory = { id: 'factory4_day', map: 'factory', enabled: true };
const door = { map: 'factory', layer: 'Ground_Floor', kind: 'wall',
  segments: [[-60, 3, -0.55, 3], [0.55, 3, 60, 3]] };

test('walk through the opening, contact both jambs and approach the wall from behind', () => {
  const spawns = [spawn(0, 0, 0), spawn(-2, 0, 0), spawn(2, 0, 0), spawn(2, 0, 6, 180)];
  const [row] = checkSpawns([{ ...factory, spawns }], [door]);
  assert.equal(row.walked, 4);
  assert.equal(row.contacts, 3);
  assert.equal(row.clear, 1);
  // A 6 m walk meets the wall after 3 m minus 0.30 m clearance and 0.10 m padding.
  assert.ok(Math.abs(row.baselineSum - 3 * 3.4) < 1e-6);
  assert.ok(row.errorSum < 1e-6);
});

test('report missing floors, empty windows and overlaps separately from clear walks', () => {
  const spawns = [spawn(0, -2, 0), spawn(2, 0, 3.2), spawn(2, 0, -18), spawn(2, 3, 0)];
  const upper = { ...door, layer: 'Second_Floor', segments: [[-2, 8, 4, 8]] };
  const [row] = checkSpawns([{ ...factory, spawns }], [door, upper]);
  assert.deepEqual([row.total, row.missing, row.noNearby, row.overlap], [4, 1, 1, 1]);
  assert.deepEqual([row.walked, row.contacts, row.clear], [1, 0, 1]);
});

test('include disabled variants, duplicate records, ground fences and maps without data', () => {
  const p = spawn(0, 0, 0, 90);
  const rows = checkSpawns([
    { ...factory, id: 'factory4_night', enabled: false, spawns: [p, p] },
    { id: 'woods', map: 'woods', enabled: true, spawns: [p] },
    { id: 'laboratory', map: 'the-lab', enabled: true, spawns: [p] },
    { id: 'terminal', map: 'terminal', enabled: true, spawns: [] },
  ], [door, { map: 'woods', layer: 'Ground_Level', kind: 'fence', segments: [[4, -10, 4, 10]] }]);
  assert.equal(rows[0].enabled, false);
  assert.equal(rows[0].id, 'factory4_night');
  assert.equal(rows[0].clear, 2);
  assert.equal(rows[1].contacts, 1);
  assert.ok(Math.abs(rows[1].baselineSum - 2.4) < 1e-6);
  assert.equal(rows[2].missing, 1);
  assert.equal(rows[3].total, 0);
});

test('invalid coordinates cannot produce a passing walk', () => {
  const valid = { ...factory, spawns: [spawn(0, 0, 0)] };
  assert.throws(() => checkSpawns([{ ...factory, spawns: [spawn(0, NaN, 0)] }], [door]), RangeError);
  assert.throws(() => checkSpawns([valid], [{ ...door, segments: [[0, 1, Infinity, 4]] }]), RangeError);
});
