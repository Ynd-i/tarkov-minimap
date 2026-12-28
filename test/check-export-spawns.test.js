'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { buildIndex } = require('../scripts/lab/index-tgeo');
const { checkPreset, summarize, tasks, check, reference, move } = require('../scripts/lab/check-export-spawns');

const floor = [-20, 0, -20, 20, 0, -20, 0, 0, 20];
const barrier = (z, low = 0, high = 2) => [
  [-10, low, z, 10, low, z, 10, high, z],
  [-10, low, z, 10, high, z, -10, high, z],
];
const map = (...triangles) => ({ query(x, z, radius, visit) {
  for (const t of triangles) visit(...t);
} });
const point = (x, y, z, yaw = 0) => ({ x, y, z, yaw });
const location = (...spawns) => ({ preset: 'factory', source: 'spt', id: 'factory4_day', spawns });
function near(actual, expected) {
  assert.ok(Number.isFinite(actual) && Math.abs(actual - expected) < 0.00002, actual + ' expected ' + expected);
}

test('real motion model stops at a wall and slides diagonally, with first contact before the end of the tick', () => {
  const rows = checkPreset(map(floor, ...barrier(3.05)), [
    location(point(0, 0, 0), point(0, 0, 0, 45), point(0, 0, 0, 180)),
  ]);
  const [headOn, diagonal, clear] = rows[0].records.map(r => r.walks[0]);
  near(headOn.z, 2.75);
  near(headOn.contactM, 2.75);
  near(headOn.referenceM, 2.75);
  near(headOn.baselineM, 3.25);
  near(diagonal.contactM, 2.75 * Math.SQRT2);
  near(diagonal.referenceM, 2.75 * Math.SQRT2);
  near(diagonal.z, 2.75);
  near(diagonal.x, 3 * Math.SQRT2);
  near(diagonal.errorM, 0);
  assert.equal(clear.contactM, null);
  assert.equal(clear.referenceM, null);
  near(clear.z, -6);
  const s = summarize(rows);
  assert.deepEqual([s.scoredWalks, s.bothContact, s.bothClear, s.distinctXYZ], [3, 2, 1, 1]);
});

test('clip full-height faces, retain short barriers, and reject walkable slopes and overhead surfaces', () => {
  const slope = [-10, 0, 1, 10, 0, 1, 0, 1, 5];
  const [row] = checkPreset(map(floor, slope, ...barrier(1, 1.8, 3), ...barrier(2, 0, 0.3),
    ...barrier(3, 0.95, 1)), [location(point(0, 0, 0))]);
  near(row.records[0].walks[0].referenceM, 2.7);
  near(row.records[0].walks[0].contactM, 2.7);
  assert.equal(row.records[0].supportGapM, 0);
  const [onlyFloor] = checkPreset(map(floor, slope), [location(point(0, 0, 0))]);
  assert.equal(onlyFloor.records[0].walks[0].referenceM, null);
  assert.equal(onlyFloor.records[0].walks[0].contactM, null);
});

test('a disc touching the very tip of a wall tangentially can continue its slide', () => {
  const end = map([0.3, 0, 0, 0.3, 2, 0, 0.6, 2, 0]);
  const p = point(0, 0, -0.07);
  const { edges } = reference(end, p);
  assert.ok(edges.length);
  assert.equal(move(p, 0, 0.15, edges), null);
  near(p.z, 0.08);
  const q = point(0.01, 0, -0.1);
  const t = move(q, 0, 0.15, edges);
  near(t, (0.1 - Math.sqrt(0.3 ** 2 - 0.29 ** 2)) / 0.15);
});

test('only supported starts enable bounded guidance; report the cap and preserve the hard result', () => {
  const slope = [-10, -5, -10, 0, 5, 10, 10, -5, -10];
  const rows = checkPreset(map(slope, ...barrier(5.3)), [location(point(0, 0.3, 0), point(0, 1.1, 0))]);
  const [good, high] = rows[0].records;
  assert.equal(good.startable, true);
  near(good.supportGapM, 0.3);
  near(good.walks[0].boundedZ, 5);
  near(good.walks[0].boundedErrorM, 0);
  assert.equal(high.startable, false);
  near(high.walks[0].z, 5);
  near(high.walks[0].boundedZ, 6);
  assert.equal(high.walks[0].boundedContact, false);
  const s = summarize(rows);
  assert.deepEqual([s.startable, s.startableDisagreements, s.boundedBetter], [1, 0, 1]);
  near(s.peakAdjustmentM, 1);
});

test('retain original source order, yaw and duplicate disabled starts; only missing yaw gets cardinal probes', () => {
  const p = point(0, 0, 0, null);
  const rows = checkPreset(map(floor), [{ ...location(p, p, point(0, 0, 0, 0)), enabled: false }]);
  assert.equal(rows[0].enabled, false);
  assert.deepEqual(rows[0].records.map(r => [r.index, r.yaw, r.walks.map(w => w.yaw)]), [
    [0, null, [0, 90, 180, 270]], [1, null, [0, 90, 180, 270]], [2, 0, [0]],
  ]);
  const s = summarize(rows);
  assert.deepEqual([s.records, s.distinctXYZ, s.missingYaw, s.scoredWalks, s.bothClear], [3, 1, 2, 9, 9]);
  assert.equal(s.firstContactErrorM.mean, null);
});

