//! Hero header and integrated contextual recorder footer for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px, rems,
};
use irori_core::settings::ReplaySettings;
use irori_services::{Recorder, ReplayInfo};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::widgets::{
    CAPSULE_RADIUS, group_panel, label_with_tooltip, muted, neutral_pill_tag, semantic_pill_tag,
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
        let theme = cx.theme();
        let installed = matches!(self.recorder, Some(Some(_)));
        let is_live = recording.is_some() && settings.enabled;
        let mib = irori_services::replay::buffer_mib(settings);
        let high_ram = settings.storage != "disk" && mib >= 1024;
        let overrides = self.override_count(settings, defaults, cx);
        let global_enabled_changed = self.game.is_none()
            && self.show_changed_markers(cx)
            && settings.enabled != defaults.enabled;

        let halo_color = if is_live {
            theme.success
        } else if settings.enabled {
            theme.primary
        } else if matches!(self.recorder, Some(None)) {
            theme.warning
        } else {
            theme.muted_foreground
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
            semantic_pill_tag(
                t("settings.replay.recorder_missing_pill"),
                theme.warning,
                cx,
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
                Some(semantic_pill_tag(text, theme.success, cx).into_any_element())
            } else if settings.enabled {
                let storage_word = if settings.storage == "disk" {
                    t("settings.option.replay_storage.disk")
                } else {
                    t("settings.option.replay_storage.ram")
                };
                let summary = format!(
                    "{} · {} FPS · ~{} {}",
                    Self::format_duration(settings.seconds),
                    settings.fps,
                    Self::format_size(mib),
                    storage_word
                );
                if high_ram {
                    Some(semantic_pill_tag(summary, theme.warning, cx).into_any_element())
                } else {
                    Some(neutral_pill_tag(summary, cx).into_any_element())
                }
            } else {
                None
            };

        let reset_btn = (overrides > 0).then(|| {
            Button::new("replay-reset-all")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(t_args(
                    "settings.replay.reset_count",
                    &[("count", &overrides.to_string())],
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_all_overrides(window, cx);
                }))
        });

        let show_master_rail = settings.enabled || !matches!(self.recorder, Some(None));
        let master_rail = show_master_rail.then(|| {
            h_flex()
                .p(px(2.0))
                .gap_0p5()
                .rounded(CAPSULE_RADIUS)
                .bg(inset_bg(cx))
                .border_1()
                .border_color(hairline_color(cx))
                .child(
                    Button::new("replay-master-off")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .selected(!settings.enabled)
                        .label(t("settings.preview.off"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_replay(|r| r.enabled = false, cx);
                        })),
                )
                .child(
                    Button::new("replay-master-on")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .selected(settings.enabled)
                        .label(t("settings.common.on"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_replay(|r| r.enabled = true, cx);
                        })),
                )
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
                d.bg(theme.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(theme.warning)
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
                                theme.muted_foreground,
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

        let footer = self.render_recorder_footer(settings, recording, installed, cx);

        group_panel(cx).child(head).child(footer).into_any_element()
    }

    fn render_recorder_footer(
        &self,
        settings: &ReplaySettings,
        recording: Option<&ReplayInfo>,
        _installed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let bg = theme.muted;
        let fill = inset_bg(cx);
        let muted_fg = theme.muted_foreground;
        let success = legible(theme.success, &[bg], ICON_CONTRAST, cx);
        let warning = legible(theme.warning, &[bg], ICON_CONTRAST, cx);
        let danger = legible(theme.danger, &[bg], TEXT_CONTRAST, cx);

        let refresh_btn = Button::new("replay-recorder-refresh")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RefreshCw)
            .tooltip(t("settings.common.refresh"))
            .disabled(self.installing)
            .on_click(cx.listener(|this, _, _, cx| this.detect(cx)));

        let shell = div()
            .w_full()
            .px_4()
            .py_2p5()
            .bg(fill)
            .border_t_1()
            .border_color(hairline_color(cx));

        if self.installing {
            let status_text = self
                .install_status
                .clone()
                .unwrap_or_else(|| t("settings.replay.installing"));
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
                                        .text_color(theme.primary),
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
                        .child(
                            Button::new("replay-install-cancel")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_install(cx))),
                        ),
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
                                .text_color(muted_fg),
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
                let codec_badges: Vec<SharedString> = codec_summary_badges(&info.codecs);
                let folder = irori_services::replay::clips_root(settings);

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
                                            .child(neutral_pill_tag(source, cx)),
                                    )
                                    .children(
                                        codec_badges
                                            .into_iter()
                                            .map(|badge| neutral_pill_tag(badge, cx)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .when(recording.is_some(), |r| {
                                        r.child(
                                            Button::new("replay-save-now")
                                                .primary()
                                                .xsmall()
                                                .rounded(CAPSULE_RADIUS)
                                                .icon(IconName::Clapperboard)
                                                .label(t("settings.replay.save_now"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_clip_now(cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("replay-open-clips")
                                            .outline()
                                            .xsmall()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::FolderOpen)
                                            .label(t("settings.replay.open_folder"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_clips_folder(folder.clone(), cx);
                                            })),
                                    )
                                    .child(refresh_btn),
                            ),
                    )
                    .into_any_element()
            }

            Some(None) => {
                let can_install = self.can_install_flatpak == Some(true);
                let install_error = self.install_error.clone();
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
                                                        Some((
                                                            "replay-install-tip".into(),
                                                            desc.clone(),
                                                        )),
                                                        muted_fg,
                                                    ))
                                                    .when(can_install, |r| {
                                                        r.child(neutral_pill_tag(
                                                            t("settings.replay.flatpak_user_badge"),
                                                            cx,
                                                        ))
                                                    }),
                                            )
                                            .when_some(install_error, |col, err| {
                                                col.child(
                                                    h_flex()
                                                        .gap_1()
                                                        .items_center()
                                                        .text_xs()
                                                        .text_color(danger)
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
                                        actions.child(
                                            Button::new("replay-install")
                                                .debug_selector(|| "replay-install".into())
                                                .primary()
                                                .small()
                                                .rounded(CAPSULE_RADIUS)
                                                .icon(IconName::Download)
                                                .label(t("settings.common.install"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.install_recorder(window, cx);
                                                })),
                                        )
                                    })
                                    .when(!can_install || self.install_error.is_some(), |actions| {
                                        actions.child(
                                            Button::new("replay-flathub")
                                                .outline()
                                                .xsmall()
                                                .rounded(CAPSULE_RADIUS)
                                                .icon(IconName::ExternalLink)
                                                .label(t("settings.replay.open_flathub"))
                                                .on_click(|_, _, cx| cx.open_url(FLATHUB_URL)),
                                        )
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
    let mut out = Vec::new();
    if codecs.iter().any(|c| c == "h264") {
        out.push("H.264".into());
    }
    if codecs.iter().any(|c| c == "hevc") {
        out.push("HEVC".into());
    }
    if codecs.iter().any(|c| c == "av1") {
        out.push("AV1".into());
    }
    if codecs.iter().any(|c| c == "hevc_hdr" || c == "av1_hdr") {
        out.push("HDR".into());
    }
    out
}
