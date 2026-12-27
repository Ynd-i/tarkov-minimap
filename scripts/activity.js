'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFile } = require('node:child_process');
const { listFolders, tsOf } = require('../src/logs.js');

const usage = 'Usage: node scripts/activity.js [Logs-directory] [--once] [--logs-only]\n       node scripts/activity.js --packets';

function directory(dir) {
  try { return fs.statSync(dir).isDirectory(); } catch { return false; }
}

function findLogs() {
  try {
    const settings = path.join(process.env.APPDATA, 'Tarkov Minimap', 'settings.json');
    const { logsDir } = JSON.parse(fs.readFileSync(settings, 'utf8'));
    if (logsDir && directory(logsDir)) return logsDir;
  } catch {}
  for (const name of ['Player.log', 'Player-prev.log']) {
    let fd;
    try {
      fd = fs.openSync(path.join(os.homedir(), 'AppData', 'LocalLow', 'Battlestate Games', 'EscapeFromTarkov', name), 'r');
      const buf = Buffer.alloc(32768);
      const n = fs.readSync(fd, buf);
      const m = /([A-Za-z]:[\\/][^\r\n"'<>|*?]*?)[\\/]EscapeFromTarkov_Data[\\/]/.exec(buf.toString('utf8', 0, n));
      if (m) {
        const logs = path.join(m[1], 'Logs');
        if (directory(logs)) return logs;
      }
    } catch {}
    finally { if (fd !== undefined) fs.closeSync(fd); }
  }
  return ['C:\\Battlestate Games\\EFT\\Logs', 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Escape from Tarkov\\build\\Logs'].find(directory);
}

function classify(source, msg) {
  if (source === 'application') {
    if (msg.startsWith('TRACE-NetworkGameCreate')) return ['RAID', 'Network game creation'];
    if (msg.startsWith('GameStarted:')) return ['RAID', 'Started'];
    if (/^Reason:\w+, Position:\(/.test(msg)) return ['RAID', 'Movement correction'];
    if (msg.startsWith('GC mode switched to Enabled')) return ['RAID', 'Closed'];
    return;
  }
  if (source === 'push-notifications') {
    if (msg.startsWith('Got notification')) return ['IN', 'Push notification'];
    return;
  }

  const ws = /^WebSocketSharp - (?:binary |text )?message (received|sent)\b/i.exec(msg);
  if (ws) {
    const type = /\bpayloadType=(userConfirmed|userMatchOver)(?=,|\s|$)/.exec(msg);
    const length = /\bpayloadLength=(\d{1,10})(?=,|\s|$)/.exec(msg);
    const label = 'WebSocket' + (type ? ' ' + type[1] : '') + (length ? ' payloadLength=' + length[1] : '');
    return [ws[1].toLowerCase() === 'received' ? 'IN' : 'OUT', label];
  }
  const req = /^HTTP request[\s:-]+(?:method[=:]\s*)?(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\b/i.exec(msg);
  if (req) return ['OUT', 'HTTP request ' + req[1].toUpperCase()];
  const res = /^HTTP response[\s:-]+(?:status(?:Code)?[=:]\s*)?([1-5]\d\d)\b/i.exec(msg);
  if (res) return ['IN', 'HTTP response ' + res[1]];
  return ['?', 'Backend entry'];
}

class ActivityLogs {
  constructor(dir) {
    this.dir = dir;
    this.files = new Map();
    this.pendingBaseline = new Set();
    this.buf = Buffer.alloc(65536);
  }

  poll(skipExisting = false) {
    this.unreadable = false;
    const latest = listFolders(this.dir).at(-1);
    const rows = [];
    if (!latest || (this.session && latest.time < this.session.time)) {
      this.hasBackend = false;
      return rows;
    }
    if (this.session && this.session.dir !== latest.dir) {
      if (directory(this.session.dir)) this.readSession(rows, false);
      this.files.clear();
      this.pendingBaseline.clear();
    }
    this.session = latest;
    this.readSession(rows, skipExisting);
    return rows.sort((a, b) => a.t - b.t);
  }

  readSession(rows, skipExisting) {
    this.hasBackend = false;
    let entries;
    try { entries = fs.readdirSync(this.session.dir, { withFileTypes: true }); }
    catch { this.unreadable = true; return; }
    for (const entry of entries) {
      const match = /(?:^| )(application|backend|push-notifications)(?:_\d+)?\.log$/i.exec(entry.name);
      if (!match || !entry.isFile()) continue;
      const source = match[1].toLowerCase();
      if (source === 'backend') this.hasBackend = true;
      const filename = path.join(this.session.dir, entry.name);
      if (skipExisting) this.pendingBaseline.add(entry.name);
      let fd;
      try {
        const { size, ino } = fs.statSync(filename);
        const key = ino || entry.name;
        const baseline = this.pendingBaseline.delete(entry.name);
        let file = this.files.get(key);
        if (!file || size < file.offset) {
          file = { offset: baseline ? size : 0, carry: '' };
          this.files.set(key, file);
        }
        if (file.offset === size) continue;
        fd = fs.openSync(filename, 'r');
        while (file.offset < size) {
          const n = fs.readSync(fd, this.buf, 0, Math.min(this.buf.length, size - file.offset), file.offset);
          if (!n) break;
          file.offset += n;
          const lines = (file.carry + this.buf.toString('utf8', 0, n)).split('\n');
          file.carry = lines.pop().slice(0, 4096);
          for (const raw of lines) {
            const line = raw.replace(/^\uFEFF/, '');
            const t = tsOf(line);
            const start = line.indexOf('|' + source + '|');
            if (t == null || start < 0) continue;
            const event = classify(source, line.slice(start + source.length + 2));
            if (event) rows.push({ t, kind: event[0], label: event[1] });
          }
        }
      } catch {
        this.unreadable = true;
      } finally { if (fd !== undefined) fs.closeSync(fd); }
    }
  }
}

const snapshot = [
  "$ErrorActionPreference = 'Stop'",
  "try { $ids = @(Get-Process -Name EscapeFromTarkov | Select-Object -ExpandProperty Id) }",
  "catch { if ($_.FullyQualifiedErrorId -like 'NoProcessFoundForGivenName*') { 'null'; exit 0 }; throw }",
  "$ports = @(Get-NetTCPConnection | Where-Object { $_.OwningProcess -in $ids -and $_.State -eq 'Established' } | Select-Object -ExpandProperty RemotePort)",
  '$udp = @(Get-NetUDPEndpoint | Where-Object { $_.OwningProcess -in $ids }).Count',
  '@{ ports = $ports; udp = $udp } | ConvertTo-Json -Compress',
].join('\n');

function socketSummary(text) {
  const data = JSON.parse(text);
  if (data === null) return 'Waiting for EscapeFromTarkov.exe';
  const { ports, udp } = data;
  if (!Array.isArray(ports) || !ports.every(p => Number.isInteger(p) && p > 0 && p <= 65535) ||
      !Number.isInteger(udp) || udp < 0) throw new Error('Invalid socket snapshot');
  const unique = [...new Set(ports)].sort((a, b) => a - b);
  return 'TCP established ' + ports.length + (unique.length ? ' (remote ports ' + unique.join(', ') + ')' : '') +
    ' | UDP local endpoints ' + udp;
}

function watchSockets(once) {
  const powershell = path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  let last;
  function sample() {
    execFile(powershell, ['-NoProfile', '-NonInteractive', '-Command', snapshot], { windowsHide: true, timeout: 10000 }, (err, stdout) => {
      let state = 'Socket snapshot unavailable';
      if (!err) {
        try { state = socketSummary(stdout); } catch {}
      }
      if (state !== last) console.log(new Date().toTimeString().slice(0, 8), 'WINDOWS', state);
      last = state;
      if (!once) setTimeout(sample, 5000);
    });
  }
  sample();
}

function main(args) {
  if (args.includes('--help')) return console.log(usage);
  if (args.length === 1 && args[0] === '--packets') return require('./packet-capture.js').watchPackets();
  const once = args.includes('--once');
  const sockets = process.platform === 'win32' && !args.includes('--logs-only');
  const paths = args.filter(a => a !== '--once' && a !== '--logs-only');
  if (paths.length > 1 || paths[0]?.startsWith('-')) {
    console.error(usage);
    process.exitCode = 1;
    return;
  }
  const dir = paths.length ? paths[0] : process.platform === 'win32' && findLogs();
  if (!dir || !directory(dir)) {
    console.error('Cannot find game logs. Pass the Logs folder containing log_... session folders.');
    if (paths.length || !sockets) {
      process.exitCode = 1;
      return;
    }
  }
  console.log(once ? 'Latest session log summary' : 'Watching new activity. Press Ctrl+C to stop.');
  if (sockets) watchSockets(once);
  if (!dir) return;
  const logs = new ActivityLogs(dir);
  const totals = { IN: 0, OUT: 0, '?': 0, RAID: 0 };
  let first = true;
  function poll() {
    const previous = logs.session?.dir;
    const hadBackend = logs.hasBackend;
    const rows = logs.poll(first && !once);
    if (!logs.session && first) {
      console.error(once ? 'No readable log_... session folders found in Logs.' : 'Waiting for a session in Logs.');
      if (once) process.exitCode = 1;
    }
    if (logs.session && (logs.session.dir !== previous || hadBackend !== logs.hasBackend)) {
      console.log('Reading the latest session.', logs.hasBackend ? 'Backend log found.' : 'No backend log found.');
    }
    if (logs.unreadable) {
      console.error(once ? 'Some logs were unreadable. Totals are incomplete.' : 'Some logs were unreadable. Retrying.');
      if (once) process.exitCode = 1;
    }
    for (const { t, kind, label } of rows) {
      totals[kind]++;
      if (kind === '?') continue;
      const time = new Date(t);
      const stamp = time.toTimeString().slice(0, 8) + '.' + String(time.getMilliseconds()).padStart(3, '0');
      console.log(stamp, 'LOG', kind, label);
    }
    if (logs.session && (first || rows.length)) console.log('Log totals | IN', totals.IN, '| OUT', totals.OUT, '| Unclassified backend', totals['?']);
    first = false;
  }
  poll();
  if (!once) setInterval(poll, 1000);
}

if (require.main === module) main(process.argv.slice(2));
module.exports = { ActivityLogs, socketSummary };
