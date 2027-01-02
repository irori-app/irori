//! Declarative form rules, visibility predicates, slider descriptors,
//! Gamescope draft staging, and Changed-view bucketing shared by
//! `irori-settings` and headless tests.

use std::collections::BTreeMap;

use irori_core::{GameInfo, HostPlatform, InstallPlatform, Runner};
use irori_settings_schema::{
    AmbientMediaPrefs, AppSettings, GameSettings, GameSettingsOverrides, UiPrefs, WineInstallation,
};
use serde_json::{Map, Value};

use crate::types::{CustomKind, FieldKind, FieldSection, FieldSpec, PanelKind};
use crate::value::bool_at;

/// Declarative descriptor for slider-backed settings fields (`FontSize` and `Percent`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderFieldSpec {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub reset_value: f32,
    /// When `true`, `None` in JSON renders as `"Auto"` and resets to `Value::Null`.
    pub optional_auto: bool,
    /// Fallback value when JSON holds `Null`/missing (e.g. `100.0` for auto opacity).
    pub null_fallback: f32,
}

/// Resolve the declarative [`SliderFieldSpec`] for a slider field `path` and `kind`.
pub fn slider_field_spec(path: &str, kind: CustomKind) -> SliderFieldSpec {
    let ui = UiPrefs::default();
    let ambient = AmbientMediaPrefs::default();
    let (min, max, step) = match kind {
        CustomKind::FontSize => (12.0, 24.0, 1.0),
        _ => (0.0, 100.0, 5.0),
    };
    let optional_auto = path == "iroriBigPicture.backdropOpacity";
    let reset_value = match path {
        "iroriUi.fontSize" => ui.font_size,
        "iroriUi.libraryBackgroundStrength" => ui.library_background_strength as f32,
        "iroriUi.heroBannerStrength" => ui.hero_banner_strength as f32,
        "iroriAmbientMedia.previewVolume" => ambient.preview_volume as f32,
        "iroriAmbientMedia.musicVolume" => ambient.music_volume as f32,
        "iroriBigPicture.backdropOpacity" => 100.0,
        _ => ui.library_background_dim as f32,
    };
    SliderFieldSpec {
        min,
        max,
        step,
        reset_value,
        optional_auto,
        null_fallback: if optional_auto { 100.0 } else { min },
    }
}

/// A slider's value as stored: percentages are whole numbers, sizes are not.
pub fn slider_json(path: &str, v: f32) -> Value {
    match crate::find(path).map(|f| f.kind) {
        Some(FieldKind::Custom(CustomKind::Percent)) => {
            Value::from(v.round().clamp(0., 100.) as u64)
        }
        _ => Value::from(v as f64),
    }
}

/// Staged Gamescope overrides used when detouring from `Changed` so unrelated
/// edits and inheritance survive rebase on commit.
#[derive(Default, Debug, Clone)]
pub struct GamescopeDraft {
    pub reset: bool,
    pub changes: BTreeMap<&'static str, Value>,
}

impl GamescopeDraft {
    pub fn stage(&mut self, path: &'static str, value: &Value) -> bool {
        if !path.starts_with("gamescope.")
            && !matches!(
                path,
                "enableFSR"
                    | "enableWineWayland"
                    | "enableDXVKFpsLimit"
                    | "DXVKFpsCap"
                    | "iroriFpsLimiter"
            )
        {
            return false;
        }
        self.changes.insert(path, value.clone());
        true
    }

    pub fn reset_group(&mut self) {
        self.reset = true;
        self.changes
            .retain(|path, _| !path.starts_with("gamescope."));
    }

    pub fn apply_to(&self, overrides: &mut GameSettingsOverrides) {
        if self.reset {
            overrides.reset("gamescope");
        }
        for (&path, value) in &self.changes {
            if let Some(key) = path.strip_prefix("gamescope.") {
                let gs = overrides
                    .0
                    .entry("gamescope")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(fields) = gs.as_object_mut() {
                    fields.insert(key.into(), value.clone());
                }
            } else {
                overrides.set(path, value.clone());
            }
        }
    }
}

/// Whether `path` belongs to the Wine translation-library group (DXVK/VKD3D/system libs).
pub fn is_wine_library_setting(path: &str) -> bool {
    matches!(
        path,
        "autoInstallDxvk"
            | "iroriDxvkVersion"
            | "autoInstallVkd3d"
            | "iroriVkd3dVersion"
            | "preferSystemLibs"
    )
}

