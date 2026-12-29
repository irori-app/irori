//! Header bar and cozy idle empty state for the unified Downloads page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px, rems,
};
use irori_services::AppUpdateStatus;
use irori_ui::components::{BrandMark, CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};

use super::{DownloadsView, open_add_download_dialog, space, when_done};

impl DownloadsView {
    pub(super) fn render_header(
        &self,
        checked_at: Option<u64>,
        checking: bool,
        app_update: &AppUpdateStatus,
        is_completely_idle: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (queue, web, local_tasks) = {
            let d = models(cx).downloads.read(cx);
            (d.queue.clone(), d.web.clone(), d.local_tasks.clone())
        };
        let active = self.queue.has_active() || !web.active.is_empty();
        let has_local_active = !local_tasks.active.is_empty();
        let all_paused = self.all_active_paused(&web);
        let power_btn = when_done::power_menu_button(&queue, &web, cx);

        let mut primary_actions: Vec<AnyElement> = Vec::new();
        if !is_completely_idle {
            primary_actions.push(
                CapsuleBtn {
                    debug_id: Some("downloads-add".into()),
                    icon: Some(IconName::Plus),
                    on_click: Some(Box::new(|_, window, cx| {
                        open_add_download_dialog(None, window, cx)
                    })),
                    ..CapsuleBtn::outline("downloads-add", t("manage.downloads.add.button"))
                }
                .into_any_element(),
            );
        }
        if self.pending_updates > 0 {
            primary_actions.push(
                CapsuleBtn {
                    label: Some(t_args(
                        "manage.downloads.update_all",
                        &[("count", &self.pending_updates.to_string())],
                    )),
                    loading: self.queuing_updates,
                    on_click: Some(Box::new(
                        cx.listener(|this, _, window, cx| this.update_all(window, cx)),
                    )),
                    ..CapsuleBtn::new(
                        "update-all".into(),
                        if all_paused {
                            CapsuleBtnVariant::Outline
                        } else {
                            CapsuleBtnVariant::Primary
                        },
                    )
                }
                .into_any_element(),
            );
        }
        if active {
            primary_actions.push(
                CapsuleBtn {
                    icon: Some(if all_paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    }),
                    label: Some(if all_paused {
                        t("manage.downloads.resume")
                    } else {
                        t("manage.downloads.pause")
                    }),
                    on_click: Some(Box::new(
                        cx.listener(|this, _, _, cx| this.toggle_pause_all(cx)),
                    )),
                    ..CapsuleBtn::new(
                        "toggle-pause".into(),
                        if all_paused {
                            CapsuleBtnVariant::Primary
                        } else {
                            CapsuleBtnVariant::Outline
                        },
                    )
                }
                .into_any_element(),
            );
        }
        primary_actions.extend(power_btn);

        let mut check_btn = CapsuleBtn {
            icon: Some(IconName::RefreshCw),
            loading: checking,
            on_click: Some(Box::new(
                cx.listener(|this, _, window, cx| this.check_now(window, cx)),
            )),
            ..CapsuleBtn::new("updates-check".into(), CapsuleBtnVariant::Ghost)
        };
        if active {
            let label = t("manage.updates.check_now");
            check_btn.tooltip = Some(label.clone());
            check_btn.a11y_label = Some(label);
        } else {
            check_btn.label = Some(t("manage.updates.check_now"));
        }
        let utility_actions: Vec<AnyElement> = vec![
            check_btn.into_any_element(),
            CapsuleBtn {
                debug_id: Some("downloads-settings".into()),
                icon: Some(IconName::Settings),
                tooltip: Some(t("manage.downloads.settings")),
                a11y_label: Some(t("manage.downloads.settings")),
                on_click: Some(Box::new(|_, _, cx| {
                    navigate(Route::Settings("downloads".into()), cx)
                })),
                ..CapsuleBtn::new("downloads-settings".into(), CapsuleBtnVariant::Ghost)
            }
            .into_any_element(),
        ];

        let has_primary = !primary_actions.is_empty();
        let c = UiColors::of(cx);
        let status_dot = if active
            || has_local_active
            || self.running_components > 0
            || self.pending_updates > 0
        {
            c.primary
        } else {
            c.success
        };
        h_flex()
            .debug_selector(|| "downloads-header".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_4()
            .gap_y_2()
            .child(
                h_flex()
                    .debug_selector(|| "downloads-title".into())
                    .flex_1()
                    .min_w(rems(12.))
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(rems(0.45))
                            .rounded_full()
                            .when(irori_ui::theme::is_irori_night(cx), |d| {
                                d.w(rems(0.18)).h(rems(1.2))
                            })
                            .flex_shrink_0()
                            .bg(status_dot),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(c.muted)
                            .child(self.summary(&web, &local_tasks, checked_at, app_update)),
                    ),
            )
            .child(
                h_flex()
                    .debug_selector(|| "downloads-header-actions".into())
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(primary_actions)
                    .when(has_primary, |row| {
                        row.child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(c.hairline))
                    })
                    .children(utility_actions),
            )
    }

    /// Cozy idle empty state with the static Irori bonfire mark, 1-line title,
    /// primary `+ Add download` CTA, and configured drive pills.
    pub(super) fn render_empty(
        &self,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let height = irori_ui::style::visible_size(window).height;
        let night = irori_ui::theme::is_irori_night(cx);
        let compact = night && height > px(0.) && height < window.rem_size() * 42.;
        let primary = UiColors::of(cx).primary;
        v_flex()
            .id("downloads-empty")
            .debug_selector(|| "downloads-empty".into())
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .when(compact, |d| d.p_2().gap_2())
            .child(
                div()
                    .p_4()
                    .rounded_full()
                    .bg(primary.opacity(0.10))
                    .when(night, |d| {
                        d.rounded(rems(1.3)).bg(irori_ui::surface::night_wash(
                            UiColors::of(cx).secondary,
                            primary,
                            0.13,
                        ))
                    })
                    .border_1()
                    .border_color(primary.opacity(0.18))
                    .when(compact, |d| d.p_2())
                    .child(BrandMark::new(rems(if compact { 2.5 } else { 6.25 }))),
            )
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t("manage.downloads.empty.title")),
            )
            .when(night && height >= window.rem_size() * 27., |d| {
                d.child(
                    div()
                        .max_w(rems(26.))
                        .text_center()
                        .text_sm()
                        .text_color(UiColors::of(cx).muted)
                        .child(t("manage.downloads.add.placeholder")),
                )
            })
            .child(CapsuleBtn {
                icon: Some(IconName::Download),
                on_click: Some(Box::new(|_, window, cx| {
                    open_add_download_dialog(None, window, cx)
                })),
                ..CapsuleBtn::primary(
                    "downloads-empty-add",
                    if night {
                        t("manage.downloads.add.title")
                    } else {
                        t("manage.downloads.add.button")
                    },
                )
            })
            .children(space::render_idle_pills(&self.install_disks, cx))
    }
}
