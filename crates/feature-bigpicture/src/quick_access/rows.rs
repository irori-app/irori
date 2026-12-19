//! Row metadata and two-column accessory specs for the Quick Access sidebar.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::{GlobalHudMode, HudPreset};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::media::active_media_player;
use super::{
    QuickRow, confirm_button_label, glyph_style_label, launch_splash_value_key, nav_sounds_label,
    startup_intro_value_key,
};
use crate::model::MenuItem;
use crate::view::BigPictureView;
use crate::view::perf_studio::{FrameGenMethod, active_frame_gen_method};
use crate::view::row_helpers::label_only;

/// Right-hand visual control rendered on a two-column Quick Access row.
pub(super) enum QuickAccessory {
    None,
    Chevron,
    Toggle(bool),
    Stepper(SharedString),
    DoorValue { value: SharedString, active: bool },
    VolumeBar(u32),
}

pub(super) struct RowSpec {
    pub(super) id: SharedString,
    pub(super) icon: IconName,
    pub(super) label: SharedString,
    pub(super) accessory: QuickAccessory,
    pub(super) danger: bool,
    pub(super) loading: bool,
}

fn spec(
    id: impl Into<SharedString>,
    icon: IconName,
    label: SharedString,
    accessory: QuickAccessory,
) -> RowSpec {
    RowSpec {
        id: id.into(),
        icon,
        label,
        accessory,
        danger: false,
        loading: false,
    }
}

fn nav(id: &'static str, icon: IconName, key: &'static str) -> RowSpec {
    spec(id, icon, t(key), QuickAccessory::Chevron)
}

fn door(
    id: &'static str,
    icon: IconName,
    key: &'static str,
    value: SharedString,
    active: bool,
) -> RowSpec {
    spec(
        id,
        icon,
        label_only(key, "value"),
        QuickAccessory::DoorValue { value, active },
    )
}

fn stepper(
    id: &'static str,
    icon: IconName,
    key: &'static str,
    ph: &'static str,
    val: SharedString,
) -> RowSpec {
    spec(id, icon, label_only(key, ph), QuickAccessory::Stepper(val))
}

fn stepper_val(id: &'static str, icon: IconName, key: &'static str, val: SharedString) -> RowSpec {
    stepper(id, icon, key, "value", val)
}

fn toggle(id: &'static str, icon: IconName, key: &'static str, on: bool) -> RowSpec {
    spec(
        id,
        icon,
        label_only(key, "value"),
        QuickAccessory::Toggle(on),
    )
}

fn danger_spec(id: String, icon: IconName, label: SharedString) -> RowSpec {
    RowSpec {
        danger: true,
        ..spec(id, icon, label, QuickAccessory::None)
    }
}

/// The rows on how Big Picture presents itself: its boot intro and the
/// splash while a game launches.
fn presentation_spec(row: &QuickRow, prefs: &BigPicturePrefs) -> RowSpec {
    if *row == QuickRow::AudioLaunchSplash {
        return stepper_val(
            "bp-qa-launch-splash",
            IconName::Image,
            "bigpicture.quick.launch_splash",
            t(launch_splash_value_key(prefs.launch_splash)),
        );
    }
    stepper_val(
        "bp-qa-startup-intro",
        IconName::Play,
        "bigpicture.quick.startup_intro",
        t(startup_intro_value_key(prefs.startup_intro)),
    )
}

