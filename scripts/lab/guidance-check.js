'use strict';

const { parseArgs } = require('node:util');
const { createTracker, turnView, correctPose } = require('../../src/tracking');
const { SHOT_LAG_MS, quatOfYaw } = require('../../src/facing');
const { createPhotoGeometry } = require('../../src/map-geometry');
const { startAssist, MAX_ADJUSTMENT } = require('../../src/wall-assist');
const { step, STEP_MS } = require('./world');
const { controls: { W, S, A, D, Shift }, tape } = require('./simulate');

// Trial walls are physical boxes. Map lines are [x1, z1, x2, z2, base height].
const wall = [{ x1: -40, x2: 40, z1: 2.4, z2: 2.5 }];
const door = [{ ...wall[0], x2: -1 }, { ...wall[0], x1: 1 }];
const face = (z, y = 0) => [-40, z, 40, z, y];
const touch = tape([1000, W], [1000, D], [2000, S], [2000, W], [2000, D], [2000, A]);
const straight = tape([10000, W]);
const scenarios = [
  { name: 'wall', description: 'Matching wall, step sideways after contact', walls: wall, lines: [face(2.4)], inputs: touch },
  { name: 'slide', description: 'Matching wall upstairs, diagonal slide and turn', walls: wall,
    lines: [face(2.4, 3)], floors: [0, 3], floorY: 3,
    inputs: tape([1400, W | D], [600, D], [500, 0, 90], [2000, W], [2500, D], [3000, S]) },
  { name: 'hold', description: 'Matching wall, keep sprint held after contact', walls: wall, lines: [face(2.4)],
    inputs: tape([2500, W | Shift], [1500, D], [3000, S], [3000, W]) },
  { name: 'offset', description: 'Map places the wall 0.5 m too close', walls: wall, lines: [face(1.9)], inputs: touch },
  { name: 'missing', description: 'Wall missing from the map', walls: wall, lines: [], inputs: touch },
  { name: 'door-clear', description: 'Open door mapped open', walls: door,
    lines: [[-40, 2.4, -1, 2.4, 0], [1, 2.4, 40, 2.4, 0]], inputs: straight },
  { name: 'door-blocked', description: 'Open door mapped shut', walls: door, lines: [face(2.4)], inputs: straight },
  { name: 'no-floor', description: 'Matching wall, no mapped floor', walls: wall, lines: [face(2.4)], floors: [], inputs: touch },
  { name: 'upstairs', description: 'Map puts the wall one floor above', walls: wall,
    lines: [face(2.4, 3)], floors: [0, 3], inputs: touch },
  { name: 'overlap', description: 'Start in the padding of an extra wall behind the player', walls: wall,
    lines: [face(-0.1), face(2.4)], inputs: touch },
  { name: 'distant', description: 'Matching wall after 15.6 m of walking',
    walls: [{ x1: -40, x2: 40, z1: 15.9, z2: 16 }], lines: [face(15.9)], inputs: tape([5500, W], [4500, D]) },
];
const trials = scenarios.flatMap(s => [1000, 10000].map(fixMs => ({ floorY: 0, floors: [0], ...s, fixMs })));

function scene({ lines, floors }) {
  const triangles = floors.flatMap(y => [[-40,y,-40, -40,y,40, 40,y,-40], [40,y,40, 40,y,-40, -40,y,40]]);
  for (const [x, z, u, v, y] of lines) {
    triangles.push([x,y,z, u,y,v, u,y+2,v], [x,y,z, u,y+2,v, x,y+2,z]);
  }
  // Match TGEO vertex precision. A rounded wall can change whether a fix
  // on the edge of the player radius needs to clear an overlap.
  const faces = triangles.map(vertices => new Float32Array(vertices));
  return { query(x, z, radius, add) {
    for (const triangle of faces) add(...triangle);
  } };
}

const distance = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
const mean = (rows, key) => rows.reduce((sum, r) => sum + r[key], 0) / rows.length;

function summarize({ name, description, fixMs }, frames, checks) {
  const worst = frames.reduce((a, b) => b.guidedM > a.guidedM ? b : a);
  const improved = frames.filter(f => f.baselineM - f.guidedM > 0.01).length;
  const worse = frames.filter(f => f.guidedM - f.baselineM > 0.01).length;
  const meanBaselineM = mean(frames, 'baselineM'), meanGuidedM = mean(frames, 'guidedM');
  return {
    name, description, fixMs, frames: frames.length, improved, worse, unchanged: frames.length - improved - worse,
    meanBaselineM, meanGuidedM, meanSavedM: meanBaselineM - meanGuidedM,
    peakBaselineM: Math.max(...frames.map(f => f.baselineM)), peakGuidedM: worst.guidedM, worstTimeMs: worst.t,
    maxLossM: Math.max(0, ...frames.map(f => f.guidedM - f.baselineM)),
    maxAdjustmentM: Math.max(...frames.map(f => distance(f.baseline, f.guided))),
    maxYawDeltaDeg: Math.max(...frames.map(f => Math.abs(f.baseline.yaw - f.guided.yaw))),
    checks: checks.length, mapped: checks.filter(c => c.mapped).length, contacts: checks.filter(c => c.contact).length,
    meanCheckBaselineM: mean(checks, 'baselineM'), meanCheckGuidedM: mean(checks, 'guidedM'),
  };
}

