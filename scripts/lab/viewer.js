'use strict';

const $ = id => document.getElementById(id);
const scenario = $('scenario'), fields = $('fields'), time = $('time'), map = $('map');
const model = $('model'), closeup = $('closeup');
const area = $('area');
const selected = frame => model.value === 'baseline' ? { ...frame, ...frame.baseline } : frame;
const colors = getComputedStyle(document.documentElement);
const color = name => colors.getPropertyValue('--' + name).trim();
const meters = distance => distance == null ? '—' : distance.toFixed(2) + ' m';
const seconds = frame => (frame.t / 1000).toFixed(2);
let frames = [], walls = [], differentWalls = [], tape = [];
let layer, drawing, mapTape, target, scene;
let timer, recording = false, pending = false, queued;
let stepMs, scenarios, trackerCapacity;
const bits = {};
const manual = () => scenario.value === 'manual';

// Decode as an inert image. The downloaded drawing never enters the page DOM.
async function loadDrawing(source) {
  const response = await fetch('/drawing/' + source.map);
  if (!response.ok) return;
  const svg = new DOMParser().parseFromString(await response.text(), 'image/svg+xml').documentElement;
  for (const g of [...svg.children]) {
    if (g.localName === 'g' && g.id !== source.layer && g.getAttribute('data-keep-with-group') !== source.layer) g.remove();
  }
  const vb = svg.viewBox.baseVal;
  svg.setAttribute('width', vb.width);
  svg.setAttribute('height', vb.height);
  const img = new Image();
  img.src = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(svg)], { type: 'image/svg+xml' }));
  try {
    await img.decode();
    if (layer === source) { drawing = img; redraw(); }
  } finally { URL.revokeObjectURL(img.src); }
}

function redraw() {
  if (frames.length) drawMap(selected(frames[time.valueAsNumber]));
}

function viewPoints() {
  if (closeup.checked) {
    const frame = frames[time.valueAsNumber];
    return [frame.actual, frame.estimate, frame.baseline.estimate];
  }

  // Fit the whole take so the same grid stays in place during replay.
  const points = frames.flatMap(f => [f.actual, f.estimate, f.friend, f.marker, f.landing, f.prediction,
    f.baseline.estimate, f.baseline.marker, f.baseline.prediction]).filter(Boolean);
  if (target) {
    const cx = (target[0] + target[2]) / 2, cz = (target[1] + target[3]) / 2;
    points.push({ x: cx - 16, z: cz - 16 }, { x: cx + 16, z: cz + 16 });
  }
  for (const wall of [...walls, ...differentWalls]) points.push({ x: wall.x1, z: wall.z1 }, { x: wall.x2, z: wall.z2 });
  return points;
}

