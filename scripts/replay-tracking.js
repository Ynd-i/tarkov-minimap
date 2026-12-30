'use strict';
// Offline replay of mousewatch trace.log recordings. No game, input or settings writes.
const fs = require('node:fs');
const path = require('node:path');
const { parseArgs } = require('node:util');
const { SHOT_LAG_MS } = require('../src/facing');
const { KEY } = require('../src/motion');
const { createTracker, turnView, correctPose } = require('../src/tracking');
const { parseScreenshotName } = require('../renderer/geo');
const { readCollisionMaps, wallsAt } = require('../src/collisions');
const { openIndex } = require('../src/tgeo-index');
const { createPhotoGeometry } = require('../src/map-geometry');
const { startAssist } = require('../src/wall-assist');

function makeTracker(saved) {
  const { facing, motion } = createTracker(saved, {
    sprintToggle: true, duck: 'release', prone: 'release', walk: 'press', jump: 'release', aim: 'press',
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
  let mapped = false, sawInput = false, ignored = 0;
  const rows = [];
  for (const line of lines) {
    // One session watched the screenshot key in the place of the jump key.
    const watched = /^# start \d+ keys=(\S+)/.exec(line)?.[1].split(';');
    if (watched) ignored = watched[8] && watched[8] !== '32' ? KEY.jump : 0;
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
        const { moved } = correctPose(candidate.facing, candidate.motion, fix, lag, () => wallsFor(pos.y, pos));
        // The previous fix chose the obstacles for the interval we just measured.
        if (sawInput && check?.err != null && moved?.err != null) {
          rows.push({ before: check.err, after: moved.err, contact: !!(moved.collided || moved.assisted),
            mapped: mapped || !!moved.departed });
        }
        if (moved) {
          const walls = candidate.motion.walls;
          mapped = Array.isArray(walls) ? walls.length > 0 : !walls.pending;
        }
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
    const keys = active ? (mask & ~ignored) | (aim ? KEY.aim : 0) : 0;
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

function comparison(rows, indexed = false) {
  const saved = rows.map(r => r.before - r.after);
  const mean = values => values.reduce((a, b) => a + b, 0) / values.length;
  const metrics = {
    pairs: rows.length, mapped: rows.filter(r => r.mapped).length, contacts: rows.filter(r => r.contact).length,
    'before p50/p90 m': stats(rows.map(r => r.before)), 'after p50/p90 m': stats(rows.map(r => r.after)),
    ...(indexed ? {
      meanBeforeM: mean(rows.map(r => r.before)), meanAfterM: mean(rows.map(r => r.after)), meanSavedM: mean(saved),
    } : { 'mean saved m': mean(saved).toFixed(2) }),
    improved: saved.filter(m => m > 0.01).length, worse: saved.filter(m => m < -0.01).length,
  };
  if (indexed) metrics.unchanged = rows.length - metrics.improved - metrics.worse;
  return metrics;
}

function summary(rows) {
  // Select by observed displacement so changes to the predictor cannot change the sample.
  const moves = rows.filter(r => r.went >= 5);
  return { pairs: rows.length, 'yaw p50/p90 (deg)': stats(rows.map(r => r.angle)),
    '>25 deg': rows.filter(r => r.angle > 25).length, moves: moves.length,
    'position p50/p90 (m)': stats(moves.map(r => r.error)), '>10 m': moves.filter(r => r.error > 10).length };
}

function sessionMap(file) {
  const sessions = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!sessions || typeof sessions !== 'object' || Array.isArray(sessions) ||
      Object.values(sessions).some(key => typeof key !== 'string' || !key)) {
    throw new Error('Expected a JSON object mapping session folder names to exact geometry presets');
  }
  return sessions;
}

function main(args) {
  const { values, positionals } = parseArgs({ args, allowPositionals: true, options: {
    compare: { type: 'boolean' }, geometry: { type: 'string' }, sessions: { type: 'string' }, json: { type: 'boolean' },
  } });
  const indexed = !!values.geometry;
  if (positionals.length > 2 || values.geometry === '' || values.sessions === '' ||
      (values.sessions && !indexed) || (indexed && values.compare)) {
    throw new Error('Usage: replay-tracking.js [data-folder] [seconds] [--compare | --geometry import-dir [--sessions file.json]] [--json]');
  }
  const compare = values.compare || indexed;
  const [root = path.join(process.env.APPDATA || '.', 'Tarkov Minimap'), seconds = 0] = positionals;
  const interval = Number(seconds) * 1000;
  if (!Number.isFinite(interval) || interval < 0) throw new Error('Supply a non-negative interval in seconds');
  if (!fs.existsSync(path.join(root, 'recordings')) || !fs.existsSync(path.join(root, 'settings.json'))) {
    throw new Error('Supply a minimap data folder with settings.json and recordings/<session>/trace.log');
  }
  const read = name => fs.readFileSync(path.join(root, name), 'utf8');
  const saved = JSON.parse(read('settings.json'));
  const lags = fs.existsSync(path.join(root, 'accuracy.jsonl'))
    ? read('accuracy.jsonl').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse).filter(r => r.lag != null) : [];
  const config = compare && !values.sessions && readCollisionMaps(root);
  const sessions = values.sessions ? sessionMap(values.sessions) : config?.sessions;
  const summarize = compare ? rows => comparison(rows, indexed) : summary;
  const all = [], table = Object.create(null), unavailable = Object.create(null);
  const dirs = fs.readdirSync(path.join(root, 'recordings'));
  function skip(dir, reason) {
    unavailable[dir] = reason;
    console.warn(dir, 'unavailable,', reason);
  }
  if (indexed) {
    for (const dir of Object.keys(sessions)) if (!dirs.includes(dir)) skip(dir, 'missing recording directory');
  }
  for (const dir of dirs) {
    const name = path.join('recordings', dir, 'trace.log');
    let index;
    try {
      if (!fs.existsSync(path.join(root, name))) {
        if (compare) skip(dir, 'missing trace.log');
        continue;
      }
      const key = compare && Object.hasOwn(sessions, dir) && sessions[dir];
      let wallsFor;
      if (indexed) {
        if (!key) throw new Error('missing session-to-preset mapping');
        try { index = openIndex(values.geometry, key); }
        catch (e) {
          if (e.code === 'ENOENT') throw new Error('missing geometry or index for ' + key);
          throw e;
        }
        wallsFor = (_y, pos) => {
          const geometry = createPhotoGeometry(index, pos);
          return startAssist(geometry, pos.x, pos.z) || [];
        };
      } else if (compare) {
        if (!key || !config.maps[key]?.length) throw new Error('missing session or map in collisions.json');
        wallsFor = y => wallsAt(config, key, y);
      }
      const rows = replay(read(name).split(/\r?\n/), saved, lags, interval, wallsFor);
      if (compare && !rows.length) throw new Error('no usable input and screenshot pairs');
      // Include intervals that receive no assistance in the indexed comparison:
      // support and overlap screening are part of the live prediction.
      if (values.compare && !rows.some(r => r.mapped)) throw new Error('no matching floor in collisions.json');
      if (indexed && rows.length && !rows.some(r => r.mapped)) console.warn(dir, 'no supported, clear starts in', key);
      if (!rows.length) continue;
      table[dir] = indexed ? { preset: key, ...summarize(rows) } : summarize(rows);
      all.push(...rows);
    } catch (e) {
      if (!compare) throw e;
      skip(dir, e.message);
    } finally { index?.close(); }
  }
  if (compare && !all.length) throw new Error('Comparison unavailable. No mapped recording pairs.');
  const total = summarize(all);
  if (values.json) {
    console.log(JSON.stringify({ mode: indexed ? 'geometry' : compare ? 'manual' : 'baseline',
      intervalSeconds: interval / 1000, sessions: table, total, unavailable }));
  } else {
    if (indexed) for (const row of [...Object.values(table), total]) {
      for (const key of ['meanBeforeM', 'meanAfterM', 'meanSavedM']) row[key] = row[key].toFixed(4);
    }
    console.table({ ...table, total });
  }
  if (compare && !all.some(r => r.contact)) console.warn('No predicted wall contacts in the compared pairs.');
}

if (require.main === module) {
  try { main(process.argv.slice(2)); }
  catch (e) { console.error(e.message); process.exitCode = 1; }
}

module.exports = { replay, summary };
