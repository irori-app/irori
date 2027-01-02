//! Detection and single-field reset for global application settings that differ
//! from Irori's defaults (`AppSettings::default()`).
//!
//! `AppSettings::default()` and its JSON representation are computed once per
//! process via `LazyLock`, so highlighting changed settings never probes the
//! filesystem or re-serializes defaults during rendering.

use std::collections::HashSet;
use std::sync::LazyLock;

use irori_settings_schema::settings::AppSettings;
use serde_json::Value;

use crate::sections::SettingsSection;
use crate::value::{bool_at, get_path, with_path};
use crate::{self as registry, FieldKind, FieldSection, FieldSpec, PanelKind, Scope, TextKind};

static DEFAULT_APP: LazyLock<AppSettings> = LazyLock::new(AppSettings::default);
static DEFAULT_APP_JSON: LazyLock<Value> =
    LazyLock::new(|| serde_json::to_value(&*DEFAULT_APP).unwrap_or_default());

/// Process-wide cached `AppSettings::default()`.
pub fn default_app() -> &'static AppSettings {
    &DEFAULT_APP
}

/// Process-wide cached JSON representation of `AppSettings::default()`.
pub fn default_app_json() -> &'static Value {
    &DEFAULT_APP_JSON
}

fn count_true(flags: &[bool]) -> usize {
    flags.iter().filter(|&&b| b).count()
}

