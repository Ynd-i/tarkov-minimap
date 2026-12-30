'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { KEY } = require('../src/motion');
const { run } = require('../scripts/lab/run');
const { trials, runTrial } = require('../scripts/lab/guidance-check');
const { STEP_MS } = require('../scripts/lab/world');

function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }
function at(scenario, options) {
  const { frames } = run({ scenario, options });
  return ms => frames[ms / STEP_MS];
}

test('one sweep turns 90° at rest and walking, then 45° at sprint pace', () => {
  const frame = at('turns');
  near(frame(1000).actual.yaw, 90);
  near(frame(2000).actual.yaw, -180);
  near(frame(3500).actual.yaw, -135);
  near(frame(3500).error, 0);
  near(frame(3500).yawError, 0);
  const faster = at('turns', { k: 0.11 });
  near(faster(1000).yawError, 9);
  near(faster(1000).estimate.yaw, 90);
  const calibrated = at('turns', { k: 0.11, trackerK: 0.11 });
  assert.deepEqual(faster(3500).actual, calibrated(3500).actual);
  assert.ok(faster(3500).error > 3);
  near(calibrated(3500).error, 0);
});

test('the sprint limit applies per tick in the world even when the tracker allows a burst', () => {
  const frame = at('flick');
  near(frame(550).actual.yaw - frame(500).actual.yaw, -21);
  near(frame(550).yawError, 9);
  near(frame(650).yawError, 21);
  const slower = at('flick', { sprintCap: 200 });
  near(slower(550).actual.yaw - slower(500).actual.yaw, -10);
  near(slower(550).estimate.yaw, frame(550).estimate.yaw);
});

test('known walls stop and slide before the baseline receives a delayed fix', () => {
  const frame = at('wall');
  assert.equal(frame(2000).actual.blocked, true);
  near(frame(2000).actual.z, 5.7);
  assert.equal(frame(2000).estimate.blocked, true);
  near(frame(2000).estimate.z, 5.7);
  near(frame(2000).baseline.estimate.z, 3 * 0.15 + 6.5 * 1.85);
  assert.equal(frame(2000).landing.hit, 'wall');
  assert.equal(frame(2000).prediction.hit, 'wall');
  assert.equal(frame(2000).baseline.prediction.hit, 'ground');
  near(frame(3500).estimate.x, 3 / Math.SQRT2);
  near(frame(3500).estimate.z, 5.7);
  assert.ok(frame(4000).friendError < 0.05);
  assert.ok(frame(4000).baseline.friendError > 2);
  assert.ok(frame(4250).baseline.error > 12);
  near(frame(4250).error, 0);
  assert.equal(frame(4300).fix, true);
  near(frame(4300).baseline.estimate.z, frame(4000).actual.z + 0.9);
  near(frame(4300).error, 0);
  const blind = at('wall', { fixMs: 0 });
  assert.ok(blind(8000).baseline.error > 12);
  near(blind(8000).error, 0);
  assert.deepEqual(blind(8000).actual, frame(8000).actual);
});

test('an imperfect wall shifts only the mapped prediction and the next fix takes priority', () => {
  const frame = at('wall', { wallOffset: 0.5 });
  const exact = at('wall');
  assert.deepEqual(frame(2000).actual, exact(2000).actual);
  assert.deepEqual(frame(2000).baseline, exact(2000).baseline);
  near(frame(2000).estimate.z, 6.2);
  near(frame(4250).error, 0.5);
  near(frame(4300).error, 0);
});

test('open door playback matches the false wall trial with and without a mid-walk fix', () => {
  for (const fixMs of [10000, 1000]) {
    const trial = trials.find(t => t.name === 'door-blocked' && t.fixMs === fixMs);
    const options = fixMs === 10000 ? undefined : { fixMs };
    const { frames } = run({ scenario: 'door', options });
    const expected = runTrial(trial).frames;
    assert.equal(frames.length, expected.length + 1);
    for (const [i, f] of expected.entries()) {
      const replay = frames[i + 1];
      assert.equal(replay.t, f.t);
      assert.deepEqual(replay.actual, f.actual);
      near(replay.error, f.guidedM);
      near(replay.baseline.error, f.baselineM);
      near(replay.estimate.yaw, f.guided.yaw);
    }
  }
});

test('the guide releases both markers while hard stops keep them at the mapped door', () => {
  const guided = at('door'), hard = at('door', { guidance: 0 });
  assert.ok(guided(1200).estimate.blocked && !guided(1200).actual.blocked);
  near(guided(1200).error, 1.5);
  assert.ok(guided(1200).marker.z < guided(1200).baseline.marker.z);
  near(guided(4000).error, 0);
  near(guided(4000).marker.z, guided(4000).baseline.marker.z);
  near(hard(4000).estimate.z, 2.1);
  near(hard(4000).marker.z, 2.1);
  assert.deepEqual(guided(4000).friend, hard(4000).friend);
});

