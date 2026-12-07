//! Custom hex patch card and applied-patches / backup history card for
//! `HexPatchesPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_services::hex_patch::{
    HexGameStatus, HexMatch, HexPatchMode, format_hex_bytes, parse_hex_pattern, parse_offset,
};
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel};

use super::{
    BusyOp, CustomMode, HexPatchesPanel, OffsetPreviewState, ScanState, has_restorable_backup,
};

impl HexPatchesPanel {
    pub(super) fn render_custom_card(&self, cx: &mut Context<Self>) -> AnyElement {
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
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let find_val = self.find_input.read(cx).value().to_string();
        let rep_val = self.replace_input.read(cx).value().to_string();
        let off_val = self.offset_input.read(cx).value().to_string();

        let (validation_msg, can_scan, can_apply) = match self.custom_mode {
            CustomMode::FindReplace => {
                let parsed_find = parse_hex_pattern(&find_val);
                let parsed_rep = parse_hex_pattern(&rep_val);
                match (parsed_find, parsed_rep) {
                    (Ok(f), Ok(r)) if f.len() != r.len() => (
                        Some((
                            danger,
                            t_args(
                                "settings.hex.custom.length_mismatch",
                                &[
                                    ("find", &f.len().to_string()),
                                    ("replace", &r.len().to_string()),
                                ],
                            ),
                        )),
                        true,
                        false,
                    ),
                    (Ok(f), Ok(_)) => {
                        let scan_ok = match &self.custom_scan {
                            ScanState::Ready(s) => {
                                s.total_matches > 0 && !self.selected_offsets.is_empty()
                            }
                            _ => true,
                        };
                        (
                            Some((
                                muted_fg,
                                t_args(
                                    "settings.hex.custom.bytes_ready",
                                    &[("count", &f.len().to_string())],
                                ),
                            )),
                            true,
                            scan_ok && self.selected_target.is_some(),
                        )
                    }
                    (Err(e), _) if !find_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    (_, Err(e)) if !rep_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        true,
                        false,
                    ),
                    _ => (None, false, false),
                }
            }
            CustomMode::AtOffset => {
                let off_ok = parse_offset(&off_val);
                let rep_ok = parse_hex_pattern(&rep_val);
                match (off_ok, rep_ok) {
                    (Ok(off), Ok(r)) => (
                        Some((
                            muted_fg,
                            t_args(
                                "settings.hex.custom.offset_ready",
                                &[
                                    ("offset", &format!("0x{off:X}")),
                                    ("count", &r.len().to_string()),
                                ],
                            ),
                        )),
                        true,
                        self.selected_target.is_some(),
                    ),
                    (Err(e), _) if !off_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    (_, Err(e)) if !rep_val.trim().is_empty() => (
                        Some((danger, SharedString::from(e.to_string()))),
                        false,
                        false,
                    ),
                    _ => (None, false, false),
                }
            }
        };

