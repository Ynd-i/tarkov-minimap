//! Incremental readers for the log folders and screenshot filenames. No connection to the game.
use crate::profile::{read_json, write_json};
use chrono::{offset::LocalResult, Local, NaiveDateTime, TimeZone, Utc};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
macro_rules! rx {
    ($pattern:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).unwrap());
        &*RE
    }};
}
use rx;

mod clock;
mod photos;
pub use photos::{Photo, Photos};

fn local_ms(date: &str, fmt: &str) -> Option<i64> {
    let d = NaiveDateTime::parse_from_str(date, fmt).ok()?;
    let times = Local.from_local_datetime(&d).map(|t| t.timestamp_millis());
    written_by(Utc::now().timestamp_millis(), times)
}
/// One hour comes twice when summer time ends. A line can't be from the future,
/// so take the second one as soon as it has passed. An hour less would make a
/// raid look older than it is, and its clock run out.
fn written_by(now: i64, times: LocalResult<i64>) -> Option<i64> {
    match times {
        LocalResult::Ambiguous(_, second) if second <= now => Some(second),
        times => times.earliest(),
    }
}
fn stamp(line: &str) -> Option<i64> {
    local_ms(line.get(..23)?, "%Y-%m-%d %H:%M:%S%.3f")
}
fn folders(root: &Path) -> Vec<(i64, PathBuf)> {
    let mut list = Vec::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(m) = rx!(r"^log_(\d{4}\.\d{1,2}\.\d{1,2}_\d{1,2}-\d{1,2}-\d{1,2})")
                .captures(name.to_str().unwrap_or_default())
            else {
                continue;
            };
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if let Some(t) = local_ms(&m[1], "%Y.%m.%d_%H-%M-%S") {
                list.push((t, entry.path()));
            }
        }
    }
    list.sort();
    list
}

