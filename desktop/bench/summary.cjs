'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const {inspect, aggregate, phases, med, span} = require('./analyze.cjs');

const variants = ['rust', 'electron'];
const names = {rust: 'Rust + Direct2D', electron: 'Electron'};
const states = {
  tray: 'Hidden after movement', static: 'Visible, stationary',
  pan: 'Moving, fixed zoom', move: 'Moving, indoor zoom',
};
const sum = values => values.reduce((a, b) => a + b, 0);
const fixed = (num, digits = 2) => num.toFixed(digits);
const measurement = (s, digits = 2) =>
  fixed(s.median, digits) + ' (' + fixed(s.low, digits) + ' to ' + fixed(s.high, digits) + ')';
const sign = (num, digits = 2) => Math.abs(num) < 0.5 * 10 ** -digits
  ? fixed(0, digits) : (num > 0 ? '+' : '') + fixed(num, digits);

function loadRuns(dir, batches) {
  assert(batches.length === 2 && new Set(batches).size === 2 && batches.every(b => /^[a-z0-9-]+$/i.test(b)),
    'Supply two distinct batch names in chronological order');
  const expected = [];
  const rows = [];
  for (const [index, batch] of batches.entries()) {
    const rel = 'evidence/' + batch + '-output';
    const folder = path.join(dir, rel);
    const manifest = fs.readFileSync(path.join(folder, 'fingerprints.txt'));
    const kit = crypto.createHash('sha256').update(manifest).digest('hex');
    const order = index === 0 ? variants : [...variants].reverse();
    for (let round = 1; round <= 3; round++) {
      for (const platform of order) expected.push([batch, round, platform].join('-'));
    }
    const runs = fs.readdirSync(folder, {withFileTypes: true})
      .filter(d => d.isDirectory() && /-\d+-(rust|electron)$/.test(d.name));
    assert.equal(runs.length, 6, 'Expected three pairs in ' + batch);
    for (const {name} of runs) {
      const row = inspect(path.join(folder, name), true);
      assert.equal(row.kit, kit, 'Input fingerprints changed in ' + name);
      rows.push({...row, batch, rel: rel + '/' + name});
    }
  }
  rows.sort((a, b) => a.start - b.start);
  assert.deepEqual(rows.map(r => r.name), expected, 'Missing, duplicate or out-of-order trial');
  for (const [i, row] of rows.entries()) {
    assert.equal(row.kit, rows[0].kit, 'The batches used different kits');
    assert.equal(row.reference, rows[0].reference, 'The batches used different Electron versions');
    if (i) assert(row.start > rows[i - 1].finish, 'Overlapping trials');
    row.pair = Math.floor(i / 2) + 1;
  }
  return rows;
}

function pairedStats(rows, report) {
  const pairs = [];
  for (let i = 0; i < rows.length; i += 2) {
    pairs.push(Object.fromEntries(rows.slice(i, i + 2).map(row => [row.platform, row])));
  }
  return phases.map(phase => {
    const rust = report.rust[phase], electron = report.electron[phase];
    const stats = {};
    for (const k of ['private', 'cpu', 'gpu', 'shared']) {
      const differences = pairs.map(pair => pair.rust.details[phase][k] - pair.electron.details[phase][k]);
      stats[k] = {
        paired: span(differences), lower: differences.filter(v => v < 0).length,
        higher: differences.filter(v => v > 0).length, delta: rust[k].median - electron[k].median,
        reduction: electron[k].median > 0 ? 100 * (1 - rust[k].median / electron[k].median) : null,
      };
    }
    return {phase, rust, electron, stats};
  });
}

function trialsCsv(rows) {
  const metrics = [
    'private', 'cpu', 'gpu', 'shared', 'commit', 'working', 'sampledMaxPrivate', 'peakGPU',
    'core', 'systemCPU', 'elapsed', 'intervals', 'noGPU', 'pdhDiff',
  ];
  const out = [[
    'pair', 'trial', 'app', 'phase', 'RAM_private_MiB', 'CPU_pct_of_VM', 'GPU_pct_busiest_engine',
    'GPU_shared_MiB', 'private_commit_MiB', 'total_WS_MiB', 'max_observed_RAM_private_MiB',
    'max_interval_GPU_pct', 'CPU_pct_one_core', 'VM_CPU_pct', 'measured_seconds', 'intervals',
    'intervals_without_GPU_engine', 'median_PDH_diff_MiB', 'updates', 'updates_over_50ms_late',
    'worst_schedule_lag_ms', 'zoom_changes', 'process_count',
  ]];
  for (const row of rows) {
    for (const phase of phases) {
      const r = row.details[phase];
      out.push([
        row.pair, row.name, names[row.platform], phase, ...metrics.map(k => Number(fixed(r[k], 6))),
        r.motion.updates ?? '', r.motion.late ?? '', r.motion.worstMs ?? '', r.motion.zoom ?? '', r.pids.length,
      ]);
    }
  }
  return out.map(row => row.join(',')).join('\r\n') + '\r\n';
}

