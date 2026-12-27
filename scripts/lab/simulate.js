'use strict';

const { KEY } = require('../../src/motion');
const { quatOfYaw, wrap180 } = require('../../src/facing');
const { createTracker, turnView, correctPose } = require('../../src/tracking');
const { velocityOf } = require('../../src/velocity');
const { clean, SEND_MOVING_MS } = require('../../src/party');
const { Glide } = require('../../renderer/glide');
const { step, toss, STEP_MS, DEFAULTS } = require('./world');

const W = KEY.forward, S = KEY.back, A = KEY.left, D = KEY.right, RUN = W | KEY.sprint;
const controls = { W, A, S, D, Shift: KEY.sprint, C: KEY.duck, E: KEY.aim };
const yard = [
  { x1: -3, x2: 2.5, z1: 6, z2: 7, height: 3 },
  { x1: 9, x2: 11, z1: 2, z2: 13, height: 2 },
  { x1: -9, x2: -5, z1: 13, z2: 15, height: 1 },
];

// Each leg is [duration in ms, held keys, mouse counts per tick].
function tape(...legs) {
  return legs.flatMap(([ms, keys, counts = 0]) => Array(ms / STEP_MS).fill([keys, counts]));
}

const scenarios = [
  {
    id: 'wall', name: 'Blocked sprint', walls: yard,
    description: 'Sprint into a wall, keep W held, then slide right and walk around it.',
    inputs: tape([2500, RUN], [1500, W | D], [2000, W], [1000, D], [1000, 0]),
  },
  {
    id: 'turns', name: 'Turn comparison', walls: [],
    description: 'Repeat the same mouse sweep standing, walking, sprinting and aiming.',
    inputs: tape([1000, 0, 45], [1000, W, 45], [500, RUN], [1000, RUN, 45], [500, 0], [1000, KEY.aim, 45]),
  },
  {
    id: 'flick', name: 'Sprint turn limit', walls: [],
    description: 'Turn during sprint onset, flick above the speed limit, then release sprint.',
    inputs: tape([500, RUN, 40], [500, RUN, -600], [1000, RUN | A], [1000, W, 30], [1000, 0]),
  },
  {
    id: 'friend', name: 'Friend signal gap', walls: [],
    description: 'Lose two seconds of friend updates during a change of direction, then reconnect.',
    inputs: tape([1500, W], [1500, D], [2000, W | KEY.duck], [2000, 0]),
  },
  {
    id: 'throw', name: 'Throw range', walls: yard,
    description: 'Approach cover and turn into the open. Adjust skill and elevation to compare first impacts.',
    inputs: tape([1500, W], [1000, 0], [2000, 0, 30], [1500, 0]),
  },
  { id: 'manual', name: 'Manual', walls: yard, description: 'Record up to 30 seconds of movement and replay it with different settings.' },
];

const field = (label, value, min, max, step) => ({ label, value, min, max, step });
const fields = {
  k: field('World °/count', DEFAULTS.k, 0.005, 0.8, 0.001),
  trackerK: field('Tracker °/count', 0.1, 0.005, 0.8, 0.001),
  walk: field('Walk m/s', DEFAULTS.walk, 1, 5, 0.1),
  sprint: field('Sprint m/s', DEFAULTS.sprint, 3, 10, 0.1),
  sprintScale: field('Sprint multiplier', DEFAULTS.sprintScale, 0.1, 1, 0.01),
  sprintCap: field('Sprint cap °/s', DEFAULTS.sprintCap, 50, 900, 10),
  sprintDelay: field('Sprint delay ms', DEFAULTS.sprintDelay, 0, 1000, STEP_MS),
  fixMs: field('Fix period ms', 4000, 0, 30000, STEP_MS),
  lagMs: field('Fix delay ms', 300, 0, 3000, STEP_MS),
  friendLag: field('Friend delay ms', 150, 0, 2000, STEP_MS),
  skill: field('Throw skill', 25, 0, 50, 1),
  angle: field('Elevation °', 35, 0, 90, 1),
};
const defaults = Object.fromEntries(Object.entries(fields).map(([key, f]) => [key, f.value]));
const friendInputs = tape([2000, W], [2000, D], [2000, S], [2000, A]);
const distance = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);

function actor(x, walls, profile) {
  const { motion, facing } = createTracker({ facing: { k: profile.trackerK } }, { aim: 'hold', duck: 'hold' });
  facing.setAim(0.5 / 0.7);
  let pose = { x, z: 0, yaw: 0, sprintMs: 0, sprinting: false, blocked: false };
  const captures = [];

  return function sample(t, [keys, counts], nextKeys) {
    if (t) {
      pose = step(pose, keys, counts, walls, profile);
      if (counts) turnView(facing, motion, counts, t);
      else motion.advance(t);
    }
    if (!t || (profile.fixMs && t % profile.fixMs === 0)) {
      captures.push({ x: pose.x, z: pose.z, q: quatOfYaw(pose.yaw), t: t ? t + profile.lagMs : 0 });
    }
    const fix = captures[0]?.t === t;
    if (fix) correctPose(facing, motion, captures.shift(), t ? profile.lagMs : 0);
    if (nextKeys !== motion.keys) motion.setKeys(nextKeys, t);
    const { x, z, r } = motion.estimate();
    const yaw = facing.yaw();
    return { pose, estimate: { x, z, r, yaw }, fix, motion };
  };
}

function simulate(scenario, options = {}, inputs = scenario.inputs) {
  const profile = { ...defaults, ...options };
  const { walls } = scenario;
  const player = actor(0, walls, profile), friend = actor(-7, walls, profile);
  const glide = new Glide(), messages = [], frames = [];
  let receivedAt = null;
  for (let i = 0; i <= inputs.length; i++) {
    const t = i * STEP_MS;
    const input = inputs[i - 1] || [0, 0];
    const { pose: actual, estimate, fix } = player(t, input, inputs[i]?.[0] || 0);
    const previous = friendInputs[(i - 1) % friendInputs.length] || [0, 0];
    const peer = friend(t, previous, friendInputs[i % friendInputs.length][0]);

    const gap = scenario.id === 'friend' && t >= 2000 && t < 4000;
    if (!gap && t % SEND_MOVING_MS === 0) {
      const [vx, vz] = velocityOf(peer.motion, peer.estimate.yaw);
      messages.push({ ...clean({ ...peer.estimate, vx, vz }), due: t + profile.friendLag });
    }
    if (messages[0]?.due === t) {
      // Party.receive compensates for at most 400 ms of steady relay delay.
      glide.set({ ...messages.shift(), at: t - Math.min(400, profile.friendLag) }, t);
      receivedAt = t;
    }
    const marker = glide.at(t);
    const [mask, counts] = input;
    const landing = toss(actual, profile.angle, profile.skill, walls);
    const prediction = toss(estimate, profile.angle, profile.skill, walls);
    frames.push({
      t, actual, estimate, friend: peer.pose, marker, fix, counts,
      keys: Object.keys(controls).filter(key => mask & controls[key]).join(' + '),
      error: distance(actual, estimate), yawError: Math.abs(wrap180(actual.yaw - estimate.yaw)),
      friendError: marker && distance(marker, peer.pose), friendAge: marker && t - receivedAt,
      landing, prediction, throwError: distance(landing, prediction),
    });
  }
  return { frames, walls };
}

module.exports = { simulate, fields, scenarios, controls };
