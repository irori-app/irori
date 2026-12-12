use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AnyView, App, AppContext as _, Context, Focusable as _, SharedString, Window};
use irori_core::Runner;
use irori_core::settings::AppSettings;
use irori_ui::backend;
use irori_ui::i18n::t;
use serde_json::Value;

use crate::appearance::{AccentPicker, FontPicker, LibraryLookShortcut, ThemeGallery};
use crate::artwork::ArtworkPanel;
use crate::controller_map::ButtonMapPanel;
use crate::controllers::ControllersPanel;
use crate::hud::{HudPanel, HudPanelScope};
use crate::igdb::IgdbPanel;
use crate::launch_presets::LaunchPresetsPanel;
use crate::launch_programs::LaunchProgramsPanel;
use crate::optiscaler::OptiscalerPanel;
use crate::overlay::OverlayPanel;
use crate::registry::{
    self, ChoiceOption, CustomKind, FieldKind, FieldSection, FieldSpec, NeedContext, PanelKind,
    TextKind,
};
use crate::replay::ReplayPanel;
use crate::saves::SaveSyncPanel;
use crate::sunshine::SunshinePanel;
use crate::umu::UmuPanel;
use crate::user_actions::UserActionsPanel;
use crate::value::{bool_at, effective_overrides, get_path, value_to_text};

pub(super) use super::control_helpers::{choice_items, hide_gpu_items, slider_json};
use super::{ChoiceItem, FormFilter, FormTarget, PairEditor, SettingsForm, WinePicker, is_native};

