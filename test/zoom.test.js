'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { DEFAULTS, loadSettings } = require('../src/settings');
const RaidZoom = require('../renderer/zoom');
const geo = require('../renderer/geo');
const { gridDefinition } = require('../src/grid');

const raid = { startT: 123 };
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b);
function cross(zoom, inside) {
  assert.equal(zoom.sample(inside), null);
  assert.equal(zoom.sample(inside), null);
  return zoom.sample(inside);
}

test('older settings keep the building switch and distinguish the old default from an explicit 160 m', t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'minimap-zoom-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'settings.json');
  fs.writeFileSync(file, JSON.stringify({ raidView: 160, indoorZoom: false }));
  const old = loadSettings(file);
  assert.equal(old.data.raidView, 'auto');
  assert.equal(old.data.outdoorZoom, false);
  assert.equal(old.data.autoZoom, true);
  Object.assign(old.data, { autoZoom: false, raidView: 160, outdoorZoom: true, zoom: { woods: 1.8 } });
  old.flush();
  const saved = loadSettings(file).data;
  assert.equal(saved.autoZoom, false);
  assert.equal(saved.raidView, 160);
  assert.equal(saved.indoorZoom, false);
  assert.equal(saved.outdoorZoom, true);
  assert.equal(saved.zoom.woods, 1.8);
});

test('default zoom needs three consecutive samples and resets on a map or raid change', () => {
  const zoom = new RaidZoom();
  zoom.configure(DEFAULTS, 'customs', raid);
  assert.equal(zoom.span, 200);
  zoom.sample(true);
  zoom.sample(true);
  zoom.sample(false);
  assert.equal(cross(zoom, true), 'in');
  assert.equal(zoom.span, 110);
  assert.equal(cross(zoom, false), 'out');
  assert.equal(zoom.span, 200);
  zoom.sample(true);
  zoom.sample(true);
  zoom.configure(DEFAULTS, 'woods', raid);
  assert.equal(zoom.span, 295);
  assert.equal(cross(zoom, true), 'in');
  zoom.configure(DEFAULTS, 'woods', { startT: 456 });
  assert.equal(zoom.span, 295);
  assert.equal(zoom.inside, false);
});

test('entry and exit are independent, including across status refreshes', () => {
  for (const indoorZoom of [true, false]) for (const outdoorZoom of [true, false]) {
    const zoom = new RaidZoom();
    const settings = { ...DEFAULTS, raidView: '160', indoorZoom, outdoorZoom };
    zoom.configure(settings, 'woods', raid);
    for (let i = 0; i < 2; i++) {
      assert.equal(cross(zoom, true), indoorZoom ? 'in' : null);
      assert.equal(zoom.span, indoorZoom ? 96 : 160);
      assert.equal(cross(zoom, false), outdoorZoom ? 'out' : null);
      zoom.configure(settings, 'woods', raid);
      assert.equal(zoom.span, indoorZoom && !outdoorZoom ? 96 : 160);
    }
  }
});

test('a raid can start fitted, zoom only indoors and optionally fit again at the end', () => {
  const zoom = new RaidZoom();
  zoom.configure({ ...DEFAULTS, zoomOnStart: false }, 'customs', raid);
  assert.equal(zoom.overview, true);
  cross(zoom, true);
  assert.equal(zoom.overview, false);
  assert.equal(zoom.span, 110);
  cross(zoom, false);
  assert.equal(zoom.overview, true);
  zoom.configure({ ...DEFAULTS, zoomOnStart: false, raidView: 80 }, 'customs', raid);
  assert.equal(zoom.overview, true);
  assert.equal(cross(zoom, true), 'in');
  assert.equal(zoom.span, 80);
  assert.equal(cross(zoom, false), 'out');
  assert.equal(zoom.overview, true);
  const ended = { ...raid, endT: 456 };
  zoom.configure(DEFAULTS, 'customs', ended);
  assert.equal(zoom.overview, false);
  const s = { ...DEFAULTS, zoomOnEnd: true };
  assert.equal(zoom.configure(s, 'customs', ended).refit, true);
  assert.equal(zoom.overview, true);
  assert.equal(zoom.configure(s, 'customs', ended).refit, false);
  assert.equal(zoom.watch, false);
});

test('off overrides every width and saved zoom, small and manual views skip building detection', () => {
  const zoom = new RaidZoom();
  const settings = { ...DEFAULTS, rotate: true, zoom: { woods: 2 } };
  for (const raidView of ['auto', 0, '120', 400]) {
    const options = zoom.configure({ ...settings, autoZoom: false, raidView }, 'woods', raid);
    assert.equal(options.savedPpm, null);
    assert.equal(options.follow, false);
    assert.equal(options.rotate, false);
    assert.equal(zoom.overview, true);
    assert.equal(zoom.watch, false);
    assert.equal(cross(zoom, true), null);
    assert.equal(zoom.span, 0);
  }
  const restored = zoom.configure({ ...settings, raidView: 0 }, 'woods', raid);
  assert.equal(restored.savedPpm, 2);
  assert.equal(restored.follow, true);
  assert.equal(restored.rotate, true);
  for (const raidView of ['auto', 0, '120']) {
    zoom.configure({ ...DEFAULTS, raidView }, 'factory', raid);
    assert.equal(zoom.overview, false);
    assert.equal(zoom.watch, false);
    assert.equal(zoom.span, raidView === 'auto' ? 95 : +raidView);
  }
});

