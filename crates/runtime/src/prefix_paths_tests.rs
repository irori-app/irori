use super::*;

#[test]
fn default_prefix_prefers_prefix_name_and_expands_home() {
    let mut g = GameInfo {
        app_name: "app".into(),
        title: "Freelancer".into(),
        prefix_name: Some("Freelancer (2003)".into()),
        ..Default::default()
    };

    let app = AppSettings {
        default_wine_prefix_dir: "~/Games/Prefixes".into(),
        ..Default::default()
    };
    assert_eq!(
        default_prefix(&app, &g),
        irori_core::paths::expand_home("~/Games/Prefixes").join("Freelancer (2003)")
    );

    g.prefix_name = None;
    assert_eq!(
        default_prefix(&app, &g),
        irori_core::paths::expand_home("~/Games/Prefixes").join("Freelancer")
    );
}

#[test]
fn effective_default_prefix_prefers_shared_default_and_falls_back_to_per_game() {
    let game = GameInfo {
        app_name: "hk".into(),
        title: "Hollow Knight".into(),
        ..Default::default()
    };
    let mut app = AppSettings {
        default_wine_prefix_dir: "~/Games/Prefixes".into(),
        ..Default::default()
    };

    assert_eq!(shared_default_prefix(&app), None);
    assert_eq!(
        suggested_shared_prefix(&app),
        irori_core::paths::expand_home("~/Games/Prefixes").join("Default")
    );
    assert_eq!(
        effective_default_prefix(&app, &game),
        irori_core::paths::expand_home("~/Games/Prefixes").join("Hollow Knight")
    );

    app.game.wine_prefix = "   ".into();
    assert_eq!(shared_default_prefix(&app), None);

    app.game.wine_prefix = "  ~/Games/Prefixes/Shared  ".into();
    let expected = irori_core::paths::expand_home("~/Games/Prefixes/Shared");
    assert_eq!(shared_default_prefix(&app), Some(expected.clone()));
    assert_eq!(effective_default_prefix(&app, &game), expected);
}
