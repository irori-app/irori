//! `My games` sub-view inside `Stores -> News`: scope picker, kind filters,
//! time-grouped feed list with automatic hotfix collapsing, and native reader
//! pane with live game actions and one-click mute with undo.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_services_discover::{GameNewsEntry, NewsFeedSnapshot, NewsKind, NewsScope, NewsState};
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};

use super::widgets::{NewsListState, is_wide, scrollable_pane, width_tracked};
use super::{NewsSection, feed_notice, now_unix};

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
        let days = (i64::try_from(now_ts).unwrap_or(0) - i64::try_from(item_ts).unwrap_or(0))
            .div_euclid(86_400);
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
    let mut rows = Vec::with_capacity(filtered.len());
    let mut pos = 0;
    while let Some(&first_idx) = filtered.get(pos) {
        let Some(first) = entries.get(first_idx) else {
            pos += 1;
            continue;
        };
        let bucket = TimeBucket::from_timestamps(first.item.date, now_ts);
        let tail = filtered.get(pos + 1..).unwrap_or(&[]);
        let extra = tail
            .iter()
            .take_while(|&&idx| {
                entries.get(idx).is_some_and(|n| {
                    n.game_id == first.game_id
                        && TimeBucket::from_timestamps(n.item.date, now_ts) == bucket
                })
            })
            .count();
        let group_key = format!("{bucket:?}:{}:{}", first.game_id.key(), first.item.gid);
        let siblings = tail.get(..extra).map(<[usize]>::to_vec).unwrap_or_default();
        let expanded = !siblings.is_empty() && expanded_groups.contains(&group_key);
        rows.push(FeedRow {
            entry_idx: first_idx,
            bucket,
            group_key,
            collapsed_siblings: siblings,
            expanded,
        });
        pos += 1 + extra;
    }
    rows
}

