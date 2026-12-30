'use strict';
// Position between fixes.
//
// A fix is a true position: a screenshot, or one of the position lines the game now and then
// writes to its own log. After a fix the position is advanced from what can be known without
// touching the game: which movement keys are held, for how long, and which way the character
// faces (src/facing.js). Walking and sprinting speed are not configured but measured: two fixes
// with a fairly straight run in between show how many metres a second of holding the keys is worth.
//
// Crouching, lying down, the slow walk and aiming are followed from their own keys.
//
// It is an estimate. The keys do not tell about stamina running out, carried weight, a stance
// changed with the mouse wheel, slopes or a wall in the way. estimate().r is the margin: it grows with the distance covered,
// faster while the speed or the facing is less certain, and every fix brings it back to zero.

const { EventEmitter } = require('events');
const { constrain } = require('./collisions');

const KEY = { forward: 1, back: 2, left: 4, right: 8, sprint: 16, duck: 32, prone: 64, walk: 128, jump: 256, aim: 2048 }; // 512 and 1024: see main.js
const ALL_KEYS = 511 | KEY.aim;
// Pace next to walking upright. Measured on 27 Dec 2026, one straight line each: crouch, slow, aim.
// prone is a guess.
const PACE = { crouch: 0.55, prone: 0.17, slow: 0.3, aim: 0.59 };
const DEFAULTS = { walk: 3.0, sprint: 6.5 };        // metres per second until measured
// Sprint diagonals in the recordings are much shallower than walking diagonals.
// Scale sideways input before normalizing, keeping the total speed unchanged.
const SPRINT_SIDE = 0.4;
// The ring is sized by what the checks have shown: the margin worked out from the keys is scaled so
// that the real position fell inside it in about this share of the recent checks (three in four:
// a ring that holds nearly every miss has to be about twice as wide as the usual miss).
const RING = { keep: 40, min: 10, share: 0.75, range: [0.4, 1.6], floor: 1.5 };
const LEGS = 40;          // stretches between two fixes kept for working out the speeds together
const LEGS_MIN = 15;      // that many are needed before they are believed
const LEGS_GAIN = 0.8;    // and the speeds they give must cut the average miss to this part or less
const LIMITS = { walk: [1.2, 4.8], sprint: [4.2, 8.6] }; // the game itself caps running at 4.6 and sprinting near 8
const KEEP = 7;
const MAX_STEP_S = 1;     // a longer gap between steps means the program was not watching
const BREATH_S = 15;      // a sprint longer than this may have run out of stamina
const HISTORY_MS = 20000; // a fix may arrive this late and still be applied to the right moment
const ARM_MS = 400;       // sprint tapped this shortly before forward counts as "sprint forward"
// part of the distance the speed may be off by; with the heading doubt this made the ring hold the
// real position 31 times out of 36 in a recorded raid (see README)
const SHARE = { measured: 0.07, guessed: 0.1 };

const median = (a) => {
  const s = a.slice().sort((x, y) => x - y);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};
// What the margin is made of, in metres: the speed not being exact, the facing not being exact, a
// sprint that may have run out of breath, a stance that may not be the real one, and movement whose
// direction was not known at all. Each part counts with its weight in MARGIN. The weights come
// from two recorded raids (75 checks): the misses went along with the distance covered and with
// the turning done, and not at all with long sprints or with the stance the keys suggested, so
// those two no longer widen the ring.
const MARGIN = { base: 2, speed: 1, turn: 0.5, breath: 0, stance: 0, blind: 1 };
const emptyRun = () => ({ walk: { x: 0, z: 0, t: 0 }, sprint: { x: 0, z: 0, t: 0 }, len: 0, contacts: 0, parts: { speed: 0, turn: 0, breath: 0, stance: 0, blind: 0 }, blind: 0, winded: 0, odd: 0 });
const marginOf = (run) => MARGIN.base + MARGIN.speed * run.parts.speed + MARGIN.turn * run.parts.turn + MARGIN.breath * run.parts.breath + MARGIN.stance * run.parts.stance + MARGIN.blind * run.parts.blind;