function runTrial(trial, index = scene(trial)) {
  const { name, inputs, walls, fixMs } = trial;
  const makeTracker = () => createTracker({ facing: { k: 0.1 } });
  const plain = makeTracker(), assisted = makeTracker();
  const trackers = [plain, assisted];
  const frames = [], checks = [];
  let actual = { x: 0, z: 0, yaw: 0, sprintMs: 0 };

  function fix(pose, t, lag) {
    const photo = { x: pose.x, y: trial.floorY + 1.5, z: pose.z, q: quatOfYaw(pose.yaw), t: t + lag };
    const previousWalls = assisted.motion.walls;
    const before = correctPose(plain.facing, plain.motion, photo, lag).moved;
    const after = correctPose(assisted.facing, assisted.motion, photo, lag,
      () => startAssist(createPhotoGeometry(index, photo), photo.x, photo.z) || []).moved;
    if (!t) return;
    if (!Number.isFinite(before?.err) || !Number.isFinite(after?.err)) throw new Error(name + ': unpaired fix at ' + t);
    checks.push({ t, baselineM: before.err, guidedM: after.err, contact: !!after.assisted,
      mapped: !!previousWalls.guide && (!previousWalls.pending || !!after.departed) });
  }

  fix(actual, 0, 0);
  let pending;
  for (const [i, [keys, counts]] of inputs.entries()) {
    const t = (i + 1) * STEP_MS;
    actual = step(actual, keys, counts, walls);
    for (const { facing, motion } of trackers) {
      if (keys !== motion.keys) motion.setKeys(keys, t - STEP_MS);
      motion.advance(t);
      if (counts) turnView(facing, motion, counts, t);
    }
    if (t % fixMs === 0) pending = { actual, t };
    if (pending && t === pending.t + SHOT_LAG_MS) {
      fix(pending.actual, pending.t, SHOT_LAG_MS);
      pending = null;
    }
    const [baseline, guided] = trackers.map(({ motion, facing }) => {
      const { x, z } = motion.estimate();
      return { x, z, yaw: facing.yaw() };
    });
    const baselineM = distance(actual, baseline), guidedM = distance(actual, guided);
    if (![baselineM, guidedM, baseline.yaw, guided.yaw].every(Number.isFinite) ||
        baseline.yaw !== guided.yaw || distance(baseline, guided) > MAX_ADJUSTMENT + 1e-8) {
      throw new Error(name + ': invalid guidance at ' + t);
    }
    frames.push({ t, actual, baseline, guided, baselineM, guidedM });
  }
  if (pending) {
    for (const { motion } of trackers) {
      motion.setKeys(0, inputs.length * STEP_MS);
      motion.advance(pending.t + SHOT_LAG_MS);
    }
    fix(pending.actual, pending.t, SHOT_LAG_MS);
  }
  if (!checks.length || checks.length * fixMs !== frames.length * STEP_MS) throw new Error(name + ': missing fixes');
  return { frames, checks, summary: summarize(trial, frames, checks) };
}

if (require.main === module) {
  try {
    const { values } = parseArgs({ options: { case: { type: 'string' }, json: { type: 'boolean' } } });
    const selected = trials.filter(t => values.case === undefined || t.name === values.case);
    if (!selected.length) throw new Error('Choose a case from ' + scenarios.map(s => s.name).join(', '));
    const rows = selected.map(t => runTrial(t).summary);
    if (values.json) {
      console.log(JSON.stringify({ synthetic: true, stepMs: STEP_MS, lagMs: SHOT_LAG_MS, limitM: MAX_ADJUSTMENT, rows }));
    } else {
      console.log('Synthetic guidance · mean position error, keys → guided · fix delay ' + SHOT_LAG_MS + ' ms');
      if (values.case) console.log(rows[0].description);
      console.table(rows.map(r => ({
        case: r.name, 'gap s': r.fixMs / 1000, 'mean m': r.meanBaselineM.toFixed(3) + ' → ' + r.meanGuidedM.toFixed(3),
        'saved m': r.meanSavedM.toFixed(3), 'frames +/=/-': [r.improved, r.unchanged, r.worse].join('/'),
        'worst m @ s': r.peakGuidedM < 0.005 ? '0.00' : r.peakGuidedM.toFixed(2) + ' @ ' + r.worstTimeMs / 1000,
        'max shift m': r.maxAdjustmentM.toFixed(2), 'hit/map/fix': [r.contacts, r.mapped, r.checks].join('/'),
      })));
      console.log('Positive savings mean less error. Frames count better, unchanged (within 1 cm) and worse estimates.');
      console.log('Consecutive frames share a movement history. Hit/map/fix counts intervals with contact, coverage and total checks.');
      console.log('Both trackers kept the same heading. Max shift measures the correction. Worst measures the remaining error.');
    }
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}

module.exports = { trials, runTrial };
