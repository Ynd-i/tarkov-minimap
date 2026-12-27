'use strict';
// The order to do a map's quests in, and what to bring for them. Pure: no Electron, no disk.
//
// Every open, required requirement that has a place becomes one point: the place itself, or, where
// any of several places will do (any fuel truck, an item that can lie on several shelves), the one
// that fits best on the way. Points close together make one stop. The order of the stops is the
// shortest way from where the raid started, through all of them, to an exit; without a start (before
// the raid) it is the shortest way through them, whichever end comes first. Distances are straight
// lines: walls, rivers and locked doors are not known.

const { standingOf } = require('./plan.js');

const STOP_SPAN = 75;    // metres: the furthest two points of one stop may be apart
const EXACT_MAX = 10;    // up to this many stops the order is the true optimum
const NAME_REACH = 90;   // metres: a stop is named after a place on the map no further than this
const DETOUR = { B: 200, C: 100 }; // metres a quest of a lower tier may add to the way before it is left out
const WRONG = 1e6;       // what doing two stops in an impossible order costs

const dist = (a, b) => Math.hypot(a.x - b.x, a.z - b.z);
const asSet = (v) => (v instanceof Set ? v : new Set(v || []));
const pointKey = (p) => Math.round(p.x) + ':' + Math.round(p.z);

// Open, required requirements: { task, obj }
function openObjectives(tasks, done) {
  const out = [];
  for (const task of tasks || []) for (const obj of task.objectives || []) if (!obj.optional && !done.has(obj.id)) out.push({ task, obj });
  return out;
}

function centre(pts) {
  return { x: pts.reduce((s, p) => s + p.x, 0) / pts.length, z: pts.reduce((s, p) => s + p.z, 0) / pts.length };
}

// picks: [{ task, obj, p }] -> stops [{ x, z, picks }]
function cluster(picks) {
  let groups = picks.map((k) => [k]);
  for (;;) {
    let best = null;
    for (let i = 0; i < groups.length; i++) for (let j = i + 1; j < groups.length; j++) {
      let far = 0;
      for (const a of groups[i]) for (const b of groups[j]) far = Math.max(far, dist(a.p, b.p));
      if (far <= STOP_SPAN && (!best || far < best.far)) best = { i, j, far };
    }
    if (!best) break;
    groups[best.i] = groups[best.i].concat(groups[best.j]);
    groups.splice(best.j, 1);
  }
  return groups.map((g) => Object.assign(centre(g.map((k) => k.p)), { picks: g }));
}

// A quest item has to be found before it can be placed: [i, j] = stop i before stop j.
function mustPrecede(stops) {
  const at = new Map();
  stops.forEach((s, i) => s.picks.forEach((k) => { if (k.obj.type === 'findQuestItem' && k.obj.qid) at.set(k.obj.qid, i); }));
  const out = [];
  stops.forEach((s, j) => s.picks.forEach((k) => {
    if (k.obj.type !== 'plantQuestItem' || !at.has(k.obj.qid)) return;
    if (at.get(k.obj.qid) !== j) out.push([at.get(k.obj.qid), j]);
  }));
  return out;
}

const exitCost = (p, exits) => (exits.length ? Math.min(...exits.map((e) => dist(p, e))) : 0);

function orderCost(order, start, stops, exits, before) {
  let sum = 0, prev = start;
  for (const i of order) { if (prev) sum += dist(prev, stops[i]); prev = stops[i]; }
  if (order.length) sum += exitCost(stops[order[order.length - 1]], exits);
  if (before.length) {
    const pos = []; order.forEach((s, i) => { pos[s] = i; });
    for (const [a, b] of before) if (pos[a] > pos[b]) sum += WRONG;
  }
  return sum;
}

// Every subset, every last stop (Held-Karp).
function solveExact(start, stops, exits, before) {
  const n = stops.length, full = (1 << n) - 1;
  const need = new Array(n).fill(0);
  for (const [a, b] of before) need[b] |= 1 << a;
  const cost = new Float64Array((full + 1) * n).fill(Infinity), from = new Int8Array((full + 1) * n).fill(-1);
  for (let i = 0; i < n; i++) if (!need[i]) cost[(1 << i) * n + i] = start ? dist(start, stops[i]) : 0;
  for (let set = 1; set <= full; set++) for (let last = 0; last < n; last++) {
    const c = cost[set * n + last];
    if (!isFinite(c)) continue;
    for (let i = 0; i < n; i++) {
      if (set & (1 << i) || (need[i] & set) !== need[i]) continue;
      const to = (set | (1 << i)) * n + i, d = c + dist(stops[last], stops[i]);
      if (d < cost[to]) { cost[to] = d; from[to] = last; }
    }
  }
  let best = -1, bestCost = Infinity;
  for (let i = 0; i < n; i++) { const c = cost[full * n + i] + exitCost(stops[i], exits); if (c < bestCost) { bestCost = c; best = i; } }
  if (best < 0) return null; // the rules contradict each other
  const order = [];
  for (let set = full, last = best; last >= 0;) { order.unshift(last); const p = from[set * n + last]; set &= ~(1 << last); last = p; }
  return order;
}

