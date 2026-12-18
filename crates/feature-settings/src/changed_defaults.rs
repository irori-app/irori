//! Detection and single-field reset for global application settings that differ
//! from Irori's defaults (`AppSettings::default()`).
//!
//! `AppSettings::default()` and its JSON representation are computed once per
//! process via `LazyLock`, so highlighting changed settings never probes the
//! filesystem or re-serializes defaults during rendering.

use std::collections::HashSet;
use std::sync::LazyLock;

use irori_core::settings::AppSettings;
use serde_json::Value;

use crate::registry::{self, FieldKind, FieldSection, FieldSpec, PanelKind, Scope, TextKind};
use crate::value::{bool_at, get_path, with_path};
use crate::view::SettingsSection;

static DEFAULT_APP: LazyLock<AppSettings> = LazyLock::new(AppSettings::default);
static DEFAULT_APP_JSON: LazyLock<Value> =
    LazyLock::new(|| serde_json::to_value(&*DEFAULT_APP).unwrap_or_default());

/// Process-wide cached `AppSettings::default()`.
pub(crate) fn default_app() -> &'static AppSettings {
    &DEFAULT_APP
}

/// Process-wide cached JSON representation of `AppSettings::default()`.
pub(crate) fn default_app_json() -> &'static Value {
    &DEFAULT_APP_JSON
}

fn achievement_details_changed(app: &AppSettings) -> bool {
    let a = &app.achievement_toast;
    let d = &default_app().achievement_toast;
    a.show_game != d.show_game
        || a.show_description != d.show_description
        || a.show_rarity != d.show_rarity
        || a.show_progress != d.show_progress
        || a.show_points != d.show_points
}

/// Fields that represent machine layout, local tool paths, or onboarding
/// locale choices rather than tunable behavior defaults.
fn is_excluded_from_changed(spec: &FieldSpec) -> bool {
    matches!(
        spec.kind,
        FieldKind::Action(_) | FieldKind::Text(TextKind::Directory | TextKind::Secret)
    ) || matches!(
        spec.path,
        "uiLanguage"
            | "wineVersion"
            | "iroriWebDownloads.aria2Path"
            | "iroriLudusaviPath"
            | "iroriUi.wallpaperColorsFile"
            | "iroriUi.libraryBackgroundPicture"
    )
}

/// Whether `spec` currently differs from Irori's default in `app` / `snapshot`.
///
/// Excludes:
/// - machine folders, local tool/binary paths, and `wineVersion` (required local runtime);
/// - onboarding language (`uiLanguage`), credentials, and one-shot actions;
/// - navigation shortcuts, diagnostic cards, and user-created collections whose
///   1-click reset would be confusing or destructive;
/// - dormant child fields whose parent feature is currently turned off.
pub(crate) fn is_field_changed(spec: &FieldSpec, app: &AppSettings, snapshot: &Value) -> bool {
    if is_excluded_from_changed(spec) || crate::layout::is_hidden_by_parent(spec, snapshot) {
        return false;
    }
    let def = default_app();
    let def_json = default_app_json();
    match spec.kind {
        FieldKind::Panel(kind) => match kind {
            PanelKind::AchievementDetails => achievement_details_changed(app),
            PanelKind::StoreSandbox => !app.store_sandbox.is_empty(),
            PanelKind::WebDebrid => {
                app.web_downloads.debrid_provider != def.web_downloads.debrid_provider
            }
            _ => false,
        },
        _ => match spec.path {
            "noTrayIcon" => app.tray_icon_mode() != def.tray_icon_mode(),
            "iroriUi.reduceMotion" => app.ui.reduce_motion || app.disable_animations,
            "iroriUi.accentColor" => {
                !app.ui.system_accent || !app.ui.accent_color.trim().is_empty()
            }
            "iroriUi.fontSize" => (app.ui.font_size - def.ui.font_size).abs() > 1e-4,
            "gamescope.iroriEnabled" => {
                bool_at(snapshot, "gamescope.iroriEnabled")
                    != bool_at(def_json, "gamescope.iroriEnabled")
            }
            _ => get_path(snapshot, spec.path) != get_path(def_json, spec.path),
        },
    }
}