class MotionModel extends EventEmitter {
  // saved: { walk, sprint } measured earlier (either may be missing)
  // heading: { yaw(): degrees (0 = +Z, clockwise) or null when unknown, doubt(): degrees it may be off by }
  //          (a plain function is taken as yaw() with no doubt)
  // controls: how the game's keys behave, { sprintToggle, duck, prone, walk, jump, aim } with sprintToggle
  //           true for "tap to sprint" and the others 'press' | 'release' (a tap, acting on the way
  //           down or up) | 'hold' | null (not followed). A plain true/false is sprintToggle alone.
  constructor(saved, heading, controls, sprintDelay = 0) {
    super();
    saved = saved || {};
    // Older fits sometimes saved a crouch-speed value for upright movement.
    // Keep an unusually low value only when confirmed by multiple measurements.
    if (saved.walk && saved.walk <= DEFAULTS.walk * PACE.crouch && !saved.walkConfirmed) {
      saved = { ...saved, walk: null };
    }
    this.speed = { walk: saved.walk > 0 ? saved.walk : DEFAULTS.walk, sprint: saved.sprint > 0 ? saved.sprint : DEFAULTS.sprint };
    this.obs = { walk: saved.walk > 0 ? [saved.walk] : [], sprint: saved.sprint > 0 ? [saved.sprint] : [] };
    this.cap = { walk: LIMITS.walk[1], sprint: LIMITS.sprint[1] };
    this.heading = typeof heading === 'function' ? { yaw: heading, doubt: () => 0 } : heading || { yaw: () => null, doubt: () => 0 };
    this.ctl = {};
    this.sprintToggle = false;
    this.setControls(controls);
    this.stance = 'stand';    // 'stand' | 'crouch' | 'prone', as far as the keys tell
    this.slow = false;        // slow walk switched on
    this.aimOn = false;       // tap-to-aim: whether a tap has raised the sight
    this.poseSetAt = 0;       // when the keys last changed stance or slow walk
    this.sprintOn = false;    // tap-to-sprint: whether a tap has switched sprinting on
    this.sprint = null; // { at: full pace begins, stop: first wall contact } shared by steps of this sprint
    this.sprintDelay = sprintDelay;
    this.sprintSetAt = 0;     // when the keys last changed that
    this.armedAt = null;      // tap-to-sprint: a tap while not running forward
    this.breath = 0;          // seconds of sprinting not yet rested off
    this.keys = 0;
    this.jumpedAt = null;
    this.last = null;         // time the model was last advanced to
    this.histFrom = null;     // steps are complete from this time on
    this.steps = [];          // recent movement, so that a late fix can be put where it belongs
    this.anchor = null;       // last fix: { x, z, t }
    this.pos = null;          // estimated position { x, z }
    this.walls = [];
    this.run = emptyRun();    // what happened since the anchor
    this.legs = [];           // recent stretches between two fixes: { w, s, D }
    // recent checks: how far off the estimate was, as a part of the unscaled margin
    this.ratios = Array.isArray(saved.ring) ? saved.ring.filter((v) => v >= 0 && v < 100).slice(-RING.keep) : [];
    this.scale = 1;
    this.rescale();
  }

  // Set the ring's scale from the recent checks (1 until there are enough of them).
  rescale() {
    if (this.ratios.length < RING.min) { this.scale = 1; return; }
    const s = this.ratios.slice().sort((a, b) => a - b);
    const q = s[Math.min(s.length - 1, Math.floor(s.length * RING.share))];
    this.scale = Math.min(RING.range[1], Math.max(RING.range[0], q));
  }

  // A raid ended or a new one began: nothing is known until the next fix.
  reset() {
    this.anchor = null; this.pos = null; this.run = emptyRun(); this.steps = [];
    this.walls = [];
    this.slowSample = null;
    this.jumpedAt = null;
    this.sprintOn = false; this.armedAt = null; this.breath = 0;
    this.sprint = null;
    this.stance = 'stand'; this.slow = false; this.aimOn = false; // a raid starts upright
  }

  setControls(controls) {
    const c = controls && typeof controls === 'object' ? controls : { sprintToggle: !!controls };
    if (this.sprintToggle !== !!c.sprintToggle) { this.sprintToggle = !!c.sprintToggle; this.sprintOn = false; this.sprint = null; }
    this.ctl = { duck: c.duck || null, prone: c.prone || null, walk: c.walk || null, jump: c.jump || null, aim: c.aim || null };
  }

  // Pace next to walking upright, from stance, slow walk and aiming (sprinting always gets up).
  pace(sprinting) {
    if (sprinting) return 1;
    return (this.stance === 'prone' ? PACE.prone : this.stance === 'crouch' ? PACE.crouch : 1) * Math.min(this.slow ? PACE.slow : 1, this.aiming() ? PACE.aim : 1);
  }

  // Whether the character is taken to be aiming.
  aiming() {
    if (this.sprinting()) return false;
    return this.ctl.aim === 'hold' ? !!(this.keys & KEY.aim) : this.aimOn;
  }

  // The inventory, a menu or another window came up: that takes the sight down.
  lower(t) {
    if (!this.aimOn) return;
    this.advance(t);
    this.aimOn = false;
  }

  // Whether the key called name did its thing with this change of keys.
  fired(name, was) {
    const bit = KEY[name], kind = this.ctl[name];
    const down = !!(this.keys & bit), before = !!(was & bit);
    return kind === 'press' ? down && !before : kind === 'release' ? !down && before : false;
  }

  measured() { return { walk: this.obs.walk.length ? this.speed.walk : null, sprint: this.obs.sprint.length ? this.speed.sprint : null }; }

  moving() { return !!(this.keys & (KEY.forward | KEY.back | KEY.left | KEY.right)); }

  // Whether the character is taken to be sprinting with these keys held.
  sprinting(k) {
    if (k === undefined) k = this.keys;
    if (!(k & KEY.forward) || (k & KEY.back)) return false;
    if (this.sprint?.stop != null) return false;
    return this.sprintToggle ? this.sprintOn : !!(k & KEY.sprint);
  }

  // The key changes immediately. Movement and turn sensitivity follow
  // after the short transition into a sprint.
  atSprintPace(t = this.last) {
    return this.sprinting() && (!this.sprint || t >= this.sprint.at);
  }

