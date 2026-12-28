'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { DataStore } = require('../../src/data');
const { createProjection } = require('../../renderer/geo');
const { extract } = require('./extract');
const { approachesFor } = require('./map-routes');

const output = path.resolve(__dirname, '../../dist/lab');
const bundledDir = path.resolve(__dirname, '../../data');

async function build(cacheDir, download, dir = output) {
  const data = new DataStore({ cacheDir, bundledDir, fetch });
  // Only the project's own URLs can trigger downloads. A supplied cache is read-only.
  if (download) data.setMapDefs(require('../../data/maps.fallback.json'));
  else data.loadCached();
  const layers = [], skipped = [], drawings = new Map();
  for (const def of data.mapDefs) {
    if (!def.svgPath) { skipped.push([def.key, def.tilePath ? 'tile only' : 'grid only']); continue; }
    if (!/^[a-z0-9-]+$/.test(def.key)) throw new Error('Invalid map key');
    const file = data.svgFile(def);
    const svg = download ? await data.getSvg(def) : fs.existsSync(file) && fs.readFileSync(file, 'utf8');
    if (!svg) { skipped.push([def.key, 'SVG unavailable']); continue; }
    const found = extract(def, svg).filter(l => l.segments.length);
    if (!found.length) { skipped.push([def.key, 'no tagged lines']); continue; }
    const proj = createProjection(def);
    const r = proj.rectOf(def.svgBounds || def.bounds);
    const corners = [proj.unproject(r.u0, r.v0), proj.unproject(r.u1, r.v0), proj.unproject(r.u0, r.v1)];
    for (const layer of found) {
      const id = [def.key, layer.layer, layer.kind].join('/');
      const routes = approachesFor(layer);
      if (!routes.length) { skipped.push([id, 'no clear approach']); continue; }
      const revision = createHash('sha256').update(JSON.stringify([layer.segments, routes.map(r => [r.start, r.target])])).digest('hex');
      layers.push({ ...layer, id, revision,
        corners, author: def.author, source: def.svgPath });
      drawings.set(def.key, svg);
    }
  }
  if (!layers.length) throw new Error('No wall or fence paths found. Supply the mapdata folder or use --fetch.');
  fs.mkdirSync(dir, { recursive: true });
  for (const [key, svg] of drawings) fs.writeFileSync(path.join(dir, key + '.svg'), svg);
  const result = {
    description: 'Unverified wall and fence lines projected to X/Z metres for offline testing.',
    attribution: 'Adapted from the Tarkov.dev SVG Maps Project by Shebuka. CC BY-NC-SA 4.0 with use restrictions.',
    terms: 'https://github.com/the-hideout/tarkov-dev-svg-maps',
    layers, skipped,
  };
  fs.writeFileSync(path.join(dir, 'geometry.json'), JSON.stringify(result));
  return result;
}

if (require.main === module) {
  const args = process.argv.slice(2);
  const download = args[0] === '--fetch';
  const local = process.env.APPDATA && path.join(process.env.APPDATA, 'Tarkov Minimap', 'mapdata');
  const cache = path.join(output, 'mapdata');
  const source = download ? cache : args[0] || (local && fs.existsSync(local) ? local : cache);
  if (args.length > 1 || (!download && source.startsWith('--'))) {
    console.error('Usage: npm run geometry -- [mapdata-folder | --fetch]');
    process.exitCode = 1;
  } else build(source, download).then(({ layers, skipped }) => {
    console.table(layers.map(l => ({ map: l.map, layer: l.layer, kind: l.kind, segments: l.segments.length, skipped: l.skipped })));
    for (const [map, reason] of skipped) console.log(map, reason);
    console.log('Offline candidates only. Run npm run simulate -- maps or restart npm run lab.');
  }).catch(e => { console.error(e.message); process.exitCode = 1; });
}

module.exports = { build };
