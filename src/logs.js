'use strict';
// Reads the game's own log files (plain text the game writes to <install>\Logs):
//   application log        -> session mode (Regular / Pve / PvpSeason) and which map a raid loads
//   push-notifications log -> "quest started / failed / finished" trader messages
//   backend log            -> the server's notice that your own match is over (you died or got out)
//   output log             -> PMC exit setup and the raid clock (newest sessions only)
// replay() reads the whole history once; poll() then follows the newest session folder.

const fs = require('fs');
const path = require('path');
const { EventEmitter } = require('events');
const { StringDecoder } = require('string_decoder');
const { parseTimer, parseEscapeUpdate } = require('./raidclock.js');

const TS_RE = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})\.(\d{3})/;
const FOLDER_RE = /^log_(\d{4})\.(\d{1,2})\.(\d{1,2})_(\d{1,2})-(\d{1,2})-(\d{1,2})/;
const MODE_RE = /\|application\|Session mode:\s*(\w+)/;
const SCENE_RE = /\|application\|scene preset path:\s*(\S+?\.bundle)/i;
const LOCATION_RE = /TRACE-NetworkGameCreate.*?Location:\s*([\w-]+)/;
const PROFILE_RE = /Profileid:\s*([0-9a-f]{24})\b/i;        // which character entered the raid (PMC or Scav)
const SELECTED_RE = /\|application\|CompleteSelectedProfile\s+ProfileId:\s*([0-9a-f]{24})\b/i;
// Local games lack the network profile line. This line identifies the PMC, even though it
// mentions Scavs. The mask is about Scav exits and says nothing about the PMC's spawn side.
const PMC_EXITS_RE = /\|output\|\[exfiltration\] PMC scav exits applied \(([0-9a-f]{24})\):/i;
const STARTED_RE = /\|application\|GameStarted:/;            // the raid's countdown ended
const TRANSIT_RE = /\|application\|\[Transit\] (?:\x60([0-9a-f]{24})\x60|Flag:\w+,\s*RaidId:\S+,|\S+)\s+Count:\s*(\d+)/i;
const END_RE = /\|application\|GC mode switched to Enabled/; // the game does this when a raid is over
// The server tells the game the moment your own match is over: you died or extracted. The raid
// itself stays open while you watch your group (26 Dec 2026: notice at 23:17:30, raid closed at
// 23:28:41), and in that time the screenshots show the camera, not you.
const OVER_RE = /\|backend\|.*payloadType=userMatchOver\b/;
// now and then the game writes where the character is (when the server corrects its movement)
const POS_RE = /\|application\|Reason:\w+, Position:\((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\), SpeedLimit:([\d.]+), CurrentState:(\w+)/;
const SENS_RE = /"MouseSensitivity"\s*:\s*([0-9.]+)/;        // settings the game writes out when it starts
const QUEST_TYPES = { 10: 'started', 11: 'failed', 12: 'finished' };

function tsOf(line) {
  const m = TS_RE.exec(line);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6], +m[7]).getTime();
}

function folderTime(name) {
  const m = FOLDER_RE.exec(name);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]).getTime();
}

function listFolders(logsDir) {
  let names;
  try { names = fs.readdirSync(logsDir, { withFileTypes: true }); } catch (e) { return []; }
  return names
    .filter((d) => d.isDirectory())
    .map((d) => ({ name: d.name, dir: path.join(logsDir, d.name), time: folderTime(d.name) }))
    .filter((f) => f.time != null)
    .sort((a, b) => a.time - b.time || a.name.localeCompare(b.name));
}

// One trader chat message -> quest event (or null).
function questEventFrom(json, t) {
  let msg;
  try { msg = JSON.parse(json); } catch (e) { return undefined; } // undefined = not parseable (yet)
  const m = msg && msg.message;
  if (!m || !QUEST_TYPES[m.type] || typeof m.templateId !== 'string') return null;
  const id = m.templateId.split(' ')[0];
  if (!/^[0-9a-f]{24}$/i.test(id)) return null;
  return { t, kind: 'quest', type: QUEST_TYPES[m.type], id, msgId: m._id || null };
}

