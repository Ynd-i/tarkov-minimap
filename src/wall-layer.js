'use strict';

const { Worker, workerData, parentPort } = require('node:worker_threads');
const { openIndex } = require('./tgeo-index');
const { createGeometry } = require('./map-geometry');

// Drawing needs a much larger window than walking. Use a short-lived reader
// away from the main thread and never evict the movement tracker's pages.
function draw({ root, preset, vertices, triangles, floorY, key, x, y, z }) {
  const reader = openIndex(root, preset);
  try {
    if (vertices !== reader.vertices || triangles !== reader.triangles) throw new Error('Changed map');
    const radius = 16;
    const lines = createGeometry(reader, floorY).outlines(x, z, radius);
    return { key, x, y, z, radius, lines };
  } finally { reader.close(); }
}

class WallLayer {
  constructor(publish) {
    this.publish = publish;
    this.worker = null;
    this.layer = null;
  }

  update(request) {
    // Supersede work even when two consecutive fixes use the same scene.
    const old = this.worker;
    this.worker = null;
    old?.terminate();
    if (this.layer) this.publish(this.layer = null);
    if (!request) return;
    try {
      const worker = this.worker = new Worker(__filename, { workerData: request });
      worker.once('message', data => {
        if (worker !== this.worker) return;
        this.worker = null;
        this.publish(this.layer = data);
      });
      worker.once('error', e => {
        if (worker === this.worker) console.warn('Skipping wall outlines', e.message);
      });
      worker.once('exit', () => { if (worker === this.worker) this.worker = null; });
    } catch (e) { console.warn('Cannot start wall outline worker', e.message); }
  }
}

if (require.main === module && parentPort) parentPort.postMessage(draw(workerData));
module.exports = { WallLayer };
