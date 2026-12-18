//! Display strings for library metadata.

use irori_core::util::{format_bytes, parse_rfc3339};
use irori_core::{GameInfo, Runner};
use irori_ui::i18n::{t, t_args};

/// "Just now", "3 hours ago", "Yesterday", "5 days ago", "2 weeks ago",
/// "4 months ago", "2 years ago".
pub fn relative_time(then: i64, now: i64) -> String {
    const HOUR: i64 = 3600;
    const DAY: i64 = 24 * HOUR;
    let diff = now - then;
    let plural = |n: i64, one: &str, other: &str| {
        if n == 1 {
            t(one).to_string()
        } else {
            t_args(other, &[("count", &n.to_string())]).to_string()
        }
    };
    match diff {
        d if d < HOUR => t("library.time.just_now").to_string(),
        d if d < DAY => plural(
            d / HOUR,
            "library.time.hours_one",
            "library.time.hours_other",
        ),
        d if d < 2 * DAY => t("library.time.yesterday").to_string(),
        // Two days or more: never singular.
        d if d < 7 * DAY => t_args(
            "library.time.days_other",
            &[("count", &(d / DAY).to_string())],
        )
        .to_string(),
        d if d < 30 * DAY => plural(
            d / (7 * DAY),
            "library.time.weeks_one",
            "library.time.weeks_other",
        ),
        d if d < 365 * DAY => plural(
            d / (30 * DAY),
            "library.time.months_one",
            "library.time.months_other",
        ),
        d => plural(
            d / (365 * DAY),
            "library.time.years_one",
            "library.time.years_other",
        ),
    }
}

/// Relative "last played" text from an RFC 3339 timestamp.
pub fn last_played(rfc3339: Option<&str>, now: i64) -> Option<String> {
    rfc3339
        .and_then(parse_rfc3339)
        .map(|t| relative_time(t, now))
}

/// Playtime, or `None` for games never played.
pub fn playtime(minutes: u64) -> Option<String> {
    (minutes > 0).then(|| crate::i18n::playtime(minutes))
}

/// Compact playtime for on-cover pills: on narrow or medium tiles (`< 12 rem`),
/// drop trailing minutes at 100+ hours (`"1,517 h"` instead of `"1,517 h 13 min"`)
/// so the pill never overflows narrow covers.
pub fn playtime_cover(minutes: u64, tile_width_rem: f32) -> Option<String> {
    if minutes == 0 {
        return None;
    }
    let effective = if minutes >= 100 * 60 && tile_width_rem < 12.0 {
        (minutes / 60) * 60
    } else {
        minutes
    };
    Some(crate::i18n::playtime(effective))
}

/// Size on disk of an installed game, when known. Sideloaded apps have none.
pub fn install_size(game: &GameInfo) -> Option<String> {
    if game.runner() == Runner::Sideload {
        return None;
    }
    let install = game.install.as_ref()?;
    if install.install_size_bytes > 0 {
        Some(format_bytes(install.install_size_bytes))
    } else {
        Some(install.install_size.trim().to_string()).filter(|s| !s.is_empty())
    }
}

/// Current unix time in seconds.
pub fn now() -> i64 {
    irori_core::util::unix_now() as i64
}

/// Review score display text for `game` under `provider`: plain number for the
/// default aggregated score, or prefixed (`"MC 92"`, `"OC 90"`, `"IGDB 88"`)
/// when sorting or displaying a specific provider. Never falls back across
/// providers.
pub fn format_score(game: &GameInfo, provider: irori_services::ScoreProvider) -> Option<String> {
    format_score_value(provider.score_of(game)?, provider)
}

/// [`format_score`] reading enriched scores from `library`.
pub fn format_score_in(
    library: &irori_services::LibrarySnapshot,
    game: &GameInfo,
    provider: irori_services::ScoreProvider,
) -> Option<String> {
    format_score_value(provider.score_in(library, game)?, provider)
}

fn format_score_value(score: u8, provider: irori_services::ScoreProvider) -> Option<String> {
    Some(match provider.short_label() {
        Some(tag) => format!("{tag} {score}"),
        None => score.to_string(),
    })
}

