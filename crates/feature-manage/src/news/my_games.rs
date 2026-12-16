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
    AnyElement, Context, InteractiveElement as _, IntoElement, ListAlignment, ListState,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, px, rems,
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

/// Flattened virtual-list row for `My games` feed: either a time-bucket header
/// or a feed group card referencing `MyGamesState::cached_rows[idx]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FeedListItem {
    BucketHeader(TimeBucket),
    Group(usize),
}

#[derive(PartialEq, Eq)]
pub(super) struct MyGamesCacheKey {
    entries_ptr: usize,
    entries_len: usize,
    first_gid: Option<String>,
    kind_filter: Option<NewsKind>,
    hide_promos: bool,
    unread_only: bool,
    store_filter: Option<Runner>,
    query: String,
    day_bucket: i64,
    last_visited_at: u64,
    read_gids: Vec<String>,
    unread_override_gids: Vec<String>,
    expanded_groups: HashSet<String>,
}

/// UI state for the `My games` sub-view.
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
    pub(super) list_state: ListState,
    pub(super) cached_filtered: Rc<Vec<usize>>,
    pub(super) cached_rows: Rc<Vec<FeedRow>>,
    pub(super) cached_list_items: Rc<Vec<FeedListItem>>,
    pub(super) cached_unread_count: usize,
    pub(super) cache_key: Option<MyGamesCacheKey>,
}

impl Default for MyGamesState {
    fn default() -> Self {
        Self {
            scope: NewsScope::default(),
            kind_filter: None,
            hide_promos: false,
            unread_only: false,
            store_filter: None,
            query: String::new(),
            snapshot: NewsFeedSnapshot::default(),
            session_last_visited_at: 0,
            selected_gid: None,
            expanded_groups: HashSet::new(),
            heading_offsets: Rc::new(RefCell::new(HashMap::new())),
            active_heading: None,
            loaded: false,
            initial_loading: false,
            refreshing: false,
            error: None,
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            cached_filtered: Rc::default(),
            cached_rows: Rc::default(),
            cached_list_items: Rc::default(),
            cached_unread_count: 0,
            cache_key: None,
        }
    }
}

impl MyGamesState {
    fn ensure_derived(&mut self, now_ts: u64, news_state: &NewsState) {
        let entries_ptr = self.snapshot.entries.as_ptr() as usize;
        let entries_len = self.snapshot.entries.len();
        let first_gid = self.snapshot.entries.first().map(|e| e.item.gid.as_str());
        let day_bucket = i64::try_from(now_ts).unwrap_or(0).div_euclid(86_400);

        let hit = self.cache_key.as_ref().is_some_and(|k| {
            k.entries_ptr == entries_ptr
                && k.entries_len == entries_len
                && k.first_gid.as_deref() == first_gid
                && k.kind_filter == self.kind_filter
                && k.hide_promos == self.hide_promos
                && k.unread_only == self.unread_only
                && k.store_filter == self.store_filter
                && k.query == self.query
                && k.day_bucket == day_bucket
                && k.last_visited_at == news_state.last_visited_at
                && k.read_gids == news_state.read_gids
                && k.unread_override_gids == news_state.unread_override_gids
                && k.expanded_groups == self.expanded_groups
        });
        if hit {
            return;
        }

        let only_expand_changed = self.cache_key.as_ref().is_some_and(|k| {
            k.entries_ptr == entries_ptr
                && k.entries_len == entries_len
                && k.first_gid.as_deref() == first_gid
                && k.kind_filter == self.kind_filter
                && k.hide_promos == self.hide_promos
                && k.unread_only == self.unread_only
                && k.store_filter == self.store_filter
                && k.query == self.query
                && k.day_bucket == day_bucket
                && k.last_visited_at == news_state.last_visited_at
                && k.read_gids == news_state.read_gids
                && k.unread_override_gids == news_state.unread_override_gids
        });

        let filtered = filter_entries_full(
            &self.snapshot.entries,
            self.kind_filter,
            self.hide_promos,
            self.unread_only,
            self.store_filter,
            Some(news_state),
            &self.query,
        );
        let rows = group_rows(
            &self.snapshot.entries,
            &filtered,
            now_ts,
            &self.expanded_groups,
        );
        let mut items = Vec::with_capacity(rows.len() + 4);
        let mut last_bucket: Option<TimeBucket> = None;
        for (row_idx, row) in rows.iter().enumerate() {
            if last_bucket != Some(row.bucket) {
                last_bucket = Some(row.bucket);
                items.push(FeedListItem::BucketHeader(row.bucket));
            }
            if self.snapshot.entries.get(row.entry_idx).is_some() {
                items.push(FeedListItem::Group(row_idx));
            }
        }
        let prev_len = self.cached_list_items.len();
        let next_len = items.len();
        if only_expand_changed && prev_len == next_len {
            for (item_idx, item) in items.iter().enumerate() {
                if let FeedListItem::Group(row_idx) = *item {
                    let prev_exp = self.cached_rows.get(row_idx).is_some_and(|r| r.expanded);
                    let next_exp = rows.get(row_idx).is_some_and(|r| r.expanded);
                    if prev_exp != next_exp {
                        self.list_state.splice(item_idx..item_idx + 1, 1);
                    }
                }
            }
        } else {
            self.list_state.reset(next_len);
        }

        let unread_count = self
            .snapshot
            .entries
            .iter()
            .filter(|e| !self.hide_promos || !e.item.kind.is_promo())
            .filter(|e| news_state.is_update_unread(e.item.date, &e.item.gid))
            .count();

        self.cached_filtered = Rc::new(filtered);
        self.cached_rows = Rc::new(rows);
        self.cached_list_items = Rc::new(items);
        self.cached_unread_count = unread_count;
        self.cache_key = Some(MyGamesCacheKey {
            entries_ptr,
            entries_len,
            first_gid: first_gid.map(str::to_owned),
            kind_filter: self.kind_filter,
            hide_promos: self.hide_promos,
            unread_only: self.unread_only,
            store_filter: self.store_filter,
            query: self.query.clone(),
            day_bucket,
            last_visited_at: news_state.last_visited_at,
            read_gids: news_state.read_gids.clone(),
            unread_override_gids: news_state.unread_override_gids.clone(),
            expanded_groups: self.expanded_groups.clone(),
        });
    }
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
        self.my_games.ensure_derived(now_ts, &self.news_state);
        let filtered = Rc::clone(&self.my_games.cached_filtered);
        let rows = Rc::clone(&self.my_games.cached_rows);
        let list_items = Rc::clone(&self.my_games.cached_list_items);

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

