'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { replay, summary } = require('../scripts/replay-tracking');
const { wallsAt } = require('../src/collisions');
const { buildIndex } = require('../scripts/lab/index-tgeo');

// Synthetic input. Walk at 3 m/s into a wall that stops the player at z = 3.
const wall = { x1: -2, x2: 2, z1: 3.3, z2: 4, y1: 1, y2: 2 };
const saved = { facing: { k: 0.1 }, motion: { walk: 3 } };
const shot = (t, z, y = 1) => '# shot ' + t + ' ' + t + ' 2026-01-01[12-00]_0, ' + y + ', ' + z + '_0, 0, 0, 1.png';
const start = ['600 1 0 0 0 1 0 0 0 0', shot(1300, 0), '1300 1 0 0 0 1 0 0 1 0'];
const stopped = [...start, shot(3600, 3), shot(5600, 3)];
const wallsFor = y => wallsAt({ maps: { test: [wall] } }, 'test', y);
function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }

test('paired replay includes stationary fixes and preserves the original movement filter', () => {
  const baseline = replay(stopped, saved, []);
  assert.equal(summary(baseline).moves, 0);
  const pairs = replay(stopped, saved, [], 0, wallsFor);
  assert.equal(pairs.length, 2);
  near(pairs[0].before, 3);
  near(pairs[1].before, 6);
  for (const [i, pair] of pairs.entries()) {
    near(pair.before, baseline[i].error);
    near(pair.after, 0);
    assert.ok(pair.contact);
  }
  const spaced = replay(stopped, saved, [], 3000, wallsFor);
  assert.equal(spaced.length, 1);
  near(spaced[0].before, 9);
  near(spaced[0].after, 0);
});

test('paired replay uses the floor at the start of the interval and the recorded capture lag', () => {
  const lines = [...start, shot(3600, 3, 2), shot(5600, 8.7)];
  const [first, second] = replay(lines, {}, [{ t: 5600, lag: 400 }], 0, wallsFor);
  assert.equal(first.mapped, true);
  near(first.after, 0);
  assert.equal(second.mapped, false);
  near(second.before, 0);
  near(second.after, 0);
});

test('replay CLI reports improvements, regressions and unavailable sessions separately', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'minimap-replay-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const write = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value));
  const cli = (...args) => spawnSync(process.execPath, [require.resolve('../scripts/replay-tracking'), root, ...args], { encoding: 'utf8' });
  write('settings.json', saved);
  for (const [name, lines] of Object.entries({
    blocked: stopped, wrong: [...start, shot(3600, 6)], unknown: stopped,
    empty: [], invalid: [...start, '1400 1 0', shot(3600, 3)],
    upstairs: [start[0], shot(1300, 0, 2), start[2], shot(3600, 6, 2)],
  })) {
    const dir = path.join(root, 'recordings', name);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, 'trace.log'), lines.join('\n'));
  }
  const unavailable = cli('--compare');
  assert.equal(unavailable.status, 1);
  assert.match(unavailable.stderr, /Comparison unavailable/);
  assert.equal(unavailable.stdout, '');
  write('collisions.json', { maps: { test: [wall] },
    sessions: { blocked: 'test', wrong: 'test', empty: 'test', upstairs: 'test', invalid: 'test' } });
  const result = cli('0', '--compare');
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /unknown unavailable/);
  assert.match(result.stderr, /empty unavailable/);
  assert.match(result.stderr, /invalid unavailable/);
  assert.match(result.stderr, /upstairs unavailable/);
  assert.match(result.stdout, /blocked.*4\.50\/6\.00.*0\.00\/0\.00/);
  assert.match(result.stdout, /wrong.*0\.00\/0\.00.*3\.00\/3\.00.*-3\.00/);
  assert.match(result.stdout, /total.*3\.00\/6\.00.*0\.00\/3\.00.*2\.00/);
  assert.match(cli().stdout, /yaw p50\/p90/);
});

