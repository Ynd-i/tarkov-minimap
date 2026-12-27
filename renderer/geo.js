// Shared geometry: game coordinates -> map units, floor levels, screenshot filename parsing.
// Loaded as a plain script in the renderer (window.MMGeo) and with require() in the main process / tests.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.MMGeo = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // Mirrors the Leaflet CRS that tarkov.dev builds from a map definition:
  //   point = rotate(x, z by coordinateRotation), then u = sx*px + mx, v = -sy*py + my.
  // "Map units" are the zoom-0 pixel space of that CRS (roughly a 256-wide square).
  function createProjection(def) {
    const tf = def.transform || [1, 0, 1, 0];
    const sx = tf[0], mx = tf[1], sy = tf[2], my = tf[3];
    const rot = ((def.coordinateRotation || 0) * Math.PI) / 180;
    const cos = Math.cos(rot), sin = Math.sin(rot);

    function project(x, z) {
      let px = x, py = z;
      if (!x && !z) { px = 0; py = 0; }
      else if (rot) { px = x * cos - z * sin; py = x * sin + z * cos; }
      return [sx * px + mx, -sy * py + my];
    }

    function unproject(u, v) {
      const px = (u - mx) / sx, py = (v - my) / -sy;
      if (!rot) return [px, py];
      // inverse rotation
      return [px * cos + py * sin, -px * sin + py * cos];
    }

    // Axis-aligned rectangle (map units) covered by a [[x,z],[x,z]] bounds pair.
    function rectOf(bounds) {
      const xs = [bounds[0][0], bounds[1][0]], zs = [bounds[0][1], bounds[1][1]];
      const us = [], vs = [];
      for (const x of xs) for (const z of zs) { const p = project(x, z); us.push(p[0]); vs.push(p[1]); }
      const u0 = Math.min.apply(null, us), u1 = Math.max.apply(null, us);
      const v0 = Math.min.apply(null, vs), v1 = Math.max.apply(null, vs);
      return { u0, v0, u1, v1, w: u1 - u0, h: v1 - v0 };
    }

    return { project, unproject, rectOf, unitsPerMeter: Math.abs(sx) };
  }

  // Unity quaternion (x, y, z, w) -> horizontal forward vector [fx, fz] (not normalised).
  function forwardXZ(q) {
    const x = q[0], y = q[1], z = q[2], w = q[3];
    return [2 * (w * y + x * z), 1 - 2 * (x * x + y * y)];
  }

  // Angle (radians, screen convention: 0 = +u, clockwise positive because v grows downward)
  // of the player's facing direction in map units.
  function headingAngle(proj, pos, q) {
    if (!q) return null; // a position without a heading (taken from the game's log)
    const f = forwardXZ(q);
    const len = Math.hypot(f[0], f[1]);
    if (len < 1e-6) return null; // looking straight up or down
    const a = proj.project(pos.x, pos.z);
    const b = proj.project(pos.x + (f[0] / len) * 10, pos.z + (f[1] / len) * 10);
    return Math.atan2(b[1] - a[1], b[0] - a[0]);
  }

  // "2026-06-03[23-04]_-122.67, 16.28, -612.82_0.12467, 0.44491, -0.06258, 0.88464_6.48 (0).png"
  const NUM = '(-?\\d+(?:[.,]\\d+)?)';
  const SHOT_RE = new RegExp(
    '^(\\d{4})-(\\d{2})-(\\d{2})\\[(\\d{2})-(\\d{2})\\]_' +
      NUM + ',\\s*' + NUM + ',\\s*' + NUM + '_' +
      NUM + ',\\s*' + NUM + ',\\s*' + NUM + ',\\s*' + NUM +
      '(?:_' + NUM + ')?' + '(?:\\s*\\((\\d+)\\))?\\.png$',
    'i'
  );
  function num(s) { return parseFloat(String(s).replace(',', '.')); }

  function parseScreenshotName(name) {
    const m = SHOT_RE.exec(name);
    if (!m) return null;
    const out = {
      x: num(m[6]), y: num(m[7]), z: num(m[8]),
      q: [num(m[9]), num(m[10]), num(m[11]), num(m[12])],
      stamp: m[1] + '-' + m[2] + '-' + m[3] + ' ' + m[4] + ':' + m[5],
    };
    if ([out.x, out.y, out.z].concat(out.q).some((n) => !isFinite(n))) return null;
    return out;
  }

  // ---- floor levels -------------------------------------------------------------------------
  // A layer's "extents" are [{height:[min,max], bounds?:[[[x,z],[x,z],name], ...]}].

  function inBounds(b, x, z) {
    const x0 = Math.min(b[0][0], b[1][0]), x1 = Math.max(b[0][0], b[1][0]);
    const z0 = Math.min(b[0][1], b[1][1]), z1 = Math.max(b[0][1], b[1][1]);
    return x >= x0 && x <= x1 && z >= z0 && z <= z1;
  }

  // -> 'full' | 'partial' | false   (m: {x, z, top, bottom})
  function onExtents(extents, m) {
    if (!extents) return 'full';
    for (const ex of extents) {
      const h = ex.height;
      if (m.top >= h[0] && m.bottom < h[1]) {
        const kind = m.bottom >= h[0] && m.top <= h[1] ? 'full' : 'partial';
        if (ex.bounds) {
          for (const b of ex.bounds) if (inBounds(b, m.x, m.z)) return kind;
        } else {
          return kind;
        }
      }
    }
    return false;
  }

  function baseExtents(def) {
    return [{ height: def.heightRange || [-Infinity, Infinity], bounds: [def.bounds] }];
  }

  function asMarker(p) {
    const y = p.y == null ? 0 : p.y;
    return {
      x: p.x, z: p.z,
      top: p.top == null || p.top === 0 ? y : p.top,
      bottom: p.bottom == null || p.bottom === 0 ? y : p.bottom,
    };
  }

  // Index into def.layers of the floor a point stands on, or -1 for the base level.
  function floorForPoint(def, p) {
    const layers = def.layers || [];
    const m = asMarker(p);
    for (let i = 0; i < layers.length; i++) {
      if (layers[i].extents && onExtents(layers[i].extents, m)) return i;
    }
    return -1;
  }

  // Is a marker on the currently shown floor (activeIdx = -1 for the base level)?
  function visibleOnFloor(def, activeIdx, p) {
    const layers = def.layers || [];
    if (!layers.length) return true;
    const m = asMarker(p);
    for (let i = 0; i < layers.length; i++) {
      if (i === activeIdx || !layers[i].extents) continue;
      if (layers[i].extents.some((e) => e.bounds) && onExtents(layers[i].extents, m) === 'full') return false;
    }
    if (activeIdx >= 0) return !!onExtents(layers[activeIdx].extents, m);
    return !!onExtents(baseExtents(def), m);
  }

  return { createProjection, forwardXZ, headingAngle, parseScreenshotName, floorForPoint, visibleOnFloor, onExtents, inBounds };
});