function drawMap(f) {
  const w = map.clientWidth, h = map.clientHeight;
  if (w <= 84 || h <= 104) return;
  const scale = devicePixelRatio;
  map.width = Math.round(w * scale);
  map.height = Math.round(h * scale);
  const c = map.getContext('2d');
  c.scale(scale, scale);

  const points = viewPoints();
  const xs = points.map(p => p.x), zs = points.map(p => p.z);
  const left = Math.min(...xs), right = Math.max(...xs), top = Math.max(...zs), bottom = Math.min(...zs);
  const span = length => closeup.checked ? Math.max(5, length + 2) : Math.max(12, length);
  const m = Math.min((w - 84) / span(right - left), (h - 104) / span(top - bottom));
  const X = x => w / 2 + (x - (left + right) / 2) * m;
  const Y = z => h / 2 - (z - (top + bottom) / 2) * m;

  if (layer && drawing && $('drawing').checked) {
    const [[x, z], [u, v], [a, b]] = layer.corners;
    c.save();
    c.transform((u - x) * m, (z - v) * m, (a - x) * m, (z - b) * m, X(x), Y(z));
    c.globalAlpha = 0.55;
    c.drawImage(drawing, 0, 0, 1, 1);
    c.restore();
  }
  const grid = [1, 2, 5, 10, 20, 50, 100].find(n => n * m >= 28) || 100;
  const size = grid * m;
  for (let x = X(0) % size; x < w; x += size) {
    c.fillStyle = Math.abs(x - X(0)) < 1 ? '#2e4547' : '#182629';
    c.fillRect(Math.round(x), 0, 1, h);
  }
  for (let y = Y(0) % size; y < h; y += size) {
    c.fillStyle = Math.abs(y - Y(0)) < 1 ? '#2e4547' : '#182629';
    c.fillRect(0, Math.round(y), w, 1);
  }
  c.fillStyle = '#9cafa9';
  c.font = '12px ui-monospace, monospace';
  c.textAlign = 'right';
  c.fillText('↑ +Z', w - 16, 25);
  c.fillText(grid + ' m', w - 16, h - 24);
  c.fillRect(w - 16 - size, h - 17, size, 2);
  if (model.value === 'mapped' && differentWalls.length) {
    c.strokeStyle = color('estimate');
    c.setLineDash([5, 3]);
    for (const wall of differentWalls) c.strokeRect(X(wall.x1), Y(wall.z2), (wall.x2 - wall.x1) * m, (wall.z2 - wall.z1) * m);
    c.setLineDash([]);
  }
  for (const wall of walls) {
    const rect = [X(wall.x1), Y(wall.z2), (wall.x2 - wall.x1) * m, (wall.z2 - wall.z1) * m];
    c.fillStyle = layer ? '#e6d9ac' : '#334448';
    c.strokeStyle = layer ? '#e6d9ac' : '#778c8e';
    c.fillRect(...rect);
    c.strokeRect(...rect);
  }
  if (target) {
    const x = X((target[0] + target[2]) / 2), y = Y((target[1] + target[3]) / 2);
    c.beginPath();
    c.rect(0, 0, w, h);
    c.rect(x - 16 * m, y - 16 * m, 32 * m, 32 * m);
    c.fillStyle = '#08111295';
    c.fill('evenodd');
    c.strokeStyle = '#e6d9ac';
    c.setLineDash([6, 5]);
    c.strokeRect(x - 16 * m, y - 16 * m, 32 * m, 32 * m);
    c.setLineDash([]);
  }

  function line(points, tint, width, dash = []) {
    c.beginPath();
    for (const p of points) if (p) c.lineTo(X(p.x), Y(p.z));
    c.strokeStyle = tint;
    c.lineWidth = width;
    c.setLineDash(dash);
    c.stroke();
    c.setLineDash([]);
  }
  function circle(p, radius, tint, solid) {
    c.beginPath();
    c.arc(X(p.x), Y(p.z), radius, 0, Math.PI * 2);
    c.fillStyle = c.strokeStyle = tint;
    c.lineWidth = 2;
    if (solid) c.fill();
    else c.stroke();
  }
  function arrow(p, radius, tint, solid) {
    c.save();
    c.translate(X(p.x), Y(p.z));
    c.rotate(p.yaw * Math.PI / 180);
    c.beginPath();
    c.moveTo(0, -radius);
    c.lineTo(radius * .72, radius * .78);
    c.lineTo(0, radius * .5);
    c.lineTo(-radius * .72, radius * .78);
    c.closePath();
    c.fillStyle = tint;
    c.strokeStyle = solid ? '#0a1113' : tint;
    c.lineWidth = 2;
    if (solid) c.fill();
    c.stroke();
    c.restore();
  }

  const past = frames.slice(0, time.valueAsNumber + 1).map(selected);
  const actual = color('actual'), estimate = color('estimate');
  if (model.value === 'mapped') {
    const old = f.baseline.estimate;
    if (Math.hypot(old.x - f.estimate.x, old.z - f.estimate.z) * m > 32) {
      const tint = '#b7c8ce';
      line(past.map(p => p.baseline.estimate), tint, 1.5, [3, 5]);
      arrow(old, 12, tint);
      c.fillStyle = tint;
      const right = X(old.x) < w - 136;
      c.textAlign = right ? 'left' : 'right';
      c.fillText('Baseline ' + meters(f.baseline.error), X(old.x) + (right ? 18 : -18), Y(old.z) + 4);
    }
  }
  line(past.map(p => p.friend), color('peer') + '80', 2);
  line(past.map(p => p.marker), color('glide'), 1, [4, 5]);
  line(past.map(p => p.actual), actual, 4);
  line(past.map(p => p.estimate), estimate, 2, [6, 4]);
  circle(f.estimate, f.estimate.r * m, estimate + '42');
  line([f.actual, f.landing], actual, 1.5, [2, 5]);
  line([f.estimate, f.prediction], estimate, 1.5, [2, 5]);
  circle(f.landing, 4, actual, true);
  circle(f.prediction, 8, estimate);
  if (f.friend) circle(f.friend, 5, color('peer'), true);
  if (f.marker) circle(f.marker, 9, color('glide'));
  arrow(f.estimate, 18, estimate);
  arrow(f.actual, 12, actual, true);
}

