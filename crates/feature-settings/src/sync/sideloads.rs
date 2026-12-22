//! Conditional card in `Sync`: manually added games seen on other computers
//! that are not yet present here, with one-click Add, Add all, Hide, and
//! post-add Open navigation.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameId, InstallPlatform};
use irori_services::RemoteSideload;
use irori_ui::components::{Pill, PillTone, pill_div};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, UiColors, backend, navigate};

use crate::widgets::{CAPSULE_RADIUS, group_panel, plain_tooltip};

use super::{SyncPanel, counted, section_header};

fn platform_label(platform: InstallPlatform) -> SharedString {
    match platform {
        InstallPlatform::Windows => SharedString::new_static("Windows"),
        InstallPlatform::Linux => SharedString::new_static("Linux"),
        InstallPlatform::Mac => SharedString::new_static("macOS"),
        InstallPlatform::Browser => t("settings.sync.sideloads.platform_web"),
    }
}

impl SyncPanel {
    pub(super) fn add_remote_sideload(
        &mut self,
        item: RemoteSideload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adding_sideload.is_some() || self.adding_all_sideloads {
            return;
        }
        let app_name = item.app_name.clone();
        self.adding_sideload = Some(app_name.clone());
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_remote_sideload(&app_name).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.adding_sideload = None;
                match result {
                    Ok(id) => {
                        let title = item.title.clone();
                        this.added_sideloads
                            .retain(|(r, _)| r.app_name != item.app_name);
                        this.added_sideloads.push((item, id));
                        this.refresh(cx);
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.sync.sideloads.added_one",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sync.sideloads.add_failed")),
                        cx,
                    ),
                }
                cx.notify();
            }) {
                tracing::debug!("sync panel closed before add_remote_sideload finished: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn add_all_remote_sideloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding_sideload.is_some() || self.adding_all_sideloads {
            return;
        }
        self.adding_all_sideloads = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_all_remote_sideloads().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.adding_all_sideloads = false;
                match result {
                    Ok(added) => {
                        let count = added.len();
                        for (item, id) in added {
                            this.added_sideloads
                                .retain(|(r, _)| r.app_name != item.app_name);
                            this.added_sideloads.push((item, id));
                        }
                        this.refresh(cx);
                        if count > 0 {
                            window.push_notification(
                                Notification::success(counted(
                                    "settings.sync.sideloads.added_count_one",
                                    "settings.sync.sideloads.added_count_other",
                                    count,
                                )),
                                cx,
                            );
                        }
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sync.sideloads.add_failed")),
                        cx,
                    ),
                }
                cx.notify();
            }) {
                tracing::debug!(
                    "sync panel closed before add_all_remote_sideloads finished: {e:#}"
                );
            }
        })
        .detach();
    }

    pub(super) fn dismiss_remote_sideload(&mut self, app_name: String, cx: &mut Context<Self>) {
        backend(cx).dismiss_remote_sideload(&app_name);
        self.refresh(cx);
    }

    pub(super) fn restore_dismissed_sideloads(&mut self, cx: &mut Context<Self>) {
        backend(cx).restore_dismissed_sideloads();
        self.refresh(cx);
    }

    pub(super) fn render_sideloads_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = &self.status.remote_sideloads;
        let dismissed = self.status.dismissed_sideload_count;
        if pending.is_empty() && self.added_sideloads.is_empty() && dismissed == 0 {
            return None;
        }
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let busy = self.adding_sideload.is_some() || self.adding_all_sideloads;

        let mut actions = h_flex().gap_1p5().items_center().flex_wrap();
        if dismissed > 0 {
            actions = actions.child(
                Button::new("sync-sideloads-show-hidden")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Eye)
                    .label(t_args(
                        "settings.sync.sideloads.show_hidden",
                        &[("count", &dismissed.to_string())],
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.restore_dismissed_sideloads(cx))),
            );
        }
        if pending.len() >= 2 {
            actions = actions.child(
                Button::new("sync-sideloads-add-all")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .label(t("settings.sync.sideloads.add_all"))
                    .loading(self.adding_all_sideloads)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_all_remote_sideloads(window, cx);
                    })),
            );
        }

        let header = section_header(
            t("settings.sync.sideloads.title"),
            "sync-sideloads-desc",
            t("settings.sync.sideloads.description"),
            actions.into_any_element(),
            cx,
        );

        let total_rows = pending.len() + self.added_sideloads.len();
        let mut rows_col = v_flex().w_full();
        let mut row_ix = 0usize;

        for item in pending {
            let is_adding = self.adding_sideload.as_deref() == Some(item.app_name.as_str());
            let item_for_add = item.clone();
            let app_for_dismiss = item.app_name.clone();
            let trailing = h_flex()
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .child(
                    Button::new(("sync-sideload-add", row_ix))
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Plus)
                        .label(t("settings.sync.sideloads.add"))
                        .loading(is_adding)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add_remote_sideload(item_for_add.clone(), window, cx);
                        })),
                )
                .child(
                    Button::new(("sync-sideload-hide", row_ix))
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::X)
                        .accessibility_label(t("settings.sync.sideloads.hide"))
                        .tooltip(t("settings.sync.sideloads.hide"))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismiss_remote_sideload(app_for_dismiss.clone(), cx);
                        })),
                )
                .into_any_element();
            rows_col = rows_col.child(render_sideload_row(row_ix, item, &mono, c, trailing, cx));
            row_ix += 1;
        }

        for (item, game_id) in &self.added_sideloads {
            let nav_id: GameId = game_id.clone();
            let trailing = h_flex()
                .flex_shrink_0()
                .gap_1p5()
                .items_center()
                .child(pill_div(
                    t("settings.sync.sideloads.added"),
                    PillTone::Success,
                    Some(IconName::Check),
                    false,
                    cx,
                ))
                .child(
                    Button::new(("sync-sideload-open", row_ix))
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::ArrowRight)
                        .label(t("settings.sync.sideloads.open"))
                        .on_click(move |_, _, cx| navigate(Route::Game(nav_id.clone()), cx)),
                )
                .into_any_element();
            rows_col = rows_col.child(render_sideload_row(row_ix, item, &mono, c, trailing, cx));
            row_ix += 1;
        }

        let card = if total_rows == 0 {
            group_panel(cx).child(
                div()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("settings.sync.sideloads.all_hidden")),
            )
        } else if total_rows > 12 {
            group_panel(cx).child(
                div()
                    .id("sync-sideloads-scroll")
                    .max_h(rems(26.0))
                    .overflow_y_scrollbar()
                    .child(rows_col),
            )
        } else {
            group_panel(cx).child(rows_col)
        };

        Some(
            v_flex()
                .w_full()
                .gap_1()
                .child(header)
                .child(card)
                .into_any_element(),
        )
    }
}

