'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');

const MiB = 1048576;
const phases = ['tray', 'static', 'pan', 'move'];
const sum = values => values.reduce((a, b) => a + b, 0);
const span = a => ({median: med(a), low: Math.min(...a), high: Math.max(...a)});
const read = (dir, file) => fs.readFileSync(path.join(dir, file), 'utf8').trim().replace(/\r/g, '');
const json = (dir, file) => JSON.parse(read(dir, file));

function med(values) {
  assert(values.length > 0);
  const a = [...values].sort((a, b) => a - b);
  return 0.5 * (a[Math.floor(a.length / 2)] + a[Math.floor((a.length - 1) / 2)]);
}

function csv(dir, file) {
  // The sampler writes unquoted numbers and comma-free ASCII instance names.
  const [header, ...lines] = read(dir, file).split('\n');
  const keys = header.split(',');
  return lines.map((line, i) => {
    const row = line.split(',');
    const location = file + ' row ' + (i + 2);
    assert.equal(row.length, keys.length, 'Incomplete ' + location);
    return Object.fromEntries(keys.map((key, j) => {
      const value = row[j];
      if (key === 'metric' || key === 'instance') return [key, value];
      assert(value.trim() && Number.isFinite(+value), 'Invalid ' + key + ' in ' + location);
      return [key, +value];
    }));
  });
}

function readEvents(dir) {
  const events = {};
  let previous = 0;
  for (const line of read(dir, 'events.tsv').split('\n')) {
    const [time, name, details = ''] = line.split('\t');
    assert(name && !Object.hasOwn(events, name), 'Missing or duplicate event ' + name);
    assert(Number.isSafeInteger(+time) && +time > 0 && +time >= previous, 'Invalid time for ' + name);
    previous = +time;
    const attrs = {};
    for (const [, key, value] of details.matchAll(/([A-Za-z]+)=(\S+)/g)) {
      attrs[key] = Number.isFinite(+value) ? +value : value;
    }
    events[name] = {time: +time, details, attrs};
  }
  return events;
}

function checkSchedule(t, measured) {
  const milestones = [
    ['start', 0], ['adapter', 0], ['static-begin', measured ? 4500 : 2000],
    ['static-end', measured ? 14000 : 6000], ['pan-begin', 0], ['pan-end', measured ? 20000 : 10000],
    ['move-begin', 1700], ['move-end', measured ? 20000 : 10000],
    ['tray-begin', measured ? 6000 : 2500], ['tray-end', measured ? 16000 : 6000], ['done', 0],
  ];
  let prior = 0;
  for (const [name, duration] of milestones) {
    assert(t[name], 'Missing timing event ' + name);
    // Allow one input tick for wall-clock granularity at phase boundaries.
    const elapsed = t[name].time - prior;
    assert(elapsed >= Math.max(0, duration - 50), 'Incomplete interval ending at ' + name);
    if (name.endsWith('-end')) {
      assert(elapsed <= duration + 1000, 'Phase exceeded its duration by more than one sample at ' + name);
    }
    prior = t[name].time;
  }
  for (const event of ['static-begin', 'static-end']) assert.equal(t[event].attrs.visible, 'true', event);
  for (const event of ['tray-begin', 'tray-end']) assert.equal(t[event].attrs.visible, 'false', event);
  assert.equal(t.done.details, 'ok');
  for (const stage of ['pan', 'move']) {
    const motion = t[stage + '-end'].attrs;
    for (const key of ['updates', 'frames', 'zoom', 'late', 'worstMs']) {
      assert(Number.isFinite(motion[key]) && motion[key] >= 0, 'Missing or invalid ' + stage + ' ' + key);
    }
    const steps = measured ? 400 : 200;
    assert.equal(motion.updates, steps, stage + ' position count');
    assert(motion.frames > 0 && motion.late <= steps, stage + ' frame or lag count');
    assert.equal(motion.zoom, stage === 'pan' ? 0 : 2 * (steps / 200), stage + ' zoom count');
    assert(Math.abs(motion.x - 174.24645) < .001 && Math.abs(motion.z + 35.70197) < .001, stage + ' endpoint');
  }
}

function checkApplication(dir, platform, events) {
  const engine = json(dir, 'engine.json');
  assert.equal(engine.arch, 'x64');
  assert.equal(engine.features.gpu_compositing, 'enabled');
  if (platform === 'electron') {
    assert.equal(engine.versions.electron, '45.8.2');
    assert.deepEqual(engine.processes.map(p => p.type).sort(), ['Browser', 'GPU', 'Tab', 'Utility']);
    assert(engine.info.gpuDevice.some(d => /Parallels Display Adapter/.test(d.deviceString)));
  } else {
    assert.deepEqual(engine.processes.map(p => p.type), ['Rust']);
    assert.match(events.adapter.details, /Parallels Display Adapter/);
  }
  const end = json(dir, 'end.json');
  assert.equal(end.blocked, 0);
  assert.equal(end.visible, false);
  const {width, height, markers, exits} = events.adapter.attrs;
  assert.deepEqual([width, height, markers, exits], [340, 372, 56, 13]);
  for (const stage of ['pan', 'move']) {
    const {counts, debug} = json(dir, stage + '-state.json');
    const sent = events[stage + '-end'].attrs;
    assert.equal(counts.turns, sent.updates);
    for (const key of ['updates', 'frames', 'zoom']) assert.equal(counts[key], sent[key]);
    assert.deepEqual(debug.errors, []);
    assert.deepEqual(debug.size, [width, height]);
    assert.equal(debug.map.detectedKey, 'customs');
    assert(debug.raid.startT && debug.bundle.svg && debug.compact);
    assert.equal(debug.items, markers);
    assert.equal(debug.exits.length, exits);
    assert(Math.abs(debug.player.x - sent.x) < .001 && Math.abs(debug.player.z - sent.z) < .001);
  }
  return engine;
}

