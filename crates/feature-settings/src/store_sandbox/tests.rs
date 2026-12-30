use super::*;
use irori_settings_schema::SandboxSettings;

#[test]
fn supported_runners_include_expected_storefronts_only() {
    for host in [HostPlatform::Linux, HostPlatform::Windows] {
        let runners = supported_sandbox_runners_for(host);
        assert!(runners.contains(&Runner::Gog));
        assert!(runners.contains(&Runner::Legendary));
        assert!(runners.contains(&Runner::Nile));
        assert!(runners.contains(&Runner::Zoom));
        assert!(runners.contains(&Runner::Itch));
        assert!(runners.contains(&Runner::Sideload));
        assert!(runners.contains(&Runner::Xbox));
        assert!(runners.contains(&Runner::BattleNet));
        assert!(!runners.contains(&Runner::Steam));
        assert!(!runners.contains(&Runner::Emulation));
    }
    assert!(supported_sandbox_runners_for(HostPlatform::Mac).is_empty());

    let current = supported_sandbox_runners();
    assert_eq!(!current.is_empty(), cfg!(any(target_os = "linux", windows)));
}

#[test]
fn toggle_and_reset_inherit_global_sandbox_defaults() {
    let mut app = AppSettings {
        game: irori_settings_schema::GameSettings {
            sandbox: SandboxSettings {
                no_network: true,
                no_home: false,
            },
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        app.store_sandbox_for(&Runner::Gog),
        SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );

    toggle_store_sandbox(&mut app, Runner::Gog, StoreSandboxFlag::NoHome, true);
    assert_eq!(
        app.store_sandbox.get(Runner::Gog.id()).copied(),
        Some(SandboxSettings {
            no_network: true,
            no_home: true,
        })
    );

    toggle_store_sandbox(&mut app, Runner::Gog, StoreSandboxFlag::NoNetwork, false);
    assert_eq!(
        app.store_sandbox.get(Runner::Gog.id()).copied(),
        Some(SandboxSettings {
            no_network: false,
            no_home: true,
        })
    );

    reset_store_sandbox(&mut app, Runner::Gog);
    assert!(!app.store_sandbox.contains_key(Runner::Gog.id()));
    assert_eq!(
        app.store_sandbox_for(&Runner::Gog),
        SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );
}

#[test]
fn game_defaults_overlay_store_sandbox_and_preserve_false_override() {
    use crate::value::{effective_overrides, get_path, plan_game_write};
    use irori_core::GameId;
    use irori_settings_schema::GameSettingsOverrides;

    let mut app = AppSettings::default();
    let store_sb = SandboxSettings {
        no_network: true,
        no_home: false,
    };
    app.store_sandbox.insert(Runner::Gog.id().into(), store_sb);

    let id = GameId::new(Runner::Gog, "witcher");
    let defaults = game_defaults_for(&app, id.runner.clone());
    assert_eq!(defaults.sandbox, store_sb);

    let mut overrides = GameSettingsOverrides::default();
    let effective = overrides.apply(&defaults);
    assert!(effective.sandbox.no_network);
    assert!(effective_overrides(&defaults, &overrides).is_empty());

    // Toggling `noNetwork` off persists explicit `false` override against store default.
    let plan = plan_game_write(
        &defaults,
        &effective,
        "iroriSandbox.noNetwork",
        false.into(),
    )
    .expect("valid write")
    .expect("explicit false override");
    overrides.set("iroriSandbox", plan);
    let overridden = overrides.apply(&defaults);
    assert!(!overridden.sandbox.no_network);
    assert_eq!(
        effective_overrides(&defaults, &overrides),
        vec!["iroriSandbox"]
    );

    // Resetting `iroriSandbox.noNetwork` to store default (`defaults_json`) clears override.
    let defaults_json = serde_json::to_value(&defaults).expect("defaults json");
    let default_flag = get_path(&defaults_json, "iroriSandbox.noNetwork")
        .cloned()
        .expect("default flag");
    let reset_plan = plan_game_write(
        &defaults,
        &overridden,
        "iroriSandbox.noNetwork",
        default_flag,
    )
    .expect("valid reset");
    assert_eq!(reset_plan, None);
    overrides.reset("iroriSandbox");
    assert!(effective_overrides(&defaults, &overrides).is_empty());
    assert_eq!(overrides.apply(&defaults).sandbox, store_sb);
}
