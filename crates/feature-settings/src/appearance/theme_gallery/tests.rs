use super::gallery_columns;

#[test]
fn gallery_columns_match_real_content_pane_across_viewports() {
    // 960x600 narrow window (~51.1 rem after CSD) -> 2 columns
    assert_eq!(gallery_columns(51.1), 2);
    // Steam Deck 1280x800 (~68.9 rem after CSD, ~71.1 rem without) -> 3 columns
    assert_eq!(gallery_columns(68.9), 3);
    assert_eq!(gallery_columns(71.1), 3);
    // Right at the 80 rem split boundary, left pane is ~31 rem -> 2 columns
    assert_eq!(gallery_columns(80.0), 2);
    // Mid split (~91 rem) -> 3 columns
    assert_eq!(gallery_columns(91.0), 3);
    // 16:9 1920x1080 (~104.4 rem after CSD) -> 4 columns
    assert_eq!(gallery_columns(104.4), 4);
    // 21:9 2560x1080 (~140.0 rem after CSD) -> 4 columns
    assert_eq!(gallery_columns(140.0), 4);
}
