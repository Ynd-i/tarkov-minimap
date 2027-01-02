//! Compatibility with existing installations. Field names are part of the on-disk format.
use crate::timings::{self, Step};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

pub const LANGUAGES: &[&str] = &[
    "cs", "de", "en", "es", "fr", "hu", "it", "ja", "ko", "pl", "pt", "ro", "ru", "sk", "tr", "zh",
];

pub fn defaults() -> Value {
    json!({
        "controlsDir":null,"screenshotsDir":null,"logsDir":null,"language":"auto","window":null,
        "opacity":0.92,"alwaysOnTop":true,"locked":false,"autoMap":true,"manualMap":null,
        "modeOverride":"auto","follow":true,"rotate":false,"style":"svg","zoom":{},
        "show":{
            "pmc":true,"scav":true,"shared":true,"transits":true,"spawns":true,"bosses":true,
            "exitsExtra":true,"clock":true,"exitsUnlisted":false,"labels":true,"questLabels":true,
            "extractLabels":true,"trail":true,"edges":true,"walls":false,"route":true,"keys":true
        },
        "nearAlert":true,"nearMeters":40,"placeZoom":true,"spawnSeconds":180,"marker":"dot","exitLabel":"number",
        "packMark":true,"autoQuests":true,"raidShow":true,"startWithWindows":false,"autoUpdate":true,
        "compact":true,"exitBox":false,"exitRead":true,"raidView":"auto",
        "autoZoom":true,"zoomOnStart":false,"indoorZoom":true,"outdoorZoom":true,"zoomOnEnd":false,
        "exitList":true,"party":{"code":"","name":""},"questFilter":{"trader":"","loyalty":false},
        "trashScreenshots":false,"myExits":true,"liveFacing":true,"liveMove":true,"walkSpeed":0,"sprintSpeed":0,
        "normalTurn":0,"proneTurn":0,"aimTurn":0,
        "liveGeometry":true,"floorPlans":true,"geometryDir":null,"autoShot":false,"autoShotKey":"","autoShotSeconds":60,
        "autoShotSmart":true,"autoShotTrash":true,"forceShot":false,"forceInside":5,"forceOutside":12,
        "motion":{"walk":null,"sprint":null,"ring":[]},"facing":{"k":null,"sens":null},
        "hotkeys":{"toggle":"Ctrl+Alt+M","lock":"Ctrl+Alt+L","zoomIn":"Ctrl+Alt+Up",
            "zoomOut":"Ctrl+Alt+Down","nextTarget":"Alt+J","done":"Ctrl+Alt+K","side":"Ctrl+Alt+E","aim":"Ctrl+Alt+A"}
    })
}

pub fn language(settings: &Value, game: &str) -> String {
    let name = match settings["language"].as_str().unwrap_or("auto") {
        "auto" => match game {
            "ch" => "zh",
            "cz" => "cs",
            "ge" => "de",
            "jp" => "ja",
            "kr" => "ko",
            "po" => "pt",
            "tu" => "tr",
            "es-mx" => "es",
            v => v,
        },
        v => v,
    };
    if LANGUAGES.contains(&name) {
        name.into()
    } else {
        "en".into()
    }
}

pub fn read_json(path: &Path) -> io::Result<Value> {
    let file = File::open(path)?;
    Ok(serde_json::from_reader(BufReader::new(file))?)
}

fn merge_missing(value: &mut Value, defaults: &Value) {
    if let Some(fields) = defaults.as_object() {
        if !value.is_object() {
            *value = json!({});
        }
        for (key, default) in fields {
            if let Some(child) = value.get_mut(key) {
                merge_missing(child, default);
            } else {
                value[key] = default.clone();
            }
        }
    }
}

fn named(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// What a file of the player holds, or nothing if there is none. A virus
/// scanner or a backup program can lock it for a moment.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut tries = 1;
    loop {
        match fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == 5 => return Err(named(path, e)),
            Err(_) => tries += 1,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn object(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes).ok().filter(Value::is_object)
}

/// Load a file of the player. If a crash or a power cut has damaged it, the copy
/// from the last start takes its place, or the defaults if that is no good
/// either, and `restored` gets a few words about it.
fn read_or(
    path: &Path,
    what: &str,
    defaults: Value,
    restored: &mut Vec<String>,
) -> io::Result<Value> {
    let Some(bytes) = read(path)? else {
        return Ok(defaults);
    };
    let copy = path.with_extension("backup.json");
    let mut found = if let Some(found) = object(&bytes) {
        // The last copy stays if this fails, which is no reason not to start.
        let _ = replace(&copy, &bytes, true);
        found
    } else {
        // A copy that cannot be read now may still be good, so that is an error.
        let good = read(&copy)?.and_then(|bytes| object(&bytes));
        restored.push(match good {
            Some(_) => format!("restored your {what} from its last start"),
            None => format!("reset your {what}"),
        });
        let found = good.unwrap_or_else(|| defaults.clone());
        // The damaged file stays until both writes are done. After a crash in
        // between, the next start finds it again and repeats them.
        let aside = path.with_extension("damaged.json");
        replace(&aside, &bytes, true).map_err(|e| named(&aside, e))?;
        save(path, &found).map_err(|e| named(path, e))?;
        found
    };
    merge_missing(&mut found, &defaults);
    Ok(found)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false)
}