        let unread_count = self.my_games.cached_unread_count;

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
            let reader_el = self.render_reader_pane(selected_idx, now_ts, window, cx);
            let width_tracker = self.body_width.clone();
            let layout: AnyElement = if wide {
                let virtual_list =
                    self.render_feed_virtual_list(list_items, rows, selected_idx, now_ts, cx);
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
                            .pr_1()
                            .child(virtual_list),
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
                let list_el = self.render_feed_list(&rows, selected_idx, now_ts, cx);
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

#[cfg(test)]
mod cache_tests {
    use super::*;
    use irori_core::GameId;
    use irori_services::{NewsKind, SteamNewsItem};

    fn entry(gid: &str, title: &str, date: u64) -> GameNewsEntry {
        GameNewsEntry {
            game_id: GameId::new(Runner::Steam, "400"),
            app_id: 400,
            title: title.to_owned(),
            store: Runner::Steam,
            via_steam: false,
            is_installed: true,
            item: SteamNewsItem {
                gid: gid.to_owned(),
                title: format!("{title} update {gid}"),
                url: String::new(),
                author: String::new(),
                contents: String::new(),
                feedlabel: String::new(),
                feedname: String::new(),
                appid: 400,
                is_external_url: false,
                date,
                kind: NewsKind::PatchNotes,
                tags: Vec::new(),
            },
        }
    }

    #[test]
    fn ensure_derived_caches_across_frames_and_invalidates_on_change() {
        let mut state = MyGamesState::default();
        state.snapshot.entries = vec![
            entry("1", "Portal", 1_700_000_000),
            entry("2", "Portal", 1_699_999_900),
        ];
        let news_state = NewsState::default();
        state.ensure_derived(1_700_000_100, &news_state);
        let first_rows = Rc::clone(&state.cached_rows);
        let first_items = Rc::clone(&state.cached_list_items);
        assert_eq!(first_rows.len(), 1);
        assert_eq!(first_rows[0].collapsed_siblings.len(), 1);
        assert_eq!(first_items.len(), 2); // BucketHeader + Group

        // Repeat with unchanged inputs reuses cached Rc allocations.
        state.ensure_derived(1_700_000_150, &news_state);
        assert!(Rc::ptr_eq(&first_rows, &state.cached_rows));
        assert!(Rc::ptr_eq(&first_items, &state.cached_list_items));

        // Toggling group expansion invalidates and preserves item count.
        let key = first_rows[0].group_key.clone();
        state.expanded_groups.insert(key);
        state.ensure_derived(1_700_000_150, &news_state);
        assert!(!Rc::ptr_eq(&first_rows, &state.cached_rows));
        assert!(state.cached_rows[0].expanded);
    }
}
