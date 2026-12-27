'use strict';
// Builds data/boss-spawns.json: for every map, the places where a boss (or a boss-like group:
// cultists, raiders, rogues) can be standing when it is in the raid.
//
//   node scripts/build-boss-spawns.js              downloads the per-map base files and rebuilds
//   node scripts/build-boss-spawns.js <folder>     rebuilds from already downloaded <map>.json files
//
// Source: the location "base" files of the open SPT server project (public game data dump), the
// same files data/exit-rules.json is built from. A base file lists, per boss, the bot zones it may
// appear in ("BossLocationSpawn") and, per zone, the spawn points ("SpawnPointParams"); the points
// marked for bosses are the ones used here. The file is a dump of an older game version than the
// one being played: chances and places are what the game had then.
//
// One entry of the output is one roll of the game: { boss, chance, places }. With `chance` percent
// the boss is in the raid, at ONE of the places (a boss with several zones is put into one of
// them). Groups that the game rolls zone by zone (rogues, raiders) get one entry per zone.
const fs = require('fs');
const path = require('path');

const REPO = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/main/Libraries/SPTarkov.Server.Assets/SPT_Data/database/locations/';
const LOCATIONS = ['bigmap', 'factory4_day', 'factory4_night', 'interchange', 'laboratory', 'labyrinth', 'lighthouse',
  'rezervbase', 'sandbox', 'sandbox_high', 'shoreline', 'tarkovstreets', 'woods'];

// The game's name for a boss -> the name players use. Only these are kept.
const NAMES = {
  bossBully: 'Reshala',
  bossKilla: 'Killa',
  bossKojaniy: 'Shturman',
  bossSanitar: 'Sanitar',
  bossTagilla: 'Tagilla',
  bossTagillaAgro: 'Tagilla',
  bossGluhar: 'Glukhar',
  bossKnight: 'The Goons',
  bossZryachiy: 'Zryachiy',
  bossBoar: 'Kaban',
  bossKolontay: 'Kollontay',
  sectantPriest: 'Cultists',
  pmcBot: 'Raiders',
  exUsec: 'Rogues',
};
// Left out on purpose:
//   pmcBEAR, pmcUSEC          computer-played PMCs of the PvE mode, not bosses
//   gifter, arenaFighterEvent, crazyAssaultEvent, peacemaker   event characters (Santa, event squads)
//   bossPartisan, bossKillaAgro   appear on a trigger, anywhere: the files give them no place
//   bossBoarSniper, tagillaHelperAgro   a boss's helpers, not the boss
// and any entry with a chance of 0 or that the files give no spawn point for.

const CLUSTER_M = 25;      // spawn points of one zone this close together are one place
const MAX_PER_ZONE = 8;    // a zone that still gives more places than this is "anywhere in a wide
const CLUSTER_MAX_M = 120; //   area": its points are merged further, up to this distance
const norm = (s) => String(s || '').trim().toLowerCase();
const r1 = (n) => Math.round(n * 10) / 10;

function clusterAt(points, dist) {
  const groups = [];
  for (const p of points) {
    const g = groups.find((o) => Math.hypot(o.x / o.n - p.x, o.z / o.n - p.z) <= dist);
    if (g) { g.x += p.x; g.y += p.y; g.z += p.z; g.n++; g.pts.push(p); } else groups.push({ x: p.x, y: p.y, z: p.z, n: 1, pts: [p] });
  }
  return groups;
}

// The places of one zone: [{ x, z, y, zone, spread }]. spread: how far (metres) the spawn points
// merged into the place lie from its middle, when that is more than a few metres.
function cluster(points, zone) {
  let dist = CLUSTER_M;
  let groups = clusterAt(points, dist);
  while (groups.length > MAX_PER_ZONE && dist < CLUSTER_MAX_M) {
    dist = Math.min(CLUSTER_MAX_M, dist * 1.5);
    groups = clusterAt(points, dist);
  }
  return groups.map((g) => {
    const x = g.x / g.n, z = g.z / g.n;
    const spread = Math.round(Math.max(...g.pts.map((p) => Math.hypot(p.x - x, p.z - z))));
    const place = { x: r1(x), z: r1(z), y: r1(g.y / g.n), zone };
    if (spread >= 5) place.spread = spread;
    return place;
  });
}

