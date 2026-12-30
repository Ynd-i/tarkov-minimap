'use strict';

const { KEY } = require('../../src/motion');
const { quatOfYaw, wrap180 } = require('../../src/facing');
const { createTracker, turnView, correctPose } = require('../../src/tracking');
const { createPhotoGeometry } = require('../../src/map-geometry');
const { startAssist } = require('../../src/wall-assist');
const { velocityOf } = require('../../src/velocity');
const { clean, SEND_MOVING_MS } = require('../../src/party');
const { Glide } = require('../../renderer/glide');
const { step, toss, STEP_MS, DEFAULTS } = require('./world');
const { SPT, updateStamina, turnFactor } = require('./stamina');
const { syntheticScene } = require('./synthetic-geometry');

const W = KEY.forward, S = KEY.back, A = KEY.left, D = KEY.right, RUN = W | KEY.sprint;
const controls = { W, A, S, D, Shift: KEY.sprint, C: KEY.duck, E: KEY.aim };
const closedDoor = { x1: -8, x2: 8, z1: 2.4, z2: 2.5, height: 2 };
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
    id: 'door', name: 'Open door',
    description: 'Walk through a 2 m gap. The tracker sees a wall across the opening.',
    walls: [{ ...closedDoor, x2: -1 }, { ...closedDoor, x1: 1 }], knownWalls: [closedDoor],
    defaults: { guidance: 1, fixMs: 10000 },
    inputs: tape([10000, W]),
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
    id: 'stamina', name: 'SPT · Endurance', walls: [],
    description: 'Sprint through two turns, walk to recover, then sprint again. The baseline uses fixed turning.',
    defaults: { spt: 1, fixMs: 0 },
    inputs: tape([4000, RUN], [1500, RUN, 45], [8000, RUN], [1500, RUN, -45],
      [3000, W], [6000, RUN], [1500, RUN, 45], [2500, RUN]),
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
  guidance: field('Wall response', 0, 0, 1, 1),
  wallOffset: field('Tracker wall offset Z (m)', 0, -3, 3, 0.1),
  spt: field('Sprint response', 0, 0, 1, 1),
  startPercent: field('World start %', 100, 0, 100, 1),
  capacity: field('Capacity', SPT.capacity, 1, 500, 1),
  drain: field('Sprint drain / s', SPT.drain, 0, 30, 0.1),
  restore: field('Recovery / s', SPT.restore, 0, 30, 0.1),
  lower: field('Minimum factor', SPT.lower, 0.1, 1, 0.01),
  curve: field('World exponent', 1, 0.1, 4, 0.1),
  trackerPercent: field('Tracker start %', 100, 0, 100, 1),
  fixMs: field('Fix period ms', 4000, 0, 30000, STEP_MS),
  lagMs: field('Fix delay ms', 300, 0, 3000, STEP_MS),
  friendLag: field('Friend delay ms', 150, 0, 2000, STEP_MS),
  skill: field('Throw skill', 25, 0, 50, 1),
  angle: field('Elevation °', 35, 0, 90, 1),
};
const defaults = Object.fromEntries(Object.entries(fields).map(([key, f]) => [key, f.value]));
const friendInputs = tape([2000, W], [2000, D], [2000, S], [2000, A]);
const distance = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);

function wallGuide(walls, start, friend) {
  const lines = walls.flatMap(({ x1, x2, z1, z2 }) => [
    [x1, z1, x2, z1, 0], [x1, z2, x2, z2, 0], [x1, z1, x1, z2, 0], [x2, z1, x2, z2, 0],
  ]);
  // Cover both starts and a full 30 s recording at 10 m/s, including distant map patches.
  const extent = Math.max(Math.abs(start.x), Math.abs(start.z), Math.abs(friend.x), Math.abs(friend.z)) + 320;
  const index = syntheticScene({ lines, extent });
  return photo => startAssist(createPhotoGeometry(index, photo), photo.x, photo.z) || [];
}

function tracker(profile, wallsAt, predictStamina = false) {
  const { motion, facing } = createTracker({ facing: { k: profile.trackerK } }, { aim: 'hold', duck: 'hold' });
  facing.setAim(0.5 / 0.7);
  let stamina = SPT.capacity * profile.trackerPercent / 100;
  let exhausted = false;
  return function track(t, counts, keys, capture) {
    if (predictStamina && t) {
      stamina = updateStamina(stamina, motion.atSprintPace(), STEP_MS / 1000, SPT);
      if (!stamina && motion.sprinting()) {
        motion.setKeys(motion.keys & ~KEY.sprint, t);
        exhausted = true;
      }
    }
    if (counts) turnView(facing, motion, counts, t, predictStamina ? turnFactor(stamina, SPT) : 1);
    else if (t) motion.advance(t);
    if (capture) {
      const walls = wallsAt ? () => wallsAt(capture) : undefined;
      correctPose(facing, motion, capture, t ? profile.lagMs : 0, walls);
    }
    const { x, z, r, blocked } = motion.estimate();
    if (predictStamina) {
      if (!(keys & KEY.sprint)) exhausted = false;
      else if (!stamina && (keys & W) && !(keys & S)) exhausted = true;
      if (exhausted) keys &= ~KEY.sprint;
    }
    if (keys !== motion.keys) motion.setKeys(keys, t);
    const estimate = { x, z, r, yaw: facing.yaw(), blocked };
    if (predictStamina) estimate.stamina = stamina;
    return { estimate, motion };
  };
}

