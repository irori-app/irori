//! `Releases` sub-view inside `Stores -> News`: Steam Personal Calendar-style
//! weekly release strip showing concrete releases inside the `now - 7d ..= now + 30d`
//! window with daily columns, stacked game capsules, week navigation, platform
//! and genre filters, and library ownership cross-check.

mod model;

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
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
use irori_core::GameId;
use irori_services::StoreReleaseItem;
use irori_ui::art::art_store;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::panel;
use irori_ui::{Route, backend, navigate};

use self::model::{CachedCalendarDay, day_column_label, today_utc};
pub(crate) use self::model::{PlatformFilter, ReleasesState, monday_of_week, row_major_art_urls};
#[cfg(test)]
pub(crate) use self::model::{build_calendar_week, build_search_days, filter_releases};
use super::{NewsSection, now_unix};
use crate::common::card;

/// Minimum width (in rem) for the 7-column weekly calendar layout.
const CALENDAR_WIDE_REM: f32 = 58.;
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
        self.sync_image_cache_capacity(visible_total, cx);

        if !self.releases.combined.is_empty() && visible_total > 0 {
            let store = art_store(cx);
            store.update(cx, |store, cx| {
                for url in
                    row_major_art_urls(&self.releases.derived().days, &self.releases.combined)
                {
                    let _ = store.get(url, RELEASE_COVER_WIDTH, false, cx);
                }
            });
        }

        let toolbar = self.render_releases_toolbar(today, cx);
        let notice = self.render_releases_notice(cx);

        let body: AnyElement =
            if self.releases.initial_loading && self.releases.combined.is_empty() {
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
                let wide =
                    measured <= px(0.) || (measured / window.rem_size()) >= CALENDAR_WIDE_REM;
                let width_tracker = self.releases_width.clone();
                let items = &self.releases.combined;
                let owned = &self.releases.owned_steam;

                let grid: AnyElement =
                    if visible_total == 0 {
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
                            .children(derived.days.iter().map(|day| {
                                self.render_calendar_column(day, items, owned, true, cx)
                            }))
                            .into_any_element()
                    } else if wide {
                        h_flex()
                            .w_full()
                            .items_stretch()
                            .gap_2p5()
                            .children(derived.days.iter().map(|day| {
                                self.render_calendar_column(day, items, owned, false, cx)
                            }))
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .gap_3()
                            .children(
                                derived
                                    .days
                                    .iter()
                                    .filter(|day| !day.item_indices.is_empty() || day.is_today)
                                    .map(|day| {
                                        self.render_calendar_column(day, items, owned, false, cx)
                                    }),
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
        day: &CachedCalendarDay,
        items: &[StoreReleaseItem],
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
            .when(day.item_indices.is_empty(), |col| {
                col.child(
                    div()
                        .py_4()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.news.releases.day_empty")),
                )
            })
            .children(
                day.item_indices
                    .iter()
                    .filter_map(|&idx| items.get(idx))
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
            .when(!self.releases.top_genres.is_empty(), |v| {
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
                        .children(self.releases.top_genres.iter().map(|g| {
                            let active = selected_genre.as_deref() == Some(g.as_str());
                            let btn = Button::new(ElementId::Name(format!("rel-genre-{g}").into()))
                                .xsmall()
                                .label(g.clone());
                            let btn = if active { btn.primary() } else { btn.ghost() };
                            let genre_val = g.clone();
                            btn.on_click(cx.listener(move |this, _, _, cx| {
                                if this.releases.genre.as_deref() != Some(genre_val.as_str()) {
                                    this.releases.genre = Some(genre_val.clone());
                                    cx.notify();
                                }
                            }))
                        })),
                )
            })
            .into_any_element()
    }
}