/// What a game's caption says about the order the library is in: the value
/// it is sorted by, with that order's icon. `None` for orders without one
/// to show (title, installed first, an order this version doesn't caption)
/// and for games without the value (never played, size unknown).
/// `last_played` and `added` are RFC 3339 times (`added` may be a bare
/// `YYYY-MM-DD`).
struct SortInput<'a> {
    sort: irori_services::LibrarySort,
    score_provider: irori_services::ScoreProvider,
    game: &'a GameInfo,
    release_date: Option<&'a str>,
    score: Option<u8>,
    minutes: u64,
    last_played: Option<&'a str>,
    added: Option<&'a str>,
    now: i64,
}

pub fn sort_value(
    sort: irori_services::LibrarySort,
    score_provider: irori_services::ScoreProvider,
    game: &GameInfo,
    minutes: u64,
    last_played: Option<&str>,
    added: Option<&str>,
    now: i64,
) -> Option<(gpui_kit::assets::IconName, String)> {
    sort_value_with(SortInput {
        sort,
        score_provider,
        game,
        release_date: game.release_date.as_deref(),
        score: score_provider.score_of(game),
        minutes,
        last_played,
        added,
        now,
    })
}

/// [`sort_value`] reading enriched release dates and review scores from `library`.
// Mirrors `sort_value`'s existing signature plus the snapshot reference.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub fn sort_value_in(
    library: &irori_services::LibrarySnapshot,
    sort: irori_services::LibrarySort,
    score_provider: irori_services::ScoreProvider,
    game: &GameInfo,
    minutes: u64,
    last_played: Option<&str>,
    added: Option<&str>,
    now: i64,
) -> Option<(gpui_kit::assets::IconName, String)> {
    sort_value_with(SortInput {
        sort,
        score_provider,
        game,
        release_date: library.release_date(game),
        score: score_provider.score_in(library, game),
        minutes,
        last_played,
        added,
        now,
    })
}

fn sort_value_with(input: SortInput<'_>) -> Option<(gpui_kit::assets::IconName, String)> {
    use gpui_kit::assets::IconName;
    use irori_services::LibrarySort;
    let SortInput {
        sort,
        score_provider,
        game,
        release_date,
        score,
        minutes,
        last_played,
        added,
        now,
    } = input;
    match sort {
        LibrarySort::LastPlayed => {
            self::last_played(last_played, now).map(|when| (IconName::CalendarClock, when))
        }
        LibrarySort::Playtime => playtime(minutes).map(|p| (IconName::Clock, p)),
        LibrarySort::InstallSize => install_size(game).map(|s| (IconName::HardDrive, s)),
        LibrarySort::ReleaseDate => release_date
            .and_then(|d| d.get(..4))
            .filter(|y| y.bytes().all(|b| b.is_ascii_digit()))
            .map(|y| (IconName::CalendarDays, y.to_string())),
        LibrarySort::DateAdded => {
            let when = irori_services::parse_date_time(added?)?;
            Some((IconName::CalendarDays, relative_time(when, now)))
        }
        LibrarySort::Score => {
            format_score_value(score?, score_provider).map(|s| (IconName::Star, s))
        }
        LibrarySort::RecentActivity => irori_services::recent_activity(
            game.last_activity.as_deref(),
            last_played,
            game.date_added.as_deref(),
        )
        .map(|when| (IconName::CalendarClock, relative_time(when, now))),
        // Orders added later show nothing until they say what to show.
        #[allow(
            unreachable_patterns,
            reason = "explicit fallback arm kept for clarity"
        )]
        _ => None,
    }
}

/// Minimum grid or Focus card width (in rem) at which the ambient per-game
/// playtime readout renders on the metadata row; narrower tiles hide it so
/// text never clips or overflows.
pub const CARD_PLAYTIME_MIN_TILE_REM: f32 = 8.5;

/// Display options that govern a grid/focus card's metadata row.
#[derive(Debug, Clone, Copy)]
pub struct CardMetadataOptions {
    pub sort: irori_services::LibrarySort,
    pub score_provider: irori_services::ScoreProvider,
    pub backlog_grouped: bool,
    pub cover_playtime: bool,
    pub tile_width_rem: f32,
}

/// Leading metadata for a cover card's secondary row (`CoverCaption::Full`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardMetadata {
    /// Active sort readout, or playtime fallback when grouped by status/playtime.
    pub sorted_by: Option<(gpui_kit::assets::IconName, String)>,
    /// Per-game playtime readout when `cover_playtime` is enabled, the card is
    /// wide enough, and playtime is not already shown in `sorted_by`.
    pub playtime: Option<String>,
}

