'use strict';
// Tarkov Minimap - main process.
// Reads only what the game itself writes to disk: screenshot file names (position + facing) and
// the text logs (current map, session mode, quest start/finish). Nothing touches the game process.

const { app, BrowserWindow, Tray, Menu, globalShortcut, ipcMain, dialog, shell, screen, nativeImage, net, protocol } = require('electron');
const path = require('path');
const fs = require('fs');
const { execFile } = require('child_process');

const { DEFAULTS, JsonFile, loadSettings, setPath } = require('./src/settings.js');
const { DataStore, dataMode } = require('./src/data.js');
const { LogWatcher } = require('./src/logs.js');
const { QuestTracker } = require('./src/quests.js');
const { ScreenshotWatcher } = require('./src/screens.js');
const { planRoute, bringList, setExit } = require('./src/route.js');
const { ExitRules, sidesWithout, insideOutline, LEARN_M, SPAWN_S } = require('./src/exits.js');
const { character, noteCharacter, noteSpawn, settleSpawn, exitKey, exitTable, orderScope, raidExits, routeExits } = require('./src/raidexits.js');
const { MouseWatch, ensureHelper, yawOf, quatOfYaw, SHOT_LAG_MS, BIG } = require('./src/facing.js');
const { moveKeys, aimKeysOf, controlsOf, packKeyOf, exitsKeyOf, KEY } = require('./src/motion.js');
const { createTracker, turnView, correctPose } = require('./src/tracking.js');
const { readCollisionMaps } = require('./src/collisions.js');
const { LiveGeometry, catalog, detectMap, lastMap, defaultFolders } = require('./src/live-geometry.js');
const { WallLayer } = require('./src/wall-layer.js');
let exitPanel = null;              // src/exitpanel.js: reads the game's exit list from a screenshot file
try { exitPanel = require('./src/exitpanel.js'); } catch (e) { /* not there: the list is typed in instead */ }
const { Track, DoubleTap, legAt, thin } = require('./src/track.js');
const { velocityOf } = require('./src/velocity.js');
const { Progress } = require('./src/progress.js');
const Geo = require('./renderer/geo.js');

// ---- command line (used for testing; normal launches pass nothing) ----------------------------
const args = {};
for (const a of process.argv.slice(1)) {
  const m = /^--([\w-]+)(?:=(.*))?$/.exec(a);
  if (m) args[m[1]] = m[2] === undefined ? true : m[2];
}
const TEST = !!args['test-shot'];
if (TEST) {
  // The runner may close its pipes before capture finishes. Write errors arrive asynchronously.
  for (const stream of [process.stdout, process.stderr]) {
    stream.on('error', err => {
      if (err.code !== 'EPIPE') throw err;
    });
  }
}
if (args['user-data']) app.setPath('userData', path.resolve(String(args['user-data'])));

const LOG_CACHE_VERSION = 5;
const TRAIL_MAX = 6000;           // points of the trail kept, more than a whole raid takes
const TRAIL_TOL = 0.4;            // metres the drawn trail may differ from the worked out path
const GAME_LANG = { ch: 'zh', cz: 'cs', ge: 'de', jp: 'ja', kr: 'ko', po: 'pt', tu: 'tr', 'es-mx': 'es' };
const API_LANGS = ['cs', 'de', 'en', 'es', 'fr', 'hu', 'it', 'ja', 'ko', 'pl', 'pt', 'ro', 'ru', 'sk', 'tr', 'zh'];

let win = null;
let tray = null;
let store = null;     // settings.json
let userFile = null;  // quests.json: manual quest corrections + objectives ticked off
let data = null;
let logs = null;
let shots = null;
let quitting = false;
const tracker = new QuestTracker();
let replayEvents = [];
let exitRules = new ExitRules(null);
let facing = null;                 // FacingModel
let mouse = null;                  // MouseWatch (helper program)
let motion = null;                 // MotionModel
let collisionMaps = { maps: {} };
let geometry = null;
const wallLayer = new WallLayer(layer => { if (!quitting) send('walls', { layer }); });
const raidProfiles = new Set();    // selected base profiles and characters seen entering raids
const track = new Track();         // the path since the last true position
const progress = new Progress(); // quest requirements completed on the way
let partyLib = null;               // src/party.js: positions shared inside a group of friends
try { partyLib = require('./src/party.js'); } catch (e) { /* no sharing then */ }
let party = null;
let exitOrder = null;              // data/exit-order.json: the game's numbering of exits, where known
const PACK_BIT = 512;              // the helper's tenth key: "drop backpack"
const EXITS_BIT = 1024;            // its eleventh: "show the time and the exit list"
const EXIT_END_S = 15;             // a true position this close to the end of the raid tells where it ended

// Map tiles are served to the window from disk (and saved there the first time they are needed).
protocol.registerSchemesAsPrivileged([{ scheme: 'mmtile', privileges: { standard: true, secure: true } }]);

const state = {
  mode: 'Regular',     // session mode last seen in the game log
  detected: null,      // { key, apiMapId, preset, scenePreset, t } map the game loaded last
  player: null,        // { x, y, z, q, t, file }
  trail: [],
  hotkeys: {},
  paths: { screens: null, logs: null, screensOk: false, logsOk: false },
  logFolders: 0,
  gameLang: 'en',
  dataStatus: { loading: false, error: null },
  ready: false,
  raid: freshRaid(0),    // the raid the game loaded last
  sens: null,          // the game's mouse sensitivity setting
  big: null,           // the last big correction: { t, facingOff, why, off, margin, whyPos, secs }
  whys: {},            // how often each cause came up since the minimap started
  checks: 0,           // comparisons of an estimate with the truth since then
  pack: null,          // where the backpack was dropped: { key, x, y, z, t, r, pending }
  lastFix: null,       // the last true position: { x, y, z, t }
  mouseState: 'off',   // off | listening | stopped | failed
  turning: false,
  offline: { tiles: 0, done: false },
};

function freshRaid(t) {
  return {
    sceneT: t || 0, startT: null, endT: null, firstPos: null, profile: null, side: null, transit: false,
    explicitSide: false, sideOverride: null, listedSide: null, // direct log evidence, player correction and character from the game's list
    clockEnd: null, // when the raid closes, from the game's own raid clock in its log
    zone: null,     // the side of the map the raid started on
    zoneBy: null,   // how that is known: spawn | near (likely) | learned | user | exit
    spawn: null,    // where the raid started, as near as it is known: { x, z, secs }
    from: null,     // the first place seen in this raid, on every map: { x, z, secs }; the quest route starts here
    route: null,    // the quest route worked out for this raid (see routeFor)
    hidden: [],     // exits the player said they do not have this raid
    listed: null,   // exit id -> its number in the game's own list, read this raid from a screenshot of that list
  };
}

// ---- helpers ----------------------------------------------------------------------------------

function send(type, payload) {
  if (win && !win.isDestroyed()) win.webContents.send('mm:event', Object.assign({ type }, payload || {}));
}

function currentMode() {
  const o = store.data.modeOverride;
  return o && o !== 'auto' ? o : state.mode;
}

function currentMapKey() {
  const s = store.data;
  const keys = data.mapDefs.map((d) => d.key);
  if (s.autoMap && state.detected && keys.includes(state.detected.key)) return state.detected.key;
  if (s.manualMap && keys.includes(s.manualMap)) return s.manualMap;
  if (state.detected && keys.includes(state.detected.key)) return state.detected.key;
  return keys.includes('customs') ? 'customs' : keys[0] || null;
}

function mapInfo() {
  return { key: currentMapKey(), auto: !!store.data.autoMap, detectedKey: state.detected ? state.detected.key : null };
}

function statusInfo() {
  return {
    mode: currentMode(), detectedMode: state.mode, modeOverride: store.data.modeOverride,
    paths: state.paths, controlsPath: controlFile(), customControls: !!store.data.controlsDir, logFolders: state.logFolders,
    gameLang: state.gameLang, lang: data ? data.lang : 'en',
    data: { fetchedAt: data ? data.meta.fetchedAt : 0, loading: state.dataStatus.loading, error: state.dataStatus.error, has: data ? data.hasData() : false,
      seasonError: dataMode(currentMode()) === 'pvp-season' ? data?.meta.seasonError : null },
    hotkeys: state.hotkeys,
    ready: state.ready,
    facing: { on: !!store.data.liveFacing, helper: state.mouseState, calibrated: !!(facing && facing.k), turning: state.turning, lastError: facing?.lastError },
    pack: { on: store.data.packMark !== false, key: state.packKey || null, double: !packTap.single },
    exitRead: { on: store.data.exitRead !== false && !!exitPanel, key: state.exitsKey || null, double: !exitsTap.single, shots: !!store.data.autoShot, last: panel.info || null },
    party: state.party ? { on: !!state.party.on, code: state.party.code, name: state.party.name, open: state.party.open, relays: (state.party.relays || []).length, clock: !!state.party.clock, delay: party ? party.delay() : null }
      : { on: false, code: '', available: !!partyLib },
    motion: { on: !!store.data.liveMove, speeds: motion ? motion.measured() : null, check: state.lastCheck || null, ring: motion ? motion.scale : 1 },
    geometry: geometry?.status(),
    corrections: { last: state.big, causes: state.whys, checks: state.checks },
    autoShot: Object.assign({ on: !!store.data.autoShot, seconds: store.data.autoShotSeconds, smart: store.data.autoShotSmart !== false }, auto.info),
    storage: data ? data.cacheDir : null,
    version: app.getVersion(),
  };
}

function regQuery(key, extra) {
  return new Promise((resolve) => {
    execFile('reg', ['query', key].concat(extra), { windowsHide: true, maxBuffer: 16 * 1024 * 1024 }, (err, out) => resolve(err ? '' : String(out)));
  });
}

// Finds <game install>\Logs through the uninstall entries Windows keeps for installed programs.
async function detectLogsDir() {
  const hives = [
    'HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall',
    'HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall',
    'HKCU\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall',
  ];
  const found = [];
  // the game's own Unity log names the install folder, whatever it is called and whichever launcher put it there
  const fromLog = installFromPlayerLog();
  if (fromLog) found.push(fromLog);
  for (const hive of hives) {
    const out = await regQuery(hive, ['/s', '/v', 'InstallLocation']);
    let key = '';
    for (const line of out.split(/\r?\n/)) {
      if (/^HKEY_/.test(line)) { key = line.slice(line.lastIndexOf('\\') + 1); continue; }
      const m = /^\s+InstallLocation\s+REG_\w+\s+(.+)/.exec(line);
      if (!m) continue;
      const loc = m[1].trim().replace(/^"|"$/g, '');
      // by the entry's name or by the folder's: the folder may be called anything
      if ((/tarkov/i.test(loc) || /tarkov/i.test(key)) && !/arena/i.test(loc + ' ' + key)) found.push(loc);
    }
  }
  for (const loc of found) {
    for (const sub of ['Logs', path.join('build', 'Logs')]) {
      const dir = path.join(loc, sub);
      try { if (fs.statSync(dir).isDirectory()) return dir; } catch (e) { /* try next */ }
    }
  }
  return null;
}

