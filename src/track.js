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
//
// The trail on the map (leg.path) goes one step further. A screenshot also tells the true heading,
// so how far the facing had drifted is known as well. It drifts with the turning done, so every step
// is first turned back by its share of that drift, and what is then left of the miss is spread.
// Measured on two recorded raids with only every 5th screenshot used (55 s apart) and the 4 in
// between as the check, distance from the real position to the drawn path, median / mean: straight
// lines 6.8 / 9.8 m, miss spread only 3.0 / 5.4 m, facing turned back first 2.0 / 3.7 m.
// The points for quests are left without that step: in the same test it did not make the trusted
// legs reliably better, and far fewer legs would have passed for trusted.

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
  // turned: all the turning done so far, in any unit that only grows (FacingModel.A)
  add(x, z, t, turned) {
    if (!this.from || !(t >= this.from.t)) return;
    const prev = this.pts.length ? this.pts[this.pts.length - 1] : this.from;
    this.len += Math.hypot(x - prev.x, z - prev.z);
    this.pts.push({ x, z, t, s: this.len, a: turned == null ? null : turned });
    if (this.pts.length > MAX_POINTS) this.reset();
  }

  // The next true position. Returns the finished leg and starts the next one.
  //   watched: the movement keys were being listened to during the leg (so a stretch without
  //            points really was standing still, not a stretch nobody saw)
  //   look: the facing miss found with it, { off (degrees clockwise), a0, a1 } with the turning
  //         done (see add) at the screenshot before and at this one; null when not known
  // leg: { t0, t1, err, len, trusted, watched, points: [{ x, z, y, t, slack, real }], path: [{ x, z }] }
  close(x, z, t, y, watched, look) {
    const from = this.from;
    const old = this.pts;
    const end = { x, z, y: y == null ? null : y, t, slack: 0, real: true };
    this.start(x, z, t, y);
    if (!from || !(t > from.t)) return { t0: t, t1: t, err: 0, len: 0, trusted: true, watched: false, points: [end], path: [end] };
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
    return { t0: from.t, t1: t, err, len, trusted: err <= TRUST_M, watched: !!watched, points: out, path: turnBack(from, pts, end, look) || out };
  }
}

// The path of a leg with the facing put right: each step turned by the part of the facing miss that
// had built up by then, and what is left of the miss at the end spread over the distance covered.
// null when the facing miss is not known or nothing was walked.
function turnBack(from, pts, end, look) {
  const len = pts.length ? pts[pts.length - 1].s : 0;
  if (!look || !(len > 0.5) || !(look.a1 > look.a0) || !Number.isFinite(look.off)) return null;
  let prev = from, x = from.x, z = from.z;
  const way = pts.map((p) => {
    const f = p.a == null ? 0 : Math.min(1, Math.max(0, (p.a - look.a0) / (look.a1 - look.a0)));
    const r = (look.off * f * Math.PI) / 180, c = Math.cos(r), s = Math.sin(r);
    const dx = p.x - prev.x, dz = p.z - prev.z;
    prev = p;
    x += dx * c + dz * s; z += dz * c - dx * s; // clockwise seen from above, as headings are counted
    return { x, z, f: p.s / len };
  });
  const ex = end.x - x, ez = end.z - z;
  return [{ x: from.x, z: from.z }].concat(way.map((p) => ({ x: p.x + ex * p.f, z: p.z + ez * p.f })), [{ x: end.x, z: end.z }]);
}

// The same path with only the points it needs to stay within tol metres of every point left out.
function thin(points, tol) {
  if (points.length < 3) return points.slice();
  const keep = new Set([0, points.length - 1]);
  const todo = [[0, points.length - 1]];
  while (todo.length) {
    const [i, j] = todo.pop();
    const a = points[i], b = points[j], dx = b.x - a.x, dz = b.z - a.z, d = dx * dx + dz * dz;
    let far = tol, at = -1;
    for (let k = i + 1; k < j; k++) {
      const p = points[k];
      const u = d > 0 ? Math.min(1, Math.max(0, ((p.x - a.x) * dx + (p.z - a.z) * dz) / d)) : 0;
      const off = Math.hypot(a.x + u * dx - p.x, a.z + u * dz - p.z);
      if (off > far) { far = off; at = k; }
    }
    if (at > 0) { keep.add(at); todo.push([i, at], [at, j]); }
  }
  return points.filter((p, i) => keep.has(i));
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

module.exports = { Track, DoubleTap, legAt, thin, TRUST_M, BASE_SLACK };