fn achievement_details_changed(app: &AppSettings) -> bool {
    let (a, d) = (&app.achievement_toast, &default_app().achievement_toast);
    (
        a.mode,
        a.place,
        a.sound,
        a.over_native_overlays,
        a.show_game,
        a.show_description,
        a.show_rarity,
        a.show_progress,
        a.show_points,
        a.show_group,
        a.show_kind,
    ) != (
        d.mode,
        d.place,
        d.sound,
        d.over_native_overlays,
        d.show_game,
        d.show_description,
        d.show_rarity,
        d.show_progress,
        d.show_points,
        d.show_group,
        d.show_kind,
    )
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
/// Excludes machine folders, local tool paths, `wineVersion`, onboarding locale,
/// credentials, actions, non-tuning panels, and dormant child fields.
pub fn is_field_changed(spec: &FieldSpec, app: &AppSettings, snapshot: &Value) -> bool {
    if is_excluded_from_changed(spec) || crate::layout::is_hidden_by_parent(spec, snapshot) {
        return false;
    }
    let (def, def_json) = (default_app(), default_app_json());
    match spec.kind {
        FieldKind::Panel(PanelKind::AchievementDetails) => {
            app.achievement_notices && achievement_details_changed(app)
        }
        FieldKind::Panel(PanelKind::DefaultDetailRows) => !app.ui.hidden_detail_rows.is_empty(),
        FieldKind::Panel(PanelKind::StoreSandbox) => !app.store_sandbox.is_empty(),
        FieldKind::Panel(PanelKind::WebDebrid) => {
            app.web_downloads.debrid_provider != def.web_downloads.debrid_provider
        }
        FieldKind::Panel(PanelKind::LaunchPrograms) => !app.game.launch_programs.is_empty(),
        FieldKind::Panel(_) => false,
        _ => match spec.path {
            "iroriUi.bigPictureScale" => !app.ui.big_picture_scale_auto,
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
pub fn reset_app_field(app: &mut AppSettings, path: &str) -> bool {
    let (def, prev) = (default_app(), app.clone());
    match path {
        "iroriUi.bigPictureScale" => {
            app.ui.big_picture_scale = def.ui.big_picture_scale;
            app.ui.big_picture_scale_auto = def.ui.big_picture_scale_auto;
        }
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
        "gamescope.iroriEnabled" => app.game.gamescope.enabled = def.game.gamescope.enabled,
        "panel.achievement-details" => {
            let (a, d) = (&mut app.achievement_toast, &def.achievement_toast);
            a.mode = d.mode;
            a.place = d.place;
            a.sound = d.sound;
            a.over_native_overlays = d.over_native_overlays;
            a.show_game = d.show_game;
            a.show_description = d.show_description;
            a.show_rarity = d.show_rarity;
            a.show_progress = d.show_progress;
            a.show_points = d.show_points;
            a.show_group = d.show_group;
            a.show_kind = d.show_kind;
        }
        "panel.default-detail-rows" => app.ui.hidden_detail_rows.clear(),
        "panel.store-sandbox" => app.store_sandbox.clear(),
        "panel.web-debrid" => {
            app.web_downloads.debrid_provider = def.web_downloads.debrid_provider;
            app.web_downloads.debrid_clean_remote = def.web_downloads.debrid_clean_remote;
        }
        "panel.launchPrograms" | "panel.launch-programs" => app.game.launch_programs.clear(),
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
pub fn hud_changed(app: &AppSettings) -> bool {
    match irori_settings_schema::HudBackend::current() {
        irori_settings_schema::HudBackend::Unsupported => false,
        irori_settings_schema::HudBackend::MangoHud => {
            app.hud.mode != irori_settings_schema::GlobalHudMode::Off
                || app.game.show_mangohud
                || app.game.show_fps
        }
        irori_settings_schema::HudBackend::MetalHud => {
            app.hud.mode == irori_settings_schema::GlobalHudMode::IroriProfile || app.game.show_fps
        }
        irori_settings_schema::HudBackend::Rtss => {
            app.hud.mode == irori_settings_schema::GlobalHudMode::IroriProfile
        }
    }
}

/// Count changed settings inside `Saves & backup -> Game saves`.
/// Excludes local tool/folder paths (`ludusavi_path`, `ludusavi_backup_path`).
pub fn backup_saves_changed_count(app: &AppSettings) -> usize {
    let d = default_app();
    count_true(&[
        app.game.auto_sync_saves != d.game.auto_sync_saves,
        app.save_snapshots != d.save_snapshots,
        app.game.ludusavi_auto_backup != d.game.ludusavi_auto_backup,
        app.game.ludusavi_interval != d.game.ludusavi_interval,
        app.ludusavi_full_limit != d.ludusavi_full_limit
            || app.ludusavi_differential_limit.trim() != d.ludusavi_differential_limit.trim(),
    ])
}

/// Count changed settings inside `Saves & backup -> Library backup`.
/// Excludes the custom backup folder path (machine layout, already has its own
/// "Use default folder" control).
pub fn backup_library_changed_count(app: &AppSettings) -> usize {
    let (b, d) = (&app.backups, &default_app().backups);
    count_true(&[
        b.schedule != d.schedule,
        b.keep != d.keep,
        b.before_updates != d.before_updates,
        (
            b.settings,
            b.game_settings,
            b.library,
            b.playtime,
            b.installs,
            b.art,
        ) != (
            d.settings,
            d.game_settings,
            d.library,
            d.playtime,
            d.installs,
            d.art,
        ),
    ])
}

/// Cached summary of which `Route::Settings` sections and sub-tabs currently
/// contain at least one non-default setting.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChangedSettingsIndex {
    sections: HashSet<SettingsSection>,
    subtabs: HashSet<(SettingsSection, &'static str)>,
    total_count: usize,
}

impl ChangedSettingsIndex {
    fn record(&mut self, section: SettingsSection, tab: Option<&'static str>, count: usize) {
        if count == 0 {
            return;
        }
        self.sections.insert(section);
        if let Some(tab) = tab {
            self.subtabs.insert((section, tab));
        }
        self.total_count += count;
    }

    /// Recompute changed sections, sub-tabs, and total count from `app`.
    pub fn compute(app: &AppSettings) -> Self {
        let snapshot = serde_json::to_value(app).unwrap_or_default();
        Self::compute_with_snapshot(app, &snapshot)
    }

    pub fn compute_with_snapshot(app: &AppSettings, snapshot: &Value) -> Self {
        let mut index = Self::default();
        for spec in registry::FIELDS {
            if !spec.supported_on_host()
                || spec.scope == Scope::GameOnly
                || matches!(spec.section, FieldSection::Saves | FieldSection::CloudSaves)
                || !is_field_changed(spec, app, snapshot)
            {
                continue;
            }
            let (section, tab) = SettingsSection::home_for_spec(spec);
            index.record(section, tab, 1);
        }

        let def = default_app();
        index.record(
            SettingsSection::PerformanceHud,
            None,
            usize::from(hud_changed(app)),
        );
        index.record(
            SettingsSection::Backup,
            Some("saves"),
            backup_saves_changed_count(app),
        );
        index.record(
            SettingsSection::Backup,
            Some("library"),
            backup_library_changed_count(app),
        );
        index.record(
            SettingsSection::About,
            None,
            usize::from(app.check_for_app_updates != def.check_for_app_updates),
        );
        // `showValveProton` and `iroriProtonCpuLevel` are already counted via
        // `registry::FIELDS` (mapped to `WineManager` in `home_for_spec`);
        // `download_proton_to_steam` lives only in `WineManagerView`.
        index.record(
            SettingsSection::WineManager,
            Some("settings"),
            usize::from(
                cfg!(target_os = "linux")
                    && app.download_proton_to_steam != def.download_proton_to_steam,
            ),
        );
        index
    }

    pub fn has_section(&self, section: SettingsSection) -> bool {
        self.sections.contains(&section)
    }

    pub fn has_subtab(&self, section: SettingsSection, tab: &str) -> bool {
        self.subtabs.contains(&(section, tab))
    }

    pub fn total_count(&self) -> usize {
        self.total_count
    }
}

#[cfg(test)]
mod tests;
