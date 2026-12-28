'use strict';

// Build one compact, replaceable sidecar per TGEO. The live reader never
// imports worker_threads or loads a full vertex array.
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { Worker, isMainThread, workerData, parentPort } = require('node:worker_threads');
const { CELL, GLOBAL, MIN_CELL, MAX_CELL, HEADER, HASH, PAGE, ID_PAGE, MAX_CELLS, MAX_IDS,
  hash, cellKey, paths, read, source, layout } = require('../../src/tgeo-index').format;

function build(fd, info) {
  const { vertices, triangles, mtime } = info;
  const xyz = read(fd, 16, new Float32Array(vertices * 3));
  for (let i = 0; i < xyz.length; i++) {
    if (!Number.isFinite(xyz[i])) throw new Error('Nonfinite TGEO vertex');
  }
  const digests = [];
  for (let i = 0; i < xyz.length; i += ID_PAGE) digests.push(hash(xyz.subarray(i, i + ID_PAGE)));
  const offsets = new Map(), faces = new Uint32Array(ID_PAGE);
  let total = 0;
  // Count first, then fill a single typed array. Avoid a JS object or
  // dynamically growing array per triangle on 20+ million triangle maps.
  function scan(ids) {
    function insert(key, id) {
      const offset = offsets.get(key) || 0;
      if (ids) ids[offset] = id;
      else if (++total > MAX_IDS) throw new Error('Too many TGEO cell references');
      offsets.set(key, offset + 1);
    }
    for (let first = 0; first < triangles; first += PAGE) {
      const page = faces.subarray(0, Math.min(triangles - first, PAGE) * 3);
      read(fd, 16 + 12 * (vertices + first), page);
      const digest = hash(page);
      if (!ids) digests.push(digest);
      else if (!digest.equals(digests[Math.ceil(vertices / PAGE) + first / PAGE])) {
        throw new Error('TGEO changed during indexing');
      }
      for (let at = 0, id = first; at < page.length; at += 3, id++) {
        const a = page[at] * 3, b = page[at + 1] * 3, c = page[at + 2] * 3;
        if (Math.max(a, b, c) >= xyz.length) throw new Error('Invalid TGEO vertex index');
        const x1 = Math.floor(Math.min(xyz[a], xyz[b], xyz[c]) / CELL);
        const x2 = Math.floor(Math.max(xyz[a], xyz[b], xyz[c]) / CELL);
        const z1 = Math.floor(Math.min(xyz[a + 2], xyz[b + 2], xyz[c + 2]) / CELL);
        const z2 = Math.floor(Math.max(xyz[a + 2], xyz[b + 2], xyz[c + 2]) / CELL);
        // Keep huge or out-of-range surfaces without filling millions of cells.
        if (x1 < MIN_CELL || x2 > MAX_CELL || z1 < MIN_CELL || z2 > MAX_CELL || (x2 - x1 + 1) * (z2 - z1 + 1) > 64) {
          insert(GLOBAL, id);
        } else {
          for (let x = x1; x <= x2; x++) for (let z = z1; z <= z2; z++) insert(cellKey(x, z), id);
        }
      }
      if (offsets.size > MAX_CELLS) throw new Error('Too many TGEO cells');
    }
  }
  scan(null);
  const cells = offsets.size, globals = offsets.get(GLOBAL) || 0;
  const fmt = layout(info, cells, total);
  const meta = Buffer.alloc(fmt.data);
  meta.write('TGI1');
  meta.writeUInt32LE(vertices, 4);
  meta.writeUInt32LE(triangles, 8);
  meta.writeUInt32LE(cells, 12);
  meta.writeUInt32LE(total, 16);
  meta.writeUInt32LE(CELL, 20);
  meta.writeBigInt64LE(mtime, 24);
  let pos = HEADER, start = 0;
  for (const key of Uint32Array.from(offsets.keys()).sort()) {
    meta.writeUInt32LE(key, pos);
    meta.writeUInt32LE(start, pos + 4);
    const count = offsets.get(key);
    offsets.set(key, start);
    pos += 8;
    start += count;
  }
  meta.writeUInt32LE(start, pos);
  const ids = new Uint32Array(total);
  scan(ids);
  for (let i = 0; i < ids.length; i += ID_PAGE) digests.push(hash(ids.subarray(i, i + ID_PAGE)));
  for (let i = 0; i < digests.length; i++) digests[i].copy(meta, fmt.hashes + i * HASH);
  hash(meta.subarray(0, fmt.checksum)).copy(meta, fmt.checksum);
  return { meta, ids, cells, globals, size: fmt.size };
}

