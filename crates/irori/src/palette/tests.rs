use super::*;

fn targets(install: Option<InstallFilter>, favourites: Option<bool>) -> Vec<String> {
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: install.map(|_| false),
        grouped_by_mode: install.map(|_| true),
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install,
        favourites,
        hidden: None,
        hidden_pin: None,
    };
    Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    targets
        .into_iter()
        .filter_map(|t| match t {
            PaletteTarget::Install(f) => Some(format!("install {f:?}")),
            PaletteTarget::FavouritesOnly(on) => Some(format!("favourites {on}")),
            PaletteTarget::GroupByMode(on) => Some(format!("modes {on}")),
            _ => None,
        })
        .collect()
}

#[test]
fn every_category_of_both_kinds_is_offered() {
    use irori_services::CategoryRef;
    let entry = |category: CategoryRef, name: &str| irori_ui::categories::CategoryEntry {
        category,
        name: name.into(),
        count: 1,
        pinned: false,
        colour: None,
        icon: None,
        readable: true,
    };
    let categories = [
        entry(CategoryRef::Smart("s-1".into()), "Short games"),
        entry(CategoryRef::Manual("RPG".into()), "RPG"),
    ];
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: Some(false),
        grouped_by_mode: Some(false),
        grouped_by_genre: Some(false),
        grouped_by_category: Some(false),
        grouping: None,
        categories: &categories,
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    let shown: Vec<String> = targets
        .into_iter()
        .filter_map(|t| match t {
            PaletteTarget::Category(c) => Some(format!("{c:?}")),
            PaletteTarget::GroupByCategory(on) => Some(format!("group {on}")),
            PaletteTarget::NewSmartCategory => Some("new".into()),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        ["group true", "new", "Smart(\"s-1\")", "Manual(\"RPG\")"]
    );
}

#[test]
fn the_hidden_games_pin_is_offered_only_while_unlocked() {
    let offered = |hidden_pin: Option<bool>| {
        let mut targets = Vec::new();
        let library = LibraryCommands {
            grouped: None,
            grouped_by_mode: None,
            grouped_by_genre: None,
            grouped_by_category: None,
            grouping: None,
            categories: &[],
            views: &[],
            layout: LibraryLayout::Grid,
            install: None,
            favourites: None,
            hidden: None,
            hidden_pin,
        };
        Palette::items(
            None,
            None,
            library,
            false,
            &[],
            (false, false),
            &mut targets,
        );
        targets
            .into_iter()
            .filter_map(|t| match t {
                PaletteTarget::LockHidden => Some("lock"),
                PaletteTarget::HiddenPin => Some("pin"),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(
        offered(None).is_empty(),
        "locked: nothing about hidden games"
    );
    assert_eq!(offered(Some(false)), ["pin"]);
    assert_eq!(offered(Some(true)), ["lock", "pin"]);
}

#[test]
fn library_filters_are_offered_as_toggles() {
    assert_eq!(
        targets(Some(InstallFilter::Any), Some(false)),
        ["install Installed", "favourites true", "modes false"]
    );
    assert_eq!(
        targets(Some(InstallFilter::Installed), Some(true)),
        ["install Any", "favourites false", "modes false"]
    );
    assert_eq!(
        targets(Some(InstallFilter::NotInstalled), Some(false)),
        [
            "install Installed",
            "install Any",
            "favourites true",
            "modes false"
        ]
    );
    assert!(targets(None, None).is_empty());
}

#[test]
fn shell_actions_are_offered_in_palette_items() {
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: None,
        grouped_by_mode: None,
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::ToggleSidebar))
    );
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::ToggleFullscreen))
    );
    assert!(targets.iter().any(|t| matches!(t, PaletteTarget::AddGame)));
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::ManageCategories))
    );
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::ManageViews))
    );
}

#[test]
fn installed_windows_games_offer_reshade_and_renodx() {
    let game = |installed: bool, platform: irori_core::InstallPlatform| GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        title: "Hades".into(),
        is_installed: installed,
        install: installed.then(|| irori_core::InstalledInfo {
            install_path: "/games/hades".into(),
            platform,
            ..Default::default()
        }),
        ..Default::default()
    };
    let offers = |g: &GameInfo| {
        let rows = game::rows(g, None, &[], game::GameRowCaps::default());
        (
            rows.iter()
                .any(|(_, target)| matches!(target, PaletteTarget::GraphicsMods(_))),
            rows.iter()
                .any(|(_, target)| matches!(target, PaletteTarget::Optiscaler(_))),
        )
    };
    let expected_graphics = cfg!(feature = "feature-graphics-tuning");
    assert_eq!(
        offers(&game(true, irori_core::InstallPlatform::Windows)),
        (expected_graphics, expected_graphics)
    );
    assert_eq!(
        offers(&game(true, irori_core::InstallPlatform::Linux)),
        (false, false)
    );
    assert_eq!(
        offers(&game(false, irori_core::InstallPlatform::Windows)),
        (false, false)
    );
}

/// What `level_rows` offers, as short names in order.
fn level(game: &GameInfo, facts: &game::GameFacts) -> Vec<&'static str> {
    game::level_rows(game, facts)
        .into_iter()
        .filter_map(|(_, target)| {
            Some(match target {
                PaletteTarget::Play(_) => "play",
                PaletteTarget::InstallCopy(_) => "install copy",
                PaletteTarget::BackToGame(_) => "back to game",
                PaletteTarget::CancelLaunch(_) => "cancel",
                PaletteTarget::Open(_) => "show",
                PaletteTarget::OpenGameSettings(_) => "settings",
                PaletteTarget::StorePage(..) => "store",
                PaletteTarget::Favourite(_, on) => {
                    if on {
                        "favourite"
                    } else {
                        "unfavourite"
                    }
                }
                PaletteTarget::OpenFolder(_) => "folder",
                PaletteTarget::Hide(_, on) => {
                    if on {
                        "hide"
                    } else {
                        "unhide"
                    }
                }
                PaletteTarget::Stop(_) => "stop",
                PaletteTarget::Back => "back",
                _ => return None,
            })
        })
        .collect()
}