/// Reorder a metadata source list by moving `key` to index `to`, returning
/// `None` if `key` is missing, already at `to`, or `to` is out of bounds.
pub fn moved_metadata_order(
    mut order: Vec<&'static str>,
    key: &str,
    to: usize,
) -> Option<Vec<&'static str>> {
    let from = order.iter().position(|source| *source == key)?;
    if from == to || to >= order.len() {
        return None;
    }
    let source = order.remove(from);
    order.insert(to, source);
    Some(order)
}

/// Whether a Wine or GPU field is a no-op for the game's selected build
/// (Wine-only DXVK/VKD3D/system-libs controls under Proton, or Proton-only
/// umu/SDL/upscaler-upgrade controls under plain Wine).
pub fn hidden_for_wine_kind(spec: &FieldSpec, wine: &WineInstallation) -> bool {
    if !wine.is_set() {
        return false;
    }
    if spec.section == FieldSection::Wine {
        let wine_only = is_wine_library_setting(spec.path);
        let proton_only = matches!(
            spec.path,
            "disableUMU" | "iroriUmuId" | "panel.umu" | "iroriProtonPreferSdl"
        );
        return if wine.is_proton() {
            wine_only
        } else {
            proton_only
        };
    }
    if spec.section == FieldSection::Gpu && !wine.is_proton() {
        return matches!(
            spec.path,
            "iroriDlssUpgrade" | "iroriDlssIndicator" | "iroriFsr4Upgrade" | "iroriXessUpgrade"
        );
    }
    false
}

/// Progressive disclosure for child display/upscaler/umu rows whose parent toggle is off.
pub fn hidden_for_parent_off(path: &str, snapshot: &Value) -> bool {
    let is_on = |k: &str| bool_at(snapshot, k);
    match path {
        "maxSharpness" => !is_on("enableFSR"),
        "iroriDlssIndicator" => !is_on("iroriDlssUpgrade"),
        // `disableUMU` is inverted in the UI: true means umu automatic fixes are OFF.
        "iroriUmuId" | "panel.umu" => is_on("disableUMU"),
        _ => false,
    }
}

/// Proton/DXVK-only fields that are a no-op on native Linux builds (including
/// native Linux Steam games).
fn is_proton_only_gpu_field(path: &str) -> bool {
    matches!(
        path,
        "enableWineWayland"
            | "enableHDR"
            | "iroriWineDpi"
            | "enableFSR"
            | "maxSharpness"
            | "iroriDlssUpgrade"
            | "iroriDlssIndicator"
            | "iroriFsr4Upgrade"
            | "iroriXessUpgrade"
            | "iroriNvidiaReflex"
    )
}

/// Whether a per-game field is inapplicable to the game's wine/native/runner
/// context during search. Keeps child fields whose parent toggle is currently
/// off searchable so users can discover dependent features.
pub fn hidden_for_search_context(
    spec: &FieldSpec,
    runner: Runner,
    native_game: bool,
    wine: &WineInstallation,
) -> bool {
    let wine_mismatch = if runner == Runner::Steam {
        native_game && is_proton_only_gpu_field(spec.path)
    } else {
        hidden_for_wine_kind(spec, wine) || (native_game && is_proton_only_gpu_field(spec.path))
    };
    wine_mismatch || hidden_for_launch_runner(spec, runner)
}

/// Whether a per-game field should be hidden by wine build kind, runner, or
/// an inactive parent toggle (when not explicitly overridden).
pub fn hidden_for_game_context(
    spec: &FieldSpec,
    runner: Runner,
    native_game: bool,
    wine: &WineInstallation,
    snapshot: &Value,
) -> bool {
    hidden_for_search_context(spec, runner, native_game, wine)
        || hidden_for_parent_off(spec.path, snapshot)
}

/// Whether `game` can use store-managed cloud saves on this host.
pub fn game_supports_cloud_saves(
    runner: Runner,
    game: Option<&GameInfo>,
    store_supports: bool,
) -> bool {
    game.is_some_and(|g| {
        store_supports
            && g.cloud_save_enabled
            && !(runner == Runner::Gog && g.installed_platform() == Some(InstallPlatform::Linux))
    })
}