function installFromPlayerLog() {
  for (const name of ['Player.log', 'Player-prev.log']) {
    try {
      const fd = fs.openSync(path.join(app.getPath('home'), 'AppData', 'LocalLow', 'Battlestate Games', 'EscapeFromTarkov', name), 'r');
      const buf = Buffer.alloc(32768);
      const n = fs.readSync(fd, buf, 0, buf.length, 0);
      fs.closeSync(fd);
      const m = /([A-Za-z]:[\\/][^\r\n"'<>|*?]*?)[\\/]EscapeFromTarkov_Data[\\/]/.exec(buf.toString('utf8', 0, n));
      if (m) return path.normalize(m[1]);
    } catch (e) { /* the game has not run on this PC yet */ }
  }
  return null;
}

// A folder that was not there at start is looked for again: the game makes its Screenshots folder
// with the first screenshot, and the game itself may be installed or started later.
let recheckBusy = false;
async function recheckFolders() {
  if (!state.ready || recheckBusy || TEST && !args['test-recheck']) return;
  recheckBusy = true;
  try {
    if (!TEST && !store.data.autoShot) refreshBinding(); // keep the displayed key current in manual mode too
    if (!state.paths.screensOk && dirOk(store.data.screenshotsDir || detectScreensDir())) { startScreens(); send('status', { status: statusInfo() }); }
    if (!state.paths.logsOk) {
      const dir = store.data.logsDir || (await detectLogsDir());
      if (dirOk(dir)) { await startLogs(false); send('status', { status: statusInfo() }); send('map', { map: mapInfo() }); send('raid', { raid: raidInfo() }); send('quests'); }
    }
  } catch (e) { /* next time */ }
  recheckBusy = false;
}

function detectScreensDir() {
  return path.join(app.getPath('documents'), 'Escape from Tarkov', 'Screenshots');
}

function detectGameLang() {
  try {
    const ini = fs.readFileSync(path.join(app.getPath('appData'), 'Battlestate Games', 'Escape from Tarkov', 'Settings', 'Game.ini'), 'utf8');
    const m = /"Language"\s*:\s*"([\w-]+)"/.exec(ini);
    if (m) return m[1].toLowerCase();
  } catch (e) { /* not installed in the default place */ }
  return 'en';
}

function resolveLang() {
  const want = store.data.language && store.data.language !== 'auto' ? store.data.language : GAME_LANG[state.gameLang] || state.gameLang;
  return API_LANGS.includes(want) ? want : 'en';
}

function dirOk(dir) {
  try { return !!dir && fs.statSync(dir).isDirectory(); } catch (e) { return false; }
}

// ---- quests -----------------------------------------------------------------------------------

function userBucket(name, mode) {
  const d = userFile.data;
  if (!d[name]) d[name] = {};
  if (!d[name][mode]) d[name][mode] = {};
  return d[name][mode];
}

// Which quest every requirement belongs to (per data set).
const owners = {};
function ownerOf(dm, objectiveId) {
  const ds = data.dataset(dm);
  if (!ds) return null;
  if (!owners[dm] || owners[dm].ds !== ds) {
    const map = new Map();
    for (const t of ds.tasks) for (const o of t.objectives) map.set(o.id, t.id);
    owners[dm] = { ds, map };
  }
  return owners[dm].map.get(objectiveId) || null;
}

// A tick is only good for the run of the quest it was made in: accepting the quest again (after
// failing it, or after a wipe) brings its requirements back.
function dropStaleTicks(mode) {
  const dm = dataMode(mode);
  const p = tracker.profile(mode);
  let changed = false;
  for (const name of ['done', 'auto', 'checked']) {
    const bucket = userBucket(name, mode);
    for (const id of Object.keys(bucket)) {
      const v = bucket[id];
      const t = typeof v === 'number' ? v : v && v.t;
      const st = p.status.get(ownerOf(dm, id));
      if (t && ((st && st.s === 'active' && st.t > t) || t < p.wipeAt)) { delete bucket[id]; changed = true; }
    }
  }
  return changed;
}

function questsPayload() {
  const mode = currentMode();
  const dm = dataMode(mode);
  const key = currentMapKey();
  const manual = userBucket('manual', mode);
  const before = Object.keys(manual).length;
  const active = tracker.activeIds(mode, manual, data.knownTaskIds(dm));
  const stale = dropStaleTicks(mode);
  if (Object.keys(manual).length !== before || stale) userFile.save();
  const auto = userBucket('auto', mode);
  const checked = userBucket('checked', mode);
  return {
    mode,
    mapKey: key,
    mapTasks: key ? data.mapQuests(dm, key, userBucket('plantTimes', mode)) : [],
    active: Array.from(active),
    completed: Array.from(tracker.completedIds(mode)),
    done: Array.from(new Set(Object.keys(userBucket('done', mode)).concat(Object.keys(auto)))),
    auto: Object.fromEntries(Object.entries(auto).map(([id, v]) => [id, v.how])),   // ticked by the minimap, and why
    checked: Object.fromEntries(Object.entries(checked).map(([id, v]) => [id, v.keys])), // places probably dealt with
  };
}

// ---- quest requirements completed on the way --------------------------------------------------

const inRaid = () => !!(state.detected && state.raid.startT && !state.raid.endT);
const keysWatched = () => !!(mouse && state.mouseState === 'listening' && store.data.liveMove);

// The requirements still open on the map being played (not the one being looked at).
function openObjectives() {
  const out = new Map();
  if (!state.detected) return out;
  const mode = currentMode();
  const dm = dataMode(mode);
  const active = tracker.activeIds(mode, userBucket('manual', mode), data.knownTaskIds(dm));
  const done = new Set(Object.keys(userBucket('done', mode)).concat(Object.keys(userBucket('auto', mode))));
  for (const task of data.mapQuests(dm, state.detected.key, userBucket('plantTimes', mode))) {
    if (!active.has(task.id)) continue;
    for (const obj of task.objectives) if (!done.has(obj.id)) out.set(obj.id, { task, obj });
  }
  return out;
}

const HOW_TEXT = { visited: 'Visited', planted: 'Placed' };

// A leg of the path is finished (a true position came in): what does it prove?
function onLeg(leg) {
  if (!leg) return;
  const pack = state.pack;
  if (pack && pack.pending && pack.t <= leg.t1) {
    // the place the backpack was dropped at, now that the path up to here is known better
    const at = leg.trusted || !leg.watched ? legAt(leg, pack.t) : null;
    if (at) { pack.x = at.x; pack.z = at.z; if (at.y != null) pack.y = at.y; pack.r = Math.round(at.slack * 10) / 10 + 1; }
    pack.pending = false;
    send('pack', { pack: state.pack });
  }
  if (store.data.autoQuests === false || !inRaid()) return;
  const open = openObjectives();
  progress.setObjectives(Array.from(open.values()).map((v) => v.obj));
  const events = progress.leg(leg);
  if (!events.length) return;
  const mode = currentMode();
  const auto = userBucket('auto', mode), checked = userBucket('checked', mode);
  const notes = [];
  let changed = false;
  for (const ev of events) {
    const hit = open.get(ev.id);
    if (!hit) continue;
    if (ev.how === 'checked') {
      const cur = checked[ev.id] || (checked[ev.id] = { t: ev.t, keys: [] });
      if (cur.keys.includes(ev.key)) continue;
      cur.keys.push(ev.key); cur.t = ev.t;
    } else {
      auto[ev.id] = { t: ev.t, how: ev.how };
      delete checked[ev.id];
      notes.push((HOW_TEXT[ev.how] || 'Done') + ': ' + hit.task.name + ' \u2013 ' + hit.obj.text);
    }
    changed = true;
  }
  if (!changed) return;
  userFile.save();
  send('quests');
  if (notes.length) send('note', { text: notes.join('\n'), ms: 6000 });
}

// The path shown on the map goes on along these points (up to a true position).
function extendTrail(points) {
  for (const p of thin(points, TRAIL_TOL)) {
    const x = Math.round(p.x * 100) / 100, z = Math.round(p.z * 100) / 100;
    const last = state.trail[state.trail.length - 1];
    if (!last || last[0] !== x || last[1] !== z) state.trail.push([x, z]);
  }
  if (state.trail.length > TRAIL_MAX) state.trail.splice(0, state.trail.length - TRAIL_MAX);
}

// A true position: closes the leg walked since the last one, now corrected with it.
// look: how far the facing was off, see Track.close
function truePosition(x, y, z, t, look) {
  state.lastFix = { x, y, z, t };
  if (!inRaid()) { track.start(x, z, t, y); extendTrail([{ x, z }]); return; }
  const leg = track.close(x, z, t, y, keysWatched(), look);
  extendTrail(state.trail.length ? leg.path : leg.path.slice(-1)); // an emptied trail starts afresh
  onLeg(leg);
}

// ---- friends: everyone in a group sends its own position ---------------------------------------

// What this minimap tells the others: where it takes the character to be, and only in a raid.
function partySelf() {
  const p = state.player;
  if (!inRaid()) return { inRaid: false };
  // The log can identify the raid before the first position arrives. Peers can show why there's no dot.
  if (!p) return { inRaid: true, map: state.detected.key };
  const live = keysWatched() && p.r != null;
  // without the keys the position is as old as the last screenshot: say how far off that can be
  const r = live ? p.r : Math.min(150, 2 + 3 * Math.max(0, (Date.now() - p.t) / 1000));
  // how it is moving, so that the others can carry the marker on until the next message
  const v = keysWatched() ? velocityOf(motion, facing ? facing.heading() : null) : null;
  return { map: state.detected.key, x: p.x, y: p.y, z: p.z, yaw: p.q ? yawOf(p.q) : null, vx: v ? v[0] : null, vz: v ? v[1] : null, r, inRaid: true };
}

let partyTimer = null;
function partyStart() {
  if (!partyLib || (TEST && !args['test-party'])) return; // a hidden test run stays off the network unless told otherwise
  if (TEST) { const [code, name] = String(args['test-party']).split(':'); store.data.party = { code, name }; }
  const cfg = store.data.party || (store.data.party = { code: '', name: '' });
  if (!cfg.code) {
    if (party) party.leave();
    state.party = null;
    send('friends', { friends: [] });
    send('status', { status: statusInfo() });
    return;
  }
  if (!party) {
    party = new partyLib.Party({ WebSocket: globalThis.WebSocket });
    party.on('state', (s) => { state.party = s; send('status', { status: statusInfo() }); });
    party.on('peers', (list) => send('friends', { friends: list }));
    let n = 0;
    partyTimer = setInterval(() => {
      if (!state.party || !state.party.on) return;
      const slow = n++ % 10 === 0;
      if (slow || inRaid()) party.update(partySelf()); // it decides itself whether that is worth a message
      if (slow) send('friends', { friends: party.peers() }); // also keeps "last heard" fresh in the window
    }, 50);
  }
  if (!party.join(cfg.code, cfg.name || 'Player')) { cfg.code = ''; store.save(); }
}

function partyAction(action, arg) {
  if (!partyLib) return { ok: false, why: 'missing' };
  const cfg = store.data.party || (store.data.party = { code: '', name: '' });
  if (action === 'new') cfg.code = partyLib.newCode();
  else if (action === 'join') {
    const code = partyLib.normalizeCode(String(arg || ''));
    if (!code) return { ok: false, why: 'code' };
    cfg.code = code;
  } else if (action === 'leave') cfg.code = '';
  else if (action === 'name') cfg.name = String(arg || '').trim().slice(0, 16);
  else return { ok: false };
  store.save();
  send('settings', { settings: store.data });
  partyStart();
  return { ok: true, code: cfg.code };
}

// ---- the backpack ------------------------------------------------------------------------------

let packTap = new DoubleTap(300, false);
let packDown = false;

function onPackKey(down, t) {
  const pressed = down && !packDown;
  packDown = down;
  if (!pressed || store.data.packMark === false) return;
  if (!packTap.press(t) || !inRaid()) return;
  const p = state.player;
  if (!p) { send('note', { text: 'Backpack drop seen, but your position is not known yet', ms: 4000 }); return; }
  const est = motion && store.data.liveMove ? motion.estimate() : null;
  state.pack = {
    key: state.detected.key, t, y: p.y,
    x: est ? est.x : p.x, z: est ? est.z : p.z,
    r: est ? Math.round(est.r) : Math.round(Math.min(60, 2 + ((t - p.t) / 1000) * 3)), // without the keys: as far as a walk since the last screenshot
    pending: true,
  };
  send('pack', { pack: state.pack });
  send('note', { text: 'Backpack marked on the map', ms: 3000 });
}

function clearPack() {
  if (!state.pack) return;
  state.pack = null;
  send('pack', { pack: null });
}

// ---- the quest route: in which order, and what to bring ------------------------------------------

function openQuests(key) {
  const mode = currentMode(), dm = dataMode(mode);
  const active = tracker.activeIds(mode, userBucket('manual', mode), data.knownTaskIds(dm));
  return {
    tasks: data.mapQuests(dm, key).filter((t) => active.has(t.id)),
    done: new Set(Object.keys(userBucket('done', mode)).concat(Object.keys(userBucket('auto', mode)))),
  };
}

// The route for one map. In a raid it starts where the raid started and keeps its order and its
// numbers while stops are ticked off; before a raid the start is not known and it is provisional.
function routeFor(key) {
  const r = state.raid;
  const { tasks: all, done } = openQuests(key);
  const picks = userBucket('routePick', currentMode());
  const live = !!(state.detected && state.detected.key === key && r.from && !r.endT && character(r) === 'pmc');
  const labels = ((data.def(key) || {}).labels || []).filter((l) => l.position && l.text).map((l) => ({ text: l.text, x: l.position[0], z: l.position[1] }));
  let route;
  if (live) {
    const rr = raidRules();
    const exits = rr ? routeExits(rr.extracts, raidInfo(rr), store.data.show) : [];
    const known = r.route && r.route.key === key ? r.route : null;
    const same = known && all.every((t) => known.quests.some((q) => q.id === t.id) || !t.objectives.some((o) => !o.optional && !done.has(o.id)))
      && all.every((t) => (known.picks[t.id] || null) === (picks[t.id] || null));
    if (same) route = setExit(known, exits);
    else {
      // changed in the middle of the raid: go on from where I am, unless nothing has been done yet
      const begun = known && known.stops.some((s) => s.objs.some((o) => done.has(o.id)));
      if (begun && state.player) r.from = { x: state.player.x, z: state.player.z, secs: r.from.secs, here: true };
      route = r.route = Object.assign(planRoute({ tasks: all, done, start: r.from, exits, labels, picks }), { key, picks: Object.assign({}, picks) });
    }
  } else route = planRoute({ tasks: all, done, start: null, exits: [], labels, picks });
  const going = new Set(route.quests.filter((q) => q.in).map((q) => q.id));
  const tasks = all.filter((t) => going.has(t.id));
  const active = new Set(tasks.map((t) => t.id));
  const stops = route.stops.map((s) => {
    const objs = s.objs.map((o) => Object.assign({ done: done.has(o.id) || !active.has(o.task) }, o));
    return Object.assign({}, s, { objs, done: objs.every((o) => o.done) });
  });
  const bring = bringList(tasks, done, stops);
  // every open quest, also those left out: what it pays, what it asks for and where
  const quests = route.quests.filter((q) => all.some((t) => t.id === q.id)).map((q) => {
    const t = all.find((x) => x.id === q.id);
    return Object.assign({}, q, {
      name: t.name, trader: t.trader, done: !t.objectives.some((o) => !o.optional && !done.has(o.id)),
      bring: bringList([t], done, stops),
      objs: t.objectives.map((o) => ({ id: o.id, text: o.text, done: done.has(o.id), optional: o.optional, bring: o.bring, points: o.points.map((p) => ({ x: p.x, y: p.y, z: p.z, outline: p.outline })) })),
    });
  });
  const items = {};
  for (const b of quests.flatMap((q) => q.objs.map((o) => o.bring)).filter(Boolean)) for (const id of (b.items || []).concat((b.keys || []).flat(), b.gear || [])) items[id] = data.items.items[id] || {};
  for (const id of bring.items.concat(bring.keys, bring.gear).flatMap((b) => b.ids)) items[id] = data.items.items[id] || {};
  const placed = new Set(stops.flatMap((s) => s.objs.map((o) => o.id)));
  const next = stops.find((s) => !s.done);
  return {
    key, name: data.mapName(key), live, from: live ? r.from : null, stops, exit: route.exit, total: route.total, next: next ? next.n : 0,
    quests,
    // what the rows say, for the requirements of the route and those without a place of their own
    objs: Object.fromEntries(tasks.flatMap((t) => t.objectives.filter((o) => placed.has(o.id)).map((o) => [o.id, { text: o.text, task: t.name, bring: o.bring, many: o.anyOf && o.points.length > 1 ? o.points.length : 0 }]))),
    loose: tasks.flatMap((t) => t.objectives.filter((o) => !o.optional && !done.has(o.id) && !o.points.length).map((o) => ({ id: o.id, text: o.text, task: t.name, bring: o.bring }))),
    bring, items, packed: Object.keys(userFile.data.packed || {}), prices: dataMode(currentMode()) !== 'pve',
  };
}

// After a raid the things to place are gone; the keys stay ticked.
function unpackUsed() {
  const all = userFile.data.packed || {};
  for (const k of Object.keys(all)) if (!k.startsWith('k:')) delete all[k];
  userFile.save();
}

// Apply the whole log history again (first start, "rescan", or when the quest data changed).
function rebuildQuestState() {
  tracker.reset();
  tracker.known = data.knownTaskIds('regular');
  tracker.restartable = data.restartableIds();
  tracker.needs = data.prerequisites();
  let mode = 'Regular';
  for (const ev of replayEvents) {
    if (ev.kind === 'mode') mode = ev.mode;
    else if (ev.kind === 'quest') tracker.apply(ev, mode);
  }
  state.mode = mode;
}

// ---- the current raid: character, start time, spawn side, usable exits --------------------------

function raidRules() {
  if (!state.detected) return null;
  const v = data.mapVariant(state.detected.key, dataMode(currentMode()), state.detected.apiMapId);
  if (!v) return null;
  const rules = exitRules.forMap(v.nameId);
  // spawn sides only matter where at least one exit belongs to some of them
  const sided = !!rules && Object.values(rules.exits || {}).some((e) => e.entry && e.entry.length);
  return { rules, sides: sided ? Object.keys(rules.zones) : [], extracts: v.extracts, transits: v.transits || [], nameId: String(v.nameId || '').toLowerCase() };
}

// Spawn places whose side the player (or the exit they left through) settled: { <map>: [{ x, z, zone, t, by }] }
function learnedSpawns(nameId) {
  const all = userFile.data.spawns || (userFile.data.spawns = {});
  return all[nameId] || (all[nameId] = []);
}
function learnSpawn(nameId, spawn, zone, by) {
  if (!spawn) return false;
  const list = learnedSpawns(nameId);
  for (let i = list.length - 1; i >= 0; i--) if (Math.hypot(list[i].x - spawn.x, list[i].z - spawn.z) <= LEARN_M) list.splice(i, 1);
  if (zone) list.push({ x: Math.round(spawn.x), z: Math.round(spawn.z), zone, t: Date.now(), by });
  userFile.save();
  return true;
}

// What the window needs to know to draw only the exits that can be used right now.
function raidInfo(rr = raidRules()) {
  const r = state.raid;
  return {
    key: state.detected ? state.detected.key : null,
    startT: r.startT, endT: r.endT, clockEnd: r.clockEnd || null,
    ...raidExits(rr, r, userFile.data, exitOrder),
  };
}

// ---- the game's own numbers for a raid's exits (EXFIL01, EXFIL02, ...) ---------------------------
// The player says which number the game gives an exit (0 = none).
function setExitNumber(id, n) {
  const rr = raidRules();
  const e = rr && rr.extracts.find((x) => x.id === id && x.faction !== 'scav');
  const info = raidInfo(rr);
  if (!e || info.side !== 'pmc' || info.transit || info.listed) return { ok: false };
  const zone = info.zone || '*';
  const all = userFile.data.exitOrder || (userFile.data.exitOrder = {});
  const map = all[rr.nameId] || (all[rr.nameId] = {});
  // the first change starts from what is shown now, so the other numbers stay
  const table = map[zone] = { ...exitTable(rr, info.zone, userFile.data, exitOrder) };
  const at = (userFile.data.exitOrderAt || {})[rr.nameId];
  if (at) delete at[zone]; // this table was edited by hand
  const key = exitKey(e);
  n = Math.min(20, Math.max(0, Math.round(+n) || 0));
  for (const k of Object.keys(table)) if (table[k] === n || k === key) delete table[k]; // a number belongs to one exit
  if (n) table[key] = n;
  userFile.save();
  send('raid', { raid: raidInfo() });
  return { ok: true };
}

// ---- the game's own exit list, read from a screenshot ------------------------------------------
// The game's "time and exits" key (O twice, unless bound otherwise) shows the raid's exits as
// EXFIL01, EXFIL02, ... for a few seconds. A screenshot the game saves in that moment holds the
// list, and the picture FILE is read with Windows' own text recognition (src/exitpanel.js). The
// screen is never captured and the game is not touched. With "take the screenshots for me" on, the
// minimap asks the game for that one picture itself; otherwise the player presses the screenshot
// key while the list is up.
const panel = { at: 0, until: 0, busy: false, timer: null, info: null };
let exitsTap = new DoubleTap(300, false);
let exitsDown = false;
let exitsOnRelease = false;
const PANEL_WINDOW_MS = 9000;      // a picture this soon after the key may show the list
// After the key the heading slides in first and the rows follow: live pictures 0.7 s after the key
// only ever showed the heading. Pictures are asked for this long after it until the list was read.
const PANEL_SHOTS = [2000, 3500, 5000];

function onExitsKey(down, t) {
  const acted = down !== exitsDown && down !== exitsOnRelease;
  exitsDown = down;
  if (!acted || store.data.exitRead === false || !exitPanel) return;
  if (!exitsTap.press(t) || !inRaid()) return;
  panel.at = t;
  panel.until = 0;
  clearTimeout(panel.timer);
  if (auto.exe && auto.key && store.data.autoShot) {
    panel.until = t + PANEL_SHOTS[PANEL_SHOTS.length - 1];
    panelShot(t, 0);
  }
}
function panelShot(t, i) {
  if (i >= PANEL_SHOTS.length) return;
  const next = () => panelShot(t, i + 1);
  const press = (done) => { if (panel.at === t) pressShot(done); }; // not once it was read or asked for again
  // if the key cannot be pressed right then (a press is under way), once more
  panel.timer = setTimeout(() => press((ok) => {
    if (ok) next(); else panel.timer = setTimeout(() => press(next), 500);
  }), Math.max(0, t + PANEL_SHOTS[i] - Date.now()));
}
function wantsExitRead(t, own) {
  if (!exitPanel || store.data.exitRead === false || panel.busy || !inRaid()) return false;
  if (TEST && !args['test-exit-read']) return false;
  if (panel.at && t - panel.at > -300 && t - panel.at < PANEL_WINDOW_MS) return true; // asked for just before
  const age = t - state.raid.startT;
  if (!state.raid.listRead && age >= 0 && age < OPENING.window) return true; // the game shows it by itself
  // A picture taken by hand may hold the list. Once it is known, only the key tells of a newer one,
  // unless that key is not watched (listening is off, or it needs two keys at once).
  return !own && (!state.exitsKey || !raidInfo().listed);
}
function readExitList(file) {
  const r = state.raid, side = character(r), asked = !!panel.at;
  const mapId = state.detected.apiMapId;
  const more = () => asked && !!panel.at && Date.now() < panel.until; // another picture is still to come
  const say = (state, text) => {
    if (more()) return;
    panel.info = { t: Date.now(), state, text: text || '' };
    if (text && (asked || state === 'read')) send('note', { text, ms: 7000 });
    send('status', { status: statusInfo() });
  };
  panel.busy = true;
  return Promise.resolve().then(() => exitPanel.readPanel(file)).then((res) => {
    panel.busy = false;
    if (state.raid !== r || r.endT || !state.detected || state.detected.apiMapId !== mapId || character(r) !== side) return null;
    if (!res || !res.ok) return say('failed', 'The exit list could not be read from the picture' + (res && res.error ? ' (' + String(res.error).slice(0, 80) + ')' : ''));
    if (!exitPanel.looksLikePanel(res.lines)) return say('none', asked ? 'No exit list in that picture: show the list in the game and take the picture while it is up' : '');
    const rr = raidRules();
    if (!rr) return null;
    const rows = exitPanel.parsePanel(res.lines).rows || [];
    // Let the reader identify a missing character from unambiguous rows. Pre-filtering
    // unknown characters to PMC would rule out a Scav list before matching even started.
    const m = exitPanel.matchPanel(rows, rr.extracts, rr.transits, { faction: side });
    if (!m || !m.sure || !m.exits.length) return say('unsure', 'Could not match the full list. Your exits are unchanged. Check your character and try another screenshot.');
    // The rows can still be coming in. The transits are the last ones, so they tell that the list
    // is complete.
    const complete = m.transitsSure || (asked && !more());
    if (!complete && r.listed && m.exits.length < Object.keys(r.listed).length) return null;
    r.listRead = complete;
    r.listedSide = m.faction;
    r.listed = Object.fromEntries(m.exits.map((x) => [x.id, x.n]));
    r.hidden = r.hidden.filter((id) => !r.listed[id]);
    if (complete) panel.at = 0;
    settleSpawnSide();
    learnExitOrder(rr, m.exits);
    send('raid', { raid: raidInfo() });
    const names = m.exits.map((x) => 'EX' + x.n + ' ' + x.name);
    return say('read', names.join(' · '));
  }).catch((e) => { panel.busy = false; say('failed', ''); });
}
// What the game listed becomes this map's table (for this spawn side), so the next raid there has
// its numbers before the list is read again.
function learnExitOrder(rr, exits) {
  const zone = orderScope(rr, state.raid, exits);
  if (!zone || exits.some((x) => !exitKey(x))) return;
  const table = Object.fromEntries(exits.map((x) => [exitKey(x), x.n]));
  if (Object.keys(table).length !== exits.length) return;
  const all = userFile.data.exitOrder || (userFile.data.exitOrder = {});
  (all[rr.nameId] || (all[rr.nameId] = {}))[zone] = table;
  const at = userFile.data.exitOrderAt || (userFile.data.exitOrderAt = {});
  (at[rr.nameId] || (at[rr.nameId] = {}))[zone] = Date.now();
  userFile.save();
}

// What was settled for the raid that is running, kept so that a restart in the middle of it (an
// update, a crash) does not forget the spawn side, the exits taken off by hand or the backpack.
let raidNowSaved = '';
function raidNowFile() { return path.join(app.getPath('userData'), 'raid-now.json'); }
function saveRaidNow() {
  const r = state.raid;
  if (!r.startT || r.endT) return;
  const snap = JSON.stringify({
    startT: r.startT, sideOverride: r.sideOverride, zone: r.zone, zoneBy: r.zoneBy, spawn: r.spawn, from: r.from, firstPos: r.firstPos,
    hidden: r.hidden, listed: r.listed, listedSide: r.listedSide, pack: state.pack,
  });
  if (snap === raidNowSaved) return;
  raidNowSaved = snap;
  fs.writeFile(raidNowFile(), snap, () => null);
}
function restoreRaidNow(previous) {
  const r = state.raid;
  if (!r.startT || r.endT) return;
  try {
    // A rescan can run before the next periodic save. Prefer this raid's live corrections.
    const s = previous && !previous.endT && previous.startT === r.startT ? previous : JSON.parse(fs.readFileSync(raidNowFile(), 'utf8'));
    if (!s || s.startT !== r.startT) return;
    if (s.sideOverride === 'pmc' || s.sideOverride === 'scav') r.sideOverride = s.sideOverride;
    if (!r.transit) {
      if (s.zone || s.zoneBy) { r.zone = s.zone || null; r.zoneBy = s.zoneBy || null; }
      if (s.spawn && s.spawn.secs <= SPAWN_S) r.spawn = s.spawn;
      if (s.firstPos) noteSpawn(r, s.firstPos);
    }
    if (s.from) { r.from = s.from; r.route = null; }
    if (Array.isArray(s.hidden) && s.hidden.length) r.hidden = s.hidden;
    if (!r.listed && s.listed && typeof s.listed === 'object') {
      r.listed = s.listed;
      r.listedSide = s.listedSide || r.side;
    }
    if (!state.pack && s.pack) state.pack = s.pack;
  } catch (e) { /* nothing kept */ }
}

function recordRaid(extra) {
  const r = state.raid;
  if (TEST || !r.startT) return;
  const rr = raidRules();
  const rec = Object.assign({ t: r.startT, end: r.endT, map: rr ? rr.nameId : null, side: character(r), spawn: r.spawn, zone: r.zone, by: r.zoneBy, hidden: r.hidden.length }, extra || {});
  fs.appendFile(path.join(app.getPath('userData'), 'raids.jsonl'), JSON.stringify(rec) + '\n', () => null);
}

// A correction for missing or incomplete game logs lasts only until the next scene.
function setCharacter(side) {
  const r = state.raid;
  if (!inRaid() || !['auto', 'pmc', 'scav'].includes(side)) return false;
  const before = character(r);
  r.sideOverride = side === 'auto' ? null : side;
  if (character(r) !== before) {
    r.hidden = [];
    r.route = null;
    settleSpawnSide();
  }
  send('raid', { raid: raidInfo() });
  return true;
}

// The player says which side they are on (or that an exit is not theirs).
function setSide(zone, by) {
  const r = state.raid;
  const rr = raidRules();
  r.zone = zone;
  r.zoneBy = by;
  if (rr && by === 'user') learnSpawn(rr.nameId, r.spawn, zone, 'user');
  send('raid', { raid: raidInfo() });
}

// "I do not have this exit": hides it, and when that tells the spawn side, switches to it.
function exitNotMine(id) {
  const r = state.raid;
  if (!inRaid() || character(r) !== 'pmc') return { ok: false };
  const rr = raidRules();
  const e = rr && rr.extracts.find((x) => x.id === id && x.faction !== 'scav');
  if (!e) return { ok: false };
  if (!r.hidden.includes(id)) r.hidden.push(id);
  const sides = rr.rules && !r.transit && !raidInfo(rr).listed ? sidesWithout(rr.rules, e.key) : [];
  if (sides.length === 1 && r.zone !== sides[0]) {
    r.hidden = r.hidden.filter((h) => h !== id); // the side rule hides it from here on
    setSide(sides[0], 'user');
    return { ok: true, zone: sides[0], learned: !!r.spawn };
  }
  send('raid', { raid: raidInfo() });
  return { ok: true, zone: null };
}

// Next choice of spawn side: each side in turn, then "all sides", then back to working it out.
function cycleSide() {
  const r = state.raid;
  const rr = raidRules();
  const names = rr && rr.rules ? rr.sides : [];
  if (!inRaid() || names.length < 2 || character(r) !== 'pmc' || r.transit || raidInfo(rr).listed) return { ok: false };
  const i = names.indexOf(r.zone);
  r.hidden = [];
  if (i >= 0 && i < names.length - 1) setSide(names[i + 1], 'user');
  else if (i === names.length - 1) setSide(null, 'user');
  else if (r.zoneBy === 'user') {
    // back to automatic: forget what was said for this spawn place and work it out again
    learnSpawn(rr.nameId, r.spawn, null, 'user');
    r.zoneBy = null;
    settleSpawnSide();
    send('raid', { raid: raidInfo() });
  } else setSide(names[0], 'user');
  return { ok: true, zone: r.zone, by: r.zoneBy };
}

// The raid is over. If it ended inside an exit, that exit was open to the side the raid started
// on: where the side was not certain, this settles it for the next raid from the same place.
function raidEnded() {
  const r = state.raid;
  const rr = raidRules();
  let left = null;
  const fix = state.lastFix;
  if (rr && character(r) === 'pmc' && fix && r.endT - fix.t >= 0 && r.endT - fix.t <= EXIT_END_S * 1000) {
    const e = rr.extracts.find((x) => x.faction !== 'scav' && insideOutline(x.outline, fix.x, fix.z) &&
      (x.top == null || x.bottom == null || (fix.y >= Math.min(x.top, x.bottom) - 2 && fix.y <= Math.max(x.top, x.bottom) + 2)));
    if (e) {
      left = e.name;
      const names = rr.rules ? rr.sides : [];
      const without = rr.rules ? sidesWithout(rr.rules, e.key) : [];
      const sides = names.filter((n) => !without.includes(n));
      if (names.length > 1 && sides.length === 1 && (!r.zoneBy || r.zoneBy === 'near') && !r.transit) {
        learnSpawn(rr.nameId, r.spawn, sides[0], 'exit');
        r.zone = sides[0]; r.zoneBy = 'exit';
      }
    }
  }
  recordRaid({ left });
}

// The first position of a raid is where the quest route starts. True when it was not known before.
function noteStart(pos) {
  const r = state.raid;
  if (r.from || r.endT) return false;
  let secs;
  if (r.startT) secs = (pos.t - r.startT) / 1000;
  else if (r.sceneT && pos.t >= r.sceneT && pos.t - r.sceneT < 150000) secs = 0; // still in the countdown
  else return false;
  if (secs < -150) return false;
  r.from = { x: Math.round(pos.x * 10) / 10, z: Math.round(pos.z * 10) / 10, secs: Math.max(0, Math.round(secs)) };
  return true;
}

// The first position, the character and the start time may arrive in any order.
function settleSpawnSide(pos) {
  const r = state.raid;
  if (pos && !noteSpawn(r, pos)) return false;
  if (!r.firstPos && !r.spawn) return false;
  const rr = raidRules();
  return rr && settleSpawn(r, rr, (userFile.data.spawns || {})[rr.nameId]);
}

function rebuildRaidState() {
  raidProfiles.clear();
  let raid = freshRaid(0);
  let sens = null;
  for (const ev of replayEvents) {
    if (ev.kind === 'sens') sens = ev.value;
    else if (ev.kind === 'scene') raid = freshRaid(ev.t);
    else if (['selected', 'location', 'character', 'transit'].includes(ev.kind)) noteCharacter(raid, ev, raidProfiles);
    else if (ev.kind === 'start') raid.startT = ev.t;
    else if (ev.kind === 'end') { if (raid.startT && !raid.endT && ev.t >= raid.startT) raid.endT = ev.t; }
    else if (ev.kind === 'pos' && raid.startT) noteSpawn(raid, ev);
    else if (ev.kind === 'clock') { if (!raid.endT && ev.endT > 0) raid.clockEnd = ev.endT; }
  }
  state.raid = raid;
  setGameSensitivity(sens);
}

// Turning speed scales with the game's sensitivity setting, so a measured value follows it.
function setGameSensitivity(sens) {
  if (!(sens > 0)) return;
  state.sens = sens;
  const f = store.data.facing || (store.data.facing = { k: null, sens: null });
  if (facing && f.k && f.sens && f.sens !== sens) facing.rescale(sens / f.sens);
  else if (f.k && !f.sens) { f.sens = sens; store.save(); }
}

function liveWalls(pos, photo = false) {
  return geometry.walls(state.detected, pos, collisionMaps, store.data.liveMove && store.data.liveGeometry, photo);
}

// Query on a fresh fix or a settings change only. Movement ticks never need
// to send geometry, and the renderer can reuse one path as the map rotates.
function showLocalWalls() {
  geometry.sync(motion?.walls, motion?.run.assist);
  wallLayer.update(store.data.show.walls && geometry.state === 'active' ? motion?.walls.layer : null);
}

function reloadGeometry() {
  if (motion?.walls.guide) {
    motion.walls = [];
    motion.run.assist = undefined;
    pushPosition();
  }
  geometry.configure(store.data.geometryDir);
  send('status', { status: statusInfo() });
}

function resetTracking() {
  geometry.reset();
  facing?.reset();
  motion?.reset();
  track.reset();
  progress.reset();
  state.lastFix = state.player = null;
  state.trail = [];
}

// How an estimate compared with the truth when the next fix came in. Kept as a record of how good
// the estimates are (accuracy.jsonl next to the settings), and shown in Settings.
function recordCheck(source, moved, turn) {
  const rec = { t: Date.now(), source };
  const r1 = (v) => Math.round(v * 10) / 10;
  if (moved && moved.err != null && moved.moved >= 5) Object.assign(rec, { moved: r1(moved.moved), off: r1(moved.err), margin: r1(moved.r), secs: Math.round(moved.secs) });
  if (source === 'own screenshot' && auto.info.lag != null) rec.lag = auto.info.lag; // press to file, milliseconds
  if (turn && (Math.abs(turn.turned) >= 10 || Math.abs(turn.off) > BIG)) Object.assign(rec, { turned: Math.round(turn.turned), facingOff: r1(turn.off) });
  if (rec.off == null && rec.facingOff == null) return;
  // A big correction is written down with when and why, as far as it can be told.
  if (turn && turn.why) rec.why = turn.why;
  if (rec.off != null && rec.off > Math.max(rec.margin, 5)) {
    rec.whyPos = (turn && Math.abs(turn.off) > BIG) || Math.abs(moved.bend) > BIG ? 'direction'
      : moved.went < 0.7 * moved.said ? 'slower' : moved.went > 1.3 * moved.said ? 'faster' : 'unknown';
  }
  if (rec.why || rec.whyPos) {
    state.big = { t: rec.t, facingOff: rec.why ? rec.facingOff : null, why: rec.why || null, off: rec.whyPos ? rec.off : null, margin: rec.margin, whyPos: rec.whyPos || null, secs: rec.secs };
    for (const w of [rec.why && 'facing:' + rec.why, rec.whyPos && 'position:' + rec.whyPos]) if (w) state.whys[w] = (state.whys[w] || 0) + 1;
  }
  state.checks++;
  if (rec.off != null) state.lastCheck = rec;
  fs.appendFile(path.join(app.getPath('userData'), 'accuracy.jsonl'), JSON.stringify(rec) + '\n', () => null);
  send('status', { status: statusInfo() });
}

// The game wrote the character's position to its own log (it does that now and then, when the
// server corrects its movement). A true position, without a heading and a moment or two old.
function gamePosition(ev) {
  const r = state.raid;
  if (!state.detected || !r.startT || r.endT || ev.t < r.startT) return;
  const began = noteStart(ev);
  if (settleSpawnSide(ev) || began) send('raid', { raid: raidInfo() });
  if (state.player && state.player.t >= ev.t) return; // a newer screenshot is already on the map
  const moving = motion && store.data.liveMove;
  let check = null;
  if (moving) {
    motion.sync(ev.state, ev.limit, ev.t);
    check = motion.fix(ev.x, ev.z, ev.t, true, false, () => liveWalls(ev));
    if (!check && Date.now() - ev.t > 5000) return; // too old to say where the character is now
  } else if (Date.now() - ev.t > 5000) return;
  truePosition(ev.x, ev.y, ev.z, ev.t);
  state.player = { x: ev.x, y: ev.y, z: ev.z, q: state.player ? state.player.q : null, t: ev.t, file: null };
  const est = check ? motion.estimate() : null;
  if (est) { state.player.x = est.x; state.player.z = est.z; state.player.r = est.r; } // moved on since the line was written
  send('player', { player: state.player, trail: state.trail });
  if (check) showLocalWalls();
  recordCheck('game log', check, null);
}

function handleLogEvent(ev, live) {
  if (ev.kind === 'mode') {
    if (state.mode !== ev.mode) {
      state.mode = ev.mode;
      if (live) { send('status', { status: statusInfo() }); send('map', { map: mapInfo() }); send('raid', { raid: raidInfo() }); send('quests'); }
    }
  } else if (ev.kind === 'sens') {
    setGameSensitivity(ev.value);
  } else if (ev.kind === 'start') {
    state.raid.startT = ev.t;
    settleSpawnSide();
    if (live) {
      auto.lastAt = 0;
      auto.unsureAt = 0;
      auto.press = null;
      if (auto.info.state === 'unconfirmed') auto.info.state = 'waiting';
      send('raid', { raid: raidInfo() }); raidWindow(true);
    }
  } else if (ev.kind === 'end') {
    // the raid is over: what the mouse and the keys do from here on is the menu or the hideout
    if (state.raid.startT && !state.raid.endT && ev.t >= state.raid.startT) {
      state.raid.endT = ev.t;
      geometry.reset();
      if (facing) facing.reset();
      if (motion) motion.reset();
      track.reset();
      progress.reset();
      if (live) { raidEnded(); clearPack(); unpackUsed(); send('raid', { raid: raidInfo() }); send('status', { status: statusInfo() }); raidWindow(false); }
    }
  } else if (ev.kind === 'pos') {
    if (live) gamePosition(ev);
  } else if (ev.kind === 'clock') {
    // the game's own raid clock (output log): when this raid closes
    if (!state.raid.endT && ev.endT > 0 && state.raid.clockEnd !== ev.endT) { state.raid.clockEnd = ev.endT; if (live) send('raid', { raid: raidInfo() }); }
  } else if (ev.kind === 'selected' || ev.kind === 'character' || ev.kind === 'transit') {
    const r = state.raid, before = r.side, transit = r.transit;
    noteCharacter(r, ev, raidProfiles);
    if (r.side !== before || r.transit !== transit) {
      settleSpawnSide();
      if (live) send('raid', { raid: raidInfo() });
    }
  } else if (ev.kind === 'scene' || ev.kind === 'location') {
    if (ev.kind === 'location' && ev.t < state.raid.sceneT) return;
    const previous = state.detected;
    if (ev.kind === 'scene') {
      state.raid = freshRaid(ev.t);          // a new raid: side and exits are not known yet
      resetTracking();
      clearTimeout(panel.timer);
      panel.at = 0;
      panel.info = null;
      if (live) clearPack(); else state.pack = null;
    } else noteCharacter(state.raid, ev, raidProfiles);
    const found = detectMap(data, ev, previous, !!state.raid.sceneT);
    if (!found) {
      if (ev.kind === 'scene') {
        state.detected = null;
        if (live) { send('map', { map: mapInfo() }); send('player', { player: null, trail: [] }); }
      }
      if (live) send('raid', { raid: raidInfo() });
      return;
    }
    const newRaid = ev.kind === 'scene';
    const before = currentMapKey();
    const changed = previous?.key !== found.key || previous?.preset !== found.preset;
    if (!newRaid && changed) resetTracking();
    state.detected = { ...found, t: newRaid || !previous ? ev.t : previous.t };
    settleSpawnSide();
    if (live) {
      if (newRaid && !store.data.autoMap) { store.data.autoMap = true; store.save(); send('settings', { settings: store.data }); }
      if (newRaid && store.data.raidShow !== false && win && !win.isDestroyed() && !win.isVisible()) { raidAuto.shown = true; showWindow(false); } // the map is loading: here is the minimap
      if (newRaid || changed || currentMapKey() !== before || previous?.apiMapId !== found.apiMapId) {
        send('map', { map: mapInfo() });
        send('player', { player: state.player, trail: state.trail });
      }
      send('raid', { raid: raidInfo() });
    }
  } else if (ev.kind === 'quest') {
    if (tracker.apply(ev, state.mode) && live) send('quests');
  }
}

// ---- watchers ---------------------------------------------------------------------------------

// own: a picture the minimap asked the game for itself (automatic screenshots)
function trashLater(file, tries, own) {
  setTimeout(() => {
    if (!(store.data.trashScreenshots || (own && store.data.autoShotTrash !== false))) return;
    shell.trashItem(file).catch(() => { if (tries > 0) trashLater(file, tries - 1, own); });
  }, 6000);
}

function startScreens() {
  if (shots) shots.stop();
  const dir = store.data.screenshotsDir || detectScreensDir();
  state.paths.screens = dir;
  state.paths.screensOk = dirOk(dir);
  shots = new ScreenshotWatcher(dir);
  shots.on('first', (pos) => {
    if (pos.t > state.raid.startT + SPAWN_S * 1000) return;
    const began = noteStart(pos);
    if (settleSpawnSide(pos) || began) send('raid', { raid: raidInfo() });
  });
  shots.on('position', (pos, info) => {
    // a screenshot from before the current raid loaded says nothing about where we are now
    if (state.detected && pos.t < state.detected.t) return;
    if (state.player && pos.t < state.player.t) {
      // A newer position from the log can arrive before the first screenshot is written.
      if (settleSpawnSide(pos)) send('raid', { raid: raidInfo() });
      return;
    }
    const pending = auto.press && !auto.press.used && pos.t >= auto.press.t;
    state.player = { x: pos.x, y: pos.y, z: pos.z, q: pos.q, t: pos.t, file: pos.file };
    const fresh = (!info.initial || pending) && !state.raid.endT;
    let lag = null, moved = null;
    if (fresh) {
      // a fresh screenshot: the true heading and position, from a moment before the file appeared
      lag = shotLag(pos.t);
      const before = facing ? facing.base : null;
      const { turn, moved: check } = correctPose(facing, motion, pos, lag.ms, () => liveWalls(pos, true));
      moved = check;
      const liveYaw = facing?.yaw();
      if (liveYaw != null) state.player.q = quatOfYaw(liveYaw);
      recordCheck(lag.own ? 'own screenshot' : 'screenshot', moved, turn);
      truePosition(pos.x, pos.y, pos.z, pos.t - lag.ms, turn && before ? { off: turn.off, a0: before.A, a1: facing.base.A } : null);
    } else extendTrail([pos]);
    if (moved && keysWatched()) {
      const est = motion.estimate();
      Object.assign(state.player, { x: est.x, z: est.z, r: est.r });
      track.add(est.x, est.z, Date.now(), facing?.A);
    }
    send('player', { player: state.player, trail: state.trail });
    if (moved) showLocalWalls();
    const began = noteStart(pos);
    if (settleSpawnSide(pos) || began) send('raid', { raid: raidInfo() });
    if (fresh) {
      const file = path.join(dir, pos.file);
      const reading = wantsExitRead(pos.t, lag.own) ? readExitList(file) : null; // the game's exit list may be in this picture
      const bin = () => { if (!TEST && (store.data.trashScreenshots || (lag.own && store.data.autoShotTrash !== false))) trashLater(file, 4, true); };
      if (reading) reading.then(bin, bin); else bin(); // not into the Recycle Bin before it is read
    }
  });
  if (state.paths.screensOk) shots.start(inRaid() ? state.raid.startT : null);
}

async function startLogs(forceRescan) {
  if (logs) logs.stop();
  const dir = store.data.logsDir || (await detectLogsDir());
  state.paths.logs = dir;
  state.paths.logsOk = dirOk(dir);
  replayEvents = [];
  if (!state.paths.logsOk) {
    state.detected = null;
    state.raid = freshRaid(0);
    resetTracking();
    send('player', { player: null, trail: [] });
    rebuildQuestState();
    return;
  }

  const cacheFile = path.join(app.getPath('userData'), 'mapdata', 'log-events.json');
  let cache = {};
  if (!forceRescan) {
    try {
      const j = JSON.parse(fs.readFileSync(cacheFile, 'utf8'));
      if (j && j.version === LOG_CACHE_VERSION && j.dir === dir) cache = j.folders || {};
    } catch (e) { /* no cache yet */ }
  }
  logs = new LogWatcher(dir);
  const res = await logs.replay(cache);
  replayEvents = res.events;
  state.logFolders = res.folders;
  if (res.read > 2 || forceRescan) {
    try {
      fs.mkdirSync(path.dirname(cacheFile), { recursive: true });
      fs.writeFileSync(cacheFile, JSON.stringify({ version: LOG_CACHE_VERSION, dir, folders: cache }));
    } catch (e) { /* cache is optional */ }
  }
  const previous = state.raid;
  rebuildQuestState();
  rebuildRaidState();

  // Only this scene's location can supply the map variant (day / night, level range).
  // Never apply the previous map's rules to a scene we could not recognise.
  const found = lastMap(data, replayEvents);
  if (previous.sceneT !== state.raid.sceneT || previous.startT !== state.raid.startT ||
      previous.endT !== state.raid.endT || state.detected?.key !== found?.key || state.detected?.preset !== found?.preset) {
    resetTracking();
    if (state.ready) { clearPack(); send('player', { player: null, trail: [] }); }
  }
  state.detected = found;
  restoreRaidNow(previous);
  if (state.raid.firstPos) noteStart(state.raid.firstPos);
  settleSpawnSide();

  logs.on('event', (ev) => {
    replayEvents.push(ev);
    handleLogEvent(ev, true);
  });
  logs.start(1000);
}

// ---- window -----------------------------------------------------------------------------------

function iconImage() {
  const img = nativeImage.createFromPath(path.join(__dirname, 'assets', 'icon.png'));
  return img.isEmpty() ? undefined : img;
}

function defaultBounds() {
  const wa = screen.getPrimaryDisplay().workArea;
  const w = 340, h = 372;
  return { x: wa.x + wa.width - w - 24, y: wa.y + 24, width: w, height: h };
}

function validBounds(b) {
  if (!b || !(b.width >= 200) || !(b.height >= 200)) return null;
  const onScreen = screen.getAllDisplays().some((d) => {
    const a = d.workArea;
    return b.x + b.width > a.x + 40 && b.x < a.x + a.width - 40 && b.y + 20 > a.y && b.y < a.y + a.height - 40;
  });
  return onScreen ? { x: Math.round(b.x), y: Math.round(b.y), width: Math.round(b.width), height: Math.round(b.height) } : null;
}

function assertOnTop() {
  if (!win || win.isDestroyed()) return;
  if (store.data.alwaysOnTop) win.setAlwaysOnTop(true, 'screen-saver');
  else win.setAlwaysOnTop(false);
}

function applyLock() {
  if (!win || win.isDestroyed()) return;
  const locked = !!store.data.locked;
  win.setIgnoreMouseEvents(locked);
  win.setFocusable(!locked);
  assertOnTop();
  buildTrayMenu();
}

function showWindow(focus) {
  if (!win || win.isDestroyed()) return;
  if (focus && !store.data.locked) win.show(); else win.showInactive();
  assertOnTop();
  buildTrayMenu();
}

function toggleWindow() {
  if (!win || win.isDestroyed()) return;
  if (win.isVisible()) { win.hide(); buildTrayMenu(); } else showWindow(false);
}

// A raid starts: the minimap comes up (without taking the keyboard from the game) and locks, so
// that it is map only and clicks go through to the game. Afterwards it goes back to how it was.
const raidAuto = { shown: false, locked: false };
function raidWindow(starting) {
  if (TEST || store.data.raidShow === false || !win || win.isDestroyed()) return;
  if (starting) {
    if (!win.isVisible()) { raidAuto.shown = true; showWindow(false); }
    if (!store.data.locked) { raidAuto.locked = true; setLocked(true); }
  } else {
    if (raidAuto.locked && store.data.locked) setLocked(false);
    if (raidAuto.shown && win.isVisible()) { win.hide(); buildTrayMenu(); }
    raidAuto.shown = raidAuto.locked = false;
  }
}

// Start with Windows (hidden, in the tray), so the minimap is there when a raid starts.
function applyLoginItem() {
  if (TEST) return;
  try {
    const on = !!store.data.startWithWindows;
    // run from source: Windows has to be told to start Electron with this folder
    const opts = app.isPackaged ? { openAtLogin: on, args: ['--hidden'] } : { openAtLogin: on, path: process.execPath, args: [app.getAppPath(), '--hidden'] };
    if (on || app.getLoginItemSettings(opts).openAtLogin) app.setLoginItemSettings(opts);
  } catch (e) { /* not available: the shortcut still works */ }
}

function setLocked(v) {
  store.data.locked = !!v;
  store.save();
  applyLock();
  send('settings', { settings: store.data });
}

function createWindow() {
  let b = validBounds(store.data.window) || defaultBounds();
  if (args['test-size']) {
    const m = /^(\d+)x(\d+)$/.exec(String(args['test-size']));
    if (m) b = Object.assign(defaultBounds(), { width: +m[1], height: +m[2] });
  }
  win = new BrowserWindow({
    x: b.x, y: b.y, width: b.width, height: b.height,
    minWidth: 240, minHeight: 240,
    frame: false, resizable: true, maximizable: false, fullscreenable: false,
    show: false, backgroundColor: '#0c1416', title: 'Tarkov Minimap', icon: iconImage(),
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true, nodeIntegration: false, sandbox: true,
      backgroundThrottling: false, // keep drawing while the game has focus
    },
  });
  win.setMenu(null);
  win.setOpacity(Math.min(1, Math.max(0.25, +store.data.opacity || 1)));
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  if (TEST) win.webContents.on('console-message', (e) => console.log('[renderer]', e.message || ''));
  win.loadFile(path.join(__dirname, 'renderer', 'index.html'));

  win.once('ready-to-show', () => {
    if (TEST || args.hidden) return;
    if (args['no-focus']) win.showInactive(); else win.show();
    applyLock();
  });

  let saveTimer = null;
  const saveBounds = () => {
    if (TEST) return;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      if (!win || win.isDestroyed() || win.isMinimized()) return;
      store.data.window = win.getBounds();
      store.save();
    }, 400);
  };
  win.on('moved', saveBounds);
  win.on('resized', saveBounds);
  win.on('closed', () => { win = null; if (!quitting) app.quit(); });
}

