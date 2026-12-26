//! Full-screen per-game `Options` view (`PageView::Options`) with a frosted
//! left rail (`GAME`: Manage, Compatibility, Saves; `PERFORMANCE`: Performance,
//! Display & Scaling, Post-FX) floating over the game's crisp hero artwork.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Context, SharedString, Window};
use irori_core::{GameId, GameInfo, Runner};
use irori_services_emulation::EmulationServiceExt as _;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::types::{PerfConflict, PerfRow, PerfTab, PickerKind, SteamSyncStatus};

use crate::model::GameState;
use crate::view::{BigPictureView, OptionsFocus, OptionsTab, PageView};

/// Interactive row inside `PageView::Options`.
mod actions;
mod describe;
mod rail;
mod render;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OptionItem {
    // Manage
    PlayWithLogs,
    PrepareGame,
    UpdateGame,
    ShowLiveLog,
    LogErrorsOnly,
    LogFilter,
    SyncRomm,
    Mods,
    VerifyRepair,
    MoveInstall,
    ImportExisting,
    RefreshDetails,
    ExportSettings,
    ImportSettings,
    CopySettingsFrom,
    Diagnostics,
    HideFromLibrary,
    Uninstall,
    // Compatibility
    CompatTool,
    Nvapi,
    WineD3d,
    Sync,
    WaylandDriver,
    Wow64,
    BackupPrefix,
    RestorePrefix,
    // Saves
    AutoSyncCloud,
    InstallLudusavi,
    CheckLudusaviAgain,
    BackupNow,
    RestoreBackup,
    AutoBackupAfterSession,
    BackupWhilePlaying,
    // Controller
    ControllerProfile,
    ControllerCreatePreset,
    VirtualXboxPad,
    ScControllerProfile,
    // Cheats & Patches (emulation)
    CheatFilter,
    CheatUpdateOfficial,
    CheatToggle(String),
    // HD Texture Packs (emulation)
    TextureCancel,
    TextureRefresh,
    TextureInstallLocal,
    TextureRemove,
    TextureInstallRemote(String),
    // Performance (reuses perf_studio rows for PerfScope::Game)
    Perf(PerfRow),
}

pub(super) enum ControlDisplay {
    Action {
        danger: bool,
        busy: bool,
        badge: Option<(SharedString, bool)>,
    },
    Switch(bool),
    Picker {
        label: SharedString,
        fill: Option<f32>,
    },
    DisabledSwitch {
        on: bool,
        reason: SharedString,
    },
    ModalLink(SharedString),
}

pub(super) struct RowView {
    pub(super) icon: IconName,
    pub(super) title: SharedString,
    pub(super) subtitle: Option<SharedString>,
    pub(super) control: ControlDisplay,
    section: Option<SharedString>,
}

impl RowView {
    pub(super) fn new(
        icon: IconName,
        title: SharedString,
        subtitle: Option<SharedString>,
        control: ControlDisplay,
    ) -> Self {
        Self {
            icon,
            title,
            subtitle,
            control,
            section: None,
        }
    }
}

