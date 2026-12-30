'use strict';

const fs = require('node:fs');
const path = require('node:path');

const revision = 'fe74b07c6361e2c6d1532dc21ba1c3b981d88d93';
const database = 'https://raw.githubusercontent.com/sp-tarkov/server-csharp/' + revision +
  '/Libraries/SPTarkov.Server.Assets/SPT_Data/database/';
const cache = path.resolve(__dirname, '../../dist/lab/spt.json');
const validSpawnId = id => typeof id === 'string' && /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(id) &&
  id !== '00000000-0000-0000-0000-000000000000';

const maps = {
  bigmap: 'customs', factory4_day: 'factory', factory4_night: 'factory', interchange: 'interchange',
  laboratory: 'the-lab', labyrinth: 'the-labyrinth', lighthouse: 'lighthouse', rezervbase: 'reserve',
  sandbox: 'ground-zero', sandbox_high: 'ground-zero', shoreline: 'shoreline',
  tarkovstreets: 'streets-of-tarkov', terminal: 'terminal', woods: 'woods',
};

function normalize(id, { Enabled, Scene, SpawnPointParams }) {
  if (!Array.isArray(SpawnPointParams)) throw new Error('Missing SpawnPointParams in ' + id);
  const spawns = [];
  // Count before filtering. A core with omitted bot-only or co-op members
  // cannot be certified complete from a Player-only dataset.
  const coreSizes = new Map();
  let completeCores = true;
  for (const point of SpawnPointParams) {
    const core = point?.CorePointId;
    if (!Number.isSafeInteger(core) || core < 0) completeCores = false;
    else if (core > 0) coreSizes.set(core, (coreSizes.get(core) || 0) + 1);
  }
  for (const point of SpawnPointParams) {
    if (!Array.isArray(point?.Categories)) throw new Error('Invalid spawn categories in ' + id);
    if (!point.Categories.includes('Player')) continue;
    const { x, y, z } = point.Position || {};
    const spawn = { x, y, z, yaw: point.Rotation };
    if (validSpawnId(point.Id)) spawn.spawnId = point.Id.toLowerCase();
    // A core groups records within one build. Its numeric ID is not a
    // persistent identity. Retain every member, including non-Scavs.
    if (Number.isSafeInteger(point.CorePointId) && point.CorePointId >= 0) spawn.core = point.CorePointId;
    // Keep even incomplete members of a named zone. A partial set must
    // not look like a complete match against the installed scene.
    const named = typeof point.BotZoneName === 'string' && point.BotZoneName.trim();
    const unnamed = point.BotZoneName === '' && point.Infiltration === '' && spawn.core > 0;
    if (unnamed && completeCores) spawn.coreSize = coreSizes.get(spawn.core);
    if (named || unnamed) {
      spawn.zoneName = point.BotZoneName;
      const { _parent, _props } = point.ColliderParams || {};
      const center = _props?.Center, radius = _props?.Radius, delay = point.DelayToCanSpawnSec;
      if (Array.isArray(point.Sides) && point.Sides.length === 1 && point.Sides[0] === 'Savage' &&
          _parent === 'SpawnSphereParams' && center?.x === 0 && center.y === 0 && center.z === 0 &&
          Number.isFinite(radius) && radius > 0 && Number.isFinite(delay) && delay >= 0) {
        spawn.scav = { radius, delay, categories: point.Categories };
      }
    }
    spawns.push(spawn);
  }
  return { id, map: maps[id], enabled: Enabled, scene: Scene?.path, spawns };
}

function validate(data) {
  const { source, stamina, locations } = data;
  if (source !== 'local' && source !== revision) throw new Error('Unknown SPT source. Rebuild the cache.');
  const { capacity, drain, restore, lower } = stamina || {};
  if (![capacity, drain, restore, lower].every(v => Number.isFinite(v) && v > 0) || lower > 1) {
    throw new Error('Invalid SPT stamina settings');
  }
  const ids = Object.keys(maps);
  if (!Array.isArray(locations) || locations.length !== ids.length) throw new Error('Incomplete SPT location list');
  for (const [i, id] of ids.entries()) {
    const row = locations[i];
    if (row?.id !== id || row.map !== maps[id] || typeof row.enabled !== 'boolean' ||
        typeof row.scene !== 'string' || !Array.isArray(row.spawns)) throw new Error('Invalid SPT location ' + id);
    for (const [index, p] of row.spawns.entries()) {
      if (!p || ![p.x, p.y, p.z, p.yaw].every(Number.isFinite) ||
          (p.spawnId != null && !validSpawnId(p.spawnId))) {
        throw new Error('Invalid player spawn in ' + id + ' at index ' + index);
      }
    }
  }
  return data;
}

function readData(file = cache) {
  if (!fs.existsSync(file)) throw new Error('No SPT data. Run node scripts/lab/spt-data.js --fetch first.');
  return validate(JSON.parse(fs.readFileSync(file, 'utf8')));
}

async function importData(input, file = cache) {
  const download = input === '--fetch';
  async function load(name) {
    if (!download) return JSON.parse(fs.readFileSync(path.join(input, name), 'utf8'));
    const res = await fetch(database + name, { signal: AbortSignal.timeout(30000) });
    if (!res.ok) throw new Error('Could not fetch ' + name + ' (HTTP ' + res.status + ')');
    return res.json();
  }

  const globals = await load('globals.json');
  const s = globals.config?.Stamina || {};
  const stamina = { capacity: s.Capacity, drain: s.SprintDrainRate, restore: s.BaseRestorationRate,
    lower: s.SprintSensitivityLowerLimit };
  const locations = await Promise.all(Object.keys(maps).map(async id =>
    normalize(id, await load('locations/' + id + '/base.json'))));
  const data = validate({ source: download ? revision : 'local', stamina, locations });

  fs.mkdirSync(path.dirname(file), { recursive: true });
  const dir = fs.mkdtempSync(file + '.');
  try {
    const temp = path.join(dir, 'spt.json');
    fs.writeFileSync(temp, JSON.stringify(data));
    fs.renameSync(temp, file);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
  return data;
}

if (require.main === module) {
  const args = process.argv.slice(2);
  if (args.length !== 1 || !args[0] || (args[0].startsWith('-') && args[0] !== '--fetch')) {
    console.error('Usage: node scripts/lab/spt-data.js <database-folder | --fetch>');
    process.exitCode = 1;
  } else importData(args[0]).then(({ locations }) => {
    const count = locations.reduce((n, l) => n + l.spawns.length, 0);
    console.log(count, 'player spawn records across', locations.length, 'SPT locations saved to', cache);
  }).catch(e => { console.error(e.message); process.exitCode = 1; });
}

module.exports = { readData, importData, validSpawnId, normalize };
