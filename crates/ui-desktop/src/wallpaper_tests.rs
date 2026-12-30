use gpui_kit::Hsla;
use gpui_kit::component::{ThemeMode, try_parse_color};

use super::*;
use irori_ui_kit::style::{TEXT_CONTRAST, contrast};

/// pywal 3's `colors.json` for a dark wallpaper.
pub(crate) const PYWAL_DARK: &str = r##"{
    "wallpaper": "/home/user/Pictures/forest.jpg",
    "alpha": "100",
    "special": {
        "background": "#0f1418",
        "foreground": "#c3c5c6",
        "cursor": "#c3c5c6"
    },
    "colors": {
        "color0": "#0f1418", "color1": "#4E6B57", "color2": "#5C7A61",
        "color3": "#6B8B6A", "color4": "#5E7F8C", "color5": "#7A8E92",
        "color6": "#8BA19B", "color7": "#c3c5c6", "color8": "#5f6a72",
        "color9": "#4E6B57", "color10": "#5C7A61", "color11": "#6B8B6A",
        "color12": "#5E7F8C", "color13": "#7A8E92", "color14": "#8BA19B",
        "color15": "#e7e8e8"
    }
}"##;

/// The same with `wal -l`, a light background.
const PYWAL_LIGHT: &str = r##"{
    "special": {"background": "#eeeae6", "foreground": "#272522", "cursor": "#272522"},
    "colors": {
        "color0": "#eeeae6", "color1": "#9A6B4E", "color4": "#6F7E8C",
        "color7": "#272522", "color8": "#a6a39f", "color15": "#272522"
    }
}"##;

/// `matugen image … --json hex` from matugen 3 and later.
const MATUGEN_NEW: &str = r##"{
    "image": "/home/user/Pictures/forest.jpg",
    "mode": "dark",
    "is_dark_mode": true,
    "scheme": "scheme-tonal-spot",
    "colors": {
        "primary": {"dark": {"color": "#a6d0b4"}, "light": {"color": "#3d6750"}, "default": {"color": "#a6d0b4"}},
        "on_primary": {"dark": {"color": "#0e3724"}, "light": {"color": "#ffffff"}, "default": {"color": "#0e3724"}},
        "secondary": {"dark": {"color": "#b5ccbb"}, "light": {"color": "#4e6355"}, "default": {"color": "#b5ccbb"}},
        "tertiary": {"dark": {"color": "#a4cddd"}, "light": {"color": "#3c6472"}, "default": {"color": "#a4cddd"}},
        "error": {"dark": {"color": "#ffb4ab"}, "light": {"color": "#ba1a1a"}, "default": {"color": "#ffb4ab"}},
        "surface": {"dark": {"color": "#0f1511"}, "light": {"color": "#f6fbf5"}, "default": {"color": "#0f1511"}},
        "on_surface": {"dark": {"color": "#dfe4dd"}, "light": {"color": "#171d19"}, "default": {"color": "#dfe4dd"}},
        "on_surface_variant": {"dark": {"color": "#c0c9c1"}, "light": {"color": "#404943"}, "default": {"color": "#c0c9c1"}},
        "surface_container_low": {"dark": {"color": "#171d19"}, "light": {"color": "#f0f5ef"}, "default": {"color": "#171d19"}},
        "surface_container": {"dark": {"color": "#1b211d"}, "light": {"color": "#eaefe9"}, "default": {"color": "#1b211d"}},
        "surface_container_high": {"dark": {"color": "#262b27"}, "light": {"color": "#e4eae4"}, "default": {"color": "#262b27"}},
        "surface_container_highest": {"dark": {"color": "#303632"}, "light": {"color": "#dfe4de"}, "default": {"color": "#303632"}}
    },
    "palettes": {"primary": {"0": {"color": "#000000"}}}
}"##;

/// The same from matugen 2, mode first and plain strings.
const MATUGEN_OLD: &str = r##"{
    "colors": {
        "dark": {
            "primary": "#a6d0b4", "surface": "#0f1511", "on_surface": "#dfe4dd",
            "on_surface_variant": "#c0c9c1", "surface_container": "#1b211d",
            "error": "#ffb4ab"
        },
        "light": {
            "primary": "#3d6750", "surface": "#f6fbf5", "on_surface": "#171d19",
            "on_surface_variant": "#404943", "surface_container": "#eaefe9",
            "error": "#ba1a1a"
        }
    }
}"##;

