use super::*;
#[test]
fn round_trip_and_bounds() {
    let mut p = Panel {
        tiles: vec![Tile::new(Source::Activity); LIMIT],
        ..Default::default()
    };
    let read = |p: &Panel| serde_json::from_value::<Panel>(serde_json::to_value(p).unwrap());
    assert_eq!(read(&p).unwrap(), p);
    p.tiles.push(Tile::new(Source::News));
    assert!(read(&p).is_err());
    p.tiles.pop();
    p.tiles[0].parts = vec![Part::new(Source::Text); PARTS + 1];
    assert!(read(&p).is_err());
    p.tiles[0].parts.truncate(1);
    p.tiles[0].parts[0].value = "x".repeat(129);
    assert!(read(&p).is_err());
}
#[test]
fn unknown_actions_do_not_poison_the_profile() {
    let bad = serde_json::json!({"version":1,"rows":1,"tiles":[{"span":1,"parts":[{"source":"pin","command":"ignored"}]}]});
    assert!(serde_json::from_value::<Panel>(bad.clone()).is_err());
    let ui = serde_json::from_value::<crate::settings::UiPrefs>(
        serde_json::json!({"libraryWidgets":bad,"fontSize":19}),
    )
    .unwrap();
    assert_eq!(ui.font_size, 19.);
    assert!(ui.library_widgets.is_none());
}
