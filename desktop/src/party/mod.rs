//! Optional encrypted position sharing. The window only exchanges the latest local
//! fix and peer snapshot with a worker, never doing a key derivation or socket I/O.
mod group;
mod mqtt;
mod relay;
mod wire;

#[cfg(test)]
mod tests;

use group::{Change, Group, Position};
use relay::{Event, Relay, State, URLS};
use serde_json::{json, Value};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::{
    runtime::Builder,
    sync::{mpsc, watch},
    task::JoinSet,
    time,
};

const REFRESH: Duration = Duration::from_millis(500);

struct View {
    links: [State; URLS.len()],
    clock: bool,
    delay: Option<i64>,
    peers: Vec<Value>,
}

struct Active {
    code: String,
    name: String,
    local: watch::Sender<Position>,
    view: watch::Receiver<View>,
    refreshed: Instant,
}

#[derive(Default)]
pub struct Party {
    active: Option<Active>,
    changed: bool,
    unavailable: bool,
}

impl Party {
    /// Start from settings.party. An invalid saved invitation is cleared and
    /// returns false so the caller can persist that correction.
    pub fn start(&mut self, cfg: &mut Value) -> bool {
        self.leave();
        if !cfg.is_object() {
            *cfg = json!({"code":"", "name":""});
        }
        let raw = cfg["code"].as_str().unwrap_or_default();
        if raw.is_empty() {
            return true;
        }
        let Some(code) = wire::normalize_code(raw) else {
            cfg["code"] = json!("");
            return false;
        };
        let name = match cfg["name"].as_str().unwrap_or_default() {
            "" => "Player",
            value => wire::display_name(value),
        }
        .to_owned();
        let (local, positions) = watch::channel(Position::default());
        let (reports, view) = watch::channel(View {
            links: [State::Connecting; URLS.len()],
            clock: false,
            delay: None,
            peers: vec![],
        });
        let plain = code.replace('-', "");
        let player = name.clone();
        let handle = std::thread::Builder::new()
            .name("party".into())
            .spawn(move || worker(plain, player, positions, reports));
        self.unavailable = handle.is_err();
        if !self.unavailable {
            self.active = Some(Active {
                code,
                name,
                local,
                view,
                refreshed: Instant::now(),
            });
        }
        self.changed = true;
        true
    }

    /// Apply a Friends panel action. Save the settings when the result contains ok=true.
    pub fn action(&mut self, cfg: &mut Value, action: &str, arg: &str) -> Value {
        if let Err(failure) = Self::configure(cfg, action, arg) {
            return failure;
        }
        self.start(cfg);
        json!({"ok":true, "code":cfg["code"]})
    }

    fn configure(cfg: &mut Value, action: &str, arg: &str) -> Result<(), Value> {
        if !cfg.is_object() {
            *cfg = json!({"code":"", "name":""});
        }
        match action {
            "new" => {
                let Some(code) = wire::new_code() else {
                    return Err(json!({"ok":false,"why":"missing"}));
                };
                cfg["code"] = json!(code);
            }
            "join" => {
                let Some(code) = wire::normalize_code(arg) else {
                    return Err(json!({"ok":false,"why":"code"}));
                };
                cfg["code"] = json!(code);
            }
            "leave" => cfg["code"] = json!(""),
            "name" => cfg["name"] = json!(wire::name(arg)),
            _ => return Err(json!({"ok":false})),
        }
        Ok(())
    }

    pub fn update(&self, own: &Value) {
        if let Some(active) = &self.active {
            let position = if own["inRaid"] == true {
                Position::clean(own)
            } else {
                Position::default()
            };
            active.local.send_replace(position);
        }
    }

    /// Visible changes are immediate. Unchanged heartbeats refresh marker ages
    /// at the same half-second interval as the original window.
    pub fn poll(&mut self) -> bool {
        let changed = std::mem::take(&mut self.changed);
        let Some(active) = &mut self.active else {
            return changed;
        };
        let Ok(updated) = active.view.has_changed() else {
            self.active = None;
            self.unavailable = true;
            return true;
        };
        if changed
            || updated
            || (active.refreshed.elapsed() >= REFRESH && !active.view.borrow().peers.is_empty())
        {
            active.view.borrow_and_update();
            active.refreshed = Instant::now();
            return true;
        }
        false
    }

