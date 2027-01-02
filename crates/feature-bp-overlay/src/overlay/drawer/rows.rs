//! Row specification metadata and accessory mapping for the in-game overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui_dialogs::perf::perf_domain::active_opti_fsr4;

use super::OverlayDrawerView;
use super::perf_pane::{
    fps_limit_label, frame_gen_label, hud_orientation_label, hud_position_label, hud_preset_label,
    opti_fsr4_label, vkbasalt_summary,
};
use super::state::DrawerRow;
use super::system_panes::{overlay_side_label, overlay_trigger_label};
use irori_ui_bigpicture::media::active_media_player;
use irori_ui_bigpicture::quick_types::{confirm_button_label, glyph_style_label};
use irori_ui_bigpicture::row_helpers::label_only;

pub(super) enum RowAccessory {
    None,
    Chevron(Option<SharedString>),
    Toggle(bool),
    Stepper(SharedString),
    Badge(SharedString),
    VolumeBar { percent: u32, muted: bool },
    Check(bool),
}

pub(super) struct DrawerRowSpec {
    pub(super) id: SharedString,
    pub(super) icon: IconName,
    pub(super) label: SharedString,
    pub(super) accessory: RowAccessory,
    pub(super) danger: bool,
    pub(super) accent: bool,
}

impl DrawerRowSpec {
    fn new(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        accessory: RowAccessory,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label,
            accessory,
            danger: false,
            accent: false,
        }
    }
    fn plain(id: impl Into<SharedString>, icon: IconName, label: SharedString) -> Self {
        Self::new(id, icon, label, RowAccessory::None)
    }
    fn chevron(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        value: Option<SharedString>,
    ) -> Self {
        Self::new(id, icon, label, RowAccessory::Chevron(value))
    }
    fn toggle(id: impl Into<SharedString>, icon: IconName, label: SharedString, on: bool) -> Self {
        Self::new(id, icon, label, RowAccessory::Toggle(on))
    }
    fn stepper(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        val: SharedString,
    ) -> Self {
        Self::new(id, icon, label, RowAccessory::Stepper(val))
    }
    fn badge(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        val: SharedString,
    ) -> Self {
        Self::new(id, icon, label, RowAccessory::Badge(val))
    }
    fn with_accent(mut self) -> Self {
        self.accent = true;
        self
    }
    fn with_danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

fn volume_row(
    id_ok: &'static str,
    id_missing: &'static str,
    icon_on: IconName,
    icon_muted: IconName,
    label: SharedString,
    vol: Option<(u32, bool)>,
) -> DrawerRowSpec {
    match vol {
        Some((pct, muted)) => DrawerRowSpec::new(
            id_ok,
            if muted { icon_muted } else { icon_on },
            label,
            RowAccessory::VolumeBar {
                percent: pct.min(100),
                muted,
            },
        ),
        None => DrawerRowSpec::badge(
            id_missing,
            icon_on,
            label,
            t("bigpicture.overlay.output_unavailable"),
        ),
    }
}

macro_rules! dspec {
    (plain $id:expr, $ic:expr, $lbl:expr) => {
        DrawerRowSpec::plain($id, $ic, $lbl)
    };
    (chev $id:expr, $ic:expr, $lbl:expr) => {
        DrawerRowSpec::chevron($id, $ic, $lbl, None)
    };
    (chev $id:expr, $ic:expr, $lbl:expr, $val:expr) => {
        DrawerRowSpec::chevron($id, $ic, $lbl, $val)
    };
    (tog $id:expr, $ic:expr, $lbl:expr, $on:expr) => {
        DrawerRowSpec::toggle($id, $ic, $lbl, $on)
    };
    (step $id:expr, $ic:expr, $lbl:expr, $val:expr) => {
        DrawerRowSpec::stepper($id, $ic, $lbl, $val)
    };
    (badge $id:expr, $ic:expr, $lbl:expr, $val:expr) => {
        DrawerRowSpec::badge($id, $ic, $lbl, $val)
    };
}

