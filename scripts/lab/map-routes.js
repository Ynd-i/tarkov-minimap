'use strict';

// Width and height are lab assumptions. Each box covers at most 15 cm
// of the shorter axis of a diagonal, leaving the space beside it open.
function boxes(segments) {
  const walls = [];
  for (const [x, z, endX, endZ] of segments) {
    const dx = endX - x, dz = endZ - z;
    if (!dx && !dz) continue;
    const count = Math.max(1, Math.ceil(Math.min(Math.abs(dx), Math.abs(dz)) / 0.15));
    for (let i = 0; i < count; i++) {
      const ax = x + dx * i / count, bx = x + dx * (i + 1) / count;
      const az = z + dz * i / count, bz = z + dz * (i + 1) / count;
      walls.push({ x1: Math.min(ax, bx) - 0.1, x2: Math.max(ax, bx) + 0.1,
        z1: Math.min(az, bz) - 0.1, z2: Math.max(az, bz) + 0.1, height: 2 });
    }
  }
  return walls;
}

// Clip the source segment before subdivision so a long fence crossing
// the test area cannot expand the view to the size of the whole map.
function clip([x, z, endX, endZ], cx, cz, halfX, halfZ) {
  const dx = endX - x, dz = endZ - z;
  let first = 0, last = 1;
  for (const [offset, delta, half] of [[cx - x, dx, halfX], [cz - z, dz, halfZ]]) {
    if (!delta) {
      if (Math.abs(offset) > half) return null;
      continue;
    }
    const a = (offset - half) / delta, b = (offset + half) / delta;
    first = Math.max(first, Math.min(a, b));
    last = Math.min(last, Math.max(a, b));
    if (first > last) return null;
  }
  return [x + first * dx, z + first * dz, x + last * dx, z + last * dz];
}

const prepared = new WeakMap();

function approachesFor(layer) {
  const approaches = [];
  for (const target of layer.segments) {
    const [x1, z1, x2, z2] = target;
    if (Math.hypot(x2 - x1, z2 - z1) < 1) continue;
    const x = (x1 + x2) / 2, z = (z1 + z2) / 2;
    const width = Math.abs(x2 - x1), depth = Math.abs(z2 - z1);
    const horizontal = width >= depth;
    for (const side of [1, -1]) {
      const dx = horizontal ? 0 : side, dz = horizontal ? side : 0;
      const yaw = Math.atan2(dx, dz) * 180 / Math.PI;
      const start = { x: x - 4 * dx, z: z - 4 * dz, yaw };
      // Check the approach against the source lines independently of both
      // movement engines. Allow for the player, wall thickness and box steps.
      if (layer.segments.some(s => s !== target && clip(s, x - 2 * dx, z - 2 * dz,
        2 * Math.abs(dx) + 0.6, 2 * Math.abs(dz) + 0.6))) continue;
      const friend = [-3, 3, -2, 2].map(d => ({ x: start.x + d * dz, z: start.z - d * dx, yaw }))
        .find(p => !layer.segments.some(s => clip(s, p.x, p.z, 0.6, 0.6)));
      if (!friend) continue;
      const segments = layer.segments.map(s => clip(s, x, z, 16, 16)).filter(Boolean);
      // Favour a straight run with other landmarks in view over an isolated long fence.
      const major = Math.max(width, depth), minor = Math.min(width, depth);
      const score = Math.min(8, major) + Math.min(8, segments.length) - 5 * minor / major;
      approaches.push({ start, friend, segments, target, score });
      break;
    }
  }
  approaches.sort((a, b) => b.score - a.score);
  return approaches;
}

function route(layer, index = 0) {
  if (!prepared.has(layer)) prepared.set(layer, approachesFor(layer));
  const approaches = prepared.get(layer);
  if (!approaches.length) throw new RangeError('No clear approach on ' + layer.map + ' / ' + layer.layer);
  if (!Number.isInteger(index) || !approaches[index]) throw new RangeError('Unknown approach ' + index);
  const { start, friend, segments, target } = approaches[index];
  return { start, friend, walls: boxes(segments), segments, target, count: approaches.length };
}

module.exports = { boxes, clip, route, approachesFor };