function show(index) {
  time.value = index;
  const frame = frames[index], f = selected(frame);
  $('energy').hidden = f.actual.stamina == null;
  if (!$('energy').hidden) {
    const level = 100 * f.actual.stamina / fields.elements.capacity.valueAsNumber;
    $('remaining').value = level;
    $('worldLevel').textContent = 'World ' + level.toFixed(1) + '%';
    $('trackerLevel').textContent = f.estimate.stamina == null ? 'Fixed baseline' :
      'Tracker ' + (100 * f.estimate.stamina / trackerCapacity).toFixed(1) + '%';
    $('turnRate').textContent = f.actual.sprinting ? 'Sprint factor ×' + f.actual.turnFactor.toFixed(2) : 'Normal turn';
  }
  if (layer) $('coords').textContent = 'X ' + f.actual.x.toFixed(2) + ' · Z ' + f.actual.z.toFixed(2);
  const baseline = model.value === 'baseline';
  const other = baseline ? frame : frame.baseline;
  const label = baseline ? model.options[0].text + ' ' : 'Baseline ';
  $('otherError').textContent = label + meters(other.error);
  $('otherYaw').textContent = label + other.yawError.toFixed(2) + '°';
  $('otherFriend').textContent = label + meters(other.friendError);
  $('otherImpact').textContent = label + meters(other.throwError);
  $('clock').textContent = seconds(f) + ' / ' + seconds(frames.at(-1)) + ' s';
  $('errorM').textContent = meters(f.error);
  $('radius').textContent = 'Ring ' + meters(f.estimate.r);
  $('yaw').textContent = f.yawError.toFixed(2) + '°';
  $('heading').textContent = f.actual.yaw.toFixed(1) + '°';
  $('bearing').textContent = f.estimate.yaw.toFixed(1) + '°';
  $('friend').textContent = meters(f.friendError);
  $('age').textContent = f.friendAge == null ? 'Awaiting update' : 'Last update ' + f.friendAge + ' ms ago';
  const { landing, prediction } = f;
  $('impact').textContent = meters(f.throwError);
  $('throwSettings').textContent = 'Skill ' + fields.elements.skill.value + ' · ' + fields.elements.angle.value + '°';
  $('landing').textContent = '● ' + meters(landing.distance) + ' ' + landing.hit;
  $('prediction').textContent = '○ ' + meters(prediction.distance) + ' ' + prediction.hit;
  $('input').textContent = (f.keys || 'Idle') + ' · ' + f.counts + ' counts';
  $('state').textContent = f.outside ? 'Outside test area · No collision data' :
    (f.actual.blocked ? 'Blocked' : f.actual.sprinting ? 'Sprinting' : 'On foot')
    + (f.estimate.blocked ? ' · Tracker contact' : '') + (f.fix ? ' · Fix' : '');
  $('state').classList.toggle('blocked', f.outside || f.actual.blocked);
  drawMap(f);
}

function drawEvents() {
  const strip = $('events');
  const c = strip.getContext('2d');
  strip.width = strip.clientWidth;
  strip.height = 6;
  const step = (strip.width - 16) / Math.max(1, frames.length - 1);
  frames.forEach((f, i) => {
    if (!f.actual.blocked && !f.fix) return;
    c.fillStyle = color(f.fix ? 'actual' : 'blocked');
    c.fillRect(Math.round(8 + i * step), 0, f.fix ? 3 : Math.ceil(step), 6);
  });
}

function stop() {
  clearInterval(timer);
  timer = null;
  recording = false;
  $('play').textContent = 'Play';
  $('record').textContent = 'Record';
  $('open').disabled = pending;
  $('play').disabled = time.disabled = pending || frames.length < 2;
  map.classList.remove('recording');
  held.clear();
  counts = 0;
}

async function json(url, options) {
  const response = await fetch(url, options);
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}

