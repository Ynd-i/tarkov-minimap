'use strict';

// Host-side preparation. Stage only the public data used in the original VM run.
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const hash = data => crypto.createHash('sha256').update(data).digest('hex');

function route() {
  const rows = [];
  for (let i = 0; i <= 200; i++) {
    const a = i / 40;
    rows.push([180 + 6 * Math.sin(a), -40 + 6 * (1 - Math.cos(a)), a].join('\t'));
  }
  return rows.join('\n') + '\n';
}

function prepare(mapdata, client, sampler, output) {
  const kit = new Map();
  const manifest = fs.readFileSync(path.join(__dirname, 'fixture.sha256'), 'utf8');
  for (const line of manifest.trim().split(/\r?\n/)) {
    const [expected, name] = line.split('  ');
    const data = fs.readFileSync(path.join(mapdata, name));
    assert.equal(hash(data), expected, 'Unexpected map data in ' + name);
    kit.set('mapdata/' + name, data);
  }
  for (const source of ['run.ps1', 'collect.ps1', 'bench-entry.cjs']) {
    kit.set(source, fs.readFileSync(path.join(__dirname, source)));
  }
  kit.set('poses.tsv', route());
  kit.set('sampler.exe', fs.readFileSync(sampler));
  kit.set('tarkov-minimap.exe', fs.readFileSync(client));

  // Fail on a reused folder so old tiles, logs and profiles cannot leak into a run.
  fs.mkdirSync(output);
  fs.mkdirSync(path.join(output, 'mapdata', 'svg'), {recursive: true});
  const fingerprints = [];
  for (const [file, data] of kit) {
    fs.writeFileSync(path.join(output, file), data);
    fingerprints.push(hash(data) + '  ' + file);
  }
  fs.writeFileSync(path.join(output, 'fingerprints.txt'), fingerprints.join('\n') + '\n');
}

if (require.main === module) {
  if (process.argv.length !== 6) {
    throw Error('Usage: node prepare.cjs MAPDATA TARKOV-MINIMAP.EXE SAMPLER.EXE NEW-KIT-DIR');
  }
  prepare(...process.argv.slice(2));
}

module.exports = {prepare, route};
