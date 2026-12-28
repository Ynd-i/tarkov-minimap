'use strict';

const fs = require('node:fs');
const { isIP } = require('node:net');
const os = require('node:os');
const path = require('node:path');
const readline = require('node:readline');
const { execFile, spawn } = require('node:child_process');
const { promisify } = require('node:util');
const { packetSummary } = require('./packet-summary.js');

const query = [
  "$ErrorActionPreference = 'Stop'",
  "$ids = @(Get-Process -Name EscapeFromTarkov -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)",
  "if (!$ids.Count) { 'null'; exit }",
  '$tcp = @(Get-NetTCPConnection | Where-Object { $_.OwningProcess -in $ids -and $_.State -eq "Established" } | Select-Object LocalAddress,LocalPort,RemoteAddress,RemotePort)',
  '$udp = @(Get-NetUDPEndpoint | Group-Object LocalPort | Where-Object { $_.Count -eq 1 -and $_.Group[0].OwningProcess -in $ids } | ForEach-Object { $_.Group[0] } | Select-Object LocalAddress,LocalPort)',
  '$ip = @(Get-NetIPAddress | Where-Object { $_.AddressState -eq "Preferred" })',
  '$adapters = @(Get-NetAdapter | Where-Object { $_.Status -eq "Up" } | ForEach-Object {',
  '  $index = $_.ifIndex',
  '  @{ id = [string]$_.InterfaceGuid; addresses = @($ip | Where-Object { $_.InterfaceIndex -eq $index } | Select-Object -ExpandProperty IPAddress) }',
  '})',
  '@{ ids = $ids; tcp = $tcp; udp = $udp; adapters = $adapters } | ConvertTo-Json -Depth 4 -Compress',
].join('\n');

const fields = [
  'frame.number', 'frame.protocols', 'frame.process.pid', 'tcp.stream', 'udp.stream',
  'tcp.srcport', 'tcp.dstport', 'udp.srcport', 'udp.dstport',
  'tls.record.content_type', 'tls.record.opaque_type', 'dtls.record.content_type',
  'quic.version', 'quic.long.packet_type', 'http.request.method', 'http.request.uri',
  'http.response.code', 'http.request_in', 'http.content_type', 'http.file_data', 'websocket.payload', 'data.data',
];

function capturePlan(snapshot) {
  if (!snapshot) return null;
  const { ids, tcp, udp, adapters } = snapshot;
  if (!ids.length || !ids.every(n => Number.isInteger(n) && n > 0)) throw new Error('Invalid process ID');
  const port = p => Number.isInteger(p) && p > 0 && p <= 65535;
  const address = ip => !ip.includes('%') && isIP(ip) && !['0.0.0.0', '::', '::1'].includes(ip) && !ip.startsWith('127.');
  const local = { tcp: new Set(), udp: new Set() };
  const interfaces = [];
  for (const { id, addresses } of adapters) {
    if (!/^\{[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}\}$/i.test(id)) continue;
    const filters = new Set();
    for (const ip of addresses.filter(address)) {
      for (const { LocalAddress, LocalPort, RemoteAddress, RemotePort } of tcp) {
        if (LocalAddress !== ip || !port(LocalPort) || !address(RemoteAddress) || !port(RemotePort)) continue;
        const out = 'src host ' + ip + ' and src port ' + LocalPort + ' and dst host ' + RemoteAddress + ' and dst port ' + RemotePort;
        const back = 'dst host ' + ip + ' and dst port ' + LocalPort + ' and src host ' + RemoteAddress + ' and src port ' + RemotePort;
        filters.add('(tcp and ((' + out + ') or (' + back + ')))');
        local.tcp.add(LocalPort);
      }
      for (const { LocalAddress, LocalPort } of udp) {
        const wildcard = isIP(ip) === 4 ? '0.0.0.0' : '::';
        if (!port(LocalPort) || (LocalAddress !== ip && LocalAddress !== wildcard)) continue;
        filters.add('(udp and ((src host ' + ip + ' and src port ' + LocalPort + ') or (dst host ' + ip + ' and dst port ' + LocalPort + ')))');
        local.udp.add(LocalPort);
      }
    }
    if (filters.size) interfaces.push({ id, filter: [...filters].sort().join(' or ') });
  }
  if (!interfaces.length) return null;
  const capture = ['-p', '-q', '--process-info=basic', '-a', 'duration:120', '-w', '-'];
  for (const { id, filter } of interfaces.sort((a, b) => a.id.localeCompare(b.id))) {
    capture.push('-i', '\\Device\\NPF_' + id, '-f', filter);
  }
  const owner = [...ids].sort((a, b) => a - b).map(id => 'frame.process.pid == ' + id).join(' || ');
  const decode = ['-n', '-l', '-r', '-', '-o', 'tls.keylog_file:', '-o', 'tls.psk:', '-o', 'http.decompress_body:FALSE',
    '-Y', '(' + owner + ') && (tcp.len > 0 || udp.length > 8)', '-T', 'fields', '-E', 'occurrence=a', '-E', 'escape=y',
    ...fields.flatMap(name => ['-e', name])];
  return { ids, capture, decode, local };
}

