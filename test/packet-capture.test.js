'use strict';

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const { capturePlan, fields, readPacket } = require('../scripts/packet-capture.js');

const local = '192.0.2.10';
const remote = '198.51.100.20';
const adapter = { id: '{11111111-2222-3333-4444-555555555555}', addresses: [local, '2001:db8::1'] };
const tcp = { LocalAddress: local, LocalPort: 51000, RemoteAddress: remote, RemotePort: 80 };
const udp = { LocalAddress: '0.0.0.0', LocalPort: 51002 };
const snapshot = { ids: [4242], adapters: [adapter], tcp: [tcp], udp: [udp] };
const plan = capturePlan(snapshot);
assert.equal(capturePlan(null), null);
assert.equal(capturePlan({ ...snapshot, tcp: [], udp: [] }), null);
assert.equal(capturePlan({ ...snapshot, adapters: [] }), null);
assert.equal(capturePlan({ ...snapshot, adapters: [{ ...adapter, id: 'invalid' }] }), null);
assert.equal(capturePlan({ ...snapshot, tcp: [{ ...tcp, RemoteAddress: '0.0.0.0 or tcp' }], udp: [] }), null);
assert.throws(() => capturePlan({ ...snapshot, ids: ['1 || tcp'] }));
assert.ok(plan.capture.includes('-p'));
assert.ok(plan.capture.includes('--process-info=basic'));
assert.equal(plan.capture[plan.capture.indexOf('-w') + 1], '-');
const filter = plan.capture[plan.capture.indexOf('-f') + 1];
assert.ok(filter.includes('src host 192.0.2.10 and src port 51000 and dst host 198.51.100.20 and dst port 80'));
assert.ok(filter.includes('dst host 192.0.2.10 and dst port 51000 and src host 198.51.100.20 and src port 80'));
assert.ok(filter.includes('src host 192.0.2.10 and src port 51002'));
assert.ok(filter.includes('dst host 192.0.2.10 and dst port 51002'));
assert.doesNotMatch(filter, /2001:db8/);
assert.match(plan.decode[plan.decode.indexOf('-Y') + 1], /frame\.process\.pid == 4242/);
assert.ok(plan.decode.includes('occurrence=a'));
assert.equal(plan.decode[plan.decode.indexOf('-r') + 1], '-');
assert.ok(plan.decode.includes('-n') && plan.decode.includes('tls.keylog_file:'));
assert.ok(!plan.decode.some(name => /authorization|cookie|query|password/i.test(name)));
console.log('ok  packet mode requires scoped server and local socket filters plus process ownership');

const sample = {
  'frame.number': '42', 'frame.process.pid': '4242', 'frame.protocols': 'eth:ip:tcp:http',
  'tcp.stream': '0', 'tcp.srcport': '51000', 'tcp.dstport': '80',
  'http.request.method': 'GET', 'http.request.uri': '/api/status',
};
const read = data => readPacket(fields.map(key => data[key] || '').join('\t'), plan);
assert.deepEqual(read(sample), { frame: '42', flow: 'TCP 0', direction: 'OUT', kind: 'PLAINTEXT', detail: 'HTTP GET /api/status' });
assert.equal(read({ ...sample, 'http.request.method': 'GET,POST', 'http.request.uri': '/health,/api/update',
  'http.content_type': 'application/json', 'http.file_data': '7b226f6b223a747275657d' }).kind, 'UNKNOWN');
assert.equal(read({ ...sample, 'frame.process.pid': '' }), undefined);
assert.equal(read({ ...sample, 'frame.process.pid': '333' }), undefined);
assert.equal(read({ ...sample, 'tcp.srcport': '52001' }), undefined);
assert.equal(read({ ...sample, 'frame.number': '1\nsecret' }), undefined);
assert.equal(readPacket('incomplete', plan), undefined);
assert.deepEqual(read({
  'frame.number': '43', 'frame.process.pid': '4242', 'frame.protocols': 'eth:ip:udp:data',
  'udp.stream': '1', 'udp.srcport': '443', 'udp.dstport': '51002',
}), { frame: '43', flow: 'UDP 1', direction: 'IN', kind: 'UNKNOWN', detail: 'Unrecognized payload' });
console.log('ok  packet rows skip unknown owners and invalid frame or port data');

const run = args => spawnSync(process.execPath, [path.join(__dirname, '../scripts/activity.js'), ...args], { encoding: 'utf8', timeout: 5000 });
assert.match(run(['--help']).stdout, /--packets/);
for (const other of ['--once', '--logs-only', 'folder']) {
  const result = run(['--packets', other]);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Usage/);
}
if (process.platform !== 'win32') {
  const result = run(['--packets']);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Wireshark 5.*Npcap/);
}
console.log('ok  capture requires explicit standalone packet mode');
