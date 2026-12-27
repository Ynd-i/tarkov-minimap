'use strict';
// Offline replay of mousewatch trace.log recordings. No game, input or settings writes.
const fs = require('node:fs');
const path = require('node:path');
const { SHOT_LAG_MS } = require('../src/facing');
const { KEY } = require('../src/motion');
const { createTracker, turnView, correctPose } = require('../src/tracking');
const { parseScreenshotName } = require('../renderer/geo');
const { readCollisionMaps, wallsAt } = require('../src/collisions');

function makeTracker(saved) {
  const { facing, motion } = createTracker(saved, {
    sprintToggle: true, duck: 'release', prone: 'release', walk: 'press', aim: 'press',
  });
  facing.setAim(0.5 / 0.7);
  return { facing, motion };
}

function replay(lines, saved, lags, interval = 0, wallsFor) {
  const baseline = makeTracker(saved);
  const candidate = wallsFor && makeTracker(saved);
  const trackers = candidate ? [baseline, candidate] : [baseline];
  const { facing, motion } = baseline;
  let active = false, gate = 0, lastShot = -Infinity, tick = null;
  let mapped = false, sawInput = false;
  const rows = [];
  for (const line of lines) {
    const shot = /^# shot (\d+) (\d+) (.+)/.exec(line);
    if (!shot && !/^\d/.test(line)) continue;
    const input = shot ? null : line.trim().split(/\s+/).map(Number);
    const t = shot ? +shot[1] : input[0];
    if (candidate && input && (input.length < 9 || !input.every(Number.isFinite))) {
      throw new Error('invalid input in trace.log');
    }
    if (tick == null || !motion.moving()) tick = t;
    if (!Number.isSafeInteger(t) || t - tick > 86400000) throw new Error('invalid trace clock or gap over one day');
    while (tick <= t) {
      for (const tracker of trackers) tracker.motion.advance(tick);
      tick += 50;
    }
    if (shot) {
      const file = +shot[2], pos = parseScreenshotName(shot[3]);
      if (candidate && (!pos || !Number.isSafeInteger(file))) throw new Error('invalid screenshot in trace.log');
      if (!pos || file - lastShot < interval) continue;
      const lag = lags.find(r => Math.abs(r.t - file) < 300)?.lag ?? SHOT_LAG_MS;
      if (candidate && (!Number.isFinite(lag) || lag < 0)) throw new Error('invalid capture lag');
      const before = facing.base;
      const fix = { ...pos, t: file };
      const { turn, moved: check } = correctPose(facing, motion, fix, lag);
      if (candidate) {
        const walls = wallsFor(pos.y);
        const { moved } = correctPose(candidate.facing, candidate.motion, fix, lag, walls);
        // The previous fix chose the obstacles for the interval we just measured.
        if (sawInput && check?.err != null && moved?.err != null) {
          rows.push({ before: check.err, after: moved.err, contact: !!moved.collided, mapped });
        }
        if (moved) mapped = walls.length > 0;
      } else if (turn && check?.err != null) rows.push({
        dt: file - lastShot, error: check.err, angle: Math.abs(turn.off), went: check.went,
        off: turn.off, predicted: turn.turned, why: turn.why, k: facing.k,
        plain: facing.base.P - before.P, aimed: facing.base.M - before.M, sprint: facing.base.S - before.S,
      });
      lastShot = file;
      continue;
    }
    const [, , , , , on, , n, mask, , aim] = input;
    sawInput = true;
    const changed = !!on !== active;
    active = !!on;
    if (changed) gate = t;
    const keys = active ? mask | (aim ? KEY.aim : 0) : 0;
    for (const { facing, motion } of trackers) {
      if (changed && !active) motion.lower(t);
      if (active && n) turnView(facing, motion, n, t);
      if (keys !== motion.keys) motion.setKeys(keys, t, t - gate < 80);
    }
  }
  return rows;
}