        let preview_block: Option<AnyElement> = match self.custom_mode {
            CustomMode::FindReplace => match &self.custom_scan {
                ScanState::Idle => None,
                ScanState::Scanning => Some(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.hex.scan.scanning"))
                        .into_any_element(),
                ),
                ScanState::Failed(err) => Some(
                    div()
                        .text_xs()
                        .text_color(danger)
                        .child(err.clone())
                        .into_any_element(),
                ),
                ScanState::Ready(scan) if scan.total_matches == 0 => Some(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.hex.scan.none"))
                        .into_any_element(),
                ),
                ScanState::Ready(scan) => {
                    let style = MatchRowStyle {
                        border,
                        secondary_bg,
                        primary,
                        muted_fg,
                        radius,
                    };
                    let rows = scan.matches.iter().take(12).map(|m| {
                        let off = m.offset;
                        let selected = self.selected_offsets.contains(&off);
                        render_match_row(
                            m,
                            Some(selected),
                            style,
                            cx.listener(move |this, _, _, cx| this.toggle_offset(off, cx)),
                        )
                    });
                    Some(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(div().text_xs().text_color(primary).child(t_args(
                                "settings.hex.scan.selected_summary",
                                &[
                                    ("selected", &self.selected_offsets.len().to_string()),
                                    ("total", &scan.total_matches.to_string()),
                                ],
                            )))
                            .children(rows)
                            .into_any_element(),
                    )
                }
            },
            CustomMode::AtOffset => match &self.offset_preview {
                OffsetPreviewState::Idle => None,
                OffsetPreviewState::Loading => Some(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.hex.scan.scanning"))
                        .into_any_element(),
                ),
                OffsetPreviewState::Failed(err) => Some(
                    div()
                        .text_xs()
                        .text_color(danger)
                        .child(err.clone())
                        .into_any_element(),
                ),
                OffsetPreviewState::Ready(m) => Some(render_match_row(
                    m,
                    None,
                    MatchRowStyle {
                        border,
                        secondary_bg,
                        primary,
                        muted_fg,
                        radius,
                    },
                    |_, _, _| {},
                )),
            },
        };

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
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Icon::new(IconName::Wrench).small().text_color(primary))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.hex.custom.title")),
                                    ),
                            )
                            .child(mode_switch),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.hex.custom.help")),
                    )
                    .when(self.custom_mode == CustomMode::FindReplace, |col| {
                        col.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .child(t("settings.hex.custom.find_label")),
                                )
                                .child(Input::new(&self.find_input).small()),
                        )
                    })
                    .when(self.custom_mode == CustomMode::AtOffset, |col| {
                        col.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .child(t("settings.hex.custom.offset_label")),
                                )
                                .child(Input::new(&self.offset_input).small()),
                        )
                    })
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.hex.custom.replace_label")),
                            )
                            .child(Input::new(&self.replace_input).small()),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("settings.hex.custom.name_label")),
                            )
                            .child(Input::new(&self.label_input).small()),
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
                            .child(
                                Button::new("hex-custom-scan")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Search)
                                    .label(match self.custom_mode {
                                        CustomMode::FindReplace => t("settings.hex.custom.scan"),
                                        CustomMode::AtOffset => t("settings.hex.custom.preview"),
                                    })
                                    .disabled(busy || !can_scan || self.selected_target.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        match this.custom_mode {
                                            CustomMode::FindReplace => this.scan_custom(window, cx),
                                            CustomMode::AtOffset => this.preview_offset(window, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("hex-custom-apply")
                                    .primary()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.hex.custom.apply"))
                                    .loading(self.busy == Some(BusyOp::Applying))
                                    .disabled(busy || !can_apply)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.request_apply_custom(window, cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_backups_card(
        &self,
        status: &HexGameStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let (muted_fg, primary, border, secondary_bg, radius) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.border,
                th.secondary,
                th.radius,
            )
        };
        let restorable_count = status
            .entries
            .iter()
            .filter(|e| has_restorable_backup(e))
            .count();

        let body: AnyElement = if status.entries.is_empty() {
            EmptyState::new(IconName::ShieldCheck, t("settings.hex.backup.empty_title"))
                .description(t("settings.hex.backup.empty_desc"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2p5()
                .children(status.entries.iter().enumerate().map(|(ix, fs)| {
                    let target = fs.entry.abs_path.clone();
                    let can_restore = has_restorable_backup(fs);
                    let sha_short: String = fs.entry.original_sha256.chars().take(12).collect();
                    div()
                        .w_full()
                        .rounded(radius)
                        .border_1()
                        .border_color(border)
                        .bg(secondary_bg.opacity(0.35))
                        .p_3()
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .truncate()
                                                        .child(fs.entry.rel_path.clone()),
                                                )
                                                .child(div().text_xs().text_color(muted_fg).child(
                                                    t_args(
                                                        "settings.hex.backup.sha",
                                                        &[("sha", &sha_short)],
                                                    ),
                                                )),
                                        )
                                        .when(can_restore, |row| {
                                            row.child(
                                                Button::new(ElementId::Name(
                                                    format!("hex-restore-{ix}").into(),
                                                ))
                                                .outline()
                                                .xsmall()
                                                .rounded(CAPSULE_RADIUS)
                                                .icon(IconName::RotateCcw)
                                                .label(t("settings.hex.backup.restore"))
                                                .loading(self.busy == Some(BusyOp::Restoring))
                                                .disabled(busy)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.restore_file(
                                                            target.clone(),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                )),
                                            )
                                        }),
                                )
                                .children(fs.entry.patches.iter().map(|p| {
                                    let detail = match &p.mode {
                                        HexPatchMode::FindReplace { find, replace } => {
                                            format!("{find} -> {replace} ({}×)", p.offsets.len())
                                        }
                                        HexPatchMode::AtOffset { offset, replace } => {
                                            format!("0x{offset:X}: {replace}")
                                        }
                                    };
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(div().text_xs().child(p.label.clone()))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family("monospace")
                                                .text_color(muted_fg)
                                                .child(detail),
                                        )
                                })),
                        )
                }))
                .into_any_element()
        };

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
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::ShieldCheck)
                                            .small()
                                            .text_color(primary),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("settings.hex.backup.title")),
                                    ),
                            )
                            .when(restorable_count > 1, |row| {
                                row.child(
                                    Button::new("hex-backup-restore-all")
                                        .outline()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::RotateCcw)
                                        .label(t("settings.hex.backup.restore_all"))
                                        .loading(self.busy == Some(BusyOp::Restoring))
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.restore_all(window, cx)
                                        })),
                                )
                            }),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct MatchRowStyle {
    border: gpui_kit::Hsla,
    secondary_bg: gpui_kit::Hsla,
    primary: gpui_kit::Hsla,
    muted_fg: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
}

fn render_match_row(
    m: &HexMatch,
    selected: Option<bool>,
    style: MatchRowStyle,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let MatchRowStyle {
        border,
        secondary_bg,
        primary,
        muted_fg,
        radius,
    } = style;
    let off = m.offset;
    let before = format_hex_bytes(&m.before);
    let matched = format_hex_bytes(&m.matched);
    let after = format_hex_bytes(&m.after);
    let ascii = m.ascii_preview();
    let is_selected = selected.unwrap_or(true);
    let mut row = div()
        .id(ElementId::Name(format!("hex-match-{off:X}").into()))
        .w_full()
        .rounded(radius)
        .border_1()
        .border_color(if is_selected {
            primary.opacity(0.45)
        } else {
            border
        })
        .bg(if is_selected {
            primary.opacity(0.08)
        } else {
            secondary_bg.opacity(0.35)
        })
        .px_2p5()
        .py_1p5();
    if selected.is_some() {
        row = row.cursor_pointer().on_click(on_toggle);
    }
    row.child(
        v_flex()
            .gap_0p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .font_family("monospace")
                            .child(format!("0x{off:08X}")),
                    )
                    .when_some(selected, |r, sel| {
                        r.child(
                            Icon::new(if sel {
                                IconName::CircleCheck
                            } else {
                                IconName::Circle
                            })
                            .xsmall()
                            .text_color(if sel {
                                primary
                            } else {
                                muted_fg
                            }),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .text_xs()
                    .font_family("monospace")
                    .when(!before.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(before))
                    })
                    .child(div().font_semibold().text_color(primary).child(matched))
                    .when(!after.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(after))
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .font_family("monospace")
                    .text_color(muted_fg)
                    .child(ascii),
            ),
    )
    .into_any_element()
}
