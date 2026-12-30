'use strict';
// The game's own exit list (press O twice in raid): rows "EXFIL01 <name>", "TRANSIT01 <name>".
// The game writes that list to no log, so when a screenshot FILE the game saved happens to show
// it, the text is read from the file with Windows' own text recognition (bin\ocrpanel.exe, source
// native\ocrpanel.cs) and matched to the exits the map data knows. Then the minimap can call the
// exits EX1, EX2 ... with exactly the game's numbers.
//
// Only the picture file is read. Nothing here captures the screen, reads the game's memory or
// sends input.
//
//   readPanel(pngPath, opts)   -> Promise<{ ok, lines, ms, lang?, cpu?, error? }>   never throws
//   parsePanel(lines)          -> { rows: [{ kind, n, name, extra, ... }] }         pure
//   matchPanel(rows, exits, transits, opts) -> { exits, transits, unmatched, sure } pure
//   looksLikePanel(lines)      -> boolean                                           pure
//   ensureHelper(root)         -> Promise<path | null>   builds bin\ocrpanel.exe when missing

const fs = require('fs');
const path = require('path');
const { execFile } = require('child_process');
const { forCharacter, sharedDuplicate } = require('../renderer/exits.js');

// ---- reading the picture file ---------------------------------------------------------------

const ROOT = path.join(__dirname, '..');
const WIN = process.env.WINDIR || 'C:\\Windows';
const NET = ['Framework64', 'Framework'].map((f) => path.join(WIN, 'Microsoft.NET', f, 'v4.0.30319'));
const WINMD = ['Foundation', 'Graphics', 'Media', 'Storage', 'Globalization'];

// Builds bin/ocrpanel.exe from native/ocrpanel.cs when it is missing or older than its source.
// Needs nothing but what Windows 10/11 brings (the .NET Framework compiler and System32\WinMetadata).
function ensureHelper(root) {
  root = root || ROOT;
  const exe = path.join(root, 'bin', 'ocrpanel.exe');
  const src = path.join(root, 'native', 'ocrpanel.cs');
  return new Promise((resolve) => {
    let fresh = false;
    try { fresh = fs.statSync(exe).mtimeMs >= fs.statSync(src).mtimeMs; } catch (e) { fresh = fs.existsSync(exe) && !fs.existsSync(src); }
    if (fresh) return resolve(exe);
    const have = () => (fs.existsSync(exe) ? exe : null);
    const net = NET.find((d) => fs.existsSync(path.join(d, 'csc.exe')));
    const md = path.join(WIN, 'System32', 'WinMetadata');
    if (!net || !fs.existsSync(src) || !fs.existsSync(path.join(md, 'Windows.Media.winmd'))) return resolve(have());
    const refs = ['System.Runtime.dll', 'System.Runtime.WindowsRuntime.dll'].map((f) => '-r:' + path.join(net, f))
      .concat(WINMD.map((n) => '-r:' + path.join(md, 'Windows.' + n + '.winmd')));
    try { fs.mkdirSync(path.dirname(exe), { recursive: true }); } catch (e) { return resolve(have()); }
    execFile(path.join(net, 'csc.exe'), ['-nologo', '-optimize+', '-platform:anycpu', '-out:' + exe].concat(refs, [src]), { windowsHide: true }, () => resolve(have()));
  });
}

