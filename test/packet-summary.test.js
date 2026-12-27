'use strict';

const assert = require('node:assert/strict');
const { packetSummary } = require('../scripts/packet-summary.js');

const http = {
  'frame.protocols': 'eth:ethertype:ip:tcp:http:json',
  'http.request.method': 'POST',
  'http.request.uri': '/api/v1/items/secret/42?token=secret',
  'http.content_type': 'application/json; charset=utf-8',
};
const hex = data => Buffer.from(JSON.stringify(data)).toString('hex');
const request = { ...http, 'http.file_data': hex({ action: 'list', token: 'secret', userId: 12345, count: 2 }) };
assert.deepEqual(packetSummary(request), {
  kind: 'PLAINTEXT', detail: 'HTTP POST /api/v1/items/*/* {"count":2,"action":"list"}',
});
const reply = {
  'frame.protocols': 'eth:ethertype:ipv6:tcp:http:json', 'http.response.code': '200', 'http.request_in': '42',
  'http.content_type': 'application/json',
  'http.file_data': hex({ ok: true, success: true, status: 'ready', chat: 'secret', message: { id: 123 } }),
};
assert.deepEqual(packetSummary(reply), {
  kind: 'PLAINTEXT', detail: 'HTTP 200 reply to #42 {"ok":true,"success":true,"status":"ready"}',
});
console.log('ok  readable HTTP requests and replies expose only selected metadata and JSON values');

const body = hex({ ok: true, status: 'ready', token: 'secret' });
const ws = { 'frame.protocols': 'eth:ip:tcp:http:websocket:data-text-lines', 'websocket.payload': body };
assert.deepEqual(packetSummary(ws), { kind: 'PLAINTEXT', detail: 'WebSocket JSON {"ok":true,"status":"ready"}' });
assert.deepEqual(packetSummary({ 'frame.protocols': 'ip:udp:data', 'data.data': body }),
  { kind: 'PLAINTEXT', detail: 'JSON {"ok":true,"status":"ready"}' });
assert.equal(packetSummary({ ...ws, 'frame.protocols': 'ip:tcp:tls:websocket' }).kind, 'UNKNOWN');
assert.equal(packetSummary({ 'frame.protocols': 'ip:udp:data', 'data.data': '010203' }).kind, 'UNKNOWN');
assert.equal(packetSummary({ ...ws, 'websocket.payload': body + ',' + body }).kind, 'UNKNOWN');
console.log('ok  only complete plain JSON objects get WebSocket and UDP previews');

for (const name of ['tls', 'dtls']) {
  const record = type => packetSummary({
    ...request, 'frame.protocols': 'ip:tcp:' + name + ':http', [name + '.record.content_type']: type,
  });
  assert.equal(record('23').kind, 'ENCRYPTED');
  assert.equal(record('23,23').kind, 'ENCRYPTED');
  assert.equal(record('22,23').kind, 'UNKNOWN');
  assert.equal(record('22').kind, 'HANDSHAKE');
  assert.equal(record('').kind, 'UNKNOWN');
  assert.doesNotMatch(record('23').detail, /HTTP|POST|list/);
}
assert.equal(packetSummary({ ...request, 'tls.record.opaque_type': '23' }).kind, 'ENCRYPTED');
assert.equal(packetSummary({ 'frame.protocols': 'ip:tcp:data', 'tcp.dstport': '443' }).kind, 'UNKNOWN');
assert.equal(packetSummary({ 'frame.protocols': 'ip:udp:data' }).kind, 'UNKNOWN');
const quic = (version, type) => packetSummary({
  'frame.protocols': 'ip:udp:quic', 'quic.version': version, 'quic.long.packet_type': type,
});
assert.equal(quic('0x00000001', '2').kind, 'ENCRYPTED');
assert.equal(quic('0x00000001', '3').kind, 'UNKNOWN');
assert.equal(quic('0x00000000', '2').kind, 'UNKNOWN');
assert.equal(quic('', '').kind, 'UNKNOWN');
console.log('ok  secure layers take precedence and inconclusive packets stay unknown');

for (const body of [
  hex({ action: ['list'], ok: 'secret', status: 'ready\nsecret', count: 999999, success: 1 }),
  hex({ status: { secret: true }, errorCode: -5, message: 'secret' }),
  hex({ status: 'ok' }).slice(0, -1), hex({ ok: true }) + 'zz',
  hex({ ok: true, message: 'x' }).replace('78', 'ff'),
  hex({ ok: true, token: 'secret'.repeat(1000) }),
]) {
  const summary = packetSummary({ ...reply, 'http.file_data': body, 'http.request_in': '4\nsecret' });
  assert.equal(summary.kind, 'PLAINTEXT');
  assert.doesNotMatch(summary.detail, /secret|#|[\r\n]|[{}]/);
}
assert.doesNotMatch(packetSummary({ ...request, 'http.content_type': 'text/plain' }).detail, /list/);
assert.doesNotMatch(packetSummary({ ...request, 'http.request.uri': '/secret/\x1b[2J/' + 'items/'.repeat(100) }).detail, /secret|\x1b/);
assert.equal(packetSummary({ ...request, 'http.request.method': 'GET\nsecret' }).kind, 'UNKNOWN');
assert.equal(packetSummary({ ...reply, 'http.response.code': '200 secret' }).kind, 'UNKNOWN');
console.log('ok  malformed, oversized and private fields cannot inject output');
