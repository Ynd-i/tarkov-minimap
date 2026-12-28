'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { KEY } = require('../src/motion');
const { DEFAULTS, step } = require('../scripts/lab/world');
const { SPT, updateStamina, turnFactor } = require('../scripts/lab/stamina');

const start = Object.freeze({ x: 0, z: 0, yaw: 0, sprintMs: 0 });
const run = KEY.forward | KEY.sprint;
const profile = Object.freeze({ ...DEFAULTS, spt: 1 });
function near(a, b) { assert.ok(Math.abs(a - b) < 1e-7, a + ' expected ' + b); }

test('SPT drain and restoration stay within capacity and each pose owns its stamina', () => {
  near(updateStamina(115, true, 10, SPT), 75);
  near(updateStamina(75, false, 2, SPT), 84);
  near(updateStamina(75, false, 20, SPT), 115);
  near(updateStamina(2, true, 1, SPT), 0);
  const low = step(start, KEY.forward, 100, [], { ...profile, startPercent: 20 });
  near(low.stamina, 23.225);
  near(low.yaw, 10);
  near(step(low, 0, 100, [], profile).stamina, 23.45);
  near(step(start, 0, 0, [], profile).stamina, 115);
});

test('the first 150 ms use walking speed and leave a full sprint turn at onset', () => {
  let pose = start;
  for (let i = 0; i < 2; i++) pose = step(pose, run, 0, [], profile);
  pose = step(pose, run, 1000, [], profile);
  near(pose.z, 0.45);
  near(pose.stamina, 115);
  near(pose.yaw, 21);
  near(step(pose, run, 0, [], profile).stamina, 114.8);
});

test('fatigue scales sprint sensitivity and limits flicks in both directions', () => {
  const tired = { ...start, sprintMs: 150, stamina: 57.7 };
  const sweep = step(tired, run, 100, [], profile);
  near(sweep.stamina, 57.5);
  near(sweep.turnFactor, 0.75);
  near(sweep.yaw, 3.75);
  for (const sign of [-1, 1]) near(step(tired, run, sign * 1000, [], profile).yaw, sign * 15.75);
  near(step(tired, run, 100, [], { ...profile, curve: 2 }).yaw, 3.125);
  near(turnFactor(0, profile), 0.5);
  near(step(tired, KEY.forward | KEY.aim, 100, [], profile).yaw, 4.78);
  const classic = step(tired, run, 100);
  near(classic.yaw, 5);
  assert.ok(!('stamina' in classic) && !('turnFactor' in classic));
});

test('exhaustion restores walking and regular turns until Shift is released', () => {
  let pose = { ...start, sprintMs: 150, stamina: 1 };
  for (let i = 0; i < 5; i++) pose = step(pose, run, i === 4 ? 100 : 0, [], profile);
  near(pose.z, 1.625);
  assert.equal(pose.stamina, 0);
  assert.equal(pose.sprinting, false);
  near(pose.turnFactor, 1);
  near(pose.yaw, 10);
  for (let i = 0; i < 10; i++) pose = step(pose, run, 0, [], profile);
  near(pose.stamina, 2.25);
  assert.equal(pose.sprinting, false);
  pose = step(pose, KEY.forward, 0, [], profile);
  for (let i = 0; i < 3; i++) pose = step(pose, run, 0, [], profile);
  assert.ok(pose.sprinting);
});

test('starting exhausted or striking a wall prevents a held sprint from restarting', () => {
  const wall = { x1: -1, x2: 1, z1: 1, z2: 1.1 };
  const hit = step({ ...start, z: 0.5, sprintMs: 150, stamina: 20 }, run, 100, [wall], profile);
  assert.ok(hit.blocked);
  near(hit.z, 0.7);
  near(hit.yaw, 10);
  near(hit.stamina, 19.8);
  const empty = step(start, run, 100, [], { ...profile, sprintDelay: 0, startPercent: 0 });
  near(empty.z, 0.15);
  near(empty.yaw, 10);
  for (let pose of [hit, empty]) {
    const before = pose.stamina;
    for (let i = 0; i < 5; i++) pose = step(pose, run, 0, [], profile);
    assert.equal(pose.sprinting, false);
    near(pose.stamina, before + 1.125);
  }
});