#[test]
fn a_games_actions_follow_what_it_is_doing() {
    use irori_core::StatusKind;
    let installed = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        title: "Hades".into(),
        is_installed: true,
        store_url: Some("https://www.gog.com/game/hades".into()),
        install: Some(irori_core::InstalledInfo {
            install_path: "/games/hades".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let idle = game::GameFacts::default();
    assert_eq!(
        level(&installed, &idle),
        [
            "play",
            "show",
            "store",
            "favourite",
            "settings",
            "folder",
            "hide",
            "back"
        ]
    );
    // Running: back to it first, Stop low, never Play.
    let playing = game::GameFacts {
        kind: Some(StatusKind::Playing),
        favourite: true,
        hidden: true,
        ..Default::default()
    };
    assert_eq!(
        level(&installed, &playing),
        [
            "back to game",
            "show",
            "store",
            "unfavourite",
            "settings",
            "folder",
            "unhide",
            "stop",
            "back"
        ]
    );
    let launching = game::GameFacts {
        kind: Some(StatusKind::Launching),
        ..Default::default()
    };
    assert_eq!(level(&installed, &launching)[0], "cancel");
    // Not installed and without a store page: nothing to play or open.
    let owned = GameInfo {
        is_installed: false,
        install: None,
        store_url: None,
        ..installed.clone()
    };
    assert_eq!(
        level(&owned, &idle),
        ["show", "favourite", "settings", "hide", "back"]
    );
    // Its other copies come right after its own Play.
    let copy = |app: &str, action| game::CopyRow {
        id: irori_core::GameId::new(Runner::Steam, app),
        label: "Play with Steam".into(),
        action,
    };
    let with_copies = game::GameFacts {
        copies: vec![
            copy("2", irori_ui_dialogs::copies::CopyAction::Play),
            copy("3", irori_ui_dialogs::copies::CopyAction::Install),
        ],
        ..Default::default()
    };
    assert_eq!(
        level(&installed, &with_copies)[..4],
        ["play", "play", "install copy", "show"]
    );
}

#[test]
fn palette_commands_match_compiled_optional_features() {
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: None,
        grouped_by_mode: None,
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    let items = Palette::items(None, None, library, true, &[], (true, true), &mut targets);
    let has_emulators = items.iter().any(|entry| {
        let label = entry.label.as_ref();
        label == t("shell.palette.find_roms").as_ref()
            || label == t("shell.palette.set_up_emulation").as_ref()
            || label == t("shell.palette.add_emulator").as_ref()
    });
    assert_eq!(
        has_emulators,
        cfg!(feature = "feature-emulators"),
        "emulator palette commands must only be listed when feature-emulators is enabled"
    );
    let has_backups = items.iter().any(|entry| {
        let label = entry.label.as_ref();
        label == t("shell.palette.back_up").as_ref() || label == t("shell.palette.sync").as_ref()
    });
    assert_eq!(
        has_backups,
        cfg!(feature = "services-backups"),
        "backup/sync palette commands must only be listed when services-backups is enabled"
    );
    let has_friends = items.iter().any(|entry| {
        let label = entry.label.as_ref();
        label == t("shell.palette.steam_friends").as_ref()
            || label == t("shell.palette.xbox_friends").as_ref()
    });
    assert_eq!(
        has_friends,
        cfg!(feature = "feature-discover"),
        "friends palette commands must only be listed when feature-discover is enabled"
    );
}

/// The palette drawn over a real backend, typed into as a user would.
mod ui {
    use super::super::score::GroupKind;
    use super::super::view::Level;
    use super::*;
    use crate::shell::title_bar_tests::{add_game, add_titled_game, start, wait_for_status};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use irori_core::StatusKind;
    use irori_settings::SettingsSection;

    /// What the game rows the palette lists now do, in order.
    fn shown(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.read(|cx| {
            view.read(cx)
                .shown_rows()
                .iter()
                .filter_map(|row| match (&row.target, &row.game) {
                    (PaletteTarget::Open(id), Some(_)) => Some(format!("game {}", id.key())),
                    (PaletteTarget::Play(id), _) => Some(format!("play {}", id.key())),
                    (PaletteTarget::BackToGame(id), _) => Some(format!("back {}", id.key())),
                    _ => None,
                })
                .collect()
        })
    }

    fn group_kinds(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> Vec<GroupKind> {
        cx.read(|cx| {
            view.read(cx)
                .shown_groups()
                .iter()
                .map(|g| g.kind)
                .collect()
        })
    }

    #[gpui_kit::test]
    fn finds_games_by_search_and_follows_the_running_ones(cx: &mut TestAppContext) {
        let (backend, store) = start(cx);
        let id = add_game(cx, &backend, &store);
        let (view, cx) =
            cx.add_window_view(|window, cx| PaletteView::new(Host::Dialog, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| PaletteView::focus(&view, window, cx));

        // A typo still finds the game without duplicating a separate Play row.
        cx.simulate_input("deliberatly");
        let key = id.key();
        assert_eq!(
            shown(&view, cx),
            [format!("game {key}")],
            "Dialog shows one game row (no duplicate Play row)"
        );

        // Explicit `play <game>` and `jogar <game>` put Play first.
        view.update(cx, |v, cx| v.set_query("play deliberatly", cx));
        assert_eq!(
            shown(&view, cx),
            [format!("play {key}"), format!("game {key}")]
        );
        view.update(cx, |v, cx| v.set_query("jogar deliberatly", cx));
        assert_eq!(
            shown(&view, cx),
            [format!("play {key}"), format!("game {key}")]
        );
        view.update(cx, |v, cx| v.set_query("deliberatly", cx));

        backend.statuses.set(&id, StatusKind::Playing);
        wait_for_status(cx, &id, true);
        assert_eq!(
            shown(&view, cx).first(),
            Some(&format!("back {key}")),
            "a game that starts while the palette is open comes first"
        );
        backend.statuses.clear(&id);
        wait_for_status(cx, &id, false);
        assert!(!shown(&view, cx).iter().any(|s| s.starts_with("back")));

        // → on the highlighted game lists its actions (including game settings); Escape comes back.
        cx.simulate_keystrokes("right");
        assert_eq!(
            cx.read(|cx| view.read(cx).level().clone()),
            Level::Game(id.clone())
        );
        let level_targets: Vec<PaletteTarget> = cx.read(|cx| {
            view.read(cx)
                .shown_rows()
                .iter()
                .map(|r| r.target.clone())
                .collect()
        });
        assert!(
            matches!(level_targets.first(), Some(PaletteTarget::Play(_))),
            "Play leads an idle game's actions"
        );
        assert!(
            level_targets
                .iter()
                .any(|t| matches!(t, PaletteTarget::OpenGameSettings(g) if *g == id)),
            "game actions include opening that game's settings"
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(cx.read(|cx| view.read(cx).level().clone()), Level::Root);

        // A random pick from the installed games stays on the pick, with
        // "Pick another".
        let confirm = |target: PaletteTarget, cx: &mut VisualTestContext| {
            let row = cx
                .read(|cx| {
                    view.read(cx)
                        .shown_rows()
                        .iter()
                        .find(|r| same(&r.target, &target))
                        .cloned()
                })
                .expect("the row is listed");
            cx.update(|window, cx| PaletteView::confirm(&view, Host::Dialog, row, window, cx));
            cx.run_until_parked();
        };
        let random = cx.read(|cx| {
            view.read(cx)
                .shown_rows()
                .iter()
                .any(|r| matches!(r.target, PaletteTarget::Random))
        });
        assert!(random, "the first level offers a random pick");
        confirm(PaletteTarget::Random, cx);
        assert_eq!(cx.read(|cx| view.read(cx).level().clone()), Level::Random);
        let pool = irori_library::RandomPool::Installed;
        confirm(PaletteTarget::RandomFrom(pool.clone()), cx);
        assert_eq!(
            cx.read(|cx| view.read(cx).level().clone()),
            Level::Picked(pool.clone(), id.clone()),
            "the only installed game is picked"
        );
        // With one game, "Pick another" picks it again rather than nothing.
        confirm(PaletteTarget::RandomFrom(pool.clone()), cx);
        assert_eq!(
            cx.read(|cx| view.read(cx).level().clone()),
            Level::Picked(pool, id.clone())
        );

        // The quick launcher plays from the game row itself, and goes back
        // to the game while it runs.
        let launcher =
            cx.update(|window, cx| cx.new(|cx| PaletteView::new(Host::Window, window, cx)));
        launcher.update(cx, |v, cx| v.set_query("deliberatly", cx));
        let game_target = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                launcher
                    .read(cx)
                    .shown_rows()
                    .iter()
                    .filter(|r| r.game.is_some())
                    .map(|r| match &r.target {
                        PaletteTarget::Play(_) => "play",
                        PaletteTarget::BackToGame(_) => "back",
                        PaletteTarget::Open(_) => "open",
                        _ => "other",
                    })
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(game_target(cx), ["play"], "and no separate Play rows");
        backend.statuses.set(&id, StatusKind::Playing);
        wait_for_status(cx, &id, true);
        assert_eq!(game_target(cx), ["back"]);
        backend.statuses.clear(&id);
        wait_for_status(cx, &id, false);
    }

    #[gpui_kit::test]
    fn curated_empty_state_and_quick_launcher_hide_window_only_commands(cx: &mut TestAppContext) {
        let _ = start(cx);
        let (dialog, cx) =
            cx.add_window_view(|window, cx| PaletteView::new(Host::Dialog, window, cx));
        cx.run_until_parked();

        // Empty Dialog shows curated Pages + QuickActions, not ~100 commands/settings.
        let kinds = group_kinds(&dialog, cx);
        assert_eq!(kinds, [GroupKind::Pages, GroupKind::QuickActions]);
        let count = cx.read(|cx| dialog.read(cx).shown_rows().len());
        assert!(
            (8..=20).contains(&count),
            "expected curated empty list, got {count} rows"
        );
        assert!(cx.read(|cx| {
            dialog
                .read(cx)
                .shown_rows()
                .iter()
                .any(|r| matches!(r.target, PaletteTarget::AddGame))
        }));

        // Quick Launcher hides window-only commands even when explicitly searched.
        let launcher =
            cx.update(|window, cx| cx.new(|cx| PaletteView::new(Host::Window, window, cx)));
        launcher.update(cx, |v, cx| v.set_query(">sidebar", cx));
        assert!(
            cx.read(|cx| {
                !launcher
                    .read(cx)
                    .shown_rows()
                    .iter()
                    .any(|r| matches!(r.target, PaletteTarget::ToggleSidebar))
            }),
            "ToggleSidebar is window-only and must not show in Quick Launcher"
        );
        launcher.update(cx, |v, cx| v.set_query(">fullscreen", cx));
        assert!(cx.read(|cx| {
            !launcher
                .read(cx)
                .shown_rows()
                .iter()
                .any(|r| matches!(r.target, PaletteTarget::ToggleFullscreen))
        }));
    }

    #[gpui_kit::test]
    fn indexes_every_supported_settings_section_individual_settings_and_accents(
        cx: &mut TestAppContext,
    ) {
        let _ = start(cx);
        let (view, cx) =
            cx.add_window_view(|window, cx| PaletteView::new(Host::Dialog, window, cx));
        cx.run_until_parked();

        // Every supported SettingsSection in SettingsSection::ALL is indexed;
        // unsupported ones (e.g. PerformanceHud on unsupported hosts) are absent.
        let all_settings_rows: Vec<PaletteTarget> =
            cx.read(|cx| settings::rows(cx).into_iter().map(|r| r.target).collect());
        for section in SettingsSection::ALL {
            let expected = section.route();
            let found = all_settings_rows
                .iter()
                .any(|t| matches!(t, PaletteTarget::Route(r) if *r == expected));
            assert_eq!(
                found,
                section.supported_on_host(),
                "section {section:?} host support mismatch"
            );
        }

        // Accent-insensitive search finds sections, sub-tabs, and individual settings.
        view.update(cx, |v, cx| v.set_query("appêarance", cx));
        assert!(cx.read(|cx| {
            view.read(cx).shown_rows().iter().any(|r| {
                matches!(
                    &r.target,
                    PaletteTarget::Route(Route::Settings(s)) if s.as_ref() == "appearance"
                )
            })
        }));

        view.update(cx, |v, cx| v.set_query("báckup library", cx));
        assert!(cx.read(|cx| {
            view.read(cx).shown_rows().iter().any(|r| {
                matches!(
                    &r.target,
                    PaletteTarget::Route(Route::Settings(s)) if s.as_ref() == "backup/library"
                )
            })
        }));

        // Individual editable setting from irori_settings::registry is reachable.
        view.update(cx, |v, cx| v.set_query("checkForUpdatesOnStartup", cx));
        assert!(cx.read(|cx| {
            view.read(cx).shown_rows().iter().any(|r| {
                matches!(
                    r.target,
                    PaletteTarget::OpenSetting("checkForUpdatesOnStartup")
                )
            })
        }));

        // Storage cleanup, Wine & Proton Settings, and FPS overlay toggle are indexed.
        view.update(cx, |v, cx| v.set_query("free up space", cx));
        assert!(cx.read(|cx| {
            view.read(cx).shown_rows().iter().any(|r| {
                matches!(
                    &r.target,
                    PaletteTarget::Route(Route::Settings(s)) if s.as_ref() == "storage/cleanup"
                )
            })
        }));
        if irori_settings::SettingsSection::WineManager.supported_on_host() {
            view.update(cx, |v, cx| v.set_query("wine prefixes", cx));
            assert!(cx.read(|cx| {
                view.read(cx).shown_rows().iter().any(|r| {
                    matches!(
                        &r.target,
                        PaletteTarget::Route(Route::Settings(s)) if s.as_ref() == "wine-manager/prefixes"
                    )
                })
            }));
        }
        if irori_settings::SettingsSection::PerformanceHud.supported_on_host() {
            view.update(cx, |v, cx| v.set_query("fps overlay", cx));
            assert!(cx.read(|cx| {
                view.read(cx).shown_rows().iter().any(|r| {
                    matches!(
                        r.target,
                        PaletteTarget::OpenSetting(
                            irori_settings::search_catalog::HUD_ENABLED_PATH
                        )
                    )
                })
            }));
        }
    }

    #[gpui_kit::test]
    fn dynamic_group_priority_and_scope_prefixes(cx: &mut TestAppContext) {
        let (backend, store) = start(cx);
        let _control = add_titled_game(cx, &backend, &store, "Control");
        let _portal = add_titled_game(cx, &backend, &store, "Portal");
        let _puzzle = add_titled_game(cx, &backend, &store, "Puzzle Quest");

        let (dialog, cx) =
            cx.add_window_view(|window, cx| PaletteView::new(Host::Dialog, window, cx));
        let launcher =
            cx.update(|window, cx| cx.new(|cx| PaletteView::new(Host::Window, window, cx)));
        cx.run_until_parked();

        // Prefix tie ("contro"): Dialog favors Pages (Controller) over Games (Control),
        // while Quick Launcher favors Games (Control) over Pages (Controller).
        dialog.update(cx, |v, cx| v.set_query("contro", cx));
        let dialog_groups = group_kinds(&dialog, cx);
        let page_pos = dialog_groups.iter().position(|k| *k == GroupKind::Pages);
        let game_pos = dialog_groups.iter().position(|k| *k == GroupKind::Games);
        assert!(
            page_pos.is_some() && game_pos.is_some() && page_pos < game_pos,
            "Dialog should put Pages above Games on prefix tie: {dialog_groups:?}"
        );

        launcher.update(cx, |v, cx| v.set_query("contro", cx));
        let launcher_groups = group_kinds(&launcher, cx);
        let l_page_pos = launcher_groups.iter().position(|k| *k == GroupKind::Pages);
        let l_game_pos = launcher_groups.iter().position(|k| *k == GroupKind::Games);
        assert!(
            l_game_pos.is_some() && l_page_pos.is_some() && l_game_pos < l_page_pos,
            "Quick Launcher should put Games above Pages on prefix tie: {launcher_groups:?}"
        );

        // Exact game match ("portal") beats settings mentioning "portal" only in help text.
        dialog.update(cx, |v, cx| v.set_query("portal", cx));
        assert_eq!(
            group_kinds(&dialog, cx).first(),
            Some(&GroupKind::Games),
            "Exact game title Portal must beat setting help matches"
        );

        // Strong game prefix ("puzzle") beats weaker matches.
        dialog.update(cx, |v, cx| v.set_query("puzzle", cx));
        assert_eq!(group_kinds(&dialog, cx).first(), Some(&GroupKind::Games));

        // Scope prefixes: `,` -> only Pages/Settings; `>` -> only Commands; `#` -> only categories/views.
        dialog.update(cx, |v, cx| v.set_query(",contro", cx));
        let comma_groups = group_kinds(&dialog, cx);
        assert!(!comma_groups.is_empty());
        assert!(
            comma_groups
                .iter()
                .all(|k| matches!(k, GroupKind::Pages | GroupKind::Settings)),
            "`,` scope must exclude games and commands: {comma_groups:?}"
        );

        dialog.update(cx, |v, cx| v.set_query(">sidebar", cx));
        let cmd_groups = group_kinds(&dialog, cx);
        assert_eq!(cmd_groups, [GroupKind::Commands]);
        assert!(cx.read(|cx| {
            dialog
                .read(cx)
                .shown_rows()
                .iter()
                .any(|r| matches!(r.target, PaletteTarget::ToggleSidebar))
        }));

        dialog.update(cx, |v, cx| v.set_query("#portal", cx));
        assert!(
            cx.read(|cx| dialog
                .read(cx)
                .shown_rows()
                .iter()
                .all(|r| r.game.is_none())),
            "`#` scope must never return game rows"
        );

        // Empty `,` Settings scope excludes top-level sidebar pages (Library, Big Picture, etc.).
        dialog.update(cx, |v, cx| v.set_query(",", cx));
        assert!(
            cx.read(|cx| dialog.read(cx).shown_rows().iter().all(|r| matches!(
                r.target,
                PaletteTarget::OpenSetting(_) | PaletteTarget::Route(irori_ui::Route::Settings(_))
            ))),
            "`,` scope must only list Settings sections, sub-tabs, and fields"
        );

        // Empty `>` Commands scope prioritizes Quick actions above the remaining commands.
        dialog.update(cx, |v, cx| v.set_query(">", cx));
        assert_eq!(
            group_kinds(&dialog, cx).first(),
            Some(&GroupKind::QuickActions),
            "`>` empty scope should lead with Quick actions"
        );

        // Empty `#` Views scope uses Collections / Saved views groups instead of Commands.
        dialog.update(cx, |v, cx| v.set_query("#", cx));
        let view_groups = group_kinds(&dialog, cx);
        assert!(!view_groups.is_empty());
        assert!(
            view_groups
                .iter()
                .all(|k| matches!(k, GroupKind::Collections | GroupKind::SavedViews)),
            "`#` scope must group into Collections and Saved views: {view_groups:?}"
        );
    }

    /// Whether two rows do the same thing, for the targets this test uses.
    fn same(a: &PaletteTarget, b: &PaletteTarget) -> bool {
        match (a, b) {
            (PaletteTarget::Random, PaletteTarget::Random) => true,
            (PaletteTarget::RandomFrom(a), PaletteTarget::RandomFrom(b)) => a == b,
            _ => false,
        }
    }
}

#[test]
fn games_of_other_stores_offer_a_steam_link_in_their_level() {
    let offers = |runner: Runner| {
        let g = GameInfo {
            runner: Some(runner.clone()),
            app_name: "1".into(),
            title: "Hades".into(),
            ..Default::default()
        };
        game::level_rows(&g, &game::GameFacts::default())
            .into_iter()
            .any(|(_, target)| matches!(target, PaletteTarget::SteamLink(_)))
    };
    assert!(offers(Runner::Gog));
    assert!(offers(Runner::Sideload));
    assert!(!offers(Runner::Steam), "a Steam game is its own app");
    assert!(!offers(Runner::Emulation));
}

#[test]
fn every_game_offers_its_links_in_its_level() {
    for runner in [Runner::Gog, Runner::Steam, Runner::Emulation] {
        let g = GameInfo {
            runner: Some(runner.clone()),
            app_name: "1".into(),
            title: "Hades".into(),
            ..Default::default()
        };
        assert!(
            game::level_rows(&g, &game::GameFacts::default())
                .into_iter()
                .any(|(_, target)| matches!(target, PaletteTarget::GameLinks(_))),
            "{runner:?}"
        );
    }
}

#[test]
fn groupings_by_a_games_facts_are_offered_and_undone() {
    let offered = |grouping: Option<Grouping>| {
        let mut targets = Vec::new();
        let library = LibraryCommands {
            grouped: None,
            grouped_by_mode: None,
            grouped_by_genre: None,
            grouped_by_category: None,
            grouping,
            categories: &[],
            views: &[],
            layout: LibraryLayout::Grid,
            install: None,
            favourites: None,
            hidden: None,
            hidden_pin: None,
        };
        Palette::items(
            None,
            None,
            library,
            false,
            &[],
            (false, false),
            &mut targets,
        );
        targets
            .into_iter()
            .filter_map(|t| match t {
                PaletteTarget::GroupBy(g) => Some(g),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // Without a library view, nothing to group.
    assert!(offered(None).is_empty());
    assert_eq!(offered(Some(Grouping::None)), Grouping::BY_FACT);
    // The grouping in use is offered as its undoing.
    let grouped = offered(Some(Grouping::Year));
    assert_eq!(grouped.len(), Grouping::BY_FACT.len());
    assert!(grouped.contains(&Grouping::None) && !grouped.contains(&Grouping::Year));
}

#[test]
fn library_look_palette_entry_is_offered() {
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: None,
        grouped_by_mode: None,
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::LibraryLook)),
        "palette should offer Customize library look"
    );
}

#[test]
fn hidden_games_filter_commands_offer_the_other_modes() {
    let offered = |hidden: Option<HiddenMode>| {
        let mut targets = Vec::new();
        let library = LibraryCommands {
            grouped: None,
            grouped_by_mode: None,
            grouped_by_genre: None,
            grouped_by_category: None,
            grouping: None,
            categories: &[],
            views: &[],
            layout: LibraryLayout::Grid,
            install: None,
            favourites: None,
            hidden,
            hidden_pin: None,
        };
        Palette::items(
            None,
            None,
            library,
            false,
            &[],
            (false, false),
            &mut targets,
        );
        targets
            .into_iter()
            .filter_map(|t| match t {
                PaletteTarget::Hidden(mode) => Some(mode),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(offered(None).is_empty());
    assert_eq!(
        offered(Some(HiddenMode::Hide)),
        [HiddenMode::Show, HiddenMode::Only]
    );
    assert_eq!(
        offered(Some(HiddenMode::Show)),
        [HiddenMode::Hide, HiddenMode::Only]
    );
    assert_eq!(
        offered(Some(HiddenMode::Only)),
        [HiddenMode::Show, HiddenMode::Hide]
    );
}

#[test]
fn hidden_games_toggle_has_library_shortcut_in_preview() {
    let show = preview::shortcut(&PaletteTarget::Hidden(HiddenMode::Show));
    assert_eq!(
        show.map(|(_, ctx)| ctx),
        Some(Some(irori_library::LIBRARY_CONTEXT))
    );
    let hide = preview::shortcut(&PaletteTarget::Hidden(HiddenMode::Hide));
    assert_eq!(
        hide.map(|(_, ctx)| ctx),
        Some(Some(irori_library::LIBRARY_CONTEXT))
    );
    assert!(preview::shortcut(&PaletteTarget::Hidden(HiddenMode::Only)).is_none());
}

#[test]
fn steam_silent_launch_palette_entry_toggles_and_matches_keywords() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    let (on_entry, on_target) = steam_silent_launch_entry(false);
    let on_entry = on_entry.finish();
    assert!(matches!(on_target, PaletteTarget::SteamSilentLaunch(true)));
    assert_eq!(on_entry.label.as_ref(), "Start Steam silently");
    assert!(on_entry.matches_text("silent"));
    assert!(on_entry.matches_text("steam tray"));

    let (off_entry, off_target) = steam_silent_launch_entry(true);
    let off_entry = off_entry.finish();
    assert!(matches!(
        off_target,
        PaletteTarget::SteamSilentLaunch(false)
    ));
    assert_eq!(off_entry.label.as_ref(), "Show Steam window on launch");
    assert!(off_entry.matches_text("silent"));
}

#[test]
fn pass2_every_static_palette_command_resolves_i18n_has_icon_and_filters() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    irori_ui::i18n::register(irori_settings::CATALOGS);
    irori_ui::i18n::register(irori_library::CATALOGS);
    irori_ui::i18n::register(irori_game::CATALOGS);
    irori_ui::i18n::register(irori_manage::CATALOGS);
    irori_ui::i18n::register_catalog(irori_downloads::CATALOGS);
    #[cfg(feature = "feature-extensions")]
    irori_ui::i18n::register_catalog(irori_extensions_ui::CATALOGS);
    #[cfg(feature = "feature-stats")]
    irori_ui::i18n::register_catalog(irori_stats::CATALOGS);

    use irori_services::CategoryRef;
    let categories = [
        irori_ui::categories::CategoryEntry {
            category: CategoryRef::Smart("s-1".into()),
            name: "Short games".into(),
            count: 3,
            pinned: true,
            colour: None,
            icon: None,
            readable: true,
        },
        irori_ui::categories::CategoryEntry {
            category: CategoryRef::Manual("RPG".into()),
            name: "RPG".into(),
            count: 5,
            pinned: false,
            colour: None,
            icon: None,
            readable: true,
        },
    ];
    let views: Vec<(u64, SharedString)> = vec![(1, "Deck Ready".into())];
    let open_game = Arc::new(
        irori_core::GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1207658924".into(),
            title: "Chrono Quest".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );

    let mut total_checked = 0usize;
    for layout in [
        LibraryLayout::Grid,
        LibraryLayout::List,
        LibraryLayout::Focus,
    ] {
        let mut targets = Vec::new();
        let library = LibraryCommands {
            grouped: Some(false),
            grouped_by_mode: Some(false),
            grouped_by_genre: Some(false),
            grouped_by_category: Some(false),
            grouping: Some(Grouping::None),
            categories: &categories,
            views: &views,
            layout,
            install: Some(InstallFilter::Any),
            favourites: Some(false),
            hidden: Some(HiddenMode::Hide),
            hidden_pin: Some(false),
        };
        let open = Some(OpenGame {
            game: open_game.clone(),
            status: Some(PlayStatus::Playing),
            actions: vec![(
                0,
                irori_settings_schema::UserAction {
                    name: "Open Wiki".into(),
                    target: "https://example.invalid".into(),
                    args: String::new(),
                    in_prefix: false,
                    counts_as_playing: false,
                },
            )],
            caps: game::GameRowCaps {
                mods_sheet: true,
                mod_store: true,
                wine_prefix: true,
                prefix_backups: true,
            },
        });
        let items = Palette::items(
            Some("Chrono Quest"),
            open,
            library,
            true,
            &[Runner::Gog, Runner::Steam],
            (true, true),
            &mut targets,
        );
        assert_eq!(items.len(), targets.len());
        assert!(
            items.len() >= 30,
            "expected comprehensive static command table, got {}",
            items.len()
        );

        for (entry, target) in items.iter().zip(targets.iter()) {
            let label = entry.label.trim();
            assert!(
                !label.is_empty(),
                "command label must be non-empty for target {:?}",
                std::mem::discriminant(target)
            );
            let raw_prefix = ["shell", "."].concat();
            assert!(
                !label.starts_with(&raw_prefix),
                "unresolved i18n key in static palette command label: {label:?}"
            );
            assert!(
                entry.icon.is_some(),
                "static palette command {label:?} is missing an icon"
            );
            assert!(
                entry.matches_text(label),
                "static palette command {label:?} failed matches_text on its own label"
            );
            let query = irori_services::search::Query::new(label)
                .unwrap_or_else(|| panic!("query failed to parse for label {label:?}"));
            assert!(
                entry.score(&query).is_some(),
                "static palette command {label:?} did not score against its own label"
            );
            total_checked += 1;
        }
    }
    assert!(total_checked >= 90);
}

#[gpui_kit::test]
fn pass2_palette_filters_and_dispatches_navigation_theme_and_quick_actions(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_ui::nav::navigator;

    let _tour_lock = crate::shell::title_bar_tests::lock_tour_test();
    let (backend, _store) = crate::shell::title_bar_tests::start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.font_size = irori_settings_schema::settings::UiPrefs::default().font_size;
    });
    cx.update(|cx| {
        irori_bigpicture::enable_test_mode();
        irori_library::init(cx);
        irori_game::init(cx);
        irori_manage::init(cx);
        irori_downloads::init(cx);
        irori_onboarding::init(cx);
        irori_bp_overlay::quick_access::install_hooks(cx);
        #[cfg(feature = "feature-bp-tuning")]
        irori_bp_tuning::init(cx);
        #[cfg(feature = "feature-bp-store")]
        irori_bp_store::init(cx);
        irori_bigpicture::init(cx);
        crate::actions::bind_keys(cx);
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1200.), px(800.)),
        ))),
        ..Default::default()
    };
    let (handle, palette_view) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| PaletteView::new(Host::Dialog, window, cx))
            })
        })
        .expect("palette test window opens");
    cx.run_until_parked();

    // Every command row (static commands + settings rows) resolves non-empty text and has an icon.
    let rows = cx
        .update_window(handle, |_, window, cx| command_rows(window, cx))
        .expect("build command rows");
    assert!(
        rows.len() >= 40,
        "expected static + settings rows, got {}",
        rows.len()
    );
    for row in &rows {
        let label = row.entry.label.trim();
        assert!(!label.is_empty(), "empty label in command_rows");
        let raw_shell = ["shell", "."].concat();
        let raw_settings = ["settings", "."].concat();
        assert!(
            !label.starts_with(&raw_shell) && !label.starts_with(&raw_settings),
            "unresolved translation key in command_rows: {label:?}"
        );
        assert!(
            row.entry.icon.is_some(),
            "missing icon for command row {label:?}"
        );
    }

    // Filtering inside PaletteView surfaces navigation, theme/appearance, and quick action rows.
    for query in ["downloads", "stores", "theme", "sidebar", "offline"] {
        cx.update_window(handle, |_, _, cx| {
            palette_view.update(cx, |v, cx| v.set_query(query, cx));
        })
        .expect("set query");
        cx.run_until_parked();
        let shown = cx.read(|cx| palette_view.read(cx).shown_rows());
        assert!(
            !shown.is_empty(),
            "query {query:?} returned zero rows in PaletteView"
        );
    }

    // 1. Navigation dispatch through PaletteView::confirm.
    for route in [
        Route::Downloads,
        Route::Stores,
        #[cfg(feature = "feature-stats")]
        Route::Stats,
        Route::Settings("general".into()),
        Route::BigPicture,
        #[cfg(feature = "feature-stats")]
        Route::YearInReview(None),
        Route::Library,
    ] {
        let target_route = route.clone();
        cx.update_window(handle, |_, window, cx| {
            PaletteView::confirm_target(
                &palette_view,
                Host::Dialog,
                PaletteTarget::Route(target_route),
                window,
                cx,
            );
        })
        .expect("dispatch route");
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| navigator(cx).read(cx).current().clone()),
            route
        );
    }

    // A game-specific preset stays scoped to the current game.
    let game = irori_core::GameId::new(Runner::Sideload, "palette-local");
    cx.update_window(handle, |_, window, cx| {
        irori_ui::navigate(Route::GameSettings(game.clone(), "wine".into()), cx);
        run_target(
            PaletteTarget::OpenSetting("panel.launchPresets"),
            window,
            cx,
        );
    })
    .expect("dispatch game preset");
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::GameSettings(game, "launch".into())
    );

    // 2. Theme setting dispatch navigates straight to the theme field in Settings.
    let theme_path = rows
        .iter()
        .find_map(|r| match r.target {
            PaletteTarget::OpenSetting(path) if path.contains("theme") => Some(path),
            _ => None,
        })
        .expect("settings rows must index a theme setting");
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::OpenSetting(theme_path), window, cx);
    })
    .expect("dispatch theme setting");
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Settings(format!("field:{theme_path}").into())
    );

    // 3. Interface size quick action steps up and resets font_size.
    let initial_size = backend.settings.app().ui.font_size;
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::InterfaceSize(SizeStep::Larger), window, cx);
    })
    .expect("increase interface size");
    cx.run_until_parked();
    assert!(
        backend.settings.app().ui.font_size > initial_size,
        "InterfaceSize(Larger) should increase font_size"
    );
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::InterfaceSize(SizeStep::Reset), window, cx);
    })
    .expect("reset interface size");
    cx.run_until_parked();
    assert_eq!(backend.settings.app().ui.font_size, initial_size);

    // 4. Quick actions: AddGame (deferred modal), ViewerMode toggle, and ManageCategories.
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::AddGame, window, cx);
    })
    .expect("dispatch AddGame");
    cx.run_until_parked();
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("AddGame opens dialog")
    );
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("close AddGame dialog");
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::ManageCategories, window, cx);
    })
    .expect("dispatch ManageCategories");
    cx.run_until_parked();
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("ManageCategories opens dialog")
    );
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("close ManageCategories dialog");
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::ViewerMode(true), window, cx);
    })
    .expect("enable viewer mode");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !backend.settings.app().ui.viewer_mode {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.run_until_parked();
    }
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::ViewerMode(false), window, cx);
    })
    .expect("disable viewer mode");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.settings.app().ui.viewer_mode {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.run_until_parked();
    }
}

