//! Updates from the project's GitHub releases. A worker finds the latest
//! version, checks it and unpacks it beside the running program. The files are
//! swapped once the window has closed, because Windows lets a running program
//! be renamed but not overwritten. The previous version stays beside the new
//! one until that has run for a while, so that a crash later on has a way back.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/Ynd-i/tarkov-minimap/releases/latest";
const DOWNLOADS: &str = "https://github.com/Ynd-i/tarkov-minimap/releases/download/";
const PROGRAM: &str = "Tarkov Minimap.exe";
const MAX_BYTES: u64 = 128 << 20;

type Fetch<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Cargo names its own builds after the crate. Those belong to the source tree.
pub(super) fn supported(exe: &Path) -> bool {
    exe.file_stem()
        .is_some_and(|name| name != env!("CARGO_PKG_NAME"))
}

/// Major, minor and patch. A preview comes before the release it leads to.
fn number(version: &str) -> Option<([u32; 3], bool)> {
    let version = version.split('+').next()?;
    let (core, preview) = version
        .split_once('-')
        .map_or((version, false), |(core, _)| (core, true));
    let parts = core
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    Some((parts.try_into().ok()?, !preview))
}

fn newer(version: &str, current: &str) -> bool {
    number(version)
        .zip(number(current))
        .is_some_and(|(a, b)| a > b)
}

struct Release {
    version: String,
    url: String,
    sha256: String,
}

impl Release {
    fn read(json: &[u8]) -> Option<Self> {
        let release: Value = serde_json::from_slice(json).ok()?;
        let version = release["tag_name"].as_str()?.strip_prefix('v')?;
        number(version)?;
        let name = format!("Tarkov-Minimap-{version}.zip");
        let asset = release["assets"]
            .as_array()?
            .iter()
            .find(|a| a["name"] == name.as_str())?;
        Some(Self {
            version: version.into(),
            url: asset["browser_download_url"]
                .as_str()
                .filter(|url| url.starts_with(DOWNLOADS))?
                .into(),
            sha256: asset["digest"].as_str()?.strip_prefix("sha256:")?.into(),
        })
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let field = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes(field.try_into().ok()?).into())
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let field = bytes.get(at..at + 4)?;
    u32::from_le_bytes(field.try_into().ok()?).try_into().ok()
}

/// Take the program out of a release ZIP, whatever its folder is called. Sizes
/// come from the central directory, since they may be absent before the data.
fn unpack(zip: &[u8]) -> Option<Vec<u8>> {
    let end = zip.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let mut entry = u32_at(zip, end + 16)?;
    for _ in 0..u16_at(zip, end + 10)? {
        if zip.get(entry..entry + 4)? != b"PK\x01\x02" {
            return None;
        }
        let name_end = entry + 46 + u16_at(zip, entry + 28)?;
        let name = std::str::from_utf8(zip.get(entry + 46..name_end)?).ok()?;
        if name.rsplit('/').next() != Some(PROGRAM) {
            entry = name_end + u16_at(zip, entry + 30)? + u16_at(zip, entry + 32)?;
            continue;
        }
        let method = u16_at(zip, entry + 10)?;
        let packed = u32_at(zip, entry + 20)?;
        let size = u32_at(zip, entry + 24)?;
        let local = u32_at(zip, entry + 42)?;
        let start = local + 30 + u16_at(zip, local + 26)? + u16_at(zip, local + 28)?;
        let data = zip.get(start..start.checked_add(packed)?)?;
        let mut program = vec![];
        match method {
            0 => program.extend(data),
            8 => {
                flate2::read::DeflateDecoder::new(data)
                    .take(MAX_BYTES)
                    .read_to_end(&mut program)
                    .ok()?;
            }
            _ => return None,
        }
        return (program.len() == size && program.starts_with(b"MZ")).then_some(program);
    }
    None
}

/// GitHub sends downloads on to another host, so redirects are followed. The
/// checksum from the release decides whether the result is used.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(8))
        .timeout(Duration::from_secs(300))
        .build();
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(403 | 429, _) => "GitHub is busy. Try again later.".to_owned(),
        ureq::Error::Status(code, _) => format!("GitHub answered with error {code}."),
        ureq::Error::Transport(_) => "Check your connection.".to_owned(),
    })?;
    let mut bytes = vec![];
    response
        .into_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| "The download was interrupted.")?;
    Ok(bytes)
}

