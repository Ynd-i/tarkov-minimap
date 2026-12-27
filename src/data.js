'use strict';
// Downloads and caches the public tarkov.dev data this app draws from:
//   - map definitions (projection, floors, SVG/tile locations) from the tarkov-dev repository
//   - maps (extracts, transits) and tasks (quest objectives with coordinates) from json.tarkov.dev
// Everything is reduced to a compact dataset that is cached on disk, so the app starts offline.

const fs = require('fs');
const path = require('path');
const { EventEmitter } = require('events');
const { planMaps, planTraders } = require('./plan.js');
const { apiBosses, placesForRolls } = require('./bosses.js');
const { spawnPlaces } = require('./exits.js');
const { gridDefinition, gridSvg } = require('./grid.js');

const API = 'https://json.tarkov.dev/';
const MAPDEFS_URL = 'https://raw.githubusercontent.com/the-hideout/tarkov-dev/main/src/data/maps.json';
// The shape of the cached data set. Version 5 added what a task pays (experience and trader
// standing), version 6 what each requirement asks you to bring. A version 4 cache still loads - the app starts with it, offline too - but counts as
// out of date, so the next start with a connection downloads the data once and is then current.
// Version 7 adds spawns, per-mode boss rolls and optional objective timers.
const DATASET_VERSION = 7;
const DATASET_OLDEST = 4;
const MAX_AGE_MS = 6 * 60 * 60 * 1000; // refresh data older than 6 hours
const ITEMS_MAX_AGE_MS = 24 * 60 * 60 * 1000; // names and prices of the things to bring (a large download)
const SVG_MAX_AGE_MS = 3 * 24 * 60 * 60 * 1000;
const MODES = ['regular', 'pve', 'pvp-season'];
function dataMode(mode) {
  const key = String(mode).toLowerCase();
  if (key === 'pvpseason' || key === 'pvp-season') return 'pvp-season';
  return key === 'pve' ? 'pve' : 'regular';
}

const r1 = (n) => Math.round(n * 10) / 10;

function readJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch (e) { return null; }
}

function writeFileAtomic(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp';
  fs.writeFileSync(tmp, text);
  fs.renameSync(tmp, file);
}

// ---- reduce the raw API payloads -------------------------------------------------------------

function outlineXZ(outline) {
  if (!Array.isArray(outline) || outline.length < 3) return undefined;
  return outline.map((p) => [r1(p.x), r1(p.z)]);
}

// What a requirement asks you to have with you, or undefined:
//   items / n   any one of these item ids, n of them (to place, to mark with, to use)
//   keys        [[id, ...], ...] every group is needed, any one key of a group will do
//   gear        weapons and clothes the requirement names (the game's text says how they combine)
//   from / to   only between these hours of the game's day
function bringOf(o) {
  const out = {};
  const ids = o.type === 'mark' ? [o.markerItem] : o.type === 'plantItem' ? o.items : o.type === 'useItem' ? o.useAny : null;
  const items = (ids || []).filter((id) => typeof id === 'string');
  if (items.length) { out.items = items; out.n = o.type === 'useItem' ? 1 : o.count || 1; }
  const keys = (o.requiredKeys || []).map((g) => [].concat(g).filter((id) => typeof id === 'string')).filter((g) => g.length);
  if (keys.length) out.keys = keys;
  const gear = (o.usingWeapon || []).concat((o.usingWeaponMods || []).flat(), (o.wearing || []).flat())
    .map((g) => (g && g.id) || g).filter((id) => typeof id === 'string');
  if (gear.length) out.gear = Array.from(new Set(gear));
  if (o.timeFromHour != null && o.timeUntilHour != null && o.timeFromHour !== o.timeUntilHour) { out.from = o.timeFromHour; out.to = o.timeUntilHour; }
  return Object.keys(out).length ? out : undefined;
}

