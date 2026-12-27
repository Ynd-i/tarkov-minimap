'use strict';
// Checks for src/party.js (sharing positions with friends).  Run: node test/party.test.js
// With PARTY_LIVE=1 it also talks to the real relays once and prints how long messages take
// (made-up coordinates under a code generated for the occasion; PARTY_RELAYS=url,url tries others).
const assert = require('assert');
const {
  Party, newCode, normalizeCode, RELAYS, mqtt, PacketReader, keyOf, topicOf, seal, unseal, clean, differs,
  SEND_MIN_MS, HEARTBEAT_MS, PEER_GONE_MS, STALE_MS, CLOCK_MS,
} = require('../src/party.js');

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
  assert.deepStrictEqual(clean(HERE), { map: 'woods', x: 10, y: 1.3, z: -20.5, yaw: 10, r: 3, inRaid: true });
  assert.deepStrictEqual(clean({ map: 'woods', inRaid: false }), { map: 'woods', x: null, y: null, z: null, yaw: null, r: null, inRaid: false });
  assert.deepStrictEqual(clean(null), { map: null, x: null, y: null, z: null, yaw: null, r: null, inRaid: false });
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

test('at most one message a second while moving, a heartbeat every five seconds when not', () => {
  const { net, clock, code, a, b, got } = pair();
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  const br = net.broker('wss://one');
  clock.t += SEND_MIN_MS;
  a.update(HERE); net.flush();
  const base = br.published;
  for (let i = 1; i <= 9; i++) { clock.t += 100; a.update(Object.assign({}, HERE, { x: 10 + i })); }  // 0.9 s of running
  net.flush();
  assert.strictEqual(br.published - base, 0);
  clock.t += 100; a.update(Object.assign({}, HERE, { x: 20 })); net.flush();
  assert.strictEqual(br.published - base, 1);
  assert.strictEqual(b.peers()[0].x, 20, 'the newest position, not the first of the second');
  // standing still
  const shown = got.b.length;
  clock.t += HEARTBEAT_MS - 1; a.tick(); net.flush();
  assert.strictEqual(br.published - base, 1);
  clock.t += 1; a.tick(); net.flush();
  assert.strictEqual(br.published - base, 2, 'heartbeat');
  assert.strictEqual(got.b.length, shown, 'nothing changed, nothing to redraw');
  assert.strictEqual(b.peers()[0].age, 0, 'but it was heard');
  a.stop(); b.stop();
});

test('a friend who falls silent is taken off after a minute; one who leaves, at once', () => {
  const { net, clock, code, a, b, got } = pair();
  a.join(code, 'Ann'); b.join(code, 'Bob');
  net.flush();
  clock.t += SEND_MIN_MS; a.update(HERE); net.flush();
  clock.t += PEER_GONE_MS; b.tick(); net.flush();       // Ann's PC went quiet (b's own heartbeat goes out here)
  assert.strictEqual(b.peers().length, 1, 'exactly a minute: still there');
  assert.strictEqual(b.peers()[0].age, PEER_GONE_MS);
  clock.t += 1; b.tick();
  assert.deepStrictEqual(b.peers(), []);
  assert.deepStrictEqual(got.b[got.b.length - 1], []);
  // back again with the same run: shown again
  clock.t += 1000; a.update(Object.assign({}, HERE, { x: 50 })); net.flush();
  assert.strictEqual(b.peers()[0].x, 50);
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
