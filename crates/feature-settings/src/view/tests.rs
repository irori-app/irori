use super::*;

#[test]
fn section_ids_round_trip_and_accept_heroic_names() {
    for s in SettingsSection::ALL {
        if s.supported_on_host() {
            assert_eq!(SettingsSection::from_id(s.id()), s);
        } else {
            assert_eq!(SettingsSection::from_id(s.id()), SettingsSection::General);
        }
    }
    assert_eq!(
        SettingsSection::from_id("games_settings"),
        SettingsSection::GameDefaults
    );
    assert_eq!(
        SettingsSection::from_id("wine"),
        SettingsSection::GameDefaults
    );
    let expected_wine = if SettingsSection::WineManager.supported_on_host() {
        SettingsSection::WineManager
    } else {
        SettingsSection::General
    };
    for alias in ["wine-manager", "wine_manager", "proton"] {
        assert_eq!(SettingsSection::from_id(alias), expected_wine);
    }
    for alias in ["emulators", "emulation", "roms"] {
        assert_eq!(SettingsSection::from_id(alias), SettingsSection::Emulators);
    }
    let expected_hud = if SettingsSection::PerformanceHud.supported_on_host() {
        SettingsSection::PerformanceHud
    } else {
        SettingsSection::General
    };
    for alias in ["hud", "mangohud", "metal-hud", "performance-hud"] {
        assert_eq!(SettingsSection::from_id(alias), expected_hud);
    }
    for alias in ["about", "system", "systeminfo", "system-info"] {
        assert_eq!(SettingsSection::from_id(alias), SettingsSection::About);
    }
    assert_eq!(SettingsSection::from_id("log"), SettingsSection::Logs);
    assert_eq!(
        SettingsSection::from_id("nonsense"),
        SettingsSection::General
    );
}
