// The quest route in the window: the "Ruta" tab (which map, which quests, what to bring, the way),
// the numbered stops on the map, the card with the next stop and the border that blinks near one.
// The order itself is worked out in src/route.js.
(function () {
  'use strict';
  const NEAR_BLINK_MS = 12000; // the border blinks this long on arrival, then stays on
  const SEGS = [['quests', 'Misiones'], ['pack', 'Qué llevar'], ['steps', 'Recorrido']];
  const meters = (d) => (d >= 1000 ? (d / 1000).toFixed(1).replace('.', ',') + ' km' : Math.round(d) + ' m');
  const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);
  const rep = (v) => '+' + (Math.round(v * 100) / 100).toFixed(2).replace('.', ',');
  const markKey = (id, p) => id + ':' + Math.round(p.x) + ':' + Math.round(p.z);

  window.MMRouteUI = function (ctx) {
    const { mm, S, view, $, el, dist2, toast, playerHere, inRaid } = ctx;
    const ui = { key: null, data: null, seg: 'quests', sel: null, plan: [], seq: 0, mini: null, miniKey: null, near: null, nearT: 0 };
    let marks = new Map(), going = new Set();

    // ---- small parts ----
    const itemName = (d, id) => (d.items[id] && (d.items[id].name || d.items[id].short)) || 'Objeto';
    const itemShort = (d, id) => (d.items[id] && (d.items[id].short || d.items[id].name)) || '';
    function icon(d, ids, cls) {
      const img = el('img', cls || 'r-img');
      img.alt = ''; img.draggable = false;
      img.title = ids.slice(0, 6).map((id) => itemName(d, id)).join('\n') + (ids.length > 6 ? '\ny ' + (ids.length - 6) + ' más' : '');
      img.addEventListener('error', () => { img.style.visibility = 'hidden'; });
      img.src = 'mmtile://assets.tarkov.dev/' + ids[0] + '-icon.webp';
      return img;
    }
    const num = (n, done) => el('i', 'r-num' + (done ? ' done' : ''), done ? '\u2713' : String(n));
    const icons = (bring) => (bring ? (bring.keys || []).concat(bring.items ? [bring.items] : [], (bring.gear || []).slice(0, 3).map((id) => [id])) : []);
    const hours = (b) => (b && b.from != null ? 'De ' + b.from + ':00 a ' + b.to + ':00' : '');

    function strip(d, bring) {
      const box = el('div', 'r-strip');
      const list = bring.items.concat(bring.keys);
      const gear = Array.from(new Set(bring.gear.filter((g) => g.ids.length).map((g) => g.ids[0]))).map((id) => ({ ids: [id], n: 1 }));
      const all = list.concat(gear);
      if (!all.length) { box.appendChild(el('span', 'r-mut', 'No hace falta llevar nada')); return box; }
      box.appendChild(el('span', 'r-mut', 'Llevar'));
      for (const b of all.slice(0, 10)) {
        const c = el('span', 'r-cell');
        c.appendChild(icon(d, b.ids));
        if (b.n > 1) c.appendChild(el('b', null, 'x' + b.n));
        box.appendChild(c);
      }
      if (all.length > 10) box.appendChild(el('span', 'r-mut', '+' + (all.length - 10)));
      return box;
    }

    // ---- data ----
    // The route of the map on screen (drawn on it) and of the map opened in the panel.
    async function refresh() {
      const seq = ++ui.seq, key = S.map.key;
      const here = key && S.bundle ? await mm.getRoute(key) : null;
      const open = ui.key ? (ui.key === key ? here : await mm.getRoute(ui.key)) : null;
      if (seq !== ui.seq) return;
      S.route = here; ui.data = open;
      marks = new Map(); going = new Set();
      if (here) {
        for (const q of here.quests) if (q.in) going.add(q.id);
        for (const s of here.stops) for (const o of s.objs) if (!o.done) marks.set(markKey(o.id, o), s.n);
      }
      drawLine();
      ctx.rebuildItems();
      if (!$('panel-quests').hidden && S.tab === 'plan') render();
    }
    function drawLine() {
      const r = S.route;
      if (!r || !S.settings.show.route || !S.bundle || S.bundle.key !== r.key) { view.setRoute(null); return; }
      const left = r.stops.filter((s) => !s.done);
      const pts = left.map((s) => [s.x, s.z]);
      if (r.exit && left.length) pts.push([r.exit.x, r.exit.z]);
      view.setRoute(pts);
    }
    const markFor = (id, p) => (S.settings.show.route ? marks.get(markKey(id, p)) || 0 : 0);
    const isOut = (task) => !!(S.route && S.settings.show.route && S.route.quests.some((q) => q.id === task.id && !q.in));

    // ---- the next stop: card and border ----
    const next = () => (S.route && S.route.live && S.settings.show.route ? S.route.stops.find((s) => !s.done) || null : null);
    // which of the map's quest markers lead there
    function targets(all) {
      const s = next();
      if (!s) return null;
      const ids = new Set(s.objs.filter((o) => !o.done).map((o) => markKey(o.id, o)));
      const hit = all.filter((it) => ids.has(markKey(it.data.obj.id, it)));
      return hit.length ? hit : null;
    }
    function exitTarget() {
      const r = S.route;
      if (!r || !r.live || !S.settings.show.route || !r.stops.length || next() || !r.exit) return null;
      return view.items.find((it) => it.id === 'ex:' + r.exit.id && it.cls.indexOf('scav') < 0) || null;
    }
    // Fills the card when it leads to a stop; false when it is an ordinary destination.
    function card(target) {
      const chip = $('target'), s = next();
      const on = !!(s && target && target.kind === 'quest' && s.objs.some((o) => markKey(o.id, o) === markKey(target.data.obj.id, target)));
      chip.classList.toggle('route', on);
      $('t-num').hidden = !on; $('t-bring').hidden = !on; $('t-then').hidden = !on;
      if (!on) return false;
      const r = S.route, open = s.objs.filter((o) => !o.done && r.objs[o.id]);
      $('t-num').textContent = String(s.n);
      $('t-name').textContent = s.name;
      const at = ui.near && open.some((o) => o.id === ui.near.data.obj.id) ? ui.near.data.obj : target.data.obj;
      $('t-text').textContent = at.text;
      const sig = s.n + '|' + open.map((o) => o.id).join() + '|' + r.stops.length + '|' + Object.keys(r.items).filter((id) => r.items[id].name).length;
      if (ui.cardSig === sig) return true;
      ui.cardSig = sig;
      const box = $('t-bring'); box.textContent = '';
      const seen = new Set();
      for (const o of open) for (const ids of icons(r.objs[o.id].bring)) {
        if (seen.has(ids[0]) || seen.size >= 8) continue;
        seen.add(ids[0]);
        const c = el('span', 't-it');
        c.append(icon(r, ids), el('small', null, itemShort(r, ids[0])));
        box.appendChild(c);
      }
      box.hidden = !seen.size;
      const then = $('t-then'); then.textContent = '';
      const after = r.stops.find((q) => !q.done && q.n > s.n);
      if (after) then.append(el('span', null, 'Después'), num(after.n), el('span', 't-place', after.name));
      else if (r.exit) then.append(el('span', null, 'Después, salida:'), el('span', 't-place exit', r.exit.name));
      else then.hidden = true;
      return true;
    }
    // The border blinks when a place of a quest that is on the route is near.
    function nearCheck() {
      const p = playerHere(), box = $('near');
      let hit = null;
      if (p && inRaid() && S.settings.nearAlert !== false && S.route && S.route.live) {
        const reach = +S.settings.nearMeters || 40;
        for (const it of view.items) {
          if (it.kind !== 'quest' || it.faded || it.data.obj.optional || !going.has(it.data.task.id)) continue;
          const d = dist2(it, p);
          // once near, it stays near until clearly left: the position between screenshots wavers
          if (d <= reach * (ui.near && ui.near.data.obj.id === it.data.obj.id ? 1.3 : 1) && (!hit || d < hit.d)) hit = { it, d };
        }
      }
      const now = Date.now();
      if (!hit) { ui.near = null; box.hidden = true; return; }
      const place = hit.it.data.obj.id;
      if (!ui.near) { ui.nearSeen = new Set(); ui.nearT = now; }
      else if (!ui.nearSeen.has(place)) ui.nearT = now; // a second one close by
      ui.nearSeen.add(place);
      ui.near = hit.it;
      box.hidden = false;
      box.classList.toggle('blink', now - ui.nearT < NEAR_BLINK_MS);
    }

    // ---- the tab ----
    async function open(key) {
      ui.key = key; ui.sel = null; ui.data = null;
      if (S.route && S.route.key === key && S.route.live) ui.seg = 'steps'; else ui.seg = 'quests';
      ui.data = await mm.getRoute(key);
      render();
    }
    async function show() {
      if (ui.auto !== (S.route && S.route.live ? S.route.key : null)) {
        // in a raid the tab opens on that raid's route
        ui.auto = S.route && S.route.live ? S.route.key : null;
        if (ui.auto) { ui.key = ui.auto; ui.seg = 'steps'; ui.data = S.route; }
      }
      if (!ui.key) ui.plan = await mm.getPlan();
      if (S.tab === 'plan') render();
    }
    function render() {
      const box = $('q-plan'), body = $('r-body');
      const keep = body ? body.scrollTop : 0;
      box.textContent = '';
      box.classList.toggle('r-open', !!ui.key);
      if (!ui.key) return renderMaps(box);
      if (!ui.data) { box.appendChild(el('div', 'empty', 'Calculando la ruta')); return; }
      renderHead(box);
      const mapBox = ui.seg !== 'pack' ? miniBox() : null;
      if (mapBox) box.appendChild(mapBox);
      const list = el('div', 'r-body'); list.id = 'r-body';
      box.appendChild(list);
      if (ui.seg === 'quests') renderQuestList(list);
      else if (ui.seg === 'pack') renderPack(list, box);
      else renderSteps(list);
      list.scrollTop = keep;
      if (mapBox) drawMini();
    }

    function renderMaps(box) {
      if (!ui.plan.length) {
        box.appendChild(el('div', 'empty', 'Ninguna misión activa tiene algo que hacer en un mapa. Las que aceptes en el juego aparecen aquí solas.'));
        return;
      }
      ui.plan.forEach((m, i) => {
        const row = el('button', 'r-map' + (i ? '' : ' first'));
        const head = el('div', 'r-line');
        head.append(el('span', 'tier ' + m.tier, m.tier), el('b', null, m.name), el('span', 'r-mut', plural(m.tasks.length, 'misión', 'misiones') + (m.stops ? ', ' + plural(m.stops, 'parada', 'paradas') : '')));
        if (m.rep > 0) head.appendChild(el('span', 'r-rep', rep(m.rep)));
        row.append(head, strip(m, m.bring));
        if (!i) {
          const cta = el('div', 'r-cta');
          cta.append(el('span', null, 'Es el mapa que más te da ahora'), el('span', 'r-btn main', 'Preparar ruta'));
          row.appendChild(cta);
        }
        row.addEventListener('click', () => open(m.key));
        box.appendChild(row);
      });
    }

    function renderHead(box) {
      const d = ui.data;
      const head = el('div', 'r-head');
      const back = el('button', 'ib'); back.title = 'Volver a los mapas';
      back.innerHTML = '<svg viewBox="0 0 16 16" class="ic"><path d="M10 3 5 8l5 5"/></svg>';
      back.addEventListener('click', () => { ui.key = null; show(); });
      const n = d.quests.filter((q) => q.in && !q.done).length;
      head.append(back, el('b', null, d.name), el('span', 'r-mut', plural(n, 'misión', 'misiones') + ' en ' + plural(d.stops.length, 'parada', 'paradas')));
      const seg = el('div', 'r-seg');
      const packed = new Set(d.packed), all = d.bring.items.concat(d.bring.keys);
      const extra = { quests: d.quests.filter((q) => q.in).length + ' de ' + d.quests.length, pack: all.length ? all.filter((b) => packed.has(b.key)).length + ' de ' + all.length : '', steps: d.total ? meters(d.total) : '' };
      for (const [id, name] of SEGS) {
        const b = el('button', ui.seg === id ? 'on' : '', name);
        if (extra[id]) b.append(' ', el('em', null, extra[id]));
        b.addEventListener('click', () => { ui.seg = id; ui.sel = null; const l = $('r-body'); if (l) l.scrollTop = 0; render(); });
        seg.appendChild(b);
      }
      box.append(head, seg);
    }

    // Which quests make the route. A click shows what the quest asks for, here and on the map.
    function renderQuestList(box) {
      const d = ui.data;
      if (!d.quests.length) { box.appendChild(el('div', 'empty', 'Todo hecho en este mapa.')); return; }
      box.appendChild(el('p', 'r-note', 'Primero las que más lealtad y experiencia dan. Las de tier bajo entran si quedan de camino. Pulsa una para ver qué pide.'));
      for (const q of d.quests) {
        const sel = ui.sel === q.id;
        const card = el('div', 'r-quest' + (q.in ? '' : ' out') + (sel ? ' sel' : ''));
        const row = el('div', 'r-line');
        const name = el('button', 'r-name');
        name.append(el('b', null, q.name), el('small', null, [q.trader, q.rep > 0 ? rep(q.rep) : '', q.xp ? Math.round(q.xp / 1000) + 'k de experiencia' : ''].filter(Boolean).join(', ')));
        name.setAttribute('aria-expanded', String(sel));
        name.addEventListener('click', () => { ui.sel = sel ? null : q.id; render(); const c = document.querySelector('.r-quest.sel'); if (c) c.scrollIntoView({ block: 'nearest' }); });
        const sw = el('input', 'sw'); sw.type = 'checkbox'; sw.checked = q.in;
        sw.title = q.in ? 'Quitar de la ruta' : 'Meter en la ruta';
        sw.setAttribute('aria-label', sw.title + ': ' + q.name);
        sw.addEventListener('change', () => mm.routePick(q.id, sw.checked ? 'in' : 'out'));
        row.append(el('span', 'tier ' + q.tier, q.tier), name, sw);
        card.appendChild(row);
        if (!q.in) card.appendChild(el('div', 'r-why', (q.pick === 'out' ? 'La has quitado tú' : 'Fuera por ahora') + (q.detour != null ? ': añade ' + meters(q.detour) + ' al recorrido' : '')));
        if (sel) {
          for (const o of q.objs) card.appendChild(action(d, o.optional ? Object.assign({}, o, { text: 'Opcional: ' + o.text }) : o, null, o.done));
          if (!q.placed) card.appendChild(el('div', 'r-why', 'No tiene un sitio fijo en el mapa'));
          if (q.pick) {
            const auto = el('button', 'r-btn', 'Que decida la ruta');
            auto.addEventListener('click', () => mm.routePick(q.id, null));
            card.appendChild(auto);
          }
        }
        box.appendChild(card);
      }
    }

    // One thing to do: what it takes, the game's own words, the quest it belongs to.
    function action(d, o, task, done) {
      const row = el('div', 'r-act' + (done ? ' done' : ''));
      const list = icons(o.bring);
      const pics = el('span', 'r-pics');
      for (const ids of list) pics.appendChild(icon(d, ids));
      const text = el('span', 'r-text');
      text.appendChild(el('span', null, o.text));
      const b = o.bring || {};
      const need = (b.keys || []).map((g) => itemName(d, g[0])).concat(b.items ? [itemName(d, b.items[0]) + (b.items.length > 1 ? ' o similar' : '') + (b.n > 1 ? ' x' + b.n : '')] : []).filter((x) => x !== 'Objeto');
      if (!task && need.length) text.appendChild(el('small', 'need', 'Necesitas: ' + need.join(', ')));
      if (hours(b)) text.appendChild(el('small', 'need', hours(b)));
      if (o.many) text.appendChild(el('small', null, 'Puede estar en ' + o.many + ' sitios'));
      if (task) text.appendChild(el('small', null, task));
      if (list.length) row.appendChild(pics);
      row.appendChild(text);
      return row;
    }

    function renderPack(box, outer) {
      const d = ui.data, packed = new Set(d.packed);
      const groups = [['Objetos', d.bring.items], ['Llaves', d.bring.keys]];
      const all = d.bring.items.concat(d.bring.keys);
      if (!all.length && !d.bring.gear.length) { box.appendChild(el('div', 'empty', 'Para esta ruta no hace falta llevar nada especial.')); return; }
      for (const [title, list] of groups) {
        if (!list.length) continue;
        box.appendChild(el('h4', null, title));
        const grid = el('div', 'r-grid');
        for (const b of list) {
          const on = packed.has(b.key);
          const t = el('button', 'r-tile' + (on ? ' on' : ''));
          t.setAttribute('aria-pressed', String(on));
          const cell = el('span', 'r-box');
          const at = el('span', 'r-at');
          for (const n of b.stops.slice(0, 3)) at.appendChild(num(n));
          cell.append(icon(d, b.ids), at);
          if (b.n > 1) cell.appendChild(el('b', 'r-qty', 'x' + b.n));
          const tick = el('span', 'r-tick');
          tick.innerHTML = '<svg viewBox="0 0 12 12"><path d="M2.5 6.3 5 8.7 9.6 3.6"/></svg>';
          cell.appendChild(tick);
          t.append(cell, el('span', 'r-lbl', (b.key.startsWith('k:') ? itemShort(d, b.ids[0]) || 'Llave' : itemName(d, b.ids[0])) + (b.ids.length > 1 ? ' o similar' : '')));
          t.title = b.ids.slice(0, 8).map((id) => itemName(d, id)).join('\n');
          t.addEventListener('click', () => {
            d.packed = on ? d.packed.filter((k) => k !== b.key) : d.packed.concat(b.key);
            mm.packed(b.key, !on);
            render();
          });
          grid.appendChild(t);
        }
        box.appendChild(grid);
      }
      if (d.bring.gear.length) {
        box.appendChild(el('h4', null, 'Equipo que te piden'));
        for (const g of d.bring.gear) {
          const o = d.loose.find((x) => x.id === g.obj) || d.objs[g.obj];
          if (o) box.appendChild(action(d, o, o.task));
        }
      }
      if (!all.length) return;
      const miss = all.filter((b) => !packed.has(b.key));
      const priced = miss.filter((b) => (d.items[b.ids[0]] || {}).price);
      const sum = priced.reduce((s, b) => s + d.items[b.ids[0]].price * b.n, 0);
      const foot = el('div', 'r-foot'), text = el('span');
      text.appendChild(el('b', null, miss.length ? 'Te ' + (miss.length === 1 ? 'falta 1 cosa' : 'faltan ' + miss.length + ' cosas') : 'Lo llevas todo'));
      if (d.prices && sum) text.appendChild(el('small', null, 'Unos ' + (Math.round(sum / 1000) * 1000).toLocaleString('es-ES') + ' \u20bd en el mercadillo' + (miss.length > priced.length ? ', y ' + (miss.length - priced.length) + ' sin precio' : '')));
      const go = el('button', 'r-btn main', 'Ver recorrido');
      go.addEventListener('click', () => { ui.seg = 'steps'; render(); });
      foot.append(text, go);
      outer.appendChild(foot);
    }

    function renderSteps(box) {
      const d = ui.data;
      if (d.live) {
        const line = el('div', 'r-from');
        line.appendChild(el('span', null, d.from.here ? 'Calculada desde donde estabas' : d.from.secs > 60 ? 'Calculada desde tu primera captura' : 'Calculada desde tu spawn'));
        const b = el('button', 'r-btn', 'Recalcular desde aquí');
        b.addEventListener('click', () => mm.routeHere().then((ok) => { if (ok) toast('Ruta recalculada desde tu posición'); }));
        line.appendChild(b);
        box.appendChild(line);
      } else box.appendChild(el('p', 'r-note', 'Orden provisional. Al entrar, tu primera captura marca el spawn y la ruta y la salida se calculan desde ahí.'));
      if (S.map.key !== d.key) {
        const b = el('button', 'r-btn wide', 'Abrir ' + d.name + ' en el mapa');
        b.addEventListener('click', () => { mm.selectMap(d.key); ctx.closePanels(); });
        box.appendChild(b);
      }
      for (const s of d.stops) {
        const stop = el('div', 'r-stop' + (s.done ? ' done' : '') + (d.live && s.n === d.next ? ' next' : ''));
        const head = el('div', 'r-line');
        head.append(num(s.n, s.done), el('b', null, s.name));
        if (s.leg != null) head.appendChild(el('span', 'r-dist', meters(s.leg)));
        stop.appendChild(head);
        for (const o of s.objs) if (d.objs[o.id] && !(s.done && o.done)) stop.appendChild(action(d, d.objs[o.id], d.objs[o.id].task, o.done));
        box.appendChild(stop);
      }
      if (d.stops.length && d.exit) {
        const head = el('div', 'r-line r-exit');
        head.append(el('i', 'r-dot'), el('b', null, 'Salida: ' + d.exit.name), el('span', 'r-dist', meters(d.exit.leg)));
        box.appendChild(head);
      }
      if (d.loose.length) {
        box.appendChild(el('h4', null, 'Sin sitio fijo'));
        for (const o of d.loose) box.appendChild(action(d, o, o.task));
      }
      if (!d.stops.length && !d.loose.length) box.appendChild(el('div', 'empty', 'No hay ninguna misión en la ruta.'));
    }

    // ---- the small map above the list ----
    function miniBox() {
      if (!ui.miniEl) {
        ui.miniEl = el('div', 'r-mini');
        const host = el('div', 'map');
        ui.miniEl.appendChild(host);
        ui.mini = new window.MMMapView(host, { canWheel: () => false });
      }
      return ui.miniEl;
    }
    async function drawMini() {
      const d = ui.data, v = ui.mini;
      if (ui.miniKey !== d.key) {
        ui.miniKey = d.key;
        const bundle = S.bundle && S.bundle.key === d.key ? S.bundle : await mm.getMap(d.key);
        if (ui.miniKey !== d.key || !bundle) return;
        v.setOptions({ follow: false, rotate: false, style: S.settings.style, placeZoom: false, show: { labels: true, questLabels: false, extractLabels: true } });
        v.setMap(bundle);
      }
      if (!v.bundle || v.bundle.key !== ui.data.key) return;
      paintMini();
    }
    function paintMini() {
      const d = ui.data, v = ui.mini, items = [], fit = [];
      const quest = ui.seg === 'quests' && ui.sel ? d.quests.find((q) => q.id === ui.sel) : null;
      const chosen = quest ? quest.objs.filter((o) => !o.optional && !o.done).flatMap((o) => o.points) : [];
      const show = chosen.length > 0;
      (v.def.labels || []).forEach((l, i) => items.push({ id: 'pl' + i, kind: 'place', x: l.x, z: l.z, label: l.text, noFloor: true }));
      for (const s of d.stops) {
        items.push({ id: 's' + s.n, kind: 'quest', cls: 'stop' + (show ? ' dim' : '') + (s.done ? ' checked' : ''), x: s.x, z: s.z, noFloor: true, glyph: s.done ? '\u2713' : String(s.n) });
        if (!show) fit.push(s);
      }
      if (d.exit) { items.push({ id: 'exit', kind: 'extract', cls: 'pmc', x: d.exit.x, z: d.exit.z, noFloor: true, label: d.exit.name }); if (!show) fit.push(d.exit); }
      if (d.from) { items.push({ id: 'from', kind: 'start', x: d.from.x, z: d.from.z, noFloor: true, label: 'Spawn' }); if (!show) fit.push(d.from); }
      chosen.forEach((p, i) => { items.push({ id: 'c' + i, kind: 'quest', cls: 'pick', x: p.x, z: p.z, noFloor: true, outline: p.outline }); fit.push(p); });
      const line = (d.from ? [[d.from.x, d.from.z]] : []).concat(d.stops.map((s) => [s.x, s.z]), d.exit ? [[d.exit.x, d.exit.z]] : []);
      v.setRoute(line, show ? 'dim' : '');
      v.setItems(items);
      v.fitTo(fit, show ? 260 : 180);
    }

    return { refresh, drawLine, show, render, card, targets, exitTarget, nearCheck, markFor, isOut, ui, open };
  };
})();
