'use strict';

// config.Stamina in sp-tarkov/server-csharp fe74b07c6361e2c6d1532dc21ba1c3b981d88d93.
const SPT = Object.freeze({ capacity: 115, drain: 4, restore: 4.5, lower: 0.5 });

function updateStamina(value, running, seconds, profile) {
  const left = value + seconds * (running ? -profile.drain : profile.restore);
  // Decimal rates can leave a tiny residue and grant an extra tick of sprint.
  return left < 1e-9 ? 0 : Math.min(profile.capacity, left);
}

// The curve and applying the same factor to the turn cap are lab assumptions.
function turnFactor(value, profile) {
  return profile.lower + (1 - profile.lower) * (value / profile.capacity) ** (profile.curve ?? 1);
}

module.exports = { SPT, updateStamina, turnFactor };
