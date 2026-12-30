'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { spawnSync } = require('node:child_process');
const { trials, runTrial } = require('../scripts/lab/guidance-check');

const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-6, a + ' expected ' + b);
const run = (name, fixMs = 1000) => runTrial(trials.find(t => t.name === name && t.fixMs === fixMs));

test('a late photo scores the old guide at capture time, then replays the following steps', () => {
  const { frames, checks } = run('wall');
  const at = ms => frames.find(f => f.t === ms);
  near(at(1000).actual.z, 2.1);
  near(at(1000).baseline.z, 3);
  near(at(1000).guided.z, 2.1);
  near(at(1250).baseline.z, 3);
  near(at(1300).baseline.z, 2.1);
  near(at(1300).guided.x, 0.9);
  assert.equal(checks[0].t, 1000);
  near(checks[0].baselineM, 0.9);
  near(checks[0].guidedM, 0);
  assert.ok(checks[0].mapped && checks[0].contact);
});

test('a closed map door can worsen an otherwise exact walk through an open door', () => {
  const open = run('door-clear', 10000), wrong = run('door-blocked', 10000);
  for (const [i, f] of open.frames.entries()) {
    assert.deepEqual(f.actual, wrong.frames[i].actual);
    assert.deepEqual(f.baseline, wrong.frames[i].baseline);
    near(f.guided.z, f.actual.z);
  }
  near(open.frames.at(-1).actual.z, 30);
  assert.equal(open.summary.contacts, 0);
  assert.ok(wrong.summary.worse > 0 && wrong.summary.meanSavedM < 0);
  near(wrong.summary.maxAdjustmentM, 1.5);
  near(wrong.summary.maxLossM, 1.5);
  assert.equal(wrong.summary.worstTimeMs, 1200);
  near(wrong.checks[0].guidedM, 0);
  assert.equal(wrong.summary.contacts, 1);
});

test('unsupported starts, other floors and an omitted wall stay in the comparison', () => {
  const slide = run('slide');
  near(slide.frames.at(-1).guided.yaw, 90);
  assert.ok(slide.summary.improved > 0);
  near(slide.summary.peakGuidedM, 0);
  for (const name of ['no-floor', 'upstairs', 'missing']) {
    const { summary } = run(name);
    assert.equal(summary.unchanged, 200);
    assert.equal(summary.contacts, 0);
    assert.equal(summary.mapped, name === 'no-floor' ? 0 : 10);
    assert.ok(summary.meanBaselineM > 0);
  }
});

test('clearance allows a later contact and sustained pressure releases the guide', () => {
  const departure = run('overlap', 10000);
  near(departure.frames[0].guided.z, 0.15);
  assert.equal(departure.summary.mapped, 1);
  assert.ok(departure.summary.improved > 0);
  const hold = run('hold', 10000);
  assert.ok(hold.summary.improved > 0);
  const later = hold.frames.find(f => f.t === 2000);
  assert.ok(later.baseline.z > later.actual.z + 5);
  near(later.guided.z, later.baseline.z);
});

test('every timestamp has one paired estimate, separate from the pre-fix checks', () => {
  assert.ok(run('offset').summary.worse > 0);
  for (const trial of trials) {
    const { summary, frames, checks } = runTrial(trial);
    assert.equal(frames.length, 200);
    assert.equal(summary.frames, summary.improved + summary.worse + summary.unchanged);
    assert.equal(summary.frames, frames.length);
    assert.equal(summary.checks, 10000 / trial.fixMs);
    for (const [i, check] of checks.entries()) {
      assert.equal(check.t, (i + 1) * trial.fixMs);
      const frame = frames.find(f => f.t === check.t);
      near(check.baselineM, frame.baselineM);
      near(check.guidedM, frame.guidedM);
    }
    assert.ok(summary.contacts <= summary.mapped && summary.mapped <= summary.checks);
    const gap = (p, q) => Math.hypot(p.x - q.x, p.z - q.z);
    let saved = 0;
    for (const [i, f] of frames.entries()) {
      assert.equal(f.t, 50 * (i + 1));
      assert.ok(gap(f.guided, f.baseline) <= 1.5 + 1e-8);
      assert.equal(f.baseline.yaw, f.guided.yaw);
      saved += gap(f.actual, f.baseline) - gap(f.actual, f.guided);
    }
    near(summary.meanSavedM, saved / frames.length);
  }
});

test('the CLI selects one scenario at both fix intervals and rejects an unknown name', () => {
  const cli = (...args) => spawnSync(process.execPath, [require.resolve('../scripts/lab/guidance-check'), ...args], { encoding: 'utf8' });
  const result = cli('--case', 'wall', '--json');
  assert.equal(result.status, 0, result.stderr);
  const report = JSON.parse(result.stdout);
  assert.deepEqual(report.rows.map(r => [r.name, r.fixMs]), [['wall', 1000], ['wall', 10000]]);
  assert.ok(report.rows.every(r => r.meanSavedM > 0));
  assert.equal(cli('--case', 'absent').status, 1);
});
