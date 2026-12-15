//! Pure data model, filtering, weekly calendar bucketing, derived-state cache,
//! and row-major art ordering for `Stores -> News -> Releases`.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike as _, Duration, NaiveDate, Weekday};
use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services::{ReleasesSnapshot, StoreReleaseItem};

/// Platform filter enum for Releases filtering (UI dropdown removed; kept for data model & tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(dead_code)]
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
    /// Drop cached release items and derived calendar rows when leaving `Releases`.
    pub(crate) fn clear_cached_state(&mut self) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.snapshot = ReleasesSnapshot::default();
        self.snapshot_gen = 0;
        self.combined = Vec::new();
        self.top_genres = Vec::new();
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
        self.snapshot = snap;
        self.snapshot_gen = self.snapshot_gen.wrapping_add(1).max(1);
    }

    /// Recompute cached filtered calendar columns only when snapshot, date,
    /// week offset, platform, genre, or search query changed.
    pub(crate) fn ensure_derived(&mut self, today: NaiveDate) -> &ReleasesDerived {
        let hit = self.derived.key.as_ref().is_some_and(|k| {
            k.snapshot_gen == self.snapshot_gen
                && k.today == today
                && k.week_offset == self.week_offset
                && k.platform == self.platform
                && k.genre == self.genre
                && k.query == self.query
        });
        if hit {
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
        let visible_total = days.iter().map(|d| d.item_indices.len()).sum();

        self.derived.key = Some(DerivedKey {
            snapshot_gen: self.snapshot_gen,
            today,
            week_offset: self.week_offset,
            platform: self.platform,
            genre: self.genre.clone(),
            query: self.query.clone(),
        });
        self.derived.searching = searching;
        self.derived.filtered_empty = filtered_empty;
        self.derived.days = days;
        self.derived.visible_total = visible_total;
        #[cfg(test)]
        {
            self.derived.rebuilds += 1;
        }
        &self.derived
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
    let days_from_mon = i64::from(date.weekday().num_days_from_monday());
    date - Duration::days(days_from_mon)
}

fn item_release_date(item: &StoreReleaseItem) -> Option<NaiveDate> {
    let ts = item.release_date?;
    let ts_i64 = i64::try_from(ts).ok()?;
    chrono::DateTime::from_timestamp(ts_i64, 0).map(|dt| dt.date_naive())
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

    let mut seen = HashSet::with_capacity(filtered_idx.len());
    for &idx in filtered_idx {
        let Some(item) = all_items.get(idx) else {
            continue;
        };
        if !seen.insert(item.appid) {
            continue;
        }
        let Some(item_date) = item_release_date(item) else {
            continue;
        };
        let diff = (item_date - start).num_days();
        if let Ok(day_idx) = usize::try_from(diff)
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
    let mut seen = HashSet::with_capacity(filtered_idx.len());
    for &idx in filtered_idx {
        let Some(item) = all_items.get(idx) else {
            continue;
        };
        if !seen.insert(item.appid) {
            continue;
        }
        let Some(item_date) = item_release_date(item) else {
            continue;
        };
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
        let Some(item_date) = item_release_date(item) else {
            continue;
        };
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
#[cfg(test)]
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
        let Some(item_date) = item_release_date(item) else {
            continue;
        };
        by_date.entry(item_date).or_default().push(item);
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

pub(crate) fn day_column_label(date: NaiveDate) -> String {
    format!(
        "{} {:02}/{:02}",
        short_weekday(date.weekday()),
        date.month(),
        date.day()
    )
}

/// Compact day-strip label (`"Mon 14"`).
pub(crate) fn day_strip_short(date: NaiveDate) -> String {
    format!("{} {}", short_weekday(date.weekday()), date.day())
}

/// Clean section heading for a release day (`"Today · Mon, Dec 14"` or `"Tue, Dec 15"`).
pub(crate) fn day_section_heading(day: &CachedCalendarDay) -> SharedString {
    let cal = irori_ui::dates::calendar_date(day.date, false);
    let base = format!("{}, {cal}", short_weekday(day.date.weekday()));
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

/// Short date label for a highlight card (`"Tue, Dec 15"`).
pub(crate) fn highlight_day_label(date: NaiveDate) -> String {
    let cal = irori_ui::dates::calendar_date(date, false);
    format!("{}, {cal}", short_weekday(date.weekday()))
}

/// Pick up to 3 weekly highlights from the current week's releases:
/// prioritizes major 1.0 graduations (by review count) and Steam's pre-ranked
/// order (`merge_release_buckets`: pre-orders -> major 1.0 -> wishlisted ->
/// top sellers), preferring entries with `header_image`.
pub(crate) fn pick_week_highlights(
    days: &[CachedCalendarDay],
    items: &[StoreReleaseItem],
) -> Vec<(NaiveDate, usize)> {
    let mut candidates: Vec<(NaiveDate, usize)> = Vec::new();
    let mut seen = HashSet::new();
    for day in days {
        for &idx in &day.item_indices {
            if let Some(item) = items.get(idx)
                && seen.insert(item.appid)
            {
                candidates.push((day.date, idx));
            }
        }
    }
    candidates.sort_by(|(_, a_idx), (_, b_idx)| {
        let a = &items[*a_idx];
        let b = &items[*b_idx];
        let a_art = a.header_image.is_some();
        let b_art = b.header_image.is_some();
        let a_major_v1 = a.is_full_release && a.review_count.unwrap_or(0) >= 1_000;
        let b_major_v1 = b.is_full_release && b.review_count.unwrap_or(0) >= 1_000;
        b_art
            .cmp(&a_art)
            .then_with(|| b_major_v1.cmp(&a_major_v1))
            .then_with(|| {
                if a_major_v1 && b_major_v1 {
                    b.review_count
                        .unwrap_or(0)
                        .cmp(&a.review_count.unwrap_or(0))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| a_idx.cmp(b_idx))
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

pub(crate) fn today_utc(now_ts: u64) -> NaiveDate {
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
