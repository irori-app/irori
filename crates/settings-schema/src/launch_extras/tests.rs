use super::*;
use crate::settings::{EnvVar, Wrapper};

fn var(key: &str, value: &str) -> EnvVar {
    EnvVar {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn programs_keep_their_defaults_from_older_files() {
    let p: LaunchProgram = serde_json::from_str(r#"{"path": "/opt/discord"}"#).unwrap();
    assert!(p.enabled && p.stop_with_game && !p.in_prefix && !p.start_before_game);
    assert_eq!(p.label(), "discord");
    let p = LaunchProgram {
        name: " Trainer ".into(),
        path: r"C:\Tools\trainer.EXE".into(),
        ..Default::default()
    };
    assert_eq!(p.label(), "Trainer");
    assert!(p.looks_like_windows());
    let settings: GameSettings =
        serde_json::from_str(r#"{"iroriLaunchPrograms": [{"path": "obs"}]}"#).unwrap();
    assert_eq!(settings.launch_programs[0].path, "obs");
}

#[test]
fn capture_keeps_only_launch_keys_a_game_sets() {
    let mut overrides = GameSettingsOverrides::default();
    overrides.set("showMangohud", Value::Bool(true));
    overrides.set("launcherArgs", Value::String("-dx11".into()));
    overrides.set("winePrefix", Value::String("/p".into()));
    let preset = LaunchPreset::capture("u1".into(), "Mine".into(), &overrides);
    assert_eq!(preset.keys(), vec!["showMangohud"]);
    assert!(!preset.is_builtin());
}

#[test]
fn applying_writes_only_its_keys_so_defaults_still_flow() {
    let mut defaults = GameSettings::default();
    let preset = LaunchPreset {
        values: serde_json::json!({"showMangohud": true})
            .as_object()
            .unwrap()
            .clone(),
        ..Default::default()
    };
    let overrides = preset.apply_to_game(&defaults, &GameSettingsOverrides::default());
    assert_eq!(overrides.0.len(), 1);
    // A later change of an unrelated default reaches the game.
    defaults.use_game_mode = true;
    let effective = overrides.apply(&defaults);
    assert!(effective.show_mangohud && effective.use_game_mode);
}

#[test]
fn lists_merge_into_what_the_game_has() {
    let defaults = GameSettings {
        environment_options: vec![var("DXVK_HUD", "fps"), var("A", "1")],
        wrapper_options: vec![Wrapper {
            exe: "strace".into(),
            args: String::new(),
        }],
        ..Default::default()
    };
    let preset = LaunchPreset {
        values: serde_json::json!({
            "enviromentOptions": [{"key": "A", "value": "2"}, {"key": "B", "value": "3"}],
            "wrapperOptions": [{"exe": "strace", "args": "-f"}],
            "iroriLaunchPrograms": [{"path": "/opt/voice"}],
            "launcherArgs": "-ignored",
        })
        .as_object()
        .unwrap()
        .clone(),
        ..Default::default()
    };
    let overrides = preset.apply_to_game(&defaults, &GameSettingsOverrides::default());
    let effective = overrides.apply(&defaults);
    assert_eq!(
        effective.environment_options,
        vec![var("DXVK_HUD", "fps"), var("A", "2"), var("B", "3")]
    );
    assert_eq!(effective.wrapper_options.len(), 1);
    assert_eq!(effective.wrapper_options[0].args, "-f");
    assert_eq!(effective.launch_programs[0].path, "/opt/voice");
    assert!(effective.launcher_args.is_empty(), "not a preset key");
    assert!(!overrides.is_overridden("launcherArgs"));

    // Applying again changes nothing.
    let again = preset.apply_to_game(&defaults, &overrides);
    assert_eq!(again, overrides);
}

#[test]
fn applies_to_the_defaults() {
    let defaults = GameSettings::default();
    let deck = builtin_presets(HostPlatform::Linux)
        .into_iter()
        .find(|p| p.id == "builtin:steam-deck-handheld")
        .unwrap();
    let out = deck.apply_to_defaults(&defaults);
    assert!(out.gamescope.is_enabled());
    assert_eq!(out.gamescope.game_width, "1280");
    assert_eq!(out.verbose_logs, defaults.verbose_logs);
}

#[test]
fn builtin_presets_hold_only_preset_keys_and_parse() {
    for host in [
        HostPlatform::Linux,
        HostPlatform::Mac,
        HostPlatform::Windows,
    ] {
        for preset in builtin_presets(host) {
            assert!(preset.is_builtin());
            assert_eq!(preset.keys().len(), preset.values.len(), "{}", preset.id);
            let applied = preset.apply_to_defaults(&GameSettings::default());
            assert_ne!(applied, GameSettings::default(), "{}", preset.id);
        }
    }
    assert_eq!(builtin_presets(HostPlatform::Linux).len(), 3);
    assert!(builtin_presets(HostPlatform::Windows).is_empty());
}
