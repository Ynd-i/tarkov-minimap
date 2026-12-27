'use strict';
// Which exits can be used in the current raid.
//
// A PMC may only leave through the exits that belong to the side of the map it spawned on. The
// bundled data/exit-rules.json lists, for every map, the PMC spawn points of each side and the
// sides every exit accepts (see scripts/build-exit-rules.js). The spawn side is worked out from the
// first screenshot of the raid: if the position is closer to one side's spawn points than the
// player could possibly have run from any other side's, that is the side.
//
// The live game has spawn points the bundled file does not know (it is built from an older dump of
// the game's data). A raid that starts at one of those is settled by the side of the nearest known
// spawn point, but only when that side is clearly nearer than any other, and it is then called
// "likely", not certain. The player can put it right with one click, and what they say is
// remembered for that spawn place (see spawnGuess).
//
// Scav raids: the game hands every Scav its own random set of Scav exits, which no file records,
// so all Scav exits stay on the map and the PMC ones go.

const RUN_SPEED = 6;   // metres per second, the most ground a player covers
const SLACK = 12;      // metres: spawn points move a little between game versions
const AT_SPAWN_S = 5;  // a position this soon after the start is still "at the spawn point"
// "Clearly nearer": the next side's nearest spawn point is at least twice as far away and at least
// 60 m further. Tried on the bundled points by hiding every point's neighbours within 40-120 m and
// asking which side it belongs to: right 98 times in 100 where it answers at all.
const NEAR = { ratio: 2, gap: 60 };

class ExitRules {
  constructor(json) {
    this.maps = (json && json.maps) || {};
  }

  // nameId: the game's own name of the location ("bigmap", "Woods", ...)
  forMap(nameId) {
    return this.maps[String(nameId || '').trim().toLowerCase()] || null;
  }
}

function nearest(points, x, z) {
  let best = Infinity;
  for (const p of points) {
    const d = Math.hypot(p[0] - x, p[1] - z);
    if (d < best) best = d;
  }
  return best;
}

// rules: one map's entry of the rules file. pos: { x, z }. seconds: time since the raid started.
// Returns the name of the spawn side, or null when the position does not settle it.
function spawnSide(rules, pos, seconds) {
  if (!rules || !pos) return null;
  const names = Object.keys(rules.zones || {});
  if (!names.length) return null;
  if (names.length === 1) return names[0];
  if (!(seconds >= 0)) return null;
  const reach = SLACK + RUN_SPEED * seconds;
  const dist = names.map((n) => ({ n, d: nearest(rules.zones[n], pos.x, pos.z) })).sort((a, b) => a.d - b.d);
  if (dist[0].d > reach) return null;   // not near any spawn point it could have come from
  if (dist[1].d <= reach) return null;  // could have come from more than one side
  return dist[0].n;
}

// Which side a raid started on, and how that is known.
//   learned: [{ x, z, zone }] spawn places the player (or the exit they left through) settled before
// Returns { zone, how } or null. how: 'learned' (said so before at this place), 'spawn' (at a known
// spawn point), 'near' (not at a known point; the side of the clearly nearest ones - likely).
function spawnGuess(rules, pos, seconds, learned) {
  if (!rules || !pos) return null;
  const names = Object.keys(rules.zones || {});
  if (!names.length) return null;
  if (names.length === 1) return { zone: names[0], how: 'spawn' };
  if (!(seconds >= 0)) return null;
  const travel = RUN_SPEED * seconds;
  const reach = SLACK + travel;

  const mine = (learned || []).filter((p) => names.includes(p.zone))
    .map((p) => ({ zone: p.zone, d: Math.hypot(p.x - pos.x, p.z - pos.z) }))
    .filter((p) => p.d <= reach).sort((a, b) => a.d - b.d);
  if (mine.length && mine.every((p) => p.zone === mine[0].zone)) return { zone: mine[0].zone, how: 'learned' };

  const dist = names.map((n) => ({ n, d: nearest(rules.zones[n], pos.x, pos.z) })).sort((a, b) => a.d - b.d);
  const atSpawn = SLACK + RUN_SPEED * Math.min(seconds, AT_SPAWN_S);
  if (dist[0].d <= atSpawn && dist[1].d > reach) return { zone: dist[0].n, how: 'spawn' };
  const far = dist[1].d - travel, close = dist[0].d + travel;
  if (far >= NEAR.ratio * close && far - close >= NEAR.gap) return { zone: dist[0].n, how: 'near' };
  return null;
}