function checkScreenshots(dir) {
  const hashes = {};
  for (const phase of ['static', 'pan', 'move']) {
    const img = fs.readFileSync(path.join(dir, phase + '.png'));
    assert(img.length > 10000 && img.subarray(0, 8).toString('hex') === '89504e470d0a1a0a', phase + ' PNG');
    assert.equal(img.readUInt32BE(16), 340);
    assert.equal(img.readUInt32BE(20), 372);
    hashes[phase] = crypto.createHash('sha256').update(img).digest('hex');
  }
  assert(hashes.static !== hashes.pan && hashes.static !== hashes.move, 'Unchanged image after movement');
  return hashes;
}

function readCounters(dir, timeline, processes) {
  const name = path.basename(dir);
  const warnings = [];
  const log = read(dir, 'sampler-log.txt');
  const exit = log.match(/root=(\d+) exit=0$/);
  assert(exit, 'Missing or nonzero app exit in ' + name);
  const root = +exit[1];
  assert.equal(processes.find(p => p.type === 'Browser' || p.type === 'Rust').pid, root);
  assert(log.includes('playerPixel=visible'), 'Player marker was not visible in ' + name);
  for (const warning of log.split('\n').filter(line => /^(array|size) /.test(line))) {
    const at = Number(warning.split(' at ')[1]);
    assert(Number.isFinite(at));
    const affected = phases.find(p => at >= timeline[p + '-begin'].time && at <= timeline[p + '-end'].time);
    assert(!affected, 'Invalid counter during ' + affected + ' in ' + name);
    warnings.push('Windows counter ' + warning.split(' ')[1] + ' outside measured phases');
  }

  const sys = csv(dir, 'system.csv');
  const procs = csv(dir, 'processes.csv');
  const gpu = csv(dir, 'gpu.csv');
  const rows = sys.map((s, i) => {
    assert.equal(s.cpus, 6);
    assert.equal(s.seq, i, 'Missing system sample in ' + name);
    assert(s.freq > 0 && s.freq === sys[0].freq && (i === 0 || s.qpc > sys[i - 1].qpc));
    const p = procs.filter(q => q.seq === s.seq);
    const g = gpu.filter(q => q.seq === s.seq);
    assert.equal(p.length, s.pidCount);
    const pids = p.map(q => q.pid);
    const engines = {};
    for (const entry of g) {
      assert(pids.includes(entry.pid));
      if (entry.metric !== 'busy') continue;
      // Sum users of one physical engine before taking the busiest engine.
      const key = entry.instance.toLowerCase().replace(/^pid_\d+_/, '');
      engines[key] = (engines[key] || 0) + entry.value;
    }
    const memory = k => sum(p.map(q => q[k])) / MiB;
    const vm = k => sum(g.filter(q => q.metric === k).map(q => q.value)) / MiB;
    return {
      ...s, procs: p, pids, private: memory('privateWS'), commit: memory('privateCommit'),
      working: memory('ws'), pdh: memory('pdhPrivateWS'), cpu: sum(p.map(q => q.cpu100ns)),
      busy: Math.max(0, ...Object.values(engines)), shared: vm('shared'), dedicated: vm('dedicated'),
      gpuCommitted: vm('committed'), hasEngine: Object.keys(engines).length > 0,
    };
  });

  const details = {};
  const pids = processes.map(q => q.pid);
  for (const phase of phases) {
    const start = timeline[phase + '-begin'].time;
    const finish = timeline[phase + '-end'].time;
    // GPU counters describe the preceding interval. Retain the first row as the
    // CPU baseline and include its RAM snapshot, but drop its GPU interval.
    const series = rows.filter(s => s.wallMs >= start + 200 && s.wallMs <= finish - 100);
    const intervals = series.slice(1);
    const first = series[0], last = series.at(-1);
    assert(series.length >= 3, 'Incomplete ' + phase + ' sampling in ' + name);
    const elapsed = (last.qpc - first.qpc) / last.freq;
    assert(elapsed > (finish - start) / 1000 - 3.1, 'Incomplete ' + phase + ' coverage in ' + name);
    for (const s of series) {
      assert(s.private > 0 && s.working >= s.private && s.commit > 0);
      assert(s.pidCount === pids.length && pids.every(pid => s.pids.includes(pid)), phase + ' process changed');
      assert(s.procs.every(p => p.error === 0 && p.privateWS > 0));
      assert(s.engineCounters > 0);
    }
    const noGPU = intervals.filter(s => !s.hasEngine).length;
    if (phase !== 'tray' || processes[0].type !== 'Rust') assert.equal(noGPU, 0, phase + ' missing engine');
    const deltas = intervals.map((s, i) => (s.qpc - series[i].qpc) / s.freq);
    const cpu = 100 * (last.cpu - first.cpu) / 1e7 / elapsed / last.cpus;
    const hostTime = last.kernel - first.kernel + (last.user - first.user);
    const systemCPU = 100 * (hostTime - (last.systemIdle - first.systemIdle)) / hostTime;
    const gpuValue = sum(intervals.map((s, i) => s.busy * deltas[i])) / elapsed;
    const pdhDiff = med(series.map(s => Math.abs(s.private - s.pdh)));
    const maxInterval = Math.max(...deltas);
    const motion = timeline[phase + '-end'].attrs;
    if (pdhDiff >= 1) warnings.push(phase + ' median absolute difference in counter methods >=1 MiB');
    if (maxInterval >= 1.6) warnings.push(phase + ' sampler interval of at least 1.6 s');
    if (systemCPU >= 60) warnings.push(phase + ' high system CPU');
    if (motion.late > 0.05 * motion.updates) warnings.push(phase + ' more than 5% of updates over 50 ms late');
    assert(cpu >= 0 && cpu <= 100 && gpuValue >= 0 && gpuValue <= 101);
    details[phase] = {
      elapsed, intervals: intervals.length, pids, private: med(series.map(s => s.private)),
      sampledMaxPrivate: Math.max(...series.map(s => s.private)), working: med(series.map(s => s.working)),
      commit: med(series.map(s => s.commit)), pdhDiff, cpu, core: cpu * last.cpus, gpu: gpuValue,
      peakGPU: Math.max(...intervals.map(s => s.busy)), noGPU, shared: med(series.map(s => s.shared)),
      dedicated: med(series.map(s => s.dedicated)), gpuCommitted: med(series.map(s => s.gpuCommitted)),
      systemCPU, maxInterval, freeMiB: med(series.map(s => s.freeRam)) / MiB,
      processes: processes.map(({pid, type}) => {
        const a = series.map(s => s.procs.find(p => p.pid === pid));
        return {
          pid, type, private: med(a.map(p => p.privateWS)) / MiB,
          cpu: 100 * (a.at(-1).cpu100ns - a[0].cpu100ns) / 1e7 / elapsed / last.cpus,
        };
      }),
      motion,
    };
  }
  return {root, details, warnings};
}

