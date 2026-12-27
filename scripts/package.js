'use strict';
// Builds a portable copy that runs on another Windows PC without Node or an installer:
//   dist\Tarkov Minimap <version>\Tarkov Minimap.exe   (the Electron runtime, renamed)
//   dist\Tarkov Minimap <version>\resources\app\...    (this app, without tests and build scripts)
// and packs it into dist\Tarkov-Minimap-<version>.zip. Nothing from %APPDATA% goes in: settings,
// quests and recordings stay on the PC they were made on.
//   node scripts/package.js            build the folder and the zip
//   node scripts/package.js --no-zip   build the folder only

const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');

const root = path.join(__dirname, '..');
const pkg = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
const name = pkg.productName + ' ' + pkg.version;
const dist = path.join(root, 'dist');
const out = path.join(dist, name);
const runtime = path.join(root, 'node_modules', 'electron', 'dist');
const APP = ['main.js', 'preload.js', 'package.json', 'README.md', 'renderer', 'src', 'data', 'bin', 'assets'];

if (!fs.existsSync(path.join(runtime, 'electron.exe'))) throw new Error('Electron runtime not found: run "npm install" first');
if (!fs.existsSync(path.join(root, 'bin'))) fs.mkdirSync(path.join(root, 'bin'));

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
fs.cpSync(runtime, out, { recursive: true, preserveTimestamps: true });
fs.renameSync(path.join(out, 'electron.exe'), path.join(out, pkg.productName + '.exe'));
fs.rmSync(path.join(out, 'resources', 'default_app.asar'), { force: true });
const app = path.join(out, 'resources', 'app');
fs.mkdirSync(app, { recursive: true });
for (const item of APP) fs.cpSync(path.join(root, item), path.join(app, item), { recursive: true, preserveTimestamps: true });
// The helpers are built fresh from their sources into the package: bin\\ may hold an older build
// that could not be replaced because a running minimap was using it. The sources go along for
// reading (helper-sources\\), but not where the packaged app would look for them: it uses the
// helpers as shipped and never compiles on the other PC.
const win = process.env.WINDIR || 'C:\\Windows';
const net = ['Framework64', 'Framework'].map((f) => path.join(win, 'Microsoft.NET', f, 'v4.0.30319')).find((d) => fs.existsSync(path.join(d, 'csc.exe')));
if (!net) throw new Error('no C# compiler (.NET Framework 4) to build the helpers with');
const winmd = ['Foundation', 'Graphics', 'Media', 'Storage', 'Globalization'].map((n) => '-r:' + path.join(win, 'System32', 'WinMetadata', 'Windows.' + n + '.winmd'));
const REFS = { ocrpanel: ['System.Runtime.dll', 'System.Runtime.WindowsRuntime.dll'].map((f) => '-r:' + path.join(net, f)).concat(winmd) };
for (const h of ['mousewatch', 'shotkey', 'ocrpanel']) {
  const exe = path.join(app, 'bin', h + '.exe');
  fs.rmSync(exe, { force: true });
  execFileSync(path.join(net, 'csc.exe'), ['-nologo', '-optimize+', '-platform:anycpu', '-out:' + exe].concat(REFS[h] || [], [path.join(root, 'native', h + '.cs')]), { stdio: 'inherit' });
  if (!fs.existsSync(exe)) throw new Error('could not build ' + h + '.exe');
}
for (const f of fs.readdirSync(path.join(app, 'bin'))) if (!/^(mousewatch|shotkey|ocrpanel)\.exe$/.test(f)) fs.rmSync(path.join(app, 'bin', f), { force: true, recursive: true });
fs.cpSync(path.join(root, 'native'), path.join(out, 'helper-sources'), { recursive: true });
// the packaged copy needs no development entries
const slim = Object.assign({}, pkg);
delete slim.devDependencies;
delete slim.scripts;
fs.writeFileSync(path.join(app, 'package.json'), JSON.stringify(slim, null, 2) + '\n');
fs.copyFileSync(path.join(root, 'README.md'), path.join(out, 'README.md'));

let files = 0, bytes = 0;
(function walk(d) {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) walk(p); else { files++; bytes += fs.statSync(p).size; }
  }
})(out);
console.log('folder: ' + out + ' (' + files + ' files, ' + Math.round(bytes / 1048576) + ' MB)');

if (!process.argv.includes('--no-zip')) {
  const zip = path.join(dist, pkg.productName.replace(/ /g, '-') + '-' + pkg.version + '.zip');
  fs.rmSync(zip, { force: true });
  // Windows' own tar writes zip files when asked by extension
  execFileSync(path.join(process.env.WINDIR || 'C:\\Windows', 'System32', 'tar.exe'), ['-a', '-c', '-f', zip, '-C', dist, name], { stdio: 'inherit' });
  console.log('zip:    ' + zip + ' (' + Math.round(fs.statSync(zip).size / 1048576) + ' MB)');
}
