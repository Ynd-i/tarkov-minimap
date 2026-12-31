'use strict';
// Where bosses (and boss-like groups: cultists, raiders, rogues) can be when they are in the raid.
// Live data and the bundled offline copy use the same format, per map a list of rolls
// { boss, chance, places: [{ x, z, y, zone, spread? }], trigger?, after? }. A roll puts its boss
// at ONE of its places, `chance` percent of the raids.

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
  exUsecFree: 'Rogues',
  bossPartisan: 'Partisan',
  bossPovadyr: 'Povodyr',
  bossWedge: 'The Wedge',
  bossWedgeLab: 'The Wedge (Labs)',
  blackDivision: 'Black Division',
  bossBullyBlackDiv: 'Black Division',
  pmcBotBlackDiv: 'Black Division',
  pmcBotBlackDivSeason: 'Black Division',
};
const CLUSTER_M = 25;      // spawn points of one zone this close together are one place
const MAX_PER_ZONE = 8;    // a zone that still gives more places than this is "anywhere in a wide
const CLUSTER_MAX_M = 120; //   area": its points are merged further, up to this distance
const norm = (s) => String(s || '').trim().toLowerCase();
const r1 = (n) => Math.round(n * 10) / 10;

function clusterAt(points, dist) {
  const groups = [];
  for (const p of points) {
    const g = groups.find((o) => Math.abs(o.y / o.n - p.y) < 3 && Math.hypot(o.x / o.n - p.x, o.z / o.n - p.z) <= dist);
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

const bossNames = new Map(Object.entries(NAMES).map(([id, name]) => [norm(id), name]));
const validPoint = (p) => p && [p.x, p.y, p.z].every(Number.isFinite);

// Missing data may use the offline file. An explicit empty list must stay empty.
// spawnChance is per roll, distinct from the conditional chance of a location.
function apiBosses(map) {
  if (!Array.isArray(map.bosses)) return undefined;
  const rolls = [];
  for (const b of map.bosses) {
    const id = norm(b && b.mob);
    const boss = bossNames.get(id);
    if (!boss || !Number.isFinite(b.spawnChance) || b.spawnChance <= 0 || b.spawnChance > 1) continue;
    const places = [];
    for (const l of b.spawnLocations || []) {
      if (!l || l.chance === 0 || !Array.isArray(l.positions)) continue;
      places.push(...cluster(l.positions.filter(validPoint), l.spawnKey || l.name || ''));
    }
    // Labyrinth publishes its only boss's points on the map itself. Never
    // assign unlocated bosses (e.g. Partisan) other bosses' zones.
    if (!places.length && norm(map.nameId) === 'labyrinth' && id === 'bosstagillaagro' && !b.spawnLocations?.length) {
      const points = (map.spawns || []).filter((p) => p.categories?.includes('boss')).map((p) => p.position);
      places.push(...cluster(points.filter(validPoint), 'BotZone'));
    }
    if (!places.length) continue;
    const roll = { boss, chance: Math.round(b.spawnChance * 10000) / 100, places };
    if (b.spawnTrigger) roll.trigger = true;
    // Scripted encounters can use sentinel delays longer than the entire raid.
    if (!b.spawnTimeRandom && Number.isFinite(b.spawnTime) && b.spawnTime > 0 &&
        !(map.raidDuration > 0 && b.spawnTime >= 60 * map.raidDuration)) roll.after = b.spawnTime;
    rolls.push(roll);
  }
  return rolls;
}

module.exports = { cluster, NAMES, apiBosses };
