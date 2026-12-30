'use strict';
// Plain-node checks for reading the game's exit list out of a screenshot file (src/exitpanel.js).
// Run: node test/exitpanel.test.js
// The last part draws a picture of such a list into a file of its own (nothing is taken from the
// screen) and reads it back with Windows' text recognition; it is skipped, with a note, on a PC
// that has no recognition language or cannot draw the picture.
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { execFile } = require('child_process');
const { readPanel, parsePanel, matchPanel, looksLikePanel, ensureHelper, nameScore, readTag } = require('../src/exitpanel.js');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }

// ---- exits as the map data has them (a few maps, real names) -----------------------------------

let nextId = 1;
const ex = (name, faction, key) => ({ id: 'x' + nextId++, key: key || name, name, faction });
const GZ = [ex('Nakatani Basement Stairs', 'shared'), ex('Scav Checkpoint (Co-op)', 'shared'), ex('Tartowers Sales Office', 'pmc'), ex('Pinewood Basement (Co-Op)', 'shared'),
  ex('Mira Ave', 'pmc', 'Sniper_exit'), ex('UN Roadblock South', 'pmc'), ex('Emercom Checkpoint', 'shared'), ex('Scav Bunker', 'scav'), ex('Police Cordon V-Ex', 'pmc', 'Sandbox_VExit')];
const GZ_T = [{ id: '1', name: 'Transit to Streets of Tarkov' }];
const CUSTOMS = [ex('Old Gas Station', 'scav'), ex('Railroad to Reserve', 'pmc'), ex('UN Checkpoint', 'pmc'), ex('Administration Gate', 'scav'), ex('RUAF Roadblock', 'pmc'),
  ex('RUAF Roadblock', 'scav', 'RUAF Roadblock_scav'), ex('Crossroads', 'scav'), ex('Railroad Passage (Flare)', 'pmc'), ex('Railroad to Reserve', 'scav'), ex('Railroad to Port', 'scav'),
  ex('ZB-1013', 'pmc'), ex('ZB-1011', 'pmc'), ex('Railroad to Tarkov', 'scav'), ex('Trailer Park', 'pmc'), ex('Dorms V-Ex', 'pmc'), ex('Old Gas Station', 'pmc'),
  ex('ZB-1011', 'scav'), ex("Smugglers' Boat", 'pmc'), ex('Trailer Park', 'scav'), ex("Smugglers' Bunker (ZB-1012)", 'pmc')];
const CUSTOMS_T = [{ id: '9', name: 'Transit to Reserve' }, { id: '10', name: 'Transit to Factory' }, { id: '11', name: 'Transit to Interchange' }, { id: '42', name: 'Transit to Shoreline' }];
const WOODS = [ex('ZB-016', 'pmc'), ex('UN Roadblock South', 'scav'), ex('Old Railway Depot', 'scav'), ex('Scav House', 'scav'), ex('Eastern Rocks', 'scav'), ex('Mountain Stash', 'scav'),
  ex('Power Line Passage (Flare)', 'pmc'), ex('Outskirts', 'pmc'), ex('UN Roadblock South', 'pmc'), ex('Outskirts', 'scav'), ex('RUAF Gate', 'pmc'), ex('ZB-014', 'pmc'),
  ex("Dead Man's Place", 'scav'), ex('Friendship Bridge (Co-Op)', 'shared'), ex('Boat', 'scav'), ex('UN Roadblock North', 'pmc'), ex('Bridge V-Ex', 'pmc')];
const FACTORY = [ex('Med Tent Gate', 'pmc'), ex('Cellars', 'pmc'), ex('Gate 3', 'scav'), ex('Gate 3', 'pmc'), ex('Courtyard Gate', 'pmc'), ex('Camera Bunker Door', 'scav'), ex('Gate 2', 'pmc'), ex('Office Window', 'scav'), ex('Gate 0', 'pmc')];
const NIGHT = [ex('Cellars'), ex('Gate 3'), ex('Gate 3'), ex('Gate 0'), ex('Med Tent Gate')];        // this map's data has no sides
const LIGHTHOUSE = [ex('Southern Road', 'pmc'), ex('Southern Road Landslide', 'scav'), ex('Path to Shoreline', 'scav'), ex('Path to Shoreline', 'pmc'), ex('Mountain Pass', 'pmc'), ex('Armored Train', 'shared')];
const idOf = (list, name, faction) => list.find((e) => e.name === name && (faction === undefined || e.faction === faction)).id;

// ---- the tag ----------------------------------------------------------------------------------------

