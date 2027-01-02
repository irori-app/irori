//! Hero header and integrated contextual recorder footer for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
    rems,
};
use irori_services_media_tuning::{Recorder, ReplayInfo};
use irori_settings_schema::settings::ReplaySettings;
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::icon_halo;
use irori_ui::{Route, UiColors, backend, navigate};

use irori_ui::settings_widgets::{
    ConfirmDialogSpec, group_panel, label_with_tooltip, muted, open_confirm_dialog,
};

use super::{FLATHUB_URL, ReplayPanel, inset_bg};

impl ReplayPanel {
    pub(super) fn render_hero(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        recording: Option<&ReplayInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let is_live = recording.is_some();
        let mib = irori_services_media_tuning::replay::buffer_mib(settings);
        let high_ram = settings.storage != "disk" && mib >= 1024;
        let overrides = self.override_count(settings, defaults, cx);
        let global_enabled_changed = self.game.is_none()
            && self.show_changed_markers(cx)
            && settings.enabled != defaults.enabled;

        let halo_color = if is_live {
            c.success
        } else if settings.enabled {
            c.primary
        } else if matches!(self.recorder, Some(None)) {
            c.warning
        } else {
            c.muted
        };

        let subtitle = if let Some(rec) = recording {
            Some(t_args(
                "settings.replay.recording_live_sub",
                &[("title", &rec.title)],
            ))
        } else if settings.enabled {
            let storage_word = if settings.storage == "disk" {
                t("settings.option.replay_storage.disk")
            } else {
                t("settings.option.replay_storage.ram")
            };
            Some(
                format!(
                    "{} · {} FPS · ~{} · {}",
                    Self::format_duration(settings.seconds),
                    settings.fps,
                    Self::format_size(mib),
                    storage_word
                )
                .into(),
            )
        } else {
            Some(t("settings.replay.off_sub"))
        };

        let missing_pill = (matches!(self.recorder, Some(None)) && !self.installing).then(|| {
            Pill::tonal(
                t("settings.replay.recorder_missing_pill"),
                PillTone::Warning,
            )
        });

        let status_pill = recording.map(|rec| {
            let text = t_args(
                "settings.replay.recording_pill",
                &[
                    ("duration", &Self::format_duration(rec.seconds)),
                    ("fps", &rec.settings.fps.to_string()),
                ],
            );
            Pill::tonal(text, PillTone::Success)
        });
        let game = self.game.is_some();
        let reset_btn = (overrides > 0).then(|| {
            let mut btn = CapsuleBtn::outline(
                "replay-reset-all",
                t_args(
                    if game {
                        "settings.replay.inherit_count"
                    } else {
                        "settings.replay.reset_count"
                    },
                    &[("count", &overrides.to_string())],
                ),
            );
            btn.size = Size::XSmall;
            btn.icon = Some(IconName::RotateCcw);
            btn.debug_id = Some("replay-reset-all".into());
            btn.on_click = Some(Box::new(cx.listener(|this, _, w, cx| {
                this.confirm_reset(w, cx);
            })));
            btn
        });

        let master = Switch::new("replay-master")
            .accessibility_label(t("settings.field.replay_enabled.label"))
            .checked(settings.enabled)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.update_replay(|r| r.enabled = *checked, cx);
            }));

        let head = h_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_3()
            .items_center()
            .justify_between()
            .flex_wrap()
            .when(settings.enabled, |d| d.bg(c.info.opacity(0.07)))
            .when(global_enabled_changed, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(13.))
                    .gap_3()
                    .items_center()
                    .child(icon_halo(
                        IconName::Clapperboard,
                        halo_color,
                        rems(2.25),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(label_with_tooltip(
                                t("settings.field.replay_enabled.label"),
                                Some((
                                    "iroriReplay.enabled".into(),
                                    t("settings.field.replay_enabled.tip"),
                                )),
                                c.muted,
                            ))
                            .when_some(subtitle, |col, sub| {
                                col.child(
                                    muted(sub, cx)
                                        .text_xs()
                                        .min_w_0()
                                        .when(high_ram && settings.enabled && !is_live, |d| {
                                            d.text_color(c.warn_fg)
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(missing_pill)
                    .children(status_pill)
                    .when(game && overrides > 0, |row| {
                        row.child(Pill::neutral(t("settings.game.changed.custom_panel")))
                    })
                    .children(reset_btn)
                    .child(master),
            );

        v_flex()
            .gap_3()
            .child(
                group_panel(cx)
                    .child(head)
                    .child(self.render_recorder_footer(cx)),
            )
            .child(self.replay_actions(settings, recording, cx))
            .into_any_element()
    }

    fn confirm_reset(&self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "replay-restore",
                icon: IconName::RotateCcw,
                title: t("settings.field.replay_enabled.label"),
                description: if self.game.is_some() {
                    t("settings.replay.confirm_inherit")
                } else {
                    t("settings.replay.confirm_reset")
                },
                confirm_label: t("settings.backup.restore"),
                danger: false,
            },
            move |w, cx| {
                if let Some(panel) = panel.upgrade() {
                    panel.update(cx, |this, cx| this.reset_all_overrides(w, cx));
                }
            },
            window,
            cx,
        );
    }

    fn replay_actions(
        &self,
        settings: &ReplaySettings,
        recording: Option<&ReplayInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut open = CapsuleBtn::outline("replay-open-clips", t("settings.replay.open_folder"));
        open.debug_id = Some("replay-open-clips".into());
        open.size = Size::XSmall;
        open.icon = Some(IconName::FolderOpen);
        let live = recording.cloned();
        let configured = settings.clone();
        open.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
            use irori_services_media_tuning::replay::{clips_root, game_folder};
            let folder = if let Some(live) = &live {
                game_folder(&clips_root(&live.settings), &live.title)
            } else {
                let root = clips_root(&configured);
                if let Some(game) = this.game.as_ref().and_then(|id| backend(cx).game(id)) {
                    game_folder(&root, &game.title)
                } else {
                    root
                }
            };
            this.open_clips_folder(folder, w, cx);
        })));
        h_flex()
            .flex_wrap()
            .gap_2()
            .when(self.game.is_some(), |row| {
                let mut link =
                    CapsuleBtn::ghost("replay-open-defaults", t("settings.replay.view_defaults"));
                link.icon = Some(IconName::ArrowRight);
                link.size = Size::XSmall;
                link.debug_id = Some("replay-open-defaults".into());
                link.on_click = Some(Box::new(|_, _, cx| {
                    navigate(Route::Settings("game-defaults/replay".into()), cx);
                }));
                row.child(link)
            })
            .child(open)
            .when(recording.is_some(), |row| {
                let mut save =
                    CapsuleBtn::primary("replay-save-now", t("settings.replay.save_now"));
                save.icon = Some(IconName::Clapperboard);
                save.debug_id = Some("replay-save-now".into());
                save.on_click = Some(Box::new(
                    cx.listener(|this, _, _, cx| this.save_clip_now(cx)),
                ));
                row.child(save)
            })
            .into_any_element()
    }

    fn render_recorder_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let muted_bg = cx.theme().muted;
        let success = legible(c.success, &[muted_bg], ICON_CONTRAST, cx);
        let warning = legible(c.warning, &[muted_bg], ICON_CONTRAST, cx);

        let mut refresh_btn = CapsuleBtn::icon_only(
            "replay-recorder-refresh",
            IconName::RefreshCw,
            t("settings.common.refresh"),
        );
        refresh_btn.size = Size::XSmall;
        refresh_btn.compact = false;
        refresh_btn.disabled = self.installing;
        refresh_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| this.detect(cx))));

        let shell = div()
            .w_full()
            .px_4()
            .py_2p5()
            .bg(inset_bg(cx))
            .border_t_1()
            .border_color(c.hairline);

        if self.installing {
            let status_text = self
                .install_status
                .clone()
                .unwrap_or_else(|| t("settings.replay.installing"));
            let mut cancel =
                CapsuleBtn::outline("replay-install-cancel", t("settings.common.cancel"));
            cancel.size = Size::XSmall;
            cancel.on_click = Some(Box::new(
                cx.listener(|this, _, _, cx| this.cancel_install(cx)),
            ));
            return shell
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::LoaderCircle)
                                        .small()
                                        .text_color(c.primary),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .flex_shrink_0()
                                        .child(t("settings.replay.installing")),
                                )
                                .child(
                                    muted(status_text, cx)
                                        .text_xs()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate(),
                                ),
                        )
                        .child(cancel),
                )
                .into_any_element();
        }

        match &self.recorder {
            None => shell
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(IconName::LoaderCircle)
                                .small()
                                .text_color(c.muted),
                        )
                        .child(muted(t("settings.replay.looking"), cx).text_xs()),
                )
                .into_any_element(),

            Some(Some((recorder, info))) => {
                let source: SharedString = match recorder {
                    Recorder::Flatpak => SharedString::from("Flatpak"),
                    Recorder::Native(path) => path.display().to_string().into(),
                };
                let title = match &info.version {
                    Some(version) => format!("gpu-screen-recorder {version}").into(),
                    None => t("settings.replay.found"),
                };
                shell
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::CircleCheck)
                                            .small()
                                            .text_color(success),
                                    )
                                    .child(div().text_xs().font_medium().child(title))
                                    .child(
                                        div()
                                            .max_w_56()
                                            .overflow_hidden()
                                            .child(Pill::neutral(source)),
                                    )
                                    .children(
                                        codec_summary_badges(&info.codecs)
                                            .into_iter()
                                            .map(Pill::neutral),
                                    ),
                            )
                            .child(refresh_btn),
                    )
                    .into_any_element()
            }

            Some(None) => {
                let can_install = self.can_install_flatpak == Some(true);
                let desc = if can_install {
                    t("settings.replay.install_user_desc")
                } else {
                    t("settings.replay.no_flatpak_desc")
                };

                shell
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .gap_2p5()
                                    .child(
                                        Icon::new(IconName::TriangleAlert)
                                            .small()
                                            .text_color(warning)
                                            .mt_0p5(),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(label_with_tooltip(
                                                        SharedString::new_static(
                                                            "gpu-screen-recorder",
                                                        ),
                                                        Some(("replay-install-tip".into(), desc)),
                                                        c.muted,
                                                    ))
                                                    .when(can_install, |r| {
                                                        r.child(Pill::neutral(t(
                                                            "settings.replay.flatpak_user_badge",
                                                        )))
                                                    }),
                                            )
                                            .when_some(self.install_error.clone(), |col, err| {
                                                col.child(
                                                    h_flex()
                                                        .gap_1()
                                                        .items_center()
                                                        .text_xs()
                                                        .text_color(c.danger_fg)
                                                        .child(
                                                            Icon::new(IconName::CircleAlert)
                                                                .xsmall(),
                                                        )
                                                        .child(err),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .when(can_install, |actions| {
                                        let mut btn = CapsuleBtn::primary(
                                            "replay-install",
                                            t("settings.common.install"),
                                        );
                                        btn.debug_id =
                                            Some(SharedString::new_static("replay-install"));
                                        btn.icon = Some(IconName::Download);
                                        btn.on_click =
                                            Some(Box::new(cx.listener(|this, _, w, cx| {
                                                this.install_recorder(w, cx);
                                            })));
                                        actions.child(btn)
                                    })
                                    .when(!can_install || self.install_error.is_some(), |actions| {
                                        let mut btn = CapsuleBtn::outline(
                                            "replay-flathub",
                                            t("settings.replay.open_flathub"),
                                        );
                                        btn.size = Size::XSmall;
                                        btn.icon = Some(IconName::ExternalLink);
                                        btn.on_click =
                                            Some(Box::new(|_, _, cx| cx.open_url(FLATHUB_URL)));
                                        actions.child(btn)
                                    })
                                    .child(refresh_btn),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}

fn codec_summary_badges(codecs: &[String]) -> Vec<SharedString> {
    [
        (codecs.iter().any(|c| c == "h264"), "H.264"),
        (codecs.iter().any(|c| c == "hevc"), "HEVC"),
        (codecs.iter().any(|c| c == "av1"), "AV1"),
        (
            codecs.iter().any(|c| c == "hevc_hdr" || c == "av1_hdr"),
            "HDR",
        ),
    ]
    .into_iter()
    .filter(|&(ok, _)| ok)
    .map(|(_, label)| SharedString::new_static(label))
    .collect()
}
