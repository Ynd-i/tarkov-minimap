'use strict';
// Live facing between screenshots.
//
// A screenshot gives the true heading. After it, a small helper program reports how far the mouse
// moved sideways while the game view was being turned, and the heading is advanced by
// (mouse counts x degrees-per-count). Degrees-per-count depends on the game's sensitivity, the
// mouse DPI and the gear worn, so it is not configured but measured: every pair of screenshots with
// a turn in between shows how many counts that turn took.

const fs = require('fs');
const path = require('path');
const { spawn, execFile } = require('child_process');
const { EventEmitter } = require('events');

const wrap180 = (d) => ((((d + 180) % 360) + 360) % 360) - 180;
const median = (a) => {
  const s = a.slice().sort((x, y) => x - y);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};

// Unity quaternion [x, y, z, w] -> compass-style yaw in degrees (0 = +Z, clockwise seen from above)
function yawOf(q) {
  if (!q || q.length !== 4) return null;
  const fx = 2 * (q[3] * q[1] + q[0] * q[2]);
  const fz = 1 - 2 * (q[0] * q[0] + q[1] * q[1]);
  if (Math.hypot(fx, fz) < 0.02) return null; // looking straight up or down: no compass direction
  return (Math.atan2(fx, fz) * 180) / Math.PI;
}
function quatOfYaw(deg) {
  const h = (deg * Math.PI) / 360;
  return [0, Math.sin(h), 0, Math.cos(h)];
}

const HISTORY_MS = 6000;   // how far back mouse movement can be re-assigned to "after the screenshot"
const SHOT_LAG_MS = 300;   // the picture is taken about this long before its file appears (measured in a recorded raid)
const SPRINT_TURN = 0.5;   // while sprinting the game turns the view half as far per mouse count (same recording)
// Aiming turns the view by the game's aiming sensitivity and, on top of that, by this much less.
// Measured on 27 Dec 2026 with full circles between two pictures (six of them, standing and
// crouched, all within 0.1 %): 0.478 of the plain turning speed at sensitivities 0.7 / 0.5, with a
// sight that does not magnify and a field of view of 75. Magnifying scopes were not measured.
const AIM_VIEW = 0.669;
// While sprinting the game turns the view no faster than this, in degrees per second, however fast
// the mouse goes (same test, three quick circles, so a rough value; walking and standing showed no
// limit). Lying down has a limit too, but none that was tried fitted: it made a recorded raid
// worse, so it is not applied.
const SPRINT_MAX = 420;
const TURN_SLACK_S = 0.1;  // mouse reports arrive in lumps: this much of the limit may be used at once
const KEEP = 7;            // measurements the estimate is the median of
const SETTLED = 5;         // with this many that agree the value stands: single pairs no longer move it
const AGREE = 0.04;        // how closely a new measurement has to match the ones before it
const STILL = 40;          // mouse counts that do not yet turn the view noticeably
const PAIRS = 24;          // pairs of screenshots kept for working out the turning speed together
const K_RANGE = [0.004, 0.8]; // degrees per mouse count that make sense at all
// how far the heading may be off: a base, a part of the net turn and a part of all the turning done
// since the screenshot (sized on a recorded raid, see README)
const DOUBT = { base: 3, net: 0.04, travel: 0.012 };
const BIG = 25;            // degrees: a miss at a screenshot that is worth explaining
const SHOT_JITTER_S = 0.06; // how exactly the moment of a picture is known, seconds

class FacingModel extends EventEmitter {
  // k: degrees of turn per mouse count, or null while unknown
  constructor(k) {
    super();
    this.k = k > 0 ? k : null;
    // a stored value was settled before: it stands until the pairs together say otherwise
    this.obs = this.k ? new Array(SETTLED).fill(this.k) : [];
    this.C = 0;        // counted sideways movement so far (signed)
    this.A = 0;        // same, direction ignored
    this.hist = [];    // recent [t, counts, raw, kind, optional sprint factor]
    this.base = null;  // last screenshot: { yaw, C, A, t }
    this.pairs = [];   // recent pairs of screenshots: [counts, travel, turned]
    this.fine = [];    // clean, ordinary turns for small sensitivity corrections
    this.turning = false;
    this.P = 0;        // mouse counts as they came, made while not sprinting...
    this.S = 0;        // ...while sprinting...
    this.M = 0;        // ...and while aiming (for telling afterwards what went wrong)
    this.special = 0;  // absolute counts under sprint/aim, even when opposite turns cancel
    this.aim = null;   // how far the view turns per count while aiming, next to not aiming
    this.max = 0;      // the limit in force (degrees per second), 0 = none
    this.room = 0;     // degrees the view may turn right now under that limit
    this.roomAt = 0;
  }