/// A checked new version waiting beside the running program.
pub(super) struct Update {
    pub version: String,
    /// It already ended badly here, so only the player may install it again.
    pub failed: bool,
    exe: PathBuf,
}

/// The new program before the swap, the previous one after it, and the version
/// on trial.
fn beside(exe: &Path, kind: &str) -> PathBuf {
    let mut path = OsString::from(exe);
    path.push(kind);
    path.into()
}

/// Look for a version newer than `current` and get it ready.
pub(super) fn find(exe: &Path, current: &str) -> Result<Option<Update>, String> {
    prepare(exe, current, &download)
}

fn prepare(exe: &Path, current: &str, fetch: Fetch) -> Result<Option<Update>, String> {
    let release = Release::read(&fetch(LATEST)?).ok_or("The latest release has no download.")?;
    if !newer(&release.version, current) {
        return Ok(None);
    }
    let zip = fetch(&release.url)?;
    if format!("{:x}", Sha256::digest(&zip)) != release.sha256 {
        return Err("The download is damaged.".into());
    }
    let program = unpack(&zip).ok_or("The download has no program in it.")?;
    let update = Update {
        failed: tried(exe).is_some_and(|tried| tried == release.version),
        version: release.version,
        exe: exe.into(),
    };
    // A power cut soon after the swap must not leave an empty program.
    File::create(update.staged())
        .and_then(|mut file| file.write_all(&program).and_then(|()| file.sync_all()))
        .map_err(|e| format!("Could not write to the minimap's folder. {e}"))?;
    Ok(Some(update))
}

/// The version that last started here as an update and has not proved that it
/// works. The note outlives one that failed, so that isn't installed again.
fn tried(exe: &Path) -> Option<String> {
    fs::read_to_string(beside(exe, ".tried")).ok()
}

pub(super) fn set_tried(exe: &Path, version: &str) {
    let _ = fs::write(beside(exe, ".tried"), version);
}

/// Whether this version still has to prove itself and can be swapped back.
/// A previous version without the note is left over from an update that worked.
pub(super) fn on_trial(exe: &Path, version: &str) -> bool {
    tried(exe).is_some_and(|tried| tried == version) && beside(exe, ".old").exists()
}

/// Antivirus software can hold on to a program for a moment.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 10;
    loop {
        match fs::rename(from, to) {
            Err(e) if tries > 0 && e.kind() != io::ErrorKind::NotFound => tries -= 1,
            result => return result,
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Move the program aside and another one into its place, or change nothing.
fn swap(exe: &Path, from: &str, aside: &str) -> io::Result<()> {
    let aside = beside(exe, aside);
    rename(exe, &aside)?;
    rename(&beside(exe, from), exe).inspect_err(|_| {
        let _ = rename(&aside, exe);
    })
}

/// Bring back the version before this one if the first run of this one ended
/// before it could tidy up. It goes where the next start deletes it, since this
/// program is still running from it.
pub(super) fn go_back(exe: &Path, version: &str) -> Option<Update> {
    if !on_trial(exe, version) {
        return None;
    }
    swap(exe, ".old", ".new").ok()?;
    Some(Update {
        version: version.into(),
        failed: true,
        exe: exe.into(),
    })
}

impl Update {
    fn staged(&self) -> PathBuf {
        beside(&self.exe, ".new")
    }

    fn start(&self, outcome: &str, args: &[OsString]) -> io::Result<()> {
        let mut args = args.to_vec();
        args.push(format!("--{outcome}={}", self.version).into());
        launch(&self.exe, &args)
    }

    /// Swap the programs and start the new one. If it can't start, go back to
    /// this version. Call this only when the window and its instance are gone.
    pub fn restart(self, args: Vec<OsString>) -> io::Result<()> {
        let started = swap(&self.exe, ".new", ".old").and_then(|()| {
            self.start("updated", &args).inspect_err(|_| {
                let _ = rename(&beside(&self.exe, ".old"), &self.exe);
                set_tried(&self.exe, &self.version);
            })
        });
        started.or_else(|_| self.start("update-failed", &args))
    }

    /// Start the version that `go_back` brought back. If it can't start
    /// either, this one gets another try. The instance must be gone here too.
    pub fn start_previous(self, args: Vec<OsString>) -> io::Result<()> {
        self.start("update-failed", &args)
            .or_else(|_| self.restart(args))
    }
}

impl Drop for Update {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.staged());
    }
}

