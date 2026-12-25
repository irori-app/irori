//! Settings of one game (`Route::GameSettings`). Overridden fields are
//! collected in `Changed` (hidden from the sidebar when zero overrides exist),
//! while active sections are grouped into `Run`, `Graphics & overlay`,
//! `Extras`, and `System`.

mod changed;
mod changed_index;
mod header;
mod routing;
mod sections;
mod sidebar;
mod steam_proton;
mod steam_sync;
mod tools;

pub use sections::GameSection;

use std::collections::HashSet;
use std::rc::Rc;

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
use irori_ui::backend;
use irori_ui::components::{ArtBackdrop, EmptyState};
use irori_ui::hooks::{
    ActivatableViewHandle, CloseFn, EmuPanelKind, FrameGenHandle, OptiLane, RenodxHandle,
    ReshadeHandle, VkBasaltHandle, emu_panel, frame_gen_panel, hex_patches_panel, mods_quick_panel,
    renodx_panel, reshade_panel, vkbasalt_panel,
};
use irori_ui::i18n::t;

use crate::form::{FormTarget, JumpToField, SettingsForm, info_alert};
use crate::i18n::LanguageStamp;
use crate::logs::{LogViewer, LogViewerOptions};
use crate::registry::FieldSection;
use crate::widgets::muted;
use crate::winetricks::WinetricksPanel;

use self::tools::Tool;

