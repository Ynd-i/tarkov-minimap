'use strict';
// Optional integration check against locally extracted map lines.
const assert = require('node:assert/strict');
const { run, layers } = require('../scripts/lab/run');
const { simulate, tape } = require('../scripts/lab/simulate');
const { boxes } = require('../scripts/lab/map-routes');
const { KEY } = require('../src/motion');

// Approach perpendicular to the longer axis from 4 m away. A square with
// 0.30 m clearance plus 0.10 m wall padding meets a sloped line sooner.
// Compute this from the source line, independently of the subdivided boxes.
function distanceToLine([x, z, endX, endZ]) {
  const dx = Math.abs(endX - x), dz = Math.abs(endZ - z);
  const major = Math.max(dx, dz), minor = Math.min(dx, dz);
  return 4 - 0.4 - Math.min(0.4, major / 2) * minor / major;
}

function check(layer) {
  let worst = 0, count = 1;
  for (let area = 0; area < count; area++) {
    const result = run({ scenario: layer.id, area });
    count = result.count;
    const initial = result.frames[0].actual;
    const hit = result.frames.find(f => f.t === 2000);
    const where = layer.id + ' approach ' + (area + 1);
    assert.ok(hit.actual.blocked && hit.estimate.blocked && hit.baseline.error > 5, where);
    const reached = Math.hypot(hit.actual.x - initial.x, hit.actual.z - initial.z);
    const early = distanceToLine(result.target) - reached;
    assert.ok(early >= -1e-6 && early <= 0.150001, where + ' contact offset ' + early);
    assert.ok(result.frames.every(f => f.error < 1e-6), where + ' tracker diverged');
    worst = Math.max(worst, early);
  }
  return { map: layer.map, layer: layer.layer, lines: layer.segments.length, approaches: count, 'max early m': worst.toFixed(3) };
}

if (!layers.length) throw new Error('No extracted maps. Run npm run geometry first.');
const rows = layers.map(check);
console.table(rows);
console.log(rows.reduce((n, r) => n + r.approaches, 0), 'simulated approaches passed');

// Regression landmarks on the Factory drawing. Check the opening and both
// flanks so a shifted projection or a bridge across a gap fails this check.
const factory = layers.find(l => l.map === 'factory' && l.layer === 'Ground_Floor' && l.kind === 'wall');
if (factory) {
  const walls = boxes(factory.segments);
  for (const [z, expected] of [[54, -54.6828], [57.0881, -51], [58.4, -54.6828]]) {
    const start = { x: -57, z, yaw: 90 };
    const { frames } = simulate({ start, walls }, { fixMs: 0 }, tape([2000, KEY.forward]));
    const { actual, estimate } = frames.at(-1);
    for (const p of [actual, estimate]) assert.ok(Math.abs(p.x - expected) < 0.01, 'Check Factory projection at Z=' + z);
  }
  console.log('Factory gap open, both flanks blocked');
} else console.warn('Factory ground unavailable. Gap check skipped.');
