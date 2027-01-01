//! A panic hook belongs to the whole process, so it has a test program of its own.
use std::{env, fs, process};
use tarkov_minimap::crash;

#[test]
fn every_panic_leaves_one_line_that_tells_where_it_happened() {
    let root = env::temp_dir().join(format!("mm-crash-hook-{}", process::id()));
    let log = crash::install(&root);
    assert!(!root.exists());

    let file = root.join("mapdata").join("plan.json");
    let broken = (0..8).map(|i| {
        let file = file.clone();
        crash::spawn(&format!("job {i}"), move || {
            panic!("Cannot read {}", file.display())
        })
    });
    for job in broken.collect::<Vec<_>>() {
        assert!(job.join().is_err());
    }

    let text = fs::read_to_string(&log).unwrap();
    assert_eq!(text.lines().count(), 8, "{text}");
    for i in 0..8 {
        let name = format!("[job {i}]");
        let line = text.lines().find(|l| l.contains(&name)).unwrap();
        assert!(line.contains(env!("CARGO_PKG_VERSION")), "{line}");
        assert!(line.contains("crash_log.rs:"), "{line}");
        assert!(line.contains("Cannot read ~"), "{line}");
        assert!(line.ends_with("plan.json"), "{line}");
    }
    assert!(!text.contains(root.to_str().unwrap()), "{text}");
    fs::remove_dir_all(root).unwrap();
}
