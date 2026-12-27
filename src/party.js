'use strict';
// party.js - tells the minimaps of a group where each other is, so nobody shoots a friend.
//
// Everyone in the group runs the minimap and types the same invitation code. Each minimap sends
// only its OWN position (the one its own screenshots and keys give it) and draws the others'.
//
// How it travels: public MQTT relays that need no account, over secure WebSocket. The same message
// goes to every relay that is connected and the receiver drops the copies, so one relay being down
// does not matter. A relay only ever sees noise: the message is encrypted with a key made from the
// invitation code (scrypt -> AES-256-GCM), and the channel name is a hash of the code, so neither
// tells the code. What goes out: the name the player chose, a random id made for this run, and
// map / position / facing / speed and direction / margin / "in a raid". Nothing else, and nothing
// about the PC or account.
//
// How live it is: a message carries how the player is moving, and the receiver goes on with that
// (renderer/glide.js). The sender knows what the receivers will be drawing, and sends again as soon
// as that is no longer right - a stop, a turn, a change of pace, a corrected position.
//
//   const party = new Party();                 // options: { relays, WebSocket, now, interval, backoff }
//   party.join('ABCD-EFGH-JKMN', 'Name');      // false when the code is not a valid one
//   party.update({ map, x, y, z, yaw, vx, vz, r, inRaid });   // as often as there is something new
//   party.on('peers', (list) => ...);          // [{ id, name, map, x, y, z, yaw, vx, vz, at, r, inRaid, seen, age }]
//   party.on('state', (s) => ...);             // { on, code, name, relays: [{ url, state }], open, clock }
//   party.leave();

const crypto = require('crypto');
const { EventEmitter } = require('events');

// Checked from this PC on 26 Dec 2026 (see test/party.test.js, PARTY_LIVE=1).
const RELAYS = [
  'wss://broker.emqx.io:8084/mqtt',
  'wss://broker.hivemq.com:8884/mqtt',
  'wss://test.mosquitto.org:8081',
];

const ALPHABET = 'ABCDEFGHJKMNPQRSTUVWXYZ23456789'; // no 0 / O, no 1 / I / L
const CODE_LEN = 12;
const SALT = 'tarkov-minimap party v1';
const VERSION = 1;

const SEND_MIN_MS = 100;      // at most ten times a second, when the others would draw something wrong
const SEND_MOVING_MS = 500;   // twice a second while moving steadily, and for small changes
const HOLD_MS = 1000;         // the receiver goes on for this long without a new message (renderer/glide.js)
const BUSY_BYTES = 16384;     // more than this still waiting to go out: the line is slow, do not add to it
const HEARTBEAT_MS = 5000;    // nothing changes: still here
const PEER_GONE_MS = 60000;   // a friend not heard from for this long is taken off the map
const STALE_MS = 20000;       // a message that was held up for longer than this says where they were, not where they are
const CLOCK_MS = 5 * 60000;   // two PC clocks may differ by this much
const GONE_KEEP_MS = 10 * 60000;
const KEEPALIVE_S = 30;       // promised to the relay
const PING_MS = 20000;        // a ping when nothing else was sent for this long
const DEAD_MS = 45000;        // nothing received for this long: the connection is gone
const CONNECT_MS = 15000;     // a connection that takes longer than this is given up
const TICK_MS = 5000;
const BACKOFF_MS = [1000, 2000, 4000, 8000, 15000, 30000];
const MAX_PACKET = 64 * 1024;

// ---- invitation codes ---------------------------------------------------------------------------

function newCode() {
  let s = '';
  for (let i = 0; i < CODE_LEN; i++) s += ALPHABET[crypto.randomInt(ALPHABET.length)];
  return formatCode(s);
}
function formatCode(plain) { return plain.slice(0, 4) + '-' + plain.slice(4, 8) + '-' + plain.slice(8, 12); }

// What somebody typed or pasted -> 'XXXX-XXXX-XXXX', or null when it cannot be a code.
function normalizeCode(text) {
  const plain = String(text == null ? '' : text).toUpperCase().replace(/[\s\-_.]/g, '');
  if (plain.length !== CODE_LEN) return null;
  for (const ch of plain) if (!ALPHABET.includes(ch)) return null;
  return formatCode(plain);
}