#[test]
fn palette_offers_packs_appearance_and_extensions_catalog_commands() {
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: None,
        grouped_by_mode: None,
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    let _ = Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    assert!(
        targets.iter().any(
            |t| matches!(t, PaletteTarget::Route(Route::Settings(s)) if s.as_ref() == "appearance")
        ),
        "expected Packs & Appearance command targeting Route::Settings(\"appearance\")"
    );
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, PaletteTarget::OpenAddons)),
        "expected Extensions & Catalog command targeting PaletteTarget::OpenAddons"
    );
}

#[test]
fn big_screen_matches_legacy_big_picture_and_console_keywords() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    let mut targets = Vec::new();
    let library = LibraryCommands {
        grouped: None,
        grouped_by_mode: None,
        grouped_by_genre: None,
        grouped_by_category: None,
        grouping: None,
        categories: &[],
        views: &[],
        layout: LibraryLayout::Grid,
        install: None,
        favourites: None,
        hidden: None,
        hidden_pin: None,
    };
    let items = Palette::items(
        None,
        None,
        library,
        false,
        &[],
        (false, false),
        &mut targets,
    );
    let big_screen = items
        .iter()
        .zip(targets.iter())
        .find_map(|(entry, target)| {
            matches!(target, PaletteTarget::Route(Route::BigPicture)).then_some(entry)
        })
        .expect("Big Screen route must be indexed");
    for query in ["big screen", "big picture", "console", "tv", "couch"] {
        assert!(
            big_screen.matches_text(query),
            "Big Screen entry must match keyword {query:?}"
        );
    }
}

