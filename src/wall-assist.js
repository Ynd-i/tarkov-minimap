'use strict';

const { HALF_WIDTH } = require('./collisions');

// A static wall can be an open door, or on a floor the player has left.
// Maintain a bounded adjustment to the marker, independent of the key-only
// position used for learning speed, sprint state and sensitivity.
const MAX_ADJUSTMENT = 1.5;

function wallAssist(geometry) {
  function guide(pos, dx, dz, run, jumping = false) {
    const prev = run.assist;
    if (prev?.done) return prev;
    const x = prev?.x || 0, z = prev?.z || 0;
    const distance = Math.hypot(dx, dz);
    // Let go if a jump, missed input, sustained motion through the wall or
    // accumulated speed/heading uncertainty makes the wall ambiguous.
    const doubt = run.parts.speed + 0.5 * run.parts.turn;
    if (!prev?.releasing && !jumping && !run.blind && doubt < MAX_ADJUSTMENT) {
      const end = geometry.constrain({ x: pos.x + x, z: pos.z + z }, dx, dz);
      if (!end) return prev?.blocked ? { ...prev, blocked: false } : prev;
      const ox = end.x - (pos.x + dx), oz = end.z - (pos.z + dz);
      if (Math.hypot(ox, oz) <= MAX_ADJUSTMENT) return { x: ox, z: oz, contact: true, blocked: true };
    }
    // Recover at most one extra metre per metre moved. No stationary drift.
    const gap = Math.hypot(x, z);
    if (gap <= distance) return { x: 0, z: 0, contact: !!prev?.contact, done: true };
    const scale = 1 - distance / gap;
    return { x: x * scale, z: z * scale, contact: true, releasing: true };
  }
  return { guide };
}

// An uncertain fix may touch a wall at its edge. Let the unmodified input
// walk out by at most one body diameter. Keep all state on the run so a late
// fix can rewind an accepted or rejected departure exactly.
function startAssist(geometry, x, z) {
  if (!geometry) return null;
  if (geometry.startable(x, z)) return wallAssist(geometry);
  const limit = 2 * HALF_WIDTH;
  const clear = geometry.departure?.(x, z, limit);
  if (!clear) return null;
  const assist = wallAssist(geometry);
  function guide(pos, dx, dz, run, jumping = false) {
    const prev = run.assist;
    if (prev?.done) return prev;
    if (prev && !prev.pending) {
      const next = assist.guide(pos, dx, dz, run, jumping);
      // Remember clearance through later contact or release. A replay may
      // rewind this step and must count only intervals that actually cleared.
      return next === prev ? prev : { ...next, pending: false };
    }
    const remaining = limit - run.len - Math.hypot(dx, dz);
    if (!jumping && !run.blind && remaining >= -1e-12 &&
        run.parts.speed + 0.5 * run.parts.turn < MAX_ADJUSTMENT) {
      const ready = clear(pos, dx, dz);
      if (ready || (ready === false && remaining > 1e-12)) return { x: 0, z: 0, pending: !ready };
    }
    return { x: 0, z: 0, done: true };
  }
  return { guide, pending: true, ...(clear.lowProp && { lowProp: true }), ...(clear.overhead && { overhead: true }) };
}

module.exports = { wallAssist, startAssist, MAX_ADJUSTMENT };
