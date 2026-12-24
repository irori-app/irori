use std::collections::BTreeMap;

use crate::settings::AppSettings;

#[test]
fn flat_roundtrip_preserves_heroic_keys_rom_folder_systems_and_ignores_unknowns() {
    let mut rom_folder_systems = BTreeMap::new();
    rom_folder_systems.insert("/roms/ps2".into(), "ps2".into());
    rom_folder_systems.insert("/roms/snes".into(), "snes".into());
    let app = AppSettings {
        default_install_path: "/games/custom".into(),
        rom_folder_systems,
        game: crate::settings::GameSettings {
            show_fps: true,
            auto_install_dxvk: false,
            ..Default::default()
        },
        ..Default::default()
    };

    let json_str = serde_json::to_string(&app).unwrap();
    let mut val: serde_json::Value = serde_json::from_str(&json_str).unwrap();
    let obj = val.as_object_mut().unwrap();
    // Flat Heroic keys from both `AppSettings` and `GameSettings` live at top level.
    assert_eq!(obj.get("defaultInstallPath").unwrap(), "/games/custom");
    assert_eq!(obj.get("showFps").unwrap(), true);
    assert_eq!(obj.get("autoInstallDxvk").unwrap(), false);
    assert!(!obj.contains_key("game"));
    // PR #631 rom_folder_systems key preserved verbatim.
    assert_eq!(
        obj.get("iroriRomFolderSystems").unwrap()["/roms/ps2"],
        "ps2"
    );

    // Unknown keys from newer versions or Heroic must be ignored cleanly.
    obj.insert(
        "futureUnknownKey".into(),
        serde_json::json!({"nested": 123}),
    );
    let back: AppSettings = serde_json::from_value(val).unwrap();
    assert_eq!(back, app);

    // Empty `rom_folder_systems` is omitted when serializing (`skip_serializing_if`).
    let empty = AppSettings {
        rom_folder_systems: BTreeMap::new(),
        ..Default::default()
    };
    let empty_val = serde_json::to_value(&empty).unwrap();
    assert!(empty_val.get("iroriRomFolderSystems").is_none());
}

#[test]
fn rejects_non_object_json() {
    assert!(serde_json::from_str::<AppSettings>("42").is_err());
    assert!(serde_json::from_str::<AppSettings>("[]").is_err());
    assert!(serde_json::from_str::<AppSettings>("null").is_err());
}
