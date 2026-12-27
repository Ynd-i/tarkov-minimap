'use strict';
// The path walked between two true positions.
//
// While it is being walked only the estimate is known (movement keys and facing). When the next
// true position arrives, the miss at the end is spread back over the path in proportion to the
// distance covered. That puts every point of the path far closer to where the character really was
// than the live estimate could: a facing or speed error grows along the way, and this takes it back
// out the same way. What is left is largest in the middle of the leg and nothing at its two ends.
//
// Used for things that happened on the way: walking through a quest zone, standing still at a
// place, dropping the backpack.

const MAX_POINTS = 6000;   // five minutes of walking without a single true position: give up on the leg
const TRUST_M = 12;        // a leg that ended further off than this is not used for anything fine
const BASE_SLACK = 0.5;    // metres, what a corrected point is uncertain by at the very least

class Track {
  constructor() { this.reset(); }

  reset() { this.from = null; this.pts = []; this.len = 0; }

  // a true position: the start of a leg
  start(x, z, t, y) {
    this.from = { x, z, t, y: y == null ? null : y };
    this.pts = [];
    this.len = 0;
  }

  // an estimated position on the way (only called while the character moves)
  add(x, z, t) {
    if (!this.from || !(t >= this.from.t)) return;
    const prev = this.pts.length ? this.pts[this.pts.length - 1] : this.from;
    this.len += Math.hypot(x - prev.x, z - prev.z);
    this.pts.push({ x, z, t, s: this.len });
    if (this.pts.length > MAX_POINTS) this.reset();
  }

  // The next true position. Returns the finished leg and starts the next one.
  //   watched: the movement keys were being listened to during the leg (so a stretch without
  //            points really was standing still, not a stretch nobody saw)
  // leg: { t0, t1, err, len, trusted, watched, points: [{ x, z, y, t, slack, real }] }
  close(x, z, t, y, watched) {
    const from = this.from;
    const old = this.pts;
    const end = { x, z, y: y == null ? null : y, t, slack: 0, real: true };
    this.start(x, z, t, y);
    if (!from || !(t > from.t)) return { t0: t, t1: t, err: 0, len: 0, trusted: true, watched: false, points: [end] };
    const pts = old.filter((p) => p.t <= t);
    const last = pts.length ? pts[pts.length - 1] : from;
    const ex = x - last.x, ez = z - last.z;
    const err = Math.hypot(ex, ez);
    const len = pts.length ? last.s : 0;
    const span = t - from.t;
    const out = [{ x: from.x, z: from.z, y: from.y, t: from.t, slack: 0, real: true }];
    for (const p of pts) {
      const ft = (p.t - from.t) / span;
      const f = len > 0.5 ? p.s / len : ft;
      out.push({
        x: p.x + ex * f, z: p.z + ez * f,
        y: from.y != null && end.y != null ? from.y + (end.y - from.y) * ft : end.y != null ? end.y : from.y,
        t: p.t, slack: BASE_SLACK + err * Math.min(f, 1 - f), real: false,
      });
    }
    out.push(end);
    return { t0: from.t, t1: t, err, len, trusted: err <= TRUST_M, watched: !!watched, points: out };
  }
}

// Where the character was at time t on a finished leg: the last point at or before t.
function legAt(leg, t) {
  if (!leg || !leg.points.length || t < leg.t0 || t > leg.t1) return null;
  let at = leg.points[0];
  for (const p of leg.points) { if (p.t <= t) at = p; else break; }
  // standing still until the leg ended: the true position at its end is the better one
  const i = leg.points.indexOf(at);
  if (!at.real && i === leg.points.length - 2) return leg.points[leg.points.length - 1];
  return at;
}

// A key the game acts on when it is pressed twice quickly (or once, when bound that way).
class DoubleTap {
  constructor(ms, single) {
    this.ms = ms > 0 ? ms : 300;
    this.single = !!single;
    this.last = -Infinity;
  }

  // a key press at time t (milliseconds): true when the game would act on it
  press(t) {
    if (this.single) return true;
    if (t - this.last <= this.ms) { this.last = -Infinity; return true; }
    this.last = t;
    return false;
  }
}

module.exports = { Track, DoubleTap, legAt, TRUST_M, BASE_SLACK };