test('tag: clean tags and what a recogniser makes of them', () => {
  const t = (s) => { const r = readTag(s); return r ? [r.kind, r.n, r.clean] : null; };
  assert.deepStrictEqual(t('EXFIL01'), ['exfil', 1, true]);
  assert.deepStrictEqual(t('EXFIL12'), ['exfil', 12, true]);
  assert.deepStrictEqual(t('TRANSIT03'), ['transit', 3, true]);
  assert.deepStrictEqual(t('EXFILO1'), ['exfil', 1, false], 'O for 0: read, but not clean');
  assert.deepStrictEqual(t('EXFIL0l'), ['exfil', 1, false], 'l for 1');
  assert.deepStrictEqual(t('EXFlL01'), ['exfil', 1, true], 'l for I in the word does not touch the number');
  assert.deepStrictEqual(t('EXF1L02'), ['exfil', 2, true]);
  assert.deepStrictEqual(t('EXFI102'), ['exfil', 2, true]);
  assert.deepStrictEqual(t('TRANS1T01'), ['transit', 1, true]);
  assert.deepStrictEqual(t('TRAN5IT02'), ['transit', 2, true]);
  assert.deepStrictEqual(t('EXFIL03:'), ['exfil', 3, true], 'punctuation at the end');
  assert.deepStrictEqual(t('EXFIL'), ['exfil', null, false], 'the word without a number');
  assert.deepStrictEqual(t('XFILOL'), ['exfil', null, false], 'a damaged word with an unreadable number');
});

test('tag: words that are not the tag', () => {
  for (const s of ['Exfil', 'Transit', 'EXIT01', 'EXTRACT', 'Police', 'ZB-1011', 'Gate', '30/30', 'AK-74N', '12:34:56', 'FILE01', 'TRAINS', 'EX']) assert.strictEqual(readTag(s), null, s);
});

// ---- parsePanel ---------------------------------------------------------------------------------------

const rowsOf = (lines) => parsePanel(lines).rows.map((r) => [r.kind, r.n, r.name]);

test('parse: the list as the game shows it', () => {
  const { rows } = parsePanel([
    'EXFIL01  Police Cordon V-Ex',
    'Requires a vehicle fee of 5000 roubles',
    'EXFIL02  Emercom Checkpoint     ??:??:??',
    'EXFIL03  Nakatani Basement Stairs',
    'EXFIL04  Mira Ave (Flare)',
    'TRANSIT01  Transit to Streets of Tarkov',
  ]);
  assert.deepStrictEqual(rows.map((r) => [r.kind, r.n, r.name]), [
    ['exfil', 1, 'Police Cordon V-Ex'], ['exfil', 2, 'Emercom Checkpoint'], ['exfil', 3, 'Nakatani Basement Stairs'], ['exfil', 4, 'Mira Ave (Flare)'],
    ['transit', 1, 'Transit to Streets of Tarkov']]);
  assert.strictEqual(rows[0].extra, 'Requires a vehicle fee of 5000 roubles', 'the smaller line under a row');
  assert.strictEqual(rows[1].status, '??:??:??');
  assert.strictEqual(rows[1].extra, '');
  assert.ok(rows.every((r) => r.clean));
});

test('parse: damaged tags - O for 0, l for 1, l for I, spaces, 1 for I', () => {
  assert.deepStrictEqual(rowsOf(['EXFILO1 Trailer Park', 'EXFIL0Z ZB-1011', 'EXFlL03 ZB-1013', 'EX FIL 04 RUAF Roadblock', 'EXF1L05 Old Gas Station', 'EXFIL 06 Dorms V-Ex', 'TRANS1T01 Transit to Reserve', 'TRANSITO2 Transit to Factory']), [
    ['exfil', 1, 'Trailer Park'], ['exfil', 2, 'ZB-1011'], ['exfil', 3, 'ZB-1013'], ['exfil', 4, 'RUAF Roadblock'], ['exfil', 5, 'Old Gas Station'], ['exfil', 6, 'Dorms V-Ex'],
    ['transit', 1, 'Transit to Reserve'], ['transit', 2, 'Transit to Factory']]);
});

test('parse: a look-alike number is kept only when the rows around it agree', () => {
  // "EXFIL0l" as the second row after a clean 01: no - it would have to be 02
  assert.deepStrictEqual(rowsOf(['EXFIL01 Gate 3', 'EXFIL0l Gate 0', 'EXFIL05 Cellars']), [['exfil', 1, 'Gate 3'], ['exfil', null, 'Gate 0'], ['exfil', 5, 'Cellars']]);
  // a lost number between 02 and 04 can only be 03
  assert.deepStrictEqual(rowsOf(['EXFIL01 Gate 3', 'EXFIL02 Gate 0', 'EXFIL Cellars', 'EXFIL04 Med Tent Gate']), [['exfil', 1, 'Gate 3'], ['exfil', 2, 'Gate 0'], ['exfil', 3, 'Cellars'], ['exfil', 4, 'Med Tent Gate']]);
  // ... and a number misread as other digits there is put right the same way
  assert.deepStrictEqual(rowsOf(['EXFIL01 Gate 3', 'EXFIL08 Gate 0', 'EXFIL03 Cellars']).map((r) => r[1]), [1, 2, 3]);
  // the last row has nothing below it: a lost number stays unknown
  assert.deepStrictEqual(rowsOf(['EXFIL01 Gate 3', 'EXFIL Gate 0']).map((r) => r[1]), [1, null]);
  // the first row without a number, the next one 02: it is 01
  assert.deepStrictEqual(rowsOf(['EXFIL Gate 3', 'EXFIL02 Gate 0']).map((r) => r[1]), [1, 2]);
});

