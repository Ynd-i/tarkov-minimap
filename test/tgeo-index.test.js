'use strict';

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { openIndex } = require('../src/tgeo-index');
const { buildIndex } = require('../scripts/lab/index-tgeo');

function fixture(t, points = [[0, 0, 0], [1, 0, 0], [0, 0, 1]], faces = [[0, 1, 2]]) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'tgeo index '));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.mkdirSync(path.join(root, 'maps'));
  const map = path.join(root, 'maps', 'yard.bin');
  const index = path.join(root, 'index', 'yard.tidx');
  const bytes = Buffer.alloc(16 + 12 * (points.length + faces.length));
  bytes.write('TGEO');
  let at = 4;
  for (const n of [1, points.length, faces.length]) at = bytes.writeUInt32LE(n, at);
  for (const p of points) for (const n of p) at = bytes.writeFloatLE(n, at);
  for (const f of faces) for (const n of f) at = bytes.writeUInt32LE(n, at);
  fs.writeFileSync(map, bytes);
  const open = () => {
    const reader = openIndex(root, 'yard');
    t.after(reader.close);
    return reader;
  };
  return { root, bytes, map, index, open };
}

test('matches a full X/Z scan including cell edges, all heights, slopes and very large faces', t => {
  const points = [
    [-16, 3, -9], [8, 3, -8], [-7, 3, 10],
    [0, -12, -8], [0, -7, 4], [8, 30, 0],
    [-1000, 0, 5], [1000, 1, 5], [0, 7, 5],
    [400000, 1, -8], [400001, 2, -8], [400000, 1, -9],
  ];
  const faces = [[0, 1, 2], [3, 4, 5], [0, 1, 2], [6, 7, 8], [9, 10, 11]];
  const { root, open } = fixture(t, points, faces);
  assert.equal(buildIndex(root, 'yard').globals, 2);
  const reader = open();
  assert.equal(reader.vertices, points.length);
  assert.equal(reader.triangles, faces.length);
  const identified = [];
  reader.queryFaces(0, 0, 12, (id, ...p) => identified.push([id, ...p]));
  assert.deepEqual(identified, faces.slice(0, 4).map((f, id) => [id, ...f.flatMap(i => points[i])]));
  for (const x of [-25, -16, -8, 0, 8, 17, 400000]) for (const z of [-8, 0, 5, 10, 12]) {
    for (const r of [0, 0.5, 4, 12]) {
      const expected = faces.map(f => f.map(i => points[i])).filter(pts =>
        pts.some(p => p[0] <= x + r) && pts.some(p => p[0] >= x - r) &&
        pts.some(p => p[2] <= z + r) && pts.some(p => p[2] >= z - r)).map(row => row.flat());
      const actual = [];
      const n = reader.query(x, z, r, (...p) => actual.push(p));
      assert.equal(n, expected.length);
      assert.deepEqual(actual, expected);
    }
  }
  reader.close();
  assert.throws(() => reader.queryFaces(0, 0, 0, () => {}), /closed/);
});

test('the lab scores wall contact at the same precision as an indexed TGEO', t => {
  const { trials, runTrial } = require('../scripts/lab/guidance-check');
  const trial = trials.find(row => row.name === 'wall' && row.fixMs === 1000);
  const { root, open } = fixture(t, [
    [-40, 0, -40], [-40, 0, 40], [40, 0, 40], [40, 0, -40],
    [-40, 0, 2.4], [-40, 2, 2.4], [40, 2, 2.4], [40, 0, 2.4],
  ], [[0, 1, 2], [2, 3, 0], [4, 5, 6], [6, 7, 4]]);
  buildIndex(root, 'yard');
  const reader = open();
  const indexed = runTrial(trial, reader);
  reader.close();
  assert.ok(indexed.summary.contacts > 0);
  assert.deepEqual(runTrial(trial).checks, indexed.checks);
});

test('walks multiple pages of IDs, distant vertices and the final short page without reading unrelated pages', t => {
  const points = Array(70000).fill([100, 4, 100]);
  points[0] = [1, 0, 1];
  points[21000] = [2, 1, 2];
  points[69999] = [3, 2, 3];
  const faces = Array(12300).fill([0, 21000, 69999]).concat([[4, 5, 6]]);
  const { root, open } = fixture(t, points, faces);
  buildIndex(root, 'yard');
  const read = t.mock.method(fs, 'readSync');
  const reader = open();
  assert.equal(reader.query(1, 1, 1, (x, y, z, bx, by, bz, cx, cy, cz) => {
    assert.equal(x + y + z + bx + by + bz + cx + cy + cz, 15);
  }), 12300);
  const reads = read.mock.callCount();
  assert.ok(read.mock.calls.reduce((sum, { result }) => sum + result, 0) < 500000);
  assert.equal(reader.query(1, 1, 1, () => {}), 12300);
  assert.equal(read.mock.callCount(), reads);
  assert.equal(reader.query(100, 100, 0, () => {}), 1);
});

