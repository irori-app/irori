use super::*;
use irori_settings_schema::settings::widgets::{Source, Tile};
#[test]
fn widget_round_trip_never_overwrites_or_imports_a_panel() {
    let d = tempdir().unwrap();
    let f = d.path().join("test.irori-widget");
    let tile = Tile::new(Source::Resume);
    save_widget(&f, &tile).unwrap();
    assert!(save_widget(&f, &Tile::new(Source::Text)).is_err());
    assert_eq!(load_widget(&f).unwrap(), tile);
    fs::write(&f, r#"{"version":1,"rows":1,"tiles":[]}"#).unwrap();
    assert!(load_widget(&f).is_err());
    fs::write(&f, vec![b' '; 17000]).unwrap();
    assert!(load_widget(&f).is_err());
    let mut unsafe_text = Tile::new(Source::Text);
    unsafe_text.parts[0].value = "file:///home/example".into();
    assert!(save_widget(&d.path().join("new.irori-widget"), &unsafe_text).is_err());
}
