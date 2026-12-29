'use strict';

const { HALF_WIDTH: R } = require('./collisions');
const { lowProp } = require('./low-prop');
const { overhead } = require('./overhead');

// Only estimate standing-height barriers. Projecting terrain or stair treads
// onto the map would stop the player on ordinary walkable slopes.
const LOW = 0.45, HIGH = 1.65;
const MAX_NORMAL_Y = 0.30;
const EPS = 1e-8;
const GRAZE = 1e-9;
// TGEO vertices are float32. Within a millimetre the apparent side of
// a wall can come from rounding the coordinates of the wall or the fix.
const SIDE_TOLERANCE = 0.001;

// Interpolate the height at this exact X/Z, accepting up to 45° of slope.
function floorAt(x, z, ax, ay, az, ux, uy, uz, vx, vy, vz, ny, area2) {
  if (!area2 || ny * ny < 0.5 * area2) return null;
  const a = ((z - az) * vx - (x - ax) * vz) / ny;
  const b = ((x - ax) * uz - (z - az) * ux) / ny;
  return a >= -EPS && b >= -EPS && a + b <= 1 + EPS ? ay + a * uy + b * vy : null;
}

// Screenshot filenames describe a camera. Log corrections and spawn
// coordinates are already near the feet. Only lower the collision plane,
// never the position reported to the renderer or used for quests.
function createPhotoGeometry(index, { x, y, z }) {
  let floor = null, upward = null;
  index.query(x, z, 0, (ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (Math.max(ay, by, cy) < y - 1.95 || Math.min(ay, by, cy) > y - 0.15) return;
    const ux = bx - ax, uy = by - ay, uz = bz - az;
    const vx = cx - ax, vy = cy - ay, vz = cz - az;
    const ny = uz * vx - ux * vz;
    const area2 = (uy * vz - uz * vy) ** 2 + ny * ny + (ux * vy - uy * vx) ** 2;
    const h = floorAt(x, z, ax, ay, az, ux, uy, uz, vx, vy, vz, ny, area2);
    if (h === null || h > y - 0.15 || h < y - 1.95) return;
    if (floor === null || h > floor) floor = h;
    if (ny > 0 && (upward === null || h > upward)) upward = h;
  });
  if (floor === null) return null;
  const nearest = createGeometry(index, floor);
  // A camera may be just above a projecting underside. Mixed winding in
  // older exports makes a downward normal alone inconclusive. Keep any
  // usable plane, and require the complete exposed-edge proof below it.
  if (index.queryFaces && upward !== null && floor - upward > 2 * LOW && floor - upward < HIGH &&
      !nearest.startable(x, z) && !nearest.departure(x, z, 2 * R)) {
    const ground = createGeometry(index, upward);
    if (!ground.startable(x, z) && ground.departure(x, z, 2 * R)?.overhead) return ground;
  }
  return nearest;
}

function slice(index, y, x, z, radius, emitLine) {
  const lines = [];
  let floor = false;
  const low = y + LOW, high = y + HIGH;
  function line(x1, z1, x2, z2) {
    if (emitLine) return emitLine(x1, z1, x2, z2);
    const dx = x2 - x1, dz = z2 - z1, len = Math.hypot(dx, dz);
    if (len < EPS) return;
    lines.push({ x1, z1, x2, z2, len, tx: dx / len, tz: dz / len,
      left: Math.min(x1, x2) - R, right: Math.max(x1, x2) + R,
      bottom: Math.min(z1, z2) - R, top: Math.max(z1, z2) + R });
  }
  // Intersect each edge with the player's vertical span. Joining the
  // surviving points in perimeter order also closes the cuts at both ends.
  // This catches low rails and leaning walls between horizontal slices.
  const px = [], pz = [];
  let count;
  function edge(ax, ay, az, bx, by, bz) {
    if ((ay < low && by < low) || (ay > high && by > high)) return;
    if (ay >= low && ay <= high) {
      px[count] = ax; pz[count++] = az;
    } else {
      const t = ((ay < low ? low : high) - ay) / (by - ay);
      px[count] = ax + t * (bx - ax); pz[count++] = az + t * (bz - az);
    }
    if (by < low || by > high) {
      const t = ((by < low ? low : high) - ay) / (by - ay);
      px[count] = ax + t * (bx - ax); pz[count++] = az + t * (bz - az);
    }
  }
  index.query(x, z, radius, (ax, ay, az, bx, by, bz, cx, cy, cz) => {
    const min = Math.min(ay, by, cy), max = Math.max(ay, by, cy);
    if (min >= high || max < y - 1 || (floor && max <= low)) return;
    const ux = bx - ax, uy = by - ay, uz = bz - az;
    const vx = cx - ax, vy = cy - ay, vz = cz - az;
    const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
    const area2 = nx * nx + ny * ny + nz * nz;
    if (!area2) return;
    if (!floor) {
      const height = floorAt(x, z, ax, ay, az, ux, uy, uz, vx, vy, vz, ny, area2);
      if (height !== null && height >= y - 1 && height <= y + 0.25) floor = true;
    }
    if (max <= low || ny * ny > MAX_NORMAL_Y ** 2 * area2) return;
    count = 0;
    edge(ax, ay, az, bx, by, bz);
    edge(bx, by, bz, cx, cy, cz);
    edge(cx, cy, cz, ax, ay, az);
    if (ny === 0) {
      // The projection of a vertical face is just one segment.
      const axis = Math.abs(nx) > Math.abs(nz) ? pz : px;
      let a = 0, b = 0;
      for (let i = 1; i < count; i++) {
        if (axis[i] < axis[a]) a = i;
        if (axis[i] > axis[b]) b = i;
      }
      line(px[a], pz[a], px[b], pz[b]);
    } else {
      for (let i = 0, j = count - 1; i < count; j = i++) line(px[j], pz[j], px[i], pz[i]);
    }
  });
  return { lines, floor };
}

