//! `Releases` sub-view inside `Stores -> News`: ultra-clean 2-strip top bar
//! (week navigation + genre + search; compact translucent Day Strip with
//! explicit `Week` pill), asymmetric `Highlights` Bento in `Week` view, and
//! responsive 4-column daily release grids with library cross-check and real
//! Steam demo buttons.

mod cards;
mod day_strip;
mod highlights;
mod model;

use std::cell::RefCell;

use chrono::{Duration, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Side, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, canvas, div, px, rems,
};
use irori_ui::backend;
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::panel;
use irori_ui::surface::{hairline_color, icon_halo};

#[cfg(test)]
pub(crate) use self::model::{
    PlatformFilter, build_calendar_week, build_search_days, filter_releases,
    is_collapsed_empty_day as is_collapsed_empty_day_for_test, pick_week_highlights,
    row_major_art_urls,
};
pub(crate) use self::model::{ReleasesState, monday_of_week};
use self::model::{day_column_label, day_section_heading, today_utc};
use super::{NewsSection, notice_strip, now_unix};

/// Minimum width (in rem) for the 4-column release grid & side-by-side Highlights.
const RELEASES_WIDE_REM: f32 = 56.;
/// Minimum width (in rem) for 2-column medium layout.
const RELEASES_MEDIUM_REM: f32 = 34.;
/// Earliest week offset (covers up to 7 days back).
const MIN_WEEK_OFFSET: i32 = -1;
/// Latest week offset (covers up to 30 days ahead).
const MAX_WEEK_OFFSET: i32 = 4;

type HighlightsCacheKey = (u64, NaiveDate, i32, self::model::PlatformFilter);
type HighlightsCacheEntry = (HighlightsCacheKey, Vec<(NaiveDate, usize)>);

thread_local! {
    static HIGHLIGHTS_CACHE: RefCell<Option<HighlightsCacheEntry>> =
        const { RefCell::new(None) };
}

fn cached_week_highlights(
    key: HighlightsCacheKey,
    days: &[self::model::CachedCalendarDay],
    combined: &[irori_services::StoreReleaseItem],
) -> Vec<(NaiveDate, usize)> {
    HIGHLIGHTS_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some((cached_key, picks)) = cache.as_ref()
            && *cached_key == key
        {
            return picks.clone();
        }
        let picks = self::model::pick_week_highlights(days, combined);
        *cache = Some((key, picks.clone()));
        picks
    })
}

