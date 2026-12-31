//! Picker open/close lifecycle, slider state mutations, and option builders.

use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{App, AppContext as _, Context, Hsla, ScrollHandle, SharedString, Window};
use irori_core::{GameId, WineKind};
use irori_services::PlayStatus;
use irori_settings_schema::{
    GameSettings, HudVsync, WineInstallation,
    controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, GameRemapPreset},
};
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::colors::{Colors, status_color};
use irori_ui_bigpicture::hooks::PageBackupInfo;
use irori_ui_bigpicture::types::{Overlay, fps_cap_label};

use super::perf_choice::PerfChoiceRowExt as _;
use super::*;
use crate::BpTuningView;
use crate::perf_studio::rows::vsync_label;
use crate::perf_studio::{
    STUDIO_HUD_PRESETS, active_frame_gen_method, fps_cap_options, frame_gen_method_label,
    hud_preset_desc, visible_frame_gen_methods,
};

pub(super) fn opt(label: SharedString, selected: bool) -> PickerOption {
    PickerOption {
        label,
        selected,
        ..Default::default()
    }
}

pub(super) fn opt_sub(
    label: SharedString,
    subtitle: Option<SharedString>,
    selected: bool,
) -> PickerOption {
    PickerOption {
        subtitle,
        ..opt(label, selected)
    }
}

pub(super) fn opt_dot(
    label: SharedString,
    dot: Option<Hsla>,
    subtitle: Option<SharedString>,
    selected: bool,
) -> PickerOption {
    PickerOption {
        dot,
        ..opt_sub(label, subtitle, selected)
    }
}

fn dot_opt(label: SharedString, color: Hsla) -> PickerOption {
    opt_dot(label, Some(color), None, false)
}

pub(super) fn enum_opts<T: Copy + PartialEq>(
    all: &[T],
    cur: T,
    label: impl Fn(T) -> SharedString,
) -> Vec<PickerOption> {
    all.iter()
        .copied()
        .map(|v| opt(label(v), v == cur))
        .collect()
}

pub(super) fn indexed_opts(
    labels: impl IntoIterator<Item = SharedString>,
    cur_ix: usize,
) -> Vec<PickerOption> {
    labels
        .into_iter()
        .enumerate()
        .map(|(ix, label)| opt(label, ix == cur_ix))
        .collect()
}

impl BpTuningView {
    pub(super) fn captured_return_overlay(&self, cx: &App) -> Option<Overlay> {
        match self.current_overlay(cx) {
            Some(Overlay::Picker) => self.picker.as_ref().and_then(|p| p.return_overlay.clone()),
            other => other,
        }
    }

    fn slider_current_value(&self, row: PerfSliderRow, cx: &App) -> u32 {
        if row == PerfSliderRow::MediaVolume {
            return irori_ui_bigpicture::media::active_bp_media_volume(cx);
        }
        row.current_value(&self.perf_snapshot(cx))
    }

    fn set_picker_overlay(&mut self, state: PickerState, cue: bool, cx: &mut Context<Self>) {
        self.picker = Some(state);
        self.set_overlay(Some(Overlay::Picker), cx);
        if cue {
            self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        }
        cx.notify();
    }

    pub(super) fn replace_picker(
        &mut self,
        kind: PickerKind,
        ix: usize,
        cue: bool,
        cx: &mut Context<Self>,
    ) {
        let return_overlay = self.captured_return_overlay(cx);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(ix);
        let snap = self.host.read_snapshot(cx);
        let accent_hue_deg = snap.editor_accent_hue_deg;
        let backdrop_opacity_pct = snap.editor_backdrop_opacity.unwrap_or(100).min(100);
        let backdrop_opacity_slider_focus = matches!(
            kind,
            PickerKind::EditorChoice {
                row: EditorRow::BackdropOpacity
            }
        ) && snap.editor_backdrop_opacity.is_some()
            && !irori_ui_bigpicture::backdrop_style::BACKDROP_OPACITY_PRESETS
                .contains(&snap.editor_backdrop_opacity);
        if super::visual::is_visual_editor_picker(&kind) {
            self.host.run_app_action(
                irori_ui_bigpicture::hooks::BpHostAction::CaptureVisualEditorSnapshot,
                cx,
            );
        }
        self.set_picker_overlay(
            PickerState {
                kind,
                ix,
                scroll,
                slider: None,
                accent_hue_focus: false,
                accent_hue_deg,
                backdrop_opacity_slider_focus,
                backdrop_opacity_pct,
                return_overlay,
            },
            cue,
            cx,
        );
    }

