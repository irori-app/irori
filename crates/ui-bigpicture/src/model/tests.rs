use super::*;
use irori_core::{PlaytimeRecord, SdlOption};
use irori_services::PlayStatus;
use irori_ui_dialogs::library_model::romm::is_romm_game;

fn game(runner: Runner, app: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: app.to_uppercase(),
            is_installed: installed,
            installable: true,
            ..Default::default()
        }
        .finalize(),
    )
}

fn kinds(rows: &[Row]) -> Vec<RowKind> {
    rows.iter().map(|r| r.kind.clone()).collect()
}

/// A library of `games` (with no copies), a user who smart-categorised
/// the installed ones and manually put "b" in "Later", and its index.
fn categorised(games: Vec<Arc<GameInfo>>) -> (LibrarySnapshot, UserData, CategoryIndex) {
    let lib = LibrarySnapshot::new(
        1,
        irori_services::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    );
    let mut user = UserData::default();
    user.categories
        .insert("Later".into(), ["gog:b".to_string()].into());
    let mut ready = irori_services::SmartCategory::new(
        "Ready",
        irori_services::Match::All,
        vec![irori_services::Rule::Installed { installed: true }],
        vec![],
    );
    ready.look.pinned = true;
    user.smart_categories.insert("s-ready".into(), ready);
    let index = CategoryIndex::build(
        Default::default(),
        &lib,
        &user,
        &irori_services::smart_categories::Inputs::default(),
        &chrono::Local,
    );
    (lib, user, index)
}

#[test]
fn user_collections_of_both_kinds_get_shelves_with_custom_icons() {
    let (lib, mut user, index) = categorised(vec![
        game(Runner::Gog, "a", true),
        game(Runner::Gog, "b", false),
        game(Runner::Gog, "c", true),
    ]);
    user.hidden.insert("gog:c".into());
    user.category_looks.insert(
        "Later".into(),
        irori_services::CategoryLook {
            icon: Some("flame".into()),
            ..Default::default()
        },
    );
    // Both pinned smart collections and unpinned manual collections appear,
    // pinned first then alphabetical, with hidden games excluded.
    let rows = build_rows(&lib, &user, 8, &[], &index);
    let smart = CategoryRef::Smart("s-ready".into());
    let manual = CategoryRef::Manual("Later".into());
    assert_eq!(
        kinds(&rows),
        vec![
            RowKind::Category(smart.clone(), "Ready".into()),
            RowKind::Category(manual.clone(), "Later".into()),
        ]
    );
    assert_eq!(titles(&rows[0].games), vec!["A"]);
    assert_eq!(titles(&rows[1].games), vec!["B"]);
    assert_eq!(
        rows[1].kind.icon(&user),
        CategoryIcon::Lucide(IconName::Flame)
    );
    assert_eq!(
        RowKind::System("snes").icon(&user),
        CategoryIcon::System("snes")
    );
    assert_eq!(
        RowKind::System("unknown").icon(&user),
        CategoryIcon::Lucide(IconName::Gamepad2)
    );
    assert!(rows[1].kind.is_collection());
    assert!(!RowKind::Installed.is_collection());

    // Built-in theme shelves precede user collections.
    let rows = build_rows(&lib, &user, 8, &[ShelfKind::Installed], &index);
    assert_eq!(
        kinds(&rows),
        vec![
            RowKind::Installed,
            RowKind::Category(smart, "Ready".into()),
            RowKind::Category(manual, "Later".into()),
        ]
    );
}

fn titles(games: &[Arc<GameInfo>]) -> Vec<&str> {
    games.iter().map(|g| g.title.as_str()).collect()
}

