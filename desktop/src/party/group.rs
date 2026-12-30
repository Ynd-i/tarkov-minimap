//! Position cadence and peer liveness are independent of relay connections.
use super::wire::{display_name, random_id, truncate, Key};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const SEND_MIN_MS: i64 = 100;
const SEND_MOVING_MS: i64 = 500;
const HOLD_MS: i64 = 1_000;
const HEARTBEAT_MS: i64 = 5_000;
const PEER_GONE_MS: i64 = 60_000;
const GONE_KEEP_MS: i64 = 600_000;
const STALE_MS: i64 = 20_000;
const CLOCK_MS: i64 = 300_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Position {
    map: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
    yaw: Option<f64>,
    vx: Option<f64>,
    vz: Option<f64>,
    r: Option<f64>,
    in_raid: bool,
}

// Math.round in the source client resolves ties toward positive infinity.
fn round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

impl Position {
    pub fn clean(input: &Value) -> Self {
        let mut position = Self {
            map: input["map"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| truncate(s, 40).to_owned()),
            in_raid: input["inRaid"] == true,
            ..Self::default()
        };
        let tenth = |n: f64| round(n * 10.) / 10.;
        if let (Some(x), Some(z)) = (input["x"].as_f64(), input["z"].as_f64()) {
            position.x = Some(tenth(x));
            position.z = Some(tenth(z));
            position.y = input["y"].as_f64().map(tenth);
            position.yaw = input["yaw"]
                .as_f64()
                .map(|h| round((h % 360. + 360.) % 360.));
            position.r = input["r"].as_f64().map(|r| round(r).max(0.));
            if let (Some(vx), Some(vz)) = (input["vx"].as_f64(), input["vz"].as_f64()) {
                position.vx = Some(tenth(vx));
                position.vz = Some(tenth(vz));
            }
        }
        position
    }

    fn from_message(message: &Value) -> Self {
        let mut position = Self {
            map: message["m"].as_str().map(|s| truncate(s, 40).to_owned()),
            in_raid: message["g"].as_f64() == Some(1.0),
            ..Self::default()
        };
        let p = &message["p"];
        if let (Some(x), Some(z)) = (p[0].as_f64(), p[2].as_f64()) {
            position.x = Some(x);
            position.z = Some(z);
            position.y = p[1].as_f64();
            position.yaw = message["h"].as_f64();
            position.r = message["r"].as_f64();
            let speed = &message["s"];
            if let (Some(vx), Some(vz)) = (speed[0].as_f64(), speed[1].as_f64()) {
                if vx.hypot(vz) < 12. {
                    position.vx = Some(vx);
                    position.vz = Some(vz);
                }
            }
        }
        position
    }

    fn write_to(&self, message: &mut Value) {
        message["g"] = json!(u8::from(self.in_raid));
        if let Some(map) = &self.map {
            message["m"] = json!(map);
        }
        if self.x.is_some() {
            message["p"] = json!([self.x, self.y, self.z]);
            message["h"] = json!(self.yaw);
            message["r"] = json!(self.r);
            if self.vx.is_some() {
                message["s"] = json!([self.vx, self.vz]);
            }
        }
    }

    fn incompatible(&self, other: &Self) -> bool {
        self.map != other.map
            || self.in_raid != other.in_raid
            || self.x.is_some() != other.x.is_some()
            || self.yaw.is_some() != other.yaw.is_some()
    }

    fn turn(&self, other: &Self) -> f64 {
        let diff = self.yaw.unwrap_or_default() - other.yaw.unwrap_or_default();
        ((diff + 540.) % 360. - 180.).abs()
    }

    fn height_change(&self, other: &Self) -> f64 {
        (self.y.unwrap_or_default() - other.y.unwrap_or_default()).abs()
    }

    fn differs(&self, other: &Self) -> bool {
        self.incompatible(other)
            || self.r != other.r
            || self.turn(other) >= 3.
            || self.height_change(other) >= 0.5
            || (self.x.unwrap_or_default() - other.x.unwrap_or_default())
                .hypot(self.z.unwrap_or_default() - other.z.unwrap_or_default())
                >= 0.5
    }

    // Compare against the position extrapolated by the peer's marker.
    fn urgent(&self, sent: &Self, elapsed: i64) -> bool {
        if self.incompatible(sent) {
            return true;
        }
        let (Some(x), Some(z), Some(old_x), Some(old_z)) = (self.x, self.z, sent.x, sent.z) else {
            return false;
        };
        let seconds = elapsed.clamp(0, HOLD_MS) as f64 / 1000.;
        let vx = sent.vx.unwrap_or_default();
        let vz = sent.vz.unwrap_or_default();
        (x - old_x - vx * seconds).hypot(z - old_z - vz * seconds) >= 0.4
            || (self.vx.unwrap_or_default() - vx).hypot(self.vz.unwrap_or_default() - vz) >= 0.7
            || self.height_change(sent) >= 0.5
            || self.turn(sent) >= 4.
    }
}