// Stream the same standing-height slice directly into the overlay. It can
// cover a much larger area than the solver without replacing its local cache.
function wallOutlines(index, y, x, z, radius) {
  if (![x, z, radius].every(Number.isFinite) || radius <= 0) return [];
  radius = Math.min(32, radius);
  const limit = 4096, near = [], seen = new Set();
  let cutoff = Infinity;
  function trim() {
    near.sort((a, b) => a.distance - b.distance);
    if (near.length <= limit) return;
    for (let i = limit; i < near.length; i++) seen.delete(near[i].key);
    near.length = limit;
    cutoff = near[limit - 1].distance;
  }
  function snap(dx, dz) {
    let a = Math.round((x + dx) * 100), b = Math.round((z + dz) * 100);
    // At the rim, reserve half a grid diagonal for rounding to centimetres.
    if ((a / 100 - x) ** 2 + (b / 100 - z) ** 2 > radius ** 2) {
      const k = (radius - Math.SQRT1_2 / 100) / Math.hypot(dx, dz);
      a = Math.round((x + dx * k) * 100);
      b = Math.round((z + dz * k) * 100);
    }
    return [a || 0, b || 0];
  }
  slice(index, y, x, z, radius, (x1, z1, x2, z2) => {
    const dx = x2 - x1, dz = z2 - z1, len = Math.hypot(dx, dz);
    if (len < 0.05) return;
    // Clip along the wall's tangent to the chord of the view circle. Even a
    // wall with both endpoints far beyond the view can cross its centre.
    const tx = dx / len, tz = dz / len;
    const side = (x1 - x) * tz - (z1 - z) * tx;
    if (side ** 2 >= radius ** 2) return;
    const chord = Math.sqrt(radius ** 2 - side ** 2);
    const start = Math.max(-chord, (x1 - x) * tx + (z1 - z) * tz);
    const end = Math.min(chord, (x2 - x) * tx + (z2 - z) * tz);
    if (end - start < 0.05) return;
    const distance = side ** 2 + Math.max(start, -end, 0) ** 2;
    if (distance >= cutoff) return;
    let [a, b] = snap(side * tz + start * tx, -side * tx + start * tz);
    let [c, d] = snap(side * tz + end * tx, -side * tx + end * tz);
    if ((a - c) ** 2 + (b - d) ** 2 < 25) return;
    if (a > c || (a === c && b > d)) [a, b, c, d] = [c, d, a, b];
    const key = [a, b, c, d].join(',');
    if (seen.has(key)) return;
    seen.add(key);
    near.push({ a, b, c, d, distance, key });
    if (near.length === 2 * limit) trim();
  });
  trim();
  const result = [];
  for (const l of near) result.push(l.a / 100, l.b / 100, l.c / 100, l.d / 100);
  return result;
}

function inside(l, x, z) {
  const u = Math.max(0, Math.min(l.len, (x - l.x1) * l.tx + (z - l.z1) * l.tz));
  const dx = x - l.x1 - u * l.tx, dz = z - l.z1 - u * l.tz;
  return dx * dx + dz * dz < (R - EPS) ** 2;
}

