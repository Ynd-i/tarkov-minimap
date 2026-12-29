'use strict';

// Offline comparison only. Both walkers see the same static collision export.
// The reference covers an entire height band and never calls the live solver.
// node scripts/lab/check-export-spawns.js [--root DIR] [--spawns FILE] [--jobs N] [--out FILE] [--json]
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { parseArgs } = require('node:util');
const { Worker, workerData, parentPort } = require('node:worker_threads');
const { MotionModel, KEY } = require('../../src/motion');
const { createGeometry } = require('../../src/map-geometry');
const { startAssist, MAX_ADJUSTMENT } = require('../../src/wall-assist');
const { openIndex } = require('../../src/tgeo-index');
const { readPlayerSpawns } = require('./player-spawns');
const { terrainRanges, retryCandidates } = require('./spawn-support');
const { archiveClusters } = require('./archive-cluster');

const LAB = path.resolve(__dirname, '../../dist/lab');
const R = 0.30, LOW = 0.45, HIGH = 1.65, STEEP = 0.30;
const STEP_MS = 50, DURATION = 2000, SPEED = 3;
const STRIDE = SPEED * STEP_MS / 1000, RANGE = SPEED * DURATION / 1000;
const CARDINALS = [0, 90, 180, 270];
const DIRECTION_STEP = 5;
const EVENTS = { 'factory-event': 'factory', 'laboratory-event': 'the-lab' };
const GROUPS = ['published', 'scene', 'scene-coop', 'borrowed'];
const groupOf = l => l.borrowedFrom ? 'borrowed' : ['scene', 'scene-coop'].includes(l.source) ? l.source : 'published';
const round = n => Math.round(n * 1e5) / 1e5;

// Clip in 3D before projecting. A face with |normal.y| <= .30 spans at
// most .38 m across its slope in this band, narrower than a player's 0.60 m
// diameter. Expanding its projected perimeter therefore covers the interior.
function clip(poly, height, above) {
  const result = [];
  let a = poly.at(-1);
  for (const b of poly) {
    const inside = (b[1] >= height) === above;
    if (inside !== ((a[1] >= height) === above)) {
      const t = (height - a[1]) / (b[1] - a[1]);
      result.push([a[0] + t * (b[0] - a[0]), height, a[2] + t * (b[2] - a[2])]);
    }
    if (inside) result.push(b);
    a = b;
  }
  return result;
}

function reference(index, { x, y, z }) {
  const edges = [];
  let nearby = 0, nearestWall2 = Infinity, support = null, nearestFloor = null;
  index.query(x, z, RANGE + R, (ax, ay, az, bx, by, bz, cx, cy, cz) => {
    const bottom = Math.min(ay, by, cy), top = Math.max(ay, by, cy);
    if (top < y - 4 || bottom > y + 4) return;
    const ux = bx - ax, uy = by - ay, uz = bz - az, vx = cx - ax, vy = cy - ay, vz = cz - az;
    const det = ux * vz - uz * vx, nx = uy * vz - uz * vy, nz = ux * vy - uy * vx;
    const area2 = det ** 2 + nx ** 2 + nz ** 2;
    if (!area2) return;
    if (top >= y - 1 && bottom <= y + HIGH) nearby++;
    // Intersect a vertical line at the spawn with surfaces up to 45 degrees
    // from horizontal. Allow reported starts up to 1 m above or 25 cm below.
    // Never adjust the reported spawn plane to make the check pass.
    if (det * det >= 0.5 * area2) {
      const ab = ux * (z - az) - uz * (x - ax);
      const bc = (cx - bx) * (z - bz) - (cz - bz) * (x - bx);
      const ca = vz * (x - cx) - vx * (z - cz);
      if (det > 0 ? Math.min(ab, bc, ca) >= -1e-8 * det : Math.max(ab, bc, ca) <= -1e-8 * det) {
        const gap = y - ay - (nx * (x - ax) + nz * (z - az)) / det;
        if (Math.abs(gap) <= 4 && (nearestFloor === null || Math.abs(gap) < Math.abs(nearestFloor))) nearestFloor = gap;
        if (gap >= -0.25 && gap <= 1 && (support === null || Math.abs(gap) < Math.abs(support))) support = gap;
      }
    }
    if (det * det > STEEP ** 2 * area2 || top <= y + LOW || bottom >= y + HIGH) return;
    const poly = clip(clip([[ax, ay, az], [bx, by, bz], [cx, cy, cz]], y + LOW, true), y + HIGH, false);
    let a = poly.at(-1);
    for (const b of poly) {
      const dx = b[0] - a[0], dz = b[2] - a[2], len2 = dx * dx + dz * dz;
      if (len2 > 1e-16) {
        const s = Math.max(0, Math.min(1, ((x - a[0]) * dx + (z - a[2]) * dz) / len2));
        const dist2 = (x - a[0] - dx * s) ** 2 + (z - a[2] - dz * s) ** 2;
        if (dist2 <= (R + RANGE) ** 2) {
          nearestWall2 = Math.min(nearestWall2, dist2);
          edges.push({ x: a[0], z: a[2], dx, dz, len2,
            minX: Math.min(a[0], b[0]) - R, maxX: Math.max(a[0], b[0]) + R,
            minZ: Math.min(a[2], b[2]) - R, maxZ: Math.max(a[2], b[2]) + R });
        }
      }
      a = b;
    }
  });
  return { edges, nearby, overlap: nearestWall2 < (R - 1e-8) ** 2, support, nearestFloor,
    clearance: edges.length ? Math.sqrt(nearestWall2) - R : null };
}

