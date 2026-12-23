//! Performance and system/window row specs for the Quick Access sidebar.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GlobalHudMode, HudPreset};
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::hooks::BpHostSnapshot;
use irori_ui_bigpicture::types::{FrameGenMethod, active_frame_gen_method, game_title_or_id};

use super::super::{QuickAccessDrawer, QuickRow};
use super::{DotTone, QuickAccessory, RowSpec, danger_spec, door, spec};

impl QuickAccessDrawer {
    pub(super) fn perf_quick_row_spec(
        row: &QuickRow,
        settings: &irori_core::AppSettings,
        off: SharedString,
    ) -> RowSpec {
        use IconName as I;
        match row {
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
            _ => unreachable!("only performance rows dispatch here"),
        }
    }

    pub(super) fn system_quick_row_spec(
        &self,
        snap: &BpHostSnapshot,
        row: &QuickRow,
        settings: &irori_core::AppSettings,
        cx: &App,
    ) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        match row {
            QuickRow::ResumeGame(id) => spec(
                format!("bp-qa-resume-{}", id.key()),
                I::Play,
                t_args(
                    "bigpicture.quick.resume_game",
                    &[("title", game_title_or_id(id, cx).as_str())],
                ),
                A::Chevron,
            ),
            QuickRow::StopGame(id) => danger_spec(
                format!("bp-qa-stop-{}", id.key()),
                I::Square,
                t_args(
                    "bigpicture.quick.stop_game",
                    &[("title", game_title_or_id(id, cx).as_str())],
                ),
            ),
            QuickRow::OpenWindowRow(win) => {
                let label = if !win.title.is_empty() {
                    SharedString::from(win.title.clone())
                } else {
                    SharedString::from(win.app.clone())
                };
                spec(
                    format!("bp-qa-win-{}", win.id.element_key()),
                    I::AppWindow,
                    label,
                    A::Chevron,
                )
            }
            QuickRow::OpenGameOsk => spec(
                "bp-qa-game-osk",
                I::Keyboard,
                t("bigpicture.quick.keyboard"),
                A::Chevron,
            ),
            QuickRow::SaveClip => spec(
                "bp-qa-save-clip",
                I::Clapperboard,
                t("bigpicture.quick.save_clip"),
                A::None,
            ),
            QuickRow::MarkMoment => spec(
                "bp-qa-mark-moment",
                I::Bookmark,
                t("bigpicture.quick.mark_moment"),
                A::None,
            ),
            QuickRow::UnlockKeyring => RowSpec {
                loading: snap.system_hub.unlocking_keyring,
                ..spec(
                    "bp-qa-unlock-keyring",
                    I::KeyRound,
                    t("bigpicture.system.saved_logins"),
                    A::DoorValue {
                        value: t("bigpicture.system.keyring_locked_desc"),
                        tone: DotTone::Warn,
                        action_label: Some(t("bigpicture.system.unlock")),
                    },
                )
            },
            QuickRow::Brightness => spec(
                "bp-qa-brightness",
                I::Sun,
                t("bigpicture.system.brightness"),
                A::VolumeBar(u32::from(snap.system_hub.brightness_pct.unwrap_or(100))),
            ),
            QuickRow::OpenWifi => {
                let wifi = &snap.system_hub.wifi;
                let (value, active) = if !wifi.available {
                    (t("bigpicture.wifi.unavailable_short"), false)
                } else if !wifi.enabled {
                    (t("bigpicture.toggle.off"), false)
                } else if let Some(ssid) = &wifi.active_ssid {
                    (SharedString::from(ssid.clone()), true)
                } else if wifi.redacted_ssids {
                    (t("bigpicture.wifi.connected"), true)
                } else {
                    (t("bigpicture.wifi.not_connected"), false)
                };
                spec(
                    "bp-qa-wifi",
                    if wifi.enabled { I::Wifi } else { I::WifiOff },
                    t("bigpicture.wifi.title"),
                    A::DoorValue {
                        value,
                        tone: DotTone::from_active(active),
                        action_label: None,
                    },
                )
            }
            QuickRow::OpenBluetooth => {
                let bt = &snap.system_hub.bluetooth;
                let connected = bt.devices.iter().filter(|d| d.connected).count();
                let (value, active) = if snap.system_hub.bluetooth_loaded && !bt.available {
                    (t("bigpicture.bluetooth.unavailable_short"), false)
                } else if snap.system_hub.bluetooth_loaded && !bt.powered {
                    (t("bigpicture.toggle.off"), false)
                } else if connected == 0 {
                    (t("bigpicture.bluetooth.none_connected"), false)
                } else if connected == 1 {
                    let name = bt
                        .devices
                        .iter()
                        .find(|d| d.connected)
                        .map(|d| SharedString::from(d.name.clone()))
                        .unwrap_or_else(|| t("bigpicture.bluetooth.connected"));
                    (name, true)
                } else {
                    (
                        t_args(
                            "bigpicture.bluetooth.connected_count",
                            &[("count", &connected.to_string())],
                        ),
                        true,
                    )
                };
                spec(
                    "bp-qa-bluetooth",
                    if !snap.system_hub.bluetooth_loaded || bt.powered {
                        I::Bluetooth
                    } else {
                        I::BluetoothOff
                    },
                    t("bigpicture.bluetooth.title"),
                    A::DoorValue {
                        value,
                        tone: DotTone::from_active(active),
                        action_label: None,
                    },
                )
            }
            QuickRow::OpenDisplay => {
                let pref = settings.big_picture.preferred_display.as_deref();
                let gpui_displays = cx.displays();
                let (value, active) = match pref {
                    Some(p) => {
                        let label = snap
                            .system_hub
                            .displays
                            .iter()
                            .enumerate()
                            .find(|(idx, d)| {
                                d.connector.eq_ignore_ascii_case(p)
                                    || d.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(p))
                                    || gpui_displays
                                        .get(*idx)
                                        .and_then(|gd| gd.uuid().ok())
                                        .is_some_and(|u| u.to_string().eq_ignore_ascii_case(p))
                                    || format!("index:{idx}").eq_ignore_ascii_case(p)
                            })
                            .map(|(_, d)| {
                                let name = d.label();
                                if name.is_empty() { p.to_string() } else { name }
                            })
                            .unwrap_or_else(|| p.to_string());
                        (SharedString::from(label), true)
                    }
                    None => (t("bigpicture.display.auto"), false),
                };
                spec(
                    "bp-qa-display",
                    I::Monitor,
                    t("bigpicture.display.title"),
                    A::DoorValue {
                        value,
                        tone: DotTone::from_active(active),
                        action_label: None,
                    },
                )
            }
            _ => unreachable!("only system/window rows dispatch here"),
        }
    }
}