function currentRun() {
  const options = {};
  for (const [name, value] of new FormData(fields)) options[name] = Number(value);
  const run = { scenario: scenario.value, options };
  if (manual()) run.inputs = tape;
  if (layer) {
    run.area = Number(area.value);
    run.revision = layer.revision;
    if (mapTape) run.inputs = mapTape;
  }
  return run;
}

function showTrackerSettings() {
  const off = fields.elements.spt.value !== '1';
  $('assumption').hidden = off;
  for (const row of fields.querySelectorAll('.stamina')) {
    row.hidden = off;
    row.querySelector('input').disabled = off;
  }
  const response = fields.elements.guidance.selectedOptions[0].text;
  model.options[0].text = off ? response : 'SPT + ' + response.toLowerCase();
}

function applyDefaults() {
  const scene = scenarios.find(s => s.id === scenario.value);
  for (const [key, value] of Object.entries(scene.defaults || {})) fields.elements[key].value = value;
}

function describeScenario() {
  showTrackerSettings();
  scene = scenarios.find(s => s.id === scenario.value);
  closeup.checked = scene.id === 'door';
  $('description').textContent = scene.description;
  layer = scene.map ? scene : null;
  drawing = null;
  target = null;
  area.replaceChildren();
  $('record').hidden = $('help').hidden = !manual() && !layer;
  $('mapTools').hidden = $('credits').hidden = !layer;
  $('scripted').hidden = !mapTape;
  if (layer) loadDrawing(layer).catch(() => { $('description').textContent += ' Drawing unavailable.'; });
}

// Keep at most one request in flight while recording.
async function update(seek, file) {
  if (!file && !fields.reportValidity()) return;
  if (pending) {
    queued = seek;
    return;
  }
  pending = true;
  $('play').disabled = $('open').disabled = time.disabled = true;
  $('error').hidden = true;
  try {
    if (file && file.size > 32768) throw new Error('Run is too large');
    const run = file ? JSON.parse(await file.text()) : currentRun();
    const data = await json('/run', {
      method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(run),
    });
    if (queued != null && (!recording || file)) return;
    if (file) {
      fields.reset();
      scenario.value = run.scenario;
      applyDefaults();
      for (const [key, value] of Object.entries(run.options || {})) fields.elements[key].value = value;
      if (manual()) tape = run.inputs;
      mapTape = !manual() && run.inputs;
      describeScenario();
    }
    ({ frames, walls } = data);
    differentWalls = data.knownWalls.filter((wall, i) =>
      ['x1', 'x2', 'z1', 'z2'].some(key => wall[key] !== walls[i]?.[key]));
    target = data.target;
    if (layer) {
      if (!area.options.length) {
        for (let i = 0; i < data.count; i++) area.add(new Option((i + 1) + ' / ' + data.count, i));
      }
      area.value = data.area;
    }
    time.max = frames.length - 1;
    drawEvents();
    show(Math.min(seek, frames.length - 1));
  } catch (e) {
    stop();
    $('error').textContent = e.message;
    $('error').hidden = false;
  } finally {
    pending = false;
    $('open').disabled = recording;
    $('play').disabled = time.disabled = recording || frames.length < 2;
    if (queued != null) {
      const next = queued;
      queued = null;
      update(next);
    }
  }
}

time.oninput = () => { stop(); show(time.valueAsNumber); };
closeup.onchange = redraw;
$('drawing').onchange = redraw;
area.onchange = $('scripted').onclick = () => {
  stop();
  mapTape = null;
  $('scripted').hidden = true;
  update(2000 / stepMs);
};
model.onchange = () => { if (frames.length) show(time.valueAsNumber); };
$('reset').onclick = () => { stop(); if (frames.length) show(0); };
$('play').onclick = () => {
  if (timer) return stop();
  if (time.valueAsNumber === frames.length - 1) show(0);
  $('play').textContent = 'Pause';
  timer = setInterval(() => {
    show(time.valueAsNumber + 1);
    if (time.valueAsNumber === frames.length - 1) stop();
  }, stepMs);
};

