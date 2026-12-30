'use strict';
// Checks for src/party.js (sharing positions with friends).  Run: node test/party.test.js
// With PARTY_LIVE=1 it also talks to the real relays once and prints how long messages take
// (made-up coordinates under a code generated for the occasion; PARTY_RELAYS=url,url tries others).
const assert = require('assert');
const {
  Party, newCode, normalizeCode, RELAYS, mqtt, PacketReader, keyOf, topicOf, seal, unseal, clean, differs, urgent,
  SEND_MIN_MS, SEND_MOVING_MS, HOLD_MS, HEARTBEAT_MS, PEER_GONE_MS, STALE_MS, CLOCK_MS,
} = require('../src/party.js');
const { velocityOf } = require('../src/velocity.js');
const { MotionModel, KEY } = require('../src/motion.js');
const glide = require('../renderer/glide.js');
const { Squad, nameBox } = require('../renderer/friends.js');

const tests = [];
function test(name, fn) { tests.push([name, fn]); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- an in-memory relay ---------------------------------------------------------------------------
// Nothing happens until flush(): every step (a socket opening, a frame arriving) waits in a queue,
// so the tests run the same way every time.
class Net {
  constructor() {
    this.brokers = new Map();
    this.queue = [];
    const net = this;
    this.Socket = class FakeSocket {
      constructor(url, protocols) {
        this.url = url; this.protocols = protocols; this.readyState = 0;
        this.broker = net.broker(url); this.reader = new PacketReader(); this.subs = new Set(); this.held = null;
        net.queue.push(() => {
          if (this.readyState === 3) return;
          if (this.broker.down) { this.readyState = 3; if (this.onerror) this.onerror({}); if (this.onclose) this.onclose({}); return; }
          this.readyState = 1; this.broker.clients.add(this);
          if (this.onopen) this.onopen({});
        });
      }
      send(data) {
        if (this.readyState !== 1) throw new Error('socket is not open');
        const bytes = Buffer.from(data);
        net.queue.push(() => this.broker.receive(this, bytes));
      }
      close() { this.readyState = 3; this.broker.clients.delete(this); }
      frame(bytes) {
        net.queue.push(() => {
          if (this.readyState !== 1 || !this.onmessage) return;
          this.onmessage({ data: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) }); // an ArrayBuffer, as from a real socket
        });
      }
    };
  }
  broker(url) {
    if (!this.brokers.has(url)) this.brokers.set(url, new Broker());
    return this.brokers.get(url);
  }
  flush() {
    let guard = 0;
    while (this.queue.length) { if (++guard > 100000) throw new Error('the fake relay never settles'); this.queue.shift()(); }
  }
}
class Broker {
  constructor() { this.clients = new Set(); this.published = 0; this.down = false; this.frames = 'whole'; this.seen = []; }
  out(sock, bytes, isPublish) {
    if (this.frames === 'split') { sock.frame(bytes.subarray(0, 3)); sock.frame(bytes.subarray(3)); }
    else if (this.frames === 'pair' && isPublish) {
      if (sock.held) { sock.frame(Buffer.concat([sock.held, bytes])); sock.held = null; } else sock.held = bytes;
    } else sock.frame(bytes);
  }
  receive(sock, bytes) {
    for (const p of sock.reader.push(bytes)) {
      if (p.type === 1) this.out(sock, Buffer.from([0x20, 2, 0, 0]));
      else if (p.type === 8) {
        const n = (p.body[2] << 8) | p.body[3];
        sock.subs.add(p.body.toString('utf8', 4, 4 + n));
        this.out(sock, Buffer.from([0x90, 3, p.body[0], p.body[1], 0]));
      } else if (p.type === 3) {
        const m = mqtt.parsePublish(p);
        this.published++;
        this.seen.push(m);
        for (const c of this.clients) if (c.subs.has(m.topic)) this.out(c, mqtt.publish(m.topic, m.payload), true); // the sender gets its own message back too, as with a real relay
      } else if (p.type === 12) this.out(sock, Buffer.from([0xD0, 0]));
      else if (p.type === 14) this.clients.delete(sock);
    }
  }
  kick() {
    for (const c of Array.from(this.clients)) { c.readyState = 3; this.clients.delete(c); if (c.onclose) c.onclose({}); }
  }
}

function pair(urls, opts) {
  const net = new Net();
  const clock = { t: 1700000000000 };
  const make = () => new Party(Object.assign({ relays: urls || ['wss://one'], WebSocket: net.Socket, now: () => clock.t, interval: 0 }, opts || {}));
  const code = newCode();
  const a = make(), b = make();
  const got = { a: [], b: [] };
  a.on('peers', (l) => got.a.push(l));
  b.on('peers', (l) => got.b.push(l));
  return { net, clock, code, a, b, got, make };
}
const HERE = { map: 'woods', x: 10.04, y: 1.26, z: -20.5, yaw: 370, r: 3.4, inRaid: true };

// ---- codes ----------------------------------------------------------------------------------------

