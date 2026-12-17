//! Picker open/close lifecycle, slider state mutations, and option builders.

use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{App, AppContext as _, Context, ScrollHandle, SharedString, Window};
use irori_core::{GameId, GameSettings, HudVsync, WineInstallation, WineKind};
use irori_services::{BackupItem, PlayStatus};
use irori_ui::i18n::t;

use super::super::page::header::status_color;
use super::super::perf_studio::rows::vsync_label;
use super::super::perf_studio::{
    STUDIO_HUD_PRESETS, active_frame_gen_method, fps_cap_options, hud_preset_desc,
    visible_frame_gen_methods,
};
use super::super::{BigPictureView, Colors, Overlay};

use super::*;

impl BigPictureView {
    pub(super) fn captured_return_overlay(&self) -> Option<Overlay> {
        match &self.overlay {
            Some(Overlay::Picker) => self.picker.as_ref().and_then(|p| p.return_overlay.clone()),
            other => other.clone(),
        }
    }

    fn slider_current_value(&self, row: PerfSliderRow, cx: &App) -> u32 {
        if row == PerfSliderRow::MediaVolume {
            return irori_ui::models(cx)
                .now_playing
                .read(cx)
                .state
                .active_player()
                .and_then(|p| p.volume_percent)
                .unwrap_or(100)
                .min(100);
        }
        row.current_value(&self.perf_snapshot(cx))
    }