function inspect(dir, measured = false) {
  const name = path.basename(dir);
  const platform = name.split('-').at(-1);
  assert(['electron', 'rust'].includes(platform));
  const trial = json(dir, 'trial.json');
  assert.equal(trial.name, name);
  assert.equal(trial.mode, measured ? 'measured' : 'pilot');
  assert.equal(trial.appExit, 0);
  assert.equal(trial.samplerExit, 0);
  // The original 0.1.7 kit predates recording the reference revision.
  const reference = trial.reference ?? 'b1d1b54';
  assert(['b1d1b54', 'b11eb99', 'c93187d'].includes(reference), 'Unexpected reference revision');
  const timeline = readEvents(dir);
  checkSchedule(timeline, measured);
  const engine = checkApplication(dir, platform, timeline);
  return {
    name, platform, reference, kit: trial.kit.toLowerCase(), start: timeline.start.time, finish: timeline.done.time,
    adapter: timeline.adapter.details, features: engine.features, rendererOnHide: timeline['tray-begin'].attrs.renderer,
    hashes: checkScreenshots(dir), ...readCounters(dir, timeline, engine.processes),
  };
}

function aggregate(scans) {
  const all = {};
  for (const platform of ['rust', 'electron']) {
    const subset = scans.filter(s => s.platform === platform);
    if (!subset.length) continue;
    all[platform] = {runs: subset.length};
    for (const phase of phases) {
      const data = subset.map(s => s.details[phase]);
      const keys = Object.keys(data[0]).filter(k => typeof data[0][k] === 'number');
      all[platform][phase] = Object.fromEntries(keys.map(k => [k, span(data.map(d => d[k]))]));
    }
  }
  return all;
}

module.exports = {inspect, aggregate, med, span, phases, readEvents, readCounters, checkSchedule};
if (require.main === module) {
  const dirs = process.argv.slice(2);
  if (!dirs.length) throw Error('Supply one or more extracted trial directories. Use FULL=1 for measured trials.');
  for (const dir of dirs) {
    const s = inspect(dir, process.env.FULL === '1');
    console.log(s.name, s.adapter, s.warnings);
    for (const phase of phases) {
      const r = s.details[phase];
      const keys = ['private', 'cpu', 'gpu', 'shared', 'noGPU', 'pdhDiff', 'systemCPU', 'elapsed'];
      console.log(phase, ...keys.map(k => k + '=' + r[k].toFixed(3)), r.motion.late ?? '');
    }
  }
}
