'use strict';

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { probe } = require('../scripts/lab/tgeo');

const start = { x: 0, y: 10, z: -3, yaw: 0 };
function near(a, b) { assert.ok(Math.abs(a - b) < 1e-6, a + ' expected ' + b); }

function fixture(t, points, faces) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tgeo-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'test map.bin');
  const bytes = Buffer.alloc(16 + 12 * (points.length + faces.length));
  bytes.write('TGEO');
  let at = 4;
  for (const n of [1, points.length, faces.length]) at = bytes.writeUInt32LE(n, at);
  for (const p of points) for (const n of p) at = bytes.writeFloatLE(n, at);
  for (const f of faces) for (const n of f) at = bytes.writeUInt32LE(n, at);
  fs.writeFileSync(file, bytes);
  return file;
}

function doorway(t) {
  const points = [], faces = [];
  for (const [left, right, y] of [[-40, -1, 10], [1, 40, 10], [-1, 1, 12]]) {
    const i = points.length;
    points.push([left, y, 0], [right, y, 0], [right, 13, 0], [left, 13, 0]);
    faces.push([i, i + 1, i + 2], [i, i + 2, i + 3]);
  }
  return fixture(t, points, faces);
}

test('a 6 m walk clears the opening, stops at either jamb and detects the lintel at a higher elevation', t => {
  const file = doorway(t);
  const clear = probe(file, start);
  near(clear.actual.z, 3);
  near(clear.estimate.z, 3);
  for (const p of [{ ...start, x: -2 }, { ...start, x: 2 }, { ...start, y: 11 }]) {
    const r = probe(file, p);
    assert.ok(r.actual.blocked && r.estimate.blocked);
    near(r.actual.z, -0.4);
    near(r.error, 0);
    near(r.baselineError, 3.4);
    near(r.baseline.z, 3);
  }
});

test('reaches a face with widely separated vertex indices past a full batch of other triangles', t => {
  const points = Array(300000).fill([55, 10, 0]);
  points[0] = [2, 10, -5];
  points[100000] = [2, 10, 5];
  points[299999] = [2, 12, 0];
  const faces = Array.from({ length: 33000 }, (_, i) => [i * 3 + 1, i * 3 + 2, i * 3 + 3]);
  faces.push([0, 100000, 299999]);
  const r = probe(fixture(t, points, faces), { x: 0, y: 10, z: 0, yaw: 90 });
  near(r.estimate.x, 1.6);
  near(r.baseline.x, 6);
  assert.equal(r.triangles, 33001);
});

test('rejects invalid headers, truncated files, nonfinite vertices and bad triangle indices', t => {
  const file = doorway(t);
  const bytes = fs.readFileSync(file);
  for (const [at, value, reason] of [[0, 0, /TGEO/], [4, 2, /TGEO/], [8, 0xffffffff, /counts/],
    [16, 0x7f800000, /Nonfinite/], [bytes.length - 4, 12, /index/]]) {
    const bad = Buffer.from(bytes);
    bad.writeUInt32LE(value, at);
    fs.writeFileSync(file, bad);
    assert.throws(() => probe(file, start), reason);
  }
  fs.writeFileSync(file, bytes.subarray(0, 5));
  assert.throws(() => probe(file, start), /Truncated/);
});

test('CLI reports local geometry in JSON and fails for missing, empty or invalid input', t => {
  const file = doorway(t);
  const cli = (...args) => spawnSync(process.execPath, [require.resolve('../scripts/lab/tgeo'), ...args], { encoding: 'utf8' });
  const ok = cli(file, '2', '10', '-3', '0', '--json');
  assert.equal(ok.status, 0, ok.stderr);
  near(JSON.parse(ok.stdout).estimate.z, -0.4);
  for (const [arg, message] of [
    [[file + '.missing', '0', '10', '0', '0'], /ENOENT/],
    [[file, '0', '40', '0', '0'], /No collision sections/],
    [[file, '0', '10', '50', '0'], /No collision sections/],
    [[file, '-2', '10', '0', '0'], /Start intersects/],
    [[file, '0', '10', '0', 'NaN'], /Usage/],
  ]) {
    const result = cli(...arg);
    assert.equal(result.status, 1);
    assert.match(result.stderr, message);
    assert.equal(result.stdout, '');
  }
});