function penetrates(x, z, dx, dz, len2) {
  const t = Math.max(0, Math.min(1, (x * dx + z * dz) / len2));
  return (x - t * dx) ** 2 + (z - t * dz) ** 2 < (R - 1e-10) ** 2;
}

// Conservative advancement on convex point-to-segment distance. Each step
// reaches the tangent plane at the nearest point, then recomputes that point.
// This handles rounded ends without using the live analytic sweep equations.
function move(p, dx, dz, edges) {
  let first = null;
  // Give the offline reference more room to resolve complex corners than
  // the live solver. Keep a finite ceiling for pathological contact loops.
  for (let pass = 0; pass < 12 && dx * dx + dz * dz > 1e-16; pass++) {
    let time = 1, nx, nz;
    const speed2 = dx * dx + dz * dz;
    const x0 = Math.min(p.x, p.x + dx), x1 = Math.max(p.x, p.x + dx);
    const z0 = Math.min(p.z, p.z + dz), z1 = Math.max(p.z, p.z + dz);
    for (const e of edges) {
      if (e.maxX < x0 || e.minX > x1 || e.maxZ < z0 || e.minZ > z1) continue;
      // Tangential grazing at shared endpoints must not consume a slide.
      // Two disjoint segments attain their minimum distance at an endpoint.
      // A crossing also puts the end within R because each step is under R.
      const ox = p.x - e.x, oz = p.z - e.z;
      if (!penetrates(ox + dx, oz + dz, e.dx, e.dz, e.len2) &&
          !penetrates(-ox, -oz, dx, dz, speed2) &&
          !penetrates(e.dx - ox, e.dz - oz, dx, dz, speed2)) continue;
      let t = 0;
      for (let i = 0; i < 28 && t < time; i++) {
        const x = p.x + t * dx - e.x, z = p.z + t * dz - e.z;
        const s = Math.max(0, Math.min(1, (x * e.dx + z * e.dz) / e.len2));
        const rx = x - e.dx * s, rz = z - e.dz * s;
        const approach = -(rx * dx + rz * dz);
        if (approach <= 1e-10) break;
        const d = Math.sqrt(rx * rx + rz * rz);
        if (t === 0 && d < R - 1e-8) break; // an initially embedded start may move out
        if (d <= R + 1e-12) {
          time = t; nx = rx / d; nz = rz / d;
          break;
        }
        t += d * (d - R) / approach;
      }
    }
    p.x += time * dx; p.z += time * dz;
    if (time === 1) break;
    first ??= time;
    const tangent = (1 - time) * (dx * nz - dz * nx);
    dx = tangent * nz; dz = -tangent * nx;
  }
  return first;
}

