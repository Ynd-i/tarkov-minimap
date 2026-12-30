'use strict';

// Group-only evidence for old Scav starts without a zone name. The group is
// compared as a set. No member of its ambiguous remainder gets a new pose.
const { MODES } = require('../../src/data');
const { validSpawnId } = require('./spt-data');

const distance = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const horizontal = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
const clear = p => p.status === 'scored' && p.startable === true && p.referenceStartable === true;
const unresolved = p => p.status === 'overlap' && p.review === 'unresolved';
const unique = rows => rows.length === 1 ? rows[0] : null;
const roles = new Map([[3, ['player', 'bot']], [65, ['player', 'botpmc']]]);
const markerFields = ['zone', 'spawnId', 'level', 'pathId', 'x', 'y', 'z', 'yaw', 'radius', 'delay', 'categoryMask'];

function validRows(rows) {
  if (!Array.isArray(rows) || !rows.length) return false;
  for (const [i, p] of rows.entries()) {
    if (p?.index !== i || ![p.x, p.y, p.z].every(Number.isFinite)) return false;
  }
  return new Set(rows.map(p => [p.x, p.y, p.z].join(','))).size === rows.length;
}

function distinctIds(rows) {
  return rows.every(r => validSpawnId(r.spawnId)) &&
    new Set(rows.map(r => r.spawnId.toLowerCase())).size === rows.length;
}

function categories(list, mask) {
  const expected = roles.get(mask);
  return expected && Array.isArray(list) && list.length === expected.length &&
    expected.every(role => list.some(s => typeof s === 'string' && s.toLowerCase() === role));
}

function sameTrigger(a, m) {
  return categories(a.scav?.categories, m.categoryMask) && Number.isFinite(a.scav.radius) &&
    a.scav.radius > 0 && Math.abs(a.scav.radius - m.radius) <= 0.001 && a.scav.delay === m.delay;
}

// Only use a nearest point to identify a group. Ties cannot identify it.
function nearest(a, rows) {
  let best = Infinity, hit = null;
  for (const b of rows) {
    const d = distance(a, b);
    if (d < best) { best = d; hit = b; }
    else if (d === best) hit = null;
  }
  return hit;
}

function gap(inside, outside, metric) {
  let diameter = 0, separation = Infinity;
  for (const a of inside) {
    for (const b of inside) diameter = Math.max(diameter, metric(a, b));
    for (const b of outside) separation = Math.min(separation, metric(a, b));
  }
  return { diameter, separation };
}

// Can the whole group be connected before any edge reaches an outsider?
function isolated(rows, outside) {
  const { separation } = gap(rows, outside, distance);
  if (!Number.isFinite(separation)) return false;
  const reached = new Set([rows[0]]);
  for (const a of reached) {
    for (const b of rows) if (distance(a, b) < separation) reached.add(b);
  }
  return reached.size === rows.length;
}

