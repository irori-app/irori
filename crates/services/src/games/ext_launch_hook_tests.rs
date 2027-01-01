use std::collections::BTreeMap;

use irori_core::{Event, GameId, GameInfo, Runner};
use irori_extensions::{DEFAULT_SLOT_ID, ExtensionManifest, ExtensionPermissions};
use irori_settings_schema::{AppSettings, GameSettings};
use tokio::sync::broadcast;

use super::ExtensionLaunchHook;
use crate::Backend;
use crate::extensions::LaunchHook;

fn pre_launch_manifest(id: &str) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.to_owned(),
        name: format!("Test {id}"),
        version: "1.0.0".to_owned(),
        api_version: "1".to_owned(),
        entry: "index.js".to_owned(),
        permissions: ExtensionPermissions {
            pre_launch_hook: true,
            ..Default::default()
        },
    }
}

fn drain_has_notice(rx: &mut broadcast::Receiver<Event>) -> bool {
    let mut saw_notice = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, Event::Notice(_)) {
            saw_notice = true;
        }
    }
    saw_notice
}

#[test]
fn backend_registers_extension_launch_hook_and_respects_safe_mode_and_fail_open() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    assert!(
        !backend.extensions.launch_hooks().is_empty(),
        "Backend::start_for_tests must register ExtensionLaunchHook automatically"
    );

    let id = GameId::new(Runner::Gog, "ext-hook-test");
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "ext-hook-test".into(),
        title: "Ext Hook Test".into(),
        ..Default::default()
    };
    let app = AppSettings::default();
    let settings = GameSettings::default();

    backend.runtime().block_on(async {
        let mut rx = backend.subscribe();
        let mut env = BTreeMap::from([
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("EXISTING_FLAG".to_owned(), "keep".to_owned()),
        ]);

        // No extensions registered -> zero spawns, env untouched, no notices.
        backend.run_apply_wine_env_hooks(&id, &game, &mut env).await;
        backend
            .run_before_spawn_hooks(&id, &game.title, &app, &settings, None)
            .await;
        assert!(!backend.ext_host.has_active_workers());
        assert_eq!(env.get("EXISTING_FLAG").map(String::as_str), Some("keep"));
        assert!(!drain_has_notice(&mut rx));

        // Safe-mode suppression skips registered pre_launch_hook extensions with zero spawns.
        backend.ext_host.register_extension(
            DEFAULT_SLOT_ID,
            pre_launch_manifest("community.suppressed"),
            String::new(),
        );
        backend.ext_host.set_suppressed(true);

        let hook = ExtensionLaunchHook::default();
        hook.apply_wine_env(&backend, &id, &game, &mut env).await;
        hook.before_spawn(&backend, &id, &game.title, &app, &settings, false)
            .await;
        assert!(!backend.ext_host.has_active_workers());
        assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert!(!drain_has_notice(&mut rx));

        // Even when unsuppressed and worker spawn fails (missing test binary),
        // ExtensionLaunchHook fails open without modifying existing env or failing launch.
        backend.ext_host.set_suppressed(false);
        hook.apply_wine_env(&backend, &id, &game, &mut env).await;
        hook.before_spawn(&backend, &id, &game.title, &app, &settings, true)
            .await;
        assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert_eq!(env.get("EXISTING_FLAG").map(String::as_str), Some("keep"));
        assert!(!drain_has_notice(&mut rx));
    });
}
