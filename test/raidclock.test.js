'use strict';
// Plain-node checks for reading the raid's clock out of the game's output log.
// Run: node test/raidclock.test.js
// The lines are the game's own, from the sessions of 26 Dec 2026 (game 1.4.0.0), unless a
// comment says a line is made up.
const assert = require('assert');
const { parseTimer, parseEscapeUpdate, timeOfDay, span, between } = require('../src/raidclock.js');
const { tsOf } = require('../src/logs.js');

let n = 0;
function test(name, fn) { fn(); n++; console.log('ok  ' + name); }

const MIN = 60000;
const V = '|1.4.0.0.49581|Info|output|';
const NEVER = '01/01/0001 00:00:00';
// a clock line as the game writes it
const timer = (stamp, utcNow, start, escape, past, startTime, session) =>
  stamp + V + 'GameTimer utcNow:' + utcNow + ' start:' + start + ' escape:' + escape + ' PastTime:' + past + ' stop:' + NEVER + ' (startTime:' + startTime + ', sessionTime:' + session + ')';

// Ground Zero as a PMC, 23:40
const PMC = '2026-02-10 23:40:03.290|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 22:40:03 start:02/10/2026 22:40:03 escape:02/10/2026 23:10:03 PastTime:00:00:00.0010000 stop:01/01/0001 00:00:00 (startTime:02/10/2026 22:40:03, sessionTime:00:30:00)';
// Interchange as a PMC, 19:05: the PC's clock was 24 s ahead of the game's that evening
const SKEWED = '2026-02-10 19:05:23.876|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 18:05:00 start:02/10/2026 18:05:00 escape:02/10/2026 18:45:00 PastTime:00:00:00.0010000 stop:01/01/0001 00:00:00 (startTime:02/10/2026 18:05:00, sessionTime:00:40:00)';
// Factory as a Scav, 20:40: joined a raid that was 7 min 21 s old
const SCAV = '2026-02-10 20:40:25.824|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 19:40:02 start:02/10/2026 19:32:41 escape:02/10/2026 19:52:41 PastTime:00:07:21.0720000 stop:01/01/0001 00:00:00 (startTime:02/10/2026 19:32:41, sessionTime:00:20:00)';
// Woods as a PMC, 22:05: let in 27 s after the raid began
const LATE = '2026-02-10 22:05:03.165|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 21:04:39 start:02/10/2026 21:04:13 escape:02/10/2026 21:39:13 PastTime:00:00:26.8250000 stop:01/01/0001 00:00:00 (startTime:02/10/2026 21:04:13, sessionTime:00:35:00)';
// a raid that is not on a server (18:19): an end, but no session time
const LOCAL = '2026-02-10 18:19:28.532|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 17:19:05 start:02/10/2026 17:19:05 escape:02/10/2026 17:49:05 PastTime:00:00:00 stop:01/01/0001 00:00:00 (startTime:, sessionTime:)';
// the hideout (20:53): no end at all
const HIDEOUT = '2026-02-10 20:53:37.431|1.4.0.0.49581|Info|output|GameTimer utcNow:02/10/2026 19:53:14 start:02/10/2026 19:53:14 escape: PastTime:00:00:00 stop:01/01/0001 00:00:00 (startTime:, sessionTime:)';
// what the game writes just before every clock line
const FIRST_UPDATE = '2026-02-10 23:40:03.290|1.4.0.0.49581|Info|output|Escape dateTime update to:02/10/2026 23:10:03 from:';

