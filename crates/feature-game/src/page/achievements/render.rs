//! Big Picture-inspired desktop rendering for the Achievements tab.

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, Role, StatefulInteractiveElement as _, Styled,
    Window, div, rems,
};
use irori_core::util::unix_now;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::rows::{ICON_REMS, icon_px, render_set_heading};
use super::{
    AchievementFilter, AchievementSort, ListView, Row, Summary, VISIBLE_ROWS,
    achievement_list_frame,
};
use crate::page::GamePage;
use crate::page::ui::{between_row, filter_chip, pill_shell, progress_bar, sm, xs};

impl GamePage {
    pub(crate) fn render_achievements(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(list) = self.achievements.ready().cloned() else {
            return div().into_any_element();
        };
        let view = ListView {
            filter: self.achievement_filter,
            rarity: self.achievement_rarity,
            sort: self.achievement_sort,
            query: self.achievement_query.read(cx).value().to_string(),
        };
        let has_filters = self.achievement_filter != AchievementFilter::All
            || self.achievement_rarity.is_some()
            || !view.query.trim().is_empty();
        self.achievement_view
            .sync(&list, &view, &self.achievement_reveal, window.rem_size());
        let rows_total = self.achievement_view.rows.len();
        let list_rems = self.achievement_view.visible_rems;
        let summary = Summary::of(&list);
        let locked_count = summary.total.saturating_sub(summary.unlocked);
        let c = UiColors::of(cx);

        let page = cx.entity();
        let sort = self.achievement_sort;
        let sort_menu = Button::new("achievement-sort")
            .small()
            .ghost()
            .rounded_full()
            .icon(IconName::ArrowDownUp)
            .label(sort.label())
            .accessibility_label(t_args(
                "game.achievements.sort_by",
                &[("order", &sort.label())],
            ))
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label(t("game.achievements.sort"));
                for choice in AchievementSort::ALL {
                    let page = page.clone();
                    menu = menu.item(
                        PopupMenuItem::new(choice.label())
                            .checked(choice == sort)
                            .on_click(move |_, _, cx| {
                                page.update(cx, |p, cx| {
                                    p.achievement_sort = choice;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });

        let search = pill_shell(c.secondary.opacity(0.65), c.hairline)
            .flex_1()
            .min_w(rems(11.))
            .max_w(rems(18.))
            .px_2p5()
            .child(
                Input::new(&self.achievement_query)
                    .appearance(false)
                    .small()
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true),
            );

        let state_pills = h_flex().gap_1p5().flex_wrap().items_center().children(
            AchievementFilter::ALL.into_iter().map(|target| {
                let (id, count) = match target {
                    AchievementFilter::All => ("ach-filter-all", summary.total),
                    AchievementFilter::Unlocked => ("ach-filter-unlocked", summary.unlocked),
                    AchievementFilter::Locked => ("ach-filter-locked", locked_count),
                };
                let active = self.achievement_filter == target;
                filter_chip(id, active, c.primary, cx)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .keyboard_focusable(cx)
                    .px_3()
                    .py_1()
                    .text_xs()
                    .font_bold()
                    .child(target.count_label(count))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.achievement_filter = target;
                        cx.notify();
                    }))
            }),
        );

        let reveal_button = (summary.hidden > 0).then(|| {
            let all = self.achievement_reveal.all;
            Button::new("achievements-reveal")
                .small()
                .ghost()
                .rounded_full()
                .icon(if all { IconName::EyeOff } else { IconName::Eye })
                .label(if all {
                    t("game.achievements.cover_hidden")
                } else {
                    t_args(
                        "game.achievements.reveal_hidden",
                        &[("count", &summary.hidden.to_string())],
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.achievement_reveal.all = !this.achievement_reveal.all;
                    this.achievement_reveal.ids.clear();
                    cx.notify();
                }))
        });

        let toolbar = between_row().gap_3().flex_wrap().child(state_pills).child(
            h_flex()
                .flex_1()
                .min_w(rems(16.))
                .gap_2()
                .flex_wrap()
                .items_center()
                .justify_end()
                .child(search)
                .child(sort_menu)
                .children(reveal_button),
        );

        let sizes = self.achievement_view.sizes.clone();
        let rows = v_virtual_list(
            cx.entity(),
            "achievement-rows",
            sizes,
            |this, range, window, cx| this.render_achievement_rows(range, window, cx),
        )
        .track_scroll(&self.achievement_view.scroll)
        .size_full();

        let empty_state = v_flex()
            .w_full()
            .py_6()
            .gap_2p5()
            .items_center()
            .child(sm(
                t(if has_filters {
                    "game.achievements.empty_filtered"
                } else {
                    "game.achievements.empty"
                }),
                c.muted,
            ))
            .when(has_filters, |col| {
                col.child(
                    Button::new("achievements-clear-filter")
                        .small()
                        .outline()
                        .rounded_full()
                        .label(t("game.achievements.clear_filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.achievement_filter = AchievementFilter::All;
                            this.achievement_rarity = None;
                            this.achievement_query
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            cx.notify();
                        })),
                )
            });