struct GraphicsPanels {
    reshade: Option<ReshadeHandle>,
    renodx: Option<RenodxHandle>,
    frame_gen: Option<FrameGenHandle>,
    vkbasalt: Option<VkBasaltHandle>,
    subs: Vec<Subscription>,
}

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
    pub(super) reshade: Option<ReshadeHandle>,
    pub(super) renodx: Option<RenodxHandle>,
    pub(super) frame_gen: Option<FrameGenHandle>,
    pub(super) vkbasalt: Option<VkBasaltHandle>,
    pub(super) hex_patches: Option<ActivatableViewHandle>,
    pub(super) emu_cheats: Option<ActivatableViewHandle>,
    pub(super) emu_textures: Option<ActivatableViewHandle>,
    pub(super) mods_quick: Option<ActivatableViewHandle>,
    running: HashSet<Tool>,
    image_cache: Entity<LruImageCache>,
    pub(super) nav_focus: gpui_kit::FocusHandle,
    pub(super) content_focus: gpui_kit::FocusHandle,
    language: LanguageStamp,
    /// Set when another screen shows the view in place: Back calls it, and
    /// nothing leads off that screen.
    pub(super) on_close: Option<CloseFn>,
    pub(super) changed_index: Option<changed_index::GameChangedIndex>,
    graphics_open: bool,
    proton: steam_proton::SteamProton,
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
        let gfx = Self::build_graphics_panels(&id, optiscaler, window, cx);
        let mods_quick = mods_quick_panel(id.clone(), window, cx);
        let hex_patches = hex_patches_panel(id.clone(), window, cx);
        let emu_cheats = emu_panel(EmuPanelKind::Cheats, id.clone(), window, cx);
        let emu_textures = emu_panel(EmuPanelKind::Textures, id.clone(), window, cx);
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
            reshade: gfx.reshade,
            renodx: gfx.renodx,
            frame_gen: gfx.frame_gen,
            vkbasalt: gfx.vkbasalt,
            hex_patches,
            emu_cheats,
            emu_textures,
            mods_quick,
            running: HashSet::new(),
            image_cache: LruImageCache::new(16, cx),
            nav_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            language: LanguageStamp::new(),
            on_close: None,
            changed_index: None,
            graphics_open: false,
            proton: Default::default(),
            steam_sync: steam_sync::SteamSyncState::default(),
            _subscriptions: [sub, form_obs, jump_sub]
                .into_iter()
                .chain(gfx.subs)
                .collect(),
        };
        this.init_observers(window, cx);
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
        if let Some(mq) = &this.mods_quick {
            (mq.set_embedded)(true, cx);
        }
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
            (opti.activate)(window, cx);
        }
    }

    fn build_graphics_panels(
        id: &GameId,
        optiscaler: Option<irori_ui::hooks::OptiscalerHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> GraphicsPanels {
        let weak = cx.entity().downgrade();
        let opti_for_reshade = optiscaler.clone();
        let weak_reshade = weak.clone();
        let reshade = reshade_panel(
            id.clone(),
            Rc::new(move |window, cx| {
                drop(weak_reshade.update(cx, |this, cx| {
                    if let Some(renodx) = &this.renodx {
                        (renodx.refresh)(window, cx);
                    }
                    if let Some(opti) = &opti_for_reshade {
                        (opti.refresh)(window, cx);
                    }
                    this.refresh_steam_extras(window, cx);
                }));
            }),
            window,
            cx,
        );
        let opti_for_renodx = optiscaler.clone();
        let weak_renodx = weak.clone();
        let weak_enable_rs = weak.clone();
        let renodx = renodx_panel(
            id.clone(),
            Rc::new(move |window, cx| {
                drop(weak_renodx.update(cx, |this, cx| {
                    if let Some(reshade) = &this.reshade {
                        (reshade.refresh)(window, cx);
                    }
                    if let Some(opti) = &opti_for_renodx {
                        (opti.refresh)(window, cx);
                    }
                    this.refresh_steam_extras(window, cx);
                }));
            }),
            Rc::new(move |window, cx| {
                drop(weak_enable_rs.update(cx, |this, cx| {
                    if let Some(reshade) = &this.reshade {
                        (reshade.enable_from_sibling)(window, cx);
                    }
                }));
            }),
            window,
            cx,
        );
        let opti_for_fg = optiscaler.clone();
        let weak_fg = weak.clone();
        let frame_gen = cfg!(target_os = "linux")
            .then(|| {
                frame_gen_panel(
                    id.clone(),
                    optiscaler.clone(),
                    Rc::new(move |window, cx| {
                        drop(weak_fg.update(cx, |this, cx| {
                            if let Some(opti) = &opti_for_fg {
                                (opti.select_lane)(OptiLane::FrameGen, cx);
                            }
                            this.open(GameSection::OptiScaler, window, cx);
                        }));
                    }),
                    window,
                    cx,
                )
            })
            .flatten();
        let vkbasalt = cfg!(target_os = "linux")
            .then(|| vkbasalt_panel(id.clone(), window, cx))
            .flatten();
        let mut subs = Vec::new();
        let notify_weak = |w: gpui_kit::WeakEntity<Self>| -> Rc<dyn Fn(&mut gpui_kit::App)> {
            Rc::new(move |cx| drop(w.update(cx, |_, cx| cx.notify())))
        };
        if let Some(fg) = &frame_gen {
            subs.push((fg.observe)(notify_weak(weak.clone()), cx));
        }
        if let Some(rs) = &reshade {
            subs.push((rs.observe)(notify_weak(weak.clone()), cx));
        }
        if let Some(vk) = &vkbasalt {
            subs.push((vk.observe)(notify_weak(weak.clone()), cx));
        }
        if let Some(opti) = optiscaler {
            (opti.probe_local_manifest)(window, cx);
            subs.push((opti.observe)(notify_weak(weak.clone()), cx));
            let weak_oc = weak.clone();
            (opti.set_on_changed)(
                Rc::new(move |window, cx| {
                    drop(weak_oc.update(cx, |this, cx| {
                        if let Some(rs) = &this.reshade {
                            (rs.refresh)(window, cx);
                        }
                        if let Some(rn) = &this.renodx {
                            (rn.refresh)(window, cx);
                        }
                        this.refresh_steam_extras(window, cx);
                    }));
                }),
                cx,
            );
            let weak_ofg = weak;
            (opti.set_on_open_frame_gen)(
                Rc::new(move |window, cx| {
                    drop(weak_ofg.update(cx, |this, cx| {
                        this.open(GameSection::FrameGen, window, cx);
                    }));
                }),
                cx,
            );
        }
        GraphicsPanels {
            reshade,
            renodx,
            frame_gen,
            vkbasalt,
            subs,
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
        if matches!(
            section,
            GameSection::OptiScaler | GameSection::FrameGen | GameSection::ShadersHdr
        ) {
            self.graphics_open = true;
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

    fn emulator_card(&self, cx: &Context<Self>) -> AnyElement {
        use gpui_kit::component::button::Button;
        let b = backend(cx);
        let game = b.game(&self.id);
        let settings = b.settings.game(&self.id);
        let engine = if settings.engine.is_empty() {
            t("settings.preview.default").to_string()
        } else {
            settings.engine.clone()
        };
        let mut detail = vec![engine];
        if !settings.engine_version.is_empty() {
            detail.push(settings.engine_version.clone());
        }
        if let Some(path) = game.as_ref().and_then(|g| g.install_path()) {
            detail.push(path.display().to_string());
        }
        let system = game
            .as_ref()
            .and_then(|g| g.system.as_ref())
            .map(|s| s.to_uppercase());
        let title = t("settings.game.changed.emulator");
        h_flex()
            .gap_3()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(system.map_or_else(|| title.to_string(), |s| format!("{title} · {s}")))
                    .child(muted(detail.join(" · "), cx).truncate()),
            )
            .child(
                Button::new("rom-emulator")
                    .outline()
                    .rounded_full()
                    .icon(IconName::Gamepad2)
                    .label(t("settings.common.edit"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        irori_ui::hooks::open_play_with(this.id.clone(), window, cx)
                    })),
            )
            .into_any_element()
    }

    fn activate_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            GameSection::Log => {
                self.log.update(cx, |l, cx| l.start(window, cx));
            }
            GameSection::Launch if self.official_proton(cx) && self.uses_wine(cx) => {
                self.refresh_proton(false, false, window, cx)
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
                    if let Some(rs) = &self.reshade {
                        (rs.activate)(window, cx);
                    }
                    if let Some(rn) = &self.renodx {
                        (rn.activate)(window, cx);
                    }
                }
                if self.supports_vkbasalt(cx)
                    && let Some(vk) = &self.vkbasalt
                {
                    (vk.activate)(window, cx);
                }
            }
            GameSection::Mods => {
                if let Some(mq) = &self.mods_quick {
                    (mq.activate)(window, cx);
                }
            }
            GameSection::HexPatches => {
                if let Some(hp) = &self.hex_patches {
                    (hp.activate)(window, cx);
                }
            }
            GameSection::Cheats => {
                if let Some(c) = &self.emu_cheats {
                    (c.activate)(window, cx);
                }
            }
            GameSection::Textures => {
                if let Some(t) = &self.emu_textures {
                    (t.activate)(window, cx);
                }
            }
            GameSection::OptiScaler => {
                self.activate_optiscaler(window, cx);
            }
            GameSection::FrameGen => {
                if let Some(fg) = &self.frame_gen {
                    (fg.activate)(window, cx);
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
                "gamescope" => Some((
                    vec![FieldSection::Performance, FieldSection::Gpu],
                    Some("gamescope"),
                )),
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

    fn render_art_backdrop(&self, cx: &Context<Self>) -> Option<ArtBackdrop> {
        if irori_ui::theme::reduce_transparency(cx) {
            return None;
        }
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
            let highlight_match = searching && self.search_matches_highlight_changed();
            let no_results = searching
                && pages.is_empty()
                && !highlight_match
                && self.form.read(cx).visible_count() == 0;
            let body: AnyElement = self.render_section_body(
                (searching, highlight_match, no_results),
                overridden,
                pages,
                window,
                cx,
            );
            let viewport_rem = f32::from(irori_ui::style::visible_size(window).width)
                / f32::from(window.rem_size());
            let max_w = if searching {
                rems(56.)
            } else if matches!(
                self.section,
                GameSection::Launch
                    | GameSection::DisplayPerformance
                    | GameSection::CloudSaves
                    | GameSection::Replay
                    | GameSection::HexPatches
            ) {
                rems(82.)
            } else if viewport_rem >= 132.0 {
                rems(136.)
            } else {
                rems(112.)
            };
            let pinned_opti_save_bar = (!searching && self.section == GameSection::OptiScaler)
                .then(|| {
                    let opti = self.form.read(cx).optiscaler_panel()?;
                    (opti.render_save_bar)(cx)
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
                                .children(
                                    (!searching
                                        && self.section == GameSection::Launch
                                        && self.id.runner == Runner::Emulation)
                                        .then(|| self.emulator_card(cx)),
                                )
                                .child(body),
                        ),
                )
                .children(pinned_opti_save_bar)
                .into_any_element()
        };
        let backdrop = self.render_art_backdrop(cx);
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
