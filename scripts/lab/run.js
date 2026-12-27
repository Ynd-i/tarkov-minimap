'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { STEP_MS } = require('./world');
const { simulate, fields, scenarios, controls, tape } = require('./simulate');
const { route } = require('./map-routes');

const mapDir = path.resolve(__dirname, '../../dist/lab');
const geometry = path.join(mapDir, 'geometry.json');
const layers = fs.existsSync(geometry) ? JSON.parse(fs.readFileSync(geometry, 'utf8')).layers : [];
const approach = tape([2000, controls.W | controls.Shift], [1000, controls.W | controls.D], [1000, 0]);

const allowed = Object.values(controls).reduce((mask, bit) => mask | bit, 0);
function validInput(row) {
  if (!Array.isArray(row) || row.length !== 2) return false;
  const [mask, counts] = row;
  return Number.isInteger(mask) && (mask & allowed) === mask && Number.isFinite(counts) && Math.abs(counts) <= 1000;
}

function run({ scenario, options = {}, inputs, area = 0, revision }, maps = layers) {
  const layer = maps.find(l => l.id === scenario);
  const scene = scenarios.find(s => s.id === scenario);
  if (!scene && !layer) throw new RangeError('Unknown scenario or missing map. Run npm run geometry to build map candidates.');
  if (revision !== undefined && revision !== layer?.revision) throw new RangeError('Map geometry changed. Rebuild from the original cache to replay this run.');
  if (!Number.isSafeInteger(area) || area < 0 || (!layer && area)) throw new RangeError('Invalid map area');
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
  if (scenario === 'manual' || (layer && inputs !== undefined)) {
    if (!Array.isArray(inputs) || inputs.length > 600 || !inputs.every(validInput)) {
      throw new RangeError('Expected up to 600 [key mask, mouse counts] pairs for manual mode');
    }
  } else if (inputs !== undefined) throw new RangeError('Only manual mode accepts inputs');
  if (!layer) return simulate(scene, options, inputs);
  const patch = route(layer, area);
  const result = simulate(patch, options, inputs || approach);
  const [x, z, endX, endZ] = patch.target;
  for (const f of result.frames) {
    f.outside = Math.abs(f.actual.x - (x + endX) / 2) > 16 || Math.abs(f.actual.z - (z + endZ) / 2) > 16;
  }
  return { ...result, area, count: patch.count, target: patch.target };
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
    let runs;
    if (arg === 'maps') {
      if (!layers.length) throw new Error('No map geometry. Run npm run geometry first.');
      runs = layers.map(l => ({ scenario: l.id }));
    } else if (arg) runs = [arg.endsWith('.json') ? JSON.parse(fs.readFileSync(arg, 'utf8')) : { scenario: arg }];
    else runs = scenarios.filter(s => s.inputs).map(s => ({ scenario: s.id }));
    const results = Object.fromEntries(runs.map(spec => [spec.scenario, run(spec)]));
    for (const [id, result] of Object.entries(results)) {
      if (result.frames.some(f => f.outside)) console.warn(id, 'left the test area. Outside geometry is unavailable.');
    }
    if (args.includes('--json')) console.log(JSON.stringify(results));
    else {
      console.log('Simulated movement · baseline → collision-aware tracker');
      console.table(Object.fromEntries(Object.entries(results).map(([id, result]) => [id, summary(result)])));
    }
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}

module.exports = { run, layers, mapDir };
