//! The settings form: renders registry fields bound to one settings target
//! and persists edits through the settings service.

mod actions;
mod bento;
mod changed_view;
mod compact;
mod control_helpers;
mod controls;
mod disclosures;
mod frame_rate;
mod gamescope;
mod github;
mod hud_host;
mod launch_layout;
mod launch_right;
mod loaders;
mod media;
mod mutations;
mod panels;
mod performance;
mod preferences;
mod render;
mod render_controls;
mod render_custom;
mod render_pairs;
mod saves_layout;
mod search_render;
#[cfg(test)]
mod tests;
pub(crate) mod wave_card;
mod wine_tuning;

#[derive(Clone, Copy)]
pub(crate) enum PrefixAction {
    Folder,
    Create,
    Winecfg,
    Regedit,
    Run,
    Winetricks,
    Manage,
    Backups,
    Dx(irori_runtime::DxTool, bool),
    Shaders,
    Stop,
}
impl EventEmitter<PrefixAction> for SettingsForm {}

pub(crate) use actions::{open_config_folder, open_existing_directory};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::alert::Alert;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::select::SelectState;
use gpui_kit::component::slider::SliderState;
use gpui_kit::{
    AnyView, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div,
};
use irori_core::GameId;
use irori_runtime::discovery::WineSource;
use irori_runtime::graphics::HostGraphics;
use irori_settings_schema::{GameSettings, WineInstallation};
use irori_ui::hooks::{ControllerTestHandle, OptiscalerHandle};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};
use serde_json::Value;

use crate::i18n::LanguageStamp;
use crate::registry::{self, ActionKind, CustomKind, FieldSection, FieldSpec};
use crate::widgets::muted;

/// Whether `game` is installed as this system's own build: native Linux
/// on Linux, a Mac build on macOS.
fn is_native(game: Option<&irori_core::GameInfo>) -> bool {
    game.and_then(|g| g.installed_platform()) == Some(irori_core::HostPlatform::current().native())
}

/// What a form edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormTarget {
    /// Application-wide fields (General, Appearance, Advanced).
    App,
    /// Launch settings every game inherits (`AppSettings::game`).
    Defaults,
    /// One game's sparse overrides on top of the defaults.
    Game(GameId),
}

/// Which fields a form shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FormFilter {
    Sections(Vec<FieldSection>),
    Query(String),
    /// Only the fields the game changes from the defaults, every section.
    Changed,
}

/// Select item: a stable key and a label.
pub(crate) use irori_ui::settings_widgets::ChoiceItem;

type ChoiceState = Entity<SelectState<Vec<ChoiceItem>>>;

/// Two-input row editor for env vars, wrappers and GOG save locations.
struct PairEditor {
    kind: CustomKind,
    first: Entity<InputState>,
    second: Entity<InputState>,
    adding: bool,
    editing: Option<usize>,
    error: Option<SharedString>,
    /// The variables edited as text (environment variables only), while
    /// that view is open.
    text: Option<Entity<TextareaState>>,
}

impl PairEditor {
    /// JSON field names of a row.
    fn keys(kind: CustomKind) -> (&'static str, &'static str) {
        match kind {
            CustomKind::EnvVars => ("key", "value"),
            CustomKind::DllOverrides => ("dll", "mode"),
            CustomKind::Wrappers => ("exe", "args"),
            _ => ("name", "location"),
        }
    }

    fn placeholders(kind: CustomKind) -> (SharedString, SharedString) {
        match kind {
            CustomKind::EnvVars => (t("settings.pairs.env_name"), t("settings.pairs.env_value")),
            CustomKind::DllOverrides => {
                (t("settings.pairs.dll_name"), t("settings.pairs.dll_mode"))
            }
            CustomKind::Wrappers => (
                t("settings.pairs.wrapper_command"),
                t("settings.pairs.wrapper_arguments"),
            ),
            _ => (
                t("settings.pairs.save_name"),
                t("settings.pairs.save_folder"),
            ),
        }
    }
}