// Nearest next, then turning stretches round and moving single stops while that helps.
function solveNear(start, stops, exits, before) {
  const n = stops.length;
  let best = null, bestCost = Infinity;
  // many stops: only a few of the possible first ones are tried
  const tries = start ? Array.from(stops.keys()).sort((a, b) => dist(start, stops[a]) - dist(start, stops[b])) : Array.from(stops.keys());
  const few = n <= 14 ? tries : start ? tries.slice(0, 4) : tries.filter((_, i) => i % Math.ceil(n / 4) === 0);
  for (const first of few) {
    let order = [first];
    const left = new Set(stops.keys()); left.delete(first);
    while (left.size) {
      const at = stops[order[order.length - 1]];
      let next = -1;
      for (const i of left) if (next < 0 || dist(at, stops[i]) < dist(at, stops[next])) next = i;
      order.push(next); left.delete(next);
    }
    let cost = orderCost(order, start, stops, exits, before);
    for (let better = true; better;) {
      better = false;
      const attempt = (o) => { const c = orderCost(o, start, stops, exits, before); if (c < cost - 1e-6) { cost = c; order = o; better = true; } };
      for (let i = 0; i < n; i++) for (let j = i + 1; j < n; j++) attempt(order.slice(0, i).concat(order.slice(i, j + 1).reverse(), order.slice(j + 1)));
      for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) { const o = order.slice(); const [m] = o.splice(i, 1); o.splice(j, 0, m); attempt(o); }
    }
    if (cost < bestCost) { bestCost = cost; best = order; }
  }
  return best;
}

function solve(start, stops, exits) {
  if (!stops.length) return { stops: [], cost: 0 };
  const before = mustPrecede(stops);
  const order = (stops.length <= EXACT_MAX && solveExact(start, stops, exits, before)) || solveNear(start, stops, exits, before);
  return { stops: order.map((i) => stops[i]), cost: orderCost(order, start, stops, exits, before) };
}

function placeName(stop, labels) {
  let best = null;
  for (const l of labels || []) { const d = dist(stop, l); if (d <= NAME_REACH && (!best || d < best.d)) best = { d, text: l.text }; }
  return best ? best.text : stop.picks[0].task.name;
}

// How much longer the way gets by also going to p.
function detourOf(line, start, exits, p) {
  if (!line.length) return 0;
  const end = line[line.length - 1];
  let d = dist(end, p) + exitCost(p, exits) - exitCost(end, exits);
  if (!start) d = Math.min(d, dist(p, line[0]));
  for (let i = 1; i < line.length; i++) d = Math.min(d, dist(line[i - 1], p) + dist(p, line[i]) - dist(line[i - 1], line[i]));
  return Math.max(0, d);
}

