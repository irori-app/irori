//! Pure data model, filtering, weekly calendar bucketing, derived-state cache,
//! and row-major art ordering for `Stores -> News -> Releases`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike as _, Duration, NaiveDate};
use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services_discover::{ReleasesSnapshot, StoreReleaseItem};

/// Native platform support reported by Steam.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PlatformFilter {
    #[default]
    All,
    Windows,
    Linux,
    MacOs,
}

impl PlatformFilter {
    pub(crate) fn matches(self, item: &StoreReleaseItem) -> bool {
        match self {
            Self::All => true,
            Self::Windows => item.windows,
            Self::Linux => item.linux,
            Self::MacOs => item.macos,
        }
    }
}

/// One column in the 7-day weekly release calendar (borrowed references; used
/// by pure bucketing helpers and tests).
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct CalendarDay<'a> {
    pub date: NaiveDate,
    pub is_today: bool,
    pub items: Vec<&'a StoreReleaseItem>,
}

/// Cached calendar column storing indices into [`ReleasesState::combined`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedCalendarDay {
    pub date: NaiveDate,
    pub is_today: bool,
    pub item_indices: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DerivedKey {
    snapshot_gen: u64,
    today: NaiveDate,
    week_offset: i32,
    platform: PlatformFilter,
    genre: Option<String>,
    query: String,
}

/// Cached derived view of the current Releases snapshot and filters so render
/// frames triggered by scrolling or thumbnail arrivals do zero cloning,
/// filtering, or date parsing.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReleasesDerived {
    key: Option<DerivedKey>,
    pub searching: bool,
    pub filtered_empty: bool,
    pub days: Vec<CachedCalendarDay>,
    pub visible_total: usize,
    pub highlights: Vec<(NaiveDate, usize)>,
    #[cfg(test)]
    pub rebuilds: usize,
}

/// UI state for the `Releases` sub-view.
#[derive(Default)]
pub(crate) struct ReleasesState {
    pub snapshot: ReleasesSnapshot,
    pub snapshot_gen: u64,
    pub combined: Vec<StoreReleaseItem>,
    pub top_genres: Vec<String>,
    pub visible_art: HashSet<u32>,
    pub interests: HashMap<String, u32>,
    pub owned_steam: HashMap<u32, GameId>,
    pub platform: PlatformFilter,
    pub genre: Option<String>,
    pub query: String,
    pub week_offset: i32,
    pub selected_day: Option<NaiveDate>,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    pub error: Option<SharedString>,
    pub load_gen: u64,
    pub owned_gen: u64,
    derived: ReleasesDerived,
}

impl ReleasesState {
    pub(super) fn refresh_interests(&mut self, cx: &gpui_kit::App) {
        let lib = irori_ui::models(cx).library.read(cx);
        self.interests.clear();
        for game in lib
            .snapshot
            .all_games()
            .filter(|g| !g.is_dlc && !lib.is_hidden(&g.id()))
        {
            let id = game.id();
            let weight = 4 * u32::from(lib.user.favourites.contains(&id.key()))
                + u32::from(game.is_installed)
                + lib.playtime_minutes(&id).saturating_add(1).ilog2().min(9);
            if weight > 0 {
                for genre in &game.genres {
                    *self.interests.entry(genre.to_lowercase()).or_default() += weight;
                }
            }
        }
        if let Some(max) = self.interests.values().max().copied() {
            for value in self.interests.values_mut() {
                *value = value.saturating_mul(10) / max;
            }
        }
        self.derived.key = None;
    }

