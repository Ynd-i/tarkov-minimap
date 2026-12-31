//! A confirmed crossing and the selected camera width are independent.
//! A one-way setting can leave the close view active after an exit.
use super::{camera::raid_span, ended, epoch, text, Rect};
use serde_json::Value;

#[derive(Default, Debug)]
pub(super) struct RaidZoom {
    pub enabled: bool,
    pub outside_span: f64,
    /// The building the player is in, on the map.
    pub inside: Option<Rect>,
    /// The building the close view was made for.
    pub close: Option<Rect>,
    pub watch: bool,
    pub fit_outside: bool,
    start: Option<i64>,
    fit_at_end: bool,
    enter: bool,
    leave: bool,
    /// Forced pictures need to know about buildings too, whatever the zoom does.
    track: bool,
    next: Option<Rect>,
    votes: u8,
}

impl RaidZoom {
    pub fn overview(&self) -> bool {
        self.fit_at_end || (self.fit_outside && self.close.is_none())
    }

    /// Whether a crossing changes the view.
    pub fn zooms(&self) -> bool {
        self.enter || self.leave
    }

    /// The building to keep in view.
    pub fn framed(&self) -> Option<Rect> {
        self.inside
            .filter(|_| self.close.is_some() && !self.overview())
    }

    // True when a settings change requires a new scale. Repeated status
    // events must not discard a manually adjusted zoom.
    pub fn configure(&mut self, state: &Value, raid: &Value, changed_map: bool) -> bool {
        let s = &state["settings"];
        let key = text(&state["map"]["key"]);
        let previous = (self.overview(), self.outside_span, self.close);
        let enabled = s["autoZoom"] != false;
        let fit_at_end = enabled && ended(raid) && s["zoomOnEnd"] == true;
        let first_fit = (self.enabled && !enabled) || (fit_at_end && !self.fit_at_end);
        self.enabled = enabled;
        self.fit_at_end = fit_at_end;
        self.fit_outside = !enabled || s["zoomOnStart"] == false;
        self.outside_span = raid_span(&s["raidView"], key);
        let buildings =
            enabled && (self.outside_span > 120. || (self.fit_outside && self.outside_span > 0.));
        self.enter = buildings && s["indoorZoom"] != false;
        self.leave = buildings && s["outdoorZoom"] != false;
        self.track = s["autoShot"] == true && s["forceShot"] == true;
        let watch = self.zooms() || self.track;
        let start = epoch(&raid["startT"]).filter(|&t| t != 0);
        self.watch = start.is_some() && !ended(raid) && watch;
        if changed_map || start != self.start || !watch || fit_at_end {
            self.inside = None;
            self.close = None;
            self.votes = 0;
        }
        self.start = start;
        if !self.enter || (self.leave && self.inside.is_none()) {
            self.close = None;
        } else if self.inside.is_some() {
            self.close = self.inside;
        }
        first_fit || previous != (self.overview(), self.outside_span, self.close)
    }

    // Poll twice a second. Only three consecutive samples in the new
    // location count, even if the zoom for that direction is disabled.
    pub fn sample(&mut self, inside: Option<Rect>) -> bool {
        if !self.watch || self.inside == inside {
            self.votes = 0;
            return false;
        }
        if self.votes == 0 || self.next != inside {
            self.next = inside;
            self.votes = 0;
        }
        self.votes += 1;
        if self.votes < 3 {
            return false;
        }
        self.votes = 0;
        self.inside = inside;
        if inside.is_some() && self.enter {
            self.close = inside;
        } else if inside.is_none() && self.leave {
            self.close = None;
        }
        true
    }
}
