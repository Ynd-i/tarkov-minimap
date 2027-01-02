use super::{looks_like_panel, match_panel, parse_panel};
use serde_json::{json, Value};

mod matching;
mod parsing;

fn ground_zero() -> Value {
    json!([
        {"id":"stairs", "name":"Nakatani Basement Stairs", "faction":"shared"},
        {"id":"scav", "name":"Scav Checkpoint (Co-op)", "faction":"shared"},
        {"id":"office", "name":"Tartowers Sales Office", "faction":"pmc"},
        {"id":"pine", "name":"Pinewood Basement (Co-Op)", "faction":"shared"},
        {"id":"mira", "key":"Sniper_exit", "name":"Mira Ave", "faction":"pmc"},
        {"id":"un", "name":"UN Roadblock South", "faction":"pmc"},
        {"id":"emer", "name":"Emercom Checkpoint", "faction":"shared"},
        {"id":"bunker", "name":"Scav Bunker", "faction":"scav"},
        {"id":"car", "key":"Sandbox_VExit", "name":"Police Cordon V-Ex", "faction":"pmc"}
    ])
}

fn streets() -> Value {
    json!([{"id":"1","name":"Transit to Streets of Tarkov"}])
}

#[cfg(windows)]
#[test]
#[ignore = "Use tests/New-ExitPanel.ps1 to draw the synthetic screenshots on Windows"]
fn windows_reads_exit_fixtures() {
    use super::read_panel;
    use std::{env, path::PathBuf, time::Instant};

    let dir =
        PathBuf::from(env::var_os("TARKOV_OCR_FIXTURES").expect("See tests/New-ExitPanel.ps1"));
    assert!(read_panel(&dir.join("nothing.png"))
        .unwrap_err()
        .starts_with("cannot open the picture"));
    assert!(read_panel(&dir.join("broken.png"))
        .unwrap_err()
        .starts_with("not a picture"));
    assert_eq!(
        read_panel(std::path::Path::new("")).unwrap_err(),
        "no picture named"
    );
    // Re-read the same panel after its worker exits. WinRT must remain
    // available on subsequent threads, including after failed file reads.
    for (width, height) in [(3840, 2160), (2560, 1440), (1920, 1080), (1920, 1080)] {
        let start = Instant::now();
        let file = dir.join(format!("list-{height}.png"));
        let lines = std::thread::spawn(move || read_panel(&file))
            .join()
            .unwrap()
            .unwrap();
        for line in lines.as_array().unwrap() {
            assert!(line["text"].is_string());
            assert!(line["words"].as_array().is_some_and(|v| !v.is_empty()));
            for item in std::iter::once(line).chain(line["words"].as_array().unwrap()) {
                assert!(item["x"].as_i64().unwrap() >= width / 2 - 2);
                assert!(item["y"].as_f64().unwrap() <= height as f64 * 0.62 + 2.0);
                assert!(item["w"].is_number() && item["h"].is_number());
            }
        }
        assert!(looks_like_panel(&lines), "{height}p: {lines}");
        let parsed = parse_panel(&lines);
        let matched = match_panel(&parsed["rows"], &ground_zero(), &streets(), "");
        let exits = matched["exits"].as_array().unwrap();
        for e in exits {
            let index = e["n"].as_u64().unwrap() as usize - 1;
            assert_eq!(
                e["id"],
                ["car", "emer", "stairs", "mira"][index],
                "{height}p: {parsed}"
            );
            assert_eq!(e["uncertain"] == true, e["id"] == "emer", "{height}p");
        }
        for t in matched["transits"].as_array().unwrap() {
            assert_eq!(t["n"], 1);
            assert_eq!(t["id"], "1");
        }
        assert!(exits.len() >= 3, "{height}p: {parsed}");
        println!("{width}x{height} in {:?} {matched}", start.elapsed());
    }
}
