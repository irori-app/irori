use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{App, AppContext as _, Context, Focusable as _, SharedString, Window};
use irori_core::Runner;
use irori_settings_schema::AppSettings;
use irori_ui::backend;
use irori_ui::i18n::t;
use serde_json::Value;

use crate::appearance::{AccentPicker, FontPicker, ThemeGallery};
use crate::registry::{
    self, ChoiceOption, CustomKind, FieldKind, FieldSection, FieldSpec, NeedContext, PanelKind,
    TextKind,
};
use crate::value::{bool_at, effective_overrides, get_path, value_to_text};

pub(super) use super::control_helpers::{choice_items, hide_gpu_items, slider_json};
use super::{ChoiceItem, FormFilter, FormTarget, PairEditor, SettingsForm, WinePicker, is_native};

impl SettingsForm {
    pub(super) fn visible_fields(&self) -> impl Iterator<Item = &'static FieldSpec> + '_ {
        self.fields.iter().copied().filter(move |f| {
            if match f.kind {
                FieldKind::Panel(PanelKind::LaunchBox) => self.compact && !self.launchbox_visible,
                FieldKind::Panel(PanelKind::ArtworkBacklog) => {
                    self.compact && !self.artwork_backlog_visible
                }
                FieldKind::Panel(PanelKind::RemovedGames) => !self.removed_games_visible,
                _ => false,
            } {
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
            if f.path == "iroriGogLaunchMode"
                && !matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Gog)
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
            if matches!(self.target, FormTarget::Defaults)
                && let Some(parent) = crate::layout::legacy_graphics_parent(f)
                && !self.bool_value(parent)
            {
                return false;
            }
            // Per-game frame generation has a dedicated FrameGenPanel.
            if matches!(self.target, FormTarget::Game(_))
                && f.group == "settings.group.frame_generation"
            {
                return false;
            }
            // The defaults reach native builds too, so only a game that isn't
            // one leaves native-only fields out.
            if f.native_only && matches!(self.target, FormTarget::Game(_)) && !self.native {
                return false;
            }
            if matches!(&self.target, FormTarget::Game(id) if id.runner == Runner::Emulation)
                && matches!(
                    f.path,
                    "panel.launchPresets"
                        | "targetExe"
                        | "steamRuntime"
                        | "iroriSteamOverlay"
                        | "iroriSteamAppId"
                        | "panel.howItStarts"
                )
                && !matches!(self.filter, FormFilter::Changed)
            {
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
                    if matches!(self.target, FormTarget::Game(_))
                        && matches!(f.path, "iroriUmuId" | "panel.umu")
                        && self.bool_value("disableUMU")
                    {
                        return false;
                    }
                    if let FormTarget::Game(id) = &self.target
                        && !self.is_overridden(f)
                        && (self.hardware_blocked(f)
                            || super::control_helpers::hidden_for_saves_context(
                                f,
                                id.runner.clone(),
                                self.supports_cloud_saves,
                                self.offers_save_backups,
                            )
                            || super::control_helpers::hidden_for_game_context(
                                f,
                                id.runner.clone(),
                                self.native,
                                &self.effective.wine_version,
                                &self.snapshot,
                            ))
                    {
                        return false;
                    }
                    if f.path == "iroriSessionTrackProcess"
                        && get_path(&self.snapshot, "iroriSessionTrackMode").and_then(Value::as_str)
                            != Some("process")
                    {
                        return false;
                    }
                    if f.path == "iroriSessionTrackFolder"
                        && get_path(&self.snapshot, "iroriSessionTrackMode").and_then(Value::as_str)
                            != Some("folder")
                    {
                        return false;
                    }
                    f.path.starts_with("iroriAmbientMedia.")
                        || !(self.compact && crate::layout::is_hidden_by_parent(f, &self.snapshot))
                }
                FormFilter::Query(q) => self.matches_search_query(f, q),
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
                self.highlight_changed = app.ui.highlight_changed_settings;
                self.changed_app_fields.clear();
                let game = b.game(id);
                self.native = is_native(game.as_deref());
                self.supports_optiscaler = game
                    .as_deref()
                    .is_some_and(irori_services_media_tuning::supports_reshade);
                self.steam_aurelia_launch = app.steam_use_aurelia && app.steam_aurelia_launch;
                self.supports_cloud_saves = super::control_helpers::game_supports_cloud_saves(
                    id.runner.clone(),
                    game.as_deref(),
                    b.store(&id.runner)
                        .is_some_and(|s| s.supports_cloud_saves()),
                );
                self.offers_save_backups = game
                    .as_deref()
                    .is_none_or(irori_ui::save_backups::offers_backups);
                use irori_services_prefixes::PrefixServiceExt as _;
                let mut overrides = b.settings.overrides(id);
                if let Some(draft) = &self.gamescope_draft {
                    draft.apply_to(&mut overrides);
                }
                let prov = b.game_prefix_provenance(id);
                self.shared_build_conflict = b.check_shared_build_override(id, None);
                self.defaults = prov
                    .as_ref()
                    .map(|p| p.base_with_prefix.clone())
                    .unwrap_or_else(|| {
                        crate::store_sandbox::game_defaults_for(&app, id.runner.clone())
                    });
                self.prefix_provenance = prov;
                self.defaults_json = serde_json::to_value(&self.defaults).unwrap_or_default();
                self.effective = overrides.apply(&self.defaults);
                self.snapshot = serde_json::to_value(&self.effective).unwrap_or_default();
                self.pinned_fields.clear();
                for group in ["gamescope", "iroriReplay"] {
                    if let Some(Value::Object(fields)) = overrides.0.get(group) {
                        self.pinned_fields
                            .extend(fields.keys().map(|k| format!("{group}.{k}")));
                    }
                }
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
            && (spec.path == spec.override_key()
                || self.pinned_fields.contains(spec.path)
                || get_path(&self.defaults_json, spec.path) != self.value(spec.path))
    }

    /// Whether this field should be highlighted as differing from its baseline
    /// default while "Highlight changed settings" is on (Irori defaults for
    /// App/Defaults targets; `GameDefaults` overrides for a game target).
    pub(super) fn is_changed_from_default(&self, spec: &FieldSpec) -> bool {
        if !self.highlight_changed {
            return false;
        }
        match self.target {
            FormTarget::App | FormTarget::Defaults => self.changed_app_fields.contains(spec.path),
            FormTarget::Game(_) => self.is_overridden(spec),
        }
    }

    fn need_context(&self) -> NeedContext<'_> {
        NeedContext {
            host: irori_core::HostPlatform::current(),
            graphics: self.graphics.as_deref(),
            chosen_gpu: !value_to_text(self.value("iroriGpu")).trim().is_empty(),
            native_game: matches!(self.target, FormTarget::Game(_)) && self.native,
            gamemode_available: self.gamemode_available,
            use_game_mode: self.bool_value("useGameMode"),
        }
    }

    // A previously enabled global feature must remain switchable off even
    // after the required GPU or Vulkan layer has been removed.
    fn can_disable_legacy_default(&self, spec: &FieldSpec) -> bool {
        matches!(self.target, FormTarget::Defaults)
            && crate::layout::legacy_graphics_parent(spec) == Some(spec.path)
            && self.bool_value(spec.path)
    }

    pub(super) fn disabled_reason(&self, spec: &FieldSpec) -> Option<SharedString> {
        if self.can_disable_legacy_default(spec) {
            return None;
        }
        if spec.path.starts_with("iroriAmbientMedia.") && spec.path != "iroriAmbientMedia.scope" {
            if self
                .value("iroriAmbientMedia.scope")
                .and_then(Value::as_str)
                == Some("off")
            {
                return Some(t("settings.media.requires_scope"));
            }
            if spec.path == "iroriAmbientMedia.musicVolume"
                && !self.bool_value("iroriAmbientMedia.collectionMusic")
                && !self.bool_value("iroriAmbientMedia.themeMusic")
            {
                return Some(t("settings.media.requires_music"));
            }
        }
        let need = self.need_context();
        if let Some(reason) = spec.needs.iter().find_map(|n| n.blocker(&need)) {
            return Some(t(reason));
        }
        // A manual installation uses this version even when automatic installation is off.
        if self.prefix_actions
            && cfg!(target_os = "linux")
            && matches!(spec.path, "iroriDxvkVersion" | "iroriVkd3dVersion")
            && !self.effective.wine_version.is_proton()
            && !self.bool_value("iroriNoWine")
        {
            return None;
        }
        spec.requires
            .iter()
            .find(|c| self.bool_value(c.path) != c.equals)
            .map(|c| t(c.reason))
    }

    pub(super) fn hardware_blocked(&self, spec: &FieldSpec) -> bool {
        if self.can_disable_legacy_default(spec) {
            return false;
        }
        let need = self.need_context();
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
                            InputEvent::PressEnter { .. } => this.commit_text(path, window, cx),
                            InputEvent::Blur => {
                                // Credential rows with explicit Save / Check & save buttons
                                // commit on Enter or button click so clicking the button
                                // never races with blur clearing the input.
                                if !matches!(path, "steamGridDbApiKey" | "githubApiToken") {
                                    this.commit_text(path, window, cx);
                                }
                            }
                            InputEvent::Change => {
                                let mut notify = this.errors.remove(path).is_some();
                                if path == "githubApiToken" {
                                    this.github_test = super::github::GithubTokenTest::Idle;
                                    notify = true;
                                } else if path == "steamGridDbApiKey" {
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
                FieldKind::Panel(kind) => {
                    // Defer heavy Controller/Overlay panels until the Controller
                    // section is actually visited, avoiding 3x ButtonMapPanel
                    // allocation and SVG rasterization on every Settings open.
                    if !matches!(
                        kind,
                        PanelKind::Controllers
                            | PanelKind::ButtonMap
                            | PanelKind::GameRemaps
                            | PanelKind::ControllerTest
                            | PanelKind::Overlay
                            | PanelKind::SteamGuideOverlay
                    ) {
                        self.build_panel(spec, kind, window, cx);
                    }
                }
                FieldKind::Toggle | FieldKind::Action(_) => {}
            }
        }
    }

    pub(super) fn placeholder(&self, spec: &FieldSpec, cx: &App) -> SharedString {
        match spec.kind {
            FieldKind::Text(TextKind::Secret)
                if (spec.path == "steamGridDbApiKey"
                    && backend(cx).metadata.steamgrid_key_saved_cached())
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
                        Some(game) => {
                            irori_runtime::effective_default_prefix(&b.settings.app(), &game)
                                .to_string_lossy()
                                .to_string()
                                .into()
                        }
                        None => spec.placeholder_text(),
                    }
                }
                _ => spec.placeholder_text(),
            },
            _ => spec.placeholder_text(),
        }
    }

    fn choice_index(&self, options: &[ChoiceOption], path: &str) -> Option<IndexPath> {
        // Both Wine and Steam export strength 2 when maxSharpness is unset.
        // Reflect that choice without pinning an inherited value on disk.
        let v = match self.value(path) {
            None | Some(Value::Null) if path == "maxSharpness" => Value::from(2),
            value => value.cloned().unwrap_or(Value::Null),
        };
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
                        adding: false,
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
            CustomKind::GpuCard | CustomKind::HiddenGpu => {
                let state =
                    cx.new(|cx| SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx));
                let path = spec.path;
                self._subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                        if let SelectEvent::Confirm(Some(val)) = event {
                            this.write(path, Value::String(val.to_string()), window, cx);
                        }
                    },
                ));
                self.choices.insert(spec.path, state);
                if kind == CustomKind::GpuCard {
                    self.sync_gpu_select(window, cx);
                } else {
                    self.sync_hide_gpu_select(window, cx);
                }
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
                let target = match &self.target {
                    crate::form::FormTarget::Game(id) => {
                        irori_prefix_ui::ProfileTarget::Game(id.clone())
                    }
                    _ => irori_prefix_ui::ProfileTarget::Defaults,
                };
                let view = cx
                    .new(|cx| crate::prefix_profiles::PrefixProfilePicker::new(target, window, cx));
                self.panels.insert(spec.path, view.into());
            }
            CustomKind::FontSize | CustomKind::Percent => {
                let (min, max, step) = match kind {
                    CustomKind::FontSize => (12., 24., 1.),
                    _ => (0., 100., 5.),
                };
                let current = self.value(spec.path).and_then(Value::as_f64).unwrap_or(
                    if spec.path == "iroriBigPicture.backdropOpacity" {
                        100.0
                    } else {
                        min as f64
                    },
                ) as f32;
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
            CustomKind::NetworkMode
            | CustomKind::TrayIcon
            | CustomKind::ControllerProfile
            | CustomKind::ScControllerProfile
            | CustomKind::VirtualXboxPad
            | CustomKind::BigPictureLayout
            | CustomKind::BigPictureCoverShape
            | CustomKind::BigPictureTheme
            | CustomKind::BigPictureAccent
            | CustomKind::BigPictureSoundPack => {}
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
            let next = match get_path(&self.snapshot, path).and_then(Value::as_f64) {
                Some(v) => Some(v as f32),
                None if *path == "iroriBigPicture.backdropOpacity" => Some(100.0),
                None => None,
            };
            if let Some(v) = next
                && (slider.read(cx).value().start() - v).abs() > f32::EPSILON
            {
                slider.update(cx, |s, cx| s.set_value(v, window, cx));
            }
        }
        self.sync_wine_select(window, cx);
        self.sync_gpu_select(window, cx);
        self.sync_hide_gpu_select(window, cx);
        cx.notify();
    }
}
