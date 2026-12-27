'use strict';
// Match-start evidence and exit selection. The live watcher and log replay use the same rules.
const { spawnGuess, exitNeeds, exitChance, exitUsable, isScavProfile, SPAWN_S } = require('./exits.js');
const { forCharacter, sharedDuplicate, visible } = require('../renderer/exits.js');
const COUNTDOWN_MS = 5000; // the screenshot watcher can see a fix just before GameStarted

const character = (r) => r.sideOverride || r.side || r.listedSide || null;
const exitKey = (e) => String(e.key || '').trim().toLowerCase();

// CompleteSelectedProfile is the base profile, also before a Scav raid. It gives us the
// comparison id even on the first raid after installing the minimap. Only a raid event
// identifies the actual character. A late event from the previous scene cannot change it.
function noteCharacter(r, ev, profiles) {
  if (ev.kind === 'selected') {
    profiles.add(ev.profile);
    // The base profile line can arrive a poll after the raid profile. Do not let a
    // profile selected after the raid started change that raid's character.
    if (r.profile && !r.explicitSide && !r.endT && (!r.startT || ev.t <= r.startT) && isScavProfile(r.profile, [ev.profile])) r.side = 'scav';
    return;
  }
  if (r.endT || ev.t < r.sceneT) return;
  if (ev.profile && ev.kind !== 'location' && r.profile && ev.profile !== r.profile) return;
  if (ev.kind === 'transit') {
    r.transit = ev.count > 0;
    if (r.transit) { r.zone = null; r.zoneBy = null; r.spawn = null; }
  }
  if (!ev.profile || (ev.profile === r.profile && r.explicitSide && !ev.side)) return;
  profiles.add(ev.profile);
  r.profile = ev.profile;
  r.explicitSide = !!ev.side;
  r.side = ev.side || (isScavProfile(r.profile, profiles) ? 'scav' : 'pmc');
}

// Keep the earliest true fix, including when a screenshot beats the start line to the watcher.
// Neither walking to a spawn later nor moving closer to a learned point can change the answer.
function noteSpawn(r, pos) {
  if (!pos || (!r.sceneT && !r.startT) || r.endT || pos.t < r.sceneT || !Number.isFinite(pos.x) || !Number.isFinite(pos.z)) return false;
  if (!Number.isFinite(pos.t) || (r.startT && pos.t < r.startT - COUNTDOWN_MS)) return false;
  if (r.firstPos && r.firstPos.t <= pos.t && (!r.startT || r.firstPos.t >= r.startT - COUNTDOWN_MS)) return false;
  r.firstPos = { x: pos.x, z: pos.z, t: pos.t };
  return true;
}

function settleSpawn(r, rr, learned) {
  if (r.endT || !r.startT || !rr || rr.sides.length < 2 || r.transit || character(r) !== 'pmc') return false;
  const p = r.firstPos;
  if (p) {
    const secs = (p.t - r.startT) / 1000;
    if (p.t >= r.startT - COUNTDOWN_MS && secs <= SPAWN_S && (!r.spawn || secs < r.spawn.secs)) {
      r.spawn = { x: Math.round(p.x * 10) / 10, z: Math.round(p.z * 10) / 10, secs: Math.max(0, secs) };
    }
  }
  if (!r.spawn || r.zoneBy === 'user') return false;
  const guess = spawnGuess(rr.rules, r.spawn, r.spawn.secs, learned);
  const zone = guess ? guess.zone : null, by = guess ? guess.how : null;
  if (zone === r.zone && by === r.zoneBy) return false;
  r.zone = zone;
  r.zoneBy = by;
  return true;
}

