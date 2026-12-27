'use strict';
// Rebuilds which quests are in progress from the game's "quest started / failed / finished" log
// messages, separately for each session mode (Regular, Pve, PvpSeason), and layers the user's
// manual corrections on top.

class QuestTracker {
  constructor() {
    this.profiles = {};      // mode -> { status: Map(id -> { s, t }), wipeAt }
    this.seenMsg = new Set(); // chat message ids already applied (the game can deliver one twice)
    this.restartable = new Set(); // quests the game lets you take again after failing
    this.known = new Set();       // quest ids present in the quest data (daily tasks are not)
    this.needs = new Map();       // quest id -> quests that must be completed before it can be accepted
  }

  profile(mode) {
    if (!this.profiles[mode]) this.profiles[mode] = { status: new Map(), wipeAt: 0 };
    return this.profiles[mode];
  }

  reset() {
    this.profiles = {};
    this.seenMsg = new Set();
  }

  // ev: { t, type: 'started'|'failed'|'finished', id, msgId }  -> true if anything changed
  apply(ev, mode) {
    if (ev.msgId) {
      if (this.seenMsg.has(ev.msgId)) return false;
      this.seenMsg.add(ev.msgId);
    }
    const p = this.profile(mode);
    const cur = p.status.get(ev.id);
    if (ev.type === 'started') {
      // Accepting a quest that is already running or done means the character was reset
      // (wipe / prestige): everything recorded before that no longer applies. Only regular
      // quests count as evidence; daily and repeatable tasks come back under the same id.
      if (cur && (cur.s === 'active' || cur.s === 'completed') && this.known.has(ev.id) && !this.restartable.has(ev.id)) {
        p.status = new Map();
        p.wipeAt = ev.t;
      }
      p.status.set(ev.id, { s: 'active', t: ev.t });
    } else if (ev.type === 'finished') {
      p.status.set(ev.id, { s: 'completed', t: ev.t });
    } else if (ev.type === 'failed') {
      p.status.set(ev.id, { s: 'failed', t: ev.t });
    } else {
      return false;
    }
    return true;
  }

  // Quests still recorded as running although a quest that requires them to be completed was
  // accepted afterwards: the "finished" message never reached the logs (game closed, played on
  // another PC, log folder cleaned). They count as completed.
  impliedDone(mode) {
    const p = this.profile(mode);
    const out = new Set();
    if (!this.needs.size) return out;
    const later = Array.from(p.status).filter(([, st]) => st.s === 'active' || st.s === 'completed').sort((a, b) => b[1].t - a[1].t);
    const seen = new Set();
    for (const [start, st] of later) {
      const stack = [start];
      while (stack.length) {
        for (const pre of this.needs.get(stack.pop()) || []) {
          if (seen.has(pre)) continue; // already reached from a quest accepted even later
          seen.add(pre);
          const ps = p.status.get(pre);
          if (ps && ps.s === 'active' && ps.t <= st.t) out.add(pre);
          stack.push(pre);
        }
      }
    }
    return out;
  }

  // manual: { [questId]: { on: boolean, t: ms } }   (mutated: stale entries are dropped)
  // known:  Set of quest ids that exist in the quest data (daily tasks are not in it)
  activeIds(mode, manual, known) {
    const p = this.profile(mode);
    const ids = new Set();
    for (const [id, st] of p.status) if (st.s === 'active') ids.add(id);
    for (const id of this.impliedDone(mode)) ids.delete(id);
    for (const id of Object.keys(manual || {})) {
      const m = manual[id];
      const st = p.status.get(id);
      if ((st && st.t > m.t) || m.t < p.wipeAt) { delete manual[id]; continue; } // the game knows better by now
      if (m.on) ids.add(id); else ids.delete(id);
    }
    if (known && known.size) for (const id of Array.from(ids)) if (!known.has(id)) ids.delete(id);
    return ids;
  }

  completedIds(mode) {
    const out = new Set();
    for (const [id, st] of this.profile(mode).status) if (st.s === 'completed') out.add(id);
    for (const id of this.impliedDone(mode)) out.add(id);
    return out;
  }

  summary() {
    const out = {};
    for (const mode of Object.keys(this.profiles)) {
      const p = this.profiles[mode];
      let active = 0, completed = 0, failed = 0;
      for (const st of p.status.values()) {
        if (st.s === 'active') active++; else if (st.s === 'completed') completed++; else failed++;
      }
      out[mode] = { active, completed, failed, wipeAt: p.wipeAt };
    }
    return out;
  }
}

module.exports = { QuestTracker };
