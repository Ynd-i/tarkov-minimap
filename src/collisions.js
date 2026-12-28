'use strict';

const fs = require('node:fs');
const path = require('node:path');

function readCollisionMaps(root) {
  let data;
  try {
    data = JSON.parse(fs.readFileSync(path.join(root, 'collisions.json'), 'utf8'));
  } catch (e) {
    if (e.code === 'ENOENT') return { maps: {}, sessions: {} };
    throw e;
  }
  const { maps, sessions = {} } = data || {};
  const record = value => value && typeof value === 'object' && !Array.isArray(value);
  if (!record(maps) || !record(sessions) || Object.values(sessions).some(key => typeof key !== 'string')) {
    throw new Error('Expected maps and optional session-to-map names in collisions.json');
  }
  for (const [key, walls] of Object.entries(maps)) {
    if (!Array.isArray(walls) || !walls.every(w => record(w) && ['x', 'y', 'z'].every(axis =>
      Number.isFinite(w[axis + '1']) && Number.isFinite(w[axis + '2']) && w[axis + '1'] < w[axis + '2']))) {
      throw new Error('Invalid wall bounds in collisions.json for ' + key);
    }
  }
  return { maps, sessions };
}

function wallsAt(config, key, y) {
  if (!key || !Number.isFinite(y) || !Object.hasOwn(config.maps, key)) return [];
  return config.maps[key].filter(w => y >= w.y1 && y < w.y2);
}

const HALF_WIDTH = 0.30;

// Fraction of a step at which we enter through this face. A fix inside a
// mapped solid wins over the map, so never snap it out to a guessed edge.
function entry(p, d, min, max, q, across, lo, hi) {
  if (Math.abs(d) < 1e-12) return 1;
  const gap = (d > 0 ? min : max) - p;
  const t = Math.abs(gap) < 1e-9 ? 0 : gap / d;
  if (t < 0 || t >= 1) return 1;
  const at = q + t * across;
  return (at > lo || (at === lo && across > 0)) && (at < hi || (at === hi && across < 0)) ? t : 1;
}

// Sweep to the first face and slide the remaining distance along it. A
// second contact can only stop the other component.
function constrain(pos, dx, dz, walls) {
  if (!pos) return null;
  // The private map index supplies local segments on demand. Hand-authored
  // boxes and the drawing simulator keep their original sweep below.
  if (!Array.isArray(walls)) return walls.constrain(pos, dx, dz);
  if (!walls.length) return null;
  let { x, z } = pos;
  for (let pass = 0; pass < 2; pass++) {
    let tx = 1, tz = 1, edgeX, edgeZ;
    for (const w of walls) {
      const left = w.x1 - HALF_WIDTH, right = w.x2 + HALF_WIDTH;
      const bottom = w.z1 - HALF_WIDTH, top = w.z2 + HALF_WIDTH;
      const a = entry(x, dx, left, right, z, dz, bottom, top);
      const b = entry(z, dz, bottom, top, x, dx, left, right);
      if (a < tx) { tx = a; edgeX = dx > 0 ? left : right; }
      if (b < tz) { tz = b; edgeZ = dz > 0 ? bottom : top; }
    }
    if (tx === 1 && tz === 1) return pass ? { x: x + dx, z: z + dz } : null;
    if (tx < tz) {
      x = edgeX; z += dz * tx;
      dx = 0; dz *= 1 - tx;
    } else {
      z = edgeZ; x += dx * tz;
      dz = 0; dx *= 1 - tz;
    }
  }
  return { x, z };
}

module.exports = { readCollisionMaps, wallsAt, constrain, HALF_WIDTH };