/// State of the Wine/Proton picker.
struct WinePicker {
    select: ChoiceState,
    builds: Option<Vec<WineInstallation>>,
    /// Where each build sharing its name with another was found, by `bin`.
    sources: HashMap<String, WineSource>,
    loading: bool,
}

/// The shared settings form.
///
/// Owns one retained input or select per field of its target, mirrors the
/// current settings snapshot (re-read whenever the settings model changes)
/// and writes edits through `SettingsService`: toggles and selects on
/// change, text fields on blur or Enter, sliders after a short pause.
/// For a game target, each field that differs from the global default shows
/// an "Overridden" marker with a reset button.
pub struct SettingsForm {
    pub(crate) prefix_actions: bool,
    pub(crate) prefix_shaders: bool,
    pub(crate) running_dx: HashMap<irori_runtime::DxTool, bool>,
    maintenance_open: bool,
    inspector: changed_view::Inspector,
    changed_expansion: HashMap<&'static str, bool>,
    reset_selection: std::collections::BTreeSet<&'static str>,
    target: FormTarget,
    fields: Vec<&'static FieldSpec>,
    /// Current values as JSON (`AppSettings` for App/Defaults, effective
    /// `GameSettings` for a game).
    snapshot: Value,
    /// Game target: global defaults as JSON and as settings.
    defaults_json: Value,
    defaults: GameSettings,
    effective: GameSettings,
    pinned_fields: HashSet<String>,
    media: media::MediaPage,
    prefs_scroll: control_helpers::ColumnScroll,
    look_tab: usize,
    screen_tab: usize,
    preference_target: Option<&'static str>,
    pref_open: HashSet<&'static str>,
    pref_game: usize,
    overridden: HashSet<String>,
    /// Game target: 3-layer prefix provenance (Global -> Prefix -> Game).
    prefix_provenance: Option<irori_services_prefixes::GamePrefixProvenance>,
    /// Game target: warning when this game overrides `wineVersion` on a shared prefix.
    shared_build_conflict: Option<irori_services_prefixes::SharedBuildConflict>,
    /// App/Defaults target: whether "Highlight changed settings" is active.
    highlight_changed: bool,
    only_changes: bool,
    /// App/Defaults target: field paths currently differing from `AppSettings::default()`.
    changed_app_fields: HashSet<&'static str>,
    texts: HashMap<&'static str, Entity<InputState>>,
    choices: HashMap<&'static str, ChoiceState>,
    pairs: HashMap<&'static str, PairEditor>,
    sliders: HashMap<&'static str, Entity<SliderState>>,
    slider_writes: HashMap<&'static str, Task<()>>,
    /// The last value each slider reported. A drag reports every pointer
    /// move, mostly with an unchanged value.
    slider_seen: HashMap<&'static str, f32>,
    wine: Option<WinePicker>,
    /// The graphics cards and layers the GPU options need, once looked for.
    graphics: Option<Arc<HostGraphics>>,
    /// Windows' display adapters, for `iroriHideGpu`, once looked for.
    hideable_gpus: Option<Arc<Vec<irori_services::gpu_hide::Adapter>>>,
    /// The displays, for the HDR and gamescope hints (Linux, where those
    /// settings exist).
    displays: Option<Arc<irori_services::displays::DisplayReport>>,
    gamescope_probe: Option<irori_runtime::wrappers::GamescopeProbe>,
    gamescope_draft: Option<gamescope::Draft>,
    /// Probed `gamemoderun` availability on Linux: `None` before probe.
    gamemode_available: Option<bool>,
    /// Probed Linux SC Controller daemon availability and profiles (game target only).
    sc_controller: irori_services::sc_controller::ScControllerStatus,
    /// Game target: the prefixes it could use instead of its own, once
    /// looked for.
    prefix_choices: Option<Arc<Vec<irori_services::PrefixChoice>>>,
    /// Game target: candidate executables detected inside the game's install
    /// folder, plus the install path they were scanned from.
    exe_candidates: Option<Arc<Vec<irori_services::GameExecutableCandidate>>>,
    exe_scan_install_path: Option<std::path::PathBuf>,
    /// Game target: local proxy DLLs detected inside the game's folder.
    detected_proxy_dlls: Option<Vec<String>>,
    /// Release tags offered by each version picker, once loaded.
    tool_versions: HashMap<&'static str, Vec<String>>,
    tool_versions_requested: bool,
    errors: HashMap<&'static str, SharedString>,
    filter: FormFilter,
    /// Optional sub-tab filter active in SettingsView compact mode.
    subtab: Option<&'static str>,
    /// Enables compact layout (sub-tabs, parent hiding, and paired rows).
    compact: bool,
    /// Field briefly highlighted after a deep link from global search.
    highlighted_field: Option<&'static str>,
    highlight_timer: Option<Task<()>>,
    busy: HashSet<ActionKind>,
    /// Self-contained panels (controllers, save sync, etc.).
    panels: HashMap<&'static str, AnyView>,
    /// Whether the LaunchBox storage panel has active or stored content to show.
    launchbox_visible: bool,
    /// Whether the artwork backlog row has missing games or active fill state to show.
    artwork_backlog_visible: bool,
    /// Whether any store game is on the removed list.
    removed_games_visible: bool,
    /// Per-game OptiScaler panel when built for `FormTarget::Game`.
    optiscaler_panel: Option<OptiscalerHandle>,
    /// Per-game Steam Launch Options panel when built for a Steam game.
    steam_launch_panel: Option<Entity<crate::steam_launch::SteamLaunchPanel>>,
    /// Dedicated live controller tester panel on `Controller -> Test`, so 60Hz
    /// telemetry and raw button capture run only while that sub-tab is visible.
    controller_test_panel: Option<ControllerTestHandle>,
    /// Per-game Ludusavi backups panel when built for `FormTarget::Game`.
    save_backups_panel: Option<irori_ui::save_backups::SaveBackupsPanelHandle>,
    /// Game target: the game is installed as this system's own build.
    native: bool,
    /// Game target: Irori can install Windows graphics mods (OptiScaler) for this game.
    supports_optiscaler: bool,
    /// Game target: optional Aurelia launching is enabled for Steam games.
    steam_aurelia_launch: bool,
    /// Game target: the game's store and build support Irori cloud saves.
    supports_cloud_saves: bool,
    /// Game target: Ludusavi save backups apply to this game.
    offers_save_backups: bool,
    /// On-demand GitHub API token test state.
    github_test: github::GithubTokenTest,
    /// Whether the optional `settings.group.scripts` group is manually expanded when empty.
    scripts_expanded: bool,
    /// Whether the Wine & Proton `Advanced` disclosure card is manually expanded.
    wine_advanced_expanded: bool,
    /// Whether the Gamescope Studio `Advanced` disclosure card is manually expanded.
    gamescope_advanced_expanded: bool,
    hud_overview: Option<irori_ui::hooks::tuning::AppCallback>,
    cap_error: Option<gpui_kit::Task<()>>,
    cap_width: f32,
    cap_draft: Option<frame_rate::CapDraft>,
    /// Remembered shared prefix path within this Settings session so toggling
    /// `Shared -> Per game -> Shared` restores it instead of resetting to `Default`.
    last_shared_prefix: Option<String>,
    /// Language of the retained placeholders and select items.
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

/// The shared launch-settings form used by the game defaults page and by
/// per-game settings. Build it with [`SettingsForm::new`] and a
/// [`FormTarget::Defaults`] or [`FormTarget::Game`] target.
pub type GameSettingsForm = SettingsForm;

/// Emitted by [`SettingsForm`] search jump rows so [`GameSettingsView`] opens
/// the field's home tab and highlights it with [`SettingsForm::reveal_field`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct JumpToField(pub(crate) &'static FieldSpec);

impl EventEmitter<JumpToField> for SettingsForm {}

pub(crate) struct ReturnToChanged;
impl EventEmitter<ReturnToChanged> for SettingsForm {}

impl SettingsForm {
    /// Create a form for `target`, showing every section that applies to it.
    pub fn new(target: FormTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let target_game = match &target {
            FormTarget::Game(id) => backend(cx).game(id),
            _ => None,
        };
        let fields = match &target {
            FormTarget::App => registry::fields_for_form(None, false),
            FormTarget::Defaults => registry::fields_for_form(None, true),
            FormTarget::Game(id) => {
                registry::fields_for_form(Some((id, target_game.as_deref())), false)
            }
        };
        let sections = match target {
            FormTarget::App => FieldSection::APP.to_vec(),
            _ => FieldSection::GAME.to_vec(),
        };
        let mut this = Self {
            prefix_actions: false,
            prefix_shaders: false,
            running_dx: HashMap::new(),
            maintenance_open: false,
            inspector: Default::default(),
            changed_expansion: HashMap::new(),
            reset_selection: Default::default(),
            target,
            fields,
            snapshot: Value::Null,
            defaults_json: Value::Null,
            defaults: GameSettings::default(),
            effective: GameSettings::default(),
            pinned_fields: HashSet::new(),
            media: media::MediaPage::default(),
            prefs_scroll: control_helpers::ColumnScroll {
                show_heading: true,
                ..Default::default()
            },
            look_tab: 0,
            screen_tab: 0,
            pref_open: HashSet::new(),
            preference_target: None,
            pref_game: 0,
            overridden: HashSet::new(),
            prefix_provenance: None,
            shared_build_conflict: None,
            highlight_changed: false,
            only_changes: false,
            changed_app_fields: HashSet::new(),
            texts: HashMap::new(),
            choices: HashMap::new(),
            pairs: HashMap::new(),
            sliders: HashMap::new(),
            slider_writes: HashMap::new(),
            slider_seen: HashMap::new(),
            wine: None,
            graphics: None,
            hideable_gpus: None,
            displays: None,
            gamescope_probe: None,
            gamescope_draft: None,
            gamemode_available: None,
            sc_controller: irori_services::sc_controller::ScControllerStatus::default(),
            prefix_choices: None,
            exe_candidates: None,
            exe_scan_install_path: None,
            detected_proxy_dlls: None,
            tool_versions: HashMap::new(),
            tool_versions_requested: false,
            errors: HashMap::new(),
            filter: FormFilter::Sections(sections),
            subtab: None,
            compact: false,
            highlighted_field: None,
            highlight_timer: None,
            busy: HashSet::new(),
            panels: HashMap::new(),
            launchbox_visible: false,
            artwork_backlog_visible: false,
            removed_games_visible: false,
            optiscaler_panel: None,
            steam_launch_panel: None,
            controller_test_panel: None,
            save_backups_panel: None,
            native: false,
            supports_optiscaler: false,
            steam_aurelia_launch: false,
            supports_cloud_saves: false,
            offers_save_backups: true,
            github_test: github::GithubTokenTest::Idle,
            scripts_expanded: false,
            wine_advanced_expanded: false,
            gamescope_advanced_expanded: false,
            hud_overview: None,
            cap_error: None,
            cap_width: 24.,
            cap_draft: None,
            last_shared_prefix: None,
            language: LanguageStamp::new(),
            _subscriptions: Vec::new(),
        };
        this.read_snapshot(cx);
        this.build_controls(window, cx);
        if !matches!(this.target, FormTarget::App) {
            this.load_graphics(window, cx);
            if cfg!(target_os = "linux") {
                this.load_displays(window, cx);
            }
        }
        if this.fields.iter().any(|f| f.path == "winePrefix") {
            this.load_prefix_choices(window, cx);
        }
        if this.fields.iter().any(|f| f.path == "targetExe") {
            this.load_game_executables(window, cx);
        }
        if this.fields.iter().any(|f| f.path == "iroriDllOverrides") {
            this.load_detected_proxy_dlls(window, cx);
        }
        if this.fields.iter().any(|f| f.path == "iroriHideGpu") {
            this.load_hideable_gpus(window, cx);
        }
        if cfg!(target_os = "linux")
            && this
                .fields
                .iter()
                .any(|f| f.path == "iroriScControllerProfile")
        {
            this.load_sc_controller(window, cx);
        }
        if matches!(this.target, FormTarget::App) {
            this._subscriptions
                .push(cx.observe_window_bounds(window, |form, _, cx| {
                    if matches!(
                        form.subtab,
                        Some("artwork" | "app" | "library" | "big-picture") | None
                    ) {
                        cx.notify();
                    }
                }));
        }
        let settings_model = models(cx).settings.clone();
        this._subscriptions.push(
            cx.observe_in(&settings_model, window, |this, _, window, cx| {
                this.reload(window, cx)
            }),
        );
        if let FormTarget::Game(id) = &this.target {
            // Installing or moving the game can change whether it runs natively
            // or supports Windows graphics mods.
            let id = id.clone();
            let library = models(cx).library.clone();
            this._subscriptions.push(cx.observe_in(
                &library,
                window,
                move |this, _, window, cx| {
                    let game = backend(cx).game(&id);
                    let native = is_native(game.as_deref());
                    let supports_optiscaler = game
                        .as_deref()
                        .is_some_and(irori_services_media_tuning::supports_reshade);
                    let install_path = game.as_deref().and_then(|g| g.install_path());
                    if this.fields.iter().any(|f| f.path == "targetExe")
                        && install_path != this.exe_scan_install_path
                    {
                        this.load_game_executables(window, cx);
                    }
                    if native != this.native || supports_optiscaler != this.supports_optiscaler {
                        this.native = native;
                        this.supports_optiscaler = supports_optiscaler;
                        cx.notify();
                    }
                },
            ));
        }
        this
    }