#[test]
fn rows_skip_hidden_and_empty_shelves() {
    let mut lib = LibrarySnapshot::default();
    lib.games = vec![
        game(Runner::Gog, "a", true),
        game(Runner::Gog, "b", false),
        game(Runner::Gog, "c", true),
    ];
    let mut user = UserData::default();
    user.hidden.insert("gog:c".into());
    user.recent = vec!["gog:c".into(), "gog:b".into(), "bogus".into()];
    let rows = build_rows(
        &lib,
        &user,
        8,
        &[ShelfKind::ContinuePlaying, ShelfKind::Installed],
        &CategoryIndex::default(),
    );
    assert_eq!(
        kinds(&rows),
        vec![RowKind::ContinuePlaying, RowKind::Installed]
    );
    assert_eq!(titles(&rows[0].games), vec!["B"]);
    assert_eq!(titles(&rows[1].games), vec!["A"]);

    // Default shelves omit Continue Playing and show Installed (+ user collections).
    let default_rows = build_rows(
        &lib,
        &user,
        8,
        &ShelfKind::DEFAULT,
        &CategoryIndex::default(),
    );
    assert_eq!(kinds(&default_rows), vec![RowKind::Installed]);
    assert_eq!(titles(&default_rows[0].games), vec!["A"]);
}

#[test]
fn the_new_shelves_rank_and_pick_their_games() {
    let mut lib = LibrarySnapshot::default();
    lib.games = vec![
        game(Runner::Gog, "a", true),
        game(Runner::Gog, "b", true),
        game(Runner::Legendary, "c", true),
        game(Runner::Gog, "d", false),
    ];
    let mut user = UserData::default();
    let played = |minutes, last: &str| irori_core::PlaytimeRecord {
        total_minutes: minutes,
        last_played: Some(last.into()),
        ..Default::default()
    };
    user.playtime
        .insert("gog:a".into(), played(600, "2026-11-20T20:00:00Z"));
    user.playtime
        .insert("gog:b".into(), played(30, "2026-01-02T20:00:00Z"));
    user.playtime
        .insert("gog:d".into(), played(90, "2026-11-01T20:00:00Z"));
    user.play_status.insert(
        "gog:b".into(),
        irori_services::PlayStatusRecord {
            status: PlayStatus::Playing,
            since: "2026-01-01T00:00:00Z".into(),
        },
    );
    let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
    let rows = build_rows_on(
        &lib,
        &user,
        8,
        &[
            ShelfKind::Playing,
            ShelfKind::MostPlayed,
            ShelfKind::Forgotten,
            ShelfKind::PickOfTheDay,
            ShelfKind::Stores,
        ],
        &CategoryIndex::default(),
        today,
    );
    let row = |kind: RowKind| {
        rows.iter()
            .find(|r| r.kind == kind)
            .map(|r| titles(&r.games))
            .unwrap_or_default()
    };
    assert_eq!(row(RowKind::Playing), vec!["B"]);
    assert_eq!(row(RowKind::MostPlayed), vec!["A", "D", "B"]);
    assert_eq!(
        row(RowKind::Forgotten),
        vec!["C", "B"],
        "never played first"
    );
    assert_eq!(row(RowKind::PickOfTheDay).len(), 1);
    let pick = row(RowKind::PickOfTheDay);
    let again = build_rows_on(
        &lib,
        &user,
        8,
        &[ShelfKind::PickOfTheDay],
        &CategoryIndex::default(),
        today,
    );
    assert_eq!(titles(&again[0].games), pick, "the same all day");
    assert!(rows.iter().any(|r| r.kind == RowKind::Store(Runner::Gog)));
    assert!(
        rows.iter()
            .any(|r| r.kind == RowKind::Store(Runner::Legendary))
    );
}

