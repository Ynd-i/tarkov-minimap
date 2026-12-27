'use strict';

// End of the Line currently has published positions but no interactive artwork.
// Cover all reported starts, exits and the Woods transit with a metre grid.
// At 180 degrees game +X points left and +Z down. One SVG unit is one metre.
const gridDefinition = {
  key: 'end-of-the-line', group: 'end-of-the-line',
  bounds: [[-225, -150], [125, 150]], coordinateRotation: 180,
  transform: [0.64, 80, 0.64, 96],
};

function gridSvg() {
  const lines = [];
  const labels = [];
  for (let x = 25; x < 350; x += 25) {
    lines.push('M' + x + ' 0V300');
    if ((125 - x) % 50 === 0) labels.push('<text x="' + x + '" y="13">' + (125 - x) + '</text>');
  }
  for (let z = 25; z < 300; z += 25) {
    lines.push('M0 ' + z + 'H350');
    if (z % 50 === 0) labels.push('<text x="15" y="' + (z + 3) + '">' + (z - 150) + '</text>');
  }
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 300">' +
    '<defs><pattern id="minor" width="5" height="5" patternUnits="userSpaceOnUse">' +
    '<path d="M5 0H0V5" fill="none" stroke="#27343c" stroke-width=".35"/></pattern></defs>' +
    '<rect width="350" height="300" fill="#141e25"/><rect width="350" height="300" fill="url(#minor)"/>' +
    '<path d="' + lines.join('') + '" stroke="#384c55" stroke-width=".6"/>' +
    '<path d="M125 0V300M0 150H350" stroke="#56747e" stroke-width=".9"/>' +
    '<g fill="#89a5af" font-family="Consolas, monospace" font-size="8" text-anchor="middle">' +
    labels.join('') + '<text x="8" y="13">X</text><text x="15" y="287">Z</text></g>' +
    '<path d="M30 269v5h50v-5M55 271v3" fill="none" stroke="#aacabf" stroke-width="1"/>' +
    '<g fill="#aacabf" font-family="Segoe UI, sans-serif" font-size="9">' +
    '<text x="30" y="287">50 m</text><text x="325" y="39" text-anchor="end">25 m grid  /  All levels</text></g></svg>';
}

module.exports = { gridDefinition, gridSvg };
