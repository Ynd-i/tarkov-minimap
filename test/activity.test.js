'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { ActivityLogs, socketSummary } = require('../scripts/activity.js');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'activity logs '));
const line = (time, msg, source = 'backend') =>
  '2026-02-10 ' + time + '.123|1.4.0.0.49581|Info|' + source + '|' + msg + '\r\n';
const notification = 'WebSocketSharp - binary message received: type=Notification, trackingId=secret, payloadType=userMatchOver, payloadLength=10';
const cli = (...args) => spawnSync(process.execPath, [path.join(__dirname, '../scripts/activity.js'), '--logs-only', '--once', ...args], { encoding: 'utf8' });

try {
  const empty = cli(dir);
  assert.equal(empty.status, 1);
  assert.match(empty.stderr, /No readable/);
  const folder = path.join(dir, 'log_2026.02.10_22-58-57_1.4.0.0.49581');
  fs.mkdirSync(folder);
  assert.match(cli(dir).stdout, /No backend log found/);
  const backend = path.join(folder, '2026.02.10_22-58-57 backend_000.log');
  fs.writeFileSync(backend, '\ufeff' + line('23:03:36', notification.replace('userMatchOver', 'userConfirmed')));
  const logs = new ActivityLogs(dir);
  assert.deepEqual(logs.poll(true), []);
  fs.appendFileSync(backend, line('23:17:30', notification).slice(0, -2));
  assert.deepEqual(logs.poll(), []);
  fs.appendFileSync(backend, '\r\n');
  assert.deepEqual(logs.poll(), [{ t: new Date(2026, 1, 10, 23, 17, 30, 123).getTime(), kind: 'IN', label: 'WebSocket userMatchOver payloadLength=10' }]);
  assert.deepEqual(logs.poll(), []);
  console.log('ok  activity skips history and consumes complete lines once');

  fs.writeFileSync(path.join(folder, 'next backend_001.log'), line('23:25:00', 'WebSocketSharp - binary message sent: payloadType=secret, payloadLength=22'));
  fs.writeFileSync(path.join(folder, 'test application.log'),
    line('23:04:00', 'TRACE-NetworkGameCreate profileStatus: secret', 'application') +
    line('23:05:00', 'GameStarted:secret', 'application') +
    line('23:06:00', 'Reason:PacketsQueue, Position:(1, 2, 3), SpeedLimit:7, CurrentState:secret', 'application'));
  fs.writeFileSync(path.join(folder, 'test push-notifications.log'), line('23:22:30', 'Got notification | ChatMessageReceived', 'push-notifications') + '{"message":"secret"}\n');
  fs.writeFileSync(path.join(folder, 'test output_000.log'), line('23:17:30', notification));
  assert.deepEqual(logs.poll().map(e => e.label), ['Network game creation', 'Started', 'Movement correction', 'Push notification', 'WebSocket payloadLength=22']);
  fs.writeFileSync(backend, line('23:25:01', 'HTTP request: POST https://secret.invalid/?token=secret'));
  assert.deepEqual(logs.poll().map(e => e.label), ['HTTP request POST']);
  fs.appendFileSync(backend, line('23:25:02', 'HTTP response: 201 secret') + line('23:25:03', 'unrecognized secret') +
    line('23:25:04', 'HTTP response time unavailable') + line('23:25:05', 'HTTP request failed'));
  const summary = cli(dir);
  assert.equal(summary.status, 0, summary.stderr);
  assert.match(summary.stdout, /Backend log found/);
  assert.match(summary.stdout, /23:25:01\.123 LOG OUT HTTP request POST/);
  assert.match(summary.stdout, /23:25:02\.123 LOG IN HTTP response 201/);
  assert.match(summary.stdout, /IN 2 \| OUT 2 \| Unclassified backend 3/);
  assert.doesNotMatch(summary.stdout + summary.stderr, /secret|token|ChatMessageReceived|userMatchOver/);
  console.log('ok  activity handles rotation and truncation and prints only recognized metadata');

  const next = path.join(dir, 'log_2026.02.11_1-01-03');
  fs.mkdirSync(next);
  fs.writeFileSync(path.join(next, 'test backend.log'), line('23:27:30', notification));
  assert.deepEqual(logs.poll().map(e => e.kind), ['IN', '?', '?', '?', 'IN']);
  assert.deepEqual(logs.poll(), []);
  assert.match(cli(dir).stdout, /IN 1 \| OUT 0 \| Unclassified backend 0/);
  assert.equal(cli(path.join(dir, 'missing')).status, 1);
  console.log('ok  activity drains the previous session and --once selects only the newest session');

  const busy = path.join(next, 'busy backend.log');
  fs.writeFileSync(busy, line('23:30:10', notification));
  const live = new ActivityLogs(dir);
  fs.appendFileSync(path.join(next, 'test backend.log'), line('23:30:11', 'HTTP response: 200'));
  const open = fs.openSync;
  try {
    fs.openSync = (file, ...args) => {
      if (file === busy) throw new Error('in use');
      return open(file, ...args);
    };
    assert.deepEqual(live.poll(true), []);
    assert.deepEqual(logs.poll().map(e => e.label), ['HTTP response 200']);
    assert.equal(logs.unreadable, true);
  } finally { fs.openSync = open; }
  assert.deepEqual(live.poll(), [], 'a locked file at startup must not replay old notifications as live events');
  assert.deepEqual(logs.poll().map(e => e.label), ['WebSocket userMatchOver payloadLength=10']);
  assert.equal(logs.unreadable, false);
  console.log('ok  a locked log does not interrupt other files and is retried');

  const rotated = path.join(next, 'busy backend_001.log');
  fs.renameSync(busy, rotated);
  fs.writeFileSync(busy, line('23:31:00', 'HTTP response: 202'));
  fs.appendFileSync(rotated, line('23:30:59', 'HTTP request: GET'));
  assert.deepEqual(logs.poll().map(e => e.label), ['HTTP request GET', 'HTTP response 202']);
  fs.renameSync(next, path.join(dir, 'archived'));
  assert.deepEqual(logs.poll(), [], 'do not replay a previous session after the latest disappears');
  console.log('ok  rotation and session cleanup do not replay history');
} finally { fs.rmSync(dir, { recursive: true, force: true }); }

assert.match(socketSummary('null'), /Waiting/);
assert.equal(socketSummary('{"ports":[443,80,443],"udp":2}'), 'TCP established 3 (remote ports 80, 443) | UDP local endpoints 2');
assert.equal(socketSummary('{"ports":[],"udp":0}'), 'TCP established 0 | UDP local endpoints 0');
assert.throws(() => socketSummary('{"ports":["secret"],"udp":1}'));
assert.throws(() => socketSummary('{}'));
console.log('ok  Windows snapshots show aggregate counts and distinct remote ports');