impl OverlayDrawerView {
    pub(super) fn row_spec(&self, row: &DrawerRow, cx: &App) -> DrawerRowSpec {
        use DrawerRow as R;
        use IconName as I;
        let app = &models(cx).settings.read(cx).app;
        let vis_lbl = |on: bool| {
            t(if on {
                "bigpicture.overlay.drawer.visible"
            } else {
                "bigpicture.overlay.drawer.hidden"
            })
        };
        match row {
            R::Resume => dspec!(chev "ov-resume", I::Play, t("bigpicture.action.resume"), Some(self.game_title.clone().into())).with_accent(),
            R::EditFavorites => dspec!(chev "ov-edit-pins", I::Star, t("bigpicture.overlay.drawer.edit_favorites")),
            R::Favorite(fav) => {
                let id = format!("ov-pin-{}", fav.key());
                match self.favorites.iter().position(|f| f == fav) {
                    Some(i) => dspec!(step id, I::Star, fav.label(), format!("#{}", i + 1).into()),
                    None => dspec!(chev id, I::Plus, fav.label(), Some(t("bigpicture.overlay.drawer.pin"))),
                }
            }
            R::OpenKeyboard => dspec!(chev "ov-keyboard", I::Keyboard, t("bigpicture.overlay.drawer.keyboard")),
            R::OpenAchievements => dspec!(chev "ov-achievements", I::Trophy, t("bigpicture.page.tab.achievements"), irori_ui::backend(cx).achievement_progress(&self.game_id).map(|(u, total)| SharedString::from(format!("{u}/{total}")))),
            R::OpenNotes => dspec!(chev "ov-notes", I::NotebookPen, t("bigpicture.overlay.drawer.notes"), (!self.notes.is_empty()).then(|| SharedString::from(self.notes.len().to_string()))),
            R::OpenCaptures => dspec!(chev "ov-captures", I::Images, t("bigpicture.overlay.drawer.captures"), (!self.captures.is_empty()).then(|| SharedString::from(self.captures.len().to_string()))),
            R::SaveClip => dspec!(plain "ov-save-clip", I::Video, t("bigpicture.overlay.drawer.save_clip")),
            R::MarkMoment => dspec!(plain "ov-mark-moment", I::Sparkles, t("bigpicture.overlay.drawer.mark_moment")),
            R::TakeScreenshot => dspec!(plain "ov-screenshot", I::Camera, t("bigpicture.overlay.drawer.take_screenshot")),
            R::CancelEnd => dspec!(plain "ov-cancel-end", I::ArrowLeft, t("bigpicture.overlay.cancel")),
            R::ConfirmEnd => dspec!(plain "ov-confirm-end", I::Power, self.stack.current().title()).with_danger(),
            R::OpenTrial => dspec!(chev "ov-trial", I::Gauge, t("bigpicture.overlay.drawer.quick_trial")),
            R::TrialFps => dspec!(step "ov-trial-fps", I::Gauge, t("bigpicture.overlay.drawer.session_cap"), fps_limit_label(self.live.trial.and_then(|h| h.fps_limit))),
            R::TrialHud => dspec!(step "ov-trial-hud", I::Eye, SharedString::new_static("MangoHud"), vis_lbl(self.live.trial.is_some_and(|h| h.visible))),
            R::ApplyTrial => dspec!(badge "ov-apply-trial", I::Play, t("bigpicture.transfer.apply"), t("bigpicture.quick.this_session")),
            R::SessionFps => dspec!(step "ov-session-cap", I::Gauge, t("bigpicture.overlay.drawer.session_cap"), fps_limit_label(self.live.hud.and_then(|h| h.fps_limit))),
            R::SessionHud => dspec!(step "ov-session-hud", I::Eye, SharedString::new_static("MangoHud"), vis_lbl(self.live.hud.is_some_and(|h| h.visible))),
            R::UndoSession => dspec!(plain "ov-session-undo", I::ArrowLeft, t("bigpicture.hint.undo")),
            R::StopGame => dspec!(plain "ov-stop-game", I::Power, t("bigpicture.overlay.drawer.stop_game")).with_danger(),
            R::PromoteHome => dspec!(chev "ov-nav-home", I::House, t("bigpicture.tab.home")),
            R::PromoteLibrary => dspec!(chev "ov-nav-library", I::LibraryBig, t("bigpicture.tab.library")),
            R::PromoteMods => dspec!(chev "ov-nav-mods", I::Layers, t("bigpicture.drawer.mods")),
            R::PerfHudToggle | R::PerfHudPreset | R::PerfFpsLimit | R::OpenHudFps
            | R::PerfHudOrientation | R::PerfHudPosition | R::GsFpsLimit | R::GsScalingFilter
            | R::GsSharpness | R::GsAllowTearing | R::OpenOptiScaler | R::OptiDx12Upscaler
            | R::OptiDx11Upscaler | R::OptiFsr4Mode | R::OptiReflex | R::OpenFrameGen
            | R::FgMethod | R::FgLsfgMultiplier | R::OpenPostFx | R::VkBasaltToggle
            | R::VkBasaltCas | R::VkBasaltFxaa | R::VkBasaltSmaa | R::SaveAndRestart(_) => self.perf_row_spec(row, cx),
            _ => self.system_audio_row_spec(row, app, cx),
        }
    }