/// Hide irrelevant store cloud-save controls and Ludusavi fields when backups
/// do not apply to the game.
pub fn hidden_for_saves_context(
    spec: &FieldSpec,
    runner: Runner,
    supports_cloud_saves: bool,
    offers_save_backups: bool,
) -> bool {
    if spec.section != FieldSection::CloudSaves {
        return false;
    }
    match spec.path {
        "autoSyncSaves" | "panel.sync-saves" => !supports_cloud_saves,
        "savesPath" => !supports_cloud_saves || runner != Runner::Legendary,
        "gogSaves" => !supports_cloud_saves || runner != Runner::Gog,
        "iroriLudusaviAutoBackup" | "iroriLudusaviInterval" | "panel.save-backups" => {
            !offers_save_backups
        }
        _ => false,
    }
}

/// Whether a store-specific Launch field is a no-op for `runner`.
fn hidden_for_launch_runner(spec: &FieldSpec, runner: Runner) -> bool {
    match spec.path {
        "offlineMode" => runner != Runner::Legendary,
        "ignoreGameUpdates" => !matches!(
            runner,
            Runner::Legendary
                | Runner::Gog
                | Runner::Nile
                | Runner::Zoom
                | Runner::Itch
                | Runner::GameJolt
                | Runner::BattleNet
        ),
        _ => false,
    }
}

/// Form target kind for pure visibility evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormTargetKind {
    App,
    Defaults,
    Game(Runner),
}

/// Read-only visibility flags extracted from `SettingsForm` for pure filtering.
pub struct BaseVisibilityCtx<'a> {
    pub target: &'a FormTargetKind,
    pub compact: bool,
    pub launchbox_visible: bool,
    pub artwork_backlog_visible: bool,
    pub removed_games_visible: bool,
    pub supports_optiscaler: bool,
    pub native: bool,
    pub steam_aurelia_launch: bool,
    pub is_changed_filter: bool,
    pub snapshot: &'a Value,
}

/// Evaluate target/runner/context visibility rules common to all `SettingsForm`
/// filter modes (before per-tab/search/changed filtering).
pub fn passes_base_field_visibility(f: &FieldSpec, ctx: &BaseVisibilityCtx<'_>) -> bool {
    let hidden_panel = match f.kind {
        FieldKind::Panel(PanelKind::LaunchBox) => ctx.compact && !ctx.launchbox_visible,
        FieldKind::Panel(PanelKind::ArtworkBacklog) => ctx.compact && !ctx.artwork_backlog_visible,
        FieldKind::Panel(PanelKind::RemovedGames) => !ctx.removed_games_visible,
        _ => false,
    };
    if hidden_panel {
        return false;
    }
    if matches!(f.kind, FieldKind::Panel(PanelKind::StoreSandbox))
        && !matches!(ctx.target, FormTargetKind::Defaults)
    {
        return false;
    }
    let game_runner = match ctx.target {
        FormTargetKind::Game(r) => Some(r),
        _ => None,
    };
    if matches!(f.kind, FieldKind::Panel(PanelKind::SteamLaunchOptions))
        && !matches!(game_runner, Some(Runner::Steam))
    {
        return false;
    }
    if f.path == "iroriAureliaSteamMode" && !matches!(game_runner, Some(Runner::Steam)) {
        return false;
    }
    if f.path == "iroriGogLaunchMode" && !matches!(game_runner, Some(Runner::Gog)) {
        return false;
    }
    if matches!(f.kind, FieldKind::Panel(PanelKind::Optiscaler))
        && game_runner.is_some()
        && !ctx.supports_optiscaler
    {
        return false;
    }
    if matches!(ctx.target, FormTargetKind::Defaults)
        && let Some(parent) = crate::layout::legacy_graphics_parent(f)
        && !bool_at(ctx.snapshot, parent)
    {
        return false;
    }
    if game_runner.is_some() && f.group == "settings.group.frame_generation" {
        return false;
    }
    if f.native_only && game_runner.is_some() && !ctx.native {
        return false;
    }
    if matches!(game_runner, Some(Runner::Emulation))
        && matches!(
            f.path,
            "panel.launchPresets"
                | "targetExe"
                | "iroriBypassLauncher"
                | "steamRuntime"
                | "iroriSteamOverlay"
                | "iroriSteamAppId"
                | "panel.howItStarts"
        )
        && !ctx.is_changed_filter
    {
        return false;
    }
    if game_runner.is_some()
        && f.section == FieldSection::Wine
        && f.path != "iroriNoWine"
        && bool_at(ctx.snapshot, "iroriNoWine")
    {
        return false;
    }
    if matches!(game_runner, Some(Runner::Steam))
        && !f.applies_to_steam_for(ctx.steam_aurelia_launch)
    {
        return false;
    }
    true
}

