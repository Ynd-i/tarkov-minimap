'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { replay, summary } = require('../scripts/replay-tracking');
const { wallsAt } = require('../src/collisions');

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
