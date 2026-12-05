//! How the system names and shows the app: on Windows a windowed program, with no console beside it (#347).

/// A release build is a windowed program, which Windows opens no console beside; a debug build keeps its console for
/// its output.
#[test]
fn a_release_build_is_a_windowed_program() {
    let main = include_str!("../src/main.rs");
    assert!(main.contains(r#"#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]"#));
}