/// Grouping bucket for `Game Settings -> Changed` override cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedBucket {
    Wine,
    DisplayPerf,
    Upscaling,
    Hud,
    Gamescope,
    Launch,
    CloudSaves,
    Artwork,
    Other,
}

impl ChangedBucket {
    pub fn of(spec: &FieldSpec) -> Self {
        if spec.path.starts_with("gamescope.") {
            return Self::Gamescope;
        }
        if matches!(spec.path, "enableDXVKFpsLimit" | "DXVKFpsCap") {
            return Self::Hud;
        }
        if crate::layout::game_subtab_of(spec) == Some("upscalers") {
            return Self::Upscaling;
        }
        match spec.section {
            FieldSection::Wine => Self::Wine,
            FieldSection::Performance | FieldSection::Gpu => Self::DisplayPerf,
            FieldSection::Launch => Self::Launch,
            FieldSection::CloudSaves => Self::CloudSaves,
            FieldSection::Artwork => Self::Artwork,
            _ => Self::Other,
        }
    }
}

/// Per-store sandbox toggle flag edited in `Settings > Game defaults > Launch > Sandbox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreSandboxFlag {
    NoNetwork,
    NoHome,
}

/// Supported storefronts shown in the per-store sandbox defaults panel for `host`.
pub fn supported_sandbox_runners_for(host: HostPlatform) -> Vec<Runner> {
    Runner::ALL
        .into_iter()
        .filter(|runner| irori_runtime::sandbox::applies_to_on(host, runner))
        .collect()
}

/// Supported storefronts shown in the per-store sandbox defaults panel.
pub fn supported_sandbox_runners() -> Vec<Runner> {
    supported_sandbox_runners_for(HostPlatform::current())
}

/// Toggle one per-store sandbox flag in `app.store_sandbox`.
pub fn toggle_store_sandbox(
    app: &mut AppSettings,
    runner: Runner,
    flag: StoreSandboxFlag,
    checked: bool,
) {
    let mut entry = app.store_sandbox_for(&runner);
    match flag {
        StoreSandboxFlag::NoNetwork => entry.no_network = checked,
        StoreSandboxFlag::NoHome => entry.no_home = checked,
    }
    app.store_sandbox.insert(runner.id().to_string(), entry);
}

/// Remove per-store sandbox overrides for `runner`.
pub fn reset_store_sandbox(app: &mut AppSettings, runner: Runner) {
    app.store_sandbox.remove(runner.id());
}

/// Role hint for formatting a detected executable in the 1-click Executable menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExeMenuRole {
    DirectGame,
    ModLoader,
    Editor,
    SecondaryLauncher,
    Other,
}

/// Format a detected executable candidate label for the 1-click Executable menu.
pub fn exe_candidate_label(
    relative: &str,
    is_store_default: bool,
    role: ExeMenuRole,
) -> gpui_kit::SharedString {
    if is_store_default {
        return irori_ui::i18n::t_args("settings.exe_menu.store_default", &[("path", relative)]);
    }
    match role {
        ExeMenuRole::DirectGame => {
            irori_ui::i18n::t_args("settings.exe_menu.direct_game", &[("path", relative)])
        }
        ExeMenuRole::ModLoader => {
            irori_ui::i18n::t_args("settings.exe_menu.mod_loader", &[("path", relative)])
        }
        ExeMenuRole::Editor => {
            irori_ui::i18n::t_args("settings.exe_menu.editor", &[("path", relative)])
        }
        ExeMenuRole::SecondaryLauncher => irori_ui::i18n::t_args(
            "settings.exe_menu.secondary_launcher",
            &[("path", relative)],
        ),
        ExeMenuRole::Other => relative.to_string().into(),
    }
}

/// Format live help text for `iroriBypassLauncher` (returns `None` when off and
/// no secondary launcher was detected to keep zero clutter).
pub fn bypass_launcher_help(
    detected_direct: Option<(&str, &str)>,
    detected_flag: Option<(&str, &str)>,
    enabled: bool,
) -> Option<gpui_kit::SharedString> {
    if let Some((launcher, direct)) = detected_direct {
        return Some(irori_ui::i18n::t_args(
            "settings.field.bypass_launcher.detected",
            &[("launcher", launcher), ("direct", direct)],
        ));
    }
    if let Some((launcher, flag)) = detected_flag {
        return Some(irori_ui::i18n::t_args(
            "settings.field.bypass_launcher.detected_flag",
            &[("launcher", launcher), ("flag", flag)],
        ));
    }
    enabled.then(|| irori_ui::i18n::t("settings.field.bypass_launcher.none_detected"))
}

