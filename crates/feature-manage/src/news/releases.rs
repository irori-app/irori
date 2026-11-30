//! `Releases` sub-view inside `Stores -> News`: Steam Personal Calendar-style
//! weekly release strip showing concrete releases inside the `now - 7d ..= now + 30d`
//! window with daily columns, stacked game capsules, week navigation, platform
//! and genre filters, and library ownership cross-check.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike as _, Duration, NaiveDate, Weekday};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, canvas, div, px, rems,
};
use irori_core::{GameId, Runner};
use irori_services::{ReleasesSnapshot, StoreReleaseItem};
use irori_ui::components::art_img;
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::panel;
use irori_ui::{Route, backend, models, navigate};

use super::{NewsSection, now_unix};
use crate::common::card;

/// Minimum width (in rem) for the 7-column weekly calendar layout.
const CALENDAR_WIDE_REM: f32 = 58.;
/// Earliest week offset (covers up to 7 days back).
const MIN_WEEK_OFFSET: i32 = -1;
/// Latest week offset (covers up to 30 days ahead).
const MAX_WEEK_OFFSET: i32 = 4;

/// Platform filter pills on the Releases sub-tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PlatformFilter {
    #[default]
    All,
    Windows,
    Linux,
    MacOs,
}

impl PlatformFilter {
    fn matches(self, item: &StoreReleaseItem) -> bool {
        match self {
            Self::All => true,
            Self::Windows => item.windows,
            Self::Linux => item.linux,
            Self::MacOs => item.macos,
        }
    }
}

/// UI state for the `Releases` sub-view.
#[derive(Default)]
pub(crate) struct ReleasesState {
    pub snapshot: ReleasesSnapshot,
    pub platform: PlatformFilter,
    pub genre: Option<String>,
    pub query: String,
    pub week_offset: i32,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    pub error: Option<SharedString>,
    load_gen: u64,
}

/// One column in the 7-day weekly release calendar.
#[derive(Debug, Clone)]
pub(crate) struct CalendarDay<'a> {
    pub date: NaiveDate,
    pub is_today: bool,
    pub items: Vec<&'a StoreReleaseItem>,
}

/// Filter release items by platform, optional genre, and case-insensitive search.
pub(crate) fn filter_releases(
    items: &[StoreReleaseItem],
    platform: PlatformFilter,
    genre: Option<&str>,
    query: &str,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| platform.matches(item))
        .filter(|(_, item)| {
            genre.is_none_or(|wanted| item.genres.iter().any(|g| g.eq_ignore_ascii_case(wanted)))
        })
        .filter(|(_, item)| {
            q.is_empty()
                || item.name.to_lowercase().contains(&q)
                || item.developer.to_lowercase().contains(&q)
                || item.short_description.to_lowercase().contains(&q)
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Monday of the ISO week containing `date`.
pub(crate) fn monday_of_week(date: NaiveDate) -> NaiveDate {
    let days_from_mon = i64::from(date.weekday().num_days_from_monday());
    date - Duration::days(days_from_mon)
}

/// Build the 7 daily calendar columns for `week_offset` relative to `today`,
/// deduplicating items by `appid` across both Steam release buckets.
pub(crate) fn build_calendar_week<'a>(
    items: &[&'a StoreReleaseItem],
    today: NaiveDate,
    week_offset: i32,
) -> Vec<CalendarDay<'a>> {
    let start = monday_of_week(today) + Duration::days(i64::from(week_offset) * 7);
    let mut days: Vec<CalendarDay<'a>> = (0..7)
        .map(|offset| {
            let date = start + Duration::days(offset);
            CalendarDay {
                date,
                is_today: date == today,
                items: Vec::new(),
            }
        })
        .collect();

    let mut seen = HashSet::new();
    for &item in items {
        if !seen.insert(item.appid) {
            continue;
        }
        let Some(ts) = item.release_date else {
            continue;
        };
        let Ok(ts_i64) = i64::try_from(ts) else {
            continue;
        };
        let Some(dt) = chrono::DateTime::from_timestamp(ts_i64, 0) else {
            continue;
        };
        let item_date = dt.date_naive();
        let diff = (item_date - start).num_days();
        if let Ok(idx) = usize::try_from(diff)
            && let Some(day) = days.get_mut(idx)
        {
            day.items.push(item);
        }
    }
    days
}

/// Group matching items across the entire release window chronologically by
/// release date (deduplicating `appid` and preserving within-day rank order).
/// Used when the user types a search query so matches in other weeks are visible
/// immediately without switching weeks.
pub(crate) fn build_search_days<'a>(
    items: &[&'a StoreReleaseItem],
    today: NaiveDate,
) -> Vec<CalendarDay<'a>> {
    let mut by_date: BTreeMap<NaiveDate, Vec<&'a StoreReleaseItem>> = BTreeMap::new();
    let mut seen = HashSet::new();
    for &item in items {
        if !seen.insert(item.appid) {
            continue;
        }
        let Some(ts) = item.release_date else {
            continue;
        };
        let Ok(ts_i64) = i64::try_from(ts) else {
            continue;
        };
        let Some(dt) = chrono::DateTime::from_timestamp(ts_i64, 0) else {
            continue;
        };
        by_date.entry(dt.date_naive()).or_default().push(item);
    }
    by_date
        .into_iter()
        .map(|(date, day_items)| CalendarDay {
            date,
            is_today: date == today,
            items: day_items,
        })
        .collect()
}