function walk(start, yaw, geometry, assist, edges, index) {
  const motion = new MotionModel({ walk: SPEED }, () => yaw);
  const bounded = new MotionModel({ walk: SPEED }, () => yaw);
  motion.fix(start.x, start.z, 0, true, false, geometry);
  bounded.fix(start.x, start.z, 0, true, false, assist);
  motion.setKeys(KEY.forward, 0);
  bounded.setKeys(KEY.forward, 0);
  const angle = yaw * Math.PI / 180;
  const dx = STRIDE * Math.sin(angle), dz = STRIDE * Math.cos(angle);
  const ref = { x: start.x, z: start.z };
  let departure, clearRef, clearEdges;
  let contactM = null, referenceM = null, peakAdjustmentM = 0;
  for (let tick = 0; tick < DURATION / STEP_MS; tick++) {
    const first = move(ref, dx, dz, edges);
    if (first !== null && referenceM === null) referenceM = (tick + first) * STRIDE;
    motion.advance((tick + 1) * STEP_MS);
    bounded.advance((tick + 1) * STEP_MS);
    const marker = bounded.estimate();
    const offset = Math.hypot(marker.x - bounded.pos.x, marker.z - bounded.pos.z);
    if (!(offset <= MAX_ADJUSTMENT + 1e-8)) throw new Error('Invalid bounded wall adjustment');
    // An embedded anchor has no trustworthy starting side. Evaluate only
    // the suffix after an independently verified, unassisted departure.
    if (clearRef) move(clearRef, dx, dz, clearEdges);
    else if (assist.pending) {
      if (offset !== 0) throw new Error('Adjustment before leaving the initial overlap');
      if (bounded.run.assist?.pending === false) {
        const q = reference(index, { x: marker.x, y: start.y, z: marker.z });
        if (q.overlap || q.support === null || !geometry.startable(marker.x, marker.z)) {
          throw new Error('Departure lacks independent floor support or wall clearance');
        }
        clearRef = { x: marker.x, z: marker.z };
        clearEdges = q.edges;
        departure = { atMs: (tick + 1) * STEP_MS, x: round(marker.x), z: round(marker.z),
          supportGapM: round(q.support), clearanceM: q.clearance === null ? null : round(q.clearance) };
      }
    }
    peakAdjustmentM = Math.max(peakAdjustmentM, offset);
    const hit = motion.steps.at(-1).hit;
    if (hit && contactM === null) {
      // MotionModel records the slide endpoint. Locate first contact inside
      // that tick without counting the sideways slide as forward travel.
      let lo = 0, hi = 1;
      for (let k = 0; k < 14; k++) {
        const m = (lo + hi) / 2;
        if (geometry.constrain(hit, dx * m, dz * m)) hi = m;
        else lo = m;
      }
      contactM = (tick + lo) * STRIDE;
    }
  }
  const { x, z } = motion.estimate();
  const marker = bounded.estimate();
  const baselineM = Math.hypot(start.x + dx * DURATION / STEP_MS - ref.x, start.z + dz * DURATION / STEP_MS - ref.z);
  const errorM = Math.hypot(x - ref.x, z - ref.z);
  const boundedErrorM = Math.hypot(marker.x - ref.x, marker.z - ref.z);
  if (![baselineM, errorM, boundedErrorM].every(Number.isFinite)) throw new Error('Nonfinite walk result');
  if (departure) {
    departure.baselineM = round(Math.hypot(bounded.pos.x - clearRef.x, bounded.pos.z - clearRef.z));
    departure.boundedErrorM = round(Math.hypot(marker.x - clearRef.x, marker.z - clearRef.z));
  }
  return { yaw, ...(departure && { departure }), x: round(x), z: round(z), refX: round(ref.x), refZ: round(ref.z),
    boundedX: round(marker.x), boundedZ: round(marker.z), boundedErrorM: round(boundedErrorM),
    peakAdjustmentM: round(peakAdjustmentM), boundedContact: !!bounded.run.assist?.contact,
    contactM: contactM === null ? null : round(contactM), referenceM: referenceM === null ? null : round(referenceM),
    baselineM: round(baselineM), errorM: round(errorM) };
}

