'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { archiveClusters } = require('../scripts/lab/archive-cluster');
const { MODES } = require('../src/data');

const id = n => '00000000-1234-4321-8000-' + String(n).padStart(12, '0');
const base = { preset: 'valley', id: 'valley', scene: 'maps/valley.bundle' };
const point = (x, index) => ({ index, x, y: 1, z: 0, yaw: 0, status: 'scored',
  startable: true, referenceStartable: true });

function fixture() {
  const records = [0, 4, 9, 16, 17, 100].map((x, i) => ({
    ...point(x, i), core: i === 5 ? 2 : 8, coreSize: i === 5 ? 1 : 5, zoneName: '', spawnId: id(i),
    scav: { radius: 50, delay: 4, categories: ['Player', i ? 'Bot' : 'BotPmc'] },
  }));
  Object.assign(records[3], { status: 'overlap', review: 'unresolved', startable: false, referenceStartable: false });
  const checkedZoneMarkers = [0.25, 4.25, 9.25, 20, 22].map((x, i) => ({
    ...point(x, i), level: 2, pathId: String(100 + i), zone: 'Meadow', spawnId: id(10 + i),
    categoryMask: i ? 3 : 65, radius: 50, delay: 4, yaw: i === 4 ? 95 : 0,
  }));
  const zoneMarkers = checkedZoneMarkers.map(({ status, startable, referenceStartable, index, ...r }) => r);
  const feeds = MODES.map(source => ({ ...base, source, records: [
    ...zoneMarkers.map(({ x }, i) => ({ ...point(x, i), sides: ['scav'], zoneName: 'Meadow',
      categories: ['player', i ? 'bot' : 'botpmc'], yaw: null })),
    { ...point(100, 5), zoneName: id(20), categories: ['player'], sides: ['pmc'], yaw: null },
  ] }));
  return [{ ...base, source: 'spt', enabled: true, records, zoneMarkers, checkedZoneMarkers }, ...feeds,
    ...['scene', 'scene-coop'].map((source, i) => ({ ...base, source, missingScenes: 0,
      records: [{ ...point(100 + i, 0), spawnId: id(20 + i), level: 3, pathId: String(10 + i) }] }))];
}

test('an isolated residual set has no individual replacements or effect on the input rows', () => {
  const locations = fixture();
  // Each mode can use a different source order.
  locations[1].records.reverse().forEach((p, i) => { p.index = i; });
  const original = structuredClone(locations);
  const results = archiveClusters(locations);
  assert.equal(results.length, 1);
  const [proof] = results;
  assert.equal(proof.zone, 'Meadow');
  assert.equal(proof.priorCore, 8);
  assert.deepEqual(proof.priorIndices, [0, 1, 2, 3, 4]);
  assert.deepEqual(proof.anchors.map(a => a.priorIndex), [0, 1, 2]);
  assert.deepEqual(proof.unresolvedIndices, [3]);
  assert.deepEqual(proof.residualIndices, [3, 4]);
  assert.deepEqual(proof.residualMarkerIndices, [3, 4]);
  assert.equal(proof.diameterM, 6);
  assert.equal(proof.nearestOutsideM, 6.75);
  assert.equal(proof.members.length, 5);
  assert.deepEqual(proof.members[3].feedIndices, { regular: 2, pve: 3, 'pvp-season': 3 });
  assert.ok(proof.members.every(p => !('priorIndex' in p) && !('sourceIndex' in p)));
  assert.deepEqual(locations, original);
});

function rejects(cases) {
  for (const [label, mutate] of Object.entries(cases)) {
    const rows = fixture();
    mutate(rows, rows[0], rows[0].records);
    assert.deepEqual(archiveClusters(rows), [], label);
  }
}

