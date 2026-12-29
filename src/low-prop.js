'use strict';

const { HALF_WIDTH: R } = require('./collisions');

// Does the projection of this edge touch the disc around the initial fix?
function nearby(a, b, radius) {
  const dx = b.x - a.x, dz = b.z - a.z;
  const k = Math.max(0, Math.min(1, -(a.x * dx + a.z * dz) / (dx * dx + dz * dz)));
  return Math.hypot(a.x + k * dx, a.z + k * dz) <= radius;
}

// Each projected ground triangle has the same winding. If the centre is
// covered and every edge touching the disc has an exact opposite, coverage
// cannot drop to zero anywhere on the disc. A crack or a thin rail fails.
function continuousFloor(faces, floor, radius) {
  const edges = new Set();
  for (const { points, h, slope } of faces) {
    if (Math.abs(h - floor.h) + radius * slope > 0.1 || h - radius * slope < -1 || h + radius * slope > 0.25) continue;
    for (let i = 0; i < 3; i++) {
      const a = points[i], b = points[(i + 1) % 3];
      if (!nearby(a, b, radius)) continue;
      const edge = a.id + '/' + b.id;
      if (edges.has(edge)) return false;
      edges.add(edge);
    }
  }
  return radius * floor.slope <= 0.1 && paired(edges);
}

function paired(edges) {
  for (const edge of edges) {
    const [a, b] = edge.split('/');
    if (!edges.has(b + '/' + a)) return false;
  }
  return true;
}

// Clip against the volume reachable by the disc. All permitted motion is
// outward, so only the initial radius can extend behind the fix. Include
// nonvertical faces, e.g. shelves that the ordinary wall slice omits.
function intersects(points, planes) {
  for (const signed of planes) {
    const clipped = [];
    let a = points.at(-1), u = signed(a);
    for (const b of points) {
      const v = signed(b);
      if ((u < 0) !== (v < 0)) {
        const k = u / (u - v);
        clipped.push({ x: a.x + k * (b.x - a.x), y: a.y + k * (b.y - a.y), z: a.z + k * (b.z - a.z) });
      }
      if (v >= 0) clipped.push(b);
      a = b; u = v;
    }
    if (!clipped.length) return false;
    points = clipped;
  }
  return true;
}

// A ceiling can hide the top of a larger enclosing solid. In an upward
// ray from outside, each exit must follow an entry. Coplanar seams count
// once. An open roof can leave the ray inconclusive, so also try nearby
// columns inside the same verified, obstacle-free head-height region.
function outside(roofs, along, radius, high) {
  for (let i = -1; i < 8; i++) {
    const x = i < 0 ? 0 : radius / 2 * Math.cos(i * Math.PI / 4);
    const z = i < 0 ? 0 : radius / 2 * Math.sin(i * Math.PI / 4);
    if (along(x, z) < -R) continue;
    const hits = [];
    for (const { a, ux, uy, uz, vx, vy, vz, ny } of roofs) {
      const s = ((z - a.z) * vx - (x - a.x) * vz) / ny;
      const t = ((x - a.x) * uz - (z - a.z) * ux) / ny;
      const h = a.y + s * uy + t * vy;
      const edge = Math.min(s, t, 1 - s - t);
      if (edge >= -1e-8 && h >= high) hits.push({ h, up: ny > 0, seam: edge <= 1e-8 });
    }
    hits.sort((a, b) => a.h - b.h);
    if (i < 0 && hits[0]?.up) return false;
    let depth = 0, last;
    for (const hit of hits) {
      if (last && hit.h - last.h < 1e-8) {
        if (last.up !== hit.up) return false;
        // Two overlapping tops can be distinct exits at the same height.
        // Only a single shared edge can collapse to one exit.
        if (hit.up && (!last.seam || !hit.seam)) { depth = -1; break; }
        last.seam = false;
        continue;
      }
      depth += hit.up ? -1 : 1;
      if (depth < 0) break;
      last = hit;
    }
    if (depth >= 0) return true;
  }
  return false;
}

function clearGround(faces, ids, along, { reach, low, high }) {
  const radius = reach + R, ground = [], other = [], roofs = [];
  let base, top = -Infinity;
  for (const { id, points } of faces) {
    const [a, b, c] = points;
    const prop = ids.has(id);
    if (prop) top = Math.max(top, a.y, b.y, c.y);
    if (points.every(p => p.x > radius) || points.every(p => p.x < -radius) ||
        points.every(p => p.z > radius) || points.every(p => p.z < -radius)) continue;
    if (!prop) other.push(points);
    const ux = b.x - a.x, uy = b.y - a.y, uz = b.z - a.z;
    const vx = c.x - a.x, vy = c.y - a.y, vz = c.z - a.z;
    const ny = uz * vx - ux * vz;
    if (!ny) continue;
    const s = (a.x * vz - a.z * vx) / ny, t = (a.z * ux - a.x * uz) / ny;
    const h = a.y + s * uy + t * vy;
    const center = Math.min(s, t, 1 - s - t) >= -1e-8;
    if (prop) {
      if (center && ny < 0) base = h;
      continue;
    }
    if (Math.max(a.y, b.y, c.y) >= high) roofs.push({ a, ux, uy, uz, vx, vy, vz, ny });
    if (ny > 0 && h >= -1 && h <= 0.25) {
      ground.push({ points, center, h, slope: Math.hypot(uy * vz - uz * vy, ux * vy - uy * vx) / ny });
    }
  }
  if (base == null) return false;
  // A grounded shell needs a second surface within 5 cm of its underside.
  // Require that surface to stay within a 10 cm band across the entire walk.
  const floor = ground.find(f => f.center && Math.abs(f.h - base) <= 0.05 && radius * f.slope <= 0.1 &&
    f.h - radius * f.slope >= -1 && f.h + radius * f.slope <= 0.25);
  if (!floor || top - floor.h + 0.1 >= high || !continuousFloor(ground, floor, radius)) return false;
  // The actual foot height is uncertain. Require headroom even from
  // the top of the prop, without raising the reported position.
  const planes = [p => p.y - low - floor.h + 0.1, p => high + top - p.y,
    p => along(p.x, p.z) + R,
    p => radius - p.x, p => radius + p.x, p => radius - p.z, p => radius + p.z];
  return !other.some(points => intersects(points, planes)) && outside(roofs, along, radius, high);
}