/// Resolve the sort readout and optional per-game playtime for a library card.
///
/// Playtime is never duplicated when `sort == LibrarySort::Playtime` or when
/// `backlog_grouped` (Status/Playtime grouping) already displays playtime as
/// `sorted_by`, and is automatically hidden below [`CARD_PLAYTIME_MIN_TILE_REM`].
pub fn card_metadata(
    opts: CardMetadataOptions,
    game: &GameInfo,
    minutes: u64,
    last_played: Option<&str>,
    added: Option<&str>,
    now: i64,
) -> CardMetadata {
    card_metadata_with(
        opts,
        sort_value(
            opts.sort,
            opts.score_provider,
            game,
            minutes,
            last_played,
            added,
            now,
        ),
        minutes,
    )
}

/// [`card_metadata`] reading enriched release dates and review scores from `library`.
pub fn card_metadata_in(
    library: &irori_services::LibrarySnapshot,
    opts: CardMetadataOptions,
    game: &GameInfo,
    minutes: u64,
    last_played: Option<&str>,
    added: Option<&str>,
    now: i64,
) -> CardMetadata {
    card_metadata_with(
        opts,
        sort_value_in(
            library,
            opts.sort,
            opts.score_provider,
            game,
            minutes,
            last_played,
            added,
            now,
        ),
        minutes,
    )
}