#[test]
fn themes_choose_and_order_the_shelves() {
    let mut lib = LibrarySnapshot::default();
    let mut newer = (*game(Runner::Gog, "new", false)).clone();
    newer.date_added = Some("2026-05-01T00:00:00Z".into());
    lib.games = vec![
        game(Runner::Gog, "a", true),
        game(Runner::Gog, "old", false),
        Arc::new(newer),
        game(Runner::Gog, "never", false),
    ];
    let mut user = UserData::default();
    user.first_seen
        .insert("gog:old".into(), "2025-01-01T00:00:00Z".into());
    user.play_status.insert(
        "gog:old".into(),
        irori_services::PlayStatusRecord {
            status: PlayStatus::PlanToPlay,
            since: "2026-01-01T00:00:00Z".into(),
        },
    );
    let rows = build_rows(
        &lib,
        &user,
        8,
        &[
            ShelfKind::PlanToPlay,
            ShelfKind::RecentlyAdded,
            ShelfKind::Installed,
        ],
        &CategoryIndex::default(),
    );
    assert_eq!(
        kinds(&rows),
        vec![
            RowKind::PlanToPlay,
            RowKind::RecentlyAdded,
            RowKind::Installed
        ]
    );
    assert_eq!(titles(&rows[0].games), vec!["OLD"]);
    assert_eq!(titles(&rows[1].games), vec!["NEW", "OLD"]);
    // No shelves at all still shows every game.
    assert_eq!(
        kinds(&build_rows(&lib, &user, 8, &[], &CategoryIndex::default())),
        vec![RowKind::All]
    );
}

#[test]
fn all_games_stand_in_for_an_empty_home() {
    let mut lib = LibrarySnapshot::default();
    lib.games = vec![
        game(Runner::Gog, "a", false),
        game(Runner::Legendary, "b", false),
    ];
    let rows = build_rows(
        &lib,
        &UserData::default(),
        8,
        &ShelfKind::DEFAULT,
        &CategoryIndex::default(),
    );
    assert_eq!(kinds(&rows), vec![RowKind::All]);
    assert_eq!(rows[0].games.len(), 2);

    let mut user = UserData::default();
    user.favourites.insert("legendary:b".into());
    assert_eq!(
        kinds(&build_rows(
            &lib,
            &user,
            8,
            &[ShelfKind::Favourites, ShelfKind::Installed],
            &CategoryIndex::default()
        )),
        vec![RowKind::Favourites]
    );
    // With default shelves (Installed + user collections), a populated collection
    // prevents the `All` fallback from appearing.
    user.categories.insert(
        "RPG".into(),
        std::collections::BTreeSet::from(["legendary:b".into()]),
    );
    let with_col = build_rows(
        &lib,
        &user,
        8,
        &ShelfKind::DEFAULT,
        &CategoryIndex::default(),
    );
    assert_eq!(with_col.len(), 1);
    assert!(matches!(with_col[0].kind, RowKind::Category(_, _)));
    assert!(
        build_rows(
            &LibrarySnapshot::default(),
            &user,
            8,
            &ShelfKind::DEFAULT,
            &CategoryIndex::default()
        )
        .is_empty()
    );
}

