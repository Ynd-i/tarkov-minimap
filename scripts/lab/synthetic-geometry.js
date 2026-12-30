'use strict';

function syntheticScene({ lines, floors = [0], extent: m = 40 }) {
  const triangles = floors.flatMap(y => [[-m,y,-m, -m,y,m, m,y,-m], [m,y,m, m,y,-m, -m,y,m]]);
  for (const [x, z, u, v, y] of lines) {
    triangles.push([x,y,z, u,y,v, u,y+2,v], [x,y,z, u,y+2,v, x,y+2,z]);
  }
  // Match TGEO vertex precision. A rounded wall can change whether a fix
  // on the edge of the player radius needs to clear an overlap.
  const faces = triangles.map(vertices => new Float32Array(vertices));
  return { query(x, z, radius, add) {
    for (const t of faces) {
      if (Math.min(t[0], t[3], t[6]) > x + radius || Math.max(t[0], t[3], t[6]) < x - radius ||
          Math.min(t[2], t[5], t[8]) > z + radius || Math.max(t[2], t[5], t[8]) < z - radius) continue;
      add(...t);
    }
  } };
}

module.exports = { syntheticScene };
