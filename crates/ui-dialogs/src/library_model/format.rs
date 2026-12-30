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
    (minutes > 0).then(|| irori_ui::format::playtime(minutes))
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
    Some(irori_ui::format::playtime(effective))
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
pub fn format_score(
    game: &GameInfo,
    provider: irori_service_types::ScoreProvider,
) -> Option<String> {
    format_score_value(provider.score_of(game)?, provider)
}

/// [`format_score`] reading enriched scores from any [`irori_service_types::LibraryScorePort`].
pub fn format_score_in(
    library: &impl irori_service_types::LibraryScorePort,
    game: &GameInfo,
    provider: irori_service_types::ScoreProvider,
) -> Option<String> {
    format_score_value(provider.score_in(library, game)?, provider)
}

fn format_score_value(score: u8, provider: irori_service_types::ScoreProvider) -> Option<String> {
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
    sort: irori_service_types::LibrarySort,
    score_provider: irori_service_types::ScoreProvider,
    game: &'a GameInfo,
    release_date: Option<&'a str>,
    score: Option<u8>,
    minutes: u64,
    last_played: Option<&'a str>,
    added: Option<&'a str>,
    now: i64,
}

pub fn sort_value(
    sort: irori_service_types::LibrarySort,
    score_provider: irori_service_types::ScoreProvider,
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

fn sort_value_with(input: SortInput<'_>) -> Option<(gpui_kit::assets::IconName, String)> {
    use gpui_kit::assets::IconName;
    use irori_service_types::LibrarySort;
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
            let when = irori_service_types::parse_date_time(added?)?;
            Some((IconName::CalendarDays, relative_time(when, now)))
        }
        LibrarySort::Score => {
            format_score_value(score?, score_provider).map(|s| (IconName::Star, s))
        }
        LibrarySort::RecentActivity => irori_service_types::recent_activity(
            game.last_activity.as_deref(),
            last_played,
            game.date_added.as_deref(),
        )
        .map(|when| (IconName::CalendarClock, relative_time(when, now))),
        LibrarySort::Title
        | LibrarySort::InstalledFirst
        | LibrarySort::TimesPlayed
        | LibrarySort::Rating => None,
    }
}

/// Minimum grid or Focus card width (in rem) at which the ambient per-game
/// playtime readout renders on the metadata row; narrower tiles hide it so
/// text never clips or overflows.
pub const CARD_PLAYTIME_MIN_TILE_REM: f32 = 8.5;

/// Display options that govern a grid/focus card's metadata row.
#[derive(Debug, Clone, Copy)]
pub struct CardMetadataOptions {
    pub sort: irori_service_types::LibrarySort,
    pub score_provider: irori_service_types::ScoreProvider,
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

/// [`card_metadata`] reading enriched release dates and review scores from any
/// [`irori_service_types::LibraryScorePort`].
pub fn card_metadata_in(
    library: &impl irori_service_types::LibraryScorePort,
    opts: CardMetadataOptions,
    game: &GameInfo,
    minutes: u64,
    last_played: Option<&str>,
    added: Option<&str>,
    now: i64,
) -> CardMetadata {
    card_metadata_with(
        opts,
        sort_value_with(SortInput {
            sort: opts.sort,
            score_provider: opts.score_provider,
            game,
            release_date: library.release_date_for(game),
            score: opts.score_provider.score_in(library, game),
            minutes,
            last_played,
            added,
            now,
        }),
        minutes,
    )
}

fn card_metadata_with(
    opts: CardMetadataOptions,
    sort_val: Option<(gpui_kit::assets::IconName, String)>,
    minutes: u64,
) -> CardMetadata {
    use gpui_kit::assets::IconName;
    use irori_service_types::LibrarySort;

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
    use irori_core::{GameInfo, ReviewScores, Runner};
    use irori_service_types::{
        EnrichmentMap, GameEnrichment, LibrarySort, ScoreProvider, insert_enrichment,
    };

    use super::*;

    #[test]
    fn card_metadata_in_works_directly_with_service_types_enrichment_map() {
        let game = GameInfo {
            runner: Some(Runner::Steam),
            app_name: "1091500".into(),
            title: "Cyberpunk 2077".into(),
            ..Default::default()
        };
        let mut map: EnrichmentMap = Vec::new();
        insert_enrichment(
            &mut map,
            &Runner::Steam,
            "1091500",
            GameEnrichment {
                release_date: Some("2020-12-10".into()),
                scores: Some(ReviewScores {
                    metacritic: Some(86),
                    opencritic: Some(87),
                    igdb: Some(85),
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            format_score_in(&map, &game, ScoreProvider::OpenCritic).as_deref(),
            Some("OC 87")
        );
        let opts = CardMetadataOptions {
            sort: LibrarySort::ReleaseDate,
            score_provider: ScoreProvider::Default,
            backlog_grouped: false,
            cover_playtime: true,
            tile_width_rem: 10.0,
        };
        let meta = card_metadata_in(&map, opts, &game, 120, None, None, 1_700_000_000);
        assert_eq!(
            meta.sorted_by.as_ref().map(|(_, s)| s.as_str()),
            Some("2020")
        );
    }
}
