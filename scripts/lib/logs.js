'use strict';
// The game's log folders and the time stamp of a log line.
const fs = require('fs');
const path = require('path');

const TS_RE = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})\.(\d{3})/;
const FOLDER_RE = /^log_(\d{4})\.(\d{1,2})\.(\d{1,2})_(\d{1,2})-(\d{1,2})-(\d{1,2})/;

function tsOf(line) {
  const m = TS_RE.exec(line);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6], +m[7]).getTime();
}

function folderTime(name) {
  const m = FOLDER_RE.exec(name);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]).getTime();
}

function listFolders(logsDir) {
  let names;
  try { names = fs.readdirSync(logsDir, { withFileTypes: true }); } catch (e) { return []; }
  return names
    .filter((d) => d.isDirectory())
    .map((d) => ({ name: d.name, dir: path.join(logsDir, d.name), time: folderTime(d.name) }))
    .filter((f) => f.time != null)
    .sort((a, b) => a.time - b.time || a.name.localeCompare(b.name));
}

module.exports = { listFolders, tsOf };
