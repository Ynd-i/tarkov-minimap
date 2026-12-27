'use strict';

const fs = require('fs');
const { shotKeyOf } = require('./motion.js');

const fields = new Map([
  'keyBindings', 'keyName', 'pressType', 'variants', 'keyCode', 'isAxis',
  'axisBindings', 'axisName', 'pairs', 'positive', 'negative',
  'MouseSensitivity', 'MouseAimingSensitivity', 'DoubleClickTimeout',
].map(name => [name.toLowerCase(), name]));

function readControls(file) {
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
    return { control, key: shotKeyOf(control) };
  } catch (e) {
    return { error: e.code === 'ENOENT' ? 'missing' : e instanceof SyntaxError ? 'invalid' : 'unreadable' };
  }
}

// Never reuse a previous key after a failed read or assume Print Screen.
function syncBinding(auto, result) {
  const next = result.key || null;
  const error = result.error || (next ? null : 'no key');
  const changed = auto.info.key !== next?.name || auto.info.bindingError !== error;
  auto.key = next;
  auto.info.key = next?.name;
  auto.info.bindingError = error;
  if (changed) auto.info.state = error || (auto.exe ? 'waiting' : 'failed');
  return changed;
}

module.exports = { readControls, syncBinding };
