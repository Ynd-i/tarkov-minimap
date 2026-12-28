'use strict';

const { FacingModel, yawOf, SPRINT_TURN, SPRINT_MAX } = require('./facing');
const { MotionModel } = require('./motion');

// In the recordings turns just after pressing sprint still matched normal
// sensitivity. Applying the half-rate immediately undercounts quick flicks.
const SPRINT_DELAY_MS = 150;

// Use the same event ordering in live play and offline replay.
function createTracker(saved, controls) {
  const facing = new FacingModel(saved.facing?.k);
  const motion = new MotionModel(saved.motion, {
    source: facing,
    yaw: (c, a) => facing.heading(c, a),
    doubt: (c, a) => facing.doubt(c, a),
  }, controls, SPRINT_DELAY_MS);
  return { facing, motion };
}

function turnView(facing, motion, n, t, sprintFactor = 1) {
  // Close the interval under the previous heading before changing it.
  if (motion?.moving()) motion.advance(t);
  if (motion?.atSprintPace(t)) {
    facing.move(n, t, SPRINT_TURN, { max: SPRINT_MAX, sprintFactor });
  } else if (facing.aim && motion?.aiming()) facing.move(n, t, facing.aim, { aimed: true });
  else facing.move(n, t, 1, sprintFactor === 1 ? undefined : { sprintFactor });
}

function correctPose(facing, motion, pos, lag, walls) {
  const at = pos.t - lag;
  const yaw = yawOf(pos.q);
  if (motion && at > motion.last) motion.advance(at);
  const turn = facing?.shot(yaw, pos.t, lag);
  const moved = motion?.fix(pos.x, pos.z, at, true, !!facing && yaw != null, walls);
  return { turn, moved };
}

module.exports = { createTracker, turnView, correctPose };
