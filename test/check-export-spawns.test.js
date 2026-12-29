'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { buildIndex } = require('../scripts/lab/index-tgeo');
const { checkPreset, summarize, reviewFlags, layoutComparisons, tasks, check, reference, move } = require('../scripts/lab/check-export-spawns');
const { retryCandidates, terrainRanges } = require('../scripts/lab/spawn-support');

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

test('only the independently supported suffix of a clear departure gets a second comparison', () => {
  const index = map(floor, ...barrier(0.1), ...barrier(-5));
  const rows = checkPreset(index, [location(point(0, 0, 0, 180), point(0, 0, 0, 0))]);
  const [outward, inward] = rows[0].records;
  assert.equal(outward.status, 'overlap');
  assert.equal(outward.startable, false);
  assert.equal(outward.pending, true);
  const release = outward.walks[0].departure;
  assert.equal(release.atMs, 100);
  near(release.z, -0.3);
  near(release.clearanceM, 0.1);
  near(release.baselineM, 1.3);
  near(release.boundedErrorM, 0);
  assert.equal(inward.walks[0].departure, undefined);
  assert.ok(inward.clearDirections.some(d => d.yaw === 180));
  assert.ok(inward.clearDirections.every(d => d.yaw % 5 === 0 && d.yaw > 90 && d.yaw < 270));
  assert.deepEqual(inward.clearDirections, outward.clearDirections);
  const s = summarize(rows);
  assert.deepEqual([s.scoredWalks, s.overlap], [0, 2]);
});

test('terrain retries require tagged, continuous open ground and never raise buried markers', () => {
  const left = [-1,0,-1, -1,0,1, 1,0,-1], right = [1,0,-1, -1,0,1, 1,0,1];
  const info = { status: 'exported', triangles: 3, counts: { TerrainCollider: 1 }, terrain_ranges: [[0, 2]] };
  const ranges = terrainRanges(info);
  assert.deepEqual(ranges, [[0, 2]]);
  for (const meta of [{ ...info, status: 'partial' }, { ...info, counts: {} }, { ...info, triangles: 1 },
    { ...info, terrain_ranges: [[-1, 2]] }, { ...info, terrain_ranges: [[0, 2], [1, 3]], counts: { TerrainCollider: 2 } }]) {
    assert.deepEqual(terrainRanges(meta), []);
  }
  const source = checkPreset(map(left, right), [
    location(point(0, 0, 0), point(0, 2, 0, null), point(0, -0.5, 0), point(0, 6, 0)),
  ]);
  const before = structuredClone(source);
  const tryFaces = (...faces) => retryCandidates({
    queryFaces(x, z, radius, visit) { faces.forEach((face, id) => visit(id, ...face)); },
  }, source, ranges);
  const candidates = tryFaces(left, right);
  assert.deepEqual(candidates[0].spawns.map(s => [s.sourceIndex, s.reported.y, s.y, s.basis]), [
    [1, 2, 0, 'aboveTerrain'],
  ]);
  const retry = summarize(checkPreset(map(left, right), candidates));
  assert.deepEqual([retry.scored, retry.scoredWalks], [1, 4]);
  assert.equal(tryFaces(left).length, 0);
  assert.equal(tryFaces(left, right, ...barrier(0.1)).length, 0);
  assert.equal(tryFaces(left, right, [-2,50,-2, 0,50,2, 2,50,-2]).length, 0);
  // The bounding box of a distant diagonal intersects the query window.
  assert.equal(tryFaces(left, right, [-5,0,3, 3,0,-5, 3,5,-5]).length, 1);
  assert.equal(tryFaces(left, [1,0,-1, 1,0,1, -1,0,1]).length, 0);
  assert.deepEqual(source, before);
});

