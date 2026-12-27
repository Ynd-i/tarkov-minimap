// Shared by the minimap, the Exits tab and the main process when it chooses a route end.
(function (root) {
  'use strict';

  function forCharacter(e, side) {
    if (side === 'pmc') return e.faction !== 'scav';
    if (side === 'scav') return e.faction !== 'pmc';
    return true;
  }

  // Streets has two Sewer River records at exactly the same spot. Use the character's
  // own record and its spawn rule there. Names alone cannot identify a location.
  function sharedDuplicate(e, exits, side) {
    return !!side && e.faction === 'shared' && e.name && Number.isFinite(e.x) && Number.isFinite(e.z) &&
      exits.some((other) => other.faction === side && other.id !== e.id && other.name === e.name &&
        other.x === e.x && other.y === e.y && other.z === e.z && other.top === e.top && other.bottom === e.bottom);
  }

  function candidate(e, raid) {
    if (!forCharacter(e, raid.side)) return false;
    // The PMC and Scav versions of an exit can have the same id but different coordinates.
    return e.faction === 'scav' || (!raid.blocked.includes(e.id) && !raid.hidden.includes(e.id));
  }

  function visible(e, raid, show) {
    if (show[e.faction] === false) return false;
    if (!raid) return true;
    if (!candidate(e, raid)) return false;
    if (show.exitsExtra === false && e.faction !== 'scav' && raid.needs[e.id]) return false;
    return show.exitsUnlisted === true || !!raid.numbers[e.id] || !Object.keys(raid.numbers).length;
  }

  // Keep the part that tells neighbouring exits apart on the narrow strip.
  function shortName(name) {
    const words = String(name || '').replace(/\([^)]*\)/g, ' ').trim().split(/\s+/);
    const full = words.join(' ');
    if (full.length <= 15) return full;
    if (words[1] === 'to' && words[2]) {
      if (words[0] === 'Railroad') return 'Rail to ' + words[2];
      if (words[0] === 'Passage') return (words[2] + ' Pass').slice(0, 15);
      return words.slice(2).join(' ').slice(0, 15);
    }
    if (words[0] === 'Smugglers\'' && words[1]) return words[1];
    if (/^(in|by|near|between)$/i.test(words[1]) && words[2]) {
      const place = words[2] === 'the' && words[3] ? words[3] : words[2];
      return (words[0] === 'Hole' ? 'Hole in ' + place : place).slice(0, 15);
    }
    if (words[0] === 'Near' && words[1]) return words[1].slice(0, 15);
    let s = words[0] || '';
    if (words[1] && s.length + words[1].length < 15) s += ' ' + words[1];
    if (/^(North|South|East|West)$/i.test(words[2])) s += ' ' + words[2][0];
    return s.length > 15 ? s.slice(0, 14) + '\u2026' : s;
  }

  const api = { forCharacter, sharedDuplicate, candidate, visible, shortName };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.MMExits = api;
})(typeof self !== 'undefined' ? self : this);