    fn perf_row_spec(&self, row: &DrawerRow, cx: &App) -> DrawerRowSpec {
        use DrawerRow as R;
        use IconName as I;
        let snap = self.perf_snapshot(cx);
        match row {
            R::PerfHudToggle => {
                dspec!(tog "ov-perf-hud-toggle", I::Gauge, t("bigpicture.perf.hud"), snap.hud_enabled)
            }
            R::PerfHudPreset => {
                dspec!(step "ov-perf-hud-preset", I::SlidersHorizontal, t("bigpicture.perf.preset"), hud_preset_label(snap.hud_profile.preset))
            }
            R::PerfFpsLimit => {
                dspec!(step "ov-perf-fps-limit", I::Gauge, t("bigpicture.perf.fps_limit"), fps_limit_label(snap.hud_profile.fps_limit))
            }
            R::OpenHudFps => {
                dspec!(chev "ov-open-hud-fps", I::LayoutGrid, format!("{} · FPS", t("bigpicture.overlay.drawer.hud_layout")).into(), Some(fps_limit_label(snap.hud_profile.fps_limit)))
            }
            R::PerfHudOrientation => {
                dspec!(step "ov-perf-hud-orient", I::LayoutGrid, t("bigpicture.perf.orientation"), hud_orientation_label(snap.hud_profile.orientation))
            }
            R::PerfHudPosition => {
                dspec!(step "ov-perf-hud-pos", I::Monitor, t("bigpicture.perf.position"), hud_position_label(snap.hud_profile.position))
            }
            R::GsFpsLimit => {
                dspec!(step "ov-gs-fps-limit", I::Gauge, t("bigpicture.overlay.drawer.gs_fps_limit"), fps_limit_label(Some(self.gamescope_live.fps_limit).filter(|&v| v > 0)))
            }
            R::GsScalingFilter => {
                dspec!(step "ov-gs-scaling", I::Scaling, t("bigpicture.overlay.drawer.gs_scaling"), SharedString::new_static(self.gamescope_live.scaling_filter.label()))
            }
            R::GsSharpness => {
                dspec!(step "ov-gs-sharpness", I::SlidersHorizontal, t("bigpicture.overlay.drawer.gs_sharpness"), SharedString::from(format!("{}", self.gamescope_live.scaling_sharpness)))
            }
            R::GsAllowTearing => {
                dspec!(tog "ov-gs-tearing", I::Zap, t("bigpicture.overlay.drawer.gs_tearing"), self.gamescope_live.allow_tearing)
            }
            R::OpenOptiScaler => {
                dspec!(chev "ov-open-opti", I::Monitor, SharedString::new_static("OptiScaler"), Some(SharedString::from(snap.optiscaler.dx12_upscaler.clone())))
            }
            R::OptiDx12Upscaler => {
                dspec!(step "ov-opti-dx12", I::Monitor, t("bigpicture.perf.opti_dx12"), SharedString::from(snap.optiscaler.dx12_upscaler.clone()))
            }
            R::OptiDx11Upscaler => {
                dspec!(step "ov-opti-dx11", I::Monitor, t("bigpicture.perf.opti_dx11"), SharedString::from(snap.optiscaler.dx11_upscaler.clone()))
            }
            R::OptiFsr4Mode => {
                dspec!(step "ov-opti-fsr4", I::Sparkles, SharedString::new_static("FSR 4"), opti_fsr4_label(active_opti_fsr4(snap.fsr4_upgrade, snap.fsr4_rdna3_upgrade, snap.optiscaler.force_fsr4_i8, snap.optiscaler.fsr4_gpu_mode)))
            }
            R::OptiReflex => {
                dspec!(tog "ov-opti-reflex", I::Zap, t("bigpicture.perf.opti_low_latency"), snap.optiscaler.force_reflex == 2)
            }
            R::OpenFrameGen => {
                dspec!(chev "ov-open-fg", I::Scaling, t("bigpicture.perf.tab.framegen"), Some(frame_gen_label(&snap)))
            }
            R::FgMethod => {
                dspec!(step "ov-fg-method", I::Scaling, t("bigpicture.perf.method"), frame_gen_label(&snap))
            }
            R::FgLsfgMultiplier => {
                dspec!(step "ov-fg-mult", I::Scaling, t("bigpicture.perf.multiplier"), format!("{}x", snap.lsfg.multiplier.max(2)).into())
            }
            R::OpenPostFx => {
                dspec!(chev "ov-open-postfx", I::Palette, t("bigpicture.perf.tab.postfx"), Some(vkbasalt_summary(&snap)))
            }
            R::VkBasaltToggle => {
                dspec!(tog "ov-vk-toggle", I::Palette, SharedString::new_static("vkBasalt"), snap.vkbasalt.enabled)
            }
            R::VkBasaltCas => {
                dspec!(step "ov-vk-cas", I::SlidersHorizontal, t("bigpicture.perf.vk_cas"), format!("{}%", snap.vkbasalt.cas).into())
            }
            R::VkBasaltFxaa => {
                dspec!(tog "ov-vk-fxaa", I::Palette, SharedString::new_static("FXAA"), snap.vkbasalt.fxaa > 0)
            }
            R::VkBasaltSmaa => {
                dspec!(tog "ov-vk-smaa", I::Palette, SharedString::new_static("SMAA"), snap.vkbasalt.smaa > 0)
            }
            R::SaveAndRestart(_) => {
                dspec!(plain "ov-save-restart", I::RotateCw, t("bigpicture.quick.save_and_restart"))
                    .with_accent()
            }
            _ => dspec!(plain "ov-unknown", I::Info, SharedString::default()),
        }
    }

