'use strict';
// Which quest requirements were completed during the raid, worked out from where the character
// has been. The game writes nothing about single requirements to its logs (only a whole quest
// starting, finishing or failing), so this is inference, and it is graded:
//
//   done     - removed from the map. The evidence would hold up:
//                "visit / locate": a true position (screenshot or game log) inside the zone, or the
//                   corrected path between two true positions inside it by more than that point
//                   can be off;
//                "plant / mark / stash": stood still inside the zone, no movement key touched, for
//                   the whole time the game needs for it.
//   checked  - kept on the map, faded and ticked. Probably done, not provable:
//                "visit": the corrected path ran through the zone, but not deeper than its own
//                   uncertainty;
//                "pick up a quest item": stopped right at one of the places it can lie.
//
// Kills, hand-overs, "find in raid" and the like leave no trace in what the minimap can see.

const { insideOutline } = require('./exits');

const KINDS = { visit: 'visit', plantItem: 'plant', mark: 'plant', plantQuestItem: 'plant', findQuestItem: 'item' };
const STAY_S = 1;           // no movement key for this long: standing still
const STILL_M = 1.5;        // a leg without key presses that still ended further away was not standing still
const PLANT_S = 30;         // planting time when the data does not give one for a requirement
const PLANT_SLACK_S = 0.5;
const PLANT_EDGE_M = 0.5;   // planting zones are a metre or two across; outlines are rounded to 0.1 m
const ITEM_M = 2.5;         // "right at" a quest item
const HEIGHT_M = 1.5;       // above / below a zone's floor and ceiling that still counts
const NO_OUTLINE_M = 2;     // radius taken for a zone that comes without an outline

// Distance to the nearest edge: positive inside the zone, negative outside.
function depth(zone, x, z) {
  const o = zone.outline;
  if (!Array.isArray(o) || o.length < 3) return NO_OUTLINE_M - Math.hypot(x - zone.x, z - zone.z);
  let best = Infinity;
  for (let i = 0, j = o.length - 1; i < o.length; j = i++) {
    const ax = o[j][0], az = o[j][1], bx = o[i][0], bz = o[i][1];
    const dx = bx - ax, dz = bz - az;
    const l2 = dx * dx + dz * dz;
    const u = l2 > 0 ? Math.max(0, Math.min(1, ((x - ax) * dx + (z - az) * dz) / l2)) : 0;
    const d = Math.hypot(x - (ax + dx * u), z - (az + dz * u));
    if (d < best) best = d;
  }
  return insideOutline(o, x, z) ? best : -best;
}

function heightOk(zone, y) {
  if (y == null || zone.top == null || zone.bottom == null) return true;
  return y >= Math.min(zone.top, zone.bottom) - HEIGHT_M && y <= Math.max(zone.top, zone.bottom) + HEIGHT_M;
}

const placeKey = (p) => Math.round(p.x) + ':' + Math.round(p.z);

class Progress {
  // plantTimes: { <objective id>: seconds }
  constructor(plantTimes) {
    this.plant = plantTimes || {};
    this.objs = [];
    this.since = new Map(); // objective id -> evidence older than this was taken back by the player
    this.stay = null;       // standing still at the end of the last leg: { t0, x, z, y, slack }
  }

  // The requirements still open on the map being played:
  // [{ id, type, points: [{ x, y, z, outline, top, bottom }] }]
  setObjectives(list) {
    this.objs = (list || []).filter((o) => KINDS[o.type] && o.points && o.points.length);
  }

  // The player unticked it: what was seen before now no longer counts for it.
  forget(id, t) { this.since.set(id, t); }

  reset() { this.stay = null; }

