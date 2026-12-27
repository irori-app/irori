use super::*;

#[test]
fn hex_round_trips_through_the_settings_value() {
    for rgb in FEATURED_ACCENTS {
        let color: gpui_kit::Hsla = gpui_kit::rgb(rgb).into();
        let prefs = UiPrefs {
            accent_color: hex(color),
            ..UiPrefs::default()
        };
        assert_eq!(prefs.accent_rgb(), Some(rgb), "{rgb:06x}");
    }
}

#[test]
fn manrope_leads_the_font_list_once() {
    let names: Vec<SharedString> = ["Cantarell", "Manrope", "Noto Sans"]
        .map(SharedString::from)
        .to_vec();
    let items = font_items(&names);
    assert_eq!(items[0].family, "");
    let families: Vec<&str> = items[1..].iter().map(|i| i.family.as_ref()).collect();
    assert_eq!(families, ["Cantarell", "Noto Sans"]);
}