function buildTrayMenu() {
  if (!tray) return;
  const visible = !!win && !win.isDestroyed() && win.isVisible();
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: visible ? 'Hide minimap' : 'Show minimap', click: () => toggleWindow() },
    { label: 'Lock (click-through)', type: 'checkbox', checked: !!store.data.locked, click: (i) => setLocked(i.checked) },
    { label: 'Always on top', type: 'checkbox', checked: !!store.data.alwaysOnTop, click: (i) => applySetting('alwaysOnTop', i.checked) },
    { type: 'separator' },
    { label: 'Reset window position', click: () => { if (win) { win.setBounds(defaultBounds()); showWindow(true); } } },
    { type: 'separator' },
    { label: 'Quit', click: () => { quitting = true; app.quit(); } },
  ]));
}

function createTray() {
  const img = iconImage();
  if (!img) return;
  tray = new Tray(img.resize({ width: 16, height: 16 }));
  tray.setToolTip('Tarkov Minimap');
  tray.on('click', () => toggleWindow());
  buildTrayMenu();
}

// Windows gives a key combination to the first program that asks for it. When one of the built-in
// defaults is already taken on this PC, the next free alternative is used (and saved) instead.
const HOTKEY_ALTERNATIVES = {
  toggle: ['Ctrl+Alt+H', 'Ctrl+Shift+M', 'Alt+Shift+M'],
  lock: ['Ctrl+Alt+K', 'Ctrl+Shift+L', 'Alt+Shift+L'],
  zoomIn: ['Ctrl+Alt+PageUp', 'Ctrl+Alt+Right'],
  zoomOut: ['Ctrl+Alt+PageDown', 'Ctrl+Alt+Left'],
  nextTarget: ['Ctrl+Alt+B', 'Ctrl+Shift+N'],
  side: ['Ctrl+Alt+X', 'Ctrl+Shift+E'],
};