// ---- encryption ---------------------------------------------------------------------------------

function keyOf(code) { return crypto.scryptSync(code, SALT, 32); }
function topicOf(code) { return 'tkmm/' + crypto.createHash('sha256').update(code + '/topic').digest('hex').slice(0, 32); }

// nonce (12) | ciphertext | tag (16)
function seal(key, obj) {
  const nonce = crypto.randomBytes(12);
  const c = crypto.createCipheriv('aes-256-gcm', key, nonce);
  const body = Buffer.concat([c.update(Buffer.from(JSON.stringify(obj), 'utf8')), c.final()]);
  return Buffer.concat([nonce, body, c.getAuthTag()]);
}
// The object, or null when it was not sealed with this key (or was changed on the way).
function unseal(key, buf) {
  try {
    if (!buf || buf.length < 12 + 16 + 2) return null;
    const d = crypto.createDecipheriv('aes-256-gcm', key, buf.subarray(0, 12));
    d.setAuthTag(buf.subarray(buf.length - 16));
    const plain = Buffer.concat([d.update(buf.subarray(12, buf.length - 16)), d.final()]);
    const obj = JSON.parse(plain.toString('utf8'));
    return obj && typeof obj === 'object' ? obj : null;
  } catch (e) { return null; }
}

// ---- MQTT 3.1.1, the little of it that is needed ------------------------------------------------

function varint(n) {
  const out = [];
  do { let b = n % 128; n = Math.floor(n / 128); if (n > 0) b |= 128; out.push(b); } while (n > 0);
  return out;
}
function str(s) {
  const b = Buffer.from(s, 'utf8');
  return Buffer.concat([Buffer.from([b.length >> 8, b.length & 255]), b]);
}
function packet(first, body) { return Buffer.concat([Buffer.from([first].concat(varint(body.length))), body]); }

const mqtt = {
  CONNACK: 2, PUBLISH: 3, SUBACK: 9, PINGRESP: 13,
  // clean session, no will, no user name
  connect(clientId, keepAlive) { return packet(0x10, Buffer.concat([str('MQTT'), Buffer.from([4, 2, keepAlive >> 8, keepAlive & 255]), str(clientId)])); },
  subscribe(id, topic) { return packet(0x82, Buffer.concat([Buffer.from([id >> 8, id & 255]), str(topic), Buffer.from([0])])); },
  publish(topic, payload) { return packet(0x30, Buffer.concat([str(topic), payload])); }, // QoS 0
  pingreq() { return Buffer.from([0xC0, 0]); },
  disconnect() { return Buffer.from([0xE0, 0]); },
  // { topic, payload } of a PUBLISH packet, or null
  parsePublish(p) {
    const b = p.body;
    if (b.length < 2) return null;
    const n = (b[0] << 8) | b[1];
    let at = 2 + n;
    if (b.length < at) return null;
    const topic = b.toString('utf8', 2, at);
    if ((p.flags >> 1) & 3) at += 2; // a packet id, when the relay sends above QoS 0
    return b.length < at ? null : { topic, payload: b.subarray(at) };
  },
};

// Cuts a stream of bytes into packets, however the WebSocket frames happen to fall.
class PacketReader {
  constructor() { this.buf = Buffer.alloc(0); this.broken = false; }

  // -> [{ type, flags, body }]; sets .broken when what arrives is not MQTT
  push(chunk) {
    const out = [];
    if (this.broken) return out;
    this.buf = this.buf.length ? Buffer.concat([this.buf, chunk]) : Buffer.from(chunk);
    for (;;) {
      if (this.buf.length < 2) break;
      let len = 0, mult = 1, i = 1, done = false;
      for (; i < this.buf.length && i <= 4; i++) {
        const b = this.buf[i];
        len += (b & 127) * mult;
        mult *= 128;
        if (!(b & 128)) { done = true; i++; break; }
      }
      if (!done) { if (i > 4) { this.broken = true; this.buf = Buffer.alloc(0); } break; } // length not complete yet
      if (len > MAX_PACKET) { this.broken = true; this.buf = Buffer.alloc(0); break; }
      if (this.buf.length < i + len) break;
      out.push({ type: this.buf[0] >> 4, flags: this.buf[0] & 15, body: this.buf.subarray(i, i + len) });
      this.buf = this.buf.subarray(i + len);
    }
    return out;
  }
}