function stats(values) {
  values.sort((a, b) => a - b);
  if (!values.length) return '-';
  const mid = Math.floor(values.length / 2);
  const median = (values[mid] + values[Math.floor((values.length - 1) / 2)]) / 2;
  return [median, values[Math.ceil(values.length * 0.9) - 1]].map(v => v.toFixed(2)).join('/');
}

function comparison(rows) {
  const saved = rows.map(r => r.before - r.after);
  return {
    pairs: rows.length, mapped: rows.filter(r => r.mapped).length, contacts: rows.filter(r => r.contact).length,
    'before p50/p90 m': stats(rows.map(r => r.before)), 'after p50/p90 m': stats(rows.map(r => r.after)),
    'mean saved m': (saved.reduce((a, b) => a + b, 0) / rows.length).toFixed(2),
    improved: saved.filter(m => m > 0.01).length, worse: saved.filter(m => m < -0.01).length,
  };
}

function summary(rows) {
  // Select by observed displacement so changes to the predictor cannot change the sample.
  const moves = rows.filter(r => r.went >= 5);
  return { pairs: rows.length, 'yaw p50/p90 (deg)': stats(rows.map(r => r.angle)),
    '>25 deg': rows.filter(r => r.angle > 25).length, moves: moves.length,
    'position p50/p90 (m)': stats(moves.map(r => r.error)), '>10 m': moves.filter(r => r.error > 10).length };
}

function main(args) {
  const compare = args.includes('--compare');
  const [root = path.join(process.env.APPDATA || '.', 'Tarkov Minimap'), seconds = 0] = args.filter(a => a !== '--compare');
  const interval = Number(seconds) * 1000;
  if (!Number.isFinite(interval) || interval < 0) throw new Error('Supply a non-negative interval in seconds');
  if (!fs.existsSync(path.join(root, 'recordings')) || !fs.existsSync(path.join(root, 'settings.json'))) {
    throw new Error('Supply a minimap data folder with settings.json and recordings/<session>/trace.log');
  }
  const read = name => fs.readFileSync(path.join(root, name), 'utf8');
  const saved = JSON.parse(read('settings.json'));
  const lags = fs.existsSync(path.join(root, 'accuracy.jsonl'))
    ? read('accuracy.jsonl').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse).filter(r => r.lag != null) : [];
  const config = compare && readCollisionMaps(root);
  const summarize = compare ? comparison : summary;
  const all = [], table = Object.create(null);
  for (const dir of fs.readdirSync(path.join(root, 'recordings'))) {
    const name = path.join('recordings', dir, 'trace.log');
    try {
      if (!fs.existsSync(path.join(root, name))) {
        if (compare) console.warn(dir, 'unavailable, missing trace.log');
        continue;
      }
      const key = compare && config.sessions[dir];
      if (compare && (!Object.hasOwn(config.sessions, dir) || !config.maps[key]?.length)) {
        throw new Error('missing session or map in collisions.json');
      }
      const wallsFor = compare ? y => wallsAt(config, key, y) : null;
      const rows = replay(read(name).split(/\r?\n/), saved, lags, interval, wallsFor);
      if (compare && !rows.length) throw new Error('no usable input and screenshot pairs');
      if (compare && !rows.some(r => r.mapped)) throw new Error('no matching floor in collisions.json');
      if (!rows.length) continue;
      table[dir] = summarize(rows);
      all.push(...rows);
    } catch (e) {
      if (!compare) throw e;
      console.warn(dir, 'unavailable,', e.message);
    }
  }
  if (compare && !all.length) throw new Error('Comparison unavailable. No mapped recording pairs.');
  console.table({ ...table, total: summarize(all) });
  if (compare && !all.some(r => r.contact)) console.warn('No predicted wall contacts in the compared pairs.');
}

if (require.main === module) {
  try { main(process.argv.slice(2)); }
  catch (e) { console.error(e.message); process.exitCode = 1; }
}

module.exports = { replay, summary };
