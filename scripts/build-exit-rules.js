'use strict';
// Builds data/exit-rules.json: for every map, where PMCs can spawn (grouped by the game's
// "infiltration" side) and which exits each side is allowed to use.
//
//   node scripts/build-exit-rules.js              downloads the per-map base files and rebuilds
//   node scripts/build-exit-rules.js <folder>     rebuilds from <map>.json files and optional maps.json
//
// Sources: SPT location base files (sides and exit rules) and tarkov.dev (updated spawn positions).
const fs = require('fs');
const path = require('path');

const REPO = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/main/Libraries/SPTarkov.Server.Assets/SPT_Data/database/locations/';
const MAPS = 'https://json.tarkov.dev/regular/maps';
const LOCATIONS = ['bigmap', 'factory4_day', 'factory4_night', 'interchange', 'laboratory', 'labyrinth', 'lighthouse',
  'rezervbase', 'sandbox', 'sandbox_high', 'shoreline', 'tarkovstreets', 'woods'];

// Exits the live game has renamed since the base files were written: new name -> old name.
// Only exits that are unmistakably the same place are listed; anything unknown is always shown.
const RENAMED = {
  bigmap: {
    ex_customs_pmc_crossroads: 'Crossroads',
    ex_customs_pmc_trailerpark: 'Trailer Park',
    ex_customs_pmc_zb1011: 'ZB-1011',
    ex_customs_pmc_gasstation: 'Old Gas Station',
    ex_customs_pmc_auto: 'Dorms V-Ex',
    ex_customs_pmc_zb1013: 'EXFIL_ZB013',
    ex_customs_pmc_flare: 'customs_sniper_exit',
    ex_customs_coop_boiler: 'Custom_scav_pmc',
  },
  interchange: {
    ex_interchange_pmc_railway: 'NW Exfil',
    ex_interchange_pmc_emercom: 'SE Exfil',
    ex_interchange_pmc_auto: 'PP Exfil',
    ex_interchange_pmc_saferoom: 'Saferoom Exfil',
    ex_interchange_coop_basement: 'Interchange Cooperation',
  },
};

// What an exit asks for, in the words the minimap uses.
const NEEDS = { TransferItem: 'paid', ScavCooperation: 'coop', WorldEvent: 'switch', Empty: 'nopack', Train: 'train', Reference: 'gear' };

const norm = (s) => String(s || '').trim().toLowerCase();
const r1 = (n) => Math.round(n * 10) / 10;

// Maps where the live game lists the same exits on every spawn side, although the location files
// tie them to one. Ground Zero: a PMC raid on 26 Dec 2026 (game 1.4.0.0.49581) that spawned on the
// west side listed Emercom Checkpoint (east in the files) next to Nakatani Basement Stairs.
const ONE_LIST = ['sandbox', 'sandbox_high'];

// The API's zoneName is the spawn point Id, not the infiltration side. Join by that id
// within one map only. Keep the original layout intact if ids have changed (Shoreline)
// or only some match (Lighthouse). Never assign a new id to a side by proximity.
function updatedPositions(points, map) {
  const positions = new Map();
  for (const p of (map && map.spawns) || []) {
    if (!(p.categories || []).some((c) => /^player$/i.test(c)) || !(p.sides || []).some((s) => /^(pmc|usec|bear|all)$/i.test(s))) continue;
    if (!p.zoneName || !p.position || !Number.isFinite(p.position.x) || !Number.isFinite(p.position.z)) continue;
    if (positions.has(p.zoneName)) return null;
    positions.set(p.zoneName, p.position);
  }
  if (!points.every((s) => positions.has(s.Id))) return null;
  for (const s of points) {
    const p = positions.get(s.Id);
    if (points.some((other) => s.Infiltration !== other.Infiltration && Math.hypot(p.x - other.Position.x, p.z - other.Position.z) <= 12)) return null;
  }
  return positions;
}