  // ratio: aiming sensitivity / plain sensitivity as set in the game, e.g. 0.5 / 0.7
  setAim(ratio) { this.aim = ratio > 0 && ratio < 10 ? ratio * AIM_VIEW : null; }

  reset() {
    this.base = null;
    this.lastError = null;
    this.hist = [];
    this.fine = [];
    this.pairs = [];
    this.max = 0;
  }

  clearCalibration() {
    this.k = null;
    this.lastError = null;
    this.obs = [];
    this.fine = [];
    this.pairs = [];
  }

  // A corrected path can end or restore a sprint. A turn at the contact
  // time follows that step, while a screenshot already includes its turn.
  replaySprint(at, steps, sprint, until) {
    let dc = 0, da = 0, i = 0;
    this.max = 0;
    const adjust = step => { step.c += dc; step.a += da; };
    for (const entry of this.hist) {
      const [t, counted, raw, kind] = entry;
      if (until == null ? t <= at : t < at || t > until) continue;
      if (kind !== (sprint ? 'P' : 'S')) continue;
      while (i < steps.length && steps[i].t <= t) adjust(steps[i++]);
      const next = sprint ? this.limited(raw * SPRINT_TURN, t, SPRINT_MAX) * (entry[4] ?? 1) : raw;
      dc += next - counted;
      da += Math.abs(next) - Math.abs(counted);
      this.P += sprint ? -raw : raw;
      this.S += sprint ? raw : -raw;
      this.special += sprint ? Math.abs(raw) : -Math.abs(raw);
      entry[1] = next;
      entry[3] = sprint ? 'S' : 'P';
    }
    while (i < steps.length) adjust(steps[i++]);
    this.C += dc;
    this.A += da;
  }

  // counts: sideways mouse movement; scale: how much of it turns the view (less while sprinting or
  // aiming); as: { aimed: it is less because of aiming, max: the fastest the view turns, degrees
  // per second }
  move(counts, t, scale, as) {
    const raw = counts, less = scale > 0 && scale !== 1;
    const kind = !less ? 'P' : as && as.aimed ? 'M' : 'S';
    if (less) counts *= scale;
    this[kind] += raw;
    if (kind !== 'P') this.special += Math.abs(raw);
    counts = this.limited(counts, t, (as && as.max) || 0);
    // Changing max would refill the burst allowance on every stamina tick.
    const factor = as?.sprintFactor ?? 1;
    if (kind === 'S') counts *= factor;
    this.C += counts;
    this.A += Math.abs(counts);
    this.hist.push(factor === 1 ? [t, counts, raw, kind] : [t, counts, raw, kind, factor]);
    while (this.hist.length && this.hist[0][0] < t - HISTORY_MS) this.hist.shift();
    const y = this.yaw();
    if (y != null) this.emit('yaw', y);
  }

  // What is left of this movement under a limit of max degrees per second.
  limited(counts, t, max) {
    if (max !== this.max) { this.max = max; this.room = max * TURN_SLACK_S; this.roomAt = t; }
    if (!max || !this.k) return counts;
    this.room = Math.min(max * TURN_SLACK_S, this.room + (max * Math.max(0, t - this.roomAt)) / 1000);
    this.roomAt = t;
    const turn = Math.min(Math.abs(counts) * this.k, this.room);
    this.room -= turn;
    return (Math.sign(counts) * turn) / this.k;
  }

  // The heading right now, or null when it cannot be told (no screenshot yet or not calibrated).
  yaw() {
    if (!this.base || !this.k) return null;
    return wrap180(this.base.yaw + this.k * (this.C - this.base.C));
  }

  // The heading to move along: yaw(), and before the turning speed is measured the heading of the
  // last screenshot for as long as the mouse has not turned the view since.
  heading(c = this.C, a = this.A) {
    if (!this.base) return null;
    if (this.k) return wrap180(this.base.yaw + this.k * (c - this.base.C));
    return a - this.base.A <= STILL ? this.base.yaw : null;
  }

  // How many degrees heading() may be off by: a little always, more the further the view was
  // turned since the screenshot (the measured turning speed is only so exact).
  doubt(c = this.C, a = this.A) {
    if (!this.base) return 180;
    if (!this.k) return this.heading(c, a) == null ? 180 : 5;
    const net = Math.abs(this.k * (c - this.base.C)), travel = this.k * (a - this.base.A);
    return Math.min(180, DOUBT.base + (this.obs.length >= 3 ? DOUBT.net : 2 * DOUBT.net) * net + DOUBT.travel * travel);
  }

