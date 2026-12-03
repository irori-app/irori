use super::*;
use serde_json::json;

#[test]
fn effective_overrides_skip_default_values_and_internal_keys() {
    let defaults = GameSettings::default();
    assert_eq!(
        count_effective_overrides(&defaults, &GameSettingsOverrides::default()),
        0
    );
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "enableEsync": !defaults.enable_esync,
        "showFps": defaults.show_fps,
        "launcherArgs": "-vulkan",
        "savesPathFound": { "prefix": "/p", "proton": true, "path": "/s", "gogSaves": [] }
    }))
    .unwrap();
    assert_eq!(count_effective_overrides(&defaults, &overrides), 2);
}