// Compute each distinct physical start once per preset. Preserve the source
// record and its original index even for duplicates and disabled variants.
function checkPreset(index, locations) {
  const positions = new Map();
  const rows = locations.map(({ spawns, ...location }) => {
    const records = spawns.map((p, i) => {
      const result = { ...p, index: i, walks: [] };
      if (p.y === null) result.status = 'missingHeight';
      else if (!index) result.status = 'missingGeometry';
      else {
        const key = [p.x, p.y, p.z].join(',');
        if (!positions.has(key)) positions.set(key, []);
        positions.get(key).push(result);
      }
      return result;
    });
    return { ...location, records };
  });
  for (const records of positions.values()) {
    const p = records[0];
    const ref = reference(index, p);
    const geometry = createGeometry(index, p.y);
    const startable = geometry.startable(p.x, p.z);
    const referenceStartable = ref.support !== null && !ref.overlap;
    const assist = startAssist(createGeometry(index, p.y), p.x, p.z) || [];
    const overlap = geometry.overlaps(p.x, p.z);
    const status = !ref.nearby ? 'noNearby' : overlap || ref.overlap ? 'overlap' :
      ref.support === null ? 'unsupported' : 'scored';
    const cache = new Map();
    function simulate(yaw) {
      if (!cache.has(yaw)) cache.set(yaw, walk(p, yaw, geometry, assist, ref.edges, index));
      return cache.get(yaw);
    }
    // Alternative headings only establish possible departures. Never
    // replace an authored yaw or inflate the original walk counts.
    const directions = [];
    if (status === 'overlap' && assist.pending) {
      for (let yaw = 0; yaw < 360; yaw += DIRECTION_STEP) {
        const { departure } = simulate(yaw);
        if (departure) directions.push({ yaw, ...departure });
      }
    }
    for (const record of records) {
      Object.assign(record, { status, startable, referenceStartable, pending: !!assist.pending,
        nearby: ref.nearby, edges: ref.edges.length,
        nearestFloorGapM: ref.nearestFloor === null ? null : round(ref.nearestFloor),
        referenceClearanceM: ref.clearance === null ? null : round(ref.clearance),
        supportGapM: ref.support === null ? null : round(ref.support), overlap, referenceOverlap: ref.overlap });
      if (status === 'overlap') {
        record.clearDirections = directions;
        if (assist.lowProp) record.lowProp = true;
        if (assist.overhead) record.overhead = true;
      }
      for (const yaw of record.yaw === null ? CARDINALS : [record.yaw]) record.walks.push(simulate(yaw));
    }
  }
  return rows;
}

function metrics(values) {
  if (!values.length) return { mean: null, p90: null, max: null };
  values.sort((a, b) => a - b);
  return { mean: Number((values.reduce((a, b) => a + b) / values.length).toPrecision(7)),
    p90: round(values[Math.ceil(values.length * 0.9) - 1]), max: round(values.at(-1)) };
}

// A stale pose may have both a verified replacement and a way to walk
// clear at its old coordinates. Count each source row only once here.
function reviewFlags(locations, retries) {
  const counts = { flagged: 0, currentMarker: 0, zonePose: 0, publishedHeight: 0, aboveTerrain: 0, capsuleSupport: 0,
    originalDeparture: 0, alternateOnly: 0, unresolved: 0 };
  const key = (l, i) => JSON.stringify([l.preset, l.source, l.id, i]);
  const verified = new Map();
  for (const l of retries) for (const p of l.records) {
    if (p.status === 'scored' && p.startable && p.referenceStartable) verified.set(key(l, p.sourceIndex), p.basis);
  }
  for (const l of locations) for (const p of l.records) {
    if (l.borrowedFrom || !['overlap', 'unsupported', 'noNearby'].includes(p.status)) continue;
    p.review = verified.get(key(l, p.index)) || (p.walks.some(w => w.departure) ? 'originalDeparture' :
      p.clearDirections?.length ? 'alternateOnly' : 'unresolved');
    counts.flagged++;
    counts[p.review]++;
  }
  return counts;
}