test('a saved manual sprint can use the guide with SPT and shifted walls', () => {
  const spec = { scenario: 'manual', inputs: Array(40).fill([KEY.forward | KEY.sprint, 0]),
    options: { spt: 1, wallOffset: 0.5, fixMs: 1000 } };
  const original = run(spec);
  assert.deepEqual(original, run({ ...spec, options: { ...spec.options, guidance: 0 } }));
  spec.options.guidance = 1;
  const { frames } = run(JSON.parse(JSON.stringify(spec)));
  for (const [i, f] of frames.entries()) {
    assert.deepEqual(f.actual, original.frames[i].actual);
    assert.deepEqual(f.baseline, original.frames[i].baseline);
    assert.equal(f.fix, original.frames[i].fix);
  }
  const afterFix = frames[1300 / STEP_MS];
  assert.ok(afterFix.fix && afterFix.estimate.blocked);
  near(afterFix.estimate.z, 6.2);
  near(afterFix.error, 0.5);
  assert.ok(afterFix.estimate.stamina < afterFix.actual.stamina);
  near(frames.at(-1).estimate.z, frames.at(-1).baseline.estimate.z);
});

test('bounded guidance works on a map patch far from the origin', () => {
  const layer = { id: 'patch', revision: 'v1', segments: [[800, 500, 820, 500]] };
  const { frames } = run({ scenario: layer.id, revision: layer.revision,
    inputs: Array(44).fill([KEY.forward, 0]), options: { guidance: 1 } }, [layer]);
  const contact = frames[1500 / STEP_MS];
  assert.ok(contact.estimate.blocked && contact.error < 0.001);
  assert.ok(contact.baseline.error > 0.8);
  near(frames.at(-1).error, 3);
});

test('holding sprint into a wall restores ordinary turning and walking until Shift is released', () => {
  const runKeys = KEY.forward | KEY.sprint;
  const inputs = [
    ...Array(200).fill([runKeys, 0]), [runKeys, 900], ...Array(20).fill([runKeys, 0]),
    [KEY.forward, 0], ...Array(5).fill([runKeys, 0]),
  ];
  const { frames } = run({ scenario: 'manual', inputs, options: { fixMs: 0 } });
  const held = run({ scenario: 'manual', inputs: inputs.slice(0, 200), options: { fixMs: 0 } });
  assert.equal(held.frames.at(-1).estimate.blocked, true);
  near(frames[200].estimate.z, 5.7);
  near(frames[201].estimate.yaw, 90);
  assert.ok(frames[201].baseline.yawError > 40);
  near(frames[221].estimate.x, 3);
  near(frames.at(-1).estimate.x, 3 + 0.2 * 3 + 0.1 * 6.5);
  near(frames.at(-1).error, 0);
});

test('without mapped obstacles both predictions stay identical throughout a sprint flick', () => {
  const { frames } = run({ scenario: 'flick', options: { wallOffset: 1 } });
  for (const f of frames) {
    assert.deepEqual(f.estimate, f.baseline.estimate);
    assert.deepEqual(f.marker, f.baseline.marker);
    assert.deepEqual(f.prediction, f.baseline.prediction);
  }
});

test('a missing friend stops extrapolating before updates resume', () => {
  const frame = at('friend', { friendLag: 150 });
  assert.equal(frame(100).marker, null);
  near(frame(150).friendError, 0);
  assert.deepEqual(frame(2500).marker, frame(4000).marker);
  assert.ok(frame(4000).friendError > 6);
  assert.ok(frame(5000).friendError < 0.01);
  const delayed = at('friend', { friendLag: 1000 });
  assert.equal(delayed(950).marker, null);
  near(delayed(1000).marker.z, 1.2);
  near(delayed(1000).friendError, 1.8);
});

test('replay the same manual inputs with new throw settings and overlapping fixes', () => {
  const spec = { scenario: 'manual', inputs: [[0, 900], [KEY.forward, 0], [KEY.forward, 0]],
    options: { fixMs: 50, lagMs: 100, angle: 45, skill: 0 } };
  const result = run(spec);
  assert.deepEqual(run(JSON.parse(JSON.stringify(spec))), result);
  const last = result.frames.at(-1);
  near(last.actual.x, 0.3);
  near(last.estimate.x, 0.3);
  assert.deepEqual(result.frames.map(f => f.fix), [true, false, false, true]);
  const strong = run({ ...spec, options: { ...spec.options, skill: 50 } }).frames.at(-1);
  assert.deepEqual(strong.actual, last.actual);
  assert.ok(strong.landing.x > last.landing.x);
  near(strong.landing.z, 0);
});

test('reject invalid settings and malformed tapes before simulation', () => {
  for (const options of [{ lagMs: 3 }, { lagMs: 300.00000001 }, { fixMs: 4000.0000001 },
    { angle: 91 }, { walk: null }, { speed: 2 }, { guidance: 2 }, { guidance: 0.5 }, { guidance: '1' }]) {
    assert.throws(() => run({ scenario: 'wall', options }), RangeError);
  }
  for (const inputs of [undefined, [[0, Infinity]], [[512, 0]], Array(601).fill([0, 0])]) {
    assert.throws(() => run({ scenario: 'manual', inputs }), RangeError);
  }
});
