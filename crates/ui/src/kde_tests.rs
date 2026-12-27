use std::fs;

use gpui_kit::component::ThemeMode;

use super::*;

/// A dark colour scheme, as `kdeglobals` holds it once one was applied.
pub(crate) const DARK: &str = "\
[ColorEffects:Disabled]
Color=56,56,56

[Colors:Button]
BackgroundNormal=41,44,48
ForegroundNormal=252,252,252

[Colors:Header]
BackgroundNormal=46,50,54

[Colors:Header][Inactive]
BackgroundNormal=32,35,38

[Colors:Selection]
BackgroundNormal=61,174,233
ForegroundNormal=252,252,252

[Colors:View]
BackgroundAlternate=29,31,34
BackgroundNormal=20,22,24
DecorationFocus=61,174,233
ForegroundActive=61,174,233
ForegroundInactive=161,169,177
ForegroundLink=29,153,243
ForegroundNegative=218,68,83
ForegroundNeutral=246,116,0
ForegroundNormal=252,252,252
ForegroundPositive=39,174,96
ForegroundVisited=155,89,182

[Colors:Window]
BackgroundNormal=32,35,38
ForegroundNormal=252,252,252

[General]
ColorScheme=BreezeDark

[KDE]
LookAndFeelPackage=org.kde.breezedark.desktop
";

/// A light colour scheme, as its file in `color-schemes` looks.
pub(crate) const LIGHT: &str = "\
[Colors:Button]
BackgroundNormal=252,252,252

[Colors:Selection]
BackgroundNormal=61,174,233

[Colors:View]
BackgroundNormal=252,252,252
DecorationFocus=61,174,233
ForegroundInactive=112,125,138
ForegroundLink=41,128,185
ForegroundNegative=218,68,83
ForegroundNeutral=246,116,0
ForegroundNormal=35,38,41
ForegroundPositive=39,174,96
ForegroundVisited=155,89,182

[Colors:Window]
BackgroundNormal=239,240,241
ForegroundNormal=35,38,41

[General]
Name=Breeze Light
";

pub(crate) fn files(globals: &str) -> Files {
    Files {
        globals: vec![globals.to_string()],
        scheme: None,
    }
}

fn generated(texts: &[&str]) -> serde_json::Map<String, serde_json::Value> {
    let configs: Vec<Config> = texts.iter().map(|text| parse_config(text)).collect();
    palette(&configs).unwrap().colors()
}

#[test]
fn only_a_plasma_session_counts() {
    assert!(names_kde("KDE"));
    assert!(names_kde("Bazzite:KDE"));
    assert!(!names_kde("GNOME"));
    assert!(!names_kde("ubuntu:GNOME"));
    assert!(!names_kde("gamescope"));
    assert!(!names_kde(""));
}

#[test]
fn surfaces_are_the_schemes_own() {
    let colors = generated(&[DARK]);
    assert_eq!(colors["background"], "#141618");
    assert_eq!(colors["sidebar.background"], "#202326");
    assert_eq!(colors["panel.background"], "#202326");
    assert_eq!(colors["popover.background"], "#292c30");
    assert_eq!(colors["primary.background"], "#3daee9");
    assert_eq!(colors["danger.background"], "#da4453");
    assert_eq!(colors["success.background"], "#27ae60");
}

#[test]
fn the_scheme_decides_the_mode() {
    let mode = |text: &str| themes(&files(text)).unwrap().is_dark;
    assert!(mode(DARK));
    assert!(!mode(LIGHT));
    let theme = themes(&files(LIGHT)).unwrap().light.unwrap();
    assert_eq!(theme.mode, ThemeMode::Light);
}

#[test]
fn the_accent_the_user_picked_wins() {
    let picked = format!("{DARK}\n[General]\nAccentColor=200,30,100\n");
    assert_eq!(generated(&[&picked])["primary.background"], "#c81e64");
}