test('parse: a row that came as two lines (tag, then name)', () => {
  assert.deepStrictEqual(rowsOf(['EXFIL01', 'Trailer Park', 'EXFIL02', 'ZB-1011', 'TRANSIT01', 'Transit to Reserve']), [['exfil', 1, 'Trailer Park'], ['exfil', 2, 'ZB-1011'], ['transit', 1, 'Transit to Reserve']]);
});

test('parse: with places - tag and name on one height are one row, whatever the order', () => {
  const L = (text, x, y, w, h) => ({ text, x, y, w, h: h || 20 });
  const { rows } = parsePanel([
    L('13:07:42', 3600, 60, 120),
    L('Police Cordon V-Ex', 2980, 260, 190), L('EXFIL01', 2843, 261, 90),
    L('Requires a vehicle fee of 5000 roubles', 2980, 285, 300, 16),
    L('EXFIL02', 2843, 310, 90), L('Emercom Checkpoint', 2980, 309, 205), L('??:??:??', 3420, 310, 80),
    L('Quest objective updated', 2000, 311, 250),                       // HUD text left of the list, same height
    L('EXFIL03 Nakatani Basement Stairs', 2843, 336, 400),
    L('EXFIL04 Mira Ave (Flare)', 2843, 362, 300),
    L('TRANSIT01 Transit to Streets of Tarkov', 2843, 388, 420),
    L('Bear_Player42 was eliminated', 2150, 1124, 300),
    L('AK-74N 30 / 30', 3100, 2000, 200),
  ]);
  assert.deepStrictEqual(rows.map((r) => [r.kind, r.n, r.name]), [
    ['exfil', 1, 'Police Cordon V-Ex'], ['exfil', 2, 'Emercom Checkpoint'], ['exfil', 3, 'Nakatani Basement Stairs'], ['exfil', 4, 'Mira Ave (Flare)'],
    ['transit', 1, 'Transit to Streets of Tarkov']]);
  assert.strictEqual(rows[0].extra, 'Requires a vehicle fee of 5000 roubles');
  assert.strictEqual(rows[1].status, '??:??:??');
  assert.strictEqual(rows[4].extra, '', 'text far below the list is not part of it');
  assert.strictEqual(rows[0].y, 271, 'the middle of the row, in picture pixels');
});

test('parse: with word boxes - a wide gap ends the name', () => {
  const W = (text, x, w) => ({ text, x, y: 100, w, h: 20 });
  const line = { text: 'EXFIL02 Armored Train 00:12:34', x: 100, y: 100, w: 700, h: 20, words: [W('EXFIL02', 100, 90), W('Armored', 230, 80), W('Train', 318, 50), W('00:12:34', 700, 90)] };
  const { rows } = parsePanel([{ text: 'EXFIL01 D-2', x: 100, y: 70, w: 200, h: 20 }, line]);
  assert.deepStrictEqual(rows.map((r) => [r.n, r.name, r.status]), [[1, 'D-2', ''], [2, 'Armored Train', '00:12:34']]);
});

test('parse: clocks and states glued to the name', () => {
  const name = (s) => parsePanel(['EXFIL01 ' + s]).rows[0].name;
  assert.strictEqual(name('Armored Train 00:12:34'), 'Armored Train');
  assert.strictEqual(name('Emercom Checkpoint ??:??:??'), 'Emercom Checkpoint');
  assert.strictEqual(name('Emercom Checkpoint ? ?:? ?:? ?'), 'Emercom Checkpoint');
  assert.strictEqual(name('Emercom Checkpoint 77:77:77'), 'Emercom Checkpoint');
  assert.strictEqual(name('ZB-1011 00:04:59'), 'ZB-1011', 'the digits of a name stay');
  assert.strictEqual(name('Gate 3'), 'Gate 3');
  assert.strictEqual(name('D-2'), 'D-2');
  assert.strictEqual(name('- Trailer Park .'), 'Trailer Park');
});

