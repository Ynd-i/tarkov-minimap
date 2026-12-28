'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { run } = require('../scripts/lab/run');
const { simulate, tape, controls } = require('../scripts/lab/simulate');
const { SPT } = require('../scripts/lab/stamina');
const { check } = require('../scripts/lab/spt-check');

const sprint = controls.W | controls.Shift;
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b);

test('the endurance preset drains, recovers and leaves old replay defaults unchanged', () => {
  const { frames } = run({ scenario: 'stamina' });
  assert.equal(frames[0].actual.stamina, 115);
  assert.equal(frames.filter(f => f.fix).length, 1);
  near(frames[300].actual.stamina, 115 - 14.85 * 4);
  near(frames[360].actual.stamina, frames[300].actual.stamina + 13.5);
  assert.ok(frames.at(-1).baseline.error > 8);
  assert.ok(frames.every(f => f.error < 1e-6 && f.yawError < 1e-6));
  const classic = run({ scenario: 'stamina', options: { spt: 0 } });
  assert.ok(classic.frames.every(f => f.actual.stamina == null && f.estimate.stamina == null));
  assert.deepEqual(classic.frames.map(f => f.estimate), classic.frames.map(f => f.baseline.estimate));
  assert.equal(run({ scenario: 'turns' }).frames[0].actual.stamina, undefined);
});

test('one actor cannot see another actor’s stamina or borrow it from a position fix', () => {
  const inputs = tape([5000, sprint, 20]);
  const replay = options => simulate({ walls: [] },
    { spt: 1, startPercent: 50, fixMs: 2000, lagMs: 300, ...options }, inputs).frames;
  const predicted = replay();
  const aligned = replay({ trackerPercent: 50 });
  assert.ok(predicted[40].yawError > 8);
  assert.equal(predicted[46].fix, true);
  assert.ok(predicted[46].estimate.stamina > predicted[46].actual.stamina + 50);
  for (const [i, f] of predicted.entries()) {
    assert.deepEqual(f.actual, aligned[i].actual);
    assert.deepEqual(f.baseline, aligned[i].baseline);
    near(aligned[i].error, 0);
  }
  const different = replay({ curve: 2, drain: 6 });
  assert.notEqual(different[40].actual.yaw, predicted[40].actual.yaw);
  assert.deepEqual(different[40].estimate, predicted[40].estimate);
});

test('predicted exhaustion latches until release, even with no mouse reports', () => {
  const inputs = tape([29000, sprint], [200, sprint, 30], [300, controls.W], [500, sprint]);
  const { frames } = simulate({ walls: [] }, { spt: 1, fixMs: 0 }, inputs);
  const empty = frames.find(f => f.estimate.stamina === 0);
  assert.equal(empty.t, 28900);
  assert.ok(!empty.actual.sprinting && frames.at(-1).actual.sprinting);
  assert.ok(frames.every(f => f.error < 1e-6 && f.yawError < 1e-6));
});

test('holding aim applies aim sensitivity on the turn that exhausts the sprint', () => {
  const options = { spt: 1, startPercent: 1, trackerPercent: 1, fixMs: 0 };
  const { frames } = simulate({ walls: [] }, options, tape([650, sprint | controls.E, 40]));
  const end = frames.at(-1);
  assert.equal(end.actual.stamina, 0);
  near(end.actual.yaw - frames.at(-2).actual.yaw, 4 * 0.478);
  assert.ok(end.yawError < 0.001);
});

test('SPT contacts end the sprint independently for each predicted wall position', () => {
  const spec = { scenario: 'wall', options: { spt: 1, fixMs: 0 } };
  const exact = run(spec).frames, shifted = run({ ...spec, options: { ...spec.options, wallOffset: 1 } }).frames;
  const i = exact.findIndex(f => f.actual.blocked);
  assert.ok(i > 0 && exact[i].estimate.blocked && !shifted[i].estimate.blocked);
  near(exact[i + 1].estimate.stamina - exact[i].estimate.stamina, 0.225);
  near(shifted[i + 1].estimate.stamina - shifted[i].estimate.stamina, -0.2);
  assert.deepEqual(exact[i + 1].actual, shifted[i + 1].actual);
});

test('invalid stamina options are rejected before replay', () => {
  for (const options of [{ spt: 2 }, { startPercent: -1 }, { curve: 0 }, { capacity: 0 }, { lower: 1.1 },
    { trackerPercent: 101 }, { drain: -1 }, { restore: null }]) {
    assert.throws(() => run({ scenario: 'stamina', options }), RangeError);
  }
});

test('the paired benchmark counts all conditions and refuses empty contact coverage', () => {
  const data = { source: 'test', stamina: SPT, locations: [{ id: 'test', map: 'factory', enabled: true,
    spawns: [0, 180].map(yaw => ({ x: 0, y: 0, z: 0, yaw })) }] };
  assert.throws(() => check(data, []), /contact/);
  const { cases, summary, totals } = check(data,
    [{ map: 'factory', layer: 'Ground_Floor', segments: [[-5, 3, 5, 3]] }]);
  assert.equal(cases.length, 60);
  assert.equal(summary.stamina.runs, 54);
  assert.equal(summary.nonlinear.runs, 36);
  assert.equal(summary.periodic.runs, 27);
  assert.equal(summary.control.runs, 6);
  assert.ok(summary.control.worse > 0);
  assert.ok(summary.stamina.predictedYaw < summary.stamina.fixedYaw);
  assert.equal(totals.clear, 1);
  assert.equal(totals.contacts, 1);
  near(totals.baselineSum, 3.4);
});
