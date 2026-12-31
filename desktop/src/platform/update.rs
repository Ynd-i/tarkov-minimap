//! Updates from the project's GitHub releases. A worker finds the latest
//! version, checks it and unpacks it beside the running program. The files are
//! swapped once the window has closed, because Windows lets a running program
//! be renamed but not overwritten.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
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
    exe: PathBuf,
}

/// The new program before the swap, and the previous one after it.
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
        version: release.version,
        exe: exe.into(),
    };
    fs::write(update.staged(), program)
        .map_err(|e| format!("Could not write to the minimap's folder. {e}"))?;
    Ok(Some(update))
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

impl Update {
    fn staged(&self) -> PathBuf {
        beside(&self.exe, ".new")
    }

    fn restore(&self) {
        let _ = rename(&beside(&self.exe, ".old"), &self.exe);
    }

    fn install(&self) -> io::Result<()> {
        rename(&self.exe, &beside(&self.exe, ".old"))?;
        rename(&self.staged(), &self.exe).inspect_err(|_| self.restore())
    }

    /// Swap the programs and start the new one. If it can't start, go back to
    /// this version. Call this only when the window and its instance are gone.
    pub fn restart(self, args: Vec<OsString>) -> io::Result<()> {
        let start = |outcome: &str| {
            let mut args = args.clone();
            args.push(format!("--{outcome}={}", self.version).into());
            launch(&self.exe, &args)
        };
        let started = self
            .install()
            .and_then(|()| start("updated").inspect_err(|_| self.restore()));
        started.or_else(|_| start("update-failed"))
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

/// Remove what an update left behind. The previous version watches this one
/// start, so its file can stay locked for a few seconds.
pub(super) fn tidy(exe: &Path) {
    let _ = fs::remove_file(beside(exe, ".new"));
    let old = beside(exe, ".old");
    if old.exists() {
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
        assert_eq!(fs::read(update.staged()).unwrap(), program);
        let new = update.staged();
        drop(update);
        assert!(!new.exists());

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

        let replacement = fs::read(system.join("hostname.exe")).unwrap();
        fs::write(&new, &replacement).unwrap();
        update().install().unwrap();
        assert_eq!(fs::read(&exe).unwrap(), replacement);
        assert_eq!(fs::read(beside(&exe, ".old")).unwrap(), original);

        running.kill().unwrap();
        running.wait().unwrap();
        tidy(&exe);
        for _ in 0..50 {
            if !beside(&exe, ".old").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!beside(&exe, ".old").exists());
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