// Use the renderer's real projection, camera and zoom code without a DOM.
const maps = require('../data/maps.fallback.json').flatMap(g => g.maps).filter(m => m.projection === 'interactive');
const frames = new Map();
const window = { MMGeo: geo };
vm.runInNewContext(fs.readFileSync(require.resolve('../renderer/mapview'), 'utf8'), {
  window, performance, requestAnimationFrame(fn) { frames.set(1, fn); return 1; }, cancelAnimationFrame(id) { frames.delete(id); },
});
function camera(def) {
  const proj = geo.createProjection(def);
  return Object.assign(Object.create(window.MMMapView.prototype), {
    def, proj, mapRect: proj.rectOf(def.bounds), svgRect: proj.rectOf(def.svgBounds || def.bounds),
    root: { clientWidth: 340, clientHeight: 322 }, opts: {}, hooks: {}, layout() {}, placePlayer() {},
    playerEl: { style: {}, classList: { toggle() {}, remove() {} } }, liveFrame: 1,
  });
}
const overview = new RaidZoom().configure({ ...DEFAULTS, autoZoom: false, rotate: true }, 'customs', raid);
const follow = new RaidZoom().configure({ ...DEFAULTS, rotate: true }, 'customs', raid);
const player = { x: 25, y: 1, z: 110, q: [0, Math.SQRT1_2, 0, Math.SQRT1_2] };

test('the fitted map stays centred through fixes, movement, turning and resizing on every map', () => {
  for (const def of [...maps, gridDefinition]) for (const useSvg of [true, false]) {
    const v = camera(def);
    v.useSvg = useSvg;
    v.setOptions(overview);
    v.setPlayer(player);
    v.setLivePosition(140, 80, 2);
    v.setLiveFacing([0, 0, 0, 1]);
    v.setOptions(overview);
    for (const [w, h] of [[340, 322], [240, 190], [300, 600], [640, 240]]) {
      v.root.clientWidth = w;
      v.root.clientHeight = h;
      v.onResize();
      assert.equal(v.theta, 0);
      assert.ok(v.fitted);
      for (const r of useSvg ? [v.mapRect, v.svgRect] : [v.mapRect]) {
        const a = v.toScreen(r.u0, r.v0), b = v.toScreen(r.u1, r.v1);
        assert.ok(a.x >= 0 && a.y >= 0 && b.x <= w && b.y <= h, def.key);
      }
      const r = v.fitRect;
      near(Math.max(r.w * v.s / w, r.h * v.s / h), 0.96);
      near(v.cu, r.u0 + r.w / 2);
      near(v.cv, r.v0 + r.h / 2);
      v.zoomBy(1.35);
      assert.ok(!v.fitted);
    }
  }
});

test('changing modes or zooming manually cancels pending automatic moves', () => {
  const v = camera(maps.find(m => m.key === 'customs'));
  v.setOptions(follow);
  v.setPlayer(player);
  near(v.ppm, 322 / 200);
  v.setSpan(110, 'in');
  assert.equal(frames.size, 1);
  v.setOptions(overview);
  assert.equal(frames.size, 0);
  near(v.ppm, v.fitPpm());
  v.setOptions(follow);
  near(v.ppm, 322 / 200);
  v.setSpan(110, 'in');
  v.zoomBy(1.5);
  assert.equal(frames.size, 0);
  near(v.ppm, 1.5 * 322 / 200);
  v.setOptions({ follow: false });
  v.setSpan(200, 'out');
  assert.ok(v.spanDue);
  v.setOptions(overview);
  assert.equal(v.spanDue, false);
  v.setOptions({ ...follow, span: 0, savedPpm: 3 });
  near(v.ppm, 3);
});

test('a width changed while looking away takes effect on return and tracks the shorter side', () => {
  const v = camera(maps.find(m => m.key === 'customs'));
  v.setOptions(follow);
  v.setPlayer(player);
  v.setOptions({ follow: false, span: 160 });
  near(v.ppm, 322 / 200);
  v.setOptions({ follow: true });
  assert.equal(frames.size, 1);
  v.onResize();
  assert.equal(frames.size, 0);
  near(v.ppm, 322 / 160);
  v.root.clientWidth = 240;
  v.onResize();
  near(v.ppm, 240 / 160);
  v.zoomBy(1.35);
  v.root.clientWidth = 600;
  v.onResize();
  near(v.ppm, 1.35 * 240 / 160);
});
