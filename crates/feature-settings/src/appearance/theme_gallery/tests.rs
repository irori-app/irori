use super::gallery_columns;

#[test]
fn gallery_columns_match_real_content_pane_across_viewports() {
    // One setting column on small windows. The narrowest cards still fit the theme name.
    assert_eq!(gallery_columns(40.), 1);
    assert_eq!(gallery_columns(48.), 2);
    assert_eq!(gallery_columns(51.1), 3);
    assert_eq!(gallery_columns(68.9), 4);
    assert_eq!(gallery_columns(71.1), 4);
    // The second setting column contains the accent and wallpaper editors.
    assert_eq!(gallery_columns(76.0), 2);
    assert_eq!(gallery_columns(80.0), 3);
    assert_eq!(gallery_columns(91.0), 3);
    // The overall width is capped on ultrawide displays.
    assert_eq!(gallery_columns(104.4), 3);
    assert_eq!(gallery_columns(140.0), 3);
}
