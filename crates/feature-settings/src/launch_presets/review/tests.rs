use super::*;
use serde_json::json;
#[test]
fn preserve_explicit_values_and_only_add_new_entries() {
    let mut own = Overrides::default();
    own.set("showMangohud", json!(false));
    own.set(
        "enviromentOptions",
        json!([{"key":"A","value":"old"},{"key":"B","iroriRemoved":true}]),
    );
    let mut preset = LaunchPreset::default();
    preset.values.insert("showMangohud".into(), json!(true));
    preset.values.insert(
        "enviromentOptions".into(),
        json!([{"key":"A","value":"new"},{"key":"B","value":"new"},{"key":"C","value":"new"}]),
    );
    let current = own.apply(&GameSettings::default());
    assert!(
        prepare(&preset, &own, &current, Policy::Keep)
            .keys()
            .is_empty()
    );
    let added = prepare(&preset, &own, &current, Policy::Add);
    assert_eq!(added.keys(), vec!["enviromentOptions"]);
    assert_eq!(
        added.values.get("enviromentOptions"),
        Some(&json!([{"key":"C","value":"new"}]))
    );
    assert_eq!(prepare(&preset, &own, &current, Policy::Replace), preset);
}

#[gpui_kit::test]
fn review_and_undo_keep_custom_settings_and_later_edits(cx: &mut gpui_kit::TestAppContext) {
    let id = GameId::new(irori_core::Runner::Sideload, "wave-review");
    let game = id.clone();
    let (handle, view) = crate::ui_tests::open(cx, move |_, cx| {
        let mut preset = LaunchPreset::default();
        preset
            .values
            .insert("showMangohud".to_owned(), serde_json::json!(true));
        preset
            .values
            .insert("useGameMode".to_owned(), serde_json::json!(true));
        let b = backend(cx);
        let mut own = Overrides::default();
        own.set("useGameMode", serde_json::json!(false));
        b.settings.replace_overrides(&game, own.clone());
        Review {
            keys: preset.keys().into_iter().collect(),
            policy: Policy::Keep,
            preset,
            targets: vec![Target {
                game: Some(game),
                title: "Test".into(),
                own,
            }],
            defaults: b.settings.app().game.clone(),
            busy: false,
            applied: false,
        }
    });
    cx.update_window(handle, |_, w, cx| {
        let b = backend(cx);
        view.update(cx, |v, cx| {
            v.apply(w, cx);
            assert!(v.applied);
            let values = b.settings.overrides(&id);
            assert_eq!(values.0.get("showMangohud"), Some(&serde_json::json!(true)));
            assert_eq!(values.0.get("useGameMode"), Some(&serde_json::json!(false)));
            v.apply(w, cx);
            assert!(!v.applied);
            assert_eq!(
                b.settings.overrides(&id),
                v.targets.first().expect("target").own
            );
            v.apply(w, cx);
            b.settings
                .set_game_value(&id, "useGameMode", Some(serde_json::json!(true)));
            v.apply(w, cx);
            assert!(v.applied);
            assert_eq!(
                b.settings.overrides(&id).0.get("useGameMode"),
                Some(&serde_json::json!(true))
            );
            b.settings
                .replace_overrides_silent(&id, Overrides::default());
        });
    })
    .expect("test window");
}
