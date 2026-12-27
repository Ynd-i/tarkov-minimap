'use strict';
// When a raid ends, from the game's output log. As the countdown ends the game writes one line:
//
//   2026-12-26 23:40:03.290|1.4.0.0.49581|Info|output|GameTimer utcNow:12/26/2026 22:40:03
//     start:12/26/2026 22:40:03 escape:12/26/2026 23:10:03 PastTime:00:00:00.0010000
//     stop:01/01/0001 00:00:00 (startTime:12/26/2026 22:40:03, sessionTime:00:30:00)
//
// "utcNow" and the line's own time stamp are the same moment on two clocks: the game's (UTC, set
// by the server) and the PC's (local time; on 26 Dec 2026 it ran 24 s ahead for most of the
// evening). So the raid ends at
//
//   <the line's time stamp> + (escape - utcNow)
//
// whatever the PC's time zone and however wrong its clock. Only the times of day are compared: a
// raid is far shorter than half a day, so the answer does not depend on how the game writes dates.
// A Scav who joins late gets the same line with the time already gone in "PastTime". The hideout
// writes it with an empty "escape", a raid that is not on a server with an empty "sessionTime".

const DAY = 24 * 3600 * 1000;
const STAMP_RE = /^(\d{1,4})[\/.-](\d{1,2})[\/.-](\d{1,4}) (\d{1,2}):(\d{2}):(\d{2})(?: ?([AP])M)?$/i;
const SPAN_RE = /^(-)?(?:(\d+)\.)?(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$/;
const TIMER_RE = /\|GameTimer utcNow:(.*?) start:(.*?) escape:(.*?) PastTime:(.*?) stop:(.*?) \(startTime:(.*?), sessionTime:(.*?)\)/;
const UPDATE_RE = /\|Escape dateTime update to:(.*?) from:(.*?)\s*$/;

// "12/26/2026 22:40:03" -> milliseconds since midnight. null for an empty value, for the year 1
// the game writes when there is no date ("01/01/0001 00:00:00"), and for anything else.
function timeOfDay(text) {
  const m = STAMP_RE.exec(String(text == null ? '' : text).trim());
  if (!m) return null;
  const year = m[1].length === 4 ? +m[1] : m[3].length === 4 ? +m[3] : null;
  if (year != null && year < 2000) return null;
  let h = +m[4];
  if (m[7]) h = (h % 12) + (m[7].toUpperCase() === 'P' ? 12 : 0);
  if (h > 23 || +m[5] > 59 || +m[6] > 59) return null;
  return ((h * 60 + +m[5]) * 60 + +m[6]) * 1000;
}

// "00:07:21.0720000" ([-][days.]hh:mm:ss[.fraction]) -> milliseconds, null when empty or not a time span.
function span(text) {
  const m = SPAN_RE.exec(String(text == null ? '' : text).trim());
  if (!m) return null;
  const ms = (((+(m[2] || 0) * 24 + +m[3]) * 60 + +m[4]) * 60 + +m[5]) * 1000 + (m[6] ? Math.round(+('0.' + m[6]) * 1000) : 0);
  return m[1] ? -ms : ms;
}

// From one time of day to another that is less than half a day away, also across midnight.
function between(from, to) {
  return ((((to - from) % DAY) + DAY + DAY / 2) % DAY) - DAY / 2;
}

// The raid's clock line -> { endOffsetMs, sessionMs, pastMs, escape }, or null (not such a line,
// or no escape time in it).
//   endOffsetMs  the raid ends this long after the line's own time stamp
//   sessionMs    the raid's whole length, null when the line does not say
//   pastMs       how much of it had gone by when the player came in, null when the line does not say
//   escape       the end as a time of day on the game's clock, for parseEscapeUpdate
function parseTimer(line) {
  const m = TIMER_RE.exec(line || '');
  if (!m) return null;
  const now = timeOfDay(m[1]), escape = timeOfDay(m[3]);
  if (now == null || escape == null) return null;
  const sessionMs = span(m[7]), pastMs = span(m[4]);
  let endOffsetMs = between(now, escape);
  // Both stamps are cut to whole seconds. "length - time gone" says the same to the millisecond,
  // so it is used when it agrees with them.
  if (sessionMs != null && pastMs != null && Math.abs(sessionMs - pastMs - endOffsetMs) < 1000) endOffsetMs = sessionMs - pastMs;
  return { endOffsetMs, sessionMs, pastMs, escape };
}

// The game moved the end of the raid: "...|output|Escape dateTime update to:<new end> from:<old end>".
// The line has no "now" of its own, so it is read against the raid's clock line (`timer`: what
// parseTimer returned for it). Returns { endOffsetMs }: the raid now ends this long after THAT
// line's time stamp. null when it is not such a line, when the new end is no date, and when
// "from" is empty: that is the line the game writes just before the clock line of a new raid,
// which says the same and more.
function parseEscapeUpdate(line, timer) {
  const m = UPDATE_RE.exec(line || '');
  if (!m || !timer || timer.escape == null) return null;
  const to = timeOfDay(m[1]);
  if (to == null || timeOfDay(m[2]) == null) return null;
  return { endOffsetMs: timer.endOffsetMs + between(timer.escape, to) };
}

module.exports = { parseTimer, parseEscapeUpdate, timeOfDay, span, between };