#[test]
fn game_level_offers_mods_prefix_pin_and_per_game_detail_rows() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "42".into(),
        title: "Cyberpunk 2077".into(),
        is_installed: true,
        ..Default::default()
    };
    let id = game.id();
    let full_caps = game::GameRowCaps {
        mods_sheet: true,
        mod_store: true,
        wine_prefix: true,
        prefix_backups: true,
    };
    let rows = game::level_rows(
        &game,
        &game::GameFacts {
            pinned: false,
            caps: full_caps,
            ..Default::default()
        },
    );
    let has = |pred: &dyn Fn(&PaletteTarget) -> bool| rows.iter().any(|(_, t)| pred(t));
    assert!(has(
        &|t| matches!(t, PaletteTarget::ManageMods(g) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::BrowseMods(g) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::MoveToPrefix(g) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::BackupPrefix(g) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::PrefixSnapshots(g) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::PinGame(g, true) if *g == id)
    ));
    assert!(has(
        &|t| matches!(t, PaletteTarget::DetailRows(g) if *g == id)
    ));

    let unpin_rows = game::level_rows(
        &game,
        &game::GameFacts {
            pinned: true,
            ..Default::default()
        },
    );
    assert!(
        unpin_rows
            .iter()
            .any(|(_, t)| matches!(t, PaletteTarget::PinGame(g, false) if *g == id))
    );
    assert!(!unpin_rows.iter().any(|(_, t)| matches!(
        t,
        PaletteTarget::ManageMods(_) | PaletteTarget::MoveToPrefix(_)
    )));
}