pub(super) fn format_date(ts: u64, now_ts: u64) -> String {
    let (ts_i64, now_i64) = (
        i64::try_from(ts).unwrap_or(0),
        i64::try_from(now_ts).unwrap_or(0),
    );
    match (now_i64 - ts_i64).div_euclid(86_400) {
        i64::MIN..=0 => t("manage.news.bucket.today").to_string(),
        1 => t("manage.news.bucket.yesterday").to_string(),
        d @ 2..=6 => t_args("manage.news.days_ago", &[("count", &d.to_string())]).to_string(),
        _ => chrono::DateTime::from_timestamp(ts_i64, 0)
            .zip(chrono::DateTime::from_timestamp(now_i64, 0))
            .map(|(dt, now_dt)| {
                use chrono::Datelike as _;
                let date = dt.date_naive();
                calendar_date(date, date.year() != now_dt.date_naive().year())
            })
            .unwrap_or_default(),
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
pub(super) struct MyGamesFilterKey {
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
    pub(super) list_state: NewsListState,
    pub(super) cached_filtered: Rc<Vec<usize>>,
    pub(super) cached_rows: Rc<Vec<FeedRow>>,
    pub(super) cached_list_items: Rc<Vec<FeedListItem>>,
    pub(super) cached_unread_count: usize,
    pub(super) cache_key: Option<(MyGamesFilterKey, HashSet<String>)>,
}

impl MyGamesState {
    pub(crate) fn clear_cached_state(&mut self) {
        self.snapshot = NewsFeedSnapshot::default();
        self.loaded = false;
        self.initial_loading = false;
        self.refreshing = false;
    }

    fn filter_entries(&self, news_state: &NewsState) -> Vec<usize> {
        filter_entries_full(
            &self.snapshot.entries,
            self.kind_filter,
            self.hide_promos,
            self.unread_only,
            self.store_filter,
            Some(news_state),
            &self.query,
        )
    }

    fn ensure_derived(&mut self, now_ts: u64, news_state: &NewsState) {
        let filter_key = MyGamesFilterKey {
            entries_ptr: self.snapshot.entries.as_ptr() as usize,
            entries_len: self.snapshot.entries.len(),
            first_gid: self.snapshot.entries.first().map(|e| e.item.gid.clone()),
            kind_filter: self.kind_filter,
            hide_promos: self.hide_promos,
            unread_only: self.unread_only,
            store_filter: self.store_filter,
            query: self.query.clone(),
            day_bucket: i64::try_from(now_ts).unwrap_or(0).div_euclid(86_400),
            last_visited_at: news_state.last_visited_at,
            read_gids: news_state.read_gids.clone(),
            unread_override_gids: news_state.unread_override_gids.clone(),
        };
        let only_expand_changed = match &self.cache_key {
            Some((k, exp)) if *k == filter_key && *exp == self.expanded_groups => return,
            Some((k, _)) => *k == filter_key,
            None => false,
        };

        let filtered = self.filter_entries(news_state);
        let rows = group_rows(
            &self.snapshot.entries,
            &filtered,
            now_ts,
            &self.expanded_groups,
        );
        let mut items = Vec::with_capacity(rows.len() + 4);
        let mut last_bucket = None;
        for (row_idx, row) in rows.iter().enumerate() {
            if last_bucket != Some(row.bucket) {
                last_bucket = Some(row.bucket);
                items.push(FeedListItem::BucketHeader(row.bucket));
            }
            if self.snapshot.entries.get(row.entry_idx).is_some() {
                items.push(FeedListItem::Group(row_idx));
            }
        }
        if only_expand_changed && self.cached_list_items.len() == items.len() {
            for (item_idx, &item) in items.iter().enumerate() {
                if let FeedListItem::Group(row_idx) = item
                    && self.cached_rows.get(row_idx).is_some_and(|r| r.expanded)
                        != rows.get(row_idx).is_some_and(|r| r.expanded)
                {
                    self.list_state.0.splice(item_idx..item_idx + 1, 1);
                }
            }
        } else {
            self.list_state.0.reset(items.len());
        }

        self.cached_unread_count = self
            .snapshot
            .entries
            .iter()
            .filter(|e| {
                (!self.hide_promos || !e.item.kind.is_promo())
                    && news_state.is_update_unread(e.item.date, &e.item.gid)
            })
            .count();
        self.cached_filtered = Rc::new(filtered);
        self.cached_rows = Rc::new(rows);
        self.cached_list_items = Rc::new(items);
        self.cache_key = Some((filter_key, self.expanded_groups.clone()));
    }

    /// Ensure `selected_gid` points to a currently visible post when possible.
    pub(crate) fn sync_selection(&mut self, news_state: &NewsState) {
        let filtered = self.filter_entries(news_state);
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

        let toolbar = self.render_my_games_toolbar(self.my_games.cached_unread_count, window, cx);
        let notice = feed_notice(
            self.my_games.error.as_ref(),
            t("manage.news.load_failed"),
            self.my_games.snapshot.rate_limited,
            self.my_games.snapshot.offline,
            cx,
        );

        let body: AnyElement = if self.my_games.initial_loading && filtered.is_empty() {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(
                    v_flex()
                        .w(rems(LIST_COLUMN_REM))
                        .gap_2p5()
                        .children((0..3).map(|_| Skeleton::new().h(rems(5.5)).w_full())),
                )
                .child(Skeleton::new().flex_1().h(rems(20.)))
                .into_any_element()
        } else if self.my_games.snapshot.entries.is_empty() {
            self.render_my_games_empty(false, cx)
        } else if filtered.is_empty() {
            self.render_my_games_empty(true, cx)
        } else {
            let wide = is_wide(&self.body_width, SPLIT_MIN_REM, window);
            let reader_el = self.render_reader_pane(selected_idx, now_ts, window, cx);
            let layout: AnyElement = if wide {
                let list_col = div()
                    .id("news-feed-list-scroll")
                    .w(rems(LIST_COLUMN_REM))
                    .h_full()
                    .min_h_0()
                    .flex_shrink_0()
                    .pr_1()
                    .child(self.render_feed_virtual_list(
                        list_items,
                        rows,
                        selected_idx,
                        now_ts,
                        cx,
                    ));
                let reader_col = scrollable_pane(
                    "news-reader-pane-scroll",
                    &self.my_games_reader_scroll,
                    true,
                    reader_el,
                )
                .flex_1()
                .h_full();
                h_flex()
                    .size_full()
                    .min_h_0()
                    .items_stretch()
                    .gap_4()
                    .child(list_col)
                    .child(reader_col)
                    .into_any_element()
            } else {
                let stacked = v_flex()
                    .w_full()
                    .gap_4()
                    .child(self.render_feed_list(&rows, selected_idx, now_ts, cx))
                    .child(reader_el);
                scrollable_pane(
                    "news-stacked-scroll",
                    &self.my_games_reader_scroll,
                    false,
                    stacked,
                )
                .size_full()
                .into_any_element()
            };
            width_tracked(self.body_width.clone(), layout)
                .flex_1()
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
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use irori_core::GameId;
    use irori_services_discover::{NewsKind, SteamNewsItem};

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
