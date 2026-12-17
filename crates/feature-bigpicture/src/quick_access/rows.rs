//! Row metadata and two-column accessory specs for the Quick Access sidebar.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::big_picture_prefs::NavSounds;
use irori_core::controller_prefs::{ConfirmButton, GlyphStyle};
use irori_core::{GlobalHudMode, HudPreset};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::QuickRow;
use crate::model::MenuItem;
use crate::view::BigPictureView;
use crate::view::perf_studio::{FrameGenMethod, active_frame_gen_method};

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

/// Extract the localized label portion from a `"Label: {value}"` catalog entry
/// cleanly across all 19 locales (including CJK fullwidth colons).
fn label_only(key: &str, placeholder: &str) -> SharedString {
    let raw = t_args(key, &[(placeholder, "")]);
    let trimmed = raw
        .trim()
        .trim_end_matches([':', '：', '%'])
        .trim()
        .trim_end_matches([':', '：'])
        .trim();
    SharedString::from(trimmed.to_string())
}

impl BigPictureView {
    pub(super) fn quick_row_spec(&self, row: &QuickRow, cx: &App) -> RowSpec {
        let settings = &models(cx).settings.read(cx).app;
        let off_label = t("bigpicture.toggle.off");
        let simple = |id: &str, icon, label, accessory| RowSpec {
            id: SharedString::from(id.to_string()),
            icon,
            label,
            accessory,
            danger: false,
            loading: false,
        };
        match row {
            QuickRow::NavHome => simple(
                "bp-nav-home",
                IconName::House,
                t("bigpicture.tab.home"),
                QuickAccessory::Chevron,
            ),
            QuickRow::NavLibrary => simple(
                "bp-nav-library",
                IconName::LibraryBig,
                t("bigpicture.tab.library"),
                QuickAccessory::Chevron,
            ),
            QuickRow::NavMods => simple(
                "bp-nav-mods",
                IconName::Layers,
                t("bigpicture.drawer.mods"),
                QuickAccessory::Chevron,
            ),
            QuickRow::NavMediaActivity => simple(
                "bp-nav-media-activity",
                IconName::ChartColumn,
                t("bigpicture.drawer.media_activity"),
                QuickAccessory::Chevron,
            ),
            QuickRow::OpenPower => simple(
                "bp-nav-power",
                IconName::Power,
                t("bigpicture.drawer.power"),
                QuickAccessory::Chevron,
            ),
            QuickRow::Menu(MenuItem::InterfaceSize(pct)) => simple(
                MenuItem::InterfaceSize(*pct).id(),
                MenuItem::InterfaceSize(*pct).icon(),
                label_only("bigpicture.menu.interface_size", "percent"),
                QuickAccessory::Stepper(match pct {
                    Some(v) => SharedString::from(format!("{v}%")),
                    None => t("bigpicture.scale.auto"),
                }),
            ),
            QuickRow::Menu(MenuItem::Themes) => simple(
                MenuItem::Themes.id(),
                MenuItem::Themes.icon(),
                t("bigpicture.menu.themes"),
                QuickAccessory::Chevron,
            ),
            QuickRow::Menu(item) => RowSpec {
                id: item.id().into(),
                icon: item.icon(),
                label: self.menu_label(*item),
                accessory: QuickAccessory::None,
                danger: false,
                loading: *item == MenuItem::SoundOutput && self.switching_output,
            },
            QuickRow::OfflineMode => {
                let offline = irori_ui::backend(cx).working_offline();
                simple(
                    "bp-qa-offline",
                    if offline {
                        IconName::WifiOff
                    } else {
                        IconName::Wifi
                    },
                    label_only("bigpicture.quick.offline_mode", "value"),
                    QuickAccessory::Toggle(offline),
                )
            }
            QuickRow::OpenPerfHud => {
                let active = settings.hud.mode == GlobalHudMode::IroriProfile;
                let value = if active {
                    let preset = match settings.hud.mangohud.preset {
                        HudPreset::MinimalFps => t("bigpicture.quick.hud_minimal"),
                        HudPreset::HorizontalCompact => t("bigpicture.quick.hud_compact"),
                        HudPreset::BalancedGaming => t("bigpicture.quick.hud_balanced"),
                        HudPreset::FullDiagnostics => t("bigpicture.quick.hud_full"),
                        HudPreset::Custom | HudPreset::CustomHorizontal => {
                            t("bigpicture.quick.hud_custom")
                        }
                    };
                    match settings.hud.mangohud.fps_limit {
                        Some(fps) => SharedString::from(format!("{preset} · {fps} FPS")),
                        None => preset,
                    }
                } else {
                    off_label
                };
                simple(
                    "bp-qa-perf-hud",
                    IconName::Gauge,
                    label_only("bigpicture.perf.card.hud", "value"),
                    QuickAccessory::DoorValue { value, active },
                )
            }
            QuickRow::OpenPerfFrameGen => {
                let method = active_frame_gen_method(&settings.game.lsfg, &settings.game.afmf);
                let active = method != FrameGenMethod::Off;
                let value: SharedString = match method {
                    FrameGenMethod::Off => off_label,
                    FrameGenMethod::LsfgVk => {
                        format!("LSFG-VK {}x", settings.game.lsfg.multiplier.max(2)).into()
                    }
                    FrameGenMethod::Mako => {
                        if settings.game.lsfg.adaptive_mode {
                            format!("MAKO {} FPS", settings.game.lsfg.target_fps.max(60)).into()
                        } else {
                            format!("MAKO {}x", settings.game.lsfg.multiplier.max(2)).into()
                        }
                    }
                    FrameGenMethod::Afmf => "AFMF".into(),
                    FrameGenMethod::SmoothMotion => "Smooth Motion".into(),
                };
                simple(
                    "bp-qa-perf-fg",
                    IconName::Scaling,
                    label_only("bigpicture.perf.card.framegen", "value"),
                    QuickAccessory::DoorValue { value, active },
                )
            }
            QuickRow::OpenPerfPostFx => {
                let vk = &settings.game.vkbasalt;
                let active = vk.enabled;
                let value: SharedString = if !vk.enabled {
                    off_label
                } else if !vk.effects.is_empty() && vk.cas > 0 {
                    format!("CAS {}% · +{}", vk.cas, vk.effects.len()).into()
                } else if vk.cas > 0 {
                    format!("CAS {}%", vk.cas).into()
                } else if !vk.effects.is_empty() {
                    format!("{} FX", vk.effects.len()).into()
                } else {
                    t("bigpicture.toggle.on")
                };
                simple(
                    "bp-qa-perf-postfx",
                    IconName::Palette,
                    label_only("bigpicture.perf.card.postfx", "value"),
                    QuickAccessory::DoorValue { value, active },
                )
            }
            QuickRow::OpenPerfUpscaling => {
                let gs = &settings.game.gamescope;
                let (value, active): (SharedString, bool) = if gs.is_enabled() {
                    let label = if gs.enable_upscaling && !gs.upscale_method.is_empty() {
                        format!("Gamescope {}", gs.upscale_method.to_uppercase()).into()
                    } else {
                        "Gamescope".into()
                    };
                    (label, true)
                } else {
                    ("OptiScaler".into(), true)
                };
                simple(
                    "bp-qa-perf-upscaling",
                    IconName::Monitor,
                    label_only("bigpicture.perf.card.upscaling", "value"),
                    QuickAccessory::DoorValue { value, active },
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
                let value: SharedString = if parts.is_empty() {
                    t("bigpicture.perf.auto")
                } else {
                    parts.join(" · ").into()
                };
                simple(
                    "bp-qa-perf-system",
                    IconName::Flame,
                    label_only("bigpicture.perf.card.system", "value"),
                    QuickAccessory::DoorValue { value, active },
                )
            }
            QuickRow::RestartRunningGame(_) => simple(
                "bp-qa-restart-game",
                IconName::RotateCw,
                t("bigpicture.quick.save_and_restart"),
                QuickAccessory::None,
            ),
            QuickRow::MediaPlayPause => simple(
                "bp-qa-media-play",
                IconName::Play,
                t("bigpicture.media.play"),
                QuickAccessory::None,
            ),
            QuickRow::MediaVolume => {
                let pct = models(cx)
                    .now_playing
                    .read(cx)
                    .state
                    .active_player()
                    .and_then(|p| p.volume_percent)
                    .unwrap_or(100)
                    .min(100);
                simple(
                    "bp-qa-media-vol",
                    IconName::Volume2,
                    label_only("bigpicture.media.volume", "value"),
                    QuickAccessory::VolumeBar(pct),
                )
            }
            QuickRow::MediaSwitchPlayer => {
                let name = models(cx)
                    .now_playing
                    .read(cx)
                    .state
                    .active_player()
                    .map(|p| p.identity.clone())
                    .unwrap_or_default();
                simple(
                    "bp-qa-media-player",
                    IconName::Speaker,
                    label_only("bigpicture.media.player", "name"),
                    QuickAccessory::Stepper(SharedString::from(name)),
                )
            }
            QuickRow::LaunchYtmRs => simple(
                "bp-qa-ytm-rs",
                IconName::Music,
                t("bigpicture.media.launch_ytm"),
                QuickAccessory::Chevron,
            ),
            QuickRow::AudioOutput => RowSpec {
                id: "bp-qa-audio-output".into(),
                icon: IconName::Volume2,
                label: label_only("bigpicture.menu.sound_output", "output"),
                accessory: QuickAccessory::Stepper(self.current_output_name()),
                danger: false,
                loading: self.switching_output,
            },
            QuickRow::AudioNavSounds => {
                let sound_val = t(match settings.big_picture.sounds {
                    NavSounds::Off => "bigpicture.sounds.off",
                    NavSounds::Soft => "bigpicture.sounds.soft",
                    NavSounds::Classic => "bigpicture.sounds.classic",
                });
                simple(
                    "bp-qa-audio-sounds",
                    IconName::Music,
                    label_only("bigpicture.menu.sounds", "sounds"),
                    QuickAccessory::Stepper(sound_val),
                )
            }
            QuickRow::AudioStartupIntro => {
                let val = t(super::startup_intro_value_key(
                    settings.big_picture.startup_intro,
                ));
                simple(
                    "bp-qa-startup-intro",
                    IconName::Play,
                    label_only("bigpicture.quick.startup_intro", "value"),
                    QuickAccessory::Stepper(val),
                )
            }
            QuickRow::GlyphStyle => {
                let val = match settings.controller.glyphs {
                    GlyphStyle::Auto => t("bigpicture.quick.glyph_auto"),
                    GlyphStyle::Xbox => SharedString::from("Xbox"),
                    GlyphStyle::PlayStation => SharedString::from("PlayStation"),
                    GlyphStyle::Nintendo => SharedString::from("Nintendo"),
                };
                simple(
                    "bp-qa-glyphs",
                    IconName::Gamepad2,
                    label_only("bigpicture.quick.glyphs", "value"),
                    QuickAccessory::Stepper(val),
                )
            }
            QuickRow::ConfirmButton => {
                let val = match settings.controller.confirm_button {
                    ConfirmButton::Auto => t("bigpicture.perf.auto"),
                    ConfirmButton::South => t("bigpicture.quick.confirm_south"),
                    ConfirmButton::East => t("bigpicture.quick.confirm_east"),
                };
                simple(
                    "bp-qa-confirm-btn",
                    IconName::CircleCheck,
                    label_only("bigpicture.quick.confirm_button", "value"),
                    QuickAccessory::Stepper(val),
                )
            }
            QuickRow::HidePointer => simple(
                "bp-qa-hide-pointer",
                IconName::EyeOff,
                label_only("bigpicture.quick.hide_pointer", "value"),
                QuickAccessory::Toggle(settings.controller.hide_pointer),
            ),
            QuickRow::GameRemapEnabled => simple(
                "bp-qa-game-remap",
                IconName::SlidersHorizontal,
                label_only("bigpicture.quick.game_remap", "value"),
                QuickAccessory::Toggle(settings.controller.game_remap_enabled),
            ),
            QuickRow::GameRemapProfile => {
                let active_id = settings.controller.active_game_profile.as_deref();
                let val = active_id
                    .and_then(|id| {
                        settings
                            .controller
                            .game_profiles
                            .iter()
                            .find(|p| p.id == id)
                            .map(|p| SharedString::from(p.name.clone()))
                    })
                    .unwrap_or_else(|| t("bigpicture.quick.remap_default"));
                simple(
                    "bp-qa-remap-profile",
                    IconName::Layers,
                    label_only("bigpicture.quick.remap_profile", "value"),
                    QuickAccessory::Stepper(val),
                )
            }
            QuickRow::DisconnectController(addr, name) => RowSpec {
                id: SharedString::from(format!("bp-qa-bt-off-{addr}")),
                icon: IconName::BluetoothOff,
                label: t_args(
                    "bigpicture.quick.disconnect_controller",
                    &[("name", name.as_str())],
                ),
                accessory: QuickAccessory::None,
                danger: true,
                loading: false,
            },
            QuickRow::ResumeGame(id) => {
                let title = self
                    .find_game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| id.app_name.to_string());
                simple(
                    &format!("bp-qa-resume-{}", id.key()),
                    IconName::Play,
                    t_args("bigpicture.quick.resume_game", &[("title", title.as_str())]),
                    QuickAccessory::Chevron,
                )
            }
            QuickRow::StopGame(id) => {
                let title = self
                    .find_game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| id.app_name.to_string());
                RowSpec {
                    id: SharedString::from(format!("bp-qa-stop-{}", id.key())),
                    icon: IconName::Square,
                    label: t_args("bigpicture.quick.stop_game", &[("title", title.as_str())]),
                    accessory: QuickAccessory::None,
                    danger: true,
                    loading: false,
                }
            }
            QuickRow::ToggleDownloads => {
                let paused = {
                    let dl = models(cx).downloads.read(cx);
                    dl.queue.paused || dl.web.paused
                };
                simple(
                    "bp-qa-toggle-dl",
                    if paused {
                        IconName::Play
                    } else {
                        IconName::CircleStop
                    },
                    t(if paused {
                        "bigpicture.menu.resume_downloads"
                    } else {
                        "bigpicture.menu.pause_downloads"
                    }),
                    QuickAccessory::None,
                )
            }
            QuickRow::RefreshLibrary => simple(
                "bp-qa-refresh",
                IconName::RefreshCw,
                t("bigpicture.quick.refresh_library"),
                QuickAccessory::None,
            ),
        }
    }
}
