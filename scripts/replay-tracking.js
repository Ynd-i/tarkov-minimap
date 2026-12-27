'use strict';
// Offline replay of mousewatch trace.log recordings. No game, input or settings writes.
const fs = require('node:fs');
const path = require('node:path');
const { SHOT_LAG_MS } = require('../src/facing');
const { KEY } = require('../src/motion');
const { createTracker, turnView, correctPose } = require('../src/tracking');
const { parseScreenshotName } = require('../renderer/geo');

function replay(lines, saved, lags, interval = 0) {
  const { facing, motion } = createTracker(saved, {
    sprintToggle: true, duck: 'release', prone: 'release', walk: 'press', aim: 'press',
  });
  facing.setAim(0.5 / 0.7);
  let active = false, gate = 0, lastShot = -Infinity, tick = null;
  const rows = [];
  for (const line of lines) {
    const shot = /^# shot (\d+) (\d+) (.+)/.exec(line);
    if (!shot && !/^\d/.test(line)) continue;
    const input = shot ? null : line.split(' ').map(Number);
    const t = shot ? +shot[1] : input[0];
    if (tick == null || !motion.moving()) tick = t;
    while (tick <= t) { motion.advance(tick); tick += 50; }
    if (shot) {
      const file = +shot[2], pos = parseScreenshotName(shot[3]);
      if (!pos || file - lastShot < interval) continue;
      const lag = lags.find(r => Math.abs(r.t - file) < 300)?.lag ?? SHOT_LAG_MS;
      const before = facing.base;
      const { turn, moved: check } = correctPose(facing, motion, { ...pos, t: file }, lag);
      if (turn && check?.err != null) rows.push({
        dt: file - lastShot, error: check.err, angle: Math.abs(turn.off), went: check.went,
        off: turn.off, predicted: turn.turned, why: turn.why, k: facing.k,
        plain: facing.base.P - before.P, aimed: facing.base.M - before.M, sprint: facing.base.S - before.S,
      });
      lastShot = file;
      continue;
    }
    const [, , , , , on, , n, mask, , aim] = input;
    if (!!on !== active) {
      active = !!on;
      gate = t;
      if (!active) motion.lower(t);
    }
    if (active && n) turnView(facing, motion, n, t);
    const keys = active ? mask | (aim ? KEY.aim : 0) : 0;
    if (keys !== motion.keys) motion.setKeys(keys, t, t - gate < 80);
  }
  return rows;
}

function summary(rows) {
  const stats = values => {
    values.sort((a, b) => a - b);
    if (!values.length) return '-';
    const mid = Math.floor(values.length / 2);
    const median = (values[mid] + values[Math.floor((values.length - 1) / 2)]) / 2;
    return [median, values[Math.ceil(values.length * 0.9) - 1]].map(v => v.toFixed(2)).join('/');
  };
  // Select by observed displacement so changes to the predictor cannot change the sample.
  const moves = rows.filter(r => r.went >= 5);
  return { pairs: rows.length, 'yaw p50/p90 (deg)': stats(rows.map(r => r.angle)),
    '>25 deg': rows.filter(r => r.angle > 25).length, moves: moves.length,
    'position p50/p90 (m)': stats(moves.map(r => r.error)), '>10 m': moves.filter(r => r.error > 10).length };
}

if (require.main === module) {
  const root = process.argv[2] || path.join(process.env.APPDATA || '.', 'Tarkov Minimap');
  if (!fs.existsSync(path.join(root, 'recordings')) || !fs.existsSync(path.join(root, 'settings.json'))) {
    console.error('Supply a minimap data folder with settings.json and recordings/<session>/trace.log');
    process.exit(1);
  }
  const read = name => fs.readFileSync(path.join(root, name), 'utf8');
  const saved = JSON.parse(read('settings.json'));
  const lags = fs.existsSync(path.join(root, 'accuracy.jsonl'))
    ? read('accuracy.jsonl').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse).filter(r => r.lag != null) : [];
  const all = [], table = {};
  for (const dir of fs.readdirSync(path.join(root, 'recordings'))) {
    const name = path.join('recordings', dir, 'trace.log');
    if (!fs.existsSync(path.join(root, name))) continue;
    const rows = replay(read(name).split(/\r?\n/), saved, lags, Number(process.argv[3] || 0) * 1000);
    if (!rows.length) continue;
    table[dir] = summary(rows);
    all.push(...rows);
  }
  console.table({ ...table, total: summary(all) });
}
module.exports = { replay, summary };