// Two presets may share an entire co-op formation even when one omits the
// road or has a different boundary. Show the other test as a control only.
// Enforce a unique match for every pose, independent of order and GUIDs.
function layoutComparisons(results) {
  const rows = results.filter(r => r.status === 'exported' && !r.missingIndex).flatMap(r => r.locations)
    .filter(l => !l.borrowedFrom && l.source === 'scene-coop' && l.missingScenes === 0 && l.records.length);
  const comparisons = [];
  for (const l of rows) {
    if (!l.records.some(r => r.review === 'unresolved')) continue;
    for (const other of rows) {
      if (other.preset === l.preset || other.records.length !== l.records.length) continue;
      const pairs = l.records.map(a => other.records.filter(b => {
        const yaw = a.yaw - b.yaw;
        return Number.isFinite(a.yaw) && Number.isFinite(b.yaw) &&
          Math.abs(yaw - 360 * Math.round(yaw / 360)) <= 0.001 &&
          Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z) <= 0.001;
      }));
      if (pairs.some(pair => pair.length !== 1) || new Set(pairs.flat()).size !== pairs.length) continue;
      const controls = [];
      for (const [i, [b]] of pairs.entries()) {
        const a = l.records[i];
        if (a.review === 'unresolved' && b.status === 'scored' && b.startable && b.referenceStartable) {
          controls.push({ sourceIndex: a.index, otherIndex: b.index });
        }
      }
      if (controls.length) comparisons.push({ source: l.source, preset: l.preset, otherPreset: other.preset,
        matched: pairs.length, controls });
    }
  }
  return comparisons;
}

function summarize(locations) {
  const positions = new Set(), baseline = [], errors = [], bounded = [], first = [];
  const counts = { records: 0, distinctXYZ: 0, missingYaw: 0, missingHeight: 0, missingGeometry: 0,
    noNearby: 0, unsupported: 0, overlap: 0, trackerOverlap: 0, referenceOverlap: 0, groundSupport: 0,
    startable: 0, startableDisagreements: 0, unresolved: 0,
    scored: 0, walks: 0, scoredWalks: 0, bothContact: 0, bothClear: 0, trackerOnly: 0, referenceOnly: 0,
    better: 0, worse: 0, unchanged: 0, boundedBetter: 0, boundedWorse: 0, boundedUnchanged: 0,
    boundedContacts: 0, peakAdjustmentM: 0 };
  for (const { preset, records } of locations) {
    for (const r of records) {
      counts.records++;
      counts[r.status]++;
      if (r.review === 'unresolved') counts.unresolved++;
      if (r.y !== null) positions.add([preset, r.x, r.y, r.z].join(','));
      if (r.yaw === null) counts.missingYaw++;
      if (r.overlap) counts.trackerOverlap++;
      if (r.referenceOverlap) counts.referenceOverlap++;
      if (r.supportGapM != null) counts.groundSupport++;
      if (r.startable) counts.startable++;
      if (r.startable !== r.referenceStartable) counts.startableDisagreements++;
      counts.walks += r.walks.length;
      // Diagnostics at unsupported or embedded starts never count as a
      // successful prediction, even when both walkers go straight through.
      if (r.status !== 'scored') continue;
      for (const w of r.walks) {
        counts.scoredWalks++;
        if (w.contactM !== null && w.referenceM !== null) {
          counts.bothContact++;
          first.push(Math.abs(w.contactM - w.referenceM));
        } else if (w.contactM !== null) counts.trackerOnly++;
        else if (w.referenceM !== null) counts.referenceOnly++;
        else counts.bothClear++;
        if (w.errorM < w.baselineM - 1e-4) counts.better++;
        else if (w.errorM > w.baselineM + 1e-4) counts.worse++;
        else counts.unchanged++;
        if (w.boundedErrorM < w.baselineM - 1e-4) counts.boundedBetter++;
        else if (w.boundedErrorM > w.baselineM + 1e-4) counts.boundedWorse++;
        else counts.boundedUnchanged++;
        if (w.boundedContact) counts.boundedContacts++;
        counts.peakAdjustmentM = Math.max(counts.peakAdjustmentM, w.peakAdjustmentM);
        baseline.push(w.baselineM);
        errors.push(w.errorM);
        bounded.push(w.boundedErrorM);
      }
    }
  }
  counts.distinctXYZ = positions.size;
  return { ...counts, baselineM: metrics(baseline), errorM: metrics(errors), boundedErrorM: metrics(bounded),
    firstContactErrorM: metrics(first) };
}

