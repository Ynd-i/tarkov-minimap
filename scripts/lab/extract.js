'use strict';

const { SaxesParser } = require('saxes');
const svgpath = require('svgpath');
const { createProjection } = require('../../renderer/geo');

function worldPoint(def, viewBox) {
  const box = (viewBox || '').trim().split(/[\s,]+/).map(Number);
  const [left, top, width, height] = box;
  if (box.length !== 4 || !box.every(Number.isFinite) || width <= 0 || height <= 0) {
    throw new Error('Invalid SVG viewBox for ' + def.key);
  }
  const proj = createProjection(def);
  const r = proj.rectOf(def.svgBounds || def.bounds);
  return (u, v) => {
    if (u < left || u > left + width || v < top || v > top + height) return null;
    const [x, z] = proj.unproject(r.u0 + (u - left) * r.w / width, r.v0 + (v - top) * r.h / height);
    if (!Number.isFinite(x) || !Number.isFinite(z)) throw new Error('Invalid coordinates for ' + def.key);
    return [Math.round(x * 10000) / 10000, Math.round(z * 10000) / 10000];
  };
}

// svgpath silently ignores unknown transforms. Dropping the path is safer
// than adding a wall at its untransformed position.
function supported(transform) {
  const arity = { translate: [1, 2], scale: [1, 2], matrix: [6], rotate: [1, 3], skewX: [1], skewY: [1] };
  const rest = transform.replace(/(\w+)\s*\(([^()]*)\)/g, (_, name, args) => {
    const values = args.trim().split(/[\s,]+/);
    return Object.hasOwn(arity, name) && arity[name].includes(values.length)
      && values.every(v => /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(v)) ? '' : '?';
  });
  return !/[^\s,]/.test(rest);
}

function addPath(out, d, transform, point) {
  const path = svgpath(d || '');
  if (path.err || !supported(transform)) { out.skipped++; return; }
  let start;
  path.abs().transform(transform).iterate(([cmd, a, b], i, x, y) => {
    if (cmd === 'M') { start = [a, b]; return; }
    if (cmd === 'Z') [a, b] = start;
    else if (cmd === 'H') b = y;
    else if (cmd === 'V') { b = a; a = x; }
    else if (cmd !== 'L') { out.skipped++; return; }
    const from = point(x, y), to = point(a, b);
    if (!from || !to) { out.skipped++; return; }
    if (from[0] === to[0] && from[1] === to[1]) return;
    const key = [from.join(','), to.join(',')].sort().join('/');
    if (out.segments.has(key)) out.skipped++;
    else out.segments.set(key, [...from, ...to]);
  });
}

function extract(def, svg) {
  const floors = new Set([def.svgLayer, ...(def.layers || []).map(l => l.svgLayer)].filter(Boolean));
  const groups = new Map(), stack = [];
  let point;
  const parser = new SaxesParser();
  parser.on('doctype', () => { throw new Error('Unsupported SVG doctype'); });
  parser.on('opentag', ({ name, attributes: a }) => {
    const parent = stack.at(-1), root = stack.length === 0;
    if (root) {
      if (name !== 'svg') throw new Error('Expected an SVG map');
      point = worldPoint(def, a.viewBox);
    }
    const layer = stack.length === 1 ? a.id : parent?.layer;
    const classes = (a.class || '').split(/\s+/);
    const kind = classes.find(c => c === 'wall' || c === 'fence') || parent?.kind;
    const hidden = a.display === 'none' || a.visibility === 'hidden' || Number(a.opacity) === 0 ||
      /(?:^|;)\s*(?:display\s*:\s*none|visibility\s*:\s*hidden|opacity\s*:\s*0(?:\.0*)?\s*(?:;|$)|transform\s*:)/i.test(a.style || '');
    if (hidden || (!root && (!parent || !floors.has(layer) || (name !== 'g' && name !== 'path')))) {
      stack.push(null);
      return;
    }
    const transform = ((parent?.transform || '') + ' ' + (a.transform || '')).trim();
    stack.push({ layer, kind, transform });
    if (name !== 'path' || !kind) return;
    const key = layer + '/' + kind;
    if (!groups.has(key)) groups.set(key, { map: def.key, layer, kind, segments: new Map(), skipped: 0 });
    addPath(groups.get(key), a.d, transform, point);
  });
  parser.on('closetag', () => stack.pop());
  parser.write(svg).close();
  return [...groups.values()].map(g => ({ ...g, segments: [...g.segments.values()] }));
}

module.exports = { extract };
