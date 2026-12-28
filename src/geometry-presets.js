'use strict';

const path = require('node:path');

// Match exporter filenames by scene, since variants can share minimap artwork.
const presets = {
  customs_preset: 'customs', factory_day_preset: 'factory', factory_night_preset: 'factory-night',
  sandbox_preset: 'ground-zero', sandbox_high_preset: 'sandbox-high', sandbox_start_preset: 'sandbox-start',
  icebreaker: 'icebreaker', shopping_mall: 'interchange', lighthouse_preset: 'lighthouse',
  rezerv_base_preset: 'reserve', shoreline_preset: 'shoreline', city_preset: 'streets-of-tarkov',
  terminal_preset: 'terminal', laboratory_preset: 'the-lab', laboratory_dark_preset: 'laboratory-dark',
  labyrinth_preset: 'the-labyrinth', woods_preset: 'woods', end_of_line_preset: 'end-of-line',
  laboratory_event_preset: 'laboratory-event', factory_event_preset: 'factory-event',
  arena_preset: 'arena', develop_preset: 'develop',
};

function presetFor(scene) {
  if (typeof scene !== 'string' || !scene) return null;
  const stem = path.win32.basename(scene.toLowerCase(), '.bundle');
  return Object.hasOwn(presets, stem) ? presets[stem] : null;
}

module.exports = { presets, presetFor };
