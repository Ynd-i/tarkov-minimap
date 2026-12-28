'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { LiveGeometry, catalog, detectMap, lastMap, defaultFolders } = require('../src/live-geometry');
const { buildIndex } = require('../scripts/lab/index-tgeo');
const { wallAssist, MAX_ADJUSTMENT } = require('../src/wall-assist');
const { WallLayer } = require('../src/wall-layer');
const { MotionModel, KEY } = require('../src/motion');
const { correctPose } = require('../src/tracking');
const { velocityOf } = require('../src/velocity');
const { DEFAULTS } = require('../src/settings');

const manual = { maps: {} };
const factory = { key: 'factory', preset: 'factory' };
const night = { key: 'factory', preset: 'factory-night' };
const origin = { x: 0, y: 0, z: 0 };
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-6, a + ' expected ' + b);

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'minimap geometry '));
  fs.mkdirSync(path.join(root, 'maps'));
  const manifest = { format: 'TGEO', version: 1, synthetic: false, maps: {} };
  const save = () => fs.writeFileSync(path.join(root, 'manifest.json'), JSON.stringify(manifest));
  for (const [key, distance] of [['factory', 1], ['factory-night', 2]]) {
    const points = [[-20, 0, -20], [20, 0, -20], [0, 0, 20],
      [-5, 0, distance], [5, 0, distance], [5, 2, distance], [-5, 2, distance]];
    const faces = [[0, 1, 2], [3, 4, 5], [3, 5, 6]];
    const bytes = Buffer.alloc(16 + 12 * (points.length + faces.length));
    bytes.write('TGEO');
    let at = 4;
    for (const n of [1, points.length, faces.length]) at = bytes.writeUInt32LE(n, at);
    for (const p of points) for (const n of p) at = bytes.writeFloatLE(n, at);
    for (const f of faces) for (const n of f) at = bytes.writeUInt32LE(n, at);
    fs.writeFileSync(path.join(root, 'maps', key + '.bin'), bytes);
    manifest.maps[key] = { vertices: points.length, triangles: faces.length, status: distance === 1 ? 'exported' : 'partial' };
    buildIndex(root, key);
  }
  save();
  const live = new LiveGeometry([path.join(root, 'missing'), root]);
  live.configure();
  t.after(() => {
    live.reset();
    fs.rmSync(root, { recursive: true, force: true });
  });
  return { root, manifest, save, live };
}

test('preserves exact scene geometry when the artwork or later location is shared', () => {
  const maps = {
    factory4_day: { key: 'factory', scenePath: 'maps/factory_day_preset.bundle' },
    factory4_night: { key: 'factory', scenePath: 'maps/factory_night_preset.bundle' },
    laboratory: { key: 'the-lab', scenePath: 'maps/laboratory_preset.bundle' },
    laboratory_dark: { key: 'the-lab', scenePath: 'maps/laboratory_dark_preset.bundle' },
    Sandbox_start: { key: 'ground-zero', scenePath: 'maps/sandbox_start_preset.bundle' },
    End_of_line: { key: 'end-of-the-line', scenePath: 'maps/end_of_line_preset.bundle' },
  };
  const data = {
    dataset: () => ({ maps }),
    resolveNameId: id => maps[id] ? { key: maps[id].key, apiMapId: id } : null,
    resolveScene: p => data.resolveNameId(Object.keys(maps).find(k => maps[k].scenePath === p)),
  };
  const scene = (s, t = 10) => ({ kind: 'scene', scene: 'maps/' + s + '_preset.bundle', t });
  const location = nameId => ({ kind: 'location', nameId, t: 20 });
  for (const [s, id, preset] of [['factory_event', 'factory4_day', 'factory-event'],
    ['factory_night', 'factory4_night', 'factory-night'], ['laboratory_event', 'laboratory', 'laboratory-event'],
    ['laboratory_dark', 'laboratory', 'laboratory-dark'], ['sandbox_start', 'Sandbox_start', 'sandbox-start'],
    ['end_of_line', 'End_of_line', 'end-of-line']]) {
    const initial = detectMap(data, scene(s));
    assert.equal(initial.preset, preset);
    const now = detectMap(data, location(id), initial, true);
    assert.equal(now.preset, preset);
    assert.deepEqual(lastMap(data, [scene('factory_day', 1), scene(s), location(id)]), { ...now, t: 10 });
  }
  assert.equal(lastMap(data, [location('factory4_night')]).preset, 'factory-night');
  assert.equal(lastMap(data, [scene('factory_day'), scene('unknown', 15)]), null);
  assert.equal(lastMap(data, [scene('unknown'), location('factory4_day')]).preset, null);
  assert.equal(lastMap(data, [scene('factory_day'), location('factory4_day'), scene('unknown', 30)]), null);
  assert.equal(detectMap(data, { kind: 'scene', scene: 'maps\\factory_day_preset.bundle' }).preset, 'factory');
});

