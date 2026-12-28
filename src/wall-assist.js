'use strict';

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

module.exports = { wallAssist, MAX_ADJUSTMENT };