pub(super) fn options_perf_section(
    tab: OptionsTab,
    row: &PerfRow,
    prev: Option<&PerfRow>,
) -> Option<SharedString> {
    match tab {
        OptionsTab::Performance => match row {
            PerfRow::FpsLimit if prev.is_none() => {
                Some(t("bigpicture.options.section.frame_pacing"))
            }
            PerfRow::GameMode | PerfRow::AmdAntiLag | PerfRow::MesaGlthread
                if matches!(
                    prev,
                    None | Some(PerfRow::FpsLimit | PerfRow::FpsLimitMethod | PerfRow::Vsync)
                ) =>
            {
                Some(t("bigpicture.perf.tab.system"))
            }
            PerfRow::RtssInstall | PerfRow::HudEnabled
                if !matches!(prev, Some(PerfRow::RtssInstall)) =>
            {
                Some(t("bigpicture.options.section.overlay"))
            }
            _ => None,
        },
        OptionsTab::DisplayScaling => match row {
            PerfRow::GamescopeEnabled => Some(SharedString::new_static("Gamescope")),
            PerfRow::OptiInstall => Some(SharedString::new_static("OptiScaler")),
            PerfRow::OptiFsr4Mode | PerfRow::XessUpgrade
                if !matches!(prev, Some(PerfRow::OptiFsr4Mode)) =>
            {
                Some(t("bigpicture.options.section.proton_upscalers"))
            }
            _ => None,
        },
        OptionsTab::FrameGen => match row {
            PerfRow::FgMethod => Some(t("bigpicture.perf.tab.framegen")),
            PerfRow::OptiFgInput => Some(t("bigpicture.options.section.optifg")),
            _ => None,
        },
        OptionsTab::PostFx => match row {
            PerfRow::VkBasaltEnabled => Some(SharedString::new_static("vkBasalt")),
            PerfRow::ShaderPack(_) if !matches!(prev, Some(PerfRow::ShaderPack(_))) => {
                Some(t("bigpicture.perf.section.packs"))
            }
            PerfRow::FxShader(_) if !matches!(prev, Some(PerfRow::FxShader(_))) => {
                Some(t("bigpicture.perf.section.shaders"))
            }
            _ => None,
        },
        OptionsTab::Manage
        | OptionsTab::Compatibility
        | OptionsTab::Saves
        | OptionsTab::Controller
        | OptionsTab::Cheats
        | OptionsTab::Textures => None,
    }
}

pub(super) fn conflict_message(conflict: PerfConflict) -> SharedString {
    t(match conflict {
        PerfConflict::GamescopeAndFrameGen => "bigpicture.perf.conflict.gamescope_fg",
        PerfConflict::FrameGenUncapped => "bigpicture.perf.conflict.fg_uncapped",
        PerfConflict::LsfgMissingDll => "bigpicture.perf.conflict.lsfg_dll",
        PerfConflict::MakoNotInstalled => "bigpicture.perf.conflict.mako_missing",
    })
}

pub(super) fn perf_row_icon(row: &PerfRow) -> IconName {
    match row {
        PerfRow::SteamApply => IconName::RefreshCw,
        PerfRow::HudEnabled | PerfRow::MetricFps | PerfRow::MetricFps1Low => IconName::Gauge,
        PerfRow::MetricFrametimeGraph => IconName::ChartColumn,
        PerfRow::FpsLimit
        | PerfRow::FpsLimitMethod
        | PerfRow::RtssFramePacing
        | PerfRow::RtssMaxPrecision
        | PerfRow::BgFpsCap => IconName::Timer,
        PerfRow::Vsync => IconName::RefreshCw,
        PerfRow::MetricGpu => IconName::Gpu,
        PerfRow::MetricCpu => IconName::Cpu,
        PerfRow::MetricRam => IconName::MemoryStick,
        PerfRow::MetricBattery => IconName::BatteryFull,
        PerfRow::HudPreset
        | PerfRow::HudPosition
        | PerfRow::HudCustomize
        | PerfRow::HudOrientation
        | PerfRow::FontScale
        | PerfRow::BgAlpha => IconName::SlidersHorizontal,
        PerfRow::FgMethod
        | PerfRow::LsfgModel
        | PerfRow::LsfgMultiplier
        | PerfRow::LsfgFlowScale
        | PerfRow::LsfgHdr
        | PerfRow::LsfgPerfMode
        | PerfRow::MakoAdaptive
        | PerfRow::MakoTargetFps
        | PerfRow::MakoScalingMethod
        | PerfRow::MakoScalingSharpness
        | PerfRow::MakoUltraPerf
        | PerfRow::AfmfMode
        | PerfRow::AfmfSearch
        | PerfRow::AfmfPacing
        | PerfRow::AfmfMinFps
        | PerfRow::AfmfHudDetect
        | PerfRow::OptiFgInput
        | PerfRow::OptiFgOutput
        | PerfRow::OptiMlfgRdna3 => IconName::Layers,
        PerfRow::RtssInstall
        | PerfRow::FgInstall(_)
        | PerfRow::ShaderPack(_)
        | PerfRow::OptiInstall => IconName::Download,
        PerfRow::VkBasaltEnabled
        | PerfRow::VkCas
        | PerfRow::VkFxaa
        | PerfRow::VkSmaa
        | PerfRow::VkDls
        | PerfRow::FxShader(_) => IconName::Palette,
        PerfRow::GamescopeEnabled
        | PerfRow::GamescopeUpscale
        | PerfRow::GamescopeResolution
        | PerfRow::GamescopeHdr
        | PerfRow::GamescopeWindow
        | PerfRow::OptiProxyDll
        | PerfRow::OptiPatcher
        | PerfRow::OptiDx12Upscaler
        | PerfRow::OptiDx11Upscaler
        | PerfRow::OptiFsr4Mode
        | PerfRow::XessUpgrade
        | PerfRow::OptiChannel
        | PerfRow::OptiReflex
        | PerfRow::OptiLowLatency
        | PerfRow::OptiLatencyFlex
        | PerfRow::OptiSpoofDxgi
        | PerfRow::OptiSpoofStreamline => IconName::Maximize2,
        PerfRow::GameMode | PerfRow::AmdAntiLag | PerfRow::MesaGlthread => IconName::Flame,
        PerfRow::BgMute => IconName::VolumeX,
        PerfRow::BgPausePlaytime => IconName::Pause,
    }
}

