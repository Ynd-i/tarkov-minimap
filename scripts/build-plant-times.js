'use strict';
// Builds data/plant-times.json: how many seconds the game needs for every "plant an item",
// "place a marker" and "stash an item" quest requirement.
//
//   node scripts/build-plant-times.js            downloads the quest file and rebuilds
//   node scripts/build-plant-times.js <quests.json> <pvp_ref_quests.json>    offline
//
// Source: the quest file of the open SPT server project (public game data dump). The ids are the
// game's own requirement ids, the same ones the tarkov.dev quest data uses.
const fs = require('fs');
const path = require('path');

const URL = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/main/Libraries/SPTarkov.Server.Assets/SPT_Data/database/templates/quests.json';
const REF = 'https://raw.githubusercontent.com/the-hideout/tarkov-data-manager/main/src/tarkov-data-manager/data/pvp_ref_quests.json';

function build(quests, ref) {
  const times = {};
  for (const quest of [...Object.values(quests), ...Object.values(ref || {})]) {
    for (const c of (quest.conditions && quest.conditions.AvailableForFinish) || []) {
      if (c && c.id && Number.isFinite(c.plantTime) && c.plantTime > 0) times[c.id] = c.plantTime;
    }
  }
  const source = 'sp-tarkov/server-csharp quests.json' + (ref ? ' and the-hideout/tarkov-data-manager pvp_ref_quests.json' : '');
  return { source, built: new Date().toISOString().slice(0, 10), times };
}

async function main() {
  async function load(url, file) {
    if (file) return JSON.parse(fs.readFileSync(file, 'utf8'));
    const res = await fetch(url);
    if (!res.ok) throw new Error('HTTP ' + res.status);
    return res.json();
  }
  if (process.argv[2] && !process.argv[3]) throw new Error('Offline build requires both quests.json and pvp_ref_quests.json');
  const out = build(await load(URL, process.argv[2]), await load(REF, process.argv[3]));
  const file = path.join(__dirname, '..', 'data', 'plant-times.json');
  fs.writeFileSync(file, JSON.stringify(out));
  console.log('wrote ' + file + ': ' + Object.keys(out.times).length + ' requirements (' + fs.statSync(file).size + ' bytes)');
}

if (require.main === module) main().catch((e) => { console.error(e.message); process.exit(1); });
module.exports = { build };