impl SettingsForm {
    pub(super) fn visible_fields(&self) -> impl Iterator<Item = &'static FieldSpec> + '_ {
        self.fields.iter().copied().filter(move |f| {
            if matches!(f.kind, FieldKind::Panel(PanelKind::LaunchBox))
                && self.compact
                && !self.launchbox_visible
            {
                return false;
            }
            // Per-store sandbox defaults belong only on Settings -> Game defaults.
            if matches!(f.kind, FieldKind::Panel(PanelKind::StoreSandbox))
                && !matches!(self.target, FormTarget::Defaults)
            {
                return false;
            }
            // Steam's own launch options belong to Steam games only.
            if matches!(f.kind, FieldKind::Panel(PanelKind::SteamLaunchOptions))
                && !matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Steam)
            {
                return false;
            }
            if f.path == "iroriAureliaSteamMode"
                && !matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Steam)
            {
                return false;
            }
            // Per-game OptiScaler appears only for installed Windows builds
            // (and Steam Proton builds) that Irori can install graphics mods into.
            if matches!(f.kind, FieldKind::Panel(PanelKind::Optiscaler))
                && matches!(&self.target, FormTarget::Game(_))
                && !self.supports_optiscaler
            {
                return false;
            }
            // The defaults reach native builds too, so only a game that isn't
            // one leaves native-only fields out.
            if f.native_only && matches!(self.target, FormTarget::Game(_)) && !self.native {
                return false;
            }
            // A game started without Wine has no use for the Wine fields.
            if matches!(self.target, FormTarget::Game(_))
                && f.section == FieldSection::Wine
                && f.path != "iroriNoWine"
                && self.bool_value("iroriNoWine")
            {
                return false;
            }
            if matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Steam)
                && !f.applies_to_steam_for(self.steam_aurelia_launch)
            {
                return false;
            }
            match &self.filter {
                FormFilter::Sections(s) => {
                    if !s.contains(&f.section) {
                        return false;
                    }
                    let field_tab = if matches!(self.target, FormTarget::Game(_)) {
                        crate::layout::game_subtab_of(f)
                    } else {
                        crate::layout::subtab_of(f)
                    };
                    if let Some(tab) = self.subtab
                        && field_tab != Some(tab)
                    {
                        return false;
                    }
                    !(self.compact && crate::layout::is_hidden_by_parent(f, &self.snapshot))
                }
                FormFilter::Query(q) => f.matches(q),
                FormFilter::Changed => self.is_overridden(f),
            }
        })
    }

    // ---- snapshot ----

    pub(super) fn read_snapshot(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app: Arc<AppSettings> = b.settings.app();
        match &self.target {
            FormTarget::App | FormTarget::Defaults => {
                self.snapshot = serde_json::to_value(&*app).unwrap_or_default();
                self.highlight_changed = app.ui.highlight_changed_settings;
                self.changed_app_fields.clear();
                if self.highlight_changed {
                    for &spec in &self.fields {
                        if crate::changed_defaults::is_field_changed(spec, &app, &self.snapshot) {
                            self.changed_app_fields.insert(spec.path);
                        }
                    }
                }
            }
            FormTarget::Game(id) => {
                let game = b.game(id);
                self.native = is_native(game.as_deref());
                self.supports_optiscaler = game
                    .as_deref()
                    .is_some_and(irori_services::supports_reshade);
                self.steam_aurelia_launch = app.steam_use_aurelia && app.steam_aurelia_launch;
                let overrides = b.settings.overrides(id);
                self.defaults = crate::store_sandbox::game_defaults_for(&app, id.runner);
                self.defaults_json = serde_json::to_value(&self.defaults).unwrap_or_default();
                self.effective = overrides.apply(&self.defaults);
                self.snapshot = serde_json::to_value(&self.effective).unwrap_or_default();
                self.overridden = effective_overrides(&self.defaults, &overrides)
                    .into_iter()
                    .collect();
            }
        }
    }

    pub(super) fn value(&self, path: &str) -> Option<&Value> {
        get_path(&self.snapshot, path)
    }

    pub(super) fn bool_value(&self, path: &str) -> bool {
        bool_at(&self.snapshot, path)
    }

    /// Whether this field differs from the global default (game target).
    pub(super) fn is_overridden(&self, spec: &FieldSpec) -> bool {
        matches!(self.target, FormTarget::Game(_))
            && self.overridden.contains(spec.override_key())
            && get_path(&self.defaults_json, spec.path) != self.value(spec.path)
    }

    /// Whether this field should be highlighted as differing from Irori's
    /// default (App/Defaults target while "Highlight changed settings" is on).
    pub(super) fn is_changed_from_default(&self, spec: &FieldSpec) -> bool {
        self.highlight_changed
            && matches!(self.target, FormTarget::App | FormTarget::Defaults)
            && self.changed_app_fields.contains(spec.path)
    }

    pub(super) fn disabled_reason(&self, spec: &FieldSpec) -> Option<SharedString> {
        let need = NeedContext {
            host: irori_core::HostPlatform::current(),
            graphics: self.graphics.as_deref(),
            chosen_gpu: !value_to_text(self.value("iroriGpu")).trim().is_empty(),
            native_game: matches!(self.target, FormTarget::Game(_)) && self.native,
        };
        if let Some(reason) = spec.needs.iter().find_map(|n| n.blocker(&need)) {
            return Some(t(reason));
        }
        spec.requires
            .iter()
            .find(|c| self.bool_value(c.path) != c.equals)
            .map(|c| t(c.reason))
    }

    pub(super) fn hardware_blocked(&self, spec: &FieldSpec) -> bool {
        let need = NeedContext {
            host: irori_core::HostPlatform::current(),
            graphics: self.graphics.as_deref(),
            chosen_gpu: !value_to_text(self.value("iroriGpu")).trim().is_empty(),
            native_game: matches!(self.target, FormTarget::Game(_)) && self.native,
        };
        spec.needs.iter().any(|n| n.blocker(&need).is_some())
    }

    pub(super) fn build_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for spec in self.fields.clone() {
            match spec.kind {
                FieldKind::Text(kind) => {
                    let text = if kind == TextKind::Secret {
                        String::new()
                    } else {
                        value_to_text(self.value(spec.path))
                    };
                    let placeholder = self.placeholder(spec, cx);
                    let state = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(placeholder)
                            .masked(kind == TextKind::Secret)
                            .default_value(text)
                    });
                    let path = spec.path;
                    self._subscriptions.push(cx.subscribe_in(
                        &state,
                        window,
                        move |this, _, event: &InputEvent, window, cx| match event {
                            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                                this.commit_text(path, window, cx)
                            }
                            InputEvent::Change => {
                                let mut notify = this.errors.remove(path).is_some();
                                if path == "githubApiToken" {
                                    this.github_test = super::github::GithubTokenTest::Idle;
                                    notify = true;
                                }
                                if notify {
                                    cx.notify();
                                }
                            }
                            InputEvent::Focus => {}
                        },
                    ));
                    self.texts.insert(spec.path, state);
                }
                FieldKind::Choice(options) => {
                    if crate::layout::is_segmented_choice(spec.path) {
                        continue;
                    }
                    let items = choice_items(options);
                    let selected = self.choice_index(options, spec.path);
                    let state = cx.new(|cx| SelectState::new(items, selected, window, cx));
                    let path = spec.path;
                    self._subscriptions.push(cx.subscribe_in(
                        &state,
                        window,
                        move |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                            let SelectEvent::Confirm(Some(key)) = event else {
                                return;
                            };
                            let Some(FieldKind::Choice(options)) =
                                registry::find(path).map(|f| f.kind)
                            else {
                                return;
                            };
                            if let Some(o) = options.iter().find(|o| o.value.key() == key.as_ref())
                            {
                                this.write(path, o.value.to_json(), window, cx);
                            }
                        },
                    ));
                    self.choices.insert(spec.path, state);
                }
                FieldKind::Custom(kind) => self.build_custom(spec, kind, window, cx),
                FieldKind::Panel(kind) => self.build_panel(spec, kind, window, cx),
                FieldKind::Toggle | FieldKind::Action(_) => {}
            }
        }
    }

    fn build_panel(
        &mut self,
        spec: &'static FieldSpec,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view: Option<AnyView> = match kind {
            PanelKind::Controllers => Some(cx.new(ControllersPanel::new).into()),
            PanelKind::ButtonMap => {
                Some(cx.new(|cx| ButtonMapPanel::new_overview(window, cx)).into())
            }
            PanelKind::GameRemaps => {
                Some(cx.new(|cx| ButtonMapPanel::new_games(window, cx)).into())
            }
            PanelKind::ControllerTest => {
                let entity = cx.new(|cx| ButtonMapPanel::new_test(window, cx));
                self.controller_test_panel = Some(entity.clone());
                Some(entity.into())
            }
            PanelKind::Overlay => Some(cx.new(OverlayPanel::new).into()),
            PanelKind::UserActions => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| UserActionsPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
            PanelKind::LaunchPrograms => {
                let target = self.target.clone();
                Some(
                    cx.new(|cx| LaunchProgramsPanel::new(target, window, cx))
                        .into(),
                )
            }
            PanelKind::LaunchPresets => {
                let target = self.target.clone();
                Some(
                    cx.new(|cx| LaunchPresetsPanel::new(target, window, cx))
                        .into(),
                )
            }
            PanelKind::SaveSync => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| SaveSyncPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
            PanelKind::Artwork => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| ArtworkPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
            PanelKind::Ludusavi => Some(
                cx.new(|cx| irori_ui::save_backups::LudusaviPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::SaveBackups => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(
                        cx.new(|cx| irori_ui::save_backups::SaveBackupsPanel::new(id, window, cx))
                            .into(),
                    )
                }
                _ => None,
            },
            PanelKind::Replay => {
                let game = match &self.target {
                    FormTarget::Game(id) => Some(id.clone()),
                    _ => None,
                };
                Some(cx.new(|cx| ReplayPanel::new(game, cx)).into())
            }
            PanelKind::PerformanceHud => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    let is_native_linux = self.native;
                    let is_steam = id.runner == Runner::Steam;
                    Some(
                        cx.new(|cx| {
                            HudPanel::new(
                                HudPanelScope::PerGame {
                                    id,
                                    is_native_linux,
                                    is_steam,
                                },
                                None,
                                window,
                                cx,
                            )
                        })
                        .into(),
                    )
                }
                _ => None,
            },
            PanelKind::Optiscaler => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    let entity = cx.new(|cx| OptiscalerPanel::new(id, window, cx));
                    self.optiscaler_panel = Some(entity.clone());
                    Some(entity.into())
                }
                FormTarget::App | FormTarget::Defaults => None,
            },
            PanelKind::Sunshine => Some(cx.new(|cx| SunshinePanel::new(window, cx)).into()),
            PanelKind::QuickLaunch => {
                Some(cx.new(crate::quick_launch::QuickLaunchPanel::new).into())
            }
            PanelKind::Igdb => Some(cx.new(|cx| IgdbPanel::new(window, cx)).into()),
            PanelKind::LibraryFolders => Some(
                cx.new(|cx| crate::library_folders::LibraryFoldersPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::LibraryLookShortcut => Some(cx.new(LibraryLookShortcut::new).into()),
            PanelKind::AchievementDetails => Some(
                cx.new(crate::general_widgets::AchievementDetailsPanel::new)
                    .into(),
            ),
            PanelKind::WindowsSandbox => Some(
                cx.new(|cx| crate::windows_sandbox::WindowsSandboxPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::StoreSandbox => matches!(self.target, FormTarget::Defaults)
                .then(|| cx.new(crate::store_sandbox::StoreSandboxPanel::new).into()),
            PanelKind::LaunchBox => crate::stores::emulation(cx).map(|store| {
                let entity = cx.new(|cx| crate::launchbox::LaunchBoxPanel::new(store, cx));
                self.launchbox_visible = entity.read(cx).has_visible_content(cx);
                self._subscriptions
                    .push(cx.observe(&entity, |this, panel, cx| {
                        let visible = panel.read(cx).has_visible_content(cx);
                        if this.launchbox_visible != visible {
                            this.launchbox_visible = visible;
                            cx.notify();
                        }
                    }));
                entity.into()
            }),
            PanelKind::SteamLaunchOptions => match &self.target {
                FormTarget::Game(id) if id.runner == Runner::Steam => {
                    crate::stores::steam(cx).map(|steam| {
                        let id = id.clone();
                        cx.new(|cx| {
                            crate::steam_launch::SteamLaunchPanel::new(id, steam, window, cx)
                        })
                        .into()
                    })
                }
                _ => None,
            },
            PanelKind::HowItStarts => match &self.target {
                FormTarget::Game(id) if id.runner.manages_installs() => {
                    let id = id.clone();
                    Some(
                        cx.new(|cx| crate::how_it_starts::HowItStartsPanel::new(id, window, cx))
                            .into(),
                    )
                }
                _ => None,
            },
            PanelKind::Umu => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| UmuPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
        };
        if let Some(view) = view {
            self.panels.insert(spec.path, view);
        }
    }

    fn placeholder(&self, spec: &FieldSpec, cx: &App) -> SharedString {
        match spec.kind {
            FieldKind::Text(TextKind::Secret)
                if (spec.path == "steamGridDbApiKey"
                    && backend(cx).steamgrid_key_saved_cached())
                    || (spec.path == "githubApiToken"
                        && backend(cx).github_token_saved_cached()) =>
            {
                t("settings.field.secret_saved_placeholder")
            }
            FieldKind::Text(TextKind::Secret)
                if !value_to_text(self.value(spec.path)).is_empty() =>
            {
                t("settings.field.secret_saved_placeholder")
            }
            FieldKind::Text(_) if spec.path == "winePrefix" => match &self.target {
                FormTarget::Game(id) => {
                    let b = backend(cx);
                    match b.game(id) {
                        Some(game) => irori_runtime::default_prefix(&b.settings.app(), &game)
                            .to_string_lossy()
                            .to_string()
                            .into(),
                        None => spec.placeholder_text(),
                    }
                }
                _ => spec.placeholder_text(),
            },
            _ => spec.placeholder_text(),
        }
    }

    fn choice_index(&self, options: &[ChoiceOption], path: &str) -> Option<IndexPath> {
        let v = self.value(path).cloned().unwrap_or(Value::Null);
        options
            .iter()
            .position(|o| o.value.matches(&v))
            .map(|ix| IndexPath::default().row(ix))
    }

    fn build_custom(
        &mut self,
        spec: &'static FieldSpec,
        kind: CustomKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            CustomKind::WineVersion => {
                let select = cx.new(|cx| {
                    SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx).searchable(true)
                });
                self._subscriptions.push(cx.subscribe_in(
                    &select,
                    window,
                    |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                        let SelectEvent::Confirm(Some(bin)) = event else {
                            return;
                        };
                        let build = this
                            .wine
                            .as_ref()
                            .and_then(|w| w.builds.as_ref())
                            .and_then(|b| b.iter().find(|w| w.bin == bin.as_ref()))
                            .cloned();
                        if let Some(build) = build
                            && let Ok(v) = serde_json::to_value(build)
                        {
                            this.write("wineVersion", v, window, cx);
                        }
                    },
                ));
                self.wine = Some(WinePicker {
                    select,
                    builds: None,
                    sources: HashMap::new(),
                    loading: false,
                });
                self.sync_wine_select(window, cx);
            }
            CustomKind::EnvVars
            | CustomKind::DllOverrides
            | CustomKind::Wrappers
            | CustomKind::GogSaves => {
                let (p1, p2) = PairEditor::placeholders(kind);
                let first = cx.new(|cx| InputState::new(window, cx).placeholder(p1));
                let second = cx.new(|cx| InputState::new(window, cx).placeholder(p2));
                let path = spec.path;
                for input in [&first, &second] {
                    self._subscriptions.push(cx.subscribe_in(
                        input,
                        window,
                        move |this, _, event: &InputEvent, window, cx| {
                            if let InputEvent::PressEnter { .. } = event {
                                this.commit_pair(path, window, cx);
                            }
                        },
                    ));
                }
                self.pairs.insert(
                    spec.path,
                    PairEditor {
                        kind,
                        first,
                        second,
                        editing: None,
                        error: None,
                        text: None,
                    },
                );
            }
            CustomKind::ToolVersion(_) | CustomKind::DxmtVersion => {
                let items = self.tool_version_items(spec.path);
                let state = cx.new(|cx| {
                    SelectState::new(items, Some(IndexPath::default()), window, cx).searchable(true)
                });
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                        if let SelectEvent::Confirm(Some(tag)) = event {
                            this.write(path, Value::String(tag.to_string()), window, cx);
                        }
                    },
                ));
                self.choices.insert(spec.path, state);
            }
            CustomKind::GpuCard => {
                let state =
                    cx.new(|cx| SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx));
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                        if let SelectEvent::Confirm(Some(slot)) = event {
                            this.write(path, Value::String(slot.to_string()), window, cx);
                        }
                    },
                ));
                self.choices.insert(spec.path, state);
                self.sync_gpu_select(window, cx);
            }
            CustomKind::HiddenGpu => {
                let state =
                    cx.new(|cx| SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx));
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                        if let SelectEvent::Confirm(Some(id)) = event {
                            this.write(path, Value::String(id.to_string()), window, cx);
                        }
                    },
                ));
                self.choices.insert(spec.path, state);
                self.sync_hide_gpu_select(window, cx);
            }
            CustomKind::ThemeName => {
                let view = cx.new(ThemeGallery::new);
                self.panels.insert(spec.path, view.into());
            }
            CustomKind::AccentColor => {
                let view = cx.new(|cx| AccentPicker::new(window, cx));
                self.panels.insert(spec.path, view.into());
            }
            CustomKind::FontFamily => {
                let view = cx.new(|cx| FontPicker::new(window, cx));
                self.panels.insert(spec.path, view.into());
            }
            CustomKind::PrefixProfile => {
                let target = self.target.clone();
                let view = cx
                    .new(|cx| crate::prefix_profiles::PrefixProfilePicker::new(target, window, cx));
                self.panels.insert(spec.path, view.into());
            }
            CustomKind::FontSize | CustomKind::Percent => {
                let (min, max, step) = match kind {
                    CustomKind::FontSize => (12., 24., 1.),
                    _ => (0., 100., 5.),
                };
                let current = self
                    .value(spec.path)
                    .and_then(Value::as_f64)
                    .unwrap_or(min as f64) as f32;
                let state = cx.new(|_| {
                    SliderState::new()
                        .min(min)
                        .max(max)
                        .step(step)
                        .default_value(current)
                });
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &SliderEvent, window, cx| {
                        let (v, released) = match event {
                            SliderEvent::Change(v) => (v.start(), false),
                            SliderEvent::Release(v) => (v.start(), true),
                        };
                        this.slider_changed(path, v, released, window, cx);
                    },
                ));
                self.sliders.insert(spec.path, state);
            }
            CustomKind::DownloadSpeed => {
                let text = value_to_text(self.value(spec.path));
                let state = cx.new(|cx| InputState::new(window, cx).default_value(text));
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            this.commit_text(path, window, cx)
                        }
                        InputEvent::Change => {
                            if this.errors.remove(path).is_some() {
                                cx.notify();
                            }
                        }
                        InputEvent::Focus => {}
                    },
                ));
                self.texts.insert(spec.path, state);
            }
            CustomKind::NetworkMode | CustomKind::TrayIcon | CustomKind::ControllerProfile => {}
        }
    }

    /// Re-read settings and bring controls in line, leaving focused inputs alone.
    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_snapshot(cx);
        for (path, input) in &self.texts {
            let Some(spec) = registry::find(path) else {
                continue;
            };
            if spec.kind == FieldKind::Text(TextKind::Secret) {
                let placeholder = self.placeholder(spec, cx);
                input.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
                continue;
            }
            if input.read(cx).focus_handle(cx).is_focused(window) {
                continue;
            }
            let text = value_to_text(get_path(&self.snapshot, path));
            if input.read(cx).value().as_ref() != text {
                input.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        for (path, state) in &self.choices {
            let Some(spec) = registry::find(path) else {
                continue;
            };
            let selected = match spec.kind {
                FieldKind::Choice(options) => self.choice_index(options, path),
                _ => {
                    let current = value_to_text(get_path(&self.snapshot, path));
                    state.update(cx, |s, cx| {
                        s.set_selected_value(&current.into(), window, cx)
                    });
                    continue;
                }
            };
            if state.read(cx).selected_index(cx) != selected {
                state.update(cx, |s, cx| s.set_selected_index(selected, window, cx));
            }
        }
        for (path, slider) in &self.sliders {
            if self.slider_writes.contains_key(path) {
                continue;
            }
            if let Some(v) = get_path(&self.snapshot, path).and_then(Value::as_f64) {
                let v = v as f32;
                if (slider.read(cx).value().start() - v).abs() > f32::EPSILON {
                    slider.update(cx, |s, cx| s.set_value(v, window, cx));
                }
            }
        }
        self.sync_wine_select(window, cx);
        self.sync_gpu_select(window, cx);
        self.sync_hide_gpu_select(window, cx);
        cx.notify();
    }

    /// Rebuild the retained text (placeholders, select items) in the
    /// current interface language.
    pub(super) fn retranslate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (path, input) in &self.texts {
            if let Some(spec) = registry::find(path) {
                let placeholder = self.placeholder(spec, cx);
                input.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            }
        }
        for editor in self.pairs.values() {
            let (first, second) = PairEditor::placeholders(editor.kind);
            editor
                .first
                .update(cx, |s, cx| s.set_placeholder(first, window, cx));
            editor
                .second
                .update(cx, |s, cx| s.set_placeholder(second, window, cx));
        }
        for (path, state) in &self.choices {
            let items = match registry::find(path).map(|f| f.kind) {
                Some(FieldKind::Choice(options)) => choice_items(options),
                Some(FieldKind::Custom(CustomKind::ToolVersion(_) | CustomKind::DxmtVersion)) => {
                    self.tool_version_items(path)
                }
                _ => continue,
            };
            state.update(cx, |s, cx| s.set_items(items, window, cx));
        }
        self.sync_wine_select(window, cx);
        self.sync_gpu_select(window, cx);
        self.sync_hide_gpu_select(window, cx);
        cx.notify();
    }
}