function markdown(rows, report, simple) {
  const text = [];
  const runs = rows.length / 2;
  const move = simple.find(s => s.phase === 'move').stats;
  const byApp = variant => rows.filter(r => r.platform === variant);
  const observations = rows.flatMap(r => phases.map(phase => r.details[phase]));
  const electron = byApp('electron');
  const rust = byApp('rust');
  const change = (stat, unit, digits = 2) => {
    if (Math.abs(stat.delta) < 0.5 * 10 ** -digits) return 'unchanged at the displayed precision';
    const percent = stat.reduction === null ? '' : ' (' + fixed(Math.abs(stat.reduction), 1) + '%)';
    return fixed(Math.abs(stat.delta), digits) + ' ' + unit + percent + (stat.delta > 0 ? ' higher' : ' lower');
  };
  text.push('# Customs minimap on Windows', '',
    'Compared with Electron during movement with indoor zoom, the Rust client’s private RAM use was ' +
    change(move.private, 'MiB', 1) + '. CPU use was ' + change(move.cpu, 'percentage points') +
    ' and utilization of the busiest GPU engine was ' + change(move.gpu, 'percentage points') + '.',
    '', '## Resource use', '',
    'Values show the median of six trials per client and the range across trials. RAM is the simultaneous private working set of the process tree. CPU is the share of all six virtual processors. GPU is the time-weighted utilization of the busiest app engine in each interval.', '',
    '| State | Client | RAM (MiB) | CPU (%) | GPU (%) |',
    '|---|---|---:|---:|---:|');
  for (const phase of phases) {
    for (const v of variants) {
      const s = report[v][phase];
      const noContext = byApp(v).every(r => r.details[phase].noGPU === r.details[phase].intervals);
      text.push('| ' + [states[phase], names[v], measurement(s.private, 1), measurement(s.cpu),
        noContext ? 'No active context' : measurement(s.gpu)].join(' | ') + ' |');
    }
  }
  const missed = sum(rust.map(r => r.details.tray.noGPU));
  const hidden = sum(rust.map(r => r.details.tray.intervals));
  text.push('', 'A reading of 0.00% is below the displayed precision. Windows reported no app GPU engine in ' +
    missed + ' of ' + hidden + ' hidden Rust intervals. Those intervals count as zero attributed engine time and have a separate count in the CSV.',
    '', '## Difference between medians', '',
    'Each difference subtracts Electron from Rust. The last column counts pairs in which Rust recorded a lower value.', '',
    '| State | RAM change (MiB) | CPU change (points) | GPU change (points) | Lower RAM / CPU / GPU |',
    '|---|---:|---:|---:|---|');
  for (const s of simple) {
    const {private: ram, cpu, gpu} = s.stats;
    text.push('| ' + [states[s.phase], sign(ram.delta, 1), sign(cpu.delta), sign(gpu.delta),
      [ram, cpu, gpu].map(m => m.lower + '/' + runs).join(' · ')].join(' | ') + ' |');
  }
  text.push('', '## Graphics memory and timing', '',
    '| State | Client | Shared GPU memory (MiB) | Private commit (MiB) | Peak sampled RAM (MiB) |',
    '|---|---|---:|---:|---:|');
  for (const phase of phases) {
    for (const v of variants) {
      const s = report[v][phase];
      text.push('| ' + [states[phase], names[v], measurement(s.shared, 1), measurement(s.commit, 1),
        measurement(s.sampledMaxPrivate, 1)].join(' | ') + ' |');
    }
  }
  text.push('', 'The largest per-trial median of dedicated GPU memory was ' +
    fixed(Math.max(...observations.map(s => s.dedicated)), 1) +
    ' MiB. Windows can attribute shared graphics allocations to multiple processes. Graphics memory is reported separately from RAM. An instantaneous peak between samples can be higher.', '',
    '| Pair | Client | Pan late sends | Indoor zoom late sends | Worst input lag | VM CPU during zoom |',
    '|---|---|---:|---:|---:|---:|');
  for (const row of rows) {
    const a = row.details.pan.motion, b = row.details.move.motion;
    text.push('| ' + [row.pair, '[' + names[row.platform] + '](' + row.rel + '/events.tsv)',
      a.late + ' / ' + a.updates, b.late + ' / ' + b.updates, Math.max(a.worstMs, b.worstMs) + ' ms',
      fixed(row.details.move.systemCPU, 1) + '%'].join(' | ') + ' |');
  }
  text.push('', 'A send is late when the input driver starts more than 50 ms after its target. The experiment has no matched frame-presentation timings. Electron may combine input deliveries and the two frame counters have different meanings. These results cannot establish game FPS or physical GPU impact.',
    '', '## Electron processes', '',
    '| Process | Hidden RAM (MiB) | Moving RAM (MiB) | Moving CPU (% of VM) |',
    '|---|---:|---:|---:|');
  for (const [type, label] of [['Browser', 'Main'], ['Tab', 'Renderer'], ['GPU', 'GPU process'], ['Utility', 'Network service']]) {
    const counter = (p, k) => med(electron.map(r => r.details[p].processes.find(s => s.type === type)[k]));
    text.push('| ' + [label, fixed(counter('tray', 'private'), 1), fixed(counter('move', 'private'), 1),
      fixed(counter('move', 'cpu'))].join(' | ') + ' |');
  }
  const lifecycle = v => [...new Set(byApp(v).map(r => r.rendererOnHide || 'unreported'))].join(', ');
  text.push('', 'Moving values refer to indoor zoom. Per-process medians were calculated separately. On hide, Rust reported its renderer as ' + lifecycle('rust') + ' and Electron reported its renderer as ' + lifecycle('electron') + '.',
    '', '## Protocol and checks', '',
    '- Both x64 clients reported a Parallels display adapter and GPU compositing. The comparison used the Rust desktop release and Electron 45.8.2 from ' + rows[0].reference + '. The first three pairs started with Rust and the next three with Electron. Every trial started a new process and used a fresh synthetic profile.',
    '- Both clients received the same cached public Customs SVG and data, log format, screenshot filename and position sequence. Each computed indoor zoom while running. The test excluded the game, live input, networking, friends, OCR and local wall geometry.',
    '- Each visible 340 × 372 window used the same opacity setting. The sampler confirmed the player pixel on the Windows desktop. Both clients reported 56 markers and 13 exits and reached the route endpoint. Captures were taken outside measured phases.',
    '- After warm-up, the client stayed stationary for 14 s. Two 20 s routes followed, one with fixed zoom and one with indoor zoom. Each delivered 400 position and heading pairs at 20 Hz. After six seconds to settle, the hidden phase lasted 16 s.',
    '- Windows samples were one second apart. Complete intervals began at least 200 ms into each phase and ended at least 100 ms before its end. The analysis included ' +
      sum(observations.map(r => r.intervals)) + ' intervals. The shortest measured coverage was ' +
      fixed(Math.min(...observations.map(r => r.elapsed)), 1) + ' s.',
    '- Windows reported zero exit codes for the apps and sampler. The largest within-phase median discrepancy between the private working set and Process V2 counters was ' +
      fixed(Math.max(...observations.map(r => r.pdhDiff)), 3) + ' MiB.',
    '- CPU uses the change in kernel plus user time divided by elapsed time and six processors. GPU attribution sums app process utilization per physical engine before selecting the busiest one. Other processes, including the sampler and Desktop Window Manager, are outside the app totals. Background activity still affects scheduling.',
    '', '[Input hashes](evidence/' + rows[0].batch + '-output/fingerprints.txt) · [Per-run CSV](trials.csv) · [Statistics](analysis.json) · [Raw counters](evidence/)');
  const warnings = rows.filter(r => r.warnings.length);
  if (warnings.length) {
    text.push('', '## Observations', '');
    for (const row of warnings) text.push('- ' + row.name + ' recorded ' + row.warnings.join(', ') + '.');
  }
  text.push('', '## Windows captures', '',
    '| State | Electron | Rust + Direct2D |', '|---|---|---|');
  for (const phase of ['static', 'pan', 'move']) {
    text.push('| ' + [states[phase], ...[electron[0], rust[0]].map(r =>
      '[Open image](' + r.rel + '/' + phase + '.png)')].join(' | ') + ' |');
  }
  return text.join('\n') + '\n';
}

if (require.main === module) {
  const [output, ...batches] = process.argv.slice(2);
  if (!output) throw Error('Usage: node summary.cjs RESULTS-DIR first second');
  const dir = path.resolve(output);
  const rows = loadRuns(dir, batches);
  const report = aggregate(rows);
  const simple = pairedStats(rows, report);
  const text = markdown(rows, report, simple);
  fs.writeFileSync(path.join(dir, 'trials.csv'), trialsCsv(rows));
  fs.writeFileSync(path.join(dir, 'analysis.json'), JSON.stringify({report, simple, rows}, null, 2));
  fs.writeFileSync(path.join(dir, 'report.md'), text);
  console.log(text.split('\n').slice(0, 27).join('\n'));
  for (const row of rows) if (row.warnings.length) console.warn(row.name, row.warnings);
}

module.exports = {loadRuns, pairedStats, trialsCsv, markdown};