#[gpui_kit::test]
fn stores_subtabs_and_new_prefix_are_indexed_and_dispatch(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_ui::models;
    use irori_ui::nav::{Route, navigator};

    let _tour_lock = crate::shell::title_bar_tests::lock_tour_test();
    let (backend, _store) = crate::shell::title_bar_tests::start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.deals = true;
        s.news = true;
        s.recomps = true;
        s.mod_store = true;
    });
    cx.update(|cx| {
        irori_ui::hooks::install(crate::stores::hooks(&backend), cx);
        let accounts = models(cx).accounts.clone();
        accounts.update(cx, |a, _| {
            a.users.insert(
                Runner::Gog,
                Some(irori_core::UserInfo {
                    account_id: "1".into(),
                    display_name: "gog-user".into(),
                }),
            );
        });
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1200.), px(800.)),
        ))),
        ..Default::default()
    };
    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| PaletteView::new(Host::Dialog, window, cx))
            })
        })
        .expect("open palette test window");
    cx.run_until_parked();

    let rows = cx
        .update_window(handle, |_, window, cx| command_rows(window, cx))
        .expect("build command rows");

    let expected_tabs: Vec<&str> = [
        (cfg!(feature = "feature-discover"), "deals"),
        (cfg!(feature = "feature-discover"), "deals/wishlist"),
        (cfg!(feature = "feature-discover"), "news"),
        (cfg!(feature = "feature-emulators"), "recomp"),
        (cfg!(feature = "feature-mods"), "mods"),
    ]
    .into_iter()
    .filter_map(|(enabled, tab)| enabled.then_some(tab))
    .collect();

    for tab in expected_tabs {
        let found = rows
            .iter()
            .find(|r| matches!(r.target, PaletteTarget::StoresTab(t) if t == tab))
            .unwrap_or_else(|| panic!("Stores sub-tab {tab:?} must be indexed in palette"));
        assert!(!found.entry.label.starts_with("shell."));
        assert!(found.entry.icon.is_some());
        assert_eq!(found.entry.kind, super::score::EntryKind::Page);
    }

    assert!(
        rows.iter()
            .any(|r| matches!(r.target, PaletteTarget::ImportGogInstallers)),
        "GOG signed-in session must index ImportGogInstallers"
    );
    #[cfg(feature = "feature-wine")]
    if !cfg!(windows) {
        assert!(
            rows.iter()
                .any(|r| matches!(r.target, PaletteTarget::NewWinePrefix)),
            "non-Windows hosts with feature-wine must index NewWinePrefix"
        );
    }

    // Dispatching StoresTab navigates to Route::Stores.
    cx.update_window(handle, |_, window, cx| {
        run_target(PaletteTarget::StoresTab("mods"), window, cx);
    })
    .expect("dispatch StoresTab");
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Stores
    );
}