function buildDataset(raw) {
  const tr = (dict, en) => (key) => {
    if (key == null) return key;
    return (dict && dict[key]) ?? (en && en[key]) ?? key;
  };
  const tM = tr(raw.mapsLang, raw.mapsEn);
  const tT = tr(raw.tasksLang, raw.tasksEn);
  const tR = tr(raw.tradersLang, raw.tradersEn);

  const maps = {};
  for (const m of Object.values(raw.maps.maps || {})) {
    maps[m.id] = {
      id: m.id,
      nameId: m.nameId,
      normalizedName: m.normalizedName,
      name: tM(m.name),
      scenePath: m.scenePath || null,
      bosses: apiBosses(m),
      spawns: Array.isArray(m.spawns) ? m.spawns.filter((s) =>
        s?.categories?.some((c) => /^player$/i.test(c)) && s.sides?.some((f) => /^(pmc|usec|bear|all)$/i.test(f)) &&
        Number.isFinite(s.position?.x) && Number.isFinite(s.position?.z)
      ).map((s) => [r1(s.position.x), r1(s.position.z)]) : undefined,
      extracts: (m.extracts || []).filter((e) => e.position).map((e) => ({
        id: e.id,
        key: e.name,
        name: tM(e.name),
        faction: e.faction,
        x: r1(e.position.x), y: r1(e.position.y), z: r1(e.position.z),
        outline: outlineXZ(e.outline), top: e.top, bottom: e.bottom,
      })),
      transits: (m.transits || []).filter((t) => t.position).map((t) => ({
        id: String(t.id),
        name: tM(t.description),
        target: t.map,
        x: r1(t.position.x), y: r1(t.position.y), z: r1(t.position.z),
        outline: outlineXZ(t.outline), top: t.top, bottom: t.bottom,
      })),
    };
  }

  const traders = {};
  for (const t of Object.values(raw.traders || {})) {
    if (t && t.id) traders[t.id] = tR(t.name);
  }

  const questItems = raw.tasks.questItems || {};
  const rawTasks = Object.values(raw.tasks.tasks || {});
  for (const chapter of Object.values(raw.tasks.story || {})) {
    for (const t of Object.values((chapter && chapter.tasks) || {})) rawTasks.push(t);
  }

  const tasks = [];
  for (const t of rawTasks) {
    if (!t || !t.id || !Array.isArray(t.objectives)) continue;
    // what finishing the task does to trader standing ("loyalty"); the task's own trader apart
    const standing = ((t.finishRewards && t.finishRewards.traderStanding) || []).filter((r) => r && typeof r.standing === 'number' && r.standing !== 0);
    tasks.push({
      id: t.id,
      name: tT(t.name),
      trader: traders[t.trader] || '',
      xp: t.experience > 0 ? t.experience : 0,
      rep: standing.map((r) => ({ trader: traders[r.trader] || '', standing: r.standing })),
      repOwn: Math.round(standing.filter((r) => r.trader === t.trader).reduce((sum, r) => sum + r.standing, 0) * 1000) / 1000,
      map: t.map || null,
      level: t.minPlayerLevel || 0,
      kappa: !!t.kappaRequired,
      lightkeeper: !!t.lightkeeperRequired,
      faction: t.factionName || 'Any',
      restartable: !!t.restartable,
      // quests that must be completed before this one can be accepted
      needs: (t.taskRequirements || []).filter((r) => r && r.task && Array.isArray(r.status) && r.status.length === 1 && r.status[0] === 'complete').map((r) => r.task),
      wiki: t.wikiLink || null,
      objectives: t.objectives.map((o) => {
        const obj = {
          id: o.id,
          type: o.type,
          text: tT(o.description),
          optional: !!o.optional,
          count: o.count || 0,
          maps: o.maps || [],
        };
        if (o.zones && o.zones.length) {
          obj.zones = o.zones.filter((z) => z.position).map((z) => ({
            map: z.map,
            x: r1(z.position.x), y: r1(z.position.y), z: r1(z.position.z),
            outline: outlineXZ(z.outline), top: z.top, bottom: z.bottom,
          }));
        }
        if (o.possibleLocations && o.possibleLocations.length) {
          obj.locs = o.possibleLocations.map((l) => ({
            map: l.map,
            pts: (l.positions || []).map((p) => [r1(p.x), r1(p.y), r1(p.z)]),
          }));
        }
        if (o.exitName) { obj.exitKey = o.exitName; obj.exit = tT(o.exitName); }
        if (Number.isFinite(o.plantTime) && o.plantTime > 0) obj.plantTime = o.plantTime;
        const bring = bringOf(o);
        if (bring) obj.bring = bring;
        if (o.questItem) obj.qid = o.questItem;
        if (o.questItem && questItems[o.questItem]) obj.item = tT(questItems[o.questItem].name);
        return obj;
      }),
    });
  }

  return { version: DATASET_VERSION, maps, tasks };
}

