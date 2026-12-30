'use strict';

const { HALF_WIDTH: R } = require('../../src/collisions');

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

// An authored position can be buried in a low solid above terrain. Test a
// separate *rounded* foot at the same X/Z. This models vertical placement
// only. A clear capsule says nothing about how a player got onto the object.
// Never feed this height into a real position fix.
const LOW = 0.45, HIGH = 1.65;
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];

// Barycentric margin of the orthogonal projection. The normal has unit
// length, so each signed area divided by the total area is a weight.
function margin({ points, normal, area }, p) {
  const [a, b, c] = points.map(v => sub(v, p));
  return Math.min(dot(cross(a, b), normal), dot(cross(b, c), normal), dot(cross(c, a), normal)) / area;
}

// Is every point of the triangle outside the sphere? A nearest point can
// be an interior projection or lie on one of the three bounded edges.
function separated(face, center) {
  const { points, normal } = face;
  const guard = R + 1e-6;
  if (Math.abs(dot(normal, sub(center, points[0]))) > guard) return true;
  if (margin(face, center) >= -1e-8) return false;
  return points.every((a, i) => {
    const d = sub(points[(i + 1) % 3], a), q = sub(center, a);
    const t = Math.max(0, Math.min(1, dot(q, d) / dot(d, d)));
    return Math.hypot(...q.map((v, j) => v - d[j] * t)) > guard;
  });
}

// Weld the connected component by exact TGEO coordinates. A clipped mesh,
// duplicated edge, open ledge or non-manifold junction cannot prove support.
function closedShell(top, links, limit) {
  const faces = new Set([top]), vertices = new Set(), edges = new Set();
  for (const f of faces) {
    if (faces.size > 512 || !f.area) return null;
    for (const [i, p] of f.points.entries()) {
      if (Math.max(Math.abs(p[0]), Math.abs(p[2])) >= limit || p[1] < -1 || p[1] >= HIGH) return null;
      const key = p.join(','), edge = key + '/' + f.points[(i + 1) % 3].join(',');
      if (edges.has(edge)) return null;
      edges.add(edge);
      if (vertices.has(key)) continue;
      vertices.add(key);
      for (const other of links.get(key)) faces.add(other);
    }
  }
  if (vertices.size - edges.size / 2 + faces.size !== 2) return null;
  for (const edge of edges) {
    const [a, b] = edge.split('/');
    if (!edges.has(b + '/' + a)) return null;
  }
  return faces;
}

function capsuleSupport(index, { x, y, z }, ranges) {
  if (!index.queryFaces || !ranges.length) return null;
  const limit = 8 * R, faces = [], links = new Map(), overhead = [];
  let terrain, terrainY, area = 0, invalid = false;
  index.queryFaces(x, z, limit, (id, ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (invalid || Math.max(ay, by, cy) < y - 1) return;
    if (faces.length >= 16384) { invalid = true; return; }
    const a = [ax - x, ay - y, az - z], b = [bx - x, by - y, bz - z], c = [cx - x, cy - y, cz - z];
    const n = cross(sub(b, a), sub(c, a)), length = Math.hypot(...n);
    const points = [a, b, c], normal = n.map(v => v / length);
    const f = { id, points, normal, area: length };
    faces.push(f);
    for (const p of points) {
      const key = p.join(',');
      if (!links.has(key)) links.set(key, []);
      links.get(key).push(f);
    }
    const clipped = footprint(points.map(([dx, h, dz]) => [dx, dz, h]));
    if (!clipped.length) return;
    if (!length) { invalid = true; return; }
    const h = dot(a, normal) / normal[1];
    if (Number.isFinite(h) && margin(f, [0, h, 0]) >= -1e-8) {
      f.h = h;
      if (h >= LOW) overhead.push(f);
    }
    f.high = Math.max(...clipped.map(p => p[2]));
    const owner = ranges.find(([start, end]) => id >= start && id < end);
    if (!owner) return;
    // A single, continuous terrain footprint must pass beneath the object.
    if ((terrain && owner !== terrain) || normal[1] < Math.SQRT1_2 || f.high >= LOW ||
        clipped.some(p => p[2] < -1)) { invalid = true; return; }
    terrain = owner;
    area += projectedArea(clipped);
    if (f.h !== undefined) terrainY = f.h;
  });
  if (invalid || overhead.length !== 1 || terrainY === undefined || terrainY > 0.25 ||
      Math.abs(area - 4 * R * R) > 1e-7) return null;
  const [top] = overhead, up = top.normal[1];
  if (up < Math.SQRT1_2 || margin(top, [0, top.h, 0]) <= 1e-8) return null;
  const shell = closedShell(top, links, limit);
  if (!shell) return null;
  const under = [...shell].filter(f => f !== top && f.h !== undefined);
  if (under.length !== 1 || under[0].normal[1] >= 0 || under[0].h >= Math.min(0, terrainY)) return null;

  // Put the lower sphere exactly one radius above the supporting plane
  // along its normal. Require one interior contact on that same face and
  // no other contact. Everything else in the column must be below its
  // equator, leaving the full cylindrical body and open sky unobstructed.
  const center = [0, top.h + R / up, 0];
  const lift = center[1] - R;
  if (lift >= HIGH || margin(top, center) <= 1e-8) return null;
  for (const f of faces) {
    if (f.high === undefined) continue;
    if (f.high >= center[1] || (!shell.has(f) && f.high >= LOW) ||
        (f !== top && !separated(f, center))) return null;
  }
  return { basis: 'capsuleSupport', y: y + lift, surfaceY: y + top.h, terrainY: y + terrainY,
    supportFace: top.id, surfaceNormalY: up, shellFaces: shell.size };
}

module.exports = { terrainHeight, capsuleSupport };