        v_flex()
            .w_full()
            .gap_4()
            .child(self.render_achievement_summary(&summary, cx))
            .child(toolbar)
            .when_else(
                rows_total == 0,
                |col| col.child(empty_state),
                |col| {
                    col.child(achievement_list_frame(
                        list_rems,
                        rows_total > VISIBLE_ROWS,
                        rows,
                        cx,
                    ))
                },
            )
            .into_any_element()
    }

    /// Flat Big Picture-inspired summary header separated by a bottom hairline.
    fn render_achievement_summary(&self, s: &Summary, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        if s.partial {
            let label = t_args(
                "game.achievements.filter_unlocked_count",
                &[("count", &s.unlocked.to_string())],
            );
            return sm(label, c.fg).font_bold().into_any_element();
        }
        let complete = s.total > 0 && s.unlocked == s.total;
        let percent = s.percent();
        let bar_color = if complete { c.success } else { c.primary };
        let active_rarity = self.achievement_rarity;

        let rarity_chips: Vec<AnyElement> = s
            .rarity_counts
            .into_iter()
            .filter(|&(_, _, tot)| tot > 0)
            .enumerate()
            .map(|(ix, (tier, u, tot))| {
                let accent = tier.color(cx);
                let selected = active_rarity == Some(tier);
                filter_chip(("ach-rarity-chip", ix), selected, accent, cx)
                    .role(Role::Button)
                    .aria_selected(selected)
                    .keyboard_focusable(cx)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .child(Icon::new(IconName::Trophy).xsmall().text_color(accent))
                    .child(
                        xs(format!("{u}/{tot}"), c.fg)
                            .font_bold()
                            .font_family(mono.clone()),
                    )
                    .child(
                        div()
                            .text_size(rems(0.68))
                            .font_medium()
                            .text_color(if selected { c.fg } else { c.muted })
                            .child(tier.label()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.achievement_rarity = (!selected).then_some(tier);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .pb_4()
            .gap_2p5()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .flex_wrap()
                    .items_baseline()
                    .child(
                        div()
                            .text_2xl()
                            .font_extrabold()
                            .font_family(mono.clone())
                            .text_color(bar_color)
                            .child(format!("{}%", percent.round() as u32)),
                    )
                    .child(
                        sm(
                            if complete {
                                t("game.achievements.complete")
                            } else {
                                t_args(
                                    "game.achievements.progress",
                                    &[
                                        ("unlocked", &s.unlocked.to_string()),
                                        ("total", &s.total.to_string()),
                                    ],
                                )
                            },
                            c.fg,
                        )
                        .font_bold(),
                    )
                    .when(s.points_total > 0, |r| {
                        r.child(
                            xs(
                                t_args(
                                    "game.achievements.summary_points",
                                    &[
                                        ("unlocked", &s.points_unlocked.to_string()),
                                        ("total", &s.points_total.to_string()),
                                    ],
                                ),
                                c.muted,
                            )
                            .font_semibold()
                            .font_family(mono.clone()),
                        )
                    })
                    .when(s.hardcore > 0, |r| {
                        r.child(Pill::tonal(
                            t_args(
                                "game.achievements.summary_hardcore",
                                &[("count", &s.hardcore.to_string())],
                            ),
                            PillTone::Primary,
                        ))
                    })
                    .when(s.unearnable > 0, |r| {
                        r.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(c.muted)
                                .child(Icon::new(IconName::Lock).xsmall())
                                .child(t_args(
                                    "game.achievements.unearnable",
                                    &[("count", &s.unearnable.to_string())],
                                )),
                        )
                    }),
            )
            .child(
                progress_bar(percent / 100.0, rems(0.38), c.fg.opacity(0.12), bar_color).w_full(),
            )
            .when(!rarity_chips.is_empty(), |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .gap_1p5()
                        .flex_wrap()
                        .items_center()
                        .children(rarity_chips),
                )
            })
            .into_any_element()
    }

    fn render_achievement_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(list) = self.achievements.ready().cloned() else {
            return Vec::new();
        };
        let (rows, sets) = (
            self.achievement_view.rows.clone(),
            self.achievement_view.sets.clone(),
        );
        let icon_px = icon_px(window, ICON_REMS);
        let now = unix_now() as i64;
        range
            .filter_map(|row| match *rows.get(row)? {
                Row::Set(set) => Some(render_set_heading(row, sets.get(set)?, now, cx)),
                Row::Item(ix) => {
                    Some(self.render_achievement_row(row, list.get(ix)?, icon_px, now, cx))
                }
            })
            .collect()
    }
}