function registerHotkeys() {
  globalShortcut.unregisterAll();
  const status = {};
  const used = new Set();
  const tryKey = (name, accel) => {
    if (used.has(accel.toLowerCase())) return false;
    let ok = false;
    try { ok = globalShortcut.register(accel, () => onHotkey(name)); } catch (e) { ok = false; }
    if (ok) used.add(accel.toLowerCase());
    return ok;
  };
  let replaced = false;
  for (const name of Object.keys(DEFAULTS.hotkeys)) {
    const accel = String(store.data.hotkeys[name] || '').trim();
    if (!accel) { status[name] = 'off'; continue; }
    let ok = tryKey(name, accel);
    if (!ok && accel === DEFAULTS.hotkeys[name] && !TEST) {
      const taken = Object.values(store.data.hotkeys).map((v) => String(v || '').toLowerCase());
      for (const alt of HOTKEY_ALTERNATIVES[name] || []) {
        if (taken.includes(alt.toLowerCase()) || !tryKey(name, alt)) continue;
        store.data.hotkeys[name] = alt;
        ok = replaced = true;
        break;
      }
    }
    status[name] = ok ? 'ok' : 'failed';
  }
  if (replaced) store.save();
  state.hotkeys = status;
}

function onHotkey(name) {
  if (name === 'toggle') toggleWindow();
  else if (name === 'lock') setLocked(!store.data.locked);
  else if (name === 'side') {
    const res = cycleSide();
    if (res.ok) send('note', { text: res.zone ? 'Exits: ' + res.zone + ' spawn side' : 'Exits: all sides', ms: 2500 });
  } else send('cmd', { name });
}

