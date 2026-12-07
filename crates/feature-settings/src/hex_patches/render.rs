//! Presentation layer for `HexPatchesPanel`: top target + 1-click Restore bar,
//! Guided Custom Hex Patch card, and Applied Patches & Backup history card.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px, rems,
};
use irori_services::hex_patch::{HexBackupState, HexGameStatus};
use irori_ui::i18n::t;

use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::{BusyOp, HexPatchesPanel, LoadState, has_restorable_backup};

impl Render for HexPatchesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                this.label_input.update(cx, |i, cx| {
                    i.set_placeholder(t("settings.hex.custom.name_placeholder"), window, cx);
                });
            });
        }
        match &self.load {
            LoadState::Idle | LoadState::Loading => group_panel(cx)
                .p_6()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Button::new("hex-loading").ghost().small().loading(true))
                        .child(div().text_sm().child(t("settings.hex.loading"))),
                )
                .into_any_element(),
            LoadState::Failed(err) => group_panel(cx)
                .p_5()
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().danger)
                                .child(err.clone()),
                        )
                        .child(
                            Button::new("hex-retry")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.retry"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.reload(window, cx)),
                                ),
                        ),
                )
                .into_any_element(),
            LoadState::Ready(status) => {
                let status = (**status).clone();
                self.render_ready(&status, window, cx)
            }
        }
    }
}

impl HexPatchesPanel {
    fn render_ready(
        &self,
        status: &HexGameStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_col = viewport_rem >= 76.0;

        let top_bar = self.render_target_bar(status, cx);
        let external_banner = self.render_external_update_banner(status, cx);
        let custom_card = self.render_custom_card(cx);
        let backup_card = self.render_backups_card(status, cx);

        let body = if two_col {
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().gap_4().child(custom_card))
                .child(v_flex().flex_1().min_w_0().gap_4().child(backup_card))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(custom_card)
                .child(backup_card)
                .into_any_element()
        };

        v_flex()
            .id("hex-patches-panel")
            .w_full()
            .gap_4()
            .child(top_bar)
            .children(external_banner)
            .child(body)
            .into_any_element()
    }

    fn render_target_bar(&self, status: &HexGameStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let (primary, muted_fg, radius) = {
            let th = cx.theme();
            (th.primary, th.muted_foreground, th.radius)
        };
        let active_entry = self.selected_entry(status);
        let any_restorable = status.entries.iter().any(has_restorable_backup);
        let active_restorable = active_entry.is_some_and(has_restorable_backup);

        let status_tag = match active_entry.map(|e| e.state) {
            Some(HexBackupState::BackedUp) => Tag::primary()
                .xsmall()
                .child(t("settings.hex.status.backed_up")),
            Some(HexBackupState::ModifiedExternally) => Tag::danger()
                .xsmall()
                .child(t("settings.hex.status.updated")),
            _ => Tag::secondary()
                .xsmall()
                .outline()
                .child(t("settings.hex.status.untouched")),
        };

        let restore_btn = if active_restorable && let Some(target) = self.selected_target.clone() {
            Some(
                Button::new("hex-top-restore")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.hex.backup.restore"))
                    .loading(self.busy == Some(BusyOp::Restoring))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.restore_file(target.clone(), window, cx)
                    })),
            )
        } else if any_restorable {
            Some(
                Button::new("hex-top-restore-all")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.hex.backup.restore_all"))
                    .loading(self.busy == Some(BusyOp::Restoring))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.restore_all(window, cx))),
            )
        } else {
            None
        };

        let emblem = div()
            .size(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .bg(primary.opacity(0.14))
            .border_1()
            .border_color(primary.opacity(0.32))
            .text_color(primary)
            .child(Icon::new(IconName::FileBraces).small());

        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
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
                                    .min_w(rems(16.))
                                    .items_start()
                                    .gap_3()
                                    .child(emblem)
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(t("settings.hex.title")),
                                                    )
                                                    .child(status_tag),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted_fg)
                                                    .child(t("settings.hex.subtitle")),
                                            ),
                                    ),
                            )
                            .children(restore_btn),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(rems(14.))
                                    .child(Select::new(&self.binary_select).small()),
                            )
                            .child(
                                Button::new("hex-choose-file")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::FolderOpen)
                                    .label(t("settings.hex.target.choose"))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.choose_custom_file(window, cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_external_update_banner(
        &self,
        status: &HexGameStatus,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let entry = self.selected_entry(status)?;
        if entry.state != HexBackupState::ModifiedExternally {
            return None;
        }
        let target = entry.entry.abs_path.clone();
        let target_dismiss = target.clone();
        let busy = self.busy.is_some();
        let warning = cx.theme().warning;
        let muted_fg = cx.theme().muted_foreground;
        Some(
            div()
                .w_full()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(warning.opacity(0.45))
                .bg(warning.opacity(0.1))
                .px_4()
                .py_3()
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
                                .min_w(rems(14.))
                                .items_start()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .text_color(warning),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .child(t("settings.hex.updated.title")),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted_fg)
                                                .child(t("settings.hex.updated.body")),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("hex-reapply")
                                        .primary()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.hex.updated.reapply"))
                                        .loading(self.busy == Some(BusyOp::Reapplying))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.reapply_file(target.clone(), window, cx)
                                        })),
                                )
                                .child(
                                    Button::new("hex-dismiss-external")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.hex.updated.dismiss"))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dismiss_external(
                                                target_dismiss.clone(),
                                                window,
                                                cx,
                                            )
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