#[test]
fn viewer_mode_toggle_entry_and_action_filter() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    let (on_entry, on_target) = super::viewer::toggle_entry(false);
    let on_entry = on_entry.finish();
    assert!(matches!(on_target, PaletteTarget::ViewerMode(true)));
    assert_eq!(on_entry.label.as_ref(), "Turn on Viewer mode");
    assert!(on_entry.matches_text("viewer mode"));

    let (off_entry, off_target) = super::viewer::toggle_entry(true);
    let off_entry = off_entry.finish();
    assert!(matches!(off_target, PaletteTarget::ViewerMode(false)));
    assert_eq!(off_entry.label.as_ref(), "Exit Viewer mode");

    let gid = GameId::new(Runner::Gog, "hades");
    for (idx, blocked) in [
        PaletteTarget::Play(gid.clone()),
        PaletteTarget::InstallCopy(gid.clone()),
        PaletteTarget::AddToSteam(gid.clone()),
        PaletteTarget::RemoveFromSteam(gid.clone()),
        PaletteTarget::PlayAsPcGame(gid.clone()),
        #[cfg(feature = "feature-emulators")]
        PaletteTarget::OpenEngine("dolphin".into(), "Dolphin".into()),
        PaletteTarget::OpenLauncher(irori_ui::store_ports::launchers::LauncherKind::BattleNet),
        PaletteTarget::LauncherShortcut(irori_ui::store_ports::launchers::LauncherKind::BattleNet),
        PaletteTarget::LutrisScript,
        PaletteTarget::RemovePicked,
        PaletteTarget::UserAction(gid.clone(), 0),
        PaletteTarget::Troubleshoot(gid.clone()),
        PaletteTarget::ImportGogInstallers,
        PaletteTarget::ManageMods(gid.clone()),
        PaletteTarget::MoveToPrefix(gid.clone()),
        PaletteTarget::BackupPrefix(gid.clone()),
        PaletteTarget::PrefixSnapshots(gid.clone()),
        #[cfg(feature = "feature-wine")]
        PaletteTarget::NewWinePrefix,
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            !super::viewer::allowed_in_viewer_mode(&blocked),
            "blocked target #{idx} should be filtered out in Viewer mode"
        );
    }

    for (idx, allowed) in [
        PaletteTarget::Open(gid.clone()),
        PaletteTarget::OpenGameSettings(gid.clone()),
        PaletteTarget::Route(Route::Library),
        PaletteTarget::StoresTab("deals"),
        PaletteTarget::BrowseMods(gid.clone()),
        PaletteTarget::PinGame(gid.clone(), true),
        PaletteTarget::DetailRows(gid.clone()),
        PaletteTarget::Refresh,
        PaletteTarget::ViewerMode(false),
        PaletteTarget::WorkOffline(true),
        PaletteTarget::Favourite(gid.clone(), true),
        PaletteTarget::EditMetadata(gid.clone()),
        PaletteTarget::EditPlaytime(gid),
        PaletteTarget::ManageCategories,
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            super::viewer::allowed_in_viewer_mode(&allowed),
            "allowed target #{idx} should remain available in Viewer mode"
        );
    }
}

