use super::{system, AppResult};
use crate::profile::Profile;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

fn same_profile(path: &Path, default: &Path) -> io::Result<bool> {
    // Resolve junctions and short names even if the profile itself has yet to
    // be created. A lookup failure other than a missing path must stop the run.
    fn resolve(path: &Path) -> io::Result<PathBuf> {
        let mut existing = path;
        loop {
            match existing.canonicalize() {
                Ok(root) => return Ok(root.join(path.strip_prefix(existing).unwrap())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    existing = existing.parent().ok_or(e)?;
                }
                Err(e) => return Err(e),
            }
        }
    }

    let same = |a: &Path, b: &Path| a == b || a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    Ok(same(path, default) || same(&resolve(path)?, &resolve(default)?))
}

pub(super) struct Options {
    args: HashMap<String, String>,
    pub isolated: bool,
    pub offline: bool,
    pub bench: Option<PathBuf>,
    pub capture: Option<PathBuf>,
}

impl Options {
    pub fn parse() -> Self {
        let args = std::env::args()
            .skip(1)
            .filter_map(|s| {
                let flag = s.strip_prefix("--")?;
                let (key, value) = flag.split_once('=').unwrap_or((flag, ""));
                Some((key.to_owned(), value.to_owned()))
            })
            .collect::<HashMap<_, _>>();
        let output = |name: &str| args.get(name).filter(|p| !p.is_empty()).map(PathBuf::from);
        let bench = output("bench-dir");
        let capture = output("test-shot");
        let isolated = bench.is_some() || capture.is_some();
        let offline = isolated || args.contains_key("offline");
        Self {
            args,
            isolated,
            offline,
            bench,
            capture,
        }
    }
    pub fn has(&self, k: &str) -> bool {
        self.args.contains_key(k)
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.args
            .get(k)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
    pub fn size(&self) -> Option<(u32, u32)> {
        let (w, h) = self.get("test-size")?.split_once('x')?;
        let (w, h) = (w.parse().ok()?, h.parse().ok()?);
        ((200..=8192).contains(&w) && (180..=8192).contains(&h)).then_some((w, h))
    }

    /// The profile folder. A test run never gets the real one.
    pub fn root(&self) -> AppResult<PathBuf> {
        let path = if let Some(dir) = self.get("user-data") {
            std::path::absolute(dir)?
        } else if self.isolated {
            std::env::temp_dir().join(format!("TarkovMinimap-test-{}", std::process::id()))
        } else {
            system::default_profile()?
        };
        if self.isolated && same_profile(&path, &system::default_profile()?)? {
            return Err("Use a separate test profile".into());
        }
        Ok(path)
    }

    pub fn profile(&self) -> AppResult<Profile> {
        let mut profile = Profile::load(self.root()?)?;
        for (arg, key) in [
            ("screens-dir", "screenshotsDir"),
            ("logs-dir", "logsDir"),
            ("controls-dir", "controlsDir"),
        ] {
            if let Some(dir) = self.get(arg) {
                profile.settings[key] = std::path::absolute(dir)?.to_string_lossy().as_ref().into();
            }
        }
        if let Some(map) = self.get("map") {
            profile.settings["autoMap"] = false.into();
            profile.settings["manualMap"] = map.into();
        }
        Ok(profile)
    }

    pub fn failure(&self, error: &str) {
        if let Some(dir) = &self.bench {
            let _ = std::fs::write(dir.join("native-error.txt"), error);
        } else if let Some(out) = &self.capture {
            let _ = std::fs::write(out.with_extension("error.txt"), error);
        } else {
            use windows::{
                core::{w, PCWSTR},
                Win32::UI::WindowsAndMessaging::*,
            };
            unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(system::wide(error).as_ptr()),
                    w!("Tarkov Minimap"),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn isolated_profile_rejects_case_and_junction_aliases_before_and_after_creation() {
        let root = std::env::temp_dir().join(format!("minimap-profiles-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let parent = root.join("roaming");
        fs::create_dir(&parent).unwrap();
        let link = Command::new("cmd.exe")
            .current_dir(&root)
            .args(["/d", "/c", "mklink", "/J", "alias", "roaming"])
            .output()
            .unwrap();
        assert!(link.status.success(), "{link:?}");
        let profile = parent.join("Tarkov Minimap");
        for create in [false, true] {
            if create {
                fs::create_dir(&profile).unwrap();
            }
            assert!(same_profile(&profile, &profile).unwrap());
            assert!(same_profile(&parent.join("TARKOV MINIMAP"), &profile).unwrap());
            assert!(same_profile(&root.join("alias/tarkov minimap"), &profile).unwrap());
            assert!(!same_profile(&root.join("alias/fixture"), &profile).unwrap());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