// Reads the text in the picture file. opts (all optional):
//   exe      path of the helper (default bin\ocrpanel.exe of this app, built when missing)
//   crop     [left, top, right, bottom] as fractions of the picture (default: the helper's, top right)
//   scale    'auto' or a number;  prep 'max' | 'luma' | 'none' | 'inv';  lang e.g. 'en-US'
//   timeout  ms (default 15000)
// -> { ok: true, lines: [{ text, x, y, w, h, words? }], ms, lang, cpu, scale, size: [w, h] }
//    { ok: false, lines: [], ms, error }   error starts with 'no-ocr-language' when Windows has none
function readPanel(pngPath, opts) {
  opts = opts || {};
  const t0 = Date.now();
  const fail = (error) => ({ ok: false, lines: [], ms: Date.now() - t0, error: String(error) });
  return new Promise((resolve) => {
    let done = false;
    const finish = (r) => { if (!done) { done = true; resolve(r); } };
    try {
      if (process.platform !== 'win32') return finish(fail('windows-only'));
      if (typeof pngPath !== 'string' || !pngPath) return finish(fail('no picture named'));
      Promise.resolve(opts.exe || ensureHelper(opts.root)).then((exe) => {
        if (!exe) return finish(fail('helper-missing: bin\\ocrpanel.exe is not there and could not be built'));
        const args = [pngPath, '--words'];
        if (Array.isArray(opts.crop) && opts.crop.length === 4) args.push('--crop=' + opts.crop.map(Number).join(','));
        if (opts.scale != null) args.push('--scale=' + opts.scale);
        if (opts.prep) args.push('--prep=' + opts.prep);
        if (opts.lang) args.push('--lang=' + opts.lang);
        execFile(exe, args, { windowsHide: true, timeout: opts.timeout || 15000, maxBuffer: 16 * 1024 * 1024, encoding: 'utf8' }, (err, stdout) => {
          let out = null;
          try { out = JSON.parse(String(stdout || '').trim().split(/\r?\n/).pop()); } catch (e) { out = null; }
          if (!out || typeof out !== 'object') return finish(fail(err ? (err.killed ? 'timeout' : err.message) : 'no answer from the helper'));
          if (!out.ok) return finish(fail(out.error || 'failed'));
          finish({ ok: true, lines: Array.isArray(out.lines) ? out.lines : [], ms: Date.now() - t0, lang: out.lang, cpu: out.cpu, scale: out.scale, size: [out.w, out.h] });
        });
      }, (e) => finish(fail(e && e.message)));
    } catch (e) {
      finish(fail(e && e.message));
    }
  });
}

// ---- text helpers ---------------------------------------------------------------------------------

// letters of other alphabets that look like Latin ones (a recogniser for another language may give them)
const LOOKALIKE = {
  'А': 'A', 'В': 'B', 'Е': 'E', 'К': 'K', 'М': 'M', 'Н': 'H', 'О': 'O', 'Р': 'P', 'С': 'C', 'Т': 'T', 'Х': 'X', 'У': 'Y', 'І': 'I', 'Ѕ': 'S', 'Ј': 'J',
  'а': 'a', 'е': 'e', 'о': 'o', 'р': 'p', 'с': 'c', 'у': 'y', 'х': 'x', 'і': 'i', 'ѕ': 's', 'ј': 'j',
  'Α': 'A', 'Β': 'B', 'Ε': 'E', 'Ζ': 'Z', 'Η': 'H', 'Ι': 'I', 'Κ': 'K', 'Μ': 'M', 'Ν': 'N', 'Ο': 'O', 'Ρ': 'P', 'Τ': 'T', 'Χ': 'X', 'ο': 'o',
  'Ø': '0', 'ø': '0', // Tarkov's font has a slashed zero, which Windows reads as this letter
  '‘': "'", '’': "'", '`': "'", '´': "'", '“': '"', '”': '"', '–': '-', '—': '-', '−': '-', '‐': '-',
};
function fold(s) {
  s = String(s == null ? '' : s);
  try { s = s.normalize('NFKC'); } catch (e) { /* as it is */ }
  let out = '';
  for (const ch of s) out += LOOKALIKE[ch] || ch;
  return out.replace(/\s+/g, ' ').trim();
}

// weighted edit distance; sub(a, b) gives the price of reading a for b
function editDistance(a, b, sub) {
  const n = a.length, m = b.length;
  if (!n) return m;
  if (!m) return n;
  let prev = new Array(m + 1), cur = new Array(m + 1);
  for (let j = 0; j <= m; j++) prev[j] = j;
  for (let i = 1; i <= n; i++) {
    cur[0] = i;
    for (let j = 1; j <= m; j++) {
      const c = a[i - 1] === b[j - 1] ? 0 : (sub ? sub(a[i - 1], b[j - 1]) : 1);
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + c);
    }
    const t = prev; prev = cur; cur = t;
  }
  return prev[m];
}

// ---- the tag: EXFILnn / TRANSITnn ----------------------------------------------------------------

