'use strict';

const fs = require('fs');
const { shotKeysOf } = require('./motion.js');

const fields = new Map([
  'keyBindings', 'keyName', 'pressType', 'variants', 'keyCode', 'isAxis',
  'axisBindings', 'axisName', 'pairs', 'positive', 'negative',
  'MouseSensitivity', 'MouseAimingSensitivity', 'DoubleClickTimeout',
].map(name => [name.toLowerCase(), name]));

function readControls(file, preferred) {
  try {
    const bytes = fs.readFileSync(file);
    const encoding = bytes[0] === 255 && bytes[1] === 254 ? 'utf16le' : 'utf8';
    const control = JSON.parse(bytes.toString(encoding).replace(/^\uFEFF/, ''), (_, value) => {
      if (value && typeof value === 'object' && !Array.isArray(value)) {
        for (const field of Object.keys(value)) {
          const name = fields.get(field.toLowerCase());
          if (name && name !== field && !Object.hasOwn(value, name)) value[name] = value[field];
        }
        if (typeof value.keyCode === 'string') value.keyCode = [value.keyCode];
      }
      return value;
    });
    if (!Array.isArray(control?.keyBindings)) return { error: 'invalid' };
    const keys = shotKeysOf(control);
    // A preference can only select a current screenshot binding. Never press a stale key.
    const key = keys.find(k => k.name === preferred) || keys[0] || null;
    const consoleConflict = !!key && control.keyBindings.some(k =>
      /^console$/i.test(k?.keyName) && Array.isArray(k.variants) && k.variants.some(v =>
        !v?.isAxis && Array.isArray(v?.keyCode) && v.keyCode.length === 1 &&
        String(v.keyCode[0]).toLowerCase() === key.name.toLowerCase()));
    return { control, key, keys: keys.map(k => k.name), consoleConflict };
  } catch (e) {
    return { error: e.code === 'ENOENT' ? 'missing' : e instanceof SyntaxError ? 'invalid' : 'unreadable' };
  }
}

// Never reuse a previous key after a failed read or assume Print Screen.
function syncBinding(auto, result, enabled = true) {
  const next = result.key || null;
  const error = result.error || (next ? null : 'no key');
  const keys = result.keys || [];
  const changed = auto.info.key !== next?.name || auto.info.bindingError !== error;
  const optionsChanged = auto.info.keys?.join() !== keys.join() || auto.info.consoleConflict !== !!result.consoleConflict;
  auto.key = enabled ? next : null;
  auto.info.key = next?.name;
  auto.info.keys = keys;
  auto.info.consoleConflict = !!result.consoleConflict;
  auto.info.bindingError = error;
  if (changed) auto.info.state = enabled ? error || (auto.exe ? 'waiting' : 'failed') : 'off';
  return changed || optionsChanged;
}

module.exports = { readControls, syncBinding };
