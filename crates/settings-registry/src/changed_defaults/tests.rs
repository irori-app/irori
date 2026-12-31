use super::*;
use irori_core::WineKind;
use irori_settings_schema::{
    BackupSchedule, GlobalHudMode, SyncMode, ThemeHudColors, TrayIconMode, WineInstallation,
    controller_prefs::GlyphStyle,
};

#[test]
fn default_settings_report_zero_changes() {
    let app = AppSettings::default();
    let idx = ChangedSettingsIndex::compute(&app);
    assert_eq!(idx.total_count(), 0);
    for sec in SettingsSection::ALL {
        assert!(!idx.has_section(sec), "unexpected change in {sec:?}");
    }
}

#[test]
fn implicit_window_state_and_toggle_itself_never_trigger_changes() {
    let mut app = AppSettings::default();
    app.ui.window_width = 1920.0;
    app.ui.window_height = 1080.0;
    app.ui.window_maximized = true;
    app.ui.window_x = Some(120.0);
    app.ui.window_y = Some(80.0);
    app.ui.window_display = "display-1".into();
    app.ui.sidebar_collapsed = true;
    app.ui.highlight_changed_settings = true;

    let idx = ChangedSettingsIndex::compute(&app);
    assert_eq!(idx.total_count(), 0);
    assert!(!idx.has_section(SettingsSection::Appearance));
}