function compare(location, prior, markers, installed, feeds, sourceCounts) {
  const old = location.records;
  if (!prior.every(p => p.coreSize === prior.length && p.zoneName === '' && p.scav && Number.isFinite(p.yaw) &&
      (clear(p) || unresolved(p)))) return null;
  const zone = nearest(prior[0], feeds[0].records)?.zoneName;
  if (typeof zone !== 'string' || !zone.trim() || validSpawnId(zone)) return null;
  const current = markers.filter(m => m.zone === zone);
  if (current.length !== prior.length || !current.every(m => clear(m) && Number.isFinite(m.yaw) &&
      Number.isFinite(m.radius) && m.radius > 0 && Number.isFinite(m.delay) && m.delay >= 0)) return null;
  const ids = new Set([...prior, ...current].map(r => r.spawnId.toLowerCase()));
  if (ids.size !== prior.length + current.length ||
      [...old, ...installed].filter(r => ids.has(r.spawnId.toLowerCase())).length !== ids.size) return null;

  const outside = [...old.filter(p => !prior.includes(p)), ...installed.filter(p => !current.includes(p))];
  const published = [];
  const members = current.map(({ index, level, pathId, spawnId }) =>
    ({ markerIndex: index, level, pathId, spawnId, feedIndices: {} }));
  for (const { source, records } of feeds) {
    const group = records.filter(r => r.zoneName === zone);
    if (group.length !== current.length || records.some(r => typeof r.zoneName !== 'string' ||
        !r.zoneName.trim() || ids.has(r.zoneName.toLowerCase())) ||
        !prior.every(a => group.includes(nearest(a, records))) ||
        !group.every(b => prior.includes(nearest(b, old)))) return null;
    outside.push(...records.filter(r => r.zoneName !== zone));
    for (const [i, m] of current.entries()) {
      const row = unique(records.filter(r => distance(r, m) <= 0.001));
      if (!row || row.zoneName !== zone || !clear(row) || !Array.isArray(row.sides) ||
          (row.spawnId !== undefined && row.spawnId !== m.spawnId) ||
          row.sides.length !== 1 || row.sides[0] !== 'scav' || !categories(row.categories, m.categoryMask) ||
          unique(installed.filter(p => distance(p, row) <= 0.001)) !== m) return null;
      if (published[i] && distance(row, published[i]) !== 0) return null;
      published[i] = row;
      members[i].feedIndices[source] = row.index;
    }
  }
  if (!isolated([...prior, ...current, ...published], outside)) return null;

  // Retain the same 1 m and yaw tests as the point-level zone comparison
  // for every anchor. An ambiguous set must have a majority of controls.
  const anchors = [], before = [];
  for (const a of prior) {
    const near = current.filter(m => distance(a, m) <= 1);
    if (!near.length) { before.push(a); continue; }
    const m = unique(near);
    if (!m || !clear(a) || unique(old.filter(r => distance(r, m) <= 1)) !== a || !sameTrigger(a, m)) return null;
    const turn = a.yaw - m.yaw;
    if (!(Math.abs(turn - Math.round(turn / 360) * 360) <= 0.001)) return null;
    anchors.push({ priorIndex: a.index, markerIndex: m.index, distanceM: distance(a, m) });
  }
  const after = current.filter(m => !prior.some(a => distance(a, m) <= 1));
  if (before.length < 2 || before.length !== after.length || anchors.length <= before.length ||
      !before.every(a => after.every(m => m.categoryMask === 3 && sameTrigger(a, m)))) return null;

  // Every internal distance must be smaller than every external one, also
  // in plan view. This includes the anchors as outsiders to the remainder.
  const block = [...before, ...after];
  outside.push(...prior.filter(p => !before.includes(p)));
  for (const [i, m] of current.entries()) {
    if (after.includes(m)) block.push(published[i]);
    else outside.push(m, published[i]);
  }
  const space = gap(block, outside, distance), plan = gap(block, outside, horizontal);
  if (!(space.diameter < space.separation && plan.diameter < plan.separation)) return null;
  const { preset, id, scene } = location;
  return { preset, id, scene, zone, priorCore: prior[0].core, priorIndices: prior.map(p => p.index),
    unresolvedIndices: before.filter(unresolved).map(p => p.index), residualIndices: before.map(p => p.index),
    anchors, members, residualMarkerIndices: after.map(m => m.index), sourceCounts,
    diameterM: space.diameter, nearestOutsideM: space.separation,
    horizontalDiameterM: plan.diameter, horizontalNearestOutsideM: plan.separation };
}

function archiveClusters(locations) {
  if (!Array.isArray(locations)) return [];
  const results = [];
  for (const l of locations) {
    if (l?.source !== 'spt' || l.enabled !== true || !l.preset || !l.scene || typeof l.id !== 'string' || !l.id ||
        !validRows(l.records) || !l.records.every(p => Number.isSafeInteger(p.core) && p.core >= 0) ||
        !distinctIds(l.records) || !Array.isArray(l.zoneMarkers) || !validRows(l.checkedZoneMarkers)) continue;
    const markers = l.checkedZoneMarkers;
    if (markers.length !== l.zoneMarkers.length ||
        markers.some((m, i) => markerFields.some(k => m[k] !== l.zoneMarkers[i]?.[k]))) continue;
    const direct = source => unique(locations.filter(p => p?.preset === l.preset && p.source === source));
    const feeds = MODES.map(direct), scene = [direct('scene'), direct('scene-coop')];
    if (direct('spt') !== l || [l, ...feeds, ...scene].some(p => !p || p.borrowedFrom || p.scene !== l.scene ||
        !validRows(p.records)) || scene.some(p => p.id !== l.preset || p.missingScenes !== 0) ||
        feeds.some(p => typeof p.id !== 'string' || p.id.toLowerCase() !== l.id.toLowerCase())) continue;
    const installed = [...markers, ...scene.flatMap(p => p.records)];
    if (!distinctIds(installed) || installed.some(p => !Number.isSafeInteger(p.level) || p.level < 0 ||
        typeof p.pathId !== 'string' || !/^-?[1-9]\d*$/.test(p.pathId)) ||
        new Set(installed.map(p => p.level + '/' + p.pathId)).size !== installed.length) continue;
    const sourceCounts = Object.fromEntries([l, ...feeds, ...scene].map(p => [p.source, p.records.length]));
    sourceCounts.zoneMarkers = markers.length;
    for (const core of new Set(l.records.filter(unresolved).map(p => p.core))) {
      if (!core) continue;
      const result = compare(l, l.records.filter(p => p.core === core), markers, installed, feeds, sourceCounts);
      if (result) results.push(result);
    }
  }
  return results;
}

module.exports = { archiveClusters };