// Merge points that are within `dist` metres of each other (possible item spawns are often listed
// several times a few centimetres apart).
function clusterPoints(pts, dist) {
  const out = [];
  for (const p of pts) {
    const hit = out.find((c) => Math.hypot(c.x - p.x, c.z - p.z) <= dist && Math.abs(c.y - p.y) <= dist);
    if (hit) {
      hit.n++;
      hit.x += (p.x - hit.x) / hit.n; hit.y += (p.y - hit.y) / hit.n; hit.z += (p.z - hit.z) / hit.n;
    } else {
      out.push({ x: p.x, y: p.y, z: p.z, n: 1 });
    }
  }
  return out.map((c) => ({ x: r1(c.x), y: r1(c.y), z: r1(c.z) }));
}

// The public data now and then lists an exit under the wrong map (on 26 Dec 2026 Ground Zero
// carried "UN Roadblock South" and "Scav Bunker", 430 m and 580 m outside it). Real exits lie at
// most a few metres outside the drawn area (17 m is the furthest), so anything far outside the
// map's own area is left out.
// Some map variants come without the side an exit is for (Ground Zero from level 21, Night
// Factory): taken from the exit of the same internal name on the sister map, in the same order
// where a name is there twice (one for PMCs, one for Scavs). Unknown: an exit for PMCs.
function fillFactions(m, ds) {
  if (!m || !(m.extracts || []).some((e) => !e.faction)) return m;
  const norm = (k) => String(k || '').trim().toLowerCase();
  const pool = {};
  for (const o of Object.values((ds && ds.maps) || {})) {
    if (o === m || o.id === m.id) continue;
    for (const e of o.extracts || []) if (e.faction) (pool[norm(e.key)] = pool[norm(e.key)] || []).push(e.faction);
  }
  const used = {};
  return Object.assign({}, m, {
    extracts: m.extracts.map((e) => {
      if (e.faction) return e;
      const k = norm(e.key), list = pool[k] || [], i = used[k] || 0;
      used[k] = i + 1;
      return Object.assign({}, e, { faction: list[Math.min(i, list.length - 1)] || 'pmc' });
    }),
  });
}

function onMapOnly(m, def) {
  const b = def && def.bounds;
  if (!b || !m) return m;
  const xs = b.map((p) => p[0]), zs = b.map((p) => p[1]);
  const x0 = Math.min(...xs), x1 = Math.max(...xs), z0 = Math.min(...zs), z1 = Math.max(...zs);
  const slack = 60 + 0.05 * Math.max(x1 - x0, z1 - z0);
  const on = (p) => p.x == null || p.z == null || (p.x >= x0 - slack && p.x <= x1 + slack && p.z >= z0 - slack && p.z <= z1 + slack);
  const ex = m.extracts || [], tr = m.transits || [];
  if (ex.every(on) && tr.every(on)) return m;
  return Object.assign({}, m, { extracts: ex.filter(on), transits: tr.filter(on) });
}

// Places a quest item can lie that are closer together than this are drawn as one (they are the
// same shelf or car); anything further apart keeps its own marker at its exact spot.
const ITEM_CLUSTER_M = 1.5;

// The API identifies individual spawn points, not sides. Only carry a side
// label over for an exact, unambiguous match. These markers never filter exits.
function mapSpawns(points, rules) {
  if (!Array.isArray(points)) return spawnPlaces(rules);
  const sides = new Map();
  for (const [zone, coords] of Object.entries(rules?.zones || {})) {
    for (const p of coords) {
      const key = p.join(',');
      sides.set(key, sides.has(key) && sides.get(key) !== zone ? '' : zone);
    }
  }
  const zones = Object.create(null);
  for (const p of points) (zones[sides.get(p.join(',')) || ''] ||= []).push(p);
  return spawnPlaces({ zones });
}