#[test]
fn machine_paths_locale_runtime_and_non_tuning_panels_are_excluded() {
    let mut app = AppSettings {
        default_install_path: "/games/Heroic".into(),
        default_wine_prefix_dir: "/games/Heroic/Prefixes".into(),
        default_steam_path: "/custom/steam".into(),
        compat_tools_path: "/custom/compat".into(),
        ludusavi_path: "/usr/bin/ludusavi".into(),
        ludusavi_backup_path: "/custom/ludusavi".into(),
        ui_language: "pt_BR".into(),
        ..AppSettings::default()
    };
    app.game.wine_prefix = "/games/Heroic/Prefixes/shared".into();
    app.game.wine_version = WineInstallation {
        bin: "/opt/proton/proton".into(),
        name: "Proton-Custom".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    app.web_downloads.default_folder = "/custom/downloads".into();
    app.web_downloads.aria2_path = "/usr/bin/aria2c".into();
    app.backups.folder = "/custom/backups".into();
    app.game.replay.folder = "/custom/replays".into();
    app.hud.cached_theme_colors = Some(ThemeHudColors::default());
    app.sync.mode = SyncMode::Folder;
    app.sync.folder = "/sync".into();
    app.ui.tile_size = 14.5;
    app.controller.glyphs = GlyphStyle::Xbox;
    app.controller.game_remap_enabled = false;

    let idx = ChangedSettingsIndex::compute(&app);
    assert_eq!(idx.total_count(), 0);
    for sec in SettingsSection::ALL {
        assert!(!idx.has_section(sec), "unexpected change in {sec:?}");
    }
}

#[test]
fn dormant_child_settings_stay_quiet_until_parent_is_enabled() {
    let mut app = AppSettings {
        discord_rpc: false,
        discord_client_id: "123456789012345678".into(),
        ..AppSettings::default()
    };
    app.game.gamescope.enabled = Some(false);
    app.game.gamescope.upscale_method = "stretch".into();
    app.game.lsfg.enabled = false;
    app.game.lsfg.layer = "mako".into();
    app.game.enable_dxvk_fps_limit = false;
    app.game.dxvk_fps_cap = "60".into();

    let idx = ChangedSettingsIndex::compute(&app);
    assert_eq!(idx.total_count(), 0);

    // Once the parent feature is enabled, both parent and custom child count.
    app.discord_rpc = true;
    let idx_active = ChangedSettingsIndex::compute(&app);
    assert!(idx_active.has_section(SettingsSection::General));
    assert!(idx_active.has_subtab(SettingsSection::General, "integrations"));
    assert_eq!(idx_active.total_count(), 2);
}

#[test]
fn composite_fields_detect_and_reset_cleanly() {
    let mut app = AppSettings::default();
    app.set_tray_icon_mode(TrayIconMode::Silhouette);
    app.disable_animations = true;
    app.ui.system_accent = false;
    app.game.gamescope.enabled = Some(false);

    let snap = serde_json::to_value(&app).unwrap();
    let tray = registry::find("noTrayIcon").unwrap();
    let motion = registry::find("iroriUi.reduceMotion").unwrap();
    let accent = registry::find("iroriUi.accentColor").unwrap();
    let gs = registry::find("gamescope.iroriEnabled").unwrap();

    assert!(is_field_changed(tray, &app, &snap));
    assert!(is_field_changed(motion, &app, &snap));
    assert!(is_field_changed(accent, &app, &snap));
    // Explicitly storing `Some(false)` equals the effective default (`false`).
    assert!(!is_field_changed(gs, &app, &snap));

    let idx = ChangedSettingsIndex::compute_with_snapshot(&app, &snap);
    assert!(idx.has_section(SettingsSection::General));
    assert!(idx.has_subtab(SettingsSection::General, "app"));
    assert!(idx.has_section(SettingsSection::Appearance));

    assert!(reset_app_field(&mut app, "noTrayIcon"));
    assert!(reset_app_field(&mut app, "iroriUi.reduceMotion"));
    assert!(reset_app_field(&mut app, "iroriUi.accentColor"));
    assert_eq!(app.tray_icon_mode(), default_app().tray_icon_mode());
    assert!(!app.disable_animations && !app.ui.reduce_motion);
    assert!(app.ui.system_accent && app.ui.accent_color.is_empty());

    let idx_after = ChangedSettingsIndex::compute(&app);
    assert_eq!(idx_after.total_count(), 0);
}

#[test]
fn standalone_sections_backup_about_and_hud_are_indexed() {
    let mut app = AppSettings {
        check_for_app_updates: false,
        save_snapshots: 3,
        ..AppSettings::default()
    };
    app.backups.schedule = BackupSchedule::Daily;
    app.hud.mode = GlobalHudMode::IroriProfile;

    let idx = ChangedSettingsIndex::compute(&app);
    assert!(idx.has_section(SettingsSection::About));
    assert!(idx.has_section(SettingsSection::Backup));
    assert!(idx.has_subtab(SettingsSection::Backup, "saves"));
    assert!(idx.has_subtab(SettingsSection::Backup, "library"));
    assert!(!idx.has_subtab(SettingsSection::Backup, "sync"));
    let expected_hud = usize::from(irori_settings_schema::HudBackend::current().is_supported());
    assert_eq!(
        idx.has_section(SettingsSection::PerformanceHud),
        expected_hud == 1
    );
    assert_eq!(idx.total_count(), 3 + expected_hud);
}

#[test]
fn launch_programs_and_wine_manager_settings_are_indexed_and_reset() {
    let mut app = AppSettings::default();
    app.game
        .launch_programs
        .push(irori_settings_schema::LaunchProgram {
            path: "/bin/true".into(),
            ..irori_settings_schema::LaunchProgram::default()
        });
    app.download_proton_to_steam = !app.download_proton_to_steam;
    app.show_valve_proton = !app.show_valve_proton;
    app.proton_cpu_level = irori_settings_schema::ProtonCpuLevel::V3;

    let idx = ChangedSettingsIndex::compute(&app);
    assert!(idx.has_section(SettingsSection::GameDefaults));
    assert!(idx.has_subtab(SettingsSection::GameDefaults, "launch"));
    let expected_wine = if cfg!(target_os = "linux") { 3 } else { 0 };
    assert_eq!(
        idx.has_section(SettingsSection::WineManager),
        expected_wine > 0
    );
    assert_eq!(
        idx.has_subtab(SettingsSection::WineManager, "settings"),
        expected_wine > 0
    );
    assert_eq!(idx.total_count(), 1 + expected_wine);

    assert!(reset_app_field(&mut app, "panel.launch-programs"));
    assert!(app.game.launch_programs.is_empty());
}

#[test]
fn global_store_rules_and_programs_can_be_reset_in_either_order() {
    const STORE: &str = "panel.store-sandbox";
    const PROGRAMS: &str = "panel.launchPrograms";
    let changed = |s: &AppSettings, p: &str| {
        is_field_changed(
            crate::find(p).unwrap(),
            s,
            &serde_json::to_value(s).unwrap(),
        )
    };
    for (a, b) in [(STORE, PROGRAMS), (PROGRAMS, STORE)] {
        let mut app = AppSettings::default();
        app.ui.highlight_changed_settings = true;
        app.store_sandbox.insert(
            "gog".into(),
            irori_settings_schema::SandboxSettings {
                no_network: true,
                no_home: false,
            },
        );
        app.game
            .launch_programs
            .push(irori_settings_schema::LaunchProgram {
                path: "/opt/demo".into(),
                ..Default::default()
            });
        assert!(changed(&app, a) && changed(&app, b));
        assert!(reset_app_field(&mut app, a));
        assert!(!changed(&app, a));
        assert!(changed(&app, b));
        assert!(reset_app_field(&mut app, b));
        assert!(!changed(&app, b));
        assert!(app.ui.highlight_changed_settings);
    }
}

#[test]
fn backdrop_overrides_can_be_reset_independently_and_stay_dormant_without_art() {
    let mut app = AppSettings::default();
    app.big_picture.backdrop_blur = Some("soft".into());
    app.big_picture.backdrop_opacity = Some(100);
    let idx = ChangedSettingsIndex::compute(&app);
    assert!(idx.has_subtab(SettingsSection::General, "big-picture"));
    assert_eq!(idx.total_count(), 2);
    for background in ["gradient", "solid"] {
        app.ui.big_picture_backdrop = background.into();
        assert_eq!(ChangedSettingsIndex::compute(&app).total_count(), 0);
    }
    app.ui.big_picture_backdrop = "art".into();
    assert_eq!(ChangedSettingsIndex::compute(&app).total_count(), 2);
    assert!(reset_app_field(&mut app, "iroriBigPicture.backdropOpacity"));
    assert_eq!(app.big_picture.backdrop_opacity, None);
    assert_eq!(app.big_picture.backdrop_blur.as_deref(), Some("soft"));
    assert_eq!(ChangedSettingsIndex::compute(&app).total_count(), 1);
    assert!(reset_app_field(&mut app, "iroriBigPicture.backdropBlur"));
    assert_eq!(app.big_picture.backdrop_blur, None);
    assert_eq!(ChangedSettingsIndex::compute(&app).total_count(), 0);
}

#[test]
fn animated_artwork_setting_is_detected_and_resets_to_off() {
    let mut app = AppSettings::default();
    app.ui.animated_artwork = irori_settings_schema::settings::AnimatedArtworkMode::Always;
    let snap = serde_json::to_value(&app).unwrap();
    let spec = registry::find("iroriUi.animatedArtwork").unwrap();
    assert!(is_field_changed(spec, &app, &snap));
    assert!(reset_app_field(&mut app, "iroriUi.animatedArtwork"));
    assert_eq!(
        app.ui.animated_artwork,
        irori_settings_schema::settings::AnimatedArtworkMode::Off
    );
}

#[test]
fn drawer_sections_override_is_detected_and_resets_to_synced() {
    let spec = registry::find("panel.drawer-sections").expect("panel.drawer-sections");
    let mut app = AppSettings::default();
    let snap_def = serde_json::to_value(&app).unwrap();
    assert!(!is_field_changed(spec, &app, &snap_def));

    // Even an explicit empty override (custom all-visible) counts as customized.
    app.ui.drawer_hidden_sections = Some(Vec::new());
    let snap_empty = serde_json::to_value(&app).unwrap();
    assert!(is_field_changed(spec, &app, &snap_empty));

    app.ui.drawer_hidden_sections = Some(vec!["hltb".into(), "notes".into()]);
    let snap_custom = serde_json::to_value(&app).unwrap();
    assert!(is_field_changed(spec, &app, &snap_custom));

    assert!(reset_app_field(&mut app, "panel.drawer-sections"));
    assert_eq!(app.ui.drawer_hidden_sections, None);
    let snap_reset = serde_json::to_value(&app).unwrap();
    assert!(!is_field_changed(spec, &app, &snap_reset));
}