// input: {
//   tasks    a map's quests in progress, as DataStore.mapQuests gives them
//   done     ids of the requirements already ticked off
//   start    { x, z } where the raid started, or null
//   exits    [{ id, name, x, z }] exits that can be used ([] = not known yet)
//   labels   [{ text, x, z }] place names of the map
// }
// -> { stops: [{ n, name, x, z, leg, objs: [{ id, task, x, y, z }] }], exit: { id, name, x, z, leg } | null, total }
function buildRoute(input) {
  const start = input.start || null, exits = input.exits || [];
  const fixed = [], choice = [];
  for (const o of openObjectives(input.tasks, asSet(input.done))) {
    const pts = o.obj.points || [];
    if (pts.length === 1) fixed.push(Object.assign({ p: pts[0] }, o)); else if (pts.length) choice.push(o);
  }
  choice.sort((a, b) => a.obj.points.length - b.obj.points.length);
  // first guess: of several places the one nearest to somewhere we go anyway
  const picks = fixed.slice();
  for (const o of choice) {
    const known = picks.map((k) => k.p).concat(start ? [start] : []);
    const near = (p) => (known.length ? Math.min(...known.map((q) => dist(p, q))) : 0);
    picks.push(Object.assign({ p: o.obj.points.reduce((a, b) => (near(b) < near(a) ? b : a)) }, o));
  }
  let now = picks, best = solve(start, cluster(now), exits);
  // then, with a way to go by, the place that costs the smallest detour
  for (let round = 0; round < 3 && choice.length; round++) {
    const next = fixed.slice();
    for (const o of choice) {
      // the way without this one: stops made only for it are left out
      const line = (start ? [start] : []).concat(best.stops.filter((s) => s.picks.some((k) => k.obj !== o.obj)));
      let pick = null;
      for (const p of o.obj.points) { const d = detourOf(line, start, exits, p); if (!pick || d < pick.d) pick = { d, p }; }
      next.push(Object.assign({ p: pick.p }, o));
    }
    const tried = solve(start, cluster(next), exits);
    if (!(tried.cost < best.cost - 1e-6)) break;
    best = tried; now = next;
  }
  // last, one choice at a time with the whole way worked out again: the few places with the smallest detour
  for (let round = 0, better = true; round < 3 && better && best.stops.length <= EXACT_MAX; round++) {
    better = false;
    for (const o of choice) {
      const rest = now.filter((k) => k.obj !== o.obj), cur = now.find((k) => k.obj === o.obj).p;
      const line = (start ? [start] : []).concat(best.stops.filter((s) => s.picks.some((k) => k.obj !== o.obj)));
      const few = o.obj.points.filter((p) => p !== cur).map((p) => ({ p, d: detourOf(line, start, exits, p) })).sort((a, b) => a.d - b.d).slice(0, 4);
      for (const { p } of few) {
        const next = rest.concat(Object.assign({ p }, o)), tried = solve(start, cluster(next), exits);
        if (tried.cost < best.cost - 1e-6) { best = tried; now = next; better = true; }
      }
    }
  }
  let prev = start;
  const stops = best.stops.map((s, i) => {
    const leg = prev ? Math.round(dist(prev, s)) : null;
    prev = s;
    return {
      n: i + 1, name: placeName(s, input.labels), x: Math.round(s.x * 10) / 10, z: Math.round(s.z * 10) / 10, leg,
      objs: s.picks.map((k) => ({ id: k.obj.id, task: k.task.id, x: k.p.x, y: k.p.y, z: k.p.z })),
    };
  });
  const out = { stops, exit: null, total: 0, cost: best.cost };
  setExit(out, exits);
  return out;
}

// What a quest is worth: a point for every 0.01 of trader standing and every 2000 experience.
// The tiers are fixed, not relative to the other quests, so a letter means the same on every map.
// The game's rewards come in steps (standing 0.03 / 0.1 / 0.25 / 0.75 / 1.5, experience 3000 /
// 10 000 / 28 000 / 65 000): S is 0.75 standing and up, A 0.25 or 65 000 experience, B about 0.1.
const QUEST_TIERS = [['S', 60], ['A', 25], ['B', 10]];
const questTier = (value) => (QUEST_TIERS.find((t) => value >= t[1] - 1e-9) || ['C'])[0];
function rankQuests(tasks) {
  const list = (tasks || []).map((t) => ({ id: t.id, value: Math.round(1000 * standingOf(t) + (t.xp || 0) / 200) / 10, rep: standingOf(t), xp: t.xp || 0 }));
  for (const q of list) q.tier = questTier(q.value);
  return list.sort((a, b) => b.value - a.value || String(a.id).localeCompare(String(b.id)));
}