    fn system_audio_row_spec(
        &self,
        row: &DrawerRow,
        app: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> DrawerRowSpec {
        use DrawerRow as R;
        use IconName as I;
        match row {
            R::MediaPlayPause => dspec!(plain "ov-media-play", I::Play, active_media_player(cx).map(|p| SharedString::from(p.title.clone())).filter(|s| !s.is_empty()).unwrap_or_else(|| t("bigpicture.media.play"))),
            R::MediaVolume => volume_row("ov-media-vol", "ov-media-vol", I::Volume2, I::Volume2, label_only("bigpicture.media.volume", "value"), active_media_player(cx).and_then(|p| p.volume_percent).map(|pct| (pct, false))),
            R::MediaSwitchPlayer => dspec!(step "ov-media-player", I::Speaker, label_only("bigpicture.media.player", "name"), active_media_player(cx).map_or_else(SharedString::default, |p| p.identity.into())),
            R::GameVolume => volume_row("ov-game-vol", "ov-no-game", I::Volume2, I::VolumeOff, t("bigpicture.overlay.drawer.game_volume"), self.game_audio.game.map(|v| (v.percent, v.muted))),
            R::SystemVolume => volume_row("ov-sys-vol", "ov-no-system", I::Volume2, I::VolumeOff, t("bigpicture.overlay.drawer.system_volume"), self.game_audio.system.map(|v| (v.percent, v.muted))),
            R::OpenAudioOutputs => dspec!(chev "ov-audio-outputs", I::Speaker, t("bigpicture.overlay.drawer.audio_outputs"), Some(self.device_label(false))),
            R::OpenMicrophone => dspec!(chev "ov-inputs", I::Mic, t("bigpicture.overlay.drawer.microphone"), Some(self.device_label(true))),
            R::InputVolume => volume_row("ov-input-level", "ov-input-level", I::Mic, I::MicOff, t("bigpicture.overlay.drawer.input_volume"), self.game_audio.microphone.map(|v| (v.percent, v.muted))),
            R::SelectDevice { input, id, name, active } => DrawerRowSpec::new(format!("ov-device-{input}-{id}"), if *input { I::Mic } else { I::Speaker }, SharedString::from(name.clone()), RowAccessory::Check(*active)),
            R::GlyphStyle => dspec!(step "ov-ctrl-glyphs", I::Gamepad2, label_only("bigpicture.quick.glyphs", "value"), glyph_style_label(app.controller.glyphs)),
            R::ConfirmButton => dspec!(step "ov-ctrl-confirm", I::CircleCheck, label_only("bigpicture.quick.confirm_button", "value"), confirm_button_label(app.controller.confirm_button)),
            R::HidePointer => dspec!(tog "ov-ctrl-hide-ptr", I::EyeOff, label_only("bigpicture.quick.hide_pointer", "value"), app.controller.hide_pointer),
            R::ControllerProfileInfo => self.controller_profile_row_spec(app),
            R::DisconnectController { address, label } => dspec!(plain format!("ov-bt-{address}"), I::Bluetooth, t_args("bigpicture.quick.disconnect_controller", &[("name", label.as_str())])).with_danger(),
            R::AddNote => dspec!(plain "ov-add-note", I::Plus, t("bigpicture.overlay.drawer.new_note")).with_accent(),
            R::TogglePhysicalKeyboard => dspec!(tog "ov-phys-kb", I::Keyboard, t("bigpicture.overlay.drawer.physical_kb"), self.physical_keyboard),
            _ => self.system_row_spec(row, app, cx),
        }
    }

    fn system_row_spec(
        &self,
        row: &DrawerRow,
        app: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> DrawerRowSpec {
        use DrawerRow as R;
        use IconName as I;
        match row {
            R::Brightness => volume_row(
                "ov-sys-brightness",
                "ov-sys-brightness",
                I::Sun,
                I::Sun,
                t("bigpicture.system.brightness"),
                self.brightness.map(|l| (u32::from(l), false)),
            ),
            R::GamescopeIntegration => {
                dspec!(tog "ov-sys-gs-integration", I::Monitor, SharedString::from(format!("{} · {}", t("bigpicture.overlay.drawer.gs_integration"), t("bigpicture.display.applies_next_session"))), self.gamescope_integration)
            }
            R::PauseGameOnSleep => {
                dspec!(tog "ov-sys-pause-sleep", I::Moon, t("bigpicture.overlay.drawer.pause_on_sleep"), app.big_picture.pause_game_on_sleep)
            }
            R::OfflineMode => {
                let offline = irori_ui::backend(cx).working_offline();
                dspec!(tog "ov-sys-offline", if offline { I::WifiOff } else { I::Wifi }, label_only("bigpicture.quick.offline_mode", "value"), offline)
            }
            R::OverlaySide => {
                dspec!(step "ov-sys-side", I::PanelLeft, t("bigpicture.overlay.drawer.side"), overlay_side_label(app.overlay.side))
            }
            R::OverlayTrigger => {
                let eff = app
                    .overlay
                    .effective_toggle_trigger(irori_core::platform::in_steam_game_mode());
                dspec!(step "ov-sys-trigger", I::Gamepad2, t("bigpicture.overlay.drawer.trigger"), overlay_trigger_label(eff))
            }
            R::DisplaySummary => self.display_summary_row_spec(cx),
            R::SelectDisplayMode { mode, active, .. } => DrawerRowSpec::new(
                SharedString::from(format!("ov-disp-mode-{}", mode.plain())),
                I::Monitor,
                SharedString::from(mode.plain()),
                RowAccessory::Check(*active),
            ),
            R::RevertDisplayMode => {
                let secs = self
                    .mode_confirm
                    .as_ref()
                    .map_or(0, |c| c.remaining_secs)
                    .to_string();
                dspec!(plain "ov-disp-mode-revert", I::RotateCcw, t_args("bigpicture.display.mode_revert_countdown", &[("seconds", &secs)]))
            }
            R::KeepDisplayMode => {
                dspec!(plain "ov-disp-mode-keep", I::Check, t("bigpicture.display.mode_keep"))
                    .with_accent()
            }
            R::OpenBigPicture => {
                dspec!(chev "ov-sys-open-bp", I::Maximize2, t("bigpicture.overlay.drawer.open_big_picture"))
            }
            _ => dspec!(plain "ov-other", I::Info, SharedString::default()),
        }
    }

    fn controller_profile_row_spec(
        &self,
        app: &irori_settings_schema::AppSettings,
    ) -> DrawerRowSpec {
        let active_id = self.game_settings.controller_profile.as_str();
        let val = if active_id == irori_settings_schema::controller_prefs::GAME_PROFILE_OFF {
            t("bigpicture.toggle.off")
        } else if active_id == irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID {
            t("bigpicture.quick.remap_default")
        } else {
            let id = (!active_id.is_empty())
                .then_some(active_id)
                .or(app.controller.active_game_profile.as_deref());
            id.and_then(|id| app.controller.game_profile(id))
                .map(|p| SharedString::from(p.name.clone()))
                .unwrap_or_else(|| t("bigpicture.perf.auto"))
        };
        dspec!(step "ov-ctrl-profile", IconName::SlidersHorizontal, t("bigpicture.overlay.drawer.controller_profile"), val)
    }

    fn display_summary_row_spec(&self, cx: &App) -> DrawerRowSpec {
        #[cfg(target_os = "linux")]
        let output = cx
            .try_global::<super::DrawerGlobal>()
            .and_then(|g| g.open.as_ref())
            .map(|o| o.meta.metrics.bounds);
        #[cfg(not(target_os = "linux"))]
        let output = None;
        let summary = output
            .or_else(|| cx.primary_display().map(|d| d.visible_bounds()))
            .map(|b| {
                format!(
                    "{}x{} · {}",
                    f32::from(b.size.width).round() as u32,
                    f32::from(b.size.height).round() as u32,
                    cx.compositor_name()
                )
            })
            .unwrap_or_else(|| cx.compositor_name().to_owned());
        if irori_ui::backend(cx).hw.supports_display_mode_switch() {
            dspec!(chev "ov-sys-display", IconName::Monitor, t("bigpicture.overlay.drawer.display"), Some(SharedString::from(summary)))
        } else {
            dspec!(badge "ov-sys-display", IconName::Monitor, t("bigpicture.overlay.drawer.display"), SharedString::from(summary))
        }
    }
}
