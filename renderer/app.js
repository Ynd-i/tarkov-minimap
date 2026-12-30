// Tarkov Minimap - window logic: connects the main process (position, map, quests) to the map view.
(function () {
  'use strict';
  const mm = window.mm;
  const Exits = window.MMExits;
  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };

  const MODE_NAMES = { Regular: 'PvP', Pve: 'PvE', PvpSeason: 'PvP season' };
  const FACTION_NAMES = { pmc: 'PMC exit', scav: 'Scav exit', shared: 'Exit for PMCs and Scavs' };
  const zoom = new window.MMRaidZoom();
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
    route: null,  // the quest route of the map on screen (see src/route.js and renderer/route.js)
    index: null,
    player: null,
    wallLayer: null,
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

  const route = window.MMRouteUI({
    mm, S, view, $, el, dist2, toast, playerHere, inRaid, closePanels,
    rebuildItems: () => rebuildItems(),
  });

  // ---- small helpers ----
  function mapName(key) {
    const m = S.maps.find((x) => x.key === key);
    return m ? m.name : key || '';
  }
  // When following in a raid, dragging only looks away for a few seconds.
  // Browsing the overview never changes the saved follow preference.
  const pointerAt = { x: -1, y: -1, t: 0 };
  let lookAwayTimer = null;
  function lookAway() {
    if (!S.settings || !S.settings.follow || zoom.overview) return;
    if (!inRaid()) { setSetting('follow', false); return; }
    S.lookAway = true;
    view.setOptions({ follow: false });
    clearTimeout(lookAwayTimer);
    lookAwayTimer = setTimeout(() => { S.lookAway = false; updateView(); }, LOOK_AWAY_MS);
  }
  // A new raid (including starting the minimap mid-raid) overrides browsing
  // once. Later updates of the exit list or clock must leave manual zoom alone.
  function raidViewCheck() {
    const r = raidHere();
    const started = !!(r && r.startT && !r.endT && S.raidViewFor !== r.startT && S.bundle?.key === r.key);
    if (started) {
      S.raidViewFor = r.startT;
      S.lookAway = false; clearTimeout(lookAwayTimer);
      if (S.settings.autoZoom && !S.settings.follow) setSetting('follow', true);
    }
    updateView(started);
  }

  function indoorCheck() {
    if (!zoom.watch || !view.player || view.bundle?.key !== S.map.key) return;
    const direction = zoom.sample(view.indoors());
    if (!direction) return;
    if (zoom.overview || view.opts.overview) updateView(true);
    else view.setSpan(zoom.span, direction);
  }
  // Time left in the raid, from the game's own raid clock.
  function updateClock() {
    const box = $('raid-clock'), r = S.raid;
    const left = r && r.clockEnd && inRaid() && S.settings.show.clock !== false ? r.clockEnd - Date.now() : NaN;
    if (!(left > -60000 && left < 3 * 3600000)) {
      box.hidden = true;
      return;
    }
    const s = Math.max(0, Math.floor(left / 1000));
    const text = Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
    if (box.textContent !== text) box.textContent = text;
    box.classList.toggle('soon', s < 600 && s >= 300);
    box.classList.toggle('late', s < 300);
    box.hidden = false;
  }
  function raidHere() {
    return S.raid && S.map.key && S.raid.key === S.map.key && S.map.key === S.map.detectedKey ? S.raid : null;
  }
  // The map picker has a default map even when the new scene cannot be identified.
  // Keep it browsable by hand, but never offer its exits as this raid's destinations.
  function waitingForMap() {
    return S.map.auto && !S.map.detectedKey && S.raid && S.raid.startT && !S.raid.endT;
  }
  function exitLabel(name, tag) {
    return tag && !name.toLowerCase().includes('(' + tag + ')') ? name + ' \u00b7 ' + tag : name;
  }
  const characterName = (side) => side === 'pmc' ? 'PMC' : side === 'scav' ? 'Scav' : 'Unknown';
  function exitsText() {
    const r = raidHere();
    if (!r || r.endT || !S.bundle || S.settings.myExits === false) return '';
    if (r.listed) return (r.side ? characterName(r.side) + ' \u00b7 ' : '') + 'Exits read from game';
    if (!r.side) return r.startT ? 'Character unknown \u00b7 All exits' : '';
    if (r.side === 'scav') return 'Scav \u00b7 Possible exits';
    if (r.transit) return 'PMC \u00b7 Transit arrival';
    if (r.zones < 2) return 'PMC exits';
    if (!r.zone) return r.by === 'user' ? 'PMC \u00b7 All sides' : 'PMC \u00b7 Spawn side unknown';
    return 'PMC \u00b7 ' + r.zone + ' side' + (r.by === 'near' ? ' (likely)' : '');
  }
  // Can the player choose the spawn side for this raid? (a PMC raid on a map with more than one)
  function sideChoice() {
    const r = raidHere();
    return !!(inRaid() && S.bundle && S.settings.myExits !== false && r.side === 'pmc' && r.zones > 1 && !r.transit && !r.listed);
  }
  function inRaid() {
    const r = raidHere();
    return !!(r && r.startT && !r.endT);
  }
  function raidDetected() {
    return !!(S.map.detectedKey && S.raid?.startT && !S.raid.endT);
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

  const zoomTimers = new Map();
  function saveZoomSoon(ppm) {
    const key = S.map.key;
    if (!key) return;
    S.settings.zoom[key] = ppm;
    clearTimeout(zoomTimers.get(key));
    const timer = setTimeout(async () => {
      await mm.saveZoom(key, ppm);
      if (zoomTimers.get(key) === timer) zoomTimers.delete(key);
    }, 500);
    zoomTimers.set(key, timer);
  }

  // ---- map + markers ----
  async function loadMap() {
    const seq = ++S.loadSeq;
    const key = S.map.key;
    updateAge();
    updateClock();
    $('map-name').textContent = key ? mapName(key) : 'No map';
    if (!key) { S.bundle = null; view.setMap(null); updateHint(); return; }
    const [bundle, quests] = await Promise.all([mm.getMap(key), mm.getQuests()]);
    if (seq !== S.loadSeq) return;
    S.bundle = bundle;
    S.quests = quests;
    S.pin = null;
    if (!bundle) { view.setMap(null); updateHint(); return; }
    $('map-name').textContent = bundle.name;
    $('map-name').title = bundle.def.grid ? '25 m grid · All levels' : bundle.name;
    raidViewCheck();
    view.setMap(bundle);
    view.setWalls(S.wallLayer?.key === key ? S.wallLayer : null);
    view.setPlayer(playerHere(), playerHere() ? S.trail : [], S.live);
    rebuildItems();
    updateFriends();
    route.refresh();
    updateFloorPill();
    updateStatus();
    if (!$('panel-quests').hidden) renderQuests();
    if (!S.loaded) { S.loaded = true; mm.testReady(); }
  }

  function updateView(resetZoom = false) {
    const s = S.settings;
    const { refit, ...camera } = zoom.configure(s, S.map.key, raidHere());
    if (camera.overview && S.lookAway) { S.lookAway = false; clearTimeout(lookAwayTimer); }
    view.setOptions({
      ...camera, follow: camera.follow && !S.lookAway,
      style: s.style, show: s.show, marker: s.marker, placeZoom: s.placeZoom !== false,
    }, resetZoom || refit);
    for (const key of ['follow', 'rotate']) {
      const button = $('btn-' + key);
      button.disabled = camera.overview;
      button.classList.toggle('on', camera[key]);
    }
    if (!$('panel-settings').hidden) syncSettings();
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
    const mine = raid && !raid.endT && S.settings.myExits !== false;
    for (const e of waitingForMap() ? [] : S.bundle.extracts) {
      if (!Exits.visible(e, mine ? raid : null, show)) continue;
      const pct = raid && raid.chance && e.faction !== 'scav' ? raid.chance[e.id] : null;
      const needs = raid && raid.needs && e.faction !== 'scav' ? raid.needs[e.id] : null;
      if (!mine && needs && show.exitsExtra === false) continue;
      const num = mine ? raid.numbers[e.id] || 0 : 0;
      const notes = [FACTION_NAMES[e.faction] || 'Exit'];
      if (num) notes.unshift('EXFIL' + String(num).padStart(2, '0') + (raid.listed ? ' this raid' : ' (saved order)'));
      if (needs) notes.push(NEEDS[needs] || needs);
      if (pct != null) notes.push('not open every raid (' + Math.round(pct) + ' in 100)');
      items.push({
        // A shared exit is usable by either character. Keep blue for actual co-op exits.
        id: 'ex:' + e.id, kind: 'extract', cls: (mine && raid.side && e.faction === 'shared' && needs !== 'coop' ? raid.side : e.faction || 'pmc') + (needs || pct != null ? ' cond' : '') + (num ? ' num' : ''),
        x: e.x, y: e.y, z: e.z, top: e.top, bottom: e.bottom, short: Exits.shortName(e.name), ex: num,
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
          id: 'boss:' + i, kind: 'boss', x: b.x, y: b.y, z: b.z, noFloor: true,
          data: { title: b.boss, sub: 'Possible spawn · ' + b.who.map((w) =>
            (b.who.length > 1 ? w.boss + ' ' : '') + w.chance + '% on this map' +
            (w.trigger ? ' after a trigger' : w.after ? ' after ' + (w.after < 60 ? w.after + ' s' : Math.round(w.after / 60) + ' min') : '')
          ).join(' · ') },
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
          data: { title: 'PMC spawn', sub: sides > 1 && s.zone ? 'Players can start the raid here \u00b7 ' + s.zone + ' side' : 'Players can start the raid here' },
        });
      });
    }
    const active = new Set(S.quests.active);
    const done = new Set(S.quests.done);
    const checked = S.quests.checked || {};
    for (const task of S.quests.mapTasks) {
      if (!active.has(task.id) || !questShown(task)) continue;
      const out = route.isOut(task); // left out of the route: still there, but fainter
      for (const obj of task.objectives) {
        if (done.has(obj.id)) continue;
        const seen = checked[obj.id] || [];
        obj.points.forEach((p, i) => {
          // a place that was probably dealt with stays on the map, faded and out of the way
          const faded = seen.includes(Math.round(p.x) + ':' + Math.round(p.z));
          const stop = faded ? 0 : route.markFor(obj.id, p); // its number on the quest route
          items.push({
            id: 'q:' + task.id + ':' + obj.id + ':' + i, kind: 'quest', cls: (obj.optional ? 'optional' : '') + (faded ? ' checked' : '') + (stop ? ' stop' : out ? ' out' : ''),
            x: p.x, y: p.y, z: p.z, top: p.top, bottom: p.bottom, outline: p.outline, faded,
            label: task.name, glyph: faded ? '\u2713' : stop ? String(stop) : obj.anyOf && obj.points.length > 1 ? '?' : '',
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
  const squad = new window.MMFriends.Squad();
  function friendStatus(f) {
    if (!f.inRaid) return f.name + ' · no raid detected';
    const where = f.map === S.map.key ? 'on this map' : mapName(f.map) || 'in raid';
    return f.name + ' · ' + where + (f.x == null ? ' · waiting for position' : '');
  }
  function updatePartyPositions() {
    if ($('panel-settings').hidden) return;
    const box = $('s-party-positions');
    box.hidden = !S.status?.party?.open;
    if (box.hidden) return;
    const own = !raidDetected() ? 'No raid detected. If in raid, check Game logs.'
      : S.player ? 'Sharing your position on ' + mapName(S.map.detectedKey)
      : 'Waiting for your position. ' + screenshotAction() + ' in raid.';
    const text = [own, ...(S.friends.length ? S.friends.map(friendStatus) : ['No friends online yet'])].join('\n');
    if (box.textContent !== text) box.textContent = text;
  }
  function updateFriends() {
    const all = (S.friends || []).slice().sort((a, b) => String(a.id).localeCompare(String(b.id)));
    const here = squad.markers(all, S.bundle && S.map.key, playerHere(), Date.now());
    view.setFriends(here);
    const party = (S.status || {}).party;
    const el2 = $('st-friends');
    el2.textContent = party && party.on ? (all.length ? all.length + (all.length === 1 ? ' friend' : ' friends') : 'no friend online') : '';
    el2.title = all.map(f => here.find(m => m.id === f.id)?.label || friendStatus(f)).join('\n');
    updatePartyPositions();
  }

  // This raid's exits, nearest first, in the corner of the map.
  function updateExitList() {
    const box = $('exit-list'), strip = $('exit-strip');
    const none = () => { box.hidden = true; strip.hidden = true; };
    const r = raidHere();
    // a hint says something is wrong: that comes first
    if (!inRaid() || S.settings.exitList === false || S.settings.myExits === false || !$('hint').hidden || !$('panel-quests').hidden || !$('panel-settings').hidden) return none();
    const p = playerHere();
    const rows = view.items.filter((it) => it.kind === 'extract').map((it) => ({ it, d: p ? dist2(it, p) : null, cond: !!(it.data.needs || it.data.pct != null) }));
    if (!rows.length || rows.some((row) => row.it.ex)) return none(); // with the game's numbers the arrows do it
    rows.sort((a, b) => (a.cond ? 1 : 0) - (b.cond ? 1 : 0) || (a.d == null ? 0 : a.d - b.d) || a.it.label.localeCompare(b.it.label));
    const tagOf = (row) => (row.it.data.needs ? NEEDS_SHORT[row.it.data.needs] : row.it.data.pct != null ? Math.round(row.it.data.pct) + '%' : '');
    box.textContent = '';
    box.appendChild(el('div', 'x-head', exitsText()));
    for (const row of rows.slice(0, 8)) {
      const line = el('div', row.it.cls);
      const tag = tagOf(row);
      line.append(el('span', 'x-name', exitLabel(row.it.label, tag)), el('span', 'x-dist', row.d == null ? '' : fmtDist(row.d)));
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
    if (S.settings.exitBox === true && share <= 0.12 && gap >= 90) return;
    box.hidden = true;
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
  }

  const MAP_PANELS = ['hint', 'exit-list', 'btn-floor', 'lock-badge'];
  function reserveMapSpace() {
    const map = $('map').getBoundingClientRect();
    const panels = [];
    for (const id of MAP_PANELS) {
      const b = $(id).getBoundingClientRect();
      if (!b.width || !b.height) continue;
      panels.push({ x0: b.left - map.left, y0: b.top - map.top, x1: b.right - map.left, y1: b.bottom - map.top });
    }
    const strip = $('exit-strip');
    const bottom = strip.hidden ? 0 : Math.ceil(map.bottom - strip.getBoundingClientRect().top);
    view.setOverlays($('raid-info').getBoundingClientRect(), bottom, ...panels);
  }

  function updateTarget() {
    const all = questItems();
    let cand = all;
    if (S.pin) {
      const pinned = all.filter((it) => it.data.obj.id === S.pin);
      if (pinned.length) cand = pinned; else S.pin = null;
    }
    if (!S.pin) cand = route.targets(all) || cand; // the route's next stop
    const p = playerHere();
    let target = null;
    if (p) {
      for (const it of cand) if (!target || dist2(it, p) < dist2(target, p)) target = it;
    } else if (S.pin) {
      target = cand[0] || null;
    }
    if (p && !S.pin) target = route.exitTarget() || target; // every stop done: to the exit
    S.target = target;
    view.setTarget(target);
    route.nearCheck();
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
    const cur = S.target && S.target.data.obj ? ids.indexOf(S.target.data.obj.id) : -1;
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
    unconfirmed: 'No position received. Check the Screenshots folder and take a Tarkov screenshot in raid to resume.',
  };
  function autoShots() {
    const a = (S.status || {}).autoShot;
    return !!(a && a.on && !shotErrors[a.state]);
  }
  function screenshotAction() {
    const a = S.status?.autoShot;
    return a?.key && !a.consoleConflict ? 'Press ' + a.key : 'Take a Tarkov screenshot';
  }

  // ---- status line, hints ----
  function updateStatus() {
    const st = S.status || {};
    updatePartyPositions();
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
    const a = $('st-age'), fix = $('raid-fix');
    const sec = Number.isFinite(p?.t) && p.t > 0 ? Math.floor((Date.now() - p.t) / 1000) : -1;
    if (sec < 0) { a.textContent = ''; a.className = 'st-age'; fix.hidden = true; return; }
    const fresh = sec < 45;
    a.textContent = sec < 60 ? sec + 's ago' : sec < 3600 ? Math.floor(sec / 60) + 'm ago' : Math.floor(sec / 3600) + 'h ago';
    a.className = 'st-age ' + (fresh ? 'fresh' : sec < 180 ? 'old' : 'stale');

    const radius = Number.isFinite(p.r) ? p.r : 0;
    fix.hidden = !inRaid() || !S.settings.locked || S.settings.compact === false || (fresh && radius < 10);
    if (fix.hidden) return;
    const age = sec < 60 ? sec + 's' : Math.floor(sec / 60) + 'm ' + sec % 60 + 's';
    const text = 'Fix ' + age + ' ago' + (radius >= 0.5 ? ' · ring ' + Math.round(radius) + ' m' : '');
    if (fix.textContent !== text) fix.textContent = text;
  }

  function updateHint() {
    const h = $('hint');
    const st = S.status || {};
    let text = '', bad = false;
    if (st.data && !st.data.has) {
      if (st.data.error && !st.data.loading) { text = 'Could not download map data. Check your connection, then use Settings \u203a Advanced \u203a Data \u203a Update now.'; bad = true; }
      else text = 'Downloading map data\u2026';
    } else if (st.ready === false) {
      text = 'Reading game logs\u2026';
    } else if (st.paths && st.paths.logsOk === false) {
      text = 'Game folder not found. Choose its Logs folder under Settings \u203a Advanced \u203a Game logs.'; bad = true;
    } else if (waitingForMap()) {
      text = 'Raid map unknown. Choose a map to browse its exits.';
    } else if (st.paths && !st.paths.screensOk) {
      text = 'Take a screenshot in game to create the folder or choose it under Settings \u203a Advanced \u203a Screenshots.'; bad = true;
    } else if (S.bundle && S.map.detectedKey && S.map.key !== S.map.detectedKey) {
      text = 'Browsing ' + S.bundle.name + '. Your position shows on ' + mapName(S.map.detectedKey) + '.';
    } else if (st.autoShot && st.autoShot.on && shotErrors[st.autoShot.state]) {
      text = (st.autoShot.key ? st.autoShot.key + ' · ' : '') + shotErrors[st.autoShot.state];
      bad = true;
    } else if (autoShots()) {
      text = ''; // the first screenshot is taken as soon as the raid starts, the rest follow by themselves
    } else if (S.bundle && !playerHere()) {
      const r = raidHere();
      const action = screenshotAction();
      text = r && r.zones > 1 && !r.zone && !r.transit && r.side === 'pmc' && S.settings.myExits !== false
        ? action + ' at spawn to locate yourself and narrow down your exits'
        : action + ' in raid to show where you are';
    } else if (S.bundle && st.facing && st.facing.on && st.facing.helper === 'listening' && !st.facing.calibrated) {
      text = 'Live facing: turn a quarter turn, then take a second screenshot';
    }
    if (h.textContent !== text) h.textContent = text;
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
    else if (canHideExit(item)) tip.append(el('span', null, 'Right-click to hide this exit for the raid'));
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
    $('btn-settings').setAttribute('aria-expanded', !$('panel-settings').hidden);
    if (!$('panel-quests').hidden) renderQuests();
    if (!$('panel-settings').hidden) {
      syncSettings();
      document.querySelector('#s-tabs .on').focus();
    }
  }
  function closePanels() {
    if ($('panel-settings').contains(document.activeElement)) $('btn-settings').focus();
    $('panel-quests').hidden = true; $('panel-settings').hidden = true;
    $('btn-quests').classList.remove('on'); $('btn-settings').classList.remove('on');
    $('btn-settings').setAttribute('aria-expanded', 'false');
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

  function canHideExit(item) {
    return item.kind === 'extract' && inRaid() && S.settings.myExits !== false && S.raid.side === 'pmc' && item.data.exit.faction !== 'scav';
  }

  function renderExits() {
    const box = $('q-exits');
    box.textContent = '';
    const r = raidHere();
    if (waitingForMap()) {
      box.appendChild(el('p', 'note', 'Waiting for the game to identify the map. You can choose a map to browse its exits.'));
      return;
    }
    if (!S.bundle || !r || r.endT) {
      box.appendChild(el('p', 'note', 'Start a raid to see the exits for your character and spawn.'));
      return;
    }
    if (inRaid()) {
      const row = el('label', 'row'), select = el('select');
      select.id = 'exit-character';
      for (const side of ['auto', 'pmc', 'scav']) {
        const o = el('option', null, side === 'auto' ? 'Auto (' + characterName(r.autoSide) + ')' : characterName(side));
        o.value = side;
        select.appendChild(o);
      }
      select.value = r.sideOverride || 'auto';
      select.addEventListener('change', () => mm.exitCharacter(select.value));
      row.append(el('span', null, 'Character this raid'), select);
      box.appendChild(row);
    }
    const er = (S.status && S.status.exitRead) || {};
    const nums = r.numbers;
    const keyText = er.key ? er.key + (er.double ? ' twice' : '') : 'the exit key (O twice by default)';
    if (r.listed) box.appendChild(el('p', 'note good', 'Read from the game this raid. EX1 means EXFIL01.'));
    else {
      const status = !r.side ? 'Waiting for the game to identify your character.'
        : r.side === 'scav' ? 'Possible Scav exits. The game assigns a different set each raid.'
        : r.transit ? 'Transit arrival. All spawn sides are shown.'
        : r.zones > 1 ? (r.zone ? r.zone + ' spawn' + (r.by === 'near' ? ' (likely)' : '') + '.' : 'Showing all spawn sides.') : 'PMC exits for this map.';
      box.appendChild(el('p', 'note', status + (Object.keys(nums).length ? ' EX numbers use the saved order.' : '')));
      box.appendChild(el('p', 'note', !er.on ? 'Reading screenshots is off under Settings \u203a Map \u203a Exits.'
        : 'To check this raid’s list, press ' + keyText + (er.shots && er.key ? '. The minimap will request a screenshot.' : ' and take a screenshot while the list is visible.')));
      if (er.last && er.last.text && er.last.state !== 'read' && r.startT && er.last.t >= r.startT) {
        box.appendChild(el('p', 'note', er.last.text));
      }
    }
    if (!r.side && !r.listed) return;
    const exits = S.bundle.extracts.filter((e) => Exits.candidate(e, r) && (!r.listed || nums[e.id]));
    const editable = r.side === 'pmc' && !r.listed && !r.transit;
    if (editable) box.appendChild(el('p', 'note', 'Match the EXFIL numbers by hand for ' + (r.zone ? 'this spawn side' : 'all sides') + '. Once numbered, only those exits appear by default.'));
    const max = Math.min(20, Math.max(exits.length, 8, ...Object.values(nums)));
    for (const e of exits.sort((a, b) => (nums[a.id] || 99) - (nums[b.id] || 99) || a.name.localeCompare(b.name))) {
      const row = el('label', 'row');
      const needs = e.faction !== 'scav' && r.needs[e.id];
      row.appendChild(el('span', null, exitLabel(e.name, NEEDS_SHORT[needs] || needs)));
      if (!editable) {
        if (nums[e.id]) row.appendChild(el('b', null, 'EX' + nums[e.id]));
        box.appendChild(row);
        continue;
      }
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
    if (S.tab === 'map') renderMapQuests(); else if (S.tab === 'plan') route.show(); else if (S.tab === 'exits') renderExits(); else renderAllQuests();
  }

  const fmtRep = (v) => '+' + (Math.round(v * 100) / 100).toFixed(2);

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
          meta = ['plantItem', 'plantQuestItem', 'mark'].includes(obj.type) ? 'unmapped' : 'anywhere';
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
        if (obj.editableTime && !done.has(obj.id)) {
          const field = el('input', 'o-time');
          field.type = 'number';
          field.min = '1';
          field.max = '600';
          field.placeholder = 'sec';
          field.title = 'Time to place this item in seconds. Leave blank to confirm by hand.';
          field.setAttribute('aria-label', 'Placement time in seconds for ' + obj.text);
          field.value = obj.plantTime || '';
          field.addEventListener('change', () => {
            if (!field.checkValidity()) { field.value = obj.plantTime || ''; return; }
            mm.plantTime(obj.id, Number(field.value));
          });
          row.appendChild(field);
        } else if (obj.plantTime) meta = obj.plantTime + ' s · ' + meta;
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
  function syncZoomSettings() {
    const s = S.settings;
    $('s-zoom-options').hidden = $('s-zoom-options').disabled = !s.autoZoom;
    $('s-fit').hidden = !zoom.overview;
    const buildings = s.raidView === 'auto' || zoom.buildings;
    for (const key of ['indoorZoom', 'outdoorZoom']) document.querySelector('[data-set="' + key + '"]').disabled = !buildings;
    for (const key of ['follow', 'rotate']) document.querySelector('[data-set="' + key + '"]').disabled = !s.autoZoom;
    let note = 'Turn off auto zoom to fit the whole map to the window.';
    if (!s.autoZoom) note = 'The map fits the window. Your marker moves and turns while the map stays still. You can zoom by hand.';
    else if (zoom.fitAtEnd) note = 'The raid has ended. The whole map fits the window.';
    else if (!s.zoomOnStart) note = zoom.enter && zoom.leave
      ? 'Start with the whole map and return to it when you leave a building.'
      : 'Start with the whole map. You can zoom by hand.';
    else if (!zoom.raidSpan) note = 'Use the last manual zoom for each map. Building zoom is paused.';
    else if (!zoom.buildings) note = 'Already close indoors. Turn off zoom at raid start to see the whole map outside.';
    $('s-zoom-note').textContent = note;
  }
  function updateCaptureStatus() {
    const a = S.status?.autoShot;
    if (!a || $('panel-settings').hidden) return;
    $('s-auto-options').hidden = !S.settings.autoShot;
    const why = { waiting: raidDetected() ? 'Ready' : 'Waiting for a raid in the game logs',
      pressing: 'Waiting for a screenshot', confirmed: 'Position received',
      front: 'Paused while Tarkov is in the background', pointer: 'Paused while a menu is open', firing: 'Paused while firing' };
    const manual = 'Automatic screenshots off. ' + screenshotAction() + ' in raid to update your position.';
    const status = !S.settings.autoShot ? manual : !a.on || a.state === 'off' ? 'Starting…'
      : a.bindingError ? 'Automatic screenshots paused'
      : (a.key ? a.key + ' · ' : '') + (shotErrors[a.state] || why[a.state] || a.state) + (a.taken ? ' · ' + a.taken + ' taken' : '');
    const last = raidDetected() && S.player?.file ? ' · Last screenshot ' + new Date(S.player.t).toLocaleTimeString() : '';
    setState($('s-auto-state'), a.on && shotErrors[a.state] ? false : null, status + last);
  }

  function syncSettings() {
    const s = S.settings, st = S.status || {};
    $('s-opacity').value = Math.round(s.opacity * 100);
    $('s-opacity-out').textContent = Math.round(s.opacity * 100) + '%';
    document.querySelectorAll('#s-body [data-set]').forEach((c) => {
      const v = c.dataset.set.split('.').reduce((o, k) => (o == null ? o : o[k]), s);
      if (c.type === 'checkbox') c.checked = v !== false && !!v; else c.value = v;
    });
    syncZoomSettings();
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
        : f.calibrated ? 'Measured' + (f.lastError == null ? ' · arrow follows your mouse' : ' · last heading correction ' + f.lastError.toFixed(1) + '°')
        : 'Take two screenshots with a quarter turn between them';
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
    if (st.geometry) {
      const g = st.geometry, node = $('s-geometry-state');
      const count = g.count + (g.count === 1 ? ' layout' : ' layouts');
      const active = s.liveGeometry && s.liveMove;
      const name = g.preset ? g.preset.replace(/-/g, ' ').replace(/\b[a-z]/g, c => c.toUpperCase()) : 'this scene';
      document.querySelector('[data-set="show.walls"]').disabled = !active;
      const message = !s.liveMove ? 'Movement tracking is off'
        : g.state === 'manual' ? 'Using custom walls from collisions.json'
        : !s.liveGeometry ? 'Local geometry is off'
        : !g.count ? (s.geometryDir ? 'Check the selected geometry folder' : 'No indexed geometry found')
        : g.state === 'error' ? 'Rebuild the index for ' + name
        : g.state === 'uncertain' ? 'Waiting for a clear floor position on ' + name
        : g.state === 'missing' ? 'No local geometry for ' + name
        : g.state === 'active' ? 'Loaded ' + name + (g.partial ? ' (partial)' : '') + ' · ' + count
        : count + ' ready · waiting for a position';
      setState(node, active && g.state === 'error' ? false : active && g.state === 'active' ? true : null, message);
      node.title = g.root || s.geometryDir || '';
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
      setState($('s-party-state'), pt.on ? (pt.open > 0 ? true : null) : null,
        !pt.on ? (pt.available === false ? 'Not available in this build' : 'Not in a group')
          : pt.open > 0 ? 'Connected (' + pt.open + ' of ' + pt.relays + ' relays' + (pt.delay != null ? ', ' + pt.delay + ' ms' : '') + ')' +
            (pt.clock ? ' \u00b7 a friend\'s PC clock is far off: their position is not shown' : '')
          : 'Connecting\u2026');
      updatePartyPositions();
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
      const select = $('s-shot-key'), keys = a.keys || [];
      select.hidden = keys.length < 2;
      if (select.dataset.keys !== keys.join()) {
        select.replaceChildren(...keys.map(k => new Option(k, k)));
        select.dataset.keys = keys.join();
      }
      select.value = a.key || '';
      const binding = a.consoleConflict ? a.key + ' also opens the Tarkov console. Check your controls.'
        : a.key ? 'Screenshot key' + (select.hidden ? ' · ' + a.key : '') : shotErrors[a.bindingError] || 'Reading screenshot key…';
      setState($('s-shot-binding'), a.bindingError || a.consoleConflict ? false : null, binding);
      updateCaptureStatus();
    }
    if (st.data) {
      $('s-version').textContent = st.version ? '· v' + st.version : '';
      let text = 'Not downloaded yet';
      if (st.data.loading) text = 'Updating\u2026';
      else if (st.data.error && !st.data.has) text = 'Download failed';
      else if (st.data.fetchedAt) text = 'Updated ' + ago(st.data.fetchedAt) + (st.data.error ? ' (last try failed)' : '');
      if (st.data.seasonError && !st.data.loading) text += ' · ' + st.data.seasonError;
      setState($('s-data-state'), st.data.has && !st.data.error && !st.data.seasonError ? null : false, text);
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
    const tabs = Array.from($('s-tabs').querySelectorAll('[role=tab]'));
    function selectTab(tab) {
      if (tab.classList.contains('on')) return;
      for (const t of tabs) {
        const selected = t === tab;
        t.classList.toggle('on', selected);
        t.setAttribute('aria-selected', selected);
        t.tabIndex = selected ? 0 : -1;
        $(t.getAttribute('aria-controls')).hidden = !selected;
      }
      $('s-body').scrollTop = 0;
      tab.focus();
    }
    tabs.forEach((tab, i) => {
      tab.addEventListener('click', () => selectTab(tab));
      tab.addEventListener('keydown', (e) => {
        const next = { ArrowRight: (i + 1) % tabs.length, ArrowLeft: (i + tabs.length - 1) % tabs.length, Home: 0, End: tabs.length - 1 }[e.key];
        if (next === undefined) return;
        e.preventDefault();
        selectTab(tabs[next]);
      });
    });
    $('s-fit').addEventListener('click', () => { view.fit(); closePanels(); });
    $('s-opacity').addEventListener('input', (e) => setSetting('opacity', +e.target.value / 100).then(() => {
      $('s-opacity-out').textContent = e.target.value + '%';
    }));
    document.querySelectorAll('#s-body [data-set]').forEach((c) => {
      c.addEventListener('change', () => setSetting(c.dataset.set, c.type === 'checkbox' ? c.checked : c.value));
    });
    $('s-automap').addEventListener('change', (e) => mm.selectMap(e.target.checked ? null : S.map.key));
    $('s-shot-key').addEventListener('change', e => setSetting('autoShotKey', e.target.value));
    $('s-lock').addEventListener('click', () => { closePanels(); mm.windowAction('lock'); });
    document.querySelectorAll('#s-body [data-dir]').forEach((b) => b.addEventListener('click', async () => {
      const result = await mm.chooseDir(b.dataset.dir);
      if (result === false) toast(b.dataset.dir === 'geometry'
        ? 'Choose the indexed geometry folder with manifest.json, maps and index.'
        : 'Choose a folder containing a readable Tarkov Control.ini', 6000);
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
        if (e.key === 'Tab' && !e.ctrlKey && !e.altKey) return;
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
    $('btn-lock').title = 'Lock: mouse clicks pass through to the game' + (hotkey('lock') ? ' (' + hotkey('lock') + ' unlocks)' : '');
    $('btn-hide').title = 'Hide the minimap' + (hotkey('toggle') ? ' (' + hotkey('toggle') + ' shows it again)' : ' (click the tray icon to show it again)');
    if (s.locked) { closePanels(); closeMenu(); $('tip').hidden = true; }
    updateView();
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
      } else if (canHideExit(item)) {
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
      if (e.target.matches?.('select, input[type=text], input[type=search]')) return;
      if (e.key === 'Escape') { closeMenu(); closePanels(); }
      else if (e.key === '+' || e.key === '=') view.zoomBy(1.3);
      else if (e.key === '-') view.zoomBy(1 / 1.3);
    });
    const overlays = new ResizeObserver(reserveMapSpace);
    for (const id of ['map', 'raid-info', 'exit-strip', ...MAP_PANELS]) overlays.observe($(id));
  }

  async function onEvent(msg) {
    switch (msg.type) {
      case 'settings':
        // A settings confirmation can arrive while a wheel adjustment is
        // waiting to be saved. Keep the newer scale for each such map.
        for (const key of zoomTimers.keys()) msg.settings.zoom[key] = S.settings.zoom[key];
        S.settings = msg.settings;
        applySettings();
        updateClock();
        route.drawLine();
        rebuildItems();
        updateStatus();
        break;
      case 'map':
        S.map = msg.map;
        if (!$('panel-settings').hidden) syncSettings();
        await loadMap();
        break;
      case 'walls':
        S.wallLayer = msg.layer;
        view.setWalls(msg.layer?.key === S.map.key ? msg.layer : null);
        break;
      case 'player':
        S.player = msg.player;
        updateCaptureStatus();
        S.trail = msg.trail || [];
        S.live = [];
        view.setPlayer(playerHere(), playerHere() ? S.trail : [], S.live);
        if (S.friends.length) updateFriends();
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
        updateCaptureStatus();
        raidViewCheck();
        rebuildItems();
        updateStatus();
        route.refresh();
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
        route.refresh();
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
      case 'status': {
        const lastExitRead = S.status?.exitRead?.last?.t;
        if (S.status && S.status.facing && msg.status.facing && !S.status.facing.calibrated && msg.status.facing.calibrated) toast('Facing measured: the arrow now turns with your mouse', 4000);
        S.status = msg.status;
        if (msg.status.mode !== S.quests.mode) S.index = null;
        applySettings();
        updateStatus();
        if (S.tab === 'exits' && !$('panel-quests').hidden && S.status.exitRead?.last?.t !== lastExitRead) renderExits();
        break;
      }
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
    S.wallLayer = init.wallLayer;
    S.trail = init.trail || [];
    S.status = init.status;
    S.raid = init.raid || null;
    S.pack = init.pack || null;
    S.look = !!init.look;
    setInterval(indoorCheck, 500);
    setInterval(() => { updateClock(); updateAge(); }, 1000);
    setInterval(() => route.nearCheck(), 1000);
    document.addEventListener('pointermove', (e) => {
      if (e.screenX !== pointerAt.x || e.screenY !== pointerAt.y) { pointerAt.x = e.screenX; pointerAt.y = e.screenY; pointerAt.t = Date.now(); }
    }, true);
    S.friends = init.friends || [];
    mm.onEvent((msg) => { onEvent(msg).catch((e) => S.errors.push('event ' + msg.type + ': ' + (e && e.message))); });
    applySettings();
    updateStatus();
    if (init.ready) await loadMap(); // otherwise a 'data' event follows once the logs are read
  }

  window.__mm = { S, view, setPin, cycleTarget, openPanel, setTab, onEvent, route };
  window.__mmDebug = () => ({
    map: S.map, bundle: S.bundle ? { name: S.bundle.name, svg: !!S.bundle.svg, extracts: S.bundle.extracts.length, transits: S.bundle.transits.length } : null,
    items: view.items.length, questItems: questItems().length,
    quests: { mode: S.quests.mode, active: S.quests.active.length, mapTasks: S.quests.mapTasks.length },
    hint: $('hint').hidden ? '' : $('hint').textContent, spawns: view.items.filter((it) => it.kind === 'spawn').length,
    bosses: view.items.filter((it) => it.kind === 'boss').length, pack: S.pack, faded: view.items.filter((it) => it.faded).length,
    auto: S.quests.auto, checked: S.quests.checked,
    friends: view.friends.map((f) => f.label + (f.close ? ' [close]' : '') + (f.stale ? ' [stale]' : '')),
    exitList: $('exit-list').hidden ? null : $('exit-list').textContent, exitsChip: $('st-exits').textContent, toast: $('toast').hidden ? '' : $('toast').textContent,
    span: Math.round(view.opts.span), indoor: zoom.inside, overview: zoom.overview, follow: view.opts.follow,
    edges: Array.from(document.querySelectorAll('.mm-edge')).map((e) => e.textContent), exitStrip: $('exit-strip').hidden ? null : Array.from($('exit-strip').children).map((c) => c.textContent),
    compact: $('app').classList.contains('compact') && $('app').classList.contains('locked'), placeNames: view.items.filter((it) => it.kind === 'place' && it.lbl && !it.lbl.classList.contains('mm-hide')).length,
    raid: S.raid, exits: view.items.filter((it) => it.kind === 'extract').map((it) => it.label), heading: view.heading == null ? null : +view.heading.toFixed(3),
    player: S.player, floor: view.floor, ppm: +view.ppm.toFixed(3), target: S.target ? (S.target.data.task ? S.target.data.task.name : S.target.data.title) : null, route: S.route, near: !$('near').hidden,
    size: [window.innerWidth, window.innerHeight], errors: S.errors,
  });

  boot().catch((e) => S.errors.push('boot: ' + (e && e.message)));
})();