    /// Drop cached release items and derived calendar rows when leaving `Releases`.
    pub(crate) fn clear_cached_state(&mut self) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.snapshot = ReleasesSnapshot::default();
        self.snapshot_gen = 0;
        self.combined.clear();
        self.top_genres.clear();
        self.derived = ReleasesDerived::default();
        self.loaded = false;
        self.initial_loading = false;
        self.refreshing = false;
        self.selected_day = None;
        self.error = None;
    }

    /// Replace the snapshot and rebuild precomputed combined items and top
    /// genres only when the payload actually changed.
    pub(crate) fn apply_snapshot(&mut self, snap: ReleasesSnapshot) {
        if self.snapshot_gen > 0 && self.snapshot == snap {
            return;
        }
        self.combined = combined_releases(&snap);
        self.top_genres = top_genres(&snap);
        self.visible_art.clear();
        self.snapshot = snap;
        self.snapshot_gen = self.snapshot_gen.wrapping_add(1).max(1);
    }

    /// Recompute cached filtered calendar columns only when snapshot, date,
    /// week offset, platform, genre, or search query changed.
    pub(crate) fn ensure_derived(&mut self, today: NaiveDate) -> &ReleasesDerived {
        let key = DerivedKey {
            snapshot_gen: self.snapshot_gen,
            today,
            week_offset: self.week_offset,
            platform: self.platform,
            genre: self.genre.clone(),
            query: self.query.clone(),
        };
        if self.derived.key.as_ref() == Some(&key) {
            return &self.derived;
        }

        let filtered_idx = filter_releases(
            &self.combined,
            self.platform,
            self.genre.as_deref(),
            &self.query,
        );
        let filtered_empty = filtered_idx.is_empty();
        let searching = !self.query.trim().is_empty();
        let days = if filtered_empty {
            Vec::new()
        } else if searching {
            build_cached_search_days(&self.combined, &filtered_idx, today)
        } else {
            build_cached_calendar_week(&self.combined, &filtered_idx, today, self.week_offset)
        };
        if self
            .selected_day
            .is_some_and(|selected| searching || !days.iter().any(|day| day.date == selected))
        {
            self.selected_day = None;
        }
        let highlights = if searching || self.genre.is_some() {
            Vec::new()
        } else {
            rank_highlights(&days, &self.combined, &self.interests)
        };
        let visible_total = days.iter().map(|d| d.item_indices.len()).sum();
        self.derived = ReleasesDerived {
            key: Some(key),
            searching,
            filtered_empty,
            days,
            visible_total,
            highlights,
            #[cfg(test)]
            rebuilds: self.derived.rebuilds + 1,
        };
        &self.derived
    }

    /// Start just the first row during render. Later rows wait for viewport visibility.
    pub(crate) fn prime_first_row(&mut self, cols: usize) {
        let selected = self.selected_day.filter(|_| !self.derived.searching);
        self.visible_art.extend(
            self.derived
                .days
                .iter()
                .filter(|d| selected.is_none_or(|date| date == d.date))
                .flat_map(|d| &d.item_indices)
                .take(cols)
                .filter_map(|&i| self.combined.get(i))
                .map(|item| item.appid),
        );
    }

    pub(crate) fn derived(&self) -> &ReleasesDerived {
        &self.derived
    }
}

/// Yield release cover URLs in row-major order across columns (row 0 of every
/// day first, then row 1, and so on) so above-the-fold cards in all 7 columns
/// claim the first download slots before off-screen cards at the bottom.
#[cfg(test)]
pub(crate) fn row_major_art_urls<'a>(
    days: &'a [CachedCalendarDay],
    items: &'a [StoreReleaseItem],
) -> impl Iterator<Item = &'a str> + 'a {
    let max_rows = days.iter().map(|d| d.item_indices.len()).max().unwrap_or(0);
    (0..max_rows).flat_map(move |row| {
        days.iter().filter_map(move |day| {
            let &idx = day.item_indices.get(row)?;
            items.get(idx)?.header_image.as_deref()
        })
    })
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
    date - Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

fn item_release_date(item: &StoreReleaseItem) -> Option<NaiveDate> {
    let ts_i64 = i64::try_from(item.release_date?).ok()?;
    chrono::DateTime::from_timestamp(ts_i64, 0).map(|dt| dt.date_naive())
}

fn unique_dated_indices<'a>(
    all_items: &'a [StoreReleaseItem],
    filtered_idx: &'a [usize],
) -> impl Iterator<Item = (usize, NaiveDate)> + 'a {
    let mut seen = HashSet::with_capacity(filtered_idx.len());
    filtered_idx.iter().copied().filter_map(move |idx| {
        let item = all_items.get(idx)?;
        if !seen.insert(item.appid) {
            return None;
        }
        Some((idx, item_release_date(item)?))
    })
}

