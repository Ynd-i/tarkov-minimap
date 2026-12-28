'use strict';

const { readData } = require('./spt-data');
const { checkSpawns } = require('./spawn-check');
const { simulate, controls, tape } = require('./simulate');
const { SPT } = require('./stamina');

const run = controls.W | controls.Shift;
const routes = {
  sweep: tape([4000, run], [1500, run, 45], [4500, run], [1500, run, -45], [3500, run]),
  flick: tape([5000, run], [250, run, 600], [5750, run], [250, run, -600], [3750, run]),
  recovery: tape([4000, run], [1000, run, -35], [3000, controls.W], [3000, run], [1000, run, 35], [3000, run]),
};

function turns(stamina) {
  const cases = [];
  function measure(name, inputs, fixMs, world, group) {
    const { frames } = simulate({ walls: [] }, { ...stamina, ...world, fixMs, spt: 1 }, inputs);
    const values = { fixedYaw: 0, predictedYaw: 0, fixedM: 0, predictedM: 0 };
    for (const f of frames.slice(1)) {
      values.fixedYaw += f.baseline.yawError;
      values.predictedYaw += f.yawError;
      values.fixedM += f.baseline.error;
      values.predictedM += f.error;
    }
    for (const key of Object.keys(values)) {
      if (!Number.isFinite(values[key])) throw new Error('Invalid measurement in ' + name);
      values[key] /= inputs.length;
    }
    cases.push({ group, name, fixMs, ...world, ...values });
  }
  for (const [name, inputs] of Object.entries(routes)) {
    for (const fixMs of [0, 4000]) {
      for (const startPercent of [60, 80, 100]) {
        for (const curve of [0.5, 1, 2]) {
          measure(name, inputs, fixMs, { startPercent, curve }, 'stamina');
        }
      }
      measure(name, inputs, fixMs, { startPercent: 100, curve: 1, drain: 0 }, 'fixed control');
    }
  }
  return cases;
}

function mean(cases) {
  const avg = key => cases.reduce((n, c) => n + c[key], 0) / cases.length;
  return { runs: cases.length, fixedYaw: avg('fixedYaw'), predictedYaw: avg('predictedYaw'),
    fixedM: avg('fixedM'), predictedM: avg('predictedM'),
    better: cases.filter(c => c.predictedM < c.fixedM - 1e-6).length,
    worse: cases.filter(c => c.predictedM > c.fixedM + 1e-6).length };
}

function check(data, layers) {
  const rows = checkSpawns(data.locations, layers);
  const totals = {};
  for (const key of ['total', 'missing', 'noNearby', 'overlap', 'walked', 'contacts', 'clear', 'baselineSum', 'errorSum']) {
    totals[key] = rows.reduce((n, r) => n + r[key], 0);
  }
  if (!totals.walked || !totals.contacts || !totals.clear) {
    throw new Error('Need both contact and clear walks. Check SPT data and run npm run geometry.');
  }
  const cases = turns(data.stamina);
  const enabled = cases.filter(c => c.group === 'stamina');
  const summary = {
    stamina: mean(enabled),
    nonlinear: mean(enabled.filter(c => c.curve !== 1)),
    unassisted: mean(enabled.filter(c => !c.fixMs)),
    periodic: mean(enabled.filter(c => c.fixMs)),
    control: mean(cases.filter(c => c.group === 'fixed control')),
  };
  return { source: data.source, world: data.stamina, tracker: SPT, summary, cases, totals, rows };
}

if (require.main === module) {
  try {
    const result = check(readData(), require('./run').layers);
    if (process.argv.includes('--json')) console.log(JSON.stringify(result));
    else {
      console.log('SPT source', result.source);
      console.log('Simulated turns · mean absolute heading (°) and mean position error (m) · fixed vs predicted');
      console.table(Object.entries(result.summary).map(([group, r]) => ({
        group, runs: r.runs, 'fixed °': r.fixedYaw.toFixed(3), 'predicted °': r.predictedYaw.toFixed(3),
        'fixed m': r.fixedM.toFixed(3), 'predicted m': r.predictedM.toFixed(3), better: r.better, worse: r.worse,
      })));
      console.log('Better/worse count runs by mean position error. Control keeps full stamina.');
      console.log('Spawn records · 2 s walk · includes disabled variants and duplicate positions');
      console.table(result.rows.map(({ map, baselineSum, errorSum, ...row }) => row));
      const t = result.totals;
      console.log(t.walked, 'walks,', t.contacts, 'contacts,', t.clear, 'clear.');
      console.log('Mean final error without → with drawing:', (t.baselineSum / t.walked).toFixed(3), '→',
        (t.errorSum / t.walked).toFixed(3), 'm. The world and mapped tracker share the same unverified drawing.');
    }
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}

module.exports = { check };
