//! Dedicated top banner for an Irori self-update on the unified Downloads page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_services::SelfInstall;
use irori_ui::app_update::{
    can_install, can_run_in_terminal, install_update, restart_into_update, run_update_in_terminal,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::DownloadsView;
use super::pill_btn;

impl DownloadsView {
    /// Dedicated top banner for an Irori self-update (kept apart from
    /// "Update all" because applying it restarts the app).
    pub(in crate::downloads) fn render_irori(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let model = models(cx).app_update.read(cx);
        let status = model.status.clone();
        let restarting = model.restarting;
        let show = status.has_update()
            || matches!(
                status.install,
                SelfInstall::Downloading { .. }
                    | SelfInstall::Failed { .. }
                    | SelfInstall::RolledBack { .. }
            );
        if !show {
            return None;
        }

        let version = match &status.install {
            SelfInstall::Ready { version } => Some(version.clone()),
            _ => status
                .available
                .as_ref()
                .filter(|_| status.kind.can_check_manually())
                .map(|r| r.version.clone())
                .or_else(|| match &status.install {
                    SelfInstall::RolledBack { version } => Some(version.clone()),
                    _ => None,
                }),
        }?;
        let url = status
            .available
            .as_ref()
            .filter(|r| r.version == version)
            .map(|r| r.url.clone())
            .unwrap_or_else(|| irori_services::app_update::release_page(&version));
        let theme = cx.theme();
        let command = status.kind.update_command();
        let run_in_terminal = can_run_in_terminal(&status);
        let installable = can_install(&status);
        let ready = matches!(status.install, SelfInstall::Ready { .. });
        let downloading_percent = match status.install {
            SelfInstall::Downloading { percent } => Some(percent),
            _ => None,
        };
        let error = match &status.install {
            SelfInstall::Failed { error } => Some(error.clone()),
            _ => None,
        };
        let rollback_warning = match &status.install {
            SelfInstall::RolledBack { version } => Some(t_args(
                "manage.updates.irori_rolled_back",
                &[("version", version), ("current", &status.current)],
            )),
            _ => None,
        };

        let title = match &status.install {
            SelfInstall::Ready { version } => {
                t_args("manage.updates.irori_ready_title", &[("version", version)])
            }
            SelfInstall::RolledBack { version } if status.available.is_none() => t_args(
                "manage.updates.irori_rolled_back_title",
                &[("version", version)],
            ),
            _ => t_args("manage.updates.irori_available", &[("version", &version)]),
        };
        let detail: Option<SharedString> = match &status.install {
            SelfInstall::Downloading { percent: Some(p) } => Some(t_args(
                "manage.updates.irori_downloading_percent",
                &[("percent", &p.to_string())],
            )),
            SelfInstall::Downloading { percent: None } => {
                Some(t("manage.updates.irori_downloading"))
            }
            SelfInstall::Ready { .. } => Some(t("manage.updates.irori_ready_detail")),
            _ => Some(match command {
                Some(command) => command.into(),
                None if installable => t_args(
                    "manage.updates.irori_running",
                    &[("current", &status.current)],
                ),
                None => format!("v{}", status.current).into(),
            }),
        };

        let has_primary = command.is_some() || ready || installable;
        let mut actions: Vec<AnyElement> = vec![
            pill_btn("irori-release-notes")
                .debug_selector(|| "irori-release-notes".into())
                .map(|b| if has_primary { b.ghost() } else { b.primary() })
                .icon(IconName::ExternalLink)
                .label(t("manage.updates.release_notes"))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element(),
        ];
        if let Some(command) = command {
            let copy_btn = pill_btn("irori-copy-command")
                .debug_selector(|| "irori-copy-command".into())
                .map(|b| {
                    if run_in_terminal {
                        b.outline()
                    } else {
                        b.primary()
                    }
                })
                .icon(if self.irori_copied {
                    IconName::Check
                } else {
                    IconName::Copy
                })
                .label(if self.irori_copied {
                    t("manage.updates.irori_copied")
                } else {
                    t("manage.updates.irori_copy_command")
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.copy_irori_command(command, window, cx)
                }))
                .into_any_element();
            actions.push(copy_btn);
            if run_in_terminal {
                actions.push(
                    pill_btn("irori-run-in-terminal")
                        .debug_selector(|| "irori-run-in-terminal".into())
                        .primary()
                        .icon(IconName::Terminal)
                        .label(t("manage.updates.irori_update_terminal"))
                        .on_click(|_, window, cx| run_update_in_terminal(window, cx))
                        .into_any_element(),
                );
            }
        } else if ready {
            actions.push(
                pill_btn("irori-restart-update")
                    .debug_selector(|| "irori-restart-update".into())
                    .primary()
                    .icon(IconName::RotateCw)
                    .label(t("manage.updates.irori_restart"))
                    .loading(restarting)
                    .disabled(restarting)
                    .on_click(|_, window, cx| restart_into_update(window, cx).detach())
                    .into_any_element(),
            );
        } else if installable {
            let downloading = downloading_percent.is_some();
            actions.push(
                pill_btn("irori-install-update")
                    .debug_selector(|| "irori-install-update".into())
                    .primary()
                    .icon(IconName::Download)
                    .label(t("manage.updates.irori_install"))
                    .loading(downloading)
                    .disabled(downloading)
                    .on_click(|_, _, cx| install_update(cx))
                    .into_any_element(),
            );
        }

        let accent = if error.is_some() {
            theme.danger
        } else if rollback_warning.is_some() {
            theme.warning
        } else {
            theme.primary
        };

        Some(
            v_flex()
                .id("irori-self-update-banner")
                .debug_selector(|| "irori-self-update-banner".into())
                .w_full()
                .gap_2()
                .px_4()
                .py_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(accent.opacity(0.4))
                .bg(accent.opacity(0.08))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .items_center()
                        .child(div().flex_shrink_0().child(BrandMark::new(rems(2.0))))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().font_semibold().truncate().child(title))
                                .when_some(detail, |this, detail| {
                                    this.child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(theme.muted_foreground)
                                            .child(detail),
                                    )
                                }),
                        )
                        .child(h_flex().flex_shrink_0().gap_2().children(actions)),
                )
                .when_some(error, |this, error| {
                    this.child(
                        div()
                            .debug_selector(|| "irori-update-error".into())
                            .w_full()
                            .text_xs()
                            .text_color(theme.danger)
                            .child(error),
                    )
                })
                .when_some(rollback_warning, |this, warning| {
                    this.child(
                        div()
                            .debug_selector(|| "irori-rollback-warning".into())
                            .w_full()
                            .text_xs()
                            .text_color(theme.warning)
                            .child(warning),
                    )
                })
                .when_some(downloading_percent, |this, percent| {
                    this.child(
                        div()
                            .debug_selector(|| "irori-update-progress".into())
                            .child(irori_ui::motion::gliding_progress(
                                "irori-update-progress",
                                percent.map(f32::from),
                            )),
                    )
                })
                .into_any_element(),
        )
    }
}
