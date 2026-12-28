'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { extract } = require('../scripts/lab/extract');
const { build } = require('../scripts/lab/geometry');
const { run } = require('../scripts/lab/run');
const { KEY } = require('../src/motion');

const def = { key: 'yard', svgLayer: 'Ground', layers: [{ svgLayer: 'Upper' }], bounds: [[0, 0], [20, 20]] };
const svg = content => '<svg viewBox="0 0 20 20"><g id="Ground">' + content + '</g></svg>';

test('preserve gaps, relative subpaths and closing edges without joining distinct walls', () => {
  const [ground] = extract(def, svg('<g class="building wall"><path d="M1 2 4 2m2 0h3v2H6Z M1 1"/></g>'));
  assert.deepEqual(ground, { map: 'yard', layer: 'Ground', kind: 'wall', skipped: 0, segments: [
    [1, 18, 4, 18], [6, 18, 9, 18], [9, 18, 9, 16], [9, 16, 6, 16], [6, 16, 6, 18],
  ] });
});

test('invert nested transforms, a nonzero viewBox and rotated SVG bounds into world coordinates', () => {
  const map = { ...def, svgBounds: [[10, 30], [30, 40]], coordinateRotation: 90, transform: [2, 8, 2, -10] };
  const [floor] = extract(map, `<svg viewBox="5 6 10 20">
    <g id="Ground" transform="translate(5 6)"><g class="fence" transform="scale(2)">
      <path d="M0 0h5V10"/>
    </g></g></svg>`);
  assert.deepEqual(floor.segments, [[30, 40, 30, 30], [30, 30, 10, 30]]);
});

test('separate floors and ignore hidden geometry, symbols and broad decorative classes', () => {
  const rows = extract(def, `<svg viewBox="0 0 20 20">
    <defs><g id="Ground"><path class="fence" d="M0 0H19"/></g></defs>
    <g id="Ground">
      <path class="floor building locked map_border obstacle walls" d="M2 3h7"/>
      <g class="wall" display="none"><path d="M0 0V12"/></g>
      <path class="wall" style="fill:red; visibility:hidden" d="M0 1H5"/>
      <path class="fence" d="M1 1L2 2"/>
    </g>
    <g id="Unknown"><path class="wall" d="M0 0H4"/></g>
    <g id="Upper"><g class="wall"><path d="M3 4H5"/></g></g>
  </svg>`);
  assert.deepEqual(rows, [
    { map: 'yard', layer: 'Ground', kind: 'fence', segments: [[1, 19, 2, 18]], skipped: 0 },
    { map: 'yard', layer: 'Upper', kind: 'wall', segments: [[3, 16, 5, 16]], skipped: 0 },
  ]);
});

test('skip curves and unsupported transforms without fabricating a chord', () => {
  const [ground] = extract(def, svg(`<g class="fence">
    <path d="M1 1c1 2 3 4 5 6h2"/><path transform="other(5)" d="M2 3H4"/>
  </g>`));
  assert.deepEqual(ground.segments, [[6, 13, 8, 13]]);
  assert.equal(ground.skipped, 2);
});

test('drop repeated lines in either direction and off-map edges', () => {
  const [ground] = extract(def, svg('<path class="fence" d="M1 1L4 2L1 1L4 2L21 5"/>'));
  assert.deepEqual(ground.segments, [[1, 19, 4, 18]]);
  assert.equal(ground.skipped, 3);
});

test('reject invalid XML and a missing or degenerate viewport', () => {
  assert.throws(() => extract(def, '<svg/>'), /viewBox/);
  assert.throws(() => extract(def, '<svg viewBox="0 0 0 1"/>'), /viewBox/);
  assert.throws(() => extract(def, '<!DOCTYPE svg>' + svg('')), /doctype/);
  assert.throws(() => extract(def, svg('<g>')));
});

test('build a cached map, skip unusable floors and reject changed layouts on replay', async t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'map-lab-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const dir = path.join(root, 'lab');
  const map = { ...def, projection: 'interactive', transform: [1, 0, 1, 0], svgPath: 'https://example.invalid/yard.svg' };
  fs.mkdirSync(path.join(root, 'svg'));
  fs.writeFileSync(path.join(root, 'mapdefs.json'), JSON.stringify([{ maps: [map] }]));
  await assert.rejects(build(root, false, dir), /No wall or fence/);
  const write = x => fs.writeFileSync(path.join(root, 'svg', 'yard.svg'),
    '<svg viewBox="0 0 20 20"><g id="Ground"><path class="wall" d="M' + x + ' 2V18"/></g>' +
    '<g id="Upper"><path class="wall" d="M1 1h0.5"/></g></svg>');
  write(10);
  const { layers, skipped } = await build(root, false, dir);
  assert.equal(layers.length, 1);
  assert.deepEqual(skipped, [
    ['yard/Upper/wall', 'no clear approach'],
    ['end-of-the-line', 'grid only'],
  ]);
  const spec = { scenario: layers[0].id, revision: layers[0].revision };
  const hit = run(spec, layers).frames.at(-1);
  assert.ok(hit.error < 1e-6 && hit.baseline.error > 5);
  const backwards = run({ ...spec, inputs: Array(100).fill([KEY.back, 0]) }, layers);
  assert.equal(backwards.frames[0].outside, false);
  assert.equal(backwards.frames.at(-1).outside, true);
  assert.throws(() => run({ ...spec, area: 1 }, layers), /Unknown approach/);
  write(12);
  const changed = await build(root, false, dir);
  assert.throws(() => run(spec, changed.layers), /Map geometry changed/);
});