  // The movement keys changed at time t (ms). quiet: the change is the game window or its pointer
  // coming or going, not a key being pressed, so nothing is tapped by it.
  setKeys(mask, t, quiet) {
    this.advance(t);
    const wasSprinting = this.sprinting();
    const was = this.keys;
    this.keys = mask & ALL_KEYS;
    if (!this.sprintToggle && !(this.keys & KEY.sprint)) this.sprint = null;
    const stance = this.stance, slow = this.slow;
    if (!quiet) {
      if (this.fired('duck', was)) this.stance = this.stance === 'crouch' ? 'stand' : 'crouch';
      if (this.fired('prone', was)) this.stance = this.stance === 'prone' ? 'stand' : 'prone';
      if (this.fired('jump', was)) { this.stance = 'stand'; this.jumpedAt = t; }
      if (this.fired('walk', was)) this.slow = !this.slow;
      if (this.fired('aim', was)) {
        this.aimOn = !this.aimOn;
        if (this.aimOn && this.sprintToggle) { this.sprintOn = false; this.sprint = null; }
      }
      // Two things the keys do not tell the outcome of: climbing over something (the mouse may not
      // turn the view meanwhile), and a second tap of sprint, which is also what one does when a
      // bush or a wall has ended the sprint.
      if (this.fired('jump', was)) this.emit('unsure', 'jump', t);
      if (this.sprintToggle && this.sprinting() && this.keys & KEY.sprint && !(was & KEY.sprint)) this.emit('unsure', 'sprint', t);
    }
    if (this.ctl.duck === 'hold' && ((this.keys ^ was) & KEY.duck) && this.stance !== 'prone') this.stance = this.keys & KEY.duck ? 'crouch' : 'stand';
    if (this.ctl.walk === 'hold') this.slow = !!(this.keys & KEY.walk);
    this.sprintKeys(was, t, quiet);
    if (!this.sprinting()) {
      if (this.sprint?.stop == null) this.sprint = null;
    } else if (!wasSprinting) this.sprint = { at: t + this.sprintDelay, stop: null };
    // A sprint starts by getting up, lowers the sight and ends the slow walk. (Without the last, one
    // tap of slow walk counted for the next five minutes of a recorded raid; with it the position was
    // typically 5.4 m off instead of 6.6 m over three recordings.)
    if (this.sprinting()) { this.stance = 'stand'; this.aimOn = false; this.slow = false; }
    if (this.stance !== stance || this.slow !== slow) this.poseSetAt = t;
  }

  sprintKeys(was, t, quiet) {
    if (!this.sprintToggle) return;
    const forward = (this.keys & KEY.forward) && !(this.keys & KEY.back);
    const tapped = !quiet && (this.keys & KEY.sprint) && !(was & KEY.sprint);
    if ((!forward || tapped) && this.sprint?.stop != null) {
      this.sprintOn = false;
      this.sprint = null;
    }
    const before = this.sprintOn;
    if (!forward) {
      this.sprintOn = false;                       // letting go of forward ends a sprint
      if (tapped) this.armedAt = t;
    } else if (tapped) {
      // A tap while running forward switches it on or off. A jump can end the sprint, but often does
      // not. A tap after one is made to run on: reading it as a stop left the sprint inverted until
      // forward was released. In the recorded raids this improved several positions and made none worse.
      const again = this.sprintOn && this.sprint && this.jumpedAt != null && this.jumpedAt > this.sprint.at - this.sprintDelay;
      if (again) this.sprint = { at: t + this.sprintDelay, stop: null };
      this.sprintOn = again || !this.sprintOn;
      this.armedAt = null;
    } else if (this.armedAt != null) {
      if (t - this.armedAt <= ARM_MS) this.sprintOn = true; // tapped just before pressing forward
      this.armedAt = null;
    }
    if (tapped || this.sprintOn !== before) this.sprintSetAt = t;
  }

  // What the game itself said the character was doing at time t (a line in its log), and the
  // speed it allows in that state.
  // Call it before fix() for the same line: the steps made since are counted at the right pace.
  sync(state, limit, t) {
    const kind = state === 'Sprint' ? 'sprint' : state === 'Run' ? 'walk' : null;
    if (kind && limit >= LIMITS[kind][0] && limit <= LIMITS[kind][1]) this.cap[kind] = limit;
    if (this.poseSetAt <= t) {
      // lying down is the one stance the game names
      const prone = /Prone/.test(state) && state !== 'Prone2Stand';
      const stance = prone ? 'prone' : this.stance === 'prone' && kind ? 'stand' : this.stance;
      if (stance !== this.stance) {
        this.stance = stance;
        for (const s of this.steps) if (s.t > t && s.kind === 'walk') s.nextPace = this.pace(false);
      }
    }
    if (!this.sprintToggle || !kind || this.sprintSetAt > t) return; // the keys have had their say since
    const forward = (this.keys & KEY.forward) && !(this.keys & KEY.back);
    this.sprintOn = kind === 'sprint' && !!forward;
    this.sprint = this.sprintOn ? { at: t, stop: null } : null;
    if (this.sprintOn) this.stance = 'stand';
    for (const s of this.steps) if (s.t > t && s.fwd) {
      s.sprint = this.sprint;
      s.nextKind = kind; s.nextPace = this.pace(kind === 'sprint');
    }
  }