impl NewsSection {
    /// Compute the owned Steam app ID lookup off the UI thread so `render_releases`
    /// never scans the library or touches per-game settings on disk.
    pub(crate) fn refresh_owned_steam_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.releases.owned_gen = self.releases.owned_gen.wrapping_add(1);
        let generation = self.releases.owned_gen;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let worker = b.clone();
            b.spawn_blocking(move || worker.owned_steam_app_ids())
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(owned) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.releases.owned_gen != generation {
                        return;
                    }
                    if this.releases.owned_steam != owned {
                        this.releases.owned_steam = owned;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Load cached weekly releases off-thread first, then refresh from Steam.
    pub(crate) fn load_releases(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_owned_steam_map(window, cx);
        self.releases.load_gen = self.releases.load_gen.wrapping_add(1);
        let generation = self.releases.load_gen;
        self.releases.refreshing = true;
        self.releases.error = None;
        if !self.releases.loaded {
            self.releases.initial_loading = true;
        }
        cx.notify();

        let b_cache = backend(cx);
        let cache_task = irori_ui::run(cx, async move {
            let worker = b_cache.clone();
            b_cache
                .spawn_blocking(move || worker.cached_store_releases())
                .await
                .map_err(anyhow::Error::from)
        });

        let b_refresh = backend(cx);
        let refresh_task =
            irori_ui::run(
                cx,
                async move { b_refresh.refresh_store_releases(force).await },
            );

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(cached) = cache_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.releases.load_gen != generation {
                        return;
                    }
                    if !cached.new_this_week.is_empty() || !cached.coming_soon.is_empty() {
                        this.releases.apply_snapshot(cached);
                        this.releases.loaded = true;
                    }
                    cx.notify();
                });
            }

            let refreshed = refresh_task.await;
            let _ = this.update(cx, |this, cx| {
                if this.releases.load_gen != generation {
                    return;
                }
                this.releases.refreshing = false;
                this.releases.initial_loading = false;
                this.releases.loaded = true;
                match refreshed {
                    Ok(snap) => {
                        this.releases.error = None;
                        this.releases.apply_snapshot(snap);
                    }
                    Err(e) => {
                        this.releases.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_releases(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now_ts = now_unix();
        let today = today_utc(now_ts);
        self.releases.ensure_derived(today);
        let visible_total = self.releases.derived().visible_total;
        self.sync_image_cache_capacity(visible_total.min(28), window, cx);

        let toolbar = self.render_releases_toolbar(today, window, cx);
        let notice = self.render_releases_notice(cx);

        let derived = self.releases.derived();
        let searching = derived.searching;
        let show_day_strip =
            !searching && !self.releases.combined.is_empty() && !derived.filtered_empty;
        let day_strip = show_day_strip.then(|| {
            self.render_releases_day_strip(&self.releases.derived().days, visible_total, cx)
        });

        let body: AnyElement = if self.releases.initial_loading && self.releases.combined.is_empty()
        {
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .child(Skeleton::new().flex_1().h(rems(13.)))
                        .child(Skeleton::new().flex_1().h(rems(13.))),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(4)
                        .gap_3()
                        .children((0..4).map(|_| Skeleton::new().h(rems(11.)).w_full())),
                )
                .into_any_element()
        } else if self.releases.combined.is_empty() {
            let primary = cx.theme().primary;
            panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::CalendarDays, primary, rems(2.), cx))
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("manage.news.releases.empty")),
                        ),
                )
                .child(
                    Button::new("releases-empty-refresh")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.news.refresh"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.load_releases(true, window, cx);
                        })),
                )
                .into_any_element()
        } else if self.releases.derived().filtered_empty {
            let info = cx.theme().info;
            panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::SearchX, info, rems(2.), cx))
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("manage.news.releases.no_match")),
                        ),
                )
                .child(
                    Button::new("releases-clear-filters")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RotateCcw)
                        .label(t("manage.news.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.releases.genre = None;
                            this.releases.selected_day = None;
                            this.releases.query.clear();
                            this.releases_search.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            let measured = self.releases_width.get();
            let width_rem = if measured <= px(0.) {
                RELEASES_WIDE_REM
            } else {
                measured / window.rem_size()
            };
            let wide = width_rem >= RELEASES_WIDE_REM;
            let cols: u16 = if wide {
                4
            } else if width_rem >= RELEASES_MEDIUM_REM {
                2
            } else {
                1
            };
            let width_tracker = self.releases_width.clone();
            let days = &self.releases.derived().days;
            let owned = &self.releases.owned_steam;

            let content: AnyElement = if visible_total == 0 {
                panel(cx)
                    .w_full()
                    .p_6()
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("manage.news.releases.week_empty")),
                    )
                    .into_any_element()
            } else {
                let mut sections = v_flex().w_full().gap_5().pb_6().pr_1();

                // Highlights Bento appears ONLY in Week view (no day selected,
                // no search query, no genre filter).
                let show_highlights = !searching
                    && self.releases.selected_day.is_none()
                    && self.releases.genre.is_none();
                if show_highlights {
                    let picks = cached_week_highlights(
                        (
                            self.releases.snapshot_gen,
                            today,
                            self.releases.week_offset,
                            self.releases.platform,
                        ),
                        days,
                        &self.releases.combined,
                    );
                    if let Some(hl) = self.render_releases_highlights(&picks, owned, wide, cx) {
                        sections = sections.child(hl);
                    }
                }

                let selected_day = self.releases.selected_day;
                let muted = cx.theme().muted_foreground;
                let count_bg = cx.theme().foreground.opacity(if cx.theme().mode.is_dark() {
                    0.08
                } else {
                    0.06
                });

                for day in days {
                    if let Some(wanted) = selected_day
                        && day.date != wanted
                    {
                        continue;
                    }
                    if selected_day.is_none() && day.item_indices.is_empty() {
                        continue;
                    }
                    let count = day.item_indices.len();
                    let header = h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(day_section_heading(day)),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(count_bg)
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(count.to_string()),
                        );

                    if day.item_indices.is_empty() {
                        sections = sections.child(
                            v_flex().w_full().gap_2().child(header).child(
                                panel(cx).w_full().p_4().child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(t("manage.news.releases.day_empty")),
                                ),
                            ),
                        );
                        continue;
                    }

                    let date_badge =
                        searching.then(|| SharedString::from(day_column_label(day.date)));
                    let cards: Vec<AnyElement> = day
                        .item_indices
                        .iter()
                        .filter_map(|&idx| self.releases.combined.get(idx))
                        .map(|item| {
                            self.render_calendar_capsule(item, date_badge.clone(), owned, cx)
                        })
                        .collect();

                    sections = sections.child(
                        v_flex().w_full().gap_2p5().child(header).child(
                            div()
                                .w_full()
                                .grid()
                                .grid_cols(cols)
                                .gap_3()
                                .children(cards),
                        ),
                    );
                }

                div()
                    .id("releases-main-scroll")
                    .size_full()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(sections)
                    .into_any_element()
            };

            div()
                .relative()
                .size_full()
                .min_h_0()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            if width_tracker.replace(bounds.size.width) != bounds.size.width {
                                window.refresh();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(content)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_2p5()
            .child(div().flex_shrink_0().w_full().child(toolbar))
            .children(day_strip)
            .children(notice)
            .child(
                div()
                    .debug_selector(|| "releases-body-viewport".into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_releases_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let (icon, tone, msg) = if let Some(err) = &self.releases.error {
            (
                IconName::CircleAlert,
                theme.danger,
                format!("{} {}", t("manage.news.releases.load_failed"), err),
            )
        } else if self.releases.snapshot.rate_limited {
            (
                IconName::Clock,
                theme.warning,
                t("manage.news.rate_limited").to_string(),
            )
        } else if self.releases.snapshot.offline {
            (
                IconName::WifiOff,
                theme.info,
                t("manage.news.offline_cached").to_string(),
            )
        } else {
            return None;
        };
        Some(notice_strip(icon, tone, msg, cx))
    }

    fn render_releases_toolbar(
        &self,
        today: NaiveDate,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let pill_bg = theme.secondary.opacity(0.45);
        let border = hairline_color(cx);

        let selected_genre = self.releases.genre.clone();
        let genre_dropdown = (!self.releases.top_genres.is_empty()).then(|| {
            let genre_label: SharedString = selected_genre
                .as_deref()
                .map(|g| SharedString::from(g.to_string()))
                .unwrap_or_else(|| t("manage.news.releases.all_genres"));
            let genres = self.releases.top_genres.clone();
            let current_genre = selected_genre.clone();
            let view_genre = cx.entity().downgrade();
            Button::new("releases-genre-dropdown")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Tag)
                .dropdown_caret(true)
                .label(genre_label)
                .dropdown_menu(move |mut menu, _, _| {
                    menu = menu.check_side(Side::Right);
                    let v_all = view_genre.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.news.releases.all_genres"))
                            .icon(IconName::Layers)
                            .checked(current_genre.is_none())
                            .on_click(move |_, _, cx| {
                                let _ = v_all.update(cx, |this, cx| {
                                    if this.releases.genre.is_some() {
                                        this.releases.genre = None;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                    for g in &genres {
                        let v_g = view_genre.clone();
                        let val = g.clone();
                        let checked = current_genre.as_deref() == Some(g.as_str());
                        menu = menu.item(
                            PopupMenuItem::new(g.clone())
                                .icon(IconName::Tag)
                                .checked(checked)
                                .on_click(move |_, _, cx| {
                                    let _ = v_g.update(cx, |this, cx| {
                                        if this.releases.genre.as_deref() != Some(val.as_str()) {
                                            this.releases.genre = Some(val.clone());
                                            cx.notify();
                                        }
                                    });
                                }),
                        );
                    }
                    menu
                })
        });

        let week_start =
            monday_of_week(today) + Duration::days(i64::from(self.releases.week_offset) * 7);
        let week_end = week_start + Duration::days(6);
        let range_label = t_args(
            "manage.news.releases.week_range",
            &[
                ("start", &calendar_date(week_start, false)),
                ("end", &calendar_date(week_end, false)),
            ],
        );

        let left = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("releases-prev-week")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ChevronLeft)
                            .tooltip(t("manage.news.releases.prev_week"))
                            .accessibility_label(t("manage.news.releases.prev_week"))
                            .disabled(self.releases.week_offset <= MIN_WEEK_OFFSET)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.releases.week_offset > MIN_WEEK_OFFSET {
                                    this.releases.week_offset -= 1;
                                    this.releases.selected_day = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border)
                            .child(Icon::new(IconName::CalendarDays).xsmall().text_color(muted))
                            .child(div().text_xs().font_semibold().child(range_label)),
                    )
                    .child(
                        Button::new("releases-next-week")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ChevronRight)
                            .tooltip(t("manage.news.releases.next_week"))
                            .accessibility_label(t("manage.news.releases.next_week"))
                            .disabled(self.releases.week_offset >= MAX_WEEK_OFFSET)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.releases.week_offset < MAX_WEEK_OFFSET {
                                    this.releases.week_offset += 1;
                                    this.releases.selected_day = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(self.releases.week_offset != 0, |row| {
                        row.child(
                            Button::new("releases-this-week")
                                .small()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::RotateCcw)
                                .label(t("manage.news.releases.this_week"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.releases.week_offset = 0;
                                    this.releases.selected_day = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(genre_dropdown);

        h_flex()
            .debug_selector(|| "news-releases-toolbar".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(left)
            .when(self.embedded, |row| {
                row.child(self.render_trailing_controls(window, cx))
            })
            .into_any_element()
    }
}
