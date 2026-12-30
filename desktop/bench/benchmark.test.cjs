'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert/strict');
const test = require('node:test');
const {route} = require('./prepare.cjs');
const {aggregate, checkSchedule, readEvents, readCounters} = require('./analyze.cjs');
const {pairedStats, trialsCsv} = require('./summary.cjs');

test('positions carry only x, z and heading, including the initial point', () => {
  const poses = route().trim().split('\n').map(s => s.split('\t').map(Number));
  assert.equal(poses.length, 201);
  assert.deepEqual(poses[0], [180, -40, 0]);
  assert(poses.every(row => row.length === 3 && row.every(Number.isFinite)));
  const [x, z, a] = poses.at(-1);
  assert.deepEqual([x.toFixed(4), z.toFixed(4), a], ['174.2465', '-35.7020', 5]);
});

function pilot() {
  const motion = {updates: 200, frames: 200, late: 0, worstMs: 8, x: 174.2465, z: -35.7020};
  return {
    start: {time: 0}, adapter: {time: 0},
    'static-begin': {time: 2000, attrs: {visible: 'true'}},
    'static-end': {time: 8000, attrs: {visible: 'true'}},
    'pan-begin': {time: 8000}, 'pan-end': {time: 18130, attrs: {...motion, zoom: 0}},
    'move-begin': {time: 19830}, 'move-end': {time: 29960, attrs: {...motion, zoom: 2}},
    'tray-begin': {time: 32460, attrs: {visible: 'false'}},
    'tray-end': {time: 38460, attrs: {visible: 'false'}},
    done: {time: 38460, details: 'ok'},
  };
}

test('rejects shortened or incomplete timings instead of reporting them as zero', () => {
  const events = pilot();
  checkSchedule(events, false);
  assert.throws(() => checkSchedule(events, true), /Incomplete interval/);
  assert.throws(() => checkSchedule({...events, 'tray-end': undefined}, false), /Missing timing event/);
  delete events['move-end'].attrs.worstMs;
  assert.throws(() => checkSchedule(events, false), /move worstMs/);
});

test('excludes boundary intervals and weights the busiest engine across processes by elapsed time', t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'minimap-bench-'));
  t.after(() => fs.rmSync(dir, {recursive: true, force: true}));
  const processes = ['Browser', 'Tab', 'Utility', 'GPU'].map((type, i) => ({type, pid: i + 1}));
  const sys = ['seq,wallMs,qpc,freq,cpus,pidCount,engineCounters,systemIdle,kernel,user,freeRam'];
  const proc = ['seq,pid,cpu100ns,ws,privateWS,privateCommit,pdhPrivateWS,error'];
  const gpu = ['seq,pid,metric,instance,value'];
  for (let seq = 0; seq <= 38; seq++) {
    // The first complete static interval lasts 1.4 s, the next one lasts 0.6 s.
    const ms = seq * 1000 + (seq === 4 ? 400 : 0);
    sys.push([seq, ms, ms * 1000, 1000000, 6, 4, 5, seq * 8, seq * 9, seq, 2 ** 30].join(','));
    for (const {pid} of processes) {
      const bytes = Math.max(1, seq - 2) * 2 ** 20;
      proc.push([seq, pid, seq * 150000, bytes * 2, bytes, bytes * 3, bytes, 0].join(','));
      gpu.push([seq, pid, 'busy', 'pid_' + pid + '_luid_0_phys_0_eng_0', pid].join(','));
    }
    gpu.push([seq, 1, 'busy', 'pid_1_luid_0_phys_0_eng_1', seq === 3 ? 99 : seq === 4 ? 20 : 6].join(','));
  }
  const write = (name, lines) => fs.writeFileSync(path.join(dir, name), lines.join('\r\n'));
  write('sampler-log.txt', ['playerPixel=visible checks=1', 'root=1 exit=0']);
  write('system.csv', sys);
  write('processes.csv', proc);
  write('gpu.csv', gpu);
  const {details} = readCounters(dir, pilot(), processes);
  assert.equal(details.static.intervals, 4);
  assert.equal(details.static.private, 12);
  assert.equal(details.static.cpu, 1);
  assert.equal(details.static.gpu, 13.5);
  assert.equal(details.static.peakGPU, 20);
  write('system.csv', sys.slice(0, -3));
  assert.throws(() => readCounters(dir, pilot(), processes), /Incomplete tray coverage/);
});

const reference = process.env.BENCHMARK_REFERENCE;
test('replays the original twelve trials and matches all per-phase fields and CSV bytes', {skip: !reference}, () => {
  const original = JSON.parse(fs.readFileSync(path.join(reference, 'analysis.json'), 'utf8'));
  const poses = fs.readFileSync(path.join(reference, 'evidence', 'poses.tsv'), 'utf8').trim().split(/\r?\n/);
  assert.equal(route().trim(), poses.map(line => line.split('\t').slice(0, 3).join('\t')).join('\n'));
  const rows = original.rows.map(({name, platform, root, rel, pair, details}) => {
    const dir = path.join(reference, rel);
    const events = readEvents(dir);
    checkSchedule(events, true);
    // The old prototype had no engine.json. Compare only the shared sampler and
    // route protocol here. The paired report still requires full application evidence.
    const processes = platform === 'rust' ? [{pid: root, type: 'Rust'}]
      : JSON.parse(fs.readFileSync(path.join(dir, 'engine.json'), 'utf8')).processes;
    const run = readCounters(dir, events, processes);
    assert.deepEqual(run.details, details);
    return {name, platform, pair, ...run};
  });
  assert.equal(rows.length, 12);
  const report = aggregate(rows);
  assert.deepEqual(report, original.report);
  assert.deepEqual(pairedStats(rows, report), original.simple);
  assert.equal(trialsCsv(rows), fs.readFileSync(path.join(reference, 'trials.csv'), 'utf8'));
});