  // Keep the original controls so a delayed heading can also recover a blind step.
  orient(step) {
    const yaw = this.heading.yaw(step.c, step.a);
    step.blind = yaw == null;
    if (step.blind) return;
    const a = yaw * Math.PI / 180, sin = Math.sin(a), cos = Math.cos(a);
    const side = step.s * (step.kind === 'sprint' ? SPRINT_SIDE : 1);
    const scale = step.dt * step.pace / Math.sqrt(step.f * step.f + side * side);
    step.ux = (sin * step.f + cos * side) * scale;
    step.uz = (cos * step.f - sin * side) * scale;
    const doubt = Math.min(180, Math.max(0, this.heading.doubt(step.c, step.a) || 0));
    step.turn = 2 * Math.sin(doubt * Math.PI / 360);
  }

  // Move the estimate forward to time t with the keys held since the last call. true if it moved.
  advance(t) {
    if (this.last == null) { this.last = t; this.histFrom = t; return false; }
    if (this.sprint && t - this.last <= MAX_STEP_S * 1000) {
      const start = this.sprint.at;
      if (this.last < start && start < t) this.advance(start);
    }
    const dt = (t - this.last) / 1000;
    if (!(dt > 0)) return false;
    const sprinting = this.atSprintPace();
    this.last = t;
    const k = this.keys;
    if (!sprinting) this.breath = Math.max(0, this.breath - dt); // resting, whatever the length of the gap
    if (dt > MAX_STEP_S) {
      // nobody watched this stretch: if movement keys were down, where it led is not known
      if (this.moving()) {
        this.histFrom = t; this.steps = [];
        if (this.pos) { const lost = this.speed[sprinting ? 'sprint' : 'walk'] * Math.min(dt, 60); this.run.blind += lost; this.run.parts.blind += lost; }
      }
      return false;
    }
    const f = (k & KEY.forward ? 1 : 0) - (k & KEY.back ? 1 : 0);
    const s = (k & KEY.right ? 1 : 0) - (k & KEY.left ? 1 : 0);
    if (!f && !s) return false;
    const kind = sprinting ? 'sprint' : 'walk';
    const pace = this.pace(sprinting);
    const step = { t, dt, kind, pace, f, s, fwd: f > 0, jump: !!(k & KEY.jump), jumpedAt: this.jumpedAt,
      sprint: f > 0 ? this.sprint : null, c: this.heading.source?.C, a: this.heading.source?.A,
      ux: 0, uz: 0, turn: 0, blind: false, extra: 0, winded: false };
    this.orient(step);
    if (sprinting) {
      this.breath += dt;
      // a long sprint may have ended early (out of stamina) without any key saying so
      if (this.breath > BREATH_S) { step.winded = true; step.extra = (this.speed.sprint - this.speed.walk) * dt; }
    }
    this.steps.push(step);
    while (this.steps.length && this.steps[0].t < t - HISTORY_MS) { this.histFrom = this.steps[0].t; this.steps.shift(); }
    if (!this.pos) return false;
    this.apply(step);
    if (step.hit && step.sprint) step.sprint.stop ??= t;
    return true;
  }

  // Add one step to the position and to the account of the run since the last fix.
  apply(step, sign = 1) {
    const v = this.speed[step.kind];
    const dist = sign * v * step.dt * step.pace;
    // a stance followed from the keys may not be the real one: the margin takes the difference
    if (step.pace < 1) { this.run.odd += sign * step.dt; this.run.parts.stance += sign * v * step.dt * (1 - step.pace); }
    if (step.blind) {
      this.run.blind += dist;
      this.run.parts.blind += dist;
    } else {
      const dx = step.ux * v, dz = step.uz * v;
      let travelled = dist;
      if (sign > 0) {
        if (this.walls.guide) {
          step.beforeAssist = this.run.assist;
          const jumped = step.jump || (step.jumpedAt != null && step.jumpedAt >= this.anchor.t);
          this.run.assist = this.walls.guide(this.pos, dx, dz, this.run, jumped);
        }
        const end = this.walls.guide ? null : constrain(this.pos, dx, dz, this.walls);
        step.hit = end && { ...this.pos, distance: Math.hypot(end.x - this.pos.x, end.z - this.pos.z) };
        if (end) this.pos = end;
        else { this.pos.x += dx; this.pos.z += dz; }
      } else if (step.hit) {
        this.pos.x = step.hit.x;
        this.pos.z = step.hit.z;
      } else {
        if (this.walls.guide) this.run.assist = step.beforeAssist;
        this.pos.x -= dx; this.pos.z -= dz;
      }
      if (step.hit) {
        this.run.contacts += sign;
        travelled = sign * step.hit.distance;
      }
      const part = this.run[step.kind];
      part.x += sign * step.ux; part.z += sign * step.uz; part.t += sign * step.dt;
      this.run.len += travelled;
      this.run.parts.speed += dist * (this.obs[step.kind].length ? SHARE.measured : SHARE.guessed);
      this.run.parts.turn += dist * step.turn;
      this.run.parts.breath += sign * step.extra;
    }
    if (step.winded) this.run.winded += sign * step.dt;
  }

