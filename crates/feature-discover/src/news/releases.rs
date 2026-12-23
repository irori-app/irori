//! `Releases` sub-view inside `Stores -> News`: ultra-clean 2-strip top bar
//! (week navigation + genre + search; compact translucent Day Strip with
//! explicit `Week` pill), asymmetric `Highlights` Bento in `Week` view, and
//! responsive 4-column daily release grids with library cross-check and real
//! Steam demo buttons.

use irori_services_discover::DiscoverServiceExt as _;
mod cards;
mod model;

use std::cell::RefCell;

use chrono::{Duration, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    Disableable as _, Icon, Side, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px, rems,
};
use irori_ui::backend;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::panel;
use irori_ui::theme::UiColors;

#[cfg(test)]
pub(crate) use self::model::{
    PlatformFilter, build_calendar_week, build_search_days, filter_releases,
    is_collapsed_empty_day as is_collapsed_empty_day_for_test, pick_week_highlights,
    row_major_art_urls,
};
pub(crate) use self::model::{ReleasesState, monday_of_week};
use self::model::{day_column_label, day_section_heading, today_utc};
use super::widgets::{
    clear_filters_card, count_badge, dropdown_btn, icon_btn, menu_item, news_empty_card,
    overlay_pill, pill_btn, width_tracked,
};
use super::{NewsSection, feed_notice, now_unix, spawn_blocking_task};
use crate::common::{cap_btn, heading_xs, muted_sm, muted_xs, row_between};

