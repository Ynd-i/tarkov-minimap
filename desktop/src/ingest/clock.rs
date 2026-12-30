use super::rx;

// The PC and server clocks can disagree. Apply the server's *duration* to the local log stamp.
fn time_of_day(raw: &str) -> Option<i64> {
    let m =
        rx!(r"(?i)^(\d{1,4})[/.-]\d{1,2}[/.-](\d{1,4}) (\d{1,2}):(\d{2}):(\d{2})(?: ?([AP])M)?$")
            .captures(raw.trim())?;
    if [&m[1], &m[2]]
        .iter()
        .any(|s| s.len() == 4 && s.parse::<u32>().unwrap_or(0) < 2000)
    {
        return None;
    }
    let mut hour = m[3].parse::<i64>().ok()?;
    if let Some(am) = m.get(6) {
        hour = hour % 12
            + if am.as_str().eq_ignore_ascii_case("P") {
                12
            } else {
                0
            };
    }
    let minute = m[4].parse::<i64>().ok()?;
    let second = m[5].parse::<i64>().ok()?;
    (hour < 24 && minute < 60 && second < 60).then_some(((hour * 60 + minute) * 60 + second) * 1000)
}
fn duration(s: &str) -> Option<i64> {
    let m = rx!(r"^(-)?(?:(\d+)\.)?(\d{1,2}):(\d\d):(\d\d)(?:\.(\d+))?$").captures(s.trim())?;
    let n = |idx| m.get(idx).map_or(Some(0i64), |v| v.as_str().parse().ok());
    let frac = m.get(6).map_or(0.0_f64, |p| {
        format!("0.{}", p.as_str()).parse().unwrap_or(0.)
    });
    let ms = n(2)?
        .checked_mul(86_400_000)?
        .checked_add((n(3)? * 3600 + n(4)? * 60 + n(5)?) * 1000 + (frac * 1000.).round() as i64)?;
    Some(if m.get(1).is_some() { -ms } else { ms })
}
fn between(a: i64, b: i64) -> i64 {
    (b - a + 43_200_000).rem_euclid(86_400_000) - 43_200_000
}

pub(super) struct Timer {
    end: i64,
    escape: i64,
}
impl Timer {
    pub(super) fn read(last: &mut Option<Self>, t: i64, line: &str) -> Option<i64> {
        if line.contains("|GameTimer ") {
            *last = None;
            let fields=rx!(r"\|GameTimer utcNow:(.*?) start:.*? escape:(.*?) PastTime:(.*?) stop:.*? \(startTime:.*?, sessionTime:(.*?)\)").captures(line)?;
            let escape = time_of_day(&fields[2])?;
            let mut offset = between(time_of_day(&fields[1])?, escape);
            if let (Some(len), Some(past)) = (duration(&fields[4]), duration(&fields[3])) {
                if let Some(left) = len.checked_sub(past).filter(|n| n.abs_diff(offset) < 1000) {
                    offset = left;
                }
            }
            let end = t + offset;
            *last = Some(Self { end, escape });
            Some(end)
        } else {
            let original = last.as_ref()?;
            let (to, from) = line
                .split_once("|Escape dateTime update to:")?
                .1
                .split_once(" from:")?;
            time_of_day(from)?;
            Some(original.end + between(original.escape, time_of_day(to)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_handles_midnight_late_entry_and_multiple_updates() {
        let mut clock = None;
        let s="|GameTimer utcNow:2026/12/20 11:55:00 PM start:x escape:12/21/2026 12:25:00 AM PastTime:00:00:00.0010000 stop:none (startTime:, sessionTime:00:30:00)";
        assert_eq!(Timer::read(&mut clock, 300, s), Some(1_800_299));
        let change = "|Escape dateTime update to:2026-12-21 00:20:00 from:2026-12-21 00:25:00";
        assert_eq!(Timer::read(&mut clock, 400, change), Some(1_500_299));
        assert_eq!(Timer::read(&mut clock, 500, change), Some(1_500_299));
        assert_eq!(
            Timer::read(&mut clock, 600, &s.replace("12/21/2026", "01/01/0001")),
            None
        );
        assert!(Timer::read(&mut clock, 700, change).is_none());
        assert_eq!(duration("1.02:03:04.5"), Some(93_784_500));
        assert_eq!(duration("-00:00:05"), Some(-5000));
    }
}