test('discovers private indexes, rejects synthetic data and respects explicit folder selection', t => {
  const { root, manifest, save, live } = fixture(t);
  assert.equal(DEFAULTS.liveGeometry, true);
  assert.equal(DEFAULTS.show.walls, false);
  assert.equal(live.status().count, 2);
  assert.equal(live.status().root, root);
  assert.equal(live.reader, null);
  assert.deepEqual(defaultFolders('user', 'app'), [path.join('user', 'geometry'), path.join('app', 'dist', 'lab', 'import')]);
  assert.ok(defaultFolders('user', 'app', path.join(root, 'version', 'minimap.exe')).includes(path.join(root, 'lab', 'import')));
  live.configure(path.join(root, 'unavailable'));
  assert.equal(live.status().count, 0);
  assert.deepEqual(live.walls(factory, origin, manual, true), []);
  live.configure();
  assert.equal(live.status().count, 2);
  manifest.synthetic = true; save();
  assert.equal(catalog(root), null);
  manifest.synthetic = false; manifest.version = 2; save();
  assert.equal(catalog(root), null);
  fs.writeFileSync(path.join(root, 'manifest.json'), '{');
  assert.equal(catalog(root), null);
});

test('loads only one map and refuses unsupported, embedded and disabled fixes', t => {
  const { live } = fixture(t);
  const start = pos => live.walls(factory, pos, manual, true);
  assert.equal(typeof start(origin).guide, 'function');
  const reader = live.reader;
  assert.deepEqual(start({ ...origin, y: 4 }), []);
  assert.equal(live.status().state, 'uncertain');
  assert.deepEqual(start({ ...origin, z: 1 }), []);
  assert.deepEqual(start({ ...origin, x: NaN }), []);
  assert.throws(() => reader.query(0, 0, 1, () => {}), /closed/);
  const old = start(origin), first = live.reader;
  assert.equal(old.layer.preset, 'factory');
  assert.equal(typeof start(origin).guide, 'function');
  assert.equal(live.reader, first);
  const current = live.walls(night, origin, manual, true);
  assert.equal(live.status().partial, true);
  assert.equal(old.guide(origin, 0, 1, {}), undefined);
  assert.throws(() => first.query(0, 0, 1, () => {}), /closed/);
  assert.ok(current.guide);
  assert.deepEqual(live.walls(night, origin, manual, false), []);
  assert.equal(live.reader, null);
  assert.deepEqual(live.walls({ key: 'other' }, origin, manual, true), []);
  assert.equal(live.status().state, 'missing');
  const wall = { y1: 0, y2: 1, x1: 5, x2: 10, z1: 7, z2: 8 };
  assert.deepEqual(live.walls(factory, origin, { maps: { factory: [wall] } }, true), [wall]);
  assert.equal(live.status().state, 'manual');
});