  // A screenshot taken at time t (ms) shows the true heading. Returns how the heading shown just
  // before compared with it: { turned, off } in degrees, or null when there was nothing to compare.
  // A miss of more than 25 degrees also carries why: see explain().
  // lag: how long before t the picture was really taken, when that is known.
  shot(yawDeg, t, lag) {
    if (yawDeg == null) return null;
    const known = lag >= 0;
    const at = t - (known ? lag : SHOT_LAG_MS);
    // the stretch in which the picture was taken: narrow when the minimap pressed the key itself,
    // otherwise anywhere in the third of a second before the file appeared
    const from = known ? at - 50 : t - 320, to = known ? at + 50 : t + 30;
    let c = this.C, a = this.A, busy = 0, near = 0;
    const by = { P: this.P, S: this.S, M: this.M, special: this.special };
    for (const [ht, n, raw, kind] of this.hist) {
      if (ht > at) {
        c -= n; a -= Math.abs(n); by[kind] -= raw;
        if (kind !== 'P') by.special -= Math.abs(raw);
      }
      if (ht > from && ht <= to) busy += Math.abs(n);           // moving while the picture was taken
      if (ht > at - 150 && ht <= at + 150) near += Math.abs(n); // how fast the view was turning around that moment
    }
    const prev = this.base;
    const rate = this.k ? (this.k * near) / 0.3 : 0;            // degrees per second
    let check = null;
    if (prev && this.k) {
      check = { turned: this.k * (c - prev.C), off: wrap180(yawDeg - (prev.yaw + this.k * (c - prev.C))) };
      if (Math.abs(check.off) > BIG) check.why = this.explain(check.off, yawDeg - prev.yaw, by.P - prev.P, by.S - prev.S, Math.max(rate, prev.rate || 0), t - prev.t, by.M - prev.M);
    }
    this.lastError = check ? Math.abs(check.off) : null;
    this.base = { yaw: yawDeg, C: c, A: a, ...by, t, busy, rate };
    // When exactly the game took the picture is not known to the millisecond, so a pair teaches
    // something only if the mouse was nearly still while each of the two was taken.
    if (prev && busy + (prev.busy || 0) <= 0.06 * Math.abs(c - prev.C)) {
      const counts = c - prev.C, travel = a - prev.A;
      const elapsed = t - prev.t;
      if (check && this.obs.length >= SETTLED && elapsed <= 30000 &&
          Math.abs(counts) >= 0.9 * travel && by.special === prev.special &&
          Math.abs(check.turned) >= 60 && Math.abs(check.turned) <= 720 &&
          busy + prev.busy <= 0.005 * travel && Math.abs(check.off) <= AGREE * Math.abs(check.turned)) {
        this.refine((check.turned + check.off) / counts);
      }
      this.learn(counts, travel, wrap180(yawDeg - prev.yaw), elapsed);
    }
    const y = this.yaw();
    if (y != null) this.emit('yaw', y, true);
    return check;
  }

  // Why the heading was far off at a screenshot: the one other reading of the same mouse movement
  // that would have put it right, if there is one.
  //   'sprint-off'  the keys said sprinting, the view turned as if not (out of breath, held up)
  //   'sprint-on'   the view turned at half speed throughout, as when sprinting, unseen by the keys
  //   'aim'         the view turned as slowly as when aiming, unseen by the keys
  //   'aim-off'     the keys said aiming, the view turned as if not
  //   'gap'         more than half a minute without a screenshot
  //   'timing'      the view was turning fast while one of the two pictures was taken
  //   'unknown'     none of these
  // off: the miss; turned: the true turn; plain, sprint, aimed: mouse counts made while doing neither,
  // while sprinting and while aiming; rate: degrees per second around the pictures; ms: time between them.
  explain(off, turned, plain, sprint, rate, ms, aimed) {
    aimed = aimed || 0;
    const k = this.k, aim = this.aim || 1, all = plain + sprint + aim * aimed;
    const tries = [];
    if (sprint) tries.push(['sprint-off', k * all]);
    if (plain) tries.push(['sprint-on', k * (SPRINT_TURN * (plain + sprint) + aim * aimed)]);
    if (this.aim && plain) tries.push(['aim', k * (aim * (plain + aimed) + SPRINT_TURN * sprint)]);
    if (this.aim && aimed) tries.push(['aim-off', k * (plain + aimed + SPRINT_TURN * sprint)]);
    let best = null;
    for (const [name, pred] of tries) {
      const left = Math.abs(wrap180(turned - pred));
      if (left <= Math.max(8, 0.25 * Math.abs(off)) && (!best || left < best.left)) best = { name, left };
    }
    if (best) return best.name;
    if (ms > 30000) return 'gap';
    if (rate * SHOT_JITTER_S >= 0.5 * Math.abs(off)) return 'timing';
    return 'unknown';
  }