test('legacy height retries need an unambiguous exact X/Z match in every current mode', () => {
  const index = map(floor);
  const base = location(point(1, -0.5, 0, 27));
  const feeds = ['regular', 'pve', 'pvp-season'].map(source =>
    ({ ...location(point(1, 0.1, 0, null)), source, id: base.id.toUpperCase() }));
  const rows = checkPreset(index, [base, ...feeds]);
  const retry = retryCandidates(index, rows, []);
  assert.deepEqual(retry[0].spawns, [{ x: 1, z: 0, yaw: 27, y: 0.1, sourceIndex: 0,
    reported: { x: 1, y: -0.5, z: 0, yaw: 27, status: 'unsupported' },
    basis: 'publishedHeight', feedIndices: { regular: 0, pve: 0, 'pvp-season': 0 } }]);
  assert.deepEqual(retryCandidates(index, rows.slice(0, 3), []), []);
  for (const change of [{ x: 1.00001 }, { y: 0.11 }, { startable: false }, { status: 'overlap' }]) {
    const changed = structuredClone(rows);
    Object.assign(changed[1].records[0], change);
    assert.deepEqual(retryCandidates(index, changed, []), []);
  }
  assert.deepEqual(retryCandidates(index, [...rows, rows[1]], []), []);
});

test('moved markers require a unique same-layout identity in the scene and every published mode', () => {
  const spawnId = 'c0dec0de-1234-4321-8000-0123456789ab';
  const index = map(floor, ...barrier(0.1));
  const base = location({ ...point(0, 0, 0), spawnId });
  const current = point(0, 0.05, 8, 177);
  const marker = { ...location({ ...current, spawnId }), source: 'scene' };
  const feeds = ['regular', 'pve', 'pvp-season'].map(source => ({
    ...location({ ...current, z: 8.00001, yaw: null, zoneName: spawnId.toUpperCase() }), source,
  }));
  const original = checkPreset(index, [base, marker, ...feeds]);
  const [p] = retryCandidates(index, original, [])[0].spawns;
  assert.deepEqual([p.basis, p.sourceIndex, p.markerIndex, p.yaw, p.z], ['currentMarker', 0, 0, 177, 8.00001]);
  assert.equal(p.reported.status, 'overlap');
  assert.equal(original[0].records[0].z, 0);
  const retries = checkPreset(index, retryCandidates(index, original, []));
  assert.ok(original[0].records[0].clearDirections.length);
  assert.deepEqual(reviewFlags(original, retries), { flagged: 1, currentMarker: 1, zonePose: 0, publishedHeight: 0,
    aboveTerrain: 0, capsuleSupport: 0, originalDeparture: 0, alternateOnly: 0, unresolved: 0 });
  assert.equal(original[0].records[0].review, 'currentMarker');
  retries[0].records[0].startable = false;
  assert.equal(reviewFlags(original, retries).alternateOnly, 1);
  assert.equal(original[0].records[0].status, 'overlap');
  for (const change of [r => r.splice(1, 1), r => r.push(r[1]), r => r.push(r[0]), r => { r[1].source = 'scene-coop'; },
    r => { r[1].preset = 'factory-night'; }, r => { r[1].records[0].x += 0.1; },
    r => { r[2].records[0].zoneName = 'nearby'; }, r => { r[2].records[0].x += 0.01; },
    r => { r[3].borrowedFrom = 'factory'; }, r => { delete r[0].records[0].spawnId; }]) {
    const changed = structuredClone(original);
    change(changed);
    assert.deepEqual(retryCandidates(index, changed, []), []);
  }
});

function matchingZone() {
  const guid = n => '80000000-3111-4111-8111-00000000000' + n;
  const index = map(floor, ...barrier(0.1));
  const prior = [point(0, 0, 0, 359.9999), point(-4, 0, 3, 10), point(4, 0, 3, 20)].map((p, i) => ({
    ...p, spawnId: guid(i), zoneName: 'Camp', scav: { radius: 80, delay: 3, categories: ['Player', i === 1 ? 'BotPmc' : 'Bot'] },
  }));
  const zoneMarkers = prior.map(({ x, y, z, yaw }, i) => ({ x, y, z: i ? z : -0.5, yaw: i ? yaw : 0,
    level: 2, pathId: String(10 + i), categoryMask: [3, 65, 259][i], zone: 'Camp', spawnId: guid(5 + i), radius: 80, delay: 3 }));
  const feeds = ['regular', 'pve', 'pvp-season'].map((source, mode) => ({
    ...location(...zoneMarkers.map(({ x, y, z }, i) => ({
      ...point(x, y, z + 0.00001, null), zoneName: 'Camp', sides: ['scav'],
      categories: ['player', i === 1 ? 'botpmc' : 'bot', ...(mode === 2 ? ['boss'] : [])],
    }))), source,
  }));
  return { index, rows: checkPreset(index, [{ ...location(...prior), zoneMarkers }, ...feeds]) };
}

