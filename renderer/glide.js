// A friend's marker between two messages: it goes on the way the friend was last moving, and when
// the next message says something else it eases over to that instead of jumping.
// Loaded as a plain script in the renderer (window.MMGlide) and with require() in the tests.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.MMGlide = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const HOLD_MS = 1000;      // no message for this long: stop where it is (a moving friend sends every half second)
  const EASE_MS = 80;        // how quickly a difference is taken up...
  const EASE_OLD_MS = 200;   // ...and from a friend whose version does not send its speed
  const SNAP_M = 40;         // further off than this is no walk: go there at once

  const wrap = (d) => ((((d + 180) % 360) + 360) % 360) - 180;

  class Glide {
    constructor() { this.f = null; this.off = null; this.setAt = 0; }

    // f: { x, z, yaw, vx, vz, at } - where the friend was at time `at` (this PC's clock) and how it moved
    set(f, now) {
      const o = this.f;
      if (o && o.at === f.at && o.x === f.x && o.z === f.z && o.yaw === f.yaw) return; // nothing new
      const was = this.at(now);
      this.f = { x: f.x, z: f.z, yaw: f.yaw == null ? null : f.yaw, vx: f.vx || 0, vz: f.vz || 0, at: f.at == null ? now : f.at };
      this.ease = f.vx == null ? EASE_OLD_MS : EASE_MS;
      this.off = null;
      if (!was) return;
      const p = this.plain(now), dx = was.x - p.x, dz = was.z - p.z;
      if (Math.hypot(dx, dz) > SNAP_M) return;
      this.off = { x: dx, z: dz, yaw: was.yaw == null || p.yaw == null ? 0 : wrap(was.yaw - p.yaw) };
      this.setAt = now;
    }

    // where the last message alone puts the friend
    plain(now) {
      const f = this.f, s = Math.min(HOLD_MS, Math.max(0, now - f.at)) / 1000;
      return { x: f.x + f.vx * s, z: f.z + f.vz * s, yaw: f.yaw };
    }

    // where to draw the friend: { x, z, yaw }, or null before the first message
    at(now) {
      if (!this.f) return null;
      const p = this.plain(now);
      if (this.off) {
        const k = Math.exp(-Math.max(0, now - this.setAt) / this.ease);
        p.x += this.off.x * k; p.z += this.off.z * k;
        if (p.yaw != null) p.yaw += this.off.yaw * k;
      }
      return p;
    }

    // whether the marker still has somewhere to go
    moving(now) {
      if (!this.f) return false;
      if ((this.f.vx || this.f.vz) && now - this.f.at < HOLD_MS) return true;
      if (!this.off) return false;
      const k = Math.exp(-Math.max(0, now - this.setAt) / this.ease);
      if (Math.hypot(this.off.x, this.off.z) * k > 0.03 || Math.abs(this.off.yaw) * k > 0.5) return true;
      this.off = null;
      return false;
    }
  }

  return { Glide, HOLD_MS, EASE_MS, EASE_OLD_MS, SNAP_M };
});