pub(super) fn perf_row_subtitle(row: &PerfRow) -> Option<SharedString> {
    let key = match row {
        PerfRow::HudEnabled => "bigpicture.options.desc.hud_enabled",
        PerfRow::HudCustomize => "bigpicture.perf.customize_hud_desc",
        PerfRow::MetricFps => "bigpicture.options.desc.fps_counter",
        PerfRow::MetricFrametimeGraph => "bigpicture.options.desc.frametime_graph",
        PerfRow::FpsLimit => "bigpicture.options.fps_limit_desc",
        PerfRow::FpsLimitMethod => "bigpicture.perf.fps_method_desc",
        PerfRow::Vsync => "bigpicture.options.vsync_desc",
        PerfRow::GameMode => "bigpicture.options.desc.gamemode",
        PerfRow::OptiProxyDll => "bigpicture.perf.opti_proxy_dll_desc",
        PerfRow::OptiPatcher => "bigpicture.perf.opti_patcher_desc",
        PerfRow::OptiLowLatency => "bigpicture.perf.opti_low_latency_desc",
        PerfRow::OptiSpoofDxgi => "bigpicture.perf.opti_spoof_dxgi_desc",
        PerfRow::OptiSpoofStreamline => "bigpicture.perf.opti_spoof_streamline_desc",
        PerfRow::OptiFgInput => "bigpicture.perf.opti_fg_input_desc",
        PerfRow::OptiFgOutput => "bigpicture.perf.opti_fg_output_desc",
        PerfRow::OptiMlfgRdna3 => "bigpicture.perf.opti_mlfg_rdna3_desc",
        _ => return None,
    };
    Some(t(key))
}