function build(files) {
  const maps = {};
  const dropped = {};
  for (const [loc, j] of Object.entries(files)) {
    const byZone = {};
    for (const s of j.SpawnPointParams || []) {
      if (!s.Position) continue;
      const cats = s.Categories || [];
      const zone = String(s.BotZoneName || '').trim();
      const z = byZone[zone] || (byZone[zone] = { boss: [], bot: [] });
      const p = { x: s.Position.x, y: s.Position.y, z: s.Position.z };
      if (cats.some((c) => /^boss$/i.test(c))) z.boss.push(p);
      else if (cats.some((c) => /^bot/i.test(c))) z.bot.push(p);
    }
    // the points of a zone a boss can stand on: the ones marked for bosses, else its other bot points
    const pointsOf = (zone) => {
      const z = byZone[zone];
      return z ? (z.boss.length ? z.boss : z.bot) : [];
    };

    const rolls = new Map(); // boss + zones -> entry (the same roll listed twice counts once)
    for (const b of j.BossLocationSpawn || []) {
      const name = NAMES[b.BossName];
      const mode = Array.isArray(b.SpawnMode) ? b.SpawnMode.map(norm) : null;
      const chance = +b.BossChance || 0;
      const trigger = !!String(b.TriggerName || '').trim();
      const drop = (why) => { (dropped[b.BossName] = dropped[b.BossName] || {})[why] = ((dropped[b.BossName] || {})[why] || 0) + 1; };
      if (!name) { drop('not on the list'); continue; }
      if (mode && !mode.includes('regular')) { drop('not in the regular game'); continue; }
      if (!(chance > 0)) { drop('chance 0'); continue; }
      let zones = Array.from(new Set(String(b.BossZone || '').split(',').map((z) => z.trim()).filter(Boolean)));
      if (!zones.length) {
        if (trigger) { drop('no place (appears on a trigger)'); continue; }
        zones = ['']; // no zone named: the points that carry no zone name
      }
      const places = [];
      for (const zone of zones) for (const p of cluster(pointsOf(zone), zone)) places.push(p);
      if (!places.length) { drop('no spawn point in the files'); continue; }
      const key = name + '|' + zones.slice().sort().join(',');
      const time = +b.Time > 0 ? +b.Time : 0;
      const had = rolls.get(key);
      if (!had) rolls.set(key, { boss: name, chance, places, trigger, after: time });
      else if (had.trigger && !trigger) {
        // a roll that needs no trigger tells more than one that does
        Object.assign(had, { chance, trigger: false, after: time });
      } else if (had.trigger === trigger) {
        // several rolls of the same kind for the same boss in the same zones (waves of raiders):
        // the best chance and the earliest time
        had.chance = Math.max(had.chance, chance);
        had.after = Math.min(had.after, time);
      }
    }
    const list = Array.from(rolls.values()).map((e) => {
      const out = { boss: e.boss, chance: e.chance, places: e.places };
      if (e.trigger) out.trigger = true;      // only after a player sets something off (alarm, lever)
      if (e.after > 0) out.after = e.after;   // seconds into the raid before it can appear
      return out;
    });
    maps[norm(j.Id || loc)] = list;
  }
  return { out: { source: 'sp-tarkov/server-csharp location base files', built: new Date().toISOString().slice(0, 10), maps }, dropped };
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
  const { out, dropped } = build(files);
  const file = path.join(__dirname, '..', 'data', 'boss-spawns.json');
  fs.writeFileSync(file, JSON.stringify(out));
  for (const [id, list] of Object.entries(out.maps)) {
    const text = list.map((e) => e.boss + ' ' + e.chance + '% (' + e.places.length + (e.trigger ? ', trigger' : '') + (e.after ? ', after ' + e.after + ' s' : '') + ')').join(', ');
    console.log(id.padEnd(16) + (text || '-'));
  }
  console.log('left out: ' + Object.entries(dropped).map(([n, why]) => n + ' [' + Object.entries(why).map(([w, c]) => w + ' x' + c).join('; ') + ']').join(', '));
  console.log('wrote ' + file + ' (' + fs.statSync(file).size + ' bytes)');
}

if (require.main === module) main().catch((e) => { console.error(e.message); process.exit(1); });
module.exports = { build, cluster, NAMES };