test('a corroborated zone retry preserves the archived pose and both IDs without assuming identity', () => {
  const { index, rows } = matchingZone();
  const snapshot = structuredClone(rows);
  const candidates = retryCandidates(index, rows, []);
  assert.deepEqual(rows, snapshot);
  assert.equal(candidates.length, 1);
  const [p] = candidates[0].spawns;
  assert.equal(candidates[0].spawns.length, 1);
  assert.deepEqual([p.basis, p.zoneName, p.zoneSize, p.yaw, p.z], ['zonePose', 'Camp', 3, 0, -0.49999]);
  assert.equal(p.previousId, rows[0].records[0].spawnId);
  assert.equal(p.spawnId, rows[0].zoneMarkers[0].spawnId);
  assert.deepEqual(p.feedIndices, { regular: 0, pve: 0, 'pvp-season': 0 });
  const retry = checkPreset(index, candidates);
  assert.equal(reviewFlags(rows, retry).zonePose, 1);
  assert.equal(summarize(rows).unresolved, 0);
  assert.equal(rows[0].records[0].status, 'overlap');
  retry[0].records[0].referenceStartable = false;
  assert.equal(reviewFlags(rows, retry).zonePose, 0);
});

test('ambiguous neighbours, mismatched controls and missing feeds veto the entire Scav zone', () => {
  const { index, rows } = matchingZone();
  const changes = [
    l => { delete l.zoneMarkers; }, l => { l.zoneMarkers.pop(); }, l => { l.records[0].zoneName = ''; },
    l => { l.zoneMarkers[2].zone = 'Other'; }, l => { delete l.records[1].scav; },
    l => { l.zoneMarkers[2].spawnId = l.records[0].spawnId; }, l => { l.zoneMarkers[1].spawnId = l.zoneMarkers[2].spawnId; },
    l => { l.zoneMarkers[0].categoryMask = 259; }, l => { l.zoneMarkers[2].categoryMask = 7; },
    l => { l.zoneMarkers[2].radius += 0.1; }, l => { l.zoneMarkers[1].delay = 9; },
    l => { l.zoneMarkers[1].yaw += 0.02; }, l => { l.zoneMarkers[2].x += 1.01; },
    l => { Object.assign(l.records[1], { x: 0, z: 0.2 }); },
    (_, r) => { r.pop(); }, (_, r) => { r[1].borrowedFrom = 'factory-night'; },
    (_, r) => { r[3].records[1].categories = ['player']; }, (_, r) => { r[3].records[2].sides = ['pmc']; },
    (_, r) => { r[1].records[1].z += 0.0001; }, (_, r) => { r[2].records[0].referenceStartable = false; },
  ];
  for (const change of changes) {
    const copy = structuredClone(rows);
    change(copy[0], copy);
    assert.deepEqual(retryCandidates(index, copy, []), [], String(change));
  }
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

test('only a complete co-op formation can supply other-layout controls, never a new score', () => {
  const roster = (preset, records) => ({ status: 'exported',
    locations: [{ source: 'scene-coop', missingScenes: 0, preset, records }] });
  const a = { ...point(0, 0, 0, 359.9999), index: 0, status: 'noNearby', review: 'unresolved' };
  const b = { ...point(0, 0, 1), index: 1, status: 'scored', startable: true, referenceStartable: true };
  const original = roster('first', [a, b]);
  const copy = roster('other', [{ ...b, index: 0 }, { ...b, z: 0.0001 }]);
  assert.deepEqual(layoutComparisons([original, copy]), [{ source: 'scene-coop', preset: 'first', otherPreset: 'other',
    matched: 2, controls: [{ sourceIndex: 0, otherIndex: 1 }] }]);
  assert.equal(a.review, 'unresolved');
  for (const change of [
    l => { l.missingScenes = 1; }, l => { l.borrowedFrom = 'first'; }, l => { l.source = 'scene'; },
    l => { l.preset = 'first'; }, l => { l.records.shift(); }, l => { l.records[0].y = 1; },
    l => { l.records[0].yaw = 1; }, l => { l.records[0].z = 0; }, l => { l.records[1].referenceStartable = false; },
  ]) {
    const altered = structuredClone(copy);
    change(altered.locations[0]);
    assert.deepEqual(layoutComparisons([original, altered]), []);
  }
  assert.deepEqual(layoutComparisons([original, { ...copy, status: 'partial' }]), []);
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