function build(files, apiMaps) {
  const maps = {};
  for (const [loc, j] of Object.entries(files)) {
    const zones = {};
    const points = (j.SpawnPointParams || []).filter((s) => {
      const player = (s.Categories || []).some((c) => /^player$/i.test(c));
      const pmc = (s.Sides || []).some((x) => /^(pmc|usec|bear|all)$/i.test(x));
      return player && pmc && String(s.Infiltration || '').trim() && s.Position;
    });
    const current = Object.values(apiMaps || {}).find((m) => norm(m.nameId) === norm(j.Id || loc));
    const updated = updatedPositions(points, current);
    for (const s of points) {
      const name = String(s.Infiltration || '').trim();
      const p = updated ? updated.get(s.Id) : s.Position;
      (zones[name] = zones[name] || []).push([r1(p.x), r1(p.z)]);
    }
    const zoneNames = Object.keys(zones);
    const exits = {};
    const add = (key, e) => {
      const entry = String(e.EntryPoints || '').split(',').map((x) => x.trim()).filter((x) => zones[x]);
      if (!entry.length) return;
      const rule = { entry: Array.from(new Set(entry)) };
      if (rule.entry.length === zoneNames.length) delete rule.entry; // every side may use it
      if (typeof e.Chance === 'number' && e.Chance < 100) rule.chance = e.Chance;
      if (NEEDS[e.PassageRequirement]) rule.needs = NEEDS[e.PassageRequirement];
      if (rule.needs === 'paid' && e.Count > 0) rule.cost = e.Count;
      exits[norm(key)] = rule;
    };
    for (const e of j.exits || []) add(e.Name, e);
    for (const [now, old] of Object.entries(RENAMED[loc] || {})) {
      const e = (j.exits || []).find((x) => norm(x.Name) === norm(old));
      if (e) add(now, e);
    }
    if (ONE_LIST.includes(norm(j.Id || loc))) for (const rule of Object.values(exits)) delete rule.entry;
    if (zoneNames.length) maps[norm(j.Id || loc)] = { zones, exits };
  }
  const source = 'sp-tarkov/server-csharp location base files' + (apiMaps ? ' and matching json.tarkov.dev PMC spawn positions' : '');
  return { source, built: new Date().toISOString().slice(0, 10), maps };
}

async function main() {
  const dir = process.argv[2];
  const files = {};
  for (const loc of LOCATIONS) {
    if (dir) files[loc] = JSON.parse(fs.readFileSync(path.join(dir, loc + '.json'), 'utf8'));
    else {
      const res = await fetch(REPO + loc + '/base.json');
      if (!res.ok) throw new Error(loc + ': HTTP ' + res.status);
      files[loc] = await res.json();
    }
  }
  let apiMaps;
  if (dir) {
    const file = path.join(dir, 'maps.json');
    if (fs.existsSync(file)) apiMaps = JSON.parse(fs.readFileSync(file, 'utf8')).data.maps;
  } else {
    const res = await fetch(MAPS);
    if (!res.ok) throw new Error('maps: HTTP ' + res.status);
    apiMaps = (await res.json()).data.maps;
  }
  const out = build(files, apiMaps);
  const file = path.join(__dirname, '..', 'data', 'exit-rules.json');
  fs.writeFileSync(file, JSON.stringify(out));
  for (const [id, m] of Object.entries(out.maps)) {
    const sides = Object.entries(m.zones).map(([n, p]) => n + ' (' + p.length + ')').join(', ');
    const limited = Object.values(m.exits).filter((e) => e.entry).length;
    console.log(id.padEnd(16) + 'sides: ' + sides + ' | exits with rules: ' + Object.keys(m.exits).length + ', side-limited: ' + limited);
  }
  console.log('wrote ' + file + ' (' + fs.statSync(file).size + ' bytes)');
}

if (require.main === module) main().catch((e) => { console.error(e.message); process.exit(1); });
module.exports = { build };
