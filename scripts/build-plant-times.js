'use strict';
// Builds data/plant-times.json: how many seconds the game needs for every "plant an item",
// "place a marker" and "stash an item" quest requirement.
//
//   node scripts/build-plant-times.js            downloads the quest file and rebuilds
//   node scripts/build-plant-times.js <file>     rebuilds from an already downloaded quests.json
//
// Source: the quest file of the open SPT server project (public game data dump). The ids are the
// game's own requirement ids, the same ones the tarkov.dev quest data uses.
const fs = require('fs');
const path = require('path');

const URL = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/main/Libraries/SPTarkov.Server.Assets/SPT_Data/database/templates/quests.json';

function build(quests) {
  const times = {};
  for (const quest of Object.values(quests)) {
    for (const c of (quest.conditions && quest.conditions.AvailableForFinish) || []) {
      if (c && c.id && c.plantTime > 0) times[c.id] = c.plantTime;
    }
  }
  return { source: 'sp-tarkov/server-csharp quests.json', built: new Date().toISOString().slice(0, 10), times };
}

async function main() {
  let quests;
  if (process.argv[2]) quests = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
  else {
    const res = await fetch(URL);
    if (!res.ok) throw new Error('HTTP ' + res.status);
    quests = await res.json();
  }
  const out = build(quests);
  const file = path.join(__dirname, '..', 'data', 'plant-times.json');
  fs.writeFileSync(file, JSON.stringify(out));
  console.log('wrote ' + file + ': ' + Object.keys(out.times).length + ' requirements (' + fs.statSync(file).size + ' bytes)');
}

if (require.main === module) main().catch((e) => { console.error(e.message); process.exit(1); });
module.exports = { build };