// A scan belongs to this spawn side only. Older versions could save an automatic scan as
// "*" while the side was unknown. Keep deliberate all-side edits, never reuse those scans.
function exitTable(rr, zone, saved, bundled) {
  const own = (saved.exitOrder || {})[rr.nameId] || {};
  const scanned = (saved.exitOrderAt || {})[rr.nameId] || {};
  const scope = zone && own[zone] ? zone : '*';
  if (own[scope] && (scope !== '*' || rr.sides.length < 2 || !scanned[scope])) {
    // A previous scan can refer to an old map version or a wrongly inferred side. Using
    // only its surviving rows would hide every other valid exit at the start of this raid.
    const table = own[scope];
    if (scanned[scope]) {
      const current = rr.extracts.filter((e) => forCharacter(e, 'pmc') && !sharedDuplicate(e, rr.extracts, 'pmc'));
      for (const key of Object.keys(table)) {
        if (exitUsable(rr.rules, key, zone) === false || exitChance(rr.rules, key) === 0 || !current.some((e) => exitKey(e) === key)) return {};
      }
    }
    return table;
  }
  const defaults = (bundled && bundled.maps && bundled.maps[rr.nameId]) || {};
  const keys = defaults[zone] || defaults['*'] || [];
  return Object.fromEntries(keys.map((key, i) => [key, i + 1]));
}

// Do not label another side with this raid's list if the spawn guess conflicts with the
// game's actual exits. Scav rolls and transit arrivals never seed a later raid.
function orderScope(rr, r, exits) {
  if (character(r) !== 'pmc' || r.transit || exits.some((e) => exitChance(rr.rules, e.key) === 0)) return null;
  if (rr.sides.length < 2) return '*';
  if (!rr.sides.includes(r.zone) || r.zoneBy === 'near' || exits.some((e) => exitUsable(rr.rules, e.key, r.zone) === false)) return null;
  return r.zone;
}

function raidExits(rr, r, saved, bundled) {
  const side = character(r);
  const out = {
    side, autoSide: r.side || r.listedSide || null, sideOverride: r.sideOverride || null,
    zone: null, by: null, zones: rr ? rr.sides.length : 0, transit: !!r.transit,
    blocked: [], hidden: side === 'pmc' ? r.hidden.slice() : [], needs: {}, chance: {}, numbers: {}, listed: false,
  };
  if (!rr) return out;
  const pmc = side === 'pmc';
  if (pmc && !r.transit) {
    out.zone = rr.sides.includes(r.zone) ? r.zone : rr.sides.length === 1 ? rr.sides[0] : null;
    out.by = (out.zone || r.zoneBy === 'user') ? r.zoneBy : null;
  }
  const pool = rr.extracts.filter((e) => forCharacter(e, side));
  // Reject a stale list as a whole if the map variant or the character changed.
  const ids = Object.keys(r.listed || {});
  out.listed = !!(ids.length && (!r.listedSide || r.listedSide === side) && ids.every((id) => pool.some((e) => e.id === id)));
  const table = !out.listed && pmc && !r.transit ? exitTable(rr, out.zone, saved, bundled) : {};
  for (const e of rr.extracts) {
    if (e.faction === 'scav') continue; // a Scav exit can share a PMC exit's id
    const needs = exitNeeds(rr.rules, e), pct = exitChance(rr.rules, e.key);
    const listed = out.listed && r.listed[e.id];
    if (needs) out.needs[e.id] = needs;
    if (pct != null && !(pct === 0 && listed)) out.chance[e.id] = pct;
    const unavailable = pmc && (pct === 0 || exitUsable(rr.rules, e.key, out.zone) === false);
    if (!listed && (unavailable || sharedDuplicate(e, pool, side))) out.blocked.push(e.id);
  }
  if (out.listed) out.numbers = { ...r.listed };
  else for (const e of pool) {
    const n = table[exitKey(e)];
    if (n && !out.blocked.includes(e.id)) out.numbers[e.id] = n;
  }
  return out;
}

// End the quest route at one of the same exits the map offers, preferring unconditional ones.
function routeExits(extracts, info, show = {}) {
  if (info.side !== 'pmc') return [];
  // The player can also display unlisted exits for reference. Stick to the list for routing.
  const filter = { ...show, exitsUnlisted: false };
  const all = extracts.filter((e) => visible(e, info, filter));
  const free = all.filter((e) => !info.needs[e.id]);
  const plain = free.filter((e) => info.chance[e.id] == null);
  return plain.length ? plain : free.length ? free : all;
}

module.exports = { character, noteCharacter, noteSpawn, settleSpawn, exitKey, exitTable, orderScope, raidExits, routeExits };