#[test]
fn the_accent_is_the_focus_colour_not_the_darkened_selection() {
    let text = DARK
        .replace(
            "[Colors:Selection]\nBackgroundNormal=61,174,233",
            "[Colors:Selection]\nBackgroundNormal=184,6,78",
        )
        .replace("DecorationFocus=61,174,233", "DecorationFocus=255,0,102");
    assert_eq!(generated(&[&text])["primary.background"], "#ff0066");
}

#[test]
fn the_selection_stands_in_for_a_missing_focus_colour() {
    let text = DARK.replace("DecorationFocus=61,174,233", "DecorationFocus=none");
    let text = text.replace(
        "[Colors:Selection]\nBackgroundNormal=61,174,233",
        "[Colors:Selection]\nBackgroundNormal=1,2,3",
    );
    assert_eq!(generated(&[&text])["primary.background"], "#010203");
}

#[test]
fn the_window_stands_in_for_a_missing_view() {
    let text = DARK.replace("[Colors:View]", "[Colors:Elsewhere]");
    assert_eq!(generated(&[&text])["background"], "#202326");
}

#[test]
fn kdeglobals_wins_over_the_scheme_key_by_key() {
    let globals = "[Colors:View]\nBackgroundNormal=1,2,3\n";
    let colors = generated(&[globals, LIGHT]);
    assert_eq!(colors["background"], "#010203");
    assert_eq!(colors["panel.background"], "#eff0f1");
    assert_eq!(colors["danger.background"], "#da4453");
}

#[test]
fn a_broken_colour_falls_through_to_the_next_file() {
    let globals = "[Colors:View]\nBackgroundNormal=not a colour\n";
    assert_eq!(generated(&[globals, LIGHT])["background"], "#fcfcfc");
}

#[test]
fn a_nested_group_stays_out_of_the_one_around_it() {
    let text = format!("{DARK}\n[Colors:View][Inactive]\nBackgroundNormal=9,9,9\n");
    assert_eq!(generated(&[&text])["background"], "#141618");
}

#[test]
fn flags_comments_and_line_ends_are_understood() {
    let config = parse_config(
        "# a comment\r\n\
         stray=1\r\n\
         [Colors:View][$i]\r\n\
         BackgroundNormal[$e] = 1,2,3\r\n\
         \r\n\
         not a key\r\n\
         [broken\r\n\
         BackgroundNormal=4,5,6\r\n",
    );
    assert_eq!(
        parse_color(&config["Colors:View"]["BackgroundNormal"]),
        parse_color("1,2,3")
    );
    assert_eq!(config.len(), 1);
}

#[test]
fn colours_are_read_as_kconfig_writes_them() {
    assert_eq!(parse_color("61,174,233"), Some(rgb(0x3daee9)));
    assert_eq!(parse_color("61, 174, 233"), Some(rgb(0x3daee9)));
    assert_eq!(parse_color("61,174,233,128"), Some(rgb(0x3daee9)));
    assert_eq!(parse_color("#3daee9"), Some(rgb(0x3daee9)));
    for broken in ["", "61,174", "1,2,3,4,5", "256,0,0", "#3dae", "#gggggg"] {
        assert_eq!(parse_color(broken), None, "{broken}");
    }
}

#[test]
fn no_background_text_or_accent_gives_no_theme() {
    let without = |key: &str| {
        let kept: Vec<&str> = DARK.lines().filter(|l| !l.starts_with(key)).collect();
        kept.join("\n")
    };
    for key in ["BackgroundNormal", "ForegroundNormal"] {
        assert!(themes(&files(&without(key))).is_none(), "{key}");
    }
    let text = without("DecorationFocus").replace("[Colors:Selection]", "[Colors:Elsewhere]");
    assert!(themes(&files(&text)).is_none());
    assert!(themes(&files("")).is_none());
}

#[test]
fn optional_colours_can_be_missing() {
    let palette = palette(&[parse_config(
        "[Colors:View]\n\
         BackgroundNormal=20,22,24\n\
         ForegroundNormal=252,252,252\n\
         [Colors:Selection]\n\
         BackgroundNormal=61,174,233\n",
    )])
    .unwrap();
    assert_eq!(palette.red, rgb(0xda4453));
    assert!(palette.theme().is_some());
}

