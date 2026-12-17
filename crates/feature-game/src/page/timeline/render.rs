//! Virtualized rendering of the play history timeline, sessions list, and
//! journal rail rows.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, px, rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::{
    DAY_ROW_REM, Dot, REST_ROW_REM, SESSION_ROW_REM, START_ROW_REM, Span, TimelineMode,
    TimelineRow, clock, day_label, duration, list_shown, plural,
};
use crate::load::calendar_date;
use crate::page::GamePage;

/// Width of the date column, in rem. Its lines are short ("Nov 1",
/// "2 sessions", "11:51 PM") and are cut short rather than move the rail.
const DATE_COLUMN_REM: f32 = 5.5;
/// Width of the rail, in rem.
const RAIL_REM: f32 = 1.25;
/// Size of a day's dot on the rail, in rem.
const DOT_REM: f32 = 0.75;
/// Distance from a row's top to the centre of its dot, in rem.
const DOT_CENTRE_REM: f32 = 0.95;
/// Tallest the list grows before it scrolls, in rem.
const MAX_LIST_REM: f32 = 30.0;
/// How far a row rises as it appears, in pixels.
const RISE_PX: f32 = 6.0;

/// "Played 1 h 49 min" with the duration in bold.
fn played_line(seconds: u64) -> AnyElement {
    let template = t("game.timeline.played");
    let value = duration(seconds);
    let (before, after) = template
        .split_once("{duration}")
        .unwrap_or((template.as_ref(), ""));
    h_flex()
        .flex_shrink_0()
        .whitespace_nowrap()
        .when(!before.is_empty(), |r| {
            r.child(SharedString::from(before.to_string()))
        })
        .child(div().font_semibold().child(value))
        .when(!after.is_empty(), |r| {
            r.child(SharedString::from(after.to_string()))
        })
        .into_any_element()
}