function tasks(locations, maps) {
  const presets = new Set([...Object.keys(maps), ...locations.map(l => l.preset)]);
  return Array.from(presets, preset => {
    const meta = maps[preset];
    const rows = locations.filter(l => l.preset === preset);
    // When no dedicated starts or scene markers are available for an event,
    // preserve the original source ID, scene and index on each borrowed probe.
    if (Object.hasOwn(EVENTS, preset) && !rows.some(l => l.spawns.length) &&
        ['partial', 'exported'].includes(meta?.status)) {
      for (const l of locations) {
        if (l.preset === EVENTS[preset] && groupOf(l) === 'published') rows.push({ ...l, borrowedFrom: l.preset, preset });
      }
    }
    return { preset, status: meta?.status ?? 'missing', triangles: meta?.triangles, vertices: meta?.vertices,
      terrain: terrainRanges(meta), locations: rows };
  });
}

function runPreset(root, task) {
  const { preset, status, triangles, locations } = task;
  let index, missingIndex = false;
  if (preset && ['exported', 'partial'].includes(status) && locations.some(l => l.spawns.length)) {
    try { index = openIndex(root, preset); }
    catch (e) {
      if (e.code !== 'ENOENT') throw e;
      missingIndex = true;
    }
  }
  try {
    if (index && (triangles !== index.triangles || task.vertices !== index.vertices)) {
      throw new Error('TGEO counts differ from manifest for ' + preset);
    }
    const checked = checkPreset(index, locations);
    const retries = index ? checkPreset(index, retryCandidates(index, checked, task.terrain)) : [];
    const review = reviewFlags(checked, retries);
    // Keep comparisons with a whole current zone out of both the player
    // population and the individual retries. No member gets an inferred ID.
    const clusters = index && review.unresolved ? archiveClusters(checked.map(l => {
      if (l.source !== 'spt' || !l.zoneMarkers?.length ||
          !l.records.some(r => r.review === 'unresolved' && r.core > 0 && r.zoneName === '')) return l;
      const [zone] = checkPreset(index, [{ spawns: l.zoneMarkers }]);
      return { ...l, checkedZoneMarkers: zone.records };
    })) : [];
    return { preset, status, missingIndex, locations: checked, retries, review, clusters };
  } finally { index?.close(); }
}

function threaded(root, task) {
  return new Promise((resolve, reject) => {
    const worker = new Worker(__filename, { workerData: { root, task } });
    let result;
    worker.once('message', data => { result = data; });
    worker.once('error', reject);
    worker.once('exit', code => {
      if (code || !result) reject(new Error('Spawn worker failed for ' + task.preset));
      else resolve(result);
    });
  });
}