fn short_weekday(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    }
}

fn day_column_label(date: NaiveDate) -> String {
    format!(
        "{} {:02}/{:02}",
        short_weekday(date.weekday()),
        date.month(),
        date.day()
    )
}

fn today_utc(now_ts: u64) -> NaiveDate {
    let ts_i64 = i64::try_from(now_ts).unwrap_or(0);
    chrono::DateTime::from_timestamp(ts_i64, 0)
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap_or(NaiveDate::MIN))
}

fn combined_releases(snap: &ReleasesSnapshot) -> Vec<StoreReleaseItem> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(snap.coming_soon.len() + snap.new_this_week.len());
    for item in snap.coming_soon.iter().chain(snap.new_this_week.iter()) {
        if seen.insert(item.appid) {
            out.push(item.clone());
        }
    }
    out
}

fn top_genres(snap: &ReleasesSnapshot) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for item in snap.new_this_week.iter().chain(snap.coming_soon.iter()) {
        for g in &item.genres {
            *counts.entry(g.as_str()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(&str, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    ranked
        .into_iter()
        .take(7)
        .map(|(g, _)| g.to_string())
        .collect()
}

fn owned_steam_map(cx: &gpui_kit::App) -> HashMap<u32, GameId> {
    let lib = models(cx).library.read(cx);
    let b = backend(cx);
    let mut map = HashMap::new();
    for game in &lib.snapshot.games {
        if let Some((app_id, _)) = b.resolved_steam_app_id(game) {
            map.entry(app_id).or_insert_with(|| game.id());
        } else if game.runner() == Runner::Steam
            && let Ok(app_id) = game.app_name.parse::<u32>()
        {
            map.entry(app_id).or_insert_with(|| game.id());
        }
    }
    map
}

impl NewsSection {
    /// Load cached weekly releases off-thread first, then refresh from Steam.
    pub(crate) fn load_releases(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                        this.releases.snapshot = cached;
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
                        this.releases.snapshot = snap;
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
        let owned = owned_steam_map(cx);
        let toolbar = self.render_releases_toolbar(today, cx);
        let notice = self.render_releases_notice(cx);

        let all_items = combined_releases(&self.releases.snapshot);
        let filtered_idx = filter_releases(
            &all_items,
            self.releases.platform,
            self.releases.genre.as_deref(),
            &self.releases.query,
        );
        let filtered_refs: Vec<&StoreReleaseItem> = filtered_idx
            .iter()
            .filter_map(|&i| all_items.get(i))
            .collect();

        let body: AnyElement = if self.releases.initial_loading && all_items.is_empty() {
            h_flex()
                .w_full()
                .items_start()
                .gap_2p5()
                .children((0..7).map(|_| {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(Skeleton::new().h(rems(2.)).w_full())
                        .child(Skeleton::new().h(rems(8.)).w_full())
                        .child(Skeleton::new().h(rems(8.)).w_full())
                }))
                .into_any_element()
        } else if all_items.is_empty() {
            panel(cx)
                .w_full()
                .p_6()
                .gap_2()
                .items_start()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .child(t("manage.news.releases.empty")),
                )
                .child(
                    Button::new("releases-empty-refresh")
                        .small()
                        .outline()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.news.refresh"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.load_releases(true, window, cx);
                        })),
                )
                .into_any_element()
        } else if filtered_refs.is_empty() {
            panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(div().text_sm().child(t("manage.news.releases.no_match")))
                .child(
                    Button::new("releases-clear-filters")
                        .small()
                        .outline()
                        .label(t("manage.news.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.releases.platform = PlatformFilter::All;
                            this.releases.genre = None;
                            this.releases.query.clear();
                            this.releases_search.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            let searching = !self.releases.query.trim().is_empty();
            let days = if searching {
                build_search_days(&filtered_refs, today)
            } else {
                build_calendar_week(&filtered_refs, today, self.releases.week_offset)
            };
            let visible_total: usize = days.iter().map(|d| d.items.len()).sum();
            let measured = self.releases_width.get();
            let wide = measured <= px(0.) || (measured / window.rem_size()) >= CALENDAR_WIDE_REM;
            let width_tracker = self.releases_width.clone();

            let grid: AnyElement = if visible_total == 0 {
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
            } else if searching && wide {
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_2p5()
                    .children(
                        days.iter()
                            .map(|day| self.render_calendar_column(day, &owned, true, cx)),
                    )
                    .into_any_element()
            } else if wide {
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_2p5()
                    .children(
                        days.iter()
                            .map(|day| self.render_calendar_column(day, &owned, false, cx)),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_3()
                    .children(
                        days.iter()
                            .filter(|day| !day.items.is_empty() || day.is_today)
                            .map(|day| self.render_calendar_column(day, &owned, false, cx)),
                    )
                    .into_any_element()
            };

            div()
                .relative()
                .w_full()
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
                .child(grid)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(div().flex_shrink_0().w_full().child(toolbar))
            .children(notice)
            .child(
                div()
                    .id("releases-calendar-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .pr_1()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_calendar_column(
        &self,
        day: &CalendarDay<'_>,
        owned: &HashMap<u32, GameId>,
        fixed_width: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = if day.is_today {
            theme.primary
        } else {
            theme.border
        };
        let header_fg = if day.is_today {
            theme.primary
        } else {
            theme.foreground
        };
        let muted = theme.muted_foreground;
        let bg = if day.is_today {
            theme.accent.opacity(0.35)
        } else {
            theme.group_box.opacity(0.6)
        };

        v_flex()
            .when(fixed_width, |col| col.w(rems(16.)).flex_shrink_0())
            .when(!fixed_width, |col| col.flex_1().min_w_0())
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(border)
            .bg(bg)
            .p_2()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .pb_1p5()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(header_fg)
                            .truncate()
                            .child(day_column_label(day.date)),
                    )
                    .when(day.is_today, |r| {
                        r.child(
                            Tag::primary()
                                .xsmall()
                                .child(t("manage.news.releases.today")),
                        )
                    }),
            )
            .when(day.items.is_empty(), |col| {
                col.child(
                    div()
                        .py_4()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.news.releases.day_empty")),
                )
            })
            .children(
                day.items
                    .iter()
                    .map(|item| self.render_calendar_capsule(item, owned, cx)),
            )
            .into_any_element()
    }

    fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let placeholder_bg = theme.muted.opacity(0.35);
        let cover: AnyElement = item
            .header_image
            .as_deref()
            .and_then(|url| art_img(url, 460, false, cx))
            .map(|img| {
                img.w_full()
                    .h(rems(5.2))
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .w_full()
                    .h(rems(3.5))
                    .bg(placeholder_bg)
                    .into_any_element()
            });

        let price_label: Option<SharedString> = if item.is_free {
            Some(t("manage.news.releases.free"))
        } else {
            item.price_formatted
                .as_ref()
                .map(|p| SharedString::from(p.clone()))
        };
        let owned_id = owned.get(&item.appid).cloned();
        let open_url = irori_ui::web_url(&item.store_url);
        let click_owned = owned_id.clone();
        let click_url = open_url.clone();
        let first_genre = item.genres.first().cloned();

        card(cx)
            .id(ElementId::Name(
                format!("release-cap-{}", item.appid).into(),
            ))
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .on_click(move |_, _, cx| {
                if let Some(id) = &click_owned {
                    navigate(Route::Game(id.clone()), cx);
                } else if let Some(url) = &click_url {
                    cx.open_url(url);
                }
            })
            .child(cover)
            .child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .child(div().text_xs().font_semibold().child(item.name.clone()))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .when(item.is_full_release, |r| {
                                        r.child(Tag::info().xsmall().child("1.0"))
                                    })
                                    .when_some(owned_id, |r, _| {
                                        r.child(
                                            Tag::success()
                                                .xsmall()
                                                .child(t("manage.news.releases.in_library")),
                                        )
                                    })
                                    .when_some(first_genre, |r, g| {
                                        r.child(div().text_xs().text_color(muted).child(g))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .when_some(item.discount_pct, |r, pct| {
                                        r.child(Tag::success().xsmall().child(t_args(
                                            "manage.deals.discount",
                                            &[("percent", &pct.to_string())],
                                        )))
                                    })
                                    .when_some(price_label, |r, price| {
                                        r.child(div().text_xs().font_semibold().child(price))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_releases_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let msg = if let Some(err) = &self.releases.error {
            format!("{} {}", t("manage.news.releases.load_failed"), err)
        } else if self.releases.snapshot.rate_limited {
            t("manage.news.rate_limited").to_string()
        } else if self.releases.snapshot.offline {
            t("manage.news.offline_cached").to_string()
        } else {
            return None;
        };
        Some(
            div()
                .text_xs()
                .text_color(muted)
                .child(msg)
                .into_any_element(),
        )
    }

    fn render_releases_toolbar(&self, today: NaiveDate, cx: &mut Context<Self>) -> AnyElement {
        let platform = self.releases.platform;
        let plat_btn = |id: &'static str, label: SharedString, target: PlatformFilter| {
            let btn = Button::new(id).small().label(label);
            let btn = if platform == target {
                btn.primary()
            } else {
                btn.outline()
            };
            btn.on_click(cx.listener(move |this, _, _, cx| {
                if this.releases.platform != target {
                    this.releases.platform = target;
                    cx.notify();
                }
            }))
        };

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

        let genres = top_genres(&self.releases.snapshot);
        let selected_genre = self.releases.genre.clone();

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
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::new("releases-prev-week")
                                            .small()
                                            .outline()
                                            .icon(IconName::ChevronLeft)
                                            .tooltip(t("manage.news.releases.prev_week"))
                                            .accessibility_label(t(
                                                "manage.news.releases.prev_week",
                                            ))
                                            .disabled(self.releases.week_offset <= MIN_WEEK_OFFSET)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.releases.week_offset > MIN_WEEK_OFFSET {
                                                    this.releases.week_offset -= 1;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        div().px_2().text_sm().font_semibold().child(range_label),
                                    )
                                    .child(
                                        Button::new("releases-next-week")
                                            .small()
                                            .outline()
                                            .icon(IconName::ChevronRight)
                                            .tooltip(t("manage.news.releases.next_week"))
                                            .accessibility_label(t(
                                                "manage.news.releases.next_week",
                                            ))
                                            .disabled(self.releases.week_offset >= MAX_WEEK_OFFSET)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.releases.week_offset < MAX_WEEK_OFFSET {
                                                    this.releases.week_offset += 1;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .when(self.releases.week_offset != 0, |row| {
                                        row.child(
                                            Button::new("releases-this-week")
                                                .small()
                                                .ghost()
                                                .label(t("manage.news.releases.this_week"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.releases.week_offset = 0;
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(plat_btn(
                                        "rel-plat-all",
                                        t("manage.news.releases.all_platforms"),
                                        PlatformFilter::All,
                                    ))
                                    .child(plat_btn(
                                        "rel-plat-win",
                                        t("manage.news.releases.windows"),
                                        PlatformFilter::Windows,
                                    ))
                                    .child(plat_btn(
                                        "rel-plat-linux",
                                        t("manage.news.releases.linux"),
                                        PlatformFilter::Linux,
                                    ))
                                    .child(plat_btn(
                                        "rel-plat-mac",
                                        t("manage.news.releases.macos"),
                                        PlatformFilter::MacOs,
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .w(rems(13.))
                                    .child(Input::new(&self.releases_search).small()),
                            )
                            .child(
                                Button::new("releases-refresh")
                                    .small()
                                    .outline()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.releases.refreshing)
                                    .tooltip(t("manage.news.refresh"))
                                    .accessibility_label(t("manage.news.refresh"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_releases(true, window, cx);
                                    })),
                            ),
                    ),
            )
            .when(!genres.is_empty(), |v| {
                let all_genre_btn = {
                    let btn = Button::new("rel-genre-all")
                        .xsmall()
                        .label(t("manage.news.releases.all_genres"));
                    let btn = if selected_genre.is_none() {
                        btn.primary()
                    } else {
                        btn.ghost()
                    };
                    btn.on_click(cx.listener(|this, _, _, cx| {
                        if this.releases.genre.is_some() {
                            this.releases.genre = None;
                            cx.notify();
                        }
                    }))
                };
                v.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(all_genre_btn)
                        .children(genres.into_iter().map(|g| {
                            let active = selected_genre.as_deref() == Some(g.as_str());
                            let btn = Button::new(ElementId::Name(format!("rel-genre-{g}").into()))
                                .xsmall()
                                .label(g.clone());
                            let btn = if active { btn.primary() } else { btn.ghost() };
                            btn.on_click(cx.listener(move |this, _, _, cx| {
                                if this.releases.genre.as_deref() != Some(g.as_str()) {
                                    this.releases.genre = Some(g.clone());
                                    cx.notify();
                                }
                            }))
                        })),
                )
            })
            .into_any_element()
    }
}
