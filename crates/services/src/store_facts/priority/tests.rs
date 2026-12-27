use super::*;
#[test]
fn priorities_per_field() {
    let mut s = Selection::default();
    s.take(
        "VNDB",
        ExtraInfo {
            description: Some("novel".into()),
            ..Default::default()
        },
    );
    s.take(
        "Store",
        ExtraInfo {
            description: Some("store".into()),
            art_cover: Some("cover".into()),
            ..Default::default()
        },
    );
    let mut result = ExtraInfo::default();
    let origins = s.apply(&mut result);
    assert_eq!(result.description.as_deref(), Some("novel"));
    assert_eq!(result.art_cover.as_deref(), Some("cover"));
    assert_eq!(origins["description"], "VNDB");
    assert_eq!(origins["art_cover"], "Store");
}
