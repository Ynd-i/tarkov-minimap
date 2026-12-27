'use strict';
// Draws the app icon (assets/icon.png and assets/icon.ico) without any image library.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const N = 256, SS = 3;

function inPoly(pts, x, y) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [xi, yi] = pts[i], [xj, yj] = pts[j];
    if ((yi > y) !== (yj > y) && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}
function inRound(x, y, x0, y0, x1, y1, r) {
  if (x < x0 || x > x1 || y < y0 || y > y1) return false;
  const cx = x < x0 + r ? x0 + r : x > x1 - r ? x1 - r : x;
  const cy = y < y0 + r ? y0 + r : y > y1 - r ? y1 - r : y;
  return Math.hypot(x - cx, y - cy) <= r;
}

const arrow = [[128, 44], [190, 196], [128, 162], [66, 196]];
const arrowIn = [[128, 70], [170, 176], [128, 150], [86, 176]];
const diamond = [[196, 40], [222, 66], [196, 92], [170, 66]];

function sample(x, y) {
  if (!inRound(x, y, 8, 8, 248, 248, 52)) return [0, 0, 0, 0];
  let c = [16, 30, 34, 255];
  // faint map grid
  if ((Math.abs((x % 48) - 24) < 1.2 || Math.abs((y % 48) - 24) < 1.2)) c = [28, 52, 58, 255];
  if (Math.hypot(x - 128, y - 132) < 98 && Math.hypot(x - 128, y - 132) > 93) c = [38, 74, 80, 255];
  if (inPoly(diamond, x, y)) c = [255, 210, 63, 255];
  if (inPoly(arrow, x, y)) c = [6, 38, 42, 255];
  if (inPoly(arrowIn, x, y)) c = [255, 255, 255, 255];
  return c;
}

const rgba = Buffer.alloc(N * N * 4);
for (let py = 0; py < N; py++) {
  for (let px = 0; px < N; px++) {
    const acc = [0, 0, 0, 0];
    for (let sy = 0; sy < SS; sy++) for (let sx = 0; sx < SS; sx++) {
      const c = sample(px + (sx + 0.5) / SS, py + (sy + 0.5) / SS);
      const a = c[3] / 255;
      acc[0] += c[0] * a; acc[1] += c[1] * a; acc[2] += c[2] * a; acc[3] += a;
    }
    const i = (py * N + px) * 4;
    const a = acc[3] / (SS * SS);
    rgba[i] = a ? Math.round(acc[0] / acc[3]) : 0;
    rgba[i + 1] = a ? Math.round(acc[1] / acc[3]) : 0;
    rgba[i + 2] = a ? Math.round(acc[2] / acc[3]) : 0;
    rgba[i + 3] = Math.round(a * 255);
  }
}

function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4); crc.writeUInt32BE(zlib.crc32(td) >>> 0);
  return Buffer.concat([len, td, crc]);
}
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(N, 0); ihdr.writeUInt32BE(N, 4); ihdr[8] = 8; ihdr[9] = 6;
const raw = Buffer.alloc(N * (N * 4 + 1));
for (let y = 0; y < N; y++) rgba.copy(raw, y * (N * 4 + 1) + 1, y * N * 4, (y + 1) * N * 4);
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
]);

const out = path.join(__dirname, '..', 'assets');
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(path.join(out, 'icon.png'), png);
// .ico wrapping the same PNG (used by the desktop shortcut)
const dir = Buffer.alloc(6 + 16);
dir.writeUInt16LE(1, 2); dir.writeUInt16LE(1, 4);
dir[6] = 0; dir[7] = 0; dir.writeUInt16LE(1, 10); dir.writeUInt16LE(32, 12);
dir.writeUInt32LE(png.length, 14); dir.writeUInt32LE(22, 18);
fs.writeFileSync(path.join(out, 'icon.ico'), Buffer.concat([dir, png]));
console.log('icon written', png.length, 'bytes');
