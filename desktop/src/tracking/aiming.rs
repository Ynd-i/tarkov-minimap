//! A toggled aim can only be counted. One click the game ignored, or a gun it
//! lowered by itself, turns aiming and not aiming round until the next reset.
//! Aiming turns about half as far, so the photos show which one it was.
use super::facing::{wrap, Facing, Leg};

/// How sure the photos have to be before the aim is switched.
const SURE: f64 = 0.9;
/// How often the aim changes without anything that could be seen.
const UNSEEN: f64 = 0.02;
/// Share of photos that fit neither way, such as after a missed sprint.
const ODD: f64 = 0.2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    /// The aim button, which the game may ignore.
    Click,
    /// The aim button while the hands may still be busy. It is taken to aim.
    BusyClick,
    /// A key that takes the gun down, unless there was nothing to do.
    Down,
    /// Certain, whatever came before.
    Reset,
}

impl Kind {
    fn odds(self) -> f64 {
        match self {
            Self::Click => 0.04,
            Self::BusyClick => 0.2,
            Self::Down => 0.1,
            Self::Reset => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Mark {
    t: i64,
    kind: Kind,
    was: bool,
    now: bool,
}

impl Mark {
    /// Whether the aim is inverted after this, given that it was before.
    fn after(&self, inverted: bool, failed: bool) -> bool {
        let real = self.was ^ inverted;
        let real = match (self.kind, failed) {
            (Kind::Click, false) => !real,
            (Kind::Click | Kind::Down, true) => real,
            (Kind::BusyClick, true) => !self.now,
            _ => self.now,
        };
        real ^ self.now
    }
}

#[derive(Default)]
pub(super) struct Aiming {
    marks: Vec<Mark>,
    /// The probability that the aim was inverted at the last photo.
    inverted: f64,
}

impl Aiming {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn mark(&mut self, t: i64, kind: Kind, was: bool, now: bool) {
        self.marks.push(Mark { t, kind, was, now });
        if self.marks.len() > 200 {
            self.marks.remove(0);
        }
    }

    /// The player switched it. Returns the last mark since the photo, from
    /// where on it was wrong.
    pub fn flip(&mut self) -> Option<i64> {
        let Some(mark) = self.marks.last_mut() else {
            self.inverted = 0.0;
            return None;
        };
        mark.kind = Kind::Reset;
        mark.now = !mark.now;
        Some(mark.t)
    }

    /// Weigh the turn between two photos. If the aim turned out to be inverted
    /// at the last one, returns whether the player was aiming then and until
    /// when it has to be switched.
    pub fn check(
        &mut self,
        at: i64,
        leg: Option<Leg>,
        facing: &Facing,
        on: bool,
    ) -> Option<(bool, i64)> {
        let seen = self.marks.partition_point(|m| m.t <= at);
        let late = self.marks.split_off(seen);
        let marks = std::mem::replace(&mut self.marks, late);
        let times: Vec<_> = marks.iter().map(|m| m.t).collect();
        let turns = leg.and_then(|leg| Some((leg, facing.stretches(leg, &times)?)));
        let start = self.inverted.clamp(UNSEEN, 1.0 - UNSEEN);
        let mut total = [0.0; 2];
        for before in [false, true] {
            for failed in std::iter::once(None).chain((0..marks.len()).map(Some)) {
                let mut chance = if before { start } else { 1.0 - start };
                let mut inverted = before;
                let mut turned = turns
                    .as_ref()
                    .map_or(0.0, |(_, s)| s[0][usize::from(before)]);
                for (i, mark) in marks.iter().enumerate() {
                    let fails = failed == Some(i);
                    let odds = mark.kind.odds();
                    chance *= if fails { odds } else { 1.0 - odds };
                    inverted = mark.after(inverted, fails);
                    if let Some((_, s)) = &turns {
                        turned += s[i + 1][usize::from(inverted)];
                    }
                }
                if let Some((leg, s)) = &turns {
                    let travel: f64 = s.iter().map(|d| d[0].abs()).sum();
                    let spread = (9.0
                        + (0.03 * turned).powi(2)
                        + (0.008 * travel).powi(2)
                        + (0.15 * leg.near).powi(2))
                    .sqrt();
                    let off = wrap(leg.turned - turned) / spread;
                    let fit = (-0.5 * off * off).exp() / (spread * 2.5066);
                    chance *= (1.0 - ODD) * fit + ODD / 360.0;
                }
                total[usize::from(inverted)] += chance;
            }
        }
        let inverted = total[1] / (total[0] + total[1]);
        self.inverted = inverted + UNSEEN * (1.0 - 2.0 * inverted);
        if inverted <= SURE {
            return None;
        }
        self.inverted = 1.0 - self.inverted;
        let aimed = !self.marks.first().map_or(on, |m| m.was);
        // Anything but a plain click since the photo has already put it right.
        let next = self.marks.iter().position(|m| m.kind != Kind::Click);
        let wrong = next.unwrap_or(self.marks.len());
        for mark in &mut self.marks[..wrong] {
            mark.was = !mark.was;
            mark.now = !mark.now;
        }
        if let Some(mark) = self.marks.get_mut(wrong) {
            mark.was = !mark.was;
            return Some((aimed, mark.t));
        }
        Some((aimed, i64::MAX))
    }
}