impl GamePage {
    /// The play history panel: a header with the count and the view toggle,
    /// then the list.
    pub(in crate::page) fn render_timeline(
        &mut self,
        game: &Arc<irori_core::GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.ink;
        let focus = self
            .timeline
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let timeline = self
            .timeline
            .data
            .ready()
            .map(Arc::clone)
            .unwrap_or_default();
        let today = Local::now().date_naive();
        let summary = timeline.since.map(|since| {
            let date = calendar_date(since, since.year() != today.year());
            let key = if timeline.played == 1 {
                "game.timeline.summary_one"
            } else {
                "game.timeline.summary_other"
            };
            t_args(
                key,
                &[("count", &timeline.played.to_string()), ("date", &date)],
            )
        });
        let modes = [
            TimelineMode::Days,
            TimelineMode::Sessions,
            TimelineMode::Journal,
        ];
        let selected = modes
            .iter()
            .position(|m| *m == self.timeline.mode)
            .unwrap_or(0);
        let has_rows = !timeline.rows.is_empty();
        let show_list = list_shown(self.timeline.mode, has_rows);
        let has_left_off = models(cx)
            .library
            .read(cx)
            .user
            .left_off
            .contains_key(&self.id.key());
        let left_off_btn = (!has_left_off).then(|| {
            let (id, title) = (self.id.clone(), game.title.clone());
            let tip = t("game.left_off.write");
            Button::new("timeline-left-off")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::Bookmark)
                .accessibility_label(tip.clone())
                .tooltip(tip)
                .on_click(move |_, w, cx| {
                    irori_ui::journal::open_left_off_editor(id.clone(), &title, w, cx);
                })
        });
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .flex_wrap()
            .child(
                crate::page::section_title(t("game.timeline.title"), ink.text)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .when_some(summary, |row, s| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ink.muted)
                        .child(s),
                )
            })
            .children(left_off_btn)
            // Every game has a journal, played or not.
            .when(!self.timeline.data.is_loading(), |row| {
                row.child(
                    CapsuleTabs::new("timeline-mode")
                        .selected_index(selected)
                        .child(CapsuleTab::new(t("game.timeline.view_days")))
                        .child(CapsuleTab::new(t("game.timeline.view_sessions")))
                        .child(CapsuleTab::new(t("game.timeline.view_journal")))
                        .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                            if let Some(mode) = modes.get(*ix) {
                                this.timeline.mode = *mode;
                                cx.notify();
                            }
                        })),
                )
            });
        let journal_tools = (self.timeline.mode == TimelineMode::Journal
            && !self.timeline.data.is_loading())
        .then(|| self.render_journal_toolbar(window, cx));
        self.timeline.filter.query = self.journal_query.read(cx).value().to_string();
        let body = if !show_list {
            if self.timeline.data.is_loading() {
                div().into_any_element()
            } else {
                let mut msg = div().flex_1().min_w_0().text_sm();
                msg = msg
                    .text_color(ink.panel_muted)
                    .child(t("game.timeline.empty"));
                let mut btn = Button::new("timeline-empty-journal")
                    .outline()
                    .xsmall()
                    .rounded_full();
                btn = btn
                    .icon(IconName::Plus)
                    .label(t("game.timeline.write_journal_note"));
                let on_click = cx.listener(|this, _, w, cx| {
                    this.timeline.mode = TimelineMode::Journal;
                    this.open_note(Local::now().date_naive(), None, w, cx);
                    cx.notify();
                });
                let mut row = h_flex().w_full().items_center().justify_between();
                row = row
                    .gap_3()
                    .flex_wrap()
                    .child(msg)
                    .child(btn.on_click(on_click));
                row.into_any_element()
            }
        } else {
            let user = Arc::clone(&models(cx).library.read(cx).user);
            self.timeline.sync(
                &timeline,
                user.journal.get(&self.id.key()),
                Arc::as_ptr(&user) as usize,
                window.rem_size(),
            );
            let raw_height = self.timeline.height_rem(&timeline);
            let height = raw_height.min(MAX_LIST_REM);
            let scrollable = raw_height > MAX_LIST_REM;
            let list = v_virtual_list(
                cx.entity(),
                "timeline-rows",
                Rc::clone(&self.timeline.sizes),
                |this, range, window, cx| this.render_timeline_rows(range, window, cx),
            )
            .track_scroll(&self.timeline.scroll)
            .size_full();
            div()
                .id("timeline-list")
                .track_focus(&focus)
                .keyboard_focusable(cx)
                .rounded_md()
                .w_full()
                .h(rems(height))
                .when(scrollable, |d| {
                    d.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                })
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_timeline_key(event, window, cx)
                }))
                .child(list)
                .into_any_element()
        };
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        v_flex()
            .w_full()
            .gap_3()
            .p_4()
            .rounded(theme.radius_lg)
            .bg(ink.panel)
            .border_1()
            .border_color(hairline)
            .child(header)
            .children(journal_tools)
            .child(body)
            .into_any_element()
    }

    fn render_timeline_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(timeline) = self.timeline.data.ready().map(Arc::clone) else {
            return Vec::new();
        };
        let today = Local::now().date_naive();
        let motion = !irori_ui::style::reduce_motion(cx);
        let mode = self.timeline.mode;
        let journal = (mode == TimelineMode::Journal).then(|| Rc::clone(&self.timeline.journal));
        range
            .filter_map(|ix| {
                let row = match mode {
                    TimelineMode::Days => {
                        let row = timeline.rows.get(ix)?;
                        let last = ix + 1 == timeline.rows.len();
                        self.render_timeline_row(ix, row, last, today, cx)
                    }
                    TimelineMode::Sessions => {
                        let span = timeline.sessions.get(ix)?;
                        self.render_session_row(ix, span, today, cx)
                    }
                    TimelineMode::Journal => {
                        let journal = journal.as_ref()?;
                        let row = journal.get(ix)?;
                        let last = ix + 1 == journal.len();
                        self.render_journal_row(ix, row, last, today, window, cx)
                    }
                };
                Some(if motion {
                    let name = match mode {
                        TimelineMode::Days => "timeline-day-in",
                        TimelineMode::Sessions => "timeline-session-in",
                        TimelineMode::Journal => "timeline-journal-in",
                    };
                    irori_ui::motion::rise_in((name, ix), div().w_full().child(row), RISE_PX)
                } else {
                    row
                })
            })
            .collect()
    }

    /// The rail through a row: a line from top to bottom (from the dot down
    /// on the first row, down to it on the last) and the row's dot, if any.
    pub(in crate::page) fn rail(
        &self,
        first: bool,
        last: bool,
        dot: Option<Dot>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let centre = RAIL_REM / 2.;
        div()
            .relative()
            .w(rems(RAIL_REM))
            .h_full()
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left(rems(centre))
                    .ml(px(-1.))
                    .w(px(2.))
                    .top(if first {
                        rems(DOT_CENTRE_REM)
                    } else {
                        rems(0.)
                    })
                    .when_else(last, |d| d.h(rems(DOT_CENTRE_REM)), |d| d.bottom_0())
                    .bg(theme.border),
            )
            .when_some(dot, |rail, dot| {
                let base = div()
                    .absolute()
                    .left(rems(centre - DOT_REM / 2.))
                    .top(rems(DOT_CENTRE_REM - DOT_REM / 2.))
                    .size(rems(DOT_REM))
                    .rounded_full();
                rail.child(match dot {
                    Dot::Latest => base.bg(theme.primary),
                    Dot::Day => base.bg(theme.muted_foreground),
                    Dot::Start => base
                        .border_2()
                        .border_color(theme.muted_foreground)
                        .bg(self.ink.panel),
                })
            })
            .into_any_element()
    }

    /// The date column of a timeline row: the day, and under it `under`.
    pub(in crate::page) fn date_column(
        &self,
        day: String,
        under: Option<SharedString>,
    ) -> AnyElement {
        v_flex()
            .w(rems(DATE_COLUMN_REM))
            .flex_shrink_0()
            .items_end()
            .pt(rems(0.5))
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .text_color(self.ink.text)
                    .child(day),
            )
            .when_some(under, |c, u| {
                c.child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_xs()
                        .text_color(self.ink.panel_muted)
                        .child(u),
                )
            })
            .into_any_element()
    }

    fn render_timeline_row(
        &self,
        ix: usize,
        row: &TimelineRow,
        last: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.ink;
        let first = ix == 0;
        match row {
            TimelineRow::Rest(days) => h_flex()
                .h(rems(REST_ROW_REM))
                .w_full()
                .gap_2()
                .child(div().w(rems(DATE_COLUMN_REM)).flex_shrink_0())
                .child(self.rail(false, last, None, cx))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ink.panel_muted)
                        .child(plural(
                            *days,
                            "game.timeline.rest_one",
                            "game.timeline.rest_other",
                        )),
                )
                .into_any_element(),
            TimelineRow::Start(day) => h_flex()
                .h(rems(START_ROW_REM))
                .w_full()
                .items_start()
                .gap_2()
                .child(self.date_column(day_label(*day, today), None))
                .child(self.rail(first, true, Some(Dot::Start), cx))
                .child(
                    div()
                        .pt(rems(0.5))
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(ink.panel_muted)
                        .child(t("game.timeline.first_played")),
                )
                .into_any_element(),
            TimelineRow::Day(d) => {
                let active = self.timeline.active == Some(ix);
                // One session: when it started; several: how many.
                let under = if d.sessions <= 1 {
                    d.spans
                        .first()
                        .map(|s| SharedString::from(clock(s.start.time())))
                } else {
                    Some(plural(
                        d.sessions.into(),
                        "game.timeline.sessions_one",
                        "game.timeline.sessions_other",
                    ))
                };
                // The session times and unlocks of the day under the pointer
                // or the keyboard.
                let times = active
                    .then(|| {
                        d.spans
                            .iter()
                            .map(|s| {
                                let end = s.start + chrono::Duration::seconds(s.seconds as i64);
                                format!("{}–{}", clock(s.start.time()), clock(end.time()))
                            })
                            .chain(d.unlocks.iter().cloned())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .filter(|t| !t.is_empty());
                let played = d.sessions + d.crashes > 0;
                let unlocked = (!d.unlocks.is_empty()).then(|| {
                    plural(
                        d.unlocks.len() as i64,
                        "game.timeline.unlocks_one",
                        "game.timeline.unlocks_other",
                    )
                });
                let highlight = cx.theme().muted.opacity(0.5);
                h_flex()
                    .id(("timeline-day", ix))
                    .h(rems(DAY_ROW_REM))
                    .w_full()
                    .items_start()
                    .gap_2()
                    .rounded_md()
                    .when(active, |r| r.bg(highlight))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hover_timeline_row(ix, *hovered, cx)
                    }))
                    .child(self.date_column(day_label(d.day, today), under))
                    .child(self.rail(
                        first,
                        last,
                        Some(if first { Dot::Latest } else { Dot::Day }),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .pt(rems(0.5))
                            .pr_2()
                            .gap_1()
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap_2()
                                    .text_sm()
                                    .text_color(ink.text)
                                    .when(played, |r| r.child(played_line(d.seconds)))
                                    .when(!played, |r| {
                                        r.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(ink.panel_muted)
                                                .child(t("game.timeline.unlocked_only")),
                                        )
                                    })
                                    .when_some(unlocked, |r, text| {
                                        r.child(Tag::success().xsmall().child(text))
                                    })
                                    .when(d.longest, |r| {
                                        r.child(
                                            Tag::info()
                                                .xsmall()
                                                .child(t("game.timeline.longest_day")),
                                        )
                                    })
                                    .when(d.crashes > 0, |r| {
                                        r.child(Tag::danger().xsmall().child(plural(
                                            d.crashes.into(),
                                            "game.timeline.crashes_one",
                                            "game.timeline.crashes_other",
                                        )))
                                    }),
                            )
                            .when_some(times, |c, times| {
                                c.child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .text_color(ink.panel_muted)
                                        .child(times),
                                )
                            }),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_session_row(
        &self,
        ix: usize,
        span: &Span,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.ink;
        let active = self.timeline.active == Some(ix);
        let highlight = cx.theme().muted.opacity(0.5);
        h_flex()
            .id(("timeline-session", ix))
            .h(rems(SESSION_ROW_REM))
            .w_full()
            .px_2()
            .gap_3()
            .rounded_md()
            .text_sm()
            .when(active, |r| r.bg(highlight))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover_timeline_row(ix, *hovered, cx)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.text)
                    .child(format!(
                        "{} · {}",
                        day_label(span.start.date(), today),
                        clock(span.start.time())
                    )),
            )
            .when(span.crashed, |r| {
                r.child(Tag::danger().xsmall().child(plural(
                    1,
                    "game.timeline.crashes_one",
                    "game.timeline.crashes_other",
                )))
            })
            .child(
                div()
                    .flex_shrink_0()
                    .font_semibold()
                    .text_color(if span.crashed {
                        ink.panel_muted
                    } else {
                        ink.text
                    })
                    .child(duration(span.seconds)),
            )
            .into_any_element()
    }

    fn hover_timeline_row(&mut self, ix: usize, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.timeline.active = Some(ix);
        } else if self.timeline.active == Some(ix) {
            self.timeline.active = None;
        }
        cx.notify();
    }
}