// ---- settings ---------------------------------------------------------------------------------

const ZOOM_SWITCHES = new Set(['autoZoom', 'zoomOnStart', 'indoorZoom', 'outdoorZoom', 'zoomOnEnd']);
const SETTABLE = new Set([
  'opacity', 'alwaysOnTop', 'locked', 'autoMap', 'modeOverride', 'follow', 'rotate', 'style', 'language', 'trashScreenshots',
  'myExits', 'liveFacing', 'liveMove', 'liveGeometry', 'autoShot', 'autoShotKey', 'autoShotSeconds', 'autoShotTrash', 'autoShotSmart', 'marker', 'packMark', 'exitRead', 'autoQuests',
  'placeZoom', 'spawnSeconds', 'raidShow', 'startWithWindows', 'compact', 'raidView', ...ZOOM_SWITCHES, 'exitList', 'questFilter.trader', 'questFilter.loyalty',
  'show.pmc', 'show.scav', 'show.shared', 'show.exitsExtra', 'show.exitsUnlisted', 'show.clock', 'show.transits', 'show.spawns', 'show.bosses', 'show.labels', 'show.questLabels', 'show.extractLabels', 'show.trail', 'show.edges', 'show.route', 'nearAlert', 'nearMeters',
  'show.walls', 'hotkeys.toggle', 'hotkeys.lock', 'hotkeys.zoomIn', 'hotkeys.zoomOut', 'hotkeys.nextTarget', 'hotkeys.side',
]);

