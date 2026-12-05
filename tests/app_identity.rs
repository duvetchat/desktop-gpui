//! How the system names and shows the app: its window titled Duvet (#349), and on Windows a windowed program, with no
//! console beside it (#347), whose exe carries the app's icon (#348).

/// The window is titled Duvet, as the source's is: the name the system shows it by (#349).
#[test]
fn the_window_is_titled_duvet() {
    let main = include_str!("../src/main.rs");
    assert!(main.contains(r#"titlebar: Some(TitlebarOptions { title: Some("Duvet".into()), ..Default::default() }),"#));
}

/// A release build is a windowed program, which Windows opens no console beside; a debug build keeps its console for
/// its output.
#[test]
fn a_release_build_is_a_windowed_program() {
    let main = include_str!("../src/main.rs");
    assert!(main.contains(r#"#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]"#));
}

/// The exe carries the app's icon, its six pictures as icon resource 1, which Explorer shows and GPUI gives the
/// windows: the taskbar, Alt+Tab (#348).
#[cfg(windows)]
#[test]
fn the_exe_carries_the_apps_icon() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_duvet-desktop")).unwrap();
    assert_eq!(resource_ids(&exe, 14), [1], "RT_GROUP_ICON");
    assert_eq!(resource_ids(&exe, 3).len(), 6, "RT_ICON");
}

/// A little-endian number of `bytes` bytes at `at`.
#[cfg(windows)]
fn read(exe: &[u8], at: usize, bytes: usize) -> usize {
    exe[at..at + bytes].iter().rev().fold(0, |n, &b| n << 8 | b as usize)
}

/// The IDs of the exe's resources of a type: the second level of its resource directory, read from the file.
#[cfg(windows)]
fn resource_ids(exe: &[u8], kind: usize) -> Vec<usize> {
    let pe = read(exe, 0x3c, 4);
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0", "a PE image");
    let optional = pe + 24;
    assert_eq!(read(exe, optional, 2), 0x20b, "a 64-bit image");
    // The resource table: the third of PE32+'s data directories, at an address within one of the sections.
    let address = read(exe, optional + 128, 4);
    let sections = optional + read(exe, pe + 20, 2);
    let table = (0..read(exe, pe + 6, 2))
        .map(|i| sections + 40 * i)
        .find_map(|s| {
            let (at, size, file) = (read(exe, s + 12, 4), read(exe, s + 16, 4), read(exe, s + 20, 4));
            (at..at + size).contains(&address).then(|| file + address - at)
        })
        .expect("a section with the resources");
    // A directory's entries by ID, after its named ones: each ID, and where its subdirectory is from the table's start.
    let entries = |dir: usize| {
        let named = read(exe, dir + 12, 2);
        (named..named + read(exe, dir + 14, 2)).map(move |i| (read(exe, dir + 16 + 8 * i, 4), read(exe, dir + 20 + 8 * i, 4) & 0x7fff_ffff))
    };
    entries(table).filter(|&(id, _)| id == kind).flat_map(|(_, sub)| entries(table + sub)).map(|(id, _)| id).collect()
}