#[test]
fn library_filters_sort_and_search() {
    let mut lib = LibrarySnapshot::default();
    lib.games = vec![
        game(Runner::Gog, "charlie", true),
        game(Runner::Legendary, "alpha", false),
        game(Runner::Gog, "bravo two", true),
        game(Runner::Gog, "delta", false),
    ];
    let mut user = UserData::default();
    user.hidden.insert("gog:delta".into());
    user.favourites.insert("gog:charlie".into());
    user.playtime.insert(
        "gog:charlie".into(),
        PlaytimeRecord {
            total_minutes: 30,
            last_played: Some("2026-10-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    user.playtime.insert(
        "legendary:alpha".into(),
        PlaytimeRecord {
            total_minutes: 90,
            last_played: Some("2026-09-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    let ach = AchievementIndex::default();
    let mut filter = LibraryFilter::default();
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["ALPHA", "BRAVO TWO", "CHARLIE"]
    );
    filter.sort = Sort::RecentlyPlayed;
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["CHARLIE", "ALPHA", "BRAVO TWO"]
    );
    filter.sort = Sort::MostPlayed;
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["ALPHA", "CHARLIE", "BRAVO TWO"]
    );
    let mut alpha = (*lib.games[1]).clone();
    alpha.last_activity = Some("2026-11-01T10:00:00Z".into());
    let mut bravo = (*lib.games[2]).clone();
    bravo.date_added = Some("2026-08-01T10:00:00Z".into());
    lib.games[1] = Arc::new(alpha);
    lib.games[2] = Arc::new(bravo);
    user.first_seen
        .insert("gog:bravo two".into(), "2026-12-01T10:00:00Z".into());
    filter.sort = Sort::RecentActivity;
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["ALPHA", "CHARLIE", "BRAVO TWO"]
    );
    filter.status = StatusFilter::Installed;
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["CHARLIE", "BRAVO TWO"]
    );
    filter.query = "two  BRA".into();
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &filter)),
        vec!["BRAVO TWO"]
    );
    let hidden = LibraryFilter {
        show: Show::Hidden,
        ..Default::default()
    };
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &hidden)),
        vec!["DELTA"]
    );
    let favourites = LibraryFilter {
        show: Show::Favourites,
        ..Default::default()
    };
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &favourites)),
        vec!["CHARLIE"]
    );
    let epic = LibraryFilter {
        show: Show::Store(Runner::Legendary),
        ..Default::default()
    };
    assert_eq!(
        titles(&library_games(&lib, &user, &ach, &epic)),
        vec!["ALPHA"]
    );

    assert_eq!(
        show_options(&lib, &user, &ach),
        vec![
            Show::All,
            Show::Favourites,
            Show::Store(Runner::Legendary),
            Show::Store(Runner::Gog),
            Show::Hidden
        ]
    );
    assert_eq!(
        show_options(&lib, &UserData::default(), &ach).last(),
        Some(&Show::Store(Runner::Gog))
    );

    let mut with_ach = AchievementIndex::default();
    with_ach.games.insert(
        "gog:bravo two".into(),
        irori_services::GameAchievements {
            unlocked: 5,
            total: 20,
            ..Default::default()
        },
    );
    assert!(show_options(&lib, &user, &with_ach).contains(&Show::Achievements));
    let ach_filter = LibraryFilter {
        show: Show::Achievements,
        ..Default::default()
    };
    assert_eq!(
        titles(&library_games(&lib, &user, &with_ach, &ach_filter)),
        vec!["BRAVO TWO"]
    );
    assert_eq!(cycle(&Sort::ALL, Sort::RecentlyAdded), Sort::RecentActivity);
    assert_eq!(cycle(&Sort::ALL, Sort::RecentActivity), Sort::Title);
    assert_eq!(cycle(&Sort::ALL, Sort::Title), Sort::RecentlyPlayed);
    assert_eq!(cycle(&[Show::All], Show::Hidden), Show::All);
    assert_eq!(
        cycle(&[Show::All, Show::Favourites], Show::Hidden),
        Show::All
    );
}