fn render_sideload_row(
    row_ix: usize,
    item: &RemoteSideload,
    mono: &SharedString,
    c: UiColors,
    trailing: AnyElement,
    _cx: &Context<SyncPanel>,
) -> impl IntoElement {
    let device_label = if item.device_name.trim().is_empty() {
        t("settings.sync.another_computer")
    } else {
        SharedString::from(item.device_name.clone())
    };
    let on_device = t_args(
        "settings.sync.sideloads.on_device",
        &[("device", &device_label)],
    );

    let mut left = v_flex().flex_1().min_w_0().gap_0p5().child(
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_medium()
                    .child(item.title.clone()),
            )
            .child(Pill::neutral(platform_label(item.platform)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(c.muted)
                    .child(on_device),
            ),
    );
    if let Some(hint) = &item.hint {
        let tip = t_args(
            "settings.sync.sideloads.path_tooltip",
            &[("device", &device_label), ("path", hint)],
        );
        left = left.child(
            div()
                .id(("sync-sideload-hint", row_ix))
                .w_full()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(mono.clone())
                .text_color(c.muted)
                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                .child(hint.clone()),
        );
    }

    h_flex()
        .w_full()
        .px_4()
        .py_2p5()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .when(row_ix > 0, |r| r.border_t_1().border_color(c.hairline))
        .child(left)
        .child(trailing)
}