#[gpui_kit::test]
fn palette_recent_games_respect_max_recent_games_and_update_reactively(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

    let _tour_lock = crate::shell::title_bar_tests::lock_tour_test();
    let (backend, store) = crate::shell::title_bar_tests::start(cx);

    let ids: Vec<GameId> = (1..=8)
        .map(|n| {
            crate::shell::title_bar_tests::add_titled_game(
                cx,
                &backend,
                &store,
                &format!("Palette Recent {n}"),
            )
        })
        .collect();
    let keys: Vec<String> = ids.iter().map(GameId::key).collect();
    backend.userdata.update(None, |u| {
        u.hidden.clear();
        u.recent_dismissed.clear();
        u.recent = keys.clone();
    });
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.max_recent_games = 7;
    });
    cx.update(|cx| {
        let user = backend.userdata.snapshot();
        let lib = irori_ui::models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.ui.viewer_mode = false;
            app.max_recent_games = 7;
            cx.notify();
        });
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1200.), px(800.)),
        ))),
        ..Default::default()
    };
    let (_handle, palette_view) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| PaletteView::new(Host::Dialog, window, cx))
            })
        })
        .expect("palette test window opens");
    cx.run_until_parked();

    let recent_count = |cx: &mut gpui_kit::TestAppContext| -> usize {
        cx.read(|cx| {
            palette_view
                .read(cx)
                .shown_groups()
                .iter()
                .find(|g| g.kind == super::score::GroupKind::Recent)
                .map_or(0, |g| g.rows.len())
        })
    };

    assert_eq!(recent_count(cx), 7);

    cx.update(|cx| {
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).max_recent_games = 3;
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(recent_count(cx), 3);

    backend.settings.update_app(|s| s.max_recent_games = 8);
}
