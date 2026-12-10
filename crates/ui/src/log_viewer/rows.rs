use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, HighlightStyle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, StyledText,
    Window, div, px, rems, size,
};

use super::{LoadState, LogViewer};
use crate::components::EmptyState;
use crate::game_log::{
    DisplayRow, LineLevel, ParsedLine, find_highlight_ranges, friendly_source, known_harmless,
    module_color_bucket,
};
use crate::i18n::{t, t_args};

impl LogViewer {
    pub(super) fn render_log_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (border, radius, bg, muted_fg, danger) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.radius_lg,
                theme.background,
                theme.muted_foreground,
                theme.danger,
            )
        };

        let empty: Option<AnyElement> = match &self.state {
            LoadState::Idle | LoadState::Loading => Some(
                div()
                    .flex_1()
                    .p_6()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(t("ui.logs.loading"))
                    .into_any_element(),
            ),
            LoadState::Missing => Some(
                EmptyState::new(IconName::ScrollText, t("ui.logs.empty_title"))
                    .description(t("ui.logs.empty_description"))
                    .action(
                        Button::new("lv-empty-folder")
                            .small()
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("ui.logs.logs_folder"))
                            .on_click(|_, window, cx| Self::open_logs_folder(window, cx)),
                    )
                    .into_any_element(),
            ),
            LoadState::Failed(err) => Some(
                div()
                    .flex_1()
                    .p_6()
                    .text_sm()
                    .text_color(danger)
                    .child(t_args("ui.logs.read_failed", &[("error", err)]))
                    .into_any_element(),
            ),
            LoadState::Loaded if self.rows.is_empty() => Some(
                EmptyState::new(IconName::Search, t("ui.logs.no_match_title"))
                    .description(t("ui.logs.no_match_description"))
                    .action(
                        Button::new("lv-clear-empty")
                            .small()
                            .outline()
                            .label(t("ui.logs.reset_filters"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reset_filters(window, cx);
                            })),
                    )
                    .into_any_element(),
            ),
            LoadState::Loaded => None,
        };

        let body: AnyElement = match empty {
            Some(el) => el,
            None => self.render_rows_list(window, cx),
        };

        let show_new_pill = !self.pinned_to_bottom && self.new_lines > 0;
        let new_lines = self.new_lines;

        v_flex()
            .id("log-body")
            .debug_selector(|| "log-body".into())
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(bg)
            .overflow_hidden()
            .child(body)
            .when(show_new_pill, |card| {
                card.child(
                    div().absolute().bottom_2().right_3().child(
                        Button::new("lv-new-lines")
                            .xsmall()
                            .primary()
                            .icon(IconName::ChevronDown)
                            .label(t_args(
                                "ui.logs.new_lines_pill",
                                &[("count", &new_lines.to_string())],
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scroll_to_bottom();
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_rows_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let line_h = window.rem_size() * 1.35;
        let key = (
            self.rows.len(),
            line_h,
            self.expanded_row,
            self.options.compact,
        );
        if self.wrapped_sized_for != key {
            let chars_per_line: usize = if self.options.compact { 58 } else { 96 };
            let sizes: Vec<gpui_kit::Size<gpui_kit::Pixels>> = self
                .rows
                .iter()
                .enumerate()
                .map(|(ix, r)| {
                    let len = self
                        .lines
                        .get(r.entry_idx)
                        .map(|l| l.message.len())
                        .unwrap_or(0);
                    let wrapped_lines = (len / chars_per_line + 1).clamp(1, 8) as f32;
                    let mut h = line_h * wrapped_lines + px(8.);
                    if self.expanded_row == Some(ix) {
                        // Space for ±2 context lines + header/copy action inside the expanded row.
                        let extra_lines = self
                            .lines
                            .get(r.entry_idx)
                            .and_then(known_harmless)
                            .map_or(6.5_f32, |_| 8.0_f32);
                        h += line_h * extra_lines + px(24.);
                    }
                    size(px(0.), h)
                })
                .collect();
            self.wrapped_sizes = Rc::new(sizes);
            self.wrapped_sized_for = key;
        }
        let view = cx.entity();
        v_virtual_list(
            view,
            "log-lines-wrapped",
            self.wrapped_sizes.clone(),
            |this, range, _, cx| this.render_row_range(range, cx),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .w_full()
        .py_1()
        .into_any_element()
    }

    fn render_row_range(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let query = self.query.read(cx).value();
        let palette = RowPalette {
            mono: theme.mono_font_family.clone(),
            fg: theme.foreground,
            muted: theme.muted_foreground,
            surface: theme.secondary,
            border: theme.border,
            bg: theme.background,
            hover_bg: theme.list_hover,
            selected_bg: theme.list_active,
            danger: theme.danger,
            warning: theme.warning,
            highlight_bg: theme.warning.opacity(0.32),
            mod_colors: [
                theme.info,
                theme.success,
                theme.primary,
                theme.warning,
                theme.accent_foreground,
                theme.muted_foreground,
            ],
        };
        range
            .filter_map(|ix| {
                let row = *self.rows.get(ix)?;
                let line = self.lines.get(row.entry_idx)?;
                Some(self.render_single_row(ix, row, line, &query, &palette, cx))
            })
            .collect()
    }

    fn render_single_row(
        &self,
        row_idx: usize,
        row: DisplayRow,
        line: &ParsedLine,
        query: &str,
        p: &RowPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_expanded = self.expanded_row == Some(row_idx);
        let is_highlighted = self.highlighted_row == Some(row_idx);
        let harmless_key = known_harmless(line);
        let is_harmless = harmless_key.is_some();

        let (icon, row_bg, rail_color, msg_color) = if is_harmless {
            (None, None, None, p.muted)
        } else {
            match line.level {
                LineLevel::Error => (
                    Some((IconName::CircleX, p.danger)),
                    Some(p.danger.opacity(if is_highlighted { 0.16 } else { 0.085 })),
                    Some(p.danger),
                    p.danger,
                ),
                LineLevel::Warning => (
                    Some((IconName::TriangleAlert, p.warning)),
                    Some(p.warning.opacity(if is_highlighted { 0.14 } else { 0.06 })),
                    Some(p.warning),
                    p.warning,
                ),
                LineLevel::Info => (
                    None,
                    is_highlighted.then(|| p.warning.opacity(0.1)),
                    is_highlighted.then_some(p.warning),
                    p.fg,
                ),
            }
        };

        let bg = if is_expanded {
            Some(p.selected_bg)
        } else {
            row_bg
        };

        let time_text: SharedString = line.ts_short.clone().unwrap_or_else(|| "—".into());
        let time_tip = line.ts_full.clone();
        let src_label = friendly_source(&line.module);
        let src_color = p.mod_colors[module_color_bucket(&src_label)];
        let raw_mod_tip = line.module.clone();
        let src_w = if self.options.compact {
            rems(5.5)
        } else {
            rems(6.5)
        };

        let msg_text = self.redact(&line.message);
        let msg_el: AnyElement = if !query.trim().is_empty() {
            let ranges = find_highlight_ranges(&msg_text, query);
            if ranges.is_empty() {
                SharedString::from(msg_text).into_any_element()
            } else {
                let style = HighlightStyle {
                    background_color: Some(p.highlight_bg),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                };
                StyledText::new(msg_text)
                    .with_highlights(ranges.into_iter().map(|r| (r, style)))
                    .into_any_element()
            }
        } else {
            SharedString::from(msg_text).into_any_element()
        };

        let header = h_flex()
            .w_full()
            .gap_2()
            .items_start()
            .child(
                div()
                    .id(("log-ts", row_idx))
                    .w(rems(4.5))
                    .flex_shrink_0()
                    .text_color(p.muted)
                    .when_some(time_tip, |d, tip| {
                        d.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                    })
                    .child(time_text),
            )
            .child(
                div()
                    .id(("log-src", row_idx))
                    .w(src_w)
                    .flex_shrink_0()
                    .font_semibold()
                    .text_color(src_color)
                    .truncate()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(raw_mod_tip.clone())
                            .build(window, cx)
                    })
                    .child(src_label),
            )
            .when_some(icon, |r, (ic, col)| {
                r.child(
                    div()
                        .pt(px(2.))
                        .flex_shrink_0()
                        .child(Icon::new(ic).xsmall().text_color(col)),
                )
            })
            .child(div().flex_1().min_w_0().text_color(msg_color).child(msg_el))
            .when_some(harmless_key, |r, key| {
                let tip = t(key);
                r.child(
                    div()
                        .id(("log-harmless", row_idx))
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(99.))
                        .bg(p.surface)
                        .text_color(p.muted)
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                        .child(t("ui.logs.harmless_tag")),
                )
            })
            .when(row.count > 1, |r| {
                r.child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(99.))
                        .bg(p.surface)
                        .text_color(p.muted)
                        .font_semibold()
                        .child(format!("×{}", row.count)),
                )
            });

        let expanded_body =
            is_expanded.then(|| {
                let start = row.entry_idx.saturating_sub(2);
                let end = (row.entry_idx + 2).min(self.lines.len().saturating_sub(1));
                v_flex()
                    .w_full()
                    .mt_1p5()
                    .p_2()
                    .gap_1p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.bg)
                    .when_some(harmless_key, |col, key| {
                        col.child(div().text_xs().text_color(p.muted).child(t(key)))
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("#{} · {}", line.index + 1, line.module)),
                            )
                            .child(
                                Button::new(("lv-row-copy", row_idx))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Copy)
                                    .tooltip(t("ui.logs.copy_snippet"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.copy_context_snippet(row_idx, window, cx);
                                    })),
                            ),
                    )
                    .child(v_flex().w_full().gap_0p5().children(
                        self.lines[start..=end].iter().map(|ctx_line| {
                            let focus = ctx_line.index == line.index;
                            div()
                                .w_full()
                                .px_1()
                                .rounded(px(3.))
                                .when(focus, |d| d.bg(p.selected_bg).font_semibold())
                                .text_color(if focus { p.fg } else { p.muted })
                                .child(format!(
                                    "{}: {}",
                                    ctx_line.index + 1,
                                    self.redact(&ctx_line.raw)
                                ))
                        }),
                    ))
            });

        v_flex()
            .id(("log-row", row_idx))
            .w_full()
            .px_3()
            .py_1()
            .border_l_2()
            .border_color(rail_color.unwrap_or(Hsla::transparent_black()))
            .when_some(bg, |d, c| d.bg(c))
            .hover(move |s| s.bg(p.hover_bg))
            .cursor_pointer()
            .font_family(p.mono.clone())
            .text_xs()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded_row = if this.expanded_row == Some(row_idx) {
                    None
                } else {
                    Some(row_idx)
                };
                this.wrapped_sized_for = (usize::MAX, px(0.), None, false);
                cx.notify();
            }))
            .child(header)
            .children(expanded_body)
            .into_any_element()
    }

    pub(super) fn render_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let has_filters = !self.query.read(cx).value().trim().is_empty() || self.only_problems;
        if !has_filters && !self.truncated {
            return None;
        }
        let theme = cx.theme();
        let mut row = h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground);

        if has_filters {
            row = row
                .child(t_args(
                    "ui.logs.footer_filtered",
                    &[
                        ("shown", &self.rows.len().to_string()),
                        ("total", &self.lines.len().to_string()),
                    ],
                ))
                .child(
                    Button::new("lv-footer-reset")
                        .xsmall()
                        .ghost()
                        .label(t("ui.logs.clear"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_filters(window, cx);
                        })),
                );
        }
        if self.truncated {
            row = row.child(div().flex_1()).child(t_args(
                "ui.logs.truncated_short",
                &[("lines", &super::MAX_LINES.to_string())],
            ));
        }
        Some(row.into_any_element())
    }
}

struct RowPalette {
    mono: SharedString,
    fg: Hsla,
    muted: Hsla,
    surface: Hsla,
    border: Hsla,
    bg: Hsla,
    hover_bg: Hsla,
    selected_bg: Hsla,
    danger: Hsla,
    warning: Hsla,
    highlight_bg: Hsla,
    mod_colors: [Hsla; 6],
}