#[test]
fn page_rows_follow_state() {
    let installed = GameState {
        installed: true,
        installable: true,
        has_update: true,
        ..Default::default()
    };
    assert_eq!(
        page_rows(installed, 2, false, 0, false),
        vec![
            PageRow::Action(GameAction::Play),
            PageRow::Action(GameAction::PlayWithLog),
            PageRow::Action(GameAction::Update),
            PageRow::PlayStatus,
            PageRow::Performance,
            PageRow::Favourite,
            PageRow::Log,
            PageRow::Action(GameAction::Uninstall),
            PageRow::Hidden,
        ]
    );
    // When an installed game has mods, the 1-click Mods row appears right
    // before Favourite, expands inline sub-rows when opened, and hides
    // while the game is already running.
    assert_eq!(
        page_rows(installed, 2, false, 2, false),
        vec![
            PageRow::Action(GameAction::Play),
            PageRow::Action(GameAction::PlayWithLog),
            PageRow::Action(GameAction::Update),
            PageRow::PlayStatus,
            PageRow::Performance,
            PageRow::Mods,
            PageRow::Favourite,
            PageRow::Log,
            PageRow::Action(GameAction::Uninstall),
            PageRow::Hidden,
        ]
    );
    assert_eq!(
        page_rows(installed, 2, false, 2, true),
        vec![
            PageRow::Action(GameAction::Play),
            PageRow::Action(GameAction::PlayWithLog),
            PageRow::Action(GameAction::Update),
            PageRow::PlayStatus,
            PageRow::Performance,
            PageRow::Mods,
            PageRow::ModItem(0),
            PageRow::ModItem(1),
            PageRow::Favourite,
            PageRow::Log,
            PageRow::Action(GameAction::Uninstall),
            PageRow::Hidden,
        ]
    );
    assert!(PageRow::PlayStatus.has_value());
    assert!(!PageRow::Performance.has_value());
    assert!(PageRow::Mods.has_value());
    assert!(PageRow::ModItem(0).has_value());
    let playing = GameState {
        playing: true,
        ..installed
    };
    assert_eq!(
        page_rows(playing, 1, false, 2, true)[..2],
        [
            PageRow::Action(GameAction::Stop),
            PageRow::Action(GameAction::BackToGame)
        ]
    );
    assert!(!page_rows(playing, 1, false, 2, true).contains(&PageRow::Mods));
    assert!(
        !page_rows(installed, 1, false, 0, false)
            .contains(&PageRow::Action(GameAction::BackToGame))
    );
    assert!(
        !page_rows(playing, 1, false, 0, false).contains(&PageRow::Action(GameAction::PlayWithLog))
    );
    assert!(page_rows(playing, 1, false, 0, false).contains(&PageRow::Log));
    assert!(
        !page_rows(playing, 1, false, 0, false).contains(&PageRow::Action(GameAction::Uninstall))
    );
    // A launch being prepared can be cancelled from the page's first row.
    let launching = GameState {
        busy: Some(StatusKind::Launching),
        ..installed
    };
    assert_eq!(
        page_rows(launching, 1, false, 0, false)[0],
        PageRow::Action(GameAction::CancelLaunch)
    );
    assert!(disabled_reason(GameAction::CancelLaunch, launching).is_none());
    assert_eq!(cover_action(launching), None);
    let not_installed = GameState {
        installable: true,
        ..Default::default()
    };
    assert_eq!(
        &page_rows(not_installed, 2, false, 2, true)[..2],
        &[PageRow::Action(GameAction::Install), PageRow::Platform]
    );
    assert!(!page_rows(not_installed, 1, false, 2, true).contains(&PageRow::Mods));
    assert!(!page_rows(not_installed, 1, false, 0, false).contains(&PageRow::Platform));
    assert!(!page_rows(not_installed, 1, false, 0, false).contains(&PageRow::Log));
    let queued = GameState {
        in_queue: true,
        installable: true,
        busy: Some(StatusKind::Queued),
        ..Default::default()
    };
    assert_eq!(
        &page_rows(queued, 2, false, 0, false)[..3],
        &[
            PageRow::Action(GameAction::CancelDownload),
            PageRow::PlayStatus,
            PageRow::Favourite
        ]
    );
    let updating = GameState {
        in_queue: true,
        ..installed
    };
    assert_eq!(
        &page_rows(updating, 1, false, 0, false)[..3],
        &[
            PageRow::Action(GameAction::Play),
            PageRow::Action(GameAction::PlayWithLog),
            PageRow::Action(GameAction::CancelDownload)
        ]
    );
    // The log's filters follow Show log, which a game without a log
    // doesn't have.
    let shown = page_rows(installed, 1, true, 0, false);
    let log = shown.iter().position(|r| *r == PageRow::Log).unwrap();
    assert_eq!(
        &shown[log..log + 3],
        &[PageRow::Log, PageRow::LogErrors, PageRow::LogFilter]
    );
    assert!(!page_rows(not_installed, 1, true, 0, false).contains(&PageRow::LogErrors));
    let steam = GameState {
        external: true,
        ..installed
    };
    assert!(
        !page_rows(steam, 1, false, 0, false).contains(&PageRow::Action(GameAction::Uninstall))
    );

    let verifying = GameState {
        busy: Some(StatusKind::Repairing),
        ..installed
    };
    assert!(disabled_reason(GameAction::Play, verifying).is_some());
    assert!(disabled_reason(GameAction::Prepare, verifying).is_some());
    assert!(disabled_reason(GameAction::PlayWithLog, verifying).is_some());
    assert!(disabled_reason(GameAction::Stop, verifying).is_none());
    assert!(disabled_reason(GameAction::Install, GameState::default()).is_some());

    let pending_prepare = GameState {
        needs_prepare: true,
        ..installed
    };
    assert_eq!(
        page_rows(pending_prepare, 1, false, 0, false)[1],
        PageRow::Action(GameAction::Prepare)
    );
    let steam_pending = GameState {
        external: true,
        ..pending_prepare
    };
    assert!(
        !page_rows(steam_pending, 1, false, 0, false)
            .contains(&PageRow::Action(GameAction::Prepare))
    );
}

