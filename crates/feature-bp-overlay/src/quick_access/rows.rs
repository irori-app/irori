//! Row metadata and two-column accessory specs for the Quick Access sidebar.

mod system;

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::GameId;
use irori_settings_schema::big_picture_prefs::BigPicturePrefs;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{
    QuickAccessDrawer, QuickRow, confirm_button_label, glyph_style_label, launch_splash_value_key,
    nav_sounds_label, startup_intro_value_key,
};
use irori_ui_bigpicture::hooks::BpHostSnapshot;
use irori_ui_bigpicture::media::{BpMediaSource, active_bp_media, active_bp_media_volume};
use irori_ui_bigpicture::model::MenuItem;
use irori_ui_bigpicture::row_helpers::label_only;
use irori_ui_bigpicture::types::controller_profile_display_name;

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
    Download {
        game: Option<irori_core::GameId>,
        action: SharedString,
        percent: Option<u32>,
    },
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
    settings: &irori_settings_schema::settings::AppSettings,
    off: SharedString,
    cx: &App,
) -> Option<RowSpec> {
    use IconName as I;
    use QuickAccessory as A;
    Some(match row {
        QuickRow::AmbientScope => {
            use irori_settings_schema::settings::AmbientMediaScope as S;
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
            A::VolumeBar(settings.ambient_media.preview_volume),
        ),
        QuickRow::AmbientMusicVolume => spec(
            "bp-qa-amb-mvol",
            I::Volume2,
            t("bigpicture.media.music_volume"),
            A::VolumeBar(settings.ambient_media.music_volume),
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

impl QuickAccessDrawer {
    fn quick_remap_profile_value(
        &self,
        snap: &BpHostSnapshot,
        ctrl: &irori_settings_schema::controller_prefs::ControllerPrefs,
    ) -> SharedString {
        let global_name = if ctrl.game_remap_enabled {
            controller_profile_display_name(ctrl, ctrl.active_game_profile_id())
        } else {
            t("bigpicture.toggle.off")
        };
        if let Some(gs) = snap.page_game_settings.as_ref() {
            let raw = gs.controller_profile.trim();
            if raw.is_empty() {
                t_args(
                    "bigpicture.quick.remap_scope_global",
                    &[("profile", global_name.as_ref())],
                )
            } else {
                let game_name = controller_profile_display_name(ctrl, raw);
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
        settings: &irori_settings_schema::AppSettings,
        cx: &App,
    ) -> RowSpec {
        match row {
            QuickRow::VirtualXboxPad => toggle(
                "bp-qa-virtual-xbox-pad",
                IconName::Gamepad2,
                "bigpicture.quick.virtual_xbox_pad",
                settings.controller.virtual_xbox_pad,
            ),
            QuickRow::SteamControllerMode => {
                #[cfg(feature = "steam-controller")]
                let mode_val = {
                    use irori_services_media_tuning::MediaTuningServiceExt as _;
                    let st = irori_ui::backend(cx).steam_controller_status();
                    if st.mode == irori_steam_controller::ControllerMode::InGame {
                        t("bigpicture.quick.steam_controller_game")
                    } else {
                        t("bigpicture.quick.steam_controller_desktop")
                    }
                };
                #[cfg(not(feature = "steam-controller"))]
                let mode_val = t("bigpicture.quick.steam_controller_desktop");
                stepper_val(
                    "bp-qa-steam-controller-mode",
                    IconName::Gamepad2,
                    "bigpicture.quick.steam_controller_mode",
                    mode_val,
                )
            }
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

    pub(super) fn insert_concurrent_download_rows(rows: &mut Vec<QuickRow>, cx: &App) {
        let running_store: Vec<GameId> = models(cx)
            .downloads
            .read(cx)
            .queue
            .running()
            .take(3)
            .map(|i| i.id.clone())
            .collect();
        if running_store.len() >= 2
            && let Some(pos) = rows.iter().position(|r| *r == QuickRow::ToggleDownloads)
        {
            for (offset, id) in running_store.into_iter().enumerate() {
                rows.insert(pos + offset, QuickRow::DownloadItem(id));
            }
        }
    }

    pub(super) fn toggle_download_item(id: GameId, cx: &App) {
        let is_running = models(cx)
            .downloads
            .read(cx)
            .queue
            .active
            .iter()
            .any(|i| i.id == id && i.state == irori_services::DownloadState::Running);
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            if is_running {
                b.pause_download(&id);
            } else {
                b.resume_download(&id);
            }
        })
        .detach();
    }

    fn download_item_spec(id: &GameId, cx: &App) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        let models = models(cx);
        let dl = models.downloads.read(cx);
        let item = dl.queue.active.iter().find(|i| &i.id == id);
        let paused = item.is_none_or(|i| i.state != irori_services::DownloadState::Running);
        let title = item
            .map(|i| i.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let progress = models
            .statuses
            .read(cx)
            .get(id)
            .and_then(|s| s.progress)
            .or_else(|| item.and_then(|i| i.progress))
            .and_then(|p| p.percent);
        let (icon, action) = if paused {
            (I::Play, t("bigpicture.menu.resume_downloads"))
        } else {
            (I::Pause, t("bigpicture.menu.pause_downloads"))
        };
        spec(
            format!("bp-qa-dl-{}", id.key()),
            icon,
            title.into(),
            A::Download {
                game: Some(id.clone()),
                action,
                percent: progress
                    .filter(|v| v.is_finite())
                    .map(|v| v.round().clamp(0., 100.) as u32),
            },
        )
    }

    fn download_spec(cx: &App) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        let (_, store_paused, paused) =
            irori_ui_bigpicture::overlay_state::downloads_pause_state(cx);
        let action = t(if paused {
            "bigpicture.menu.resume_downloads"
        } else {
            "bigpicture.menu.pause_downloads"
        });
        let icon = if paused { I::Play } else { I::Pause };
        let models = models(cx);
        let dl = models.downloads.read(cx);
        if dl.queue.running_count() >= 2 {
            return spec("bp-qa-toggle-dl", icon, action, A::Chevron);
        }
        let (title, game, progress) =
            if let Some(item) = dl.queue.current().filter(|_| paused || !store_paused) {
                let progress = models
                    .statuses
                    .read(cx)
                    .get(&item.id)
                    .and_then(|s| s.progress)
                    .or(item.progress)
                    .and_then(|p| p.percent);
                (item.title.clone(), Some(item.id.clone()), progress)
            } else if let Some(item) = dl
                .web
                .active
                .iter()
                .find(|w| w.state.is_busy())
                .or_else(|| dl.web.active.first())
            {
                (item.title.clone(), None, item.progress_percent())
            } else {
                return spec("bp-qa-toggle-dl", icon, action, A::Chevron);
            };
        spec(
            "bp-qa-toggle-dl",
            icon,
            title.into(),
            A::Download {
                game,
                action,
                percent: progress
                    .filter(|v| v.is_finite())
                    .map(|v| v.round().clamp(0., 100.) as u32),
            },
        )
    }

    fn session_row_spec(row: &QuickRow, cx: &App) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        use irori_ui_bigpicture::types::game_title_or_id;
        match row {
            QuickRow::CancelEnd => spec(
                "bp-cancel-end",
                I::ArrowLeft,
                t("bigpicture.overlay.cancel"),
                A::None,
            ),
            QuickRow::ConfirmEnd(id, restart) => danger_spec(
                "bp-confirm-end".into(),
                I::Power,
                format!(
                    "{} · {}",
                    t(if *restart {
                        "bigpicture.quick.save_and_restart"
                    } else {
                        "bigpicture.overlay.drawer.stop_game"
                    }),
                    game_title_or_id(id, cx)
                )
                .into(),
            ),
            QuickRow::ResumeGame(id) => spec(
                format!("bp-qa-resume-{}", id.key()),
                I::Play,
                t_args(
                    "bigpicture.quick.resume_game",
                    &[("title", game_title_or_id(id, cx).as_str())],
                ),
                A::Chevron,
            ),
            QuickRow::ConfigureGame(id) => spec(
                format!("bp-qa-configure-{}", id.key()),
                I::SlidersHorizontal,
                t_args(
                    "bigpicture.quick.configure_game",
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
            _ => unreachable!("session rows only"),
        }
    }

    fn shortcut_spec(
        &self,
        row: &QuickRow,
        settings: &irori_settings_schema::AppSettings,
    ) -> RowSpec {
        use IconName as I;
        use QuickAccessory as A;
        match row {
            QuickRow::SystemVolume => {
                let level = self.volume.value;
                let muted = level.is_some_and(|v| v.muted);
                spec(
                    "bp-qa-system-volume",
                    if muted { I::VolumeX } else { I::Volume2 },
                    t("bigpicture.overlay.drawer.system_volume"),
                    match level {
                        Some(v) if !v.muted => A::VolumeBar(v.percent),
                        Some(_) => A::Stepper(t("bigpicture.overlay.muted")),
                        None => A::Stepper(t(if self.volume.busy {
                            "bigpicture.overlay.drawer.loading"
                        } else {
                            "bigpicture.overlay.output_unavailable"
                        })),
                    },
                )
            }
            QuickRow::BackgroundMute => spec(
                "bp-qa-bg-mute",
                I::VolumeX,
                t("bigpicture.perf.bg_mute"),
                A::Toggle(settings.big_picture.mute_background_game),
            ),
            QuickRow::BackgroundPause => spec(
                "bp-qa-bg-pause",
                I::Timer,
                t("bigpicture.perf.bg_pause"),
                A::Toggle(settings.big_picture.pause_playtime_when_minimized),
            ),
            QuickRow::BackgroundFps => spec(
                "bp-qa-bg-fps",
                I::Gauge,
                t("bigpicture.perf.fps_limit"),
                A::Stepper(match settings.big_picture.background_fps_cap {
                    0 => t("bigpicture.quick.fps_uncapped"),
                    fps => format!("{fps} FPS").into(),
                }),
            ),
            _ => unreachable!("volume or background control"),
        }
    }

    pub(super) fn quick_row_spec(
        &self,
        snap: &BpHostSnapshot,
        row: &QuickRow,
        cx: &App,
    ) -> RowSpec {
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
                I::Images,
                "bigpicture.drawer.media_activity",
            ),
            QuickRow::Customize => nav("bp-qa-customize", I::Palette, "bigpicture.quick.customize"),
            QuickRow::OpenPower => nav("bp-nav-power", I::Power, "bigpicture.drawer.power"),
            QuickRow::Menu(item @ MenuItem::InterfaceSize(pct)) => spec(
                item.id(),
                I::Maximize,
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
            QuickRow::Menu(item) => {
                let label = match item {
                    MenuItem::SoundOutput => t_args(
                        "bigpicture.menu.sound_output",
                        &[("output", snap.current_output_name.as_ref())],
                    ),
                    _ => item.label(),
                };
                RowSpec {
                    loading: *item == MenuItem::SoundOutput && snap.switching_output,
                    ..spec(item.id(), item.icon(), label, A::None)
                }
            }
            QuickRow::OfflineMode => {
                let offline = irori_ui::backend(cx).working_offline();
                toggle(
                    "bp-qa-offline",
                    if offline { I::WifiOff } else { I::Wifi },
                    "bigpicture.quick.offline_mode",
                    offline,
                )
            }
            QuickRow::OpenPerfHud
            | QuickRow::OpenPerfFrameGen
            | QuickRow::OpenPerfPostFx
            | QuickRow::OpenPerfUpscaling
            | QuickRow::OpenPerfSystem => Self::perf_quick_row_spec(row, settings, off),
            QuickRow::RestartRunningGame(_) => spec(
                "bp-qa-restart-game",
                I::RotateCw,
                t("bigpicture.quick.save_and_restart"),
                A::None,
            ),
            QuickRow::SystemVolume
            | QuickRow::BackgroundMute
            | QuickRow::BackgroundPause
            | QuickRow::BackgroundFps => self.shortcut_spec(row, settings),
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
                loading: snap.switching_output,
                ..stepper(
                    "bp-qa-audio-output",
                    I::Volume2,
                    "bigpicture.menu.sound_output",
                    "output",
                    snap.current_output_name.clone(),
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
                self.quick_remap_profile_value(snap, &settings.controller),
            ),
            QuickRow::VirtualXboxPad
            | QuickRow::SteamControllerMode
            | QuickRow::DsuServer
            | QuickRow::ConfigureDsuEmulators => self.dsu_quick_row_spec(row, settings, cx),
            QuickRow::DisconnectController(addr, name) => danger_spec(
                format!("bp-qa-bt-off-{addr}"),
                I::BluetoothOff,
                t_args(
                    "bigpicture.quick.disconnect_controller",
                    &[("name", name.as_str())],
                ),
            ),
            QuickRow::CancelEnd
            | QuickRow::ConfirmEnd(..)
            | QuickRow::ResumeGame(_)
            | QuickRow::ConfigureGame(_)
            | QuickRow::StopGame(_) => Self::session_row_spec(row, cx),
            QuickRow::OpenWindowRow(_)
            | QuickRow::OpenGameOsk
            | QuickRow::SaveClip
            | QuickRow::MarkMoment
            | QuickRow::UnlockKeyring
            | QuickRow::Brightness
            | QuickRow::OpenWifi
            | QuickRow::OpenBluetooth
            | QuickRow::OpenDisplay => self.system_quick_row_spec(snap, row, settings, cx),
            QuickRow::DownloadItem(id) => Self::download_item_spec(id, cx),
            QuickRow::ToggleDownloads => Self::download_spec(cx),
            QuickRow::RefreshLibrary => spec(
                "bp-qa-refresh",
                I::RefreshCw,
                t("bigpicture.quick.refresh_library"),
                A::None,
            ),
        }
    }
}