/// What the template in `docs/PLATFORMS.md` renders.
pub(crate) const MATUGEN_TEMPLATE: &str = r##"{
    "mode": "light",
    "primary": "#3d6750",
    "secondary": "#4e6355",
    "tertiary": "#3c6472",
    "error": "#ba1a1a",
    "surface": "#f6fbf5",
    "on_surface": "#171d19",
    "on_surface_variant": "#404943",
    "surface_container_low": "#f0f5ef",
    "surface_container": "#eaefe9",
    "surface_container_high": "#e4eae4",
    "surface_container_highest": "#dfe4de"
}"##;

type Map = serde_json::Map<String, serde_json::Value>;

fn color(colors: &Map, key: &str) -> Hsla {
    try_parse_color(colors[key].as_str().unwrap()).unwrap()
}

fn hex(colors: &Map, key: &str) -> String {
    colors[key].as_str().unwrap().to_string()
}

fn every_palette(text: &str) -> Vec<&'static str> {
    let colors = parse(text).unwrap();
    [colors.dark.map(|p| p.name), colors.light.map(|p| p.name)]
        .into_iter()
        .flatten()
        .collect()
}

#[test]
fn reads_pywals_colors() {
    let colors = parse(PYWAL_DARK).unwrap();
    assert!(colors.light.is_none());
    let dark = colors.dark.as_ref().unwrap().colors();
    assert_eq!(hex(&dark, "background"), "#0f1418");
    assert_eq!(hex(&dark, "primary.background"), "#5e7f8c");
    let themes = colors.themes().unwrap();
    assert!(themes.is_dark);
    assert_eq!(themes.dark.unwrap().mode, ThemeMode::Dark);

    let light = parse(PYWAL_LIGHT).unwrap();
    assert!(light.dark.is_none());
    let themes = light.themes().unwrap();
    assert!(!themes.is_dark);
    assert_eq!(themes.light.unwrap().mode, ThemeMode::Light);
}

#[test]
fn pywals_hues_never_stand_for_danger() {
    let colors = parse(PYWAL_DARK).unwrap().dark.unwrap().colors();
    // color1 is a green here, from the wallpaper.
    assert_ne!(hex(&colors, "danger.background"), "#4e6b57");
}

#[test]
fn reads_matugens_json_old_and_new() {
    for text in [MATUGEN_NEW, MATUGEN_OLD] {
        let colors = parse(text).unwrap();
        assert!(colors.is_dark);
        let dark = colors.dark.as_ref().unwrap().colors();
        let light = colors.light.as_ref().unwrap().colors();
        assert_eq!(hex(&dark, "background"), "#0f1511");
        assert_eq!(hex(&dark, "primary.background"), "#a6d0b4");
        assert_eq!(hex(&dark, "panel.background"), "#1b211d");
        assert_eq!(hex(&light, "background"), "#f6fbf5");
        assert_eq!(hex(&light, "danger.background"), "#ba1a1a");
        let themes = colors.themes().unwrap();
        assert!(themes.is_dark && themes.light.is_some() && themes.dark.is_some());
    }
}

