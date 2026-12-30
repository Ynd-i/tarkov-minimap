//! A confirmed crossing and the selected camera width are independent.
//! A one-way setting can leave the close view active after an exit.
use super::{camera::raid_span, ended, epoch, text};
use serde_json::Value;

#[derive(Default, Debug)]
pub(super) struct RaidZoom {
    pub enabled: bool,
    pub outside_span: f64,
    pub inside: bool,
    pub watch: bool,
    start: Option<i64>,
    fit_outside: bool,
    fit_at_end: bool,
    enter: bool,
    leave: bool,
    close: bool,
    votes: u8,
}

impl RaidZoom {
    pub fn overview(&self) -> bool {
        self.fit_at_end || (self.fit_outside && !self.close)
    }

    pub fn span(&self) -> f64 {
        if self.overview() {
            0.
        } else if self.close && self.outside_span > 120. {
            (self.outside_span * 0.6).min(110.)
        } else {
            self.outside_span
        }
    }

    // True when a settings change requires a new scale. Repeated status
    // events must not discard a manually adjusted zoom.
    pub fn configure(&mut self, state: &Value, raid: &Value, changed_map: bool) -> bool {
        let s = &state["settings"];
        let key = text(&state["map"]["key"]);
        let previous = (self.overview(), self.span());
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
        let start = epoch(&raid["startT"]).filter(|&t| t != 0);
        self.watch = start.is_some() && !ended(raid) && (self.enter || self.leave);
        if changed_map || start != self.start || !(self.enter || self.leave) || fit_at_end {
            self.inside = false;
            self.close = false;
            self.votes = 0;
        }
        self.start = start;
        if !self.enter || (self.leave && !self.inside) {
            self.close = false;
        } else if self.inside {
            self.close = true;
        }
        first_fit || previous != (self.overview(), self.span())
    }

    // Poll twice a second. Only three consecutive samples in the new
    // location count, even if the zoom for that direction is disabled.
    pub fn sample(&mut self, inside: bool) -> bool {
        if !self.watch || self.inside == inside {
            self.votes = 0;
            return false;
        }
        self.votes += 1;
        if self.votes < 3 {
            return false;
        }
        self.votes = 0;
        self.inside = inside;
        if (inside && !self.enter) || (!inside && !self.leave) {
            return false;
        }
        self.close = inside;
        true
    }
}
