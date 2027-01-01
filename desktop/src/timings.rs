//! How long the work on the window thread takes, measured only with `--timings`.
//! Fixed histograms keep the memory the same however long a raid lasts.
use crate::profile;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// docs/development.md explains each one under its name in the file.
#[derive(Clone, Copy)]
pub enum Step {
    Pass,
    Sync,
    Save,
    Frame,
    Draw,
    Present,
}
const NAMES: [&str; 6] = ["pass", "sync", "save", "frame", "draw", "present"];

/// Buckets for each doubling of the time, so a percentile is at most 3% off.
const FINE: f64 = 16.;
/// From a microsecond to two minutes. Anything longer shares the last bucket.
const BUCKETS: usize = 432;

#[derive(Clone, Copy)]
struct Histogram {
    buckets: [u32; BUCKETS],
    max: f64,
}

impl Histogram {
    const EMPTY: Self = Self {
        buckets: [0; BUCKETS],
        max: 0.,
    };

    fn add(&mut self, time: Duration) {
        let ms = time.as_secs_f64() * 1000.;
        let bucket = ((ms * 1000.).max(1.).log2() * FINE).round() as usize;
        self.buckets[bucket.min(BUCKETS - 1)] += 1;
        self.max = self.max.max(ms);
    }

    fn summary(&self) -> Value {
        let count: u32 = self.buckets.iter().sum();
        if count == 0 {
            return json!({"count":0});
        }
        let round = |ms: f64| (ms * 10_000.).round() / 10_000.;
        let percentile = |share: f64| {
            let mut left = (f64::from(count) * share).ceil();
            let reached = self.buckets.iter().position(|&n| {
                left -= f64::from(n);
                left <= 0.
            });
            let ms = (reached.unwrap_or_default() as f64 / FINE).exp2() / 1000.;
            round(ms.min(self.max))
        };
        json!({"count":count,"medianMs":percentile(0.5),"p95Ms":percentile(0.95),
            "p99Ms":percentile(0.99),"maxMs":round(self.max)})
    }
}

struct Timings {
    file: PathBuf,
    begun: Instant,
    written: Instant,
    /// When the app last stopped waiting for the player.
    waited: Instant,
    in_raid: bool,
    device: (Value, Value),
    /// Outside a raid, then in a raid.
    steps: [[Histogram; NAMES.len()]; 2],
}

thread_local! {static TIMINGS: RefCell<Option<Box<Timings>>> = const { RefCell::new(None) };}

fn with(change: impl FnOnce(&mut Timings)) {
    TIMINGS.with_borrow_mut(|timings| timings.as_deref_mut().map(change));
}

/// Measure this thread from now on, for `timings.json` in this folder.
pub fn begin(folder: &Path) {
    let now = Instant::now();
    TIMINGS.set(Some(Box::new(Timings {
        file: folder.join("timings.json"),
        begun: now,
        written: now,
        waited: now,
        in_raid: false,
        device: Default::default(),
        steps: [[Histogram::EMPTY; NAMES.len()]; 2],
    })));
}

/// Call this after a menu or dialog closes. What was timed meanwhile does not count.
pub fn waited() {
    with(|t| t.waited = Instant::now());
}

pub fn device(adapter: &str, software: bool) {
    with(|t| t.device = (adapter.into(), software.into()));
}

/// Call this where nothing is being measured, because it writes the file once a minute.
pub fn between_passes(in_raid: bool) {
    with(|t| {
        t.in_raid = in_raid;
        if t.written.elapsed() >= Duration::from_secs(60) {
            t.write();
        }
    });
}

pub fn write() {
    with(Timings::write);
}