#[test]
fn a_template_gives_one_theme_in_the_mode_it_says() {
    let colors = parse(MATUGEN_TEMPLATE).unwrap();
    assert!(colors.dark.is_none());
    assert!(!colors.is_dark);
    let light = colors.light.as_ref().unwrap().colors();
    assert_eq!(hex(&light, "sidebar.background"), "#f0f5ef");
    assert_eq!(hex(&light, "popover.background"), "#dfe4de");

    // Without a mode, the background decides.
    let unsaid = MATUGEN_TEMPLATE.replace(r#""mode": "light","#, "");
    assert!(!parse(&unsaid).unwrap().is_dark);
}

#[test]
fn a_new_wallpaper_is_a_change_and_rewriting_the_same_one_is_not() {
    let other = PYWAL_DARK.replace("forest.jpg", "forest-copy.jpg");
    assert_eq!(parse(PYWAL_DARK), parse(&other));
    let recoloured = PYWAL_DARK.replace("#0f1418", "#181010");
    assert_ne!(parse(PYWAL_DARK), parse(&recoloured));
}

#[test]
fn text_is_held_readable_whatever_the_wallpaper() {
    // A washed-out wallpaper whose text barely shows.
    let dim = r##"{
        "special": {"background": "#808080", "foreground": "#8a8a8a"},
        "colors": {"color4": "#858585", "color8": "#7a7a7a"}
    }"##;
    for text in [PYWAL_DARK, PYWAL_LIGHT, MATUGEN_NEW, MATUGEN_TEMPLATE, dim] {
        let found = parse(text).unwrap();
        for palette in [found.dark, found.light].into_iter().flatten() {
            let colors = palette.colors();
            for fg in ["foreground", "muted.foreground", "link"] {
                for bg in ["background", "sidebar.background", "popover.background"] {
                    let ratio = contrast(color(&colors, fg), color(&colors, bg));
                    assert!(ratio >= TEXT_CONTRAST - 0.01, "{fg} on {bg}: {ratio}");
                }
            }
            let ratio = contrast(
                color(&colors, "primary.background"),
                color(&colors, "primary.foreground"),
            );
            assert!(ratio >= TEXT_CONTRAST - 0.01, "primary: {ratio}");
        }
    }
}

#[test]
fn dark_and_light_palettes_have_their_own_names() {
    assert_eq!(
        every_palette(MATUGEN_NEW),
        ["Wallpaper Dark", "Wallpaper Light"]
    );
}

#[test]
fn a_file_without_colours_gives_nothing() {
    for text in [
        "",
        "not json",
        "{}",
        "[]",
        r##"{"special": {"background": "#000000"}}"##,
        r##"{"colors": {"primary": "#ffffff"}}"##,
        r##"{"surface": "#000000", "on_surface": "#ffffff", "primary": "teal"}"##,
    ] {
        assert!(parse(text).is_none(), "{text}");
    }
}

#[test]
fn colours_are_read_with_or_without_hash_and_alpha() {
    assert_eq!(parse_color("#102030"), Some(rgb(0x102030)));
    assert_eq!(parse_color("102030"), Some(rgb(0x102030)));
    assert_eq!(parse_color("#102030cc"), Some(rgb(0x102030)));
    assert_eq!(parse_color("#123"), None);
    assert_eq!(parse_color("rgb(1, 2, 3)"), None);
}

#[test]
fn the_setting_names_pywals_file_or_the_users() {
    let pywal = default_file().unwrap();
    assert!(pywal.ends_with("colors.json"), "{}", pywal.display());
    assert_eq!(resolve(""), Some(pywal.clone()));
    assert_eq!(resolve("  "), Some(pywal));
    let home = dirs::home_dir().unwrap();
    assert_eq!(
        resolve("~/.cache/matugen/irori.json"),
        Some(home.join(".cache/matugen/irori.json"))
    );
    assert_eq!(
        resolve("/tmp/colours.json"),
        Some(PathBuf::from("/tmp/colours.json"))
    );
}

/// Waits for a change, up to a few seconds: file watches report a moment
/// after the write.
fn changed(rx: &mut mpsc::UnboundedReceiver<()>) -> bool {
    for _ in 0..100 {
        if rx.try_recv().is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

#[test]
fn a_folder_made_after_the_watch_starts_is_followed() {
    let tmp = tempfile::tempdir().unwrap();
    // Canonical, as macOS reports `/private/var` for `/var`.
    let root = tmp.path().canonicalize().unwrap();
    let file = root.join("wal").join("colors.json");
    let (mut watch, mut rx) = Watch::new(&file).unwrap();
    assert!(!watch.watching_dir);

    std::fs::create_dir(root.join("wal")).unwrap();
    assert!(changed(&mut rx), "the folder's creation was missed");
    watch.rewatch();
    assert!(watch.watching_dir);
    while rx.try_recv().is_ok() {}

    // The tools write a temporary file and rename it over the old one.
    let partial = root.join("wal").join("colors.json.tmp");
    std::fs::write(&partial, PYWAL_DARK).unwrap();
    std::fs::rename(&partial, &file).unwrap();
    assert!(changed(&mut rx), "the rename was missed");
}