fn build_cached_calendar_week(
    all_items: &[StoreReleaseItem],
    filtered_idx: &[usize],
    today: NaiveDate,
    week_offset: i32,
) -> Vec<CachedCalendarDay> {
    let start = monday_of_week(today) + Duration::days(i64::from(week_offset) * 7);
    let mut days: Vec<CachedCalendarDay> = (0..7)
        .map(|offset| {
            let date = start + Duration::days(offset);
            CachedCalendarDay {
                date,
                is_today: date == today,
                item_indices: Vec::new(),
            }
        })
        .collect();
    for (idx, item_date) in unique_dated_indices(all_items, filtered_idx) {
        if let Ok(day_idx) = usize::try_from((item_date - start).num_days())
            && let Some(day) = days.get_mut(day_idx)
        {
            day.item_indices.push(idx);
        }
    }
    days
}

fn build_cached_search_days(
    all_items: &[StoreReleaseItem],
    filtered_idx: &[usize],
    today: NaiveDate,
) -> Vec<CachedCalendarDay> {
    let mut by_date: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
    for (idx, item_date) in unique_dated_indices(all_items, filtered_idx) {
        by_date.entry(item_date).or_default().push(idx);
    }
    by_date
        .into_iter()
        .map(|(date, item_indices)| CachedCalendarDay {
            date,
            is_today: date == today,
            item_indices,
        })
        .collect()
}

/// Build the 7 daily calendar columns for `week_offset` relative to `today`,
/// deduplicating items by `appid` across both Steam release buckets.
#[cfg(test)]
pub(crate) fn build_calendar_week<'a>(
    items: &[&'a StoreReleaseItem],
    today: NaiveDate,
    week_offset: i32,
) -> Vec<CalendarDay<'a>> {
    let owned: Vec<StoreReleaseItem> = items.iter().map(|i| (*i).clone()).collect();
    let idx: Vec<usize> = (0..owned.len()).collect();
    build_cached_calendar_week(&owned, &idx, today, week_offset)
        .into_iter()
        .map(|d| CalendarDay {
            date: d.date,
            is_today: d.is_today,
            items: d.item_indices.into_iter().map(|i| items[i]).collect(),
        })
        .collect()
}

/// Group matching items across the entire release window chronologically by
/// release date (deduplicating `appid` and preserving within-day rank order).
#[cfg(test)]
pub(crate) fn build_search_days<'a>(
    items: &[&'a StoreReleaseItem],
    today: NaiveDate,
) -> Vec<CalendarDay<'a>> {
    let owned: Vec<StoreReleaseItem> = items.iter().map(|i| (*i).clone()).collect();
    let idx: Vec<usize> = (0..owned.len()).collect();
    build_cached_search_days(&owned, &idx, today)
        .into_iter()
        .map(|d| CalendarDay {
            date: d.date,
            is_today: d.is_today,
            items: d.item_indices.into_iter().map(|i| items[i]).collect(),
        })
        .collect()
}

pub(super) fn weekday(date: NaiveDate) -> SharedString {
    use irori_ui::i18n::t;
    match date.weekday() {
        chrono::Weekday::Mon => t("manage.news.weekday.mon"),
        chrono::Weekday::Tue => t("manage.news.weekday.tue"),
        chrono::Weekday::Wed => t("manage.news.weekday.wed"),
        chrono::Weekday::Thu => t("manage.news.weekday.thu"),
        chrono::Weekday::Fri => t("manage.news.weekday.fri"),
        chrono::Weekday::Sat => t("manage.news.weekday.sat"),
        chrono::Weekday::Sun => t("manage.news.weekday.sun"),
    }
}

