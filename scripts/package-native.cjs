'use strict';
// npm start and npm run package use the native app on Windows.
// For cross builds, use npm run package:native -- --target x86_64-pc-windows-gnu.
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');
const pkg = require('../package.json');

const root = path.join(__dirname, '..');
const windows = process.platform === 'win32';
const cargo = ['--release', '--manifest-path', 'desktop/Cargo.toml', '--bin', pkg.name];
const args = process.argv.slice(2);

if (args[0] === 'start' || args[0] === 'start:native') {
  const native = args.shift() === 'start:native' || windows;
  const result = native
    ? spawnSync('cargo', ['run', ...cargo, '--', ...args], {
        cwd: root, stdio: 'inherit',
        env: { ...process.env, TARKOV_MINIMAP_SOURCE_GEOMETRY: path.join(root, 'dist', 'lab', 'import') },
      })
    : spawnSync(require('electron'), ['.', ...args], { cwd: root, stdio: 'inherit' });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
} else if (args[0] === 'package' && !windows) {
  require('./package.js');
} else {
  if (args[0] === 'package') args.shift();
  const exe = build(args.filter((arg) => arg !== '--no-zip'));
  stage(exe, !args.includes('--no-zip'));
}

function build(options) {
  // Ask Cargo which executable it produced, including when a custom target
  // directory or an explicit Windows target was selected.
  const result = spawnSync('cargo', ['build', ...cargo, '--message-format=json-render-diagnostics', ...options], {
    cwd: root, stdio: ['inherit', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
  for (const line of result.stdout.split(/\r?\n/)) {
    if (!line.startsWith('{')) continue;
    const item = JSON.parse(line);
    if (item.reason === 'compiler-artifact' && item.target.name === pkg.name &&
        item.target.kind.includes('bin') && item.executable?.endsWith('.exe')) return item.executable;
  }
  throw new Error('Cargo did not produce a Windows executable. For cross builds use --target x86_64-pc-windows-gnu.');
}

function stage(exe, zip) {
  const dist = path.join(root, 'dist');
  const name = pkg.productName + ' Native ' + pkg.version;
  const out = path.join(dist, name);
  const binary = pkg.productName + '.exe';
  fs.mkdirSync(out, { recursive: true });
  fs.copyFileSync(exe, path.join(out, binary));
  fs.copyFileSync(path.join(root, 'README.md'), path.join(out, 'README.md'));
  console.log('folder: ' + out);
  if (!zip) return;

  // Archive only the two shipped files. A tester may keep local geometry or
  // private recordings next to the executable between builds.
  const files = [name + '/' + binary, name + '/README.md'];
  const archive = name.replace(/ /g, '-') + '.zip';
  fs.rmSync(path.join(dist, archive), { force: true });
  const options = { cwd: dist, stdio: 'inherit' };
  if (windows) {
    const tar = path.join(process.env.WINDIR || 'C:\\Windows', 'System32', 'tar.exe');
    execFileSync(tar, ['-a', '-c', '-f', archive, ...files], options);
  } else {
    execFileSync('zip', ['-Xq', archive, ...files], options);
  }
  console.log('zip:    ' + path.join(dist, archive));
}