  // A settled calibration can still be a few degrees out per revolution. Require three
  // independent turns agreeing within 0.4%, including the latest. off is wrapped, so
  // a complete revolution contributes its full turn instead of a near-zero reading.
  refine(value) {
    this.fine.push(value);
    if (this.fine.length > KEEP) this.fine.shift();
    const close = this.fine.filter(v => Math.abs(v / value - 1) <= 0.004);
    if (close.length < 3) return;
    const k = median(close);
    if (Math.abs(k / this.k - 1) < 0.001) return;
    this.k = k;
    this.obs = new Array(SETTLED).fill(k);
    this.emit('calibrated', k);
  }

  // counts: net sideways movement between two screenshots, travel: the same with direction ignored,
  // turned: heading change (-180..180), ms: time between them.
  learn(counts, travel, turned, ms) {
    if (Math.abs(counts) < 150 || ms > 180000) return false;
    if (ms <= 60000) { this.pairs.push([counts, travel, turned]); if (this.pairs.length > PAIRS) this.pairs.shift(); }
    // No need to search all possible calibrations when this turn already fits.
    if (this.obs.length >= SETTLED && Math.abs(wrap180(turned - this.k * counts)) <= 3) return false;
    let seen = null;
    if (this.obs.length < SETTLED) {
      const oneWay = Math.abs(counts) >= 0.8 * travel;
      if (ms <= 30000 && oneWay && Math.abs(turned) >= 20 && Math.abs(turned) <= 160 && Math.sign(counts) === Math.sign(turned)) {
        // one steady turn of less than half a circle, a few seconds apart: no guessing needed
        seen = turned / counts;
      } else if (this.k) {
        // anything else only counts when it closely agrees with what is already known
        const expected = this.k * counts;
        const off = wrap180(turned - expected);
        if (Math.abs(expected) >= 25 && this.k * travel <= 1440 && Math.abs(off) <= Math.max(3, 0.03 * Math.abs(expected))) seen = (expected + off) / counts;
      }
      // a value that disagrees with what there is so far settles nothing by itself
      if (seen > 0 && this.k && Math.abs(seen / this.k - 1) > AGREE) seen = null;
    }
    if (seen > 0) {
      this.obs.push(seen);
    } else {
      // No single pair tells, or the value is settled: only the recent pairs together can change it,
      // when several agree among themselves on a clearly different turning speed. Aiming and scopes
      // make the view turn less per count and nothing makes it turn more, so a lower value has to
      // be beyond doubt: many pairs for it and none left that fits the value in use.
      const together = this.solve(this.k ? 4 : 3);
      if (!together) return false;
      if (this.k) {
        const change = median(together) / this.k;
        if (Math.abs(change - 1) <= 0.15) return false;
        if (change < 1 && (together.length < 8 || this.agreeing(this.k) > 0)) return false;
      }
      this.obs = together.slice(-KEEP);
      this.fine = [];
    }
    this.k = median(this.obs);
    this.emit('calibrated', this.k);
    return true;
  }

  // How many of the recent pairs fit a turning speed of k.
  agreeing(k) {
    let n = 0;
    for (const [c, a, d] of this.pairs) {
      const expected = k * c;
      if (Math.abs(expected) < 15 || k * a > 1440) continue;
      if (Math.abs(wrap180(d - expected)) <= Math.max(3, 0.04 * Math.abs(expected))) n++;
    }
    return n;
  }

  // The turning speed most of the recent pairs agree on: each pair says "this many counts turned
  // the view by this much, give or take whole circles". Returns the values of the pairs that agree
  // (at least `min` of them, and clearly more than for any other speed), or null.
  solve(min) {
    const P = this.pairs;
    let best = null;
    const scored = [];
    for (const [c0, , d0] of P) {
      for (const n of [0, -1, 1]) {
        const k = (d0 + 360 * n) / c0;
        if (!(k >= K_RANGE[0] && k <= K_RANGE[1])) continue;
        const ks = [];
        for (const [c, a, d] of P) {
          const expected = k * c;
          if (Math.abs(expected) < 15 || k * a > 1440) continue; // too small a turn to tell, or too much back and forth
          const off = wrap180(d - expected);
          if (Math.abs(off) <= Math.max(3, 0.04 * Math.abs(expected))) ks.push((expected + off) / c);
        }
        scored.push({ k, ks });
        if (!best || ks.length > best.ks.length) best = { k, ks };
      }
    }
    if (!best || best.ks.length < min) return null;
    let other = 0;
    for (const s of scored) if (Math.abs(s.k / best.k - 1) > 0.06 && s.ks.length > other) other = s.ks.length;
    return best.ks.length >= other + 2 ? best.ks : null;
  }