#[test]
fn dim_scheme_text_is_held_readable() {
    use gpui_kit::component::try_parse_color;

    use crate::style::{TEXT_CONTRAST, contrast};

    let dim = LIGHT.replace(
        "ForegroundInactive=112,125,138",
        "ForegroundInactive=210,210,210",
    );
    let colors = generated(&[&dim]);
    let color = |key: &str| try_parse_color(colors[key].as_str().unwrap()).unwrap();
    for surface in ["background", "panel.background", "popover.background"] {
        let ratio = contrast(color("muted.foreground"), color(surface));
        assert!(ratio >= TEXT_CONTRAST - 0.01, "{surface}: {ratio}");
    }
}

#[test]
fn charts_tell_orange_from_the_neutral_colour() {
    let colors = generated(&[DARK]);
    assert_ne!(colors["chart.2"], colors["chart.4"]);
}

fn write(dir: &Path, relative: &str, text: &str) {
    let path = dir.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn the_scheme_named_in_kdeglobals_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let (user, data) = (dir.path().join("config"), dir.path().join("data"));
    write(&user, GLOBALS, "[General]\nColorScheme=Mine\n");
    write(&data, "color-schemes/Mine.colors", DARK);
    write(&data, "color-schemes/BreezeLight.colors", LIGHT);

    let files = read_from(&[user], &[data]).unwrap();
    assert_eq!(files.scheme.as_deref(), Some(DARK));
}

#[test]
fn the_first_folder_naming_a_scheme_wins() {
    let dir = tempfile::tempdir().unwrap();
    let (user, defaults) = (dir.path().join("config"), dir.path().join("defaults"));
    let data = dir.path().join("data");
    write(&user, GLOBALS, "[KDE]\nSingleClick=false\n");
    write(&defaults, GLOBALS, "[General]\nColorScheme=Mine\n");
    write(&data, "color-schemes/Mine.colors", DARK);

    let files = read_from(&[user, defaults], &[data]).unwrap();
    assert_eq!(files.globals.len(), 2);
    assert_eq!(files.scheme.as_deref(), Some(DARK));
}

#[test]
fn a_scheme_in_the_users_data_wins_over_the_systems() {
    let dir = tempfile::tempdir().unwrap();
    let (user, system) = (dir.path().join("user"), dir.path().join("system"));
    write(&user, "color-schemes/BreezeLight.colors", DARK);
    write(&system, "color-schemes/BreezeLight.colors", LIGHT);

    let files = read_from(&[], &[user, system]).unwrap();
    assert_eq!(files.scheme.as_deref(), Some(DARK));
}

#[test]
fn a_desktop_that_names_no_scheme_shows_breeze_light() {
    let dir = tempfile::tempdir().unwrap();
    let (user, data) = (dir.path().join("config"), dir.path().join("data"));
    write(&user, GLOBALS, "[KDE]\nSingleClick=false\n");
    write(&data, "color-schemes/BreezeLight.colors", LIGHT);

    let found = themes(&read_from(&[user], &[data]).unwrap()).unwrap();
    assert!(!found.is_dark);
}

#[test]
fn a_scheme_name_cannot_leave_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (user, data) = (dir.path().join("config"), dir.path().join("data"));
    write(&user, GLOBALS, "[General]\nColorScheme=../secret\n");
    write(&data, "secret.colors", DARK);
    fs::create_dir_all(data.join("color-schemes")).unwrap();

    let files = read_from(&[user], &[data]).unwrap();
    assert_eq!(files.scheme, None);
}

#[test]
fn no_files_means_no_theme() {
    let dir = tempfile::tempdir().unwrap();
    let empty = [dir.path().to_path_buf()];
    assert!(read_from(&empty, &empty).is_none());
}

#[test]
fn only_kdeglobals_wakes_the_watcher() {
    let root = Path::new("/home/me/.config");
    assert!(is_globals(&root.join(GLOBALS)));
    assert!(is_globals(&root.join("kdedefaults").join(GLOBALS)));
    assert!(!is_globals(&root.join("kdeglobals.lock")));
    assert!(!is_globals(&root.join("dolphinrc")));
}