test('clock line: a PMC raid ends its whole length after the line', () => {
  assert.deepStrictEqual(parseTimer(PMC), { endOffsetMs: 30 * MIN - 1, sessionMs: 30 * MIN, pastMs: 1, escape: (23 * 60 + 10) * MIN + 3000 });
});
test('clock line: the PC\'s clock and time zone do not come into it', () => {
  // the stamp says 19:05:23.876, the game's clock 18:05:00: an hour and 24 s apart
  const c = parseTimer(SKEWED);
  assert.strictEqual(c.endOffsetMs, 40 * MIN - 1);
  assert.strictEqual(c.sessionMs, 40 * MIN);
  // line time + offset is the same time on the PC's clock wherever the PC is
  const zone = process.env.TZ;
  for (const tz of ['UTC', 'Asia/Tokyo', 'America/Los_Angeles', 'Europe/Berlin']) {
    process.env.TZ = tz;
    const end = new Date(tsOf(PMC) + parseTimer(PMC).endOffsetMs);
    assert.deepStrictEqual([end.getDate(), end.getHours(), end.getMinutes(), end.getSeconds(), end.getMilliseconds()], [11, 0, 10, 3, 289], tz);
  }
  if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone;
});
test('clock line: a Scav who joins late has only the rest of the raid', () => {
  const c = parseTimer(SCAV);
  assert.deepStrictEqual([c.sessionMs, c.pastMs], [20 * MIN, 7 * MIN + 21072]);
  assert.strictEqual(c.endOffsetMs, 12 * MIN + 38928);                 // 20:00 less 7:21.072
  assert.strictEqual(parseTimer(LATE).endOffsetMs, 35 * MIN - 26825);  // a PMC let in 27 s late
});
test('clock line: without a session time the two stamps tell the end', () => {
  assert.deepStrictEqual(parseTimer(LOCAL), { endOffsetMs: 30 * MIN, sessionMs: null, pastMs: 0, escape: (17 * 60 + 49) * MIN + 5000 });
});
test('clock line: the stamps win when the session time does not fit them', () => {
  // made up: a session time of 45 minutes on a raid whose stamps are 30 minutes apart
  const odd = timer('2026-02-10 23:40:03.290', '02/10/2026 22:40:03', '02/10/2026 22:40:03', '02/10/2026 23:10:03', '00:00:00.0010000', '02/10/2026 22:40:03', '00:45:00');
  assert.deepStrictEqual([parseTimer(odd).endOffsetMs, parseTimer(odd).sessionMs], [30 * MIN, 45 * MIN]);
  // made up: a raid already over when the player comes in
  const over = timer('2026-02-10 23:40:03.290', '02/10/2026 22:40:03', '02/10/2026 22:00:00', '02/10/2026 22:30:00', '00:40:03.5000000', '02/10/2026 22:00:00', '00:30:00');
  assert.strictEqual(parseTimer(over).endOffsetMs, -(10 * MIN + 3500));
});
test('clock line: no end in the hideout, and a date of the year 1 is no date', () => {
  assert.strictEqual(parseTimer(HIDEOUT), null);
  assert.strictEqual(parseTimer(PMC.replace('escape:02/10/2026 23:10:03', 'escape:' + NEVER)), null);
  assert.strictEqual(parseTimer(PMC.replace('utcNow:02/10/2026 22:40:03', 'utcNow:' + NEVER)), null);
  assert.strictEqual(parseTimer(PMC.replace('escape:02/10/2026 23:10:03', 'escape:soon')), null);
  // a broken time gone by is left out, the end still stands
  assert.deepStrictEqual(parseTimer(PMC.replace('PastTime:00:00:00.0010000', 'PastTime:?')), { endOffsetMs: 30 * MIN, sessionMs: 30 * MIN, pastMs: null, escape: (23 * 60 + 10) * MIN + 3000 });
});
test('clock line: other lines of the output log are not clock lines', () => {
  for (const line of [
    '', null, undefined,
    '2026-02-10 23:40:03.290|1.4.0.0.49581|Info|output|Session time update to:00:30:00 from:00:30:00',
    '2026-02-10 23:40:03.290|1.4.0.0.49581|Info|output|application|GameStarted:47.33(11.66) real:64.48(12.02) diff:17.15',
    'EFT.GameTimer:Start(Nullable`1, Nullable`1)',
    'EFT.GameTimerExtension:Start(GameTimer, Single, Int32)',
    FIRST_UPDATE,
    PMC.slice(0, 120), // cut off in mid-write
  ]) assert.strictEqual(parseTimer(line), null, String(line));
});
test('clock line: a raid over midnight, and dates written another way', () => {
  // made up after the game's pattern: the game's clock passes midnight during the raid
  const night = timer('2026-02-11 00:50:10.500', '02/10/2026 23:50:10', '02/10/2026 23:50:10', '02/11/2026 00:25:10', '00:00:00', '02/10/2026 23:50:10', '00:35:00');
  assert.strictEqual(parseTimer(night).endOffsetMs, 35 * MIN);
  // made up: day first, year first, a 12-hour clock - and no session time to lean on
  const dayFirst = timer('2026-02-11 00:50:10.500', '26.12.2026 23:50:10', '26.12.2026 23:50:10', '27.12.2026 00:25:10', '00:00:00', '', '');
  const yearFirst = timer('2026-02-11 00:50:10.500', '2026-02-10 23:50:10', '2026-02-10 23:50:10', '2026-02-11 00:25:10', '00:00:00', '', '');
  const twelve = timer('2026-02-11 00:50:10.500', '02/10/2026 11:50:10 PM', '02/10/2026 11:50:10 PM', '02/11/2026 12:25:10 AM', '00:00:00', '', '');
  for (const line of [dayFirst, yearFirst, twelve]) assert.deepStrictEqual([parseTimer(line).endOffsetMs, parseTimer(line).escape], [35 * MIN, 25 * MIN + 10000], line);
});
test('end moved: read against the raid\'s clock line', () => {
  const c = parseTimer(PMC);
  // made up after the game's pattern (no raid in the logs had its end moved): five minutes sooner, ten later
  const sooner = '2026-02-10 23:50:00.000|1.4.0.0.49581|Info|output|Escape dateTime update to:02/10/2026 23:05:03 from:02/10/2026 23:10:03';
  const later = '2026-02-10 23:55:00.000|1.4.0.0.49581|Info|output|Escape dateTime update to:02/10/2026 23:20:03 from:02/10/2026 23:05:03';
  assert.deepStrictEqual(parseEscapeUpdate(sooner, c), { endOffsetMs: 25 * MIN - 1 });
  assert.deepStrictEqual(parseEscapeUpdate(later, c), { endOffsetMs: 40 * MIN - 1 }); // always counted from the clock line
  // past midnight on the game's clock
  assert.deepStrictEqual(parseEscapeUpdate(sooner.replace('to:02/10/2026 23:05:03', 'to:02/11/2026 00:40:03'), c), { endOffsetMs: 120 * MIN - 1 });
});
test('end moved: nothing to say without an old end, a new end or a clock line', () => {
  const c = parseTimer(PMC);
  assert.strictEqual(parseEscapeUpdate(FIRST_UPDATE, c), null, 'the line before the clock line of a new raid');
  assert.strictEqual(parseEscapeUpdate(FIRST_UPDATE + '\r', c), null);
  const moved = '2026-02-10 23:50:00.000|1.4.0.0.49581|Info|output|Escape dateTime update to:02/10/2026 23:05:03 from:02/10/2026 23:10:03';
  assert.strictEqual(parseEscapeUpdate(moved, null), null);
  assert.strictEqual(parseEscapeUpdate(moved, undefined), null);
  assert.strictEqual(parseEscapeUpdate(moved.replace('to:02/10/2026 23:05:03', 'to:' + NEVER), c), null);
  assert.strictEqual(parseEscapeUpdate(moved.replace('from:02/10/2026 23:10:03', 'from:' + NEVER), c), null);
  assert.strictEqual(parseEscapeUpdate(PMC, c), null);
  assert.strictEqual(parseEscapeUpdate('', c), null);
});
test('times of day and time spans as the game writes them', () => {
  assert.strictEqual(timeOfDay('02/10/2026 22:40:03'), (22 * 60 + 40) * MIN + 3000);
  assert.strictEqual(timeOfDay('02/10/2026 00:00:00'), 0);
  for (const bad of ['', ' ', null, undefined, NEVER, '02/10/2026', '22:40:03', '02/10/2026 25:00:00', '02/10/2026 22:61:00', 'escape'])
    assert.strictEqual(timeOfDay(bad), null, String(bad));
  assert.strictEqual(span('00:30:00'), 30 * MIN);
  assert.strictEqual(span('00:07:21.0720000'), 7 * MIN + 21072);
  assert.strictEqual(span('00:00:00'), 0);
  assert.strictEqual(span('1.02:03:04.5'), ((26 * 60 + 3) * 60 + 4) * 1000 + 500);
  assert.strictEqual(span('-00:00:05'), -5000);
  for (const bad of ['', null, undefined, '30', '00:30', 'soon']) assert.strictEqual(span(bad), null, String(bad));
  assert.strictEqual(between(23 * 60 * MIN, 30 * MIN), 90 * MIN);   // over midnight
  assert.strictEqual(between(30 * MIN, 23 * 60 * MIN), -90 * MIN);
  assert.strictEqual(between(5000, 5000), 0);
});

process.on('beforeExit', () => console.log('\n' + n + ' checks passed'));
