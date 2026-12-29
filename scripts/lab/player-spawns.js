'use strict';

// From the repo root, after npm run spt:data -- --fetch:
//   node scripts/lab/player-spawns.js --fetch   download public maps and build the local dataset
//   node scripts/lab/player-spawns.js --build   rebuild from dist/spawn-source without a network request
//   node scripts/lab/player-spawns.js           inspect cached inputs without writing anything
// Add --manifest path/to/manifest.json to check coverage against a specific local export.
// Add --markers dist/lab/scene-markers.json to include the optional private scene diagnostics
// from python -B tools/geometry-export/spawn_markers.py in their own two source groups.
// The output dist/lab/player-spawns.json keeps one record per source, location and spawn index.

const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { parseArgs } = require('node:util');
const { MODES } = require('../../src/data');
const { presets, presetFor } = require('../../src/geometry-presets');
const { readData, validSpawnId } = require('./spt-data');

const dist = path.resolve(__dirname, '../../dist');
const url = mode => 'https://json.tarkov.dev/' + mode + '/maps';
const groups = { scene: 'standard', 'scene-coop': 'coop' };
const sha256 = text => createHash('sha256').update(text).digest('hex');

function feedLocations(source, payload) {
  const rows = Object.values(payload?.data?.maps || {});
  if (!rows.length) throw new Error('Empty maps feed for ' + source);
  return rows.map(({ nameId: id, id: mapId, scenePath: scene, spawns }) => {
    if (!id || (scene != null && typeof scene !== 'string') || !Array.isArray(spawns)) {
      throw new Error('Invalid map in ' + source + ': ' + id);
    }
    const players = [];
    for (const spawn of spawns) {
      if (!Array.isArray(spawn?.categories)) throw new Error('Missing categories in ' + id);
      if (!spawn.categories.some(c => /^player$/i.test(c))) continue;
      const { x, y, z } = spawn.position || {};
      // The public maps feed supplies no rotation. Keep the missing value distinct from north.
      players.push({ x, y: y ?? null, z, yaw: null, sides: spawn.sides, categories: spawn.categories, zoneName: spawn.zoneName });
    }
    return { source, id, mapId, scene: scene ?? null, preset: presetFor(scene), spawns: players };
  });
}

function addMarkers(text, sources, locations, manifest) {
  const { version, unity, levels, maps } = JSON.parse(text);
  if (version !== 1 || typeof unity !== 'string' || !Number.isInteger(levels) || levels < 1 ||
      !maps || !Object.keys(maps).length) {
    throw new Error('Invalid scene marker data');
  }
  const digest = sha256(text);
  for (const [source, group] of Object.entries(groups)) {
    sources[source] = { group, unity, levels, sha256: digest };
    for (const [preset, row] of Object.entries(maps)) {
      const { scene, missingScenes, [group]: spawns } = row;
      const meta = manifest?.maps[preset];
      if (presetFor(scene) !== preset || !Array.isArray(spawns)) throw new Error('Invalid marker group in ' + preset);
      if ((meta?.unity && meta.unity !== unity) || (meta?.scenes && meta.scenes !== row.scenes)) {
        throw new Error('Scene markers do not match exported geometry for ' + preset);
      }
      if (source === 'scene' && row.zoneMarkers !== undefined && missingScenes === 0) {
        // AI scenes corroborate archived Scav positions. They are never
        // added to the player population or used as collision geometry.
        for (const l of locations) if (l.source === 'spt' && l.preset === preset) l.zoneMarkers = row.zoneMarkers;
      }
      if (spawns.length) locations.push({ source, id: preset, scene, preset, missingScenes, spawns });
    }
  }
}

function collect(spt, feeds, manifest, markerText) {
  if (manifest && (!manifest.maps || typeof manifest.maps !== 'object' || Array.isArray(manifest.maps))) {
    throw new Error('Invalid geometry manifest');
  }
  const sources = { spt: { revision: spt.source } };
  const locations = spt.locations.map(({ id, scene, enabled, map, spawns }) => ({
    source: 'spt', id, scene, enabled, preset: scene ? presetFor(scene) : map, spawns,
  }));
  for (const mode of MODES) {
    const text = feeds[mode];
    sources[mode] = { url: url(mode), sha256: sha256(text) };
    locations.push(...feedLocations(mode, JSON.parse(text)));
  }
  // Keep the source coverage report honest even if markers fill both event maps.
  const unavailable = [];
  for (const { id, preset, source, spawns } of locations) {
    if (!preset || (manifest && !['exported', 'partial'].includes(manifest.maps[preset]?.status))) {
      unavailable.push({ source, id, preset, reason: 'no matching export' });
    }
    if (!spawns.length) unavailable.push({ source, id, preset, reason: 'no player records' });
  }
  for (const preset of manifest ? Object.keys(manifest.maps) : Object.values(presets)) {
    if (!locations.some(l => l.preset === preset && l.spawns.length)) {
      unavailable.push({ preset, reason: 'no published player records' });
    }
  }
  if (markerText !== undefined) addMarkers(markerText, sources, locations, manifest);
  return validate({ sources, locations, unavailable });
}