class DataStore extends EventEmitter {
  // opts: { cacheDir, bundledDir, fetch(url) -> Response, lang }
  constructor(opts) {
    super();
    this.cacheDir = opts.cacheDir;
    this.bundledDir = opts.bundledDir;
    this.fetch = opts.fetch;
    this.lang = opts.lang || 'en';
    this.mapDefs = [];       // interactive map definitions, one per map key
    this.bossFallback = readJson(path.join(this.bundledDir, 'boss-spawns.json')) || {};
    this.plantTimes = readJson(path.join(this.bundledDir, 'plant-times.json'))?.times || {};
    this.datasets = {};      // mode -> dataset
    this.meta = { fetchedAt: 0, lang: null, error: null };
    this.items = { lang: null, fetchedAt: 0, items: {} }; // id -> { name, short, price } of everything a quest asks to bring
    this.refreshing = null;
    this.itemsJob = null;
    this.svgJobs = new Map();
  }

  // ---- loading ----

  loadCached() {
    const defs = readJson(path.join(this.cacheDir, 'mapdefs.json')) || readJson(path.join(this.bundledDir, 'maps.fallback.json'));
    if (defs) this.setMapDefs(defs);
    const meta = readJson(path.join(this.cacheDir, 'meta.json'));
    if (meta) this.meta = Object.assign(this.meta, meta, { error: null });
    for (const mode of MODES) {
      const ds = readJson(path.join(this.cacheDir, 'dataset_' + mode + '.json'));
      if (ds && ds.version >= DATASET_OLDEST && ds.version <= DATASET_VERSION && this.meta.lang === this.lang) this.datasets[mode] = ds;
    }
    const items = readJson(path.join(this.cacheDir, 'items.json'));
    if (items && items.items && items.lang === this.lang) this.items = items;
    return this.hasData();
  }

  hasData() { return this.mapDefs.length > 0 && !!this.datasets.regular; }

  // A data set cached by an older version of the app: usable, but without the newer fields.
  outdated() {
    return MODES.some((mode) => this.datasets[mode] && this.datasets[mode].version < DATASET_VERSION);
  }

  isStale() {
    return !this.hasData() || !this.datasets.pve || this.outdated() || Date.now() - (this.meta.fetchedAt || 0) > MAX_AGE_MS;
  }

  setMapDefs(groups) {
    const defs = [];
    for (const g of groups || []) {
      for (const m of g.maps || []) {
        if (m.projection !== 'interactive' || !m.transform || !m.bounds) continue;
        if (!m.svgPath && !m.tilePath) continue;
        defs.push(Object.assign({}, m, { key: m.key || g.normalizedName, group: g.normalizedName }));
      }
    }
    if (defs.length) {
      if (!defs.some((d) => d.key === gridDefinition.key || d.altMaps?.includes(gridDefinition.key))) defs.push(gridDefinition);
      this.mapDefs = defs;
    }
  }

  async fetchJson(url) {
    const res = await this.fetch(url);
    if (!res.ok) throw new Error(res.status + ' ' + res.statusText + ' for ' + url);
    return res.json();
  }

  async fetchLang(pathPart, lang) {
    try {
      const j = await this.fetchJson(API + pathPart + '_' + lang);
      return (j && j.data) || {};
    } catch (e) {
      return null;
    }
  }

  refresh() {
    if (!this.refreshing) {
      this.refreshing = this.doRefresh().finally(() => { this.refreshing = null; });
    }
    return this.refreshing;
  }

