'use strict';
// Invoked only by compatibility.rs. Run the existing Electron session and IPC
// handlers in-process, with a synthetic profile, controlled time and no desktop.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { compileFunction } = require('node:vm');
const { createRequire } = require('node:module');
const { EventEmitter } = require('node:events');

const root = process.argv[2];
assert.match(path.basename(path.dirname(root)), /^mm-compat-(node|maps)-\d+$/);
assert.equal(path.basename(root), 'reference');
const main = path.resolve(process.env.TARKOV_TEST_ELECTRON_ROOT || path.join(__dirname, '../..'), 'main.js');
const load = createRequire(main);
const { visible } = load('./renderer/exits.js');
const handlers = new Map();
const electron = {
  app: { getPath: () => root, getVersion: () => 'test', on() {}, whenReady: () => new Promise(() => {}) },
  ipcMain: { handle: (name, fn) => handlers.set(name, fn) },
  protocol: { handle() {}, registerSchemesAsPrivileged() {} },
};
const ipc = (action, ...args) => handlers.get('mm:' + action)(null, ...args);
let now = new Date(2026, 0, 15, 12).getTime();
class Clock extends Date { static now() { return now; } }

// main.js has no exports. Append the adapter in the same lexical scope so the
// test observes real handlers without starting Electron or injecting test APIs.
const create = compileFunction(fs.readFileSync(main, 'utf8') + `
  createWindow = runTestShot = startFacing = startAutoShot = () => {};
  detectGameLang = () => 'es-mx';
  detectLogsDir = () => path.join(app.getPath('userData'), 'Logs');
  detectScreensDir = () => path.join(app.getPath('userData'), 'Screenshots');
  refreshData = async () => false;
  DataStore.prototype.getSvg = async () => null;
  return {
    async start() { await boot(); logs.stop(); },
    poll() { for (const event of logs.poll()) logs.emit('event', event); },
    photo(file, t) { shots.emit('position', { ...Geo.parseScreenshotName(file), file, t }, { initial: false }); },
    flush() { saveRaidNow(); store.flush(); userFile.flush(); },
    state, events: () => replayEvents
  };
`, ['require', '__dirname', 'process', 'Date', 'setInterval'], { filename: main });

function modules(name) {
  if (name === 'electron') return electron;
  // Finish the periodic raid save before a simulated restart.
  if (name === 'fs') return { ...fs, writeFile: (file, bytes) => fs.writeFileSync(file, bytes) };
  return load(name);
}

async function start() {
  const proc = { argv: ['node', '--test-shot', '--no-refresh'], stdout: new EventEmitter(), stderr: new EventEmitter() };
  const app = create(modules, path.dirname(main), proc, Clock, () => {});
  await app.start();
  return app;
}

async function check(app, label, native) {
  const { map, settings, player, trail, pack, raid, status } = ipc('init');
  const quests = ipc('quests'), route = ipc('route', map.key), plan = ipc('plan'), index = ipc('quest-index');
  const { name, bosses, spawns, extracts, transits } = await ipc('map', map.key);
  app.flush();
  const read = file => fs.existsSync(path.join(root, file)) ? JSON.parse(fs.readFileSync(path.join(root, file))) : null;
  const reference = {
    events: app.events(), detected: app.state.detected, lang: status.lang,
    raidFile: read('raid-now.json'), questFile: read('quests.json'),
    visible: extracts.filter(e => visible(e, raid, settings.show)).map(e => e.id),
    map, settings, player, trail, pack, raid, quests, index, route, plan, name, bosses, spawns, extracts, transits,
  };
  try { assert.deepStrictEqual(native, JSON.parse(JSON.stringify(reference))); }
  catch (error) { console.error('Snapshot:', label); throw error; }
}

async function replay() {
  let app = await start();
  for (const [action, a, b, c, t] of JSON.parse(fs.readFileSync(0, 'utf8'))) {
    switch (action) {
      case 'log': now = c; fs.appendFileSync(path.join(root, a), b); app.poll(); break;
      case 'photo': now = c; app.photo(a, b); break;
      case 'edit': now = t; await ipc(a, b, c); break;
      case 'restart': app.flush(); app = await start(); break;
      case 'uncached-language': {
        const { settings, status } = ipc('init');
        assert.deepStrictEqual(settings, a);
        assert.equal(status.lang, 'en');
        assert.equal(app.state.detected, null);
        break;
      }
      case 'check': await check(app, a, b); break;
      default: throw new Error('Unknown action ' + action);
    }
  }
}

replay().catch(error => { console.error(error.stack); process.exitCode = 1; });
