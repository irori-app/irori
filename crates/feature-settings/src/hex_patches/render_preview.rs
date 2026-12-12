//! Scrollable match list and vertically aligned Before / After byte-diff rows
//! for `HexPatchesPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::hex_patch::{HexMatch, HexPattern, format_hex_bytes};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::surface_inset;

use crate::widgets::{CAPSULE_RADIUS, plain_tooltip, semantic_pill_tag};

use super::{CustomMode, HexPatchesPanel, OffsetPreviewState, ScanState};

#[derive(Clone)]
pub(super) struct MatchRowStyle {
    pub border: gpui_kit::Hsla,
    pub primary: gpui_kit::Hsla,
    pub danger: gpui_kit::Hsla,
    pub warning: gpui_kit::Hsla,
    pub muted_fg: gpui_kit::Hsla,
    pub mono_font: SharedString,
}

impl HexPatchesPanel {
    pub(super) fn render_preview_block(
        &self,
        rep_pat: Option<&HexPattern>,
        style: MatchRowStyle,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let MatchRowStyle {
            muted_fg,
            danger,
            primary,
            warning,
            ..
        } = style;
        match self.custom_mode {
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
                    let truncated = scan.total_matches > scan.matches.len();
                    let rows = scan.matches.iter().enumerate().map(|(ix, m)| {
                        let off = m.offset;
                        let selected = self.selected_offsets.contains(&off);
                        render_match_row(
                            m,
                            rep_pat,
                            ix > 0,
                            Some(selected),
                            style.clone(),
                            cx.listener(move |this, _, _, cx| this.toggle_offset(off, cx)),
                            cx,
                        )
                    });
                    Some(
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
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(
                                                        if self.selected_offsets.is_empty() {
                                                            muted_fg
                                                        } else {
                                                            primary
                                                        },
                                                    )
                                                    .child(t_args(
                                                        "settings.hex.scan.selected_summary",
                                                        &[
                                                            (
                                                                "selected",
                                                                &self
                                                                    .selected_offsets
                                                                    .len()
                                                                    .to_string(),
                                                            ),
                                                            (
                                                                "total",
                                                                &scan.matches.len().to_string(),
                                                            ),
                                                        ],
                                                    )),
                                            )
                                            .when(truncated, |row| {
                                                let tip = t("settings.hex.scan.truncated_tip");
                                                row.child(
                                                    div()
                                                        .id("hex-scan-truncated-pill")
                                                        .flex_shrink_0()
                                                        .tooltip(move |window, cx| {
                                                            plain_tooltip(tip.clone(), window, cx)
                                                        })
                                                        .child(semantic_pill_tag(
                                                            t_args(
                                                                "settings.hex.scan.truncated_short",
                                                                &[
                                                                    (
                                                                        "shown",
                                                                        &scan
                                                                            .matches
                                                                            .len()
                                                                            .to_string(),
                                                                    ),
                                                                    (
                                                                        "total",
                                                                        &scan
                                                                            .total_matches
                                                                            .to_string(),
                                                                    ),
                                                                ],
                                                            ),
                                                            warning,
                                                            cx,
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Button::new("hex-sel-all")
                                                    .outline()
                                                    .xsmall()
                                                    .rounded(CAPSULE_RADIUS)
                                                    .label(t("settings.hex.scan.all"))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.select_all_offsets(cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new("hex-sel-none")
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded(CAPSULE_RADIUS)
                                                    .label(t("settings.hex.scan.none_btn"))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.clear_selected_offsets(cx)
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                surface_inset(cx)
                                    .id("hex-match-scroll")
                                    .w_full()
                                    .max_h(rems(18.))
                                    .overflow_y_scrollbar()
                                    .child(v_flex().w_full().children(rows)),
                            )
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
                OffsetPreviewState::Ready(m) => Some(
                    surface_inset(cx)
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(render_match_row(
                            m,
                            rep_pat,
                            false,
                            None,
                            style,
                            |_, _, _| {},
                            cx,
                        ))
                        .into_any_element(),
                ),
            },
        }
    }
}

fn render_match_row(
    m: &HexMatch,
    rep_pat: Option<&HexPattern>,
    with_top_divider: bool,
    selected: Option<bool>,
    style: MatchRowStyle,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    cx: &gpui_kit::App,
) -> AnyElement {
    let MatchRowStyle {
        border,
        primary,
        danger,
        muted_fg,
        mono_font,
        ..
    } = style;
    let off = m.offset;
    let before = format_hex_bytes(&m.before);
    let matched = format_hex_bytes(&m.matched);
    let after = format_hex_bytes(&m.after);
    let ascii = m.ascii_preview();
    let is_selected = selected.unwrap_or(true);
    let has_diff = rep_pat.is_some_and(|r| r.len() == m.matched.len());

    let bytes_block: AnyElement = if let Some(rep) = rep_pat.filter(|_| has_diff) {
        let new_tokens =
            rep.bytes
                .iter()
                .zip(m.matched.iter())
                .enumerate()
                .map(|(i, (rb, &orig))| {
                    let text = match rb {
                        Some(v) => format!("{v:02X}"),
                        None => format!("{orig:02X}"),
                    };
                    let preserved = rb.is_none();
                    div()
                        .when(i > 0, |d| d.pl_1())
                        .when(preserved, |d| d.text_color(muted_fg))
                        .when(!preserved, |d| d.font_semibold().text_color(primary))
                        .child(text)
                });

        v_flex()
            .id(ElementId::Name(format!("hex-diff-{off:X}").into()))
            .w_full()
            .gap_0p5()
            .overflow_x_scrollbar()
            .child(
                h_flex()
                    .whitespace_nowrap()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_family(mono_font.clone())
                    .child(div().w(rems(0.75)).text_color(danger).child("-"))
                    .when(!before.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(before.clone()))
                    })
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(danger.opacity(0.12))
                            .text_color(muted_fg)
                            .line_through()
                            .child(matched),
                    )
                    .when(!after.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(after.clone()))
                    }),
            )
            .child(
                h_flex()
                    .whitespace_nowrap()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_family(mono_font.clone())
                    .child(div().w(rems(0.75)).text_color(primary).child("+"))
                    .when(!before.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(before))
                    })
                    .child(
                        h_flex()
                            .px_1()
                            .rounded_sm()
                            .bg(primary.opacity(0.14))
                            .children(new_tokens),
                    )
                    .when(!after.is_empty(), |r| {
                        r.child(div().text_color(muted_fg).child(after))
                    }),
            )
            .into_any_element()
    } else {
        h_flex()
            .id(ElementId::Name(format!("hex-bytes-{off:X}").into()))
            .w_full()
            .overflow_x_scrollbar()
            .whitespace_nowrap()
            .items_center()
            .gap_1p5()
            .text_xs()
            .font_family(mono_font.clone())
            .when(!before.is_empty(), |r| {
                r.child(div().text_color(muted_fg).child(before))
            })
            .child(
                div()
                    .px_1()
                    .rounded_sm()
                    .bg(primary.opacity(0.14))
                    .font_semibold()
                    .text_color(primary)
                    .child(matched),
            )
            .when(!after.is_empty(), |r| {
                r.child(div().text_color(muted_fg).child(after))
            })
            .into_any_element()
    };

    let mut row = div()
        .id(ElementId::Name(format!("hex-match-{off:X}").into()))
        .w_full()
        .when(with_top_divider, |r| r.border_t_1().border_color(border))
        .when(is_selected, |r| r.bg(primary.opacity(0.08)))
        .px_3()
        .py_2();
    if selected.is_some() {
        row = row
            .keyboard_focusable(cx)
            .cursor_pointer()
            .on_click(on_toggle);
    }
    row.child(
        v_flex()
            .w_full()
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
                            .font_semibold()
                            .font_family(mono_font.clone())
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
            .child(bytes_block)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(mono_font)
                    .text_color(muted_fg)
                    .child(ascii),
            ),
    )
    .into_any_element()
}
