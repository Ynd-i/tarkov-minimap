'use strict';

const fs = require('node:fs');
const os = require('node:os');
const { boxes, clip } = require('./map-routes');
const { simulate, tape, controls } = require('./simulate');

function read(fd, offset, buffer) {
  for (let at = 0; at < buffer.byteLength;) {
    const n = fs.readSync(fd, buffer, at, buffer.byteLength - at, offset + at);
    if (!n) throw new Error('Truncated TGEO file');
    at += n;
  }
}

// TGEO stores all vertices first, then all triangles. Page the vertices
// independently so a large terrain export need not fit in memory.
function vertexReader(fd, count) {
  const pages = new Map(), size = 16384;
  return (index, triangle, at) => {
    if (index >= count) throw new Error('Invalid TGEO vertex index');
    const first = index - index % size;
    let page = pages.get(first);
    if (!page) {
      if (pages.size === 16) {
        const oldest = pages.keys().next().value;
        page = pages.get(oldest);
        pages.delete(oldest);
      } else page = new Float32Array(size * 3);
      const length = Math.min(count - first, size) * 12;
      read(fd, 16 + first * 12, Buffer.from(page.buffer, 0, length));
      pages.set(first, page);
    }
    const i = (index - first) * 3;
    for (let k = 0; k < 3; k++) {
      const coordinate = page[i + k];
      if (!Number.isFinite(coordinate)) throw new Error('Nonfinite TGEO vertex');
      triangle[at + k] = coordinate;
    }
  };
}

function crossing(v, i, j, y) {
  const t = (y - v[i + 1]) / (v[j + 1] - v[i + 1]);
  return [v[i] + t * (v[j] - v[i]), v[i + 2] + t * (v[j + 2] - v[i + 2])];
}

function sections(fd, { x, y, z }) {
  if (os.endianness() !== 'LE') throw new Error('TGEO requires a little-endian host');
  const header = Buffer.alloc(16);
  read(fd, 0, header);
  if (header.toString('latin1', 0, 4) !== 'TGEO' || header.readUInt32LE(4) !== 1) {
    throw new Error('Expected an unpacked TGEO version 1 collision file');
  }
  const vertices = header.readUInt32LE(8), triangles = header.readUInt32LE(12);
  if (vertices < 3 || !triangles || 16 + 12 * (vertices + triangles) !== fs.fstatSync(fd).size) {
    throw new Error('Invalid TGEO counts or size');
  }

  const vertex = vertexReader(fd, vertices);
  const levels = Array.from({ length: 17 }, (_, i) => y + (i + 1) / 10);
  const v = new Float32Array(9), indices = new Uint32Array(3 * 32768);
  const segments = new Set(), walls = [];
  for (let first = 0; first < triangles; first += indices.length / 3) {
    const count = Math.min(indices.length, (triangles - first) * 3);
    read(fd, 16 + 12 * (vertices + first), Buffer.from(indices.buffer, 0, count * 4));
    for (let i = 0; i < count; i += 3) {
      vertex(indices[i], v, 0);
      vertex(indices[i + 1], v, 3);
      vertex(indices[i + 2], v, 6);
      if (Math.min(v[0], v[3], v[6]) > x + 16 || Math.max(v[0], v[3], v[6]) < x - 16 ||
          Math.min(v[2], v[5], v[8]) > z + 16 || Math.max(v[2], v[5], v[8]) < z - 16) continue;
      const bottom = Math.min(v[1], v[4], v[7]), top = Math.max(v[1], v[4], v[7]);
      if (bottom === top || top <= levels[0] || bottom > levels.at(-1)) continue;
      for (const h of levels) {
        if (h < bottom || h >= top) continue;
        const a = (v[1] > h) !== (v[4] > h) ? crossing(v, 0, 3, h) : crossing(v, 0, 6, h);
        const b = (v[4] > h) !== (v[7] > h) ? crossing(v, 3, 6, h) : crossing(v, 0, 6, h);
        const line = clip([...a, ...b], x, z, 16, 16);
        if (!line) continue;
        const [p, q, r, s] = line.map(n => Math.round(n * 10000) / 10000);
        if (p === r && q === s) continue;
        const key = p < r || (p === r && q < s) ? [p, q, r, s] : [r, s, p, q];
        const id = key.join(',');
        if (segments.has(id)) continue;
        segments.add(id);
        walls.push(...boxes([key]));
        if (walls.length > 100000) throw new Error('TGEO test area exceeds 100,000 boxes');
      }
    }
  }
  if (!walls.length) throw new Error('No collision sections in this 32 m window. Check position and floor height.');
  return { vertices, triangles, segments: segments.size, walls };
}

function probe(file, start) {
  const fd = fs.openSync(file, 'r');
  let geometry;
  try { geometry = sections(fd, start); }
  finally { fs.closeSync(fd); }
  const { vertices, triangles, segments, walls } = geometry;
  const { x, z, yaw } = start;
  if (walls.some(w => x > w.x1 - 0.3 && x < w.x2 + 0.3 && z > w.z1 - 0.3 && z < w.z2 + 0.3)) {
    throw new Error('Start intersects a collision section. Choose a clear point on a flat floor.');
  }
  const scene = { start: { x, z, yaw }, walls, friend: { x: x - 7, z, yaw: 0 } };
  const { actual, estimate, baseline, error } = simulate(scene, { fixMs: 0 }, tape([2000, controls.W])).frames.at(-1);
  return { vertices, triangles, segments, boxes: walls.length, start, actual, estimate, baseline: baseline.estimate,
    error, baselineError: baseline.error };
}

if (require.main === module) {
  try {
    const args = process.argv.slice(2);
    const [file, ...coords] = args.filter(arg => arg !== '--json');
    const [x, y, z, yaw] = coords.map(Number);
    if (!file || coords.length !== 4 || coords.some(s => !s.trim()) || ![x, y, z, yaw].every(Number.isFinite)) {
      throw new Error('Usage: node scripts/lab/tgeo.js <map.bin> X FLOOR_Y Z HEADING [--json]');
    }
    const result = probe(file, { x, y, z, yaw: yaw % 360 });
    if (args.includes('--json')) console.log(JSON.stringify(result));
    else {
      console.log(result.triangles, 'triangles,', result.segments, 'local segments across 17 standing heights');
      console.log('Simulated 2 s walk:', result.actual.blocked ? 'blocked' : 'clear',
        'at X', result.actual.x.toFixed(2), 'Z', result.actual.z.toFixed(2));
      console.log('Position error, baseline → with geometry:', result.baselineError.toFixed(2), '→', result.error.toFixed(2), 'm');
    }
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}

module.exports = { probe };