function bytesOf(data) {
  if (data instanceof ArrayBuffer) return Buffer.from(data);
  if (ArrayBuffer.isView(data)) return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  return null; // text frames are not MQTT
}

// One connection to one relay: connects, subscribes to the group's channel, keeps itself alive,
// comes back by itself when it drops.
class Relay {
  constructor(url, WS, topic, onMessage, onState, backoff) {
    this.url = url; this.WS = WS; this.topic = topic;
    this.onMessage = onMessage; this.onState = onState;
    this.backoff = backoff || BACKOFF_MS;
    this.state = 'closed';
    this.ws = null; this.stopped = true; this.attempt = 0;
    this.retryTimer = null; this.timer = null;
    this.lastRx = 0; this.lastTx = 0; this.since = 0;
  }

  setState(s) { if (s !== this.state) { this.state = s; this.onState(this); } }

  start() {
    this.stopped = false;
    this.timer = setInterval(() => this.check(), TICK_MS);
    if (this.timer.unref) this.timer.unref();
    this.open();
  }

  open() {
    if (this.stopped || this.ws) return;
    this.setState('connecting');
    this.since = Date.now();
    let ws;
    try { ws = new this.WS(this.url, ['mqtt']); } catch (e) { this.retry(); return; }
    this.ws = ws;
    try { ws.binaryType = 'arraybuffer'; } catch (e) { /* a socket that only knows one kind */ }
    const reader = new PacketReader();
    ws.onopen = () => { if (ws === this.ws) this.raw(mqtt.connect('tkmm' + crypto.randomBytes(8).toString('hex'), KEEPALIVE_S)); };
    ws.onmessage = (ev) => {
      if (ws !== this.ws) return;
      const bytes = bytesOf(ev && ev.data);
      if (!bytes) return;
      this.lastRx = Date.now();
      for (const p of reader.push(bytes)) this.handle(p);
      if (reader.broken) this.lost(ws);
    };
    ws.onclose = () => this.lost(ws);
    ws.onerror = () => this.lost(ws);
  }

  handle(p) {
    if (p.type === mqtt.CONNACK) {
      if (p.body.length >= 2 && p.body[1] === 0) this.raw(mqtt.subscribe(1, this.topic)); else this.lost(this.ws);
    } else if (p.type === mqtt.SUBACK) {
      if (p.body.length >= 3 && p.body[2] !== 0x80) { this.attempt = 0; this.setState('open'); } else this.lost(this.ws);
    } else if (p.type === mqtt.PUBLISH) {
      const m = mqtt.parsePublish(p);
      if (m && m.topic === this.topic) this.onMessage(m.payload, this);
    }
  }

  raw(bytes) {
    try { this.ws.send(bytes); this.lastTx = Date.now(); return true; } catch (e) { this.lost(this.ws); return false; }
  }

  // A message for the group. false when this relay is not connected right now.
  send(payload) { return this.state === 'open' && !(this.ws.bufferedAmount > BUSY_BYTES) && this.raw(mqtt.publish(this.topic, payload)); }

  check() {
    const t = Date.now();
    if (this.state === 'open') {
      if (t - this.lastRx > DEAD_MS) this.lost(this.ws);
      else if (t - this.lastTx > PING_MS) this.raw(mqtt.pingreq());
    } else if (this.state === 'connecting' && this.ws && t - this.since > CONNECT_MS) this.lost(this.ws);
  }

  drop(ws) {
    if (!ws) return;
    ws.onopen = ws.onmessage = ws.onclose = ws.onerror = null;
    try { ws.close(); } catch (e) { /* already closed */ }
  }

  lost(ws) {
    if (!ws || ws !== this.ws) return;
    this.ws = null;
    this.drop(ws);
    this.setState('closed');
    this.retry();
  }

  retry() {
    this.setState('closed');
    if (this.stopped || this.retryTimer) return;
    const wait = this.backoff[Math.min(this.attempt, this.backoff.length - 1)];
    this.attempt++;
    this.retryTimer = setTimeout(() => { this.retryTimer = null; this.open(); }, wait);
    if (this.retryTimer.unref) this.retryTimer.unref();
  }

