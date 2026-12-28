use std::fs;

use gpui_kit::component::ThemeMode;

use super::*;

fn container(base: &str, on: &str) -> String {
    format!(r#"(base: "{base}", component: (base: "{on}"), divider: "{on}", on: "{on}")"#)
}

fn component(base: &str) -> String {
    format!(r##"(base: "{base}", hover: "{base}", on: "#000000ff")"##)
}

/// One of COSMIC's themes, as the files look on a real install.
fn theme_files(dark: bool) -> ThemeFiles {
    let (bg, panel, raised, text) = if dark {
        ("#1b1b1bff", "#272727ff", "#303030ff", "#c4c4c4ff")
    } else {
        ("#e4e4e4ff", "#f0f0f0ff", "#fafafaff", "#2b2b2bff")
    };
    let palette = r##"(
            name: "cosmic-dark",
            accent_blue: "#94ebebff",
            accent_indigo: "#95c4fcff",
            accent_purple: "#e79cfeff",
            accent_orange: "#fff173ff",
            neutral_0: "#000000ff",
        )"##;
    ThemeFiles::from([
        ("background", container(bg, text)),
        ("primary", container(panel, text)),
        ("secondary", container(raised, text)),
        ("accent", component("#63d0dfff")),
        ("success", component("#acf7d2ff")),
        ("destructive", component("#fda1a0ff")),
        ("warning", component("#f7e062ff")),
        ("palette", palette.to_string()),
        (
            "corner_radii",
            "(radius_0: (0.0, 0.0, 0.0, 0.0), radius_s: (8.0, 8.0, 8.0, 8.0), \
                 radius_m: (16.0, 16.0, 16.0, 16.0))"
                .to_string(),
        ),
    ])
}

pub(crate) fn files(is_dark: bool) -> Files {
    Files {
        is_dark: Some(is_dark.to_string()),
        light: theme_files(false),
        dark: theme_files(true),
    }
}

#[test]
fn only_a_cosmic_session_counts() {
    assert!(names_cosmic("COSMIC"));
    assert!(names_cosmic("pop:COSMIC"));
    assert!(!names_cosmic("GNOME"));
    assert!(!names_cosmic("ubuntu:GNOME"));
    assert!(!names_cosmic(""));
}

#[test]
fn reads_both_themes_and_the_mode() {
    let found = themes(&files(false)).unwrap();
    assert!(!found.is_dark);
    assert_eq!(found.light.unwrap().mode, ThemeMode::Light);
    assert_eq!(found.dark.unwrap().mode, ThemeMode::Dark);
    assert!(themes(&files(true)).unwrap().is_dark);
}

#[test]
fn surfaces_are_cosmics_own() {
    let colors = palette(&theme_files(true), true).unwrap().colors();
    assert_eq!(colors["background"], "#1b1b1b");
    assert_eq!(colors["panel.background"], "#272727");
    assert_eq!(colors["popover.background"], "#303030");
    assert_eq!(colors["primary.background"], "#63d0df");
    assert_eq!(colors["danger.background"], "#fda1a0");
}

#[test]
fn corners_follow_the_desktop() {
    let square = palette(
        &ThemeFiles::from([
            (
                "corner_radii",
                "(radius_s: (2.0, 2.0, 2.0, 2.0), radius_m: (2.0, 2.0, 2.0, 2.0))".to_string(),
            ),
            ("background", theme_files(true)["background"].clone()),
            ("accent", theme_files(true)["accent"].clone()),
        ]),
        true,
    )
    .unwrap();
    assert_eq!((square.radius, square.radius_lg), (2, 2));
}

#[test]
fn colours_written_in_capitals_read_too() {
    let mut files = theme_files(true);
    files.insert("accent", component("#63D0DFFF"));
    let colors = palette(&files, true).unwrap().colors();
    assert_eq!(colors["primary.background"], "#63d0df");
}

#[test]
fn colours_written_as_channels_read_too() {
    let mut files = theme_files(true);
    files.insert(
        "accent",
        "(base: (red: 1.0, green: 0.5, blue: 0.0, alpha: 1.0))".to_string(),
    );
    let colors = palette(&files, true).unwrap().colors();
    assert_eq!(colors["primary.background"], "#ff8000");
}

#[test]
fn a_see_through_surface_is_flattened() {
    let mut files = theme_files(true);
    files.insert("primary", container("#ffffff80", "#c4c4c4ff"));
    let colors = palette(&files, true).unwrap().colors();
    assert_eq!(colors["panel.background"], "#8d8d8d");
}

#[test]
fn optional_fields_can_be_missing_or_broken() {
    let mut files = theme_files(true);
    files.remove("palette");
    files.insert("warning", "not ron at all".to_string());
    files.insert("corner_radii", "(radius_s: 4)".to_string());
    let palette = palette(&files, true).unwrap();
    assert_eq!((palette.radius, palette.radius_lg), (10, 14));
    assert!(palette.theme().is_some());
}

#[test]
fn no_background_or_accent_gives_no_theme() {
    for field in ["background", "accent"] {
        let mut files = theme_files(true);
        files.remove(field);
        assert!(palette(&files, true).is_none(), "{field}");
    }
    let nothing = Files {
        is_dark: None,
        light: ThemeFiles::new(),
        dark: ThemeFiles::new(),
    };
    assert!(themes(&nothing).is_none());
}

#[test]
fn frosted_glass_is_read_from_the_theme_showing() {
    let mut found = files(true);
    assert_eq!(themes(&found).unwrap().frost, None);
    found.dark.insert("frosted_windows", "true".to_string());
    found
        .dark
        .insert("transparent_background", component("#1B1B1BC2"));
    found.light.insert("frosted_windows", "false".to_string());
    found
        .light
        .insert("transparent_background", component("#D7D7D799"));
    assert_eq!(
        themes(&found).unwrap().frost,
        Some(Frost {
            on: true,
            opacity: Some(0xc2)
        })
    );
    found.is_dark = Some("false".to_string());
    assert_eq!(
        themes(&found).unwrap().frost,
        Some(Frost {
            on: false,
            opacity: Some(0x99)
        })
    );
}

#[test]
fn frosted_glass_without_an_opacity_still_counts() {
    let mut found = files(true);
    found.dark.insert("frosted_windows", "true".to_string());
    assert_eq!(
        themes(&found).unwrap().frost,
        Some(Frost {
            on: true,
            opacity: None
        })
    );
}

#[test]
fn a_missing_mode_means_dark() {
    let mut found = files(false);
    found.is_dark = None;
    assert!(themes(&found).unwrap().is_dark);
}

#[test]
fn the_session_mode_keeps_working_with_one_theme_left() {
    let mut found = files(true);
    found.light = ThemeFiles::new();
    let themes = themes(&found).unwrap();
    assert!(themes.light.is_none());
    assert!(themes.dark.is_some());
}

fn write(root: &Path, id: &str, version: &str, field: &str, text: &str) {
    let dir = root.join(id).join(version);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(field), text).unwrap();
}

