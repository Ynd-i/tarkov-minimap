'use strict';
// Settings and per-profile quest corrections, stored as JSON in the app's user-data folder.

const fs = require('fs');
const path = require('path');

const DEFAULTS = {
  controlsDir: null,     // folder containing Control.ini
  screenshotsDir: null,     // null = detect
  logsDir: null,            // null = detect
  language: 'auto',         // 'auto' = same as the game
  window: null,             // { x, y, width, height }
  opacity: 0.92,
  alwaysOnTop: true,
  locked: false,            // click-through
  autoMap: true,            // follow the map the game loads
  manualMap: null,
  modeOverride: 'auto',     // 'auto' | 'Regular' | 'Pve' | 'PvpSeason'
  follow: true,
  rotate: false,            // heading-up
  style: 'svg',             // 'svg' (drawn map) | 'tile' (satellite)
  zoom: {},                 // map key -> pixels per metre
  show: {
    pmc: true, scav: true, shared: true, transits: true, spawns: true, bosses: true,
    exitsExtra: true,   // exits that ask for something: a flare, a Scav, money, a switch, no backpack...
    clock: true,        // time left in the raid, from the game's own raid clock in its log
    exitsUnlisted: false, // on maps whose exit numbers are known: also the exits the game's own list leaves out (co-op, secret)
    labels: true, questLabels: true, extractLabels: true, trail: true, edges: true,
    walls: false,        // show nearby indexed walls at the last confirmed position
    route: true,        // the order to do the quests in: numbered stops and the line through them
  },
  nearAlert: true,      // the window's border blinks when a quest place is near
  nearMeters: 40,       // ... this near
  placeZoom: true,      // place names only when zoomed in
  spawnSeconds: 180,    // PMC spawn points are shown for this long after a raid starts (0 = always)
  marker: 'dot',        // how "you" are drawn: 'dot' (dot with a view cone) | 'arrow'
  packMark: true,       // mark where the backpack was dropped (listens for the drop-backpack key)
  autoQuests: true,     // tick quest requirements off by itself when the path walked proves them
  raidShow: true,       // show the minimap when a raid starts and hide it when the raid is over
  startWithWindows: false, // start hidden in the tray when Windows starts
  compact: true,        // locked = map only: no title bar, no status line
  exitBox: false,       // exits without a number: a box of text over the map instead of the one line at the bottom
  exitRead: true,       // read the game's own exit list (O twice) from the screenshot file taken while it is up
  autoZoom: true,       // off = fit the whole map, even with a player position
  zoomOnStart: true,    // use the raid view at the first position
  indoorZoom: true,     // zoom in when entering a building
  outdoorZoom: true,    // zoom out when leaving a building
  zoomOnEnd: false,     // fit the whole map when a raid ends
  raidView: 'auto',     // metres across the window while following in a raid ('auto' = by map, 0 = keep the zoom as set)
  exitList: true,       // this raid's exits with their distance, in a corner of the map (only where it does not cover the middle)
  party: { code: '', name: '' }, // the group of friends whose positions are shared: invitation code, and the name the others see
  questFilter: { trader: '', loyalty: false }, // quests on the map: one trader only / only those that pay standing
  trashScreenshots: false,
  myExits: true,        // keep only the exits this raid's character can use
  liveFacing: true,     // turn the arrow with the mouse between screenshots
  liveMove: true,       // advance the position between screenshots from the movement keys
  liveGeometry: true,   // use indexed local geometry when a matching scene and floor are available
  geometryDir: null,    // null = look for the local import automatically
  autoShot: false,      // press the game's screenshot key by itself while in a raid (sends input: off unless asked for)
  autoShotKey: '',      // preferred key when Tarkov has two plain screenshot bindings
  autoShotSeconds: 60,  // how often at most
  autoShotSmart: true,  // only when the estimate has drifted (false: always at that interval)
  autoShotTrash: true,  // move the pictures it took itself to the Recycle Bin once read
  motion: { walk: null, sprint: null, ring: [] }, // measured walking and sprinting speed (m/s); how recent estimates compared with their margin
  facing: { k: null, sens: null }, // measured degrees of turn per mouse count, and the game sensitivity it was measured at
  hotkeys: {
    toggle: 'Ctrl+Alt+M',
    lock: 'Ctrl+Alt+L',
    zoomIn: 'Ctrl+Alt+Up',
    zoomOut: 'Ctrl+Alt+Down',
    nextTarget: 'Ctrl+Alt+N',
    side: 'Ctrl+Alt+E',   // exits: switch the spawn side
  },
};

function merge(base, over) {
  const out = Array.isArray(base) ? base.slice() : Object.assign({}, base);
  if (!over || typeof over !== 'object') return out;
  for (const k of Object.keys(over)) {
    const b = base ? base[k] : undefined;
    if (b && typeof b === 'object' && !Array.isArray(b) && over[k] && typeof over[k] === 'object' && !Array.isArray(over[k]) && k !== 'zoom') {
      out[k] = merge(b, over[k]);
    } else {
      out[k] = over[k];
    }
  }
  return out;
}

class JsonFile {
  constructor(file, defaults) {
    this.file = file;
    this.data = merge(defaults, {});
    try { this.data = merge(defaults, JSON.parse(fs.readFileSync(file, 'utf8'))); } catch (e) { /* first run */ }
    this.timer = null;
  }

  save() {
    if (this.timer) return;
    this.timer = setTimeout(() => { this.timer = null; this.flush(); }, 300);
  }

  flush() {
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    try {
      fs.mkdirSync(path.dirname(this.file), { recursive: true });
      const tmp = this.file + '.tmp';
      fs.writeFileSync(tmp, JSON.stringify(this.data, null, 2));
      fs.renameSync(tmp, this.file);
    } catch (e) { /* disk full / locked: keep running with in-memory values */ }
  }
}

// Read the saved choices before merging defaults so an explicit exit setting
// always wins over the single building switch used by earlier versions.
function loadSettings(file) {
  const store = new JsonFile(file, {});
  const saved = store.data;
  if (saved.raidViewV !== 2) {
    // Before the per-map view, 160 was the default, never a choice.
    if (saved.raidView === 160) saved.raidView = 'auto';
    saved.raidViewV = 2;
    store.save();
  }
  if (saved.outdoorZoom === undefined) {
    saved.outdoorZoom = saved.indoorZoom !== false;
    store.save();
  }
  store.data = merge(DEFAULTS, saved);
  return store;
}

// "show.labels" -> set nested value; returns false for unknown keys
function setPath(obj, key, value) {
  const parts = String(key).split('.');
  let o = obj;
  for (let i = 0; i < parts.length - 1; i++) {
    if (!o[parts[i]] || typeof o[parts[i]] !== 'object') return false;
    o = o[parts[i]];
  }
  o[parts[parts.length - 1]] = value;
  return true;
}

module.exports = { DEFAULTS, JsonFile, loadSettings, setPath, merge };