/// Reset a single application or game-default field (or panel-backed setting
/// group) back to `AppSettings::default()`. Returns `true` if `app` changed.
pub(crate) fn reset_app_field(app: &mut AppSettings, path: &str) -> bool {
    let def = default_app();
    let prev = app.clone();
    match path {
        "noTrayIcon" => app.set_tray_icon_mode(def.tray_icon_mode()),
        "iroriUi.reduceMotion" => {
            app.ui.reduce_motion = def.ui.reduce_motion;
            app.disable_animations = def.disable_animations;
        }
        "iroriUi.startMaximized" => {
            app.ui.start_maximized = def.ui.start_maximized;
            app.ui.window_maximized = false;
        }
        "iroriUi.accentColor" => {
            app.ui.accent_color = def.ui.accent_color.clone();
            app.ui.system_accent = def.ui.system_accent;
        }
        "gamescope.iroriEnabled" => {
            app.game.gamescope.enabled = def.game.gamescope.enabled;
        }
        "panel.achievement-details" => {
            app.achievement_toast.show_game = def.achievement_toast.show_game;
            app.achievement_toast.show_description = def.achievement_toast.show_description;
            app.achievement_toast.show_rarity = def.achievement_toast.show_rarity;
            app.achievement_toast.show_progress = def.achievement_toast.show_progress;
            app.achievement_toast.show_points = def.achievement_toast.show_points;
        }
        "panel.store-sandbox" => {
            app.store_sandbox.clear();
        }
        "panel.web-debrid" => {
            app.web_downloads.debrid_provider = def.web_downloads.debrid_provider;
            app.web_downloads.debrid_clean_remote = def.web_downloads.debrid_clean_remote;
        }
        _ => {
            if let Some(default_val) = get_path(default_app_json(), path).cloned()
                && let Ok(next) = with_path(app, path, default_val)
            {
                *app = next;
            }
        }
    }
    *app != prev
}

/// Whether the global Performance HUD is enabled (differing from the `Off`
/// default). Ignores auto-cached theme colors (`cached_theme_colors`) and
/// dormant profile fields while the global HUD is off.
pub(crate) fn hud_changed(app: &AppSettings) -> bool {
    match irori_core::HudBackend::current() {
        irori_core::HudBackend::Unsupported => false,
        irori_core::HudBackend::MangoHud => {
            app.hud.mode != irori_core::GlobalHudMode::Off || app.game.show_mangohud
        }
        irori_core::HudBackend::MetalHud => {
            app.hud.mode == irori_core::GlobalHudMode::IroriProfile || app.game.show_fps
        }
        irori_core::HudBackend::Rtss => app.hud.mode == irori_core::GlobalHudMode::IroriProfile,
    }
}

/// Count changed settings inside `Saves & backup -> Game saves`.
/// Excludes local tool/folder paths (`ludusavi_path`, `ludusavi_backup_path`).
pub(crate) fn backup_saves_changed_count(app: &AppSettings) -> usize {
    let def = default_app();
    let mut n = 0;
    if app.game.auto_sync_saves != def.game.auto_sync_saves {
        n += 1;
    }
    if app.save_snapshots != def.save_snapshots {
        n += 1;
    }
    if app.game.ludusavi_auto_backup != def.game.ludusavi_auto_backup {
        n += 1;
    }
    if app.game.ludusavi_interval != def.game.ludusavi_interval {
        n += 1;
    }
    if app.ludusavi_full_limit != def.ludusavi_full_limit
        || app.ludusavi_differential_limit.trim() != def.ludusavi_differential_limit.trim()
    {
        n += 1;
    }
    n
}