const RELEASES_WIDE_REM: f32 = 56.;
const RELEASES_MEDIUM_REM: f32 = 34.;
const MIN_WEEK_OFFSET: i32 = -1;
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
    combined: &[irori_services_discover::StoreReleaseItem],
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
    pub(crate) fn refresh_owned_steam_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.releases.owned_gen = self.releases.owned_gen.wrapping_add(1);
        let generation = self.releases.owned_gen;
        let task = spawn_blocking_task(cx, |b| b.owned_steam_app_ids());
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(owned) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.releases.owned_gen == generation && this.releases.owned_steam != owned {
                        this.releases.owned_steam = owned;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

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
        self.releases.initial_loading |= !self.releases.loaded;
        cx.notify();

        let cache_task = spawn_blocking_task(cx, |b| b.cached_store_releases());
        let b_refresh = backend(cx);
        let refresh_task =
            irori_ui::run(
                cx,
                async move { b_refresh.refresh_store_releases(force).await },
            );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(cached) = cache_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.releases.load_gen == generation
                        && (!cached.new_this_week.is_empty() || !cached.coming_soon.is_empty())
                    {
                        this.releases.apply_snapshot(cached);
                        this.releases.loaded = true;
                        cx.notify();
                    }
                });
            }
            let refreshed = refresh_task.await;
            let _ = this.update(cx, |this, cx| {
                if this.releases.load_gen == generation {
                    this.releases.refreshing = false;
                    this.releases.initial_loading = false;
                    this.releases.loaded = true;
                    match refreshed {
                        Ok(snap) => {
                            this.releases.error = None;
                            this.releases.apply_snapshot(snap);
                        }
                        Err(e) => this.releases.error = Some(format!("{e:#}").into()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_releases(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let today = today_utc(now_unix());
        self.releases.ensure_derived(today);
        let visible_total = self.releases.derived().visible_total;
        self.sync_image_cache_capacity(visible_total.min(28), window, cx);

        let c = UiColors::of(cx);
        let toolbar = self.render_releases_toolbar(today, window, cx);
        let notice = feed_notice(
            self.releases.error.as_ref(),
            t("manage.news.releases.load_failed"),
            self.releases.snapshot.rate_limited,
            self.releases.snapshot.offline,
            cx,
        );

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
                        .children((0..2).map(|_| Skeleton::new().flex_1().h(rems(13.)))),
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
            let btn = pill_btn(
                "releases-empty-refresh",
                IconName::RefreshCw,
                t("manage.news.refresh"),
                false,
            )
            .on_click(cx.listener(|this, _, window, cx| this.load_releases(true, window, cx)));
            news_empty_card(
                IconName::CalendarDays,
                c.primary,
                t("manage.news.releases.empty"),
                None,
                btn,
                cx,
            )
        } else if self.releases.derived().filtered_empty {
            clear_filters_card(
                "releases-clear-filters",
                t("manage.news.releases.no_match"),
                cx.listener(|this, _, window, cx| {
                    this.releases.genre = None;
                    this.releases.selected_day = None;
                    this.releases.query.clear();
                    this.releases_search
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    cx.notify();
                }),
                cx,
            )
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
            let days = &self.releases.derived().days;
            let owned = &self.releases.owned_steam;

            let content: AnyElement = if visible_total == 0 {
                panel(cx)
                    .w_full()
                    .p_6()
                    .items_start()
                    .child(muted_sm(t("manage.news.releases.week_empty"), cx))
                    .into_any_element()
            } else {
                let mut sections = v_flex().w_full().gap_5().pb_6().pr_1();
                if !searching
                    && self.releases.selected_day.is_none()
                    && self.releases.genre.is_none()
                {
                    let key = (
                        self.releases.snapshot_gen,
                        today,
                        self.releases.week_offset,
                        self.releases.platform,
                    );
                    let picks = cached_week_highlights(key, days, &self.releases.combined);
                    if let Some(hl) = self.render_releases_highlights(&picks, owned, wide, cx) {
                        sections = sections.child(hl);
                    }
                }

                let selected_day = self.releases.selected_day;
                for day in days {
                    if selected_day.is_some_and(|wanted| day.date != wanted)
                        || (selected_day.is_none() && day.item_indices.is_empty())
                    {
                        continue;
                    }
                    let header = h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(heading_xs(day_section_heading(day), cx).text_color(c.fg))
                        .child(count_badge(day.item_indices.len(), false, cx));
                    let day_body: AnyElement = if day.item_indices.is_empty() {
                        panel(cx)
                            .w_full()
                            .p_4()
                            .child(muted_xs(t("manage.news.releases.day_empty"), cx))
                            .into_any_element()
                    } else {
                        let date_badge =
                            searching.then(|| SharedString::from(day_column_label(day.date)));
                        let cards = day
                            .item_indices
                            .iter()
                            .filter_map(|&idx| self.releases.combined.get(idx))
                            .map(|item| {
                                self.render_calendar_capsule(item, date_badge.clone(), owned, cx)
                            });
                        div()
                            .w_full()
                            .grid()
                            .grid_cols(cols)
                            .gap_3()
                            .children(cards)
                            .into_any_element()
                    };
                    sections = sections.child(
                        v_flex()
                            .w_full()
                            .gap(if day.item_indices.is_empty() {
                                rems(0.5)
                            } else {
                                rems(0.625)
                            })
                            .child(header)
                            .child(day_body),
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

            width_tracked(self.releases_width.clone(), content)
                .h_full()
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

    fn render_releases_toolbar(
        &self,
        today: NaiveDate,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let selected_genre = self.releases.genre.clone();
        let genre_dropdown = (!self.releases.top_genres.is_empty()).then(|| {
            let genre_label = selected_genre
                .as_deref()
                .map(|g| SharedString::from(g.to_string()))
                .unwrap_or_else(|| t("manage.news.releases.all_genres"));
            let (genres, view) = (self.releases.top_genres.clone(), cx.entity().downgrade());
            dropdown_btn("releases-genre-dropdown", IconName::Tag, genre_label).dropdown_menu(
                move |mut menu, _, _| {
                    menu = menu.check_side(Side::Right);
                    let items = std::iter::once((
                        None,
                        IconName::Layers,
                        t("manage.news.releases.all_genres"),
                    ))
                    .chain(
                        genres
                            .iter()
                            .map(|g| (Some(g.clone()), IconName::Tag, g.clone().into())),
                    );
                    for (target, icon, label) in items {
                        let checked = selected_genre == target;
                        menu = menu.item(menu_item(
                            label,
                            Some(icon),
                            Some(checked),
                            &view,
                            move |this, _, cx| {
                                if this.releases.genre != target {
                                    this.releases.genre = target.clone();
                                    cx.notify();
                                }
                            },
                        ));
                    }
                    menu
                },
            )
        });

        let offset = self.releases.week_offset;
        let week_start = monday_of_week(today) + Duration::days(i64::from(offset) * 7);
        let range_label = t_args(
            "manage.news.releases.week_range",
            &[
                ("start", &calendar_date(week_start, false)),
                ("end", &calendar_date(week_start + Duration::days(6), false)),
            ],
        );
        let step_btn = |id, icon, tip, delta: i32, disabled, cx: &mut Context<Self>| {
            icon_btn(id, icon, tip)
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next =
                        (this.releases.week_offset + delta).clamp(MIN_WEEK_OFFSET, MAX_WEEK_OFFSET);
                    if next != this.releases.week_offset {
                        this.releases.week_offset = next;
                        this.releases.selected_day = None;
                        cx.notify();
                    }
                }))
        };
        let prev_btn = step_btn(
            "releases-prev-week",
            IconName::ChevronLeft,
            t("manage.news.releases.prev_week"),
            -1,
            offset <= MIN_WEEK_OFFSET,
            cx,
        );
        let next_btn = step_btn(
            "releases-next-week",
            IconName::ChevronRight,
            t("manage.news.releases.next_week"),
            1,
            offset >= MAX_WEEK_OFFSET,
            cx,
        );
        let range_pill = overlay_pill(false, cx)
            .px_3()
            .py_1()
            .bg(c.secondary.opacity(0.45))
            .child(
                Icon::new(IconName::CalendarDays)
                    .xsmall()
                    .text_color(c.muted),
            )
            .child(div().font_semibold().child(range_label));
        let reset_btn = (offset != 0).then(|| {
            cap_btn(
                "releases-this-week",
                CapsuleBtnVariant::Ghost,
                Some(IconName::RotateCcw),
                t("manage.news.releases.this_week"),
                cx.listener(|this, _, _, cx| {
                    this.releases.week_offset = 0;
                    this.releases.selected_day = None;
                    cx.notify();
                }),
            )
        });

        let left = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(prev_btn)
                    .child(range_pill)
                    .child(next_btn)
                    .children(reset_btn),
            )
            .children(genre_dropdown);

        row_between()
            .debug_selector(|| "news-releases-toolbar".into())
            .flex_wrap()
            .gap_2()
            .child(left)
            .when(self.embedded, |row| {
                row.child(self.render_trailing_controls(window, cx))
            })
            .into_any_element()
    }
}
