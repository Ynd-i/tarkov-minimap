'use strict';
// Where bosses (and boss-like groups: cultists, raiders, rogues) can be when they are in the raid.
// The data is data/boss-spawns.json (see scripts/build-boss-spawns.js): per map a list of rolls
// { boss, chance, places: [{ x, z, y, zone, spread? }], trigger?, after? }. A roll puts its boss
// at ONE of its places, `chance` percent of the raids.

// nameId: the game's own name of the location ("bigmap", "Woods", ...), as in data/exit-rules.json.
// Returns one entry per place, for drawing:
//   [{ x, y, z, zone, boss, chance, who, spread?, trigger?, after? }]
//     boss     who can be there; several names joined with " / " when they share the place
//     chance   percent, the highest of those who can be there
//     who      [{ boss, chance, trigger?, after? }] each of them, most likely first
//     spread   metres the spawn points merged into this place lie from its middle (wide areas only)
//     trigger  true when nobody shows up there before a player sets something off (alarm, lever)
//     after    seconds into the raid before anybody can show up there
function bossPlaces(json, nameId) {
  const list = json && json.maps ? json.maps[String(nameId || '').trim().toLowerCase()] : null;
  if (!Array.isArray(list)) return [];
  const out = [];
  const at = new Map();
  for (const roll of list) {
    if (!roll || !roll.boss || !Array.isArray(roll.places)) continue;
    const one = { boss: roll.boss, chance: +roll.chance || 0 };
    if (roll.trigger) one.trigger = true;
    if (roll.after > 0) one.after = roll.after;
    for (const p of roll.places) {
      const key = Math.round(p.x) + ':' + Math.round(p.z) + ':' + Math.round(p.y || 0);
      let place = at.get(key);
      if (!place) {
        place = { x: p.x, y: p.y == null ? null : p.y, z: p.z, zone: p.zone || '', who: [] };
        if (p.spread > 0) place.spread = p.spread;
        at.set(key, place);
        out.push(place);
      }
      const same = place.who.find((w) => w.boss === one.boss);
      if (!same) place.who.push(Object.assign({}, one));
      else if (one.chance > same.chance) Object.assign(same, one); // the same boss twice: the likelier roll
    }
  }
  for (const place of out) {
    place.who.sort((a, b) => b.chance - a.chance || a.boss.localeCompare(b.boss));
    place.boss = place.who.map((w) => w.boss).join(' / ');
    place.chance = place.who[0].chance;
    if (place.who.every((w) => w.trigger)) place.trigger = true;
    const waits = place.who.map((w) => w.after || 0);
    if (waits.every((s) => s > 0)) place.after = Math.min(...waits);
  }
  return out;
}

// The bosses of a map with their chance, for a legend: [{ boss, chance, places }]
function bossList(json, nameId) {
  const list = json && json.maps ? json.maps[String(nameId || '').trim().toLowerCase()] : null;
  const by = new Map();
  for (const roll of Array.isArray(list) ? list : []) {
    const cur = by.get(roll.boss) || { boss: roll.boss, chance: 0, places: 0 };
    cur.chance = Math.max(cur.chance, +roll.chance || 0);
    cur.places += (roll.places || []).length;
    by.set(roll.boss, cur);
  }
  return Array.from(by.values()).sort((a, b) => b.chance - a.chance || a.boss.localeCompare(b.boss));
}

module.exports = { bossPlaces, bossList };