fn application(line: &str, last: &mut i64) -> Option<Value> {
    if !line.contains("|application|") {
        if line.starts_with('{') {
            let m = rx!(r#""MouseSensitivity"\s*:\s*([0-9.]+)"#).captures(line)?;
            let n = m[1].parse::<f64>().ok()?;
            if n > 0. && n.is_finite() {
                return Some(json!({"t":*last,"kind":"sens","value":n}));
            }
        }
        return None;
    }
    if let Some(t) = stamp(line) {
        *last = t;
    }
    let t = *last;
    let ev=if let Some(m)=rx!(r"\|application\|Session mode:\s*(\w+)").captures(line){
        json!({"t":t,"kind":"mode","mode":m[1]})
    }else if let Some(m)=rx!(r"(?i)\|application\|CompleteSelectedProfile\s+ProfileId:\s*([0-9a-f]{24})\b").captures(line){
        json!({"t":t,"kind":"selected","profile":m[1].to_lowercase()})
    }else if let Some(m)=rx!(r"(?i)\|application\|scene preset path:\s*(\S+?\.bundle)").captures(line){
        json!({"t":t,"kind":"scene","scene":m[1]})
    }else if let Some(m)=rx!(r"TRACE-NetworkGameCreate.*?Location:\s*([\w-]+)").captures(line){
        let mut event=json!({"t":t,"kind":"location","nameId":m[1]});
        if let Some(id)=rx!(r"(?i)Profileid:\s*([0-9a-f]{24})\b").captures(line){event["profile"]=id[1].to_lowercase().into();}
        event
    }else if line.contains("|application|GameStarted:"){
        json!({"t":t,"kind":"start"})
    }else if let Some(m)=rx!(r"(?i)\|application\|\[Transit\] (?:\x60([0-9a-f]{24})\x60|Flag:\w+,\s*RaidId:\S+,|\S+)\s+Count:\s*(\d+)").captures(line){
        let mut event=json!({"t":t,"kind":"transit","count":m[2].parse::<i64>().ok()?});
        if let Some(id)=m.get(1){event["profile"]=id.as_str().to_lowercase().into();}
        event
    }else if let Some(m)=rx!(r"\|application\|Reason:\w+, Position:\((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\), SpeedLimit:([\d.]+), CurrentState:(\w+)").captures(line){
        let n=|s:&str|s.parse::<f64>().ok().filter(|n|n.is_finite());
        json!({"t":t,"kind":"pos","x":n(&m[1])?,"y":n(&m[2])?,"z":n(&m[3])?,"limit":n(&m[4])?,"state":m[5]})
    }else if line.contains("|application|GC mode switched to Enabled"){
        json!({"t":t,"kind":"end"})
    }else{return None;};
    Some(ev)
}

fn output(line: &str, timer: &mut Option<clock::Timer>) -> Option<Value> {
    // BeaconPlacer announces entry before the player uses a marker.
    if line.contains("BPLACER.") {
        let zone = rx!(r"\|Info\|output\|<b>BPLACER\.</b> Entered add: ([A-Za-z0-9_-]{1,128})\s*$")
            .captures(line)?;
        return Some(json!({"t":stamp(line)?,"kind":"markerZone","zone":&zone[1]}));
    }
    if let Some(m) =
        rx!(r"(?i)\|output\|\[exfiltration\] PMC scav exits applied \(([0-9a-f]{24})\):")
            .captures(line)
    {
        return Some(
            json!({"t":stamp(line)?,"kind":"character","profile":m[1].to_lowercase(),"side":"pmc"}),
        );
    }
    if !line.contains("|output|GameTimer ") && !line.contains("|output|Escape dateTime update") {
        return None;
    }
    let t = stamp(line)?;
    Some(json!({"t":t,"kind":"clock","endT":clock::Timer::read(timer,t,line)?}))
}

/// The game makes a folder each time it starts. A raid can't outlast the game it
/// ran in, and after a crash no line says that it is over. An empty folder proves
/// nothing. This is not one of the folder's own events, so it is never cached.
fn relaunched(t: i64) -> Value {
    json!({"t":t,"kind":"end"})
}

#[derive(Default)]
struct LogFile {
    offset: u64,
    partial: Vec<u8>,
    notification: Option<(i64, String)>,
}
impl LogFile {
    fn finish_chat(&mut self, events: &mut Vec<Value>, complete: bool) {
        let Some((t, body)) = self.notification.as_ref() else {
            return;
        };
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            if complete {
                self.notification = None;
            }
            return;
        };
        let t = *t;
        self.notification = None;
        let msg = &payload["message"];
        let kind = match msg["type"]
            .as_u64()
            .or_else(|| msg["type"].as_str()?.parse().ok())
        {
            Some(10) => "started",
            Some(11) => "failed",
            Some(12) => "finished",
            _ => return,
        };
        let Some(id) = msg["templateId"].as_str().and_then(|s| s.split(' ').next()) else {
            return;
        };
        if id.len() == 24 && id.bytes().all(|c| c.is_ascii_hexdigit()) {
            events.push(json!({"t":t,"kind":"quest","type":kind,"id":id,"msgId":msg["_id"]}));
        }
    }
    fn appended(
        &mut self,
        path: &Path,
        kind: &str,
        last: &mut i64,
        timer: &mut Option<clock::Timer>,
        events: &mut Vec<Value>,
    ) -> std::io::Result<()> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        if self.offset > size {
            *self = Self::default();
        }
        if self.offset == size {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::new(file);
        // Keep bytes pending until a line is complete, including a split UTF-8 character.
        while self.offset < size {
            let pending = self.partial.len();
            let n = reader
                .read_until(b'\n', &mut self.partial)
                .inspect_err(|_| self.partial.truncate(pending))?;
            if n == 0 {
                break;
            }
            self.offset += n as u64;
            if self.partial.last() != Some(&b'\n') {
                break;
            }
            let mut raw = std::mem::take(&mut self.partial);
            let line = String::from_utf8_lossy(&raw);
            let line = line
                .trim_end_matches(['\r', '\n'])
                .trim_start_matches('\u{feff}');
            let ev = match kind {
                "application" => application(line, last),
                "output" => output(line, timer),
                "backend" => stamp(line)
                    .filter(|_| rx!(r"\|backend\|.*payloadType=userMatchOver\b").is_match(line))
                    .map(|t| json!({"t":t,"kind":"end","out":true})),
                "push-notifications" => {
                    if let Some(t) = stamp(line) {
                        self.finish_chat(events, true);
                        if line.contains("Got notification") && line.contains("ChatMessageReceived")
                        {
                            self.notification = Some((t, String::new()));
                        }
                    } else if let Some((_, body)) = &mut self.notification {
                        body.push_str(line);
                        body.push('\n');
                    }
                    None
                }
                _ => None,
            };
            if let Some(e) = ev {
                events.push(e)
            }
            raw.clear();
            if raw.capacity() < 128 * 1024 {
                self.partial = raw;
            }
        }
        if self.offset < size {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.finish_chat(events, false);
        Ok(())
    }
}

struct Folder {
    path: PathBuf,
    files: BTreeMap<PathBuf, LogFile>,
    last: i64,
    timer: Option<clock::Timer>,
}
impl Folder {
    fn new((last, path): (i64, PathBuf)) -> Self {
        Self {
            path,
            last,
            files: BTreeMap::new(),
            timer: None,
        }
    }
    // Keep events from readable files, but only cache a complete session.
    fn read_new(&mut self, include_output: bool) -> (Vec<Value>, bool) {
        let Ok(entries) = fs::read_dir(&self.path) else {
            return (vec![], false);
        };
        let mut complete = true;
        let mut files = vec![];
        for entry in entries {
            match entry {
                Ok(e) => files.push(e.path()),
                Err(_) => complete = false,
            }
        }
        files.sort();
        let mut events = vec![];
        for file in files {
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            let Some(m) = rx!(r" (application|output|push-notifications|backend)(?:_\d+)?\.log$")
                .captures(&name)
            else {
                continue;
            };
            if &m[1] == "output" && !include_output {
                continue;
            }
            let f = self.files.entry(file.clone()).or_default();
            // The game can rotate or briefly lock a file between enumeration and open.
            if f.appended(&file, &m[1], &mut self.last, &mut self.timer, &mut events)
                .is_err()
            {
                complete = false;
            }
        }
        events.sort_by_key(|e| e["t"].as_i64());
        (events, complete)
    }
}

pub struct LogWatcher {
    root: PathBuf,
    active: Option<Folder>,
    pub count: usize,
}
impl LogWatcher {
    pub fn replay(root: &Path, profile: &Path, force: bool) -> (Self, Vec<Value>) {
        let path = profile.join("mapdata/log-events.json");
        let old = if force { None } else { read_json(&path).ok() }
            .filter(|v| v["version"] == 5 && v["dir"].as_str() == root.to_str());
        let mut cache = json!({});
        let all = folders(root);
        let mut watcher = Self {
            root: root.to_owned(),
            active: None,
            count: all.len(),
        };
        let mut history = Vec::new();
        let mut changed = force;
        for (i, pair) in all.into_iter().enumerate() {
            let t = pair.0;
            let mut folder = Folder::new(pair);
            let key = folder
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let live = i + 2 >= watcher.count;
            let (events, complete) = if let Some(cached) = old
                .as_ref()
                .and_then(|v| v["folders"][&key].as_array())
                .filter(|_| !live)
            {
                (cached.clone(), true)
            } else {
                let batch = folder.read_new(live);
                changed |= !live && batch.1;
                batch
            };
            if !live && complete {
                cache[&key] = json!(events);
            }
            let spoke = !events.is_empty();
            if i > 0 && spoke {
                history.push(relaunched(t));
            }
            history.extend(events);
            // Stay with the last game that said something, as poll() does. It can only
            // end that game's raid if it finds the next folder itself.
            if live && (spoke || watcher.active.is_none()) {
                watcher.active = Some(folder);
            }
        }
        if changed {
            let _ = write_json(&path, &json!({"version":5,"dir":root,"folders":cache}));
        }
        (watcher, history)
    }
    pub fn poll(&mut self) -> Vec<Value> {
        let mut all = folders(&self.root);
        self.count = all.len();
        let Some(latest) = all.pop() else {
            return vec![];
        };
        let Some(old) = self.active.as_mut().filter(|f| f.path != latest.1) else {
            let f = self.active.get_or_insert_with(|| Folder::new(latest));
            return f.read_new(true).0;
        };
        let mut events = old.read_new(true).0;
        let t = latest.0;
        let mut next = Folder::new(latest);
        let first = next.read_new(true).0;
        // Stay with the running game until the new one has something to say.
        if !first.is_empty() {
            events.push(relaunched(t));
            events.extend(first);
            self.active = Some(next);
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn replay_keeps_readable_events_but_retries_an_incomplete_historical_session() {
        let root = std::env::temp_dir().join(format!("raid-replay-{}", std::process::id()));
        let names = [
            "log_2026.01.01_3-04-05",
            "log_2026.01.02_3-04-05",
            "log_2026.01.03_3-04-05",
            "log_2026.01.04_3-04-05",
        ];
        for name in names {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let first = root.join(names[0]);
        let blocked = first.join("test backend.log");
        // A directory in the listed file's place fails even under elevated tests.
        fs::create_dir(&blocked).unwrap();
        let t = "2026-01-01 03:04:10.000|1|Info";
        fs::write(
            first.join("test application.log"),
            format!("{t}|application|GameStarted:1\n"),
        )
        .unwrap();
        let cache = root.join("mapdata/log-events.json");
        let (_, events) = LogWatcher::replay(&root, &root, false);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["kind"], "start");
        let partial = read_json(&cache).unwrap();
        assert!(partial["folders"].get(names[0]).is_none());
        assert_eq!(partial["folders"][names[1]], json!([]));

        fs::remove_dir(&blocked).unwrap();
        fs::write(
            &blocked,
            format!("{t}|backend|xx payloadType=userMatchOver\n"),
        )
        .unwrap();
        let (_, recovered) = LogWatcher::replay(&root, &root, false);
        assert_eq!(recovered.len(), 2);
        assert_eq!(recovered[1]["kind"], "end");
        assert_eq!(
            read_json(&cache).unwrap()["folders"][names[0]],
            json!(recovered)
        );
        fs::remove_dir_all(&root).unwrap();
    }

    fn relaunch(folder: &str) -> Value {
        json!({"t":local_ms(&folder[4..], "%Y.%m.%d_%H-%M-%S"),"kind":"end"})
    }

    #[test]
    fn starting_the_game_again_ends_the_raid_it_crashed_in() {
        let root = std::env::temp_dir().join(format!("raid-crash-{}", std::process::id()));
        let names = [
            "log_2026.01.02_3-04-05",
            "log_2026.01.02_3-30-00",
            "log_2026.01.02_3-45-00",
        ];
        let write = |name: &str, time: &str| {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(
                root.join(name).join("test application.log"),
                format!("2026-01-02 {time}.000|1|Info|application|GameStarted:1\n"),
            )
            .unwrap();
        };
        let kinds = |events: &[Value]| {
            let kinds = events
                .iter()
                .map(|e| e["kind"].as_str().unwrap().to_owned());
            kinds.collect::<Vec<_>>()
        };
        write(names[0], "03:10:00");
        // The raid in progress when the minimap starts goes on, also if a folder
        // appears that no game writes to.
        let (mut logs, events) = LogWatcher::replay(&root, &root, false);
        assert_eq!(kinds(&events), ["start"]);
        fs::create_dir(root.join(names[1])).unwrap();
        assert!(logs.poll().is_empty());
        let (mut restarted, events) = LogWatcher::replay(&root, &root, false);
        assert_eq!(kinds(&events), ["start"]);
        // The game ends it, and the player is back in a raid afterwards. Also if the
        // minimap started while the game was loading and had no line yet.
        write(names[1], "03:35:00");
        for logs in [&mut logs, &mut restarted] {
            let live = logs.poll();
            assert_eq!(kinds(&live), ["end", "start"]);
            assert_eq!(live[0], relaunch(names[1]));
            assert!(logs.poll().is_empty());
        }
        // An older folder, such as a restored copy, says nothing about it.
        write("log_2026.01.01_3-04-05", "03:10:00");
        assert!(logs.poll().is_empty());
        fs::remove_dir_all(root.join("log_2026.01.01_3-04-05")).unwrap();
        // The same after a restart, whether a folder is read or cached.
        write(names[2], "03:50:00");
        for _ in 0..2 {
            let (_, events) = LogWatcher::replay(&root, &root, false);
            assert_eq!(kinds(&events), ["start", "end", "start", "end", "start"]);
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn beacon_entry_is_one_zone_event_even_across_split_writes() {
        let root = std::env::temp_dir().join(format!("marker-logs-{}", std::process::id()));
        let folder = root.join("log_2026.01.02_3-04-05");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("test output_000.log");
        let line = "2026-01-02 03:04:10.054|1|Info|output|<b>BPLACER.</b> Entered add: place_peacemaker_002_N3";
        fs::write(&path, line).unwrap();
        let (mut logs, events) = LogWatcher::replay(&root, &root, false);
        assert!(events.is_empty());
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        writeln!(file, "\r\nEFT.Interactive.BeaconPlacer:Update()").unwrap();
        writeln!(file, "{line} extra").unwrap();
        writeln!(file, "{}", line.replace("Entered add", "Exited")).unwrap();
        drop(file);
        assert_eq!(
            logs.poll(),
            vec![
                json!({"t":stamp(line).unwrap(),"kind":"markerZone","zone":"place_peacemaker_002_N3"})
            ]
        );
        assert!(logs.poll().is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_restart_beside_a_folder_without_lines_still_follows_the_running_game() {
        let root = std::env::temp_dir().join(format!("raid-silent-{}", std::process::id()));
        let running = root.join("log_2026.01.02_3-04-05");
        fs::create_dir_all(&running).unwrap();
        fs::create_dir(root.join("log_2026.01.02_3-30-00")).unwrap();
        let log = running.join("test application.log");
        let start = "2026-01-02 03:10:00.000|1|Info|application|GameStarted:1\n";
        let end = "2026-01-02 03:40:00.000|1|Info|application|GC mode switched to Enabled\n";
        fs::write(&log, start).unwrap();
        let (mut logs, events) = LogWatcher::replay(&root, &root, false);
        assert_eq!(events, [json!({"t":stamp(start),"kind":"start"})]);
        fs::write(&log, format!("{start}{end}")).unwrap();
        assert_eq!(logs.poll(), [json!({"t":stamp(end),"kind":"end"})]);
        assert!(logs.poll().is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_line_of_the_hour_that_comes_twice_is_never_from_the_future() {
        let twice = LocalResult::Ambiguous(0, 3_600_000);
        assert_eq!(written_by(1000, twice), Some(0));
        assert_eq!(written_by(3_600_000, twice), Some(3_600_000));
        assert_eq!(written_by(1000, LocalResult::Single(5000)), Some(5000));
        assert_eq!(written_by(1000, LocalResult::None), None);
    }

    #[test]
    fn split_chat_rotation_and_raid_events() {
        let root = std::env::temp_dir().join(format!("raid-logs-{}", std::process::id()));
        let folder = root.join("log_2026.01.02_3-04-05_1.0");
        fs::create_dir_all(&folder).unwrap();
        let t = "2026-01-02 03:04:10.000|1|Info";
        let app = folder.join("test application_000.log");
        fs::write(&app,format!("\u{feff}{t}|application|Session mode: Pve\r\n{t}|application|scene preset path:maps/woods_preset.bundle x\n")).unwrap();
        let push = folder.join("test push-notifications.log");
        let msg=format!("{t}|push-notifications|Got notification | ChatMessageReceived\n{{\"message\":{{\"type\":10,\"templateId\":\"5936d90786f7742b1420ba5b Español\"}}}}\n");
        let cut = msg.find('ñ').unwrap() + 1;
        fs::write(&push, &msg.as_bytes()[..cut]).unwrap();
        let (mut logs, events) = LogWatcher::replay(&root, &root, false);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["mode"], "Pve");
        assert_eq!(events[1]["scene"], "maps/woods_preset.bundle");
        fs::OpenOptions::new()
            .append(true)
            .open(push)
            .unwrap()
            .write_all(&msg.as_bytes()[cut..])
            .unwrap();
        let added = logs.poll();
        assert_eq!(added[0]["type"], "started");
        assert!(logs.poll().is_empty());
        fs::write(&app, format!("{t}|application|GameStarted:1\n")).unwrap();
        let next = root.join("log_2026.01.03_3-04-05");
        fs::create_dir_all(&next).unwrap();
        fs::write(
            next.join("new backend.log"),
            format!("{t}|backend|xx payloadType=userMatchOver\n"),
        )
        .unwrap();
        let ev = logs.poll();
        assert_eq!(ev[0]["kind"], "start");
        assert_eq!(ev[1], relaunch("log_2026.01.03_3-04-05"));
        assert_eq!(ev[2]["out"], true);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn profile_positions_and_transit_are_distinct() {
        let mut t = 12;
        let loc=application("|application|TRACE-NetworkGameCreate Profileid: 5F0000000000000000aabbd1 Location: Woods",&mut t).unwrap();
        assert_eq!(loc["profile"], "5f0000000000000000aabbd1");
        let pos=application("|application|Reason:PacketsQueue, Position:(-58.670, 1.346, 56.035), SpeedLimit:7, CurrentState:Sprint",&mut t).unwrap();
        assert_eq!(pos["x"], -58.67);
        assert_eq!(pos["state"], "Sprint");
        assert_eq!(
            application(
                "|application|[Transit] Flag:True, RaidId:x, Count: 2",
                &mut t
            )
            .unwrap()["count"],
            2
        );
    }
}
