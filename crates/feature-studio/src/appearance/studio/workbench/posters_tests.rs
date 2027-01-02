use super::*;
#[test]
fn all_game_posters_follow_the_preset_geometry() {
    let diagrams = [Preset::Cinema, Preset::Compact, Preset::Showcase].map(|p| diagram(p).unwrap());
    for d in &diagrams {
        assert!(d.iter().any(|(k, _)| *k == Kind::Title));
        assert!(
            d.iter()
                .any(|(k, _)| matches!(k, Kind::Banner | Kind::Cover))
        );
        assert!(
            d.iter()
                .all(|(_, r)| r.x.is_finite() && r.y.is_finite() && r.height > 0. && r.width > 0.)
        );
    }
    assert_ne!(diagrams[0], diagrams[1]);
    assert_ne!(diagrams[1], diagrams[2]);
}
