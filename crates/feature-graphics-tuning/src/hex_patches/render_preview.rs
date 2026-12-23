//! Scrollable match list and vertically aligned Before / After byte-diff rows
//! for `HexPatchesPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services_media_tuning::hex_patch::{HexMatch, HexPattern, format_hex_bytes};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, max_h_scroll};
use irori_ui::surface::surface_inset;

use irori_ui::settings_widgets::CAPSULE_RADIUS;

use super::{CustomMode, HexPatchesPanel, OffsetPreviewState, ScanState};

fn status_note(text: SharedString, color: Hsla) -> AnyElement {
    div()
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn byte_line(
    sign: Option<(&'static str, Hsla)>,
    before: String,
    mid: AnyElement,
    after: String,
    mono: SharedString,
    muted: Hsla,
) -> gpui_kit::Div {
    h_flex()
        .whitespace_nowrap()
        .items_center()
        .gap_1p5()
        .text_xs()
        .font_family(mono)
        .when_some(sign, |r, (ch, col)| {
            r.child(div().w(rems(0.75)).text_color(col).child(ch))
        })
        .when(!before.is_empty(), |r| {
            r.child(div().text_color(muted).child(before))
        })
        .child(mid)
        .when(!after.is_empty(), |r| {
            r.child(div().text_color(muted).child(after))
        })
}

impl HexPatchesPanel {
    pub(super) fn render_preview_block(
        &self,
        rep_pat: Option<&HexPattern>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        match self.custom_mode {
            CustomMode::FindReplace => {
                match &self.custom_scan {
                    ScanState::Idle => None,
                    ScanState::Scanning => {
                        Some(status_note(t("settings.hex.scan.scanning"), c.muted))
                    }
                    ScanState::Failed(err) => Some(status_note(err.clone(), c.danger)),
                    ScanState::Ready(scan) if scan.total_matches == 0 => {
                        Some(status_note(t("settings.hex.scan.none"), c.muted))
                    }
                    ScanState::Ready(scan) => {
                        let truncated = scan.total_matches > scan.matches.len();
                        let rows = scan.matches.iter().enumerate().map(|(ix, m)| {
                            let off = m.offset;
                            render_match_row(
                                m,
                                rep_pat,
                                ix > 0,
                                Some(self.selected_offsets.contains(&off)),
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
                                                            c.muted
                                                        } else {
                                                            c.primary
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
                                                            irori_ui::tooltip::plain(tip.clone(), window, cx)
                                                        })
                                                        .child(Pill::tonal(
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
                                                            PillTone::Warning,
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
                            .child(surface_inset(cx).w_full().overflow_hidden().child(
                                max_h_scroll(
                                    "hex-match-scroll",
                                    rems(18.),
                                    v_flex().w_full().children(rows),
                                ),
                            ))
                            .into_any_element(),
                    )
                    }
                }
            }
            CustomMode::AtOffset => match &self.offset_preview {
                OffsetPreviewState::Idle => None,
                OffsetPreviewState::Loading => {
                    Some(status_note(t("settings.hex.scan.scanning"), c.muted))
                }
                OffsetPreviewState::Failed(err) => Some(status_note(err.clone(), c.danger)),
                OffsetPreviewState::Ready(m) => Some(
                    surface_inset(cx)
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(render_match_row(m, rep_pat, false, None, |_, _, _| {}, cx))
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
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mono_font = cx.theme().mono_font_family.clone();
    let off = m.offset;
    let before = format_hex_bytes(&m.before);
    let matched = format_hex_bytes(&m.matched);
    let after = format_hex_bytes(&m.after);
    let ascii = m.ascii_preview();
    let is_selected = selected.unwrap_or(true);

    let bytes_block: AnyElement = if let Some(rep) = rep_pat.filter(|r| r.len() == m.matched.len())
    {
        let new_tokens =
            rep.bytes
                .iter()
                .zip(m.matched.iter())
                .enumerate()
                .map(|(i, (rb, &orig))| {
                    let text = format!("{:02X}", rb.unwrap_or(orig));
                    div()
                        .when(i > 0, |d| d.pl_1())
                        .when(rb.is_none(), |d| d.text_color(c.muted))
                        .when(rb.is_some(), |d| d.font_semibold().text_color(c.primary))
                        .child(text)
                });
        let removed = div()
            .px_1()
            .rounded_sm()
            .bg(c.danger.opacity(0.12))
            .text_color(c.muted)
            .line_through()
            .child(matched)
            .into_any_element();
        let added = h_flex()
            .px_1()
            .rounded_sm()
            .bg(c.primary.opacity(0.14))
            .children(new_tokens)
            .into_any_element();
        v_flex()
            .id(ElementId::Name(format!("hex-diff-{off:X}").into()))
            .w_full()
            .gap_0p5()
            .overflow_x_scrollbar()
            .child(byte_line(
                Some(("-", c.danger)),
                before.clone(),
                removed,
                after.clone(),
                mono_font.clone(),
                c.muted,
            ))
            .child(byte_line(
                Some(("+", c.primary)),
                before,
                added,
                after,
                mono_font.clone(),
                c.muted,
            ))
            .into_any_element()
    } else {
        let mid = div()
            .px_1()
            .rounded_sm()
            .bg(c.primary.opacity(0.14))
            .font_semibold()
            .text_color(c.primary)
            .child(matched)
            .into_any_element();
        byte_line(None, before, mid, after, mono_font.clone(), c.muted)
            .id(ElementId::Name(format!("hex-bytes-{off:X}").into()))
            .w_full()
            .overflow_x_scrollbar()
            .into_any_element()
    };

    let mut row = div()
        .id(ElementId::Name(format!("hex-match-{off:X}").into()))
        .w_full()
        .when(with_top_divider, |r| {
            r.border_t_1().border_color(c.hairline)
        })
        .when(is_selected, |r| r.bg(c.primary.opacity(0.08)))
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
                                c.primary
                            } else {
                                c.muted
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
                    .text_color(c.muted)
                    .child(ascii),
            ),
    )
    .into_any_element()
}
