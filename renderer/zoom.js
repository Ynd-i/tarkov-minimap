// Raid camera preferences. The last confirmed location and the chosen zoom
// are separate: leaving a building need not undo the zoom on entry.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.MMRaidZoom = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // Metres across the shorter side of the window, from small interiors to open maps.
  const RAID_SPAN = {
    'the-labyrinth': 80, icebreaker: 80, factory: 95, 'the-lab': 120, 'end-of-the-line': 140, 'ground-zero': 145,
    interchange: 175, 'streets-of-tarkov': 175, reserve: 200, customs: 200, terminal: 200, shoreline: 265, lighthouse: 265, woods: 295,
  };

  return class RaidZoom {
    configure(settings, key, raid) {
      const start = raid?.startT || null;
      const enabled = settings.autoZoom !== false;
      const fitAtEnd = !!(enabled && raid?.endT && settings.zoomOnEnd);
      // Refit once even if the user was already browsing a fitted view by hand.
      const refit = (this.enabled && !enabled) || (fitAtEnd && !this.fitAtEnd);
      this.enabled = enabled;
      const span = settings.raidView === 'auto' ? RAID_SPAN[key] || 200 : +settings.raidView || 0;
      this.raidSpan = span;
      this.indoorSpan = span > 120 ? Math.min(span * 0.6, 110) : span;
      this.fitOutside = !enabled || settings.zoomOnStart === false;
      this.fitAtEnd = fitAtEnd;
      // Short views are already close. They still make useful indoor targets
      // if the user wants the entire map outside.
      this.buildings = span > 120 || (this.fitOutside && span > 0);
      this.enter = enabled && this.buildings && settings.indoorZoom !== false;
      this.leave = enabled && this.buildings && settings.outdoorZoom !== false;
      this.watch = !!(start && !raid.endT && (this.enter || this.leave));
      if (key !== this.key || start !== this.start || !(this.enter || this.leave) || this.fitAtEnd) {
        this.inside = false;
        this.close = false;
        this.votes = 0;
      }
      this.key = key;
      this.start = start;
      if (!this.enter || (this.leave && !this.inside)) this.close = false;
      else if (this.inside) this.close = true;

      // Fitting uses the centre of the drawing, regardless of the marker's
      // position or heading. Keep the saved choices for when following resumes.
      const overview = this.overview;
      return {
        refit, overview, span: this.span,
        follow: !overview && !!settings.follow,
        rotate: !overview && !!settings.rotate,
        savedPpm: overview || (raid && this.span > 0) ? null : settings.zoom?.[key],
      };
    }

    get overview() { return this.fitAtEnd || (this.fitOutside && !this.close); }
    get span() { return this.overview ? 0 : this.close ? this.indoorSpan : this.raidSpan; }

    // Sample twice a second. Three consecutive votes prevent brief doorway
    // crossings from changing the view. Report only the enabled direction.
    sample(inside) {
      if (!this.watch || inside === this.inside) { this.votes = 0; return null; }
      if (++this.votes < 3) return null;
      this.votes = 0;
      this.inside = inside;
      if (inside ? !this.enter : !this.leave) return null;
      this.close = inside;
      return inside ? 'in' : 'out';
    }
  };
});