    pub(crate) fn open_picker(&mut self, kind: PickerKind, cx: &mut Context<Self>) {
        if let PickerKind::Slider { row } = kind {
            self.open_slider_picker(row, cx);
            return;
        }
        let return_overlay = self.captured_return_overlay();
        let initial_ix = self.picker_initial_index(&kind, cx);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(initial_ix);
        self.picker = Some(PickerState {
            kind,
            ix: initial_ix,
            scroll,
            slider: None,
            return_overlay,
        });
        self.overlay = Some(Overlay::Picker);
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn open_slider_picker(&mut self, row: PerfSliderRow, cx: &mut Context<Self>) {
        let return_overlay = self.captured_return_overlay();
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
                .is_some_and(|s| {
                    if s.value != next {
                        s.value = next;
                        true
                    } else {
                        false
                    }
                });
            if changed {
                this.perf_studio_set_percent(row, next, cx);
            }
            cx.notify();
        });
        self.picker = Some(PickerState {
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
            return_overlay,
        });
        self.overlay = Some(Overlay::Picker);
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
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
                    let clamped = next.clamp(min, max);
                    s.value = clamped;
                    (s.row, clamped, s.state.clone())
                })
        else {
            return;
        };
        if let Some(p) = self.picker.as_mut() {
            p.ix = clamped as usize;
        }
        state.update(cx, |s, cx| s.set_value(clamped as f32, window, cx));
        self.perf_studio_set_percent(row, clamped, cx);
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    pub(super) fn cancel_slider_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(slider) = self.picker.as_ref().and_then(|p| p.slider.as_ref())
            && slider.value != slider.initial
        {
            let row = slider.row;
            let initial = slider.initial;
            self.perf_studio_set_percent(row, initial, cx);
        }
        self.close_picker(cx);
    }

    pub(crate) fn close_picker(&mut self, cx: &mut Context<Self>) {
        let return_overlay = self.picker.take().and_then(|p| p.return_overlay);
        if matches!(self.overlay, Some(Overlay::Picker)) {
            self.overlay = return_overlay;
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

    pub(super) fn picker_backups(&self, id: &GameId) -> &[BackupItem] {
        self.page
            .as_ref()
            .filter(|p| &p.id == id)
            .and_then(|p| p.extras.ludusavi_backups.as_ref())
            .map_or(&[], |b| b.backups.as_slice())
    }

    pub(super) fn picker_wine_builds(&self, id: &GameId) -> &[WineInstallation] {
        self.page
            .as_ref()
            .filter(|p| &p.id == id)
            .map_or(&[], |p| p.extras.wine_builds.as_slice())
    }

    pub(super) fn picker_initial_index(&self, kind: &PickerKind, cx: &App) -> usize {
        match kind {
            PickerKind::PlayStatus { id } => {
                let current = irori_ui::play_status::of(id, cx);
                match current {
                    None => 0,
                    Some(s) => PlayStatus::ALL
                        .iter()
                        .position(|p| *p == s)
                        .map_or(0, |i| i + 1),
                }
            }
            PickerKind::CompatTool { id } => {
                let gs = self.effective_game_settings(id, cx);
                if !gs.wine_version.is_set() {
                    return 0;
                }
                self.picker_wine_builds(id)
                    .iter()
                    .position(|w| w.bin == gs.wine_version.bin || w.name == gs.wine_version.name)
                    .map_or(0, |i| i + 1)
            }
            PickerKind::SyncMethod { id } => {
                let cur = SyncMethod::from_settings(&self.effective_game_settings(id, cx));
                SyncMethod::ALL.iter().position(|m| *m == cur).unwrap_or(0)
            }
            PickerKind::FpsLimit { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                fps_cap_options(cur)
                    .iter()
                    .position(|c| *c == cur)
                    .unwrap_or(0)
            }
            PickerKind::Vsync { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.vsync;
                HudVsync::ALL.iter().position(|v| *v == cur).unwrap_or(0)
            }
            PickerKind::SaveInterval { id } => {
                let cur = self.effective_game_settings(id, cx).ludusavi_interval;
                SAVE_INTERVALS.iter().position(|&m| m == cur).unwrap_or(0)
            }
            PickerKind::RestoreList { .. } => 0,
            // Default focus on Cancel (0) for safety.
            PickerKind::RestoreConfirm { .. } => 0,
            PickerKind::PerfChoice { row } => {
                let snap = self.perf_snapshot(cx);
                if *row == PerfChoiceRow::FgMethod {
                    let fg_status = self
                        .perf_studio
                        .as_ref()
                        .map(|s| s.frame_gen_status.clone())
                        .unwrap_or_default();
                    let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                    visible_frame_gen_methods(&fg_status, cur)
                        .iter()
                        .position(|&m| m == cur)
                        .unwrap_or(0)
                } else {
                    row.current_index(&snap)
                }
            }
            PickerKind::QuickChoice { row } => self.quick_choice_initial_index(*row, cx),
            PickerKind::EditorChoice { row } => self.editor_choice_initial_index(*row),
            PickerKind::InstallChoice { row } => self.install_choice_initial_index(*row),
            PickerKind::Slider { row } => self.slider_current_value(*row, cx) as usize,
            // Default focus on Reinstall (0) so Uninstall requires an explicit Down step.
            PickerKind::ShaderPackAction { .. } => 0,
            PickerKind::OptiscalerAction => 0,
            PickerKind::OptiscalerOverwrite { .. } => 0,
            PickerKind::SteamApplyConfirm { .. } => 0,
            // Default focus on Cancel (0) so unsaved progress is never lost on an accidental double-tap.
            PickerKind::SwitchRunningGame { .. } => 0,
        }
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
                let mut opts = vec![PickerOption {
                    label: t("bigpicture.overlay.no_status"),
                    subtitle: Some(play_status_desc(None)),
                    badge: None,
                    dot: Some(status_color(None, c)),
                    selected: current.is_none(),
                    locked: false,
                }];
                for s in PlayStatus::ALL {
                    opts.push(PickerOption {
                        label: irori_ui::play_status::label(s),
                        subtitle: Some(play_status_desc(Some(s))),
                        badge: None,
                        dot: Some(status_color(Some(s), c)),
                        selected: current == Some(s),
                        locked: false,
                    });
                }
                opts
            }
            PickerKind::CompatTool { id } => {
                let gs = self.effective_game_settings(id, cx);
                let mut opts = vec![PickerOption {
                    label: t("bigpicture.options.compat_default"),
                    subtitle: Some(t("bigpicture.options.compat_default_desc")),
                    badge: None,
                    dot: None,
                    selected: !gs.wine_version.is_set(),
                    locked: false,
                }];
                for w in self.picker_wine_builds(id) {
                    let kind_label = match w.kind {
                        WineKind::Proton => "Proton",
                        WineKind::Wine => "Wine",
                        WineKind::Crossover => "CrossOver",
                        WineKind::Toolkit => "Toolkit",
                    };
                    let selected = gs.wine_version.is_set()
                        && (gs.wine_version.bin == w.bin || gs.wine_version.name == w.name);
                    opts.push(PickerOption {
                        label: SharedString::from(w.name.clone()),
                        subtitle: None,
                        badge: Some(SharedString::new_static(kind_label)),
                        dot: None,
                        selected,
                        locked: false,
                    });
                }
                opts
            }
            PickerKind::SyncMethod { id } => {
                let cur = SyncMethod::from_settings(&self.effective_game_settings(id, cx));
                SyncMethod::ALL
                    .into_iter()
                    .map(|m| PickerOption {
                        label: m.label(),
                        subtitle: Some(m.description()),
                        badge: None,
                        dot: None,
                        selected: cur == m,
                        locked: false,
                    })
                    .collect()
            }
            PickerKind::FpsLimit { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                fps_cap_options(cur)
                    .into_iter()
                    .map(|cap| PickerOption {
                        label: match cap {
                            Some(fps) => SharedString::from(format!("{fps} FPS")),
                            None => t("bigpicture.quick.fps_uncapped"),
                        },
                        subtitle: None,
                        badge: None,
                        dot: None,
                        selected: cur == cap,
                        locked: false,
                    })
                    .collect()
            }
            PickerKind::Vsync { .. } => {
                let cur = self.perf_snapshot(cx).hud_profile.vsync;
                HudVsync::ALL
                    .into_iter()
                    .map(|v| PickerOption {
                        label: vsync_label(v),
                        subtitle: None,
                        badge: None,
                        dot: None,
                        selected: cur == v,
                        locked: false,
                    })
                    .collect()
            }
            PickerKind::SaveInterval { id } => {
                let cur = self.effective_game_settings(id, cx).ludusavi_interval;
                SAVE_INTERVALS
                    .into_iter()
                    .map(|mins| PickerOption {
                        label: save_interval_label(mins),
                        subtitle: None,
                        badge: None,
                        dot: None,
                        selected: cur == mins,
                        locked: false,
                    })
                    .collect()
            }
            PickerKind::RestoreList { id } => self
                .picker_backups(id)
                .iter()
                .map(|b| {
                    let size = irori_core::util::format_bytes(b.bytes);
                    let sub = match b
                        .comment
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        Some(comment) => SharedString::from(format!("{size} · {comment}")),
                        None => SharedString::from(size),
                    };
                    let badge = t(if b.differential {
                        "bigpicture.options.backup_diff"
                    } else {
                        "bigpicture.options.backup_full"
                    });
                    PickerOption {
                        label: format_backup_when(&b.when),
                        subtitle: Some(sub),
                        badge: Some(badge),
                        dot: None,
                        selected: false,
                        locked: b.locked,
                    }
                })
                .collect(),
            PickerKind::RestoreConfirm { .. } | PickerKind::Slider { .. } => Vec::new(),
            PickerKind::PerfChoice { row } => {
                let snap = self.perf_snapshot(cx);
                if *row == PerfChoiceRow::FpsLimit {
                    let cur = snap.hud_profile.fps_limit;
                    fps_cap_options(cur)
                        .into_iter()
                        .map(|cap| PickerOption {
                            label: match cap {
                                None => t("bigpicture.quick.fps_uncapped"),
                                Some(v) => SharedString::from(format!("{v} FPS")),
                            },
                            subtitle: None,
                            badge: None,
                            dot: None,
                            selected: cap == cur,
                            locked: false,
                        })
                        .collect()
                } else if *row == PerfChoiceRow::FgMethod {
                    let fg_status = self
                        .perf_studio
                        .as_ref()
                        .map(|s| s.frame_gen_status.clone())
                        .unwrap_or_default();
                    let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                    visible_frame_gen_methods(&fg_status, cur)
                        .into_iter()
                        .map(|m| PickerOption {
                            label: super::super::perf_studio::frame_gen_method_label(m),
                            subtitle: None,
                            badge: None,
                            dot: None,
                            selected: m == cur,
                            locked: false,
                        })
                        .collect()
                } else {
                    let cur = row.current_index(&snap);
                    row.option_labels()
                        .into_iter()
                        .enumerate()
                        .map(|(ix, label)| {
                            let subtitle = if *row == PerfChoiceRow::HudPreset {
                                STUDIO_HUD_PRESETS.get(ix).copied().map(hud_preset_desc)
                            } else if *row == PerfChoiceRow::FpsLimitMethod {
                                Some(t(if ix == 1 {
                                    "bigpicture.perf.fps_method_late_desc"
                                } else {
                                    "bigpicture.perf.fps_method_early_desc"
                                }))
                            } else {
                                None
                            };
                            PickerOption {
                                label,
                                subtitle,
                                badge: None,
                                dot: None,
                                selected: ix == cur,
                                locked: false,
                            }
                        })
                        .collect()
                }
            }
            PickerKind::QuickChoice { row } => self.quick_choice_options(*row, cx),
            PickerKind::EditorChoice { row } => self.editor_choice_options(*row),
            PickerKind::InstallChoice { row } => self.install_choice_options(*row),
            PickerKind::ShaderPackAction { .. } => vec![
                PickerOption {
                    label: t("bigpicture.perf.reinstall"),
                    subtitle: None,
                    badge: None,
                    dot: Some(c.primary),
                    selected: false,
                    locked: false,
                },
                PickerOption {
                    label: t("bigpicture.perf.uninstall_pack"),
                    subtitle: None,
                    badge: None,
                    dot: Some(c.danger),
                    selected: false,
                    locked: false,
                },
            ],
            PickerKind::OptiscalerAction => {
                let enabled = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.optiscaler_enabled == Some(true));
                vec![
                    PickerOption {
                        label: t(if enabled {
                            "bigpicture.perf.opti_disable"
                        } else {
                            "bigpicture.perf.opti_enable"
                        }),
                        subtitle: None,
                        badge: None,
                        dot: Some(if enabled { c.muted_foreground } else { c.green }),
                        selected: false,
                        locked: false,
                    },
                    PickerOption {
                        label: t("bigpicture.perf.reinstall"),
                        subtitle: None,
                        badge: None,
                        dot: Some(c.primary),
                        selected: false,
                        locked: false,
                    },
                    PickerOption {
                        label: t("bigpicture.perf.uninstall_pack"),
                        subtitle: None,
                        badge: None,
                        dot: Some(c.danger),
                        selected: false,
                        locked: false,
                    },
                ]
            }
            PickerKind::OptiscalerOverwrite { .. } => vec![
                PickerOption {
                    label: t("bigpicture.overlay.cancel"),
                    subtitle: None,
                    badge: None,
                    dot: Some(c.muted_foreground),
                    selected: false,
                    locked: false,
                },
                PickerOption {
                    label: t("bigpicture.perf.opti_overwrite_confirm"),
                    subtitle: None,
                    badge: None,
                    dot: Some(c.primary),
                    selected: false,
                    locked: false,
                },
            ],
            PickerKind::SteamApplyConfirm { exit_after } => {
                if *exit_after {
                    vec![
                        PickerOption {
                            label: t("bigpicture.perf.steam_apply_and_exit"),
                            subtitle: Some(t("bigpicture.perf.steam_confirm_close")),
                            badge: None,
                            dot: Some(c.primary),
                            selected: false,
                            locked: false,
                        },
                        PickerOption {
                            label: t("bigpicture.perf.steam_leave_unsynced"),
                            subtitle: None,
                            badge: None,
                            dot: Some(c.muted_foreground),
                            selected: false,
                            locked: false,
                        },
                        PickerOption {
                            label: t("bigpicture.uninstall.cancel"),
                            subtitle: None,
                            badge: None,
                            dot: None,
                            selected: false,
                            locked: false,
                        },
                    ]
                } else {
                    vec![
                        PickerOption {
                            label: t("bigpicture.uninstall.cancel"),
                            subtitle: None,
                            badge: None,
                            dot: None,
                            selected: false,
                            locked: false,
                        },
                        PickerOption {
                            label: t("bigpicture.perf.steam_confirm_btn"),
                            subtitle: Some(t("bigpicture.perf.steam_confirm_close")),
                            badge: None,
                            dot: Some(c.primary),
                            selected: false,
                            locked: false,
                        },
                    ]
                }
            }
            PickerKind::SwitchRunningGame { .. } => Vec::new(),
        }
    }
}