test('parse: text that is no list', () => {
  assert.deepStrictEqual(parsePanel([]).rows, []);
  assert.deepStrictEqual(parsePanel(null).rows, []);
  assert.deepStrictEqual(parsePanel(['13:07:42', 'AK-74N 5.45x39 30 / 30', 'Railway Exfil', 'Transit to Woods', 'N 15 30 NE 60', '', null, 42, { text: '' }]).rows, []);
  assert.strictEqual(looksLikePanel(['13:07:42', 'AK-74N 30/30', 'Saferoom Exfil']), false);
  assert.strictEqual(looksLikePanel(['EXFIL01 Gate 3']), false, 'one row is not enough');
  assert.strictEqual(looksLikePanel(['EXFIL01 Gate 3', 'TRANSIT01 Transit to Woods']), true);
  assert.strictEqual(looksLikePanel(['EXFILO1 Gate 3', 'EXFlL02 Gate 0']), true);
  assert.strictEqual(looksLikePanel(undefined), false);
});

test('parse: look-alike letters of another alphabet and full-width forms', () => {
  // Cyrillic Е, Х and О, a full-width digit
  assert.deepStrictEqual(rowsOf(['\u0415\u0425FIL01 Gate 3', 'EXFIL\uff10\uff12 Gate \u041e'.replace('\u041e', '0')]), [['exfil', 1, 'Gate 3'], ['exfil', 2, 'Gate 0']]);
});

// ---- matchPanel ---------------------------------------------------------------------------------------

const match = (lines, exits, transits, opts) => matchPanel(parsePanel(lines).rows, exits, transits, opts);
const pairs = (m) => m.exits.map((e) => [e.n, e.id]);

test('match: Ground Zero as PMC - names differ a little between game and data', () => {
  const m = match(['EXFIL01 Police Cordon V-Ex', 'Requires a vehicle', 'EXFIL02 Emercom Checkpoint ??:??:??', 'EXFIL03 Nakatani Basement Stairs', 'EXFIL04 Mira Ave (Flare)', 'TRANSIT01 Transit to Streets of Tarkov'], GZ, GZ_T);
  assert.deepStrictEqual(pairs(m), [[1, idOf(GZ, 'Police Cordon V-Ex')], [2, idOf(GZ, 'Emercom Checkpoint')], [3, idOf(GZ, 'Nakatani Basement Stairs')], [4, idOf(GZ, 'Mira Ave')]]);
  assert.deepStrictEqual(m.exits[3], { id: idOf(GZ, 'Mira Ave'), key: 'Sniper_exit', n: 4, name: 'Mira Ave', score: 0.98 });
  assert.deepStrictEqual(m.transits, [{ id: '1', n: 1, score: 1 }]);
  assert.deepStrictEqual(m.unmatched, []);
  assert.ok(m.sure && m.transitsSure);
  assert.strictEqual(m.faction, 'pmc');
});

test('match: the data says "(Co-op)", the game does not - and the other way round', () => {
  const m = match(['EXFIL01 Scav Checkpoint', 'EXFIL02 Pinewood Basement (Co-op)', 'EXFIL03 Emercom Checkpoint (Co-Op)'], GZ, []);
  assert.deepStrictEqual(pairs(m), [[1, idOf(GZ, 'Scav Checkpoint (Co-op)')], [2, idOf(GZ, 'Pinewood Basement (Co-Op)')], [3, idOf(GZ, 'Emercom Checkpoint')]]);
  assert.ok(m.sure);
});

test('match: recogniser damage in the names', () => {
  const m = match(['EXFILO1 Po1ice Cordon V-Ex', 'EXFIL02 Emercorn Checkpoint', 'EXFlL03 Nakatani Basernent Stairs', 'EX FIL 04 Mira Ave (F.lare)', 'TRANS1T01 Transit to Streets ot Tarkov'], GZ, GZ_T);
  assert.deepStrictEqual(pairs(m), [[1, idOf(GZ, 'Police Cordon V-Ex')], [2, idOf(GZ, 'Emercom Checkpoint')], [3, idOf(GZ, 'Nakatani Basement Stairs')], [4, idOf(GZ, 'Mira Ave')]]);
  assert.deepStrictEqual(m.transits.map((t) => [t.n, t.id]), [[1, '1']]);
  assert.ok(m.sure);
  assert.ok(m.exits.every((e) => e.score >= 0.8 && e.score <= 1));
});

