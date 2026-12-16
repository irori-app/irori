//! Settings of one game (`Route::GameSettings`). Overridden fields are
//! collected in `Changed` (hidden from the sidebar when zero overrides exist),
//! while active sections are grouped into `Run`, `Graphics & overlay`,
//! `Extras`, and `System`.

mod changed;
mod header;
mod routing;
mod sections;
mod sidebar;
mod steam_sync;
mod tools;

pub use sections::GameSection;

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtBackdrop, CapsuleTab, CapsuleTabs, EmptyState};
use irori_ui::hooks::CloseFn;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::form::{FormTarget, JumpToField, SettingsForm, info_alert};
use crate::frame_gen::{FrameGenPanel, OpenOptiscalerFgRequested};
use crate::graphics_mods::GraphicsModsChanged;
use crate::hex_patches::HexPatchesPanel;
use crate::i18n::LanguageStamp;
use crate::logs::{LogViewer, LogViewerOptions};
use crate::mods_quick::ModsQuickPanel;
use crate::optiscaler::{OpenFrameGenRequested, OptiLane};
use crate::registry::FieldSection;
use crate::renodx::{EnableReshadeRequested, RenodxPanel};
use crate::reshade::ReshadePanel;
use crate::vkbasalt_panel::VkBasaltPanel;
use crate::widgets::muted;
use crate::winetricks::WinetricksPanel;

use self::tools::Tool;

/// Settings of one game: the shared form bound to the game's overrides,
/// ReShade/RenoDX panel, prefix tools and the game's log.
pub struct GameSettingsView {
    pub(super) id: GameId,
    pub(super) section: GameSection,
    pub(super) wine_tab: &'static str,
    pub(super) display_perf_tab: &'static str,
    pub(super) search: Entity<InputState>,
    pub(super) query: String,
    pub(super) form: Entity<SettingsForm>,
    log: Entity<LogViewer>,
    pub(super) winetricks: Entity<WinetricksPanel>,
    pub(super) reshade: Entity<ReshadePanel>,
    pub(super) renodx: Entity<RenodxPanel>,
    pub(super) frame_gen: Option<Entity<FrameGenPanel>>,
    pub(super) vkbasalt: Option<Entity<VkBasaltPanel>>,
    pub(super) hex_patches: Entity<HexPatchesPanel>,
    mods_quick: Entity<ModsQuickPanel>,
    running: HashSet<Tool>,
    image_cache: Entity<LruImageCache>,
    pub(super) nav_focus: gpui_kit::FocusHandle,
    pub(super) content_focus: gpui_kit::FocusHandle,
    language: LanguageStamp,
    /// Set when another screen shows the view in place: Back calls it, and
    /// nothing leads off that screen.
    pub(super) on_close: Option<CloseFn>,
    steam_sync: steam_sync::SteamSyncState,
    _subscriptions: Vec<Subscription>,
}

