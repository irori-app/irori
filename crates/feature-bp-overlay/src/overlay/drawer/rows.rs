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
    pub(super) fn plain(id: impl Into<SharedString>, icon: IconName, label: SharedString) -> Self {
        Self {
            id: id.into(),
            icon,
            label,
            accessory: RowAccessory::None,
            danger: false,
            accent: false,
        }
    }

    pub(super) fn chevron(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        value: Option<SharedString>,
    ) -> Self {
        Self {
            accessory: RowAccessory::Chevron(value),
            ..Self::plain(id, icon, label)
        }
    }

    pub(super) fn toggle(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        on: bool,
    ) -> Self {
        Self {
            accessory: RowAccessory::Toggle(on),
            ..Self::plain(id, icon, label)
        }
    }

    pub(super) fn stepper(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        val: SharedString,
    ) -> Self {
        Self {
            accessory: RowAccessory::Stepper(val),
            ..Self::plain(id, icon, label)
        }
    }

    pub(super) fn badge(
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        val: SharedString,
    ) -> Self {
        Self {
            accessory: RowAccessory::Badge(val),
            ..Self::plain(id, icon, label)
        }
    }
}

impl OverlayDrawerView {
    pub(super) fn row_spec(&self, row: &DrawerRow, cx: &App) -> DrawerRowSpec {
        use IconName as I;
        let app = &models(cx).settings.read(cx).app;
        match row {
            DrawerRow::Resume => DrawerRowSpec {
                accent: true,
                ..DrawerRowSpec::chevron(
                    "ov-resume",
                    I::Play,
                    t("bigpicture.action.resume"),
                    Some(self.game_title.clone().into()),
                )
            },
            DrawerRow::ToggleGamePause => self.game_pause_row_spec(),
            DrawerRow::EditFavorites => DrawerRowSpec::chevron(
                "ov-edit-pins",
                I::Star,
                t("bigpicture.overlay.drawer.edit_favorites"),
                None,
            ),
            DrawerRow::Favorite(fav) => {
                let id = format!("ov-pin-{}", fav.key());
                if let Some(i) = self.favorites.iter().position(|f| f == fav) {
                    DrawerRowSpec::stepper(id, I::Star, fav.label(), format!("#{}", i + 1).into())
                } else {
                    DrawerRowSpec::chevron(
                        id,
                        I::Plus,
                        fav.label(),
                        Some(t("bigpicture.overlay.drawer.pin")),
                    )
                }
            }
            DrawerRow::OpenKeyboard => DrawerRowSpec::chevron(
                "ov-keyboard",
                I::Keyboard,
                t("bigpicture.overlay.drawer.keyboard"),
                None,
            ),
            DrawerRow::OpenAchievements => {
                let progress = irori_ui::backend(cx)
                    .achievement_progress(&self.game_id)
                    .map(|(u, total)| SharedString::from(format!("{u}/{total}")));
                DrawerRowSpec::chevron(
                    "ov-achievements",
                    I::Trophy,
                    t("bigpicture.page.tab.achievements"),
                    progress,
                )
            }
            DrawerRow::OpenNotes => DrawerRowSpec::chevron(
                "ov-notes",
                I::NotebookPen,
                t("bigpicture.overlay.drawer.notes"),
                (!self.notes.is_empty()).then(|| SharedString::from(self.notes.len().to_string())),
            ),
            DrawerRow::OpenCaptures => DrawerRowSpec::chevron(
                "ov-captures",
                I::Images,
                t("bigpicture.overlay.drawer.captures"),
                (!self.captures.is_empty())
                    .then(|| SharedString::from(self.captures.len().to_string())),
            ),
            DrawerRow::SaveClip => DrawerRowSpec::plain(
                "ov-save-clip",
                I::Video,
                t("bigpicture.overlay.drawer.save_clip"),
            ),
            DrawerRow::MarkMoment => DrawerRowSpec::plain(
                "ov-mark-moment",
                I::Sparkles,
                t("bigpicture.overlay.drawer.mark_moment"),
            ),
            DrawerRow::TakeScreenshot => DrawerRowSpec::plain(
                "ov-screenshot",
                I::Camera,
                t("bigpicture.overlay.drawer.take_screenshot"),
            ),
            DrawerRow::CancelEnd => DrawerRowSpec::plain(
                "ov-cancel-end",
                I::ArrowLeft,
                t("bigpicture.overlay.cancel"),
            ),
            DrawerRow::ConfirmEnd => DrawerRowSpec {
                danger: true,
                ..DrawerRowSpec::plain("ov-confirm-end", I::Power, self.stack.current().title())
            },
            DrawerRow::OpenTrial => DrawerRowSpec::chevron(
                "ov-trial",
                I::Gauge,
                t("bigpicture.overlay.drawer.quick_trial"),
                None,
            ),
            DrawerRow::TrialFps => DrawerRowSpec::stepper(
                "ov-trial-fps",
                I::Gauge,
                t("bigpicture.overlay.drawer.session_cap"),
                fps_limit_label(self.live.trial.and_then(|h| h.fps_limit)),
            ),
            DrawerRow::TrialHud => DrawerRowSpec::stepper(
                "ov-trial-hud",
                I::Eye,
                SharedString::new_static("MangoHud"),
                t(if self.live.trial.is_some_and(|h| h.visible) {
                    "bigpicture.overlay.drawer.visible"
                } else {
                    "bigpicture.overlay.drawer.hidden"
                }),
            ),
            DrawerRow::ApplyTrial => DrawerRowSpec::badge(
                "ov-apply-trial",
                I::Play,
                t("bigpicture.transfer.apply"),
                t("bigpicture.quick.this_session"),
            ),
            DrawerRow::SessionFps => DrawerRowSpec::stepper(
                "ov-session-cap",
                I::Gauge,
                t("bigpicture.overlay.drawer.session_cap"),
                fps_limit_label(self.live.hud.and_then(|h| h.fps_limit)),
            ),
            DrawerRow::SessionHud => DrawerRowSpec::stepper(
                "ov-session-hud",
                I::Eye,
                SharedString::new_static("MangoHud"),
                t(if self.live.hud.is_some_and(|h| h.visible) {
                    "bigpicture.overlay.drawer.visible"
                } else {
                    "bigpicture.overlay.drawer.hidden"
                }),
            ),
            DrawerRow::UndoSession => {
                DrawerRowSpec::plain("ov-session-undo", I::ArrowLeft, t("bigpicture.hint.undo"))
            }
            DrawerRow::StopGame => DrawerRowSpec {
                danger: true,
                ..DrawerRowSpec::plain(
                    "ov-stop-game",
                    I::Power,
                    t("bigpicture.overlay.drawer.stop_game"),
                )
            },
            DrawerRow::PromoteHome => {
                DrawerRowSpec::chevron("ov-nav-home", I::House, t("bigpicture.tab.home"), None)
            }
            DrawerRow::PromoteLibrary => DrawerRowSpec::chevron(
                "ov-nav-library",
                I::LibraryBig,
                t("bigpicture.tab.library"),
                None,
            ),
            DrawerRow::PromoteMods => {
                DrawerRowSpec::chevron("ov-nav-mods", I::Layers, t("bigpicture.drawer.mods"), None)
            }
            DrawerRow::PerfHudToggle
            | DrawerRow::PerfHudPreset
            | DrawerRow::PerfFpsLimit
            | DrawerRow::OpenHudFps
            | DrawerRow::PerfHudOrientation
            | DrawerRow::PerfHudPosition
            | DrawerRow::GsFpsLimit
            | DrawerRow::GsScalingFilter
            | DrawerRow::GsSharpness
            | DrawerRow::GsAllowTearing
            | DrawerRow::OpenOptiScaler
            | DrawerRow::OptiDx12Upscaler
            | DrawerRow::OptiDx11Upscaler
            | DrawerRow::OptiFsr4Mode
            | DrawerRow::OptiReflex
            | DrawerRow::OpenFrameGen
            | DrawerRow::FgMethod
            | DrawerRow::FgLsfgMultiplier
            | DrawerRow::OpenPostFx
            | DrawerRow::VkBasaltToggle
            | DrawerRow::VkBasaltCas
            | DrawerRow::VkBasaltFxaa
            | DrawerRow::VkBasaltSmaa
            | DrawerRow::SaveAndRestart(_) => self.perf_row_spec(row, cx),
            _ => self.system_audio_row_spec(row, app, cx),
        }
    }

