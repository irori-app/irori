//! Settings of one game (`Route::GameSettings`). Its first section,
//! "Changed", lists only what the game changes from the game defaults, each
//! with its own reset.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, rems,
};
use irori_core::{GameId, InstallPlatform, OpContext, Runner};
use irori_runtime::{DxTool, Target};
use irori_ui::components::EmptyState;
use irori_ui::hooks::CloseFn;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models};

use crate::form::{FormTarget, SettingsForm, info_alert};
use crate::graphics_mods::GraphicsModsChanged;
use crate::i18n::{LanguageStamp, english};
use crate::logs::{LogViewer, LogViewerOptions};
use crate::mods_quick::ModsQuickPanel;
use crate::registry::FieldSection;
use crate::renodx::RenodxPanel;
use crate::reshade::ReshadePanel;
use crate::steam_compat::SteamCompatPanel;
use crate::widgets::{RowState, field_row, group_heading, muted, nav_button};
use crate::winetricks::WinetricksPanel;

/// Sections of a game's settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSection {
    /// What the game changes from the defaults, from every section.
    Changed,
    Wine,
    PerformanceHud,
    Optiscaler,
    Replay,
    Performance,
    Gpu,
    Launch,
    CloudSaves,
    Artwork,
    Mods,
    Tools,
    Log,
}

impl GameSection {
    pub const ALL: [GameSection; 13] = [
        GameSection::Changed,
        GameSection::Wine,
        GameSection::PerformanceHud,
        GameSection::Optiscaler,
        GameSection::Replay,
        GameSection::Performance,
        GameSection::Gpu,
        GameSection::Launch,
        GameSection::CloudSaves,
        GameSection::Artwork,
        GameSection::Mods,
        GameSection::Tools,
        GameSection::Log,
    ];

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
            GameSection::Changed => "changed",
            GameSection::Wine => "wine",
            GameSection::PerformanceHud => "hud",
            GameSection::Optiscaler => "optiscaler",
            GameSection::Replay => "replay",
            GameSection::Performance => "performance",
            GameSection::Gpu => "gpu",
            GameSection::Launch => "launch",
            GameSection::CloudSaves => "saves",
            GameSection::Artwork => "art",
            GameSection::Mods => "mods",
            GameSection::Tools => "tools",
            GameSection::Log => "log",
        }
    }

    /// Parse a route id. Unknown ids open the first section that applies.
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "changed" | "overrides" => GameSection::Changed,
            "wine" | "proton" => GameSection::Wine,
            "hud" | "in-game-stats" | "mangohud" => GameSection::PerformanceHud,
            "optiscaler" => GameSection::Optiscaler,
            "replay" => GameSection::Replay,
            "performance" | "other" => GameSection::Performance,
            "gpu" | "graphics" | "frame-generation" => GameSection::Gpu,
            "art" | "artwork" | "metadata" => GameSection::Artwork,
            "mods" | "mod-store" | "profiles" => GameSection::Mods,
            "launch" | "advanced" | "actions" => GameSection::Launch,
            "saves" | "sync" | "cloud" => GameSection::CloudSaves,
            "tools" | "reshade" | "renodx" | "hdr" => GameSection::Tools,
            "log" | "logs" => GameSection::Log,
            _ => return None,
        })
    }

    fn label_key(self) -> &'static str {
        match self {
            GameSection::Changed => "settings.game.section.changed",
            GameSection::Wine => "settings.game.section.wine",
            GameSection::PerformanceHud => "settings.page.performance_hud",
            GameSection::Optiscaler => "settings.group.optiscaler",
            GameSection::Replay => "settings.subtab.defaults.replay",
            GameSection::Performance => "settings.game.section.performance",
            GameSection::Gpu => "settings.game.section.gpu",
            GameSection::Artwork => "settings.game.section.artwork",
            GameSection::Mods => "settings.game.section.mods",
            GameSection::Launch => "settings.game.section.launch",
            GameSection::CloudSaves => "settings.game.section.saves",
            GameSection::Tools => "settings.game.section.tools",
            GameSection::Log => "settings.game.section.log",
        }
    }

    /// Name of the section in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    fn search_keywords(self, steam_compat: bool) -> &'static str {
        match self {
            GameSection::Changed => "changed overrides modified custom reset default",
            GameSection::Wine if steam_compat => "steam play proton compatibility tool runtime",
            GameSection::PerformanceHud => "hud mangohud metal overlay fps frametime stats vsync",
            GameSection::Optiscaler => {
                "optiscaler dlss xess fsr upscaler frame generation fakenvapi optipatcher"
            }
            GameSection::Replay => "replay clip record video capture shadowplay buffer",
            GameSection::Mods => "mods thunderstore nexus gamebanana profiles vanilla",
            GameSection::Tools => {
                "tools prefix winecfg winetricks run exe kill dxvk vkd3d reshade renodx hdr"
            }
            GameSection::Log => "log logs output launcher debug crash",
            _ => "",
        }
    }

    fn icon(self) -> IconName {
        match self {
            GameSection::Changed => IconName::RotateCcw,
            GameSection::Wine => IconName::Wine,
            GameSection::PerformanceHud => IconName::Activity,
            GameSection::Optiscaler => IconName::Scaling,
            GameSection::Replay => IconName::Video,
            GameSection::Performance => IconName::Gauge,
            GameSection::Gpu => IconName::Gpu,
            GameSection::Artwork => IconName::Images,
            GameSection::Mods => IconName::Puzzle,
            GameSection::Launch => IconName::Rocket,
            GameSection::CloudSaves => IconName::Cloud,
            GameSection::Tools => IconName::Hammer,
            GameSection::Log => IconName::ScrollText,
        }
    }

    fn field_section(self) -> Option<FieldSection> {
        match self {
            GameSection::Wine => Some(FieldSection::Wine),
            GameSection::PerformanceHud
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
            GameSection::Optiscaler => Some("optiscaler"),
            GameSection::Replay => Some("replay"),
            GameSection::Performance => Some("performance"),
            _ => None,
        }
    }
}