pub(crate) fn highlight_day_label(date: NaiveDate) -> String {
    format!(
        "{} · {}",
        weekday(date),
        irori_ui::dates::calendar_date(date, false)
    )
}

pub(crate) fn day_section_heading(day: &CachedCalendarDay) -> SharedString {
    let base = highlight_day_label(day.date);
    if day.is_today {
        format!(
            "{} · {base}",
            irori_ui::i18n::t("manage.news.releases.today")
        )
        .into()
    } else {
        base.into()
    }
}

#[cfg(test)]
pub(crate) fn pick_week_highlights(
    days: &[CachedCalendarDay],
    items: &[StoreReleaseItem],
) -> Vec<(NaiveDate, usize)> {
    rank_highlights(days, items, &HashMap::new())
}

fn rank_highlights(
    days: &[CachedCalendarDay],
    items: &[StoreReleaseItem],
    interests: &HashMap<String, u32>,
) -> Vec<(NaiveDate, usize)> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for day in days {
        for &idx in &day.item_indices {
            if items.get(idx).is_some_and(|item| seen.insert(item.appid)) {
                candidates.push((day.date, idx));
            }
        }
    }
    candidates.sort_by_key(|&(_, idx)| {
        let Some(item) = items.get(idx) else {
            return (true, true, Reverse(0), idx);
        };
        let reviews = item.review_count.unwrap_or(0);
        let major_v1 = item.is_full_release && reviews >= 1_000;
        (
            item.hero_image.is_none() && item.header_image.is_none(),
            !major_v1,
            Reverse(
                reviews.saturating_add(1).ilog2()
                    + item
                        .genres
                        .iter()
                        .filter_map(|g| interests.get(&g.to_lowercase()))
                        .copied()
                        .max()
                        .unwrap_or(0)
                        .min(10),
            ),
            idx,
        )
    });
    candidates.truncate(3);
    candidates
}

/// Whether a calendar column in wide week view should collapse to a compact rail
/// so active release days get the horizontal space instead of empty columns.
#[cfg(test)]
pub(crate) fn is_collapsed_empty_day(day: &CachedCalendarDay, searching: bool) -> bool {
    !searching && !day.is_today && day.item_indices.is_empty()
}

/// The user's clock determines "today". Steam's calendar labels are dates,
/// so preserve the feed's day for the scheduled release itself.
pub(crate) fn today_local(now_ts: u64) -> NaiveDate {
    chrono::DateTime::from_timestamp(i64::try_from(now_ts).unwrap_or(0), 0)
        .map(|dt| dt.with_timezone(&chrono::Local).date_naive())
        .unwrap_or_default()
}

impl ReleasesState {
    pub(in crate::news) fn featured(&self) -> Option<(NaiveDate, usize)> {
        let derived = self.derived();
        if derived.searching {
            return None;
        }
        if let Some(date) = self.selected_day {
            let day = derived.days.iter().find(|d| d.date == date)?;
            if day.item_indices.len() < 4 {
                return None;
            }
            rank_highlights(std::slice::from_ref(day), &self.combined, &self.interests)
                .first()
                .copied()
                .filter(|&(_, i)| {
                    self.combined.get(i).is_some_and(|item| {
                        item.hero_image.is_some() || item.header_image.is_some()
                    })
                })
        } else {
            derived.highlights.first().copied()
        }
    }
}

fn combined_releases(snap: &ReleasesSnapshot) -> Vec<StoreReleaseItem> {
    let mut seen = HashSet::new();
    snap.coming_soon
        .iter()
        .chain(snap.new_this_week.iter())
        .filter(|item| seen.insert(item.appid))
        .cloned()
        .collect()
}

fn top_genres(snap: &ReleasesSnapshot) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for item in snap.new_this_week.iter().chain(snap.coming_soon.iter()) {
        for g in &item.genres {
            *counts.entry(g.as_str()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(&str, usize)> = counts.into_iter().collect();
    ranked.sort_by_key(|&(g, count)| (Reverse(count), g));
    ranked
        .into_iter()
        .take(7)
        .map(|(g, _)| g.to_string())
        .collect()
}