    fn perf_row_spec(&self, row: &DrawerRow, cx: &App) -> DrawerRowSpec {
        use IconName as I;
        let snap = self.perf_snapshot(cx);
        match row {
            DrawerRow::PerfHudToggle => DrawerRowSpec::toggle(
                "ov-perf-hud-toggle",
                I::Gauge,
                t("bigpicture.perf.hud"),
                snap.hud_enabled,
            ),
            DrawerRow::PerfHudPreset => DrawerRowSpec::stepper(
                "ov-perf-hud-preset",
                I::SlidersHorizontal,
                t("bigpicture.perf.preset"),
                hud_preset_label(snap.hud_profile.preset),
            ),
            DrawerRow::PerfFpsLimit => DrawerRowSpec::stepper(
                "ov-perf-fps-limit",
                I::Gauge,
                t("bigpicture.perf.fps_limit"),
                fps_limit_label(snap.hud_profile.fps_limit),
            ),
            DrawerRow::OpenHudFps => DrawerRowSpec::chevron(
                "ov-open-hud-fps",
                I::LayoutGrid,
                format!("{} · FPS", t("bigpicture.overlay.drawer.hud_layout")).into(),
                Some(fps_limit_label(snap.hud_profile.fps_limit)),
            ),
            DrawerRow::PerfHudOrientation => DrawerRowSpec::stepper(
                "ov-perf-hud-orient",
                I::LayoutGrid,
                t("bigpicture.perf.orientation"),
                hud_orientation_label(snap.hud_profile.orientation),
            ),
            DrawerRow::PerfHudPosition => DrawerRowSpec::stepper(
                "ov-perf-hud-pos",
                I::Monitor,
                t("bigpicture.perf.position"),
                hud_position_label(snap.hud_profile.position),
            ),
            DrawerRow::GsFpsLimit => DrawerRowSpec::stepper(
                "ov-gs-fps-limit",
                I::Gauge,
                t("bigpicture.overlay.drawer.gs_fps_limit"),
                fps_limit_label(Some(self.gamescope_live.fps_limit).filter(|&v| v > 0)),
            ),
            DrawerRow::GsScalingFilter => DrawerRowSpec::stepper(
                "ov-gs-scaling",
                I::Scaling,
                t("bigpicture.overlay.drawer.gs_scaling"),
                SharedString::new_static(self.gamescope_live.scaling_filter.label()),
            ),
            DrawerRow::GsSharpness => DrawerRowSpec::stepper(
                "ov-gs-sharpness",
                I::SlidersHorizontal,
                t("bigpicture.overlay.drawer.gs_sharpness"),
                SharedString::from(format!("{}", self.gamescope_live.scaling_sharpness)),
            ),
            DrawerRow::GsAllowTearing => DrawerRowSpec::toggle(
                "ov-gs-tearing",
                I::Zap,
                t("bigpicture.overlay.drawer.gs_tearing"),
                self.gamescope_live.allow_tearing,
            ),
            DrawerRow::OpenOptiScaler => DrawerRowSpec::chevron(
                "ov-open-opti",
                I::Monitor,
                SharedString::new_static("OptiScaler"),
                Some(SharedString::from(snap.optiscaler.dx12_upscaler.clone())),
            ),
            DrawerRow::OptiDx12Upscaler => DrawerRowSpec::stepper(
                "ov-opti-dx12",
                I::Monitor,
                t("bigpicture.perf.opti_dx12"),
                SharedString::from(snap.optiscaler.dx12_upscaler.clone()),
            ),
            DrawerRow::OptiDx11Upscaler => DrawerRowSpec::stepper(
                "ov-opti-dx11",
                I::Monitor,
                t("bigpicture.perf.opti_dx11"),
                SharedString::from(snap.optiscaler.dx11_upscaler.clone()),
            ),
            DrawerRow::OptiFsr4Mode => DrawerRowSpec::stepper(
                "ov-opti-fsr4",
                I::Sparkles,
                SharedString::new_static("FSR 4"),
                opti_fsr4_label(active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    snap.optiscaler.force_fsr4_i8,
                    snap.optiscaler.fsr4_gpu_mode,
                )),
            ),
            DrawerRow::OptiReflex => DrawerRowSpec::toggle(
                "ov-opti-reflex",
                I::Zap,
                t("bigpicture.perf.opti_low_latency"),
                snap.optiscaler.force_reflex == 2,
            ),
            DrawerRow::OpenFrameGen => DrawerRowSpec::chevron(
                "ov-open-fg",
                I::Scaling,
                t("bigpicture.perf.tab.framegen"),
                Some(frame_gen_label(&snap)),
            ),
            DrawerRow::FgMethod => DrawerRowSpec::stepper(
                "ov-fg-method",
                I::Scaling,
                t("bigpicture.perf.method"),
                frame_gen_label(&snap),
            ),
            DrawerRow::FgLsfgMultiplier => DrawerRowSpec::stepper(
                "ov-fg-mult",
                I::Scaling,
                t("bigpicture.perf.multiplier"),
                format!("{}x", snap.lsfg.multiplier.max(2)).into(),
            ),
            DrawerRow::OpenPostFx => DrawerRowSpec::chevron(
                "ov-open-postfx",
                I::Palette,
                t("bigpicture.perf.tab.postfx"),
                Some(vkbasalt_summary(&snap)),
            ),
            DrawerRow::VkBasaltToggle => DrawerRowSpec::toggle(
                "ov-vk-toggle",
                I::Palette,
                SharedString::new_static("vkBasalt"),
                snap.vkbasalt.enabled,
            ),
            DrawerRow::VkBasaltCas => DrawerRowSpec::stepper(
                "ov-vk-cas",
                I::SlidersHorizontal,
                t("bigpicture.perf.vk_cas"),
                format!("{}%", snap.vkbasalt.cas).into(),
            ),
            DrawerRow::VkBasaltFxaa => DrawerRowSpec::toggle(
                "ov-vk-fxaa",
                I::Palette,
                SharedString::new_static("FXAA"),
                snap.vkbasalt.fxaa > 0,
            ),
            DrawerRow::VkBasaltSmaa => DrawerRowSpec::toggle(
                "ov-vk-smaa",
                I::Palette,
                SharedString::new_static("SMAA"),
                snap.vkbasalt.smaa > 0,
            ),
            DrawerRow::SaveAndRestart(_) => DrawerRowSpec {
                accent: true,
                ..DrawerRowSpec::plain(
                    "ov-save-restart",
                    I::RotateCw,
                    t("bigpicture.quick.save_and_restart"),
                )
            },
            _ => DrawerRowSpec::plain("ov-unknown", I::Info, SharedString::default()),
        }
    }

    fn system_audio_row_spec(
        &self,
        row: &DrawerRow,
        app: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> DrawerRowSpec {
        use IconName as I;
        match row {
            DrawerRow::MediaPlayPause => {
                let label = active_media_player(cx)
                    .map(|p| SharedString::from(p.title.clone()))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| t("bigpicture.media.play"));
                DrawerRowSpec::plain("ov-media-play", I::Play, label)
            }
            DrawerRow::MediaVolume => {
                let Some(pct) = active_media_player(cx).and_then(|p| p.volume_percent) else {
                    return DrawerRowSpec::badge(
                        "ov-media-vol",
                        I::Volume2,
                        label_only("bigpicture.media.volume", "value"),
                        t("bigpicture.overlay.output_unavailable"),
                    );
                };
                DrawerRowSpec {
                    accessory: RowAccessory::VolumeBar {
                        percent: pct.min(100),
                        muted: false,
                    },
                    ..DrawerRowSpec::plain(
                        "ov-media-vol",
                        I::Volume2,
                        label_only("bigpicture.media.volume", "value"),
                    )
                }
            }
            DrawerRow::MediaSwitchPlayer => DrawerRowSpec::stepper(
                "ov-media-player",
                I::Speaker,
                label_only("bigpicture.media.player", "name"),
                active_media_player(cx).map_or_else(SharedString::default, |p| p.identity.into()),
            ),
            DrawerRow::GameVolume => {
                let Some(vol) = self.game_audio.game else {
                    return DrawerRowSpec {
                        accessory: RowAccessory::Badge(t("bigpicture.overlay.output_unavailable")),
                        ..DrawerRowSpec::plain(
                            "ov-no-game",
                            I::Volume2,
                            t("bigpicture.overlay.drawer.game_volume"),
                        )
                    };
                };
                DrawerRowSpec {
                    accessory: RowAccessory::VolumeBar {
                        percent: vol.percent.min(100),
                        muted: vol.muted,
                    },
                    ..DrawerRowSpec::plain(
                        "ov-game-vol",
                        if vol.muted { I::VolumeOff } else { I::Volume2 },
                        t("bigpicture.overlay.drawer.game_volume"),
                    )
                }
            }
            DrawerRow::SystemVolume => {
                let Some(vol) = self.game_audio.system else {
                    return DrawerRowSpec {
                        accessory: RowAccessory::Badge(t("bigpicture.overlay.output_unavailable")),
                        ..DrawerRowSpec::plain(
                            "ov-no-system",
                            I::Volume2,
                            t("bigpicture.overlay.drawer.system_volume"),
                        )
                    };
                };
                DrawerRowSpec {
                    accessory: RowAccessory::VolumeBar {
                        percent: vol.percent.min(100),
                        muted: vol.muted,
                    },
                    ..DrawerRowSpec::plain(
                        "ov-sys-vol",
                        if vol.muted { I::VolumeOff } else { I::Volume2 },
                        t("bigpicture.overlay.drawer.system_volume"),
                    )
                }
            }
            DrawerRow::OpenAudioOutputs => DrawerRowSpec::chevron(
                "ov-audio-outputs",
                I::Speaker,
                t("bigpicture.overlay.drawer.audio_outputs"),
                Some(self.device_label(false)),
            ),
            DrawerRow::OpenMicrophone => DrawerRowSpec::chevron(
                "ov-inputs",
                I::Mic,
                t("bigpicture.overlay.drawer.microphone"),
                Some(self.device_label(true)),
            ),
            DrawerRow::InputVolume => {
                let muted = self.game_audio.microphone.is_some_and(|vol| vol.muted);
                DrawerRowSpec {
                    accessory: self.game_audio.microphone.map_or_else(
                        || RowAccessory::Badge(t("bigpicture.overlay.output_unavailable")),
                        |vol| RowAccessory::VolumeBar {
                            percent: vol.percent.min(100),
                            muted,
                        },
                    ),
                    ..DrawerRowSpec::plain(
                        "ov-input-level",
                        if muted { I::MicOff } else { I::Mic },
                        t("bigpicture.overlay.drawer.input_volume"),
                    )
                }
            }
            DrawerRow::SelectDevice {
                input,
                id,
                name,
                active,
            } => DrawerRowSpec {
                accessory: RowAccessory::Check(*active),
                ..DrawerRowSpec::plain(
                    format!("ov-device-{input}-{id}"),
                    if *input { I::Mic } else { I::Speaker },
                    SharedString::from(name.clone()),
                )
            },
            DrawerRow::GlyphStyle => DrawerRowSpec::stepper(
                "ov-ctrl-glyphs",
                I::Gamepad2,
                label_only("bigpicture.quick.glyphs", "value"),
                glyph_style_label(app.controller.glyphs),
            ),
            DrawerRow::ConfirmButton => DrawerRowSpec::stepper(
                "ov-ctrl-confirm",
                I::CircleCheck,
                label_only("bigpicture.quick.confirm_button", "value"),
                confirm_button_label(app.controller.confirm_button),
            ),
            DrawerRow::HidePointer => DrawerRowSpec::toggle(
                "ov-ctrl-hide-ptr",
                I::EyeOff,
                label_only("bigpicture.quick.hide_pointer", "value"),
                app.controller.hide_pointer,
            ),
            DrawerRow::ControllerProfileInfo => self.controller_profile_row_spec(app),
            DrawerRow::DisconnectController { address, label } => DrawerRowSpec {
                danger: true,
                ..DrawerRowSpec::plain(
                    format!("ov-bt-{address}"),
                    I::Bluetooth,
                    t_args(
                        "bigpicture.quick.disconnect_controller",
                        &[("name", label.as_str())],
                    ),
                )
            },
            DrawerRow::AddNote => DrawerRowSpec {
                accent: true,
                ..DrawerRowSpec::plain(
                    "ov-add-note",
                    I::Plus,
                    t("bigpicture.overlay.drawer.new_note"),
                )
            },
            DrawerRow::TogglePhysicalKeyboard => DrawerRowSpec::toggle(
                "ov-phys-kb",
                I::Keyboard,
                t("bigpicture.overlay.drawer.physical_kb"),
                self.physical_keyboard,
            ),
            _ => self.system_row_spec(row, app, cx),
        }
    }

    fn system_row_spec(
        &self,
        row: &DrawerRow,
        app: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> DrawerRowSpec {
        use IconName as I;
        match row {
            DrawerRow::Brightness => DrawerRowSpec {
                accessory: self.brightness.map_or_else(
                    || RowAccessory::Badge(t("bigpicture.overlay.output_unavailable")),
                    |level| RowAccessory::VolumeBar {
                        percent: u32::from(level),
                        muted: false,
                    },
                ),
                ..DrawerRowSpec::plain(
                    "ov-sys-brightness",
                    I::Sun,
                    t("bigpicture.system.brightness"),
                )
            },
            DrawerRow::GamescopeIntegration => DrawerRowSpec::toggle(
                "ov-sys-gs-integration",
                I::Monitor,
                SharedString::from(format!(
                    "{} · {}",
                    t("bigpicture.overlay.drawer.gs_integration"),
                    t("bigpicture.display.applies_next_session")
                )),
                self.gamescope_integration,
            ),
            DrawerRow::PauseGameOnSleep => DrawerRowSpec::toggle(
                "ov-sys-pause-sleep",
                I::Moon,
                t("bigpicture.overlay.drawer.pause_on_sleep"),
                app.big_picture.pause_game_on_sleep,
            ),
            DrawerRow::OfflineMode => {
                let offline = irori_ui::backend(cx).working_offline();
                DrawerRowSpec::toggle(
                    "ov-sys-offline",
                    if offline { I::WifiOff } else { I::Wifi },
                    label_only("bigpicture.quick.offline_mode", "value"),
                    offline,
                )
            }
            DrawerRow::OverlaySide => DrawerRowSpec::stepper(
                "ov-sys-side",
                I::PanelLeft,
                t("bigpicture.overlay.drawer.side"),
                overlay_side_label(app.overlay.side),
            ),
            DrawerRow::OverlayTrigger => {
                let eff = app
                    .overlay
                    .effective_toggle_trigger(irori_core::platform::in_steam_game_mode());
                DrawerRowSpec::stepper(
                    "ov-sys-trigger",
                    I::Gamepad2,
                    t("bigpicture.overlay.drawer.trigger"),
                    overlay_trigger_label(eff),
                )
            }
            DrawerRow::DisplaySummary => self.display_summary_row_spec(cx),
            DrawerRow::SelectDisplayMode { mode, active, .. } => DrawerRowSpec {
                accessory: RowAccessory::Check(*active),
                ..DrawerRowSpec::plain(
                    SharedString::from(format!("ov-disp-mode-{}", mode.plain())),
                    I::Monitor,
                    SharedString::from(mode.plain()),
                )
            },
            DrawerRow::RevertDisplayMode => {
                let secs = self
                    .mode_confirm
                    .as_ref()
                    .map_or(0, |c| c.remaining_secs)
                    .to_string();
                DrawerRowSpec::plain(
                    "ov-disp-mode-revert",
                    I::RotateCcw,
                    irori_ui::i18n::t_args(
                        "bigpicture.display.mode_revert_countdown",
                        &[("seconds", &secs)],
                    ),
                )
            }
            DrawerRow::KeepDisplayMode => DrawerRowSpec {
                accent: true,
                ..DrawerRowSpec::plain(
                    "ov-disp-mode-keep",
                    I::Check,
                    t("bigpicture.display.mode_keep"),
                )
            },
            DrawerRow::OpenBigPicture => DrawerRowSpec::chevron(
                "ov-sys-open-bp",
                I::Maximize2,
                t("bigpicture.overlay.drawer.open_big_picture"),
                None,
            ),
            _ => DrawerRowSpec::plain("ov-other", I::Info, SharedString::default()),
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
        } else if !active_id.is_empty() {
            app.controller
                .game_profile(active_id)
                .map(|p| SharedString::from(p.name.clone()))
                .unwrap_or_else(|| t("bigpicture.perf.auto"))
        } else {
            app.controller
                .active_game_profile
                .as_deref()
                .and_then(|id| app.controller.game_profile(id))
                .map(|p| SharedString::from(p.name.clone()))
                .unwrap_or_else(|| t("bigpicture.perf.auto"))
        };
        DrawerRowSpec::stepper(
            "ov-ctrl-profile",
            IconName::SlidersHorizontal,
            t("bigpicture.overlay.drawer.controller_profile"),
            val,
        )
    }

    fn display_summary_row_spec(&self, cx: &App) -> DrawerRowSpec {
        #[cfg(target_os = "linux")]
        let output = cx
            .try_global::<super::DrawerGlobal>()
            .and_then(|g| g.open.as_ref())
            .map(|open| open.meta.metrics.bounds);
        #[cfg(not(target_os = "linux"))]
        let output = None;
        let summary = output
            .or_else(|| cx.primary_display().map(|d| d.visible_bounds()))
            .map(|bounds| {
                let sz = bounds.size;
                format!(
                    "{}x{} · {}",
                    f32::from(sz.width).round() as u32,
                    f32::from(sz.height).round() as u32,
                    cx.compositor_name()
                )
            })
            .unwrap_or_else(|| cx.compositor_name().to_owned());
        if irori_ui::backend(cx).hw.supports_display_mode_switch() {
            DrawerRowSpec::chevron(
                "ov-sys-display",
                IconName::Monitor,
                t("bigpicture.overlay.drawer.display"),
                Some(SharedString::from(summary)),
            )
        } else {
            DrawerRowSpec::badge(
                "ov-sys-display",
                IconName::Monitor,
                t("bigpicture.overlay.drawer.display"),
                SharedString::from(summary),
            )
        }
    }
}
