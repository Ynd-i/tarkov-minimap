'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { presetFor, presets } = require('./geometry-presets');
const { openIndex, format } = require('./tgeo-index');
const { createGeometry, createPhotoGeometry } = require('./map-geometry');
const { startAssist } = require('./wall-assist');
const { wallsAt } = require('./collisions');

const eventBase = { 'factory-event': 'factory4_day', 'laboratory-event': 'laboratory' };

// Different scenes can share artwork and exits. A location line can refine
// the API variant without erasing the identity of the loaded scene.
function detectMap(data, event, previous, sceneSeen = false) {
  const scene = event.kind === 'scene';
  const raw = scene && presetFor(event.scene);
  let found = scene ? data.resolveScene(event.scene) : data.resolveNameId(event.nameId);
  if (!found && raw) {
    found = data.resolveScene('maps/' + path.win32.basename(event.scene));
    if (!found && Object.hasOwn(eventBase, raw)) found = data.resolveNameId(eventBase[raw]);
  }
  if (!found) return null;
  const scenePreset = scene ? raw : previous?.key === found.key ? previous.scenePreset : null;
  // A location without a scene is useful on its own. If a new or unknown
  // bundle was actually logged, don't substitute the standard map's walls.
  const preset = scenePreset || (scene || sceneSeen ? null : presetFor(data.dataset('regular')?.maps[found.apiMapId]?.scenePath));
  return { ...found, scenePreset, preset };
}

function lastMap(data, events) {
  const start = events.findLastIndex(e => e.kind === 'scene');
  const scene = events[start];
  const previous = scene && detectMap(data, scene);
  for (let i = events.length - 1; i > start; i--) {
    const ev = events[i];
    if (ev.kind !== 'location' || (scene && ev.t < scene.t)) continue;
    const found = detectMap(data, ev, previous, !!scene);
    if (found) return { ...found, t: scene?.t ?? ev.t };
  }
  return previous ? { ...previous, t: scene.t } : null;
}

function defaultFolders(userData, source, executable) {
  const folders = [path.join(userData, 'geometry')];
  if (executable) {
    const dir = path.dirname(executable);
    folders.push(path.join(dir, 'geometry'), path.join(dir, '..', 'lab', 'import'));
  } else folders.push(path.join(source, 'dist', 'lab', 'import'));
  return folders;
}

// Only known scene keys can become local filenames. At startup check the
// inventory, then validate the selected index on the first position fix.
function catalog(root) {
  const maps = new Map();
  try {
    if (typeof root !== 'string' || !path.isAbsolute(root)) return null;
    const file = path.join(root, 'manifest.json');
    const stat = fs.statSync(file);
    if (!stat.isFile() || stat.size > 16 * 1024 * 1024) return null;
    const m = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (m?.format !== 'TGEO' || m.version !== 1 || m.synthetic !== false || !m.maps) return null;
    for (const key of Object.values(presets)) {
      const row = m.maps[key];
      if (!['exported', 'partial'].includes(row?.status) || !Number.isSafeInteger(row.vertices) ||
          !Number.isSafeInteger(row.triangles) || row.vertices < 3 || row.triangles < 1) continue;
      const files = format.paths(root, key);
      if (fs.existsSync(files.map) && fs.existsSync(files.index)) maps.set(key, row);
    }
  } catch { return null; }
  return maps.size ? { root, maps } : null;
}

class LiveGeometry {
  constructor(folders, onChange = () => {}) {
    this.folders = folders;
    this.onChange = onChange;
    this.state = 'ready';
  }

  configure(folder) {
    this.reset();
    this.files = null;
    for (const root of folder ? [folder] : this.folders) {
      this.files = catalog(root);
      if (this.files) break;
    }
  }

  status() {
    return { count: this.files?.maps.size || 0, root: this.files?.root, state: this.state,
      preset: this.preset, partial: this.files?.maps.get(this.preset)?.status === 'partial' };
  }

  change(state, preset) {
    if (this.state === state && this.preset === preset) return;
    this.state = state;
    this.preset = preset;
    this.onChange();
  }

  reset() {
    this.pending = null;
    this.reader?.close();
    this.reader = null;
    this.change('ready', null);
  }

  fail(preset, error) {
    this.pending = null;
    this.reader?.close();
    this.reader = null;
    console.warn('Skipping local geometry for', preset, error.message);
    this.change('error', preset);
  }

  // A delayed fix can rewind and replay several steps. Publish only the
  // resulting state, and never let a guide from an older fix switch layers.
  sync(walls, assist) {
    if (!this.pending || this.pending !== walls) return false;
    const state = assist?.pending === false ? 'active' : 'uncertain';
    if (this.state === state) return false;
    this.change(state, this.preset);
    return true;
  }

  walls(detected, pos, manual, enabled, photo = false) {
    this.pending = null;
    const preset = detected?.preset;
    const boxes = wallsAt(manual, detected?.key, pos.y);
    if (boxes.length || !enabled || !detected || ![pos.x, pos.y, pos.z].every(Number.isFinite)) {
      if (this.reader) this.reset();
      this.change(boxes.length ? 'manual' : 'ready', null);
      return boxes;
    }
    if (preset !== this.preset) this.reset();
    const row = this.files?.maps.get(preset);
    if (!row) {
      this.change('missing', preset);
      return [];
    }
    if (this.state === 'error') return [];
    try {
      const reader = this.reader ??= openIndex(this.files.root, preset);
      if (row.vertices !== reader.vertices || row.triangles !== reader.triangles) {
        throw new Error('TGEO counts differ from the manifest');
      }
      const geometry = photo ? createPhotoGeometry(reader, pos) : createGeometry(reader, pos.y);
      const assist = geometry && startAssist(geometry, pos.x, pos.z);
      if (!assist) {
        this.change('uncertain', preset);
        return [];
      }
      const walls = {
        pending: !!assist.pending,
        layer: { root: this.files.root, preset, vertices: reader.vertices, triangles: reader.triangles,
          key: detected.key, x: pos.x, y: pos.y, z: pos.z, floorY: geometry.floorY },
        guide: (...args) => {
          if (reader !== this.reader) return;
          try { return assist.guide(...args); }
          catch (e) { this.fail(preset, e); }
        },
      };
      if (walls.pending) this.pending = walls;
      this.change(walls.pending ? 'uncertain' : 'active', preset);
      return walls;
    } catch (e) {
      this.fail(preset, e);
      return [];
    }
  }
}

module.exports = { LiveGeometry, catalog, detectMap, lastMap, defaultFolders };