  async fetchMode(mode, lang) {
    const [maps, tasks, traders, mapsEn, tasksEn, tradersEn] = await Promise.all([
      this.fetchJson(API + mode + '/maps'),
      this.fetchJson(API + mode + '/tasks'),
      this.fetchJson(API + mode + '/traders').catch(() => ({ data: {} })),
      this.fetchLang(mode + '/maps', 'en'),
      this.fetchLang(mode + '/tasks', 'en'),
      this.fetchLang(mode + '/traders', 'en'),
    ]);
    const [mapsLang, tasksLang, tradersLang] = lang === 'en' ? [] : await Promise.all([
      this.fetchLang(mode + '/maps', lang),
      this.fetchLang(mode + '/tasks', lang),
      this.fetchLang(mode + '/traders', lang),
    ]);
    if (!tasksEn && !tasksLang) throw new Error('Could not download quest names');
    const ds = buildDataset({
      maps: maps.data, tasks: tasks.data, traders: traders.data,
      mapsEn, tasksEn, tradersEn, mapsLang, tasksLang, tradersLang,
    });
    if (!Object.keys(ds.maps).length || !ds.tasks.length) throw new Error('Empty maps or quests for ' + mode);
    return ds;
  }

  async doRefresh() {
    this.emit('status', { loading: true });
    try {
      // map definitions: optional if we already have some (bundled copy or cache)
      try {
        const defs = await this.fetchJson(MAPDEFS_URL);
        this.setMapDefs(defs);
        writeFileAtomic(path.join(this.cacheDir, 'mapdefs.json'), JSON.stringify(defs));
      } catch (e) {
        if (!this.mapDefs.length) throw e;
      }

      const lang = this.lang;
      const fresh = {};
      let seasonError = null;
      for (const mode of MODES) {
        try {
          fresh[mode] = await this.fetchMode(mode, lang);
        } catch (e) {
          // A season can end without taking regular and PvE offline.
          if (mode !== 'pvp-season') throw e;
          seasonError = this.meta.lang === lang && this.datasets[mode] ? 'Seasonal data cached' : 'Season unavailable, using PvP';
        }
      }
      if (seasonError && this.meta.lang !== lang) {
        delete this.datasets['pvp-season'];
        fs.rmSync(path.join(this.cacheDir, 'dataset_pvp-season.json'), { force: true });
      }
      for (const mode of Object.keys(fresh)) {
        writeFileAtomic(path.join(this.cacheDir, 'dataset_' + mode + '.json'), JSON.stringify(fresh[mode]));
      }
      Object.assign(this.datasets, fresh);
      this.meta = { fetchedAt: Date.now(), lang, error: null, seasonError };
      writeFileAtomic(path.join(this.cacheDir, 'meta.json'), JSON.stringify(this.meta));
      this.emit('status', { loading: false });
      this.emit('updated');
      this.refreshItems();
      return true;
    } catch (e) {
      this.meta.error = String((e && e.message) || e);
      this.emit('status', { loading: false, error: this.meta.error });
      return false;
    }
  }

  // Names and prices of the things quests ask to bring. A large download, so it comes after the
  // maps and quests, at most once a day; without it the quest's own text still says what to bring.
  refreshItems() {
    if (!this.itemsJob) this.itemsJob = this.doRefreshItems().catch(() => false).finally(() => { this.itemsJob = null; });
    return this.itemsJob;
  }

  async doRefreshItems() {
    const wanted = new Set();
    for (const ds of Object.values(this.datasets)) for (const t of ds.tasks) for (const o of t.objectives) {
      const b = o.bring;
      if (b) for (const id of (b.items || []).concat((b.keys || []).flat(), b.gear || [])) wanted.add(id);
    }
    if (!wanted.size) return false;
    const have = this.items, lang = this.lang;
    if (have.lang === lang && Date.now() - have.fetchedAt < ITEMS_MAX_AGE_MS && Array.from(wanted).every((id) => id in have.items)) return true;
    const [raw, names, en] = await Promise.all([
      this.fetchJson(API + 'regular/items'),
      lang === 'en' ? null : this.fetchLang('regular/items', lang),
      this.fetchLang('regular/items', 'en'),
    ]);
    if (!names && !en) return false;
    const say = (key) => (names && names[key]) ?? (en && en[key]) ?? null;
    const all = (raw.data && raw.data.items) || {};
    const items = {};
    for (const id of wanted) {
      const it = all[id];
      items[id] = it ? { name: say(it.name), short: say(it.shortName), price: it.avg24hPrice > 0 ? it.avg24hPrice : null } : {};
    }
    this.items = { lang, fetchedAt: Date.now(), items };
    writeFileAtomic(path.join(this.cacheDir, 'items.json'), JSON.stringify(this.items));
    this.emit('items');
    return true;
  }