    /// Per-game OptiScaler panel embedded in this form, when bound to a game.
    /// First matching visible field (used by `Enter` in search when no page matched).
    pub(crate) fn first_visible_field(&self) -> Option<&'static FieldSpec> {
        self.visible_fields().next()
    }

    pub(crate) fn optiscaler_panel(&self) -> Option<OptiscalerHandle> {
        self.optiscaler_panel.clone()
    }

    pub(crate) fn steam_launch_panel(
        &self,
    ) -> Option<Entity<crate::steam_launch::SteamLaunchPanel>> {
        self.steam_launch_panel.clone()
    }

    /// The edited target.
    pub fn target(&self) -> &FormTarget {
        &self.target
    }

    /// Sync the Controller -> Test panel's telemetry & button capture guards so
    /// 60Hz polling runs only while that tab is actually visible.
    pub(super) fn sync_controller_test_telemetry(&self, cx: &mut Context<Self>) {
        let Some(panel) = &self.controller_test_panel else {
            return;
        };
        let visible = matches!(
            &self.filter,
            FormFilter::Sections(sections) if sections.contains(&FieldSection::Controller)
        ) && self.subtab == Some("test");
        (panel.set_telemetry_active)(visible, cx);
    }

    pub(crate) fn focus_text(&self, path: &str, w: &mut Window, cx: &mut gpui_kit::App) {
        use gpui_kit::Focusable as _;
        if let Some(input) = self.texts.get(path) {
            input.read(cx).focus_handle(cx).focus(w, cx);
        }
    }
    /// Show only these sections (in this order).
    pub fn set_sections(&mut self, sections: Vec<FieldSection>, cx: &mut Context<Self>) {
        self.reset_selection.clear();
        self.inspector = Default::default();
        self.prefs_scroll.focus_requested.set(None);
        self.prefs_scroll.reveal.set(None);
        self.prefs_scroll.scroll.set_offset(Default::default());
        self.preference_target = None;
        self.only_changes = false;
        self.filter = FormFilter::Sections(sections);
        self.sync_controller_test_telemetry(cx);
        cx.notify();
    }