function applySetting(key, value) {
  if (!SETTABLE.has(key)) return false;
  if ((ZOOM_SWITCHES.has(key) || key === 'liveGeometry' || key === 'show.walls') && typeof value !== 'boolean') return false;
  if (key === 'opacity') value = Math.min(1, Math.max(0.25, +value || 1));
  if (key === 'autoShotSeconds') value = Math.min(120, Math.max(5, Math.round(+value) || 10));
  if (key === 'autoShotKey' && !auto.info.keys?.includes(value)) return false;
  if (key === 'style') value = value === 'tile' ? 'tile' : 'svg';
  if (key === 'marker') value = value === 'arrow' ? 'arrow' : 'dot';
  if (key === 'nearMeters') value = Math.min(150, Math.max(10, Math.round(+value) || 40));
  if (key === 'spawnSeconds') value = Math.min(3600, Math.max(0, Math.round(+value) || 0));
  if (key === 'raidView') value = value === 'auto' ? 'auto' : Math.min(2000, Math.max(0, Math.round(+value) || 0));
  if (key === 'questFilter.trader') value = String(value || '').slice(0, 60);
  if (key === 'modeOverride' && !['auto', 'Regular', 'Pve', 'PvpSeason'].includes(value)) value = 'auto';
  if (key.startsWith('hotkeys.')) value = String(value || '').trim().slice(0, 40);
  setPath(store.data, key, value);
  store.save();

  if (key === 'liveGeometry' || key === 'liveMove') reloadGeometry();
  if (key === 'show.walls') showLocalWalls();
  if (key === 'opacity' && win) win.setOpacity(value);
  else if (key === 'alwaysOnTop') { assertOnTop(); buildTrayMenu(); }
  else if (key === 'locked') applyLock();
  else if (key.startsWith('hotkeys.')) { registerHotkeys(); send('status', { status: statusInfo() }); }
  else if (key === 'language') { data.lang = resolveLang(); refreshData(); }
  else if (key === 'modeOverride') { send('status', { status: statusInfo() }); send('map', { map: mapInfo() }); send('raid', { raid: raidInfo() }); send('quests'); }
  else if (['show.pmc', 'show.shared', 'show.exitsExtra'].includes(key)) send('raid', { raid: raidInfo() });
  else if (key === 'autoMap') send('map', { map: mapInfo() });
  else if (key === 'liveFacing' || key === 'liveMove' || key === 'packMark' || key === 'exitRead') { if (key === 'packMark' && !value) clearPack(); startFacing(); }
  else if (key === 'autoShot') startAutoShot();
  else if (key === 'autoShotKey') refreshBinding();
  else if (key === 'startWithWindows') applyLoginItem();

  send('settings', { settings: store.data });
  return true;
}

async function refreshData() {
  const ok = await data.refresh();
  if (ok) data.prefetchSvgs().catch(() => null);
  return ok;
}

// ---- live facing ---------------------------------------------------------------------------------

let offlineJob = null;
let yawTimer = null;
function pushYaw(deg, fromShot) {
  if (!state.player || fromShot) return;
  state.player.q = quatOfYaw(deg);
  if (yawTimer) return;
  // The helper already batches input. Coalesce queued messages without adding
  // a fixed 33 ms to every turn. A new player event carries its own heading.
  const player = state.player;
  yawTimer = setImmediate(() => {
    yawTimer = null;
    if (player === state.player) send('yaw', { q: player.q });
  });
}

// ---- position between screenshots ---------------------------------------------------------------

let moveTimer = null, posSentAt = 0;
function pushPosition() {
  const est = motion.estimate();
  if (!est || !state.player) return;
  if (geometry.sync(motion.walls, motion.run.assist)) showLocalWalls();
  state.player.x = est.x; state.player.z = est.z; state.player.r = est.r;
  const now = Date.now();
  track.add(est.x, est.z, now, facing ? facing.A : null);
  if (now - posSentAt < 40) return;
  posSentAt = now;
  send('pos', { x: est.x, z: est.z, r: est.r });
}
function onMoveKeys(mask, t, quiet) {
  motion.setKeys(mask, t, quiet);
  if (motion.moving() && !moveTimer) {
    moveTimer = setInterval(() => {
      motion.advance(Date.now());
      if (!motion.moving()) { clearInterval(moveTimer); moveTimer = null; posSentAt = 0; }
      pushPosition();
    }, 50);
  }
}

// The game's own control settings: which keys move the character and whether sprint is tap or hold.
const { readControls, syncBinding } = require('./src/controls.js');
function controlFile() {
  return path.join(store.data.controlsDir || path.join(app.getPath('appData'), 'Battlestate Games', 'Escape from Tarkov', 'Settings'), 'Control.ini');
}
function gameControls() {
  if (TEST) return { MouseSensitivity: 0.7, MouseAimingSensitivity: 0.5, keyBindings: [{ keyName: 'Sprint', pressType: args['test-sprint-toggle'] ? 'Press' : 'Continuous' }, { keyName: 'Duck', pressType: 'Release' }, { keyName: 'Prone', pressType: 'Release' }, { keyName: 'Walk', pressType: 'Press' }, { keyName: 'Aim', pressType: 'Press', variants: [{ keyCode: ['Mouse1'] }] }] };
  return readControls(controlFile()).control || {};
}
// in the helper's --keys form
// The keys the helper is asked to watch: the nine movement keys (only with position estimation
// on), tenth the key that drops the backpack (only with the backpack mark on), then the key for the
// exit list and, twelfth, the aim button (with position estimation on).
function keyArg() {
  const control = gameControls();
  let groups = [[], [], [], [], [], [], [], [], []];
  if (store.data.liveMove) {
    if (motion) motion.setControls(controlsOf(control));
    groups = moveKeys(control);
  }
  const pack = store.data.packMark !== false ? packKeyOf(control) : null;
  packTap = new DoubleTap(pack ? pack.timeout * 1000 + 60 : 300, pack ? !pack.double : false);
  packDown = false;
  state.packKey = pack ? pack.name : null;
  groups.push(pack ? pack.vks : []);
  const exitsKey = store.data.exitRead !== false && exitPanel ? exitsKeyOf(control) : null;
  exitsTap = new DoubleTap(exitsKey ? exitsKey.timeout * 1000 + 60 : 300, exitsKey ? !exitsKey.double : false);
  exitsDown = false;
  exitsOnRelease = !!exitsKey?.release;
  state.exitsKey = exitsKey ? exitsKey.name : null;
  groups.push(exitsKey ? exitsKey.vks : []);
  groups.push(store.data.liveMove ? aimKeysOf(control) : []);
  return groups.some((g) => g.length) ? '--keys=' + groups.map((g) => g.join(',')).join(';') : null;
}

// ---- automatic screenshots ------------------------------------------------------------------------
// Off unless switched on. Only bin\shotkey.exe sends input. It presses the
// game's screenshot key once (only with the game in front, its pointer hidden and the fire button
// up); here it is decided when: every so many seconds, while the game's log says a raid is running.

const auto = { timer: null, exe: null, key: null, busy: false, lastAt: 0, unsureAt: 0, press: null, lags: [], info: { state: 'off', taken: 0 } };

// How long before the file appeared (t) the picture was taken. For a picture the minimap asked for
// that is known from the moment of the key press; the usual value is learned from those.
function shotLag(t) {
  const p = auto.press;
  if (p && !p.used && t - p.t > -100 && t - p.t < 5000) {
    p.used = true;
    const ms = Math.max(0, t - p.t - 10); // the game acts on the key within a frame
    auto.lags.push(ms);
    if (auto.lags.length > 15) auto.lags.shift();
    auto.info.taken++;
    auto.info.lag = Math.round(ms);
    auto.info.state = 'confirmed';
    send('status', { status: statusInfo() });
    return { ms, own: true };
  }
  if (auto.info.state === 'unconfirmed') {
    auto.info.state = 'confirmed';
    send('status', { status: statusInfo() });
  }
  auto.lastAt = Math.max(auto.lastAt, t); // one taken by hand counts too: no need for another right away
  if (auto.lags.length >= 3) return { ms: auto.lags.slice().sort((a, b) => a - b)[auto.lags.length >> 1], own: false };
  return { ms: SHOT_LAG_MS, own: false };
}

// Is a picture due? Never more often than the chosen interval. With "only when needed" on, one is
// taken only once the estimate has drifted: the ring around the position or the doubt about the
// facing has grown past a threshold, or a minute has passed with any movement at all. Standing
// still without looking around costs no pictures.
// Thresholds from replaying the two recorded raids (26 Dec): the same accuracy as a picture every
// 10 s with 11 % (Ground Zero) to 39 % (Woods) fewer pictures. Looser ones cost accuracy.
const SMART = { ring: 8, doubt: 12, max: 60, idle: 0.5, idleDoubt: 4.2 }; // metres, degrees, seconds; moved / turned less than this: idle
// After a jump or climb, or a second tap of sprint, the estimate may be wrong without knowing it:
// over the two recorded raids of 26 Dec the facing was more than 25 degrees off after 5 of 14
// stretches with a jump and after 21 of 90 without. A picture follows this long after it, so that
// the climb is over, and never sooner than the chosen interval allows.
const UNSURE_MS = 1500;
function unsure(t) { if (!(auto.unsureAt > auto.lastAt)) auto.unsureAt = t + UNSURE_MS; }
// The game shows the list by itself for a few seconds at the start of a raid. In recorded raids it
// was up from 2 to 7 seconds after the start, once not yet at 1.9 and never at 14. With automatic
// screenshots on, one is asked for after each of these times until the complete list was read.
const OPENING = { at: [3000, 5500], last: 9000, window: 15000 };
function openingShot(now) {
  const age = now - state.raid.startT;
  return !!exitPanel && store.data.exitRead !== false && !state.raid.listRead && age < OPENING.last &&
    OPENING.at.some((at) => age >= at && now - auto.lastAt > age - at);
}

function shotDue(now) {
  if (openingShot(now)) return true;
  const since = now - auto.lastAt;
  if (since < (store.data.autoShotSeconds || 10) * 1000) return false;
  if (store.data.autoShotSmart === false) return true;
  if (auto.unsureAt > auto.lastAt && now >= auto.unsureAt) return true; // see UNSURE_MS
  const est = state.player && motion && store.data.liveMove && keysWatched() ? motion.estimate() : null;
  if (!est) return true; // no position yet, or nothing to judge the drift by: keep the rhythm
  const doubt = facing && store.data.liveFacing ? facing.doubt() : 0;
  auto.info.ring = Math.round(est.r * 10) / 10;
  auto.info.doubt = Math.round(doubt);
  if (est.r >= SMART.ring || doubt >= SMART.doubt) return true;
  // With a friend on this map, correct smaller errors at the chosen interval.
  if (party && party.peers().some(f => f.inRaid && f.map === state.detected?.key && f.age < 12000)
      && (est.r >= 4 || est.moved >= 5 || doubt >= 8)) return true;
  // while the estimate still looks good, wait up to twice the chosen interval (never less than a minute)
  const max = Math.max(SMART.max, 2 * (store.data.autoShotSeconds || 10));
  return since >= max * 1000 && (est.moved > SMART.idle || doubt > SMART.idleDoubt);
}