// The sides that may NOT use an exit ([] when it is open to all, or not in the rules).
function sidesWithout(rules, exitKey) {
  const rule = rules && rules.exits[String(exitKey || '').trim().toLowerCase()];
  if (!rule || !rule.entry) return [];
  return Object.keys(rules.zones || {}).filter((z) => !rule.entry.includes(z));
}

// What an exit asks for beyond walking up to it: 'paid' (car, costs money), 'coop' (needs a Scav
// / a PMC to leave with), 'flare', 'switch' (power or a lever first), 'nopack' (no backpack),
// 'train' (leaves on a timetable), 'gear' (special equipment), 'secret' (has to be found first).
// From the rules where they know the exit, otherwise from its name.
function exitNeeds(rules, exit) {
  const key = String((exit && exit.key) || '').trim().toLowerCase();
  const name = String((exit && exit.name) || '').toLowerCase();
  const rule = rules && rules.exits ? rules.exits[key] : null;
  if (rule && rule.needs) return rule.needs;
  if (/secret/.test(key)) return 'secret';
  if (/\(flare\)/.test(name) || /sniper|flare/.test(key)) return 'flare';
  // (an exit the data marks as "shared" is one both PMCs and Scavs may use: that is not co-op)
  if (/co-?op/.test(name) || /coop|cooperat|scav_pmc/.test(key)) return 'coop';
  if (/v-ex\b/.test(name)) return 'paid';
  return null;
}

// true / false when the rules say so, null when the exit is not in the rules (then it is shown).
function exitUsable(rules, exitKey, side) {
  if (!rules || !side) return null;
  const rule = rules.exits[String(exitKey || '').trim().toLowerCase()];
  if (!rule) return null;
  return !rule.entry || rule.entry.includes(side);
}

// Chance (percent) that an exit is open in a given raid, when it is not always open.
// Where PMCs can start a raid, for drawing: the game lists a handful of points per spot (one for
// each member of a group), so points of one side within `dist` metres become one place.
// Returns [{ x, z, zone }].
function spawnPlaces(rules, dist) {
  const out = [];
  const reach = dist > 0 ? dist : 25;
  for (const [zone, points] of Object.entries((rules && rules.zones) || {})) {
    const groups = [];
    for (const p of points) {
      const g = groups.find((o) => Math.hypot(o.x / o.n - p[0], o.z / o.n - p[1]) <= reach);
      if (g) { g.x += p[0]; g.z += p[1]; g.n++; } else groups.push({ x: p[0], z: p[1], n: 1 });
    }
    for (const g of groups) out.push({ x: Math.round((g.x / g.n) * 10) / 10, z: Math.round((g.z / g.n) * 10) / 10, zone });
  }
  return out;
}

function exitChance(rules, exitKey) {
  const rule = rules && rules.exits[String(exitKey || '').trim().toLowerCase()];
  return rule && rule.chance != null ? rule.chance : null;
}

// The Scav profile's id is the PMC profile's id plus one. Given every profile id seen starting a
// raid, tell whether `id` is the Scav.
function isScavProfile(id, seen) {
  if (!/^[0-9a-f]{24}$/i.test(String(id || ''))) return false;
  const n = BigInt('0x' + id);
  const hex = (v) => v.toString(16).padStart(24, '0');
  for (const other of seen) if (String(other).toLowerCase() === hex(n - 1n)) return true;
  return false;
}

// Is a point inside a closed outline ([[x, z], ...])?
function insideOutline(outline, x, z) {
  if (!Array.isArray(outline) || outline.length < 3) return false;
  let inside = false;
  for (let i = 0, j = outline.length - 1; i < outline.length; j = i++) {
    const a = outline[i], b = outline[j];
    if ((a[1] > z) !== (b[1] > z) && x < ((b[0] - a[0]) * (z - a[1])) / (b[1] - a[1]) + a[0]) inside = !inside;
  }
  return inside;
}

module.exports = { ExitRules, spawnSide, spawnGuess, spawnPlaces, sidesWithout, exitNeeds, exitUsable, exitChance, isScavProfile, insideOutline, NEAR };
