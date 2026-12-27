'use strict';
// Builds data/exit-rules.json: for every map, where PMCs can spawn (grouped by the game's
// "infiltration" side) and which exits each side is allowed to use.
//
//   node scripts/build-exit-rules.js              downloads the per-map base files and rebuilds
//   node scripts/build-exit-rules.js <folder>     rebuilds from already downloaded <map>.json files
//
// Source: the location "base" files of the open SPT server project (public game data dump).
const fs = require('fs');
const path = require('path');

const REPO = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/main/Libraries/SPTarkov.Server.Assets/SPT_Data/database/locations/';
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

function build(files) {
  const maps = {};
  for (const [loc, j] of Object.entries(files)) {
    const zones = {};
    for (const s of j.SpawnPointParams || []) {
      const player = (s.Categories || []).some((c) => /^player$/i.test(c));
      const pmc = (s.Sides || []).some((x) => /pmc|usec|bear|all/i.test(x));
      const name = String(s.Infiltration || '').trim();
      if (!player || !pmc || !name || !s.Position) continue;
      (zones[name] = zones[name] || []).push([r1(s.Position.x), r1(s.Position.z)]);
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
  return { source: 'sp-tarkov/server-csharp location base files', built: new Date().toISOString().slice(0, 10), maps };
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
  const out = build(files);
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
