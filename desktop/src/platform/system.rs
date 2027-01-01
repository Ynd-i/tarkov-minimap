//! Windows shell integration. Files continue to live in the Electron profile
//! so a player can move between client versions without migrating a directory.
use crate::timings;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::{
    core::{w, Result, GUID, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        System::{Com::*, DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, Registry::*},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

pub(super) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

unsafe fn path_from_string(s: PWSTR) -> PathBuf {
    let path = PathBuf::from(OsString::from_wide(s.as_wide()));
    CoTaskMemFree(Some(s.0.cast()));
    path
}

fn folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        Ok(path_from_string(SHGetKnownFolderPath(
            id,
            KF_FLAG_DEFAULT,
            None,
        )?))
    }
}

pub(super) fn default_profile() -> Result<PathBuf> {
    Ok(folder(&FOLDERID_RoamingAppData)?.join("Tarkov Minimap"))
}

pub(super) fn default_settings() -> Result<PathBuf> {
    Ok(folder(&FOLDERID_RoamingAppData)?.join(r"Battlestate Games\Escape from Tarkov\Settings"))
}

pub(super) fn default_screens() -> Result<PathBuf> {
    Ok(folder(&FOLDERID_Documents)?.join(r"Escape from Tarkov\Screenshots"))
}

pub(super) fn language(custom: Option<&Path>) -> String {
    custom
        .map(Path::to_owned)
        .or_else(|| default_settings().ok())
        .and_then(|dir| std::fs::read_to_string(dir.join("Game.ini")).ok())
        .and_then(|ini| {
            regex::Regex::new(r#""Language"\s*:\s*"([\w-]+)""#)
                .ok()?
                .captures(&ini)
                .map(|m| m[1].to_lowercase())
        })
        .unwrap_or_else(|| "en".to_owned())
}

fn log_folder(root: &Path) -> Option<PathBuf> {
    [root.join("Logs"), root.join(r"build\Logs")]
        .into_iter()
        .find(|p| p.is_dir())
}

fn player_log() -> Option<PathBuf> {
    let dir = folder(&FOLDERID_LocalAppDataLow)
        .ok()?
        .join(r"Battlestate Games\EscapeFromTarkov");
    let install =
        regex::Regex::new(r#"([A-Za-z]:[\\/][^\r\n"'<>|*?]*?)[\\/]EscapeFromTarkov_Data[\\/]"#)
            .ok()?;
    for name in ["Player.log", "Player-prev.log"] {
        let Ok(file) = std::fs::File::open(dir.join(name)) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file.take(32768).read_to_end(&mut bytes).is_err() {
            continue;
        }
        if let Some(path) = install.captures(&String::from_utf8_lossy(&bytes)) {
            if let Some(folder) = log_folder(Path::new(&path[1])) {
                return Some(folder);
            }
        }
    }
    None
}

fn lookup_install(hive: HKEY, view: REG_SAM_FLAGS) -> Option<PathBuf> {
    let path = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall");
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(hive, path, 0, KEY_READ | view, &mut key)
            .ok()
            .ok()?;
        let mut found = None;
        let mut name = [0u16; 256];
        let mut directory = vec![0u16; 32768];
        for i in 0.. {
            let mut n = name.len() as u32;
            if RegEnumKeyExW(
                key,
                i,
                PWSTR(name.as_mut_ptr()),
                &mut n,
                None,
                PWSTR::null(),
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            if n as usize >= name.len() {
                continue;
            }
            name[n as usize] = 0;
            let mut size = (directory.len() * 2) as u32;
            if RegGetValueW(
                key,
                PCWSTR(name.as_ptr()),
                w!("InstallLocation"),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(directory.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .is_err()
            {
                continue;
            }
            let end = directory
                .iter()
                .position(|u| *u == 0)
                .unwrap_or(directory.len());
            let location = OsString::from_wide(&directory[..end]);
            let location = location.to_string_lossy();
            let entry = format!(
                "{} {}",
                String::from_utf16_lossy(&name[..n as usize]),
                location
            )
            .to_lowercase();
            if entry.contains("tarkov") && !entry.contains("arena") {
                found = log_folder(Path::new(location.trim().trim_matches('"')));
                if found.is_some() {
                    break;
                }
            }
        }
        let _ = RegCloseKey(key);
        found
    }
}

pub(super) fn logs() -> Option<PathBuf> {
    player_log()
        .or_else(|| lookup_install(HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY))
        .or_else(|| lookup_install(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY))
        .or_else(|| lookup_install(HKEY_CURRENT_USER, REG_SAM_FLAGS(0)))
}

pub(super) fn login_item(exe: &Path, enabled: bool) -> Result<()> {
    let run = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = w!("Tarkov Minimap");
    unsafe {
        if enabled {
            let command = wide(format!("\"{}\" --hidden", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                run,
                name,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
            .ok()
        } else {
            let result = RegDeleteKeyValueW(HKEY_CURRENT_USER, run, name);
            if result == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                result.ok()
            }
        }
    }
}

pub(super) fn choose(hwnd: HWND, title: &str, start: Option<&Path>) -> Result<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT,
        )?;
        dialog.SetTitle(PCWSTR(wide(title).as_ptr()))?;
        if let Some(start) = start.filter(|d| d.is_dir()) {
            let item: Result<IShellItem> =
                SHCreateItemFromParsingName(PCWSTR(wide(start).as_ptr()), None);
            if let Ok(folder) = item {
                let _ = dialog.SetFolder(&folder);
            }
        }
        let shown = dialog.Show(hwnd);
        timings::waited();
        shown?;
        Ok(path_from_string(
            dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?,
        ))
    }
}

/// Called only after OCR finishes, for a fresh, still-identical screenshot and
/// a user-selected recycle setting. There is deliberately no permanent fallback.
pub(super) fn recycle(file: &Path) -> Result<()> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_NO_UI | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE)?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(file).as_ptr()), None)?;
        op.DeleteItem(&item, None)?;
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() {
            return Err(E_ABORT.into());
        }
        Ok(())
    }
}