#[test]
fn only_the_first_click_of_a_double_click_acts() {
    assert!(click_acts(1));
    assert!(!click_acts(2));
    assert!(!click_acts(3));
    // Clicks synthesized by assistive tools may carry no count.
    assert!(click_acts(0));
}

#[test]
fn covers_offer_play_or_install_only_when_they_can_run() {
    let installed = GameState {
        installed: true,
        installable: true,
        ..Default::default()
    };
    assert_eq!(cover_action(installed), Some(GameAction::Play));
    let not_installed = GameState {
        installable: true,
        ..Default::default()
    };
    assert_eq!(cover_action(not_installed), Some(GameAction::Install));

    let playing = GameState {
        playing: true,
        busy: Some(StatusKind::Playing),
        ..installed
    };
    assert_eq!(
        cover_action(playing),
        Some(GameAction::BackToGame),
        "running cover resumes; Stop stays on the page"
    );
    let verifying = GameState {
        busy: Some(StatusKind::Repairing),
        ..installed
    };
    assert_eq!(cover_action(verifying), None);
    let downloading = GameState {
        in_queue: true,
        busy: Some(StatusKind::Installing),
        ..not_installed
    };
    assert_eq!(cover_action(downloading), None);
    assert_eq!(cover_action(GameState::default()), None, "not installable");
}

#[test]
fn install_platforms_leave_out_the_browser() {
    let g = GameInfo {
        platforms: vec![
            InstallPlatform::Windows,
            InstallPlatform::Browser,
            InstallPlatform::Linux,
        ],
        ..Default::default()
    };
    assert_eq!(
        install_platforms(&g),
        vec![InstallPlatform::Windows, InstallPlatform::Linux]
    );
}

#[test]
fn menu_offers_download_control_only_with_downloads() {
    assert_eq!(
        menu_items(
            false,
            false,
            false,
            Some(100),
            HomeLayout::Shelves,
            NavSounds::Off,
            &[]
        )[0],
        MenuItem::InterfaceSize(Some(100))
    );
    assert_eq!(
        menu_items(
            true,
            false,
            false,
            Some(100),
            HomeLayout::Shelves,
            NavSounds::Off,
            &[]
        )[0],
        MenuItem::PauseDownloads
    );
    assert_eq!(
        menu_items(
            true,
            true,
            false,
            Some(150),
            HomeLayout::Shelves,
            NavSounds::Off,
            &[]
        )[0],
        MenuItem::ResumeDownloads
    );
    let items = menu_items(
        true,
        true,
        false,
        Some(150),
        HomeLayout::Wall,
        NavSounds::Off,
        &[],
    );
    assert_eq!(items[1], MenuItem::InterfaceSize(Some(150)));
    assert_eq!(items[2], MenuItem::Layout(HomeLayout::Wall));
    assert_eq!(items[3], MenuItem::Themes);
    assert_eq!(items[4], MenuItem::Sounds(NavSounds::Off));
    assert_eq!(items[6], MenuItem::SoundOutput, "after Toggle fullscreen");
    assert_eq!(next_sounds(NavSounds::Off), NavSounds::Soft);
    assert_eq!(next_sounds(NavSounds::Classic), NavSounds::Off);
    assert_eq!(items.last(), Some(&MenuItem::QuitIrori));
}

#[test]
fn menu_offers_sync_romm_only_when_configured() {
    let without = menu_items(
        false,
        false,
        false,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[],
    );
    assert!(!without.contains(&MenuItem::SyncRomm));

    let with = menu_items(
        false,
        false,
        true,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[],
    );
    let emu = with
        .iter()
        .position(|i| *i == MenuItem::SetUpEmulation)
        .unwrap();
    assert_eq!(with.get(emu + 1), Some(&MenuItem::SyncRomm));
    assert_eq!(MenuItem::SyncRomm.id(), "bp-menu-sync-romm");
}