// Incrementally reads the log files of one session folder.
class FolderReader {
  // output: false leaves the output log alone. It is fifty times the size of the others and only
  // needed for the current raid's character and clock.
  constructor(folder, output) {
    this.folder = folder;
    this.output = output !== false;
    this.files = new Map(); // file name -> { offset, decoder, carry, entry }
  }

  // Returns the events appended since the last call, oldest first.
  readNew() {
    let names;
    try { names = fs.readdirSync(this.folder.dir); } catch (e) { return []; }
    const events = [];
    for (const name of names.sort()) {
      const kind = / application(_\d+)?\.log$/i.test(name) ? 'app'
        : / push-notifications(_\d+)?\.log$/i.test(name) ? 'push'
          : / backend(_\d+)?\.log$/i.test(name) ? 'backend'
            : / output(_\d+)?\.log$/i.test(name) ? 'output' : null;
      if (!kind || (kind === 'output' && !this.output)) continue;
      let st = this.files.get(name);
      if (!st) {
        st = { offset: 0, decoder: new StringDecoder('utf8'), carry: '', entry: null };
        this.files.set(name, st);
      }
      const text = this.readAppended(path.join(this.folder.dir, name), st);
      if (!text) continue;
      const lines = (st.carry + text).split(/\r?\n/);
      st.carry = lines.pop(); // last piece has no line end yet
      if (kind === 'app') this.parseApp(lines, events);
      else if (kind === 'backend') {
        for (const line of lines) {
          if (!OVER_RE.test(line)) continue;
          const t = tsOf(line);
          if (t != null) events.push({ t, kind: 'end', out: true });
        }
      } else if (kind === 'output') this.parseOutput(lines, events);
      else this.parsePush(lines, st, events);
    }
    events.sort((a, b) => a.t - b.t);
    return events;
  }

  readAppended(file, st) {
    let fd;
    try { fd = fs.openSync(file, 'r'); } catch (e) { return ''; }
    try {
      const size = fs.fstatSync(fd).size;
      if (size < st.offset) { st.offset = 0; st.carry = ''; st.entry = null; } // file was replaced
      if (size === st.offset) return '';
      const buf = Buffer.allocUnsafe(size - st.offset);
      let got = 0;
      while (got < buf.length) {
        const n = fs.readSync(fd, buf, got, buf.length - got, st.offset + got);
        if (n <= 0) break;
        got += n;
      }
      let text = st.decoder.write(buf.subarray(0, got));
      if (st.offset === 0 && text.charCodeAt(0) === 0xfeff) text = text.slice(1);
      st.offset += got;
      return text;
    } catch (e) {
      return '';
    } finally {
      fs.closeSync(fd);
    }
  }

  parseApp(lines, events) {
    for (const line of lines) {
      let m;
      if (line.indexOf('|application|') < 0) {
        // the settings dump is a bare JSON line under its own heading
        if (line.charCodeAt(0) === 123 && (m = SENS_RE.exec(line)) && +m[1] > 0) events.push({ t: this.lastT || this.folder.time, kind: 'sens', value: +m[1] });
        continue;
      }
      const t = tsOf(line) || this.folder.time;
      this.lastT = t;
      if ((m = MODE_RE.exec(line))) events.push({ t, kind: 'mode', mode: m[1] });
      else if ((m = SELECTED_RE.exec(line))) events.push({ t, kind: 'selected', profile: m[1].toLowerCase() });
      else if ((m = SCENE_RE.exec(line))) events.push({ t, kind: 'scene', scene: m[1] });
      else if ((m = LOCATION_RE.exec(line))) {
        const ev = { t, kind: 'location', nameId: m[1] };
        const p = PROFILE_RE.exec(line);
        if (p) ev.profile = p[1].toLowerCase();
        events.push(ev);
      } else if (STARTED_RE.test(line)) events.push({ t, kind: 'start' });
      else if ((m = TRANSIT_RE.exec(line))) {
        const ev = { t, kind: 'transit', count: +m[2] };
        if (m[1]) ev.profile = m[1].toLowerCase();
        events.push(ev);
      } else if ((m = POS_RE.exec(line))) events.push({ t, kind: 'pos', x: +m[1], y: +m[2], z: +m[3], limit: +m[4], state: m[5] });
      else if (END_RE.test(line)) events.push({ t, kind: 'end' });
    }
  }