// Only an overlapping fix needs this extra query. Keep projected triangle
// coordinates for the whole, short departure so small input steps and
// rewinds can check the floor without fetching another page of geometry.
function prepareDeparture(index, y, x, z, reach, lines) {
  const faces = [];
  let first = Infinity, insideSolid = false, seed, ambiguous;
  index.query(x, z, reach, (ax, ay, az, bx, by, bz, cx, cy, cz) => {
    if (Math.max(ay, by, cy) < y - 1) return;
    const ux = bx - ax, uy = by - ay, uz = bz - az;
    const vx = cx - ax, vy = cy - ay, vz = cz - az;
    const ny = uz * vx - ux * vz;
    if (!ny) return; // Vertical walls are checked by the segment sweep.
    const sx = -vz / ny, sz = vx / ny, tx = uz / ny, tz = -ux / ny;
    const s = sx * (x - ax) + sz * (z - az), t = tx * (x - ax) + tz * (z - az);
    const h = ay - y + s * uy + t * vy;
    if (s >= -EPS && t >= -EPS && s + t <= 1 + EPS && h >= LOW) {
      // An upward-facing first hit above the body can be the top of
      // a solid containing the fix. Treat ambiguous seams conservatively.
      if (h < first - EPS) {
        first = h; insideSolid = ny > 0;
        seed = [ax, ay, az];
        ambiguous = false;
      } else if (h <= first + EPS && (!insideSolid || ny < 0)) ambiguous = true;
    }
    if (Math.min(ay, by, cy) > y + HIGH) return;
    const floor = ny * ny >= (uy * vz - uz * vy) ** 2 + (ux * vy - uy * vx) ** 2;
    faces.push({ sx, sz, tx, tz, s, t, h, uy, vy, floor });
  });
  if (insideSolid || first <= HIGH) {
    if (ambiguous || first >= HIGH) return null;
    const resolve = insideSolid ? lowProp : overhead;
    return resolve(index, x, y, z, seed, { reach, low: LOW, high: HIGH, steep: MAX_NORMAL_Y, tolerance: SIDE_TOLERANCE });
  }

  // Clip each face to the full movement segment in barycentric coordinates.
  // Its height along that segment is linear. Reject anything passing through
  // the body and require continuous support, even over sub-step gaps.
  function supported(px, pz, dx, dz) {
    const spans = [];
    let lo, hi;
    function clip(start, delta) {
      if (delta > 0) lo = Math.max(lo, -start / delta);
      else if (delta < 0) hi = Math.min(hi, -start / delta);
      else if (start < 0) return false;
      return lo <= hi;
    }
    for (const f of faces) {
      const s = f.sx * px + f.sz * pz, t = f.tx * px + f.tz * pz;
      const ds = f.sx * dx + f.sz * dz, dt = f.tx * dx + f.tz * dz;
      lo = 0; hi = 1;
      if (!clip(f.s + s + EPS, ds) || !clip(f.t + t + EPS, dt) ||
          !clip(1 + EPS - f.s - s - f.t - t, -ds - dt)) continue;
      const h = f.h + s * f.uy + t * f.vy, dh = ds * f.uy + dt * f.vy;
      const a = h + lo * dh, b = h + hi * dh;
      if (Math.max(a, b) >= LOW && Math.min(a, b) <= HIGH) return false;
      if (f.floor && clip(h + 1, dh) && clip(0.25 - h, -dh)) spans.push([lo, hi]);
    }
    let end = 0;
    for (const [a, b] of spans.sort((a, b) => a[0] - b[0])) {
      if (a > end + EPS) return false;
      end = Math.max(end, b);
    }
    return end >= 1 - EPS;
  }

  // Squared distance to a segment is convex. A nonnegative derivative at
  // the start proves the whole step moves no deeper into that contact.
  function outward(px, pz, dx, dz) {
    const length = Math.hypot(dx, dz);
    for (const l of lines) {
      if (!inside(l, px, pz)) continue;
      const u = Math.max(0, Math.min(l.len, (px - l.x1) * l.tx + (pz - l.z1) * l.tz));
      const rx = px - l.x1 - u * l.tx, rz = pz - l.z1 - u * l.tz;
      const gap = Math.hypot(rx, rz);
      if (gap <= SIDE_TOLERANCE || rx * dx + rz * dz < -EPS * gap * length) return false;
    }
    return true;
  }
  if (!outward(x, z, 0, 0)) return null;
  return function clear({ x: px, z: pz }, dx, dz) {
    if (!outward(px, pz, dx, dz) || sweep(lines, px, pz, dx, dz) ||
        !supported(px - x, pz - z, dx, dz)) return null;
    return !lines.some(l => inside(l, px + dx, pz + dz));
  };
}

