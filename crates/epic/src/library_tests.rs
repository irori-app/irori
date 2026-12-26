//! Offline tests for Epic catalog Ubisoft Connect metadata parsing.

use serde_json::json;

use crate::library::{CatalogMetadata, GameRecord};

#[test]
fn preserves_ubisoft_custom_attributes_and_extracts_game_id() {
    let with_game_id = GameRecord {
        app_name: "UbiDirect".into(),
        metadata: CatalogMetadata::from_value(json!({
            "id": "cat-ubi",
            "namespace": "ns-ubi",
            "title": "Far Cry 2",
            "customAttributes": {
                "ThirdPartyManagedProvider": {"value": "UbisoftConnect"},
                "partnerLinkType": {"value": "ubisoft"},
                "partnerLinkId": {"value": "plink-410"},
                "GameID": {"value": " 410 "},
                "RegistryPath": {"value": r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\999"},
                "RegistryKey": {"value": "InstallDir"},
                "AdditionalCommandline": {"value": "uplay_arg=1"},
                "UnusedNoise": {"value": "drop"}
            }
        })),
        ..Default::default()
    };
    assert!(with_game_id.is_ubisoft_game());
    assert_eq!(with_game_id.third_party_store(), Some("UbisoftConnect"));
    assert_eq!(with_game_id.partner_link_type(), Some("ubisoft"));
    assert_eq!(with_game_id.partner_link_id(), Some("plink-410"));
    assert_eq!(with_game_id.ubisoft_game_id(), Some("410"));
    assert_eq!(with_game_id.additional_command_line(), Some("uplay_arg=1"));
    assert_eq!(
        with_game_id.metadata.attr("RegistryKey"),
        Some("InstallDir")
    );
    assert!(
        !with_game_id
            .metadata
            .custom_attributes
            .contains_key("UnusedNoise")
    );

    // Falls back to trailing numeric segment of RegistryPath when GameID is absent.
    let from_registry = GameRecord {
        app_name: "UbiReg".into(),
        metadata: CatalogMetadata::from_value(json!({
            "customAttributes": {
                "ThirdPartyManagedApp": {"value": "Ubisoft Connect"},
                "RegistryPath": {"value": r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\635\"}
            }
        })),
        ..Default::default()
    };
    assert!(from_registry.is_ubisoft_game());
    assert_eq!(from_registry.ubisoft_game_id(), Some("635"));

    // Also handles RegistryPath ending with \InstallDir.
    let from_install_dir = GameRecord {
        app_name: "UbiRegDir".into(),
        metadata: CatalogMetadata::from_value(json!({
            "customAttributes": {
                "ThirdPartyManagedApp": {"value": "Uplay"},
                "RegistryPath": {"value": r"HKEY_LOCAL_MACHINE\SOFTWARE\Ubisoft\Launcher\Installs\4923\InstallDir"}
            }
        })),
        ..Default::default()
    };
    assert!(from_install_dir.is_ubisoft_game());
    assert_eq!(from_install_dir.ubisoft_game_id(), Some("4923"));

    // Rejects zero, non-numeric GameID, and unrelated RegistryPath values.
    let invalid = GameRecord {
        app_name: "UbiBad".into(),
        metadata: CatalogMetadata::from_value(json!({
            "customAttributes": {
                "GameID": {"value": "0"},
                "RegistryPath": {"value": r"SOFTWARE\OtherVendor\Game\2024"}
            }
        })),
        ..Default::default()
    };
    assert_eq!(invalid.ubisoft_game_id(), None);
}
