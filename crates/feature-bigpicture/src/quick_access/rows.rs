//! Row metadata and two-column accessory specs for the Quick Access sidebar.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::{GlobalHudMode, HudPreset};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::media::{BpMediaSource, active_bp_media, active_bp_media_volume};
use super::{
    QuickRow, confirm_button_label, glyph_style_label, launch_splash_value_key, nav_sounds_label,
    startup_intro_value_key,
};
use crate::model::MenuItem;
use crate::view::BigPictureView;
use crate::view::perf_studio::{FrameGenMethod, active_frame_gen_method};
use crate::view::row_helpers::label_only;

/// Semantic tone for a two-line door row's status dot (only two colored
/// meanings: primary for active, amber/yellow for locked logins).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DotTone {
    Muted,
    Active,
    Warn,
}

impl DotTone {
    fn from_active(active: bool) -> Self {
        if active { Self::Active } else { Self::Muted }
    }
}

/// Right-hand visual control rendered on a two-column Quick Access row.
pub(super) enum QuickAccessory {
    None,
    Chevron,
    Toggle(bool),
    Stepper(SharedString),
    DoorValue {
        value: SharedString,
        tone: DotTone,
        action_label: Option<SharedString>,
    },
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
        QuickAccessory::DoorValue {
            value,
            tone: DotTone::from_active(active),
            action_label: None,
        },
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
    if *row == QuickRow::LaunchSplash {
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

fn ambient_row_spec(
    row: &QuickRow,
    settings: &irori_core::settings::AppSettings,
    off: SharedString,
    cx: &App,
) -> Option<RowSpec> {
    use IconName as I;
    use QuickAccessory as A;
    Some(match row {
        QuickRow::AmbientScope => {
            use irori_core::settings::AmbientMediaScope as S;
            let v = t(match settings.ambient_media.scope {
                S::Off => "bigpicture.media.scope.off",
                S::BigPictureOnly => "bigpicture.media.scope.big_picture",
                S::DesktopOnly => "bigpicture.media.scope.desktop",
                S::Both => "bigpicture.media.scope.both",
            });
            spec(
                "bp-qa-amb-scope",
                I::Music,
                t("bigpicture.media.title"),
                A::Stepper(v),
            )
        }
        QuickRow::AmbientPreviews => spec(
            "bp-qa-amb-previews",
            I::Video,
            t("bigpicture.media.game_previews"),
            A::Toggle(settings.ambient_media.game_previews),
        ),
        QuickRow::AmbientDelay => {
            let ms = settings.ambient_media.preview_delay_ms;
            let v = if ms.is_multiple_of(1000) {
                format!("{}s", ms / 1000)
            } else {
                format!("{:.1}s", ms as f32 / 1000.0)
            };
            spec(
                "bp-qa-amb-delay",
                I::Clock,
                t("bigpicture.media.start_after"),
                A::Stepper(v.into()),
            )
        }
        QuickRow::AmbientStoreTrailers => spec(
            "bp-qa-amb-trailers",
            I::Globe,
            t("bigpicture.media.store_trailers"),
            A::Toggle(settings.ambient_media.store_trailer_fallback),
        ),
        QuickRow::AmbientPreviewVolume => spec(
            "bp-qa-amb-pvol",
            I::Volume2,
            t("bigpicture.media.preview_volume"),
            A::Stepper(format!("{}%", settings.ambient_media.preview_volume).into()),
        ),
        QuickRow::AmbientMusicVolume => spec(
            "bp-qa-amb-mvol",
            I::Volume2,
            t("bigpicture.media.music_volume"),
            A::Stepper(format!("{}%", settings.ambient_media.music_volume).into()),
        ),
        QuickRow::AmbientCollectionMusic(cat, _) => {
            let look = models(cx).library.read(cx).user.category_look(cat);
            let cur = look
                .music
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let val = cur
                .map(|p| irori_ui::ambient_media::display_name(std::path::Path::new(p)))
                .unwrap_or(off);
            spec(
                "bp-qa-amb-col",
                I::Music,
                t("bigpicture.media.collection_music"),
                A::DoorValue {
                    value: val,
                    tone: DotTone::from_active(cur.is_some()),
                    action_label: None,
                },
            )
        }
        QuickRow::AmbientLibraryMusic => {
            let cur = settings.ambient_media.global_music_path();
            let val = cur
                .map(|p| irori_ui::ambient_media::display_name(std::path::Path::new(p)))
                .unwrap_or(off);
            spec(
                "bp-qa-amb-lib",
                I::Music,
                t("bigpicture.media.library_music"),
                A::DoorValue {
                    value: val,
                    tone: DotTone::from_active(cur.is_some()),
                    action_label: None,
                },
            )
        }
        _ => return None,
    })
}

impl BigPictureView {
    fn quick_remap_profile_value(
        &self,
        ctrl: &irori_core::controller_prefs::ControllerPrefs,
        cx: &App,
    ) -> SharedString {
        let global_name = if ctrl.game_remap_enabled {
            crate::view::picker::controller_profile_display_name(
                ctrl,
                ctrl.active_game_profile_id(),
            )
        } else {
            t("bigpicture.toggle.off")
        };
        if let Some(game_id) = self.page.as_ref().map(|p| &p.id) {
            let gs = self.effective_game_settings(game_id, cx);
            let raw = gs.controller_profile.trim();
            if raw.is_empty() {
                t_args(
                    "bigpicture.quick.remap_scope_global",
                    &[("profile", global_name.as_ref())],
                )
            } else {
                let game_name = crate::view::picker::controller_profile_display_name(ctrl, raw);
                t_args(
                    "bigpicture.quick.remap_scope_game",
                    &[("profile", game_name.as_ref())],
                )
            }
        } else {
            global_name
        }
    }

    fn dsu_quick_row_spec(
        &self,
        row: &QuickRow,
        settings: &irori_core::AppSettings,
        cx: &App,
    ) -> RowSpec {
        match row {
            QuickRow::VirtualXboxPad => toggle(
                "bp-qa-virtual-xbox-pad",
                IconName::Gamepad2,
                "bigpicture.quick.virtual_xbox_pad",
                settings.controller.virtual_xbox_pad,
            ),
            QuickRow::DsuServer => {
                let st = irori_ui::backend(cx).dsu_status();
                let label = if st.running {
                    t_args(
                        "bigpicture.quick.dsu_server_active",
                        &[
                            ("port", &st.port.to_string()),
                            ("slots", &st.imu_slots.to_string()),
                        ],
                    )
                } else {
                    t("bigpicture.quick.dsu_server")
                };
                spec(
                    "bp-qa-dsu-server",
                    IconName::Gamepad2,
                    label,
                    QuickAccessory::Toggle(settings.controller.dsu_server_enabled),
                )
            }
            _ => spec(
                "bp-qa-dsu-configure",
                IconName::SlidersHorizontal,
                t("bigpicture.quick.dsu_configure_emulators"),
                QuickAccessory::None,
            ),
        }
    }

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
                let pct = active_bp_media_volume(cx);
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
                match active_bp_media(cx) {
                    Some(BpMediaSource::External(p)) => p.identity.into(),
                    Some(BpMediaSource::Ambient(_)) => SharedString::new_static("Irori"),
                    None => SharedString::default(),
                },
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
            QuickRow::AudioStartupIntro | QuickRow::LaunchSplash => {
                presentation_spec(row, &settings.big_picture)
            }
            QuickRow::AmbientScope
            | QuickRow::AmbientPreviews
            | QuickRow::AmbientDelay
            | QuickRow::AmbientStoreTrailers
            | QuickRow::AmbientPreviewVolume
            | QuickRow::AmbientMusicVolume
            | QuickRow::AmbientCollectionMusic(_, _)
            | QuickRow::AmbientLibraryMusic => {
                if let Some(s) = ambient_row_spec(row, settings, off, cx) {
                    return s;
                }
                unreachable!()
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
            QuickRow::GameRemapProfile => stepper_val(
                "bp-qa-remap-profile",
                I::Layers,
                "bigpicture.quick.remap_profile",
                self.quick_remap_profile_value(&settings.controller, cx),
            ),
            QuickRow::VirtualXboxPad | QuickRow::DsuServer | QuickRow::ConfigureDsuEmulators => {
                self.dsu_quick_row_spec(row, settings, cx)
            }
            QuickRow::DisconnectController(addr, name) => danger_spec(
                format!("bp-qa-bt-off-{addr}"),
                I::BluetoothOff,
                t_args(
                    "bigpicture.quick.disconnect_controller",
                    &[("name", name.as_str())],
                ),
            ),
            QuickRow::ResumeGame(_)
            | QuickRow::StopGame(_)
            | QuickRow::OpenWindowRow(_)
            | QuickRow::OpenGameOsk
            | QuickRow::SaveClip
            | QuickRow::MarkMoment
            | QuickRow::UnlockKeyring
            | QuickRow::Brightness
            | QuickRow::OpenWifi
            | QuickRow::OpenBluetooth
            | QuickRow::OpenDisplay => self.system_quick_row_spec(row, settings, cx),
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

    fn system_quick_row_spec(
        &self,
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
                loading: self.system_hub.unlocking_keyring,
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
                A::VolumeBar(u32::from(self.system_hub.brightness.unwrap_or(100))),
            ),
            QuickRow::OpenWifi => {
                let wifi = &self.system_hub.wifi;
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
                let bt = &self.system_hub.bluetooth;
                let connected = bt.devices.iter().filter(|d| d.connected).count();
                let (value, active) = if self.system_hub.bluetooth_loaded && !bt.available {
                    (t("bigpicture.bluetooth.unavailable_short"), false)
                } else if self.system_hub.bluetooth_loaded && !bt.powered {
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
                    if !self.system_hub.bluetooth_loaded || bt.powered {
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
                        let label = self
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
