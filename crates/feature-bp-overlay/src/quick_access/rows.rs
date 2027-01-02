//! Row metadata and two-column accessory specs for the Quick Access sidebar.

pub(crate) mod system;

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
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

fn door_raw(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    value: SharedString,
    active: bool,
) -> RowSpec {
    spec(
        id,
        icon,
        label,
        QuickAccessory::DoorValue {
            value,
            tone: DotTone::from_active(active),
            action_label: None,
        },
    )
}

fn door(
    id: &'static str,
    icon: IconName,
    key: &'static str,
    value: SharedString,
    active: bool,
) -> RowSpec {
    door_raw(id, icon, label_only(key, "value"), value, active)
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

fn presentation_spec(row: &QuickRow, prefs: &BigPicturePrefs) -> RowSpec {
    if *row == QuickRow::LaunchSplash {
        stepper_val(
            "bp-qa-launch-splash",
            IconName::Image,
            "bigpicture.quick.launch_splash",
            t(launch_splash_value_key(prefs.launch_splash)),
        )
    } else {
        stepper_val(
            "bp-qa-startup-intro",
            IconName::Play,
            "bigpicture.quick.startup_intro",
            t(startup_intro_value_key(prefs.startup_intro)),
        )
    }
}

fn music_door(
    id: &'static str,
    key: &'static str,
    cur: Option<&str>,
    off: SharedString,
) -> RowSpec {
    let val = cur
        .map(|p| irori_ui::ambient_media::display_name(std::path::Path::new(p)))
        .unwrap_or(off);
    door_raw(id, IconName::Music, t(key), val, cur.is_some())
}

macro_rules! qspec {
    ($row:expr; $($pat:pat => $kind:ident($($arg:expr),+ $(,)?)),+ $(,)?) => {
        match $row {
            $($pat => qspec!(@arm $kind; $($arg),+),)+
        }
    };
    (@arm nav; $id:expr, $ic:expr, $key:expr) => { nav($id, $ic, $key) };
    (@arm tog; $id:expr, $ic:expr, $key:expr, $on:expr) => { toggle($id, $ic, $key, $on) };
    (@arm step; $id:expr, $ic:expr, $key:expr, $val:expr) => { stepper_val($id, $ic, $key, $val) };
    (@arm step_ph; $id:expr, $ic:expr, $key:expr, $ph:expr, $val:expr) => { stepper($id, $ic, $key, $ph, $val) };
    (@arm plain; $id:expr, $ic:expr, $key:expr, $acc:expr) => { spec($id, $ic, t($key), $acc) };
    (@arm raw; $expr:expr) => { $expr };
}

fn ambient_row_spec(
    row: &QuickRow,
    settings: &irori_settings_schema::settings::AppSettings,
    off: SharedString,
    cx: &App,
) -> RowSpec {
    use irori_settings_schema::settings::AmbientMediaScope as S;
    use {IconName as I, QuickAccessory as A};
    let amb = &settings.ambient_media;
    qspec!(row;
        QuickRow::AmbientScope => plain("bp-qa-amb-scope", I::Music, "bigpicture.media.title", A::Stepper(t(match amb.scope {
            S::Off => "bigpicture.media.scope.off",
            S::BigPictureOnly => "bigpicture.media.scope.big_picture",
            S::DesktopOnly => "bigpicture.media.scope.desktop",
            S::Both => "bigpicture.media.scope.both",
        }))),
        QuickRow::AmbientPreviews => plain("bp-qa-amb-previews", I::Video, "bigpicture.media.game_previews", A::Toggle(amb.game_previews)),
        QuickRow::AmbientDelay => plain("bp-qa-amb-delay", I::Clock, "bigpicture.media.start_after", A::Stepper({
            let ms = amb.preview_delay_ms;
            if ms.is_multiple_of(1000) { format!("{}s", ms / 1000) } else { format!("{:.1}s", ms as f32 / 1000.0) }.into()
        })),
        QuickRow::AmbientStoreTrailers => plain("bp-qa-amb-trailers", I::Globe, "bigpicture.media.store_trailers", A::Toggle(amb.store_trailer_fallback)),
        QuickRow::AmbientPreviewVolume => plain("bp-qa-amb-pvol", I::Volume2, "bigpicture.media.preview_volume", A::VolumeBar(amb.preview_volume)),
        QuickRow::AmbientMusicVolume => plain("bp-qa-amb-mvol", I::Volume2, "bigpicture.media.music_volume", A::VolumeBar(amb.music_volume)),
        QuickRow::AmbientCollectionMusic(cat, _) => raw({
            let look = models(cx).library.read(cx).user.category_look(cat);
            music_door("bp-qa-amb-col", "bigpicture.media.collection_music", look.music.as_deref().map(str::trim).filter(|s| !s.is_empty()), off)
        }),
        QuickRow::AmbientLibraryMusic => raw(music_door("bp-qa-amb-lib", "bigpicture.media.library_music", amb.global_music_path(), off)),
        _ => raw(unreachable!("ambient rows only")),
    )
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
        use irori_ui_bigpicture::types::game_title_or_id;
        use {IconName as I, QuickAccessory as A};
        let title_arg = |key, id| t_args(key, &[("title", game_title_or_id(id, cx).as_str())]);
        match row {
            QuickRow::CancelEnd => spec(
                "bp-cancel-end",
                I::ArrowLeft,
                t("bigpicture.overlay.cancel"),
                A::None,
            ),
            QuickRow::ConfirmEnd(id, restart) => {
                let k = if *restart {
                    "bigpicture.quick.save_and_restart"
                } else {
                    "bigpicture.overlay.drawer.stop_game"
                };
                danger_spec(
                    "bp-confirm-end".into(),
                    I::Power,
                    format!("{} · {}", t(k), game_title_or_id(id, cx)).into(),
                )
            }
            QuickRow::ResumeGame(id) => spec(
                format!("bp-qa-resume-{}", id.key()),
                I::Play,
                title_arg("bigpicture.quick.resume_game", id),
                A::Chevron,
            ),
            QuickRow::ConfigureGame(id) => spec(
                format!("bp-qa-configure-{}", id.key()),
                I::SlidersHorizontal,
                title_arg("bigpicture.quick.configure_game", id),
                A::Chevron,
            ),
            QuickRow::StopGame(id) => danger_spec(
                format!("bp-qa-stop-{}", id.key()),
                I::Square,
                title_arg("bigpicture.quick.stop_game", id),
            ),
            _ => unreachable!("session rows only"),
        }
    }

    fn shortcut_spec(
        &self,
        row: &QuickRow,
        settings: &irori_settings_schema::AppSettings,
    ) -> RowSpec {
        use {IconName as I, QuickAccessory as A};
        let bp = &settings.big_picture;
        qspec!(row;
            QuickRow::SystemVolume => raw({
                let level = self.volume.value;
                let muted = level.is_some_and(|v| v.muted);
                spec("bp-qa-system-volume", if muted { I::VolumeX } else { I::Volume2 }, t("bigpicture.overlay.drawer.system_volume"), match level {
                    Some(v) if !v.muted => A::VolumeBar(v.percent),
                    Some(_) => A::Stepper(t("bigpicture.overlay.muted")),
                    None => A::Stepper(t(if self.volume.busy { "bigpicture.overlay.drawer.loading" } else { "bigpicture.overlay.output_unavailable" })),
                })
            }),
            QuickRow::BackgroundMute => plain("bp-qa-bg-mute", I::VolumeX, "bigpicture.perf.bg_mute", A::Toggle(bp.mute_background_game)),
            QuickRow::BackgroundPause => plain("bp-qa-bg-pause", I::Timer, "bigpicture.perf.bg_pause", A::Toggle(bp.pause_playtime_when_minimized)),
            QuickRow::BackgroundFps => plain("bp-qa-bg-fps", I::Gauge, "bigpicture.perf.fps_limit", A::Stepper(match bp.background_fps_cap {
                0 => t("bigpicture.quick.fps_uncapped"),
                fps => format!("{fps} FPS").into(),
            })),
            _ => raw(unreachable!("volume or background control")),
        )
    }

    pub(super) fn quick_row_spec(
        &self,
        snap: &BpHostSnapshot,
        row: &QuickRow,
        cx: &App,
    ) -> RowSpec {
        use {IconName as I, QuickAccessory as A};
        let settings = &models(cx).settings.read(cx).app;
        let off = t("bigpicture.toggle.off");
        qspec!(row;
            QuickRow::NavHome => nav("bp-nav-home", I::House, "bigpicture.tab.home"),
            QuickRow::NavLibrary => nav("bp-nav-library", I::LibraryBig, "bigpicture.tab.library"),
            QuickRow::NavMods => nav("bp-nav-mods", I::Layers, "bigpicture.drawer.mods"),
            QuickRow::NavMediaActivity => nav("bp-nav-media-activity", I::Images, "bigpicture.drawer.media_activity"),
            QuickRow::Customize => nav("bp-qa-customize", I::Palette, "bigpicture.quick.customize"),
            QuickRow::OpenPower => nav("bp-nav-power", I::Power, "bigpicture.drawer.power"),
            QuickRow::Menu(item @ MenuItem::InterfaceSize(pct)) => step_ph(item.id(), I::Maximize, "bigpicture.menu.interface_size", "percent", pct.map_or_else(|| t("bigpicture.scale.auto"), |v| format!("{v}%").into())),
            QuickRow::Menu(MenuItem::Themes) => nav(MenuItem::Themes.id(), MenuItem::Themes.icon(), "bigpicture.menu.themes"),
            QuickRow::Menu(item) => raw({
                let label = match item {
                    MenuItem::SoundOutput => t_args("bigpicture.menu.sound_output", &[("output", snap.current_output_name.as_ref())]),
                    _ => item.label(),
                };
                RowSpec { loading: *item == MenuItem::SoundOutput && snap.switching_output, ..spec(item.id(), item.icon(), label, A::None) }
            }),
            QuickRow::OfflineMode => raw({
                let offline = irori_ui::backend(cx).working_offline();
                toggle("bp-qa-offline", if offline { I::WifiOff } else { I::Wifi }, "bigpicture.quick.offline_mode", offline)
            }),
            QuickRow::OpenPerfHud | QuickRow::OpenPerfFrameGen | QuickRow::OpenPerfPostFx | QuickRow::OpenPerfUpscaling | QuickRow::OpenPerfSystem => raw(Self::perf_quick_row_spec(row, settings, off)),
            QuickRow::RestartRunningGame(_) => plain("bp-qa-restart-game", I::RotateCw, "bigpicture.quick.save_and_restart", A::None),
            QuickRow::SystemVolume | QuickRow::BackgroundMute | QuickRow::BackgroundPause | QuickRow::BackgroundFps => raw(self.shortcut_spec(row, settings)),
            QuickRow::MediaPlayPause => plain("bp-qa-media-play", I::Play, "bigpicture.media.play", A::None),
            QuickRow::MediaVolume => raw(spec("bp-qa-media-vol", I::Volume2, label_only("bigpicture.media.volume", "value"), A::VolumeBar(active_bp_media_volume(cx)))),
            QuickRow::MediaSwitchPlayer => step_ph("bp-qa-media-player", I::Speaker, "bigpicture.media.player", "name", match active_bp_media(cx) {
                Some(BpMediaSource::External(p)) => p.identity.into(),
                Some(BpMediaSource::Ambient(_)) => SharedString::new_static("Irori"),
                None => SharedString::default(),
            }),
            QuickRow::LaunchYtmRs => nav("bp-qa-ytm-rs", I::Music, "bigpicture.media.launch_ytm"),
            QuickRow::AudioOutput => raw(RowSpec { loading: snap.switching_output, ..stepper("bp-qa-audio-output", I::Volume2, "bigpicture.menu.sound_output", "output", snap.current_output_name.clone()) }),
            QuickRow::AudioNavSounds => step_ph("bp-qa-audio-sounds", I::Music, "bigpicture.menu.sounds", "sounds", nav_sounds_label(settings.big_picture.sounds)),
            QuickRow::AudioStartupIntro | QuickRow::LaunchSplash => raw(presentation_spec(row, &settings.big_picture)),
            QuickRow::AmbientScope | QuickRow::AmbientPreviews | QuickRow::AmbientDelay | QuickRow::AmbientStoreTrailers | QuickRow::AmbientPreviewVolume | QuickRow::AmbientMusicVolume | QuickRow::AmbientCollectionMusic(_, _) | QuickRow::AmbientLibraryMusic => raw(ambient_row_spec(row, settings, off, cx)),
            QuickRow::GlyphStyle => step("bp-qa-glyphs", I::Gamepad2, "bigpicture.quick.glyphs", glyph_style_label(settings.controller.glyphs)),
            QuickRow::ConfirmButton => step("bp-qa-confirm-btn", I::CircleCheck, "bigpicture.quick.confirm_button", confirm_button_label(settings.controller.confirm_button)),
            QuickRow::HidePointer => tog("bp-qa-hide-pointer", I::EyeOff, "bigpicture.quick.hide_pointer", settings.controller.hide_pointer),
            QuickRow::GameRemapEnabled => tog("bp-qa-game-remap", I::SlidersHorizontal, "bigpicture.quick.game_remap", settings.controller.game_remap_enabled),
            QuickRow::GameRemapProfile => step("bp-qa-remap-profile", I::Layers, "bigpicture.quick.remap_profile", self.quick_remap_profile_value(snap, &settings.controller)),
            QuickRow::VirtualXboxPad | QuickRow::SteamControllerMode | QuickRow::DsuServer | QuickRow::ConfigureDsuEmulators => raw(self.dsu_quick_row_spec(row, settings, cx)),
            QuickRow::DisconnectController(addr, name) => raw(danger_spec(format!("bp-qa-bt-off-{addr}"), I::BluetoothOff, t_args("bigpicture.quick.disconnect_controller", &[("name", name.as_str())]))),
            QuickRow::CancelEnd | QuickRow::ConfirmEnd(..) | QuickRow::ResumeGame(_) | QuickRow::ConfigureGame(_) | QuickRow::StopGame(_) => raw(Self::session_row_spec(row, cx)),
            QuickRow::OpenWindowRow(_) | QuickRow::OpenGameOsk | QuickRow::SaveClip | QuickRow::MarkMoment | QuickRow::UnlockKeyring | QuickRow::Brightness | QuickRow::OpenWifi | QuickRow::OpenBluetooth | QuickRow::OpenDisplay => raw(self.system_quick_row_spec(snap, row, settings, cx)),
            QuickRow::ToggleDownloads => raw(Self::download_spec(cx)),
            QuickRow::RefreshLibrary => plain("bp-qa-refresh", I::RefreshCw, "bigpicture.quick.refresh_library", A::None),
        )
    }
}