struct Peer {
    n: u64,
    lag: i64,
    seen: i64,
    at: i64,
    name: String,
    position: Position,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Change {
    None,
    Heard,
    Visible,
}

pub(super) struct Group {
    key: Key,
    id: String,
    name: String,
    sequence: u64,
    current: Position,
    sent: Option<Position>,
    sent_at: i64,
    dirty: bool,
    peers: IndexMap<String, Peer>,
    gone: HashMap<String, (u64, i64)>,
    pub clock_off: bool,
    echo: Option<f64>,
    echo_n: u64,
}

impl Group {
    pub fn new(key: Key, name: String) -> Option<Self> {
        Some(Self {
            key,
            id: random_id()?,
            name,
            sequence: 0,
            current: Position::default(),
            sent: None,
            sent_at: 0,
            dirty: true,
            peers: IndexMap::new(),
            gone: HashMap::new(),
            clock_off: false,
            echo: None,
            echo_n: 0,
        })
    }

    pub fn update(&mut self, position: Position) {
        self.dirty |= self.sent.as_ref().is_none_or(|sent| position.differs(sent));
        self.current = position;
    }

    pub fn due(&self, now: i64) -> bool {
        let Some(sent) = &self.sent else { return true };
        let waited = now.saturating_sub(self.sent_at);
        let moving =
            self.current.vx.unwrap_or_default() != 0. || self.current.vz.unwrap_or_default() != 0.;
        !(0..HEARTBEAT_MS).contains(&waited)
            || ((self.dirty || moving) && waited >= SEND_MOVING_MS)
            || (waited >= SEND_MIN_MS && self.current.urgent(sent, waited))
    }

    pub fn publish(&mut self, now: i64, bye: bool, broadcast: impl FnOnce(&[u8]) -> bool) {
        self.sequence += 1;
        let mut msg = json!({"v":1, "i":self.id, "n":self.sequence, "t":now, "a":self.name});
        if bye {
            msg["bye"] = json!(1);
        } else {
            self.current.write_to(&mut msg);
        }
        if let Some(payload) = self.key.seal(&msg) {
            if broadcast(&payload) && !bye {
                self.sent = Some(self.current.clone());
                self.sent_at = now;
                self.dirty = false;
            }
        }
    }

    pub fn delay(&self) -> Option<i64> {
        self.echo.map(|ms| round(ms) as i64)
    }

    pub fn snapshot(&self) -> Vec<Value> {
        self.peers
            .iter()
            .map(|(id, peer)| {
                let mut value = json!(peer.position);
                value["id"] = json!(id);
                value["name"] = json!(peer.name);
                value["at"] = json!(peer.at);
                value["seen"] = json!(peer.seen);
                value
            })
            .collect()
    }

    pub fn expire(&mut self, now: i64) -> bool {
        let before = self.peers.len();
        self.peers.retain(|id, peer| {
            let alive = now.saturating_sub(peer.seen) <= PEER_GONE_MS;
            if !alive {
                self.gone.insert(id.clone(), (peer.n, now));
            }
            alive
        });
        self.gone
            .retain(|_, (_, t)| now.saturating_sub(*t) <= GONE_KEEP_MS);
        before != self.peers.len()
    }

    pub fn receive(&mut self, data: &mut [u8], now: i64) -> Change {
        let Some(msg) = self.key.open(data) else {
            return Change::None;
        };
        let Some(id) = msg["i"].as_str() else {
            return Change::None;
        };
        if msg["v"].as_f64() != Some(1.) || id.encode_utf16().count() > 32 {
            return Change::None;
        }
        let (Some(n), Some(stamp)) = (msg["n"].as_f64(), msg["t"].as_f64()) else {
            return Change::None;
        };
        if n <= 0. || n.fract() != 0. {
            return Change::None;
        }
        let n = n as u64;
        let lag = now.saturating_sub(stamp as i64);
        if id == self.id {
            if n > self.echo_n && (0..5_000).contains(&lag) {
                let previous = self.delay();
                self.echo_n = n;
                let ms = lag as f64;
                self.echo = Some(self.echo.map_or(ms, |old| old + (ms - old) * 0.1));
                if self.delay() != previous {
                    return Change::Visible;
                }
            }
            return Change::None;
        }
        let old = self.peers.get(id);
        if self.gone.get(id).is_some_and(|(last, _)| n <= *last) || old.is_some_and(|p| n <= p.n) {
            return Change::None;
        }
        if old.is_none() && lag.unsigned_abs() > (STALE_MS + CLOCK_MS) as u64 {
            if !self.clock_off {
                self.clock_off = true;
                return Change::Visible;
            }
            return Change::None;
        }
        // The fastest message from this sender estimates the difference between PC clocks.
        let base = old.map_or(lag, |p| p.lag.min(lag));
        let extra = lag.saturating_sub(base);
        if extra > STALE_MS {
            return Change::None;
        }
        if msg["bye"] == 1 || msg["bye"] == true {
            self.gone.insert(id.to_owned(), (n, now));
            return if self.peers.shift_remove(id).is_some() {
                Change::Visible
            } else {
                Change::None
            };
        }
        let peer = Peer {
            n,
            lag: base,
            seen: now,
            at: now.saturating_sub(extra + self.delay().unwrap_or(50).min(400)),
            name: display_name(msg["a"].as_str().unwrap_or_default()).to_owned(),
            position: Position::from_message(&msg),
        };
        let changed = old.is_none_or(|p| p.name != peer.name || p.position != peer.position);
        self.peers.insert(id.to_owned(), peer);
        if changed {
            Change::Visible
        } else {
            Change::Heard
        }
    }
}