test('requires a complete direct source set with no implicit optional evidence', () => {
  for (const input of [undefined, null, [], {}, [null], [{ source: 'spt' }]]) assert.deepEqual(archiveClusters(input), []);
  rejects({
    missingFeed: rows => rows.splice(1, 1),
    duplicateFeed: rows => rows.push(rows[1]),
    incompleteFeed: rows => rows[2].records.splice(4, 1),
    missingScene: rows => rows.pop(),
    partialScene: rows => { rows.at(-1).missingScenes = 1; },
    wrongSceneId: rows => { rows.at(-1).id = 'other'; },
    borrowedSource: rows => { rows[2].borrowedFrom = 'valley'; },
    wrongScene: rows => { rows[1].scene = 'other'; },
    wrongId: rows => { rows[1].id = 'other'; },
    disabled: (_, l) => { l.enabled = false; },
    absentRawMarkers: (_, l) => { delete l.zoneMarkers; },
    absentChecks: (_, l) => { delete l.checkedZoneMarkers; },
    wrongCheck: (_, l) => { l.checkedZoneMarkers[2].pathId = '123'; },
    sparseCheck: (_, l) => { delete l.checkedZoneMarkers[2]; },
    missingPosition: rows => { rows[1].records[0].y = null; },
    absentCore: (_, l, prior) => { delete prior[5].core; },
    absentRawCount: (_, l, prior) => { delete prior[1].coreSize; },
    nonPlayerMember: (_, l, prior) => prior.slice(0, 5).forEach(p => { p.coreSize++; }),
    absentTrigger: (_, l, prior) => { delete prior[2].scav; },
    noFlag: (_, l, prior) => { prior[3].review = 'zonePose'; },
  });
});

test('rejects conflicting identities, metadata, geometry, and ambiguous controls', () => {
  rejects({
    duplicateOldId: (_, l, prior) => { prior[1].spawnId = prior[2].spawnId; },
    duplicateMarkerId: rows => { rows.at(-1).records[0].spawnId = rows[0].zoneMarkers[2].spawnId; },
    crossBuildId: (_, l, prior) => { prior[3].spawnId = l.zoneMarkers[4].spawnId; },
    contradictoryFeedId: rows => { rows[1].records[5].zoneName = rows[0].records[3].spawnId; },
    suppliedOldId: rows => { rows[2].records[3].spawnId = rows[0].records[3].spawnId; },
    duplicatePosition: rows => { rows[1].records[1].x = rows[1].records[2].x; },
    alteredFeed: rows => { rows[1].records[4].x += 0.0001; },
    extraRole: rows => rows[2].records[3].categories.push('boss'),
    wrongSide: rows => { rows[3].records[2].sides = ['pmc']; },
    wrongDelay: (_, l, prior) => { prior[3].scav.delay++; },
    wrongRadius: (_, l, prior) => { prior[3].scav.radius++; },
    wrongMask: (_, l, prior) => { prior[2].scav.categories = ['Player']; },
    wrongYaw: (_, l, prior) => { prior[0].yaw = 8; },
    blockedFeed: rows => { rows[2].records[3].referenceStartable = false; },
    blockedMarker: (_, l) => { l.checkedZoneMarkers[3].startable = false; },
    unscoredCandidate: (_, l) => { l.checkedZoneMarkers[3].status = 'unsupported'; },
    lostControl: (_, l, prior) => { prior[0].x = 2; },
    duplicateAnchor: (_, l, prior) => { prior[2].x = prior[1].x; },
    tiedNearest: (_, l, prior) => { prior[3].x = 21; },
    distantControl: (rows, l, prior) => {
      prior[0].x -= 200;
      l.zoneMarkers[0].x -= 200;
      l.checkedZoneMarkers[0].x -= 200;
      for (const feed of rows.filter(r => MODES.includes(r.source))) feed.records[0].x -= 200;
    },
    tieWithOutsider: (_, l, prior) => { prior[2].x = 10; },
    horizontalTie: (_, l, prior) => { prior[2].x = 10; prior[2].y += 0.2; },
    interveningCoop: rows => { rows.at(-1).records[0].x = 17; },
    competingCore: (_, l, prior) => { prior[5].x = 19; },
  });
});
