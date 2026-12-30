use super::{system, AppResult};
use crate::profile::Profile;
use std::collections::HashMap;
use std::path::PathBuf;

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

    pub fn profile(&self) -> AppResult<Profile> {
        let path = if let Some(dir) = self.get("user-data") {
            std::path::absolute(dir)?
        } else if self.isolated {
            std::env::temp_dir().join(format!("TarkovMinimap-test-{}", std::process::id()))
        } else {
            system::default_profile()?
        };
        if self.isolated && path == system::default_profile()? {
            return Err("Use a separate test profile".into());
        }
        let mut profile = Profile::load(path)?;
        if self.bench.is_some() && self.has("bench-warp") {
            profile.settings["renderOnCpu"] = true.into();
        }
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
