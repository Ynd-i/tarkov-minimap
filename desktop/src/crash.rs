//! The released app has no console. Every panic leaves a line in crash.log, so
//! that a player has something to attach to an issue.
use crate::profile::atomic_write;
use chrono::{SecondsFormat, Utc};
use regex::{Captures, Regex};
use std::fs;
use std::io;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

const ENTRIES: usize = 50;
const LENGTH: usize = 400;

/// Write down every panic of this process from now on. Returns the file, which
/// only exists after the first one.
pub fn install(root: &Path) -> PathBuf {
    let file = root.join("crash.log");
    let log = file.clone();
    let folders = folders(root);
    let turn = Mutex::new(());
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        previous(info);
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("no message");
        let place = info.location().map_or_else(String::new, |l| l.to_string());
        let entry = format!(
            "{} {} [{}] {}: {}",
            Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            env!("CARGO_PKG_VERSION"),
            thread::current().name().unwrap_or("unnamed"),
            folders.replace_all(&place, "~"),
            public(message, &folders)
        );
        // Two threads can fail at the same time.
        let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = append(&log, &entry);
    }));
    file
}

/// Start a thread whose name shows up in crash.log.
pub fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .expect("Could not start a thread")
}

fn append(file: &Path, entry: &str) -> io::Result<()> {
    let old = fs::read(file).unwrap_or_default();
    let old = String::from_utf8_lossy(&old);
    let mut lines = old.lines().collect::<Vec<_>>();
    lines.push(entry);
    lines.drain(..lines.len().saturating_sub(ENTRIES));
    atomic_write(file, (lines.join("\n") + "\n").as_bytes())
}

/// Finds the player's own folders. A path can have its backslashes doubled.
fn folders(root: &Path) -> Regex {
    let root = root
        .to_string_lossy()
        .split(['/', '\\'])
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"[\\/]+");
    Regex::new(&format!(r#"(?i)[a-z]:[\\/]+Users[\\/]+[^\\/:"`]+|{root}"#)).unwrap()
}

/// One line that says what failed, without anything about the player.
fn public(message: &str, folders: &Regex) -> String {
    // Quoted text is data, such as a line of the game's logs. Rust puts the text
    // that it could not cut at the end, and it can have quotes of its own.
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)(`(?:None|Some|Ok|Err|left [!=]= right|\w+::\w+\(\))`)|`.*|"(?:[^"\\]|\\.)*"?"#,
        )
        .unwrap()
    });
    // Account ids, tokens and invitation codes.
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w-]{12,}").unwrap());

    let text = QUOTED.replace_all(message, |m: &Captures| {
        m.get(1).map_or("…", |code| code.as_str()).to_owned()
    });
    let text = folders.replace_all(&text, "~");
    let text = WORD.replace_all(&text, |m: &Captures| {
        let secret = m[0].contains(|c: char| c.is_ascii_digit())
            || !m[0].contains(|c: char| c.is_ascii_lowercase());
        if secret { "…" } else { &m[0] }.to_owned()
    });
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(LENGTH).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_says_what_failed_and_nothing_about_the_player() {
        let folders = folders(Path::new(r"D:\Maps (bob)\Tarkov Minimap"));
        for (message, expected) in [
            (
                "called `Option::unwrap()` on a `None` value",
                "called `Option::unwrap()` on a `None` value",
            ),
            (
                "assertion `left == right` failed\n  left: 3\n right: 4",
                "assertion `left == right` failed left: 3 right: 4",
            ),
            (
                "index out of bounds: the len is 3 but the index is 7",
                "index out of bounds: the len is 3 but the index is 7",
            ),
            // The user's folder, in either notation and with a short name.
            (
                r"Cannot read C:\Users\Bob Smith\AppData\Roaming\Tarkov Minimap\quests.json: gone",
                r"Cannot read ~\AppData\Roaming\Tarkov Minimap\quests.json: gone",
            ),
            (r"c:\\users\\BOBSMI~1\\x.json", r"~\\x.json"),
            (
                r"Cannot open 'C:\Users\Pat O'Hara\x.json'",
                r"Cannot open '~\x.json'",
            ),
            // A profile somewhere else.
            (r"d:\maps (bob)\tarkov minimap\x.json", r"~\x.json"),
            (r"D:\\Maps (bob)\\Tarkov Minimap\\x.json", r"~\\x.json"),
            // Text that Rust quotes, here with quotes inside.
            (
                "byte index 9 is not a char boundary; it is inside 'é' (bytes 8..10) of \
                 `2027-01-01|`Bob`|token`[...]",
                "byte index 9 is not a char boundary; it is inside 'é' (bytes 8..10) of …",
            ),
            (
                r#"called `Result::unwrap()` on an `Err` value: Error { name: "Bob \"B\"", code: 5 }"#,
                "called `Result::unwrap()` on an `Err` value: Error { name: …, code: 5 }",
            ),
            (
                r#"Error { code: HRESULT(0x887A0005), message: "The GPU device was suspended." }"#,
                "Error { code: HRESULT(0x887A0005), message: … }",
            ),
            // An account id, an invitation and a token.
            ("profile 5c0647fdd443bc2504c2d371 twice", "profile … twice"),
            ("no group ABCD-EFGH-JKMN", "no group …"),
            ("bad ABCDEFGHJKMN", "bad …"),
            (
                "Bearer eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkw",
                "Bearer ….…",
            ),
        ] {
            assert_eq!(public(message, &folders), expected);
        }
        assert_eq!(public(&"é ".repeat(999), &folders).chars().count(), LENGTH);
    }

    #[test]
    fn old_entries_make_room_for_new_ones() {
        let root = std::env::temp_dir().join(format!("mm-crash-size-{}", std::process::id()));
        let file = root.join("crash.log");
        // The profile folder may not exist yet.
        for i in 0..ENTRIES + 5 {
            append(&file, &format!("entry {i}")).unwrap();
        }
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), ENTRIES);
        assert!(text.starts_with("entry 5\n") && text.ends_with("entry 54\n"));
        // Whatever else is in the file, the next crash is written down.
        fs::write(&file, b"\xff\xfe broken").unwrap();
        append(&file, "next").unwrap();
        assert!(fs::read_to_string(&file).unwrap().ends_with("\nnext\n"));
        fs::remove_dir_all(root).unwrap();
    }
}
