use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, list, px,
    rems,
};

use super::{LoadState, LogViewer};
use crate::game_log::{
    DisplayRow, LineLevel, ParsedLine, find_highlight_ranges, friendly_source, known_harmless,
    module_color_bucket,
};
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{highlighted_text, row_ink};

impl LogViewer {
    pub(super) fn render_log_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let border = irori_ui::surface::hairline_color(cx);
        let (radius, bg, muted_fg, danger) = {
            let theme = cx.theme();
            (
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
                            .rounded(px(999.))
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
                            .rounded(px(999.))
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
                            .rounded(px(999.))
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

    fn render_rows_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let width_tracker = self.list_width.clone();
        let list_for_resize = self.list_state.clone();
        let list_el = list(self.list_state.clone(), move |ix, _, cx| {
            let Some(entity) = weak.upgrade() else {
                return div().into_any_element();
            };
            entity.update(cx, |this, cx| this.render_row_at(ix, cx))
        })
        .size_full();

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .py_1()
            .child(
                canvas(
                    move |bounds, window, _| {
                        if width_tracker.replace(bounds.size.width) != bounds.size.width {
                            list_for_resize.remeasure();
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(list_el)
            .into_any_element()
    }

    fn render_row_at(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let Some(line) = self.lines.get(row.entry_idx) else {
            return div().into_any_element();
        };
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
        self.render_single_row(ix, row, line, &query, &palette, cx)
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
        let src_w = rems(if self.options.compact { 5.5 } else { 6.5 });

        let text = self.redact(&line.message);
        let ranges = find_highlight_ranges(&text, query);
        let highlight = (!ranges.is_empty()).then_some(p.highlight_bg);
        let msg_el = highlighted_text(text, ranges, p.highlight_bg);
        let msg_color = row_ink(msg_color, bg, highlight, cx);
        let src_bg = src_color.opacity(0.12);
        let src_ink = row_ink(src_color, bg, Some(src_bg), cx);
        let time_ink = row_ink(p.muted, bg, None, cx);

        let header = h_flex()
            .w_full()
            .gap_2()
            .items_start()
            .when(self.has_timestamps, |row| {
                row.child(
                    div()
                        .id(("log-ts", row_idx))
                        .w(rems(4.5))
                        .flex_shrink_0()
                        .text_color(time_ink)
                        .when_some(time_tip, |d, tip| {
                            d.tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                        })
                        .child(time_text),
                )
            })
            .child(
                h_flex()
                    .id(("log-src", row_idx))
                    .w(src_w)
                    .flex_shrink_0()
                    .child(
                        div()
                            .max_w_full()
                            .px_1p5()
                            .rounded_full()
                            .bg(src_bg)
                            .font_semibold()
                            .text_color(src_ink)
                            .truncate()
                            .child(src_label),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(raw_mod_tip.clone())
                            .build(window, cx)
                    }),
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
                    .min_w_0()
                    .overflow_x_hidden()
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
                                    .rounded(px(999.))
                                    .icon(IconName::Copy)
                                    .accessibility_label(t("ui.logs.copy_snippet"))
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
                                .min_w_0()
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
                this.toggle_expanded_row(row_idx, cx);
            }))
            .child(header)
            .children(expanded_body)
            .into_any_element()
    }

    pub(super) fn render_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let has_filters = !self.query.read(cx).value().trim().is_empty()
            || self.filter != crate::game_log::LevelFilter::All;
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
                        .rounded(px(999.))
                        .label(t("ui.logs.reset_filters"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::{ThemePreference, UiPrefs};
    use irori_ui::style::{TEXT_CONTRAST, contrast};

    #[gpui_kit::test]
    fn sources_and_messages_remain_legible_on_tinted_rows(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::theme::install(cx);
            for theme in [ThemePreference::Light, ThemePreference::Dark] {
                irori_ui::theme::apply(
                    &UiPrefs {
                        theme,
                        ..Default::default()
                    },
                    None,
                    cx,
                );
                let t = cx.theme();
                for row in [
                    t.danger.opacity(0.16),
                    t.warning.opacity(0.06),
                    t.list_active,
                    t.list_hover,
                ] {
                    for tone in [t.warning, t.danger, t.info, t.primary, t.muted_foreground] {
                        for overlay in [
                            None,
                            Some(tone.opacity(0.12)),
                            Some(t.warning.opacity(0.32)),
                        ] {
                            let ink = row_ink(tone, Some(row), overlay, cx);
                            for base in [t.background, t.secondary] {
                                let bg = base.blend(row);
                                let ratio =
                                    contrast(ink, overlay.map_or(bg, |tint| bg.blend(tint)));
                                assert!(ratio >= TEXT_CONTRAST, "{theme:?} {tone:?}: {ratio:.2}");
                            }
                        }
                    }
                }
            }
        });
    }
}
