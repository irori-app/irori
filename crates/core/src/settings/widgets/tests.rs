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

#[test]
fn desktop_art_is_opt_in_and_uses_the_most_specific_binding() {
    let mut panel = Panel::default();
    let before = serde_json::to_value(&panel).unwrap();
    assert!(before.get("desk").is_none());
    let images = &mut panel.desk.images;
    images.source = GameImage::Icon;
    images.slots.insert("shelf".into(), GameImage::Banner);
    images.slots.insert("cinema".into(), GameImage::Square);
    assert_eq!(images.resolve("grid", None, None), GameImage::Icon);
    assert_eq!(images.resolve("shelf", None, None), GameImage::Banner);
    assert_eq!(
        images.resolve("shelf", Some("cinema"), None),
        GameImage::Square
    );
    assert_eq!(
        images.resolve("shelf", Some("cinema"), Some(GameImage::Auto)),
        GameImage::Auto
    );
    let tile = Tile::new(Source::Shelf);
    panel.tiles.push(tile);
    panel.tiles[0].layout.image = Some(GameImage::Text);
    let mut value = serde_json::to_value(&panel).unwrap();
    assert_eq!(
        serde_json::from_value::<Panel>(value.clone()).unwrap(),
        panel
    );
    value["desk"]["images"]["source"] = "unknown".into();
    assert!(serde_json::from_value::<Panel>(value).is_err());
    panel
        .desk
        .images
        .slots
        .insert("a/b".into(), GameImage::Logo);
    assert!(!panel.valid());
}