    pub(crate) fn open_picker(&mut self, kind: PickerKind, cx: &mut Context<Self>) {
        if let PickerKind::Slider { row } = kind {
            self.open_slider_picker(row, cx);
            return;
        }
        let ix = self.picker_initial_index(&kind, cx);
        self.replace_picker(kind, ix, true, cx);
    }

    pub(crate) fn open_slider_picker(&mut self, row: PerfSliderRow, cx: &mut Context<Self>) {
        let return_overlay = self.captured_return_overlay(cx);
        let initial = self.slider_current_value(row, cx);
        let (min, max) = row.bounds();
        let state = cx.new(|_| {
            SliderState::new()
                .min(min as f32)
                .max(max as f32)
                .step(1.0)
                .default_value(initial as f32)
        });
        let sub = cx.subscribe(&state, move |this, _, event: &SliderEvent, cx| {
            let raw = match event {
                SliderEvent::Change(val) | SliderEvent::Release(val) => val.start(),
            };
            let next = raw.round().clamp(min as f32, max as f32) as u32;
            let changed = this
                .picker
                .as_mut()
                .and_then(|p| p.slider.as_mut())
                .is_some_and(|s| std::mem::replace(&mut s.value, next) != next);
            if changed {
                this.perf_studio_set_percent(row, next, cx);
            }
            cx.notify();
        });
        self.set_picker_overlay(
            PickerState {
                kind: PickerKind::Slider { row },
                ix: initial as usize,
                scroll: ScrollHandle::new(),
                slider: Some(SliderModalState {
                    row,
                    initial,
                    value: initial,
                    state,
                    _sub: sub,
                }),
                accent_hue_focus: false,
                accent_hue_deg: 24,
                backdrop_opacity_slider_focus: false,
                backdrop_opacity_pct: 100,
                return_overlay,
            },
            true,
            cx,
        );
    }

