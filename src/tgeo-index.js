'use strict';

// TGI1 stores only a sparse X/Z grid and references into an unchanged TGEO.
// The directory contains sorted (cell, first ID) pairs followed by one end
// offset. Page digests protect the parts of each file actually used in play.
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { createHash } = require('node:crypto');

const CELL = 8, GLOBAL = 0xffffffff, HEADER = 32, HASH = 32;
// Pack two signed cell coordinates into one uint32. Reserve the top
// coordinate so even the furthest regular cell cannot alias GLOBAL.
const MIN_CELL = -32768, MAX_CELL = 32766;
const PAGE = 4096, ID_PAGE = PAGE * 3; // 48 KiB of XYZ, triangle or cell data
const MAX_ROWS = 32 * 1024 * 1024, MAX_CELLS = 1 << 20, MAX_IDS = 64 * 1024 * 1024;
const MAX_QUERY = 4 * 1024 * 1024;
const hash = data => createHash('sha256').update(data).digest();
const cellKey = (x, z) => (x - MIN_CELL) * 65536 + z - MIN_CELL;

function paths(root, preset) {
  if (typeof preset !== 'string' || !/^[a-z0-9][a-z0-9_-]{0,127}$/.test(preset)) {
    throw new Error('Invalid TGEO preset name');
  }
  return { map: path.join(root, 'maps', preset + '.bin'), index: path.join(root, 'index', preset + '.tidx') };
}

function read(fd, offset, target) {
  for (let at = 0; at < target.byteLength;) {
    const n = fs.readSync(fd, target, at, target.byteLength - at, offset + at);
    if (!n) throw new Error('Truncated TGEO data or index');
    at += n;
  }
  return target;
}

function source(fd) {
  if (os.endianness() !== 'LE') throw new Error('TGEO requires a little-endian host');
  const stat = fs.fstatSync(fd, { bigint: true });
  if (!stat.isFile()) throw new Error('Expected a TGEO file');
  const header = read(fd, 0, Buffer.alloc(16));
  if (header.toString('latin1', 0, 4) !== 'TGEO' || header.readUInt32LE(4) !== 1) {
    throw new Error('Expected TGEO version 1');
  }
  const vertices = header.readUInt32LE(8), triangles = header.readUInt32LE(12);
  if (vertices < 3 || !triangles || Math.max(vertices, triangles) > MAX_ROWS ||
      stat.size !== BigInt(16 + 12 * (vertices + triangles))) throw new Error('Invalid TGEO counts or size');
  return { vertices, triangles, mtime: stat.mtimeNs, size: stat.size };
}

function layout({ vertices, triangles }, cells, ids) {
  if (!cells || cells > MAX_CELLS || ids < triangles || ids > MAX_IDS) throw new Error('Invalid TGEO index counts');
  const facePage = Math.ceil(vertices / PAGE);
  const idPage = facePage + Math.ceil(triangles / PAGE);
  const hashes = HEADER + 4 * (2 * cells + 1);
  const checksum = hashes + HASH * (idPage + Math.ceil(ids / ID_PAGE));
  const data = checksum + HASH;
  return { facePage, idPage, hashes, checksum, data, size: data + ids * 4 };
}

// Keep a bounded working set even for large terrain maps. Sorted queries
// usually visit consecutive triangles, so fast-path the last page.
function pages(fd, offset, Type, length, digests, limit) {
  const cache = new Map();
  let last = -1, page;
  return number => {
    if (number === last) return page;
    const start = number * ID_PAGE;
    if (start >= length) throw new Error('Invalid TGEO page');
    let data = cache.get(number);
    if (!data) {
      data = read(fd, offset + 4 * start, new Type(Math.min(ID_PAGE, length - start)));
      if (!hash(data).equals(digests.subarray(number * HASH, (number + 1) * HASH))) {
        throw new Error('Corrupt or stale TGEO page. Rebuild the index.');
      }
      if (Type === Float32Array) {
        for (let i = 0; i < data.length; i++) if (!Number.isFinite(data[i])) throw new Error('Nonfinite TGEO vertex');
      }
      if (cache.size === limit) cache.delete(cache.keys().next().value);
      cache.set(number, data);
    }
    last = number;
    page = data;
    return data;
  };
}