  // The true position (x, z) at time t. learn=false when it should not be used for measuring.
  // Returns null when the fix is too old to be placed, otherwise how the estimate compared:
  // { moved, err, r, secs } with err null when there was no estimate to compare.
  fix(x, z, t, learn, newHeading = false, walls = []) {
    if (this.last == null || t > this.last) this.advance(t);
    if (this.histFrom != null && t < this.histFrom - 50) return null; // from before the keys were watched
    if (this.anchor && t <= this.anchor.t) return null;               // older than what is already known
    // steps made after the moment of truth stay on top of it
    let first = this.steps.length;
    while (first && this.steps[first - 1].t > t) first--;
    const late = this.steps.slice(first);
    // Undo whole steps first. Scaling an already clipped displacement would
    // place contact too early when capture falls partway through a step.
    if (this.pos) for (let i = late.length - 1; i >= 0; i--) this.apply(late[i], -1);
    const edge = late[0];
    if (edge && edge.t - t < edge.dt * 1000) {
      const fraction = (edge.t - t) / (edge.dt * 1000);
      const before = 1 - fraction;
      if (this.pos) {
        const prefix = { ...edge, dt: edge.dt * before, ux: edge.ux * before, uz: edge.uz * before, extra: edge.extra * before };
        this.apply(prefix);
        if (prefix.hit && prefix.sprint?.stop === edge.t) prefix.sprint.stop = t;
      }
      edge.dt *= fraction; edge.ux *= fraction; edge.uz *= fraction; edge.extra *= fraction;
    }
    let check = { moved: 0, err: null, r: 0, secs: 0 };
    if (this.anchor && this.pos) {
      const then = this.pos, run = this.run;
      if (run.odd < 1e-9) run.odd = 0;
      if (run.winded < 1e-9) run.winded = 0;
      const est = this.estimate();
      // said: how far the keys had the character go; went: how far it really went; bend: the angle
      // between the two ways (degrees), when both are long enough to have one
      const ex = then.x - this.anchor.x, ez = then.z - this.anchor.z, dx = x - this.anchor.x, dz = z - this.anchor.z;
      const said = Math.hypot(ex, ez), went = Math.hypot(dx, dz);
      const bend = said > 3 && went > 3 ? (Math.atan2(ex * dz - ez * dx, ex * dx + ez * dz) * 180) / Math.PI : null;
      check = { moved: Math.max(0, run.len), err: Math.hypot(est.x - x, est.z - z), r: est.r, secs: (t - this.anchor.t) / 1000, said, went, bend, parts: Object.assign({}, est.parts) };
      check.collided = run.contacts > 0;
      if (run.assist?.contact) check.assisted = true;
      if (this.walls.pending) check.departed = run.assist?.pending === false;
      // what the ring should have been: remember how the miss compared with the unscaled margin
      if (learn !== false && est && est.r0 > 0 && check.moved >= 5 && check.secs <= 40) {
        this.ratios.push(Math.round(Math.min(5, check.err / est.r0) * 100) / 100);
        if (this.ratios.length > RING.keep) this.ratios.shift();
        this.rescale();
        this.emit('ring', this.ratios.slice(), this.scale);
      }
      // Tap-to-sprint can stay latched after a collision or exhaustion. Only
      // release it if the same tap is still active and a straight stretch fits
      // ordinary running far better. Never override held keys or a log sync.
      const sprint = run.sprint;
      const walkDistance = said - (this.speed.sprint - this.speed.walk) * Math.hypot(sprint.x, sprint.z);
      if (!check.collided && newHeading && this.sprintToggle && this.sprinting() && t - this.sprintSetAt >= 4000 &&
          check.secs <= 20 && sprint.t >= 0.7 * check.secs && run.blind < 0.5 &&
          said >= 20 && said >= 0.85 * run.len && bend != null && Math.abs(bend) <= 15 &&
          went < 0.65 * said && Math.abs(went - walkDistance) <= 0.3 * (said - went)) {
        this.sprintOn = false;
        this.sprint = null;
        this.sprintSetAt = t;
        this.breath = 0;
        this.heading.source?.replaySprint(t, late, false);
        for (const step of late) if (step.kind === 'sprint') {
          step.sprint = null;
          step.nextKind = 'walk'; step.nextPace = this.pace(false);
          step.winded = false; step.extra = 0;
        }
        check.sprintEnded = true;
      }
      if (learn !== false && !check.sprintEnded && !check.collided) {
        this.learn(run, x - this.anchor.x, z - this.anchor.z, t - this.anchor.t);
        this.addLeg(run, x - this.anchor.x, z - this.anchor.z, t - this.anchor.t);
      }
    }
    // Resolving a live guide can close the previous map or change the
    // pending departure. Only do it after accepting the timestamp and
    // finishing any rewind against the previous guide.
    const nextWalls = typeof walls === 'function' ? walls() : walls;
    this.anchor = { x, z, t };
    this.pos = { x, z };
    this.walls = nextWalls;
    this.run = emptyRun();
    this.steps = late;
    this.replaySteps(late, newHeading);
    return check;
  }

