// Tarkov Minimap - window logic: connects the main process (position, map, quests) to the map view.
(function () {
  'use strict';
  const mm = window.mm;
  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };

  const MODE_NAMES = { Regular: 'PvP', Pve: 'PvE', PvpSeason: 'PvP season' };
  const FACTION_NAMES = { pmc: 'PMC exit', scav: 'Scav exit', shared: 'Exit for PMCs and Scavs' };
  // How much of the map the window shows in a raid ("Auto"), in metres across its shorter side:
  // close on the small and indoor maps, wider where you have to see further ahead.
  // (26 Dec 2026: the first values were a quarter too close for the user; these are those / 0.75)
  const RAID_SPAN = {
    'the-labyrinth': 80, icebreaker: 80, factory: 95, 'the-lab': 120, 'ground-zero': 145, interchange: 175, 'streets-of-tarkov': 175,
    reserve: 200, customs: 200, terminal: 200, shoreline: 265, lighthouse: 265, woods: 295,
  };
  // Inside a building the window shows 60 % of the outdoor width and never more than 110 m. Maps that
  // are one building anyway (Factory, The Lab, ...: view of 120 m or less) keep their view.
  const indoorSpan = () => { const s = raidSpan(); return s <= 120 ? s : Math.min(s * 0.6, 110); };
  const LOOK_AWAY_MS = 8000;  // dragging the map in a raid looks away for this long, then it is centred on me again
  const WHEEL_IDLE_MS = 30000; // the wheel zooms only if the pointer was really moved over the window this recently
  // what an exit asks for beyond walking up to it
  const NEEDS = {
    paid: 'car, costs money', coop: 'needs a Scav and a PMC together', flare: 'needs a green flare', switch: 'needs the power or a switch first',
    nopack: 'no backpack allowed', train: 'train, leaves on its timetable', gear: 'needs special gear', secret: 'secret, has to be found first',
  };
  const NEEDS_SHORT = { paid: 'paid', coop: 'co-op', flare: 'flare', switch: 'switch', nopack: 'no backpack', train: 'train', gear: 'gear', secret: 'secret' };
  const HOW = { visited: 'you were there', planted: 'you stood there for the whole time it takes' };
  const LANGS = [
    ['auto', 'Same as the game'], ['en', 'English'], ['zh', '\u4e2d\u6587'], ['ru', '\u0420\u0443\u0441\u0441\u043a\u0438\u0439'],
    ['de', 'Deutsch'], ['fr', 'Fran\u00e7ais'], ['es', 'Espa\u00f1ol'], ['pt', 'Portugu\u00eas'], ['it', 'Italiano'],
    ['pl', 'Polski'], ['cs', '\u010ce\u0161tina'], ['hu', 'Magyar'], ['sk', 'Sloven\u010dina'], ['tr', 'T\u00fcrk\u00e7e'],
    ['ro', 'Rom\u00e2n\u0103'], ['ja', '\u65e5\u672c\u8a9e'], ['ko', '\ud55c\uad6d\uc5b4'],
  ];

  const S = {
    settings: null,
    maps: [],
    map: { key: null, auto: true, detectedKey: null },
    bundle: null,
    quests: { mode: 'Regular', mapKey: null, mapTasks: [], active: [], completed: [], done: [], auto: {}, checked: {} },
    raid: null,   // { key, side, zone, by, zones, blocked: [exit ids], hidden: [exit ids], needs: { id: what }, chance: { id: percent }, startT, endT }
    pack: null,   // where the backpack was dropped: { key, x, y, z, t, r }
    friends: [],  // the others in the group: [{ id, name, map, x, y, z, yaw, r, inRaid, seen }]
    plan: null,   // maps ranked by what the open quests on them pay
    planOpen: null,
    index: null,
    player: null,
    trail: [],         // the path up to the last true position, corrected
    live: [],          // the estimated path since then
    status: null,
    pin: null,          // objective id chosen as destination (null = nearest)
    target: null,
    tab: 'map',
    showOthers: false,
    loadSeq: 0,
    errors: [],
    loaded: false,
  };

  window.addEventListener('error', (e) => S.errors.push(String(e.message)));
  window.addEventListener('unhandledrejection', (e) => S.errors.push('rejection: ' + String(e.reason && e.reason.message || e.reason)));

  const view = new window.MMMapView($('map'), {
    onPick: (item) => { if (item && item.kind === 'quest') { setPin(S.pin === item.data.obj.id ? null : item.data.obj.id); } },
    onHover: showTip,
    onUserMove: () => lookAway(),
    // A wheel turn meant for the game (the window lies under its hidden pointer) must not zoom the map.
    canWheel: () => !S.look && Date.now() - pointerAt.t < WHEEL_IDLE_MS,
    onZoom: (ppm) => saveZoomSoon(ppm),
    onFloor: () => updateFloorPill(),
  });

  // ---- small helpers ----
  function mapName(key) {
    const m = S.maps.find((x) => x.key === key);
    return m ? m.name : key || '';
  }
  // The raid in progress, when the map on screen is the one it is on.
  // metres across the window in a raid; 0 = keep the zoom as it was set by hand
  function raidSpan() {
    const v = S.settings ? S.settings.raidView : 0;
    if (v === 'auto') return RAID_SPAN[S.map.key] || 200;
    return +v > 0 ? +v : 0;
  }
  // In a raid the map always comes back to me: dragging it, or jumping to a quest place, only looks
  // away for a few seconds. Outside a raid dragging is browsing, and centring is switched off until
  // the next raid starts.
  const pointerAt = { x: -1, y: -1, t: 0 };
  let lookAwayTimer = null;
  function lookAway() {
    if (!S.settings || !S.settings.follow) return;
    if (!inRaid()) { setSetting('follow', false); return; }
    S.lookAway = true;
    view.setOptions({ follow: false });
    clearTimeout(lookAwayTimer);
    lookAwayTimer = setTimeout(() => { S.lookAway = false; view.setOptions(viewOptions()); }, LOOK_AWAY_MS);
  }
  // Every raid is shown centred on me at the raid view, whatever was zoomed or dragged to before:
  // when the raid starts, and also when the minimap is started in the middle of one.
  function raidViewCheck() {
    const r = raidHere();
    if (!r || !r.startT || r.endT || S.raidViewFor === r.startT || !S.bundle) return;
    S.raidViewFor = r.startT;
    S.lookAway = false; clearTimeout(lookAwayTimer);
    if (!S.settings.follow) setSetting('follow', true);
    view.setOptions(viewOptions());
    if (raidSpan() > 0) {
      view.followPpm = null; view.fitted = true;
      if (view.player) { view.applyFollow(true); view.layout(); }
    }
  }
  // Inside a building the view moves closer, outside it opens up again. The answer has to stay the
  // same for a good second before the zoom changes, so walking past a doorway does not pump it.
  let indoorVotes = 0;
  function indoorCheck() {
    const now = inRaid() && S.settings.indoorZoom !== false && raidSpan() > 0 && view.indoors();
    if (now === !!S.indoor) { indoorVotes = 0; return; }
    if (inRaid() && ++indoorVotes < 3) return; // asked twice a second: a second and a half
    indoorVotes = 0;
    S.indoor = now;
    view.setSpan(viewOptions().span);
  }
  // Time left in the raid, from the game's own raid clock.
  function updateClock() {
    const box = $('raid-clock'), r = S.raid;
    const left = r && r.clockEnd && inRaid() && S.settings.show.clock !== false ? r.clockEnd - Date.now() : NaN;
    if (!(left > -60000 && left < 3 * 3600000)) { if (!box.hidden) { box.hidden = true; $('stage').classList.remove('has-clock'); updateTarget(); } return; }
    const s = Math.max(0, Math.floor(left / 1000));
    const text = Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
    if (box.textContent !== text) box.textContent = text;
    box.classList.toggle('soon', s < 600 && s >= 300);
    box.classList.toggle('late', s < 300);
    if (box.hidden) { box.hidden = false; $('stage').classList.add('has-clock'); updateTarget(); } // the quest line and the arrows keep clear of it
  }
  function raidHere() {
    return S.raid && S.map.key && S.raid.key === S.map.key && S.map.key === S.map.detectedKey ? S.raid : null;
  }
  // "Nakatani Basement Stairs" -> "Nakatani", "UN Roadblock South" -> "UN Roadblock": enough to tell exits apart on an arrow
  function shortExit(name) {
    const words = String(name || '').replace(/\([^)]*\)/g, ' ').trim().split(/\s+/);
    let s = words[0] || '';
    if (s.length < 4 && words[1]) s += ' ' + words[1];
    return s.length > 13 ? s.slice(0, 12) + '\u2026' : s;
  }
  function exitsText() {
    const r = raidHere();
    if (!r || !S.bundle || S.settings.myExits === false) return '';
    if (r.side === 'scav') return 'Scav raid: Scav exits';
    if (r.zones < 2) return r.zones === 1 ? 'Exits: all usable' : '';
    if (!r.zone) return r.by === 'user' ? 'Exits: all sides' : 'Exits: all sides (spawn side not known)';
    return 'Exits: ' + r.zone + ' side' + (r.by === 'near' ? ' (likely)' : '');
  }
  // Can the player choose the spawn side for this raid? (a PMC raid on a map with more than one)
  function sideChoice() {
    const r = raidHere();
    return !!(r && S.bundle && S.settings.myExits !== false && r.side !== 'scav' && r.zones > 1 && !r.transit);
  }
  function inRaid() {
    const r = raidHere();
    return !!(r && r.startT && !r.endT);
  }
  function playerHere() {
    return S.player && S.map.key && S.map.key === S.map.detectedKey ? S.player : null;
  }
  function fmtDist(d) { return d >= 1000 ? (d / 1000).toFixed(1) + ' km' : Math.round(d) + ' m'; }
  function dist2(a, b) { return Math.hypot(a.x - b.x, a.z - b.z); }
  function hotkey(name) {
    const hk = S.settings && S.settings.hotkeys ? S.settings.hotkeys[name] : '';
    return hk && S.status && S.status.hotkeys && S.status.hotkeys[name] === 'ok' ? hk : '';
  }

  let toastTimer = null;
  function toast(text, ms) {
    const t = $('toast');
    t.textContent = text;
    t.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { t.hidden = true; }, ms || 2600);
  }

  function setSetting(key, value) {
    // apply locally right away so the window feels immediate; main confirms with a 'settings' event
    const parts = key.split('.');
    let o = S.settings;
    for (let i = 0; i < parts.length - 1; i++) o = o[parts[i]];
    o[parts[parts.length - 1]] = value;
    applySettings();
    return mm.set(key, value);
  }

  let zoomTimer = null;
  function saveZoomSoon(ppm) {
    if (!S.map.key) return;
    S.settings.zoom[S.map.key] = ppm;
    clearTimeout(zoomTimer);
    const key = S.map.key;
    zoomTimer = setTimeout(() => mm.saveZoom(key, ppm), 500);
  }

  // ---- map + markers ----
  async function loadMap() {
    const seq = ++S.loadSeq;
    const key = S.map.key;
    $('map-name').textContent = key ? mapName(key) : 'No map';
    if (!key) { S.bundle = null; view.setMap(null); updateHint(); return; }
    const [bundle, quests] = await Promise.all([mm.getMap(key), mm.getQuests()]);
    if (seq !== S.loadSeq) return;
    S.bundle = bundle;
    S.quests = quests;
    S.pin = null;
    if (!bundle) { view.setMap(null); updateHint(); return; }
    $('map-name').textContent = bundle.name;
    view.setOptions(viewOptions());
    // in a raid the window opens at the chosen raid view; the zoom set by hand is for browsing
    view.setMap(bundle, raidHere() && raidSpan() > 0 ? null : S.settings.zoom[key]);
    view.setPlayer(playerHere(), playerHere() ? S.trail : [], S.live);
    rebuildItems();
    raidViewCheck();
    updateFriends();
    updateFloorPill();
    updateStatus();
    if (!$('panel-quests').hidden) renderQuests();
    if (!S.loaded) { S.loaded = true; mm.testReady(); }
  }

  function viewOptions() {
    const s = S.settings;
    return { follow: !!s.follow && !S.lookAway, rotate: !!s.rotate, style: s.style, show: s.show, marker: s.marker, placeZoom: s.placeZoom !== false, span: S.indoor ? indoorSpan() : raidSpan() };
  }

  // Quests on the map can be narrowed to one trader, or to those that pay trader standing.
  function questShown(task) {
    const f = S.settings.questFilter || {};
    if (f.trader && task.trader !== f.trader) return false;
    if (f.loyalty && !((task.repOwn || 0) > 0)) return false;
    return true;
  }

  // PMC spawn points matter while everybody is still near them: gone a few minutes into the raid.
  let spawnTimer = null;
  function spawnsShown() {
    if (S.settings.show.spawns === false) return false;
    const r = raidHere();
    const secs = +S.settings.spawnSeconds;
    if (!r || !r.startT || r.endT || !(secs > 0)) return true;
    const left = r.startT + secs * 1000 - Date.now();
    clearTimeout(spawnTimer);
    if (left > 0) spawnTimer = setTimeout(rebuildItems, left + 200);
    return left > 0;
  }

  function rebuildItems() {
    if (!S.bundle) return;
    const show = S.settings.show;
    const items = [];
    (S.bundle.def.labels || []).forEach((l, i) => {
      const hasH = l.top != null && l.bottom != null;
      items.push({
        id: 'pl:' + i, kind: 'place', x: l.x, z: l.z, label: l.text,
        y: hasH ? (l.top + l.bottom) / 2 : null, top: hasH ? l.top : null, bottom: hasH ? l.bottom : null, noFloor: !hasH,
      });
    });
    const raid = raidHere();
    const mine = raid && S.settings.myExits !== false;
    for (const e of S.bundle.extracts) {
      if (show[e.faction] === false) continue;
      if (mine) {
        if (raid.side === 'scav' && e.faction === 'pmc') continue;   // not for Scavs
        if (raid.side === 'pmc' && e.faction === 'scav') continue;   // not for PMCs
        if (e.faction !== 'scav' && raid.blocked.includes(e.id)) continue; // belongs to the other spawn side (a Scav exit can share the id)
        if (e.faction !== 'scav' && (raid.hidden || []).includes(e.id)) continue; // "not mine this raid"
      }
      const forMe = raid && (raid.side === 'scav' ? e.faction !== 'pmc' : e.faction !== 'scav'); // an id can be shared by a PMC and a Scav exit
      const pct = raid && raid.chance && e.faction !== 'scav' ? raid.chance[e.id] : null;
      const needs = raid && raid.needs && e.faction !== 'scav' ? raid.needs[e.id] : null;
      if (needs && show.exitsExtra === false) continue;
      if (mine && forMe && raid.numbers && Object.keys(raid.numbers).length && !raid.numbers[e.id] && show.exitsUnlisted !== true) continue; // not in the game's list
      const num = mine && raid.numbers && forMe ? raid.numbers[e.id] || 0 : 0; // EXFIL03 in the game's list -> 3
      const notes = [FACTION_NAMES[e.faction] || 'Exit'];
      if (num) notes.unshift('EXFIL' + String(num).padStart(2, '0') + ' in the game\'s list');
      if (needs) notes.push(NEEDS[needs] || needs);
      if (pct != null) notes.push('not open every raid (' + Math.round(pct) + ' in 100)');
      items.push({
        // in a PMC raid an exit for both PMCs and Scavs is simply one of mine; blue is kept for the real co-op ones
        id: 'ex:' + e.id, kind: 'extract', cls: (mine && raid.side === 'pmc' && e.faction === 'shared' && needs !== 'coop' ? 'pmc' : e.faction || 'pmc') + (needs || pct != null ? ' cond' : '') + (num ? ' num' : ''),
        x: e.x, y: e.y, z: e.z, top: e.top, bottom: e.bottom, short: shortExit(e.name), ex: num,
        label: num ? 'EX' + num : e.name, data: { title: e.name, sub: notes.join(' \u00b7 '), exit: e, needs, pct },
      });
    }
    if (show.transits !== false) {
      for (const t of S.bundle.transits) {
        items.push({
          id: 'tr:' + t.id, kind: 'transit', x: t.x, y: t.y, z: t.z, top: t.top, bottom: t.bottom,
          label: t.name, data: { title: t.name, sub: 'Transit' },
        });
      }
    }
    if (show.bosses !== false) {
      (S.bundle.bosses || []).forEach((b, i) => {
        items.push({
          id: 'boss:' + i, kind: 'boss', x: b.x, z: b.z, noFloor: true,
          data: { title: b.boss, sub: 'Can spawn here' + (b.chance != null ? ' \u00b7 on the map in about ' + Math.round(b.chance) + ' of 100 raids' : '') +
            (b.trigger ? ' \u00b7 only after something sets them off' : b.after ? ' \u00b7 from minute ' + Math.round(b.after / 60) : '') },
        });
      });
    }
    const pack = S.pack && S.pack.key === S.map.key ? S.pack : null;
    if (pack) {
      items.push({
        id: 'pack', kind: 'pack', x: pack.x, y: pack.y, z: pack.z, noFloor: true, label: 'Backpack', ring: pack.r,
        data: { title: 'Backpack', sub: 'Dropped ' + new Date(pack.t).toTimeString().slice(0, 5) + (pack.r > 1.5 ? ' \u00b7 within about ' + Math.round(pack.r) + ' m' : '') + (pack.pending ? ' \u00b7 place gets exact with the next screenshot' : '') },
      });
    }
    if (spawnsShown() && S.bundle.spawns && S.bundle.spawns.length) {
      const sides = new Set(S.bundle.spawns.map((s) => s.zone)).size;
      S.bundle.spawns.forEach((s, i) => {
        items.push({
          id: 'sp:' + i, kind: 'spawn', x: s.x, z: s.z, noFloor: true,
          data: { title: 'PMC spawn', sub: sides > 1 ? 'Players can start the raid here \u00b7 ' + s.zone + ' side' : 'Players can start the raid here' },
        });
      });
    }
    const active = new Set(S.quests.active);
    const done = new Set(S.quests.done);
    const checked = S.quests.checked || {};
    for (const task of S.quests.mapTasks) {
      if (!active.has(task.id) || !questShown(task)) continue;
      for (const obj of task.objectives) {
        if (done.has(obj.id)) continue;
        const seen = checked[obj.id] || [];
        obj.points.forEach((p, i) => {
          // a place that was probably dealt with stays on the map, faded and out of the way
          const faded = seen.includes(Math.round(p.x) + ':' + Math.round(p.z));
          items.push({
            id: 'q:' + task.id + ':' + obj.id + ':' + i, kind: 'quest', cls: (obj.optional ? 'optional' : '') + (faded ? ' checked' : ''),
            x: p.x, y: p.y, z: p.z, top: p.top, bottom: p.bottom, outline: p.outline, faded,
            label: task.name, glyph: faded ? '\u2713' : obj.anyOf && obj.points.length > 1 ? '?' : '',
            data: { task, obj },
          });
        });
      }
    }
    view.setItems(items);
    updateTarget();
    updateBadge();
  }

  function questItems() { return view.items.filter((it) => it.kind === 'quest' && !it.faded); }

  // The others in the group, on the map when they are in a raid on it.
  const FRIEND_COLOURS = ['#7dff6a', '#ffd84a', '#c58bff', '#ff9b4a', '#6ad1ff'];
  const CLOSE_M = 40;   // this near: the name is flagged, so nobody shoots at a friend
  function updateFriends() {
    const all = (S.friends || []).slice().sort((a, b) => String(a.id).localeCompare(String(b.id)));
    const p = playerHere();
    const now = Date.now();
    const here = [];
    all.forEach((f, i) => {
      if (!f.inRaid || f.x == null || f.map !== S.map.key || !S.bundle) return;
      const d = p ? Math.hypot(f.x - p.x, f.z - p.z) : null;
      here.push({
        id: f.id, x: f.x, y: f.y, z: f.z, yaw: f.yaw, vx: f.vx, vz: f.vz, at: f.at, r: f.r, colour: FRIEND_COLOURS[i % FRIEND_COLOURS.length],
        stale: now - f.seen > 12000, close: d != null && d <= CLOSE_M,
        label: f.name + (d != null ? ' ' + Math.round(d) + ' m' : ''),
      });
    });
    view.setFriends(here);
    const party = (S.status || {}).party;
    const el2 = $('st-friends');
    el2.textContent = party && party.on ? (all.length ? all.length + (all.length === 1 ? ' friend' : ' friends') : 'no friend online') : '';
    el2.title = all.map((f) => f.name + (f.inRaid ? (f.map === S.map.key ? ' \u2013 on this map' : ' \u2013 in another raid') : ' \u2013 not in a raid')).join('\n');
  }

  // This raid's exits, nearest first, in the corner of the map.
  function updateExitList() {
    const box = $('exit-list'), strip = $('exit-strip');
    const none = () => { box.hidden = true; strip.hidden = true; view.setAvoid(null); view.setInsetBottom(0); };
    const r = raidHere();
    // a hint says something is wrong: that comes first
    if (!inRaid() || S.settings.exitList === false || S.settings.myExits === false || !$('hint').hidden || !$('panel-quests').hidden || !$('panel-settings').hidden) return none();
    const p = playerHere();
    const rows = view.items.filter((it) => it.kind === 'extract').map((it) => ({ it, d: p ? dist2(it, p) : null, cond: !!(it.data.needs || it.data.pct != null) }));
    if (!rows.length || rows.some((row) => row.it.ex)) return none(); // with the game's numbers the arrows do it
    rows.sort((a, b) => (a.cond ? 1 : 0) - (b.cond ? 1 : 0) || (a.d == null ? 0 : a.d - b.d) || a.it.label.localeCompare(b.it.label));
    const tagOf = (row) => (row.it.data.needs ? NEEDS_SHORT[row.it.data.needs] : row.it.data.pct != null ? Math.round(row.it.data.pct) + '%' : '');
    box.textContent = '';
    const side = r.side === 'scav' ? 'Scav exits (the game picks yours)' : r.zones > 1 ? (r.zone ? r.zone + ' side' + (r.by === 'near' ? ', likely' : '') : 'side not known: all shown') : '';
    box.appendChild(el('div', 'x-head', 'Exits' + (side ? ' \u00b7 ' + side : '')));
    for (const row of rows.slice(0, 8)) {
      const line = el('div', row.it.cls);
      const tag = tagOf(row);
      line.append(el('span', 'x-name', row.it.label + (tag ? ' \u00b7 ' + tag : '')), el('span', 'x-dist', row.d == null ? '' : fmtDist(row.d)));
      box.appendChild(line);
    }
    box.hidden = false;
    strip.hidden = true;
    // The list may only take a corner. In a small window it would lie over the middle of the map and
    // over me: there the same goes into one thin line at the bottom.
    const b = box.getBoundingClientRect(), m = $('map').getBoundingClientRect();
    const cx = m.left + m.width / 2, cy = m.top + m.height / 2;
    const gap = Math.hypot(Math.max(b.left - cx, 0, cx - b.right), Math.max(b.top - cy, 0, cy - b.bottom));
    const share = (b.width * b.height) / Math.max(1, m.width * m.height);
    if (S.settings.exitBox === true && share <= 0.12 && gap >= 90) { // the box of text only when asked for: the line at the bottom otherwise
      // arrows on the window edge go around the list, not under it
      view.setInsetBottom(0);
      view.setAvoid({ x0: Math.round(b.left - m.left), y0: Math.round(b.top - m.top), x1: Math.round(b.right - m.left), y1: Math.round(b.bottom - m.top) });
      return;
    }
    box.hidden = true;
    view.setAvoid(null);
    strip.textContent = '';
    strip.hidden = false;
    const me = p ? view.screenOf(p.x, p.z) : null;
    for (const row of rows) {
      const cell = el('span', 'xs ' + row.it.cls);
      const to = me ? view.screenOf(row.it.x, row.it.z) : null;
      if (me && to) {
        // an arrow that points where the exit is on the map as it is shown now
        cell.insertAdjacentHTML('beforeend', '<svg viewBox="-9 -9 18 18" style="transform: rotate(' + ((Math.atan2(to.y - me.y, to.x - me.x) * 180) / Math.PI).toFixed(0) + 'deg)"><path d="M8.5 0 L-6 -6 L-2.5 0 L-6 6 Z"/></svg>');
      }
      cell.append(row.it.short || row.it.label, ' ');
      if (row.d != null) cell.appendChild(el('b', null, fmtDist(row.d)));
      strip.appendChild(cell);
      if (strip.scrollWidth > strip.clientWidth + 1) { strip.removeChild(cell); break; } // no room for more
    }
    view.setInsetBottom(16);
  }

  function updateTarget() {
    const all = questItems();
    let cand = all;
    if (S.pin) {
      const pinned = all.filter((it) => it.data.obj.id === S.pin);
      if (pinned.length) cand = pinned; else S.pin = null;
    }
    const p = playerHere();
    let target = null;
    if (p) {
      for (const it of cand) if (!target || dist2(it, p) < dist2(target, p)) target = it;
    } else if (S.pin) {
      target = cand[0] || null;
    }
    S.target = target;
    view.setTarget(target);
    const chip = $('target');
    const clockW = $('raid-clock').hidden ? 0 : $('raid-clock').offsetWidth + 4;
    if (!target) { chip.hidden = true; view.setTopCovers(0, clockW); view.setInsetTop(clockW ? 17 : 0); return; }
    chip.hidden = false;
    $('t-name').textContent = target.data.task.name;
    $('t-text').textContent = target.data.obj.text;
    let d = '';
    if (p) {
      d = fmtDist(dist2(target, p));
      const dy = (target.y || 0) - p.y;
      if (target.y != null && Math.abs(dy) >= 2.5) d += (dy > 0 ? ' \u25B2' : ' \u25BC') + Math.round(Math.abs(dy)) + ' m';
    }
    $('t-dist').textContent = d;
    view.setTopCovers(chip.offsetLeft + chip.offsetWidth + 4, clockW); // only what the line and the clock really cover hides a marker
    view.setInsetTop(chip.offsetTop + chip.offsetHeight + 2);
  }

  function setPin(objId) {
    S.pin = objId;
    updateTarget();
    if (!$('panel-quests').hidden) renderQuests();
  }

  function cycleTarget() {
    const p = playerHere();
    const best = new Map(); // objective id -> nearest distance
    for (const it of questItems()) {
      const d = p ? dist2(it, p) : 0;
      const id = it.data.obj.id;
      if (!best.has(id) || d < best.get(id)) best.set(id, d);
    }
    const ids = Array.from(best.keys()).sort((a, b) => best.get(a) - best.get(b));
    if (!ids.length) return;
    const cur = S.target ? ids.indexOf(S.target.data.obj.id) : -1;
    setPin(ids[(cur + 1) % ids.length]);
  }

  function updateBadge() {
    const active = new Set(S.quests.active);
    const n = S.quests.mapTasks.filter((t) => active.has(t.id)).length;
    const b = $('quest-count');
    b.hidden = n === 0;
    b.textContent = String(n);
    $('tab-map-n').textContent = n ? String(n) : '';
  }

  function updateFloorPill() {
    const btn = $('btn-floor');
    const has = !!(S.bundle && S.bundle.def.layers && S.bundle.def.layers.length);
    btn.hidden = !has;
    if (!has) return;
    $('floor-name').textContent = view.floorName(view.floor);
    btn.classList.toggle('on', view.floor >= 0);
    btn.title = view.floorAuto ? 'Floor (follows your height)' : 'Floor (chosen by hand)';
  }

  // The minimap takes the screenshots itself: nothing to ask of the player.
  const shotErrors = {
    missing: 'Control.ini not found. Save your controls in Tarkov.',
    invalid: 'Cannot parse Control.ini. Save your controls again in Tarkov.',
    unreadable: 'Cannot read Tarkov Control.ini. Check file access.',
    'no key': 'Bind Screenshot to one keyboard key in Tarkov.',
    failed: 'Could not run the screenshot helper.',
    key: 'Could not press the screenshot key.',
    unconfirmed: 'No position received. Check the Screenshots folder and take one manual screenshot in raid to resume.',
  };
  function autoShots() {
    const a = (S.status || {}).autoShot;
    return !!(a && a.on && !shotErrors[a.state]);
  }

  // ---- status line, hints ----
  function updateStatus() {
    const st = S.status || {};
    $('st-mode').textContent = MODE_NAMES[st.mode] || st.mode || '';
    const p = playerHere();
    const r = raidHere();
    $('st-exits').textContent = exitsText();
    const choice = sideChoice();
    $('st-exits').classList.toggle('click', choice);
    $('st-exits').classList.toggle('likely', !!(choice && (r.by === 'near' || !r.zone)));
    $('st-exits').title = !choice ? ''
      : (r.by === 'near' ? 'You did not start at a spawn point I know: this is the side of the nearest ones.\n'
        : !r.zone && r.by !== 'user' ? 'Could not tell which side you started on, so every PMC exit is shown.\n' : '') +
        'Click to switch side' + (hotkey('side') ? ' (' + hotkey('side') + ')' : '') + ', or right-click an exit you do not have. What you choose is remembered for this spawn place.';
    $('status').title = p ? 'X ' + p.x.toFixed(0) + '  Y ' + p.y.toFixed(0) + '  Z ' + p.z.toFixed(0) + (p.r > 0 ? '  (estimated, within about ' + Math.round(p.r) + ' m)' : '') : '';
    updateAge();
    updateHint();
    updateExitList();
  }

  function updateAge() {
    const p = playerHere();
    const a = $('st-age');
    if (!p) { a.textContent = ''; a.className = 'st-age'; return; }
    const sec = Math.max(0, Math.round((Date.now() - p.t) / 1000));
    a.textContent = sec < 60 ? sec + 's ago' : sec < 3600 ? Math.floor(sec / 60) + 'm ago' : Math.floor(sec / 3600) + 'h ago';
    a.className = 'st-age ' + (sec < 45 ? 'fresh' : sec < 180 ? 'old' : 'stale');
  }

  function updateHint() {
    const h = $('hint');
    const st = S.status || {};
    let text = '', bad = false;
    if (st.data && !st.data.has) {
      if (st.data.error && !st.data.loading) { text = 'Could not download map data. Check your connection, then Settings \u203a Update now.'; bad = true; }
      else text = 'Downloading map data\u2026';
    } else if (st.ready === false) {
      text = 'Reading game logs\u2026';
    } else if (st.paths && st.paths.logsOk === false) {
      text = 'Game folder not found: choose its Logs folder under Settings \u203a Game logs (<game folder>\\Logs)'; bad = true;
    } else if (st.paths && !st.paths.screensOk) {
      text = 'No Screenshots folder yet: take one screenshot in the game (the game makes the folder then), or set it in Settings'; bad = true;
    } else if (S.bundle && S.map.detectedKey && S.map.key !== S.map.detectedKey) {
      text = 'Browsing ' + S.bundle.name + '. Your position shows on ' + mapName(S.map.detectedKey) + '.';
    } else if (st.autoShot && st.autoShot.on && shotErrors[st.autoShot.state]) {
      text = shotErrors[st.autoShot.state];
      bad = true;
    } else if (autoShots()) {
      text = ''; // the first screenshot is taken as soon as the raid starts, the rest follow by themselves
    } else if (S.bundle && !playerHere()) {
      const r = raidHere();
      text = r && r.zones > 1 && !r.zone && !r.transit && r.side !== 'scav' && S.settings.myExits !== false
        ? 'Take a screenshot right after you spawn: shows where you are and keeps only your exits'
        : 'Take a screenshot in raid to show where you are';
    } else if (S.bundle && st.facing && st.facing.on && st.facing.helper === 'listening' && !st.facing.calibrated) {
      text = 'Live facing: turn a quarter turn, then take a second screenshot';
    }
    h.textContent = text;
    h.hidden = !text;
    h.classList.toggle('bad', bad);
  }

  // ---- tooltip ----
  function showTip(item, e) {
    const tip = $('tip');
    if (!item || !item.data || !e) { tip.hidden = true; return; }
    tip.textContent = '';
    let title, sub;
    if (item.kind === 'quest') {
      title = item.data.task.name;
      sub = item.data.obj.text;
      const p = playerHere();
      if (p) sub += ' \u00b7 ' + fmtDist(dist2(item, p));
    } else {
      title = item.data.title; sub = item.data.sub;
    }
    tip.append(el('b', null, title), el('span', null, sub));
    if (item.kind === 'quest') tip.append(el('span', null, item.faded ? 'Probably done already \u00b7 Right-click: done' : 'Click: set as destination \u00b7 Right-click: done'));
    else if (item.kind === 'extract' && inRaid() && item.cls.indexOf('scav') < 0) tip.append(el('span', null, 'Right-click: I do not have this exit'));
    else if (item.kind === 'pack') tip.append(el('span', null, 'Right-click: remove'));
    tip.hidden = false;
    const app = $('app').getBoundingClientRect();
    const r = tip.getBoundingClientRect();
    let x = e.clientX + 12, y = e.clientY + 14;
    if (x + r.width > app.width - 4) x = Math.max(4, e.clientX - r.width - 10);
    if (y + r.height > app.height - 4) y = Math.max(4, e.clientY - r.height - 10);
    tip.style.left = x + 'px';
    tip.style.top = y + 'px';
  }

  // ---- menus ----
  function openMenu(anchor, entries) {
    const menu = $('menu');
    if (!menu.hidden && menu.dataset.for === anchor.id) { closeMenu(); return; }
    menu.textContent = '';
    menu.dataset.for = anchor.id;
    for (const en of entries) {
      if (en === '-') { menu.appendChild(el('hr')); continue; }
      const b = el('button', en.on ? 'on' : '');
      b.appendChild(el('span', null, en.label));
      if (en.note) b.appendChild(el('small', null, en.note));
      b.addEventListener('click', () => { closeMenu(); en.run(); });
      menu.appendChild(b);
    }
    menu.hidden = false;
    const a = anchor.getBoundingClientRect();
    const w = menu.getBoundingClientRect().width;
    const h = menu.getBoundingClientRect().height;
    menu.style.left = Math.max(4, Math.min(a.left, window.innerWidth - w - 4)) + 'px';
    // open downwards from the bar, upwards from the floor button at the bottom of the map
    menu.style.top = (a.bottom + 3 + h <= window.innerHeight - 4 ? a.bottom + 3 : Math.max(4, a.top - h - 3)) + 'px';
  }
  function closeMenu() { $('menu').hidden = true; $('menu').dataset.for = ''; }

  function mapMenu() {
    const entries = [{
      label: 'Follow the game', note: S.map.detectedKey ? mapName(S.map.detectedKey) : 'no raid yet', on: S.map.auto,
      run: () => mm.selectMap(null),
    }, '-'];
    for (const m of S.maps) {
      entries.push({ label: m.name, on: !S.map.auto && m.key === S.map.key, run: () => mm.selectMap(m.key) });
    }
    openMenu($('btn-map'), entries);
  }

  function floorMenu() {
    if (!S.bundle) return;
    const entries = [{ label: 'Follow my height', on: view.floorAuto, run: () => view.setFloor(-1, true) }, '-'];
    entries.push({ label: view.floorName(-1), on: !view.floorAuto && view.floor === -1, run: () => view.setFloor(-1, false) });
    S.bundle.def.layers.forEach((l, i) => {
      entries.push({ label: l.name, on: !view.floorAuto && view.floor === i, run: () => view.setFloor(i, false) });
    });
    openMenu($('btn-floor'), entries);
  }

  // ---- panels ----
  function openPanel(id) {
    closeMenu();
    for (const pid of ['panel-quests', 'panel-settings']) $(pid).hidden = pid !== id || !$(pid).hidden;
    $('btn-quests').classList.toggle('on', !$('panel-quests').hidden);
    $('btn-settings').classList.toggle('on', !$('panel-settings').hidden);
    if (!$('panel-quests').hidden) renderQuests();
    if (!$('panel-settings').hidden) syncSettings();
  }
  function closePanels() {
    $('panel-quests').hidden = true; $('panel-settings').hidden = true;
    $('btn-quests').classList.remove('on'); $('btn-settings').classList.remove('on');
  }

  function setTab(tab) {
    S.tab = tab;
    document.querySelectorAll('#panel-quests .tab').forEach((b) => b.classList.toggle('on', b.dataset.tab === tab));
    $('q-map').hidden = tab !== 'map';
    $('q-all').hidden = tab !== 'all';
    $('q-plan').hidden = tab !== 'plan';
    $('q-exits').hidden = tab !== 'exits';
    renderQuests();
  }

  // The game's own numbers for this map's exits. The game writes its exit list to no file, so the
  // numbers are typed in once, from the list the game shows (O twice in a raid).
  function renderExits() {
    const box = $('q-exits');
    box.textContent = '';
    const r = raidHere();
    if (!S.bundle || !r) {
      box.appendChild(el('p', 'note', 'Exit numbers can be set for the map you are on. Start or load a raid first.'));
      return;
    }
    const exits = S.bundle.extracts.filter((e) => (r.side === 'scav' ? e.faction !== 'pmc' : e.faction !== 'scav'));
    const er = (S.status && S.status.exitRead) || {};
    const keyText = er.key ? (er.double ? er.key + ' twice' : er.key) : 'the game\'s "time and exits" key (O twice by default)';
    box.appendChild(el('p', 'note', 'The minimap shows your exits as EX1, EX2, \u2026 with the numbers of the game\'s own list (EXFIL01, EXFIL02, \u2026).'));
    box.appendChild(el('p', 'note', !er.on ? 'Reading the list from a screenshot is switched off (Settings > Map).'
      : 'In a raid press ' + keyText + '. ' + (er.shots && er.key ? 'The minimap then asks the game for one screenshot and reads the list from that picture file.'
        : 'Then press your screenshot key while the list is up; the minimap reads the list from that picture file.') +
        ' It reads the file the game saved, never the screen.'));
    box.appendChild(el('p', 'note ' + (r.listed ? 'good' : ''), r.listed ? 'Read from the game in this raid.'
      : Object.keys(r.numbers || {}).length ? 'These numbers are from an earlier raid on this map' + (r.zones > 1 && r.zone ? ' (' + r.zone + ' side)' : '') + ', or came with the minimap. Read the list again to be sure.'
        : 'No numbers for this map yet.'));
    if (er.last && er.last.text) box.appendChild(el('p', 'note', 'Last try: ' + er.last.text));
    if (r.side === 'scav') { box.appendChild(el('p', 'note', 'A Scav gets a different set of exits every raid, so nothing is kept for the next raid and nothing can be typed in.')); return; }
    box.appendChild(el('p', 'note', 'By hand, if needed: give each exit the number the game shows and leave the ones it does not list at "\u2013". Once a map has numbers, exits without one are not drawn (Settings has a switch for them).' +
      (r.zones > 1 ? ' These are for ' + (r.zone ? 'the ' + r.zone + ' side.' : 'every side (the spawn side is not known in this raid).') : '')));
    const nums = r.numbers || {};
    const max = Math.max(exits.length, 8);
    for (const e of exits.slice().sort((a, b) => (nums[a.id] || 99) - (nums[b.id] || 99) || a.name.localeCompare(b.name))) {
      const row = el('label', 'row');
      const needs = (r.needs || {})[e.id];
      row.appendChild(el('span', null, e.name + (needs ? ' \u00b7 ' + (NEEDS_SHORT[needs] || needs) : '')));
      const sel = el('select');
      for (let n = 0; n <= max; n++) {
        const o = el('option', null, n ? 'EXFIL' + String(n).padStart(2, '0') : '\u2013');
        o.value = String(n);
        sel.appendChild(o);
      }
      sel.value = String(nums[e.id] || 0);
      sel.addEventListener('change', () => mm.exitNumber(e.id, +sel.value));
      row.appendChild(sel);
      box.appendChild(row);
    }
  }
  function renderQuests() {
    updateBadge();
    if (S.tab === 'map') renderMapQuests(); else if (S.tab === 'plan') renderPlan(); else if (S.tab === 'exits') renderExits(); else renderAllQuests();
  }

  const fmtRep = (v) => '+' + (Math.round(v * 100) / 100).toFixed(2);

  // Before a raid: which map pays best for the quests that are open, best first.
  async function renderPlan() {
    const box = $('q-plan');
    S.plan = await mm.getPlan();
    if (S.tab !== 'plan') return;
    box.textContent = '';
    const plan = S.plan || [];
    if (!plan.length) {
      box.appendChild(el('div', 'empty', 'No open quest has something to do on a map right now. Quests you accept in game appear here on their own.'));
      return;
    }
    const note = el('p', 'note', 'Maps ranked by what your open quests on them pay in trader standing (loyalty), then experience. Click a map for its quests.');
    box.appendChild(note);
    for (const m of plan) {
      const row = el('div', 'plan-row');
      row.append(el('span', 'tier ' + m.tier, m.tier), el('span', 'p-map', m.name || mapName(m.key)));
      const num = el('span', 'p-num');
      num.append(m.tasks.length + (m.tasks.length === 1 ? ' quest' : ' quests'));
      if (m.rep > 0) num.append(' \u00b7 ', el('b', null, fmtRep(m.rep)));
      if (m.xp) num.append(' \u00b7 ' + Math.round(m.xp / 1000) + 'k xp');
      row.appendChild(num);
      row.title = 'Click: show the quests. Double-click: open this map.';
      row.addEventListener('click', () => { S.planOpen = S.planOpen === m.key ? null : m.key; renderPlan(); });
      row.addEventListener('dblclick', () => { mm.selectMap(m.key); setTab('map'); });
      box.appendChild(row);
      if (S.planOpen !== m.key) continue;
      const list = el('div', 'plan-tasks');
      for (const t of m.tasks) {
        const line = el('div');
        line.append(el('span', 't-name', t.name), el('span', 't-meta', [t.trader, (t.repOwn || t.rep) > 0 ? fmtRep(t.repOwn || t.rep) : '', t.xp ? Math.round(t.xp / 1000) + 'k xp' : '', t.open + ' to do here'].filter(Boolean).join(' \u00b7 ')));
        list.appendChild(line);
      }
      box.appendChild(list);
    }
  }

  function renderMapQuests() {
    const box = $('q-map');
    const keep = box.scrollTop;
    box.textContent = '';
    const active = new Set(S.quests.active), done = new Set(S.quests.done), completed = new Set(S.quests.completed);
    const p = playerHere();
    // quests with a place to go first (nearest first once the position is known), "anywhere" ones last
    const nearest = (t) => {
      let best = Infinity;
      for (const o of t.objectives) {
        if (done.has(o.id)) continue;
        for (const q of o.points) best = Math.min(best, p ? dist2(q, p) : 0);
      }
      return best;
    };
    const all = S.quests.mapTasks.filter((t) => active.has(t.id));
    // narrow the quests shown (here and on the map) to one trader, or to those that pay standing
    const traders = Array.from(new Set(all.map((t) => t.trader).filter(Boolean))).sort();
    const flt = S.settings.questFilter || {};
    if (traders.length > 1 || flt.trader || flt.loyalty) {
      const bar = el('div', 'q-filter');
      const sel = el('select');
      const any = el('option', null, 'All traders'); any.value = '';
      sel.appendChild(any);
      for (const tr of traders.concat(flt.trader && !traders.includes(flt.trader) ? [flt.trader] : [])) { const o = el('option', null, tr); o.value = tr; sel.appendChild(o); }
      sel.value = flt.trader || '';
      sel.addEventListener('change', () => { setSetting('questFilter.trader', sel.value); rebuildItems(); renderMapQuests(); });
      const chip = el('label', 'chip');
      const cb = el('input'); cb.type = 'checkbox'; cb.checked = !!flt.loyalty;
      cb.addEventListener('change', () => { setSetting('questFilter.loyalty', cb.checked); rebuildItems(); renderMapQuests(); });
      chip.append(cb, el('span', null, 'Pays loyalty'));
      chip.title = 'Only quests that raise your standing with their trader';
      bar.append(sel, chip);
      box.appendChild(bar);
    }
    const mine = all.filter(questShown)
      .map((t) => ({ t, d: nearest(t) }))
      .sort((a, b) => a.d - b.d || a.t.name.localeCompare(b.t.name))
      .map((x) => x.t);
    const others = S.quests.mapTasks.filter((t) => !active.has(t.id) && !completed.has(t.id));
    const name = S.bundle ? S.bundle.name : 'this map';

    if (!mine.length) {
      const e = el('div', 'empty');
      e.append('No active quests with something to do on ', el('b', null, name), '.');
      e.appendChild(el('br'));
      e.append('Quests you accept in game appear here on their own. You can also tick them below or under All quests.');
      box.appendChild(e);
    }
    for (const task of mine) {
      const card = el('div', 'q-card');
      const head = el('div', 'q-head');
      head.append(el('span', 'q-name', task.name), el('span', 'q-trader', task.trader));
      if ((task.repOwn || 0) > 0) {
        const r = el('span', 'q-rep', fmtRep(task.repOwn));
        r.title = 'Standing with ' + task.trader + ' for finishing this quest';
        head.appendChild(r);
      }
      if (task.wiki) {
        const w = el('button', 'q-link', 'wiki');
        w.title = 'Open the wiki page in your browser';
        w.addEventListener('click', () => mm.open(task.wiki));
        head.appendChild(w);
      }
      const x = el('button', 'q-x', '\u00d7');
      x.title = 'Stop showing this quest';
      x.addEventListener('click', () => mm.questActive(task.id, false));
      head.appendChild(x);
      card.appendChild(head);
      for (const obj of task.objectives) {
        const how = (S.quests.auto || {})[obj.id];
        const maybe = !done.has(obj.id) && ((S.quests.checked || {})[obj.id] || []).length > 0;
        const row = el('div', 'q-obj' + (done.has(obj.id) ? ' done' : '') + (maybe ? ' checked' : '') + (obj.optional ? ' optional' : '') + (S.pin === obj.id ? ' pinned' : ''));
        const cb = el('input');
        cb.type = 'checkbox';
        cb.checked = done.has(obj.id);
        cb.title = 'Done';
        cb.addEventListener('change', () => mm.objectiveDone(obj.id, cb.checked));
        const text = el('button', 'o-text', obj.text);
        let meta = '';
        if (!obj.points.length) {
          text.disabled = true;
          meta = 'anywhere';
        } else {
          text.title = 'Set as destination';
          text.addEventListener('click', () => {
            S.pin = obj.id;
            updateTarget();
            if (!playerHere() && S.target) { view.centerOnGame(S.target.x, S.target.z); }
            closePanels();
          });
          if (p) meta = fmtDist(Math.min.apply(null, obj.points.map((q) => dist2(q, p))));
          else meta = obj.points.length + (obj.anyOf ? ' possible' : obj.points.length === 1 ? ' place' : ' places');
        }
        row.append(cb, text);
        if (how || maybe) {
          const tag = el('span', 'o-auto', how ? 'auto' : 'probably');
          tag.title = how ? 'Ticked by the minimap: ' + (HOW[how] || how) + '. Untick to bring it back.' : 'You were at ' + (obj.points.length > 1 ? 'one of its places' : 'its place') + ', but that does not prove it. Tick it if it is done.';
          row.appendChild(tag);
        }
        row.append(el('span', 'o-meta', meta));
        card.appendChild(row);
      }
      box.appendChild(card);
    }

    if (others.length) {
      const sub = el('div', 'q-sub');
      sub.appendChild(el('span', null, 'Other quests on ' + name + ' (' + others.length + ')'));
      const tg = el('button', 'btn', S.showOthers ? 'Hide' : 'Show');
      tg.addEventListener('click', () => { S.showOthers = !S.showOthers; renderMapQuests(); });
      sub.appendChild(tg);
      box.appendChild(sub);
      if (S.showOthers) {
        others.sort((a, b) => a.name.localeCompare(b.name));
        for (const t of others) box.appendChild(questRow({ id: t.id, name: t.name, trader: t.trader, level: t.level }, false, false, 'Lv ' + (t.level || 1)));
      }
    }
    box.scrollTop = keep;
  }

  function questRow(q, isActive, isCompleted, meta) {
    const row = el('label', 'q-row' + (isActive ? ' active' : '') + (isCompleted ? ' completed' : ''));
    const cb = el('input');
    cb.type = 'checkbox';
    cb.checked = isActive;
    cb.addEventListener('change', () => mm.questActive(q.id, cb.checked));
    row.append(cb, el('span', 'r-name', q.name), el('span', 'r-meta', [q.trader, meta].filter(Boolean).join(' \u00b7 ')));
    return row;
  }

  async function renderAllQuests() {
    const box = $('q-list');
    if (!S.index) {
      box.textContent = '';
      box.appendChild(el('div', 'empty', 'Loading quests\u2026'));
      S.index = await mm.getQuestIndex();
      if (S.tab !== 'all') return;
    }
    const keep = $('q-all').scrollTop;
    const active = new Set(S.quests.active), completed = new Set(S.quests.completed);
    const text = $('q-search').value.trim().toLowerCase();
    const onlyActive = $('q-only-active').checked, onlyMap = $('q-only-map').checked;
    const rows = S.index.filter((q) => {
      if (onlyActive && !active.has(q.id)) return false;
      if (onlyMap && !q.maps.includes(S.map.key)) return false;
      if (text && !(q.name.toLowerCase().includes(text) || (q.trader || '').toLowerCase().includes(text))) return false;
      return true;
    });
    const rank = (q) => (active.has(q.id) ? 0 : completed.has(q.id) ? 2 : 1);
    rows.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
    box.textContent = '';
    if (!rows.length) { box.appendChild(el('div', 'empty', 'No quests match.')); return; }
    const frag = document.createDocumentFragment();
    for (const q of rows) {
      const where = q.maps.length === 1 ? mapName(q.maps[0]) : q.maps.length > 1 ? q.maps.length + ' maps' : '';
      frag.appendChild(questRow(q, active.has(q.id), completed.has(q.id), completed.has(q.id) && !active.has(q.id) ? 'completed' : where));
    }
    box.appendChild(frag);
    $('q-all').scrollTop = keep;
  }

  // ---- settings panel ----
  function syncSettings() {
    const s = S.settings, st = S.status || {};
    $('s-opacity').value = Math.round(s.opacity * 100);
    $('s-opacity-out').textContent = Math.round(s.opacity * 100) + '%';
    document.querySelectorAll('#s-body [data-set]').forEach((c) => {
      const v = c.dataset.set.split('.').reduce((o, k) => (o == null ? o : o[k]), s);
      if (c.type === 'checkbox') c.checked = v !== false && !!v; else c.value = v;
    });
    $('s-automap').checked = !!S.map.auto;
    const lockKey = hotkey('lock');
    $('s-lock-note').textContent = lockKey
      ? 'While locked the minimap ignores the mouse. Unlock with ' + lockKey + ' or from the tray icon.'
      : 'While locked the minimap ignores the mouse. Unlock from the tray icon (the lock hotkey is not set).';
    const auto = $('s-mode').querySelector('option[value=auto]');
    auto.textContent = 'Auto (' + (MODE_NAMES[st.detectedMode] || st.detectedMode || '?') + ')';
    if (st.paths) {
      $('s-screens').textContent = st.paths.screens || 'Not set';
      setState($('s-screens-state'), st.paths.screensOk, st.paths.screensOk ? 'Watching for new screenshots' : 'Folder not found');
      $('s-logs').textContent = st.paths.logs || 'Game folder not found';
      setState($('s-logs-state'), st.paths.logsOk, st.paths.logsOk ? st.logFolders + ' game sessions read' : 'Folder not found');
    }
    document.querySelectorAll('#s-body .hk').forEach((inp) => {
      const name = inp.dataset.hk;
      if (document.activeElement !== inp) inp.value = s.hotkeys[name] || 'Off';
      const state = st.hotkeys ? st.hotkeys[name] : 'ok';
      inp.classList.toggle('failed', state === 'failed');
      inp.classList.toggle('off', !s.hotkeys[name]);
      inp.title = state === 'failed' ? 'Windows refused this combination (another program uses it)' : '';
    });
    if (st.facing) {
      const f = st.facing;
      const text = !f.on ? 'Off'
        : f.helper === 'failed' ? 'The mouse helper could not start'
        : f.helper !== 'listening' ? 'Starting\u2026'
        : f.calibrated ? 'Measured: the arrow turns with your mouse' : 'Waiting for two screenshots with a turn in between';
      setState($('s-facing-state'), !f.on ? null : f.helper === 'failed' ? false : f.calibrated ? true : null, text);
      $('s-facing-reset').disabled = !f.on || !f.calibrated;
    }
    if (st.motion) {
      const sp = st.motion.speeds || {};
      const f = (v) => (v ? v.toFixed(1) + ' m/s' : 'not measured yet');
      const d = { walk: 3.0, sprint: 6.5 }; // what is used until then
      const c = st.motion.check;
      const ring = st.motion.ring > 0 && Math.abs(st.motion.ring - 1) > 0.02 ? ' \u00b7 ring at ' + Math.round(100 * st.motion.ring) + '% of the cautious size, from recent checks' : '';
      setState($('s-motion-state'), null, !st.motion.on ? 'Off' : 'Running: ' + (sp.walk ? f(sp.walk) : d.walk.toFixed(1) + ' m/s (assumed)') + ' \u00b7 sprinting: ' + (sp.sprint ? f(sp.sprint) : d.sprint.toFixed(1) + ' m/s (assumed)') +
        (c ? ' \u00b7 last check: ' + Math.round(c.off) + ' m off after ' + Math.round(c.moved) + ' m' : '') + ring);
    }
    if (st.corrections) {
      // every big correction is kept with when and why (also in accuracy.jsonl)
      const WHY = {
        'sprint-off': 'the keys said sprinting but the view turned as if you were not (out of breath or held up)',
        'sprint-on': 'the view turned at half speed, as when sprinting, though the keys did not show it',
        aim: 'the view turned slowly, as when aiming, though the keys did not show it',
        'aim-off': 'the keys said aiming but the view turned as if you were not',
        timing: 'you were turning fast while the picture was taken',
        gap: 'too long without a screenshot',
        direction: 'the facing was off, so the steps went the wrong way',
        slower: 'you covered less ground than the keys said (something in the way, aiming or out of breath)',
        faster: 'you covered more ground than the keys said',
        unknown: 'cause not found',
      };
      const b = st.corrections.last, causes = st.corrections.causes || {};
      const checks = st.corrections.checks + (st.corrections.checks === 1 ? ' check' : ' checks');
      let text = st.corrections.checks ? 'No big correction in ' + checks : 'Big corrections are listed here with their cause';
      if (b) {
        const parts = [];
        if (b.why) parts.push('facing ' + Math.round(Math.abs(b.facingOff)) + '\u00b0 off: ' + (WHY[b.why] || b.why));
        if (b.whyPos) parts.push('position ' + Math.round(b.off) + ' m off: ' + (WHY[b.whyPos] || b.whyPos));
        const n = Object.values(causes).reduce((a, v) => a + v, 0);
        text = 'Last big correction ' + new Date(b.t).toTimeString().slice(0, 5) + ' \u2013 ' + parts.join('; ') + ' \u00b7 ' + n + ' in ' + checks;
      }
      setState($('s-why-state'), null, text);
      $('s-why-state').title = Object.keys(causes).sort((x, y) => causes[y] - causes[x])
        .map((k) => causes[k] + ' \u00d7 ' + k.split(':')[0] + ': ' + (WHY[k.split(':')[1]] || k)).join('\n');
    }
    if (st.party) {
      const pt = st.party;
      $('s-party-off').hidden = !!pt.on;
      $('s-party-on').hidden = !pt.on;
      $('s-party-show').textContent = pt.code || '';
      if (document.activeElement !== $('s-party-name')) $('s-party-name').value = (s.party && s.party.name) || '';
      const n = (S.friends || []).length;
      setState($('s-party-state'), pt.on ? (pt.open > 0 ? true : null) : null,
        !pt.on ? (pt.available === false ? 'Not available in this build' : 'Not in a group')
          : pt.open > 0 ? 'Connected (' + pt.open + ' of ' + pt.relays + ' relays' + (pt.delay != null ? ', ' + pt.delay + ' ms' : '') + ') \u00b7 ' + (n ? n + (n === 1 ? ' friend online: ' : ' friends online: ') + S.friends.map((f) => f.name).join(', ') : 'nobody else online yet') +
            (pt.clock ? ' \u00b7 a friend\'s PC clock is far off: their position is not shown' : '')
          : 'Connecting\u2026');
    }
    if (st.pack) {
      setState($('s-pack-state'), null, !st.pack.on ? 'Off' : !st.pack.key ? 'The game\'s "drop backpack" key must be one plain key'
        : st.facing && st.facing.helper !== 'listening' ? 'Starting\u2026'
        : 'Listening for ' + st.pack.key + (st.pack.double ? ' pressed twice' : '') + ' while you are in a raid');
    }
    if (st.autoShot) {
      $('s-controls-path').textContent = 'Control.ini' + (st.customControls ? ' (custom)' : '');
      $('s-controls-path').title = st.controlsPath || '';
      const a = st.autoShot;
      const why = { waiting: 'Ready for a raid', pressing: 'Waiting for a screenshot', confirmed: 'Position received',
        front: 'Paused: the game is not in front', pointer: 'Paused: inventory or menu open', firing: 'Paused: firing' };
      setState($('s-auto-state'), a.on && shotErrors[a.state] ? false : null,
        !a.on ? 'Off' : (a.key ? a.key + ' - ' : '') + (shotErrors[a.state] || why[a.state] || a.state) + (a.taken ? ' \u00b7 ' + a.taken + ' taken' : ''));
    }
    if (st.data) {
      let text = 'Not downloaded yet';
      if (st.data.loading) text = 'Updating\u2026';
      else if (st.data.error && !st.data.has) text = 'Download failed';
      else if (st.data.fetchedAt) text = 'Updated ' + ago(st.data.fetchedAt) + (st.data.error ? ' (last try failed)' : '');
      setState($('s-data-state'), st.data.has && !st.data.error ? null : false, text);
      $('s-storage').textContent = st.storage || '';
      $('s-refresh').disabled = !!st.data.loading;
    }
  }
  function setState(node, ok, text) {
    node.textContent = text;
    node.className = 'state' + (ok === true ? ' ok' : ok === false ? ' bad' : '');
  }
  function ago(t) {
    const m = Math.round((Date.now() - t) / 60000);
    return m < 1 ? 'just now' : m < 60 ? m + ' min ago' : m < 48 * 60 ? Math.round(m / 60) + ' h ago' : Math.round(m / 1440) + ' days ago';
  }

  const CODE_KEYS = {
    ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right', Space: 'Space', Tab: 'Tab',
    Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown', Insert: 'Insert',
    Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Semicolon: ';', Quote: "'", Comma: ',', Period: '.',
    Slash: '/', Backslash: '\\', Backquote: '`',
    NumpadAdd: 'numadd', NumpadSubtract: 'numsub', NumpadMultiply: 'nummult', NumpadDivide: 'numdiv', NumpadDecimal: 'numdec',
  };
  function accelFromEvent(e) {
    let key = null;
    const c = e.code;
    if (/^Key[A-Z]$/.test(c)) key = c.slice(3);
    else if (/^Digit\d$/.test(c)) key = c.slice(5);
    else if (/^Numpad\d$/.test(c)) key = 'num' + c.slice(6);
    else if (/^F\d{1,2}$/.test(c)) key = c;
    else if (CODE_KEYS[c]) key = CODE_KEYS[c];
    if (!key) return null;
    const mods = [];
    if (e.ctrlKey) mods.push('Ctrl');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    const standalone = /^F\d{1,2}$/.test(key) || /^num/.test(key);
    if (!mods.length && !standalone) return null; // a bare letter would be taken away from every program
    return mods.concat(key).join('+');
  }

  function bindSettings() {
    $('s-opacity').addEventListener('input', (e) => setSetting('opacity', +e.target.value / 100).then(() => {
      $('s-opacity-out').textContent = e.target.value + '%';
    }));
    document.querySelectorAll('#s-body [data-set]').forEach((c) => {
      c.addEventListener('change', () => setSetting(c.dataset.set, c.type === 'checkbox' ? c.checked : c.value));
    });
    $('s-automap').addEventListener('change', (e) => mm.selectMap(e.target.checked ? null : S.map.key));
    $('s-lock').addEventListener('click', () => { closePanels(); mm.windowAction('lock'); });
    document.querySelectorAll('#s-body [data-dir]').forEach((b) => b.addEventListener('click', async () => {
      const result = await mm.chooseDir(b.dataset.dir);
      if (result === false) toast('Choose a folder containing a readable Tarkov Control.ini', 6000);
    }));
    $('s-rescan').addEventListener('click', async (e) => {
      e.target.disabled = true;
      const sum = await mm.rescanLogs();
      e.target.disabled = false;
      const cur = sum && S.status ? sum[S.status.mode] : null;
      toast(cur ? 'Logs read again: ' + cur.active + ' quests in progress, ' + cur.completed + ' completed' : 'Logs read again');
    });
    $('s-facing-reset').addEventListener('click', async () => {
      await mm.facingReset();
      toast(autoShots() ? 'Measuring your turning again from the next screenshots' : 'Take two screenshots a few seconds apart with a quarter turn in between');
    });
    $('s-refresh').addEventListener('click', async () => {
      const ok = await mm.refreshData();
      toast(ok ? 'Map and quest data updated' : 'Update failed. Check your connection.');
    });
    const lang = $('s-lang');
    for (const [code, name] of LANGS) { const o = el('option', null, name); o.value = code; lang.appendChild(o); }
    document.querySelectorAll('#s-body .hk').forEach((inp) => {
      inp.readOnly = true;
      inp.addEventListener('focus', () => { inp.value = 'Press keys\u2026'; });
      inp.addEventListener('blur', () => syncSettings());
      inp.addEventListener('keydown', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (e.key === 'Escape') { inp.blur(); return; }
        if (e.key === 'Backspace' || e.key === 'Delete') { setSetting('hotkeys.' + inp.dataset.hk, ''); inp.blur(); return; }
        const accel = accelFromEvent(e);
        if (accel) { setSetting('hotkeys.' + inp.dataset.hk, accel); inp.blur(); }
      });
    });
  }

  function applySettings() {
    const s = S.settings;
    $('app').classList.toggle('locked', !!s.locked);
    $('app').classList.toggle('compact', s.compact !== false);
    $('lock-badge').hidden = !s.locked;
    $('lock-key').textContent = hotkey('lock') || 'tray icon';
    $('btn-follow').classList.toggle('on', !!s.follow);
    $('btn-rotate').classList.toggle('on', !!s.rotate);
    $('btn-lock').title = 'Lock: mouse clicks pass through to the game' + (hotkey('lock') ? ' (' + hotkey('lock') + ' unlocks)' : '');
    $('btn-hide').title = 'Hide the minimap' + (hotkey('toggle') ? ' (' + hotkey('toggle') + ' shows it again)' : ' (click the tray icon to show it again)');
    if (s.locked) { closePanels(); closeMenu(); $('tip').hidden = true; }
    view.setOptions(viewOptions());
    if (!$('panel-settings').hidden) syncSettings();
  }

  // ---- wiring ----
  function bindUi() {
    $('btn-map').addEventListener('click', mapMenu);
    $('btn-floor').addEventListener('click', floorMenu);
    $('btn-quests').addEventListener('click', () => openPanel('panel-quests'));
    $('btn-settings').addEventListener('click', () => openPanel('panel-settings'));
    $('btn-follow').addEventListener('click', () => setSetting('follow', !S.settings.follow));
    $('btn-rotate').addEventListener('click', () => setSetting('rotate', !S.settings.rotate));
    $('btn-lock').addEventListener('click', () => {
      if (!hotkey('lock')) toast('Locked. Unlock from the tray icon.', 4000);
      mm.windowAction('lock');
    });
    $('btn-hide').addEventListener('click', () => mm.windowAction('hide'));
    $('btn-close').addEventListener('click', () => mm.windowAction('quit'));
    $('target').addEventListener('click', () => {
      if (S.target) { if (playerHere()) lookAway(); view.centerOnGame(S.target.x, S.target.z); }
    });
    document.querySelectorAll('.p-close').forEach((b) => b.addEventListener('click', closePanels));
    document.querySelectorAll('#panel-quests .tab').forEach((b) => b.addEventListener('click', () => setTab(b.dataset.tab)));
    $('q-search').addEventListener('input', renderAllQuests);
    $('q-only-active').addEventListener('change', renderAllQuests);
    $('q-only-map').addEventListener('change', renderAllQuests);

    $('st-exits').addEventListener('click', () => {
      if (!sideChoice()) return;
      mm.exitSide().then((res) => { if (res && res.ok) toast(res.zone ? 'Exits: ' + res.zone + ' side' : 'Exits: all sides', 2500); });
    });

    // friends: one code for the whole group
    $('s-party-new').addEventListener('click', async () => { const r = await mm.party('new'); if (r && r.ok) toast('Invitation ' + r.code + ' \u2013 give this code to your friends', 6000); });
    $('s-party-join').addEventListener('click', async () => {
      const r = await mm.party('join', $('s-party-code').value);
      if (!r || !r.ok) toast('That is not an invitation code (12 letters and digits)', 4000); else $('s-party-code').value = '';
    });
    $('s-party-leave').addEventListener('click', () => mm.party('leave'));
    $('s-party-copy').addEventListener('click', () => { navigator.clipboard.writeText($('s-party-show').textContent).then(() => toast('Code copied'), () => toast('Could not copy: select the code and press Ctrl+C')); });
    $('s-party-name').addEventListener('change', () => mm.party('name', $('s-party-name').value));

    $('map').addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const mk = e.target.closest ? e.target.closest('.mk[data-id]') : null;
      const item = mk ? view.items.find((it) => it.id === mk.dataset.id) : null;
      if (!item) return;
      if (item.kind === 'quest') {
        mm.objectiveDone(item.data.obj.id, true);
        toast('Marked done. Untick it under Quests to bring it back.');
      } else if (item.kind === 'pack') {
        mm.packClear();
      } else if (item.kind === 'extract' && inRaid() && item.cls.indexOf('scav') < 0) {
        mm.exitNotMine(item.data.exit.id).then((res) => {
          if (!res || !res.ok) return;
          toast(res.zone ? 'Exits switched to the ' + res.zone + ' side' + (res.learned ? '. Remembered for this spawn place.' : '.') : 'Hidden for this raid.', 4000);
        });
      }
    });
    document.addEventListener('pointerdown', (e) => {
      if (!$('menu').hidden && !e.target.closest('#menu') && !e.target.closest('.pill')) closeMenu();
    });
    document.addEventListener('keydown', (e) => {
      if (e.target && (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT')) return;
      if (e.key === 'Escape') { closeMenu(); closePanels(); }
      else if (e.key === '+' || e.key === '=') view.zoomBy(1.3);
      else if (e.key === '-') view.zoomBy(1 / 1.3);
    });
    setInterval(updateAge, 1000);
  }

  async function onEvent(msg) {
    switch (msg.type) {
      case 'settings':
        S.settings = msg.settings;
        applySettings();
        rebuildItems();
        updateStatus();
        break;
      case 'map':
        S.map = msg.map;
        if (!$('panel-settings').hidden) syncSettings();
        await loadMap();
        break;
      case 'player':
        S.player = msg.player;
        S.trail = msg.trail || [];
        S.live = [];
        view.setPlayer(playerHere(), playerHere() ? S.trail : [], S.live);
        updateTarget();
        updateStatus();
        if (!$('panel-quests').hidden && S.tab === 'map') renderMapQuests();
        break;
      case 'yaw':
        if (S.player) {
          S.player = Object.assign({}, S.player, { q: msg.q });
          if (playerHere()) view.setLiveFacing(msg.q);
        }
        break;
      case 'pos':
        if (S.player) {
          S.player = Object.assign({}, S.player, { x: msg.x, z: msg.z, r: msg.r });
          const end = S.live[S.live.length - 1];
          if (!end || Math.hypot(msg.x - end[0], msg.z - end[1]) >= 1) S.live.push([msg.x, msg.z]); // view draws this same list
          if (playerHere()) {
            view.setLivePosition(msg.x, msg.z, msg.r);
            const now = Date.now();
            if (now - (S.posTidy || 0) > 300) { S.posTidy = now; updateTarget(); updateStatus(); if (S.friends.length) updateFriends(); }
          }
        }
        break;
      case 'raid': {
        S.raid = msg.raid;
        // a raid has just started: back to the raid view, whatever was zoomed to while browsing
        raidViewCheck();
        rebuildItems();
        updateStatus();
        indoorCheck();
        if (!$('panel-quests').hidden && S.tab === 'exits') renderExits();
        updateClock();
        break;
      }
      case 'look':
        S.look = !!msg.on; // the game is in front with its pointer hidden: the mouse belongs to the game
        break;
      case 'friends':
        S.friends = msg.friends || [];
        updateFriends();
        break;
      case 'pack':
        S.pack = msg.pack || null;
        rebuildItems();
        break;
      case 'note':
        toast(msg.text, msg.ms);
        break;
      case 'quests': {
        const q = await mm.getQuests();
        S.quests = q;
        rebuildItems();
        if (!$('panel-quests').hidden) renderQuests();
        break;
      }
      case 'data':
        S.maps = msg.maps;
        S.map = msg.map;
        S.status = msg.status;
        S.index = null;
        applySettings();
        await loadMap();
        break;
      case 'status':
        if (S.status && S.status.facing && msg.status.facing && !S.status.facing.calibrated && msg.status.facing.calibrated) toast('Facing measured: the arrow now turns with your mouse', 4000);
        S.status = msg.status;
        if (msg.status.mode !== S.quests.mode) S.index = null;
        applySettings();
        updateStatus();
        break;
      case 'cmd':
        if (msg.name === 'zoomIn') view.zoomBy(1.35);
        else if (msg.name === 'zoomOut') view.zoomBy(1 / 1.35);
        else if (msg.name === 'nextTarget') cycleTarget();
        break;
      default:
    }
  }

  async function boot() {
    bindUi();
    bindSettings();
    const init = await mm.init();
    S.settings = init.settings;
    S.maps = init.maps;
    S.map = init.map;
    S.player = init.player;
    S.trail = init.trail || [];
    S.status = init.status;
    S.raid = init.raid || null;
    S.pack = init.pack || null;
    S.look = !!init.look;
    setInterval(indoorCheck, 500);
    setInterval(updateClock, 1000);
    document.addEventListener('pointermove', (e) => {
      if (e.screenX !== pointerAt.x || e.screenY !== pointerAt.y) { pointerAt.x = e.screenX; pointerAt.y = e.screenY; pointerAt.t = Date.now(); }
    }, true);
    S.friends = init.friends || [];
    mm.onEvent((msg) => { onEvent(msg).catch((e) => S.errors.push('event ' + msg.type + ': ' + (e && e.message))); });
    applySettings();
    updateStatus();
    if (init.ready) await loadMap(); // otherwise a 'data' event follows once the logs are read
  }

  window.__mm = { S, view, setPin, cycleTarget, openPanel, setTab, onEvent };
  window.__mmDebug = () => ({
    map: S.map, bundle: S.bundle ? { name: S.bundle.name, svg: !!S.bundle.svg, extracts: S.bundle.extracts.length, transits: S.bundle.transits.length } : null,
    items: view.items.length, questItems: questItems().length,
    quests: { mode: S.quests.mode, active: S.quests.active.length, mapTasks: S.quests.mapTasks.length },
    hint: $('hint').hidden ? '' : $('hint').textContent, spawns: view.items.filter((it) => it.kind === 'spawn').length,
    bosses: view.items.filter((it) => it.kind === 'boss').length, pack: S.pack, faded: view.items.filter((it) => it.faded).length,
    auto: S.quests.auto, checked: S.quests.checked,
    friends: view.friends.map((f) => f.label + (f.close ? ' [close]' : '') + (f.stale ? ' [stale]' : '')),
    exitList: $('exit-list').hidden ? null : $('exit-list').textContent, exitsChip: $('st-exits').textContent, toast: $('toast').hidden ? '' : $('toast').textContent,
    span: Math.round(view.opts.span), indoor: !!S.indoor, follow: view.opts.follow,
    edges: Array.from(document.querySelectorAll('.mm-edge')).map((e) => e.textContent), exitStrip: $('exit-strip').hidden ? null : Array.from($('exit-strip').children).map((c) => c.textContent),
    compact: $('app').classList.contains('compact') && $('app').classList.contains('locked'), placeNames: view.items.filter((it) => it.kind === 'place' && it.lbl && !it.lbl.classList.contains('mm-hide')).length,
    raid: S.raid, exits: view.items.filter((it) => it.kind === 'extract').map((it) => it.label), heading: view.heading == null ? null : +view.heading.toFixed(3),
    player: S.player, floor: view.floor, ppm: +view.ppm.toFixed(3), target: S.target ? S.target.data.task.name : null,
    size: [window.innerWidth, window.innerHeight], errors: S.errors,
  });

  boot().catch((e) => S.errors.push('boot: ' + (e && e.message)));
})();