// The route by what the quests pay: those of tier S and A make the way, a lower one joins when it
// lies near enough to it. The player's own choice (picks: quest id -> 'in' | 'out') comes first.
// input: as for buildRoute, with picks
// -> buildRoute's result plus quests: [{ id, tier, value, rep, xp, in, pick, detour, placed }], best first
//    detour = metres the quest adds to the way (null where it has no place on the map)
function planRoute(input) {
  const picks = input.picks || {}, done = asSet(input.done);
  const byId = new Map((input.tasks || []).map((t) => [t.id, t]));
  const open = (input.tasks || []).filter((t) => t.objectives.some((o) => !o.optional && !done.has(o.id)));
  const quests = rankQuests(open).map((q) => Object.assign(q, {
    pick: picks[q.id] || null, detour: null, in: false,
    placed: byId.get(q.id).objectives.some((o) => !o.optional && !done.has(o.id) && (o.points || []).length > 0),
  }));
  const way = (list) => buildRoute(Object.assign({}, input, { tasks: list.map((q) => byId.get(q.id)) }));
  const wanted = quests.filter((q) => q.pick !== 'out');
  // quests without a place cost no way: they are always along
  let taken = wanted.filter((q) => !q.placed || q.pick === 'in' || q.tier === 'S' || q.tier === 'A');
  if (!taken.some((q) => q.placed)) {
    const first = wanted.find((q) => q.placed);
    if (first) taken = taken.concat(wanted.filter((q) => q.placed && q.tier === first.tier));
  }
  const start = input.start || null, exits = input.exits || [];
  let route = way(taken);
  let line = (start ? [start] : []).concat(route.stops);
  for (const q of quests) {
    if (taken.includes(q) || !q.placed) continue;
    // each of its places put in where it costs least
    const longer = line.slice();
    q.detour = 0;
    for (const o of byId.get(q.id).objectives) {
      if (o.optional || done.has(o.id) || !(o.points || []).length) continue;
      let pick = null;
      for (const p of o.points) { const d = detourOf(longer, start, exits, p); if (!pick || d < pick.d) pick = { d, p }; }
      q.detour += pick.d;
      let at = longer.length, least = Infinity;
      for (let i = start ? 1 : 0; i <= longer.length; i++) {
        const a = longer[i - 1], b = longer[i];
        const d = (a ? dist(a, pick.p) : 0) + (b ? dist(pick.p, b) : exitCost(pick.p, exits)) - (a && b ? dist(a, b) : a ? exitCost(a, exits) : 0);
        if (d < least) { least = d; at = i; }
      }
      longer.splice(at, 0, pick.p);
    }
    q.detour = Math.round(q.detour);
    if (q.pick === 'out' || q.detour > (DETOUR[q.tier] || 0)) continue;
    taken = taken.concat(q);
    line = longer;
  }
  if (line.length > route.stops.length + (start ? 1 : 0)) route = way(taken);
  for (const q of quests) q.in = taken.includes(q);
  return Object.assign(route, { quests });
}

// The exit nearest to the last stop. Kept while it can still be used.
function setExit(route, exits) {
  const last = route.stops[route.stops.length - 1];
  if (!last || !exits.length) route.exit = null;
  else if (!route.exit || !exits.some((e) => e.id === route.exit.id)) {
    const e = exits.reduce((a, b) => (dist(last, b) < dist(last, a) ? b : a));
    route.exit = { id: e.id, name: e.name, x: e.x, z: e.z, leg: Math.round(dist(last, e)) };
  }
  route.total = route.stops.reduce((s, q) => s + (q.leg || 0), 0) + (route.exit ? route.exit.leg : 0);
  return route;
}

// What to bring for a map's open quests:
//   items  [{ key, ids, n, stops }]  things to place, mark with or use; ids = any one of these will do
//   keys   [{ key, ids, n: 1, stops }]
//   gear   [{ task, obj, ids, from, to }]  quests that ask for a weapon, clothes or an hour of the day
function bringList(tasks, done, stops) {
  const at = {};
  for (const s of stops || []) for (const o of s.objs) at[o.id] = s.n;
  const items = new Map(), keys = new Map(), gear = [];
  const add = (map, kind, ids, n, stop) => {
    const key = kind + ':' + ids.slice().sort().join(',');
    const e = map.get(key) || { key, ids, n: 0, stops: [] };
    e.n = kind === 'k' ? 1 : e.n + n; // one key opens for every quest
    if (stop && !e.stops.includes(stop)) e.stops.push(stop);
    map.set(key, e);
  };
  for (const { task, obj } of openObjectives(tasks, asSet(done))) {
    const b = obj.bring;
    if (!b) continue;
    for (const g of b.keys || []) add(keys, 'k', g, 1, at[obj.id]);
    if (b.items) add(items, 'i', b.items, b.n || 1, at[obj.id]);
    if (b.gear || b.from != null) gear.push({ task: task.id, obj: obj.id, ids: b.gear || [], from: b.from, to: b.to });
  }
  const byStop = (a, b) => (Math.min(...a.stops, 99) - Math.min(...b.stops, 99));
  const list = (m) => Array.from(m.values()).map((e) => Object.assign(e, { stops: e.stops.sort((a, b) => a - b) })).sort(byStop);
  return { items: list(items), keys: list(keys), gear };
}

module.exports = { buildRoute, planRoute, rankQuests, bringList, setExit, pointKey, openObjectives, STOP_SPAN };
