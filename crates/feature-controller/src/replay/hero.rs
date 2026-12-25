//! Hero header and integrated contextual recorder footer for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_core::settings::ReplaySettings;
use irori_services_media_tuning::{Recorder, ReplayInfo};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::icon_halo;

use irori_ui::settings_widgets::{CAPSULE_RADIUS, group_panel, label_with_tooltip, muted};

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
        let installed = matches!(self.recorder, Some(Some(_)));
        let is_live = recording.is_some() && settings.enabled;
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

        let subtitle: Option<SharedString> =
            if let Some(rec) = recording.filter(|_| settings.enabled) {
                Some(t_args(
                    "settings.replay.recording_live_sub",
                    &[("title", &rec.title)],
                ))
            } else if !settings.enabled && installed {
                Some(t("settings.replay.off_sub"))
            } else {
                None
            };

        let missing_pill = (matches!(self.recorder, Some(None)) && !self.installing).then(|| {
            Pill::tonal(
                t("settings.replay.recorder_missing_pill"),
                PillTone::Warning,
            )
        });

        let status_pill: Option<AnyElement> =
            if let Some(rec) = recording.filter(|_| settings.enabled) {
                let text = t_args(
                    "settings.replay.recording_pill",
                    &[
                        ("duration", &Self::format_duration(rec.seconds)),
                        ("fps", &rec.settings.fps.to_string()),
                    ],
                );
                Some(Pill::tonal(text, PillTone::Success).into_any_element())
            } else if settings.enabled {
                let storage_word = if settings.storage == "disk" {
                    t("settings.option.replay_storage.disk")
                } else {
                    t("settings.option.replay_storage.ram")
                };
                let summary: SharedString = format!(
                    "{} · {} FPS · ~{} {}",
                    Self::format_duration(settings.seconds),
                    settings.fps,
                    Self::format_size(mib),
                    storage_word
                )
                .into();
                Some(if high_ram {
                    Pill::tonal(summary, PillTone::Warning).into_any_element()
                } else {
                    Pill::neutral(summary).into_any_element()
                })
            } else {
                None
            };

        let reset_btn = (overrides > 0).then(|| {
            let mut btn = CapsuleBtn::outline(
                "replay-reset-all",
                t_args(
                    "settings.replay.reset_count",
                    &[("count", &overrides.to_string())],
                ),
            );
            btn.size = Size::XSmall;
            btn.icon = Some(IconName::RotateCcw);
            btn.on_click = Some(Box::new(cx.listener(|this, _, w, cx| {
                this.reset_all_overrides(w, cx);
            })));
            btn
        });

        let master_rail = (settings.enabled || !matches!(self.recorder, Some(None))).then(|| {
            let mk = |id: &'static str, label: SharedString, on: bool, cx: &mut Context<Self>| {
                let mut btn = CapsuleBtn::ghost(id, label);
                btn.size = Size::XSmall;
                btn.toggled = Some(settings.enabled == on);
                btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.update_replay(|r| r.enabled = on, cx);
                })));
                btn
            };
            h_flex()
                .p(px(2.0))
                .gap_0p5()
                .rounded(CAPSULE_RADIUS)
                .bg(inset_bg(cx))
                .border_1()
                .border_color(c.hairline)
                .child(mk(
                    "replay-master-off",
                    t("settings.preview.off"),
                    false,
                    cx,
                ))
                .child(mk("replay-master-on", t("settings.common.on"), true, cx))
        });

        let head = h_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_3()
            .items_center()
            .justify_between()
            .flex_wrap()
            .when(global_enabled_changed, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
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
                                col.child(muted(sub, cx).text_xs().min_w_0().truncate())
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(missing_pill)
                    .children(status_pill)
                    .children(reset_btn)
                    .children(master_rail),
            );

        group_panel(cx)
            .child(head)
            .children(matches!(self.recorder, Some(None)).then(|| {
                muted(t("settings.replay.off_sub"), cx)
                    .text_sm()
                    .px_4()
                    .pb_2()
            }))
            .child(self.render_recorder_footer(settings, recording, cx))
            .into_any_element()
    }

    fn render_recorder_footer(
        &self,
        settings: &ReplaySettings,
        recording: Option<&ReplayInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                let folder = irori_services_media_tuning::replay::clips_root(settings);
                let mut open_btn =
                    CapsuleBtn::outline("replay-open-clips", t("settings.replay.open_folder"));
                open_btn.size = Size::XSmall;
                open_btn.icon = Some(IconName::FolderOpen);
                open_btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.open_clips_folder(folder.clone(), cx);
                })));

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
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .when(recording.is_some(), |r| {
                                        let mut save = CapsuleBtn::primary(
                                            "replay-save-now",
                                            t("settings.replay.save_now"),
                                        );
                                        save.size = Size::XSmall;
                                        save.icon = Some(IconName::Clapperboard);
                                        save.on_click =
                                            Some(Box::new(cx.listener(|this, _, _, cx| {
                                                this.save_clip_now(cx);
                                            })));
                                        r.child(save)
                                    })
                                    .child(open_btn)
                                    .child(refresh_btn),
                            ),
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