// A reported position can be just inside a low prop. Until input has cleared
// the whole object we have no reliable standing position. Only recognize an
// isolated, closed shell with a bottom below the fix, a walkable top below
// head height and steep sides. Incomplete queries fail the edge-pair check.
function lowProp(index, x, y, z, seed, limits) {
  if (!index.queryFaces || !seed) return null;
  const { low, high, steep, tolerance } = limits;
  const faces = [], vertices = new Map(), limit = 8 * R;
  let overflow = false;
  function vertex(a, b, c) {
    const key = [a, b, c].join(',');
    if (!vertices.has(key)) vertices.set(key, { x: a - x, y: b - y, z: c - z, id: vertices.size, faces: [] });
    return vertices.get(key);
  }
  index.queryFaces(x, z, limit, (id, ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (overflow || Math.max(ay, by, cy) < y - 1) return;
    if (faces.length >= 16384) { overflow = true; return; }
    const points = [vertex(ax, ay, az), vertex(bx, by, bz), vertex(cx, cy, cz)];
    const face = { id, points };
    faces.push(face);
    for (const p of points) p.faces.push(face);
  });
  const start = vertices.get(seed.join(','));
  if (overflow || !start) return null;
  const shell = new Set([start]), ids = new Set(), edges = new Set(), sides = [];
  let top = false, bottom = false;
  // Weld identical coordinates, including meshes with a separate set of
  // vertices per face. Do not rely on consecutive triangle or object IDs.
  for (const p of shell) {
    if (Math.max(Math.abs(p.x), Math.abs(p.z)) >= limit || p.y < -1 || p.y >= high) return null;
    for (const { id, points } of p.faces) {
      if (ids.has(id)) continue;
      if (ids.size >= 64) return null;
      ids.add(id);
      for (let i = 0; i < 3; i++) {
        const a = points[i], b = points[(i + 1) % 3];
        const edge = a.id + '/' + b.id;
        if (a === b || edges.has(edge)) return null;
        edges.add(edge);
        shell.add(a);
      }
      const [a, b, c] = points;
      const ux = b.x - a.x, uy = b.y - a.y, uz = b.z - a.z;
      const vx = c.x - a.x, vy = c.y - a.y, vz = c.z - a.z;
      const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
      const length = Math.hypot(nx, nz), cosine = ny / Math.hypot(length, ny);
      const lo = Math.min(a.y, b.y, c.y), hi = Math.max(a.y, b.y, c.y);
      if (cosine >= Math.SQRT1_2 && lo > 0) top = true;
      else if (cosine <= -Math.SQRT1_2 && hi <= 0) bottom = true;
      else if (Math.abs(cosine) <= steep && lo <= 0 && hi >= low) {
        sides.push({ dx: nx / length, dz: nz / length, points });
      } else return null;
    }
  }
  if (!top || !bottom || !sides.length || shell.size - edges.size / 2 + ids.size !== 2 || !paired(edges)) return null;

  // Use the entire shell's furthest projection, even for leaning faces.
  // Crossing that plane by R separates the disc from every triangle.
  const near = [];
  for (const side of sides) {
    const project = p => p.x * side.dx + p.z * side.dz;
    const extent = Array.from(shell, project);
    side.depth = Math.max(...extent);
    const gap = Math.min(...side.points.map(project));
    if (gap <= tolerance || side.depth - Math.min(...extent) < 2 * R) return null;
    if (gap < R) near.push(side);
  }
  near.sort((a, b) => a.depth - b.depth);
  const exit = near[0];
  if (!exit || exit.depth >= R) return null;
  const along = (dx, dz) => dx * exit.dx + dz * exit.dz;
  if (near.some(s => s.depth - exit.depth <= tolerance && along(s.dx, s.dz) < 0.99)) return null;
  if (!clearGround(faces, ids, along, limits)) return null;
  function clear(pos, dx, dz) {
    // Move predominantly towards the nearest side, never deeper into
    // any initial contact. A turn back cancels recovery for this fix.
    if (along(dx, dz) < Math.abs(dx * exit.dz - dz * exit.dx) ||
        near.some(s => dx * s.dx + dz * s.dz < -1e-10)) return null;
    return along(pos.x + dx - x, pos.z + dz - z) >= exit.depth + R;
  }
  return Object.assign(clear, { lowProp: true });
}

module.exports = { lowProp, continuousFloor };