  stop() {
    this.stopped = true;
    clearInterval(this.timer); clearTimeout(this.retryTimer);
    this.timer = this.retryTimer = null;
    const ws = this.ws;
    this.ws = null;
    if (ws) {
      if (this.state === 'open') { try { ws.send(mqtt.disconnect()); } catch (e) { /* gone already */ } }
      this.drop(ws); // what was sent before still goes out: closing waits for it
    }
    this.setState('closed');
  }
}

// ---- the group ----------------------------------------------------------------------------------

const num = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const r1 = (v) => Math.round(v * 10) / 10;

// What is sent about oneself, rounded: nothing finer than a friend's marker needs.
function clean(self) {
  const s = self || {};
  const x = num(s.x), z = num(s.z);
  const here = x != null && z != null;
  return {
    map: s.map ? String(s.map).slice(0, 40) : null,
    x: here ? r1(x) : null, y: here && num(s.y) != null ? r1(s.y) : null, z: here ? r1(z) : null,
    yaw: here && num(s.yaw) != null ? Math.round(((s.yaw % 360) + 360) % 360) : null,
    vx: here && num(s.vx) != null && num(s.vz) != null ? r1(s.vx) : null, vz: here && num(s.vx) != null && num(s.vz) != null ? r1(s.vz) : null,
    r: here && num(s.r) != null ? Math.max(0, Math.round(s.r)) : null,
    inRaid: !!s.inRaid,
  };
}

function differs(a, b) {
  if (!b) return true;
  if (a.map !== b.map || a.inRaid !== b.inRaid || (a.x == null) !== (b.x == null) || a.r !== b.r || (a.yaw == null) !== (b.yaw == null)) return true;
  if (a.x != null && (Math.hypot(a.x - b.x, a.z - b.z) >= 0.5 || Math.abs((a.y || 0) - (b.y || 0)) >= 0.5)) return true;
  if (a.yaw != null && Math.abs(((a.yaw - b.yaw + 540) % 360) - 180) >= 3) return true;
  return false;
}

// Whether what the others are drawing, ms after b was sent, is clearly not a any more.
function urgent(a, b, ms) {
  if (!b || a.map !== b.map || a.inRaid !== b.inRaid || (a.x == null) !== (b.x == null) || (a.yaw == null) !== (b.yaw == null)) return true;
  if (a.x == null) return false;
  const s = Math.min(HOLD_MS, Math.max(0, ms)) / 1000;
  if (Math.hypot(a.x - b.x - (b.vx || 0) * s, a.z - b.z - (b.vz || 0) * s) >= 0.4) return true;
  if (Math.hypot((a.vx || 0) - (b.vx || 0), (a.vz || 0) - (b.vz || 0)) >= 0.7) return true;
  if (Math.abs((a.y || 0) - (b.y || 0)) >= 0.5) return true;
  return a.yaw != null && Math.abs(((a.yaw - b.yaw + 540) % 360) - 180) >= 4;
}

class Party extends EventEmitter {
  constructor(opts) {
    super();
    const o = opts || {};
    this.urls = (o.relays && o.relays.length ? o.relays : RELAYS).slice();
    this.WS = o.WebSocket || globalThis.WebSocket || null;
    this.now = o.now || Date.now;
    this.interval = o.interval === undefined ? 250 : o.interval; // 0: the owner calls tick() itself
    this.backoff = o.backoff || BACKOFF_MS;
    this.on_ = false;
    this.code = null; this.name = ''; this.key = null; this.topic = null;
    this.id = null; this.seq = 0;
    this.self = clean(null); this.sent = null; this.sentAt = 0; this.dirty = false;
    this.relays = [];
    this.list = new Map(); // id -> peer
    this.gone = new Map(); // id -> { n, t }: left or fell silent; nothing older than n is taken from it again
    this.timer = null;
    this.clockOff = false;
    this.echo = null; this.echoN = 0; // how long an own message takes to a relay and back, milliseconds
  }

