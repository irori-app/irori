//! Settings of one game (`Route::GameSettings`). Overridden fields are
//! collected in `Changed` (hidden from the sidebar when zero overrides exist),
//! while active sections are grouped into `Run`, `Graphics & overlay`,
//! `Extras`, and `System`.

mod changed;
mod sidebar;
mod tools;

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, InstallPlatform, Runner};
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtBackdrop, EmptyState};
use irori_ui::hooks::CloseFn;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models};

use crate::form::{FormTarget, SettingsForm, info_alert};
use crate::frame_gen::FrameGenPanel;
use crate::graphics_mods::GraphicsModsChanged;
use crate::hex_patches::HexPatchesPanel;
use crate::i18n::{LanguageStamp, english};
use crate::logs::{LogViewer, LogViewerOptions};
use crate::mods_quick::ModsQuickPanel;
use crate::registry::FieldSection;
use crate::renodx::RenodxPanel;
use crate::reshade::ReshadePanel;
use crate::vkbasalt_panel::VkBasaltPanel;
use crate::widgets::{CAPSULE_RADIUS, group_heading, muted};
use crate::winetricks::WinetricksPanel;

use self::tools::Tool;

/// Sections of a game's settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSection {
    /// What the game changes from the defaults, from every section.
    Changed,
    Wine,
    Launch,
    Performance,
    Gamescope,
    Gpu,
    PerformanceHud,
    Optiscaler,
    FrameGen,
    Reshade,
    Replay,
    Mods,
    HexPatches,
    CloudSaves,
    Artwork,
    Tools,
    Log,
}