  // Stretches of standing still on a leg, joined to the one the previous leg ended with.
  stays(leg) {
    const pts = leg.points;
    const out = [];
    if (!leg.watched || pts.length < 2) { this.stay = null; return out; }
    if (pts.length === 2 && leg.err > STILL_M) { this.stay = null; return out; } // moved, unseen
    for (let i = 0; i < pts.length - 1; i++) {
      const a = pts[i], b = pts[i + 1];
      if (b.t - a.t < STAY_S * 1000) continue;
      const at = a.real ? a : b.real ? b : a;
      if (!at.real && !leg.trusted) continue;
      out.push({ t0: a.t, t1: b.t, x: at.x, z: at.z, y: at.y, slack: at.slack, first: i === 0, last: i === pts.length - 2 });
    }
    const first = out[0];
    if (first && first.first && this.stay && Math.hypot(first.x - this.stay.x, first.z - this.stay.z) <= STILL_M) first.t0 = this.stay.t0;
    const end = out[out.length - 1];
    this.stay = end && end.last ? { t0: end.t0, x: end.x, z: end.z, y: end.y, slack: end.slack } : null;
    return out;
  }

  // A finished leg (see track.js). Returns what it proves:
  // [{ id, how: 'visited' | 'planted', t }]  and  [{ id, how: 'checked', key, t }]
  leg(leg) {
    const events = [];
    if (!leg || !leg.points.length) return events;
    const stays = this.stays(leg);
    const done = new Set();
    const checked = new Set();
    const fresh = (o, t) => { const since = this.since.get(o.id); return since == null || t > since; };
    for (const o of this.objs) {
      const kind = KINDS[o.type];
      if (kind === 'visit') {
        for (const p of leg.points) {
          if (done.has(o.id)) break;
          if ((!p.real && !leg.trusted) || !fresh(o, p.t)) continue;
          for (const zone of o.points) {
            if (!heightOk(zone, p.y)) continue;
            const d = depth(zone, p.x, p.z);
            if (d >= p.slack) { done.add(o.id); events.push({ id: o.id, how: 'visited', t: p.t }); break; }
            const key = placeKey(zone);
            if (d >= 0 && !checked.has(o.id + key)) { checked.add(o.id + key); events.push({ id: o.id, how: 'checked', key, t: p.t }); }
          }
        }
      } else if (kind === 'plant') {
        const seconds = o.plantTime || this.plant[o.id];
        const known = Number.isFinite(seconds) && seconds > 0;
        const need = (known ? seconds : PLANT_S) - PLANT_SLACK_S;
        for (const s of stays) {
          if (done.has(o.id)) break;
          if (!fresh(o, s.t0) || (s.t1 - s.t0) / 1000 < need) continue;
          for (const zone of o.points) {
            if (!heightOk(zone, s.y) || depth(zone, s.x, s.z) < s.slack - PLANT_EDGE_M) continue;
            // A generic timeout is insufficient evidence to clear an objective.
            if (known) {
              done.add(o.id);
              events.push({ id: o.id, how: 'planted', t: s.t1 });
            } else {
              const key = placeKey(zone);
              if (!checked.has(o.id + key)) events.push({ id: o.id, how: 'checked', key, t: s.t1 });
              checked.add(o.id + key);
            }
            break;
          }
        }
      } else if (kind === 'item') {
        for (const s of stays) {
          if (!fresh(o, s.t0)) continue;
          for (const place of o.points) {
            if (s.y != null && place.y != null && Math.abs(s.y - place.y) > 2 * HEIGHT_M) continue;
            if (Math.hypot(s.x - place.x, s.z - place.z) > ITEM_M - s.slack) continue;
            const key = placeKey(place);
            if (!checked.has(o.id + key)) { checked.add(o.id + key); events.push({ id: o.id, how: 'checked', key, t: s.t0 }); }
          }
        }
      }
    }
    // a requirement that is done needs no "probably" any more
    return events.filter((e) => e.how !== 'checked' || !done.has(e.id));
  }
}

module.exports = { Progress, depth, heightOk, placeKey, KINDS, PLANT_S, ITEM_M, STAY_S };
