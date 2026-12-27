'use strict';
// Watches the game's Screenshots folder. The position is in the *file name* the game gives each
// screenshot, so the image itself is never opened.

const fs = require('fs');
const path = require('path');
const { EventEmitter } = require('events');
const { parseScreenshotName } = require('../renderer/geo.js');

const RECENT_MS = 15 * 60 * 1000;

class ScreenshotWatcher extends EventEmitter {
  constructor(dir) {
    super();
    this.dir = dir;
    this.known = new Set();
    this.watcher = null;
    this.timer = null;
    this.debounce = null;
    this.ok = false;
  }

  list() {
    try {
      const names = fs.readdirSync(this.dir);
      this.ok = true;
      return names;
    } catch (e) {
      this.ok = false;
      return [];
    }
  }

  // On a restart the first shot can still tell the spawn, even after the player moved on.
  // Report it separately so it never replaces the most recent position or starts a trail.
  start(raidStart) {
    this.stop();
    let first = null, newest = null;
    for (const name of this.list()) {
      this.known.add(name);
      const pos = parseScreenshotName(name);
      if (!pos) continue;
      try {
        const mtime = fs.statSync(path.join(this.dir, name)).mtimeMs;
        const shot = Object.assign(pos, { t: mtime, file: name });
        if (raidStart && mtime >= raidStart && (!first || mtime < first.t)) first = shot;
        if (!newest || mtime > newest.t) newest = shot;
      } catch (e) { /* removed meanwhile */ }
    }
    if (first) this.emit('first', first);
    if (newest && Date.now() - newest.t < RECENT_MS) this.emit('position', newest, { initial: true });

    try {
      this.watcher = fs.watch(this.dir, () => this.scanSoon());
      this.watcher.on('error', () => { this.watcher = null; });
    } catch (e) {
      this.watcher = null;
    }
    this.timer = setInterval(() => this.scan(), 2000); // safety net if change events are missed
  }

  stop() {
    if (this.watcher) { try { this.watcher.close(); } catch (e) { /* already closed */ } }
    if (this.timer) clearInterval(this.timer);
    if (this.debounce) clearTimeout(this.debounce);
    this.watcher = null; this.timer = null; this.debounce = null;
    this.known = new Set();
  }

  scanSoon() {
    if (this.debounce) return;
    this.debounce = setTimeout(() => { this.debounce = null; this.scan(); }, 60);
  }

  scan() {
    const names = this.list();
    const fresh = [];
    const present = new Set(names);
    for (const name of names) {
      if (this.known.has(name)) continue;
      this.known.add(name);
      const pos = parseScreenshotName(name);
      if (!pos) continue;
      let t = Date.now();
      try { const b = fs.statSync(path.join(this.dir, name)).birthtimeMs; if (b > t - 60000 && b <= t) t = b; } catch (e) { /* keep now */ }
      fresh.push(Object.assign(pos, { t, file: name }));
    }
    for (const name of Array.from(this.known)) if (!present.has(name)) this.known.delete(name);
    // several at once: the game numbers them, the last name sorts last
    fresh.sort((a, b) => a.t - b.t || a.file.localeCompare(b.file, undefined, { numeric: true }));
    for (const pos of fresh) this.emit('position', pos, { initial: false });
  }
}

module.exports = { ScreenshotWatcher };