function validate(data) {
  const { sources, locations, unavailable } = data || {};
  if (!sources?.spt?.revision || !Array.isArray(locations) || !Array.isArray(unavailable) ||
      MODES.some(mode => sources[mode]?.url !== url(mode) || !/^[a-f0-9]{64}$/.test(sources[mode]?.sha256))) {
    throw new Error('Invalid player spawn dataset or sources');
  }
  const seen = new Set();
  for (const { id, source, scene, preset, spawns, zoneMarkers } of locations) {
    const key = source + '/' + id;
    const marker = Object.hasOwn(groups, source);
    if (typeof id !== 'string' || !id || !Object.hasOwn(sources, source) || seen.has(key) ||
        (!marker && source !== 'spt' && !MODES.includes(source)) || (scene && presetFor(scene) !== preset) ||
        (marker && (id !== preset || !scene || sources[source]?.group !== groups[source])) ||
        (preset !== null && (typeof preset !== 'string' || !/^[a-z0-9-]+$/.test(preset))) || !Array.isArray(spawns)) {
      throw new Error('Invalid player spawn location ' + key);
    }
    seen.add(key);
    if (zoneMarkers !== undefined && (source !== 'spt' || !sources.scene || !Array.isArray(zoneMarkers) ||
        zoneMarkers.some(m => !m || !validSpawnId(m.spawnId) || !Number.isInteger(m.level) || m.level < 0 ||
          !/^-?\d+$/.test(m.pathId) || typeof m.zone !== 'string' || !m.zone.trim() ||
          ![3, 7, 65, 259].includes(m.categoryMask) || ![m.x, m.y, m.z, m.yaw, m.radius, m.delay].every(Number.isFinite) ||
          m.radius <= 0 || m.delay < 0))) throw new Error('Invalid zone markers in ' + key);
    for (const [i, p] of spawns.entries()) {
      if (!p || ![p.x, p.z].every(Number.isFinite) ||
          (p.spawnId != null && !validSpawnId(p.spawnId)) ||
          ![p.y, p.yaw].every(n => Number.isFinite(n) || (MODES.includes(source) && n === null)) ||
          (marker && (!Number.isInteger(p.level) || p.level < 0 || !/^-?\d+$/.test(p.pathId)))) {
        throw new Error('Invalid player spawn in ' + key + ' at index ' + i);
      }
    }
  }
  for (const source of ['spt', ...MODES]) {
    if (!locations.some(l => l.source === source)) throw new Error('Missing spawn source ' + source);
  }
  return data;
}

function readPlayerSpawns(file = path.join(dist, 'lab/player-spawns.json')) {
  if (!fs.existsSync(file)) throw new Error('Missing player spawns. Run node scripts/lab/player-spawns.js --fetch first.');
  return validate(JSON.parse(fs.readFileSync(file, 'utf8')));
}

function save(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const temp = file + '.' + process.pid + '.tmp';
  fs.writeFileSync(temp, text);
  fs.renameSync(temp, file);
}

async function load({ root = dist, download = false, write = false, manifestFile, markerFile } = {}) {
  const spt = readData(path.join(root, 'lab/spt.json'));
  const manifest = manifestFile && JSON.parse(fs.readFileSync(manifestFile, 'utf8'));
  const markerText = markerFile && fs.readFileSync(markerFile, 'utf8');
  const cache = mode => path.join(root, 'spawn-source', mode + '-maps.json');
  const feeds = {};
  for (const mode of MODES) {
    if (download) {
      const response = await fetch(url(mode), { signal: AbortSignal.timeout(30000) });
      if (!response.ok) throw new Error(mode + ' maps HTTP ' + response.status);
      feeds[mode] = await response.text();
    } else {
      if (!fs.existsSync(cache(mode))) throw new Error('Missing ' + mode + ' maps. Run with --fetch first.');
      feeds[mode] = fs.readFileSync(cache(mode), 'utf8');
    }
  }
  const data = collect(spt, feeds, manifest, markerText);
  if (write) {
    if (download) for (const mode of MODES) save(cache(mode), feeds[mode]);
    save(path.join(root, 'lab/player-spawns.json'), JSON.stringify(data));
  }
  return data;
}

async function main() {
  const { values } = parseArgs({ options: {
    build: { type: 'boolean' }, fetch: { type: 'boolean' },
    manifest: { type: 'string' }, markers: { type: 'string' },
  } });
  if (values.fetch && values.build) throw new Error('Choose --build or --fetch');
  const { locations, unavailable } = await load({
    download: values.fetch, write: values.build || values.fetch, manifestFile: values.manifest, markerFile: values.markers,
  });
  const count = source => locations.reduce((n, l) => n + (l.source === source ? l.spawns.length : 0), 0);
  console.log(['spt', ...MODES].reduce((n, s) => n + count(s), 0), 'published Player records');
  if (values.markers) console.log(count('scene'), 'standard and', count('scene-coop'), 'co-op scene markers');
  console.table(unavailable);
}

if (require.main === module) main().catch(e => { console.error(e.message); process.exitCode = 1; });

module.exports = { collect, load, readPlayerSpawns };
