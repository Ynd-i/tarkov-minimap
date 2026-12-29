'use strict';

const { HALF_WIDTH: R } = require('./collisions');
const { continuousFloor } = require('./low-prop');

// Clip both faces and individual edges. An edge which crosses the volume
// needs a matching opposite even if both endpoints are outside it.
function clip(points, planes) {
  for (const plane of planes) {
    const next = [];
    let a = points.at(-1), u = plane(a);
    for (const b of points) {
      const v = plane(b);
      if ((u < 0) !== (v < 0)) {
        const k = u / (u - v);
        next.push({ x: a.x + k * (b.x - a.x), y: a.y + k * (b.y - a.y), z: a.z + k * (b.z - a.z) });
      }
      if (v >= 0) next.push(b);
      a = b; u = v;
    }
    if (!next.length) return [];
    points = next;
  }
  return points;
}

// An invalid standing fix can lie just under a projecting lip. Never guide
// through the overhang. Only reconsider guidance after unmodified input has
// taken the complete disc past an exposed side, with clear ground below it.
function overhead(index, x, y, z, seed, { reach, low, high, steep, tolerance }) {
  if (!index.queryFaces || !seed || !(reach > 0 && reach <= 2 * R)) return null;
  const radius = reach + R, width = 1.5 * R;
  // The supporting sheet may differ from the fix by at most 10 cm.
  // Preserve the same margin below the overhang and above head height.
  const margin = 0.1, minimum = 2 * low + margin;
  const vertices = new Map(), faces = [], ground = [], edges = new Map();
  let overflow = false;
  function vertex(a, b, c) {
    const key = [a, b, c].join(',');
    if (!vertices.has(key)) vertices.set(key, { x: a - x, y: b - y, z: c - z, id: vertices.size });
    return vertices.get(key);
  }
  index.queryFaces(x, z, Math.hypot(radius, width), (id, ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (overflow || Math.max(ay, by, cy) < y - margin) return;
    if (faces.length >= 16384) { overflow = true; return; }
    const a = vertex(ax, ay, az), b = vertex(bx, by, bz), c = vertex(cx, cy, cz);
    const ux = b.x - a.x, uy = b.y - a.y, uz = b.z - a.z;
    const vx = c.x - a.x, vy = c.y - a.y, vz = c.z - a.z;
    const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
    const length = Math.hypot(nx, ny, nz);
    const face = { points: [a, b, c], nx: nx / length, ny: ny / length, nz: nz / length, edges: [] };
    if (ny) {
      const s = (a.x * vz - a.z * vx) / ny, t = (a.z * ux - a.x * uz) / ny;
      face.center = Math.min(s, t, 1 - s - t);
      face.h = a.y + s * uy + t * vy;
      face.slope = Math.hypot(nx, nz) / Math.abs(ny);
      if (ny > 0 && Math.abs(face.h) + radius * face.slope <= margin) ground.push(face);
    }
    for (const [p, q] of [[a, b], [b, c], [c, a]]) {
      const key = p.id < q.id ? p.id + '/' + q.id : q.id + '/' + p.id;
      if (!edges.has(key)) edges.set(key, []);
      const edge = { p, q, face, group: edges.get(key) };
      edge.group.push(edge);
      face.edges.push(edge);
    }
    faces.push(face);
  });
  if (overflow) return null;
  const floor = ground.find(f => f.center >= -1e-8);
  if (!floor || !continuousFloor(ground, { h: 0, slope: floor.slope }, radius)) return null;
  const start = vertices.get(seed.join(','));
  const roots = faces.filter(f => f.points[0] === start && f.center > 1e-8 &&
    f.ny <= -Math.SQRT1_2 && f.h > minimum && f.h < high);
  if (roots.length !== 1) return null;
  const root = roots[0];
  function opposite({ p, q, group }) {
    return group.length === 2 && group.find(e => e.p === q && e.q === p)?.face;
  }
  const exits = [];
  for (const edge of root.edges) {
    const side = opposite(edge);
    if (!side || Math.abs(side.ny) > steep) continue;
    const { p, q } = edge;
    const length = Math.hypot(p.x - q.x, p.z - q.z);
    if (!length) continue;
    const nx = (q.z - p.z) / length, nz = (p.x - q.x) / length;
    const depth = nx * p.x + nz * p.z;
    // The projected edge itself must span every allowed centre crossing.
    // Its infinite extension might otherwise point past a corner.
    const sideA = p.x * nz - p.z * nx, sideB = q.x * nz - q.z * nx;
    if (Math.min(sideA, sideB) > -depth / 4 - tolerance || Math.max(sideA, sideB) < depth / 4 + tolerance) continue;
    if (depth > tolerance && depth + tolerance < R && side.nx * nx + side.nz * nz > 0.99) {
      exits.push({ nx, nz, depth });
    }
  }
  if (exits.length !== 1) return null;
  const { nx, nz, depth } = exits[0];
  const along = (dx, dz) => nx * dx + nz * dz, across = (dx, dz) => nz * dx - nx * dz;
  const strip = [p => along(p.x, p.z) + R, p => radius - along(p.x, p.z),
    p => width - across(p.x, p.z), p => width + across(p.x, p.z), p => p.y + margin];
  const ceiling = p => high + margin - p.y;
  const body = [...strip, ceiling];
  const shell = new Set([root]);
  for (const face of shell) {
    for (const edge of face.edges) {
      const other = opposite(edge);
      if (other) shell.add(other);
    }
  }
  const floors = new Set(ground);
  for (const f of faces) {
    if (floors.has(f)) continue;
    // Nothing above the exposed side, even beyond head height. A high
    // ceiling could otherwise be the top of a solid surrounding the fix.
    const full = clip(f.points, strip);
    if (full.some(p => along(p.x, p.z) > depth + tolerance)) return null;
    if (!full.some(p => ceiling(p) >= 0)) continue;
    const part = clip(full, [ceiling]);
    if (!shell.has(f) || !Number.isFinite(f.ny) || part.some(p => p.y <= minimum)) return null;
    // At and ahead of the fix only the underside and its outward-facing
    // rim may touch the body. A second lip or a return wall is ambiguous.
    if (part.some(p => along(p.x, p.z) >= -tolerance) && f.ny > -Math.SQRT1_2 &&
        (f.nx * nx + f.nz * nz <= 0.99 || part.some(p => along(p.x, p.z) < depth - tolerance))) return null;
    for (const edge of f.edges) {
      if (!opposite(edge) && clip([edge.p, edge.q], body).length) return null;
    }
  }

  function clear(pos, dx, dz) {
    // This cone bounds total side travel by reach / 4 <= R / 2. Thus the
    // entire swept disc stays in the checked strip, including on a turn.
    if (along(dx, dz) < 4 * Math.abs(across(dx, dz))) return null;
    return along(pos.x + dx - x, pos.z + dz - z) >= depth + tolerance + R;
  }
  return Object.assign(clear, { overhead: true });
}

module.exports = { overhead };
