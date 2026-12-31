//! Replays recorded raids from a data folder. Set MINIMAP_REPLAY to a copy of
//! the folder and MINIMAP_GEOMETRY to the indexed export.
use super::solid::crossings;
use super::tests::controls;
use super::tgeo::Index;
use super::*;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Row {
    went: f64,
    error: f64,
    through: usize,
    /// Straight stretches covered at clearly the wrong pace.
    off_pace: bool,
    flipped: bool,
    slowest: Duration,
}

fn numbers(name: &str) -> Option<([f64; 3], [f64; 4])> {
    let mut parts = name.split('_');
    let list = |s: &str| {
        s.split(", ")
            .map(|v| v.parse().ok())
            .collect::<Option<Vec<f64>>>()
    };
    parts.next()?;
    let p = list(parts.next()?)?;
    let q = list(parts.next()?)?;
    Some((p.try_into().ok()?, q.try_into().ok()?))
}

fn replay(trace: &str, saved: &Value, lags: &[(i64, i64)], preset: &str, root: &Path) -> Vec<Row> {
    let mut m = Tracker::new(saved, Path::new("none"), Path::new("none"));
    m.set_controls(&controls(true));
    m.set_map(preset, Some(preset));
    let mut index = Index::open(root, preset).unwrap();
    let (mut tick, mut gate, mut active, mut keys, mut ignored) = (None, 0, false, 0, 0);
    let mut last: Option<(Xz, f64)> = None;
    let mut path: Vec<Xz> = vec![];
    // Where a jump or vault may have taken the player over something low.
    let (mut jump, mut vaults): (i64, Vec<bool>) = (i64::MIN / 2, vec![]);
    let mut rows = vec![];
    let mut slowest = Duration::ZERO;
    for line in trace.lines() {
        if let Some(head) = line.strip_prefix("# start ") {
            let jump = head.split("keys=").nth(1).and_then(|k| k.split(';').nth(8));
            ignored = if jump.is_some_and(|k| k != "32") {
                256
            } else {
                0
            };
            continue;
        }
        let shot = line
            .strip_prefix("# shot ")
            .map(|s| s.splitn(3, ' ').collect::<Vec<_>>());
        if shot.is_none() && !line.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let input: Vec<i64> = if shot.is_none() {
            line.split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect()
        } else {
            vec![]
        };
        let t: i64 = shot
            .as_ref()
            .map_or_else(|| input[0], |s| s[0].parse().unwrap());
        let mut at = if m.moving() { tick.unwrap_or(t) } else { t };
        while at <= t {
            let begin = Instant::now();
            let estimate = m.tick(at);
            slowest = slowest.max(begin.elapsed());
            if let Some(e) = estimate {
                path.push(Xz::new(e.x, e.z));
                vaults.push(at - jump <= 1600 || keys & 256 != 0);
            }
            at += 50;
        }
        tick = Some(at);
        if let Some(s) = shot {
            let file: i64 = s[1].parse().unwrap();
            let Some((p, q)) = numbers(s[2]) else {
                continue;
            };
            let lag = lags
                .iter()
                .find(|l| (l.0 - file).abs() < 300)
                .map_or(SHOT_LAG_MS, |l| l.1);
            let fix = Fix {
                x: p[0],
                y: p[1],
                z: p[2],
                t: file,
            };
            let begin = Instant::now();
            let check = m.screenshot(fix, q, lag, false, true, t).check;
            slowest = slowest.max(begin.elapsed());
            if let (Some((from, y)), Some(error)) = (last, check.and_then(|c| c.err)) {
                rows.push(Row {
                    went: (fix.position() - from).length(),
                    error,
                    off_pace: check.is_some_and(|c| {
                        c.secs <= 20.0
                            && c.said.max(c.went) >= 10.0
                            && (c.said - c.went).abs() > 0.3 * c.said
                            && c.bend.is_some_and(|b| b.abs() < 15.0)
                    }),
                    flipped: check.is_some_and(|c| c.sprint_ended || c.sprint_found),
                    through: crossings(&mut index, y - 1.6, &path, &vaults).unwrap(),
                    slowest: std::mem::take(&mut slowest),
                });
            }
            last = Some((fix.position(), p[1]));
            path.clear();
            vaults.clear();
            continue;
        }
        let on = input[5] != 0;
        let changed = on != active;
        active = on;
        if changed {
            gate = t;
        }
        let aim = input.get(10).is_some_and(|a| *a != 0);
        let mask = if on {
            (input[8] as u32 & !ignored) | if aim { 2048 } else { 0 }
        } else {
            0
        };
        if changed && !on {
            m.lower(t);
        }
        if on && input[7] != 0 {
            m.turn(input[7] as f64, t);
        }
        if mask != keys {
            if mask & 256 != keys & 256 {
                jump = t;
            }
            m.keys(mask, t, t - gate < 80);
            keys = mask;
        }
    }
    rows
}