test('outward movement can clear a supported fix without moving the anchor or showing a premature layer', t => {
  const { live } = fixture(t);
  for (const photo of [false, true]) {
    const fix = Object.freeze({ x: 0, y: photo ? 1.5 : 0, z: 0.96 });
    const walls = live.walls(factory, fix, manual, true, photo);
    assert.equal(walls.pending, true);
    assert.equal(live.status().state, 'uncertain');
    assert.equal(walls.layer.floorY, 0);
    const m = new MotionModel({ walk: 3 }, () => 180);
    m.fix(fix.x, fix.z, 0, true, false, walls);
    m.setKeys(KEY.forward, 0);
    m.advance(50);
    const pending = m.run.assist;
    assert.equal(pending.pending, true);
    assert.equal(live.sync(walls, pending), false);
    near(m.estimate().z, 0.81);
    m.advance(100);
    const cleared = m.run.assist;
    assert.equal(live.sync(walls, cleared), true);
    assert.equal(live.status().state, 'active');
    assert.equal(live.sync(walls, cleared), false);
    near(m.estimate().z, 0.66);
    near(m.anchor.z, fix.z);
    // Replayed input can return to a pending departure. A new fix on the
    // same reader retires the previous state even if the preset is unchanged.
    assert.equal(live.sync(walls, pending), true);
    assert.equal(live.status().state, 'uncertain');
    const fresh = live.walls(factory, fix, manual, true, photo);
    assert.equal(live.sync(walls, cleared), false);
    const inward = new MotionModel({ walk: 3 }, () => 0);
    inward.fix(fix.x, fix.z, 0, true, false, fresh);
    inward.setKeys(KEY.forward, 0);
    inward.advance(50);
    assert.equal(inward.run.assist.done, true);
    assert.equal(live.sync(fresh, inward.run.assist), false);
    near(inward.estimate().z, 1.11);
    assert.equal(live.status().state, 'uncertain');
  }
});

test('a late screenshot or duplicate log cannot replace a newer pending wall guide', t => {
  const { live } = fixture(t);
  const m = new MotionModel({ walk: 3 }, () => 180);
  const pos = { ...origin, z: 0.96 };
  m.fix(0, pos.z, 1000, true, false, () => live.walls(factory, pos, manual, true));
  const first = m.walls;
  assert.equal(first.pending, true);
  m.setKeys(KEY.forward, 1000);
  const stale = { ...origin, y: 1.5, t: 1050 };
  const { moved } = correctPose(null, m, stale, 100, () => live.walls(night, stale, manual, true, true));
  assert.equal(moved, null);
  assert.equal(m.fix(0, 0, 1000, true, false, () => assert.fail('duplicate fix resolved walls')), null);
  assert.equal(live.status().preset, 'factory');
  assert.equal(live.status().state, 'uncertain');
  assert.equal(m.walls, first);
  m.advance(1050);
  m.advance(1100);
  assert.equal(live.sync(m.walls, m.run.assist), true);
  assert.equal(live.status().state, 'active');
  near(m.estimate().z, 0.66);
});

test('outline worker publishes only the newest floor and omits local file details', { timeout: 10000 }, async t => {
  const { live } = fixture(t);
  const day = live.walls(factory, { ...origin, y: 1.5 }, manual, true, true);
  const other = live.walls(night, origin, manual, true);
  assert.equal(day.layer.floorY, 0);
  const sent = [];
  let ready;
  const pending = new Promise(resolve => { ready = resolve; });
  const overlay = new WallLayer(layer => { sent.push(layer); ready(); });
  overlay.update(day.layer);
  const old = overlay.worker;
  overlay.update(other.layer);
  old.emit('message', { key: 'stale' });
  await pending;
  assert.equal(sent.length, 1);
  assert.deepEqual(Object.keys(sent[0]).sort(), ['key', 'lines', 'radius', 'x', 'y', 'z']);
  assert.equal(sent[0].radius, 16);
  assert.ok(sent[0].lines.length >= 4);
  for (let i = 1; i < sent[0].lines.length; i += 2) near(sent[0].lines[i], 2);
  overlay.update(null);
  assert.equal(sent.at(-1), null);
  assert.equal(overlay.layer, null);
});