// what a recogniser makes of digits; only real digits count as a "clean" reading
const DIGIT_LIKE = { O: 0, o: 0, Q: 0, D: 0, I: 1, l: 1, i: 1, '|': 1, '!': 1, Z: 2, z: 2, S: 5, s: 5, G: 6, b: 6, B: 8, g: 9, q: 9 };
// letters of the tag word, one class per look
const LETTER_LIKE = { '1': 'I', '|': 'I', '!': 'I', L: 'I', '0': 'O', '5': 'S', '7': 'T', '4': 'A', '8': 'B' };
const KINDS = [
  { kind: 'exfil', word: 'EXFII', slack: 1 },      // EXFIL, with I and L as one class
  { kind: 'transit', word: 'TRANSIT', slack: 2 },
];

function tagWord(s) {
  let out = '';
  for (const ch of s) { const u = ch.toUpperCase(); out += LETTER_LIKE[u] || u; }
  return out;
}

// s: a tag candidate without spaces, e.g. "EXFILO1", "TRANS1T01", "EXFlL01", "EXFIL" (number lost)
// -> { kind, n, clean, cost } or null
//    n      the number as read (digit look-alikes taken as digits), null when it cannot be read
//    clean  word and number were read letter for letter, the number as two real digits
function readTag(s) {
  s = String(s).replace(/^[^A-Za-z0-9|!]+|[^A-Za-z0-9|!]+$/g, '');
  if (s.length < 4 || s.length > 11 || /[^A-Za-z0-9|!]/.test(s)) return null;
  let best = null;
  const take = (t) => { if (!best || t.cost < best.cost) best = t; };
  for (const k of KINDS) {
    for (let tail = 0; tail <= 3 && tail < s.length; tail++) {
      const head = s.slice(0, s.length - tail), end = s.slice(s.length - tail);
      if (Math.abs(head.length - k.word.length) > 1) continue;
      const d = editDistance(tagWord(head), k.word);
      if (d > k.slack) continue;
      if (tail === 2) {
        let n = 0, real = true, ok = true;
        for (const ch of end) {
          if (ch >= '0' && ch <= '9') n = n * 10 + Number(ch);
          else if (DIGIT_LIKE[ch] != null) { n = n * 10 + DIGIT_LIKE[ch]; real = false; }
          else { ok = false; break; }
        }
        if (ok && n >= 1) { take({ kind: k.kind, n, clean: real && d === 0, cost: d + (real ? 0 : 0.25) }); continue; }
      }
      if (tail === 1 && end >= '1' && end <= '9') { take({ kind: k.kind, n: Number(end), clean: false, cost: d + 0.5 }); continue; }
      // the word alone, its number lost or unreadable - but only in capitals, as the game writes
      // the tag: "Exfil" is a word of exit names ("Railway Exfil")
      if (/[a-km-z]/.test(head)) continue;
      take({ kind: k.kind, n: null, clean: false, cost: 3 + d + 0.1 * tail });
    }
  }
  return best;
}

// tokens: the words of one visual row -> { at, used, kind, n, clean } for the first tag in it
function findTag(tokens) {
  for (let at = 0; at < tokens.length; at++) {
    let best = null;
    for (let used = 1; used <= 4 && at + used <= tokens.length; used++) {
      const joined = tokens.slice(at, at + used).join('');
      if (joined.length > 11) break;
      const t = readTag(joined);
      // more words only when they make a better tag ("EX FIL 01"), never to swallow the name
      if (t && (!best || t.cost + 0.2 * (used - 1) < best.cost)) best = Object.assign({ at, used }, t, { cost: t.cost + 0.2 * (used - 1) });
    }
    if (best) return best;
  }
  return null;
}

// ---- lines -> visual rows -------------------------------------------------------------------------

const hasBox = (o) => o && typeof o === 'object' && [o.x, o.y, o.w, o.h].every((v) => typeof v === 'number' && isFinite(v)) && o.h > 0;

