//! How the system names and shows the app: its window titled Duvet (#349), and on Windows a windowed program, with no
//! console beside it (#347), whose exe carries the app's icon (#348) and version information naming it Duvet (#350); on
//! macOS, its icon in Liquid Glass (#527).

/// The window is titled Duvet, as the source's is: the name the system shows it by (#349). Through the window, as
/// GPUI gives Wayland and macOS no title from the window's options.
#[test]
fn the_window_is_titled_duvet() {
    let main = include_str!("../src/main.rs");
    assert!(main.contains(r#"window.set_window_title("Duvet");"#));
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

/// The exe's version information names it Duvet, which Task Manager shows it as, with the port's version (#350).
#[cfg(windows)]
#[test]
fn the_exe_names_itself_duvet() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_duvet-desktop")).unwrap();
    assert_eq!(resource_ids(&exe, 16), [1], "RT_VERSION");
    let resources = &exe[resource_table(&exe)..];
    assert_eq!(version_string(resources, "FileDescription"), "Duvet");
    assert_eq!(version_string(resources, "ProductName"), "Duvet");
    assert_eq!(version_string(resources, "FileVersion"), env!("CARGO_PKG_VERSION"));
}

/// macOS's icon in Liquid Glass (#527) draws the logo: its layers, from the back to the front, are the shapes of
/// assets/brand/icon.svg as written there. What's compiled of it, CI checks in the download.
#[test]
fn the_macos_icon_draws_the_logo() {
    // Each one's ghost is in its one `translate(0 -5)` group.
    let drawing = |svg: &str| {
        let ghost = svg.split_once(r#"<g transform="translate(0 -5)">"#).expect("the ghost").1.rsplit_once("</g>").expect("its end").0;
        ghost.lines().map(str::trim).collect::<String>()
    };
    let layers = [
        include_str!("../resources/macos/AppIcon.icon/Assets/ground.svg"),
        include_str!("../resources/macos/AppIcon.icon/Assets/shadow.svg"),
        include_str!("../resources/macos/AppIcon.icon/Assets/side.svg"),
        include_str!("../resources/macos/AppIcon.icon/Assets/face.svg"),
        include_str!("../resources/macos/AppIcon.icon/Assets/eyes.svg"),
    ];
    assert_eq!(layers.map(drawing).concat(), drawing(include_str!("../assets/brand/icon.svg")));
}

/// A little-endian number of `bytes` bytes at `at`.
#[cfg(windows)]
fn read(exe: &[u8], at: usize, bytes: usize) -> usize {
    exe[at..at + bytes].iter().rev().fold(0, |n, &b| n << 8 | b as usize)
}

/// Where the exe's resource table is in the file: the third of PE32+'s data directories, within one of its sections.
#[cfg(windows)]
fn resource_table(exe: &[u8]) -> usize {
    let pe = read(exe, 0x3c, 4);
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0", "a PE image");
    let optional = pe + 24;
    assert_eq!(read(exe, optional, 2), 0x20b, "a 64-bit image");
    let address = read(exe, optional + 128, 4);
    let sections = optional + read(exe, pe + 20, 2);
    (0..read(exe, pe + 6, 2))
        .map(|i| sections + 40 * i)
        .find_map(|s| {
            let (at, size, file) = (read(exe, s + 12, 4), read(exe, s + 16, 4), read(exe, s + 20, 4));
            (at..at + size).contains(&address).then(|| file + address - at)
        })
        .expect("a section with the resources")
}

/// A string of the version information among the resources: the UTF-16 text after its key, past the key's padding.
#[cfg(windows)]
fn version_string(resources: &[u8], key: &str) -> String {
    let key: Vec<u8> = key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let at = resources.windows(key.len()).position(|w| w == key).expect("the key") + key.len();
    let text: Vec<u16> = resources[at..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).skip_while(|&u| u == 0).take_while(|&u| u != 0).collect();
    String::from_utf16(&text).unwrap()
}

/// The IDs of the exe's resources of a type: the second level of its resource directory, read from the file.
#[cfg(windows)]
fn resource_ids(exe: &[u8], kind: usize) -> Vec<usize> {
    let table = resource_table(exe);
    // A directory's entries by ID, after its named ones: each ID, and where its subdirectory is from the table's start.
    let entries = |dir: usize| {
        let named = read(exe, dir + 12, 2);
        (named..named + read(exe, dir + 14, 2)).map(move |i| (read(exe, dir + 16 + 8 * i, 4), read(exe, dir + 20 + 8 * i, 4) & 0x7fff_ffff))
    };
    entries(table).filter(|&(id, _)| id == kind).flat_map(|(_, sub)| entries(table + sub)).map(|(id, _)| id).collect()
}