const held = new Set();
let counts = 0;
window.onkeydown = e => {
  if (!recording || !(bits[e.code] || ['ArrowLeft', 'ArrowRight'].includes(e.code))) return;
  e.preventDefault();
  held.add(e.code);
};
window.onkeyup = e => held.delete(e.code);
window.onblur = stop;
map.onpointerdown = e => { if (recording) map.setPointerCapture(e.pointerId); };
map.onpointermove = e => { if (recording && e.buttons) counts += e.movementX; };
$('record').onclick = () => {
  if (recording) return stop();
  if (!fields.reportValidity()) return;
  stop();
  const inputs = [];
  if (manual()) tape = inputs;
  else { mapTape = inputs; $('scripted').hidden = false; }
  recording = true;
  $('record').textContent = 'Stop';
  $('play').disabled = time.disabled = true;
  map.classList.add('recording');
  update(0);
  timer = setInterval(() => {
    let keys = 0;
    for (const key of held) keys |= bits[key] || 0;
    counts += 50 * (held.has('ArrowRight') - held.has('ArrowLeft'));
    inputs.push([keys, Math.max(-1000, Math.min(1000, counts))]);
    counts = 0;
    update(inputs.length);
    if (inputs.length * stepMs >= 30000) stop();
  }, stepMs);
};

$('open').onclick = () => { stop(); $('file').click(); };
$('file').onchange = e => {
  const [file] = e.target.files;
  if (file) update(0, file);
  e.target.value = '';
};
$('save').onclick = () => {
  if (!fields.reportValidity()) return;
  stop();
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([JSON.stringify(currentRun())], { type: 'application/json' }));
  link.download = scenario.value.replaceAll('/', '-') + '.json';
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
};

async function init() {
  const config = await json('/config');
  stepMs = config.stepMs;
  for (const [key, bit] of Object.entries(config.controls)) {
    if (key === 'Shift') bits.ShiftLeft = bits.ShiftRight = bit;
    else bits['Key' + key] = bit;
  }
  scenarios = config.scenarios;
  trackerCapacity = config.trackerCapacity;
  for (const item of scenarios) scenario.add(new Option(item.name, item.id));
  if (config.maps.length) {
    const group = document.createElement('optgroup');
    group.label = 'Map candidates';
    const title = s => s.replace(/[-_]/g, ' ').replace(/\b\w/g, c => c.toUpperCase());
    for (const item of config.maps) {
      item.description = item.lines + ' candidate ' + item.kind + ' segments · Unverified in game';
      scenarios.push(item);
      group.append(new Option(title(item.map) + ' · ' + title(item.layer), item.id));
    }
    scenario.append(group);
  }
  const groups = { k: 'Movement', spt: 'Stamina', fixMs: 'Timing', skill: 'Throw' };
  const choices = { guidance: ['Hard stops', 'Bounded guide'], spt: ['Fixed', 'SPT'] };
  let group;
  for (const [name, { label, min, max, step, value }] of Object.entries(config.fields)) {
    if (groups[name]) {
      group = name;
      const heading = document.createElement('h3');
      heading.textContent = groups[name];
      fields.append(heading);
    }
    const row = document.createElement('label');
    row.textContent = label;
    const input = document.createElement(choices[name] ? 'select' : 'input');
    input.name = name;
    if (choices[name]) {
      choices[name].forEach((text, i) => input.add(new Option(text, i)));
    } else {
      if (group === 'spt') row.className = 'stamina';
      Object.assign(input, { type: 'number', min, max, step, defaultValue: value, required: true });
    }
    row.append(input);
    fields.append(row);
  }
  scenario.onchange = () => {
    stop();
    mapTape = null;
    for (const [name, value] of Object.entries(scene?.defaults || {})) {
      if (Number(fields.elements[name].value) === value) fields.elements[name].value = config.fields[name].value;
    }
    applyDefaults();
    describeScenario();
    const previewMs = { wall: 3500, door: 1200, stamina: 25000 };
    const ms = layer ? 2000 : previewMs[scenario.value] || 0;
    update(manual() ? tape.length : ms / stepMs);
  };
  fields.onchange = () => { stop(); showTrackerSettings(); update(time.valueAsNumber); };
  $('defaults').onclick = () => { fields.reset(); applyDefaults(); fields.onchange(); };
  const requested = new URLSearchParams(location.search).get('scenario');
  scenario.value = scenarios.some(s => s.id === requested) ? requested : 'wall';
  scenario.onchange();
  new ResizeObserver(() => {
    if (frames.length) { drawEvents(); drawMap(selected(frames[time.valueAsNumber])); }
  }).observe(map);
}

init().catch(e => {
  $('error').textContent = e.message;
  $('error').hidden = false;
});
