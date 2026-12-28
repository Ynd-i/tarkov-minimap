'use strict';
// How fast and which way the character is moving right now, as far as the movement keys and the
// facing tell: [metres per second along x, along z]. Friends get it along with the position, so that
// their minimaps can carry the marker on between two messages.

const { KEY, SPRINT_SIDE } = require('./motion.js');
const { constrain } = require('./collisions.js');

// motion: MotionModel; yaw: degrees (0 = +Z, clockwise) or null when not known
function velocityOf(motion, yaw) {
  if (!motion || yaw == null || !motion.moving()) return [0, 0];
  const k = motion.keys;
  const sprint = motion.atSprintPace();
  const f = (k & KEY.forward ? 1 : 0) - (k & KEY.back ? 1 : 0);
  const s = ((k & KEY.right ? 1 : 0) - (k & KEY.left ? 1 : 0)) * (sprint ? SPRINT_SIDE : 1);
  const n = Math.hypot(f, s);
  if (!n) return [0, 0];
  const v = (motion.speed[sprint ? 'sprint' : 'walk'] * motion.pace(sprint)) / n;
  const a = (yaw * Math.PI) / 180;
  const vx = (Math.sin(a) * f + Math.cos(a) * s) * v, vz = (Math.cos(a) * f - Math.sin(a) * s) * v;
  // Only constrain velocity at contact. A whole second of lookahead would
  // slow the marker before the player actually reached the wall.
  if (motion.pos && motion.walls.guide) {
    const before = motion.run.assist;
    const jumping = !!(k & KEY.jump) || (motion.jumpedAt != null && motion.jumpedAt >= motion.anchor.t);
    const after = motion.walls.guide(motion.pos, vx * 0.001, vz * 0.001, motion.run, jumping);
    // Neither a failed read nor the removal of an old correction is player motion.
    if (!after || after.releasing || after.done) return [vx, vz];
    return [vx + ((after?.x || 0) - (before?.x || 0)) * 1000, vz + ((after?.z || 0) - (before?.z || 0)) * 1000];
  }
  const end = constrain(motion.pos, vx * 0.001, vz * 0.001, motion.walls);
  return end ? [(end.x - motion.pos.x) * 1000, (end.z - motion.pos.z) * 1000] : [vx, vz];
}

module.exports = { velocityOf };
