//! Global-only RTSS management tab (`HudTab::Rtss`) and compact collapsed card
//! rendered when Global HUD is Off on Windows.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, PathPromptOptions,
    SharedString, Styled as _, Window, div,
};
use irori_core::{HudBackend, RtssDetectionLevel, RtssSource};
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, field_row, group_heading,
    group_panel, neutral_pill_tag, semantic_pill_tag,
};

use super::rtss_banner::RtssOpState;
use super::{HudPanel, HudPanelScope};

impl HudPanel {
    fn choose_system_rtss_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.hud.rtss.system_path_label")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let folder = dir.to_string_lossy().to_string();
                if let Err(err) = this.update_in(cx, |this, window, cx| {
                    if let Err(save_err) = irori_ui::backend(cx).set_rtss_custom_system_path(folder)
                    {
                        tracing::warn!(%save_err, "failed to save custom rtss system path");
                    }
                    this.edit_rtss(window, cx, |r| {
                        r.source = RtssSource::System;
                    });
                }) {
                    tracing::debug!(%err, "rtss folder picker panel dropped");
                }
            }
        })
        .detach();
    }

    /// Global-only 4th tab (`RTSS`) for source, version/updates, detection
    /// level, stealth mode, and inline-confirmed removal.
    pub(super) fn render_rtss_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let border = hairline_color(cx);
        let rtss = &self.global.rtss;
        let st = &self.rtss.status;

        let source_choice = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("hud-rtss-source-managed".into()),
                    debug_id: "hud-rtss-source-managed".into(),
                    label: t("settings.hud.rtss.source_managed"),
                    tooltip: None,
                    selected: rtss.source == RtssSource::Managed,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_rtss(window, cx, |r| r.source = RtssSource::Managed);
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("hud-rtss-source-system".into()),
                    debug_id: "hud-rtss-source-system".into(),
                    label: t("settings.hud.rtss.source_system"),
                    tooltip: None,
                    selected: rtss.source == RtssSource::System,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_rtss(window, cx, |r| r.source = RtssSource::System);
                    })),
                },
            ],
            false,
            cx,
        );

        let source_row = field_row(
            RowState {
                label: t("settings.hud.rtss.source_label"),
                tooltip: Some((
                    SharedString::new_static("hud-rtss-source-tip"),
                    t("settings.hud.rtss.source_help"),
                )),
                ..Default::default()
            },
            source_choice,
            cx,
        );

        let system_path_row =
            (rtss.source == RtssSource::System).then(|| self.render_rtss_system_path_row(cx));
        let version_row = self.render_rtss_version_row(cx);

        let auto_update_row = (rtss.source == RtssSource::Managed).then(|| {
            field_row(
                RowState {
                    label: t("settings.hud.rtss.auto_update_label"),
                    tooltip: Some((
                        SharedString::new_static("hud-rtss-auto-update-tip"),
                        t("settings.hud.rtss.auto_update_help"),
                    )),
                    ..Default::default()
                },
                Switch::new("hud-rtss-auto-update")
                    .checked(rtss.auto_update)
                    .accessibility_label(t("settings.hud.rtss.auto_update_label"))
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.edit_rtss(window, cx, |r| r.auto_update = *on);
                    }))
                    .into_any_element(),
                cx,
            )
        });

        let detection_choice = capsule_choice(
            [
                (
                    "hud-rtss-det-low",
                    RtssDetectionLevel::Low,
                    t("settings.hud.rtss.detection_low"),
                ),
                (
                    "hud-rtss-det-medium",
                    RtssDetectionLevel::Medium,
                    t("settings.hud.rtss.detection_medium"),
                ),
                (
                    "hud-rtss-det-high",
                    RtssDetectionLevel::High,
                    t("settings.hud.rtss.detection_high"),
                ),
            ]
            .into_iter()
            .map(|(id, level, label)| SegmentedOption {
                id: ElementId::Name(id.into()),
                debug_id: id.into(),
                label,
                tooltip: None,
                selected: rtss.detection_level == level,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.edit_rtss(window, cx, |r| r.detection_level = level);
                })),
            }),
            false,
            cx,
        );

        let detection_row = field_row(
            RowState {
                label: t("settings.hud.rtss.detection_label"),
                tooltip: Some((
                    SharedString::new_static("hud-rtss-detection-tip"),
                    t("settings.hud.rtss.detection_help"),
                )),
                ..Default::default()
            },
            detection_choice,
            cx,
        );

        let stealth_row = field_row(
            RowState {
                label: t("settings.hud.rtss.stealth_label"),
                tooltip: Some((
                    SharedString::new_static("hud-rtss-stealth-tip"),
                    t("settings.hud.rtss.stealth_help"),
                )),
                ..Default::default()
            },
            Switch::new("hud-rtss-stealth")
                .checked(rtss.stealth_mode)
                .accessibility_label(t("settings.hud.rtss.stealth_label"))
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    this.edit_rtss(window, cx, |r| r.stealth_mode = *on);
                }))
                .into_any_element(),
            cx,
        );

        let remove_row = st
            .managed_installed
            .then(|| self.render_rtss_remove_row(cx));

        let mut panel = group_panel(cx).child(source_row);
        if let Some(row) = system_path_row {
            panel = panel.child(div().border_t_1().border_color(border).child(row));
        }
        panel = panel.child(div().border_t_1().border_color(border).child(version_row));
        if let Some(row) = auto_update_row {
            panel = panel.child(div().border_t_1().border_color(border).child(row));
        }
        panel = panel
            .child(div().border_t_1().border_color(border).child(detection_row))
            .child(div().border_t_1().border_color(border).child(stealth_row));
        if let Some(row) = remove_row {
            panel = panel.child(div().border_t_1().border_color(border).child(row));
        }

        v_flex()
            .w_full()
            .child(group_heading(t("settings.hud.tab.rtss"), cx))
            .child(panel)
            .into_any_element()
    }

    fn render_rtss_system_path_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, mono_font) = {
            let th = cx.theme();
            (th.muted_foreground, th.mono_font_family.clone())
        };
        let st = &self.rtss.status;
        let path_display: SharedString = if !st.custom_system_path.trim().is_empty() {
            SharedString::from(st.custom_system_path.clone())
        } else if let Some(p) = st.system_path.as_ref() {
            SharedString::from(p.display().to_string())
        } else {
            t("settings.hud.rtss.system_path_not_found")
        };
        let has_custom = !st.custom_system_path.trim().is_empty();
        let controls = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_family(mono_font)
                    .text_color(muted_fg)
                    .truncate()
                    .child(path_display),
            )
            .child(
                Button::new("hud-rtss-browse-system")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .label(t("settings.hud.rtss.browse"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_system_rtss_folder(window, cx);
                    })),
            )
            .when(has_custom, |row| {
                row.child(
                    Button::new("hud-rtss-reset-system-path")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .tooltip(t("settings.hud.rtss.system_path_auto"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Err(err) =
                                irori_ui::backend(cx).set_rtss_custom_system_path(String::new())
                            {
                                tracing::warn!(%err, "failed to clear custom rtss system path");
                            }
                            this.edit_rtss(window, cx, |_| {});
                        })),
                )
            });
        field_row(
            RowState {
                label: t("settings.hud.rtss.system_path_label"),
                ..Default::default()
            },
            controls.into_any_element(),
            cx,
        )
        .into_any_element()
    }

    fn render_rtss_version_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let (success, warning) = {
            let th = cx.theme();
            (th.success, th.warning)
        };
        let rtss = &self.global.rtss;
        let st = &self.rtss.status;
        let busy = self.rtss.has_active_work();
        let installing = matches!(self.rtss.op, RtssOpState::Installing { .. });
        let version_badge = if installing {
            neutral_pill_tag(t("settings.hud.rtss.installing"), cx)
        } else if !st.installed {
            semantic_pill_tag(t("settings.hud.rtss.not_installed"), warning, cx)
        } else if st.update_available && rtss.source == RtssSource::Managed {
            semantic_pill_tag(
                t_args(
                    "settings.hud.rtss.update_desc",
                    &[("version", st.latest_version.as_str())],
                ),
                warning,
                cx,
            )
        } else {
            let ver = if st.installed_version.is_empty() {
                t("settings.hud.rtss.status_ready")
            } else {
                SharedString::from(format!("v{}", st.installed_version))
            };
            semantic_pill_tag(ver, success, cx)
        };

        let checking = matches!(self.rtss.op, RtssOpState::CheckingUpdate);
        let version_action = if installing {
            None
        } else if !st.installed && rtss.source == RtssSource::Managed {
            Some(
                Button::new("hud-rtss-tab-install")
                    .primary()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.install"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_rtss_install(window, cx);
                    })),
            )
        } else if st.update_available && rtss.source == RtssSource::Managed {
            Some(
                Button::new("hud-rtss-tab-update")
                    .primary()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.update"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_rtss_install(window, cx);
                    })),
            )
        } else if rtss.source == RtssSource::Managed {
            Some(
                Button::new("hud-rtss-tab-check")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RefreshCw)
                    .loading(checking)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.check_updates"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_rtss_update_manual(window, cx);
                    })),
            )
        } else {
            Some(
                Button::new("hud-rtss-tab-recheck")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RefreshCw)
                    .label(t("settings.hud.rtss.recheck"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_rtss_status(cx);
                    })),
            )
        };

        field_row(
            RowState {
                label: t("settings.hud.rtss.version_label"),
                ..Default::default()
            },
            h_flex()
                .items_center()
                .gap_2()
                .child(version_badge)
                .children(version_action)
                .into_any_element(),
            cx,
        )
        .into_any_element()
    }

    fn render_rtss_remove_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.rtss.has_active_work();
        let controls = if self.rtss.confirm_remove {
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("hud-rtss-remove-confirm")
                        .danger()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .disabled(busy)
                        .label(t("settings.hud.rtss.confirm_remove"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.remove_managed_rtss(window, cx);
                        })),
                )
                .child(
                    Button::new("hud-rtss-remove-cancel")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.hud.rtss.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.rtss.confirm_remove = false;
                            cx.notify();
                        })),
                )
        } else {
            h_flex().child(
                Button::new("hud-rtss-remove")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Trash)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.remove"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rtss.confirm_remove = true;
                        cx.notify();
                    })),
            )
        };
        field_row(
            RowState {
                label: t("settings.hud.rtss.remove_label"),
                ..Default::default()
            },
            controls.into_any_element(),
            cx,
        )
        .into_any_element()
    }

    /// Compact RTSS card shown below `Mode` when Global HUD is Off on Windows
    /// so headless FPS-cap users can still install, update, or switch RTSS.
    pub(super) fn render_rtss_collapsed_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::Rtss || !matches!(self.scope, HudPanelScope::Global) {
            return None;
        }
        let border = hairline_color(cx);
        let (success, warning) = {
            let th = cx.theme();
            (th.success, th.warning)
        };
        let rtss = &self.global.rtss;
        let st = &self.rtss.status;
        let busy = self.rtss.has_active_work();

        let installing = matches!(self.rtss.op, RtssOpState::Installing { .. });
        let status_pill = if installing {
            neutral_pill_tag(t("settings.hud.rtss.installing"), cx)
        } else if !st.installed {
            semantic_pill_tag(t("settings.hud.rtss.not_installed"), warning, cx)
        } else if !st.installed_version.is_empty() {
            semantic_pill_tag(
                SharedString::from(format!("v{}", st.installed_version)),
                success,
                cx,
            )
        } else {
            neutral_pill_tag(t("settings.hud.rtss.status_ready"), cx)
        };

        let action_btn = if installing {
            None
        } else if !st.installed && rtss.source == RtssSource::Managed {
            Some(
                Button::new("hud-rtss-collapsed-install")
                    .primary()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.install"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_rtss_install(window, cx);
                    })),
            )
        } else if st.update_available && rtss.source == RtssSource::Managed {
            Some(
                Button::new("hud-rtss-collapsed-update")
                    .primary()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.update"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_rtss_install(window, cx);
                    })),
            )
        } else {
            Some(
                Button::new("hud-rtss-collapsed-check")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RefreshCw)
                    .disabled(busy)
                    .label(t("settings.hud.rtss.check_updates"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_rtss_update_manual(window, cx);
                    })),
            )
        };

        let source_choice = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("hud-rtss-col-managed".into()),
                    debug_id: "hud-rtss-col-managed".into(),
                    label: t("settings.hud.rtss.source_managed"),
                    tooltip: None,
                    selected: rtss.source == RtssSource::Managed,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_rtss(window, cx, |r| r.source = RtssSource::Managed);
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("hud-rtss-col-system".into()),
                    debug_id: "hud-rtss-col-system".into(),
                    label: t("settings.hud.rtss.source_system"),
                    tooltip: None,
                    selected: rtss.source == RtssSource::System,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_rtss(window, cx, |r| r.source = RtssSource::System);
                    })),
                },
            ],
            false,
            cx,
        );

        let panel = group_panel(cx)
            .child(field_row(
                RowState {
                    label: t("settings.hud.rtss.collapsed_title"),
                    ..Default::default()
                },
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(status_pill)
                    .children(action_btn)
                    .into_any_element(),
                cx,
            ))
            .child(div().border_t_1().border_color(border).child(field_row(
                RowState {
                    label: t("settings.hud.rtss.source_label"),
                    ..Default::default()
                },
                source_choice,
                cx,
            )));

        Some(
            v_flex()
                .w_full()
                .child(group_heading(t("settings.hud.tab.rtss"), cx))
                .child(panel)
                .into_any_element(),
        )
    }
}