// -> [{ words: [{ t, x, x2, y, h }], y, h, x }] top to bottom; without boxes one row per line
function visualRows(lines) {
  const list = Array.isArray(lines) ? lines : [];
  const items = [];
  let boxed = list.length > 0;
  for (const l of list) {
    const text = fold(typeof l === 'string' ? l : l && l.text);
    if (!text) continue;
    if (!hasBox(l)) { boxed = false; items.push({ text }); continue; }
    const words = Array.isArray(l.words) && l.words.length && l.words.every(hasBox) ? l.words : null;
    if (words) for (const w of words) { const t = fold(w.text); if (t) items.push({ text: t, x: w.x, y: w.y, w: w.w, h: w.h }); }
    else items.push({ text, x: l.x, y: l.y, w: l.w, h: l.h });
  }
  if (!boxed) {
    return items.map((it) => ({ words: it.text.split(' ').map((t) => ({ t })), boxed: false }));
  }
  // words whose middles are at one height belong to one row
  items.sort((a, b) => (a.y + a.h / 2) - (b.y + b.h / 2));
  const rows = [];
  for (const it of items) {
    const cy = it.y + it.h / 2;
    let row = null;
    for (let i = rows.length - 1; i >= 0 && i >= rows.length - 4; i--) {
      const r = rows[i];
      if (Math.abs(cy - r.cy) <= 0.45 * Math.min(Math.max(it.h, 4), Math.max(r.h, 4))) { row = r; break; }
    }
    if (!row) { row = { parts: [], cy, h: it.h, n: 0 }; rows.push(row); }
    row.parts.push(it);
    row.cy = (row.cy * row.n + cy) / (row.n + 1);
    row.h = (row.h * row.n + it.h) / (row.n + 1);
    row.n++;
  }
  rows.sort((a, b) => a.cy - b.cy);
  return rows.map((r) => {
    r.parts.sort((a, b) => a.x - b.x);
    const words = [];
    for (const p of r.parts) {
      const ts = p.text.split(' ');
      // a line without word boxes: spread its words over its width by their length
      let pos = p.x;
      const per = p.w / Math.max(1, p.text.length);
      for (const t of ts) { words.push({ t, x: pos, x2: pos + per * t.length, h: p.h }); pos += per * (t.length + 1); }
    }
    return { words, boxed: true, y: r.cy, h: r.h, x: words.length ? words[0].x : 0 };
  });
}

// ---- parsePanel ---------------------------------------------------------------------------------