function buildIndex(root, preset, expected) {
  const files = paths(root, preset);
  const fd = fs.openSync(files.map, 'r');
  try {
    const info = source(fd);
    if (expected && (expected.vertices !== info.vertices || expected.triangles !== info.triangles)) {
      throw new Error('TGEO counts differ from manifest');
    }
    const { meta, ids, cells, globals, size } = build(fd, info);
    fs.mkdirSync(path.dirname(files.index), { recursive: true });
    const temp = files.index + '.' + randomUUID() + '.tmp';
    const out = fs.openSync(temp, 'wx');
    try {
      try {
        fs.writeFileSync(out, meta);
        fs.writeFileSync(out, ids);
        fs.fsyncSync(out);
      } finally { fs.closeSync(out); }
      const current = fs.statSync(files.map, { bigint: true });
      if (current.size !== info.size || current.mtimeNs !== info.mtime) throw new Error('TGEO changed during indexing');
      fs.renameSync(temp, files.index);
    } catch (e) {
      fs.rmSync(temp, { force: true });
      throw e;
    }
    return { preset, vertices: info.vertices, triangles: info.triangles, cells, globals, references: ids.length, size };
  } finally { fs.closeSync(fd); }
}

function runWorker(root, preset, expected) {
  return new Promise((resolve, reject) => {
    const worker = new Worker(__filename, { workerData: { root, preset, expected } });
    let result;
    worker.on('message', data => { result = data; });
    worker.on('error', reject);
    worker.on('exit', code => code || !result ? reject(new Error('Worker exited ' + code)) : resolve(result));
  });
}

const usage = 'Usage: node scripts/lab/index-tgeo.js [import-dir] [--map preset ...] [--jobs 1-4]';
async function main(args) {
  const requested = new Set();
  let dir, jobs = 2;
  while (args.length) {
    const arg = args.shift();
    if (arg === '--help') return console.log(usage);
    if (arg === '--jobs') jobs = Number(args.shift());
    else if (arg === '--map' && args.length) requested.add(args.shift());
    else if (arg.startsWith('-') || dir) throw new Error(usage);
    else dir = arg;
  }
  if (!Number.isInteger(jobs) || jobs < 1 || jobs > 4) throw new Error(usage);
  const root = dir ? path.resolve(dir) : path.resolve(__dirname, '../../dist/lab/import');
  const file = path.join(root, 'manifest.json');
  if (fs.statSync(file).size > 16 * 1024 * 1024) throw new Error('TGEO manifest exceeds 16 MiB');
  const manifest = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (manifest?.format !== 'TGEO' || manifest.version !== 1 || !manifest.maps || typeof manifest.maps !== 'object' ||
      Array.isArray(manifest.maps)) throw new Error('Expected TGEO version 1 manifest');
  const queue = [];
  for (const key of requested) if (!Object.hasOwn(manifest.maps, key)) throw new Error('Unknown preset ' + key);
  for (const [key, row] of Object.entries(manifest.maps)) {
    if (requested.size && !requested.has(key)) continue;
    paths(root, key);
    if (['failed', 'missing'].includes(row?.status)) { console.log('Skipped', key, row.status); continue; }
    if (!['exported', 'partial'].includes(row?.status)) throw new Error('Invalid status for ' + key);
    queue.push(key);
  }
  if (!queue.length) throw new Error('No usable maps in selection');
  let count = 0, triangles = 0, bytes = 0;
  async function consume() {
    while (queue.length) {
      const key = queue.shift(), row = manifest.maps[key];
      try {
        const result = await runWorker(root, key, row);
        count++;
        triangles += result.triangles;
        bytes += result.size;
        console.log(key, row.status, result.triangles, 'triangles,', result.cells, 'cells,', result.globals, 'global,', result.size, 'bytes');
      } catch (e) {
        console.error(key + ':', e.message);
        process.exitCode = 1;
      }
    }
  }
  await Promise.all(Array.from({ length: Math.min(jobs, queue.length) }, consume));
  console.log('Indexed', count, 'maps,', triangles, 'triangles,', bytes, 'bytes');
}

if (require.main === module) {
  if (!isMainThread) parentPort.postMessage(buildIndex(workerData.root, workerData.preset, workerData.expected));
  else main(process.argv.slice(2)).catch(e => { console.error(e.message); process.exitCode = 1; });
}

module.exports = { buildIndex };
