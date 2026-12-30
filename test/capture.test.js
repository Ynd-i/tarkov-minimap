'use strict';

const assert = require('node:assert/strict');
const { EventEmitter } = require('node:events');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { readControls, syncBinding } = require('../src/controls.js');
const { shotKeyOf } = require('../src/motion.js');
const { ScreenshotWatcher } = require('../src/screens.js');
const { DEFAULTS, JsonFile } = require('../src/settings.js');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-controls-'));
const file = path.join(dir, 'Control.ini');
const write = (key, encoding = 'utf8') => fs.writeFileSync(file, '\uFEFF' + JSON.stringify({
  KeyBindings: [{ KeyName: 'MakeScreenshot', Variants: [{ KeyCode: key }] }],
}), encoding);
const writeSlots = (first, second) => fs.writeFileSync(file, JSON.stringify({
  keyBindings: [
    { keyName: 'Console', variants: [{ keyCode: ['F12'] }, { keyCode: [] }], pressType: 'Press' },
    { keyName: 'MakeScreenshot', variants: [{ keyCode: first }, { keyCode: second }], pressType: 'Press' },
  ],
}));

try {
  const settings = path.join(dir, 'settings.json');
  const store = new JsonFile(settings, DEFAULTS);
  assert.equal(store.data.autoShot, false, 'simulated key presses are opt-in on a new install');
  try {
    fs.writeFileSync(settings, JSON.stringify({ autoShot: true }));
    assert.equal(new JsonFile(settings, DEFAULTS).data.autoShot, true, 'keep a saved opt-in');
    fs.writeFileSync(settings, JSON.stringify({ autoShotSeconds: 10 }));
    assert.equal(new JsonFile(settings, DEFAULTS).data.autoShot, false, 'stay off when the setting is absent');
  } finally {
    if (fs.existsSync(settings)) fs.unlinkSync(settings);
  }
  assert.equal(readControls(file).error, 'missing');
  write('PrintScreen', 'utf16le');
  assert.equal(readControls(file).key.vk, 44);
  write(['LeftControl', 'P']);
  assert.equal(readControls(file).key, null);
  writeSlots(['Pause'], []);
  assert.deepEqual(readControls(file, 'F12').key, { name: 'Pause', vk: 19 }); // F12 is console only
  assert.equal(readControls(file).consoleConflict, false);
  writeSlots([], ['F12']);
  assert.equal(readControls(file).consoleConflict, true);
  assert.deepEqual(readControls(file).key, { name: 'F12', vk: 123 });
  writeSlots(['Print'], ['F12']);
  assert.deepEqual(readControls(file).keys, ['Print', 'F12']);
  assert.equal(readControls(file).key.name, 'Print');
  assert.equal(readControls(file, 'F12').key.vk, 123);
  writeSlots(['LeftControl', 'F12'], ['Mouse1']);
  assert.equal(readControls(file, 'F12').key, null);
  write(['F12']);
  assert.equal(readControls(file).key.vk, 123);
  const binding = { keyName: 'Screenshot', variants: [{ keyCode: ['P'] }] };
  assert.equal(shotKeyOf({ keyBindings: [binding] }).vk, 80);
  binding.pressType = 'DoubleClick';
  assert.equal(shotKeyOf({ keyBindings: [binding] }), null);

  const source = fs.readFileSync(path.join(__dirname, '../main.js'), 'utf8');
  // A test runner can disconnect while Electron is still rendering the screenshot.
  const startup = source.slice(source.indexOf('const args = {};'), source.indexOf('const LOG_CACHE_VERSION'));
  for (const testShot of [false, true]) {
    const argv = testShot ? ['electron', '--test-shot=out.png'] : ['electron'];
    const stdout = new EventEmitter(), stderr = new EventEmitter();
    vm.runInNewContext(startup, { process: { argv, stdout, stderr } });
    for (const stream of [stdout, stderr]) {
      if (!testShot) {
        assert.equal(stream.listenerCount('error'), 0);
        continue;
      }
      const brokenPipe = Object.assign(new Error('broken pipe'), { code: 'EPIPE' });
      stream.emit('error', brokenPipe);
      stream.emit('error', brokenPipe);
      const other = Object.assign(new Error('write failed'), { code: 'EIO' });
      assert.throws(() => stream.emit('error', other), err => err === other);
    }
  }
  console.log('ok  only --test-shot tolerates broken output pipes');

  // The exit key asks for pictures until the list was read. The game first shows only a heading.
  {
    const code = source.slice(source.indexOf('const panel = {'), source.indexOf('function wantsExitRead('));
    let at = 0, timers = [], shots = [], allow = () => true;
    const world = {
      DoubleTap: class { press() { return true; } }, store: { data: { autoShot: true } }, exitPanel: {}, inRaid: () => true,
      auto: { exe: 'x', key: { vk: 1 } }, Date: { now: () => at }, Math,
      setTimeout: (fn, ms) => { const timer = { fn, due: at + ms }; timers.push(timer); return timer; },
      clearTimeout: (timer) => { timers = timers.filter((x) => x !== timer); },
      pressShot: (done) => { const ok = allow(); if (ok) shots.push(at); if (done) done(ok); },
    };
    vm.runInNewContext(code + '\nthis.panel = panel;', world);
    const run = (until) => {
      for (;;) {
        const timer = timers.filter((x) => x.due <= until).sort((a, b) => a.due - b.due)[0];
        if (!timer) break;
        timers = timers.filter((x) => x !== timer);
        at = timer.due;
        timer.fn();
      }
      at = until;
    };
    const press = () => { shots = []; world.onExitsKey(true, at); world.onExitsKey(false, at + 50); };
    at = 10000; press(); run(20000);
    assert.deepEqual(shots, [12000, 13500, 15000]);
    press(); run(22500); world.panel.at = 0; run(30000);    // the first picture held the complete list
    assert.deepEqual(shots, [22000]);
    press(); run(32500); world.onExitsKey(true, at); world.onExitsKey(false, at + 50); run(40000);
    assert.deepEqual(shots, [32000, 34500, 36000, 37500]);  // pressed again: only the new ones follow
    let refused = 1;
    allow = () => !refused || !refused--;
    press(); run(50000);
    assert.deepEqual(shots, [42500, 43500, 45000]);         // a refused press is tried once more
  }
  console.log('ok  the exit key asks for pictures until the list was read');

  // Exercise the actual main-process scheduler without Electron, a game or keyboard input.
  const section = source.slice(source.indexOf('const auto = { timer:'), source.indexOf('function setupFacing()'));
  let now = 100000, tick, friends = [], calls = [];
  const state = { raid: { startT: 90000 }, detected: { key: 'woods' }, player: {} };
  Object.assign(store.data, { autoShot: true, autoShotSeconds: 10 });
  const ctx = {
    readControls, syncBinding, state, store, TEST: false, __dirname,
    Date: { now: () => now }, controlFile: () => file,
    setInterval: fn => { tick = fn; return 1; }, clearInterval: () => {},
    ensureHelper: async () => 'fake', statusInfo: () => ({}), send: () => {},
    inRaid: () => !state.raid.endT, facing: null, keysWatched: () => true,
    party: { peers: () => friends }, motion: { estimate: () => ({ r: 4, moved: 6 }) },
    SHOT_LAG_MS: 200, exitPanel: {},
    execFile: (_, args, opts, callback) => { calls.push(args[0]); callback(null, 'ok ' + now); },
  };
  state.paths = { screensOk: true };
  vm.runInNewContext(section + '\nthis.capture = auto;', ctx);
  async function check() {
    await ctx.startAutoShot();
    ctx.capture.lastAt = now - 10000;
    tick();
    assert.equal(calls.length, 0);
    // after a jump or a second tap of sprint a picture is due 1.5 s later, but never before the interval
    ctx.unsure(now - 1000);
    assert.equal(ctx.shotDue(now), false);
    ctx.unsure(now + 400);                                  // another jump does not put it off
    assert.equal(ctx.shotDue(now + 500), true);
    ctx.capture.lastAt = now - 5000;
    assert.equal(ctx.shotDue(now + 500), false);            // the interval has not passed
    ctx.capture.lastAt = now - 10000;
    ctx.capture.unsureAt = ctx.capture.lastAt - 1;
    assert.equal(ctx.shotDue(now + 500), false);            // a picture has been taken since
    ctx.capture.unsureAt = 0;
    // The game shows the exits by itself when a raid starts: a picture is due at 3 and at 5.5
    // seconds, whatever the interval, until the complete list was read.
    const start = state.raid.startT;
    const opening = (age, lastAge) => { state.raid.startT = now - age; ctx.capture.lastAt = now - age + lastAge; return ctx.openingShot(now); };
    assert.equal(opening(2900, -5000), false);
    assert.equal(opening(3000, 1900), true);                // the first picture can come too early
    assert.equal(opening(5400, 3100), false);
    assert.equal(opening(5500, 3100), true);
    assert.equal(opening(8900, 5600), false);
    assert.equal(opening(9000, -5000), false);              // the list is gone by then
    state.raid.listRead = true;
    assert.equal(opening(3000, -5000), false);
    state.raid.listRead = false;
    store.data.exitRead = false;
    assert.equal(opening(3000, -5000), false);
    delete store.data.exitRead;
    state.raid.startT = start;
    ctx.capture.lastAt = now - 10000;
    friends = [{ age: 0, map: 'woods', inRaid: true }];
    tick();
    assert.deepEqual(calls, ['--vk=123']);
    assert.equal(ctx.capture.info.taken, 0);
    assert.equal(ctx.shotLag(now + 250).own, true);
    assert.equal(ctx.capture.info.taken, 1);
    now += 9999;
    tick();
    assert.equal(calls.length, 1);
    write(['F10']);
    now++;
    tick();
    assert.equal(calls[1], '--vk=121');
    now += 5000;
    tick();
    assert.equal(ctx.capture.info.state, 'unconfirmed');
    now += 10000;
    tick();
    assert.equal(calls.length, 2);
    assert.equal(ctx.shotLag(now).own, false);
    assert.equal(ctx.capture.info.state, 'confirmed');
    fs.writeFileSync(file, '{');
    now += 10000;
    tick();
    assert.equal(ctx.capture.info.state, 'invalid');
    assert.equal(ctx.capture.key, null);
    write(['F9']);
    now += 5000;
    tick();
    assert.deepEqual(calls, ['--vk=123', '--vk=121', '--vk=120']);
    ctx.shotLag(now + 200);
    state.raid.endT = now;
    now += 15000;
    tick();
    ctx.pressShot();
    assert.equal(calls.length, 3);
    store.data.autoShot = false;
    await ctx.startAutoShot();
    assert.equal(ctx.capture.key, null);
    assert.equal(ctx.capture.info.key, 'F9');
    assert.equal(ctx.capture.info.state, 'off');
    writeSlots(['Print'], ['F12']);
    store.data.autoShotKey = 'F12';
    ctx.refreshBinding();
    assert.equal(ctx.capture.info.key, 'F12');
    assert.equal(ctx.capture.key, null);
    state.raid.endT = null;
    ctx.pressShot();
    assert.equal(calls.length, 3);

    // A changed key must not inherit the previous key's timeout.
    store.data.autoShot = true;
    await ctx.startAutoShot();
    tick();
    assert.equal(calls[3], '--vk=123');
    writeSlots(['Pause'], []);
    now += 5000;
    tick();
    assert.equal(ctx.capture.info.key, 'Pause');
    assert.notEqual(ctx.capture.info.state, 'unconfirmed');
    now += 5000;
    tick();
    assert.equal(calls[4], '--vk=19');
    ctx.shotLag(now + 100);

    // A real filename can arrive before shotkey exits. Check the first position is shareable
    // and the scheduler does not pause five seconds later. No keyboard or network is used.
    const self = source.slice(source.indexOf('function partySelf()'), source.indexOf('let partyTimer'));
    const screens = source.slice(source.indexOf('function startScreens()'), source.indexOf('async function startLogs('));
    Object.assign(ctx, {
      ScreenshotWatcher, path, shots: null, dirOk: () => true, keysWatched: () => false,
      correctPose: () => ({}), recordCheck() {}, truePosition() {}, noteStart() {}, settleSpawnSide() {},
      wantsExitRead: () => false, yawOf: () => 0,
    });
    vm.runInNewContext(self + screens, ctx);
    store.data.screenshotsDir = dir;
    store.data.autoShotTrash = false;
    state.player = null;
    now = Date.now();
    state.raid.startT = now - 20000;                        // past the pictures of the opening list
    writeSlots(['Print'], ['F12']);
    const picture = path.join(dir, '2026-06-03[23-04]_10.04, 1.26, -20.50_0.0, 0.0, 0.0, 1.0_0.00 (0).png');
    ctx.startScreens();
    try {
      assert.deepEqual({ ...ctx.partySelf() }, { inRaid: true, map: 'woods' });
      ctx.execFile = (_, args, opts, callback) => {
        assert.equal(args[0], '--vk=123');
        fs.writeFileSync(picture, '');
        ctx.shots.scan();
        callback(null, 'ok ' + now);
      };
      tick();
      const peer = ctx.partySelf();
      assert.deepEqual([peer.inRaid, peer.map, peer.x, peer.z], [true, 'woods', 10.04, -20.5]);
      assert.equal(ctx.capture.info.taken, 2);
      now += 5000;
      tick();
      assert.equal(ctx.capture.info.state, 'confirmed');
      state.raid.endT = now;
      assert.deepEqual({ ...ctx.partySelf() }, { inRaid: false });
    } finally {
      ctx.shots.stop();
      if (fs.existsSync(picture)) fs.unlinkSync(picture);
    }
    console.log('ok  control formats, F12 selection, live rebinding, capture, recovery and first shared position');
  }
  check().finally(() => { fs.unlinkSync(file); fs.rmdirSync(dir); });
} catch (e) {
  if (fs.existsSync(file)) fs.unlinkSync(file);
  fs.rmdirSync(dir);
  throw e;
}