function refreshBinding() {
  auto.checked = Date.now();
  const controls = readControls(controlFile(), store.data.autoShotKey);
  if (syncBinding(auto, controls, store.data.autoShot)) send('status', { status: statusInfo() });
  return auto.key;
}
// One press of the game's screenshot key (the helper itself refuses unless the game is in front,
// its pointer hidden and the fire button up). done(true) when the key was pressed.
function pressShot(done) {
  const generation = auto.generation;
  if (!store.data.autoShot || TEST || auto.busy || !auto.exe || !inRaid() ||
      Date.now() - state.raid.startT > 75 * 60000 || !refreshBinding() ||
      auto.info.state === 'unconfirmed' || (auto.press && !auto.press.used)) { if (done) done(false); return; }
  auto.busy = true;
  const vk = auto.key.vk, previous = auto.lastAt;
  execFile(auto.exe, ['--vk=' + vk], { windowsHide: true, timeout: 4000 }, (err, out) => {
    auto.busy = false;
    if (generation !== auto.generation || !store.data.autoShot || vk !== auto.key?.vk) return;
    const said = String(out || '').trim();
    const m = /^ok (\d+)/.exec(said);
    const before = auto.info.state;
    if (m) {
      auto.press = { t: +m[1], used: false, vk };
      auto.info.state = 'pressing';
      // On a fast machine the file watcher can run before the helper exits.
      if (auto.lastAt > previous && auto.lastAt >= auto.press.t) shotLag(auto.lastAt);
      auto.lastAt = Date.now();
    } else auto.info.state = said.startsWith('skip ') ? said.slice(5) : 'failed'; // not now: the next tick tries again
    if (auto.info.state !== before) send('status', { status: statusInfo() });
    if (done) done(!!m);
  });
}
function autoShotTick() {
  const r = state.raid, now = Date.now();
  if (auto.busy || !auto.exe) return;
  if (now - auto.checked >= 5000) refreshBinding();
  if (auto.press && !auto.press.used && !state.paths.screensOk && dirOk(state.paths.screens)) startScreens();
  if (auto.press && !auto.press.used && now - auto.press.t >= 5000) {
    const vk = auto.press.vk;
    auto.press = null;
    if (vk === auto.key?.vk) {
      auto.info.state = 'unconfirmed';
      send('status', { status: statusInfo() });
    }
  }
  if (!auto.key || auto.info.state === 'unconfirmed') return;
  if (!inRaid() || now - r.startT > 75 * 60000) { if (auto.info.state !== 'waiting') { auto.info.state = 'waiting'; send('status', { status: statusInfo() }); } return; }
  if (!shotDue(now)) return;
  pressShot();
}

async function startAutoShot() {
  if (auto.timer) { clearInterval(auto.timer); auto.timer = null; }
  const generation = auto.generation = (auto.generation || 0) + 1;
  auto.key = auto.exe = auto.press = null;
  auto.info = { state: 'off', taken: 0 };
  if (store.data.autoShot && !TEST) {
    const exe = await ensureHelper(__dirname, 'shotkey');
    if (generation !== auto.generation || !store.data.autoShot) return;
    auto.exe = exe;
    if (exe) auto.timer = setInterval(autoShotTick, 1000);
  }
  if (TEST) send('status', { status: statusInfo() });
  else refreshBinding();
}

function setupFacing() {
  ({ facing, motion } = createTracker(store.data));
  motion.on('measured', (speeds) => {
    store.data.motion = Object.assign({}, speeds, { walkConfirmed: !!speeds.walk, ring: motion.ratios.slice() });
    store.save();
    send('status', { status: statusInfo() });
  });
  motion.on('ring', (ratios) => {
    store.data.motion = Object.assign({}, store.data.motion, { ring: ratios });
    store.save();
  });
  motion.on('unsure', (why, t) => unsure(t));
  const ctl = gameControls();
  if (ctl && ctl.MouseSensitivity > 0) facing.setAim(ctl.MouseAimingSensitivity / ctl.MouseSensitivity);
  facing.on('yaw', pushYaw);
  facing.on('calibrated', (k) => {
    store.data.facing = { k, sens: state.sens };
    store.save();
    send('status', { status: statusInfo() });
  });
}

async function startFacing() {
  if (mouse) { mouse.removeAllListeners(); mouse.stop(); mouse = null; }
  state.turning = false;
  // tests: --test-mouse=<script.js> stands in for the helper, --test-mouse alone runs the real one
  const fake = TEST && typeof args['test-mouse'] === 'string' ? path.resolve(args['test-mouse']) : null;
  if (moveTimer) { clearInterval(moveTimer); moveTimer = null; }
  if (motion) motion.setKeys(0, Date.now());
  const want = store.data.liveFacing || store.data.liveMove || store.data.packMark !== false || (store.data.exitRead !== false && !!exitPanel);
  if (!want || (TEST && !args['test-mouse'])) { state.mouseState = 'off'; send('status', { status: statusInfo() }); return; }
  const exe = fake ? 'node' : await ensureHelper(__dirname);
  if (!exe) { state.mouseState = 'failed'; send('status', { status: statusInfo() }); return; }
  // the helper is only told about the keys of the features that are switched on
  const keys = keyArg();
  mouse = new MouseWatch(exe, (fake ? [fake] : []).concat(keys ? [keys] : []));
  mouse.on('move', (n, t) => {
    if (!store.data.liveFacing) return;
    turnView(facing, store.data.liveMove ? motion : null, n, t);
  });
  // keys that come and go with the game window or its pointer (inventory, menus) were not pressed
  let gateAt = 0;
  mouse.on('keys', (mask, t) => {
    onPackKey(!!(mask & PACK_BIT), t);
    onExitsKey(!!(mask & EXITS_BIT), t);
    if (store.data.liveMove) onMoveKeys(mask & (PACK_BIT - 1 | KEY.aim), t, t - gateAt < 80);
  });
  mouse.on('turning', (on, t) => { state.turning = on; gateAt = t; if (!on) motion.lower(t); send('look', { on: !!on }); });
  mouse.on('state', (s) => { state.mouseState = s; send('status', { status: statusInfo() }); });
  mouse.start();
}

// ---- map tiles kept on disk --------------------------------------------------------------------

const TILE_HOSTS = new Set(['assets.tarkov.dev', 'maps.tarkov.dev']);
const TILE_TYPES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp' };
const TILE_MISS_MS = 7 * 24 * 60 * 60 * 1000;
const ONE_PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');

function tilePlace(host, pathname) {
  if (!TILE_HOSTS.has(host) || !/^\/[\w\-./]+\.(png|jpe?g|webp)$/i.test(pathname) || pathname.includes('..')) return null;
  return path.join(data.cacheDir, 'tiles', host, ...pathname.split('/').filter(Boolean));
}

// -> { status, body?, type? }; reads the saved copy, otherwise downloads and saves it
async function getTile(host, pathname) {
  const file = tilePlace(host, pathname);
  if (!file) return { status: 400 };
  const type = TILE_TYPES[path.extname(file).slice(1).toLowerCase()];
  try { return { status: 200, type, body: await fs.promises.readFile(file) }; } catch (e) { /* not saved yet */ }
  try { if (Date.now() - (await fs.promises.stat(file + '.none')).mtimeMs < TILE_MISS_MS) return { status: 404 }; } catch (e) { /* not known missing */ }
  let res;
  try { res = await net.fetch('https://' + host + pathname, { cache: 'no-store' }); } catch (e) { return { status: 504 }; } // no connection; kept on disk by the minimap itself, not a second time by the browser cache
  await fs.promises.mkdir(path.dirname(file), { recursive: true });
  if (!res.ok) {
    if (res.status === 404 || res.status === 403) await fs.promises.writeFile(file + '.none', '').catch(() => null); // no such tile
    return { status: res.status >= 500 ? 504 : 404 }; // server trouble is "not available right now", not "no such tile"
  }
  const body = Buffer.from(await res.arrayBuffer());
  const tmp = file + '.' + process.pid + '.tmp';
  try { await fs.promises.writeFile(tmp, body); await fs.promises.rename(tmp, file); } catch (e) { fs.promises.unlink(tmp).catch(() => null); }
  return { status: 200, type, body, fetched: true };
}

function registerTileProtocol() {
  protocol.handle('mmtile', async (request) => {
    let u;
    try { u = new URL(request.url); } catch (e) { return new Response(null, { status: 400 }); }
    const t = await getTile(u.hostname, u.pathname).catch(() => ({ status: 500 }));
    // No connection and not saved yet: answer with a 1x1 picture, which the map view reads as
    // "fall back to the coarser tiles that are saved".
    if (t.status === 504 || t.status === 500) return new Response(ONE_PIXEL, { status: 200, headers: { 'content-type': 'image/png', 'cache-control': 'no-store' } });
    if (t.status !== 200) return new Response(null, { status: t.status });
    return new Response(t.body, { status: 200, headers: { 'content-type': t.type, 'cache-control': 'max-age=86400' } });
  });
}

// Maps that only exist as picture tiles (no drawn version) are fetched up front so that every map
// opens without a connection. Drawn maps are saved whole by prefetchSvgs().
async function saveTileMapsForOffline() {
  const marker = path.join(data.cacheDir, 'tiles', 'offline.json');
  let done = {};
  try { done = JSON.parse(fs.readFileSync(marker, 'utf8')); } catch (e) { /* first time */ }
  const jobs = [];
  for (const def of data.mapDefs) {
    if (def.svgPath || !def.tilePath || !def.bounds) continue;
    const rect = Geo.createProjection(def).rectOf(def.bounds);
    const T = def.tileSize || 256;
    for (const tpl of [def.tilePath].concat((def.layers || []).map((l) => l.tilePath).filter(Boolean))) {
      if (done[tpl]) continue;
      const list = [];
      for (let z = def.minZoom || 0; z <= (def.maxZoom || 5); z++) {
        const span = T / Math.pow(2, z);
        const x0 = Math.floor(rect.u0 / span), x1 = Math.floor((rect.u0 + rect.w - 1e-9) / span);
        const y0 = Math.floor(rect.v0 / span), y1 = Math.floor((rect.v0 + rect.h - 1e-9) / span);
        if (list.length + (x1 - x0 + 1) * (y1 - y0 + 1) > 350) break; // deeper zoom levels are saved as they are viewed
        for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) list.push(tpl.replace('{z}', z).replace('{x}', x).replace('{y}', y));
      }
      jobs.push({ tpl, list });
    }
  }
  for (const job of jobs) {
    let failed = false, i = 0;
    const worker = async () => {
      while (i < job.list.length && !failed) {
        let u;
        try { u = new URL(job.list[i++]); } catch (e) { continue; }
        const t = await getTile(u.hostname, u.pathname).catch(() => ({ status: 500 }));
        if (t.status === 200) state.offline.tiles++;
        else if (t.status !== 404) failed = true; // offline or server trouble: try again next start
      }
    };
    await Promise.all([worker(), worker(), worker()]);
    if (failed) return;
    done[job.tpl] = job.list.length;
    try { fs.mkdirSync(path.dirname(marker), { recursive: true }); fs.writeFileSync(marker, JSON.stringify(done)); } catch (e) { /* retried next start */ }
  }
  state.offline.done = true;
}

// ---- IPC --------------------------------------------------------------------------------------