/// Count changed settings inside `Saves & backup -> Library backup`.
/// Excludes the custom backup folder path (machine layout, already has its own
/// "Use default folder" control).
pub(crate) fn backup_library_changed_count(app: &AppSettings) -> usize {
    let (b, d) = (&app.backups, &default_app().backups);
    let mut n = 0;
    if b.schedule != d.schedule {
        n += 1;
    }
    if b.keep != d.keep {
        n += 1;
    }
    if b.before_updates != d.before_updates {
        n += 1;
    }
    if b.settings != d.settings
        || b.game_settings != d.game_settings
        || b.library != d.library
        || b.playtime != d.playtime
        || b.installs != d.installs
        || b.art != d.art
    {
        n += 1;
    }
    n
}

/// Cached summary of which `Route::Settings` sections and sub-tabs currently
/// contain at least one non-default setting.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ChangedSettingsIndex {
    sections: HashSet<SettingsSection>,
    subtabs: HashSet<(SettingsSection, &'static str)>,
    total_count: usize,
}

impl ChangedSettingsIndex {
    /// Recompute changed sections, sub-tabs, and total count from `app`.
    pub(crate) fn compute(app: &AppSettings) -> Self {
        let snapshot = serde_json::to_value(app).unwrap_or_default();
        Self::compute_with_snapshot(app, &snapshot)
    }

    pub(crate) fn compute_with_snapshot(app: &AppSettings, snapshot: &Value) -> Self {
        let mut index = Self::default();
        for spec in registry::FIELDS {
            if !spec.supported_on_host()
                || spec.scope == Scope::GameOnly
                || matches!(spec.section, FieldSection::Saves | FieldSection::CloudSaves)
            {
                continue;
            }
            if !is_field_changed(spec, app, snapshot) {
                continue;
            }
            let (section, tab) = SettingsSection::home_for_spec(spec);
            index.sections.insert(section);
            if let Some(tab) = tab {
                index.subtabs.insert((section, tab));
            }
            index.total_count += 1;
        }

        if hud_changed(app) {
            index.sections.insert(SettingsSection::PerformanceHud);
            index.total_count += 1;
        }

        let saves_n = backup_saves_changed_count(app);
        if saves_n > 0 {
            index.sections.insert(SettingsSection::Backup);
            index.subtabs.insert((SettingsSection::Backup, "saves"));
            index.total_count += saves_n;
        }
        let lib_n = backup_library_changed_count(app);
        if lib_n > 0 {
            index.sections.insert(SettingsSection::Backup);
            index.subtabs.insert((SettingsSection::Backup, "library"));
            index.total_count += lib_n;
        }

        if app.check_for_app_updates != default_app().check_for_app_updates {
            index.sections.insert(SettingsSection::About);
            index.total_count += 1;
        }
        if cfg!(target_os = "linux")
            && app.download_proton_to_steam != default_app().download_proton_to_steam
        {
            index.sections.insert(SettingsSection::WineManager);
            index.total_count += 1;
        }

        index
    }

    pub(crate) fn has_section(&self, section: SettingsSection) -> bool {
        self.sections.contains(&section)
    }

    pub(crate) fn has_subtab(&self, section: SettingsSection, tab: &str) -> bool {
        self.subtabs.contains(&(section, tab))
    }

    pub(crate) fn total_count(&self) -> usize {
        self.total_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::controller_prefs::GlyphStyle;
    use irori_core::{
        BackupSchedule, GlobalHudMode, SyncMode, ThemeHudColors, TrayIconMode, WineInstallation,
        WineKind,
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
        let expected_hud = usize::from(irori_core::HudBackend::current().is_supported());
        assert_eq!(
            idx.has_section(SettingsSection::PerformanceHud),
            expected_hud == 1
        );
        assert_eq!(idx.total_count(), 3 + expected_hud);
    }
}
