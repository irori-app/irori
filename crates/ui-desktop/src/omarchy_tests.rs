use std::collections::BTreeSet;

use gpui_kit::Hsla;
use gpui_kit::component::{ThemeConfig, ThemeMode, try_parse_color};

use super::*;
use irori_ui_kit::style::{TEXT_CONTRAST, contrast};

pub(crate) const DARK: &str = r##"
    mode = "dark"
    accent = "#7aa2f7"
    background = "#1a1b26"
    dark_background = "#13141c"
    foreground = "#a9b1d6"
    dark_foreground = "#565f89"
    bright_foreground = "#c0caf5"
    red = "#f7768e"
    green = "#9ece6a"
    yellow = "#e0af68"
    blue = "#7aa2f7"
    magenta = "#ad8ee6"
    cyan = "#449dab"
    orange = "#eb927b"
"##;

pub(crate) const LIGHT: &str = r##"
    mode = "light"
    accent = "#6e6e6e"
    background = "#ffffff"
    dark_background = "#f0f0f0"
    foreground = "#000000"
    dark_foreground = "#c0c0c0"
    bright_foreground = "#000000"
    red = "#ff0000"
    green = "#00ff00"
    yellow = "#ffff00"
    blue = "#0000ff"
    magenta = "#ff00ff"
    cyan = "#00ffff"
"##;

type Colors = serde_json::Map<String, serde_json::Value>;

fn color(colors: &Colors, key: &str) -> Hsla {
    try_parse_color(colors[key].as_str().unwrap()).unwrap()
}

fn generated(palette: &str) -> Colors {
    parse(palette).unwrap().colors()
}

pub(crate) fn theme(text: &str) -> Option<ThemeConfig> {
    parse(text)?.theme()
}

#[test]
fn colors_everything_a_bundled_theme_does() {
    let irori: serde_json::Value =
        serde_json::from_str(include_str!("../../../assets/themes/irori.json")).unwrap();
    let wanted = irori["themes"][0]["colors"].as_object().unwrap();
    let wanted: BTreeSet<&String> = wanted.keys().collect();
    for palette in [DARK, LIGHT] {
        let colors = generated(palette);
        let has: BTreeSet<&String> = colors.keys().collect();
        let missing: Vec<_> = wanted.difference(&has).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}

#[test]
fn dim_palette_text_is_held_readable() {
    for palette in [DARK, LIGHT] {
        let colors = generated(palette);
        let surfaces = [
            "background",
            "sidebar.background",
            "panel.background",
            "secondary.background",
            "popover.background",
        ];
        for text in ["foreground", "muted.foreground", "link"] {
            for surface in surfaces {
                let ratio = contrast(color(&colors, text), color(&colors, surface));
                assert!(
                    ratio >= TEXT_CONTRAST - 0.01,
                    "{text} on {surface}: {ratio}"
                );
            }
        }
        for fill in ["primary", "success", "danger", "warning", "info"] {
            let ratio = contrast(
                color(&colors, &format!("{fill}.background")),
                color(&colors, &format!("{fill}.foreground")),
            );
            assert!(ratio >= TEXT_CONTRAST - 0.01, "{fill}: {ratio}");
        }
    }
}

#[test]
fn keeps_the_palettes_mode() {
    assert_eq!(theme(DARK).unwrap().mode, ThemeMode::Dark);
    assert_eq!(theme(LIGHT).unwrap().mode, ThemeMode::Light);
}

#[test]
fn a_palette_without_a_mode_goes_by_its_background() {
    let without = |palette: &str| palette.replace("mode = ", "style = ");
    assert_eq!(theme(&without(DARK)).unwrap().mode, ThemeMode::Dark);
    assert_eq!(theme(&without(LIGHT)).unwrap().mode, ThemeMode::Light);
}

#[test]
fn accepts_omarchys_legacy_names_and_ansi_numbers() {
    let palette = r##"
        bg = "#101010"
        fg = "#e0e0e0"
        color4 = "#3366cc"
        color1 = "#cc2222"
    "##;
    let colors = generated(palette);
    assert_eq!(colors["background"], "#101010");
    assert_eq!(colors["primary.background"], "#3366cc");
    assert_eq!(colors["danger.background"], "#cc2222");
}

#[test]
fn a_broken_palette_gives_no_theme() {
    assert!(theme("").is_none());
    assert!(theme("not toml at all").is_none());
    assert!(theme(r##"background = "#000000""##).is_none());
    let bad = DARK.replace("#7aa2f7", "blue");
    assert!(parse(&bad).is_none());
}
