//! `Hex patch` card: mode switch, on-demand aspect ratio toggle, monospace
//! hex inputs with live byte counters, adaptive Scan / Apply CTA hierarchy,
//! and 1-line verified backup footer when no files have been patched yet.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    rems,
};
use irori_services_media_tuning::hex_patch::{parse_hex_pattern, parse_offset};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
    label_with_tooltip,
};

use super::{BusyOp, CustomMode, HexPatchesPanel, OffsetPreviewState, ScanState};

fn hex_field_col(
    min_w: Rems,
    label: SharedString,
    badge: Option<AnyElement>,
    input: &Entity<InputState>,
    mono: SharedString,
    cx: &App,
) -> AnyElement {
    let header: AnyElement = if let Some(b) = badge {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().font_medium().child(label))
            .child(b)
            .into_any_element()
    } else {
        div()
            .text_xs()
            .font_medium()
            .child(label)
            .into_any_element()
    };
    v_flex()
        .flex_1()
        .min_w(min_w)
        .gap_1()
        .child(header)
        .child(
            capsule_input_shell(cx).w_full().child(
                Input::new(input)
                    .appearance(false)
                    .small()
                    .font_family(mono),
            ),
        )
        .into_any_element()
}

fn byte_count_pill(count: usize) -> AnyElement {
    Pill::neutral(t_args(
        "settings.hex.custom.bytes_short",
        &[("count", &count.to_string())],
    ))
    .into_any_element()
}

impl HexPatchesPanel {
    pub(super) fn render_custom_card(
        &self,
        has_backups: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let has_target = self.selected_target.is_some();
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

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
                .when(self.aspect_open, |d| {
                    d.bg(c.primary.opacity(0.16))
                        .border_color(c.primary)
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!self.aspect_open, |d| {
                    d.bg(c.bg)
                        .border_color(c.hairline)
                        .text_color(c.muted)
                        .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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

        let find_badge = match (&self.custom_mode, &parsed_find) {
            (CustomMode::FindReplace, Ok(f)) => Some(byte_count_pill(f.len())),
            _ => None,
        };
        let rep_badge = match (&self.custom_mode, &parsed_find, &parsed_rep) {
            (CustomMode::FindReplace, Ok(f), Ok(r)) if f.len() != r.len() => Some(
                Pill::tonal(
                    t_args(
                        "settings.hex.custom.bytes_mismatch_short",
                        &[
                            ("replace", &r.len().to_string()),
                            ("find", &f.len().to_string()),
                        ],
                    ),
                    PillTone::Danger,
                )
                .into_any_element(),
            ),
            (_, _, Ok(r)) => Some(byte_count_pill(r.len())),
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
                    (Err(e), _) if !find_val.trim().is_empty() => {
                        (Some((c.danger, e.to_string().into())), false, false)
                    }
                    (_, Err(e)) if !rep_val.trim().is_empty() => (
                        Some((c.danger, e.to_string().into())),
                        has_target && find_valid,
                        false,
                    ),
                    _ => (None, has_target && find_valid, false),
                }
            }
            CustomMode::AtOffset => {
                let rep_empty = rep_val.trim().is_empty();
                let can_preview =
                    has_target && parsed_off.is_ok() && (rep_empty || parsed_rep.is_ok());
                match (&parsed_off, &parsed_rep) {
                    (Ok(off), Ok(r)) if r.has_concrete_byte() => {
                        let off_hex = format!("0x{off:X}");
                        let msg = if r.len() == 1 {
                            t_args(
                                "settings.hex.custom.offset_ready_one",
                                &[("offset", &off_hex)],
                            )
                        } else {
                            t_args(
                                "settings.hex.custom.offset_ready",
                                &[("offset", &off_hex), ("count", &r.len().to_string())],
                            )
                        };
                        (Some((c.muted, msg)), can_preview, has_target)
                    }
                    (Err(e), _) if !off_val.trim().is_empty() => {
                        (Some((c.danger, e.to_string().into())), false, false)
                    }
                    (_, Err(e)) if !rep_empty => {
                        (Some((c.danger, e.to_string().into())), false, false)
                    }
                    _ => (None, can_preview, false),
                }
            }
        };

        let rep_for_diff = parsed_rep.ok();
        let preview_block = self.render_preview_block(rep_for_diff.as_ref(), cx);

        let before_field = match self.custom_mode {
            CustomMode::FindReplace => hex_field_col(
                rems(12.),
                t("settings.hex.custom.find_label"),
                find_badge,
                &self.find_input,
                mono_font.clone(),
                cx,
            ),
            CustomMode::AtOffset => hex_field_col(
                rems(10.),
                t("settings.hex.custom.offset_label"),
                None,
                &self.offset_input,
                mono_font.clone(),
                cx,
            ),
        };
        let replace_label = match self.custom_mode {
            CustomMode::FindReplace => t("settings.hex.custom.replace_label"),
            CustomMode::AtOffset => t("settings.hex.custom.new_bytes_label"),
        };
        let after_field = hex_field_col(
            rems(12.),
            replace_label,
            rep_badge,
            &self.replace_input,
            mono_font,
            cx,
        );

        let has_scanned = matches!(self.custom_scan, ScanState::Ready(_));
        let scan_is_primary = match self.custom_mode {
            CustomMode::FindReplace => can_scan && !has_scanned,
            CustomMode::AtOffset => {
                can_scan && !matches!(self.offset_preview, OffsetPreviewState::Ready(_))
            }
        };
        let apply_is_primary = can_apply && !scan_is_primary;

        let (scan_label, scan_icon) = match self.custom_mode {
            CustomMode::FindReplace if has_scanned => {
                (t("settings.hex.custom.rescan"), IconName::Search)
            }
            CustomMode::FindReplace => (t("settings.hex.custom.scan"), IconName::Search),
            CustomMode::AtOffset => (t("settings.hex.custom.preview"), IconName::Eye),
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
            h_flex()
                .w_full()
                .px_4()
                .py_2p5()
                .gap_2()
                .items_center()
                .bg(c.bg.opacity(0.6))
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    Icon::new(IconName::ShieldCheck)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(c.success_fg),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.muted)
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
                            .child(Icon::new(IconName::Wrench).small().text_color(c.primary))
                            .child(label_with_tooltip(
                                t("settings.hex.custom.title"),
                                Some(("hex-custom-help".into(), t("settings.hex.custom.help"))),
                                c.muted,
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
                    .border_color(c.hairline)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_end()
                            .gap_2()
                            .child(before_field)
                            .child(
                                div().pb_2().flex_shrink_0().child(
                                    Icon::new(IconName::ArrowRight).small().text_color(c.muted),
                                ),
                            )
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
