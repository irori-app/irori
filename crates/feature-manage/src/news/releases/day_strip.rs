//! Compact translucent tonal Day Strip (`Week [N]` + `Mon 14 [4]`..`Sun 20 [0]`)
//! for `Stores -> News -> Releases`.

use chrono::NaiveDate;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};

use super::model::{CachedCalendarDay, day_strip_short};
use crate::news::NewsSection;

impl NewsSection {
    /// Render the explicit `Week` pill followed by the 7 interactive daily
    /// pills using translucent tonal active states (never solid accent blocks).
    pub(super) fn render_releases_day_strip(
        &self,
        days: &[CachedCalendarDay],
        week_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let hairline = hairline_color(cx);
        let hover_border = hairline_strong(cx);
        let hover_bg = hover_wash(cx);
        let count_bg = theme
            .foreground
            .opacity(if theme.mode.is_dark() { 0.08 } else { 0.06 });

        let selected_day = self.releases.selected_day;
        let week_active = selected_day.is_none();

        let week_pill = h_flex()
            .id("releases-day-week")
            .keyboard_focusable(cx)
            .cursor_pointer()
            .flex_shrink_0()
            .h(rems(2.15))
            .px_3()
            .gap_2()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(if week_active {
                primary.opacity(0.56)
            } else {
                hairline
            })
            .bg(if week_active {
                primary.opacity(0.15)
            } else {
                theme.secondary.opacity(0.60)
            })
            .when(!week_active, |el| {
                el.hover(move |s| s.bg(hover_bg).border_color(hover_border))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if this.releases.selected_day.is_some() {
                    this.releases.selected_day = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(if week_active {
                        active_fg
                    } else {
                        theme.foreground
                    })
                    .child(t("manage.news.releases.week_pill")),
            )
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(if week_active {
                        primary.opacity(0.16)
                    } else {
                        count_bg
                    })
                    .text_xs()
                    .font_semibold()
                    .text_color(if week_active { active_fg } else { muted })
                    .child(week_total.to_string()),
            );

        let day_pills = days.iter().enumerate().map(|(ix, day)| {
            let date: NaiveDate = day.date;
            let count = day.item_indices.len();
            let active = selected_day == Some(date);
            let empty = count == 0;
            let label = day_strip_short(date);

            h_flex()
                .id(ElementId::Name(format!("releases-day-pill-{ix}").into()))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .flex_1()
                .min_w(rems(5.6))
                .h(rems(2.15))
                .px_2p5()
                .gap_1p5()
                .items_center()
                .justify_between()
                .rounded(theme.radius)
                .border_1()
                .border_color(if active {
                    primary.opacity(0.56)
                } else {
                    hairline
                })
                .bg(if active {
                    primary.opacity(0.15)
                } else {
                    theme.secondary.opacity(0.60)
                })
                .when(empty && !active, |el| el.opacity(0.45))
                .when(!active, |el| {
                    el.hover(move |s| s.bg(hover_bg).border_color(hover_border))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.releases.selected_day = if this.releases.selected_day == Some(date) {
                        None
                    } else {
                        Some(date)
                    };
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .when(day.is_today, |r| {
                            r.child(
                                div()
                                    .w(px(6.))
                                    .h(px(6.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(primary),
                            )
                        })
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(if active { active_fg } else { theme.foreground })
                                .truncate()
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(if active {
                            primary.opacity(0.16)
                        } else {
                            count_bg
                        })
                        .text_xs()
                        .font_semibold()
                        .text_color(if active { active_fg } else { muted })
                        .child(count.to_string()),
                )
        });

        h_flex()
            .id("releases-day-strip")
            .debug_selector(|| "releases-day-strip".into())
            .flex_shrink_0()
            .w_full()
            .h(rems(2.15))
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .child(week_pill)
            .children(day_pills)
            .into_any_element()
    }
}
