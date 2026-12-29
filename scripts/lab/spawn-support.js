'use strict';

// Secondary checks only. An authoring marker can be above the ground or
// predate a terrain edit. Never move a live fix or change the source result.
const { MODES } = require('../../src/data');
const { HALF_WIDTH: R } = require('../../src/collisions');
const { validSpawnId } = require('./spt-data');

function terrainRanges(meta) {
  if (meta?.status !== 'exported' || !meta.terrain_ranges) return [];
  const ranges = meta.terrain_ranges;
  let end = 0;
  if (!Array.isArray(ranges) || !Number.isSafeInteger(meta.counts?.TerrainCollider) ||
      ranges.length > meta.counts.TerrainCollider || !Number.isSafeInteger(meta.triangles)) return [];
  for (const range of ranges) {
    if (!Array.isArray(range) || range.length !== 2 || !range.every(Number.isSafeInteger) ||
        range[0] < end || range[0] >= range[1] || range[1] > meta.triangles) return [];
    end = range[1];
  }
  return ranges;
}

// Clip the projection to a square enclosing the entire player disc. A
// heightfield has disjoint projected cells, so their clipped areas add up
// to the square's area exactly when no part of the footprint is missing.
function footprint(points) {
  for (const axis of [0, 1]) for (const side of [-1, 1]) {
    if (!points.length) return points;
    const clipped = [];
    let a = points.at(-1);
    for (const b of points) {
      if ((a[axis] * side <= R) !== (b[axis] * side <= R)) {
        const t = (side * R - a[axis]) / (b[axis] - a[axis]);
        clipped.push(a.map((value, i) => value + t * (b[i] - value)));
      }
      if (b[axis] * side <= R) clipped.push(b);
      a = b;
    }
    points = clipped;
  }
  return points;
}

function projectedArea(points) {
  let area = 0, a = points.at(-1);
  for (const b of points) {
    area += a[0] * b[1] - a[1] * b[0];
    a = b;
  }
  return Math.abs(area) / 2;
}

// Only an identified, upward-facing terrain surface at the same X/Z can
// back a projection. Reject even possible competing floors or obstructions
// along the vertical path. Require open sky, too. The top of a tall solid
// containing the marker can sit far above the standing band.
function terrainHeight(index, { x, y, z, nearestFloorGapM: gap }, ranges) {
  if (!ranges.length || !Number.isFinite(gap) || gap <= 1 || gap > 4) return null;
  const low = y - gap - 0.25;
  let terrain = null, height = null, area = 0, blocked = false;
  index.queryFaces(x, z, R, (id, ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (blocked || Math.max(ay, by, cy) < low) return;
    // Broad-phase bounds for long, diagonal borders can cover open ground.
    // Keep zero-area projections here, as a vertical wall has no X/Z area.
    const points = footprint([[ax - x, az - z, ay], [bx - x, bz - z, by], [cx - x, cz - z, cy]]);
    if (!points.length || points.every(p => p[2] < low)) return;
    const owner = ranges.find(([start, end]) => id >= start && id < end);
    if (!owner || (terrain && owner !== terrain)) { blocked = true; return; }
    terrain = owner;
    const ux = bx - ax, uy = by - ay, uz = bz - az, vx = cx - ax, vy = cy - ay, vz = cz - az;
    const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
    if (ny <= 0 || ny * ny < nx * nx + nz * nz) { blocked = true; return; }
    area += projectedArea(points);
    const u = ((z - az) * vx - (x - ax) * vz) / ny;
    const v = ((x - ax) * uz - (z - az) * ux) / ny;
    if (Math.min(u, v, 1 - u - v) < -1e-8) return;
    height = ay + u * uy + v * vy;
    if (Math.abs(y - height - gap) > 1e-5) blocked = true;
  });
  return blocked || Math.abs(area - 4 * R * R) > 1e-7 ? null : height;
}

// The three feeds can share a database. Agreement verifies which pose
// they currently publish, not three independent in-game observations.
function published(locations, location, matchesPoint) {
  const matches = [];
  for (const mode of MODES) {
    const same = locations.filter(l => l.source === mode && !l.borrowedFrom && l.preset === location.preset &&
      l.id.toLowerCase() === location.id.toLowerCase()).flatMap(l => l.records.filter(matchesPoint));
    if (same.length !== 1 || same[0].status !== 'scored' || !same[0].startable) return null;
    matches.push(same[0]);
  }
  const { x, y, z } = matches[0];
  if (!matches.every(m => m.x === x && m.y === y && m.z === z)) return null;
  return { x, y, z, feedIndices: Object.fromEntries(MODES.map((m, i) => [m, matches[i].index])) };
}

// A moved start requires the same stable ID in this layout's installed
// scene and all current modes. A nearest neighbour is never a substitute.
function currentMarker(locations, location, p) {
  if (!validSpawnId(p.spawnId)) return null;
  const id = p.spawnId.toLowerCase();
  const legacy = locations.filter(l => l.source === 'spt' && !l.borrowedFrom && l.preset === location.preset)
    .flatMap(l => l.records.filter(r => r.spawnId?.toLowerCase() === id));
  if (legacy.length !== 1) return null;
  const markers = locations.filter(l => l.source === 'scene' && !l.borrowedFrom && l.preset === location.preset)
    .flatMap(l => l.records.filter(r => r.spawnId?.toLowerCase() === id));
  if (markers.length !== 1 || markers[0].status !== 'scored' || !markers[0].startable ||
      !Number.isFinite(markers[0].yaw)) return null;
  const scene = markers[0];
  const point = published(locations, location, r => typeof r.zoneName === 'string' && r.zoneName.toLowerCase() === id);
  if (!point || Math.hypot(point.x - scene.x, point.y - scene.y, point.z - scene.z) > 0.001) return null;
  return { ...point, yaw: scene.yaw, basis: 'currentMarker', spawnId: id, markerIndex: scene.index };
}