function load(map, index) {
  const info = source(map);
  const { vertices, triangles, mtime } = info;
  const stat = fs.fstatSync(index, { bigint: true });
  const h = read(index, 0, Buffer.alloc(HEADER));
  if (h.toString('latin1', 0, 4) !== 'TGI1' || h.readUInt32LE(20) !== CELL) throw new Error('Invalid TGEO index');
  if (h.readUInt32LE(4) !== vertices || h.readUInt32LE(8) !== triangles || h.readBigInt64LE(24) !== mtime) {
    throw new Error('Stale TGEO index. Rebuild it for the current export.');
  }
  const cells = h.readUInt32LE(12), ids = h.readUInt32LE(16);
  const fmt = layout(info, cells, ids);
  if (stat.size !== BigInt(fmt.size)) throw new Error('Invalid TGEO index size');
  const meta = read(index, 0, Buffer.alloc(fmt.data));
  if (!hash(meta.subarray(0, fmt.checksum)).equals(meta.subarray(fmt.checksum))) {
    throw new Error('Corrupt TGEO index directory');
  }
  const table = new Uint32Array(meta.buffer, meta.byteOffset + HEADER, 2 * cells + 1);
  if (table[1] !== 0 || table[cells * 2] !== ids) throw new Error('Invalid TGEO index offsets');
  for (let i = 0; i < cells; i++) {
    const end = i + 1 === cells ? ids : table[2 * i + 3];
    if ((i && table[2 * i] <= table[2 * i - 2]) || table[2 * i + 1] >= end) {
      throw new Error('Unsorted TGEO index directory');
    }
  }
  const hashes = meta.subarray(fmt.hashes, fmt.checksum);
  const points = pages(map, 16, Float32Array, vertices * 3, hashes, 96);
  const faces = pages(map, 16 + 12 * vertices, Uint32Array, triangles * 3, hashes.subarray(fmt.facePage * HASH), 96);
  const refs = pages(index, fmt.data, Uint32Array, ids, hashes.subarray(fmt.idPage * HASH), 32);

  function query(x, z, radius, callback, includeId = false) {
    if (![x, z, radius].every(Number.isFinite) || radius < 0 || radius > 256 || typeof callback !== 'function') {
      throw new RangeError('Expected finite X/Z, a radius of 0–256 m and a triangle callback');
    }
    const sourceStat = fs.fstatSync(map, { bigint: true }), indexStat = fs.fstatSync(index, { bigint: true });
    if (sourceStat.size !== info.size || sourceStat.mtimeNs !== mtime ||
        indexStat.size !== stat.size || indexStat.mtimeNs !== stat.mtimeNs) throw new Error('TGEO files changed during use');
    const ranges = [];
    let total = 0;
    function include(key) {
      let a = 0, b = cells;
      while (a < b) {
        const mid = (a + b) >>> 1;
        if (table[2 * mid] < key) a = mid + 1;
        else b = mid;
      }
      if (a === cells || table[2 * a] !== key) return;
      const start = table[2 * a + 1], end = a + 1 === cells ? ids : table[2 * a + 3];
      total += end - start;
      if (total > MAX_QUERY) throw new RangeError('Too many TGEO candidates. Reduce the query radius.');
      ranges.push([start, end]);
    }
    include(GLOBAL);
    const left = x - radius, right = x + radius, bottom = z - radius, top = z + radius;
    for (let gx = Math.max(MIN_CELL, Math.floor(left / CELL)); gx <= Math.min(MAX_CELL, Math.floor(right / CELL)); gx++) {
      for (let gz = Math.max(MIN_CELL, Math.floor(bottom / CELL)); gz <= Math.min(MAX_CELL, Math.floor(top / CELL)); gz++) {
        include(cellKey(gx, gz));
      }
    }
    const candidates = new Uint32Array(total);
    let at = 0;
    for (const [start, end] of ranges) {
      for (let i = start; i < end;) {
        const page = refs(Math.floor(i / ID_PAGE));
        const offset = i % ID_PAGE, n = Math.min(end - i, page.length - offset);
        candidates.set(page.subarray(offset, offset + n), at);
        at += n;
        i += n;
      }
    }
    // Merge cells in source order. A triangle spanning multiple cells is
    // visited exactly once. Separate, geometrically identical faces survive.
    candidates.sort();
    let count = 0, previous = -1;
    for (const id of candidates) {
      if (id === previous) continue;
      previous = id;
      if (id >= triangles) throw new Error('Invalid TGEO triangle ID');
      const face = faces(Math.floor(id / PAGE)), f = (id % PAGE) * 3;
      const i = face[f], j = face[f + 1], k = face[f + 2];
      if (Math.max(i, j, k) >= vertices) throw new Error('Invalid TGEO vertex index');
      const p = points(Math.floor(i / PAGE)), a = (i % PAGE) * 3;
      const q = points(Math.floor(j / PAGE)), b = (j % PAGE) * 3;
      const r = points(Math.floor(k / PAGE)), c = (k % PAGE) * 3;
      if (Math.min(p[a], q[b], r[c]) > right || Math.max(p[a], q[b], r[c]) < left ||
          Math.min(p[a + 2], q[b + 2], r[c + 2]) > top || Math.max(p[a + 2], q[b + 2], r[c + 2]) < bottom) continue;
      if (includeId) callback(id, p[a], p[a + 1], p[a + 2], q[b], q[b + 1], q[b + 2], r[c], r[c + 1], r[c + 2]);
      else callback(p[a], p[a + 1], p[a + 2], q[b], q[b + 1], q[b + 2], r[c], r[c + 1], r[c + 2]);
      count++;
    }
    return count;
  }
  return { vertices, triangles, query };
}

function openIndex(root, preset) {
  const files = paths(root, preset);
  const map = fs.openSync(files.map, 'r');
  let index, reader, closed = false;
  function close() {
    if (closed) return;
    closed = true;
    reader = null; // Release the page caches even if the caller retains this handle.
    try { fs.closeSync(map); }
    finally { if (index !== undefined) fs.closeSync(index); }
  }
  try {
    index = fs.openSync(files.index, 'r');
    reader = load(map, index);
    return { vertices: reader.vertices, triangles: reader.triangles, close,
      query(x, z, radius, callback) {
        if (closed) throw new Error('TGEO index is closed');
        return reader.query(x, z, radius, callback);
      },
      // The source face number identifies the original collider range even
      // after de-duplicating cells. Keep the nine-coordinate API unchanged.
      queryFaces(x, z, radius, callback) {
        if (closed) throw new Error('TGEO index is closed');
        return reader.query(x, z, radius, callback, true);
      } };
  } catch (e) { close(); throw e; }
}

module.exports = { openIndex, format: { CELL, GLOBAL, MIN_CELL, MAX_CELL, HEADER, HASH, PAGE, ID_PAGE, MAX_CELLS, MAX_IDS,
  hash, cellKey, paths, read, source, layout } };