fn card_metadata_with(
    opts: CardMetadataOptions,
    sort_val: Option<(gpui_kit::assets::IconName, String)>,
    minutes: u64,
) -> CardMetadata {
    use gpui_kit::assets::IconName;
    use irori_services::LibrarySort;

    let mut playtime_text = playtime(minutes);
    let (sorted_by, sorted_by_is_playtime) = if opts.sort == LibrarySort::Playtime {
        (playtime_text.take().map(|p| (IconName::Clock, p)), true)
    } else if let Some(val) = sort_val {
        (Some(val), false)
    } else if opts.backlog_grouped {
        (playtime_text.take().map(|p| (IconName::Clock, p)), true)
    } else {
        (None, false)
    };
    let card_playtime = if opts.cover_playtime
        && opts.tile_width_rem >= CARD_PLAYTIME_MIN_TILE_REM
        && !sorted_by_is_playtime
    {
        playtime_text
    } else {
        None
    };
    CardMetadata {
        sorted_by,
        playtime: card_playtime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::InstalledInfo;

    #[test]
    fn captions_name_the_value_the_library_is_sorted_by() {
        use irori_services::LibrarySort;
        crate::i18n::register();
        let now = 1_000_000_000;
        let game = GameInfo {
            runner: Some(Runner::Gog),
            release_date: Some("2015-05-19".into()),
            rating: Some(92),
            install: Some(InstalledInfo {
                install_size_bytes: 1536,
                ..Default::default()
            }),
            ..Default::default()
        };
        let text = |sort, minutes, last: Option<&str>, added: Option<&str>| {
            sort_value(
                sort,
                irori_services::ScoreProvider::Default,
                &game,
                minutes,
                last,
                added,
                now,
            )
            .map(|(_, text)| text)
        };
        assert_eq!(text(LibrarySort::Title, 60, None, None), None);
        assert_eq!(text(LibrarySort::InstalledFirst, 60, None, None), None);
        assert_eq!(
            text(LibrarySort::Playtime, 125, None, None).as_deref(),
            Some("2 h 5 min")
        );
        assert_eq!(text(LibrarySort::Playtime, 0, None, None), None);
        assert_eq!(
            text(LibrarySort::InstallSize, 0, None, None).as_deref(),
            Some("1.5 KiB")
        );
        assert_eq!(
            text(LibrarySort::ReleaseDate, 0, None, None).as_deref(),
            Some("2015")
        );
        assert_eq!(
            text(LibrarySort::Score, 0, None, None).as_deref(),
            Some("92")
        );
        assert_eq!(text(LibrarySort::LastPlayed, 0, None, None), None);
        assert!(
            text(
                LibrarySort::LastPlayed,
                0,
                Some("2001-09-08T00:00:00Z"),
                None
            )
            .is_some()
        );
        // A bare date added reads too; nonsense doesn't.
        assert!(text(LibrarySort::DateAdded, 0, None, Some("2001-09-01")).is_some());
        assert_eq!(text(LibrarySort::DateAdded, 0, None, Some("soon")), None);
        let recent = |activity: Option<&str>, last_played, store_added: Option<&str>| {
            let game = GameInfo {
                last_activity: activity.map(Into::into),
                date_added: store_added.map(Into::into),
                ..game.clone()
            };
            // The first-seen time passed as `added` isn't activity.
            sort_value(
                LibrarySort::RecentActivity,
                irori_services::ScoreProvider::Default,
                &game,
                0,
                last_played,
                Some("2001-09-08"),
                now,
            )
            .map(|(_, text)| text)
        };
        assert_eq!(
            recent(None, Some("2001-09-08T00:00:00Z"), Some("2001-09-01")).as_deref(),
            Some("Yesterday")
        );
        assert_eq!(
            recent(None, Some("2001-09-01T00:00:00Z"), Some("2001-09-08")).as_deref(),
            Some("Yesterday")
        );
        assert_eq!(
            recent(None, None, Some("2001-09-01")).as_deref(),
            Some("1 week ago")
        );
        assert_eq!(recent(None, None, None), None);
        assert_eq!(
            recent(Some("2001-09-07T00:00:00Z"), None, Some("2001-09-08")).as_deref(),
            Some("2 days ago")
        );
    }

    #[test]
    fn score_formatting_uses_provider_abbreviations_without_fallback() {
        use irori_core::ReviewScores;
        use irori_services::{LibrarySort, ScoreProvider};
        crate::i18n::register();
        let game = GameInfo {
            rating: Some(95),
            scores: ReviewScores {
                metacritic: Some(92),
                opencritic: Some(90),
                igdb: None,
            },
            ..Default::default()
        };
        assert_eq!(
            format_score(&game, ScoreProvider::Default).as_deref(),
            Some("95")
        );
        assert_eq!(
            format_score(&game, ScoreProvider::Metacritic).as_deref(),
            Some("MC 92")
        );
        assert_eq!(
            format_score(&game, ScoreProvider::OpenCritic).as_deref(),
            Some("OC 90")
        );
        assert_eq!(format_score(&game, ScoreProvider::Igdb), None);

        let igdb_game = GameInfo {
            scores: ReviewScores {
                igdb: Some(88),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            sort_value(
                LibrarySort::Score,
                ScoreProvider::Igdb,
                &igdb_game,
                0,
                None,
                None,
                0
            )
            .map(|(_, s)| s)
            .as_deref(),
            Some("IGDB 88")
        );
    }

    #[test]
    fn relative_times() {
        crate::i18n::register();
        let now = 1_000_000_000;
        let h = 3600;
        assert_eq!(relative_time(now - 60, now), "Just now");
        assert_eq!(relative_time(now + 60, now), "Just now");
        assert_eq!(relative_time(now - h, now), "1 hour ago");
        assert_eq!(relative_time(now - 5 * h, now), "5 hours ago");
        assert_eq!(relative_time(now - 30 * h, now), "Yesterday");
        assert_eq!(relative_time(now - 3 * 24 * h, now), "3 days ago");
        assert_eq!(relative_time(now - 15 * 24 * h, now), "2 weeks ago");
        assert_eq!(relative_time(now - 65 * 24 * h, now), "2 months ago");
        assert_eq!(relative_time(now - 800 * 24 * h, now), "2 years ago");
        assert_eq!(last_played(Some("not a date"), now), None);
        assert_eq!(last_played(None, now), None);
        assert!(last_played(Some("2001-09-08T00:00:00Z"), now).is_some());
    }

    #[test]
    fn sizes_and_playtime() {
        crate::i18n::register();
        assert_eq!(playtime(0), None);
        assert_eq!(playtime(125).as_deref(), Some("2 h 5 min"));
        assert_eq!(playtime_cover(0, 6.0), None);
        assert_eq!(playtime_cover(125, 6.0).as_deref(), Some("2 h 5 min"));
        assert_eq!(
            playtime_cover(1_517 * 60 + 13, 6.0).as_deref(),
            Some("1,517 h")
        );
        assert_eq!(
            playtime_cover(1_517 * 60 + 13, 14.0).as_deref(),
            Some("1,517 h 13 min")
        );
        let mut g = GameInfo {
            runner: Some(Runner::Gog),
            install: Some(InstalledInfo {
                install_size_bytes: 1536,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(install_size(&g).as_deref(), Some("1.5 KiB"));
        g.install = Some(InstalledInfo {
            install_size: " 12.3 GiB ".into(),
            ..Default::default()
        });
        assert_eq!(install_size(&g).as_deref(), Some("12.3 GiB"));
        g.runner = Some(Runner::Sideload);
        assert_eq!(install_size(&g), None);
    }

    #[test]
    fn card_metadata_shows_playtime_without_duplication_and_respects_width() {
        use gpui_kit::assets::IconName;
        use irori_services::LibrarySort;
        crate::i18n::register();
        let now = 1_000_000_000;
        let game = GameInfo {
            runner: Some(Runner::Gog),
            release_date: Some("2020-01-01".into()),
            rating: Some(90),
            install: Some(InstalledInfo {
                install_size_bytes: 1536,
                ..Default::default()
            }),
            ..Default::default()
        };
        let eval = |sort, backlog_grouped, cover_playtime, tile_width_rem, minutes| {
            card_metadata(
                CardMetadataOptions {
                    sort,
                    score_provider: irori_services::ScoreProvider::Default,
                    backlog_grouped,
                    cover_playtime,
                    tile_width_rem,
                },
                &game,
                minutes,
                Some("2001-09-08T00:00:00Z"),
                Some("2001-09-01"),
                now,
            )
        };

        // Title sort shows per-game playtime when enabled and wide enough.
        let meta = eval(LibrarySort::Title, false, true, 11.0, 125);
        assert_eq!(meta.sorted_by, None);
        assert_eq!(meta.playtime.as_deref(), Some("2 h 5 min"));

        // Non-playtime sorts keep their sort value and also show playtime.
        let by_size = eval(LibrarySort::InstallSize, false, true, 11.0, 1_234 * 60);
        assert_eq!(
            by_size.sorted_by,
            Some((IconName::HardDrive, "1.5 KiB".into()))
        );
        assert_eq!(by_size.playtime.as_deref(), Some("1,234 h"));

        // Zero playtime never shows a playtime readout.
        assert_eq!(
            eval(LibrarySort::Title, false, true, 11.0, 0).playtime,
            None
        );

        // Toggle off hides ambient playtime, while explicit Playtime sort stays.
        assert_eq!(
            eval(LibrarySort::Title, false, false, 11.0, 125).playtime,
            None
        );
        let play_sort_off = eval(LibrarySort::Playtime, false, false, 11.0, 125);
        assert_eq!(
            play_sort_off.sorted_by,
            Some((IconName::Clock, "2 h 5 min".into()))
        );
        assert_eq!(play_sort_off.playtime, None);

        // Playtime sort never duplicates playtime.
        let play_sort = eval(LibrarySort::Playtime, false, true, 11.0, 125);
        assert_eq!(
            play_sort.sorted_by,
            Some((IconName::Clock, "2 h 5 min".into()))
        );
        assert_eq!(play_sort.playtime, None);

        // Status/Playtime grouping never duplicates playtime when it fills sorted_by.
        let grouped = eval(LibrarySort::Title, true, true, 11.0, 125);
        assert_eq!(
            grouped.sorted_by,
            Some((IconName::Clock, "2 h 5 min".into()))
        );
        assert_eq!(grouped.playtime, None);

        // Status/Playtime grouping with another sort value still shows playtime once.
        let grouped_size = eval(LibrarySort::InstallSize, true, true, 11.0, 125);
        assert_eq!(
            grouped_size.sorted_by,
            Some((IconName::HardDrive, "1.5 KiB".into()))
        );
        assert_eq!(grouped_size.playtime.as_deref(), Some("2 h 5 min"));

        // Narrow tiles (< 8.5 rem) automatically hide the ambient playtime readout.
        assert_eq!(
            eval(LibrarySort::Title, false, true, 8.49, 125).playtime,
            None
        );
        assert_eq!(
            eval(
                LibrarySort::Title,
                false,
                true,
                CARD_PLAYTIME_MIN_TILE_REM,
                125
            )
            .playtime
            .as_deref(),
            Some("2 h 5 min")
        );
        assert_eq!(
            eval(LibrarySort::Title, false, true, f32::NAN, 125).playtime,
            None
        );
    }
}