    pub(super) fn set_slider_value(
        &mut self,
        next: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((row, clamped, state)) =
            self.picker
                .as_mut()
                .and_then(|p| p.slider.as_mut())
                .map(|s| {
                    let (min, max) = s.row.bounds();
                    s.value = next.clamp(min, max);
                    (s.row, s.value, s.state.clone())
                })
        else {
            return;
        };
        if let Some(p) = self.picker.as_mut() {
            p.ix = clamped as usize;
        }
        state.update(cx, |s, cx| s.set_value(clamped as f32, window, cx));
        self.perf_studio_set_percent(row, clamped, cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    pub(super) fn cancel_slider_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(slider) = self.picker.as_ref().and_then(|p| p.slider.as_ref())
            && slider.value != slider.initial
        {
            self.perf_studio_set_percent(slider.row, slider.initial, cx);
        }
        self.close_picker(cx);
    }

    pub(crate) fn close_picker(&mut self, cx: &mut Context<Self>) {
        let return_overlay = self.picker.take().and_then(|p| p.return_overlay);
        if matches!(self.current_overlay(cx), Some(Overlay::Picker)) {
            self.set_overlay(return_overlay, cx);
        }
        cx.notify();
    }

    /// Snapshot effective `GameSettings` for `id`, preferring the live
    /// in-memory copy held by `perf_studio` when scoped to the same game.
    pub(crate) fn effective_game_settings(&self, id: &GameId, cx: &App) -> GameSettings {
        if let Some(gs) = self
            .perf_studio
            .as_ref()
            .filter(|st| st.scope.game_id() == Some(id))
            .and_then(|st| st.game_settings.as_ref())
        {
            return gs.clone();
        }
        let b = irori_ui::backend(cx);
        let app = irori_ui::models(cx).settings.read(cx).app.clone();
        b.settings
            .cached_overrides(id)
            .map(|o| o.apply(&app.game))
            .unwrap_or_else(|| b.settings.game(id))
    }

    /// Update per-game `GameSettings` immediately in memory and persist off
    /// the UI thread via `Backend::settings.set_game`.
    pub(crate) fn mutate_page_game_settings(
        &mut self,
        id: GameId,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let mut effective = self.effective_game_settings(&id, cx);
        f(&mut effective);
        if let Some(st) = self.perf_studio.as_mut()
            && st.scope.game_id() == Some(&id)
        {
            st.game_settings = Some(effective.clone());
        }
        let save_id = id.clone();
        irori_ui::run(cx, async move {
            b.settings.set_game(&save_id, &effective);
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(super) fn picker_backups(&self, id: &GameId, cx: &App) -> Vec<PageBackupInfo> {
        let snap = self.host.read_snapshot(cx);
        if snap.page_game_id.as_ref() == Some(id) {
            snap.page_backups
        } else {
            Vec::new()
        }
    }

    pub(super) fn picker_wine_builds(&self, id: &GameId, cx: &App) -> Vec<WineInstallation> {
        let snap = self.host.read_snapshot(cx);
        if snap.page_game_id.as_ref() == Some(id) {
            snap.page_wine_builds
        } else {
            Vec::new()
        }
    }

    fn picker_initial_index(&self, kind: &PickerKind, cx: &App) -> usize {
        match kind {
            PickerKind::SteamApplyConfirm { exit_after: true } => 2,
            PickerKind::Slider { row } => self.slider_current_value(*row, cx) as usize,
            PickerKind::EditorChoice {
                row: EditorRow::HomeShelves,
            } => 0,
            _ => self
                .picker_options(kind, Colors::base(cx), cx)
                .iter()
                .position(|o| o.selected)
                .unwrap_or(0),
        }
    }

    fn controller_picker_options(&self, kind: &PickerKind, cx: &App) -> Option<Vec<PickerOption>> {
        Some(match kind {
            PickerKind::GameControllerProfile { id } => {
                let gs = self.effective_game_settings(id, cx);
                let ctrl = &irori_ui::models(cx).settings.read(cx).app.controller;
                let cur = gs.controller_profile.trim();
                let global_name =
                    controller_profile_display_name(ctrl, ctrl.active_game_profile_id());
                let inherit_sub = if ctrl.game_remap_enabled {
                    t_args(
                        "bigpicture.options.controller_inherit_desc",
                        &[("profile", global_name.as_ref())],
                    )
                } else {
                    t("bigpicture.options.controller_inherit_off_desc")
                };
                let remap_sub = |profile_id: &str| {
                    let count = ctrl.remap_count_for_profile(profile_id, None);
                    if count > 0 {
                        t_args(
                            "bigpicture.options.controller_remaps_count",
                            &[("count", &count.to_string())],
                        )
                    } else {
                        t("bigpicture.options.controller_standard_desc")
                    }
                };
                let mut opts = vec![
                    opt_sub(
                        t("bigpicture.options.controller_inherit"),
                        Some(inherit_sub),
                        cur.is_empty(),
                    ),
                    opt_sub(
                        t("bigpicture.options.controller_off_label"),
                        Some(t("bigpicture.options.controller_off_desc")),
                        cur == GAME_PROFILE_OFF,
                    ),
                    opt_sub(
                        t("bigpicture.quick.remap_default"),
                        Some(remap_sub(DEFAULT_GAME_PROFILE_ID)),
                        cur == DEFAULT_GAME_PROFILE_ID,
                    ),
                ];
                for p in &ctrl.game_profiles {
                    opts.push(opt_sub(
                        SharedString::from(p.name.clone()),
                        Some(remap_sub(&p.id)),
                        cur == p.id,
                    ));
                }
                opts
            }
            PickerKind::ControllerPreset { .. } => GameRemapPreset::ALL
                .into_iter()
                .map(|preset| opt_sub(preset_label(preset), Some(preset_desc(preset)), false))
                .collect(),
            PickerKind::VirtualXboxPad { id } => {
                let gs = self.effective_game_settings(id, cx);
                let global_on = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .controller
                    .virtual_xbox_pad;
                let follow_label = if global_on {
                    t("bigpicture.options.virtual_xbox_pad_follow_on")
                } else {
                    t("bigpicture.options.virtual_xbox_pad_follow_off")
                };
                vec![
                    opt_sub(
                        follow_label,
                        Some(t("bigpicture.options.virtual_xbox_pad_desc")),
                        gs.virtual_xbox_pad.is_none(),
                    ),
                    opt(t("bigpicture.toggle.on"), gs.virtual_xbox_pad == Some(true)),
                    opt(
                        t("bigpicture.toggle.off"),
                        gs.virtual_xbox_pad == Some(false),
                    ),
                ]
            }
            PickerKind::ScControllerProfile { id } => {
                let gs = self.effective_game_settings(id, cx);
                let cur = gs
                    .sc_controller_profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut opts = vec![opt_sub(
                    t("bigpicture.options.sc_controller_none"),
                    Some(t("bigpicture.options.sc_controller_none_desc")),
                    cur.is_none(),
                )];
                let snap = self.host.read_snapshot(cx);
                if snap.page_game_id.as_ref() == Some(id) {
                    for name in &snap.page_sc_profiles {
                        opts.push(opt(
                            SharedString::from(name.clone()),
                            cur == Some(name.as_str()),
                        ));
                    }
                }
                opts
            }
            _ => return None,
        })
    }

    fn theme_main_track_options(
        &self,
        id: &GameId,
        tracks: &[String],
        cx: &App,
    ) -> Vec<PickerOption> {
        let cur = irori_ui::models(cx)
            .library
            .read(cx)
            .preview_audio_main_track(id)
            .map(str::to_owned);
        let mut opts = vec![opt_sub(
            t("bigpicture.media.main_track_none"),
            Some(t("bigpicture.media.main_track_none_desc")),
            cur.is_none(),
        )];
        opts.extend(tracks.iter().map(|track| {
            opt(
                SharedString::from(track.clone()),
                cur.as_deref() == Some(track.as_str()),
            )
        }));
        opts
    }

    fn gamescope_upscale_picker_options(&self, cx: &App) -> Vec<PickerOption> {
        let snap = self.perf_snapshot(cx);
        let supports_sgsr = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.gamescope_probe.as_ref())
            .is_some_and(|p| p.supports_sgsr);
        let cur = if snap.gamescope.enable_upscaling {
            snap.gamescope.upscale_method.as_str()
        } else {
            ""
        };
        let opts = crate::perf_studio::gamescope_scaler_options(
            supports_sgsr,
            snap.gamescope.enable_upscaling,
            &snap.gamescope.upscale_method,
        );
        let off = t("bigpicture.toggle.off");
        opts.iter()
            .map(|&s| {
                let label = if s.is_empty() {
                    off.clone()
                } else {
                    SharedString::from(s.to_uppercase())
                };
                opt_sub(label, None, s == cur)
            })
            .collect()
    }

    pub(super) fn picker_options(
        &self,
        kind: &PickerKind,
        c: Colors,
        cx: &App,
    ) -> Vec<PickerOption> {
        match kind {
            PickerKind::PlayStatus { id } => {
                let current = irori_ui::play_status::of(id, cx);
                std::iter::once(None)
                    .chain(PlayStatus::ALL.into_iter().map(Some))
                    .map(|s| {
                        let label = s
                            .map(irori_ui::play_status::label)
                            .unwrap_or_else(|| t("bigpicture.overlay.no_status"));
                        opt_dot(
                            label,
                            Some(status_color(s, c)),
                            Some(play_status_desc(s)),
                            current == s,
                        )
                    })
                    .collect()
            }
            PickerKind::CompatTool { id } => {
                let gs = self.effective_game_settings(id, cx);
                let mut opts = vec![opt_sub(
                    t("bigpicture.options.compat_default"),
                    Some(t("bigpicture.options.compat_default_desc")),
                    !gs.wine_version.is_set(),
                )];
                opts.extend(self.picker_wine_builds(id, cx).iter().map(|w| {
                    let kind = match w.kind {
                        WineKind::Proton => "Proton",
                        WineKind::Wine => "Wine",
                        WineKind::Crossover => "CrossOver",
                        WineKind::Toolkit => "Toolkit",
                    };
                    let sel = gs.wine_version.is_set()
                        && (gs.wine_version.bin == w.bin || gs.wine_version.name == w.name);
                    PickerOption {
                        badge: Some(SharedString::new_static(kind)),
                        ..opt(w.name.clone().into(), sel)
                    }
                }));
                opts
            }
            PickerKind::SyncMethod { id } => {
                let cur = SyncMethod::from_settings(&self.effective_game_settings(id, cx));
                SyncMethod::ALL
                    .into_iter()
                    .map(|m| opt_sub(m.label(), Some(m.description()), cur == m))
                    .collect()
            }
            PickerKind::FpsLimit { .. }
            | PickerKind::PerfChoice {
                row: PerfChoiceRow::FpsLimit,
            } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                enum_opts(&fps_cap_options(cur), cur, fps_cap_label)
            }
            PickerKind::Vsync { .. } => enum_opts(
                &HudVsync::ALL,
                self.perf_snapshot(cx).hud_profile.vsync,
                vsync_label,
            ),
            PickerKind::SaveInterval { id } => enum_opts(
                &SAVE_INTERVALS,
                self.effective_game_settings(id, cx).ludusavi_interval,
                save_interval_label,
            ),
            PickerKind::GameControllerProfile { .. }
            | PickerKind::ControllerPreset { .. }
            | PickerKind::VirtualXboxPad { .. }
            | PickerKind::ScControllerProfile { .. } => {
                self.controller_picker_options(kind, cx).unwrap_or_default()
            }
            PickerKind::RestoreList { id } => self
                .picker_backups(id, cx)
                .iter()
                .map(|b| {
                    let size = irori_core::util::format_bytes(b.bytes);
                    let sub = b
                        .comment
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map_or_else(
                            || SharedString::from(size.clone()),
                            |comment| SharedString::from(format!("{size} · {comment}")),
                        );
                    let badge = t(if b.differential {
                        "bigpicture.options.backup_diff"
                    } else {
                        "bigpicture.options.backup_full"
                    });
                    PickerOption {
                        badge: Some(badge),
                        locked: b.locked,
                        ..opt_sub(format_backup_when(&b.when), Some(sub), false)
                    }
                })
                .collect(),
            PickerKind::PerfChoice {
                row: PerfChoiceRow::FgMethod,
            } => {
                let fg_status = self
                    .perf_studio
                    .as_ref()
                    .map(|s| s.frame_gen_status.clone())
                    .unwrap_or_default();
                let snap = self.perf_snapshot(cx);
                let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                enum_opts(
                    &visible_frame_gen_methods(&fg_status, cur),
                    cur,
                    frame_gen_method_label,
                )
            }
            PickerKind::PerfChoice {
                row: PerfChoiceRow::GamescopeUpscale,
            } => self.gamescope_upscale_picker_options(cx),
            PickerKind::PerfChoice { row } => {
                let cur = row.current_index(&self.perf_snapshot(cx));
                row.option_labels()
                    .into_iter()
                    .enumerate()
                    .map(|(ix, label)| {
                        let sub = match row {
                            PerfChoiceRow::HudPreset => {
                                STUDIO_HUD_PRESETS.get(ix).copied().map(hud_preset_desc)
                            }
                            PerfChoiceRow::FpsLimitMethod => Some(t(if ix == 1 {
                                "bigpicture.perf.fps_method_late_desc"
                            } else {
                                "bigpicture.perf.fps_method_early_desc"
                            })),
                            _ => None,
                        };
                        opt_sub(label, sub, ix == cur)
                    })
                    .collect()
            }
            PickerKind::QuickChoice { row } => self.quick_choice_options(*row, cx),
            PickerKind::EditorChoice { row } => self.host.editor_choice_options(*row, cx),
            PickerKind::InstallChoice { row } => self.host.install_choice_options(*row, cx),
            PickerKind::ShaderPackAction { .. } => vec![
                dot_opt(t("bigpicture.perf.reinstall"), c.primary),
                dot_opt(t("bigpicture.perf.uninstall_pack"), c.danger),
            ],
            PickerKind::OptiscalerAction => {
                let enabled = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.optiscaler_enabled == Some(true));
                let (key, color) = if enabled {
                    ("bigpicture.perf.opti_disable", c.muted_foreground)
                } else {
                    ("bigpicture.perf.opti_enable", c.green)
                };
                vec![
                    dot_opt(t(key), color),
                    dot_opt(t("bigpicture.perf.reinstall"), c.primary),
                    dot_opt(t("bigpicture.perf.uninstall_pack"), c.danger),
                ]
            }
            PickerKind::OptiscalerOverwrite { .. } => vec![
                dot_opt(t("bigpicture.overlay.cancel"), c.muted_foreground),
                dot_opt(t("bigpicture.perf.opti_overwrite_confirm"), c.primary),
            ],
            PickerKind::EndSession { restart, .. } => vec![
                opt(t("bigpicture.overlay.cancel"), false),
                dot_opt(
                    t(if *restart {
                        "bigpicture.quick.save_and_restart"
                    } else {
                        "bigpicture.overlay.drawer.stop_game"
                    }),
                    c.danger,
                ),
            ],
            PickerKind::GeneratorSwitch(change) => generator_options(change),
            PickerKind::SteamManaged
            | PickerKind::SteamReopen
            | PickerKind::SteamApplyConfirm { .. } => steam_options(kind, c),
            PickerKind::ThemeMainTrack { id, tracks } => {
                self.theme_main_track_options(id, tracks, cx)
            }
            PickerKind::RestoreConfirm { .. }
            | PickerKind::Slider { .. }
            | PickerKind::SwitchRunningGame { .. } => Vec::new(),
        }
    }
}

fn steam_options(kind: &PickerKind, c: Colors) -> Vec<PickerOption> {
    match kind {
        PickerKind::SteamManaged => vec![
            dot_opt(t("bigpicture.perf.steam_copy_btn"), c.primary),
            dot_opt(t("bigpicture.perf.steam_verify"), c.green),
            opt(t("bigpicture.overlay.cancel"), false),
        ],
        PickerKind::SteamReopen => vec![
            dot_opt(t("bigpicture.perf.steam_reopen"), c.primary),
            opt(t("bigpicture.overlay.cancel"), false),
        ],
        PickerKind::SteamApplyConfirm { exit_after } => {
            let confirm = |k| opt_dot(t(k), Some(c.primary), None, false);
            let cancel = opt(t("bigpicture.uninstall.cancel"), false);
            if *exit_after {
                vec![
                    confirm("bigpicture.perf.steam_apply_and_exit"),
                    dot_opt(
                        t("bigpicture.perf.steam_leave_unsynced"),
                        c.muted_foreground,
                    ),
                    cancel,
                ]
            } else {
                vec![cancel, confirm("bigpicture.perf.steam_confirm_btn")]
            }
        }
        _ => Vec::new(),
    }
}

fn generator_options(change: &irori_ui_bigpicture::types::GeneratorSwitch) -> Vec<PickerOption> {
    if change.applied {
        vec![
            opt(t("bigpicture.hint.done"), false),
            opt(t("bigpicture.hint.undo"), false),
        ]
    } else {
        vec![
            opt_sub(
                t("bigpicture.overlay.cancel"),
                Some(change.before.label()),
                false,
            ),
            opt_sub(
                t("bigpicture.transfer.apply"),
                Some(change.after.label()),
                false,
            ),
        ]
    }
}