/// A program that is blocked or crashes at once counts as not started.
fn launch(exe: &Path, args: &[OsString]) -> io::Result<()> {
    let mut child = Command::new(exe).args(args).spawn()?;
    for _ in 0..15 {
        std::thread::sleep(Duration::from_millis(200));
        match child.try_wait()? {
            Some(status) if status.success() => break,
            Some(status) => return Err(io::Error::other(status.to_string())),
            None => {}
        }
    }
    Ok(())
}

/// Arguments that bring the window back the way it is now.
pub(super) fn arguments(current: impl Iterator<Item = OsString>, visible: bool) -> Vec<OsString> {
    current
        .filter(|arg| {
            let arg = arg.to_string_lossy();
            let name = arg.split('=').next().unwrap_or_default();
            !["--hidden", "--no-focus", "--updated", "--update-failed"].contains(&name)
        })
        .chain([if visible { "--no-focus" } else { "--hidden" }.into()])
        .collect()
}

/// Remove a new version that was never installed, or one that failed here and
/// was still running. Only at the start, before another one can be waiting.
pub(super) fn clear_staged(exe: &Path) {
    let _ = fs::remove_file(beside(exe, ".new"));
}

/// Remove what an update left behind. The note goes first, so that a previous
/// version that can't be deleted yet never comes back. It stays only if it is
/// about a newer version that failed.
pub(super) fn tidy(exe: &Path, version: &str) {
    if tried(exe).is_some_and(|tried| !newer(&tried, version)) {
        let _ = fs::remove_file(beside(exe, ".tried"));
    }
    let old = beside(exe, ".old");
    // Antivirus software or a version that still watches this one can hold it.
    if fs::remove_file(&old).is_err() && old.exists() {
        std::thread::spawn(move || {
            for _ in 0..20 {
                if fs::remove_file(&old).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mm-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    /// Package a program the way scripts/package-native.cjs does.
    fn package(dir: &Path, program: &[u8]) -> Vec<u8> {
        let folder = dir.join("Tarkov Minimap 9.8.7");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("README.md"), "Read me").unwrap();
        fs::write(folder.join(PROGRAM), program).unwrap();
        let tar = Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32/tar.exe");
        let done = Command::new(tar)
            .current_dir(dir)
            .args(["-a", "-c", "-f", "release.zip"])
            .arg("Tarkov Minimap 9.8.7/README.md")
            .arg(format!("Tarkov Minimap 9.8.7/{PROGRAM}"))
            .status()
            .unwrap();
        assert!(done.success());
        fs::read(dir.join("release.zip")).unwrap()
    }

    fn release(zip: &[u8]) -> Value {
        json!({"tag_name":"v9.8.7","assets":[
            {"name":"Geometry-Exporter-win-x64.zip","digest":"sha256:00",
                "browser_download_url":format!("{DOWNLOADS}v9.8.7/Geometry-Exporter-win-x64.zip")},
            {"name":"Tarkov-Minimap-9.8.7.zip","digest":format!("sha256:{:x}", Sha256::digest(zip)),
                "browser_download_url":format!("{DOWNLOADS}v9.8.7/Tarkov-Minimap-9.8.7.zip")}
        ]})
    }

    #[test]
    fn compares_versions_by_number_and_puts_previews_first() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("0.2.1", "0.2.1-preview.1"));
        assert!(!newer("0.2.1", "0.2.1"));
        assert!(!newer("0.2.0", "0.2.1"));
        for odd in ["", "1.2", "1.2.3.4", "1.x.3", "latest"] {
            assert!(!newer(odd, "0.0.1"), "{odd}");
        }
    }

    #[test]
    fn matches_the_name_of_the_packaged_program() {
        let package: Value = serde_json::from_str(include_str!("../../../package.json")).unwrap();
        assert_eq!(
            PROGRAM,
            format!("{}.exe", package["productName"].as_str().unwrap())
        );
        assert!(supported(Path::new(r"C:\Apps\Tarkov Minimap.exe")));
        assert!(supported(Path::new(r"C:\Apps\Renamed.exe")));
        assert!(!supported(Path::new(
            r"C:\target\release\tarkov-minimap.exe"
        )));
    }

    #[test]
    fn unpacks_only_a_newer_and_undamaged_release() {
        let dir = folder("find");
        let exe = dir.join(PROGRAM);
        let program = [&b"MZ"[..], &[7; 50_000]].concat();
        let zip = package(&dir, &program);
        let latest = release(&zip);
        let run = |current: &str, latest: &Value, zip: &[u8]| {
            prepare(&exe, current, &|url| {
                Ok(if url == LATEST {
                    latest.to_string().into_bytes()
                } else {
                    assert_eq!(url, latest["assets"][1]["browser_download_url"]);
                    zip.to_vec()
                })
            })
        };
        let update = run("0.2.1", &latest, &zip).unwrap().unwrap();
        assert_eq!(update.version, "9.8.7");
        assert!(!update.failed);
        assert_eq!(fs::read(update.staged()).unwrap(), program);
        let new = update.staged();
        drop(update);
        assert!(!new.exists());

        set_tried(&exe, "9.8.7");
        assert!(run("0.2.1", &latest, &zip).unwrap().unwrap().failed);

        assert!(run("9.8.7", &latest, &[]).unwrap().is_none());
        assert!(run("0.2.1", &latest, &zip[1..]).is_err());
        let mut other = latest.clone();
        other["assets"][1]["browser_download_url"] = json!("https://example.test/a.zip");
        assert!(run("0.2.1", &other, &zip).is_err());
        let mut unchecked = latest.clone();
        unchecked["assets"][1]["digest"] = Value::Null;
        assert!(run("0.2.1", &unchecked, &zip).is_err());
        assert!(!new.exists());
        for cut in 0..zip.len().min(400) {
            assert!(unpack(&zip[..cut]).is_none() && unpack(&zip[zip.len() - cut..]).is_none());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn swaps_the_running_program_and_goes_back_if_the_new_one_fails() {
        // Any small console program can stand in for the app.
        let system = Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32");
        let dir = folder("swap");
        let exe = dir.join(PROGRAM);
        let update = || Update {
            version: "9.8.7".into(),
            failed: false,
            exe: exe.clone(),
        };
        let original = fs::read(system.join("ping.exe")).unwrap();
        fs::write(&exe, &original).unwrap();
        let mut running = Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();

        // whoami rejects the extra argument, as a broken version would.
        let new = beside(&exe, ".new");
        fs::copy(system.join("whoami.exe"), &new).unwrap();
        let _ = update().restart(vec![]);
        assert_eq!(fs::read(&exe).unwrap(), original);
        assert_eq!(tried(&exe).unwrap(), "9.8.7");

        let replacement = fs::read(system.join("hostname.exe")).unwrap();
        fs::write(&new, &replacement).unwrap();
        swap(&exe, ".new", ".old").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), replacement);
        assert_eq!(fs::read(beside(&exe, ".old")).unwrap(), original);

        running.kill().unwrap();
        running.wait().unwrap();
        tidy(&exe, "9.8.7");
        for _ in 0..50 {
            if !beside(&exe, ".old").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!beside(&exe, ".old").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    /// A program that was just updated from 1.0.0 to 1.0.1. Its content names it.
    fn updated(name: &str) -> (PathBuf, PathBuf) {
        let dir = folder(name);
        let exe = dir.join(PROGRAM);
        fs::write(&exe, "1.0.1").unwrap();
        fs::write(beside(&exe, ".old"), "1.0.0").unwrap();
        (dir, exe)
    }

    #[test]
    fn goes_back_once_if_the_first_run_ended_badly() {
        let (dir, exe) = updated("back");
        set_tried(&exe, "1.0.1");
        assert!(on_trial(&exe, "1.0.1"));
        // It crashed, was killed or lost power, and the player opens it again.
        let failed = go_back(&exe, "1.0.1").unwrap();
        assert_eq!(failed.version, "1.0.1");
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1.0.0");

        // The previous version cleans up now and on every start after that.
        for _ in 0..2 {
            assert!(!on_trial(&exe, "1.0.0") && go_back(&exe, "1.0.0").is_none());
            clear_staged(&exe);
            tidy(&exe, "1.0.0");
            assert!(!beside(&exe, ".old").exists() && !beside(&exe, ".new").exists());
            assert_eq!(tried(&exe).unwrap(), "1.0.1");
        }
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1.0.0");
        // A newer version makes the note about the failed one useless.
        tidy(&exe, "1.0.2");
        assert!(tried(&exe).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_a_version_that_worked_even_if_the_previous_one_is_still_there() {
        use std::os::windows::fs::OpenOptionsExt;
        let (dir, exe) = updated("stay");
        set_tried(&exe, "1.0.1");
        let locked = File::options()
            .read(true)
            .share_mode(0)
            .open(beside(&exe, ".old"))
            .unwrap();
        // Nothing changes if the previous version can't be moved.
        assert!(go_back(&exe, "1.0.1").is_none());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1.0.1");
        assert!(on_trial(&exe, "1.0.1"));
        // It ran for a while, but the previous version can't be deleted.
        tidy(&exe, "1.0.1");
        assert!(!on_trial(&exe, "1.0.1") && go_back(&exe, "1.0.1").is_none());
        drop(locked);
        // It may be deleted just now.
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_an_update_that_is_waiting_when_this_version_has_proved_itself() {
        let (dir, exe) = updated("waiting");
        set_tried(&exe, "1.0.1");
        fs::write(beside(&exe, ".new"), "1.0.2").unwrap();
        // The minute is over, or this version closes to install the next one.
        tidy(&exe, "1.0.1");
        assert!(!on_trial(&exe, "1.0.1"));
        swap(&exe, ".new", ".old").unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1.0.2");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn never_goes_back_from_a_version_that_did_not_arrive_as_an_update() {
        // The player unpacked it over the program, and the folder still has the
        // note and the previous version of an update that failed earlier.
        let (dir, exe) = updated("manual");
        set_tried(&exe, "1.0.0");
        assert!(go_back(&exe, "1.0.1").is_none());
        fs::remove_file(beside(&exe, ".tried")).unwrap();
        assert!(go_back(&exe, "1.0.1").is_none());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1.0.1");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tries_the_new_version_again_if_the_previous_one_can_not_start_either() {
        let system = Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32");
        let works = fs::read(system.join("cmd.exe")).unwrap();
        // whoami rejects these arguments.
        let broken = fs::read(system.join("whoami.exe")).unwrap();
        let (dir, exe) = updated("again");
        fs::copy(system.join("cmd.exe"), &exe).unwrap();
        fs::copy(system.join("whoami.exe"), beside(&exe, ".old")).unwrap();
        set_tried(&exe, "1.0.1");
        let failed = go_back(&exe, "1.0.1").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), broken);
        failed
            .start_previous(vec!["/c".into(), "rem".into()])
            .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), works);
        assert!(on_trial(&exe, "1.0.1"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restarts_the_way_the_window_is_now() {
        let args = |list: &[&str], visible| {
            arguments(list.iter().map(OsString::from), visible)
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            args(
                &["--hidden", "--user-data=C:\\My maps", "--updated=0.2.2"],
                true
            ),
            ["--user-data=C:\\My maps", "--no-focus"]
        );
        assert_eq!(args(&["--update-failed=0.2.2"], false), ["--hidden"]);
    }

    #[test]
    #[ignore = "asks GitHub for the published release"]
    fn reads_the_published_release() {
        let dir = folder("live");
        let update = find(&dir.join(PROGRAM), "0.0.1").unwrap().unwrap();
        assert!(fs::metadata(update.staged()).unwrap().len() > 1 << 20);
        println!("{}", update.version);
        drop(update);
        fs::remove_dir(dir).unwrap();
    }
}