  replaySteps(late, newHeading) {
    let turnsChanged = false;
    for (const s of late) {
      const sprint = s.sprint;
      const stopped = sprint?.stop != null && sprint.stop < s.t;
      if (stopped && (s.nextKind || s.kind) === 'sprint') {
        s.nextKind = 'walk'; s.nextPace = 1;
        s.winded = false; s.extra = 0;
      } else if (sprint && !stopped && s.t > sprint.at && s.kind === 'walk' && !s.nextKind) {
        s.nextKind = 'sprint'; s.nextPace = 1;
      }
      if (newHeading || s.nextPace != null || turnsChanged) {
        s.kind = s.nextKind || s.kind;
        s.pace = s.nextPace ?? s.pace;
        s.nextPace = s.nextKind = null;
        this.orient(s);
      }
      this.apply(s);
      if (!sprint || stopped) continue;
      const wasContact = sprint.stop === s.t;
      if (wasContact === !!s.hit) continue;
      // Reclassify turns only for this sprint, even if Shift was released
      // and pressed again between capture and delivery.
      sprint.stop = s.hit ? s.t : null;
      const until = late.findLast(step => step.sprint === sprint).t;
      this.heading.source?.replaySprint(Math.max(s.t, sprint.at), late, !s.hit, until);
      turnsChanged = true;
    }
  }

  // run: the account of what the keys did between two fixes; dx, dz: how far the fixes are apart.
  learn(run, dx, dz, ms) {
    const w = run.walk, s = run.sprint;
    const T = w.t + s.t;
    const D = Math.hypot(dx, dz);
    if (ms > 120000 || T < 3 || D < 10 || run.winded || run.odd || run.blind > 0.5) return false;
    // the keys have to describe one fairly straight run...
    if (Math.hypot(w.x + s.x, w.z + s.z) < 0.85 * T) return false;
    // ...that points where the character actually went...
    const px = w.x * this.speed.walk + s.x * this.speed.sprint, pz = w.z * this.speed.walk + s.z * this.speed.sprint;
    const P = Math.hypot(px, pz);
    if (!(P > 0) || (px * dx + pz * dz) / (P * D) < Math.cos((20 * Math.PI) / 180)) return false;
    // ...at one pace: a mix of walking and sprinting cannot be split into two speeds
    const kind = s.t >= 0.9 * T ? 'sprint' : w.t >= 0.9 * T ? 'walk' : null;
    if (!kind) return false;
    const other = kind === 'sprint' ? 'walk' : 'sprint';
    const ux = dx / D, uz = dz / D;
    const along = run[kind].x * ux + run[kind].z * uz;
    if (!(along > 0)) return false;
    const seen = (D - this.speed[other] * (run[other].x * ux + run[other].z * uz)) / along;
    if (!(seen >= LIMITS[kind][0] && seen <= this.cap[kind] * 1.02)) return false;
    // sprinting is clearly faster than running; a value that says otherwise means the pace was misread
    if (this.obs[other].length && (kind === 'sprint' ? seen < 1.2 * this.speed.walk : seen > this.speed.sprint / 1.2)) return false;
    if (kind === 'walk' && seen <= DEFAULTS.walk * PACE.crouch) {
      if (!this.slowSample || Math.abs(seen / this.slowSample - 1) > 0.1) {
        this.slowSample = seen;
        return false;
      }
    }
    if (kind === 'walk') this.slowSample = null;
    this.obs[kind].push(seen);
    if (this.obs[kind].length > KEEP) this.obs[kind].shift();
    this.speed[kind] = median(this.obs[kind]);
    this.emit('measured', this.measured());
    return true;
  }