impl Timings {
    fn write(&mut self) {
        let [outside, inside] = self.steps.each_ref().map(|steps| {
            let steps = steps.iter().map(Histogram::summary);
            NAMES.into_iter().zip(steps).collect::<Value>()
        });
        let minutes = (self.begun.elapsed().as_secs_f64() / 6.).round() / 10.;
        let report = json!({"version":env!("CARGO_PKG_VERSION"),"minutes":minutes,
            "adapter":self.device.0,"software":self.device.1,
            "inRaid":inside,"outsideRaid":outside});
        let _ = profile::write_json(&self.file, &report);
        self.written = Instant::now();
    }
}

/// Counts once it is stopped. It holds nothing while the measurements are off.
pub struct Timer(Option<(Step, Instant)>);

pub fn start(step: Step) -> Timer {
    let on = TIMINGS.with_borrow(Option::is_some);
    Timer(on.then(|| (step, Instant::now())))
}

impl Timer {
    pub fn stop(self) {
        if let Some((step, begun)) = self.0 {
            let time = begun.elapsed();
            with(|t| {
                if begun >= t.waited {
                    t.steps[usize::from(t.in_raid)][step as usize].add(time);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(micros: impl IntoIterator<Item = u64>) -> Value {
        let mut histogram = Histogram::EMPTY;
        for n in micros {
            histogram.add(Duration::from_micros(n));
        }
        histogram.summary()
    }

    #[test]
    fn percentiles_are_close_and_the_maximum_is_exact() {
        let even = summary((1..=1000).rev().map(|n| n * 100));
        // Three hitches in two hundred show in the last percentile only.
        let rare = summary((0..200).map(|n| if n < 197 { 30 } else { 48_000 }));
        let long = summary([0, 3_600_000_000]);
        for (found, count, percentiles, max) in [
            (even, 1000, [50., 95., 99.], 100.),
            (rare, 200, [0.03, 0.03, 48.], 48.),
        ] {
            assert_eq!(found["count"], count);
            assert_eq!(found["maxMs"], max);
            for (name, ms) in ["medianMs", "p95Ms", "p99Ms"].into_iter().zip(percentiles) {
                let near = (found[name].as_f64().unwrap() / ms - 1.).abs() < 0.03;
                assert!(near, "{name} should be {ms}: {found}");
            }
        }
        assert_eq!(long["maxMs"], 3_600_000.);
        assert_eq!(summary([]), json!({"count":0}));
    }

    #[test]
    fn a_pass_that_waits_for_the_player_does_not_count() {
        begin(&std::env::temp_dir());
        let pass = start(Step::Pass);
        std::thread::sleep(Duration::from_millis(1));
        waited();
        // What the player chose in the menu is work again.
        start(Step::Sync).stop();
        pass.stop();
        start(Step::Pass).stop();
        with(|t| {
            let counts = t.steps[0].map(|step| step.summary()["count"].clone());
            assert_eq!(counts, [1, 1, 0, 0, 0, 0]);
        });
    }

    #[test]
    fn the_file_tells_raids_apart_and_holds_nothing_private() {
        let dir = std::env::temp_dir().join(format!("minimap-timings-{}", std::process::id()));
        let profile = profile::Profile::load(dir.clone()).unwrap();
        profile.save_settings().unwrap();
        begin(&dir);
        profile.save_settings().unwrap();
        between_passes(true);
        profile.save_settings().unwrap();
        profile.save_quests().unwrap();
        // A picture that did not change never reaches the screen.
        let _ = start(Step::Draw);
        device("Test card", false);
        assert!(!dir.join("timings.json").exists());
        write();

        let mut file = profile::read_json(&dir.join("timings.json")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let mut counts = |raid: &str| {
            let steps = file[raid].take();
            NAMES.map(|name| steps[name]["count"].as_u64().unwrap())
        };
        assert_eq!(counts("outsideRaid"), [0, 0, 1, 0, 0, 0]);
        assert_eq!(counts("inRaid"), [0, 0, 2, 0, 0, 0]);
        let rest = json!({"version":env!("CARGO_PKG_VERSION"),"minutes":0.0,
            "adapter":"Test card","software":false,"inRaid":null,"outsideRaid":null});
        assert_eq!(file, rest);
    }
}