  // Starts sharing with everyone who uses the same code. false when the code is not one.
  join(code, name) {
    const canon = normalizeCode(code);
    if (this.on_) this.leave();
    if (!canon) { this.emit('state', this.state()); return false; }
    const plain = canon.replace(/-/g, '');
    this.code = canon;
    this.name = String(name == null ? '' : name).trim().slice(0, 16) || 'Friend';
    this.key = keyOf(plain);
    this.topic = topicOf(plain);
    this.id = crypto.randomBytes(8).toString('hex'); // new every time: nothing to follow somebody by
    this.seq = 0; this.sent = null; this.sentAt = 0; this.dirty = true; this.clockOff = false;
    this.echo = null; this.echoN = 0;
    this.list.clear(); this.gone.clear();
    this.on_ = true;
    this.relays = this.WS ? this.urls.map((url) => new Relay(url, this.WS, this.topic, (payload) => this.receive(payload), (r) => this.relayState(r), this.backoff)) : [];
    for (const r of this.relays) r.start();
    if (this.interval > 0) {
      this.timer = setInterval(() => this.tick(), this.interval);
      if (this.timer.unref) this.timer.unref();
    }
    this.emit('state', this.state());
    return true;
  }

  // Says goodbye (the others take this player off their map at once) and disconnects.
  leave() {
    if (!this.on_) return;
    if (this.relays.some((r) => r.state === 'open')) this.publish(true);
    this.on_ = false;
    clearInterval(this.timer); this.timer = null;
    const relays = this.relays;
    this.relays = [];
    for (const r of relays) { r.onState = () => null; r.stop(); }
    const had = this.list.size > 0;
    this.list.clear(); this.gone.clear();
    this.code = null; this.key = null; this.topic = null; this.id = null;
    if (had) this.emit('peers', []);
    this.emit('state', this.state());
  }

  stop() { this.leave(); }

  // The player's own situation: { map, x, y, z, yaw (degrees or null), vx, vz (metres a second, when
  // known), r (margin in metres), inRaid }.
  update(self) {
    this.self = clean(self);
    if (!this.on_) return;
    if (differs(this.self, this.sent)) this.dirty = true;
    this.tick();
  }

  state() {
    return {
      on: this.on_, code: this.code, name: this.name,
      relays: this.on_ ? this.relays.map((r) => ({ url: r.url, state: r.state })) : this.urls.map((url) => ({ url, state: 'closed' })),
      open: this.on_ ? this.relays.filter((r) => r.state === 'open').length : 0,
      clock: this.clockOff, // messages were thrown away because a friend's PC clock is more than five minutes off
      socket: !!this.WS,     // false: this program has no WebSocket to connect with
    };
  }

  peers() {
    const t = this.now();
    return Array.from(this.list.values()).map((p) => ({
      id: p.id, name: p.name, map: p.map, x: p.x, y: p.y, z: p.z, yaw: p.yaw, vx: p.vx, vz: p.vz, at: p.at, r: p.r, inRaid: p.inRaid, seen: p.seen, age: Math.max(0, t - p.seen),
    }));
  }

  // Milliseconds from sending to arriving, or null when not known yet: an own message goes to the
  // relay and back, a friend's comes up from them and down to here, which is much the same way.
  delay() { return this.on_ && this.echo != null ? Math.round(this.echo) : null; }

  relayState(relay) {
    if (!this.on_) return;
    this.emit('state', this.state());
    if (relay.state === 'open') this.publish(false); // newly connected: the others should not have to wait for the next message
  }

  // Called a few times a second: sends what is due and takes silent friends off the list.
  tick() {
    if (!this.on_) return;
    const t = this.now();
    let changed = false;
    for (const [id, p] of this.list) {
      if (t - p.seen > PEER_GONE_MS) { this.list.delete(id); this.gone.set(id, { n: p.n, t }); changed = true; }
    }
    for (const [id, g] of this.gone) if (t - g.t > GONE_KEEP_MS) this.gone.delete(id);
    if (changed) this.emit('peers', this.peers());
    if (!this.relays.some((r) => r.state === 'open')) return;
    const waited = t - this.sentAt;
    const moving = !!(this.self.vx || this.self.vz);
    if (waited >= HEARTBEAT_MS || waited < 0 || ((this.dirty || moving) && waited >= SEND_MOVING_MS) ||
        (waited >= SEND_MIN_MS && urgent(this.self, this.sent, waited))) this.publish(false);
  }

