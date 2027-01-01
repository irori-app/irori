use super::*;

fn demo(app: &str) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Steam),
        app_name: app.to_owned(),
        title: "Solstice".into(),
        art_cover: Some("/private/cover.png".into()),
        store_url: Some("https://private.invalid/?token=secret".into()),
        ..Default::default()
    }
    .finalize()
}

#[test]
fn visibility_and_projection_exclude_inactive_or_private_fields() {
    let mut data = UserData::default();
    let game = demo("123");
    assert!(visible(&game, &data));
    let row = project(&game, &data);
    assert_eq!(row["key"], "steam:123");
    assert!(!row.to_string().contains("private"));
    for label in [
        "/home/person/private",
        "https://private.invalid/secure?token=3",
        r"C:\Users\private",
    ] {
        assert_eq!(safe_text(label, 240), "");
    }
    assert_eq!(safe_text("Rock / Roll", 240), "Rock / Roll");
    data.hidden.insert("steam:123".into());
    assert!(!visible(&game, &data));
    data.hidden.clear();
    data.removed.insert("steam:123".into(), Default::default());
    assert!(!visible(&game, &data));
    assert!(!visible(&demo("/home/user/foo"), &data));
    assert!(!visible(&demo(r"C:\Users\private\app.exe"), &data));
    assert!(!visible(
        &GameInfo {
            is_dlc: true,
            ..demo("7")
        },
        &data
    ));
}

#[test]
fn limits_and_edit_validation_are_strict() {
    let bounds = |v| serde_json::from_value::<Window>(v).unwrap().bounds();
    assert_eq!(bounds(json!({})).unwrap(), (0, 50));
    assert!(bounds(json!({"limit":0})).is_err());
    assert!(bounds(json!({"limit":101})).is_err());
    assert!(bounds(json!({"offset":1_000_001})).is_err());
    for edit in [
        json!({"key":"x","rating":6}),
        json!({"key":"x"}),
        json!({"key":"x","favourite":true,"delete":true}),
        json!({"key":"x","rating":-1}),
    ] {
        assert!(!serde_json::from_value::<Edit>(edit).is_ok_and(|e| e.check().is_ok()));
    }
}