const separation = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const scavRoles = new Map([[3, ['Player', 'Bot']], [7, ['Player', 'Bot', 'Boss']],
  [65, ['Player', 'BotPmc']], [259, ['Player', 'Bot']]]);

function sameTrigger(old, marker, roles) {
  const data = old.scav;
  const rotation = old.yaw - marker.yaw;
  return roles && Array.isArray(data?.categories) && data.categories.length === roles.length &&
    roles.every(role => data.categories.includes(role)) &&
    Number.isFinite(data.radius) && Math.abs(data.radius - marker.radius) <= 0.001 &&
    Number.isFinite(data.delay) && data.delay === marker.delay &&
    Math.abs(rotation - 360 * Math.round(rotation / 360)) <= 0.001;
}

// Some Scav IDs changed between builds. Test a current pose only if the
// *whole named zone* can be paired without choosing among neighbours. This
// is weaker evidence than a stable ID and never replaces an original row.
function zonePose(locations, location, records, markers, p) {
  const zone = p.zoneName;
  if (!Array.isArray(markers) || !p.scav || typeof zone !== 'string' || !zone.trim()) return null;
  const prior = records.filter(r => r.zoneName === zone);
  const current = markers.filter(m => m.zone === zone);
  if (prior.length < 3 || current.length !== prior.length) return null;
  const feeds = [];
  for (const mode of MODES) {
    const matches = locations.filter(l => l.source === mode && !l.borrowedFrom &&
      l.preset === location.preset && l.id.toLowerCase() === location.id.toLowerCase());
    if (matches.length !== 1) return null;
    const rows = matches[0].records.filter(r => r.zoneName === zone);
    if (rows.length !== prior.length) return null;
    feeds.push(rows);
  }
  const used = new Set(), before = new Set();
  let candidate;
  for (const old of prior) {
    // The trigger radius is metadata only. Require exactly one match in
    // a fixed one-metre neighbourhood in both directions.
    const choices = current.filter(m => separation(old, m) <= 1);
    if (choices.length !== 1) return null;
    const m = choices[0], roles = scavRoles.get(m.categoryMask);
    if (!sameTrigger(old, m, roles) || !validSpawnId(m.spawnId) || !validSpawnId(old.spawnId) ||
        prior.filter(r => separation(r, m) <= 1).length !== 1 || used.has(m.spawnId) || before.has(old.spawnId)) return null;
    // Never override a contradictory stable ID, including one in a
    // different zone on this same layout.
    if (old.spawnId !== m.spawnId && (records.some(r => r.spawnId === m.spawnId) ||
        markers.some(r => r.spawnId === old.spawnId))) return null;
    before.add(old.spawnId);
    used.add(m.spawnId);
    const rows = feeds.map(feed => feed.filter(r => separation(m, r) <= 0.001));
    if (rows.some(matches => matches.length !== 1)) return null;
    const [point] = rows[0];
    for (const [r] of rows) {
      if (r.x !== point.x || r.y !== point.y || r.z !== point.z || !Array.isArray(r.sides) || r.sides.length !== 1 ||
          r.sides[0] !== 'scav' || !Array.isArray(r.categories) ||
          !roles.every(role => r.categories.includes(role.toLowerCase())) ||
          current.filter(n => separation(n, r) <= 0.001).length !== 1 ||
          r.status !== 'scored' || !r.startable || !r.referenceStartable) return null;
    }
    if (old === p && m.categoryMask === 3) {
      candidate = { x: point.x, y: point.y, z: point.z, yaw: m.yaw, basis: 'zonePose', zoneName: zone,
        zoneSize: prior.length, spawnId: m.spawnId, previousId: old.spawnId, level: m.level, pathId: m.pathId,
        feedIndices: Object.fromEntries(MODES.map((mode, i) => [mode, rows[i][0].index])) };
    }
  }
  return candidate ?? null;
}

function retryCandidates(index, locations, ranges) {
  const candidates = [];
  for (const { records, zoneMarkers, ...location } of locations) {
    if (location.borrowedFrom) continue;
    const spawns = [];
    for (const p of records) {
      if (!['overlap', 'unsupported', 'noNearby'].includes(p.status)) continue;
      let proposal = location.source === 'spt' ? currentMarker(locations, location, p) : null;
      if (!proposal && location.source === 'spt' && p.status === 'overlap') {
        proposal = zonePose(locations, location, records, zoneMarkers, p);
      }
      if (!proposal && p.status === 'overlap') continue;
      if (!proposal && location.source === 'spt') {
        const same = published(locations, location, r => r.x === p.x && r.z === p.z);
        if (same && Math.abs(same.y - p.y) <= 1) proposal = { ...same, basis: 'publishedHeight' };
      }
      if (!proposal) {
        const y = terrainHeight(index, p, ranges);
        if (y === null) continue;
        proposal = { y, basis: 'aboveTerrain' };
      }
      spawns.push({ x: p.x, z: p.z, yaw: p.yaw, sourceIndex: p.index,
        reported: { x: p.x, y: p.y, z: p.z, yaw: p.yaw, status: p.status }, ...proposal });
    }
    if (spawns.length) candidates.push({ ...location, spawns });
  }
  return candidates;
}

module.exports = { terrainRanges, retryCandidates };
