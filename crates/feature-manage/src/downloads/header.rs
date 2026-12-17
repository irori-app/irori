//! Header bar and cozy idle empty state for the unified Downloads page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px, rems,
};
use irori_services::AppUpdateStatus;
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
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
        let (queue, web) = {
            let d = models(cx).downloads.read(cx);
            (d.queue.clone(), d.web.clone())
        };
        let active = self.queue.has_active() || !web.active.is_empty();
        let all_paused = self.all_active_paused(&web);
        let power_btn = when_done::power_menu_button(&queue, &web, cx);

        let mut primary_actions: Vec<AnyElement> = Vec::new();
        if !is_completely_idle {
            primary_actions.push(
                Button::new("downloads-add")
                    .debug_selector(|| "downloads-add".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Plus)
                    .label(t("manage.downloads.add.button"))
                    .on_click(|_, window, cx| open_add_download_dialog(None, window, cx))
                    .into_any_element(),
            );
        }
        if self.pending_updates > 0 {
            primary_actions.push(
                Button::new("update-all")
                    .small()
                    .rounded_full()
                    .when(!all_paused, |b| b.primary())
                    .label(t_args(
                        "manage.downloads.update_all",
                        &[("count", &self.pending_updates.to_string())],
                    ))
                    .loading(self.queuing_updates)
                    .on_click(cx.listener(|this, _, window, cx| this.update_all(window, cx)))
                    .into_any_element(),
            );
        }
        if active {
            primary_actions.push(
                Button::new("toggle-pause")
                    .small()
                    .rounded_full()
                    .when(all_paused, |b| b.primary())
                    .when(!all_paused, |b| b.outline())
                    .icon(if all_paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    })
                    .label(if all_paused {
                        t("manage.downloads.resume")
                    } else {
                        t("manage.downloads.pause")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_pause_all(cx)))
                    .into_any_element(),
            );
        }
        if let Some(power) = power_btn {
            primary_actions.push(power);
        }

        let mut utility_actions: Vec<AnyElement> = Vec::new();
        let check_btn = Button::new("updates-check")
            .small()
            .ghost()
            .rounded_full()
            .icon(IconName::RefreshCw)
            .loading(checking)
            .on_click(cx.listener(|this, _, window, cx| this.check_now(window, cx)));
        let check_btn = if active {
            check_btn
                .tooltip(t("manage.updates.check_now"))
                .accessibility_label(t("manage.updates.check_now"))
        } else {
            check_btn.label(t("manage.updates.check_now"))
        };
        utility_actions.push(check_btn.into_any_element());
        utility_actions.push(
            Button::new("downloads-settings")
                .debug_selector(|| "downloads-settings".into())
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::Settings)
                .tooltip(t("manage.downloads.settings"))
                .accessibility_label(t("manage.downloads.settings"))
                .on_click(|_, _, cx| navigate(Route::Settings("downloads".into()), cx))
                .into_any_element(),
        );

        let has_primary = !primary_actions.is_empty();
        let border = irori_ui::surface::hairline_color(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let status_dot = if active || self.running_components > 0 || self.pending_updates > 0 {
            theme.primary
        } else {
            theme.success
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
                            .flex_shrink_0()
                            .bg(status_dot),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(muted)
                            .child(self.summary(&web, checked_at, app_update)),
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
                        row.child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(border))
                    })
                    .children(utility_actions),
            )
    }

    /// Cozy idle empty state with the static Irori bonfire mark, 1-line title,
    /// primary `+ Add download` CTA, and configured drive pills.
    pub(super) fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id("downloads-empty")
            .debug_selector(|| "downloads-empty".into())
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                div()
                    .p_4()
                    .rounded_full()
                    .bg(theme.primary.opacity(0.10))
                    .border_1()
                    .border_color(theme.primary.opacity(0.18))
                    .child(BrandMark::new(rems(6.25))),
            )
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t("manage.downloads.empty.title")),
            )
            .child(
                Button::new("downloads-empty-add")
                    .primary()
                    .small()
                    .rounded_full()
                    .icon(IconName::Download)
                    .label(t("manage.downloads.add.button"))
                    .on_click(|_, window, cx| open_add_download_dialog(None, window, cx)),
            )
            .children(space::render_idle_pills(&self.install_disks, cx))
    }
}
