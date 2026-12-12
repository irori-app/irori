//! `Hex patch` card: mode switch, on-demand aspect ratio toggle, monospace
//! hex inputs with live byte counters, adaptive Scan / Apply CTA hierarchy,
//! and 1-line verified backup footer when no files have been patched yet.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::hex_patch::{parse_hex_pattern, parse_offset};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash};

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
    label_with_tooltip, neutral_pill_tag, semantic_pill_tag,
};

use super::render_preview::MatchRowStyle;
use super::{BusyOp, CustomMode, HexPatchesPanel, OffsetPreviewState, ScanState};

impl HexPatchesPanel {
    pub(super) fn render_custom_card(
        &self,
        has_backups: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let has_target = self.selected_target.is_some();
        let (muted_fg, primary, danger, warning, success, fg, bg, secondary, mono_font) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.danger,
                th.warning,
                th.success,
                th.foreground,
                th.background,
                th.secondary,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let active_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);

        let mode_switch = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("hex-mode-find")),
                    debug_id: "hex-mode-find".into(),
                    label: t("settings.hex.custom.mode_find"),
                    tooltip: None,
                    selected: self.custom_mode == CustomMode::FindReplace,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.custom_mode = CustomMode::FindReplace;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("hex-mode-offset")),
                    debug_id: "hex-mode-offset".into(),
                    label: t("settings.hex.custom.mode_offset"),
                    tooltip: None,
                    selected: self.custom_mode == CustomMode::AtOffset,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.custom_mode = CustomMode::AtOffset;
                        this.aspect_open = false;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let aspect_toggle = (self.custom_mode == CustomMode::FindReplace).then(|| {
            let open = self.aspect_open;
            let hover_bg = hover_wash(cx);
            h_flex()
                .id("hex-aspect-toggle")
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .cursor_pointer()
                .when(open, |d| {
                    d.bg(primary.opacity(0.16))
                        .border_color(primary)
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!open, |d| {
                    d.bg(bg)
                        .border_color(border)
                        .text_color(muted_fg)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.aspect_open = !this.aspect_open;
                    cx.notify();
                }))
                .child(Icon::new(IconName::Monitor).xsmall().flex_shrink_0())
                .child(t("settings.hex.aspect.toggle"))
        });

        let find_val = self.find_input.read(cx).value().to_string();
        let rep_val = self.replace_input.read(cx).value().to_string();
        let off_val = self.offset_input.read(cx).value().to_string();

        let parsed_find = parse_hex_pattern(&find_val);
        let parsed_rep = parse_hex_pattern(&rep_val);
        let parsed_off = parse_offset(&off_val);

        let find_badge: Option<AnyElement> = match (&self.custom_mode, &parsed_find) {
            (CustomMode::FindReplace, Ok(f)) => Some(
                neutral_pill_tag(
                    t_args(
                        "settings.hex.custom.bytes_short",
                        &[("count", &f.len().to_string())],
                    ),
                    cx,
                )
                .into_any_element(),
            ),
            _ => None,
        };

        let rep_badge: Option<AnyElement> = match (&self.custom_mode, &parsed_find, &parsed_rep) {
            (CustomMode::FindReplace, Ok(f), Ok(r)) if f.len() != r.len() => Some(
                semantic_pill_tag(
                    t_args(
                        "settings.hex.custom.bytes_mismatch_short",
                        &[
                            ("replace", &r.len().to_string()),
                            ("find", &f.len().to_string()),
                        ],
                    ),
                    danger,
                    cx,
                )
                .into_any_element(),
            ),
            (_, _, Ok(r)) => Some(
                neutral_pill_tag(
                    t_args(
                        "settings.hex.custom.bytes_short",
                        &[("count", &r.len().to_string())],
                    ),
                    cx,
                )
                .into_any_element(),
            ),
            _ => None,
        };

        let (validation_msg, can_scan, can_apply) = match self.custom_mode {
            CustomMode::FindReplace => {
                let find_valid = parsed_find.as_ref().is_ok_and(|f| f.has_concrete_byte());
                match (&parsed_find, &parsed_rep) {
                    (Ok(f), Ok(r)) if f.len() != r.len() => (None, has_target && find_valid, false),
                    (Ok(_), Ok(_)) => {
                        let scan_ok = match &self.custom_scan {
                            ScanState::Ready(s) => {
                                s.total_matches > 0 && !self.selected_offsets.is_empty()
                            }
                            _ => true,
                        };
                        (
                            None,
                            has_target && find_valid,
                            has_target && find_valid && scan_ok,
                        )
                    }
                    (Err(e), _) if !find_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    (_, Err(e)) if !rep_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        has_target && find_valid,
                        false,
                    ),
                    _ => (None, has_target && find_valid, false),
                }
            }
            CustomMode::AtOffset => {
                let off_valid = parsed_off.is_ok();
                let rep_empty = rep_val.trim().is_empty();
                let can_preview = has_target && off_valid && (rep_empty || parsed_rep.is_ok());
                match (&parsed_off, &parsed_rep) {
                    (Ok(off), Ok(r)) if r.has_concrete_byte() => (
                        Some((
                            muted_fg,
                            if r.len() == 1 {
                                t_args(
                                    "settings.hex.custom.offset_ready_one",
                                    &[("offset", &format!("0x{off:X}"))],
                                )
                            } else {
                                t_args(
                                    "settings.hex.custom.offset_ready",
                                    &[
                                        ("offset", &format!("0x{off:X}")),
                                        ("count", &r.len().to_string()),
                                    ],
                                )
                            },
                        )),
                        can_preview,
                        has_target,
                    ),
                    (Err(e), _) if !off_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    (_, Err(e)) if !rep_empty => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    _ => (None, can_preview, false),
                }
            }
        };

        let rep_for_diff = parsed_rep.ok();
        let preview_block = self.render_preview_block(
            rep_for_diff.as_ref(),
            MatchRowStyle {
                border,
                primary,
                danger,
                warning,
                muted_fg,
                mono_font: mono_font.clone(),
            },
            cx,
        );

        let before_field: AnyElement = match self.custom_mode {
            CustomMode::FindReplace => v_flex()
                .flex_1()
                .min_w(rems(12.))
                .gap_1()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .child(t("settings.hex.custom.find_label")),
                        )
                        .children(find_badge),
                )
                .child(
                    capsule_input_shell(cx).w_full().child(
                        Input::new(&self.find_input)
                            .appearance(false)
                            .small()
                            .font_family(mono_font.clone()),
                    ),
                )
                .into_any_element(),
            CustomMode::AtOffset => v_flex()
                .flex_1()
                .min_w(rems(10.))
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("settings.hex.custom.offset_label")),
                )
                .child(
                    capsule_input_shell(cx).w_full().child(
                        Input::new(&self.offset_input)
                            .appearance(false)
                            .small()
                            .font_family(mono_font.clone()),
                    ),
                )
                .into_any_element(),
        };

        let replace_label = match self.custom_mode {
            CustomMode::FindReplace => t("settings.hex.custom.replace_label"),
            CustomMode::AtOffset => t("settings.hex.custom.new_bytes_label"),
        };
        let after_field = v_flex()
            .flex_1()
            .min_w(rems(12.))
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().font_medium().child(replace_label))
                    .children(rep_badge),
            )
            .child(
                capsule_input_shell(cx).w_full().child(
                    Input::new(&self.replace_input)
                        .appearance(false)
                        .small()
                        .font_family(mono_font),
                ),
            );

        let has_scanned = matches!(self.custom_scan, ScanState::Ready(_));
        let has_offset_preview = matches!(self.offset_preview, OffsetPreviewState::Ready(_));
        let scan_is_primary = match self.custom_mode {
            CustomMode::FindReplace => can_scan && !has_scanned,
            CustomMode::AtOffset => can_scan && !has_offset_preview,
        };
        let apply_is_primary = can_apply && !scan_is_primary;

        let scan_label = match self.custom_mode {
            CustomMode::FindReplace if has_scanned => t("settings.hex.custom.rescan"),
            CustomMode::FindReplace => t("settings.hex.custom.scan"),
            CustomMode::AtOffset => t("settings.hex.custom.preview"),
        };
        let scan_icon = match self.custom_mode {
            CustomMode::FindReplace => IconName::Search,
            CustomMode::AtOffset => IconName::Eye,
        };
        let apply_label = match self.custom_mode {
            CustomMode::FindReplace if has_scanned && !self.selected_offsets.is_empty() => {
                let n = self.selected_offsets.len();
                if n == 1 {
                    t("settings.hex.custom.apply_one")
                } else {
                    t_args(
                        "settings.hex.custom.apply_many",
                        &[("count", &n.to_string())],
                    )
                }
            }
            _ => t("settings.hex.custom.apply"),
        };

        let mut scan_btn = Button::new("hex-custom-scan")
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(scan_icon)
            .label(scan_label)
            .disabled(busy || !can_scan)
            .on_click(cx.listener(|this, _, window, cx| match this.custom_mode {
                CustomMode::FindReplace => this.scan_custom(window, cx),
                CustomMode::AtOffset => this.preview_offset(window, cx),
            }));
        scan_btn = if scan_is_primary {
            scan_btn.primary()
        } else {
            scan_btn.outline()
        };

        let mut apply_btn = Button::new("hex-custom-apply")
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(apply_label)
            .loading(self.busy == Some(BusyOp::Applying))
            .disabled(busy || !can_apply)
            .on_click(cx.listener(|this, _, window, cx| this.request_apply_custom(window, cx)));
        apply_btn = if apply_is_primary {
            apply_btn.primary()
        } else {
            apply_btn.outline()
        };

        let aspect_panel = (self.custom_mode == CustomMode::FindReplace && self.aspect_open)
            .then(|| self.render_aspect_helper(cx));

        let safety_footer = (!has_backups).then(|| {
            let ok_fg = legible(success, &[bg, secondary], ICON_CONTRAST, cx);
            h_flex()
                .w_full()
                .px_4()
                .py_2p5()
                .gap_2()
                .items_center()
                .bg(bg.opacity(0.6))
                .border_t_1()
                .border_color(border)
                .child(
                    Icon::new(IconName::ShieldCheck)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(ok_fg),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.hex.backup.footer")),
                )
        });

        group_panel(cx)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Wrench).small().text_color(primary))
                            .child(label_with_tooltip(
                                t("settings.hex.custom.title"),
                                Some(("hex-custom-help".into(), t("settings.hex.custom.help"))),
                                muted_fg,
                            )),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .children(aspect_toggle)
                            .child(mode_switch),
                    ),
            )
            .children(aspect_panel)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .pt_3()
                    .gap_3()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_end()
                            .gap_2()
                            .child(before_field)
                            .child(div().pb_2().flex_shrink_0().child(
                                Icon::new(IconName::ArrowRight).small().text_color(muted_fg),
                            ))
                            .child(after_field),
                    )
                    .child(
                        capsule_input_shell(cx)
                            .w_full()
                            .child(Input::new(&self.label_input).appearance(false).small()),
                    )
                    .when_some(validation_msg, |col, (color, msg)| {
                        col.child(div().text_xs().text_color(color).child(msg))
                    })
                    .children(preview_block)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .items_center()
                            .child(scan_btn)
                            .child(apply_btn),
                    ),
            )
            .children(safety_footer)
            .into_any_element()
    }
}
