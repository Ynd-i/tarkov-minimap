'use strict';
// Consume the same synthetic faces and steps as the Rust test, then ask
// the shipping Electron functions for the plane and first-step decision.
const fs = require('node:fs');
const {createGeometry, createPhotoGeometry} = require('../../src/map-geometry');
const {startAssist} = require('../../src/wall-assist');

function decisions({faces, steps, y, photo}) {
  const mesh = {
    queryFaces(x, z, r, emit) {
      faces.forEach((v, id) => {
        if (v.every(p => p[0] < x - r) || v.every(p => p[0] > x + r) ||
            v.every(p => p[2] < z - r) || v.every(p => p[2] > z + r)) return;
        emit(id, ...v.flat());
      });
    },
    query(x, z, r, emit) {
      this.queryFaces(x, z, r, (_, ...v) => emit(...v));
    },
  };
  const origin = {x: 0, y, z: 0};
  const geometry = photo ? createPhotoGeometry(mesh, origin) : createGeometry(mesh, y);
  const guide = startAssist(geometry, 0, 0);
  if (!guide) return null;
  const result = steps.map(([dx, dz]) => {
    const next = guide.guide(origin, dx, dz, {len: 0, blind: 0, parts: {speed: 0, turn: 0}});
    return [!!next?.done, next?.pending ?? null, !!next?.contact];
  });
  return [geometry.floorY, !!guide.overhead, result];
}

const cases = JSON.parse(fs.readFileSync(0, 'utf8'));
process.stdout.write(JSON.stringify(cases.map(decisions)));