#[test]
fn menu_offers_the_power_actions_the_system_allows_last() {
    let items = menu_items(
        false,
        false,
        false,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[PowerAction::PowerOff, PowerAction::Sleep],
    );
    let quit = items
        .iter()
        .position(|i| *i == MenuItem::QuitIrori)
        .unwrap();
    assert_eq!(
        items[quit + 1..],
        [
            MenuItem::Power(PowerAction::PowerOff),
            MenuItem::Power(PowerAction::Sleep)
        ]
    );
    let none = menu_items(
        false,
        false,
        false,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[],
    );
    assert!(!none.iter().any(|i| matches!(i, MenuItem::Power(_))));
    let ids: std::collections::HashSet<_> = PowerAction::ALL
        .map(|a| MenuItem::Power(a).id())
        .into_iter()
        .collect();
    assert_eq!(ids.len(), 4, "every entry has its own id");

    let standalone = menu_items_in(
        false,
        false,
        false,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[PowerAction::PowerOff, PowerAction::LogOut],
        true,
    );
    assert!(!standalone.contains(&MenuItem::ToggleFullscreen));
    assert!(!standalone.contains(&MenuItem::QuitIrori));
    assert!(standalone.contains(&MenuItem::ExitBigPicture));
    assert!(standalone.contains(&MenuItem::Power(PowerAction::LogOut)));

    // Without LogOut offered, QuitIrori stays as a fallback escape hatch.
    let standalone_no_logout = menu_items_in(
        false,
        false,
        false,
        Some(100),
        HomeLayout::Shelves,
        NavSounds::Off,
        &[PowerAction::PowerOff],
        true,
    );
    assert!(!standalone_no_logout.contains(&MenuItem::ToggleFullscreen));
    assert!(standalone_no_logout.contains(&MenuItem::QuitIrori));
}

#[test]
fn interface_size_cycles_through_the_offered_scales() {
    assert_eq!(next_scale(None), Some(100));
    assert_eq!(next_scale(Some(100)), Some(125));
    assert_eq!(next_scale(Some(175)), Some(200));
    assert_eq!(next_scale(Some(200)), None);
    assert_eq!(next_scale(Some(130)), Some(150));
    assert_eq!(next_scale(Some(0)), Some(100));
    assert_eq!(step_scale(None, -1), None);
    assert_eq!(step_scale(None, 1), Some(100));
    assert_eq!(step_scale(Some(100), -1), None);
    assert_eq!(step_scale(Some(100), 1), Some(125));
    assert_eq!(step_scale(Some(150), -1), Some(125));
    assert_eq!(step_scale(Some(150), 1), Some(175));
    assert_eq!(step_scale(Some(200), 1), Some(200));
    assert_eq!(step_scale(Some(200), -1), Some(175));
}

#[test]
fn install_defaults() {
    let mut g = GameInfo {
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
        ..Default::default()
    };
    assert_eq!(
        default_platform(&g),
        if cfg!(target_os = "linux") {
            InstallPlatform::Linux
        } else {
            InstallPlatform::Windows
        }
    );
    g.platforms = vec![InstallPlatform::Windows];
    assert_eq!(default_platform(&g), InstallPlatform::Windows);
    g.platforms.clear();
    g.is_linux_native = true;
    assert_eq!(
        default_platform(&g),
        if cfg!(target_os = "linux") {
            InstallPlatform::Linux
        } else {
            InstallPlatform::Windows
        }
    );

    let info = InstallInfo {
        sdl: vec![
            SdlOption {
                tags: vec!["core".into()],
                mandatory: true,
                ..Default::default()
            },
            SdlOption {
                tags: vec!["hd".into()],
                default_selected: true,
                ..Default::default()
            },
            SdlOption {
                tags: vec!["extra".into()],
                ..Default::default()
            },
        ],
        dependencies: vec!["vcredist".into()],
        ..Default::default()
    };
    let req = default_install_request(&info, Path::new("/games"), InstallPlatform::Linux);
    assert_eq!(req.sdl, vec!["core", "hd"]);
    assert_eq!(req.dependencies, vec!["vcredist"]);
    assert_eq!(req.path, Path::new("/games"));
    assert!(req.dlcs.is_empty());

    // A RomM platform folder reported by the store wins over the default.
    let romm_info = InstallInfo {
        default_install_dir: Some("/games/ps4".into()),
        ..Default::default()
    };
    let req = default_install_request(&romm_info, Path::new("/roms"), InstallPlatform::Linux);
    assert_eq!(req.path, Path::new("/games/ps4"));
}