test('unsupported, overlapping and empty starts are diagnostic only; missing data never creates a walk', () => {
  const rows = [
    ...checkPreset(map(...barrier(3)), [location(point(0, 0, 0))]),
    ...checkPreset(map(floor, ...barrier(0.1)), [location(point(0, 0, 0))]),
    ...checkPreset(map(), [location(point(1, 0, 0), point(1, null, 0, null))]),
    ...checkPreset(null, [location(point(0, 0, 0))]),
  ];
  assert.deepEqual(rows.flatMap(r => r.records.map(p => p.status)),
    ['unsupported', 'overlap', 'noNearby', 'missingHeight', 'missingGeometry']);
  const s = summarize(rows);
  assert.deepEqual([s.walks, s.scoredWalks, s.groundSupport, s.referenceOverlap, s.trackerOverlap], [3, 0, 1, 1, 1]);
  assert.equal(s.errorM.mean, null);
  near(rows[1].records[0].referenceClearanceM, -0.2);
  const [offsets] = checkPreset(map(floor), [location(point(0, 3.2, 0), point(0, -0.6, 0), point(0, 5, 0))]);
  assert.deepEqual(offsets.records.map(r => [r.supportGapM, r.nearestFloorGapM]), [[null, 3.2], [null, -0.6], [null, null]]);
});

test('borrow base coordinates only on an available event preset with no published player records', () => {
  const meta = { 'factory-event': { status: 'exported' }, 'laboratory-event': { status: 'failed' } };
  const base = location(point(1, 0, 0));
  const event = { ...base, id: 'event', preset: 'factory-event' };
  const missing = tasks([base], meta).find(t => t.preset === event.preset);
  assert.equal(missing.locations[0].borrowedFrom, 'factory');
  const known = tasks([base, event], meta).find(t => t.preset === event.preset);
  assert.deepEqual(known.locations, [event]);
  assert.equal(tasks([{ ...base, preset: 'the-lab' }], meta).find(t => t.preset === 'laboratory-event').locations.length, 0);
});

test('parallel and serial reports agree on indexed partial, absent, failed and borrowed presets', async t => {
  const lab = path.resolve(__dirname, '../dist/lab');
  fs.mkdirSync(lab, { recursive: true });
  const root = fs.mkdtempSync(path.join(lab, 'real-spawn-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.mkdirSync(path.join(root, 'maps'));
  const bytes = Buffer.alloc(64);
  bytes.write('TGEO');
  let at = 4;
  for (const n of [1, 3, 1]) at = bytes.writeUInt32LE(n, at);
  for (const n of floor) at = bytes.writeFloatLE(n, at);
  for (const n of [0, 1, 2]) at = bytes.writeUInt32LE(n, at);
  const maps = { factory: { status: 'partial', triangles: 1, vertices: 3 },
    'factory-event': { status: 'exported', triangles: 1, vertices: 3 },
    arena: { status: 'failed' }, woods: { status: 'exported', triangles: 1, vertices: 3 } };
  fs.writeFileSync(path.join(root, 'manifest.json'), JSON.stringify({ format: 'TGEO', version: 1, maps }));
  for (const preset of ['factory', 'factory-event']) {
    fs.writeFileSync(path.join(root, 'maps', preset + '.bin'), bytes);
    buildIndex(root, preset);
  }
  const base = location(point(0, 0, 0, 20));
  const data = { sources: { spt: {} }, locations: [base, { ...base, id: 'woods', preset: 'woods' }] };
  const result = await check(data, root, 2);
  assert.deepEqual(result, await check(data, root, 1));
  assert.equal(result.published.byPreset.find(p => p.preset === 'factory').status, 'partial');
  assert.equal(result.published.byPreset.find(p => p.preset === 'arena').records, 0);
  assert.equal(result.published.byPreset.find(p => p.preset === 'woods').missingIndex, true);
  assert.equal(result.published.totals.missingGeometry, 1);
  assert.equal(result.published.totals.records, 2);
  assert.equal(result.borrowed.totals.records, 1);
  assert.equal(result.borrowed.locations[0].borrowedFrom, 'factory');
  await assert.rejects(check(data, root, 9), /jobs/);
  for (const source of ['scene', 'scene-coop']) {
    data.locations.push({ ...base, id: 'factory-event', source, preset: 'factory-event' });
  }
  const real = await check(data, root, 1);
  assert.equal(real.borrowed.totals.records, 0);
  assert.equal(real.published.totals.records, 2);
  assert.equal(real.scene.byPreset[0].scoredWalks, 1);
  assert.equal(real['scene-coop'].locations[0].totals.scoredWalks, 1);
  maps.factory.triangles++;
  fs.writeFileSync(path.join(root, 'manifest.json'), JSON.stringify({ format: 'TGEO', version: 1, maps }));
  await assert.rejects(check(data, root, 2), /counts differ/);
});