test('codes: twelve unambiguous characters in three groups, different every time', () => {
  const seen = new Set();
  for (let i = 0; i < 200; i++) {
    const c = newCode();
    assert.ok(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/.test(c), c);
    assert.ok(!/[01OIL]/.test(c), c);
    seen.add(c);
  }
  assert.strictEqual(seen.size, 200);
});
test('codes: what somebody types is tidied up, what cannot be a code is refused', () => {
  assert.strictEqual(normalizeCode('abcd-efgh-jkmn'), 'ABCD-EFGH-JKMN');
  assert.strictEqual(normalizeCode('  abcd efgh jkmn '), 'ABCD-EFGH-JKMN');
  assert.strictEqual(normalizeCode('ABCDEFGHJKMN'), 'ABCD-EFGH-JKMN');
  assert.strictEqual(normalizeCode('ab-cdef-ghjk-mn'), 'ABCD-EFGH-JKMN');
  assert.strictEqual(normalizeCode(newCode().toLowerCase()).length, 14);
  assert.strictEqual(normalizeCode('ABCD-EFGH-JKM'), null, 'too short');
  assert.strictEqual(normalizeCode('ABCD-EFGH-JKMNP'), null, 'too long');
  assert.strictEqual(normalizeCode('ABCD-EFGH-JKM0'), null, 'a zero is not in the alphabet');
  assert.strictEqual(normalizeCode('ABCD-EFGH-JKML'), null, 'neither is L');
  assert.strictEqual(normalizeCode(''), null);
  assert.strictEqual(normalizeCode(null), null);
});

// ---- encryption -----------------------------------------------------------------------------------

test('encryption: only the same code reads a message, and a changed message is refused', () => {
  const key = keyOf('ABCDEFGHJKMN'), other = keyOf('ABCDEFGHJKMP');
  const msg = { v: 1, i: 'abc', n: 7, p: [1.5, 2, -3] };
  const sealed = seal(key, msg);
  assert.deepStrictEqual(unseal(key, sealed), msg);
  assert.strictEqual(unseal(other, sealed), null);
  const bent = Buffer.from(sealed); bent[14] ^= 1;
  assert.strictEqual(unseal(key, bent), null);
  assert.strictEqual(unseal(key, Buffer.from('short')), null);
  assert.ok(!seal(key, msg).equals(sealed), 'a fresh nonce every time');
  assert.ok(!sealed.includes(Buffer.from('abc')), 'nothing readable in it');
  assert.strictEqual(sealed.length, JSON.stringify(msg).length + 28);
});
test('encryption: the channel name is a hash of the code and does not give it away', () => {
  const t = topicOf('ABCDEFGHJKMN');
  assert.ok(/^tkmm\/[0-9a-f]{32}$/.test(t), t);
  assert.notStrictEqual(t, topicOf('ABCDEFGHJKMP'));
  assert.ok(!t.includes('ABCD'));
});

// ---- MQTT -----------------------------------------------------------------------------------------