test('match: Customs as PMC - the same names exist for both sides; the list says which side it is', () => {
  const m = match(['EXFIL01 Trailer Park', 'EXFIL02 ZB-1011', 'EXFIL03 ZB-1013', 'EXFIL04 RUAF Roadblock', 'EXFIL05 Old Gas Station', 'EXFIL06 Dorms V-Ex', 'EXFIL07 Railroad Passage (Flare)', "EXFIL08 Smugglers' Boat",
    'TRANSIT01 Transit to Reserve', 'TRANSIT02 Transit to Factory', 'TRANSIT03 Transit to Interchange', 'TRANSIT04 Transit to Shoreline'], CUSTOMS, CUSTOMS_T);
  assert.strictEqual(m.faction, 'pmc');
  assert.deepStrictEqual(pairs(m), [[1, idOf(CUSTOMS, 'Trailer Park', 'pmc')], [2, idOf(CUSTOMS, 'ZB-1011', 'pmc')], [3, idOf(CUSTOMS, 'ZB-1013', 'pmc')], [4, idOf(CUSTOMS, 'RUAF Roadblock', 'pmc')],
    [5, idOf(CUSTOMS, 'Old Gas Station', 'pmc')], [6, idOf(CUSTOMS, 'Dorms V-Ex', 'pmc')], [7, idOf(CUSTOMS, 'Railroad Passage (Flare)', 'pmc')], [8, idOf(CUSTOMS, "Smugglers' Boat", 'pmc')]]);
  assert.deepStrictEqual(m.transits.map((t) => [t.n, t.id]), [[1, '9'], [2, '10'], [3, '11'], [4, '42']]);
  assert.ok(m.sure && m.transitsSure);
});

test('match: names both sides have and nothing that tells the side - not guessed, unless the app says the side', () => {
  const lines = ['EXFIL01 Trailer Park', 'EXFIL02 RUAF Roadblock', 'EXFIL03 Old Gas Station'];
  const m = match(lines, CUSTOMS, CUSTOMS_T);
  assert.strictEqual(m.faction, null);
  assert.deepStrictEqual(m.exits, []);
  assert.deepStrictEqual(m.unmatched.map((u) => [u.n, u.why, u.candidates.length]), [[1, 'ambiguous', 2], [2, 'ambiguous', 2], [3, 'ambiguous', 2]]);
  assert.strictEqual(m.sure, false);
  const s = match(lines, CUSTOMS, CUSTOMS_T, { faction: 'scav' });
  assert.deepStrictEqual(pairs(s), [[1, idOf(CUSTOMS, 'Trailer Park', 'scav')], [2, idOf(CUSTOMS, 'RUAF Roadblock', 'scav')], [3, idOf(CUSTOMS, 'Old Gas Station', 'scav')]]);
  assert.ok(s.sure);
});

test('match: a number in a name is part of the name', () => {
  // Gate 3 read as "Gate 8": no gate has that number, and it is not turned into one that exists
  const m = match(['EXFIL01 Gate 8', 'EXFIL02 Gate 0', 'EXFIL03 Cellars', 'EXFIL04 Gate 2'], FACTORY, []);
  assert.deepStrictEqual(pairs(m), [[2, idOf(FACTORY, 'Gate 0')], [3, idOf(FACTORY, 'Cellars')], [4, idOf(FACTORY, 'Gate 2')]]);
  assert.deepStrictEqual(m.unmatched.map((u) => [u.n, u.why]), [[1, 'name']]);
  assert.strictEqual(m.sure, false);
  // letter look-alikes of digits are fine: "Gate O", "ZB-1O11", "ZB-l013"
  const c = match(['EXFIL01 ZB-1O11', 'EXFIL02 ZB-l013', 'EXFIL03 Dorms V-Ex'], CUSTOMS, []);
  assert.deepStrictEqual(pairs(c), [[1, idOf(CUSTOMS, 'ZB-1011', 'pmc')], [2, idOf(CUSTOMS, 'ZB-1013', 'pmc')], [3, idOf(CUSTOMS, 'Dorms V-Ex')]]);
  assert.ok(nameScore('ZB-1011', 'ZB-1013') < 0.8 && nameScore('Gate 3', 'Gate 2') < 0.8);
});

// What Windows really reads from the game's own pictures (3840 x 2160, 26 to 30 December 2026): the
// font's slashed zero comes back as another letter and "UN" as "IJN" or "1-IN".
test('real pictures: the slashed zero and the tight UN', () => {
  const un = [ex('UN Police Cordon V-Ex', 'pmc', 'Sandbox_VExit_UN')].concat(GZ);
  const read = (lines, exits, transits) => { assert.ok(looksLikePanel(lines)); return matchPanel(parsePanel(lines).rows, exits, transits, { faction: 'pmc' }); };
  const gz = read(['Find an extraction point', 'EXFIL\u00d8I IJN Police Cordon V-Ex', 'Not hostile to UN Force', 'EXFIL\u00d82 Emercom Checkpoint',
    'EXFIL\u00d83 Nakatani Basement Stairs', 'EXFIL\u00d84 Mira Ave (Flare)', 'TRANSIT\u00d8I Transit to Streets of Tarkov', '0: 18:44'], un, GZ_T);
  assert.deepStrictEqual(pairs(gz), [[1, un[0].id], [2, idOf(un, 'Emercom Checkpoint')], [3, idOf(un, 'Nakatani Basement Stairs')], [4, idOf(un, 'Mira Ave')]]);
  assert.ok(gz.sure && gz.transitsSure);
  const customs = [ex('UN Dorms V-Ex', 'pmc')].concat(CUSTOMS);
  const c = read(['Find an extraction point', 'EXFIL\u00d8I IJN Dorms V-Ex', 'Not hostile to UN Force', 'EXFIL\u00d82 ZB-1\u00d813', 'EXFIL\u00d83 ZB-I\u00d8II',
    'EXFIL\u00d84 1-IN Checkpoint', 'Not hostile to UN Force', 'EXFIL\u00d85 Trailer Park', 'EXFIL\u00d86 Railroad to Reserve', 'EXFIL\u00d87 Railroad Passage (Flare)',
    'TRANSIT\u00d8I Transit to Reserve', 'TRANSIT\u00d82 Transit to Factory', 'TRANSIT\u00d83 Transit to Interchange', 'TRANSIT\u00d84 Transit to Shoreline'], customs, CUSTOMS_T);
  assert.deepStrictEqual(c.exits.map((e) => e.name), ['UN Dorms V-Ex', 'ZB-1013', 'ZB-1011', 'UN Checkpoint', 'Trailer Park', 'Railroad to Reserve', 'Railroad Passage (Flare)']);
  assert.ok(c.sure && c.transitsSure);
});