function registerIpc() {
  ipcMain.handle('mm:init', () => ({
    settings: store.data,
    maps: data.mapList(),
    map: mapInfo(),
    player: state.player,
    wallLayer: wallLayer.layer,
    trail: state.trail,
    status: statusInfo(),
    raid: raidInfo(),
    pack: state.pack,
    friends: party ? party.peers() : [],
    look: !!state.turning,
    ready: state.ready,
  }));

  // Before a raid: every map with open quests, ranked by what they pay.
  ipcMain.handle('mm:plan', () => {
    if (typeof data.planFor !== 'function') return [];
    const mode = currentMode();
    const dm = dataMode(mode);
    const active = tracker.activeIds(mode, userBucket('manual', mode), data.knownTaskIds(dm));
    const done = new Set(Object.keys(userBucket('done', mode)).concat(Object.keys(userBucket('auto', mode))));
    return data.planFor(dm, active, done).map((m) => {
      const r = routeFor(m.key);
      return Object.assign(m, { going: r.quests.filter((q) => q.in && !q.done).length, stops: r.stops.length, bring: r.bring, items: r.items });
    });
  });
  ipcMain.handle('mm:route', (e, key) => (data.def(String(key)) ? routeFor(String(key)) : null));
  // The way from here on, worked out again from where I stand.
  ipcMain.handle('mm:route-here', () => {
    const r = state.raid, p = state.player;
    if (!p || !r.from || r.endT) return false;
    r.from = { x: p.x, z: p.z, secs: r.from.secs, here: true };
    r.route = null;
    send('raid', { raid: raidInfo() });
    return true;
  });
  // The player takes a quest into the route or out of it ('in' | 'out' | null = by its tier).
  ipcMain.handle('mm:route-pick', (e, id, pick) => {
    const all = userBucket('routePick', currentMode());
    if (pick === 'in' || pick === 'out') all[String(id)] = pick; else delete all[String(id)];
    userFile.save();
    send('quests');
  });
  ipcMain.handle('mm:packed', (e, id, on) => {
    const all = userFile.data.packed || (userFile.data.packed = {});
    if (on) all[String(id)] = Date.now(); else delete all[String(id)];
    userFile.save();
  });
  ipcMain.handle('mm:party', (e, action, arg) => partyAction(String(action), arg));
  ipcMain.handle('mm:exit-number', (e, id, n) => setExitNumber(String(id), n));
  ipcMain.handle('mm:exit-character', (e, side) => setCharacter(side));
  ipcMain.handle('mm:exit-not-mine', (e, id) => exitNotMine(String(id)));
  ipcMain.handle('mm:exit-side', () => cycleSide());
  ipcMain.handle('mm:pack-clear', () => clearPack());

  ipcMain.handle('mm:raid', () => raidInfo());

  ipcMain.handle('mm:facing-reset', () => {
    store.data.facing = { k: null, sens: null };
    store.save();
    if (facing) facing.clearCalibration();
    send('status', { status: statusInfo() });
  });

  ipcMain.handle('mm:map', async (e, key) => {
    const mode = dataMode(currentMode());
    const apiMapId = state.detected && state.detected.key === key ? state.detected.apiMapId : null;
    return data.mapBundle(String(key), mode, apiMapId, exitRules);
  });

  ipcMain.handle('mm:quests', () => questsPayload());
  ipcMain.handle('mm:quest-index', () => data.questIndex(dataMode(currentMode())));

  ipcMain.handle('mm:set', (e, key, value) => applySetting(String(key), value));

  ipcMain.handle('mm:select-map', (e, key) => {
    if (key == null) {
      store.data.autoMap = true;
    } else if (data.def(String(key))) {
      store.data.autoMap = false;
      store.data.manualMap = String(key);
    }
    store.save();
    send('settings', { settings: store.data });
    send('map', { map: mapInfo() });
    return mapInfo();
  });

  ipcMain.handle('mm:quest-active', (e, id, on) => {
    userBucket('manual', currentMode())[String(id)] = { on: !!on, t: Date.now() };
    userFile.save();
    send('quests');
  });

  ipcMain.handle('mm:plant-time', (e, id, seconds) => {
    const mode = currentMode();
    if (typeof id !== 'string' || !ownerOf(dataMode(mode), id)) return false;
    if (!Number.isInteger(seconds) || seconds < 0 || seconds > 600) return false;
    const times = userBucket('plantTimes', mode);
    if (seconds === 0) delete times[id];
    else times[id] = seconds;
    userFile.save();
    send('quests');
    return true;
  });

  ipcMain.handle('mm:objective-done', (e, id, done) => {
    const mode = currentMode();
    id = String(id);
    const bucket = userBucket('done', mode);
    if (done) bucket[id] = Date.now();
    else {
      // unticked: also what the minimap worked out by itself, and it does not come straight back
      delete bucket[id];
      delete userBucket('auto', mode)[id];
      delete userBucket('checked', mode)[id];
      progress.forget(id, Date.now());
    }
    userFile.save();
    send('quests');
  });

  ipcMain.handle('mm:zoom', (e, key, ppm) => {
    if (data.def(String(key)) && isFinite(ppm) && ppm > 0) { store.data.zoom[String(key)] = Math.round(ppm * 1000) / 1000; store.save(); }
  });

  ipcMain.handle('mm:window', (e, action) => {
    if (!win) return;
    if (action === 'hide') { win.hide(); buildTrayMenu(); }
    else if (action === 'quit') { quitting = true; app.quit(); }
    else if (action === 'lock') setLocked(true);
    else if (action === 'unlock') setLocked(false);
  });

  ipcMain.handle('mm:choose-dir', async (e, kind) => {
    if (kind === 'geometry' || kind === 'geometry-default') {
      let dir = null;
      if (kind === 'geometry') {
        const res = await dialog.showOpenDialog(win, {
          title: 'Choose the indexed geometry folder containing manifest.json, maps and index',
          defaultPath: geometry.status().root || undefined, properties: ['openDirectory'],
        });
        if (res.canceled || !res.filePaths[0]) return null;
        dir = res.filePaths[0];
        if (!catalog(dir)) return false;
      }
      store.data.geometryDir = dir;
      store.save();
      reloadGeometry();
      send('settings', { settings: store.data });
      return true;
    }
    if (kind === 'controls' || kind === 'controls-default') {
      let dir = null;
      if (kind === 'controls') {
        const res = await dialog.showOpenDialog(win, {
          title: 'Choose the Tarkov Settings folder containing Control.ini',
          defaultPath: path.dirname(controlFile()), properties: ['openDirectory'],
        });
        if (res.canceled || !res.filePaths[0]) return null;
        dir = res.filePaths[0];
        if (!readControls(path.join(dir, 'Control.ini')).control) return false;
      }
      store.data.controlsDir = dir;
      store.save();
      const ctl = gameControls();
      if (ctl.MouseSensitivity > 0) facing.setAim(ctl.MouseAimingSensitivity / ctl.MouseSensitivity);
      await startAutoShot();
      await startFacing();
      return true;
    }
    if (kind !== 'screens' && kind !== 'logs') return null;
    const current = kind === 'screens' ? state.paths.screens : state.paths.logs;
    const res = await dialog.showOpenDialog(win, {
      title: kind === 'screens' ? 'Choose the Tarkov Screenshots folder' : 'Choose the Tarkov Logs folder',
      defaultPath: current || undefined,
      properties: ['openDirectory'],
    });
    if (res.canceled || !res.filePaths[0]) return null;
    if (kind === 'screens') { store.data.screenshotsDir = res.filePaths[0]; store.save(); startScreens(); }
    else { store.data.logsDir = res.filePaths[0]; store.save(); await startLogs(true); send('map', { map: mapInfo() }); send('raid', { raid: raidInfo() }); send('quests'); }
    send('status', { status: statusInfo() });
    return res.filePaths[0];
  });

  ipcMain.handle('mm:refresh-data', async () => {
    const ok = await refreshData();
    if (ok && !state.detected && state.paths.logsOk) { await startLogs(false); send('map', { map: mapInfo() }); send('raid', { raid: raidInfo() }); send('quests'); send('status', { status: statusInfo() }); }
    return ok;
  });

  ipcMain.handle('mm:rescan-logs', async () => {
    await startLogs(true);
    send('status', { status: statusInfo() });
    send('map', { map: mapInfo() });
    send('raid', { raid: raidInfo() });
    send('quests');
    return tracker.summary();
  });

  ipcMain.handle('mm:open', (e, url) => {
    try {
      const u = new URL(String(url));
      if (u.protocol === 'https:' && /(^|\.)(tarkov\.dev|fandom\.com)$/.test(u.hostname)) shell.openExternal(u.toString());
    } catch (err) { /* not a URL */ }
  });
}

// ---- test mode: render off-screen and save a picture of the window ---------------------------

async function runTestShot() {
  const out = path.resolve(String(args['test-shot']));
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await new Promise((resolve) => {
    const timer = setTimeout(resolve, 20000);
    ipcMain.once('mm:test-ready', () => { clearTimeout(timer); resolve(); });
  });
  await wait(400);
  if (args['test-script']) {
    const code = fs.readFileSync(path.resolve(String(args['test-script'])), 'utf8');
    try {
      const res = await win.webContents.executeJavaScript('(async () => {' + code + '\n})()', true);
      if (res !== undefined) console.log('[test-script]', typeof res === 'string' ? res : JSON.stringify(res));
    } catch (e) { console.log('[test-script error]', e && e.message); }
    await wait(+args['test-wait'] || 900);
  }
  if (args['test-offline-save'] && offlineJob) await offlineJob;
  console.log('[main]', JSON.stringify({ motion: motion ? { speed: motion.speed, est: motion.estimate(), check: state.lastCheck || null } : null, raid: raidInfo(), raidStart: state.raid.startT, facing: statusInfo().facing, k: facing ? facing.k : null, sens: state.sens, offline: state.offline, player: state.player }));
  // A hidden window paints lazily: the first capture wakes it up, the second one is current.
  await win.webContents.capturePage(undefined, { stayHidden: true });
  await wait(350);
  const img = await win.webContents.capturePage(undefined, { stayHidden: true });
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, img.toPNG());
  const dbg = await win.webContents.executeJavaScript('window.__mmDebug ? JSON.stringify(window.__mmDebug()) : "{}"', true).catch(() => '{}');
  console.log('[debug]', dbg);
  console.log('[shot]', out, img.getSize());
  quitting = true;
  app.quit();
}

// ---- startup ----------------------------------------------------------------------------------

async function boot() {
  const userData = app.getPath('userData');
  try { collisionMaps = readCollisionMaps(userData); }
  catch (e) { console.warn('Ignoring collisions.json:', e.message); }
  store = loadSettings(path.join(userData, 'settings.json'));
  geometry = new LiveGeometry(defaultFolders(userData, __dirname, app.isPackaged && process.execPath), () => {
    if (!state.ready || quitting) return;
    if (geometry.state !== 'active') wallLayer.update(null);
    send('status', { status: statusInfo() });
  });
  geometry.configure(store.data.geometryDir);
  userFile = new JsonFile(path.join(userData, 'quests.json'), { manual: {}, done: {} });
  if (args['screens-dir']) store.data.screenshotsDir = path.resolve(String(args['screens-dir']));
  if (args['logs-dir']) store.data.logsDir = path.resolve(String(args['logs-dir']));
  if (args.map) { store.data.autoMap = false; store.data.manualMap = String(args.map); }

  state.gameLang = detectGameLang();
  data = new DataStore({
    cacheDir: path.join(userData, 'mapdata'),
    bundledDir: path.join(__dirname, 'data'),
    fetch: (url) => net.fetch(url, { cache: 'no-cache', signal: AbortSignal.timeout(45000) }),
    lang: resolveLang(),
  });
  data.on('status', (s) => {
    state.dataStatus = { loading: !!s.loading, error: s.error || null };
    send('status', { status: statusInfo() });
  });
  data.on('updated', () => {
    rebuildQuestState();
    // before the logs are read the current map is not known yet; boot() sends 'data' once it is
    if (state.ready) {
      settleSpawnSide();
      send('data', { maps: data.mapList(), map: mapInfo(), status: statusInfo() });
      send('raid', { raid: raidInfo() });
    }
  });
  data.on('items', () => { if (state.ready) send('quests'); }); // names and prices of what to bring
  data.loadCached();
  try { exitRules = new ExitRules(JSON.parse(fs.readFileSync(path.join(__dirname, 'data', 'exit-rules.json'), 'utf8'))); } catch (e) { /* every exit stays visible */ }
  try { exitOrder = JSON.parse(fs.readFileSync(path.join(__dirname, 'data', 'exit-order.json'), 'utf8')); } catch (e) { /* no numbers then */ }
  applyLoginItem();
  partyStart();
  setupFacing();
  registerTileProtocol();

  registerIpc();
  createWindow();
  if (!TEST) {
    createTray();
    registerHotkeys();
  }
  if (TEST && args['test-friends']) {
    // made-up friends for a look at how they are drawn
    setInterval(() => { try { send('friends', { friends: JSON.parse(fs.readFileSync(path.resolve(String(args['test-friends'])), 'utf8')).map((f) => Object.assign({ seen: Date.now() - (f.ago || 0) }, f)) }); } catch (e) { /* no file */ } }, 1500);
  }

  // First run: nothing cached yet, so the download has to finish before maps can be resolved.
  if (!data.hasData()) await refreshData();
  await startLogs(false);
  startScreens();
  state.ready = true;
  send('data', { maps: data.mapList(), map: mapInfo(), status: statusInfo() });
  send('player', { player: state.player, trail: state.trail });
  setInterval(saveRaidNow, 2000);
  setInterval(recheckFolders, 5000);
  if (exitPanel && !TEST) exitPanel.ensureHelper(__dirname).catch(() => null); // the reader of the exit list, built once if it is not there
  send('raid', { raid: raidInfo() });
  if (state.pack) send('pack', { pack: state.pack });
  if (inRaid()) raidWindow(true); // started in the middle of a raid: the same view as if it had been there from the start
  startFacing();
  await startAutoShot();
  if (!TEST || args['test-offline-save']) offlineJob = saveTileMapsForOffline().catch(() => null);

  if (data.hasData() && data.isStale() && !args['no-refresh']) refreshData();
  else { data.prefetchSvgs().catch(() => null); if (!args['no-refresh']) data.refreshItems(); }
  // Tray sessions can span several days. Defer scheduled reloads during a raid.
  if (!TEST && !args['no-refresh']) setInterval(() => {
    if (!inRaid() && data.isStale()) refreshData();
  }, 10 * 60 * 1000);

  // A small record of what this start found, for troubleshooting.
  if (!TEST) {
    try {
      fs.writeFileSync(path.join(userData, 'last-start.json'), JSON.stringify({
        at: new Date().toISOString(), map: mapInfo(), status: statusInfo(), quests: tracker.summary(),
        raid: Object.assign({}, raidInfo(), { started: state.raid.startT ? new Date(state.raid.startT).toISOString() : null }),
      }, null, 2));
    } catch (e) { /* not important */ }
  }

  if (TEST) runTestShot();
}

if (!TEST && !app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', () => showWindow(true));
  app.whenReady().then(boot);
  app.on('window-all-closed', () => app.quit());
  app.on('before-quit', () => { quitting = true; });
  app.on('will-quit', () => {
    wallLayer.update(null);
    geometry?.reset();
    globalShortcut.unregisterAll();
    if (logs) logs.stop();
    if (shots) shots.stop();
    if (mouse) mouse.stop();
    if (auto.timer) clearInterval(auto.timer);
    if (store) store.flush();
    if (userFile) userFile.flush();
  });
}