  // ---- lookups ----

  dataset(mode) { return this.datasets[dataMode(mode)] || this.datasets.regular || null; }

  def(key) { return this.mapDefs.find((d) => d.key === key) || null; }

  // Which map definition draws a given API map ("ground-zero-21" -> "ground-zero").
  keyForApiMap(apiMap) {
    if (!apiMap) return null;
    const n = apiMap.normalizedName;
    let d = this.mapDefs.find((x) => x.key === n);
    if (!d) d = this.mapDefs.find((x) => (x.altMaps || []).includes(n));
    if (!d) {
      d = this.mapDefs
        .filter((x) => n.startsWith(x.key + '-'))
        .sort((a, b) => b.key.length - a.key.length)[0];
    }
    return d ? d.key : null;
  }

  // API maps drawn by one definition, the one named exactly like it first.
  variants(mode, key) {
    const ds = this.dataset(mode);
    if (!ds) return [];
    const def = this.def(key);
    return Object.values(ds.maps)
      .filter((m) => this.keyForApiMap(m) === key)
      .sort((a, b) => (a.normalizedName === key ? -1 : 0) - (b.normalizedName === key ? -1 : 0))
      .map((m) => fillFactions(onMapOnly(m, def), ds));
  }

  // "maps/customs_preset.bundle" from the game log -> { key, apiMapId }
  resolveScene(scenePath) {
    const ds = this.dataset('regular');
    if (!ds || !scenePath) return null;
    const want = String(scenePath).toLowerCase();
    let hit = Object.values(ds.maps).find((m) => m.scenePath && m.scenePath.toLowerCase() === want);
    if (!hit) {
      // unknown bundle: compare loosely with the map ids ("woods_preset" ~ "Woods")
      const base = want.replace(/^maps\//, '').replace(/\.bundle$/, '').replace(/_preset$/, '').replace(/[^a-z0-9]/g, '');
      hit = Object.values(ds.maps).find((m) => {
        const id = String(m.nameId || '').toLowerCase().replace(/[^a-z0-9]/g, '');
        const nn = m.normalizedName.replace(/[^a-z0-9]/g, '');
        return id === base || nn === base;
      });
    }
    if (!hit) return null;
    const key = this.keyForApiMap(hit);
    return key ? { key, apiMapId: hit.id } : null;
  }

  // "bigmap" (Location: value in the game log) -> { key, apiMapId }
  resolveNameId(nameId) {
    const ds = this.dataset('regular');
    if (!ds || !nameId) return null;
    const hit = Object.values(ds.maps).find((m) => String(m.nameId).toLowerCase() === String(nameId).toLowerCase());
    if (!hit) return null;
    const key = this.keyForApiMap(hit);
    return key ? { key, apiMapId: hit.id } : null;
  }

  mapName(key) {
    const v = this.variants('regular', key)[0];
    if (v && v.name && !/ Name$/.test(v.name)) return v.name;
    return key.split('-').map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(' ');
  }

  mapList() {
    return this.mapDefs
      .map((d) => ({ key: d.key, name: this.mapName(d.key) }))
      .sort((a, b) => a.name.localeCompare(b.name));
  }

  // ---- map SVG ----

  svgFile(def) {
    const base = path.basename(new URL(def.svgPath).pathname);
    return path.join(this.cacheDir, 'svg', base);
  }

  async getSvg(def) {
    if (def === gridDefinition) return gridSvg();
    if (!def || !def.svgPath) return null;
    const file = this.svgFile(def);
    let stat = null;
    try { stat = fs.statSync(file); } catch (e) { /* not cached */ }
    if (stat && Date.now() - stat.mtimeMs < SVG_MAX_AGE_MS) return fs.readFileSync(file, 'utf8');
    if (!this.svgJobs.has(file)) {
      const job = (async () => {
        const res = await this.fetch(def.svgPath);
        if (!res.ok) throw new Error(res.status + ' for ' + def.svgPath);
        const text = await res.text();
        if (!/<svg[\s>]/i.test(text)) throw new Error('Not an SVG: ' + def.svgPath);
        writeFileAtomic(file, text);
        return text;
      })().finally(() => this.svgJobs.delete(file));
      this.svgJobs.set(file, job);
    }
    try {
      return await this.svgJobs.get(file);
    } catch (e) {
      return stat ? fs.readFileSync(file, 'utf8') : null; // a stale copy beats no map
    }
  }

  async prefetchSvgs() {
    for (const d of this.mapDefs) {
      if (d.svgPath) await this.getSvg(d).catch(() => null);
    }
  }

  // ---- what the renderer draws ----

  // The version of a map (day / night, level range) whose exits apply.
  mapVariant(key, mode, apiMapId) {
    const variants = this.variants(mode, key);
    return variants.find((v) => v.id === apiMapId && (v.extracts.length || v.transits.length))
      || variants.find((v) => v.extracts.length) || variants[0] || null;
  }

  async mapBundle(key, mode, apiMapId, exitRules) {
    const def = this.def(key);
    if (!def) return null;
    const chosen = this.mapVariant(key, mode, apiMapId);
    const ds = this.dataset(mode);
    // Variants without their own exits can share another exit set. Their
    // bosses and starts still come from the actual variant (e.g. Dark Lab).
    const variant = ds?.maps[apiMapId];
    const source = variant && this.keyForApiMap(variant) === key ? variant : chosen;
    const fallback = this.bossFallback[dataMode(mode) === 'regular' ? 'maps' : dataMode(mode)];
    const rolls = source?.bosses ?? fallback?.[String(source?.nameId).toLowerCase()];
    const svg = await this.getSvg(def);
    return {
      key,
      name: this.mapName(key),
      bosses: placesForRolls(rolls),
      spawns: source ? mapSpawns(source.spawns, exitRules?.forMap(source.nameId)) : [],
      def: {
        key: def.key,
        grid: def === gridDefinition,
        transform: def.transform,
        coordinateRotation: def.coordinateRotation || 0,
        bounds: def.bounds,
        svgBounds: def.svgBounds || null,
        svgLayer: def.svgLayer || null,
        heightRange: def.heightRange || null,
        layerLabel: def.layerLabel || null,
        tilePath: def.tilePath || null,
        tileSize: def.tileSize || 256,
        minZoom: def.minZoom || 0,
        maxZoom: def.maxZoom || 5,
        hasSvg: !!svg,
        layers: (def.layers || []).map((l) => ({
          name: l.name, svgLayer: l.svgLayer || null, tilePath: l.tilePath || null, extents: l.extents || null,
        })),
        labels: (def.labels || []).filter((l) => l.position && l.text).map((l) => ({
          x: l.position[0], z: l.position[1], text: l.text, top: l.top, bottom: l.bottom,
        })),
      },
      svg,
      extracts: chosen ? chosen.extracts : [],
      transits: chosen
        ? chosen.transits.map((t) => Object.assign({}, t, { targetName: ds && ds.maps[t.target] ? ds.maps[t.target].name : '' }))
        : [],
    };
  }

  // Every task, lightly, for the quest picker.
  questIndex(mode) {
    const ds = this.dataset(mode);
    if (!ds) return [];
    const keyOf = {};
    for (const m of Object.values(ds.maps)) keyOf[m.id] = this.keyForApiMap(m);
    return ds.tasks.map((t) => {
      const keys = new Set();
      if (t.map && keyOf[t.map]) keys.add(keyOf[t.map]);
      for (const o of t.objectives) for (const id of o.maps) if (keyOf[id]) keys.add(keyOf[id]);
      return { id: t.id, name: t.name, trader: t.trader, level: t.level, kappa: t.kappa, lightkeeper: t.lightkeeper, faction: t.faction, maps: Array.from(keys) };
    });
  }

  // Tasks with something to do on one map, objectives resolved to points on that map.
  mapQuests(mode, key, manualTimes) {
    const ds = this.dataset(mode);
    if (!ds) return [];
    const ids = new Set(this.variants(mode, key).map((v) => v.id));
    if (!ids.size) return [];
    const out = [];
    for (const t of ds.tasks) {
      const objectives = [];
      for (const o of t.objectives) {
        const zones = (o.zones || []).filter((z) => ids.has(z.map));
        const locPts = [];
        for (const l of o.locs || []) if (ids.has(l.map)) for (const p of l.pts) locPts.push({ x: p[0], y: p[1], z: p[2] });
        const onMap = o.maps.some((id) => ids.has(id));
        if (!zones.length && !locPts.length && !onMap) continue;

        const points = [];
        const seen = new Set();
        for (const z of zones) {
          const k = Math.round(z.x) + ':' + Math.round(z.y) + ':' + Math.round(z.z);
          if (seen.has(k)) continue; // the same zone listed for both versions of a map
          seen.add(k);
          points.push({ x: z.x, y: z.y, z: z.z, outline: z.outline, top: z.top, bottom: z.bottom });
        }
        for (const c of clusterPoints(locPts, ITEM_CLUSTER_M)) {
          const k = Math.round(c.x) + ':' + Math.round(c.y) + ':' + Math.round(c.z);
          if (seen.has(k)) continue;
          seen.add(k);
          points.push(c);
        }
        const timed = ['mark', 'plantItem', 'plantQuestItem'].includes(o.type);
        const seconds = timed && (o.plantTime || this.plantTimes[o.id]);
        objectives.push({
          id: o.id, type: o.type, text: o.text, optional: o.optional, count: o.count,
          plantTime: timed ? seconds || manualTimes?.[o.id] : undefined,
          editableTime: timed && !seconds && points.length > 0,
          bring: o.bring, qid: o.qid, item: o.item, exit: o.exit, exitKey: o.exitKey,
          // "any of these places" (item spawns) vs "all of these places"
          anyOf: !zones.length && locPts.length > 0,
          points,
        });
      }
      if (objectives.length) {
        out.push({
          id: t.id, name: t.name, trader: t.trader, level: t.level, wiki: t.wiki,
          // what the task pays (0 / empty with a data set cached before these were kept)
          xp: t.xp || 0, rep: t.rep || [], repOwn: t.repOwn || 0,
          objectives,
        });
      }
    }
    return out;
  }

  // The maps as the app keys them, each with the API maps it draws: what planMaps works on.
  planInput(mode) {
    const ds = this.dataset(mode);
    if (!ds) return null;
    const maps = this.mapDefs
      .map((d) => ({ key: d.key, name: this.mapName(d.key), ids: this.variants(mode, d.key).map((v) => v.id) }))
      .filter((m) => m.ids.length);
    return { tasks: ds.tasks, maps };
  }

  // Which map to play next: one entry per map with open work, best first (see plan.js).
  //   activeIds: quests in progress; doneObjectiveIds: requirements already ticked off
  //   opts: { trader, onlyRep } as in planMaps
  planFor(mode, activeIds, doneObjectiveIds, opts) {
    const input = this.planInput(mode);
    if (!input) return [];
    return planMaps(Object.assign(input, { active: activeIds, done: doneObjectiveIds }, opts || {}));
  }

  // The traders with open work, for a trader filter (see plan.js).
  planTraders(mode, activeIds, doneObjectiveIds) {
    const input = this.planInput(mode);
    if (!input) return [];
    return planTraders(Object.assign(input, { active: activeIds, done: doneObjectiveIds }));
  }

  restartableIds() {
    const ds = this.dataset('regular');
    return new Set(ds ? ds.tasks.filter((t) => t.restartable).map((t) => t.id) : []);
  }

  // quest id -> ids of the quests that must be completed before it can be accepted
  prerequisites() {
    const ds = this.dataset('regular');
    const out = new Map();
    if (ds) for (const t of ds.tasks) if (t.needs && t.needs.length) out.set(t.id, t.needs);
    return out;
  }

  knownTaskIds(mode) {
    const ds = this.dataset(mode);
    return new Set(ds ? ds.tasks.map((t) => t.id) : []);
  }
}

module.exports = { DataStore, buildDataset, clusterPoints, onMapOnly, fillFactions, mapSpawns, dataMode, MODES, DATASET_VERSION, DATASET_OLDEST };