// the clock or "??:??:??" at the right of a row, and anything of that kind glued to the name
const TIMER = /[\s\-.,:;|·•*'"]*(?:(?:[0-9?OoIl]{1,2}\s?[:;]\s?){1,2}[0-9?OoIl]{2}|[?][\s?:;.,·•'"]*)[\s.,:;|·•*'"]*$/;
const EDGE = /^[\s\-.,:;|·•*'"_~=]+|[\s\-.,:;|·•*'"_~=]+$/g;

function splitStatus(text) {
  let name = text, status = '';
  for (let i = 0; i < 3; i++) {
    const m = TIMER.exec(name);
    if (!m) break;
    status = (name.slice(m.index) + ' ' + status).trim();
    name = name.slice(0, m.index);
  }
  if (!/[A-Za-z0-9]/.test(name)) { status = (name + ' ' + status).trim(); name = ''; }
  return { name: name.replace(EDGE, '').trim(), status: status.replace(EDGE, '').trim() };
}

// lines: what readPanel gave ([{ text, x, y, w, h, words? }]); plain strings work too (one per line).
// -> { rows: [{ kind: 'exfil' | 'transit', n, name, extra, status, clean, tag, y }] } top to bottom
//    n      the number as far as it is certain, else null (see the comment at settleNumbers)
//    name   the exit's name as read;  extra: the smaller line under the row (a requirement), or ''
//    status what stood right of the name (a clock, "??:??:??"), or ''
//    clean  the tag was read letter for letter; tag: the tag as read
function parsePanel(lines) {
  const vis = visualRows(lines);
  const rows = [];
  let open = null;            // the last tagged row, while lines under it may still belong to it
  for (const v of vis) {
    const tokens = v.words.map((w) => w.t);
    const tag = findTag(tokens);
    if (tag) {
      let rest = v.words.slice(tag.at + tag.used);
      let tail = '';
      if (v.boxed && rest.length > 1) {
        // a wide gap inside the row ends the name: what follows is the clock column
        for (let i = 1; i < rest.length; i++) {
          if (rest[i].x - rest[i - 1].x2 > 4 * Math.max(v.h, 6)) { tail = rest.slice(i).map((w) => w.t).join(' '); rest = rest.slice(0, i); break; }
        }
      }
      const s = splitStatus(rest.map((w) => w.t).join(' '));
      const row = {
        kind: tag.kind, n: tag.n, name: s.name, extra: '', status: [s.status, tail].filter(Boolean).join(' '),
        clean: tag.clean, tag: tokens.slice(tag.at, tag.at + tag.used).join(' '), read: tag.n,
      };
      if (v.boxed) { row.y = Math.round(v.y); row.h = Math.round(v.h); row.x = Math.round(v.words[tag.at].x); }
      rows.push(row);
      open = { row, v, taken: 0 };
      continue;
    }
    if (!open) continue;
    const text = tokens.join(' ');
    let mine;
    if (v.boxed && open.v.boxed) {
      // under the row, not further down than about one row, and not left of the tag
      const dy = v.y - open.v.y;
      mine = dy > 0 && dy < 2.1 * Math.max(open.v.h, v.h) && v.words[v.words.length - 1].x2 > open.row.x && v.x > open.row.x - 2 * open.v.h;
    } else mine = open.taken === 0;
    if (!mine) { if (!v.boxed || v.y - open.v.y > 2.1 * open.v.h) open = null; continue; }
    open.taken++;
    const s = splitStatus(text);
    if (!open.row.name && s.name && !v.boxed) open.row.name = s.name;        // tag and name came as two lines
    else if (s.name) open.row.extra = (open.row.extra ? open.row.extra + ' ' : '') + s.name;
    else if (s.status && !open.row.status) open.row.status = s.status;
    if (open.taken >= 2) open = null;
  }
  settleNumbers(rows, 'exfil');
  settleNumbers(rows, 'transit');
  for (const r of rows) delete r.read;
  return { rows };
}

// The game numbers the rows 01, 02, 03 ... from the top, so the rows say something about each other:
//  - a row between two rows whose numbers differ by two has the number between them, whatever was
//    read on it (a lost number, "EXFIL0B" between 02 and 04);
//  - a number read from look-alikes ("EXFILO1", "EXFIL0l") is kept when it is one more than the
//    row above it (or is 1 on the first row) and less than the row below;
//  - a number read as real digits is kept as read.
// Anything else gets n = null: a row is never given a number by guessing.
function settleNumbers(rows, kind) {
  const seq = rows.filter((r) => r.kind === kind);
  for (let i = 0; i < seq.length; i++) {
    const r = seq[i];
    const above = i === 0 ? 0 : seq[i - 1].n;
    const next = i + 1 < seq.length ? seq[i + 1] : null;
    const below = next ? next.read : null;
    // rows that lie as close as neighbours do (when the places are known)
    const close = i === 0 || !next || r.y == null || seq[i - 1].y == null || next.y == null || next.y - seq[i - 1].y < 6.5 * Math.max(r.h || 0, 8);
    if (above != null && below != null && below - above === 2 && close) {
      if (r.read !== above + 1) r.settled = 'between';
      r.n = above + 1;
    } else if (r.clean && r.read != null) r.n = r.read;
    else if (above != null && r.read != null && r.read === above + 1 && (below == null || below > r.read)) { r.n = r.read; r.settled = 'sequence'; }
    else r.n = null;
  }
}

function looksLikePanel(lines) {
  let n = 0;
  for (const v of visualRows(lines)) if (findTag(v.words.map((w) => w.t)) && ++n >= 2) return true;
  return false;
}

// ---- matchPanel ---------------------------------------------------------------------------------

const SAME = ['0oqd', '1liIjt!|', '5s', '8b', '2z', '6g', '9gq', 'ce', 'uv', 'nh', 'il', 'rn'];
const sameLook = {};
for (const g of SAME) for (const a of g) for (const b of g) if (a !== b) sameLook[a + b] = true;
const isDigit = (c) => c >= '0' && c <= '9';
// reading one character for another: cheap when they look alike, dear when both are digits (a wrong
// number in a name - Gate 2 for Gate 3, ZB-1011 for ZB-1013 - is another exit)
function lookCost(a, b) {
  if (isDigit(a) && isDigit(b)) return 2;
  return sameLook[a + b] ? 0.25 : 1;
}

function tokensOf(name) {
  // The tight "UN" of the game's font is often read as "IJN" or "1-IN". Several maps have a V-Ex
  // both with and without it in the name.
  return fold(name).replace(/(^|[\s(])(?:[Il1|]J|[Il1|]-[Il1|])N\b/g, '$1UN').toLowerCase().replace(/['"]/g, '').replace(/&/g, ' and ').replace(/[^a-z0-9]+/g, ' ').trim().split(' ').filter(Boolean);
}
// the ways one name may be written: all of it; without what is in brackets; without "transit to"
function forms(name) {
  const full = tokensOf(name);
  const out = [full.join('')];
  const bare = tokensOf(String(name).replace(/\([^)]*\)?/g, ' ').replace(/\b(co-?op|flare)\b\s*$/i, ' '));
  if (bare.length && bare.join('') !== out[0]) out.push(bare.join(''));
  for (const t of [full, bare]) {
    if (t.length > 2 && t[0] === 'transit' && t[1] === 'to') { const s = t.slice(2).join(''); if (out.indexOf(s) < 0) out.push(s); }
  }
  return out.filter(Boolean);
}
function likeness(a, b) {
  if (a === b) return 1;
  return Math.max(0, 1 - editDistance(a, b, lookCost) / Math.max(a.length, b.length));
}

// how well the name read in a row fits a known name: 0..1
function nameScore(read, known) {
  const kf = forms(known);
  let best = 0;
  const rf = forms(read);
  rf.forEach((r, ri) => kf.forEach((k, ki) => {
    // a short form on one side only (the game says "(Flare)", the data does not) is a little less
    const s = likeness(r, k) - (ri === 0 && ki === 0 ? 0 : 0.02);
    if (s > best) best = s;
  }));
  // words after the name that are not part of it (a state the recogniser glued on): try without them
  const t = tokensOf(read);
  for (let drop = 1; drop <= 2 && t.length - drop >= 1; drop++) {
    const r = t.slice(0, t.length - drop).join('');
    for (const k of kf) { const s = likeness(r, k) - 0.08 * drop; if (s > best) best = s; }
  }
  return Math.max(0, Math.round(best * 1000) / 1000);
}

const CONFIDENT = 0.8;      // a name must fit at least this well
const CLEAR = 0.1;          // ... and this much better than any other free candidate
const CLEAR_EXACT = 0.03;   // (a letter-for-letter fit only needs to be the single such fit)

// one kind of row against its candidates -> { pairs: [{ row, cand, score }], rest: [{ row, why, candidates }] }
function assign(rows, cands) {
  const score = rows.map((r) => cands.map((c) => (r.name ? nameScore(r.name, c.name) : 0)));
  const all = [];
  rows.forEach((r, i) => cands.forEach((c, j) => { if (score[i][j] >= CONFIDENT) all.push({ i, j, s: score[i][j] }); }));
  all.sort((a, b) => b.s - a.s);
  const rowOf = new Array(cands.length).fill(-1), candOf = new Array(rows.length).fill(-1);
  for (const p of all) if (candOf[p.i] < 0 && rowOf[p.j] < 0) { candOf[p.i] = p.j; rowOf[p.j] = p.i; }
  const pairs = [], rest = [];
  rows.forEach((r, i) => {
    const j = candOf[i];
    if (j < 0) { rest.push({ row: r, why: 'name', candidates: [] }); return; }
    const s = score[i][j];
    // another candidate that fits about as well and is not clearly some other row's
    const rivals = [];
    cands.forEach((c, k) => {
      if (k === j) return;
      const need = s >= 0.97 ? CLEAR_EXACT : CLEAR;
      if (score[i][k] < CONFIDENT || s - score[i][k] >= need) return;
      const owner = rowOf[k];
      if (owner >= 0 && owner !== i && score[owner][k] > score[i][k]) return;
      rivals.push(c);
    });
    if (rivals.length) rest.push({ row: r, why: 'ambiguous', candidates: [cands[j]].concat(rivals).map((c) => c.id) });
    else pairs.push({ row: r, cand: cands[j], score: s });
  });
  return { pairs, rest };
}

// which side the list belongs to, from the rows that fit exits of one side only
function sideOf(rows, exits) {
  let pmc = 0, scav = 0;
  for (const r of rows) {
    if (!r.name) continue;
    const scored = exits.map((e) => ({ e, s: nameScore(r.name, e.name) })).filter((x) => x.s >= CONFIDENT);
    if (!scored.length) continue;
    const top = Math.max.apply(null, scored.map((x) => x.s));
    const near = scored.filter((x) => top - x.s < (top >= 0.97 ? CLEAR_EXACT : CLEAR)).map((x) => x.e.faction);
    if (near.every((f) => f === 'pmc')) pmc++;
    else if (near.every((f) => f === 'scav')) scav++;
  }
  return pmc && !scav ? 'pmc' : scav && !pmc ? 'scav' : null;
}

// rows: parsePanel(...).rows;  exits: [{ id, key, name, faction }];  transits: [{ id, name }]
// opts.faction: 'pmc' | 'scav' when the app knows the side (else it is taken from the rows, when
//               they leave no doubt: a list holds one side's exits and the shared ones)
// -> { exits: [{ id, key, n, name, score }], transits: [{ id, n, score }], unmatched: [row + why],
//      sure, transitsSure, faction }
//    unmatched rows carry why: 'number' (the tag's number is not certain), 'name' (no exit fits),
//    'ambiguous' (several fit; candidates: their ids), 'order' (numbers not rising down the list)
//    sure: every EXFIL row has its exit and the numbers are 1..N from the top without a gap
function matchPanel(rows, exits, transits, opts) {
  rows = Array.isArray(rows) ? rows : [];
  exits = (Array.isArray(exits) ? exits : []).filter((e) => e && e.name);
  transits = (Array.isArray(transits) ? transits : []).filter((t) => t && t.name);
  const out = { exits: [], transits: [], unmatched: [], sure: false, transitsSure: false, faction: null };
  const ex = rows.filter((r) => r && r.kind === 'exfil'), tr = rows.filter((r) => r && r.kind === 'transit');

  const side = opts && (opts.faction === 'pmc' || opts.faction === 'scav') ? opts.faction : sideOf(ex, exits);
  out.faction = side;
  const pool = exits.filter((e) => forCharacter(e, side) && !sharedDuplicate(e, exits, side));

  const run = (list, cands, make) => {
    const good = [];
    const numbered = [];
    for (const r of list) {
      if (r.n == null || !(r.n >= 1)) out.unmatched.push(Object.assign({}, r, { why: 'number' }));
      else numbered.push(r);
    }
    // the numbers must rise down the list; where they do not, neither of the two rows is trusted
    const bad = new Set();
    for (let i = 1; i < numbered.length; i++) if (numbered[i].n <= numbered[i - 1].n) { bad.add(numbered[i]); bad.add(numbered[i - 1]); }
    const { pairs, rest } = assign(numbered.filter((r) => !bad.has(r)), cands);
    for (const r of bad) out.unmatched.push(Object.assign({}, r, { why: 'order' }));
    for (const x of rest) out.unmatched.push(Object.assign({}, x.row, { why: x.why }, x.candidates.length ? { candidates: x.candidates } : {}));
    for (const p of pairs) good.push(make(p));
    good.sort((a, b) => a.n - b.n);
    const whole = list.length > 0 && good.length === list.length && good.every((g, i) => g.n === i + 1);
    return { good, whole };
  };
  const factions = new Set();
  const e = run(ex, pool, (p) => {
    if (p.cand.faction === 'pmc' || p.cand.faction === 'scav') factions.add(p.cand.faction);
    return { id: p.cand.id, key: p.cand.key, n: p.row.n, name: p.cand.name, score: p.score };
  });
  // Without a known character, individually clear rows may still form an impossible list.
  out.exits = e.good;
  out.sure = e.whole && factions.size <= 1 && new Set(e.good.map((x) => x.id)).size === e.good.length;
  const t = run(tr, transits, (p) => ({ id: p.cand.id, n: p.row.n, score: p.score }));
  out.transits = t.good; out.transitsSure = t.whole;
  return out;
}

module.exports = { readPanel, parsePanel, matchPanel, looksLikePanel, ensureHelper, nameScore, readTag };
