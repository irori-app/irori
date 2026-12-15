//! `My games` sub-view inside `Stores -> News`: scope picker, kind filters,
//! time-grouped feed list with automatic hotfix collapsing, and native reader
//! pane with live game actions and one-click mute with undo.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px, rems,
};
use irori_core::Runner;
use irori_services::{GameNewsEntry, NewsFeedSnapshot, NewsKind, NewsScope, NewsState};
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};

use super::{NewsSection, notice_strip, now_unix};

/// Minimum width (in rem) for side-by-side list + reader layout.
const SPLIT_MIN_REM: f32 = 56.;
/// Fixed width (in rem) of the left feed list column in split mode.
const LIST_COLUMN_REM: f32 = 20.5;

/// Chronological time bucket for grouping feed cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TimeBucket {
    Today,
    Yesterday,
    ThisWeek,
    Earlier,
}

impl TimeBucket {
    pub(crate) fn from_timestamps(item_ts: u64, now_ts: u64) -> Self {
        let item_i64 = i64::try_from(item_ts).unwrap_or(0);
        let now_i64 = i64::try_from(now_ts).unwrap_or(0);
        let days = (now_i64 - item_i64).div_euclid(86_400);
        match days {
            i64::MIN..=0 => Self::Today,
            1 => Self::Yesterday,
            2..=6 => Self::ThisWeek,
            _ => Self::Earlier,
        }
    }

    pub(crate) fn label(self) -> SharedString {
        match self {
            Self::Today => t("manage.news.bucket.today"),
            Self::Yesterday => t("manage.news.bucket.yesterday"),
            Self::ThisWeek => t("manage.news.bucket.this_week"),
            Self::Earlier => t("manage.news.bucket.earlier"),
        }
    }
}

/// One visible entry row in the feed list, with optional collapsed hotfixes
/// from the same game directly beneath it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FeedRow {
    pub entry_idx: usize,
    pub bucket: TimeBucket,
    pub group_key: String,
    pub collapsed_siblings: Vec<usize>,
    pub expanded: bool,
}

/// Filter entries by optional kind, promo visibility, unread state, store, and
/// case-insensitive game/post title search.
#[cfg(test)]
pub(crate) fn filter_entries(
    entries: &[GameNewsEntry],
    kind_filter: Option<NewsKind>,
    hide_promos: bool,
    query: &str,
) -> Vec<usize> {
    filter_entries_full(entries, kind_filter, hide_promos, false, None, None, query)
}

