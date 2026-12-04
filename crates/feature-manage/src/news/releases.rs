//! `Releases` sub-view inside `Stores -> News`: Steam Personal Calendar-style
//! weekly release strip showing concrete releases inside the `now - 7d ..= now + 30d`
//! window with daily columns, stacked game capsules, week navigation, platform
//! and genre filters, and library ownership cross-check.

mod model;

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, canvas, div, px, rems, uniform_list,
};
use irori_core::GameId;
use irori_services::StoreReleaseItem;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::panel;
use irori_ui::{Route, backend, navigate};

use self::model::{
    CachedCalendarDay, day_column_label, day_short_parts, is_collapsed_empty_day, today_utc,
};
pub(crate) use self::model::{PlatformFilter, ReleasesState, monday_of_week};
#[cfg(test)]
pub(crate) use self::model::{
    build_calendar_week, build_search_days, filter_releases,
    is_collapsed_empty_day as is_collapsed_empty_day_for_test, row_major_art_urls,
};
use super::{NewsSection, now_unix};
use crate::common::card;

/// Minimum width (in rem) for the 7-column weekly calendar layout.
const CALENDAR_WIDE_REM: f32 = 58.;
/// Fixed uniform height (in rem) of a release capsule in virtualized rows.
const RELEASE_CAPSULE_HEIGHT_REM: f32 = 10.75;
/// Earliest week offset (covers up to 7 days back).
const MIN_WEEK_OFFSET: i32 = -1;
/// Latest week offset (covers up to 30 days ahead).
const MAX_WEEK_OFFSET: i32 = 4;
/// Requested thumbnail width for Steam `header.jpg` capsules (460x215 native,
/// rounds to the 480 bucket and hits `ArtStore`'s zero-decode passthrough).
const RELEASE_COVER_WIDTH: u32 = 460;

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
        // Virtualized release rows mount only visible rows (~4 rows x up to 7
        // columns), so avoid growing the image cache to all releases in a week.
        self.sync_image_cache_capacity(visible_total.min(28), window, cx);

        let toolbar = self.render_releases_toolbar(today, cx);
        let notice = self.render_releases_notice(cx);

        let body: AnyElement = if self.releases.initial_loading && self.releases.combined.is_empty()
        {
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
        } else if self.releases.combined.is_empty() {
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
        } else if self.releases.derived().filtered_empty {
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
            let derived = self.releases.derived();
            let searching = derived.searching;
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
            } else if wide && !searching {
                let header_row = h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_stretch()
                    .gap_2p5()
                    .pr_1()
                    .children(derived.days.iter().map(|day| {
                        let collapsed = is_collapsed_empty_day(day, false);
                        self.render_calendar_day_header(day, collapsed, cx)
                    }));
                let max_rows = derived
                    .days
                    .iter()
                    .map(|d| d.item_indices.len())
                    .max()
                    .unwrap_or(0)
                    .max(1);
                let rows = uniform_list(
                    "releases-calendar-rows",
                    max_rows,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let days = this.releases.derived().days.clone();
                        let items = this.releases.combined.clone();
                        let owned = this.releases.owned_steam.clone();
                        range
                            .map(|row_ix| {
                                h_flex()
                                    .w_full()
                                    .items_stretch()
                                    .gap_2p5()
                                    .pb_2()
                                    .pr_1()
                                    .children(days.iter().map(|day| {
                                        if is_collapsed_empty_day(day, false) {
                                            div().w(rems(4.5)).flex_shrink_0().into_any_element()
                                        } else if let Some(&idx) = day.item_indices.get(row_ix)
                                            && let Some(item) = items.get(idx)
                                        {
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(this.render_calendar_capsule(
                                                    item, None, &owned, cx,
                                                ))
                                                .into_any_element()
                                        } else if row_ix == 0 && day.item_indices.is_empty() {
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .py_4()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(t("manage.news.releases.day_empty"))
                                                .into_any_element()
                                        } else {
                                            div().flex_1().min_w_0().into_any_element()
                                        }
                                    }))
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full()
                .track_scroll(&self.releases_scroll);

                v_flex()
                    .size_full()
                    .min_h_0()
                    .gap_2()
                    .child(header_row)
                    .child(rows)
                    .into_any_element()
            } else {
                let cols: usize = if wide { 4 } else { 1 };
                let flat: Vec<(NaiveDate, usize)> = derived
                    .days
                    .iter()
                    .flat_map(|day| day.item_indices.iter().map(move |&idx| (day.date, idx)))
                    .collect();
                let row_count = flat.len().div_ceil(cols);
                uniform_list(
                    "releases-flat-rows",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let items = this.releases.combined.clone();
                        let owned = this.releases.owned_steam.clone();
                        range
                            .map(|row_ix| {
                                let start = row_ix * cols;
                                let end = (start + cols).min(flat.len());
                                let row_cards: Vec<AnyElement> = flat[start..end]
                                    .iter()
                                    .filter_map(|&(date, idx)| {
                                        let item = items.get(idx)?;
                                        let label = day_column_label(date);
                                        Some(this.render_calendar_capsule(
                                            item,
                                            Some(label.into()),
                                            &owned,
                                            cx,
                                        ))
                                    })
                                    .collect();
                                div()
                                    .w_full()
                                    .pb_2p5()
                                    .pr_1()
                                    .grid()
                                    .grid_cols(cols as u16)
                                    .gap_2p5()
                                    .children(row_cards)
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.releases_scroll)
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
                .child(grid)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(div().flex_shrink_0().w_full().child(toolbar))
            .children(notice)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }

    fn render_calendar_day_header(
        &self,
        day: &CachedCalendarDay,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        if collapsed {
            let (weekday, md) = day_short_parts(day.date);
            let empty_tip = t("manage.news.releases.day_empty");
            return v_flex()
                .id(ElementId::Name(format!("release-day-empty-{md}").into()))
                .debug_selector(|| "release-col-collapsed".into())
                .w(rems(4.5))
                .flex_shrink_0()
                .items_center()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border.opacity(0.6))
                .bg(theme.group_box.opacity(0.32))
                .p_2()
                .gap_0p5()
                .tooltip(move |window, cx| Tooltip::new(empty_tip.clone()).build(window, cx))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .child(weekday),
                )
                .child(div().text_xs().text_color(muted).child(md))
                .into_any_element();
        }

        let border = if day.is_today {
            theme.primary.opacity(0.65)
        } else {
            theme.border
        };
        let header_fg = if day.is_today {
            theme.primary
        } else {
            theme.foreground
        };
        let bg = if day.is_today {
            theme.list_active.opacity(0.55)
        } else {
            theme.group_box.opacity(0.55)
        };
        let count_label = day.item_indices.len().to_string();

        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_1()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(border)
            .bg(bg)
            .px_2p5()
            .py_2()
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
                        .outline()
                        .xsmall()
                        .child(t("manage.news.releases.today")),
                )
            })
            .when(!day.is_today, |r| {
                r.child(div().text_xs().text_color(muted).child(count_label))
            })
            .into_any_element()
    }

    fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        date_badge: Option<SharedString>,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let placeholder_bg = theme.muted.opacity(0.35);
        let cover: AnyElement = match item
            .header_image
            .as_deref()
            .map(|url| art_image(url, RELEASE_COVER_WIDTH, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .w_full()
                .h(rems(5.2))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().w_full().h(rems(5.2)).into_any_element(),
            Some(ArtImage::Missing) | None => div()
                .w_full()
                .h(rems(5.2))
                .bg(placeholder_bg)
                .into_any_element(),
        };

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
        let store_tip = owned_id
            .is_none()
            .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
            .flatten();
        let first_genre = item.genres.first().cloned();

        card(cx)
            .id(ElementId::Name(
                format!("release-cap-{}", item.appid).into(),
            ))
            .h(rems(RELEASE_CAPSULE_HEIGHT_REM))
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .when_some(store_tip, |el, dest| {
                el.tooltip(move |window, cx| Tooltip::new(dest.clone()).build(window, cx))
            })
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
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p_2()
                    .gap_1()
                    .when_some(date_badge, |v, badge| {
                        v.child(div().text_xs().text_color(muted).truncate().child(badge))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(item.name.clone()),
                    )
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
                                        r.child(Tag::info().outline().xsmall().child("1.0"))
                                    })
                                    .when_some(owned_id, |r, _| {
                                        r.child(
                                            Tag::success()
                                                .outline()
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
                                        r.child(Tag::success().outline().xsmall().child(t_args(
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
        let platform_label = match platform {
            PlatformFilter::All => t("manage.news.releases.all_platforms"),
            PlatformFilter::Windows => t("manage.news.releases.windows"),
            PlatformFilter::Linux => t("manage.news.releases.linux"),
            PlatformFilter::MacOs => t("manage.news.releases.macos"),
        };
        let view_plat = cx.entity().downgrade();
        let platform_dropdown = Button::new("releases-platform-dropdown")
            .outline()
            .rounded(ButtonRounded::Large)
            .dropdown_caret(true)
            .label(platform_label)
            .dropdown_menu(move |mut menu, _, _| {
                let options = [
                    (PlatformFilter::All, t("manage.news.releases.all_platforms")),
                    (PlatformFilter::Windows, t("manage.news.releases.windows")),
                    (PlatformFilter::Linux, t("manage.news.releases.linux")),
                    (PlatformFilter::MacOs, t("manage.news.releases.macos")),
                ];
                for (target, label) in options {
                    let v = view_plat.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(platform == target)
                            .on_click(move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    if this.releases.platform != target {
                                        this.releases.platform = target;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            });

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
                .outline()
                .rounded(ButtonRounded::Large)
                .dropdown_caret(true)
                .label(genre_label)
                .dropdown_menu(move |mut menu, _, _| {
                    let v_all = view_genre.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.news.releases.all_genres"))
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
                        menu = menu.item(PopupMenuItem::new(g.clone()).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = v_g.update(cx, |this, cx| {
                                    if this.releases.genre.as_deref() != Some(val.as_str()) {
                                        this.releases.genre = Some(val.clone());
                                        cx.notify();
                                    }
                                });
                            },
                        ));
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

        h_flex()
            .debug_selector(|| "news-releases-toolbar".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("releases-prev-week")
                            .outline()
                            .rounded(ButtonRounded::Large)
                            .icon(IconName::ChevronLeft)
                            .tooltip(t("manage.news.releases.prev_week"))
                            .accessibility_label(t("manage.news.releases.prev_week"))
                            .disabled(self.releases.week_offset <= MIN_WEEK_OFFSET)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.releases.week_offset > MIN_WEEK_OFFSET {
                                    this.releases.week_offset -= 1;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().px_2().text_sm().font_semibold().child(range_label))
                    .child(
                        Button::new("releases-next-week")
                            .outline()
                            .rounded(ButtonRounded::Large)
                            .icon(IconName::ChevronRight)
                            .tooltip(t("manage.news.releases.next_week"))
                            .accessibility_label(t("manage.news.releases.next_week"))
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
                                .ghost()
                                .rounded(ButtonRounded::Large)
                                .label(t("manage.news.releases.this_week"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.releases.week_offset = 0;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(platform_dropdown)
            .children(genre_dropdown)
            .into_any_element()
    }
}