test('match: near names - South and North, a name that is the start of another', () => {
  const w = match(['EXFIL01 UN Roadblock South', 'EXFIL02 UN Roadblock North', 'EXFIL03 ZB-014', 'EXFIL04 Outskirts'], WOODS, []);
  assert.deepStrictEqual(pairs(w), [[1, idOf(WOODS, 'UN Roadblock South', 'pmc')], [2, idOf(WOODS, 'UN Roadblock North')], [3, idOf(WOODS, 'ZB-014')], [4, idOf(WOODS, 'Outskirts', 'pmc')]]);
  assert.ok(w.sure);
  // damaged just where the two differ: left open
  const d = match(['EXFIL01 UN Roadblock Sorth', 'EXFIL02 ZB-014'], WOODS, []);
  assert.deepStrictEqual(d.unmatched.map((u) => [u.n, u.why]), [[1, 'ambiguous']]);
  assert.deepStrictEqual(pairs(d), [[2, idOf(WOODS, 'ZB-014')]]);
  const l = match(['EXFIL01 Southern Road Landslide', 'EXFIL02 Path to Shoreline', 'EXFIL03 Armored Train 00:12:34'], LIGHTHOUSE, []);
  assert.strictEqual(l.faction, 'scav');
  assert.deepStrictEqual(pairs(l), [[1, idOf(LIGHTHOUSE, 'Southern Road Landslide')], [2, idOf(LIGHTHOUSE, 'Path to Shoreline', 'scav')], [3, idOf(LIGHTHOUSE, 'Armored Train')]]);
  const p = match(['EXFIL01 Southern Road', 'EXFIL02 Mountain Pass'], LIGHTHOUSE, []);
  assert.deepStrictEqual(pairs(p), [[1, idOf(LIGHTHOUSE, 'Southern Road')], [2, idOf(LIGHTHOUSE, 'Mountain Pass')]]);
});

test('match: two exits of one name and no side in the data - left open, with both named', () => {
  const m = match(['EXFIL01 Gate 3', 'EXFIL02 Cellars'], NIGHT, []);
  assert.deepStrictEqual(pairs(m), [[2, idOf(NIGHT, 'Cellars')]]);
  assert.deepStrictEqual(m.unmatched.map((u) => [u.n, u.why, u.candidates.length]), [[1, 'ambiguous', 2]]);
  assert.strictEqual(m.sure, false);
});

test('match: sure only for 1..N without a gap, every row with its exit', () => {
  const gap = match(['EXFIL01 Police Cordon V-Ex', 'EXFIL03 Nakatani Basement Stairs'], GZ, GZ_T);
  assert.deepStrictEqual(pairs(gap), [[1, idOf(GZ, 'Police Cordon V-Ex')], [3, idOf(GZ, 'Nakatani Basement Stairs')]]);
  assert.strictEqual(gap.sure, false, 'a row is missing');
  const from2 = match(['EXFIL02 Emercom Checkpoint', 'EXFIL03 Nakatani Basement Stairs'], GZ, GZ_T);
  assert.strictEqual(from2.sure, false, 'the first row is missing');
  const unknown = match(['EXFIL01 Police Cordon V-Ex', 'EXFIL02 Some Unknown Place'], GZ, GZ_T);
  assert.strictEqual(unknown.sure, false);
  assert.deepStrictEqual(unknown.unmatched.map((u) => [u.n, u.name, u.why]), [[2, 'Some Unknown Place', 'name']]);
  const order = match(['EXFIL01 Police Cordon V-Ex', 'EXFIL03 Emercom Checkpoint', 'EXFIL02 Nakatani Basement Stairs', 'EXFIL04 Mira Ave'], GZ, GZ_T);
  assert.strictEqual(order.sure, false, 'numbers that do not rise');
  assert.deepStrictEqual(pairs(order).map((p) => p[0]), [1, 4]);
  assert.deepStrictEqual(order.unmatched.map((u) => u.why), ['order', 'order']);
  const lost = match(['EXFIL01 Police Cordon V-Ex', 'EXFIL Emercom Checkpoint'], GZ, GZ_T);
  assert.deepStrictEqual(lost.unmatched.map((u) => [u.name, u.why]), [['Emercom Checkpoint', 'number']]);
  assert.strictEqual(lost.sure, false);
  const one = match(['EXFIL01 Police Cordon V-Ex', 'TRANSIT01 Transit to Streets of Tarkov'], GZ, GZ_T);
  assert.ok(one.sure && one.transitsSure);
  const none = matchPanel([], GZ, GZ_T);
  assert.deepStrictEqual([none.exits, none.transits, none.unmatched, none.sure], [[], [], [], false]);
  assert.strictEqual(matchPanel(null, null, null).sure, false);
});