#[test]
fn the_user_wins_over_the_system_field_by_field() {
    let dir = tempfile::tempdir().unwrap();
    let (user, system) = (dir.path().join("user"), dir.path().join("system"));
    write(&system, DARK_ID, "v2", "accent", "system accent");
    write(&system, DARK_ID, "v2", "background", "system background");
    write(&user, DARK_ID, "v2", "accent", "user accent");
    write(&user, MODE_ID, "v1", "is_dark", "false");

    let files = read_from(&[user, system]).unwrap();
    assert_eq!(files.dark["accent"], "user accent");
    assert_eq!(files.dark["background"], "system background");
    assert_eq!(files.is_dark.as_deref(), Some("false"));
    assert!(files.light.is_empty());
}

#[test]
fn the_newest_version_is_the_only_one_read() {
    let dir = tempfile::tempdir().unwrap();
    let (user, system) = (dir.path().join("user"), dir.path().join("system"));
    write(&user, DARK_ID, "v1", "accent", "old accent");
    write(&user, DARK_ID, "v1", "background", "old background");
    write(&system, DARK_ID, "v2", "accent", "new accent");

    let files = read_from(&[user, system]).unwrap();
    assert_eq!(files.dark["accent"], "new accent");
    assert!(!files.dark.contains_key("background"));
}

#[test]
fn no_files_means_no_theme() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_from(&[dir.path().to_path_buf()]).is_none());
}

#[test]
fn only_theme_files_wake_the_watcher() {
    let root = Path::new("/home/me/.config/cosmic");
    assert!(is_theme_path(&root.join(DARK_ID).join("v2/accent")));
    assert!(is_theme_path(&root.join(MODE_ID).join("v1/is_dark")));
    assert!(!is_theme_path(
        &root.join("com.system76.CosmicPanel/v1/size")
    ));
}