    pub fn status(&self) -> Value {
        let Some(active) = &self.active else {
            return json!({"on":false, "code":"", "available":!self.unavailable});
        };
        let view = active.view.borrow();
        let open = view.links.iter().filter(|s| **s == State::Open).count();
        json!({"on":true,"code":active.code,"name":active.name,"open":open,
            "relays":URLS.len(),"clock":view.clock,"delay":view.delay})
    }

    pub fn peers(&self, now: i64) -> Value {
        let Some(active) = &self.active else {
            return json!([]);
        };
        let mut peers = active.view.borrow().peers.clone();
        for peer in &mut peers {
            let seen = peer["seen"].as_i64().unwrap_or(now);
            peer["age"] = json!(now.saturating_sub(seen).max(0));
        }
        Value::Array(peers)
    }

    pub fn leave(&mut self) {
        // Dropping the only local sender also shuts down the worker on Party drop.
        self.changed |= self.active.take().is_some();
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn worker(
    plain: String,
    name: String,
    positions: watch::Receiver<Position>,
    reports: watch::Sender<View>,
) {
    if reports.is_closed() {
        return;
    }
    let Some(group) = wire::Key::derive(&plain).and_then(|key| Group::new(key, name)) else {
        return;
    };
    if reports.is_closed() {
        return;
    }
    let Ok(runtime) = Builder::new_current_thread().enable_all().build() else {
        return;
    };
    let topic = wire::topic(&plain);
    runtime.block_on(async {
        let (events, inbox) = mpsc::channel(64);
        let mut tasks = JoinSet::new();
        let writers = std::array::from_fn(|index| {
            let (writer, outgoing) = watch::channel(None);
            let relay = Relay {
                index,
                topic: topic.clone(),
                events: events.clone(),
                outgoing,
            };
            tasks.spawn(relay.run());
            writer
        });
        drop(events);
        share(group, positions, reports, inbox, writers).await;
        // Bound graceful shutdown even if a relay stops accepting writes.
        let _ = time::timeout(Duration::from_secs(1), async {
            while tasks.join_next().await.is_some() {}
        })
        .await;
    });
    runtime.shutdown_background();
}

async fn share(
    mut group: Group,
    mut positions: watch::Receiver<Position>,
    reports: watch::Sender<View>,
    mut inbox: mpsc::Receiver<Event>,
    writers: [watch::Sender<Option<Vec<u8>>>; URLS.len()],
) {
    let mut links = [State::Connecting; URLS.len()];
    let mut tick = time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    while !reports.is_closed() {
        let mut opened = false;
        let change = tokio::select! {
            biased;
            _ = reports.closed() => break,
            update = positions.changed() => {
                if update.is_err() { break; }
                group.update(positions.borrow_and_update().clone());
                Change::None
            }
            _ = tick.tick() => if group.expire(now_ms()) { Change::Visible } else { Change::None },
            event = inbox.recv() => match event {
                Some(Event::Link(index, state)) => {
                    links[index] = state;
                    opened = state == State::Open;
                    Change::Visible
                }
                Some(Event::Payload(mut data)) => group.receive(&mut data, now_ms()),
                None => break,
            },
        };
        if change != Change::None {
            let mut next = View {
                links,
                clock: group.clock_off,
                delay: group.delay(),
                peers: group.snapshot(),
            };
            // Build and free snapshots outside the lock shared with the UI.
            reports.send_if_modified(|view| {
                std::mem::swap(view, &mut next);
                change == Change::Visible
            });
        }
        let now = now_ms();
        if opened {
            group.update(positions.borrow_and_update().clone());
        }
        if links.contains(&State::Open) && (opened || group.due(now)) {
            group.publish(now, false, |bytes| broadcast(&links, &writers, bytes));
        }
    }
    if links.contains(&State::Open) {
        group.publish(now_ms(), true, |bytes| broadcast(&links, &writers, bytes));
    }
}

// One latest value per relay. A slow connection cannot build a queue of stale fixes.
fn broadcast(links: &[State], writers: &[watch::Sender<Option<Vec<u8>>>], bytes: &[u8]) -> bool {
    let mut sent = false;
    for (state, writer) in links.iter().zip(writers) {
        if *state == State::Open {
            sent |= writer.send(Some(bytes.to_vec())).is_ok();
        }
    }
    sent
}