/// Write a file that only the player can make again. Windows may put the new
/// name on the disk before the new content, so a power cut could leave a file
/// full of zeros. Waiting for the content first leaves the old file or the new
/// one. That takes too long for map tiles, which can be loaded again.
fn save(path: &Path, value: &Value) -> io::Result<()> {
    replace(path, &serde_json::to_vec(value)?, true)
}

fn replace(path: &Path, bytes: &[u8], wait_for_disk: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static WRITE: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        WRITE.fetch_add(1, Ordering::Relaxed)
    ));
    let write = || {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        if wait_for_disk {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(tmp);
    })
}

pub fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    atomic_write(path, &serde_json::to_vec(value)?)
}

pub fn append(dir: &Path, name: &str, value: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(name))?
        .write_all(&line)
}

pub struct Profile {
    pub root: PathBuf,
    pub settings: Value,
    pub quests: Value,
    /// Tells the player that a damaged file was replaced.
    pub restored: Option<String>,
    /// A raid locked the window and has not ended yet.
    raid_locked: bool,
}

impl Profile {
    pub fn load(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let mut restored = Vec::new();
        let mut settings = read_or(
            &root.join("settings.json"),
            "settings",
            json!({}),
            &mut restored,
        )?;
        // The original building switch controlled both directions. Preserve
        // an explicit exit preference when reading a newer profile.
        if settings.get("outdoorZoom").is_none() {
            settings["outdoorZoom"] = (settings["indoorZoom"] != false).into();
        }
        merge_missing(&mut settings, &defaults());
        if settings["raidViewV"] != 2 {
            if settings["raidView"] == 160 {
                settings["raidView"] = json!("auto");
            }
            settings["raidViewV"] = json!(2);
        }
        // The keys the minimap once chose itself for the next quest place.
        if settings["nextTargetV"] != 2 {
            let hotkeys = &mut settings["hotkeys"];
            let old = ["Ctrl+Alt+N", "Ctrl+Alt+B", "Ctrl+Shift+N"]
                .iter()
                .any(|&key| hotkeys["nextTarget"] == key);
            let taken = hotkeys.as_object().is_some_and(|keys| {
                keys.values()
                    .any(|v| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case("Alt+J")))
            });
            if old && !taken {
                hotkeys["nextTarget"] = "Alt+J".into();
            }
            settings["nextTargetV"] = json!(2);
        }
        let quests = read_or(
            &root.join("quests.json"),
            "quest progress",
            json!({"manual":{},"done":{},"auto":{},"checked":{}}),
            &mut restored,
        )?;
        Ok(Self {
            root,
            settings,
            quests,
            raid_locked: false,
            restored: (!restored.is_empty()).then(|| {
                let done = restored.join(" and ");
                format!("A saved file was damaged, so the minimap {done}.")
            }),
        })
    }
    pub fn save_settings(&self) -> io::Result<()> {
        if !self.raid_locked {
            return self.save("settings.json", &self.settings);
        }
        // The window unlocks after the raid, also if the minimap closes before.
        let mut saved = self.settings.clone();
        saved["locked"] = false.into();
        self.save("settings.json", &saved)
    }
    /// Whether the window must be locked because a raid starts, or unlocked because
    /// that raid is over. A window the player had locked already stays locked.
    pub fn raid_lock(&mut self, start: bool) -> bool {
        let locked = self.settings["locked"] == true;
        if start {
            self.raid_locked |= !locked;
            !locked
        } else {
            std::mem::take(&mut self.raid_locked) && locked
        }
    }
    pub fn save_quests(&self) -> io::Result<()> {
        self.save("quests.json", &self.quests)
    }
    fn save(&self, name: &str, value: &Value) -> io::Result<()> {
        let timer = timings::start(Step::Save);
        let result = save(&self.root.join(name), value);
        timer.stop();
        result
    }
    pub fn set(&mut self, key: &str, value: Value) -> bool {
        let d = defaults();
        let mut field = &mut self.settings;
        let mut template = &d;
        for part in key.split('.') {
            let Some(v) = template.get(part) else {
                return false;
            };
            template = v;
            field = &mut field[part];
        }
        let numeric = || {
            value
                .as_f64()
                .or_else(|| value.as_str()?.parse().ok())
                .filter(|v| v.is_finite())
                .unwrap_or_default()
        };
        let seconds = || numeric().round() as i64;
        let str_val = || value.as_str().unwrap_or("");
        let text = |n| Value::String(str_val().trim().chars().take(n).collect());
        let next = match key {
            "opacity" => json!(if numeric() == 0. {
                1.
            } else {
                numeric().clamp(0.25, 1.)
            }),
            "autoShotKey" if value.is_string() => value,
            "autoShotSeconds" => json!(if seconds() == 0 {
                10
            } else {
                seconds().clamp(5, 120)
            }),
            // Metres the marker may be off. Zero never forces a picture outdoors.
            "forceInside" => json!(if seconds() <= 0 {
                5
            } else {
                seconds().clamp(3, 12)
            }),
            "forceOutside" => json!(if seconds() <= 0 {
                0
            } else {
                seconds().clamp(6, 30)
            }),
            "nearMeters" => json!(if seconds() == 0 {
                40
            } else {
                seconds().clamp(10, 150)
            }),
            // Metres per second. Zero follows the measured speed.
            "walkSpeed" | "sprintSpeed" => {
                let [low, high] = crate::tracking::speed_range(key == "sprintSpeed");
                json!(if numeric() <= 0. {
                    0.
                } else {
                    (numeric().clamp(low, high) * 10.).round() / 10.
                })
            }
            // Percent of the measured turning speed, and of either stance for
            // aiming. Zero is automatic.
            "normalTurn" | "proneTurn" | "aimTurn" => {
                let [low, high] = crate::tracking::turn_range();
                json!(if seconds() <= 0 {
                    0
                } else {
                    seconds().clamp(low, high)
                })
            }
            "spawnSeconds" => json!(seconds().clamp(0, 3600)),
            "raidView" if value == "auto" => value,
            "raidView" => json!(seconds().clamp(0, 2000)),
            "style" => json!(if value == "tile" { "tile" } else { "svg" }),
            "marker" => json!(if value == "arrow" { "arrow" } else { "dot" }),
            "exitLabel" => json!(if value == "name" { "name" } else { "number" }),
            "language" if LANGUAGES.contains(&str_val()) || value == "auto" => value,
            "modeOverride" => json!(match str_val() {
                "Regular" | "Pve" | "PvpSeason" => str_val(),
                _ => "auto",
            }),
            "questFilter.trader" => text(60),
            s if s.starts_with("hotkeys.") => text(40),
            _ if value.is_boolean() && template.is_boolean() => value,
            _ => return false,
        };
        if *field == next {
            return false;
        }
        *field = next;
        if key == "raidShow" {
            // The raid's end no longer unlocks, so a lock is the player's again.
            self.raid_locked = false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_old_view_preserving_new_options_and_quest_history() {
        let dir = std::env::temp_dir().join(format!("minimap-profile-{}", std::process::id()));
        let settings = dir.join("settings.json");
        write_json(
            &settings,
            &json!({"raidView":160,"indoorZoom":false,"show":{"labels":false,"future":1},"zoom":{"woods":4.3}}),
        )
        .unwrap();
        write_json(
            &dir.join("quests.json"),
            &json!({"auto":{"Regular":{"test":1}}}),
        )
        .unwrap();
        let mut profile = Profile::load(dir.clone()).unwrap();
        assert_eq!(profile.settings["raidView"], "auto");
        assert_eq!(profile.settings["autoZoom"], true);
        assert_eq!(profile.settings["outdoorZoom"], false);
        assert!(!profile.set("zoomOnEnd", json!(1)));
        assert!(profile.set("outdoorZoom", true.into()));
        assert!(profile.set("autoZoom", false.into()));
        assert_eq!(profile.settings["show"]["clock"], true);
        assert_eq!(profile.settings["show"]["labels"], false);
        assert!(profile.set("raidView", json!(160)));
        assert!(profile.set("autoShotSeconds", json!(2)));
        assert!(!profile.set("autoShot", json!("yes")));
        assert_eq!(profile.settings["forceShot"], false);
        assert_eq!(profile.settings["exitLabel"], "number");
        assert!(profile.set("exitLabel", json!("name")));
        assert!(profile.set("exitLabel", json!("other")));
        assert_eq!(profile.settings["exitLabel"], "number");
        for (key, set, kept) in [
            ("forceInside", 1, 3),
            ("forceInside", 0, 5),
            ("forceOutside", 0, 0),
            ("forceOutside", 99, 30),
        ] {
            assert!(profile.set(key, json!(set)));
            assert_eq!(profile.settings[key], kept);
        }
        assert!(profile.set("walkSpeed", json!(2.84)));
        assert_eq!(profile.settings["walkSpeed"], 2.8);
        assert!(profile.set("sprintSpeed", json!(50)));
        assert_eq!(profile.settings["sprintSpeed"], 9.0);
        assert!(profile.set("walkSpeed", json!(0)));
        assert!(profile.set("proneTurn", json!(72.0)));
        assert_eq!(profile.settings["proneTurn"], 72);
        assert!(profile.set("normalTurn", json!(1)));
        assert_eq!(profile.settings["normalTurn"], 10);
        assert!(profile.set("normalTurn", json!(-5)));
        assert_eq!(profile.settings["normalTurn"], 0);
        assert!(!profile.set("hotkeys.unknown", json!("Ctrl+Alt+X")));
        assert_eq!(profile.settings["autoShotSeconds"], 5);
        profile.save_settings().unwrap();
        profile.save_quests().unwrap();
        let reloaded = Profile::load(dir.clone()).unwrap();
        assert_eq!(reloaded.settings["show"]["future"], 1);
        assert_eq!(reloaded.settings["raidView"], 160);
        assert_eq!(reloaded.settings["indoorZoom"], false);
        assert_eq!(reloaded.settings["outdoorZoom"], true);
        assert_eq!(reloaded.settings["autoZoom"], false);
        assert_eq!(reloaded.quests["auto"]["Regular"]["test"], 1);
        assert_eq!(reloaded.settings["zoom"]["woods"], 4.3);
        fs::remove_dir_all(dir).unwrap();
    }

    const SETTINGS: &str = r#"{"opacity":0.5,"zoom":{"woods":4.3}}"#;
    const QUESTS: &str = r#"{"manual":{"Regular":{"test":1}}}"#;
    // Empty, zeros instead of data, cut off, and valid JSON that is no object.
    const DAMAGE: [&[u8]; 4] = [b"", &[0; 300], b"{\"manual\":{\"Regu", b"[1,2]"];

    fn player(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minimap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("settings.json"), SETTINGS).unwrap();
        fs::write(dir.join("quests.json"), QUESTS).unwrap();
        dir
    }
    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_damaged_file_comes_back_from_the_last_start_however_often_it_breaks() {
        let dir = player("damaged");
        assert_eq!(Profile::load(dir.clone()).unwrap().restored, None);
        for (file, what) in [("settings", "settings"), ("quests", "quest progress")] {
            for damage in DAMAGE {
                fs::write(dir.join(format!("{file}.json")), damage).unwrap();
                let profile = Profile::load(dir.clone()).unwrap();
                assert_eq!(profile.settings["opacity"], 0.5);
                assert_eq!(profile.settings["zoom"]["woods"], 4.3);
                assert_eq!(profile.settings["follow"], true);
                assert_eq!(profile.quests["manual"]["Regular"]["test"], 1);
                assert_eq!(
                    profile.restored.unwrap(),
                    format!("A saved file was damaged, so the minimap restored your {what} from its last start.")
                );
                let aside = dir.join(format!("{file}.damaged.json"));
                assert_eq!(fs::read(aside).unwrap(), damage);
                // The player hears about it once, even if nothing was saved since.
                let next = Profile::load(dir.clone()).unwrap();
                assert_eq!(next.restored, None);
                assert_eq!(next.settings["opacity"], 0.5);
                assert_eq!(next.quests["manual"]["Regular"]["test"], 1);
            }
        }
        assert_eq!(
            files(&dir),
            [
                "quests.backup.json",
                "quests.damaged.json",
                "quests.json",
                "settings.backup.json",
                "settings.damaged.json",
                "settings.json"
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damage_without_a_good_copy_starts_with_the_defaults() {
        for copies in [false, true] {
            for damage in DAMAGE {
                let dir = player("defaults");
                for file in ["settings", "quests"] {
                    fs::write(dir.join(format!("{file}.json")), damage).unwrap();
                    if copies {
                        fs::write(dir.join(format!("{file}.backup.json")), damage).unwrap();
                    }
                }
                let mut profile = Profile::load(dir.clone()).unwrap();
                assert_eq!(profile.settings["opacity"], 0.92);
                assert_eq!(profile.quests["manual"], json!({}));
                assert_eq!(
                    profile.restored.as_deref(),
                    Some("A saved file was damaged, so the minimap reset your settings and reset your quest progress.")
                );
                for file in ["settings", "quests"] {
                    let aside = dir.join(format!("{file}.damaged.json"));
                    assert_eq!(fs::read(aside).unwrap(), damage);
                }
                assert!(profile.set("opacity", json!(0.5)));
                profile.save_settings().unwrap();
                let next = Profile::load(dir.clone()).unwrap();
                assert_eq!(next.restored, None);
                assert_eq!(next.settings["opacity"], 0.5);
                fs::remove_dir_all(dir).unwrap();
            }
        }
    }

    #[test]
    fn a_path_that_cannot_be_read_is_left_alone() {
        // No system reads a directory as a file.
        for name in ["settings.json", "quests.json"] {
            let dir = player("unreadable");
            fs::remove_file(dir.join(name)).unwrap();
            fs::create_dir(dir.join(name)).unwrap();
            assert!(Profile::load(dir.clone()).is_err());
            assert!(dir.join(name).is_dir());
            assert!(!files(&dir).iter().any(|f| f.contains("damaged")));
            fs::remove_dir_all(dir).unwrap();
        }
        // The copy may be good, so the defaults must not take its place.
        let dir = player("unreadable-copy");
        fs::write(dir.join("settings.json"), b"").unwrap();
        fs::create_dir(dir.join("settings.backup.json")).unwrap();
        assert!(Profile::load(dir.clone()).is_err());
        assert_eq!(
            files(&dir),
            ["quests.json", "settings.backup.json", "settings.json"]
        );
        assert_eq!(fs::read(dir.join("settings.json")).unwrap(), b"");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_another_program_holds_is_waited_for_and_never_replaced() {
        use std::{os::windows::fs::OpenOptionsExt, thread, time::Duration};
        let dir = player("locked");
        let settings = dir.join("settings.json");
        let hold = || OpenOptions::new().read(true).share_mode(0).open(&settings);
        let held = hold().unwrap();
        assert!(Profile::load(dir.clone()).is_err());
        drop(held);
        assert_eq!(fs::read_to_string(&settings).unwrap(), SETTINGS);
        assert_eq!(files(&dir), ["quests.json", "settings.json"]);
        let held = hold().unwrap();
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        let profile = Profile::load(dir.clone()).unwrap();
        release.join().unwrap();
        assert_eq!(profile.settings["opacity"], 0.5);
        assert_eq!(profile.restored, None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn language_follows_settings() {
        let mut s = defaults();
        assert_eq!(language(&s, "ge"), "de");
        assert_eq!(language(&s, "xx"), "en");
        s["language"] = json!("es");
        assert_eq!(language(&s, "kr"), "es");
    }

    #[test]
    fn the_old_next_place_key_moves_to_the_new_one_once() {
        let dir = player("next-key");
        let settings = dir.join("settings.json");
        let loaded = |hotkeys: Value| {
            write_json(&settings, &json!({ "hotkeys": hotkeys })).unwrap();
            Profile::load(dir.clone()).unwrap()
        };
        for old in ["Ctrl+Alt+N", "Ctrl+Alt+B", "Ctrl+Shift+N"] {
            let profile = loaded(json!({ "nextTarget": old }));
            assert_eq!(profile.settings["hotkeys"]["nextTarget"], "Alt+J");
        }
        for kept in ["Ctrl+Alt+G", ""] {
            let profile = loaded(json!({ "nextTarget": kept }));
            assert_eq!(profile.settings["hotkeys"]["nextTarget"], kept);
        }
        let taken = loaded(json!({"nextTarget":"Ctrl+Alt+N","done":"alt+j"}));
        assert_eq!(taken.settings["hotkeys"]["nextTarget"], "Ctrl+Alt+N");

        let mut profile = loaded(json!({"nextTarget":"Ctrl+Alt+N"}));
        assert!(profile.set("hotkeys.nextTarget", "Ctrl+Alt+N".into()));
        profile.save_settings().unwrap();
        let reloaded = Profile::load(dir.clone()).unwrap();
        assert_eq!(reloaded.settings["hotkeys"]["nextTarget"], "Ctrl+Alt+N");
        fs::remove_dir_all(dir).unwrap();
    }
}