/// Full filter predicate including `Unread` toggle and optional store filter.
pub(crate) fn filter_entries_full(
    entries: &[GameNewsEntry],
    kind_filter: Option<NewsKind>,
    hide_promos: bool,
    unread_only: bool,
    store_filter: Option<Runner>,
    news_state: Option<&NewsState>,
    query: &str,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !hide_promos || !e.item.kind.is_promo())
        .filter(|(_, e)| kind_filter.is_none_or(|wanted| e.item.kind == wanted))
        .filter(|(_, e)| store_filter.is_none_or(|wanted| e.store == wanted))
        .filter(|(_, e)| {
            !unread_only
                || news_state.is_some_and(|st| st.is_update_unread(e.item.date, &e.item.gid))
        })
        .filter(|(_, e)| {
            q.is_empty()
                || e.title.to_lowercase().contains(&q)
                || e.item.title.to_lowercase().contains(&q)
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Group filtered entry indices into chronological buckets and collapse
/// consecutive posts from the same game within the same bucket.
pub(crate) fn group_rows(
    entries: &[GameNewsEntry],
    filtered: &[usize],
    now_ts: u64,
    expanded_groups: &HashSet<String>,
) -> Vec<FeedRow> {
    let mut rows: Vec<FeedRow> = Vec::with_capacity(filtered.len());
    let mut pos = 0;
    while pos < filtered.len() {
        let Some(&first_idx) = filtered.get(pos) else {
            break;
        };
        let Some(first) = entries.get(first_idx) else {
            pos += 1;
            continue;
        };
        let bucket = TimeBucket::from_timestamps(first.item.date, now_ts);
        let mut run_end = pos + 1;
        while let Some(&next_idx) = filtered.get(run_end) {
            let Some(next) = entries.get(next_idx) else {
                break;
            };
            if next.game_id == first.game_id
                && TimeBucket::from_timestamps(next.item.date, now_ts) == bucket
            {
                run_end += 1;
            } else {
                break;
            }
        }
        let group_key = format!("{:?}:{}:{}", bucket, first.game_id.key(), first.item.gid);
        let siblings: Vec<usize> = filtered
            .get(pos + 1..run_end)
            .map(<[usize]>::to_vec)
            .unwrap_or_default();
        let expanded = !siblings.is_empty() && expanded_groups.contains(&group_key);
        rows.push(FeedRow {
            entry_idx: first_idx,
            bucket,
            group_key,
            collapsed_siblings: siblings,
            expanded,
        });
        pos = run_end;
    }
    rows
}

pub(super) fn format_date(ts: u64, now_ts: u64) -> String {
    let ts_i64 = i64::try_from(ts).unwrap_or(0);
    let now_i64 = i64::try_from(now_ts).unwrap_or(0);
    let days = (now_i64 - ts_i64).div_euclid(86_400);
    match days {
        i64::MIN..=0 => t("manage.news.bucket.today").to_string(),
        1 => t("manage.news.bucket.yesterday").to_string(),
        2..=6 => t_args("manage.news.days_ago", &[("count", &days.to_string())]).to_string(),
        _ => match (
            chrono::DateTime::from_timestamp(ts_i64, 0),
            chrono::DateTime::from_timestamp(now_i64, 0),
        ) {
            (Some(dt), Some(now_dt)) => {
                use chrono::Datelike as _;
                let date = dt.date_naive();
                calendar_date(date, date.year() != now_dt.date_naive().year())
            }
            _ => String::new(),
        },
    }
}

pub(super) fn store_chip_label(store: Runner, via_steam: bool) -> SharedString {
    if via_steam {
        t_args("manage.news.via_steam", &[("store", store.store_name())])
    } else {
        t("manage.news.source_steam")
    }
}

/// UI state for the `My games` sub-view.
#[derive(Default)]
pub(crate) struct MyGamesState {
    pub scope: NewsScope,
    pub kind_filter: Option<NewsKind>,
    pub hide_promos: bool,
    pub unread_only: bool,
    pub store_filter: Option<Runner>,
    pub query: String,
    pub snapshot: NewsFeedSnapshot,
    pub session_last_visited_at: u64,
    pub selected_gid: Option<String>,
    pub expanded_groups: HashSet<String>,
    pub heading_offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    pub active_heading: Option<usize>,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    pub error: Option<SharedString>,
}

impl MyGamesState {
    /// Ensure `selected_gid` points to a currently visible post when possible.
    pub(crate) fn sync_selection(&mut self, news_state: &NewsState) {
        let filtered = filter_entries_full(
            &self.snapshot.entries,
            self.kind_filter,
            self.hide_promos,
            self.unread_only,
            self.store_filter,
            Some(news_state),
            &self.query,
        );
        let still_visible = self.selected_gid.as_deref().is_some_and(|sel| {
            filtered.iter().any(|&idx| {
                self.snapshot
                    .entries
                    .get(idx)
                    .is_some_and(|e| e.item.gid == sel)
            })
        });
        if !still_visible {
            self.heading_offsets.borrow_mut().clear();
            self.active_heading = None;
            self.selected_gid = filtered
                .first()
                .and_then(|&idx| self.snapshot.entries.get(idx))
                .map(|e| e.item.gid.clone());
        }
    }
}

impl NewsSection {
    pub(crate) fn render_my_games(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now_ts = now_unix();
        let filtered = filter_entries_full(
            &self.my_games.snapshot.entries,
            self.my_games.kind_filter,
            self.my_games.hide_promos,
            self.my_games.unread_only,
            self.my_games.store_filter,
            Some(&self.news_state),
            &self.my_games.query,
        );
        let rows = group_rows(
            &self.my_games.snapshot.entries,
            &filtered,
            now_ts,
            &self.my_games.expanded_groups,
        );

        let selected_idx = self
            .my_games
            .selected_gid
            .as_deref()
            .and_then(|gid| {
                filtered.iter().copied().find(|&idx| {
                    self.my_games
                        .snapshot
                        .entries
                        .get(idx)
                        .is_some_and(|e| e.item.gid == gid)
                })
            })
            .or_else(|| filtered.first().copied());

        let unread_count = self
            .my_games
            .snapshot
            .entries
            .iter()
            .filter(|e| !self.my_games.hide_promos || !e.item.kind.is_promo())
            .filter(|e| self.news_state.is_update_unread(e.item.date, &e.item.gid))
            .count();

        let toolbar = self.render_my_games_toolbar(unread_count, window, cx);
        let notice = self.render_my_games_notice(cx);

        let body: AnyElement = if self.my_games.initial_loading && filtered.is_empty() {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(
                    v_flex()
                        .w(rems(LIST_COLUMN_REM))
                        .gap_2p5()
                        .child(Skeleton::new().h(rems(5.5)).w_full())
                        .child(Skeleton::new().h(rems(5.5)).w_full())
                        .child(Skeleton::new().h(rems(5.5)).w_full()),
                )
                .child(Skeleton::new().flex_1().h(rems(20.)))
                .into_any_element()
        } else if self.my_games.snapshot.entries.is_empty() {
            self.render_my_games_empty(false, cx)
        } else if filtered.is_empty() {
            self.render_my_games_empty(true, cx)
        } else {
            let measured = self.body_width.get();
            let wide = measured <= px(0.) || (measured / window.rem_size()) >= SPLIT_MIN_REM;
            let list_el = self.render_feed_list(&rows, selected_idx, now_ts, cx);
            let reader_el = self.render_reader_pane(selected_idx, now_ts, window, cx);
            let width_tracker = self.body_width.clone();
            let layout: AnyElement = if wide {
                h_flex()
                    .size_full()
                    .min_h_0()
                    .items_stretch()
                    .gap_4()
                    .child(
                        div()
                            .id("news-feed-list-scroll")
                            .w(rems(LIST_COLUMN_REM))
                            .h_full()
                            .min_h_0()
                            .flex_shrink_0()
                            .overflow_y_scrollbar()
                            .pr_1()
                            .child(list_el),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .min_w_0()
                            .child(
                                div()
                                    .id("news-reader-pane-scroll")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.my_games_reader_scroll)
                                    .pr_1()
                                    .child(reader_el),
                            )
                            .vertical_scrollbar(&self.my_games_reader_scroll),
                    )
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .child(
                        div()
                            .id("news-stacked-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.my_games_reader_scroll)
                            .child(v_flex().w_full().gap_4().child(list_el).child(reader_el)),
                    )
                    .vertical_scrollbar(&self.my_games_reader_scroll)
                    .into_any_element()
            };
            div()
                .relative()
                .flex_1()
                .min_h_0()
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
                .child(layout)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(toolbar)
            .children(notice)
            .child(body)
            .into_any_element()
    }

    fn render_my_games_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let (icon, tone, msg) = if let Some(err) = &self.my_games.error {
            (
                IconName::CircleAlert,
                theme.danger,
                format!("{} {}", t("manage.news.load_failed"), err),
            )
        } else if self.my_games.snapshot.rate_limited {
            (
                IconName::Clock,
                theme.warning,
                t("manage.news.rate_limited").to_string(),
            )
        } else if self.my_games.snapshot.offline {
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
}
