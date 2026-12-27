'use strict';
// Which map to play next: a tier list of the maps by how much trader standing ("loyalty") the
// quests in progress pay there. Pure: works on the cached data set, no Electron, no disk.
//
// A quest counts for a map when it is in progress and still has a required (not optional)
// requirement open on that map. Requirements that belong to no map (hand in items, kills
// "anywhere") count for no map.
//
// What a quest is worth on one map is its reward times its `share`: the open requirements on that
// map divided by all its open requirements that belong to some map. A quest whose remaining work is
// all on one map counts in full there (it can be finished in that raid); one spread over three
// maps counts a third on each.
//
//   score = 100 x (sum of share x positive standing)  +  (sum of share x experience) / 100 000
//
// so 0.01 standing is one point and 100 000 experience is one point: standing decides, experience
// only separates maps that pay about the same standing. With a data set cached before rewards were
// kept (no standing or experience on any quest) the score is the sum of the shares instead, i.e.
// the number of quests that can be moved forward, and every entry says by: 'tasks'.
//
// Tiers are relative to the best map: S from 80 % of its score, A from 55 %, B from 30 %, else C.

const TIERS = [['S', 0.8], ['A', 0.55], ['B', 0.3]];
const r2 = (n) => Math.round(n * 100) / 100;
const r3 = (n) => Math.round(n * 1000) / 1000;
const asSet = (v) => (v instanceof Set ? v : new Set(v || []));

// The sum of what a quest adds to trader standing (what it takes away from another is left out).
function standingOf(task) {
  let sum = 0;
  for (const r of task.rep || []) if (r && r.standing > 0) sum += r.standing;
  return r3(sum);
}

function tierOf(score, best) {
  if (!(best > 0)) return 'C';
  for (const [name, share] of TIERS) if (score >= share * best - 1e-9) return name;
  return 'C';
}

// Does a requirement belong to one of these API maps?
function onMap(objective, ids) {
  if ((objective.maps || []).some((id) => ids.has(id))) return true;
  if ((objective.zones || []).some((z) => ids.has(z.map))) return true;
  return (objective.locs || []).some((l) => ids.has(l.map));
}

// The quests in progress with their open required requirements, per map key.
function openWork(input) {
  const active = asSet(input.active);
  const done = asSet(input.done);
  const want = input.trader == null || input.trader === '' ? null : asSet(Array.isArray(input.trader) ? input.trader : [input.trader]);
  const maps = (input.maps || []).map((m) => ({ key: m.key, name: m.name, ids: asSet(m.ids) }));
  const out = [];
  for (const task of input.tasks || []) {
    if (!active.has(task.id)) continue;
    const rep = standingOf(task);
    if (input.onlyRep && !(rep > 0)) continue;
    // a trader filter keeps the trader's own quests and the quests that pay standing with them
    if (want && !want.has(task.trader) && !(task.rep || []).some((r) => r.standing > 0 && want.has(r.trader))) continue;
    const required = (task.objectives || []).filter((o) => !o.optional);
    const per = [];
    let placed = 0; // open requirements that belong to some map
    for (const m of maps) {
      const here = required.filter((o) => onMap(o, m.ids));
      const open = here.filter((o) => !done.has(o.id));
      if (open.length) { per.push({ map: m, open, total: here.length }); placed += open.length; }
    }
    if (per.length) out.push({ task, rep, per, placed });
  }
  return out;
}

// input: {
//   tasks    the data set's tasks (see data.js buildDataset)
//   maps     [{ key, name, ids }] the maps as the app keys them, each with the API map ids it draws
//   active   ids of the quests in progress (Set or array)
//   done     ids of the requirements already ticked off (Set or array)
//   trader   optional: a trader name, or several, to keep only their quests
//   onlyRep  optional: true keeps only quests that pay trader standing
// }
// Returns, best map first:
//   [{ key, name, tier, score, rep, xp, by, finishable,
//      tasks: [{ id, name, trader, level, kappa, rep, repOwn, xp, open, total, share, finishHere, objectives: [{ id, text }] }] }]
//     rep         sum of the positive standing of the map's open quests (each counted in full)
//     xp          sum of their experience (each counted in full)
//     finishable  how many of them have all their remaining map work on this map
//     by          'standing' (score as described above) or 'tasks' (no reward data in the data set)
//   task: rep = positive standing it pays, repOwn = standing with its own trader, open / total =
//   required requirements on this map still open / in all, share = see above.
function planMaps(input) {
  const work = openWork(input || {});
  const paid = work.some((w) => w.rep > 0 || w.task.xp > 0);
  const by = new Map();
  for (const w of work) {
    for (const p of w.per) {
      let entry = by.get(p.map.key);
      if (!entry) { entry = { key: p.map.key, name: p.map.name, tier: 'C', score: 0, rep: 0, xp: 0, by: paid ? 'standing' : 'tasks', finishable: 0, tasks: [] }; by.set(p.map.key, entry); }
      const share = p.open.length / w.placed;
      const xp = w.task.xp || 0;
      entry.score += paid ? 100 * share * w.rep + (share * xp) / 100000 : share;
      entry.rep += w.rep;
      entry.xp += xp;
      if (share === 1) entry.finishable++;
      entry.tasks.push({
        id: w.task.id, name: w.task.name, trader: w.task.trader, level: w.task.level || 0, kappa: !!w.task.kappa,
        rep: w.rep, repOwn: w.task.repOwn || 0, xp,
        open: p.open.length, total: p.total, share: r2(share), finishHere: share === 1,
        objectives: p.open.map((o) => ({ id: o.id, text: o.text })),
      });
    }
  }
  const out = Array.from(by.values());
  for (const e of out) {
    e.score = r3(e.score);
    e.rep = r3(e.rep);
    e.tasks.sort((a, b) => b.rep - a.rep || b.xp - a.xp || a.name.localeCompare(b.name));
  }
  out.sort((a, b) => b.score - a.score || b.xp - a.xp || a.name.localeCompare(b.name));
  const best = out.length ? out[0].score : 0;
  for (const e of out) e.tier = tierOf(e.score, best);
  return out;
}

// The traders that have open work somewhere, for a trader filter:
//   [{ trader, tasks, rep }]  tasks = their quests in progress with open map work, rep = the
//   positive standing those pay with this trader. Most standing first.
// (input as for planMaps; its own trader / onlyRep filters are not applied.)
function planTraders(input) {
  const work = openWork(Object.assign({}, input || {}, { trader: null, onlyRep: false }));
  const by = new Map();
  const at = (name) => {
    if (!by.has(name)) by.set(name, { trader: name, tasks: 0, rep: 0 });
    return by.get(name);
  };
  for (const w of work) {
    if (w.task.trader) at(w.task.trader).tasks++;
    for (const r of w.task.rep || []) if (r.standing > 0 && r.trader) at(r.trader).rep += r.standing;
  }
  return Array.from(by.values())
    .map((t) => ({ trader: t.trader, tasks: t.tasks, rep: r3(t.rep) }))
    .sort((a, b) => b.rep - a.rep || b.tasks - a.tasks || a.trader.localeCompare(b.trader));
}

module.exports = { planMaps, planTraders, standingOf, tierOf, TIERS };
