use super::*;
use irori_settings_schema::SandboxSettings;

#[test]
fn customized_ignores_saves_and_backup_fields() {
    let mut app = AppSettings::default();
    assert!(!game_defaults_customized(&app));

    app.game.auto_sync_saves = !app.game.auto_sync_saves;
    app.game.ludusavi_auto_backup = !app.game.ludusavi_auto_backup;
    app.game.ludusavi_interval = 30;
    assert!(!game_defaults_customized(&app));
}

#[test]
fn customized_and_reset_cover_store_sandbox_and_firewall_mode() {
    let mut app = AppSettings::default();
    app.game.auto_sync_saves = true;
    app.game.ludusavi_auto_backup = true;
    app.game.ludusavi_interval = 60;
    let default_verbose = GameSettings::default().verbose_logs;
    app.game.verbose_logs = !default_verbose;
    app.store_sandbox.insert(
        "gog".into(),
        SandboxSettings {
            no_network: true,
            no_home: false,
        },
    );
    app.firewall_mode = FirewallMode::Temporary;

    assert!(game_defaults_customized(&app));

    reset_game_defaults(&mut app);

    assert!(!game_defaults_customized(&app));
    assert_eq!(app.game.verbose_logs, default_verbose);
    assert!(app.store_sandbox.is_empty());
    assert_eq!(app.firewall_mode, FirewallMode::default());
    assert!(app.game.auto_sync_saves);
    assert!(app.game.ludusavi_auto_backup);
    assert_eq!(app.game.ludusavi_interval, 60);
}

#[test]
fn store_sandbox_or_firewall_alone_marks_customized() {
    let mut with_store = AppSettings::default();
    with_store
        .store_sandbox
        .insert("epic".into(), SandboxSettings::default());
    assert!(game_defaults_customized(&with_store));

    let with_fw = AppSettings {
        firewall_mode: FirewallMode::Temporary,
        ..AppSettings::default()
    };
    assert!(game_defaults_customized(&with_fw));
}
