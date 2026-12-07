//! Presentation layer for `HexPatchesPanel`: top target + 1-click Restore bar,
//! 1-Click Ultrawide & Aspect Ratio hero card, Guided Custom Hex Patch card,
//! and Applied Patches & Backup history card.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, px, rems,
};
use irori_services::hex_patch::{AspectBase, HexBackupState, HexGameStatus};
use irori_ui::i18n::{t, t_args};

use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::{BusyOp, HexPatchesPanel, LoadState, ScanState, TargetPreset, has_restorable_backup};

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
        let aspect_card = self.render_aspect_card(cx);
        let custom_card = self.render_custom_card(cx);
        let backup_card = self.render_backups_card(status, cx);

        let body = if two_col {
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_4()
                        .child(aspect_card)
                        .child(backup_card),
                )
                .child(v_flex().flex_1().min_w_0().gap_4().child(custom_card))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(aspect_card)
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

    fn render_aspect_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let (muted_fg, primary, danger, border, secondary_bg, radius) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.danger,
                th.border,
                th.secondary,
                th.radius,
            )
        };
        let monitor_dims = self.primary_monitor_dims();
        let target_dims = self.target_aspect_dims(cx);
        let find_hex = self.aspect_base.find_hex();
        let replace_hex = target_dims.and_then(|(w, h)| self.aspect_base.replace_hex(w, h).ok());

        let preset_chips = h_flex().w_full().gap_1p5().flex_wrap().children(
            TargetPreset::ALL.iter().copied().filter_map(|preset| {
                let label: SharedString = match preset {
                    TargetPreset::AutoMonitor => {
                        let (w, h) = monitor_dims?;
                        t_args(
                            "settings.hex.aspect.my_monitor",
                            &[("width", &w.to_string()), ("height", &h.to_string())],
                        )
                    }
                    TargetPreset::Ratio16x10 => SharedString::new_static("16:10 (1280×800)"),
                    TargetPreset::Ratio21x9Fhd => SharedString::new_static("21:9 (2560×1080)"),
                    TargetPreset::Ratio21x9Qhd => SharedString::new_static("21:9 (3440×1440)"),
                    TargetPreset::Ratio32x9 => SharedString::new_static("32:9 (5120×1440)"),
                    TargetPreset::Custom => t("settings.hex.aspect.custom"),
                };
                let active = self.aspect_preset == preset;
                let id = ElementId::Name(format!("hex-aspect-{}", preset.slug()).into());
                let btn = if active {
                    Button::new(id).primary()
                } else {
                    Button::new(id).outline()
                };
                Some(
                    btn.xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(label)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_aspect_preset(preset, window, cx)
                        })),
                )
            }),
        );

        let base_chips =
            h_flex()
                .w_full()
                .gap_1p5()
                .flex_wrap()
                .children(AspectBase::ALL.iter().copied().map(|base| {
                    let active = self.aspect_base == base;
                    let id = ElementId::Name(format!("hex-base-{base:?}").into());
                    let btn = if active {
                        Button::new(id).primary()
                    } else {
                        Button::new(id).outline()
                    };
                    btn.xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(aspect_base_label(base))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_aspect_base(base, window, cx)
                        }))
                }));

        let match_count = match &self.preset_scan {
            ScanState::Ready(s) => Some(s.total_matches),
            _ => None,
        };
        let can_apply = !busy
            && self.selected_target.is_some()
            && replace_hex.is_some()
            && match_count.is_some_and(|n| n > 0 && n <= 64);

        let scan_summary = match &self.preset_scan {
            ScanState::Idle => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.hex.scan.pick_file")),
            ScanState::Scanning => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.hex.scan.scanning")),
            ScanState::Failed(err) => div().text_xs().text_color(danger).child(err.clone()),
            ScanState::Ready(s) if s.total_matches == 0 => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.hex.scan.none")),
            ScanState::Ready(s) if s.total_matches > 10 => {
                div().text_xs().text_color(cx.theme().warning).child(t_args(
                    "settings.hex.scan.many",
                    &[("count", &s.total_matches.to_string())],
                ))
            }
            ScanState::Ready(s) => div().text_xs().text_color(primary).child(t_args(
                "settings.hex.scan.found",
                &[("count", &s.total_matches.to_string())],
            )),
        };

        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Monitor).small().text_color(primary))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.hex.aspect.title")),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.hex.aspect.help")),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.hex.aspect.target_label")),
                            )
                            .child(preset_chips),
                    )
                    .when(self.aspect_preset == TargetPreset::Custom, |col| {
                        col.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().w(rems(7.)).child(Input::new(&self.custom_w).small()))
                                .child(div().text_xs().text_color(muted_fg).child("×"))
                                .child(div().w(rems(7.)).child(Input::new(&self.custom_h).small())),
                        )
                    })
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.hex.aspect.base_label")),
                            )
                            .child(base_chips),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded(radius)
                            .border_1()
                            .border_color(border)
                            .bg(secondary_bg.opacity(0.45))
                            .px_3()
                            .py_2()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(div().text_xs().font_family("monospace").child(format!(
                                        "{find_hex}  ->  {}",
                                        replace_hex.as_deref().unwrap_or("—")
                                    )))
                                    .child(scan_summary),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                Button::new("hex-apply-aspect")
                                    .primary()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.hex.aspect.apply"))
                                    .loading(self.busy == Some(BusyOp::Applying))
                                    .disabled(!can_apply)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.request_apply_aspect(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("hex-inspect-in-custom")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.hex.aspect.inspect"))
                                    .disabled(busy || replace_hex.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_preset_in_custom(window, cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn aspect_base_label(base: AspectBase) -> SharedString {
    match base {
        AspectBase::Ratio16x9Float => SharedString::new_static("16:9 float (39 8E E3 3F)"),
        AspectBase::Ratio16x9AltFloat => SharedString::new_static("16:9 alt (38 8E E3 3F)"),
        AspectBase::Ratio4x3Float => SharedString::new_static("4:3 float (AB AA AA 3F)"),
        AspectBase::Ratio16x9Double => SharedString::new_static("16:9 double"),
        AspectBase::Fixed1080pU32 => SharedString::new_static("1920×1080"),
        AspectBase::Fixed720pU32 => SharedString::new_static("1280×720"),
    }
}