  // Real movement is rarely one straight run at one pace, so most stretches between two fixes
  // teach nothing by themselves. Together they do: each says "this long running that way and this
  // long sprinting that way ended up there", and the two speeds that put the estimates closest to
  // where the fixes really were are worked out (the fifth that fits worst is left out, twice).
  // They are only taken when they describe all the stretches clearly better than the speeds in
  // use: in a recorded raid the fit moved a lot between one half of the stretches and the other.
  addLeg(run, dx, dz, ms) {
    const D = Math.hypot(dx, dz), T = run.walk.t + run.sprint.t;
    if (ms < 3000 || ms > 40000 || T < 2 || D < 5 || run.odd || run.winded || run.blind > 0.5) return false;
    this.legs.push({ wx: run.walk.x, wz: run.walk.z, sx: run.sprint.x, sz: run.sprint.z, dx, dz });
    if (this.legs.length > LEGS) this.legs.shift();
    if (this.legs.length < LEGS_MIN) return false;
    let W = 0, S = 0;
    for (const r of this.legs) { W += Math.hypot(r.wx, r.wz); S += Math.hypot(r.sx, r.sz); }
    const only = S < 0.1 * (W + S) ? 'walk' : W < 0.1 * (W + S) ? 'sprint' : null; // hardly any of the other pace
    const miss = (r, vw, vs) => Math.hypot(vw * r.wx + vs * r.sx - r.dx, vw * r.wz + vs * r.sz - r.dz);
    const fit = (list) => {
      let a = 0, b = 0, c = 0, p = 0, q = 0;
      for (const r of list) {
        a += r.wx * r.wx + r.wz * r.wz; b += r.wx * r.sx + r.wz * r.sz; c += r.sx * r.sx + r.sz * r.sz;
        p += r.wx * r.dx + r.wz * r.dz; q += r.sx * r.dx + r.sz * r.dz;
      }
      if (only === 'walk') return a > 0 ? [(p - b * this.speed.sprint) / a, this.speed.sprint] : null;
      if (only === 'sprint') return c > 0 ? [this.speed.walk, (q - b * this.speed.walk) / c] : null;
      const det = a * c - b * b;
      return det > 1e-6 * a * c ? [(p * c - q * b) / det, (q * a - p * b) / det] : null;
    };
    let rows = this.legs.slice();
    let v = fit(rows);
    for (let pass = 0; pass < 2 && v; pass++) {
      const [vw, vs] = v;
      rows = rows.slice().sort((x, y) => miss(x, vw, vs) - miss(y, vw, vs)).slice(0, Math.ceil(rows.length * 0.8));
      v = fit(rows);
    }
    if (!v) return false;
    const [vw, vs] = v;
    if (!(vw >= LIMITS.walk[0] && vw <= this.cap.walk * 1.02 && vs >= LIMITS.sprint[0] && vs <= this.cap.sprint * 1.02 && vs >= 1.2 * vw)) return false;
    const mean = (x, y) => this.legs.reduce((sum, r) => sum + miss(r, x, y), 0) / this.legs.length;
    if (mean(vw, vs) > LEGS_GAIN * mean(this.speed.walk, this.speed.sprint)) return false;
    if (only !== 'sprint') { this.speed.walk = vw; this.obs.walk = [vw]; }
    if (only !== 'walk') { this.speed.sprint = vs; this.obs.sprint = [vs]; }
    this.emit('measured', this.measured());
    return true;
  }

  // { x, z, r, moved }: r (metres) is how far off the estimate may be; null before any fix.
  estimate() {
    if (!this.pos) return null;
    const moved = this.run.len + this.run.blind;
    const r0 = moved > 0.5 || this.run.contacts ? Math.min(400, marginOf(this.run)) : 0;
    const offset = this.walls.guide && this.run.assist;
    return { x: this.pos.x + (offset?.x || 0), z: this.pos.z + (offset?.z || 0), r: r0 ? Math.max(RING.floor, this.scale * r0) : 0, r0, parts: this.run.parts, moved: this.run.len,
      blocked: this.moving() && !!(this.steps.at(-1)?.hit || offset?.blocked) };
  }
}

// ---- which keys move the character (from the game's own control settings) ---------------------

// Unity key names -> Windows virtual-key codes
function vkOf(name) {
  const n = String(name || '');
  if (/^[A-Z]$/.test(n)) return n.charCodeAt(0);
  let m;
  if ((m = /^Alpha(\d)$/.exec(n))) return 48 + +m[1];
  if ((m = /^Keypad(\d)$/.exec(n))) return 96 + +m[1];
  if ((m = /^F(\d{1,2})$/.exec(n)) && +m[1] >= 1 && +m[1] <= 24) return 111 + +m[1];
  const table = {
    LeftShift: 160, RightShift: 161, LeftControl: 162, RightControl: 163, LeftAlt: 164, RightAlt: 165,
    Space: 32, CapsLock: 20, Tab: 9, UpArrow: 38, DownArrow: 40, LeftArrow: 37, RightArrow: 39,
    Mouse0: 1, Mouse1: 2, Mouse2: 4, Mouse3: 5, Mouse4: 6,
    Pause: 19, Print: 44, PrintScreen: 44, SysReq: 44, ScrollLock: 145, Numlock: 144, Insert: 45, Delete: 46, Home: 36, End: 35,
    PageUp: 33, PageDown: 34, Backspace: 8, Return: 13, BackQuote: 192, Minus: 189, Equals: 187,
    LeftBracket: 219, RightBracket: 221, Backslash: 220, Semicolon: 186, Quote: 222, Comma: 188, Period: 190, Slash: 191,
    KeypadDivide: 111, KeypadMultiply: 106, KeypadMinus: 109, KeypadPlus: 107, KeypadPeriod: 110,
  };
  return Object.hasOwn(table, n) ? table[n] : 0;
}

const DEFAULT_KEYS = [[87], [83], [65], [68], [160], [], [], [], []]; // W, S, A, D, left Shift; stance keys only when known
const KEY_NAMES = { Sprint: 4, Duck: 5, Prone: 6, Walk: 7, Jump: 8 };
const PRESS_TYPES = { Press: 'press', Release: 'release', Continuous: 'hold' };