impl BigPictureView {
    /// Enter `PageView::Options` and ensure `perf_studio` is initialized for
    /// `PerfScope::Game(id, title)` so all 5 Performance tabs share live state.
    pub(crate) fn enter_options_view(&mut self, game: &Arc<GameInfo>, cx: &mut Context<Self>) {
        let id = game.id();
        let title = game.title.clone();
        self.ensure_game_perf_state(id, title, PerfTab::Hud, cx);
        if let Some(page) = self.page.as_mut() {
            page.view = PageView::Options;
            page.opt_tab = OptionsTab::Manage;
            page.opt_focus = OptionsFocus::Content;
            page.opt_ix = 0;
            page.opt_scroll.scroll_to_item(0);
        }
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn ensure_game_perf_state(
        &mut self,
        id: GameId,
        title: String,
        tab: PerfTab,
        cx: &mut Context<Self>,
    ) {
        self.with_bridge(None, cx, |this, _, cx| {
            if let Some(tuning) = this.tuning.as_ref() {
                tuning.ensure_page_perf_studio(id, title, tab, cx);
            }
        });
    }

    pub(crate) fn set_options_tab(&mut self, tab: OptionsTab, cx: &mut Context<Self>) {
        if let Some(perf_tab) = tab.perf_tab()
            && let Some(game) = self.page_game(cx)
        {
            self.ensure_game_perf_state(game.id(), game.title.clone(), perf_tab, cx);
        }
        if tab == OptionsTab::Cheats
            && let Some(game) = self.page_game(cx)
        {
            self.ensure_bp_cheats_loaded(game.id(), cx);
        } else if tab == OptionsTab::Textures
            && let Some(game) = self.page_game(cx)
        {
            self.ensure_bp_textures_loaded(game.id(), cx);
        }
        self.bp_textures.confirm_remove = false;
        if let Some(page) = self.page.as_mut() {
            page.opt_tab = tab;
            page.opt_ix = 0;
            page.opt_scroll.scroll_to_item(0);
        }
        cx.notify();
    }

    pub(crate) fn options_items(
        &self,
        game: &GameInfo,
        state: GameState,
        tab: OptionsTab,
        cx: &App,
    ) -> Vec<OptionItem> {
        let id = game.id();
        let managed = irori_ui::backend(cx).store_manages_installs(&id.runner);
        let ludusavi_missing =
            self.page.as_ref().and_then(|p| p.extras.ludusavi_installed) == Some(false);
        let can_manage_dir = managed && !matches!(id.runner, Runner::Sideload | Runner::Emulation);
        let store_runner = matches!(id.runner, Runner::Steam | Runner::Launchers);
        match tab {
            OptionsTab::Manage => {
                let mut out = Vec::new();
                if state.installed && !state.playing {
                    out.push(OptionItem::PlayWithLogs);
                    if state.needs_prepare {
                        out.push(OptionItem::PrepareGame);
                    }
                    if state.has_update {
                        out.push(OptionItem::UpdateGame);
                    }
                }
                if state.installed || state.playing {
                    out.push(OptionItem::ShowLiveLog);
                    if self.show_log {
                        out.extend([OptionItem::LogErrorsOnly, OptionItem::LogFilter]);
                    }
                }
                if state.sync_romm {
                    out.push(OptionItem::SyncRomm);
                }
                if state.installed {
                    out.push(OptionItem::Mods);
                }
                if state.installed && !state.playing {
                    if can_manage_dir {
                        out.extend([OptionItem::VerifyRepair, OptionItem::MoveInstall]);
                    } else if !managed && store_runner {
                        out.push(OptionItem::VerifyRepair);
                    }
                } else if !state.installed && can_manage_dir {
                    out.push(OptionItem::ImportExisting);
                }
                out.extend([
                    OptionItem::RefreshDetails,
                    OptionItem::ExportSettings,
                    OptionItem::ImportSettings,
                    OptionItem::CopySettingsFrom,
                ]);
                if state.installed {
                    out.push(OptionItem::Diagnostics);
                }
                out.push(OptionItem::HideFromLibrary);
                if state.installed && !state.playing && (managed || store_runner) {
                    out.push(OptionItem::Uninstall);
                }
                out
            }
            OptionsTab::Compatibility => {
                let mut out = vec![
                    OptionItem::CompatTool,
                    OptionItem::Nvapi,
                    OptionItem::WineD3d,
                    OptionItem::Sync,
                    OptionItem::WaylandDriver,
                    OptionItem::Wow64,
                ];
                let can_prefix = state.installed
                    && !state.playing
                    && !cfg!(windows)
                    && id.runner != Runner::Emulation
                    && irori_core::HostPlatform::current().needs_wine(
                        game.installed_platform()
                            .unwrap_or(irori_core::InstallPlatform::Windows),
                    );
                if can_prefix {
                    out.extend([OptionItem::BackupPrefix, OptionItem::RestorePrefix]);
                }
                out
            }
            OptionsTab::Saves => {
                let mut out = vec![OptionItem::AutoSyncCloud];
                if ludusavi_missing {
                    out.extend([OptionItem::InstallLudusavi, OptionItem::CheckLudusaviAgain]);
                } else {
                    out.extend([
                        OptionItem::BackupNow,
                        OptionItem::RestoreBackup,
                        OptionItem::AutoBackupAfterSession,
                        OptionItem::BackupWhilePlaying,
                    ]);
                }
                out
            }
            OptionsTab::Controller => {
                let mut out = vec![
                    OptionItem::ControllerProfile,
                    OptionItem::ControllerCreatePreset,
                ];
                if cfg!(target_os = "linux") {
                    out.push(OptionItem::VirtualXboxPad);
                }
                if self
                    .page
                    .as_ref()
                    .is_some_and(|p| p.extras.sc_controller.available)
                {
                    out.push(OptionItem::ScControllerProfile);
                }
                out
            }
            OptionsTab::Cheats => self.bp_cheats_items(&game.id(), cx),
            OptionsTab::Textures => self.bp_textures_items(&game.id(), cx),
            OptionsTab::Performance
            | OptionsTab::DisplayScaling
            | OptionsTab::FrameGen
            | OptionsTab::PostFx => self
                .tuning
                .as_ref()
                .map(|t| t.options_perf_rows(tab, game, cx))
                .unwrap_or_default()
                .into_iter()
                .map(OptionItem::Perf)
                .collect(),
        }
    }

    pub(super) fn visible_options_tabs(&self, id: &GameId, cx: &App) -> Vec<OptionsTab> {
        let b = irori_ui::backend(cx);
        let cheats = b.supports_emu_cheats(id);
        let textures = b.supports_emu_textures(id);
        OptionsTab::ALL
            .into_iter()
            .filter(|tab| match tab {
                OptionsTab::Cheats => cheats,
                OptionsTab::Textures => textures,
                _ => true,
            })
            .collect()
    }

    fn step_visible_options_tab(&self, tab: OptionsTab, delta: isize, cx: &App) -> OptionsTab {
        let Some(id) = self.page.as_ref().map(|p| p.id.clone()) else {
            return tab.step(delta);
        };
        let tabs = self.visible_options_tabs(&id, cx);
        crate::view::row_helpers::cycle_slice(&tabs, tab, delta)
    }

    /// Close `PageView::Options` back to `PageView::Hero`, prompting first if
    /// Steam Launch Options are out of sync and Steam can be synced here.
    pub(crate) fn options_try_exit(&mut self, cx: &mut Context<Self>) {
        if let Some(snap) = self.tuning.as_ref().and_then(|t| t.page_perf_snapshot(cx))
            && matches!(
                snap.steam_sync,
                SteamSyncStatus::OutOfSync {
                    can_close_steam: true,
                    ..
                }
            )
        {
            self.open_picker(PickerKind::SteamApplyConfirm { exit_after: true }, cx);
            return;
        }
        if let Some(page) = self.page.as_mut() {
            page.view = PageView::Hero;
        }
        cx.notify();
    }

    /// Trigger the active sticky banner action (`Y`): restart running game if
    /// needed, otherwise sync or copy Steam Launch Options when out of sync.
    pub(crate) fn options_trigger_primary_banner(
        &mut self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) {
        if self.page_state(game, cx).playing && self.enhancer_restart_needed {
            self.with_bridge(None, cx, |this, _, cx| {
                if let Some(t) = this.tuning.as_ref() {
                    t.restart_game_for_perf(cx);
                }
            });
            return;
        }
        let Some(SteamSyncStatus::OutOfSync {
            steam_running,
            can_close_steam,
        }) = self
            .tuning
            .as_ref()
            .and_then(|t| t.page_perf_snapshot(cx))
            .map(|s| s.steam_sync)
        else {
            return;
        };
        if !can_close_steam {
            self.with_bridge(None, cx, |this, _, cx| {
                if let Some(t) = this.tuning.as_ref() {
                    t.copy_steam_launch_options(cx);
                }
            });
        } else if steam_running {
            self.open_picker(PickerKind::SteamApplyConfirm { exit_after: false }, cx);
        } else {
            self.with_bridge(None, cx, |this, _, cx| {
                if let Some(t) = this.tuning.as_ref() {
                    t.trigger_perf_steam_apply(true, cx);
                }
            });
        }
    }

    pub(crate) fn options_input(
        &mut self,
        input: GamepadInput,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((tab, focus, ix)) = self
            .page
            .as_ref()
            .map(|p| (p.opt_tab, p.opt_focus, p.opt_ix))
        else {
            return;
        };
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            let delta = if input == GamepadInput::NextPage {
                1
            } else {
                -1
            };
            self.set_options_tab(self.step_visible_options_tab(tab, delta, cx), cx);
            return;
        }
        if input == GamepadInput::Back {
            if self.bp_textures.confirm_remove {
                self.bp_textures.confirm_remove = false;
                cx.notify();
                return;
            }
            self.options_try_exit(cx);
            return;
        }
        if !matches!(input, GamepadInput::Confirm | GamepadInput::Alt)
            && self.bp_textures.confirm_remove
        {
            self.bp_textures.confirm_remove = false;
        }

        let state = self.page_state(game, cx);
        if input == GamepadInput::Search {
            let has_banner = (state.playing && self.enhancer_restart_needed)
                || self
                    .tuning
                    .as_ref()
                    .and_then(|t| t.page_perf_snapshot(cx))
                    .is_some_and(|s| s.steam_sync.is_out_of_sync());
            if has_banner {
                self.options_trigger_primary_banner(game, cx);
            }
            return;
        }
        if input == GamepadInput::Alt && tab.is_perf() {
            self.with_bridge(None, cx, |this, _, cx| {
                if let Some(t) = this.tuning.as_ref() {
                    t.reset_options_perf_tab(tab, cx);
                }
            });
            return;
        }

        let items = self.options_items(game, state, tab, cx);
        let last = items.len().saturating_sub(1);

        match (focus, input) {
            (OptionsFocus::Rail, GamepadInput::Up | GamepadInput::Down) => {
                let delta = if input == GamepadInput::Down { 1 } else { -1 };
                self.set_options_tab(self.step_visible_options_tab(tab, delta, cx), cx);
            }
            (OptionsFocus::Rail, GamepadInput::Right | GamepadInput::Confirm) => {
                if tab == OptionsTab::Cheats
                    && let Some(game) = self.page_game(cx)
                {
                    self.ensure_bp_cheats_loaded(game.id(), cx);
                }
                if let Some(page) = self.page.as_mut() {
                    page.opt_focus = OptionsFocus::Content;
                    page.opt_ix = page.opt_ix.min(last);
                }
                cx.notify();
            }
            (OptionsFocus::Content, GamepadInput::Up | GamepadInput::Down) => {
                if tab == OptionsTab::Cheats
                    && let Some(game) = self.page_game(cx)
                {
                    self.ensure_bp_cheats_loaded(game.id(), cx);
                }
                if let Some(page) = self.page.as_mut() {
                    page.opt_ix = if input == GamepadInput::Up {
                        page.opt_ix.saturating_sub(1)
                    } else {
                        (page.opt_ix + 1).min(last)
                    };
                    page.opt_scroll.scroll_to_item(page.opt_ix);
                }
                cx.notify();
            }
            (OptionsFocus::Content, GamepadInput::Left) => {
                if tab == OptionsTab::Cheats
                    && let Some(game) = self.page_game(cx)
                {
                    self.ensure_bp_cheats_loaded(game.id(), cx);
                }
                if let Some(page) = self.page.as_mut() {
                    page.opt_focus = OptionsFocus::Rail;
                }
                cx.notify();
            }
            (OptionsFocus::Content, GamepadInput::Confirm | GamepadInput::Alt) => {
                if let Some(item) = items.get(ix.min(last)).cloned() {
                    self.activate_option_item(item, game, window, cx);
                }
            }
            _ => {}
        }
    }
}