function actor(start, walls, profile, wallsAt) {
  const mapped = tracker(profile, wallsAt, profile.spt === 1), baseline = tracker(profile);
  let pose = { ...start, sprintMs: 0, sprinting: false, blocked: false };
  if (profile.spt === 1) {
    pose.stamina = profile.capacity * profile.startPercent / 100;
    pose.turnFactor = 1;
  }
  const captures = [];

  return function sample(t, [keys, counts], nextKeys) {
    if (t) pose = step(pose, keys, counts, walls, profile);
    if (!t || (profile.fixMs && t % profile.fixMs === 0)) {
      captures.push({ x: pose.x, y: 1.5, z: pose.z, q: quatOfYaw(pose.yaw), t: t ? t + profile.lagMs : 0 });
    }
    const capture = captures[0]?.t === t ? captures.shift() : null;
    return { pose, fix: !!capture, mapped: mapped(t, counts, nextKeys, capture), baseline: baseline(t, counts, nextKeys, capture) };
  };
}

function friendMarker(delay) {
  const glide = new Glide(), messages = [];
  let receivedAt = null;
  return function receive(t, peer, send) {
    if (send) {
      const [vx, vz] = velocityOf(peer.motion, peer.estimate.yaw);
      messages.push({ ...clean({ ...peer.estimate, vx, vz }), due: t + delay });
    }
    if (messages[0]?.due === t) {
      // Party.receive compensates for at most 400 ms of steady relay delay.
      glide.set({ ...messages.shift(), at: t - Math.min(400, delay) }, t);
      receivedAt = t;
    }
    return { marker: glide.at(t), friendAge: receivedAt == null ? null : t - receivedAt };
  };
}

function simulate(scenario, options = {}, inputs = scenario.inputs) {
  const profile = { ...defaults, ...scenario.defaults, ...options };
  const { walls, start = { x: 0, z: 0, yaw: 0 }, friend: peerStart = { x: -7, z: 0, yaw: 0 } } = scenario;
  const knownWalls = (scenario.knownWalls || walls).map(({ x1, x2, z1, z2 }) => ({
    x1, x2, z1: z1 + profile.wallOffset, z2: z2 + profile.wallOffset,
  }));
  const wallsAt = profile.guidance === 1 ? wallGuide(knownWalls, start, peerStart) : () => knownWalls;
  const player = actor(start, walls, profile, wallsAt);
  const friend = actor(peerStart, walls, profile, wallsAt);
  const mappedMarker = friendMarker(profile.friendLag), baselineMarker = friendMarker(profile.friendLag);
  const frames = [];
  for (let i = 0; i <= inputs.length; i++) {
    const t = i * STEP_MS;
    const input = inputs[i - 1] || [0, 0];
    const self = player(t, input, inputs[i]?.[0] || 0);
    const previous = friendInputs[(i - 1) % friendInputs.length] || [0, 0];
    const peer = friend(t, previous, friendInputs[i % friendInputs.length][0]);

    const gap = scenario.id === 'friend' && t >= 2000 && t < 4000;
    const send = !gap && t % SEND_MOVING_MS === 0;
    const [mask, counts] = input;
    const { pose: actual, fix } = self;
    const landing = toss(actual, profile.angle, profile.skill, walls);
    function score({ estimate }, { marker, friendAge }) {
      const prediction = toss(estimate, profile.angle, profile.skill, walls);
      return {
        estimate, marker, friendAge, prediction, error: distance(actual, estimate),
        yawError: Math.abs(wrap180(actual.yaw - estimate.yaw)),
        friendError: marker && distance(marker, peer.pose), throwError: distance(landing, prediction),
      };
    }
    frames.push({
      t, actual, friend: peer.pose, fix, counts, landing,
      keys: Object.keys(controls).filter(key => mask & controls[key]).join(' + '),
      ...score(self.mapped, mappedMarker(t, peer.mapped, send)),
      baseline: score(self.baseline, baselineMarker(t, peer.baseline, send)),
    });
  }
  return { frames, walls, knownWalls };
}

module.exports = { simulate, fields, scenarios, controls, tape };