// Both slots in Tarkov's controls are valid. Keep their order, ignoring chords and mouse buttons.
function shotKeysOf(control) {
  const keys = [];
  if (!Array.isArray(control?.keyBindings)) return keys;
  for (const key of control.keyBindings) {
    if (!/^(make|take)?screenshot$/i.test(key?.keyName) || /double/i.test(key.pressType) || !Array.isArray(key.variants)) continue;
    for (const v of key.variants) {
      if (!v || v.isAxis) continue;
      const codes = Array.isArray(v.keyCode) ? v.keyCode : [v.keyCode];
      if (codes.length !== 1 || typeof codes[0] !== 'string' || /^Mouse/.test(codes[0])) continue;
      const name = /^f\d+$/i.test(codes[0]) ? codes[0].toUpperCase() : codes[0];
      const vk = vkOf(name);
      if (vk && !keys.some(k => k.vk === vk)) keys.push({ vk, name });
    }
  }
  return keys;
}
function shotKeyOf(control) { return shotKeysOf(control)[0] || null; }

// How the game's movement keys behave, for MotionModel: tap or hold, acting on the way down or up.
function controlsOf(control) {
  const out = { sprintToggle: sprintIsToggle(control), duck: null, prone: null, walk: null, jump: null, aim: null };
  try {
    for (const key of control.keyBindings || []) {
      const name = String(key.keyName || '').toLowerCase();
      if (name in out && name !== 'sprinttoggle' && (KEY_NAMES[key.keyName] != null || key.keyName === 'Aim')) out[name] = PRESS_TYPES[key.pressType] || null;
    }
  } catch (e) { /* nothing followed */ }
  return out;
}

// Whether the game is set to "tap to sprint" (press type "Press") rather than "hold to sprint".
function sprintIsToggle(control) {
  try {
    const key = (control.keyBindings || []).find((k) => k.keyName === 'Sprint');
    return !!key && key.pressType === 'Press';
  } catch (e) { return false; }
}

// control: the parsed Control.ini of the game. Returns [forward, back, left, right, sprint, crouch,
// prone, slow walk, jump], each a list of virtual-key codes. Bindings that need two keys at once
// are left out.
function moveKeys(control) {
  const out = [[], [], [], [], [], [], [], [], []];
  const single = (side) => {
    const codes = side && Array.isArray(side.keyCode) ? side.keyCode : [];
    return codes.length === 1 ? vkOf(codes[0]) : 0;
  };
  try {
    for (const axis of control.axisBindings || []) {
      const slots = axis.axisName === 'MoveY' ? [0, 1] : axis.axisName === 'MoveX' ? [3, 2] : null;
      if (!slots) continue;
      for (const pair of axis.pairs || []) {
        const p = single(pair.positive), n = single(pair.negative);
        if (p) out[slots[0]].push(p);
        if (n) out[slots[1]].push(n);
      }
    }
    for (const key of control.keyBindings || []) {
      const slot = KEY_NAMES[key.keyName];
      if (slot == null) continue;
      for (const v of key.variants || []) { const vk = single(v); if (vk && !v.isAxis) out[slot].push(vk); }
    }
  } catch (e) { /* fall back below */ }
  return out.map((list, i) => (list.length ? Array.from(new Set(list)) : DEFAULT_KEYS[i]));
}

// The keys or mouse buttons that aim, as virtual-key codes; those that need two keys at once are left out.
function aimKeysOf(control) {
  const out = [];
  try {
    const key = (control.keyBindings || []).find((k) => k && k.keyName === 'Aim');
    if (!key || !PRESS_TYPES[key.pressType]) return out;
    for (const v of key.variants || []) {
      const codes = v && !v.isAxis && Array.isArray(v.keyCode) ? v.keyCode : [];
      const vk = codes.length === 1 ? vkOf(codes[0]) : 0;
      if (vk && !out.includes(vk)) out.push(vk);
    }
  } catch (e) { /* not followed */ }
  return out;
}

// The key that drops the backpack, and whether the game wants it pressed twice:
// { vks (both slots of the game's settings), name, double, release (acts when the key goes up),
// timeout (seconds between the two presses) } or null.
function packKeyOf(control) { return tapKeyOf(control, 'DropBackpack'); }
// The key that shows the raid's time and exit list (O twice, unless bound otherwise): same form.
function exitsKeyOf(control) { return tapKeyOf(control, 'WatchTimerAndExits'); }
function tapKeyOf(control, keyName) {
  try {
    const key = (control.keyBindings || []).find((k) => k.keyName === keyName);
    const timeout = control.DoubleClickTimeout > 0 ? +control.DoubleClickTimeout : 0.3;
    const vks = [];
    let name = null;
    for (const v of (key && key.variants) || []) {
      const codes = Array.isArray(v.keyCode) ? v.keyCode : [];
      if (codes.length !== 1 || v.isAxis) continue;
      const vk = vkOf(codes[0]);
      if (!vk) continue;
      name = name || codes[0];
      if (!vks.includes(vk)) vks.push(vk);
    }
    if (name) return { vks, name, double: key.pressType === 'DoubleClick', release: key.pressType === 'Release', timeout };
  } catch (e) { /* unknown */ }
  return null;
}

module.exports = { MotionModel, moveKeys, aimKeysOf, controlsOf, shotKeysOf, shotKeyOf, packKeyOf, exitsKeyOf, sprintIsToggle, vkOf, KEY, DEFAULTS, SHARE, RING, MARGIN, BREATH_S, PACE, SPRINT_SIDE };