  // The output log repeats the other logs between its own lines and stack traces. Only the raid's
  // clock and its PMC exit setup are read from it. endT is on the PC's clock, like every t.
  parseOutput(lines, events) {
    for (const line of lines) {
      if (line.includes('|output|[exfiltration]')) {
        const m = PMC_EXITS_RE.exec(line), t = tsOf(line);
        if (m && t != null) events.push({ t, kind: 'character', side: 'pmc', profile: m[1].toLowerCase() });
        continue;
      }
      const first = line.indexOf('|output|GameTimer ') >= 0;
      if (!first && line.indexOf('|output|Escape dateTime update') < 0) continue;
      const t = tsOf(line);
      if (t == null) continue;
      if (first) {
        const timer = parseTimer(line); // null in the hideout: no end there
        this.clock = timer ? Object.assign({ t }, timer) : null;
        if (timer) events.push({ t, kind: 'clock', endT: t + timer.endOffsetMs });
      } else if (this.clock) {
        const moved = parseEscapeUpdate(line, this.clock);
        if (moved) events.push({ t, kind: 'clock', endT: this.clock.t + moved.endOffsetMs });
      }
    }
  }

  // Notifications are a header line followed by a pretty-printed JSON object.
  parsePush(lines, st, events) {
    const finish = (entry, final) => {
      if (!entry || !entry.chat) return true;
      const ev = questEventFrom(entry.body.join('\n'), entry.t);
      if (ev === undefined) return final; // JSON not complete yet
      if (ev) events.push(ev);
      return true;
    };
    for (const line of lines) {
      const t = tsOf(line);
      if (t != null) {
        finish(st.entry, true);
        st.entry = { t, chat: line.indexOf('ChatMessageReceived') >= 0 && line.indexOf('Got notification') >= 0, body: [] };
      } else if (st.entry && st.entry.chat) {
        st.entry.body.push(line);
      }
    }
    // The newest entry has no following header yet: use it as soon as its JSON is whole.
    if (st.entry && st.entry.chat && st.entry.body.length && finish(st.entry, false)) st.entry = null;
  }
}

class LogWatcher extends EventEmitter {
  constructor(logsDir) {
    super();
    this.logsDir = logsDir;
    this.reader = null;
    this.timer = null;
  }

  // Reads every session folder. Returns all events in order; keeps the newest folder open for poll().
  // `cache` ({ folderName: events[] }) is filled with the events of finished sessions so that later
  // starts only have to read the folders that are new.
  async replay(cache) {
    const folders = listFolders(this.logsDir);
    const all = [];
    const live = new Set(folders.slice(-2).map((f) => f.name)); // may still be written to
    let read = 0;
    for (let i = 0; i < folders.length; i++) {
      const f = folders[i];
      const last = i === folders.length - 1;
      let events = cache && !live.has(f.name) ? cache[f.name] : null;
      if (!events) {
        const reader = new FolderReader(f, live.has(f.name));
        events = reader.readNew();
        if (last) this.reader = reader;
        if (cache && !live.has(f.name)) cache[f.name] = events;
        if (++read % 20 === 0) await new Promise((r) => setImmediate(r)); // keep the app responsive
      }
      for (const ev of events) all.push(ev);
    }
    if (cache) {
      const names = new Set(folders.map((f) => f.name));
      for (const name of Object.keys(cache)) if (!names.has(name)) delete cache[name];
    }
    return { events: all, folders: folders.length, read, newest: folders.length ? folders[folders.length - 1].name : null };
  }

  poll() {
    const folders = listFolders(this.logsDir);
    if (!folders.length) return [];
    const newest = folders[folders.length - 1];
    const events = [];
    if (this.reader && this.reader.folder.name !== newest.name) {
      events.push(...this.reader.readNew()); // drain the session that just ended
      this.reader = null;
    }
    if (!this.reader) this.reader = new FolderReader(newest);
    events.push(...this.reader.readNew());
    return events;
  }

  start(intervalMs) {
    this.stop();
    this.timer = setInterval(() => {
      let events = [];
      try { events = this.poll(); } catch (e) { /* folder vanished; try again next tick */ }
      for (const ev of events) this.emit('event', ev);
    }, intervalMs || 1000);
  }

  stop() {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }
}

module.exports = { LogWatcher, FolderReader, listFolders, questEventFrom, tsOf, folderTime };