async function check(data, root, jobs) {
  if (!Number.isInteger(jobs) || jobs < 1 || jobs > 8) throw new Error('Expected --jobs from 1 to 8');
  const manifest = JSON.parse(fs.readFileSync(path.join(root, 'manifest.json'), 'utf8'));
  if (manifest?.format !== 'TGEO' || manifest.version !== 1 || !manifest.maps ||
      typeof manifest.maps !== 'object' || Array.isArray(manifest.maps)) throw new Error('Expected TGEO v1 manifest');
  const queue = tasks(data.locations, manifest.maps);
  const results = new Array(queue.length);
  let next = 0, failure;
  async function run() {
    while (!failure && next < queue.length) {
      const i = next++, task = queue[i];
      try {
        results[i] = jobs > 1 && task.locations.length ? await threaded(root, task) : runPreset(root, task);
      } catch (e) {
        // Let other in-flight readers close before returning an error.
        failure ??= new Error(task.preset + ': ' + e.message, { cause: e });
      }
    }
  }
  await Promise.all(Array.from({ length: Math.min(jobs, queue.length) }, run));
  if (failure) throw failure;
  function group(kind) {
    const locations = results.flatMap(r => r.locations).filter(l => groupOf(l) === kind);
    for (const l of locations) l.totals = summarize([l]);
    const byPreset = results.map(({ preset, status, missingIndex }) => ({
      preset, status, missingIndex, ...summarize(locations.filter(l => l.preset === preset)),
    })).filter(r => kind === 'published' || r.records);
    const bySource = Array.from(new Set(locations.map(l => l.source)), source =>
      ({ source, ...summarize(locations.filter(l => l.source === source)) }));
    return { totals: summarize(locations), byPreset, bySource, locations };
  }
  const retries = results.flatMap(r => r.retries);
  const review = reviewFlags([], []);
  for (const result of results) for (const k of Object.keys(review)) review[k] += result.review[k];
  const overlaps = results.flatMap(r => r.locations.flatMap(l => l.records.filter(p => p.status === 'overlap')));
  const cleared = overlaps.flatMap(p => p.walks.map(w => w.departure).filter(Boolean));
  const byBasis = ['currentMarker', 'zonePose', 'publishedHeight', 'aboveTerrain', 'capsuleSupport'].map(basis => ({
    basis, ...summarize(retries.map(l => ({ ...l, records: l.records.filter(p => p.basis === basis) }))),
  }));
  return { version: 1, exportCreated: manifest.created, sources: data.sources, unavailable: data.unavailable,
    rules: { durationMs: DURATION, stepMs: STEP_MS, speedMps: SPEED, radiusM: R, missingYawProbes: CARDINALS,
      referenceHeightM: [LOW, HIGH], maximumWallNormalY: STEEP, supportGapM: [-0.25, 1], maximumSupportSlopeDeg: 45,
      maximumAdjustmentM: MAX_ADJUSTMENT, improvementThresholdM: 0.0001,
      endpoints: 'baselineM compares unobstructed walking, errorM uses hard collisions, boundedErrorM uses the assisted marker.',
      floorGap: 'Spawn Y minus nearest surface Y within four metres. Negative values are below that surface.',
      referenceClearance: 'Distance to the nearest projected barrier edge within reach minus player radius.',
      retries: 'Separate retries for a current ID, a Scav zone pose, unanimous Y, a terrain drop or a modeled capsule on a closed surface.',
      capsuleSupport: 'Same X/Z and yaw. A full-radius rounded foot on a closed, terrain-embedded surface under open sky. Offline only.',
      zonePose: 'Every member of the named zone must match in both directions within 1 m and agree with all feeds. IDs may differ.',
      archiveClusters: 'A complete current group can pass without an individual mapping. Ambiguous source records remain unresolved.',
      layoutComparisons: 'Other layouts with an identical co-op formation. Passing controls cannot replace the original scene.',
      departures: 'For overlaps only, start the comparison from the first supported clear step. No correction until then.',
      lowProp: 'Requires continuous ground and unadjusted movement clear of the nearest side of a low closed prop within one diameter.',
      overhead: 'Requires continuous ground and unadjusted movement fully clear of a single projecting edge within one diameter.',
      directionStepDeg: DIRECTION_STEP,
      review: 'Count each flagged source row once, in order of verified retry, original walk departure, alternate heading, unresolved.',
      score: 'Supported, non-overlapping starts only. Static, constant-height simulation. No raid observations.' },
    review, archiveClusters: results.flatMap(r => r.clusters), layoutComparisons: layoutComparisons(results),
    retries: { totals: summarize(retries), byBasis, locations: retries },
    directions: { overlapRows: overlaps.length, rowsWithClearDirection: overlaps.filter(p => p.clearDirections.length).length,
      headings: overlaps.length * 360 / DIRECTION_STEP,
      clearHeadings: overlaps.reduce((n, p) => n + p.clearDirections.length, 0) },
    departures: { overlapRows: overlaps.length, recoveredRows: overlaps.filter(p => p.walks.some(w => w.departure)).length,
      walks: overlaps.reduce((n, p) => n + p.walks.length, 0), recoveredWalks: cleared.length,
      baselineM: metrics(cleared.map(w => w.baselineM)), boundedErrorM: metrics(cleared.map(w => w.boundedErrorM)),
      better: cleared.filter(w => w.boundedErrorM < w.baselineM - 1e-4).length,
      worse: cleared.filter(w => w.boundedErrorM > w.baselineM + 1e-4).length },
    ...Object.fromEntries(GROUPS.map(kind => [kind, group(kind)])) };
}

