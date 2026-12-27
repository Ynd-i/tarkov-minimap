'use strict';
// Rebuild the offline map markers from the same feeds as the app.
// Pass a directory with <mode>-maps.json files for an offline build.
// The legacy SPT converter below can still be used with old location dumps.
const fs = require('fs');
const path = require('path');

const { cluster, NAMES, apiBosses } = require('../src/bosses');
const { MODES } = require('../src/data');
const norm = (s) => String(s || '').trim().toLowerCase();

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
  const out = { source: 'json.tarkov.dev maps', built: new Date().toISOString().slice(0, 10) };
  for (const mode of MODES) {
    let source;
    if (dir) source = JSON.parse(fs.readFileSync(path.join(dir, mode + '-maps.json'), 'utf8'));
    else {
      const res = await fetch('https://json.tarkov.dev/' + mode + '/maps');
      if (!res.ok) throw new Error(mode + ': HTTP ' + res.status);
      source = await res.json();
    }
    const maps = {};
    for (const m of Object.values(source.data.maps)) maps[norm(m.nameId)] = apiBosses(m);
    if (!Object.values(maps).some((rolls) => rolls && rolls.length)) throw new Error('Empty boss data for ' + mode);
    out[mode === 'regular' ? 'maps' : mode] = maps;
  }
  const file = path.join(__dirname, '..', 'data', 'boss-spawns.json');
  fs.writeFileSync(file, JSON.stringify(out));
  for (const [id, list] of Object.entries(out.maps)) {
    const text = list.map((e) => e.boss + ' ' + e.chance + '% (' + e.places.length + (e.trigger ? ', trigger' : '') + (e.after ? ', after ' + e.after + ' s' : '') + ')').join(', ');
    console.log(id.padEnd(16) + (text || '-'));
  }
  console.log('wrote ' + file + ' (' + fs.statSync(file).size + ' bytes)');
}

if (require.main === module) main().catch((e) => { console.error(e.message); process.exit(1); });
module.exports = { build, cluster, NAMES };