#[test]
fn page_pane_tabs_cycle_both_directions_with_unique_ids() {
    assert_eq!(PagePaneTab::default(), PagePaneTab::Overview);
    assert_eq!(PagePaneTab::Overview.step(1), PagePaneTab::Achievements);
    assert_eq!(
        PagePaneTab::Achievements.step(1),
        PagePaneTab::Compatibility
    );
    assert_eq!(PagePaneTab::Compatibility.step(1), PagePaneTab::Details);
    assert_eq!(PagePaneTab::Details.step(1), PagePaneTab::Overview);

    assert_eq!(PagePaneTab::Overview.step(-1), PagePaneTab::Details);
    assert_eq!(PagePaneTab::Details.step(-1), PagePaneTab::Compatibility);
    assert_eq!(
        PagePaneTab::Compatibility.step(-1),
        PagePaneTab::Achievements
    );
    assert_eq!(PagePaneTab::Achievements.step(-1), PagePaneTab::Overview);

    let ids: std::collections::HashSet<_> =
        PagePaneTab::ALL.into_iter().map(PagePaneTab::id).collect();
    assert_eq!(ids.len(), PagePaneTab::ALL.len());
}

#[test]
fn romm_games_install_to_romm_folder_and_transition_install_to_play() {
    let app = irori_settings_schema::AppSettings {
        default_install_path: "/games/pc".into(),
        romm_download_folder: "/mnt/roms/romm".into(),
        ..Default::default()
    };

    let romm_id = GameId::new(Runner::Emulation, "romm:77");
    let gog_id = GameId::new(Runner::Gog, "12345");
    let local_rom_id = GameId::new(Runner::Emulation, "snes:mario");

    assert!(is_romm_game(&romm_id));
    assert!(!is_romm_game(&gog_id));
    assert!(!is_romm_game(&local_rom_id));
    // Its PC games install where PC games go.
    let pc_id = GameId::new(Runner::Sideload, "romm:78");
    assert_eq!(
        install_dir_for(&app, &pc_id),
        irori_core::paths::expand_home(&app.install_folder(&Runner::Sideload))
    );

    assert_eq!(
        install_dir_for(&app, &romm_id),
        std::path::PathBuf::from("/mnt/roms/romm")
    );
    assert_eq!(
        install_dir_for(&app, &gog_id),
        std::path::PathBuf::from("/games/pc")
    );

    let uninstalled = GameState {
        installed: false,
        installable: true,
        sync_romm: true,
        ..Default::default()
    };
    assert_eq!(main_action(uninstalled), GameAction::Install);
    assert_eq!(cover_action(uninstalled), Some(GameAction::Install));
    let rows = page_rows(uninstalled, 1, false, 0, false);
    assert_eq!(rows[0], PageRow::Action(GameAction::Install));
    assert!(rows.contains(&PageRow::Action(GameAction::SyncRomm)));

    let installed = GameState {
        installed: true,
        ..uninstalled
    };
    assert_eq!(main_action(installed), GameAction::Play);
    assert_eq!(cover_action(installed), Some(GameAction::Play));
    let rows = page_rows(installed, 1, false, 0, false);
    assert_eq!(rows[0], PageRow::Action(GameAction::Play));
    assert!(rows.contains(&PageRow::Action(GameAction::SyncRomm)));
    assert!(rows.contains(&PageRow::Action(GameAction::Uninstall)));
}
