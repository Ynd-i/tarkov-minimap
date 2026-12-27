'use strict';
// How fast and which way the character is moving right now, as far as the movement keys and the
// facing tell: [metres per second along x, along z]. Friends get it along with the position, so that
// their minimaps can carry the marker on between two messages.

const { KEY } = require('./motion.js');

// motion: MotionModel; yaw: degrees (0 = +Z, clockwise) or null when not known
function velocityOf(motion, yaw) {
  if (!motion || yaw == null || !motion.moving()) return [0, 0];
  const k = motion.keys;
  const f = (k & KEY.forward ? 1 : 0) - (k & KEY.back ? 1 : 0), s = (k & KEY.right ? 1 : 0) - (k & KEY.left ? 1 : 0);
  const n = Math.hypot(f, s);
  if (!n) return [0, 0];
  const sprint = motion.sprinting();
  const v = (motion.speed[sprint ? 'sprint' : 'walk'] * motion.pace(sprint)) / n;
  const a = (yaw * Math.PI) / 180;
  return [(Math.sin(a) * f + Math.cos(a) * s) * v, (Math.cos(a) * f - Math.sin(a) * s) * v];
}

module.exports = { velocityOf };
