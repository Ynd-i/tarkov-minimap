(function (root) {
  'use strict';

  const { Glide } = typeof module === 'object' && module.exports ? require('./glide') : root.MMGlide;
  const COLOURS = ['#7dff6a', '#ffd84a', '#c58bff', '#ff9b4a', '#6ad1ff'];
  const CLOSE_M = 40, HEIGHT_M = 3;
  const MOVING_STALE_MS = 2000, IDLE_STALE_MS = 12000;

  class Squad {
    constructor() { this.slots = []; this.glides = new Map(); }

    markers(peers, map, player, now) {
      const active = new Set(peers.map(f => f.id));
      const here = [], glides = new Map();
      for (const f of peers) {
        let slot = this.slots.indexOf(f.id);
        if (slot < 0) {
          slot = this.slots.findIndex(id => !active.has(id));
          if (slot < 0) slot = this.slots.length;
          this.slots[slot] = f.id;
        }
        if (!map || !f.inRaid || f.map !== map || !Number.isFinite(f.x) || !Number.isFinite(f.z)) continue;
        const code = (f.name.match(/\p{L}/u)?.[0] || '#').toUpperCase() + (slot + 1);
        const reportTime = Math.min(Number.isFinite(f.at) ? f.at : Infinity, Number.isFinite(f.seen) ? f.seen : Infinity);
        const limit = f.vx || f.vz ? MOVING_STALE_MS : IDLE_STALE_MS;
        const stale = !Number.isFinite(reportTime) || now - reportTime > limit;
        let glide = null;
        if (!stale) {
          glide = (map === this.map && this.glides.get(f.id)) || new Glide();
          glide.set({ ...f, at: reportTime }, now);
          glides.set(f.id, glide);
        }
        const point = glide ? glide.at(now) : f;
        let label = code + ' ' + f.name, edge = code, close = false;
        if (stale) {
          const age = Number.isFinite(reportTime) ? Math.floor((now - reportTime) / 1000) + 's ago' : 'age ?';
          label += ' ' + age;
          edge += ' ' + age;
        } else if (player) {
          const d = Math.hypot(point.x - player.x, point.z - player.z);
          const dy = Number.isFinite(f.y) && Number.isFinite(player.y) ? f.y - player.y : 0;
          const level = dy > HEIGHT_M ? '▲' : dy < -HEIGHT_M ? '▼' : '';
          close = d <= CLOSE_M;
          label += (level ? ' ' + level : '') + ' ' + Math.round(d) + ' m';
          edge += level + ' ' + (d >= 1000 ? (d / 1000).toFixed(1) + 'k' : Math.round(d));
        }
        here.push({
          id: f.id, x: point.x, y: f.y, z: point.z, yaw: stale ? null : point.yaw, r: stale ? null : f.r,
          glide, colour: COLOURS[slot % COLOURS.length], code, stale, close, label, edge,
        });
      }
      this.map = map;
      this.glides = glides;
      return here;
    }
  }

  function nameBox(point, width, w, h, placed, height = 12, required = false) {
    if (width > w - 4) return null;
    const center = point.x - width / 2;
    const middle = point.y - height / 2;
    const byLeft = (a, b) => a.x0 - b.x0;
    const sides = b => [b.y1 + 1, b.y0 - height - 1];
    function onRow(y0, boxes, shift) {
      const y1 = y0 + height;
      if (y0 < 2 || y1 > h - 2) return null;
      const taken = boxes.filter(b => y0 < b.y1 + 1 && y1 > b.y0 - 1);
      let left = 2, best = null;
      for (let i = 0; i <= taken.length; i++) {
        const right = i < taken.length ? Math.min(w - 2, taken[i].x0 - 1) : w - 2;
        if (right - left >= width) {
          const x0 = Math.min(Math.max(left, center), right - width);
          if (Math.abs(x0 - center) < shift) {
            best = { x0, x1: x0 + width, y0, y1 };
            shift = Math.abs(x0 - center);
          }
        }
        if (i < taken.length) left = Math.max(left, taken[i].x1 + 1);
      }
      return best;
    }

    const rows = [point.y + 9, point.y - 9 - height, middle];
    const rowLimit = 72, reach = Math.max(80, rowLimit + height / 2 + 1);
    const nearby = placed.filter(b => b.x0 < point.x + width + 20 && b.x1 > point.x - width - 20 &&
      b.y0 < point.y + reach && b.y1 > point.y - reach).sort(byLeft);
    rows.push(...nearby.flatMap(sides).filter(y => Math.abs(y - middle) <= rowLimit).sort((a, b) => Math.abs(a - middle) - Math.abs(b - middle)));
    for (const y of rows) {
      const box = onRow(y, nearby, width / 2 + 20);
      if (box) return box;
    }
    if (!required) return null;

    // The nearest free box is level with the marker or flush against a box or the viewport.
    const all = placed.slice().sort(byLeft);
    let best = null, distance = Infinity;
    for (const y of [middle, 2, h - height - 2, ...all.flatMap(sides)]) {
      if (Math.abs(y - middle) >= distance) continue;
      const box = onRow(y, all, distance);
      if (!box) continue;
      const d = Math.hypot(box.x0 - center, y - middle);
      if (d < distance) { best = box; distance = d; }
    }
    return best;
  }

  const api = { Squad, nameBox };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.MMFriends = api;
})(typeof self !== 'undefined' ? self : this);
