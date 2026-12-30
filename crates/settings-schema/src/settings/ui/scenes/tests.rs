use super::*;

#[test]
fn scene_preferences_follow_profiles_and_do_not_touch_old_slots() {
    let mut prefs = UiPrefs::default();
    let old = ThemeProfile::capture("Desk".into(), &prefs);
    let old_data = serde_json::to_value(&old).unwrap();
    assert!(old_data.get("scenes").is_none());
    prefs.scenes.update("desktop.game", |c| {
        c.layout = true;
        c.cover_right = Some(true);
        c.variant = Some("portable".into());
    });
    let deck = ThemeProfile::capture("Deck".into(), &prefs);
    prefs.scenes.update("desktop.game", |c| {
        c.motion = true;
        c.intensity = Some(35);
        c.cover_right = None;
    });
    prefs.scenes.update("screen.home", |c| c.motion = true);
    let tv = ThemeProfile::capture("TV".into(), &prefs);
    prefs.theme_profiles = vec![old.clone(), deck.clone(), tv.clone()];
    let bytes = serde_json::to_vec(&prefs).unwrap();
    let mut reopened: UiPrefs = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reopened.theme_profiles, prefs.theme_profiles);
    deck.restore(&mut reopened);
    let choice = reopened.scenes.get("desktop.game").unwrap();
    assert!(choice.layout && !choice.motion);
    assert_eq!(choice.cover_right, Some(true));
    assert!(reopened.scenes.get("screen.home").is_none());
    tv.restore(&mut reopened);
    assert_eq!(
        reopened.scenes.get("desktop.game").unwrap().intensity,
        Some(35)
    );
    assert!(reopened.scenes.get("screen.home").unwrap().motion);
    old.restore(&mut reopened);
    assert_eq!(reopened.pack_slots, old.slots);
    assert!(reopened.scenes.is_empty());
}

#[test]
fn broken_choice_is_isolated() {
    let choices: SceneChoices = serde_json::from_value(serde_json::json!({
        "desktop.game": {"layout": true, "variant": "../unsafe", "intensity": 220},
        "screen.home": {"layout": "unknown"},
        "screen.library": {"motion": true}
    }))
    .unwrap();
    assert_eq!(
        choices.get("desktop.game").unwrap(),
        &SceneChoice {
            layout: true,
            ..Default::default()
        }
    );
    assert!(choices.get("screen.home").is_none());
    assert!(choices.get("screen.library").unwrap().motion);
}