  // The game's sensitivity setting changed: turning speed scales with it.
  rescale(factor) {
    if (!(factor > 0) || !this.k) return;
    this.pairs = [];
    this.fine = [];
    // Sensitivity changes affect only future turns. Don't calibrate across
    // the change or retroactively scale the turn since the last screenshot.
    if (this.base) {
      this.base.yaw = this.yaw();
      this.base.C = this.C;
      this.base.A = this.A;
      this.base.busy = Infinity;
    }
    this.k *= factor;
    this.obs = this.obs.map((o) => o * factor);
    this.emit('calibrated', this.k);
  }
}

// ---- the helper program ---------------------------------------------------------------------

const CSC = ['Framework64', 'Framework'].map((f) => path.join(process.env.WINDIR || 'C:\\Windows', 'Microsoft.NET', f, 'v4.0.30319', 'csc.exe'));

// Builds bin/mousewatch.exe from native/mousewatch.cs when it is missing or older than its source.
// name: 'mousewatch' (listens) or 'shotkey' (presses the screenshot key; only built when asked for)
function ensureHelper(root, name) {
  name = name || 'mousewatch';
  const exe = path.join(root, 'bin', name + '.exe');
  const src = path.join(root, 'native', name + '.cs');
  return new Promise((resolve) => {
    let fresh = false;
    try { fresh = fs.statSync(exe).mtimeMs >= fs.statSync(src).mtimeMs; } catch (e) { fresh = fs.existsSync(exe) && !fs.existsSync(src); }
    if (fresh) return resolve(exe);
    const csc = CSC.find((c) => fs.existsSync(c));
    if (!csc || !fs.existsSync(src)) return resolve(fs.existsSync(exe) ? exe : null);
    fs.mkdirSync(path.dirname(exe), { recursive: true });
    execFile(csc, ['-nologo', '-optimize+', '-platform:anycpu', '-out:' + exe, src], { windowsHide: true }, (err) => resolve(err && !fs.existsSync(exe) ? null : exe));
  });
}

class MouseWatch extends EventEmitter {
  constructor(exe, args) {
    super();
    this.exe = exe;
    this.args = args || [];
    this.child = null;
    this.stopped = true;
    this.restarts = 0;
  }

  report(line) {
    if (line === 'ready') { this.restarts = 0; this.emit('state', 'listening'); return; }
    const [type, value, stamp] = line.split(' ');
    const t = Number(stamp) || Date.now(); // older helpers sent no timestamp
    const n = Number(value);
    if (!Number.isFinite(n)) return;
    if (type === 'd' && n) this.emit('move', n, t);
    else if (type === 's') this.emit('turning', n === 1, t);
    else if (type === 'k') this.emit('keys', n, t);
  }

  start() {
    if (this.child || !this.exe) return;
    this.stopped = false;
    let child;
    try {
      child = spawn(this.exe, this.args, { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
    } catch (e) {
      this.emit('state', 'failed');
      return;
    }
    this.child = child;
    let buf = '';
    child.stdout.setEncoding('ascii');
    child.stdout.on('data', (chunk) => {
      buf += chunk;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i).trim();
        buf = buf.slice(i + 1);
        this.report(line);
      }
    });
    child.on('error', () => {
      if (this.child !== child || child.pid) return; // a running helper reports problems through 'exit'
      this.child = null;                            // could not be started at all: no 'exit' follows
      if (!this.stopped) this.emit('state', 'failed');
    });
    child.on('exit', () => {
      this.child = null;
      if (this.stopped) return;
      this.emit('state', 'stopped');
      if (this.restarts++ < 3) setTimeout(() => { if (!this.stopped) this.start(); }, 2000 * this.restarts);
      else this.emit('state', 'failed');
    });
  }

  stop() {
    this.stopped = true;
    const c = this.child;
    this.child = null;
    if (!c) return;
    try { c.stdin.end(); } catch (e) { /* already gone */ }  // the helper leaves when its input closes
    setTimeout(() => { try { c.kill(); } catch (e) { /* already gone */ } }, 500);
  }
}

module.exports = { FacingModel, MouseWatch, ensureHelper, yawOf, quatOfYaw, wrap180, SHOT_LAG_MS, SPRINT_TURN, AIM_VIEW, SPRINT_MAX, DOUBT, BIG };