impl GameSettingsView {
    /// Settings of `id`, opened on `section` (a [`GameSection`] route id).
    pub fn new(
        id: GameId,
        section: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.common.search_settings"))
        });
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.query = state.read(cx).value().to_string();
                    this.apply_filter(window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.open_first_search_match(window, cx);
                }
                _ => {}
            },
        );
        let form = cx.new(|cx| SettingsForm::new(FormTarget::Game(id.clone()), window, cx));
        let form_obs = cx.observe(&form, |_, _, cx| cx.notify());
        let jump_sub = cx.subscribe_in(&form, window, |this, _, ev: &JumpToField, window, cx| {
            this.jump_to_field(ev.0, window, cx);
        });
        form.update(cx, |f, cx| f.load_wine_versions(window, cx));
        let optiscaler = form.read(cx).optiscaler_panel();
        let b = backend(cx);
        let log_path = b.game_log(&id);
        // The upload name identifies the log at the paste service and in the
        // upload history, so it stays the same in every language.
        let log_name = format!(
            "Log of {}",
            b.game(&id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string())
        );
        let log = cx.new(|cx| {
            LogViewer::new(
                log_path,
                Some(log_name.into()),
                LogViewerOptions {
                    compact: false,
                    show_header_actions: true,
                    game_id: Some(id.clone()),
                },
                window,
                cx,
            )
        });
        let winetricks = {
            let id = id.clone();
            cx.new(|cx| WinetricksPanel::new(id, window, cx))
        };
        let reshade = {
            let id = id.clone();
            cx.new(|cx| ReshadePanel::new(id, window, cx))
        };
        let renodx = {
            let id = id.clone();
            cx.new(|cx| RenodxPanel::new(id, window, cx))
        };
        let frame_gen = cfg!(target_os = "linux").then(|| {
            let id = id.clone();
            let opti = optiscaler.clone();
            cx.new(|_| FrameGenPanel::new(id).with_optiscaler(opti))
        });
        let vkbasalt = cfg!(target_os = "linux").then(|| {
            let id = id.clone();
            cx.new(|cx| VkBasaltPanel::new(id, window, cx))
        });
        let opti_for_reshade = optiscaler.clone();
        let opti_for_renodx = optiscaler.clone();
        let mut mods_changed = vec![
            cx.subscribe_in(
                &reshade,
                window,
                move |this, _, _: &GraphicsModsChanged, window, cx| {
                    this.renodx.update(cx, |r, cx| r.refresh(window, cx));
                    if let Some(opti) = &opti_for_reshade {
                        opti.update(cx, |o, cx| o.refresh(window, cx));
                    }
                    this.refresh_steam_extras(window, cx);
                },
            ),
            cx.subscribe_in(
                &renodx,
                window,
                move |this, _, _: &GraphicsModsChanged, window, cx| {
                    this.reshade.update(cx, |r, cx| r.refresh(window, cx));
                    if let Some(opti) = &opti_for_renodx {
                        opti.update(cx, |o, cx| o.refresh(window, cx));
                    }
                    this.refresh_steam_extras(window, cx);
                },
            ),
            cx.subscribe_in(
                &renodx,
                window,
                |this, _, _: &EnableReshadeRequested, window, cx| {
                    this.reshade
                        .update(cx, |r, cx| r.enable_from_sibling(window, cx));
                },
            ),
        ];
        if let Some(fg) = &frame_gen {
            mods_changed.push(cx.observe(fg, |_, _, cx| cx.notify()));
            let opti_for_fg = optiscaler.clone();
            mods_changed.push(cx.subscribe_in(
                fg,
                window,
                move |this, _, _: &OpenOptiscalerFgRequested, window, cx| {
                    if let Some(opti) = &opti_for_fg {
                        opti.update(cx, |o, cx| o.select_lane(OptiLane::FrameGen, cx));
                    }
                    this.open(GameSection::OptiScaler, window, cx);
                },
            ));
        }
        mods_changed.push(cx.observe(&reshade, |_, _, cx| cx.notify()));
        if let Some(vk) = &vkbasalt {
            mods_changed.push(cx.observe(vk, |_, _, cx| cx.notify()));
        }
        if let Some(opti) = optiscaler {
            opti.update(cx, |o, cx| o.probe_local_manifest(window, cx));
            mods_changed.push(cx.observe(&opti, |_, _, cx| cx.notify()));
            mods_changed.push(cx.subscribe_in(
                &opti,
                window,
                |this, _, _: &GraphicsModsChanged, window, cx| {
                    this.reshade.update(cx, |r, cx| r.refresh(window, cx));
                    this.renodx.update(cx, |r, cx| r.refresh(window, cx));
                    this.refresh_steam_extras(window, cx);
                },
            ));
            mods_changed.push(cx.subscribe_in(
                &opti,
                window,
                |this, _, _: &OpenFrameGenRequested, window, cx| {
                    this.open(GameSection::FrameGen, window, cx);
                },
            ));
        }
        let library = models(cx).library.clone();
        let observe = cx.observe_in(&library, window, |this, _, window, cx| {
            let valid = this.sections(cx);
            if !valid.contains(&this.section) {
                let fallback = this.default_section(cx);
                this.open(fallback, window, cx);
                return;
            }
            let subtabs = this.active_subtabs(cx);
            if !subtabs.is_empty() {
                let current = match this.section {
                    GameSection::Wine => this.wine_tab,
                    GameSection::DisplayPerformance => this.display_perf_tab,
                    _ => "",
                };
                if !subtabs.iter().any(|t| t.id == current) {
                    this.open(this.section, window, cx);
                    return;
                }
            }
            cx.notify();
        });
        let mods_quick = {
            let id = id.clone();
            cx.new(|_| ModsQuickPanel::new(id, false))
        };
        let hex_patches = {
            let id = id.clone();
            cx.new(|cx| HexPatchesPanel::new(id, window, cx))
        };
        let mut this = Self {
            id,
            section: GameSection::Launch,
            wine_tab: "compatibility",
            display_perf_tab: "display-gpu",
            search,
            query: String::new(),
            form,
            log,
            winetricks,
            reshade,
            renodx,
            frame_gen,
            vkbasalt,
            hex_patches,
            mods_quick,
            running: HashSet::new(),
            image_cache: LruImageCache::new(16, cx),
            nav_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            language: LanguageStamp::new(),
            on_close: None,
            steam_sync: steam_sync::SteamSyncState::default(),
            _subscriptions: [sub, form_obs, jump_sub, observe]
                .into_iter()
                .chain(mods_changed)
                .collect(),
        };
        this.init_steam_sync(window, cx);
        match GameSection::parse_route(&section) {
            Some((sec, sub)) => this.open_with_subtab(sec, sub, window, cx),
            None => {
                let initial = this.default_section(cx);
                this.open(initial, window, cx);
            }
        }
        this
    }

    /// Settings of `id` shown in place by another screen (Big Picture), on
    /// the game's first section: Back calls `on_close`, and the link to the
    /// game defaults, which would leave that screen, is left out.
    pub fn embedded(
        id: GameId,
        on_close: CloseFn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(id, SharedString::default(), window, cx);
        this.on_close = Some(on_close);
        this.mods_quick.update(cx, |m, _| m.set_embedded(true));
        this
    }

    /// The game whose settings are shown.
    pub fn game_id(&self) -> &GameId {
        &self.id
    }

    /// The shared form bound to this game.
    pub fn form(&self) -> &Entity<SettingsForm> {
        &self.form
    }

    /// Show a section (route id) without recreating the view.
    pub fn set_section(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match GameSection::parse_route(id) {
            Some((sec, sub)) => self.open_with_subtab(sec, sub, window, cx),
            None => {
                let fallback = self.default_section(cx);
                self.open(fallback, window, cx);
            }
        }
    }

    /// The section shown.
    pub fn section(&self) -> GameSection {
        self.section
    }

    #[cfg(test)]
    pub(crate) fn search_input(&self) -> Entity<InputState> {
        self.search.clone()
    }

    #[cfg(test)]
    pub(crate) fn active_subtab_for_test(&self) -> Option<&'static str> {
        match self.section {
            GameSection::Wine => Some(self.wine_tab),
            GameSection::DisplayPerformance => Some(self.display_perf_tab),
            _ => None,
        }
    }

    fn activate_optiscaler(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opti) = self.form.read(cx).optiscaler_panel() {
            opti.update(cx, |o, cx| o.activate(window, cx));
        }
    }

    pub(super) fn open(
        &mut self,
        section: GameSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_with_subtab(section, None, window, cx);
    }

    pub(super) fn open_with_subtab(
        &mut self,
        section: GameSection,
        subtab: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let legacy_perf = subtab == Some("frame-rate");
        let subtab = match subtab {
            Some("frame-rate" | "performance") => Some("display-gpu"),
            other => other,
        };
        let valid = self.sections(cx);
        let section = if valid.contains(&section) {
            section
        } else if section == GameSection::DisplayPerformance
            && legacy_perf
            && valid.contains(&GameSection::PerformanceHud)
        {
            GameSection::PerformanceHud
        } else {
            self.default_section(cx)
        };
        if self.section == GameSection::Log && section != GameSection::Log {
            self.log.update(cx, |l, _| l.stop());
        }
        self.section = section;
        match section {
            GameSection::Wine => {
                let tabs = self.wine_tabs(cx);
                if let Some(req) = subtab
                    && tabs.iter().any(|t| t.id == req)
                {
                    self.wine_tab = req;
                } else if !tabs.iter().any(|t| t.id == self.wine_tab)
                    && let Some(first) = tabs.first()
                {
                    self.wine_tab = first.id;
                }
            }
            GameSection::DisplayPerformance => {
                let tabs = self.display_perf_tabs(cx);
                if let Some(req) = subtab
                    && tabs.iter().any(|t| t.id == req)
                {
                    self.display_perf_tab = req;
                } else if !tabs.iter().any(|t| t.id == self.display_perf_tab)
                    && let Some(first) = tabs.first()
                {
                    self.display_perf_tab = first.id;
                }
            }
            _ => {}
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.activate_section(window, cx);
        self.apply_filter(window, cx);
        if legacy_perf
            && self.section == GameSection::DisplayPerformance
            && let Some(spec) = crate::registry::find("enableDXVKFpsLimit")
        {
            self.form
                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
        }
    }

    pub(super) fn set_active_subtab(
        &mut self,
        tab_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.section {
            GameSection::Wine => self.wine_tab = tab_id,
            GameSection::DisplayPerformance => self.display_perf_tab = tab_id,
            _ => return,
        }
        self.activate_section(window, cx);
        self.apply_filter(window, cx);
    }

    fn activate_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            GameSection::Log => {
                self.log.update(cx, |l, cx| l.start(window, cx));
            }
            GameSection::Wine
                if self.wine_tab == "tools"
                    && self.id.runner != Runner::Steam
                    && self.uses_wine(cx) =>
            {
                self.winetricks.update(cx, |w, cx| w.activate(window, cx));
            }
            GameSection::ShadersHdr => {
                if self.supports_graphics_mods(cx) {
                    self.reshade.update(cx, |r, cx| r.activate(window, cx));
                    self.renodx.update(cx, |r, cx| r.activate(window, cx));
                }
                if self.supports_vkbasalt(cx)
                    && let Some(vk) = &self.vkbasalt
                {
                    vk.update(cx, |v, cx| v.activate(window, cx));
                }
            }
            GameSection::Mods => {
                self.mods_quick.update(cx, |m, cx| m.activate(window, cx));
            }
            GameSection::HexPatches => {
                self.hex_patches.update(cx, |h, cx| h.activate(window, cx));
            }
            GameSection::OptiScaler => {
                self.activate_optiscaler(window, cx);
            }
            GameSection::FrameGen => {
                if let Some(fg) = &self.frame_gen {
                    fg.update(cx, |f, cx| f.activate(window, cx));
                }
            }
            _ => {}
        }
    }

    fn resolved_form_filter(&self) -> Option<(Vec<FieldSection>, Option<&'static str>)> {
        match self.section {
            GameSection::Wine if self.wine_tab != "tools" => Some((vec![FieldSection::Wine], None)),
            GameSection::Launch => Some((vec![FieldSection::Launch], None)),
            GameSection::DisplayPerformance => match self.display_perf_tab {
                "gamescope" => Some((vec![FieldSection::Performance], Some("gamescope"))),
                _ => Some((
                    vec![FieldSection::Performance, FieldSection::Gpu],
                    Some("display-perf"),
                )),
            },
            GameSection::PerformanceHud => Some((vec![FieldSection::Performance], Some("hud"))),
            GameSection::OptiScaler => Some((vec![FieldSection::Performance], Some("optiscaler"))),
            GameSection::Replay => Some((vec![FieldSection::Performance], Some("replay"))),
            GameSection::CloudSaves => Some((vec![FieldSection::CloudSaves], None)),
            GameSection::Artwork => Some((vec![FieldSection::Artwork], None)),
            _ => None,
        }
    }

    fn apply_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        let changed = self.section == GameSection::Changed;
        let filter = self.resolved_form_filter();
        self.form.update(cx, |f, cx| {
            if !q.is_empty() {
                f.set_query(&q, cx);
                f.set_subtab(None, cx);
            } else if changed {
                f.set_changed_only(cx);
                f.set_subtab(None, cx);
            } else if let Some((sections, subtab)) = filter {
                f.set_sections(sections, cx);
                f.set_subtab(subtab, cx);
            }
        });
        if !q.is_empty() {
            self.activate_optiscaler(window, cx);
        }
        cx.notify();
    }

    fn render_subtabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = self.active_subtabs(cx);
        if tabs.len() < 2 {
            return None;
        }
        let (id, current) = match self.section {
            GameSection::Wine => ("game-wine-tabs", self.wine_tab),
            GameSection::DisplayPerformance => ("game-display-perf-tabs", self.display_perf_tab),
            _ => return None,
        };
        let selected = tabs.iter().position(|t| t.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|t| t.id).collect();
        Some(
            div()
                .pb_2()
                .child(
                    CapsuleTabs::new(id)
                        .selected_index(selected)
                        .children(
                            tabs.iter()
                                .map(|tab| CapsuleTab::new(t(tab.label_key)).icon(tab.icon)),
                        )
                        .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                            if let Some(&tab_id) = tab_ids.get(*ix) {
                                this.set_active_subtab(tab_id, window, cx);
                            }
                        })),
                )
                .into_any_element(),
        )
    }
}

