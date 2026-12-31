use super::{facing::BIG, round, Check, Turn};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Diagnostics {
    pub checks: u64,
    pub whys: BTreeMap<String, u64>,
    pub last_check: Option<Value>,
    pub big: Option<Value>,
}

impl Diagnostics {
    pub fn record(
        &mut self,
        t: i64,
        source: &str,
        check: Option<Check>,
        turn: Option<Turn>,
        lag: Option<i64>,
    ) -> Option<Value> {
        let one = |n: f64| round(n * 10.0) / 10.0;
        let mut rec = json!({"t":t,"source":source});
        let moved = check.filter(|c| c.moved >= 5.0 && c.err.is_some());
        let turned = turn.filter(|c| c.turned.abs() >= 10.0 || c.off.abs() > BIG);
        if moved.is_none() && turned.is_none() {
            return None;
        }
        if let Some(c) = moved {
            rec["moved"] = json!(one(c.moved));
            rec["off"] = json!(one(c.err.unwrap()));
            rec["margin"] = json!(one(c.r));
            rec["secs"] = json!(round(c.secs) as i64);
        }
        if let Some(lag) = lag {
            rec["lag"] = json!(lag);
        }
        if let Some(c) = turned {
            rec["turned"] = json!(round(c.turned) as i64);
            rec["facingOff"] = json!(one(c.off));
        }
        if let Some(aimed) = check.and_then(|c| c.aim_found) {
            // The aim was read the wrong way round until this photo.
            rec["aimFound"] = json!(aimed);
        }
        let why = turn.and_then(|c| c.why);
        let why_pos = moved
            .filter(|c| one(c.err.unwrap()) > one(c.r).max(5.0))
            .map(|c| {
                if turn.is_some_and(|t| t.off.abs() > BIG) || c.bend.is_some_and(|b| b.abs() > BIG)
                {
                    "direction"
                } else if c.went < 0.7 * c.said {
                    "slower"
                } else if c.went > 1.3 * c.said {
                    "faster"
                } else {
                    "unknown"
                }
            });
        if let Some(why) = why {
            rec["why"] = json!(why);
            *self.whys.entry(format!("facing:{why}")).or_default() += 1;
        }
        if let Some(why) = why_pos {
            rec["whyPos"] = json!(why);
            *self.whys.entry(format!("position:{why}")).or_default() += 1;
        }
        if why.is_some() || why_pos.is_some() {
            self.big = Some(
                json!({"t":t,"facingOff":why.map(|_| &rec["facingOff"]),"why":why,
                "off":why_pos.map(|_| &rec["off"]),"margin":rec["margin"],"whyPos":why_pos,"secs":rec["secs"]}),
            );
        }
        self.checks += 1;
        if moved.is_some() {
            self.last_check = Some(rec.clone());
        }
        Some(rec)
    }
}