function readPacket(line, plan) {
  const values = line.split('\t');
  if (values.length !== fields.length) return;
  const data = Object.fromEntries(fields.map((key, i) => [key, values[i]]));
  if (!plan.ids.includes(Number(data['frame.process.pid']))) return;
  const frame = data['frame.number'];
  const protocol = data['tcp.srcport'] ? 'tcp' : 'udp';
  const ports = plan.local[protocol];
  const out = ports.has(Number(data[protocol + '.srcport']));
  const incoming = ports.has(Number(data[protocol + '.dstport']));
  const stream = data[protocol + '.stream'];
  if ((!out && !incoming) || !/^\d+$/.test(frame) || !/^\d+$/.test(stream)) return;
  const direction = out && incoming ? '?' : out ? 'OUT' : 'IN';
  return { frame, flow: protocol.toUpperCase() + ' ' + stream, direction, ...packetSummary(data) };
}

function startCapture(folder, plan, onError) {
  const config = fs.mkdtempSync(path.join(os.tmpdir(), 'activity-'));
  const env = { ...process.env, WIRESHARK_CONFIG_DIR: config };
  delete env.SSLKEYLOGFILE;
  const options = { windowsHide: true, env, stdio: ['ignore', 'pipe', 'ignore'] };
  const source = spawn(path.join(folder, 'dumpcap.exe'), plan.capture, options);
  const decoder = spawn(path.join(folder, 'tshark.exe'), plan.decode, { ...options, stdio: ['pipe', 'pipe', 'ignore'] });
  const lines = readline.createInterface({ input: decoder.stdout, crlfDelay: Infinity });
  const counts = new Map();
  let stopped = false;
  function flush() {
    for (const [label, count] of counts) console.log(new Date().toTimeString().slice(0, 8), label, 'x' + count);
    counts.clear();
  }
  const timer = setInterval(flush, 2000);
  function stop() {
    if (stopped) return;
    stopped = true;
    clearInterval(timer);
    flush();
    lines.close();
    source.kill();
    decoder.kill();
  }
  function failed() {
    if (stopped) return;
    stop();
    onError();
  }
  lines.on('line', line => {
    if (stopped) return;
    const row = readPacket(line, plan);
    if (!row) return;
    const label = [row.flow, row.direction, row.kind, row.detail].join(' ');
    if (row.kind === 'PLAINTEXT') console.log(new Date().toTimeString().slice(0, 8), '#' + row.frame, label);
    else counts.set(label, 1 + (counts.get(label) || 0));
  });
  source.on('error', failed);
  source.stdout.on('error', failed);
  decoder.on('error', failed);
  decoder.stdin.on('error', failed);
  lines.on('error', failed);
  source.stdout.pipe(decoder.stdin);
  source.on('close', code => { if (code !== 0) failed(); });
  decoder.on('close', code => {
    fs.rm(config, { recursive: true, force: true }, err => {
      if (err) console.error('Could not remove the temporary Wireshark configuration folder.');
    });
    if (code !== 0) failed();
    else if (source.exitCode === null) source.once('close', stop);
    else if (source.exitCode !== 0) failed();
    else stop();
  });
  return { stop, get stopped() { return stopped; } };
}

async function watchPackets() {
  const folder = path.join(process.env.ProgramW6432 || process.env.ProgramFiles || 'C:\\Program Files', 'Wireshark');
  if (process.platform !== 'win32' || !['dumpcap.exe', 'tshark.exe'].every(f => fs.existsSync(path.join(folder, f)))) {
    console.error('Packet mode needs Windows, Wireshark 5 with TShark and Npcap. Watch and Review still work without them.');
    process.exitCode = 1;
    return;
  }
  const powershell = path.join(process.env.SystemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  const run = promisify(execFile);
  let current, revision, timer, done = false;
  function stop() {
    done = true;
    clearTimeout(timer);
    current?.stop();
  }
  process.once('SIGINT', stop);
  process.once('SIGTERM', stop);
  function failed() {
    console.error('Packet capture failed. Check Wireshark 5, Npcap and permission to capture on this adapter.');
    process.exitCode = 1;
    stop();
  }
  async function poll() {
    let snapshot, plan;
    try {
      const { stdout } = await run(powershell, ['-NoProfile', '-NonInteractive', '-Command', query], { windowsHide: true, timeout: 8000 });
      snapshot = JSON.parse(stdout);
      plan = capturePlan(snapshot);
    } catch {
      if (done) return;
      console.error('Cannot verify game socket ownership. Packet capture stopped.');
      process.exitCode = 1;
      stop();
      return;
    }
    if (done) return;
    const key = plan ? JSON.stringify([plan.capture, plan.decode]) : snapshot ? 'no sockets' : 'no game';
    if (key !== revision || current?.stopped) {
      current?.stop();
      current = null;
      revision = key;
      if (plan) {
        console.log('Starting a new capture. Frame and stream numbers restart here.');
        try { current = startCapture(folder, plan, failed); }
        catch { failed(); return; }
      } else console.log(snapshot ? 'Waiting for eligible game sockets.' : 'Waiting for EscapeFromTarkov.exe.');
    }
    timer = setTimeout(poll, 2000);
  }
  console.log('Tarkov packets | Local previews only | Ctrl+C to stop');
  await poll();
}

module.exports = { capturePlan, fields, readPacket, watchPackets };