impl Render for GameSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                let placeholder = t("settings.common.search_settings");
                this.search
                    .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            });
        }
        let searching = !self.query.trim().is_empty();
        let overridden = self.form.read(cx).overridden_count();
        let known = backend(cx).game(&self.id).is_some();
        let nav = self.render_sidebar(searching, overridden, cx);
        let header_bar = self.render_header(overridden, window, cx);

        if !known {
            return h_flex()
                .size_full()
                .child(
                    EmptyState::new(IconName::Gamepad2, t("settings.game.unknown.title"))
                        .description(t("settings.game.unknown.description")),
                )
                .into_any_element();
        }

        let content: AnyElement = if !searching && self.section == GameSection::Log {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(header_bar)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .max_w(rems(84.))
                        .p_5()
                        .child(self.log.clone()),
                )
                .into_any_element()
        } else {
            let wine_note =
                (!searching && self.section == GameSection::Wine && !self.uses_wine(cx))
                    .then(|| info_alert("native-note", t("settings.game.native_note")));
            let steam_note = (!searching
                && steam_sync::show_steam_note(
                    self.id.runner,
                    self.section,
                    irori_core::HudBackend::current().is_supported(),
                ))
            .then(|| info_alert("steam-note", t("settings.game.steam_note")));
            let subtabs = (!searching).then(|| self.render_subtabs(cx)).flatten();
            let pages = if searching {
                self.matching_pages(cx)
            } else {
                Vec::new()
            };
            let no_results =
                searching && pages.is_empty() && self.form.read(cx).visible_count() == 0;
            let body: AnyElement = if !searching && self.section == GameSection::Mods {
                self.mods_quick.clone().into_any_element()
            } else if !searching && self.section == GameSection::HexPatches {
                self.hex_patches.clone().into_any_element()
            } else if !searching && self.section == GameSection::FrameGen {
                self.frame_gen
                    .clone()
                    .map(|fg| fg.into_any_element())
                    .unwrap_or_else(|| div().into_any_element())
            } else if !searching && self.section == GameSection::ShadersHdr {
                self.render_reshade(window, cx)
            } else if !searching && self.section == GameSection::Wine && self.wine_tab == "tools" {
                self.render_tools(window, cx)
            } else if !searching && self.section == GameSection::Changed && overridden == 0 {
                EmptyState::new(IconName::CircleCheck, t("settings.game.changed.none_title"))
                    .description(t("settings.game.changed.none"))
                    .into_any_element()
            } else if !searching && self.section == GameSection::Changed {
                self.render_changed(window, cx)
            } else if no_results {
                EmptyState::new(
                    IconName::Search,
                    t_args("settings.common.no_match", &[("query", self.query.trim())]),
                )
                .description(t("settings.search.empty_hint_game"))
                .into_any_element()
            } else if searching && !pages.is_empty() {
                self.render_search_with_pages(pages, cx)
            } else {
                self.form.clone().into_any_element()
            };
            let viewport_rem = f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size());
            let max_w = if searching {
                rems(56.)
            } else if viewport_rem >= 132.0 {
                rems(136.)
            } else {
                rems(112.)
            };
            let pinned_opti_save_bar = (!searching && self.section == GameSection::OptiScaler)
                .then(|| {
                    let opti = self.form.read(cx).optiscaler_panel()?;
                    opti.read(cx).render_save_bar(opti.clone(), cx)
                })
                .flatten();
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(header_bar)
                .child(
                    div()
                        .id("game-settings-content")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(max_w)
                                .px_5()
                                .pt_3()
                                .pb_8()
                                .gap_2()
                                .when(searching && !no_results, |v| {
                                    v.child(muted(t("settings.common.search_results"), cx))
                                })
                                .children(subtabs)
                                .children(wine_note)
                                .children(steam_note)
                                .child(body),
                        ),
                )
                .children(pinned_opti_save_bar)
                .into_any_element()
        };
        let backdrop = (!irori_ui::theme::reduce_transparency(cx))
            .then(|| {
                let art = backend(cx)
                    .game(&self.id)
                    .and_then(|g| g.hero_art().map(str::to_owned))?;
                Some(
                    ArtBackdrop::new(Some(art))
                        .radius(gpui_kit::px(0.))
                        .panel_backed()
                        .soft_blur()
                        .strength(0.50)
                        .dim(0.30)
                        .image_cache(&self.image_cache),
                )
            })
            .flatten();
        let has_backdrop = backdrop.is_some();
        let content_pane = v_flex()
            .track_focus(&self.content_focus)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(irori_ui::glass::solid_pages(cx) && !has_backdrop, |this| {
                this.bg(cx.theme().background)
            })
            .children(backdrop)
            .child(content);
        irori_ui::focus_zones::register_zone(
            irori_ui::focus_zones::ZoneSlot::SubNav,
            &self.nav_focus,
            window,
            cx,
        );
        irori_ui::focus_zones::register_zone(
            irori_ui::focus_zones::ZoneSlot::Content,
            &self.content_focus,
            window,
            cx,
        );
        h_flex()
            .image_cache(self.image_cache.clone())
            .id("game-settings")
            .relative()
            .size_full()
            .items_stretch()
            .on_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" && !this.query.is_empty() {
                        this.clear_search(window, cx);
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, window, cx| {
                    this.step_navigation(-1, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, window, cx| {
                    this.step_navigation(1, window, cx);
                }),
            )
            .child(nav)
            .child(content_pane)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
