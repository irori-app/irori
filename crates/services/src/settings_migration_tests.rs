use super::*;
use irori_settings_schema::EnvVar;
use serde_json::json;

#[test]
fn older_game_lists_keep_what_they_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    let record = dir.path().join("state/migrations.json");
    let var = |k: &str, v: &str| EnvVar {
        key: k.into(),
        value: v.into(),
    };
    let defaults = GameSettings {
        environment_options: vec![var("DXVK_HUD", "1"), var("FOO", "2")],
        ..Default::default()
    };
    let file = games.join("legendary/game.json");
    // Written before the merge: the game dropped DXVK_HUD on purpose.
    json_store::write(
        &file,
        &json!({"enviromentOptions": [
            {"key": "FOO", "value": "2"},
            {"key": "OWN", "value": "x"},
        ], "showFps": true}),
    )
    .unwrap();
    let read = || -> GameSettingsOverrides { json_store::read(&file).unwrap().unwrap() };
    let before = vec![var("FOO", "2"), var("OWN", "x")];

    migrate_game_lists(&games, &record, &defaults);
    let once = read();
    assert_eq!(once.apply(&defaults).environment_options, before);
    assert!(once.apply(&defaults).show_fps);

    // A second load changes nothing, even with a list in the new form.
    let mut newer = once.clone();
    newer.set(
        "wrapperOptions",
        json!([{"exe": "gamemoderun", "args": ""}]),
    );
    json_store::write(&file, &newer).unwrap();
    migrate_game_lists(&games, &record, &defaults);
    assert_eq!(read(), newer);
    assert_eq!(read().apply(&defaults).environment_options, before);
}

#[test]
fn lists_that_copied_the_defaults_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    let file = games.join("gog/1.json");
    let list = json!({"enviromentOptions": [{"key": "A", "value": "1"}]});
    json_store::write(&file, &list).unwrap();
    let defaults = GameSettings {
        environment_options: vec![EnvVar {
            key: "A".into(),
            value: "0".into(),
        }],
        ..Default::default()
    };
    migrate_game_lists(&games, &dir.path().join("m.json"), &defaults);
    let after: serde_json::Value = json_store::read(&file).unwrap().unwrap();
    assert_eq!(after, list);
}