/// "(key, label)" pairs for a tool-version picker ("Latest", missing current, tags).
pub fn tool_version_pairs(current: &str, tags: &[String]) -> Vec<(String, gpui_kit::SharedString)> {
    let mut out = vec![(
        String::new(),
        irori_ui::i18n::t("settings.tool_version.latest"),
    )];
    if !current.is_empty() && !tags.iter().any(|t| t == current) {
        out.push((current.to_string(), current.to_string().into()));
    }
    out.extend(tags.iter().map(|t| (t.clone(), t.clone().into())));
    out
}

/// "(slot, label)" pairs for the Linux GPU picker ("System choice", adapters, missing slot).
pub fn gpu_choice_pairs(
    graphics: Option<&irori_runtime::graphics::HostGraphics>,
    current: &str,
) -> Vec<(String, gpui_kit::SharedString)> {
    let mut out = vec![(
        String::new(),
        irori_ui::i18n::t("settings.gpu.system_choice"),
    )];
    let cards = graphics.map_or(&[][..], |g| &g.adapters[..]);
    out.extend(cards.iter().map(|card| {
        let label = if card.boot_vga {
            irori_ui::i18n::t_args(
                "settings.gpu.card_desktop",
                &[("name", &card.name()), ("slot", &card.slot)],
            )
        } else {
            irori_ui::i18n::t_args(
                "settings.gpu.card",
                &[("name", &card.name()), ("slot", &card.slot)],
            )
        };
        (card.slot.clone(), label)
    }));
    if !current.is_empty() && !cards.iter().any(|c| c.slot == current) {
        let label = if graphics.is_some() {
            irori_ui::i18n::t_args("settings.gpu.card_missing", &[("slot", current)])
        } else {
            current.to_string().into()
        };
        out.push((current.to_string(), label));
    }
    out
}

/// Display label for one entry in the Wine prefix picker menu.
pub fn prefix_menu_label(
    path: &str,
    name: Option<&str>,
    games: &[String],
) -> gpui_kit::SharedString {
    let display = match name {
        Some(n) if !n.is_empty() => format!("{n} ({path})"),
        _ => path.to_string(),
    };
    match games {
        [] => display.into(),
        list => irori_ui::i18n::t_args(
            "settings.prefix_menu.used_by",
            &[("path", &display), ("games", &list.join(", "))],
        ),
    }
}

/// Returns effective `GameSettings` defaults for `runner` with per-store
/// `iroriStoreSandbox` overlaid onto `sandbox` (used by `FormTarget::Game`).
pub fn game_defaults_for(app: &AppSettings, runner: Runner) -> GameSettings {
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(&runner);
    defaults
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_field_spec_covers_font_size_and_optional_opacity() {
        let font = slider_field_spec("iroriUi.fontSize", CustomKind::FontSize);
        assert_eq!((font.min, font.max, font.step), (12.0, 24.0, 1.0));
        assert!(!font.optional_auto);

        let opacity = slider_field_spec("iroriBigPicture.backdropOpacity", CustomKind::Percent);
        assert!(opacity.optional_auto);
        assert_eq!(opacity.reset_value, 100.0);
        assert_eq!(opacity.null_fallback, 100.0);
    }

    #[test]
    fn gamescope_draft_stages_and_resets_only_gamescope_keys() {
        let mut draft = GamescopeDraft::default();
        assert!(draft.stage("gamescope.width", &Value::from("1920")));
        assert!(draft.stage("enableFSR", &Value::from(true)));
        assert!(!draft.stage("unrelatedKey", &Value::from(1)));

        draft.reset_group();
        let mut overrides = GameSettingsOverrides::default();
        overrides.set("gamescope", serde_json::json!({"fpsLimiter": "60"}));
        draft.apply_to(&mut overrides);
        assert!(!overrides.is_overridden("gamescope"));
        assert_eq!(overrides.0.get("enableFSR"), Some(&Value::from(true)));
    }

    #[test]
    fn moved_metadata_order_reorders_valid_indices_only() {
        let order = vec!["Store", "IGDB", "SteamGridDB"];
        assert_eq!(
            moved_metadata_order(order.clone(), "SteamGridDB", 0),
            Some(vec!["SteamGridDB", "Store", "IGDB"])
        );
        assert_eq!(moved_metadata_order(order.clone(), "Store", 0), None);
        assert_eq!(moved_metadata_order(order, "Store", 99), None);
    }
}