async function main() {
  const { values } = parseArgs({ options: {
    root: { type: 'string', default: path.join(LAB, 'import') },
    spawns: { type: 'string', default: path.join(LAB, 'player-spawns.json') },
    out: { type: 'string', default: path.join(LAB, 'real-spawn-check.json') },
    jobs: { type: 'string', default: String(Math.min(4, os.availableParallelism())) },
    json: { type: 'boolean' },
  } });
  const result = await check(readPlayerSpawns(values.spawns), values.root, Number(values.jobs));
  const text = JSON.stringify(result);
  fs.mkdirSync(path.dirname(values.out), { recursive: true });
  const temp = values.out + '.' + process.pid + '.tmp';
  fs.writeFileSync(temp, text, { flag: 'wx' });
  fs.renameSync(temp, values.out);
  if (values.json) console.log(text);
  else {
    for (const group of GROUPS) {
      const { totals: t, byPreset } = result[group];
      if (!t.records && group !== 'published') continue;
      console.log(group, t.records, 'records,', t.distinctXYZ, 'distinct positions,', t.missingYaw, 'without yaw');
      console.table(byPreset.map(({ preset, status, records, distinctXYZ, noNearby, overlap, unsupported,
        missingHeight, missingGeometry, scoredWalks, bothContact, bothClear, trackerOnly, referenceOnly }) =>
        ({ preset, status, records, distinctXYZ, noNearby, overlap, unsupported, missingHeight,
          missingGeometry, scoredWalks, bothContact, bothClear, trackerOnly, referenceOnly })));
      console.log(t.scoredWalks, 'of', t.walks, 'walks scored. Mean final error in metres, baseline / hard / bounded',
        t.baselineM.mean, '/', t.errorM.mean, '/', t.boundedErrorM.mean);
    }
    const { retries, departures: d, directions } = result;
    console.log('Separate spawn retries:', retries.totals.scored, 'of', retries.totals.records, 'candidates scored.');
    console.log('Clear departures:', d.recoveredWalks, 'of', d.walks, 'walks from', d.recoveredRows, 'overlap records.');
    console.log('Alternate headings:', directions.clearHeadings, 'of', directions.headings, 'from',
      directions.rowsWithClearDirection, 'overlap records.');
    console.table([result.review]);
    if (result.review.unresolved) {
      const remaining = GROUPS.flatMap(g => result[g].locations.filter(l => l.totals.unresolved).map(l => ({
        preset: l.preset, source: l.source, unresolved: l.totals.unresolved,
        indices: l.records.filter(r => r.review === 'unresolved').map(r => r.index).join(', '),
      })));
      console.table(remaining);
      for (const group of result.archiveClusters) {
        console.log(group.preset, 'archived SPT indices', group.unresolvedIndices.join(', '),
          'have no unique match.', group.members.length, 'current poses passed in', group.zone);
      }
      for (const pair of result.layoutComparisons) {
        console.log(pair.preset, 'shares', pair.matched, 'co-op poses with', pair.otherPreset + '.',
          pair.controls.length, 'unresolved poses pass there. Source results unchanged.');
      }
    }
    console.log(result.rules.score, values.out);
  }
  const missing = result.published.byPreset.filter(p => p.missingIndex);
  if (missing.length) console.error('Missing local TGEO or index for', missing.map(p => p.preset).join(', '));
  if (!result.published.totals.scoredWalks || missing.length) process.exitCode = 1;
}

if (require.main === module) {
  if (parentPort) parentPort.postMessage(runPreset(workerData.root, workerData.task));
  else main().catch(e => { console.error(e.message); process.exitCode = 1; });
}

module.exports = { checkPreset, summarize, reviewFlags, layoutComparisons, tasks, check, reference, move };