impl GameSection {
    pub const ALL: [GameSection; 17] = [
        GameSection::Changed,
        GameSection::Wine,
        GameSection::Launch,
        GameSection::Performance,
        GameSection::Gamescope,
        GameSection::Gpu,
        GameSection::PerformanceHud,
        GameSection::Optiscaler,
        GameSection::FrameGen,
        GameSection::Reshade,
        GameSection::Replay,
        GameSection::Mods,
        GameSection::HexPatches,
        GameSection::CloudSaves,
        GameSection::Artwork,
        GameSection::Tools,
        GameSection::Log,
    ];

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
            GameSection::Changed => "changed",
            GameSection::Wine => "wine",
            GameSection::Launch => "launch",
            GameSection::Performance => "performance",
            GameSection::Gamescope => "gamescope",
            GameSection::Gpu => "gpu",
            GameSection::PerformanceHud => "hud",
            GameSection::Optiscaler => "optiscaler",
            GameSection::FrameGen => "frame-gen",
            GameSection::Reshade => "reshade",
            GameSection::Replay => "replay",
            GameSection::Mods => "mods",
            GameSection::HexPatches => "hex-patches",
            GameSection::CloudSaves => "saves",
            GameSection::Artwork => "art",
            GameSection::Tools => "tools",
            GameSection::Log => "log",
        }
    }

    /// Parse a route id. Unknown ids open the first section that applies.
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "changed" | "overrides" => GameSection::Changed,
            "wine" | "proton" => GameSection::Wine,
            "launch" | "advanced" | "actions" => GameSection::Launch,
            "performance" | "other" => GameSection::Performance,
            "gamescope" => GameSection::Gamescope,
            "gpu" | "graphics" => GameSection::Gpu,
            "hud" | "in-game-stats" | "fps-overlay" | "mangohud" => GameSection::PerformanceHud,
            "optiscaler" | "upscaling" => GameSection::Optiscaler,
            "frame-gen" | "frame-generation" | "frame-interpolation" | "mako" | "lsfg" | "afmf" => {
                GameSection::FrameGen
            }
            "reshade" | "renodx" | "hdr" | "vkbasalt" | "post-processing" => GameSection::Reshade,
            "replay" | "clips" => GameSection::Replay,
            "mods" | "mod-store" | "profiles" => GameSection::Mods,
            "hex-patches" | "hex" | "hex-editor" | "ultrawide" => GameSection::HexPatches,
            "saves" | "sync" | "cloud" => GameSection::CloudSaves,
            "art" | "artwork" | "metadata" => GameSection::Artwork,
            "tools" => GameSection::Tools,
            "log" | "logs" => GameSection::Log,
            _ => return None,
        })
    }

    fn label_key(self) -> &'static str {
        match self {
            GameSection::Changed => "settings.game.section.changed",
            GameSection::Wine => "settings.game.section.wine",
            GameSection::Launch => "settings.game.section.launch",
            GameSection::Performance => "settings.game.section.performance",
            GameSection::Gamescope => "settings.game.section.gamescope",
            GameSection::Gpu => "settings.game.section.gpu",
            GameSection::PerformanceHud => "settings.page.performance_hud",
            GameSection::Optiscaler => "settings.game.section.upscaling",
            GameSection::FrameGen => "settings.upscaling.tab.frame_gen",
            GameSection::Reshade => "settings.game.section.reshade",
            GameSection::Replay => "settings.game.section.clips",
            GameSection::Mods => "settings.game.section.mods",
            GameSection::HexPatches => "settings.game.section.hex_patches",
            GameSection::CloudSaves => "settings.game.section.saves",
            GameSection::Artwork => "settings.game.section.artwork",
            GameSection::Tools => "settings.game.section.tools",
            GameSection::Log => "settings.game.section.log",
        }
    }

    /// Name of the section in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    fn search_keywords(self) -> &'static str {
        match self {
            GameSection::Changed => "changed overrides modified custom reset default",
            GameSection::Gamescope => {
                "gamescope compositor resolution upscale fsr nis integer stretch hdr borderless fullscreen cursor"
            }
            GameSection::PerformanceHud => {
                "hud mangohud metal overlay fps frametime stats vsync in-game stats"
            }
            GameSection::Optiscaler => {
                "optiscaler upscaling dlss xess fsr upscaler fakenvapi optipatcher reflex latencyflex"
            }
            GameSection::FrameGen => "frame generation interpolation lsfg mako afmf smooth motion",
            GameSection::Reshade => {
                "reshade renodx hdr shaders presets post-processing hotkey effects vkbasalt cas fxaa smaa dls sweetfx quint"
            }
            GameSection::Replay => "clips replay clip record video capture shadowplay buffer",
            GameSection::Mods => "mods thunderstore nexus gamebanana profiles vanilla",
            GameSection::HexPatches => {
                "hex patch editor binary exe ultrawide 21:9 32:9 aspect ratio fov black bars backup restore"
            }
            GameSection::Tools => "tools prefix winecfg winetricks run exe kill dxvk vkd3d",
            GameSection::Log => "log logs diagnostics troubleshoot fix output launcher debug crash",
            _ => "",
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            GameSection::Changed => IconName::RotateCcw,
            GameSection::Wine => IconName::Wine,
            GameSection::Launch => IconName::Rocket,
            GameSection::Performance => IconName::Gauge,
            GameSection::Gamescope => IconName::Monitor,
            GameSection::Gpu => IconName::Gpu,
            GameSection::PerformanceHud => IconName::Activity,
            GameSection::Optiscaler => IconName::Scaling,
            GameSection::FrameGen => IconName::FastForward,
            GameSection::Reshade => IconName::Sparkles,
            GameSection::Replay => IconName::Video,
            GameSection::Mods => IconName::Puzzle,
            GameSection::HexPatches => IconName::FileBraces,
            GameSection::CloudSaves => IconName::Cloud,
            GameSection::Artwork => IconName::Images,
            GameSection::Tools => IconName::Hammer,
            GameSection::Log => IconName::Stethoscope,
        }
    }

    fn field_section(self) -> Option<FieldSection> {
        match self {
            GameSection::Wine => Some(FieldSection::Wine),
            GameSection::PerformanceHud
            | GameSection::Gamescope
            | GameSection::Optiscaler
            | GameSection::Replay
            | GameSection::Performance => Some(FieldSection::Performance),
            GameSection::Gpu => Some(FieldSection::Gpu),
            GameSection::Artwork => Some(FieldSection::Artwork),
            GameSection::Launch => Some(FieldSection::Launch),
            GameSection::CloudSaves => Some(FieldSection::CloudSaves),
            _ => None,
        }
    }

    fn field_subtab(self) -> Option<&'static str> {
        match self {
            GameSection::PerformanceHud => Some("hud"),
            GameSection::Gamescope => Some("gamescope"),
            GameSection::Optiscaler => Some("optiscaler"),
            GameSection::Replay => Some("replay"),
            GameSection::Performance => Some("performance"),
            _ => None,
        }
    }
}