    /// Show only the fields that differ from the game defaults (game
    /// target), grouped by section, each with its reset.
    pub fn set_changed_only(&mut self, cx: &mut Context<Self>) {
        self.reset_selection.clear();
        self.inspector = Default::default();
        self.filter = FormFilter::Changed;
        self.sync_controller_test_telemetry(cx);
        cx.notify();
    }

    /// Enable compact App Settings layout (sub-tabs, parent hiding, and paired rows).
    pub(crate) fn set_compact(&mut self, compact: bool, cx: &mut Context<Self>) {
        if self.compact != compact {
            self.compact = compact;
            cx.notify();
        }
    }

    /// Filter visible fields to one horizontal sub-tab when not searching.
    pub(crate) fn set_subtab(&mut self, subtab: Option<&'static str>, cx: &mut Context<Self>) {
        if self.subtab != subtab {
            self.subtab = subtab;
            self.sync_controller_test_telemetry(cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn visible_paths(&self) -> Vec<&'static str> {
        self.visible_fields().map(|f| f.path).collect()
    }

    #[cfg(test)]
    pub(crate) fn is_compact(&self) -> bool {
        self.compact
    }

    pub(crate) fn search_settings(&mut self, q: &str, only: bool, cx: &mut Context<Self>) {
        if self.only_changes != only {
            self.only_changes = only;
            self.read_snapshot(cx);
        }
        self.set_query(q, cx);
    }

    /// Show the fields matching a search query, grouped by section.
    pub fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.reset_selection.clear();
        self.inspector = Default::default();
        self.filter = FormFilter::Query(query.to_string());
        self.sync_controller_test_telemetry(cx);
        cx.notify();
    }

    /// Number of fields the current filter shows.
    pub fn visible_count(&self) -> usize {
        self.visible_fields().count()
    }

    pub(crate) fn optiscaler_dormant(&self, cx: &gpui_kit::App) -> bool {
        self.optiscaler_panel
            .as_ref()
            .is_some_and(|o| !(o.is_installed_and_enabled)(cx))
    }

    /// Number of fields that differ from the global defaults (game target).
    pub fn overridden_count(&self) -> usize {
        preference_count(self.overridden.iter().map(String::as_str))
    }

    pub(crate) fn visible_overridden_count(&self, cx: &gpui_kit::App) -> usize {
        let hide_opti = self.optiscaler_dormant(cx);
        preference_count(
            self.overridden
                .iter()
                .map(String::as_str)
                .filter(|&k| !(hide_opti && k == "iroriOptiscaler")),
        )
    }

    pub(crate) fn unmatched_overridden_keys(&self, cx: &gpui_kit::App) -> Vec<String> {
        let shown: HashSet<&str> = self.visible_fields().map(|f| f.override_key()).collect();
        let hide_opti = self.optiscaler_dormant(cx);
        let mut rest: Vec<String> = self
            .overridden
            .iter()
            .filter(|k| {
                !(shown.contains(k.as_str()) || hide_opti && k.as_str() == "iroriOptiscaler")
            })
            .cloned()
            .collect();
        rest.sort();
        rest
    }

    /// Reveal `spec` inside the current section/sub-tab and briefly highlight
    /// its row. Returns `false` if the field is currently hidden behind a
    /// disabled parent or unsupported hardware filter in compact mode.
    pub(crate) fn reveal_field(
        &mut self,
        spec: &'static FieldSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.reveal_preference(spec);
        if spec.section == FieldSection::Launch {
            self.reveal_launch(spec);
        }
        if wine_tuning::library_setting(spec.path) {
            self.pref_open.insert("wine-libraries");
        }
        if crate::layout::subtab_of(spec) == Some("artwork") {
            self.media.reveal(spec.path);
        }
        if self.compact
            && !spec.path.starts_with("iroriAmbientMedia.")
            && (crate::layout::is_hidden_by_parent(spec, &self.snapshot)
                || (matches!(self.target, FormTarget::Defaults) && self.hardware_blocked(spec)))
        {
            self.highlighted_field = None;
            self.highlight_timer = None;
            return false;
        }
        if spec.group == "settings.group.scripts" {
            self.scripts_expanded = true;
        } else if spec.group == "settings.page.advanced" {
            self.wine_advanced_expanded = true;
        } else if spec.group == "settings.group.gamescope" {
            self.gamescope_advanced_expanded = true;
        }
        if matches!(self.target, FormTarget::App) {
            let anchor = match spec.path {
                "iroriAutoUpdateUntil" => "iroriAutoUpdateFrom",
                "iroriOverlay.toggleTrigger" => "panel.overlay",
                path => path,
            };
            self.prefs_scroll.focus_requested.set(Some(spec.path));
            self.prefs_scroll.reveal.set(Some(anchor));
        }
        self.highlighted_field = Some(spec.path);
        let path = spec.path;
        self.highlight_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.highlighted_field == Some(path) {
                    this.highlighted_field = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
        true
    }

    #[cfg(test)]
    pub(crate) fn highlighted_field_for_test(&self) -> Option<&'static str> {
        self.highlighted_field
    }
}

/// Enabling the limit and setting its value are a single user action.
pub(crate) use irori_settings_registry::game_changes::preference_count;

impl Render for SettingsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| this.retranslate(window, cx));
        }
        let searching = matches!(&self.filter, FormFilter::Query(_));
        let multi_section = match &self.filter {
            FormFilter::Sections(s) => s.len() > 1 && self.subtab.is_none(),
            FormFilter::Query(_) | FormFilter::Changed => true,
        };
        // The device map already includes the connected-device selector and rumble control.
        let mapped = !searching
            && self.subtab == Some("overview")
            && cx
                .try_global::<irori_ui::hooks::Hooks>()
                .is_some_and(|h| h.button_map_panel.is_some());
        let fields: Vec<_> = self
            .visible_fields()
            .filter(|f| !mapped || f.path != "panel.controllers")
            .collect();
        if !searching {
            self.ensure_visible_panels(&fields, window, cx);
        }
        if self.compact && !searching {
            let (fields, blocked_count) = if matches!(self.target, FormTarget::Defaults) {
                let mut available = Vec::with_capacity(fields.len());
                let mut blocked = 0usize;
                for spec in fields {
                    if self.hardware_blocked(spec)
                        && !(self.highlight_changed && self.changed_app_fields.contains(spec.path))
                    {
                        blocked += 1;
                    } else {
                        available.push(spec);
                    }
                }
                (available, blocked)
            } else {
                (fields, 0)
            };
            let mut body = self.render_field_list(&fields, multi_section, true, true, window, cx);
            if blocked_count > 0 {
                let note = if blocked_count == 1 {
                    t("settings.form.hardware_hidden_one")
                } else {
                    t_args(
                        "settings.form.hardware_hidden_other",
                        &[("count", &blocked_count.to_string())],
                    )
                };
                body = body.child(
                    div()
                        .id("defaults-hardware-hidden")
                        .debug_selector(|| "defaults-hardware-hidden".into())
                        .pt_3()
                        .child(muted(note, cx).text_xs()),
                );
            }
            if self.subtab == Some("wine") && matches!(self.target, FormTarget::App) {
                return self
                    .prefs_scroll
                    .target("allowInstallationBrokenAnticheat", body);
            }
            return body;
        }
        self.render_field_list(&fields, multi_section, false, self.compact, window, cx)
    }
}

/// Inline notice explaining why a whole group does not apply.
pub(crate) fn info_alert(id: &'static str, text: impl Into<SharedString>) -> Alert {
    Alert::info(id, text.into())
}