/// Prefix tools offered for Windows games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tool {
    Winecfg,
    Winetricks,
    RunExe,
    KillPrefix,
    /// Install (`true`) or remove a DLL tool in the prefix.
    Dx(DxTool, bool),
}

/// Settings of one game: the shared form bound to the game's overrides,
/// prefix tools and the game's log.
pub struct GameSettingsView {
    id: GameId,
    section: GameSection,
    search: Entity<InputState>,
    query: String,
    form: Entity<SettingsForm>,
    log: Entity<LogViewer>,
    winetricks: Entity<WinetricksPanel>,
    reshade: Entity<ReshadePanel>,
    renodx: Entity<RenodxPanel>,
    mods_quick: Entity<ModsQuickPanel>,
    /// The compatibility tool choice of a Steam game, on Linux: Steam runs
    /// it, so Irori's Wine settings don't apply.
    steam_compat: Option<Entity<SteamCompatPanel>>,
    running: HashSet<Tool>,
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
                    show_action_bar: true,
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
            cx.new(|cx| ReshadePanel::new(id, cx))
        };
        let renodx = {
            let id = id.clone();
            cx.new(|cx| RenodxPanel::new(id, window, cx))
        };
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
        // Steam Play exists on Linux only.
        let steam_compat = (cfg!(target_os = "linux") && id.runner == Runner::Steam)
            .then(|| crate::stores::steam(cx))
            .flatten()
            .map(|steam| {
                let id = id.clone();
                cx.new(|cx| SteamCompatPanel::new(id, steam, window, cx))
            });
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
        let mut this = Self {
            id,
            section: GameSection::Wine,
            search,
            query: String::new(),
            form,
            log,
            winetricks,
            reshade,
            renodx,
            mods_quick,
            steam_compat,
            running: HashSet::new(),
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
        let sections = self.sections(cx);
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

    fn uses_wine(&self, cx: &Context<Self>) -> bool {
        self.platform(cx).is_none_or(InstallPlatform::needs_wine)
    }

    /// The sections that apply to the game. Steam starts its games itself,
    fn has_subtab_fields(&self, subtab: &'static str) -> bool {
        let is_steam = self.id.runner == Runner::Steam;
        crate::registry::FIELDS.iter().any(|f| {
            f.section == FieldSection::Performance
                && f.supported_on_host()
                && (!is_steam || f.applies_to_steam())
                && crate::layout::subtab_of(f) == Some(subtab)
        })
    }

    /// Sections that apply to this game. Steam starts its own games,
    /// so a Steam game has no Wine, graphics or prefix settings, and no game
    /// log; Wine & Proton becomes its Steam Play choice (Linux), In-game stats
    /// (Linux and macOS), OptiScaler (Windows builds), Replay (Linux), and
    /// Tools (ReShade and RenoDX for Windows builds) appear as dedicated
    /// sidebar items.
    fn sections(&self, cx: &Context<Self>) -> Vec<GameSection> {
        let supports_mods = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_mods(&g));
        let graphics_mods = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_reshade(&g));
        let has_hud = self.has_subtab_fields("hud");
        let has_replay = self.has_subtab_fields("replay");
        let has_perf = self.has_subtab_fields("performance");

        if self.id.runner != Runner::Steam {
            return GameSection::ALL
                .into_iter()
                .filter(|s| match s {
                    GameSection::PerformanceHud => has_hud,
                    GameSection::Optiscaler => graphics_mods,
                    GameSection::Replay => has_replay,
                    GameSection::Performance => has_perf,
                    GameSection::Mods => supports_mods,
                    _ => true,
                })
                .collect();
        }
        GameSection::ALL
            .into_iter()
            .filter(|s| match s {
                GameSection::Changed => true,
                GameSection::Wine => self.steam_compat.is_some(),
                GameSection::PerformanceHud => has_hud,
                GameSection::Optiscaler => graphics_mods,
                GameSection::Replay => has_replay,
                GameSection::Performance => has_perf,
                GameSection::Launch | GameSection::CloudSaves | GameSection::Artwork => true,
                GameSection::Mods => supports_mods,
                GameSection::Tools => graphics_mods,
                GameSection::Gpu | GameSection::Log => false,
            })
            .collect()
    }

    fn label_of(&self, section: GameSection) -> SharedString {
        if section == GameSection::Wine && self.steam_compat.is_some() {
            t("settings.steam_compat.heading")
        } else {
            section.label()
        }
    }

    fn english_label_of(&self, section: GameSection) -> &'static str {
        if section == GameSection::Wine && self.steam_compat.is_some() {
            english("settings.steam_compat.heading")
        } else {
            english(section.label_key())
        }
    }

    fn matching_pages(&self, cx: &Context<Self>) -> Vec<GameSection> {
        let q = irori_services::search::fold(&self.query);
        if q.is_empty() {
            return Vec::new();
        }
        let steam_compat = self.steam_compat.is_some();
        self.sections(cx)
            .into_iter()
            .filter(|&s| {
                let keywords = s.search_keywords(steam_compat);
                if keywords.is_empty() {
                    return false;
                }
                let hay = irori_services::search::fold(&format!(
                    "{} {} {}",
                    self.label_of(s),
                    self.english_label_of(s),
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
            // The first section after "Changed".
            return sections.get(1).copied().unwrap_or(GameSection::Changed);
        }
        if self.uses_wine(cx) && sections.contains(&GameSection::Wine) {
            GameSection::Wine
        } else if sections.contains(&GameSection::PerformanceHud) {
            GameSection::PerformanceHud
        } else if sections.contains(&GameSection::Performance) {
            GameSection::Performance
        } else {
            sections.get(1).copied().unwrap_or(GameSection::Changed)
        }
    }

    /// The section shown.
    pub fn section(&self) -> GameSection {
        self.section
    }

    fn open(&mut self, section: GameSection, window: &mut Window, cx: &mut Context<Self>) {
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
        if section == GameSection::Tools {
            self.reshade.update(cx, |r, cx| r.activate(window, cx));
            self.renodx.update(cx, |r, cx| r.activate(window, cx));
        }
        if section == GameSection::Mods {
            self.mods_quick.update(cx, |m, cx| m.activate(window, cx));
        }
        if section == GameSection::Optiscaler {
            self.activate_optiscaler(window, cx);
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

    fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if tool == Tool::RunExe {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(t("settings.tools.run_exe.prompt")),
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(paths))) = rx.await
                    && let Some(exe) = paths.into_iter().next()
                {
                    this.update_in(cx, |this, window, cx| {
                        this.start_tool(
                            Tool::RunExe,
                            vec![exe.to_string_lossy().into_owned()],
                            window,
                            cx,
                        )
                    })
                    .ok();
                }
            })
            .detach();
            return;
        }
        let argv = match tool {
            Tool::Winecfg => vec!["winecfg".to_string()],
            _ => Vec::new(),
        };
        self.start_tool(tool, argv, window, cx);
    }

    fn start_tool(
        &mut self,
        tool: Tool,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.running.insert(tool) {
            return;
        }
        let done: Option<SharedString> = match tool {
            Tool::Dx(dx, true) => Some(t_args(
                "settings.tools.dx.installed",
                &[("tool", dx.label())],
            )),
            Tool::Dx(dx, false) => {
                Some(t_args("settings.tools.dx.removed", &[("tool", dx.label())]))
            }
            _ => None,
        };
        let b = backend(cx);
        let id = self.id.clone();
        let missing = t("settings.error.game_missing");
        let task = irori_ui::run(cx, async move {
            match tool {
                Tool::Winetricks => b.winetricks(&id, Vec::new()).await.map(|_| ()),
                Tool::KillPrefix => irori_runtime::kill_prefix(&b.settings.game(&id)).await,
                Tool::Dx(dx, enable) => {
                    let game = b.game(&id).ok_or_else(|| anyhow::anyhow!("{missing}"))?;
                    let target = Target {
                        id: &id,
                        game: &game,
                        platform: game
                            .installed_platform()
                            .unwrap_or(InstallPlatform::Windows),
                    };
                    Box::pin(irori_runtime::set_dx_tool(
                        &b.settings.app(),
                        &b.settings.game(&id),
                        target,
                        dx,
                        enable,
                        OpContext::detached(),
                    ))
                    .await
                }
                _ => b.run_in_prefix(&id, argv).await.map(|_| ()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.running.remove(&tool);
                match result {
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("settings.tools.failed")),
                        cx,
                    ),
                    Ok(()) => {
                        if let Some(done) = done {
                            window.push_notification(Notification::success(done), cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.id.runner == Runner::Steam {
            // Steam runs the game, so only what goes into its folder applies.
            return v_flex()
                .w_full()
                .child(crate::widgets::group_heading(
                    t("settings.tools.group.reshade"),
                    cx,
                ))
                .child(self.reshade.clone())
                .child(crate::widgets::group_heading(
                    t("settings.tools.group.renodx"),
                    cx,
                ))
                .child(self.renodx.clone())
                .into_any_element();
        }
        let enabled = self.uses_wine(cx);
        let reason = (!enabled).then(|| t("settings.tools.windows_only"));
        let tools = [
            (
                Tool::Winecfg,
                "settings.tools.winecfg.label",
                "settings.tools.winecfg.help",
                "settings.tools.winecfg.action",
            ),
            (
                Tool::Winetricks,
                "settings.tools.winetricks.label",
                "settings.tools.winetricks.help",
                "settings.tools.winetricks.action",
            ),
            (
                Tool::RunExe,
                "settings.tools.run_exe.label",
                "settings.tools.run_exe.help",
                "settings.tools.run_exe.action",
            ),
            (
                Tool::KillPrefix,
                "settings.tools.kill_prefix.label",
                "settings.tools.kill_prefix.help",
                "settings.tools.kill_prefix.action",
            ),
        ];
        let rows = tools.into_iter().map(|(tool, label, help, action)| {
            let row = RowState {
                label: t(label),
                help: t(help),
                disabled_reason: reason.clone(),
                ..Default::default()
            };
            let button = Button::new(ElementId::Name(format!("tool-{tool:?}").into()))
                .label(t(action))
                .loading(self.running.contains(&tool))
                .disabled(!enabled || self.running.contains(&tool))
                .on_click(cx.listener(move |this, _, window, cx| this.run_tool(tool, window, cx)))
                .into_any_element();
            field_row(row, button, cx)
        });
        let dx_rows = DxTool::ALL.into_iter().map(|dx| {
            let row = RowState {
                label: dx.label().into(),
                help: t("settings.tools.dx.help"),
                disabled_reason: reason.clone(),
                ..Default::default()
            };
            let busy = self.running.contains(&Tool::Dx(dx, true))
                || self.running.contains(&Tool::Dx(dx, false));
            let buttons = h_flex()
                .gap_2()
                .child(
                    Button::new(ElementId::Name(format!("dx-install-{}", dx.id()).into()))
                        .label(t("settings.common.install"))
                        .loading(self.running.contains(&Tool::Dx(dx, true)))
                        .disabled(!enabled || busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_tool(Tool::Dx(dx, true), window, cx)
                        })),
                )
                .child(
                    Button::new(ElementId::Name(format!("dx-remove-{}", dx.id()).into()))
                        .ghost()
                        .label(t("settings.common.remove"))
                        .loading(self.running.contains(&Tool::Dx(dx, false)))
                        .disabled(!enabled || busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_tool(Tool::Dx(dx, false), window, cx)
                        })),
                )
                .into_any_element();
            field_row(row, buttons, cx)
        });
        v_flex()
            .w_full()
            .child(crate::widgets::group_heading(
                t("settings.tools.group.prefix"),
                cx,
            ))
            .children(rows)
            .child(crate::widgets::group_heading(
                t("settings.tools.group.translation_layers"),
                cx,
            ))
            .children(dx_rows)
            .child(crate::widgets::group_heading(
                t("settings.tools.group.reshade"),
                cx,
            ))
            .child(self.reshade.clone())
            .child(crate::widgets::group_heading(
                t("settings.tools.group.renodx"),
                cx,
            ))
            .child(self.renodx.clone())
            .child(crate::widgets::group_heading(
                t("settings.tools.group.winetricks"),
                cx,
            ))
            .child(if enabled {
                div().pt_2().child(self.winetricks.clone())
            } else {
                div()
                    .py_3()
                    .child(muted(t("settings.tools.windows_only"), cx))
            })
            .into_any_element()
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
        let nav = v_flex()
            .w(rems(15.))
            .flex_shrink_0()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                Input::new(&self.search)
                    .id("game-settings-search")
                    .aria_label(t("settings.common.search_settings"))
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true)
                    .mb_2(),
            )
            .children(self.sections(cx).into_iter().map(|s| {
                let label = if s == GameSection::Changed {
                    t_args(
                        "settings.game.section.changed_count",
                        &[("count", &overridden.to_string())],
                    )
                } else {
                    self.label_of(s)
                };
                nav_button(
                    ElementId::Name(format!("game-settings-nav-{}", s.id()).into()),
                    s.icon(),
                    label,
                    !searching && s == self.section,
                    cx.listener(move |this, _, window, cx| this.open(s, window, cx)),
                )
            }));

        let description = match overridden {
            0 => t("settings.game.overridden_none"),
            1 => t("settings.game.overridden_one"),
            n => t_args(
                "settings.game.overridden_other",
                &[("count", &n.to_string())],
            ),
        };
        let on_close = self.on_close.clone();
        let show_desc_inline =
            overridden > 0 && (window.viewport_size().width / window.rem_size()) >= 64.0;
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
            let steam_compat = self
                .steam_compat
                .clone()
                .filter(|_| !searching && self.section == GameSection::Wine);
            let wine_note = (!searching
                && self.section == GameSection::Wine
                && !self.uses_wine(cx)
                && steam_compat.is_none())
            .then(|| info_alert("native-note", t("settings.game.native_note")));
            // Steam starts its games itself: say why most sections are gone.
            // On Performance, HudPanel handles Steam's launch snippet directly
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
                if let Some(panel) = steam_compat {
                    panel.into_any_element()
                } else if !searching && self.section == GameSection::Mods {
                    self.mods_quick.clone().into_any_element()
                } else if !searching && self.section == GameSection::Tools {
                    self.render_tools(cx)
                } else if !searching && self.section == GameSection::Changed && overridden == 0 {
                    EmptyState::new(IconName::CircleCheck, t("settings.game.changed.none_title"))
                        .description(t("settings.game.changed.none"))
                        .into_any_element()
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
                                    .icon(s.icon())
                                    .label(self.label_of(s))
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
            let wide_panel = !searching
                && matches!(
                    self.section,
                    GameSection::PerformanceHud | GameSection::Optiscaler
                );
            let max_w = if wide_panel { rems(104.) } else { rems(48.) };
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
        h_flex()
            .id("game-settings")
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
            .when(irori_ui::glass::solid_pages(cx), |this| {
                this.bg(cx.theme().background)
            })
            .child(nav)
            .child(content)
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
mod tests {
    use super::*;

    #[test]
    fn steam_note_avoids_duplicating_hud_notice_on_performance() {
        assert!(show_steam_note(Runner::Steam, GameSection::Launch, true));
        assert!(show_steam_note(Runner::Steam, GameSection::Launch, false));
        assert!(!show_steam_note(
            Runner::Steam,
            GameSection::Performance,
            true
        ));
        assert!(show_steam_note(
            Runner::Steam,
            GameSection::Performance,
            false
        ));
        assert!(!show_steam_note(
            Runner::Legendary,
            GameSection::Launch,
            true
        ));
    }

    #[test]
    fn section_ids_round_trip() {
        for s in GameSection::ALL {
            assert_eq!(GameSection::from_id(s.id()), Some(s));
        }
        assert_eq!(GameSection::from_id("sync"), Some(GameSection::CloudSaves));
        assert_eq!(
            GameSection::from_id("other"),
            Some(GameSection::Performance)
        );
        assert_eq!(GameSection::from_id("graphics"), Some(GameSection::Gpu));
        assert_eq!(GameSection::from_id("artwork"), Some(GameSection::Artwork));
        assert_eq!(GameSection::from_id("?"), None);
    }
}