// A swept disc against a segment can meet either its long side or a rounded
// end. Resolve the first contact, then slide along its tangent. This also
// handles a long single step crossing a very thin or diagonal wall.
function sweep(lines, x, z, dx, dz) {
  let blocked = false;
  for (let pass = 0; pass < 6; pass++) {
    const speed2 = dx * dx + dz * dz;
    if (speed2 < EPS * EPS) break;
    const minX = Math.min(x, x + dx), maxX = Math.max(x, x + dx);
    const minZ = Math.min(z, z + dz), maxZ = Math.max(z, z + dz);
    let first = 1, nx = 0, nz = 0;
    for (const l of lines) {
      if (l.right < minX || l.left > maxX || l.top < minZ || l.bottom > maxZ) continue;
      // A real fix can land inside padding or a door that is open in this
      // raid. Never push the fix away or trap the player inside the obstacle.
      if (inside(l, x, z)) continue;
      const side = (z - l.z1) * l.tx - (x - l.x1) * l.tz;
      const across = dz * l.tx - dx * l.tz;
      if (Math.abs(side) >= R - EPS && across * Math.sign(side) < -EPS) {
        const time = Math.max(0, (Math.sign(side) * R - side) / across);
        if (time < first) {
          const along = (x + dx * time - l.x1) * l.tx + (z + dz * time - l.z1) * l.tz;
          if (along >= 0 && along <= l.len) {
            first = time;
            nx = -l.tz; nz = l.tx;
          }
        }
      }
      for (let end = 0; end < 2; end++) {
        const px = x - (end ? l.x2 : l.x1), pz = z - (end ? l.z2 : l.z1);
        const b = px * dx + pz * dz;
        if (b >= -EPS * R) continue;
        const det = b * b - speed2 * (px * px + pz * pz - R * R);
        // A tangent at a seam between two triangles can have a tiny
        // positive discriminant from rounding. Ignore sub-epsilon grazing.
        if (det <= speed2 * (2 * R - GRAZE) * GRAZE) continue;
        const time = Math.max(0, (-b - Math.sqrt(det)) / speed2);
        if (time >= first) continue;
        const hx = px + time * dx, hz = pz + time * dz;
        const along = hx * l.tx + hz * l.tz;
        if (end ? along < 0 : along > 0) continue;
        const len = Math.hypot(hx, hz);
        first = time;
        nx = hx / len; nz = hz / len;
      }
    }
    if (first === 1) return blocked ? { x: x + dx, z: z + dz } : null;
    blocked = true;
    x += first * dx; z += first * dz;
    const normal = nx * dx + nz * dz;
    dx = (1 - first) * (dx - nx * normal);
    dz = (1 - first) * (dz - nz * normal);
  }
  return blocked ? { x, z } : null;
}

// Retain only a small window around the current position. It follows movement
// indefinitely, including a rewind and replay after a delayed screenshot.
function createGeometry(index, y) {
  if (!Number.isFinite(y)) throw new TypeError('Expected a finite floor height');
  let cx, cz, radius, cache;
  function local(x, z, reach, needFloor = false) {
    if (!cache || (needFloor && (cx !== x || cz !== z)) || Math.max(Math.abs(x - cx), Math.abs(z - cz)) + reach > radius) {
      const size = reach + 3;
      cache = slice(index, y, x, z, size);
      cx = x; cz = z; radius = size;
    }
    return cache;
  }
  return {
    floorY: y,
    outlines(x, z, radius = 16) {
      return wallOutlines(index, y, x, z, radius);
    },
    startable(x, z) {
      const { floor, lines } = local(x, z, R, true);
      return floor && !lines.some(l => inside(l, x, z));
    },
    departure(x, z, reach) {
      const { floor, lines } = local(x, z, R + reach, true);
      return floor ? prepareDeparture(index, y, x, z, reach, lines) : null;
    },
    overlaps(x, z) {
      return local(x, z, R).lines.some(l => inside(l, x, z));
    },
    constrain({ x, z }, dx, dz) {
      if (!dx && !dz) return null;
      const window = local(x, z, Math.hypot(dx, dz) + R);
      return sweep(window.lines, x, z, dx, dz);
    },
  };
}

module.exports = { createGeometry, createPhotoGeometry };