impl BigPictureView {
    pub(super) fn quick_row_spec(&self, row: &QuickRow, cx: &App) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        let settings = &models(cx).settings.read(cx).app;
        let off = t("bigpicture.toggle.off");
        match row {
            QuickRow::NavHome => nav("bp-nav-home", I::House, "bigpicture.tab.home"),
            QuickRow::NavLibrary => nav("bp-nav-library", I::LibraryBig, "bigpicture.tab.library"),
            QuickRow::NavMods => nav("bp-nav-mods", I::Layers, "bigpicture.drawer.mods"),
            QuickRow::NavMediaActivity => nav(
                "bp-nav-media-activity",
                I::ChartColumn,
                "bigpicture.drawer.media_activity",
            ),
            QuickRow::OpenPower => nav("bp-nav-power", I::Power, "bigpicture.drawer.power"),
            QuickRow::Menu(item @ MenuItem::InterfaceSize(pct)) => spec(
                item.id(),
                item.icon(),
                label_only("bigpicture.menu.interface_size", "percent"),
                A::Stepper(
                    pct.map_or_else(|| t("bigpicture.scale.auto"), |v| format!("{v}%").into()),
                ),
            ),
            QuickRow::Menu(MenuItem::Themes) => nav(
                MenuItem::Themes.id(),
                MenuItem::Themes.icon(),
                "bigpicture.menu.themes",
            ),
            QuickRow::Menu(item) => RowSpec {
                loading: *item == MenuItem::SoundOutput && self.switching_output,
                ..spec(item.id(), item.icon(), self.menu_label(*item), A::None)
            },
            QuickRow::OfflineMode => {
                let offline = irori_ui::backend(cx).working_offline();
                toggle(
                    "bp-qa-offline",
                    if offline { I::WifiOff } else { I::Wifi },
                    "bigpicture.quick.offline_mode",
                    offline,
                )
            }
            QuickRow::OpenPerfHud => {
                let active = settings.hud.mode == GlobalHudMode::IroriProfile;
                let value = if active {
                    let preset = t(match settings.hud.mangohud.preset {
                        HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
                        HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
                        HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
                        HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
                        HudPreset::Custom | HudPreset::CustomHorizontal => {
                            "bigpicture.quick.hud_custom"
                        }
                    });
                    settings
                        .hud
                        .mangohud
                        .fps_limit
                        .map_or(preset.clone(), |fps| format!("{preset} · {fps} FPS").into())
                } else {
                    off
                };
                door(
                    "bp-qa-perf-hud",
                    I::Gauge,
                    "bigpicture.perf.card.hud",
                    value,
                    active,
                )
            }
            QuickRow::OpenPerfFrameGen => {
                let lsfg = &settings.game.lsfg;
                let method = active_frame_gen_method(lsfg, &settings.game.afmf);
                let value: SharedString = match method {
                    FrameGenMethod::Off => off,
                    FrameGenMethod::LsfgVk => format!("LSFG-VK {}x", lsfg.multiplier.max(2)).into(),
                    FrameGenMethod::Mako if lsfg.adaptive_mode => {
                        format!("MAKO {} FPS", lsfg.target_fps.max(60)).into()
                    }
                    FrameGenMethod::Mako => format!("MAKO {}x", lsfg.multiplier.max(2)).into(),
                    FrameGenMethod::Afmf => "AFMF".into(),
                    FrameGenMethod::SmoothMotion => "Smooth Motion".into(),
                };
                door(
                    "bp-qa-perf-fg",
                    I::Scaling,
                    "bigpicture.perf.card.framegen",
                    value,
                    method != FrameGenMethod::Off,
                )
            }
            QuickRow::OpenPerfPostFx => {
                let vk = &settings.game.vkbasalt;
                let value: SharedString = match (vk.enabled, vk.cas > 0, !vk.effects.is_empty()) {
                    (false, _, _) => off,
                    (true, true, true) => format!("CAS {}% · +{}", vk.cas, vk.effects.len()).into(),
                    (true, true, false) => format!("CAS {}%", vk.cas).into(),
                    (true, false, true) => format!("{} FX", vk.effects.len()).into(),
                    (true, false, false) => t("bigpicture.toggle.on"),
                };
                door(
                    "bp-qa-perf-postfx",
                    I::Palette,
                    "bigpicture.perf.card.postfx",
                    value,
                    vk.enabled,
                )
            }
            QuickRow::OpenPerfUpscaling => {
                let gs = &settings.game.gamescope;
                let value: SharedString = if !gs.is_enabled() {
                    "OptiScaler".into()
                } else if gs.enable_upscaling && !gs.upscale_method.is_empty() {
                    format!("Gamescope {}", gs.upscale_method.to_uppercase()).into()
                } else {
                    "Gamescope".into()
                };
                door(
                    "bp-qa-perf-upscaling",
                    I::Monitor,
                    "bigpicture.perf.card.upscaling",
                    value,
                    true,
                )
            }
            QuickRow::OpenPerfSystem => {
                let mut parts: Vec<String> = Vec::new();
                if cfg!(target_os = "linux") && settings.game.use_game_mode {
                    parts.push("GameMode".into());
                }
                if settings.big_picture.mute_background_game {
                    parts.push(t("bigpicture.perf.mute_short").to_string());
                }
                if settings.big_picture.background_fps_cap > 0 {
                    parts.push(format!("{} FPS", settings.big_picture.background_fps_cap));
                }
                let active = !parts.is_empty();
                let value = if active {
                    parts.join(" · ").into()
                } else {
                    t("bigpicture.perf.auto")
                };
                door(
                    "bp-qa-perf-system",
                    I::Flame,
                    "bigpicture.perf.card.system",
                    value,
                    active,
                )
            }
            QuickRow::RestartRunningGame(_) => spec(
                "bp-qa-restart-game",
                I::RotateCw,
                t("bigpicture.quick.save_and_restart"),
                A::None,
            ),
            QuickRow::MediaPlayPause => spec(
                "bp-qa-media-play",
                I::Play,
                t("bigpicture.media.play"),
                A::None,
            ),
            QuickRow::MediaVolume => {
                let pct = active_media_player(cx)
                    .and_then(|p| p.volume_percent)
                    .unwrap_or(100)
                    .min(100);
                spec(
                    "bp-qa-media-vol",
                    I::Volume2,
                    label_only("bigpicture.media.volume", "value"),
                    A::VolumeBar(pct),
                )
            }
            QuickRow::MediaSwitchPlayer => stepper(
                "bp-qa-media-player",
                I::Speaker,
                "bigpicture.media.player",
                "name",
                active_media_player(cx).map_or_else(SharedString::default, |p| p.identity.into()),
            ),
            QuickRow::LaunchYtmRs => nav("bp-qa-ytm-rs", I::Music, "bigpicture.media.launch_ytm"),
            QuickRow::AudioOutput => RowSpec {
                loading: self.switching_output,
                ..stepper(
                    "bp-qa-audio-output",
                    I::Volume2,
                    "bigpicture.menu.sound_output",
                    "output",
                    self.current_output_name(),
                )
            },
            QuickRow::AudioNavSounds => stepper(
                "bp-qa-audio-sounds",
                I::Music,
                "bigpicture.menu.sounds",
                "sounds",
                nav_sounds_label(settings.big_picture.sounds),
            ),
            QuickRow::AudioStartupIntro | QuickRow::AudioLaunchSplash => {
                presentation_spec(row, &settings.big_picture)
            }
            QuickRow::GlyphStyle => stepper_val(
                "bp-qa-glyphs",
                I::Gamepad2,
                "bigpicture.quick.glyphs",
                glyph_style_label(settings.controller.glyphs),
            ),
            QuickRow::ConfirmButton => stepper_val(
                "bp-qa-confirm-btn",
                I::CircleCheck,
                "bigpicture.quick.confirm_button",
                confirm_button_label(settings.controller.confirm_button),
            ),
            QuickRow::HidePointer => toggle(
                "bp-qa-hide-pointer",
                I::EyeOff,
                "bigpicture.quick.hide_pointer",
                settings.controller.hide_pointer,
            ),
            QuickRow::GameRemapEnabled => toggle(
                "bp-qa-game-remap",
                I::SlidersHorizontal,
                "bigpicture.quick.game_remap",
                settings.controller.game_remap_enabled,
            ),
            QuickRow::GameRemapProfile => {
                let val = settings
                    .controller
                    .active_game_profile
                    .as_deref()
                    .and_then(|id| {
                        settings
                            .controller
                            .game_profiles
                            .iter()
                            .find(|p| p.id == id)
                    })
                    .map(|p| SharedString::from(p.name.clone()))
                    .unwrap_or_else(|| t("bigpicture.quick.remap_default"));
                stepper_val(
                    "bp-qa-remap-profile",
                    I::Layers,
                    "bigpicture.quick.remap_profile",
                    val,
                )
            }
            QuickRow::DisconnectController(addr, name) => danger_spec(
                format!("bp-qa-bt-off-{addr}"),
                I::BluetoothOff,
                t_args(
                    "bigpicture.quick.disconnect_controller",
                    &[("name", name.as_str())],
                ),
            ),
            QuickRow::ResumeGame(id) => spec(
                format!("bp-qa-resume-{}", id.key()),
                I::Play,
                t_args(
                    "bigpicture.quick.resume_game",
                    &[("title", self.game_title_or_id(id).as_str())],
                ),
                A::Chevron,
            ),
            QuickRow::StopGame(id) => danger_spec(
                format!("bp-qa-stop-{}", id.key()),
                I::Square,
                t_args(
                    "bigpicture.quick.stop_game",
                    &[("title", self.game_title_or_id(id).as_str())],
                ),
            ),
            QuickRow::ToggleDownloads => {
                let dl = models(cx).downloads.read(cx);
                let paused = dl.queue.paused || dl.web.paused;
                spec(
                    "bp-qa-toggle-dl",
                    if paused { I::Play } else { I::CircleStop },
                    t(if paused {
                        "bigpicture.menu.resume_downloads"
                    } else {
                        "bigpicture.menu.pause_downloads"
                    }),
                    A::None,
                )
            }
            QuickRow::RefreshLibrary => spec(
                "bp-qa-refresh",
                I::RefreshCw,
                t("bigpicture.quick.refresh_library"),
                A::None,
            ),
        }
    }
}