test('mqtt: packets are built as the protocol says', () => {
  assert.deepStrictEqual(Array.from(mqtt.connect('ab', 30)), [0x10, 14, 0, 4, 77, 81, 84, 84, 4, 2, 0, 30, 0, 2, 97, 98]);
  assert.deepStrictEqual(Array.from(mqtt.subscribe(1, 't/x')), [0x82, 8, 0, 1, 0, 3, 116, 47, 120, 0]);
  assert.deepStrictEqual(Array.from(mqtt.publish('t', Buffer.from([9, 8]))), [0x30, 5, 0, 1, 116, 9, 8]);
  assert.deepStrictEqual(Array.from(mqtt.pingreq()), [0xC0, 0]);
  assert.deepStrictEqual(Array.from(mqtt.disconnect()), [0xE0, 0]);
  // lengths of 128 and more take two bytes, 16384 and more three
  const big = mqtt.publish('t', Buffer.alloc(200, 1));
  assert.deepStrictEqual([big[1], big[2], big.length], [0xCB, 0x01, 206]);
  const huge = mqtt.publish('t', Buffer.alloc(16390, 1));
  assert.deepStrictEqual([huge[1], huge[2], huge[3], huge.length], [0x89, 0x80, 0x01, 16397]);
});
test('mqtt: a packet split over two frames, two packets in one frame, a byte at a time', () => {
  const one = mqtt.publish('room', Buffer.alloc(300, 7)), two = mqtt.publish('room', Buffer.from('hi'));
  const r = new PacketReader();
  assert.deepStrictEqual(r.push(one.subarray(0, 1)), []);            // not even the length yet
  assert.deepStrictEqual(r.push(one.subarray(1, 2)), []);            // half of a two-byte length
  assert.deepStrictEqual(r.push(one.subarray(2, 150)), []);
  const got = r.push(Buffer.concat([one.subarray(150), two, mqtt.pingreq().subarray(0, 1)]));
  assert.strictEqual(got.length, 2);
  assert.deepStrictEqual([got[0].type, mqtt.parsePublish(got[0]).topic, mqtt.parsePublish(got[0]).payload.length], [3, 'room', 300]);
  assert.strictEqual(mqtt.parsePublish(got[1]).payload.toString(), 'hi');
  assert.deepStrictEqual(r.push(Buffer.from([0])).map((p) => [p.type, p.body.length]), [[12, 0]]);
  const slow = new PacketReader();
  let n = 0;
  for (const b of Buffer.concat([one, two])) n += slow.push(Buffer.from([b])).length;
  assert.strictEqual(n, 2);
  // a relay that answers above QoS 0 puts a packet id in front of the payload
  const q1 = Buffer.from([0x32, 7, 0, 1, 116, 0, 5, 9, 8]);
  assert.deepStrictEqual(Array.from(mqtt.parsePublish(new PacketReader().push(q1)[0]).payload), [9, 8]);
  // not MQTT at all
  const bad = new PacketReader();
  bad.push(Buffer.from([0x30, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
  assert.strictEqual(bad.broken, true);
});

// ---- two players ----------------------------------------------------------------------------------

test('own situation: rounded, and only a real change counts as one', () => {
  assert.deepStrictEqual(clean(HERE), { map: 'woods', x: 10, y: 1.3, z: -20.5, yaw: 10, vx: null, vz: null, r: 3, inRaid: true });
  assert.deepStrictEqual(clean(Object.assign({}, HERE, { vx: 1.234, vz: -5.06 })).vx, 1.2);
  assert.deepStrictEqual(clean({ map: 'woods', inRaid: false }), { map: 'woods', x: null, y: null, z: null, yaw: null, vx: null, vz: null, r: null, inRaid: false });
  assert.deepStrictEqual(clean(null), { map: null, x: null, y: null, z: null, yaw: null, vx: null, vz: null, r: null, inRaid: false });
  const a = clean(HERE);
  assert.strictEqual(differs(a, null), true);
  assert.strictEqual(differs(a, clean(Object.assign({}, HERE, { x: 10.3 }))), false, '30 cm is not news');
  assert.strictEqual(differs(a, clean(Object.assign({}, HERE, { x: 11 }))), true);
  assert.strictEqual(differs(a, clean(Object.assign({}, HERE, { yaw: 371 }))), false);
  assert.strictEqual(differs(clean(Object.assign({}, HERE, { yaw: 359 })), clean(Object.assign({}, HERE, { yaw: 2 }))), true, 'across north');
  assert.strictEqual(differs(a, clean(Object.assign({}, HERE, { inRaid: false }))), true);
});

test('two players with the same code see each other; nobody sees themselves', () => {
  const { net, clock, code, a, b, got } = pair();
  assert.strictEqual(a.join(code, '  Ann  '), true);
  assert.strictEqual(b.join(code.toLowerCase().replace(/-/g, ' '), 'Bob the very long named one'), true);
  net.flush();
  assert.deepStrictEqual([a.state().open, b.state().open, a.state().code, a.state().name, b.state().name], [1, 1, code, 'Ann', 'Bob the very lon']);
  // connected, not in a raid yet: there, without a position
  assert.deepStrictEqual(b.peers().map((p) => [p.name, p.x, p.inRaid]), [['Ann', null, false]]);
  assert.deepStrictEqual(a.peers().map((p) => p.name), ['Bob the very lon']);
  // The log says the raid started, but Ann has not taken a screenshot. No dot at (0, 0).
  clock.t += SEND_MIN_MS;
  a.update({ map: 'woods', inRaid: true });
  net.flush();
  assert.deepStrictEqual(b.peers().map(p => [p.map, p.inRaid, p.x, p.z]), [['woods', true, null, null]]);
  clock.t += SEND_MIN_MS;
  a.update(HERE);
  net.flush();
  const ann = b.peers()[0];
  assert.deepStrictEqual([ann.name, ann.map, ann.x, ann.y, ann.z, ann.yaw, ann.r, ann.inRaid, ann.age], ['Ann', 'woods', 10, 1.3, -20.5, 10, 3, true, 0]);
  assert.strictEqual(ann.seen, clock.t);
  assert.strictEqual(a.peers().length, 1, 'own messages come back from the relay and are ignored');
  assert.strictEqual(got.b[got.b.length - 1][0].x, 10);
  a.stop(); b.stop();
});

test('a different code sees nothing, even on the same channel', () => {
  const { net, code, a, make } = pair();
  const c = make();
  let other = newCode();
  while (other === code) other = newCode();
  a.join(code, 'Ann'); c.join(other, 'Eve');
  net.flush();
  assert.deepStrictEqual([a.peers().length, c.peers().length], [0, 0]);
  // and if it listened in on the channel anyway: noise
  const heard = net.broker('wss://one').seen.filter((m) => m.topic === a.topic);
  assert.ok(heard.length >= 1);
  c.receive(heard[0].payload);
  assert.strictEqual(c.peers().length, 0);
  assert.ok(!heard[0].payload.includes(Buffer.from('Ann')));
  assert.strictEqual(a.join('not a code', 'Ann'), false);
  assert.strictEqual(a.state().on, false);
  a.stop(); c.stop();
});

test('several relays: every message goes through all of them and is shown once', () => {
  const { net, clock, code, a, b, got } = pair(['wss://one', 'wss://two', 'wss://three']);
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  assert.deepStrictEqual([a.state().open, b.state().open], [3, 3]);
  const before = got.b.length;
  const sent = ['wss://one', 'wss://two', 'wss://three'].map((u) => net.broker(u).published);
  clock.t += SEND_MIN_MS;
  a.update(HERE);
  net.flush();
  assert.deepStrictEqual(['wss://one', 'wss://two', 'wss://three'].map((u, i) => net.broker(u).published - sent[i]), [1, 1, 1]);
  assert.strictEqual(got.b.length - before, 1, 'three copies arrived, one was shown');
  assert.strictEqual(b.peers().length, 1);
  a.stop(); b.stop();
});

test('one relay down does not matter, and the state says which', () => {
  const { net, clock, code, a, b } = pair(['wss://dead', 'wss://alive']);
  net.broker('wss://dead').down = true;
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  assert.deepStrictEqual(a.state().relays, [{ url: 'wss://dead', state: 'closed' }, { url: 'wss://alive', state: 'open' }]);
  assert.strictEqual(a.state().open, 1);
  clock.t += SEND_MIN_MS;
  a.update(HERE);
  net.flush();
  assert.strictEqual(b.peers()[0].x, 10);
  a.stop(); b.stop();
});

test('diagonal movement counts the distance travelled', () => {
  const { differs, clean } = require('../src/party.js');
  const at = (x, z) => clean({ x, z, inRaid: true });
  assert(differs(at(0, 0), at(0.4, 0.4)));
  assert(!differs(at(0, 0), at(0.3, 0.3)));
});

// Ann moves for ms milliseconds, her minimap reporting every 50 ms: at(t) is what it says.
function during(net, clock, a, ms, at) { const br = net.broker('wss://one'), from = br.published, t0 = clock.t; while (clock.t - t0 < ms) { clock.t += 50; a.update(at(clock.t - t0)); net.flush(); } return br.published - from; }

test('walking straight on: two messages a second, because the others work out the rest', () => {
  const { net, clock, code, a, b, got } = pair();
  a.join(code, 'Ann'); b.join(code, 'Bob'); net.flush();
  clock.t += SEND_MIN_MS;
  const run = Object.assign({}, HERE, { x: 10, vx: 6.5, vz: 0 });
  a.update(run); net.flush();
  const n = during(net, clock, a, 5000, (t) => Object.assign({}, run, { x: 10 + 6.5 * t / 1000 }));
  assert.ok(n >= 9 && n <= 11, n + ' messages in 5 s');
  // standing still: a heartbeat every five seconds, and nothing to redraw
  const still = Object.assign({}, run, { x: 42.5, vx: 0 });
  clock.t += 50; a.update(still); clock.t += SEND_MIN_MS; a.update(still); net.flush();
  const base = net.broker('wss://one').published, shown = got.b.length;
  clock.t += HEARTBEAT_MS - SEND_MIN_MS; a.update(still); net.flush();
  assert.strictEqual(net.broker('wss://one').published - base, 0);
  clock.t += SEND_MIN_MS; a.tick(); net.flush();
  assert.strictEqual(net.broker('wss://one').published - base, 1, 'heartbeat');
  assert.strictEqual(got.b.length, shown, 'nothing changed, nothing to redraw');
  assert.strictEqual(b.peers()[0].age, 0, 'but it was heard');
  a.stop(); b.stop();
});

test('a stop, a turn, a change of pace or a corrected position goes out within a tenth of a second', () => {
  const run = Object.assign({}, HERE, { x: 0, z: 0, yaw: 90, vx: 6.5, vz: 0 });
  for (const [what, next] of [['stop', { vx: 0 }], ['walk', { vx: 3 }], ['turn', { yaw: 100 }], ['other way', { vx: 0, vz: 6.5 }], ['corrected', { x: 12 }], ['out of the raid', { inRaid: false }]]) {
    const { net, clock, code, a, b } = pair();
    a.join(code, 'Ann'); b.join(code, 'Bob'); net.flush();
    clock.t += SEND_MIN_MS; a.update(run); net.flush();
    const sent = clock.t, br = net.broker('wss://one'), base = br.published;
    clock.t += 50; a.update(Object.assign({}, run, { x: 0.3 }, next)); net.flush();
    assert.strictEqual(br.published - base, 0, what + ': not more than ten a second');
    clock.t += 50; a.update(Object.assign({}, run, { x: 0.3 }, next)); net.flush();
    assert.strictEqual(br.published - base, 1, what);
    assert.strictEqual(clock.t - sent, 100);
    a.stop(); b.stop();
  }
  // however wild it gets: never more than ten a second
  const { net, clock, code, a, b } = pair();
  a.join(code, 'Ann'); b.join(code, 'Bob'); net.flush();
  assert.ok(during(net, clock, a, 10000, (t) => Object.assign({}, run, { x: (t * 7) % 90, yaw: t % 360 })) <= 100);
  a.stop(); b.stop();
  // what the receiver goes on with is what the sender reckons with
  assert.strictEqual(HOLD_MS, glide.HOLD_MS);
  assert.ok(SEND_MOVING_MS < HOLD_MS);
  assert.strictEqual(urgent(clean(Object.assign({}, run, { x: 3.2 })), clean(run), 500), false, 'just where the others have it');
});

test('speed, time and delay come along; versions with and without them understand each other', () => {
  const { net, clock, code, a, b } = pair();
  a.join(code, 'Ann'); b.join(code, 'Bob'); net.flush();
  clock.t += SEND_MIN_MS; a.update(Object.assign({}, HERE, { vx: 3, vz: -1.5 })); net.flush();
  let p = b.peers()[0];
  assert.deepStrictEqual([p.vx, p.vz], [3, -1.5]);
  assert.strictEqual(b.delay(), 0, 'own messages come back at once here');
  assert.strictEqual(p.at, clock.t, 'true at this moment');
  // a message that took 300 ms longer than the fastest one says where she was 300 ms ago
  const say = (over) => seal(keyOf(code.replace(/-/g, '')), Object.assign({ v: 1, i: a.id, n: 100, t: clock.t, a: 'Ann', g: 1, m: 'woods', p: [5, 0, 5], h: 0, r: 2 }, over));
  const t = clock.t; clock.t += 300;
  b.receive(say({ n: 101, t, s: [1, 0] })); p = b.peers()[0];
  assert.deepStrictEqual([p.x, p.vx, clock.t - p.at], [5, 1, 300]);
  // the version before this one: no speed. Nonsense is no speed either.
  b.receive(say({ n: 102 })); assert.deepStrictEqual([b.peers()[0].vx, b.peers()[0].x], [null, 5]);
  b.receive(say({ n: 103, s: [900, 0] })); assert.strictEqual(b.peers()[0].vx, null);
  b.receive(say({ n: 104, s: 'fast' })); assert.strictEqual(b.peers()[0].vx, null);
  // and what is sent now still has everything the version before reads
  const m = unseal(a.key, net.broker('wss://one').seen.filter((x) => x.topic === a.topic).pop().payload);
  assert.strictEqual(m.v, 1);
  a.stop(); b.stop();
});

test('speed from the keys and the facing', () => {
  let yaw = 90;
  const m = new MotionModel(null, { yaw: () => yaw, doubt: () => 0 }, { sprintToggle: false });
  const v = (keys) => { m.setKeys(keys, (m.last || 0) + 100); return velocityOf(m, yaw).map((n) => Math.round(n * 100) / 100 + 0); };
  assert.deepStrictEqual(v(0), [0, 0]);
  assert.deepStrictEqual(v(KEY.forward), [3, 0], 'facing +X');
  assert.deepStrictEqual(v(KEY.forward | KEY.sprint), [6.5, 0]);
  assert.deepStrictEqual(v(KEY.right), [0, -3], 'right of +X is -Z');
  assert.deepStrictEqual(v(KEY.forward | KEY.back), [0, 0]);
  yaw = 0; assert.deepStrictEqual(v(KEY.forward | KEY.left), [-2.12, 2.12]);
  // the same as the position estimate itself does
  m.fix(0, 0, m.last, false); const t = m.last; for (let i = 1; i <= 20; i++) m.advance(t + i * 50);
  assert.ok(Math.hypot(m.pos.x + 2.12, m.pos.z - 2.12) < 0.02);
  assert.deepStrictEqual(velocityOf(m, null), [0, 0], 'facing not known: the estimate stands still too');
});

test('gliding: on in the same direction, eased over to a correction, and never off on its own', () => {
  const near = (a, b, e, what) => assert.ok(Math.abs(a - b) <= e, (what || '') + ' ' + a + ' is not ' + b);
  const g = new glide.Glide();
  assert.strictEqual(g.at(0), null); assert.strictEqual(g.moving(0), false);
  g.set({ x: 0, z: 0, yaw: 350, vx: 6, vz: 0, at: 1000 }, 1000);
  near(g.at(1250).x, 1.5, 1e-9); assert.strictEqual(g.moving(1250), true);
  // she stopped at 1.2: no jump, there within a third of a second, then at rest
  g.set({ x: 1.2, z: 0, yaw: 10, vx: 0, vz: 0, at: 1250 }, 1250);
  near(g.at(1250).x, 1.5, 1e-9); near(((g.at(1250).yaw % 360) + 360) % 360, 350, 1e-9);
  near(g.at(1550).x, 1.2, 0.01); near(g.at(1550).yaw, 10, 0.5, 'the short way round, through north');
  assert.strictEqual(g.moving(2000), false);
  // the same message again changes nothing
  g.set({ x: 1.2, z: 0, yaw: 10, vx: 0, vz: 0, at: 1250 }, 2000); assert.strictEqual(g.moving(2000), false);
  // no more messages: it stops after a second instead of wandering off
  g.set({ x: 0, z: 0, yaw: 0, vx: 0, vz: 6, at: 3000 }, 3000);
  near(g.at(9000).z, 6, 1e-6); assert.strictEqual(g.moving(9000), false);
  // far away is no walk
  g.set({ x: 500, z: 0, yaw: 0, vx: 0, vz: 0, at: 9000 }, 9000); assert.strictEqual(g.at(9000).x, 500);
  // a friend with the version before: no speed, so it eases from place to place and never overshoots
  const o = new glide.Glide(); o.set({ x: 0, z: 0, yaw: 0, vx: null, vz: null, at: 0 }, 0); o.set({ x: 3, z: 0, yaw: 0, vx: null, vz: null, at: 500 }, 500);
  let last = -1; for (let t = 500; t < 2000; t += 20) { const x = o.at(t).x; assert.ok(x >= last && x <= 3); last = x; } near(last, 3, 0.01);
});

test('squad tags stay with a peer when another joins, changes map or leaves', () => {
  const squad = new Squad();
  const ann = { ...HERE, id: 'b', name: 'Ann', seen: 1 };
  const ana = { ...ann, id: 'a', name: 'Ana' };
  const markers = (...peers) => squad.markers(peers, 'woods', null, 2);
  const [first] = markers(ann);
  const [second, same] = markers(ana, ann);
  assert.strictEqual(first.code, 'A1');
  assert.strictEqual(second.code, 'A2');
  assert.notStrictEqual(second.colour, first.colour);
  assert.deepStrictEqual(first, same);
  assert.deepStrictEqual(markers({ ...ann, map: 'factory' }, ana), [second]);
  assert.deepStrictEqual(markers(ana), [second]);
  assert.deepStrictEqual(markers({ ...ana, inRaid: false }, { ...ann, z: null }), []);
  assert.deepStrictEqual(markers(ann, ana), [first, second]);
  assert.strictEqual(markers({ ...ann, name: '林木' })[0].code, '林1');
  assert.strictEqual(markers({ ...ann, name: '🎯' })[0].code, '#1');
});

test('map and edge show height only with a clear difference and a known reference', () => {
  const marker = (y, player = { x: 0, y: 1, z: 0 }, x = 40) =>
    new Squad().markers([{ ...HERE, x, y, z: 0, name: 'Milo', id: 'm', seen: 0 }], 'woods', player, 12000)[0];
  assert.strictEqual(marker(4.1).label, 'M1 Milo ▲ 40 m');
  assert.strictEqual(marker(4.1).edge, 'M1▲ 40');
  assert.strictEqual(marker(4.1, undefined, 1253).edge, 'M1▲ 1.3k');
  assert.strictEqual(marker(-2.1).edge, 'M1▼ 40');
  assert.strictEqual(marker(4).close, true);
  assert.strictEqual(marker(4, undefined, 40.1).close, false);
  for (const y of [4, -2, null, NaN]) assert.strictEqual(marker(y).edge, 'M1 40');
  assert.strictEqual(marker(7, { x: 0, y: null, z: 0 }).edge, 'M1 40');
  assert.strictEqual(marker(7, null).label, 'M1 Milo');
  assert.strictEqual(marker(7, null).close, false);
});

test('old fixes lose the current distance, floor, cone and ring until a fresh report arrives', () => {
  const squad = new Squad();
  const f = { ...HERE, id: 'a', name: 'Ana', x: 10, y: 5, z: 0, vx: 4, vz: 0, seen: 50000 };
  const marker = p => squad.markers([p], 'woods', { x: 0, y: 0, z: 0 }, 50000)[0];
  for (const old of [{ ...f, seen: 35000 }, { ...f, at: 35000 }, { ...f, seen: 35000, at: 50000 }]) {
    const m = marker(old);
    assert.strictEqual(m.label, 'A1 Ana 15s ago');
    assert.strictEqual(m.edge, 'A1 15s ago');
    assert.deepStrictEqual([m.x, m.z, m.close, m.stale, m.yaw, m.r], [10, 0, false, true, null, null]);
  }
  const current = marker({ ...f, at: 49900 });
  assert.deepStrictEqual([current.label, current.stale, current.close, current.r], ['A1 Ana ▲ 10 m', false, true, f.r]);
  assert.strictEqual(marker({ ...f, seen: 37999 }).stale, true);
  assert.strictEqual(marker({ ...f, seen: null }).stale, true);
  assert.strictEqual(marker({ ...f, vx: null, vz: null }).edge, 'A1▲ 10');
});

test('moving tags use the gliding position, lose contact earlier and reset on return', () => {
  const squad = new Squad();
  const f = { ...HERE, id: 'a', name: 'Ana', x: 39, z: 0, vx: 4, vz: 0, seen: 10000, at: 10000 };
  const marker = (p, now) => squad.markers([p], 'woods', { x: 0, y: 1, z: 0 }, now)[0];
  assert.equal(marker(f, 10000).close, true);
  const moving = marker(f, 10500);
  assert.equal(moving.edge, 'A1 41');
  assert.equal(moving.close, false);
  assert.equal(marker(f, 12000).stale, false);
  const silent = marker(f, 12001);
  assert.equal(silent.edge, 'A1 2s ago');
  assert.equal(silent.x, 39);
  assert.equal(silent.glide, null);
  const back = marker({ ...f, x: 12, seen: 13000, at: 13000 }, 13000);
  assert.equal(back.x, 12);
  assert.equal(back.close, true);
  const anotherMap = squad.markers([{ ...f, map: 'customs', x: 28, at: 13100, seen: 13100 }], 'customs', null, 13100)[0];
  assert.equal(anotherMap.x, 28);
  assert.equal(anotherMap.code, back.code);
  assert.equal(marker({ ...f, vx: 0 }, 19500).stale, false);
  assert.equal(marker({ ...f, vx: null, vz: null }, 19500).stale, false);
  assert.equal(marker({ ...f, vx: 0, vz: -1 }, 19500).stale, true);
});

test('a cluster of squad tags fits inside a compact map and avoids reserved space', () => {
  const placed = [{ x0: 0, x1: 240, y0: 0, y1: 18 }, { x0: 110, x1: 130, y0: 110, y1: 130 }];
  for (const x of [25, 27, 24, 21, 233]) {
    const box = nameBox({ x, y: 26 }, 65, 240, 224, placed);
    assert.ok(box && box.x0 >= 0 && box.x1 <= 240 && box.y0 >= 0 && box.y1 <= 224);
    assert.ok(!placed.some(q => box.x0 < q.x1 && box.x1 > q.x0 && box.y0 < q.y1 && box.y1 > q.y0));
    placed.push(box);
  }
  assert.strictEqual(nameBox({ x: 1, y: 1 }, 241, 240, 224, []), null);
  const column = [{ x0: 110, x1: 130, y0: 0, y1: 240 }];
  const beside = nameBox({ x: 120, y: 120 }, 70, 240, 224, column);
  assert.ok(beside && (beside.x1 < 110 || beside.x0 > 130), 'use free space beside a crowded column');
  const edge = nameBox({ x: 230, y: 130 }, 80, 240, 224, [{ x0: 242, x1: 254, y0: 139, y1: 151 }]);
  assert.ok(edge.x1 <= 238, 'offscreen dots cannot extend the usable viewport');
});

test('a friend who falls silent is taken off after a minute; one who leaves, at once', () => {
  const { net, clock, code, a, b, got } = pair();
  const squad = new Squad();
  const here = () => squad.markers(b.peers(), 'woods', HERE, clock.t);
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  clock.t += SEND_MIN_MS; a.update(HERE); net.flush();
  clock.t += PEER_GONE_MS; b.tick(); net.flush();       // Ann's PC went quiet (b's own heartbeat goes out here)
  assert.strictEqual(b.peers().length, 1, 'exactly a minute: still there');
  assert.strictEqual(here()[0].stale, true);
  assert.strictEqual(b.peers()[0].age, PEER_GONE_MS);
  clock.t += 1; b.tick();
  assert.deepStrictEqual(b.peers(), []);
  assert.deepStrictEqual(here(), []);
  assert.deepStrictEqual(got.b[got.b.length - 1], []);
  // back again with the same run: shown again
  clock.t += 1000; a.update(Object.assign({}, HERE, { x: 50 })); net.flush();
  assert.strictEqual(b.peers()[0].x, 50);
  assert.strictEqual(here()[0].stale, false);
  // leaving says goodbye
  a.leave(); net.flush();
  assert.deepStrictEqual(b.peers(), []);
  assert.deepStrictEqual([a.state().on, a.state().open, a.state().code], [false, 0, null]);
  assert.deepStrictEqual(a.peers(), []);
  b.stop();
});

test('old and replayed messages are dropped; a PC clock that is off is allowed for', () => {
  const { net, clock, code, b } = pair();
  b.join(code, 'Bob');
  net.flush();
  const key = keyOf(code.replace(/-/g, ''));
  const say = (n, t, x, id, extra) => b.receive(seal(key, Object.assign({ v: 1, i: id || 'ann', n, t, a: 'Ann', g: 1, m: 'woods', p: [x, 0, 0], h: 0, r: 1 }, extra || {})));
  // Ann's clock is three minutes behind Bob's
  const off = -180000;
  say(1, clock.t + off, 1);
  assert.strictEqual(b.peers()[0].x, 1);
  clock.t += 2000; say(2, clock.t + off, 2);
  assert.strictEqual(b.peers()[0].x, 2);
  say(1, clock.t + off, 99);                                  // a copy of an earlier one
  say(2, clock.t + off, 99);
  assert.strictEqual(b.peers()[0].x, 2);
  clock.t += 30000; say(3, clock.t + off - STALE_MS - 500, 3); // sent 20.5 s ago and held up somewhere
  assert.strictEqual(b.peers()[0].x, 2, 'old news is not shown');
  say(4, clock.t + off - 1000, 4);
  assert.strictEqual(b.peers()[0].x, 4);
  // nonsense that decrypts is still nonsense
  say(5, clock.t + off, 'east');
  assert.strictEqual(b.peers()[0].x, null);
  b.receive(seal(key, { v: 2, i: 'zed', n: 1, t: clock.t }));
  b.receive(seal(key, { v: 1, i: 'zed', n: 0, t: clock.t }));
  b.receive(seal(key, { v: 1, i: 'zed', n: 1 }));
  b.receive(seal(key, [1, 2, 3]));
  assert.strictEqual(b.peers().length, 1);
  // a goodbye, then a replay of what was said before it
  say(6, clock.t + off, 0, 'ann', { bye: 1 });
  assert.deepStrictEqual(b.peers(), []);
  say(4, clock.t + off - 1000, 4);
  assert.deepStrictEqual(b.peers(), []);
  say(7, clock.t + off, 7);
  assert.strictEqual(b.peers()[0].x, 7, 'the same run coming back is fine');
  // a clock more than five minutes off: dropped, and the state says so
  assert.strictEqual(b.state().clock, false);
  say(1, clock.t - CLOCK_MS - STALE_MS - 1000, 1, 'carl');
  assert.strictEqual(b.peers().length, 1);
  assert.strictEqual(b.state().clock, true);
  b.stop();
});

test('frames falling badly: packets cut in two, and two messages in one frame', () => {
  const split = pair();
  split.net.broker('wss://one').frames = 'split';
  split.a.join(split.code, 'Ann'); split.b.join(split.code, 'Bob');
  split.net.flush();
  split.clock.t += SEND_MIN_MS; split.a.update(HERE); split.net.flush();
  assert.strictEqual(split.b.peers()[0].x, 10);
  split.a.stop(); split.b.stop();

  const two = pair();
  two.a.join(two.code, 'Ann'); two.b.join(two.code, 'Bob');
  two.net.flush();
  two.net.broker('wss://one').frames = 'pair';
  two.clock.t += SEND_MIN_MS; two.a.update(HERE); two.net.flush();
  assert.strictEqual(two.b.peers()[0].x, null, 'held back by the relay');
  two.clock.t += SEND_MIN_MS; two.a.update(Object.assign({}, HERE, { x: 30 })); two.net.flush();
  assert.strictEqual(two.b.peers()[0].x, 30, 'both arrived in one frame, the newer one counts');
  two.a.stop(); two.b.stop();
});

test('a connection that drops comes back by itself', async () => {
  const { net, clock, code, a, b } = pair(['wss://one'], { backoff: [15] });
  const states = [];
  a.on('state', (s) => states.push(s.relays[0].state));
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  assert.strictEqual(a.state().open, 1);
  net.broker('wss://one').kick();
  assert.deepStrictEqual([a.state().open, b.state().open], [0, 0]);
  clock.t += SEND_MIN_MS; a.update(HERE); net.flush();            // nowhere to send it
  await sleep(60);
  net.flush();
  assert.deepStrictEqual([a.state().open, b.state().open], [1, 1]);
  assert.strictEqual(b.peers()[0].x, 10, 'sent as soon as the connection was back');
  assert.deepStrictEqual(states.slice(-4), ['open', 'closed', 'connecting', 'open']);
  a.stop(); b.stop();
});

test('leaving closes every connection and stops everything', () => {
  const { net, code, a } = pair(['wss://one', 'wss://two']);
  a.join(code, 'Ann');
  net.flush();
  assert.strictEqual(net.broker('wss://one').clients.size + net.broker('wss://two').clients.size, 2);
  a.leave();
  net.flush();
  assert.strictEqual(net.broker('wss://one').clients.size + net.broker('wss://two').clients.size, 0);
  a.update(HERE); a.tick(); a.receive(Buffer.alloc(40)); // all harmless afterwards
  net.flush();
  assert.strictEqual(a.state().on, false);
  // joining again starts fresh, with a new id
  a.join(code, 'Ann');
  const first = a.id;
  a.join(code, 'Ann');
  assert.notStrictEqual(a.id, first);
  a.stop();
});

// ---- the real relays (only when asked for) --------------------------------------------------------

async function live() {
  const urls = process.env.PARTY_RELAYS ? process.env.PARTY_RELAYS.split(',').map((s) => s.trim()).filter(Boolean) : RELAYS;
  const median = (v) => v.slice().sort((x, y) => x - y)[v.length >> 1];
  const waitFor = (cond, ms) => new Promise((resolve) => {
    const t0 = Date.now();
    const iv = setInterval(() => { if (cond()) { clearInterval(iv); resolve(Date.now() - t0); } else if (Date.now() - t0 > ms) { clearInterval(iv); resolve(null); } }, 10);
  });
  async function run(label, relays, rounds) {
    const code = newCode();
    const a = new Party({ relays }), b = new Party({ relays });
    let sentAt = 0, shown = 0;
    const publish = a.publish.bind(a);
    a.publish = (bye) => { sentAt = Date.now(); return publish(bye); };
    b.on('peers', () => shown++);
    a.join(code, 'A'); b.join(code, 'B');
    const up = await waitFor(() => a.state().open === relays.length && b.state().open === relays.length, 12000);
    if (up == null) {
      console.log('live ' + label + ': NOT CONNECTED after 12 s: ' + a.state().relays.map((r) => r.url + ' ' + r.state).join(', '));
      a.stop(); b.stop();
      return false;
    }
    const delays = [];
    let ok = true;
    for (let i = 1; i <= rounds; i++) {
      await sleep(1100);
      const before = shown;
      a.update({ map: 'test', x: i * 10, y: 0, z: -i, yaw: i * 30, r: 2, inRaid: true });
      const got = await waitFor(() => b.peers().some((p) => p.x === i * 10), 6000);
      if (got == null) { ok = false; console.log('live ' + label + ': message ' + i + ' did not arrive'); continue; }
      delays.push(Date.now() - sentAt);
      await sleep(400); // copies through the other relays have arrived by now
      if (shown - before !== 1) { ok = false; console.log('live ' + label + ': message ' + i + ' was shown ' + (shown - before) + ' times'); }
    }
    a.leave();
    const bye = await waitFor(() => b.peers().length === 0, 4000);
    b.stop();
    console.log('live ' + label + ': connected and subscribed (both ends) in ' + up + ' ms; ' + delays.length + '/' + rounds + ' messages, delay min ' +
      (delays.length ? Math.min.apply(null, delays) : '-') + ' / median ' + (delays.length ? median(delays) : '-') + ' / max ' + (delays.length ? Math.max.apply(null, delays) : '-') +
      ' ms; goodbye ' + (bye == null ? 'NOT seen' : 'seen after ' + bye + ' ms'));
    return ok && delays.length === rounds && bye != null;
  }
  let good = 0;
  for (const url of urls) if (await run(url, [url], 5)) good++;
  const all = urls.length > 1 ? await run('all ' + urls.length + ' together', urls, 5) : true;
  console.log('live: ' + good + ' of ' + urls.length + ' relays pass messages' + (urls.length > 1 ? '; together: ' + (all ? 'ok' : 'FAILED') : ''));
  return good >= 1 && all;
}

(async () => {
  let n = 0;
  for (const [name, fn] of tests) {
    await fn();
    n++;
    console.log('ok  ' + name);
  }
  console.log('\n' + n + ' checks passed');
  if (process.env.PARTY_LIVE) {
    console.log('');
    if (!(await live())) process.exit(2);
  }
})().catch((e) => { console.error(e); process.exit(1); });