  publish(bye) {
    const s = this.self;
    const msg = { v: VERSION, i: this.id, n: ++this.seq, t: this.now(), a: this.name };
    if (bye) msg.bye = 1;
    else {
      msg.g = s.inRaid ? 1 : 0;
      if (s.map) msg.m = s.map;
      if (s.x != null) { msg.p = [s.x, s.y, s.z]; msg.h = s.yaw; msg.r = s.r; if (s.vx != null) msg.s = [s.vx, s.vz]; }
    }
    const data = seal(this.key, msg);
    let sent = 0;
    for (const r of this.relays) if (r.send(data)) sent++;
    if (sent && !bye) { this.sent = s; this.sentAt = msg.t; this.dirty = false; }
    return sent;
  }

  // A message from a relay. Anything that is not from this group, is a copy, or is old goes unnoticed.
  receive(payload) {
    if (!this.on_) return;
    const msg = unseal(this.key, payload);
    if (!msg || msg.v !== VERSION || typeof msg.i !== 'string' || msg.i.length > 32) return;
    if (msg.i === this.id) { // an own message coming back: only good for timing (the first copy of each)
      const ms = this.now() - msg.t;
      if (msg.n > this.echoN && ms >= 0 && ms < 5000) { this.echoN = msg.n; this.echo = this.echo == null ? ms : this.echo + (ms - this.echo) * 0.1; }
      return;
    }
    if (!(Number.isInteger(msg.n) && msg.n > 0) || num(msg.t) == null) return;
    const t = this.now();
    const gone = this.gone.get(msg.i);
    if (gone && msg.n <= gone.n) return;
    const p = this.list.get(msg.i);
    if (p && msg.n <= p.n) return; // the same message through another relay, or one that was overtaken
    // receipt time minus the sender's stamp is the delay plus the difference between the two PC
    // clocks. The smallest value seen for a sender is taken as that difference; a message that
    // took over 20 s longer than that is old news.
    const lag = t - msg.t;
    if (!p && Math.abs(lag) > STALE_MS + CLOCK_MS) {
      if (!this.clockOff) { this.clockOff = true; this.emit('state', this.state()); }
      return;
    }
    const base = p ? Math.min(p.lag, lag) : lag;
    if (lag - base > STALE_MS) return;
    if (msg.bye) {
      this.gone.set(msg.i, { n: msg.n, t });
      if (p) { this.list.delete(msg.i); this.emit('peers', this.peers()); }
      return;
    }
    const pos = Array.isArray(msg.p) && num(msg.p[0]) != null && num(msg.p[2]) != null ? msg.p : null;
    const way = pos && Array.isArray(msg.s) && num(msg.s[0]) != null && num(msg.s[1]) != null && Math.hypot(msg.s[0], msg.s[1]) < 12 ? msg.s : null;
    const next = {
      id: msg.i, n: msg.n, lag: base, seen: t,
      // when this was true, by this PC's clock: what it took beyond the fastest message so far, and the usual way here
      at: t - (lag - base) - Math.min(400, this.echo == null ? 50 : Math.round(this.echo)),
      vx: way ? way[0] : null, vz: way ? way[1] : null,
      name: String(msg.a == null ? '' : msg.a).trim().slice(0, 16) || 'Friend',
      map: typeof msg.m === 'string' ? msg.m.slice(0, 40) : null,
      x: pos ? pos[0] : null, y: pos ? num(pos[1]) : null, z: pos ? pos[2] : null,
      yaw: pos ? num(msg.h) : null, r: pos ? num(msg.r) : null,
      inRaid: msg.g === 1,
    };
    const changed = !p || ['name', 'map', 'x', 'y', 'z', 'yaw', 'vx', 'vz', 'r', 'inRaid'].some((k) => p[k] !== next[k]);
    this.list.set(msg.i, next);
    if (changed) this.emit('peers', this.peers());
  }
}

module.exports = {
  Party, newCode, normalizeCode, RELAYS,
  // for the tests
  mqtt, PacketReader, keyOf, topicOf, seal, unseal, clean, differs, urgent,
  SEND_MIN_MS, SEND_MOVING_MS, HOLD_MS, HEARTBEAT_MS, PEER_GONE_MS, STALE_MS, CLOCK_MS,
};