#[test]
#[ignore = "requires recorded raids and an indexed export"]
fn recorded_raids() {
    let data = PathBuf::from(std::env::var_os("MINIMAP_REPLAY").unwrap());
    let geometry = PathBuf::from(std::env::var_os("MINIMAP_GEOMETRY").unwrap());
    let sessions: Value =
        serde_json::from_slice(&fs::read(data.join("sessions.json")).unwrap()).unwrap();
    let base: Value =
        serde_json::from_slice(&fs::read(data.join("settings.json")).unwrap()).unwrap();
    let lags: Vec<_> = fs::read_to_string(data.join("accuracy.jsonl"))
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|r| Some((r["t"].as_i64()?, r["lag"].as_i64()?)))
        .collect();
    let walk = std::env::var("WALK")
        .ok()
        .and_then(|v| v.parse::<f64>().ok());
    let begin = Instant::now();
    let names: Vec<_> = sessions.as_object().unwrap().iter().collect();
    let runs: Vec<Vec<Row>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = [false, true]
            .iter()
            .flat_map(|on| names.iter().map(move |n| (*on, n.0, n.1)))
            .map(|(on, name, preset)| {
                let (data, geometry, lags) = (&data, &geometry, &lags);
                let mut saved = base.clone();
                scope.spawn(move || {
                    saved["motion"] = json!({"walk":walk,"sprint":6.08});
                    saved["liveGeometry"] = on.into();
                    saved["geometryDir"] = json!(geometry);
                    saved["show"]["walls"] = false.into();
                    let file = data.join("recordings").join(name).join("trace.log");
                    let trace = fs::read_to_string(file).unwrap();
                    replay(&trace, &saved, lags, preset.as_str().unwrap(), geometry)
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let mut runs = runs.into_iter();
    for on in [false, true] {
        let mut all = vec![];
        for (name, _) in &names {
            let rows = runs.next().unwrap();
            report(name, on, &rows);
            all.extend(rows);
        }
        report("total", on, &all);
    }
    println!("{:?}", begin.elapsed());
}

fn report(name: &str, on: bool, rows: &[Row]) {
    let mut e: Vec<_> = rows
        .iter()
        .filter(|r| r.went >= 5.0)
        .map(|r| r.error)
        .collect();
    e.sort_by(f64::total_cmp);
    let at = |f: f64| {
        e.get((e.len() as f64 * f) as usize)
            .copied()
            .unwrap_or_default()
    };
    println!(
        "{name:18} walls {on:5} pairs {:3} moves {:3} p50 {:5.2} p90 {:6.2} mean {:5.2} | through walls {:4} in {:3} stretches | off pace {} corrected {} | slowest update {:.1?}",
        rows.len(), e.len(), at(0.5), at(0.9), e.iter().sum::<f64>() / e.len().max(1) as f64,
        rows.iter().map(|r| r.through).sum::<usize>(),
        rows.iter().filter(|r| r.through > 0).count(),
        rows.iter().filter(|r| r.off_pace).count(),
        rows.iter().filter(|r| r.flipped).count(),
        rows.iter().map(|r| r.slowest).max().unwrap_or_default(),
    );
}
