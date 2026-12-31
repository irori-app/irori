use super::*;
use serde_json::json;

#[test]
fn formats_known_and_unknown_keys() {
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    assert_eq!(setting_key_label("launcherArgs"), "Launch arguments");
    assert_eq!(setting_key_label("iroriDllOverrides"), "DLL overrides");
    assert_eq!(setting_key_label("iroriFutureFlag"), "Future flag");
}

#[test]
fn formats_values_compactly() {
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    assert_eq!(
        format_setting_value(&json!(true), "On", "Off", "Empty"),
        "On"
    );
    assert_eq!(
        format_setting_value(&json!(false), "On", "Off", "Empty"),
        "Off"
    );
    assert_eq!(
        format_setting_value(&json!(""), "On", "Off", "Empty"),
        "Empty"
    );
    assert_eq!(
        format_setting_value(
            &json!({"name": "GE-Proton9-20", "bin": "/opt/proton"}),
            "On",
            "Off",
            "Empty"
        ),
        "GE-Proton9-20"
    );
    assert_eq!(
        format_setting_value(
            &json!([{"key": "MANGOHUD", "value": "1"}]),
            "On",
            "Off",
            "Empty"
        ),
        "MANGOHUD=1"
    );
    assert_eq!(
        format_setting_value(
            &json!({"iroriEnabled": true, "gameWidth": "1920", "gameHeight": "1080"}),
            "On",
            "Off",
            "Empty"
        ),
        "On (1920x1080)"
    );
    assert_eq!(
        format_setting_value(
            &json!({"noNetwork": true, "noHome": true}),
            "On",
            "Off",
            "Empty"
        ),
        "no network, no home"
    );
}