test('camera height selects the floor without changing a true position or accepting the wrong level', t => {
  const { live } = fixture(t);
  const pos = Object.freeze({ ...origin, y: 1.5 });
  assert.deepEqual(live.walls(factory, pos, manual, true), []);
  assert.deepEqual(live.walls(factory, { ...pos, y: 3 }, manual, true, true), []);
  const walls = live.walls(factory, pos, manual, true, true);
  assert.equal(live.status().state, 'active');
  const motion = new MotionModel({}, () => 0);
  motion.fix(0, 0, 0, true, false, walls);
  motion.setKeys(KEY.forward, 0);
  motion.advance(400);
  near(motion.estimate().z, 0.7);
  near(motion.pos.z, 1.2);
  near(velocityOf(motion, 0)[1], 0);
  const check = motion.fix(0, 0.7, 300, true, false, []);
  near(check.err, 0);
  assert.equal(check.assisted, true);
  near(motion.estimate().z, 1);
});

test('a stale index during movement falls back safely, including party velocity', t => {
  const { live, root } = fixture(t);
  const motion = new MotionModel({}, () => 0);
  const walls = live.walls(factory, origin, manual, true);
  motion.fix(0, 0, 0, true, false, walls);
  motion.setKeys(KEY.forward, 0);
  motion.advance(400);
  const file = path.join(root, 'maps', 'factory.bin');
  fs.utimesSync(file, new Date(50000), new Date(50000));
  const warn = t.mock.method(console, 'warn', () => {});
  assert.equal(walls.guide({ x: 10, z: 0 }, 0, 1, motion.run), undefined);
  assert.equal(live.status().state, 'error');
  assert.equal(live.reader, null);
  assert.deepEqual(velocityOf(motion, 0), [0, 3]);
  motion.advance(500);
  near(motion.estimate().z, 1.5);
  assert.deepEqual(live.walls(factory, origin, manual, true), []);
  assert.equal(warn.mock.callCount(), 1);
  assert.ok(live.walls(night, origin, manual, true).guide);
  assert.deepEqual(live.walls(factory, origin, manual, true), []);
  assert.equal(live.status().state, 'error');
});

test('bounded guidance cannot stop sprint, drag a fix, or permanently pin the marker', () => {
  const motion = new MotionModel({}, () => 0);
  const guide = wallAssist({ constrain: pos => pos });
  motion.fix(0, 0, 0, true, false, guide);
  motion.setKeys(KEY.forward | KEY.sprint, 0);
  for (let t = 50; t <= 1500; t += 50) {
    motion.advance(t);
    assert.ok(Math.abs(motion.pos.z - motion.estimate().z) <= MAX_ADJUSTMENT);
    assert.ok(motion.sprinting());
    if (t <= 200) near(motion.estimate().z, 0);
  }
  near(motion.estimate().z, 1.5 * 6.5);
  motion.fix(5, 10, 1500, true, false, guide);
  near(motion.estimate().x, 5);
  near(motion.estimate().z, 10);
  motion.reset();
  assert.equal(motion.estimate(), null);
});

test('a stationary jump releases an old adjustment and a fresh fix can use walls again', () => {
  const motion = new MotionModel({}, () => 0, { jump: 'press' });
  const guide = wallAssist({ constrain: pos => pos });
  motion.fix(0, 0, 0, true, false, guide);
  motion.setKeys(KEY.forward, 0);
  motion.setKeys(0, 300);
  near(motion.estimate().z, 0);
  motion.setKeys(KEY.jump, 350);
  motion.setKeys(0, 400);
  motion.setKeys(KEY.forward, 500);
  assert.deepEqual(velocityOf(motion, 0), [0, 3]);
  motion.advance(1000);
  near(motion.estimate().z, 2.4);
  motion.fix(0, 2.4, 1000, true, false, guide);
  motion.advance(1100);
  near(motion.estimate().z, 2.4);
});