test('indexed replay uses camera support, retains screened intervals and reports paired means', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'indexed replay '));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const geometry = path.join(root, 'geometry');
  fs.mkdirSync(path.join(geometry, 'maps'), { recursive: true });
  // Flat floor and a two-metre-high wall. The camera is 1.5 m above the floor.
  const points = [[-8,0,-8], [8,0,-8], [8,0,8], [-8,0,8], [-4,0,3.3], [4,0,3.3], [4,2,3.3], [-4,2,3.3]];
  const faces = [[0,1,2], [0,2,3], [4,5,6], [4,6,7]];
  const bytes = Buffer.alloc(16 + 12 * (points.length + faces.length));
  bytes.write('TGEO');
  let at = 4;
  for (const n of [1, points.length, faces.length]) at = bytes.writeUInt32LE(n, at);
  for (const n of points.flat()) at = bytes.writeFloatLE(n, at);
  for (const n of faces.flat()) at = bytes.writeUInt32LE(n, at);
  fs.writeFileSync(path.join(geometry, 'maps', 'yard-night.bin'), bytes);
  buildIndex(geometry, 'yard-night');

  const write = (name, value) => fs.writeFileSync(path.join(root, name), JSON.stringify(value));
  write('settings.json', saved);
  const trace = (name, z, y, final) => {
    const dir = path.join(root, 'recordings', name);
    fs.mkdirSync(dir, { recursive: true });
    const lines = [start[0], shot(1300, z, y), start[2], shot(2800, final, y)];
    fs.writeFileSync(path.join(dir, 'trace.log'), lines.join('\n'));
    return replay(lines, saved, [])[0].error;
  };
  const expected = [
    trace('wall', 0, 1.5, 3), trace('open', 0, 1.5, 3.6), trace('unsupported', 0, 9, 3.6),
    trace('overlap', 3.3, 1.5, 6.9), trace('inward', 3.2, 1.5, 6.8), trace('outward', 3.4, 1.5, 7),
  ];
  trace('noIndex', 0, 1.5, 3);
  trace('unknown', 0, 1.5, 3);
  const sessions = {
    wall: 'yard-night', open: 'yard-night', unsupported: 'yard-night', overlap: 'yard-night',
    inward: 'yard-night', outward: 'yard-night', noIndex: 'yard', absent: 'yard-night',
  };
  write('sessions.json', sessions);
  const cli = (...args) => spawnSync(process.execPath, [require.resolve('../scripts/replay-tracking'), root, ...args],
    { encoding: 'utf8' });
  const args = ['--geometry', geometry, '--sessions', path.join(root, 'sessions.json')];
  const output = cli(...args, '--json');
  assert.equal(output.status, 0, output.stderr);
  const { mode, intervalSeconds, total, unavailable, sessions: rows } = JSON.parse(output.stdout);
  assert.equal(mode, 'geometry');
  assert.equal(intervalSeconds, 0);
  assert.equal(rows.wall.preset, 'yard-night');
  assert.equal(rows.unsupported.mapped, 0);
  assert.equal(rows.overlap.mapped, 0);
  assert.equal(rows.inward.mapped, 0);
  assert.equal(rows.outward.mapped, 1);
  assert.equal(total.pairs, 6);
  assert.equal(total.mapped, 3);
  assert.equal(total.contacts, 2);
  assert.equal(total.improved, 1);
  assert.equal(total.worse, 1);
  assert.equal(total.unchanged, 4);
  near(total.meanBeforeM, expected.reduce((sum, n) => sum + n, 0) / expected.length);
  near(rows.wall.meanAfterM, 0);
  near(rows.open.meanAfterM, 0.6);
  near(total.meanBeforeM - total.meanAfterM, total.meanSavedM);
  assert.match(unavailable.noIndex, /missing geometry/);
  assert.match(unavailable.unknown, /missing session/);
  assert.match(unavailable.absent, /missing recording/);
  assert.equal(fs.readFileSync(path.join(root, 'settings.json'), 'utf8'), JSON.stringify(saved));
  assert.equal(fs.existsSync(path.join(root, 'collisions.json')), false);

  write('collisions.json', { maps: {}, sessions });
  const fallback = cli('0', '--geometry', geometry, '--json');
  assert.equal(fallback.status, 0, fallback.stderr);
  assert.equal(fallback.stdout, output.stdout);
  assert.match(cli('60', ...args).stderr, /Comparison unavailable/);
  assert.match(cli('--compare', ...args).stderr, /Usage/);
  write('sessions.json', { wall: 1 });
  assert.match(cli(...args).stderr, /JSON object/);
});