test('match: one exit per row - two rows cannot both get the same exit', () => {
  const m = match(['EXFIL01 Emercom Checkpoint', 'EXFIL02 Emercom Checkpoint'], GZ, []);
  assert.strictEqual(m.exits.length, 1);
  assert.strictEqual(m.sure, false);
});

// ---- the real thing: a picture file, read by Windows ---------------------------------------------------

function ps(args) {
  return new Promise((resolve) => execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass'].concat(args), { windowsHide: true, timeout: 60000 }, (err, so, se) => resolve({ err, so, se })));
}

// draws the list into a picture file with Windows' own drawing (white, grey and red text over a
// dark, cluttered background)
async function drawPicture(file, w, h, rows) {
  const q = (s) => "'" + String(s).replace(/'/g, "''") + "'";
  const script = [
    'Add-Type -AssemblyName System.Drawing',
    '$w = ' + w + '; $h = ' + h,
    '$bmp = New-Object System.Drawing.Bitmap $w, $h',
    '$g = [System.Drawing.Graphics]::FromImage($bmp)',
    "$g.SmoothingMode = 'AntiAlias'",
    '$all = New-Object System.Drawing.Rectangle 0, 0, $w, $h',
    '$bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush $all, ([System.Drawing.Color]::FromArgb(78, 86, 98)), ([System.Drawing.Color]::FromArgb(14, 18, 16)), 55.0',
    '$g.FillRectangle($bg, $all)',
    '$rnd = New-Object System.Random 11',
    'for ($i = 0; $i -lt 1400; $i++) {',
    '  $v = $rnd.Next(0, 120); $b = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb($rnd.Next(60, 200), $v, [Math]::Min(255, $v + $rnd.Next(0, 25)), $v))',
    '  $x = $rnd.Next(0, $w); $y = $rnd.Next(0, $h); $s = $rnd.Next(2, [int]($h / 14))',
    '  if ($i % 3 -eq 0) { $g.FillRectangle($b, $x, $y, $s, [int]($s * 0.7)) } else { $g.FillEllipse($b, $x, $y, [int]($s / 4 + 1), [int]($s / 4 + 1)) }',
    '  $b.Dispose()',
    '}',
    "$g.TextRenderingHint = 'AntiAlias'",
    '$pitch = $h * 0.013; $em = [single]($pitch * 0.8)',
    "$font = New-Object System.Drawing.Font 'Arial', $em, ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)",
    "$small = New-Object System.Drawing.Font 'Arial', ([single]($em * 0.8)), ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)",
    '$x0 = [single]($w * 0.74); $y = [single]($h * 0.12); $nx = $x0 + $em * 6.5',
    'function Put($t, $f, $c, $x, $yy) { $b = New-Object System.Drawing.SolidBrush $c; $g.DrawString($t, $f, $b, [single]$x, [single]$yy); $b.Dispose() }',
    '$white = [System.Drawing.Color]::FromArgb(226, 226, 226); $red = [System.Drawing.Color]::FromArgb(206, 48, 42)',
  ];
  for (const r of rows) {
    const c = r.red ? '$red' : '$white';
    script.push('Put ' + q(r.tag) + ' $font ' + c + ' $x0 $y; Put ' + q(r.name) + ' $font ' + c + ' $nx $y');
    if (r.timer) script.push('Put ' + q(r.timer) + ' $font ' + c + ' ($nx + $em * 15) $y');
    script.push('$y += $pitch');
    if (r.extra) script.push('Put ' + q(r.extra) + ' $small ' + c + ' $nx ($y - $pitch * 0.08); $y += $pitch * 0.85');
  }
  script.push("Put '13:07:42' $font $white ($w * 0.95) ($h * 0.03)", "Put 'AK-74N 5.45x39  30 / 30' $font $white ($w * 0.80) ($h * 0.93)", "Put 'Quest objective updated' $small $white ($w * 0.55) ($h * 0.4)");
  script.push('$bmp.Save(' + q(file) + ', [System.Drawing.Imaging.ImageFormat]::Png)', '$g.Dispose(); $bmp.Dispose()');
  const file1 = file.replace(/\.png$/, '.ps1');
  fs.writeFileSync(file1, '\ufeff' + script.join('\r\n'));
  const r = await ps(['-File', file1]);
  fs.rmSync(file1, { force: true });
  return !r.err && fs.existsSync(file);
}

async function endToEnd() {
  if (process.platform !== 'win32') return console.log('skip  reading a picture: Windows only');
  const exe = await ensureHelper(path.join(__dirname, '..'));
  if (!exe) return console.log('skip  reading a picture: bin\\ocrpanel.exe is not there and could not be built');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'exitpanel-test-'));
  try {
    // no picture at all: an answer, not an exception
    const missing = await readPanel(path.join(dir, 'nothing.png'));
    assert.strictEqual(missing.ok, false);
    assert.deepStrictEqual(missing.lines, []);
    assert.ok(missing.error && typeof missing.ms === 'number');
    if (/^no-ocr-language/.test(missing.error)) return console.log('skip  reading a picture: Windows has no text recognition language installed');
    n++; console.log('ok  read: a file that is not there gives { ok: false, error }');
    fs.writeFileSync(path.join(dir, 'broken.png'), 'not a picture');
    const broken = await readPanel(path.join(dir, 'broken.png'));
    assert.strictEqual(broken.ok, false);
    if (/^no-ocr-language/.test(broken.error)) return console.log('skip  reading a picture: Windows has no text recognition language installed');
    n++; console.log('ok  read: a file that is no picture gives { ok: false, error }');
    const bad = await readPanel(path.join(dir, 'broken.png'), { exe: path.join(dir, 'no-such-helper.exe') });
    assert.strictEqual(bad.ok, false);
    assert.strictEqual((await readPanel(null)).ok, false);
    n++; console.log('ok  read: a helper that cannot be started gives { ok: false, error }');

    const rows = [
      { tag: 'EXFIL01', name: 'Police Cordon V-Ex', red: true, extra: 'Requires a vehicle fee of 5000 roubles' },
      { tag: 'EXFIL02', name: 'Emercom Checkpoint', timer: '??:??:??' },
      { tag: 'EXFIL03', name: 'Nakatani Basement Stairs' },
      { tag: 'EXFIL04', name: 'Mira Ave (Flare)' },
      { tag: 'TRANSIT01', name: 'Transit to Streets of Tarkov' },
    ];
    const want = [[1, idOf(GZ, 'Police Cordon V-Ex')], [2, idOf(GZ, 'Emercom Checkpoint')], [3, idOf(GZ, 'Nakatani Basement Stairs')], [4, idOf(GZ, 'Mira Ave')]];
    for (const [w, h] of [[3840, 2160], [2560, 1440], [1920, 1080]]) {
      const png = path.join(dir, 'list-' + h + '.png');
      if (!(await drawPicture(png, w, h, rows))) { console.log('skip  reading a ' + w + 'x' + h + ' picture: it could not be drawn'); continue; }
      const res = await readPanel(png);
      if (!res.ok && /^no-ocr-language/.test(res.error)) return console.log('skip  reading a picture: Windows has no text recognition language installed');
      assert.ok(res.ok, res.error);
      assert.ok(res.lines.length > 0 && res.lines.every((l) => typeof l.text === 'string' && [l.x, l.y, l.w, l.h].every(Number.isFinite)));
      assert.ok(res.lines.every((l) => l.x >= w * 0.5 - 2 && l.y <= h * 0.62 + 2), 'only the top right part is read');
      assert.ok(looksLikePanel(res.lines), 'the list is seen');
      const parsed = parsePanel(res.lines);
      const m = matchPanel(parsed.rows, GZ, GZ_T);
      // whatever is given must be right; and on this kind of picture most of it must be found
      for (const p of pairs(m)) assert.ok(want.some((x) => x[0] === p[0] && x[1] === p[1]), 'wrong pair ' + JSON.stringify(p) + ' from ' + JSON.stringify(parsed.rows));
      for (const t of m.transits) assert.deepStrictEqual([t.n, t.id], [1, '1']);
      assert.ok(m.exits.length >= 3, 'too few rows read at ' + w + 'x' + h + ': ' + JSON.stringify(parsed.rows));
      n++; console.log('ok  read: a ' + w + 'x' + h + ' picture of the list - ' + m.exits.length + '/4 exits and ' + m.transits.length + '/1 transit right, none wrong, sure ' + m.sure + ', ' + res.ms + ' ms (' + res.lang + ', enlarged x' + res.scale + ')');
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

endToEnd().then(() => console.log('\n' + n + ' checks passed'), (e) => { console.error(e); process.exit(1); });