/// Settings of one game: the shared form bound to the game's overrides,
/// ReShade/RenoDX panel, prefix tools and the game's log.
pub struct GameSettingsView {
    pub(super) id: GameId,
    pub(super) section: GameSection,
    pub(super) search: Entity<InputState>,
    query: String,
    form: Entity<SettingsForm>,
    log: Entity<LogViewer>,
    pub(super) winetricks: Entity<WinetricksPanel>,
    pub(super) reshade: Entity<ReshadePanel>,
    pub(super) renodx: Entity<RenodxPanel>,
    pub(super) frame_gen: Option<Entity<FrameGenPanel>>,
    pub(super) vkbasalt: Option<Entity<VkBasaltPanel>>,
    pub(super) postfx_tab: usize,
    pub(super) hex_patches: Entity<HexPatchesPanel>,
    mods_quick: Entity<ModsQuickPanel>,
    running: HashSet<Tool>,
    image_cache: Entity<LruImageCache>,
    language: LanguageStamp,
    /// Set when another screen shows the view in place: Back calls it, and
    /// nothing leads off that screen.
    on_close: Option<CloseFn>,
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
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    this.apply_filter(window, cx);
                }
            },
        );
        let form = cx.new(|cx| SettingsForm::new(FormTarget::Game(id.clone()), window, cx));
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
            cx.new(|_| FrameGenPanel::new(id))
        });
        let vkbasalt = cfg!(target_os = "linux").then(|| {
            let id = id.clone();
            cx.new(|cx| VkBasaltPanel::new(id, window, cx))
        });
        // RenoDX installs ReShade's build with add-on support, removing ReShade
        // removes RenoDX, and graphics mods may share or release proxy DLL slots:
        // each panel reads the others' changes.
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
                },
            ),
        ];
        if let Some(fg) = &frame_gen {
            mods_changed.push(cx.observe(fg, |_, _, cx| cx.notify()));
        }
        if let Some(opti) = optiscaler {
            mods_changed.push(cx.subscribe_in(
                &opti,
                window,
                |this, _, _: &GraphicsModsChanged, window, cx| {
                    this.reshade.update(cx, |r, cx| r.refresh(window, cx));
                    this.renodx.update(cx, |r, cx| r.refresh(window, cx));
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
            search,
            query: String::new(),
            form,
            log,
            winetricks,
            reshade,
            renodx,
            frame_gen,
            vkbasalt,
            postfx_tab: 0,
            hex_patches,
            mods_quick,
            running: HashSet::new(),
            image_cache: LruImageCache::new(16, cx),
            language: LanguageStamp::new(),
            on_close: None,
            _subscriptions: [sub, observe].into_iter().chain(mods_changed).collect(),
        };
        let initial = GameSection::from_id(&section).unwrap_or_else(|| this.default_section(cx));
        this.open(initial, window, cx);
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
        let section = GameSection::from_id(id).unwrap_or_else(|| self.default_section(cx));
        self.open(section, window, cx);
    }

    fn activate_optiscaler(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opti) = self.form.read(cx).optiscaler_panel() {
            opti.update(cx, |o, cx| o.activate(window, cx));
        }
    }

    fn step_section(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.trim().is_empty() {
            return;
        }
        let overridden = self.form.read(cx).overridden_count();
        let sections: Vec<GameSection> = self
            .sections(cx)
            .into_iter()
            .filter(|&s| {
                s != GameSection::Changed || overridden > 0 || self.section == GameSection::Changed
            })
            .collect();
        if sections.len() <= 1 {
            return;
        }
        let idx = sections
            .iter()
            .position(|&s| s == self.section)
            .unwrap_or(0);
        let len = sections.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        if let Some(&section) = sections.get(next) {
            self.open(section, window, cx);
        }
    }

    fn platform(&self, cx: &Context<Self>) -> Option<InstallPlatform> {
        backend(cx)
            .game(&self.id)
            .and_then(|g| g.installed_platform())
    }

    pub(super) fn uses_wine(&self, cx: &Context<Self>) -> bool {
        self.platform(cx).is_none_or(InstallPlatform::needs_wine)
    }

    pub(super) fn supports_graphics_mods(&self, cx: &Context<Self>) -> bool {
        backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_reshade(&g))
    }

    fn has_subtab_fields(&self, subtab: &'static str, cx: &Context<Self>) -> bool {
        let is_steam = self.id.runner == Runner::Steam;
        let aurelia_launch = if is_steam {
            let app = backend(cx).settings.app();
            app.steam_use_aurelia && app.steam_aurelia_launch
        } else {
            false
        };
        crate::registry::FIELDS.iter().any(|f| {
            f.section == FieldSection::Performance
                && f.supported_on_host()
                && (!is_steam || f.applies_to_steam_for(aurelia_launch))
                && crate::layout::game_subtab_of(f) == Some(subtab)
        })
    }

    /// Sections that apply to this game. Steam starts its own games,
    /// so a Steam game has no Wine, graphics, prefix tools or game log;
    /// `Launch`, `FPS overlay` (Linux and macOS), `Upscaling` and `ReShade`
    /// (Windows builds), `Clips` (Linux), `Mods`, `Saves`, and `Artwork`
    /// appear when applicable.
    pub(super) fn sections(&self, cx: &Context<Self>) -> Vec<GameSection> {
        if self.id.runner.is_read_only() {
            return vec![GameSection::Changed, GameSection::Artwork];
        }
        let supports_mods = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_mods(&g));
        let graphics_mods = self.supports_graphics_mods(cx);
        let linux_graphics = graphics_mods
            || (cfg!(target_os = "linux")
                && backend(cx).game(&self.id).is_some_and(|g| g.is_installed));
        let supports_frame_gen = self.frame_gen.is_some() && linux_graphics;
        let supports_hex = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::hex_patch::supports_hex_patches(&g));
        let has_hud = self.has_subtab_fields("hud", cx);
        let has_gamescope = self.has_subtab_fields("gamescope", cx);
        let has_replay = self.has_subtab_fields("replay", cx);
        let has_perf = self.has_subtab_fields("performance", cx);

        if self.id.runner != Runner::Steam {
            return GameSection::ALL
                .into_iter()
                .filter(|s| match s {
                    GameSection::PerformanceHud => has_hud,
                    GameSection::Gamescope => has_gamescope,
                    GameSection::Optiscaler => graphics_mods,
                    GameSection::FrameGen => supports_frame_gen,
                    GameSection::Reshade => linux_graphics,
                    GameSection::Replay => has_replay,
                    GameSection::Performance => has_perf,
                    GameSection::Mods => supports_mods,
                    GameSection::HexPatches => supports_hex,
                    _ => true,
                })
                .collect();
        }
        GameSection::ALL
            .into_iter()
            .filter(|s| match s {
                GameSection::Changed => true,
                GameSection::Launch | GameSection::CloudSaves | GameSection::Artwork => true,
                GameSection::PerformanceHud => has_hud,
                GameSection::Gamescope => has_gamescope,
                GameSection::Optiscaler => graphics_mods,
                GameSection::FrameGen => supports_frame_gen,
                GameSection::Reshade => linux_graphics,
                GameSection::Replay => has_replay,
                GameSection::Performance => has_perf,
                GameSection::Mods => supports_mods,
                GameSection::HexPatches => supports_hex,
                GameSection::Wine | GameSection::Gpu | GameSection::Tools | GameSection::Log => {
                    false
                }
            })
            .collect()
    }

    fn matching_pages(&self, cx: &Context<Self>) -> Vec<GameSection> {
        let q = irori_services::search::fold(&self.query);
        if q.is_empty() {
            return Vec::new();
        }
        self.sections(cx)
            .into_iter()
            .filter(|&s| {
                let keywords = s.search_keywords();
                if keywords.is_empty() {
                    return false;
                }
                let hay = irori_services::search::fold(&format!(
                    "{} {} {}",
                    s.label(),
                    english(s.label_key()),
                    keywords
                ));
                q.split(' ').all(|tok| hay.contains(tok))
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn search_input(&self) -> Entity<InputState> {
        self.search.clone()
    }

    fn default_section(&self, cx: &Context<Self>) -> GameSection {
        let sections = self.sections(cx);
        if self.id.runner == Runner::Steam {
            return if sections.contains(&GameSection::Launch) {
                GameSection::Launch
            } else {
                sections.get(1).copied().unwrap_or(GameSection::Changed)
            };
        }
        if self.uses_wine(cx) && sections.contains(&GameSection::Wine) {
            GameSection::Wine
        } else if sections.contains(&GameSection::Launch) {
            GameSection::Launch
        } else {
            sections.get(1).copied().unwrap_or(GameSection::Changed)
        }
    }

    /// The section shown.
    pub fn section(&self) -> GameSection {
        self.section
    }

    pub(super) fn open(
        &mut self,
        section: GameSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let valid = self.sections(cx);
        let section = if valid.contains(&section) {
            section
        } else if section == GameSection::Performance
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
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        if section == GameSection::Log {
            self.log.update(cx, |l, cx| l.start(window, cx));
        }
        if section == GameSection::Tools && self.id.runner != Runner::Steam && self.uses_wine(cx) {
            self.winetricks.update(cx, |w, cx| w.activate(window, cx));
        }
        if section == GameSection::Reshade {
            self.reshade.update(cx, |r, cx| r.activate(window, cx));
            self.renodx.update(cx, |r, cx| r.activate(window, cx));
            if let Some(vk) = &self.vkbasalt {
                vk.update(cx, |v, cx| v.activate(window, cx));
            }
        }
        if section == GameSection::Mods {
            self.mods_quick.update(cx, |m, cx| m.activate(window, cx));
        }
        if section == GameSection::HexPatches {
            self.hex_patches.update(cx, |h, cx| h.activate(window, cx));
        }
        if section == GameSection::Optiscaler {
            self.activate_optiscaler(window, cx);
        }
        if section == GameSection::FrameGen
            && let Some(fg) = &self.frame_gen
        {
            fg.update(cx, |f, cx| f.activate(window, cx));
        }
        self.apply_filter(window, cx);
    }

    fn apply_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        let section = self.section.field_section();
        let changed = self.section == GameSection::Changed;
        let subtab = self.section.field_subtab();
        self.form.update(cx, |f, cx| {
            if !q.is_empty() {
                f.set_query(&q, cx);
                f.set_subtab(None, cx);
            } else if changed {
                f.set_changed_only(cx);
                f.set_subtab(None, cx);
            } else if let Some(s) = section {
                f.set_sections(vec![s], cx);
                f.set_subtab(subtab, cx);
            }
        });
        if !q.is_empty() {
            self.activate_optiscaler(window, cx);
        }
        cx.notify();
    }

    fn confirm_reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let form = self.form.downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let form = form.clone();
            alert
                .title(t_args(
                    "settings.game.reset_all.title",
                    &[("title", &title)],
                ))
                .description(t("settings.game.reset_all.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.game.reset_all.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    form.update(cx, |f, cx| f.reset_all(window, cx)).ok();
                    true
                })
        });
    }

    fn title(&self, cx: &Context<Self>) -> SharedString {
        backend(cx)
            .game(&self.id)
            .map(|g| SharedString::from(g.title.clone()))
            .unwrap_or_else(|| SharedString::from(self.id.app_name.to_string()))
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
        let title = self.title(cx);
        let overridden = self.form.read(cx).overridden_count();
        let known = backend(cx).game(&self.id).is_some();
        let id = self.id.clone();
        let nav = self.render_sidebar(searching, overridden, cx);

        let description = match overridden {
            0 => t("settings.game.overridden_none"),
            1 => t("settings.game.overridden_one"),
            n => t_args(
                "settings.game.overridden_other",
                &[("count", &n.to_string())],
            ),
        };
        let on_close = self.on_close.clone();
        let show_desc_inline = overridden > 0
            && (irori_ui::style::visible_size(window).width / window.rem_size()) >= 64.0;
        let muted_fg = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bar = div()
            .flex_shrink_0()
            .w_full()
            .border_b_1()
            .border_color(border)
            .px_5()
            .py_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("game-settings-back")
                                    .ghost()
                                    .small()
                                    .flex_shrink_0()
                                    .icon(IconName::ArrowLeft)
                                    .accessibility_label(t("settings.game.back"))
                                    .tooltip(t("settings.game.back"))
                                    .on_click(move |_, window, cx| match &on_close {
                                        Some(close) => close(window, cx),
                                        None => irori_ui::navigate(Route::Game(id.clone()), cx),
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .font_semibold()
                                    .child(title),
                            )
                            .when(show_desc_inline, |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(SharedString::new_static("·")),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(description),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .when(self.on_close.is_none(), |row| {
                                row.child(
                                    Button::new("game-settings-defaults")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.game.open_defaults"))
                                        .on_click(|_, _, cx| {
                                            irori_ui::navigate(
                                                Route::Settings("game-defaults".into()),
                                                cx,
                                            )
                                        }),
                                )
                            })
                            .child(
                                Button::new("game-settings-reset-all")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.game.reset_all.action"))
                                    .disabled(overridden == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_reset_all(window, cx)
                                    })),
                            ),
                    ),
            );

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
                .child(div().flex_1().min_h_0().p_5().child(self.log.clone()))
                .into_any_element()
        } else {
            let wine_note =
                (!searching && self.section == GameSection::Wine && !self.uses_wine(cx))
                    .then(|| info_alert("native-note", t("settings.game.native_note")));
            // Steam starts its games itself: say why most sections are gone.
            // On FPS overlay, HudPanel handles Steam's launch snippet directly
            // beside the Live preview whenever the HUD is supported.
            let steam_note = (!searching
                && show_steam_note(
                    self.id.runner,
                    self.section,
                    irori_core::HudBackend::current().is_supported(),
                ))
            .then(|| {
                let text = if cfg!(target_os = "linux") {
                    t("settings.game.steam_note_linux")
                } else {
                    t("settings.game.steam_note")
                };
                info_alert("steam-note", text)
            });
            let pages = if searching {
                self.matching_pages(cx)
            } else {
                Vec::new()
            };
            let body: AnyElement =
                if !searching && self.section == GameSection::Mods {
                    self.mods_quick.clone().into_any_element()
                } else if !searching && self.section == GameSection::HexPatches {
                    self.hex_patches.clone().into_any_element()
                } else if !searching && self.section == GameSection::FrameGen {
                    self.frame_gen
                        .clone()
                        .map(|fg| fg.into_any_element())
                        .unwrap_or_else(|| div().into_any_element())
                } else if !searching && self.section == GameSection::Reshade {
                    self.render_reshade(window, cx)
                } else if !searching && self.section == GameSection::Tools {
                    self.render_tools(window, cx)
                } else if !searching && self.section == GameSection::Changed && overridden == 0 {
                    EmptyState::new(IconName::CircleCheck, t("settings.game.changed.none_title"))
                        .description(t("settings.game.changed.none"))
                        .into_any_element()
                } else if !searching && self.section == GameSection::Changed {
                    self.render_changed(cx)
                } else if searching && pages.is_empty() && self.form.read(cx).visible_count() == 0 {
                    EmptyState::new(
                        IconName::Search,
                        t_args("settings.common.no_match", &[("query", self.query.trim())]),
                    )
                    .into_any_element()
                } else if searching && !pages.is_empty() {
                    v_flex()
                        .w_full()
                        .child(group_heading(t("settings.search.pages"), cx))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .children(pages.into_iter().map(|s| {
                                    Button::new(ElementId::Name(
                                        format!("search-game-page-{}", s.id()).into(),
                                    ))
                                    .debug_selector(move || format!("search-game-page-{}", s.id()))
                                    .outline()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(s.icon())
                                    .label(s.label())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| this.open(s, window, cx),
                                    ))
                                })),
                        )
                        .child(self.form.clone())
                        .into_any_element()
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
                                .when(searching, |v| {
                                    v.child(muted(t("settings.common.search_results"), cx))
                                })
                                .children(wine_note)
                                .children(steam_note)
                                .child(body),
                        ),
                )
                .into_any_element()
        };
        let backdrop = (!irori_ui::theme::reduce_transparency(cx))
            .then(|| {
                let art = backend(cx)
                    .game(&self.id)
                    .and_then(|g| g.hero_art().map(str::to_owned))?;
                Some(
                    ArtBackdrop::new(Some(art))
                        .panel_backed()
                        .soft_blur()
                        .strength(0.75)
                        .image_cache(&self.image_cache),
                )
            })
            .flatten();
        let has_backdrop = backdrop.is_some();
        let content_pane = v_flex()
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
        h_flex()
            .image_cache(self.image_cache.clone())
            .id("game-settings")
            .relative()
            .size_full()
            .items_stretch()
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, window, cx| {
                    this.step_section(-1, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, window, cx| {
                    this.step_section(1, window, cx);
                }),
            )
            .child(nav)
            .child(content_pane)
            .into_any_element()
    }
}

fn show_steam_note(runner: Runner, section: GameSection, hud_supported: bool) -> bool {
    runner == Runner::Steam
        && (section == GameSection::Launch
            || (matches!(
                section,
                GameSection::Performance | GameSection::PerformanceHud
            ) && !hud_supported))
}

#[cfg(test)]
mod tests;
