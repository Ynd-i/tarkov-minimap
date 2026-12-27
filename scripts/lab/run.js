'use strict';

const fs = require('node:fs');
const { STEP_MS } = require('./world');
const { simulate, fields, scenarios, controls } = require('./simulate');

const allowed = Object.values(controls).reduce((mask, bit) => mask | bit, 0);
function validInput(row) {
  if (!Array.isArray(row) || row.length !== 2) return false;
  const [mask, counts] = row;
  return Number.isInteger(mask) && (mask & allowed) === mask && Number.isFinite(counts) && Math.abs(counts) <= 1000;
}

function run({ scenario, options = {}, inputs }) {
  const scene = scenarios.find(s => s.id === scenario);
  if (!scene) throw new RangeError('Unknown scenario. Choose ' + scenarios.map(s => s.id).join(', '));
  if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('Expected an options object');
  for (const [key, value] of Object.entries(options)) {
    if (!Object.hasOwn(fields, key)) throw new RangeError('Unknown parameter ' + key);
    const { min, max, step } = fields[key];
    const n = (value - min) / step;
    const onStep = Number.isInteger(step) ? Number.isInteger(n) : Math.abs(n - Math.round(n)) < 1e-8;
    if (!Number.isFinite(value) || value < min || value > max || !onStep) {
      throw new RangeError(key + ' must be ' + min + ' to ' + max + ' in steps of ' + step);
    }
  }
  if (scenario === 'manual') {
    if (!Array.isArray(inputs) || inputs.length > 600 || !inputs.every(validInput)) {
      throw new RangeError('Expected up to 600 [key mask, mouse counts] pairs for manual mode');
    }
  } else if (inputs !== undefined) throw new RangeError('Only manual mode accepts inputs');
  return simulate(scene, options, inputs);
}

function summary({ frames }) {
  const peak = key => {
    const samples = frames.filter(f => f[key] != null);
    if (!samples.length) return '-';
    const before = Math.max(...samples.map(f => f.baseline[key]));
    const after = Math.max(...samples.map(f => f[key]));
    return before.toFixed(2) + ' → ' + after.toFixed(2);
  };
  return {
    'blocked s': (frames.filter(f => f.actual.blocked).length * STEP_MS / 1000).toFixed(2),
    'peak m': peak('error'), 'final m': frames.at(-1).baseline.error.toFixed(2) + ' → ' + frames.at(-1).error.toFixed(2),
    'peak yaw °': peak('yawError'), 'peak friend m': peak('friendError'), 'peak impact m': peak('throwError'),
  };
}

if (require.main === module) {
  try {
    const args = process.argv.slice(2);
    const [arg] = args.filter(a => a !== '--json');
    const runs = arg ? [arg.endsWith('.json') ? JSON.parse(fs.readFileSync(arg, 'utf8')) : { scenario: arg }]
      : scenarios.filter(s => s.inputs).map(s => ({ scenario: s.id }));
    const results = Object.fromEntries(runs.map(spec => [spec.scenario, run(spec)]));
    if (args.includes('--json')) console.log(JSON.stringify(results));
    else {
      console.log('Synthetic test · baseline → collision-aware tracker');
      console.table(Object.fromEntries(Object.entries(results).map(([id, result]) => [id, summary(result)])));
    }
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}

module.exports = { run };
