//! Slot numbers survive changes in membership. Motion estimates do not survive a
//! map change or a missed reporting deadline.
use super::camera::Player;
use super::{array, compact_distance, epoch, number, rounded, text, Color, Point};
use serde_json::Value;

const COLORS: [Color; 5] = [0xff7dff6a, 0xffffd84a, 0xffc58bff, 0xffff9b4a, 0xff6ad1ff];
const HOLD_MS: i64 = 1_000;
const SNAP_M: f64 = 40.;
const MOVING_STALE_MS: i64 = 2_000;
const IDLE_STALE_MS: i64 = 12_000;

#[derive(Clone, Copy, Debug)]
struct Pose {
    pos: Point,
    yaw: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct Report {
    at: Option<i64>,
    pose: Pose,
    velocity: Point,
    legacy: bool,
}

impl Report {
    fn stale(self, now: i64) -> bool {
        let limit = if self.velocity == Point::default() {
            IDLE_STALE_MS
        } else {
            MOVING_STALE_MS
        };
        self.at.is_none_or(|t| now.saturating_sub(t) > limit)
    }

    fn plain(self, now: i64) -> Pose {
        let dt = now.saturating_sub(self.at.unwrap_or(now)).clamp(0, HOLD_MS) as f64 / 1000.;
        let pos = self
            .pose
            .pos
            .offset(self.velocity.x * dt, self.velocity.y * dt);
        Pose {
            pos,
            yaw: self.pose.yaw,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Correction {
    offset: Point,
    yaw: f64,
    set_at: i64,
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    report: Report,
    correction: Option<Correction>,
}

impl Glide {
    fn set(previous: Option<Self>, report: Report, now: i64) -> Self {
        let mut next = Self {
            report,
            correction: None,
        };
        let Some(old) = previous else {
            return next;
        };
        let last = old.report;
        if last.at == report.at
            && last.pose.pos == report.pose.pos
            && last.pose.yaw == report.pose.yaw
        {
            return old;
        }
        let was = old.at(now);
        let point = report.plain(now);
        if point.pos.distance(was.pos) <= SNAP_M {
            next.correction = Some(Correction {
                offset: was.pos.offset(-point.pos.x, -point.pos.y),
                yaw: was
                    .yaw
                    .zip(point.yaw)
                    .map_or(0., |(a, b)| (a - b + 180.).rem_euclid(360.) - 180.),
                set_at: now,
            });
        }
        next
    }

    fn remaining(self, now: i64, off: Correction) -> f64 {
        let ease = if self.report.legacy { 200. } else { 80. };
        (-(now.saturating_sub(off.set_at).max(0) as f64) / ease).exp()
    }

    fn at(self, now: i64) -> Pose {
        let mut pose = self.report.plain(now);
        if let Some(off) = self.correction {
            let k = self.remaining(now, off);
            pose.pos = pose.pos.offset(off.offset.x * k, off.offset.y * k);
            if let Some(yaw) = &mut pose.yaw {
                *yaw += off.yaw * k;
            }
        }
        pose
    }

    fn moving(&mut self, now: i64) -> bool {
        let r = self.report;
        if r.velocity != Point::default() && now.saturating_sub(r.at.unwrap_or(now)) < HOLD_MS {
            return true;
        }
        if let Some(off) = self.correction {
            let k = self.remaining(now, off);
            if off.offset.x.hypot(off.offset.y) * k > 0.03 || off.yaw.abs() * k > 0.5 {
                return true;
            }
            self.correction = None;
        }
        false
    }
}

#[derive(Debug)]
struct Peer {
    id: String,
    name: String,
    code: String,
    color: Color,
    height: Option<f64>,
    radius: f64,
    report: Option<Report>,
    glide: Option<Glide>,
    elsewhere: String,
}

#[derive(Debug)]
pub(super) struct Friend {
    pub id: String,
    pub pos: Point,
    pub yaw: Option<f64>,
    pub radius: f64,
    pub color: Color,
    pub close: bool,
    pub stale: bool,
    pub label: String,
    pub edge: String,
}

#[derive(Default, Debug)]
pub(super) struct Squad {
    map: String,
    slots: Vec<String>,
    peers: Vec<Peer>,
}

#[derive(Default)]
pub(super) struct SquadFrame {
    pub friends: Vec<Friend>,
    pub moving: bool,
    pub status: String,
    pub tip: String,
}

pub(crate) fn friend_status(state: &Value, friend: &Value) -> String {
    let name = text(&friend["name"]);
    if friend["inRaid"] != true {
        return format!("{name} · no raid detected");
    }
    let key = text(&friend["map"]);
    let location = if key.is_empty() {
        "in raid"
    } else if state["map"]["key"] == key {
        "on this map"
    } else {
        array(&state["maps"])
            .iter()
            .find(|m| m["key"] == key)
            .and_then(|m| m["name"].as_str())
            .unwrap_or(key)
    };
    let waiting = if friend["x"].is_null() {
        " · waiting for position"
    } else {
        ""
    };
    format!("{name} · {location}{waiting}")
}

impl Squad {
    pub fn update(&mut self, state: &Value, map: &str, now: i64) {
        let mut peers: Vec<_> = array(&state["friends"]).iter().collect();
        peers.sort_by(|a, b| crate::content::compare_name(text(&a["id"]), text(&b["id"])));
        let old = std::mem::take(&mut self.peers);
        for f in &peers {
            let id = text(&f["id"]);
            let name = text(&f["name"]);
            let slot = self.slots.iter().position(|v| v == id).unwrap_or_else(|| {
                if let Some(i) = self
                    .slots
                    .iter()
                    .position(|s| !peers.iter().any(|p| text(&p["id"]) == s))
                {
                    self.slots[i] = id.to_owned();
                    i
                } else {
                    self.slots.push(id.to_owned());
                    self.slots.len() - 1
                }
            });
            let initial = name
                .chars()
                .find(|c| c.is_alphabetic())
                .unwrap_or('#')
                .to_uppercase();
            let code = format!("{initial}{}", slot + 1);
            let here = !map.is_empty() && f["map"] == map && f["inRaid"] == true;
            let report = Point::game(f).filter(|_| here).map(|pos| Report {
                at: epoch(&f["at"]).into_iter().chain(epoch(&f["seen"])).min(),
                pose: Pose {
                    pos,
                    yaw: f["yaw"].as_f64(),
                },
                velocity: Point::new(number(&f["vx"]), number(&f["vz"])),
                legacy: f["vx"].is_null(),
            });
            let prior = old
                .iter()
                .find(|p| p.id == id && self.map == map)
                .and_then(|p| p.glide);
            let glide = report
                .filter(|r| !r.stale(now))
                .map(|r| Glide::set(prior, r, now));
            self.peers.push(Peer {
                id: id.to_owned(),
                name: name.to_owned(),
                code,
                color: COLORS[slot % COLORS.len()],
                height: f["y"].as_f64(),
                radius: number(&f["r"]),
                report,
                glide,
                elsewhere: if report.is_none() {
                    friend_status(state, f)
                } else {
                    String::new()
                },
            });
        }
        if self.map != map {
            self.map = map.to_owned();
        }
    }

    pub fn frame(&mut self, player: Option<Player>, party_on: bool, now: i64) -> SquadFrame {
        let mut frame = SquadFrame::default();
        if party_on {
            frame.status = match self.peers.len() {
                0 => "no friend online".into(),
                1 => "1 friend".into(),
                n => format!("{n} friends"),
            };
        }
        for f in &mut self.peers {
            if !frame.tip.is_empty() {
                frame.tip.push('\n');
            }
            let Some(report) = f.report else {
                frame.tip.push_str(&f.elsewhere);
                continue;
            };
            let stale = report.stale(now);
            if stale {
                f.glide = None;
            }
            let pose = f.glide.map_or(report.pose, |g| g.at(now));
            if let Some(glide) = &mut f.glide {
                frame.moving |= glide.moving(now);
            }
            let mut label = format!("{} {}", f.code, f.name);
            let mut edge = f.code.clone();
            let mut close = false;
            if stale {
                let age = report.at.map_or_else(
                    || " age ?".into(),
                    |t| format!(" {}s ago", now.saturating_sub(t) / 1000),
                );
                label.push_str(&age);
                edge.push_str(&age);
            } else if let Some(p) = player {
                let d = p.place.pos.distance(pose.pos);
                let dy = f.height.zip(p.place.height).map_or(0., |(a, b)| a - b);
                let level = if dy > 3. {
                    "▲"
                } else if dy < -3. {
                    "▼"
                } else {
                    ""
                };
                if !level.is_empty() {
                    label.push(' ');
                    label.push_str(level);
                    edge.push_str(level);
                }
                close = d <= 40.;
                label.push_str(&format!(" {} m", rounded(d)));
                edge.push(' ');
                edge.push_str(&compact_distance(d));
            }
            frame.tip.push_str(&label);
            frame.friends.push(Friend {
                id: f.id.clone(),
                pos: pose.pos,
                yaw: if stale { None } else { pose.yaw },
                radius: if stale { 0. } else { f.radius },
                color: f.color,
                close,
                stale,
                label,
                edge,
            });
        }
        frame
    }
}
