'use strict';

const assert = require('node:assert/strict');
const { EventEmitter } = require('node:events');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { readControls, syncBinding } = require('../src/controls.js');
const { shotKeyOf } = require('../src/motion.js');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mm-controls-'));
const file = path.join(dir, 'Control.ini');
const write = (key, encoding = 'utf8') => fs.writeFileSync(file, '\uFEFF' + JSON.stringify({
  KeyBindings: [{ KeyName: 'MakeScreenshot', Variants: [{ KeyCode: key }] }],
}), encoding);

try {
  assert.equal(readControls(file).error, 'missing');
  write('PrintScreen', 'utf16le');
  assert.equal(readControls(file).key.vk, 44);
  write(['LeftControl', 'P']);
  assert.equal(readControls(file).key, null);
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

  // Exercise the actual main-process scheduler without Electron, a game or keyboard input.
  const section = source.slice(source.indexOf('const auto = { timer:'), source.indexOf('function setupFacing()'));
  let now = 100000, tick, friends = [], calls = [];
  const state = { raid: { startT: 90000 }, detected: { key: 'woods' }, player: {} };
  const store = { data: { autoShot: true, autoShotSeconds: 10, liveMove: true } };
  const ctx = {
    readControls, syncBinding, state, store, TEST: false, __dirname,
    Date: { now: () => now }, controlFile: () => file,
    setInterval: fn => { tick = fn; return 1; }, clearInterval: () => {},
    ensureHelper: async () => 'fake', statusInfo: () => ({}), send: () => {},
    inRaid: () => !state.raid.endT, facing: null, keysWatched: () => true,
    party: { peers: () => friends }, motion: { estimate: () => ({ r: 4, moved: 6 }) },
    SHOT_LAG_MS: 200,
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
    console.log('ok  control formats, live rebinding, smart capture, confirmation, recovery and raid guards');
  }
  check().finally(() => { fs.unlinkSync(file); fs.rmdirSync(dir); });
} catch (e) {
  if (fs.existsSync(file)) fs.unlinkSync(file);
  fs.rmdirSync(dir);
  throw e;
}