test('rejects invalid sources before replacing a good index', t => {
  const { root, map, bytes, index } = fixture(t);
  buildIndex(root, 'yard');
  const previous = fs.readFileSync(index);
  for (const [offset, value, reason] of [[0, 0, /version/], [4, 2, /version/], [8, 0xffffffff, /counts/],
    [12, 0, /counts/], [16, 0x7f800000, /Nonfinite/], [bytes.length - 4, 3, /vertex index/]]) {
    const bad = Buffer.from(bytes);
    bad.writeUInt32LE(value, offset);
    fs.writeFileSync(map, bad);
    assert.throws(() => buildIndex(root, 'yard'), reason);
    assert.deepEqual(fs.readFileSync(index), previous);
  }
  fs.writeFileSync(map, bytes.subarray(0, 9));
  assert.throws(() => buildIndex(root, 'yard'), /Truncated/);
  assert.deepEqual(fs.readdirSync(path.dirname(index)), ['yard.tidx']);
});

test('detects damaged directories, ID pages and modified data even with preserved timestamps', t => {
  const { root, index, bytes, map, open } = fixture(t);
  const stamp = 1730000000;
  fs.utimesSync(map, stamp, stamp);
  buildIndex(root, 'yard');
  const saved = fs.readFileSync(index);
  for (const [offset, reason] of [[0, /Invalid/], [12, /counts|size/], [32, /directory/]]) {
    const bad = Buffer.from(saved);
    bad[offset] ^= 1;
    fs.writeFileSync(index, bad);
    assert.throws(open, reason);
  }
  fs.writeFileSync(index, saved.subarray(0, saved.length - 1));
  assert.throws(open, /size/);
  const bad = Buffer.from(saved);
  bad[bad.length - 1] ^= 1;
  fs.writeFileSync(index, bad);
  const query = reader => reader.query(0, 0, 1, () => assert.fail('damaged face was delivered'));
  assert.throws(() => query(open()), /Corrupt/);
  fs.writeFileSync(index, saved);
  for (const offset of [16, bytes.length - 4]) {
    const changed = Buffer.from(bytes);
    changed[offset] ^= 1;
    fs.writeFileSync(map, changed);
    fs.utimesSync(map, stamp, stamp);
    assert.throws(() => query(open()), /Corrupt/);
  }
  fs.writeFileSync(map, bytes);
  fs.utimesSync(map, stamp, stamp);
  const live = open();
  assert.equal(live.query(0, 0, 1, () => {}), 1);
  fs.utimesSync(map, stamp, stamp + 1);
  assert.throws(() => query(live), /changed/);
  assert.throws(open, /Stale/);
});

test('bounds queries, validates presets and permits repeated close', t => {
  const { root, open } = fixture(t);
  for (const key of ['../other', '..\\other', 'yard.bin', 'foo/bar', '', null]) {
    assert.throws(() => openIndex(root, key), /preset/);
    assert.throws(() => buildIndex(root, key), /preset/);
  }
  assert.throws(open, { code: 'ENOENT' });
  buildIndex(root, 'yard');
  const reader = open();
  for (const args of [[NaN, 0, 0], [0, Infinity, 4], [0, 0, -1], [1, 1, 1e6]]) {
    assert.throws(() => reader.query(...args, () => {}), RangeError);
  }
  assert.throws(() => reader.query(0, 0, 3, () => { throw new Error('test callback'); }), /test callback/);
  reader.close();
  reader.close();
  assert.throws(() => reader.query(0, 0, 1, () => {}), /closed/);
});

test('CLI indexes complete and partial maps, skips absent maps and reports mismatches', t => {
  const { root, map } = fixture(t);
  const manifest = { format: 'TGEO', version: 1, maps: {
    yard: { status: 'exported', vertices: 3, triangles: 1 },
    'yard-alt': { status: 'partial', vertices: 3, triangles: 1 },
    empty: { status: 'failed' }, missing: { status: 'missing' },
  } };
  fs.copyFileSync(map, path.join(root, 'maps/yard-alt.bin'));
  const invoke = (...args) => {
    fs.writeFileSync(path.join(root, 'manifest.json'), JSON.stringify(manifest));
    return spawnSync(process.execPath, [require.resolve('../scripts/lab/index-tgeo'), root, ...args], { encoding: 'utf8' });
  };
  const result = invoke('--jobs', '2');
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Indexed 2 maps, 2 triangles/);
  assert.deepEqual(fs.readdirSync(path.join(root, 'index')).sort(), ['yard-alt.tidx', 'yard.tidx']);
  manifest.maps.yard.triangles = 2;
  assert.equal(invoke('--map', 'yard-alt').status, 0);
  assert.match(invoke('--map', 'yard').stderr, /counts differ/);
  assert.match(invoke('--map', 'wrong').stderr, /Unknown preset/);
  assert.match(invoke('--jobs', '0').stderr, /Usage/);
});