pub(super) fn open_link(hwnd: HWND, address: &str) {
    let Ok(url) = url::Url::parse(address) else {
        return;
    };
    let domain = url.host_str().unwrap_or("");
    if url.scheme() != "https"
        || address != crate::panels::RELEASES
            && !["tarkov.dev", "fandom.com"]
                .iter()
                .any(|d| domain == *d || domain.ends_with(&format!(".{d}")))
    {
        return;
    }
    unsafe {
        let _ = ShellExecuteW(
            hwnd,
            w!("open"),
            PCWSTR(wide(url.as_str()).as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub(super) fn copy(hwnd: HWND, text: &str) -> Result<()> {
    unsafe {
        OpenClipboard(hwnd)?;
        let _close = Clipboard;
        let content = wide(text);
        let h = GlobalAlloc(GMEM_MOVEABLE, content.len() * 2)?;
        let ptr = GlobalLock(h);
        if ptr.is_null() {
            let _ = GlobalFree(h);
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(content.as_ptr(), ptr.cast(), content.len());
        let _ = GlobalUnlock(h);
        if let Err(e) =
            EmptyClipboard().and_then(|_| SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0)))
        {
            let _ = GlobalFree(h);
            return Err(e);
        }
        Ok(())
    }
}

pub(super) fn paste(hwnd: HWND) -> Result<String> {
    unsafe {
        OpenClipboard(hwnd)?;
        let _close = Clipboard;
        let h = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32)?.0);
        let len = (GlobalSize(h) / 2).min(8192);
        let ptr = GlobalLock(h).cast::<u16>();
        if ptr.is_null() {
            return Err(E_FAIL.into());
        }
        let chars = std::slice::from_raw_parts(ptr, len);
        let value =
            String::from_utf16_lossy(&chars[..chars.iter().position(|&n| n == 0).unwrap_or(len)]);
        let _ = GlobalUnlock(h);
        Ok(value)
    }
}
