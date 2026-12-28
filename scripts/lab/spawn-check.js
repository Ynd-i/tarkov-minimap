'use strict';

const { floorForPoint } = require('../../renderer/geo');
const maps = require('../../data/maps.fallback.json').flatMap(group => group.maps);
const { boxes, clip } = require('./map-routes');
const { controls, simulate, tape } = require('./simulate');

const walk = tape([2000, controls.W]);

function checkSpawns(locations, layers) {
  const floors = new Map();
  for (const { map, layer, segments } of layers) {
    const key = map + '/' + layer;
    if (!floors.has(key)) floors.set(key, []);
    for (const line of segments) {
      if (line.length !== 4 || !line.every(Number.isFinite)) throw new RangeError('Invalid segment in ' + key);
      floors.get(key).push(line);
    }
  }

  return locations.map(({ id, map, enabled, spawns }) => {
    const def = maps.find(d => d.key === map);
    const row = { id, map, enabled, total: spawns.length, missing: 0, noNearby: 0, overlap: 0,
      walked: 0, contacts: 0, clear: 0, baselineSum: 0, errorSum: 0 };
    for (const [index, spawn] of spawns.entries()) {
      const { x, y, z, yaw } = spawn;
      const label = id + ' spawn ' + (index + 1);
      if (![x, y, z, yaw].every(Number.isFinite)) throw new RangeError('Invalid position or heading at ' + label);
      const floor = def && floorForPoint(def, spawn);
      const layer = def && (floor < 0 ? def.svgLayer : def.layers[floor].svgLayer);
      const segments = layer && floors.get(map + '/' + layer);
      if (!segments?.length) { row.missing++; continue; }

      const walls = boxes(segments.map(line => clip(line, x, z, 16, 16)).filter(Boolean));
      if (!walls.length) { row.noNearby++; continue; }
      if (walls.some(w => x > w.x1 - 0.3 && x < w.x2 + 0.3 && z > w.z1 - 0.3 && z < w.z2 + 0.3)) {
        row.overlap++;
        continue;
      }

      const { frames } = simulate({ start: { x, z, yaw }, walls }, { fixMs: 0 }, walk);
      const last = frames.at(-1);
      const hit = frames.some(f => f.actual.blocked);
      const baselineDistance = Math.hypot(last.baseline.estimate.x - x, last.baseline.estimate.z - z);
      if (last.t !== 2000 || !(Math.abs(baselineDistance - 6) < 1e-6) ||
          frames.some(f => !Number.isFinite(f.baseline.error) || !(f.error < 1e-6)) ||
          hit !== frames.some(f => f.estimate.blocked)) {
        throw new Error('Unexpected collision or walk result at ' + label);
      }
      row.walked++;
      if (hit) row.contacts++;
      else row.clear++;
      row.baselineSum += last.baseline.error;
      row.errorSum += last.error;
    }
    return row;
  });
}

module.exports = { checkSpawns };
