use super::*;

#[test]
fn rail_covers_stay_within_rail_inner_width() {
    for density in [Density::Compact, Density::Comfortable, Density::Spacious] {
        for shape in [CoverShape::Portrait, CoverShape::Square, CoverShape::Banner] {
            let prefs = UiPrefs {
                density,
                cover_shape: shape,
                ..UiPrefs::default()
            };
            let (count, w, _h, gap) = cover_metrics(&prefs, true);
            let total = w.0 * count as f32 + gap.0 * (count.saturating_sub(1)) as f32;
            assert!(
                total <= RAIL_INNER_WIDTH_REM + 0.01,
                "rail overflow for {density:?}/{shape:?}: {total} > {RAIL_INNER_WIDTH_REM}"
            );
        }
    }
}
