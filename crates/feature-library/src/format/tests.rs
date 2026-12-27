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
