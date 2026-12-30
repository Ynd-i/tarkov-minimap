#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    std::process::exit(tarkov_minimap::platform::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Tarkov Minimap needs Windows. Use cargo test for the portable checks.");
}
