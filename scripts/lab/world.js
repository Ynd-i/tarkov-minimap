'use strict';

const { KEY } = require('../../src/motion');
const { SPT, updateStamina, turnFactor } = require('./stamina');

// Keep the synthetic world independent of the production estimator's tuning.
const STEP_MS = 50;
const DEFAULTS = {
  k: 0.1, walk: 3, sprint: 6.5, sprintScale: 0.5, sprintCap: 420, sprintDelay: 150,
  ...SPT, spt: 0, startPercent: 100, curve: 1,
};
const HALF = 0.3;
const radians = degrees => degrees * Math.PI / 180;

// Fractions of the segment inside a box. Expand the box by the player's half-width
// when moving, and use the exact box for the throw.
function span(p, d, lo, hi) {
  if (d === 0) return p > lo && p < hi ? [-Infinity, Infinity] : [Infinity, -Infinity];
  return d > 0 ? [(lo - p) / d, (hi - p) / d] : [(hi - p) / d, (lo - p) / d];
}

function crossing(x, z, dx, dz, w, pad) {
  const [ax, bx] = span(x, dx, w.x1 - pad, w.x2 + pad);
  const [az, bz] = span(z, dz, w.z1 - pad, w.z2 + pad);
  const enter = Math.max(ax, az, 0), leave = Math.min(bx, bz, 1);
  return enter < leave ? { enter, leave, side: ax > az } : null;
}

function move({ x, z }, dx, dz, walls) {
  // Keep tiny sine/cosine residuals from nudging a parallel slide inside a wall.
  if (Math.abs(dx) < 1e-12) dx = 0;
  if (Math.abs(dz) < 1e-12) dz = 0;
  // At most two contacts. After the first, only motion along that face remains.
  let blocked = false;
  for (let i = 0; i < 2 && (dx || dz); i++) {
    let first = null;
    for (const w of walls) {
      const hit = crossing(x, z, dx, dz, w, HALF);
      if (hit && (!first || hit.enter < first.enter)) first = { ...hit, w };
    }
    if (!first) break;
    blocked = true;
    const { enter, side, w } = first;
    if (side) {
      x = dx > 0 ? w.x1 - HALF : w.x2 + HALF;
      z += dz * enter;
      dx = 0;
      dz *= 1 - enter;
    } else {
      z = dz > 0 ? w.z1 - HALF : w.z2 + HALF;
      x += dx * enter;
      dz = 0;
      dx *= 1 - enter;
    }
  }
  return { x: x + dx, z: z + dz, blocked };
}

function step(pose, keys, counts, walls = [], profile = DEFAULTS) {
  const forward = (keys & KEY.forward ? 1 : 0) - (keys & KEY.back ? 1 : 0);
  const side = (keys & KEY.right ? 1 : 0) - (keys & KEY.left ? 1 : 0);
  // A collision or exhaustion locks out sprint (-1) until Shift is released.
  const stamina = profile.spt === 1 ? pose.stamina ?? profile.capacity * profile.startPercent / 100 : null;
  const held = !!(keys & KEY.sprint);
  const canSprint = held && forward > 0 && pose.sprintMs >= 0 && stamina !== 0;
  const running = canSprint && pose.sprintMs >= profile.sprintDelay;
  const aiming = !canSprint && !!(keys & KEY.aim);
  const pace = (!canSprint && (keys & KEY.duck) ? 0.55 : 1) * (aiming ? 0.59 : 1);
  const speed = running ? profile.sprint : profile.walk * pace;
  const distance = forward || side ? speed * STEP_MS / 1000 : 0;
  const direction = radians(pose.yaw) + Math.atan2(side * (running ? 0.4 : 1), forward);
  const next = move(pose, Math.sin(direction) * distance, Math.cos(direction) * distance, walls);

  if (stamina !== null) next.stamina = updateStamina(stamina, running, STEP_MS / 1000, profile);
  const stopped = forward > 0 && (next.blocked || stamina === 0 || next.stamina === 0);
  let sprintMs = canSprint ? pose.sprintMs + STEP_MS : 0;
  if (held && (pose.sprintMs < 0 || stopped)) sprintMs = -1;
  const sprinting = canSprint && sprintMs >= profile.sprintDelay;
  const factor = sprinting && stamina !== null ? turnFactor(next.stamina, profile) : 1;
  if (stamina !== null) next.turnFactor = factor;
  let turn = counts * profile.k;
  if (sprinting) {
    const limit = profile.sprintCap * STEP_MS / 1000 * factor;
    turn = Math.max(-limit, Math.min(limit, turn * profile.sprintScale * factor));
  } else if (aiming || (stamina !== null && stopped && (keys & KEY.aim))) turn *= 0.478;
  const yaw = ((pose.yaw + turn) % 360 + 540) % 360 - 180;
  return { ...next, yaw, sprintMs, sprinting };
}

// Illustrative game curve only. Skill (0-50) and elevation (0-90 degrees)
// set an arbitrary range and peak. Stop at the first contact, without bounces.
function toss({ x, z, yaw }, angle, skill, walls = []) {
  const a = radians(angle);
  const range = angle === 90 ? 0 : (18 + 0.24 * skill) * Math.cos(a) * (0.35 + 1.5 * Math.sin(a));
  const dx = Math.sin(radians(yaw)) * range, dz = Math.cos(radians(yaw)) * range;
  const peak = 1.5 + 6 * Math.sin(a);
  // Height = peak * (1 - u^2), from a release height of 1.5 to ground at u = 1.
  const start = -Math.sqrt(1 - 1.5 / peak);
  let stop = 1;
  for (const w of walls) {
    const hit = crossing(x, z, dx, dz, w, 0);
    if (!hit) continue;
    const u = start + hit.enter * (1 - start);
    if (peak * (1 - u * u) <= w.height) stop = Math.min(stop, hit.enter);
    else {
      const top = (Math.sqrt(1 - w.height / peak) - start) / (1 - start);
      if (top <= hit.leave) stop = Math.min(stop, top);
    }
  }
  return { x: x + dx * stop, z: z + dz * stop, distance: range * stop, hit: stop < 1 ? 'wall' : 'ground' };
}

module.exports = { STEP_MS, DEFAULTS, step, toss };
