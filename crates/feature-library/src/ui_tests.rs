//! UI integration tests: the real `LibraryView` in a headless window over a
//! real backend with an in-memory store.

use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gpui_kit::{
    AppContext as _, Bounds, Entity, Focusable as _, TestAppContext, WindowBounds, WindowOptions,
    px, size,
};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
use irori_ui::models;

use crate::filter::InstallFilter;
use crate::view::LibraryView;

struct MemoryStore {
    games: Vec<Arc<GameInfo>>,
}

impl MemoryStore {
    fn new() -> Arc<Self> {
        let game = |app: &str, title: &str, installed: bool| {
            // Hades is installed in a folder that does not exist.
            let install = (app == "3").then(|| irori_core::InstalledInfo {
                install_path: "/nonexistent/irori-library-test/hades".into(),
                ..Default::default()
            });
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: app.into(),
                    title: title.into(),
                    is_installed: installed,
                    installable: true,
                    install,
                    game_modes: if app == "3" {
                        vec![irori_core::GameMode::Single, irori_core::GameMode::Coop]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                }
                .finalize(),
            )
        };
        Arc::new(Self {
            games: vec![
                game("1", "Alan Wake", false),
                game("2", "Celeste", true),
                game("3", "Hades", true),
                game("4", "Inside", false),
                game("5", "Outer Wilds", true),
            ],
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MemoryStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "1".into(),
            display_name: "Tester".into(),
        })
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

/// Serialises UI tests that share the process-wide `Paths` root (and global
/// `sessions::stats()` revision) so concurrent writes cannot race.
pub(crate) static UI_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Holds the [`Backend`] together with [`UI_TEST_LOCK`] for the lifetime of a
/// UI test so the shared temp directory stays isolated until the test exits.
pub(crate) struct TestBackend {
    backend: Backend,
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl std::ops::Deref for TestBackend {
    type Target = Backend;

    fn deref(&self) -> &Self::Target {
        &self.backend
    }
}

/// Keep every file the backend writes in a private temporary directory.
pub(crate) fn isolate_paths() -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("irori-library-ui-{}", std::process::id()));
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
    root
}

/// Remove all files and subdirectories inside the isolated `config`, `data`,
/// and `cache` roots without deleting the protected roots themselves (which
/// `fs_guard::remove_dir_all` refuses once `Paths::init` has run).
fn reset_isolated_root(root: &std::path::Path) {
    let paths = Paths::get();
    assert!(
        paths.config.starts_with(root),
        "Paths was initialized outside isolated test root: {}",
        paths.config.display()
    );
    for dir in [&paths.config, &paths.data, &paths.cache] {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => panic!("read isolated test dir {}: {err}", dir.display()),
        };
        for entry in entries {
            let entry = entry.expect("read isolated test entry");
            let path = entry.path();
            if entry
                .file_type()
                .expect("stat isolated test entry")
                .is_dir()
            {
                irori_core_io::fs_guard::remove_dir_all(&path)
                    .expect("clear isolated test subdirectory");
            } else {
                std::fs::remove_file(&path).expect("clear isolated test file");
            }
        }
    }
}

/// Start a backend over `games`, install the UI layer and wait until the
/// library model holds every game in `games`.
fn start_with_games(cx: &mut TestAppContext, games: Vec<Arc<GameInfo>>) -> TestBackend {
    let guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    cx.executor().allow_parking();
    let expected = games.len();
    let store: DynStore = Arc::new(MemoryStore { games });
    let backend = Backend::start_for_tests(move |_, _| vec![store]).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let len = cx.read(|cx| models(cx).library.read(cx).snapshot.len());
        if len == expected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "library never loaded ({len}/{expected} games)"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    TestBackend {
        backend,
        _guard: guard,
    }
}

/// Start a backend over the in-memory store, install the UI layer and wait
/// until the library model holds the store's games.
pub(crate) fn start(cx: &mut TestAppContext) -> TestBackend {
    start_with_games(cx, MemoryStore::new().games.clone())
}

#[gpui_kit::test]
fn keyboard_navigation_filters_and_search(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);

    let titles = |cx: &mut TestAppContext| -> Vec<String> {
        cx.read(|cx| {
            view.read(cx)
                .visible_games()
                .iter()
                .map(|g| g.title.clone())
                .collect()
        })
    };
    assert_eq!(
        titles(cx),
        vec!["Alan Wake", "Celeste", "Hades", "Inside", "Outer Wilds"]
    );

    // Focus the grid and move with the arrow keys: the first key focuses the
    // first game, Right moves along the row, End jumps to the last game.
    cx.update_window(window, |_, window, cx| {
        let grid = view.read(cx).grid_focus_handle();
        grid.focus(window, cx);
    })
    .unwrap();
    draw(cx);
    cx.simulate_keystrokes(window, "down right");
    draw(cx);
    let focused = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).focused_game().cloned());
    assert_eq!(focused(cx), Some(GameId::new(Runner::Gog, "2")));
    cx.simulate_keystrokes(window, "end");
    assert_eq!(focused(cx), Some(GameId::new(Runner::Gog, "5")));

    // Search starts collapsed as an icon trigger until opened.
    assert!(
        !cx.read(|cx| view.read(cx).search_open),
        "library search starts collapsed"
    );

    // Typing a letter in the grid expands and focuses the search field.
    cx.simulate_keystrokes(window, "c");
    draw(cx);
    assert!(
        cx.read(|cx| view.read(cx).search_open),
        "typing expands the collapsible search field"
    );
    let search_focused = cx
        .update_window(window, |_, window, cx| {
            view.read(cx).search_focus_handle(cx).is_focused(window)
        })
        .unwrap();
    assert!(search_focused, "typing moves to the search field");
    cx.simulate_input(window, "eleste");
    draw(cx);
    assert_eq!(titles(cx), vec!["Celeste"]);
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert_eq!(titles(cx).len(), 5);
    // Second Escape while empty collapses the search field and returns focus to grid.
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert!(
        !cx.read(|cx| view.read(cx).search_open),
        "second Escape collapses an empty search field"
    );
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);

    // "/" moves focus to the search field; typing filters instantly.
    cx.simulate_keystrokes(window, "/");
    draw(cx);
    let search_focused = cx
        .update_window(window, |_, window, cx| {
            view.read(cx).search_focus_handle(cx).is_focused(window)
        })
        .unwrap();
    assert!(search_focused, "search field has focus after /");
    cx.simulate_input(window, "hades");
    draw(cx);
    assert_eq!(titles(cx), vec!["Hades"]);

    // Escape clears the search; filters still apply and are counted.
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert_eq!(titles(cx).len(), 5);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.install = InstallFilter::Installed, cx)
        })
    });
    draw(cx);
    assert_eq!(titles(cx), vec!["Celeste", "Hades", "Outer Wilds"]);
    assert_eq!(cx.read(|cx| view.read(cx).filter(cx).active_count()), 1);

    // Hiding games with missing files drops Hades once the background
    // availability check finished.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.hide_unavailable = true, cx)
        })
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while titles(cx).len() != 2 {
        assert!(Instant::now() < deadline, "availability never resolved");
        std::thread::sleep(Duration::from_millis(10));
        draw(cx);
    }
    assert_eq!(titles(cx), vec!["Celeste", "Outer Wilds"]);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.hide_unavailable = false, cx)
        })
    });
    draw(cx);

    // Enter in the search field moves into the results.
    cx.simulate_keystrokes(window, "ctrl-f");
    cx.simulate_input(window, "wilds");
    cx.simulate_keystrokes(window, "enter");
    draw(cx);
    assert_eq!(focused(cx), Some(GameId::new(Runner::Gog, "5")));
    let grid_focused = cx
        .update_window(window, |_, window, cx| {
            view.read(cx).grid_focus_handle().is_focused(window)
        })
        .unwrap();
    assert!(grid_focused);

    // The view's root is focusable for the shell.
    let _ = cx.read(|cx| view.read(cx).focus_handle(cx));
}

/// A controller's directions are these arrow keys: at the grid's edges they
/// must be left unhandled, so the controller moves on to the controls
/// around the grid instead of getting stuck in it.
#[gpui_kit::test]
fn arrows_at_the_grid_edges_are_left_to_the_window(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);
    let press = |cx: &mut TestAppContext, key: &str| -> bool {
        let handled = cx
            .update_window(window, |_, window, cx| {
                window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx)
            })
            .unwrap();
        draw(cx);
        handled
    };
    let focused = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).focused_game().cloned());
    let first = GameId::new(Runner::Gog, "1");
    let last = GameId::new(Runner::Gog, "5");

    assert!(press(cx, "down"), "the first key focuses the first game");
    assert_eq!(focused(cx), Some(first.clone()));
    assert!(!press(cx, "left"), "nothing left of the first game");
    assert!(!press(cx, "up"), "nothing above the first row");
    assert!(!press(cx, "pageup"));
    assert_eq!(focused(cx), Some(first));
    assert!(press(cx, "end"));
    assert_eq!(focused(cx), Some(last.clone()));
    assert!(!press(cx, "right"), "nothing right of the last game");
    assert!(!press(cx, "down"), "nothing below the last row");
    assert_eq!(focused(cx), Some(last));
    assert!(press(cx, "left"), "inside the grid the keys still move");
    assert_eq!(focused(cx), Some(GameId::new(Runner::Gog, "4")));
}

#[gpui_kit::test]
fn picking_games_for_bulk_actions(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    let state = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).selection_state());
    let game = |app: &str| GameId::new(Runner::Gog, app);
    let ctrl = gpui_kit::Modifiers {
        control: !cfg!(target_os = "macos"),
        platform: cfg!(target_os = "macos"),
        ..Default::default()
    };
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    };
    let click = |cx: &mut TestAppContext, app: &str, m: gpui_kit::Modifiers| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.click_for_test(&game(app), m, 1, window, cx))
        })
        .unwrap();
    };

    // Ctrl-click starts selection mode; Shift-click picks the range.
    click(cx, "2", ctrl);
    click(cx, "4", shift);
    draw(cx);
    assert_eq!(
        state(cx),
        (
            vec!["Celeste".into(), "Hades".into(), "Inside".into()],
            true
        )
    );
    // In selection mode a plain click toggles instead of opening the game.
    click(cx, "3", Default::default());
    assert_eq!(state(cx).0, ["Celeste", "Inside"]);

    // Keyboard (focus follows the last click): Home moves to the first game,
    // Space picks it, Ctrl+A picks all, Escape ends.
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);
    cx.simulate_keystrokes(window, "home space");
    draw(cx);
    assert_eq!(state(cx).0, ["Alan Wake", "Celeste", "Inside"]);
    cx.simulate_keystrokes(window, "ctrl-a");
    draw(cx);
    // Every game shown: tests share one state folder, so another test's
    // added game may be among them.
    let shown = cx.read(|cx| view.read(cx).visible_games().len());
    assert!(shown >= 5);
    assert_eq!(state(cx).0.len(), shown);
    // The bar folds Steam shortcuts into the More menu; opening it offers to
    // take the picked games out of Steam too.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let more = vcx
            .debug_bounds("bulk-more")
            .expect("bulk More menu button is rendered");
        vcx.simulate_click(more.center(), gpui_kit::Modifiers::none());
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("bulk-steam-remove").is_some());
        // Dismiss the popup menu before continuing keyboard/filter checks.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
    }
    // Redrawing with everything picked doesn't work out the bar again,
    // unless one of its inputs changed meanwhile: the library or the shown
    // list (another test's game arriving in the state folder they share,
    // a filter's data arriving in the background) or a game's status.
    let seen = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let model = models(cx).library.read(cx);
            let shown = view.read(cx).visible_games();
            let statuses = models(cx).statuses.read(cx).all().count();
            (
                model.snapshot.revision,
                Arc::as_ptr(&model.user) as usize,
                Arc::as_ptr(&shown) as *const () as usize,
                statuses,
            )
        })
    };
    let (computes, before) = (cx.read(|cx| view.read(cx).bulk_computes()), seen(cx));
    draw(cx);
    draw(cx);
    if seen(cx) == before {
        assert_eq!(cx.read(|cx| view.read(cx).bulk_computes()), computes);
    }

    // A filter hiding picked games drops them from the selection.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.install = InstallFilter::Installed, cx)
        })
    });
    draw(cx);
    // Of this test's own games (another test's may be installed too).
    let ours = ["Alan Wake", "Celeste", "Hades", "Inside", "Outer Wilds"];
    let picked: Vec<String> = state(cx)
        .0
        .into_iter()
        .filter(|t| ours.contains(&t.as_str()))
        .collect();
    assert_eq!(picked, ["Celeste", "Hades", "Outer Wilds"]);

    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert_eq!(state(cx), (Vec::new(), false));
}

#[gpui_kit::test]
fn grid_drawer_focus_view_and_switching(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1600.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    let game = |app: &str| GameId::new(Runner::Gog, app);
    let focused = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).focused_game().cloned());
    let state = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| view.read(cx).view_state(window))
            .unwrap()
    };
    let click = |cx: &mut TestAppContext, app: &str, count: usize| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.click_for_test(&game(app), Default::default(), count, window, cx)
            })
        })
        .unwrap();
        draw(cx);
    };
    let route = |cx: &mut TestAppContext| {
        cx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone())
    };

    // Grid: a click selects the game and opens the drawer within its limits.
    assert_eq!(state(cx).0, LibraryLayout::Grid);
    let before = route(cx);
    click(cx, "2", 1);
    let (layout, open, width) = state(cx);
    assert_eq!((layout, open), (LibraryLayout::Grid, true));
    assert!(
        (crate::layouts::DRAWER_MIN_REM..=crate::layouts::DRAWER_MAX_REM).contains(&width),
        "{width}"
    );
    assert_eq!(focused(cx), Some(game("2")));
    assert_eq!(route(cx), before, "a single click stays in the library");

    // Arrow keys move the selection, and the drawer with it; Escape closes it.
    cx.simulate_keystrokes(window, "right");
    draw(cx);
    assert_eq!(focused(cx), Some(game("3")));
    assert!(state(cx).1);
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert!(!state(cx).1);
    // I opens the drawer from the keyboard, and closes it again.
    cx.simulate_keystrokes(window, "i");
    draw(cx);
    assert!(state(cx).1);
    cx.simulate_keystrokes(window, "i");
    draw(cx);
    assert!(!state(cx).1);

    // With details on click off, a click only selects; I still opens the
    // drawer, which then follows the clicks.
    cx.update(|cx| view.update(cx, |v, cx| v.set_open_details_for_test(false, cx)));
    click(cx, "1", 1);
    assert_eq!(focused(cx), Some(game("1")));
    assert!(!state(cx).1);
    cx.simulate_keystrokes(window, "i");
    draw(cx);
    click(cx, "3", 1);
    assert!(state(cx).1);
    assert_eq!(focused(cx), Some(game("3")));
    cx.update(|cx| view.update(cx, |v, cx| v.set_open_details_for_test(true, cx)));
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert!(!state(cx).1);

    // Focus keeps the selected game and shows it beside the covers; the
    // arrow keys step through the column.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    draw(cx);
    assert_eq!(state(cx).0, LibraryLayout::Focus);
    assert_eq!(focused(cx), Some(game("3")));
    cx.simulate_keystrokes(window, "right");
    draw(cx);
    assert_eq!(focused(cx), Some(game("4")));
    click(cx, "1", 1);
    assert_eq!(focused(cx), Some(game("1")));

    // A search hiding the selected game moves Focus to a shown one; the page
    // is never left empty.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.query = "wilds".into(), cx)
        })
    });
    draw(cx);
    assert_eq!(focused(cx), Some(game("5")));
    cx.update(|cx| view.update(cx, |v, cx| v.update_filter(|f| f.query.clear(), cx)));
    draw(cx);
    assert_eq!(focused(cx), Some(game("5")));

    // Alt+1 goes back to the grid with the game still selected; the drawer
    // stays closed until a click.
    cx.simulate_keystrokes(window, "alt-1");
    draw(cx);
    assert_eq!(state(cx).0, LibraryLayout::Grid);
    assert_eq!(focused(cx), Some(game("5")));
    assert!(!state(cx).1);

    // A double click opens the game's page.
    click(cx, "2", 2);
    assert_eq!(route(cx), irori_ui::Route::Game(game("2")));
}

/// An added-games or ROM store whose removal of `fails` is refused, and
/// which records every removal with whether its files were to go.
struct RemovableStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
    fails: &'static str,
    removed: parking_lot::Mutex<Vec<(String, bool)>>,
}

impl RemovableStore {
    fn new(runner: Runner, apps: &[&str], fails: &'static str) -> Arc<Self> {
        let games = apps
            .iter()
            .map(|app| {
                Arc::new(
                    GameInfo {
                        runner: Some(runner.clone()),
                        app_name: (*app).into(),
                        title: (*app).into(),
                        is_installed: true,
                        ..Default::default()
                    }
                    .finalize(),
                )
            })
            .collect();
        Arc::new(Self {
            runner,
            games,
            fails,
            removed: Default::default(),
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for RemovableStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("no accounts")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not installable")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        if app_name == self.fails {
            bail!("{app_name} is in use");
        }
        self.removed
            .lock()
            .push((app_name.to_string(), args.delete_files));
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not installable")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not installable")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not playable")
    }
}

#[gpui_kit::test]
fn focus_divider_sits_between_grid_and_details_and_resizes_columns(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    settle(cx);

    let (grid, handle, page) = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        (
            vcx.debug_bounds("library-grid-column")
                .expect("grid column bounds"),
            vcx.debug_bounds("library-focus-handle")
                .expect("focus handle bounds"),
            vcx.debug_bounds("library-focus-page")
                .expect("focus page bounds"),
        )
    };
    assert!(
        handle.size.width >= px(7.5),
        "Focus divider should have an 8px grab target, got {:?}",
        handle.size.width
    );
    assert!(
        handle.left() >= grid.right() - px(1.) && handle.right() <= page.left() + px(1.),
        "Focus divider {handle:?} must sit between grid {grid:?} and page {page:?} without overlapping either"
    );
}

#[test]
fn removing_several_games_reports_the_ones_that_failed() {
    use crate::view::remove::{plan_removal, remove_games};
    let _guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    let added = RemovableStore::new(Runner::Sideload, &["notes", "tool"], "");
    let roms = RemovableStore::new(Runner::Emulation, &["zelda", "mario"], "mario");
    let stores: Vec<DynStore> = vec![MemoryStore::new(), added.clone(), roms.clone()];
    let b = Backend::start_for_tests(move |_, _| stores).expect("backend starts");
    let picked: Vec<Arc<GameInfo>> = [
        b.game(&GameId::new(Runner::Gog, "2")),
        b.game(&GameId::new(Runner::Sideload, "notes")),
        b.game(&GameId::new(Runner::Emulation, "zelda")),
        b.game(&GameId::new(Runner::Emulation, "mario")),
        b.game(&GameId::new(Runner::Sideload, "tool")),
    ]
    .into_iter()
    .map(|g| g.expect("the game is known"))
    .collect();
    let plan = plan_removal(&picked, |_| false);
    assert_eq!((plan.remove.len(), plan.stores), (4, 1));

    let outcome = b
        .runtime()
        .block_on(remove_games(&b, plan.remove.clone(), true));
    assert_eq!(outcome.removed, 3);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].0, "mario");
    assert!(
        outcome.failed[0].1.contains("in use"),
        "{:?}",
        outcome.failed
    );
    // Added games' files go only because the box was ticked; ROMs never.
    assert_eq!(
        *added.removed.lock(),
        [("notes".to_string(), true), ("tool".to_string(), true)]
    );
    assert_eq!(*roms.removed.lock(), [("zelda".to_string(), false)]);

    let kept = b
        .runtime()
        .block_on(remove_games(&b, vec![picked[1].clone()], false));
    assert_eq!(kept.removed, 1);
    assert_eq!(
        added.removed.lock().last(),
        Some(&("notes".to_string(), false))
    );
}

#[gpui_kit::test]
fn the_list_opens_at_its_top_and_its_scrollbar_knows_every_row(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(820.), px(380.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        for _ in 0..2 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let scroll = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).scroll_state());
    draw(cx);
    // Scrolled down the grid with nothing selected…
    cx.update(|cx| view.update(cx, |v, cx| v.scroll_for_test(px(100.), cx)));
    draw(cx);
    assert!(scroll(cx).0 > px(0.), "the grid scrolled: {:?}", scroll(cx));
    cx.update(|cx| view.update(cx, |v, cx| v.clear_focus_for_test(cx)));
    draw(cx);
    // …the list opens at its top, and its scrollbar spans every row.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));
    draw(cx);
    let (offset, content, items, viewport) = scroll(cx);
    assert!(
        items > viewport,
        "the list scrolls: {items:?} in {viewport:?}"
    );
    assert_eq!(offset, px(0.), "the list opens at its top");
    assert!(
        (content - items).abs() < px(1.),
        "the scrollbar knows {content:?} of {items:?}"
    );
}

#[gpui_kit::test]
fn a_mode_chosen_before_the_library_opens_filters_it(cx: &mut TestAppContext) {
    use irori_core::GameMode;
    start(cx);
    // A game page opened first (from a link): no library view exists yet.
    assert!(cx.read(crate::filters_panel::active_filters).is_none());
    cx.update(|cx| crate::show_game_mode(GameMode::Coop, cx));
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let modes = cx.read(|cx| {
        let model = crate::filters_panel::active_filters(cx).expect("the view's filters");
        model.read(cx).filter().modes.clone()
    });
    assert_eq!(modes, [GameMode::Coop].into());
    let shown: Vec<String> = cx.read(|cx| {
        view.read(cx)
            .visible_games()
            .iter()
            .map(|g| g.title.clone())
            .collect()
    });
    assert_eq!(shown, ["Hades"]);

    // With the view open, the chip changes it at once.
    cx.update(|cx| crate::show_game_mode(GameMode::Single, cx));
    let modes = cx.read(|cx| {
        crate::filters_panel::active_filters(cx)
            .expect("the view's filters")
            .read(cx)
            .filter()
            .modes
            .clone()
    });
    assert_eq!(modes, [GameMode::Single].into());

    // A tag chip gives the filters way to that tag alone.
    cx.update(|cx| crate::show_tag("Roguelike".into(), cx));
    let (tags, modes) = cx.read(|cx| {
        let filters = crate::filters_panel::active_filters(cx).expect("the view's filters");
        let filter = filters.read(cx).filter();
        (filter.tags.clone(), filter.modes.clone())
    });
    assert_eq!(tags, ["Roguelike".to_string()].into());
    assert!(modes.is_empty());
}

#[gpui_kit::test]
fn grouping_by_play_status(cx: &mut TestAppContext) {
    use irori_services::{EffectiveStatus, PlayStatus};
    let backend = start(cx);
    let game = |app: &str| GameId::new(Runner::Gog, app);
    for (app, status) in [
        ("3", PlayStatus::Playing),
        ("4", PlayStatus::Playing),
        ("2", PlayStatus::Beaten),
    ] {
        backend.userdata.set_play_status(&game(app), Some(status));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.read(|cx| models(cx).library.read(cx).user.play_status.len()) < 3 {
        assert!(Instant::now() < deadline, "play statuses never arrived");
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let titles = |cx: &mut TestAppContext| -> Vec<String> {
        cx.read(|cx| {
            view.read(cx)
                .visible_games()
                .iter()
                .map(|g| g.title.clone())
                .collect()
        })
    };
    draw(cx);
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);

    // Ctrl+G groups: playing games first, untouched ones, then beaten.
    cx.simulate_keystrokes(window, "ctrl-g");
    draw(cx);
    assert_eq!(cx.read(crate::groups_by_status), Some(true));
    assert_eq!(
        titles(cx),
        ["Hades", "Inside", "Alan Wake", "Outer Wilds", "Celeste"]
    );
    let sections = cx.read(|cx| view.read(cx).status_groups());
    assert_eq!(
        sections,
        [
            EffectiveStatus::Playing,
            EffectiveStatus::NotPlayed,
            EffectiveStatus::Beaten
        ]
    );

    // Down moves section to section, keeping the column where it can.
    let focused = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).focused_game().cloned());
    cx.simulate_keystrokes(window, "down down");
    assert_eq!(focused(cx), Some(game("1")));
    cx.simulate_keystrokes(window, "right down");
    assert_eq!(focused(cx), Some(game("2")));
    cx.simulate_keystrokes(window, "up");
    assert_eq!(focused(cx), Some(game("1")));

    // A status change moves the game to a section of its own.
    backend
        .userdata
        .set_play_status(&game("1"), Some(PlayStatus::OnHold));
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.read(|cx| view.read(cx).status_groups()).len() != 4 {
        assert!(Instant::now() < deadline, "regrouping never happened");
        std::thread::sleep(Duration::from_millis(10));
        draw(cx);
    }
    assert_eq!(
        cx.read(|cx| view.read(cx).status_groups())[1],
        EffectiveStatus::OnHold
    );

    // Ctrl+G again returns to one A–Z list.
    cx.simulate_keystrokes(window, "ctrl-g");
    draw(cx);
    assert_eq!(
        titles(cx),
        ["Alan Wake", "Celeste", "Hades", "Inside", "Outer Wilds"]
    );
    assert!(cx.read(|cx| view.read(cx).status_groups()).is_empty());
}

#[gpui_kit::test]
fn view_tabs_apply_presets_and_follow_quick_controls_setting(cx: &mut TestAppContext) {
    use crate::chips::PresetChip;
    use crate::filter::InstallFilter;

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Preset counts match the in-memory store (5 games, 3 installed, 0 favourites).
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.view_tabs_shown());
        let counts = v.chip_counts();
        assert_eq!(counts.preset(PresetChip::All), Some(5));
        assert_eq!(counts.preset(PresetChip::Installed), Some(3));
        assert_eq!(counts.preset(PresetChip::Favourites), Some(0));
        assert_eq!(counts.preset(PresetChip::RecentlyAdded), None);
    });

    // Clicking the Installed tab narrows the filter and visible games.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let bounds = vcx
            .debug_bounds("chip-installed")
            .expect("Installed tab is rendered");
        vcx.simulate_click(bounds.center(), Default::default());
    }
    settle(cx);
    cx.read(|cx| {
        assert_eq!(view.read(cx).filter(cx).install, InstallFilter::Installed);
        assert_eq!(view.read(cx).visible_games().len(), 3);
    });

    // Clicking the All tab restores all games.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let bounds = vcx.debug_bounds("chip-all").expect("All tab is rendered");
        vcx.simulate_click(bounds.center(), Default::default());
    }
    settle(cx);
    cx.read(|cx| {
        assert_eq!(view.read(cx).filter(cx).install, InstallFilter::Any);
        assert_eq!(view.read(cx).visible_games().len(), 5);
    });

    // Turning `libraryQuickControls` off hides the view tabs strip.
    let mut off = false;
    for _ in 0..50 {
        cx.update(|cx| view.update(cx, |v, cx| v.set_quick_controls_for_test(false, cx)));
        settle(cx);
        if !cx.read(|cx| view.read(cx).view_tabs_shown()) {
            off = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(off, "the setting turns the view tabs off");
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("chip-all").is_none(),
            "tabs disappear when quick controls are off"
        );
    }
}

#[gpui_kit::test]
fn smart_categories_filter_the_library_and_reopen_as_saved(cx: &mut TestAppContext) {
    use irori_services::{CategoryRef, Match, Rule, SmartCategory};

    let backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let titles = |cx: &mut TestAppContext| -> Vec<String> {
        cx.read(|cx| {
            view.read(cx)
                .visible_games()
                .iter()
                .map(|g| g.title.clone())
                .collect()
        })
    };
    let wait_for = |cx: &mut TestAppContext, done: &dyn Fn(&mut TestAppContext) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(cx) {
            assert!(Instant::now() < deadline, "the library never caught up");
            std::thread::sleep(Duration::from_millis(10));
            draw(cx);
        }
    };
    draw(cx);

    // "Any" with no rules and a "Leave out" row: every game but Hades.
    let rest = SmartCategory::new(
        "Not Hades",
        Match::Any,
        Vec::new(),
        vec![Rule::Query {
            query: "hades".into(),
        }],
    );
    let id = backend.userdata.save_smart_category(None, rest.clone());
    let smart = CategoryRef::Smart(id.clone());
    wait_for(cx, &|cx| {
        cx.read(|cx| models(cx).library.read(cx).categories.count(&smart) == 4)
    });
    cx.update(|cx| view.update(cx, |v, cx| v.update_filter(|f| f.toggle(&smart), cx)));
    draw(cx);
    assert_eq!(
        titles(cx),
        vec!["Alan Wake", "Celeste", "Inside", "Outer Wilds"]
    );

    // The editor shows it as it was saved: "any", the row left out.
    let editor = cx
        .update_window(window, |_, window, cx| {
            cx.new(|cx| {
                crate::dialogs::smart::SmartEditor::new(Some(id.clone()), rest.clone(), window, cx)
            })
        })
        .unwrap();
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert_eq!(editor.matching(), &Match::Any);
        assert_eq!(editor.draft(cx), rest);
    });

    // Deleted, it leaves the filter: every game again.
    backend.userdata.delete_smart_category(&id);
    wait_for(cx, &|cx| titles(cx).len() == 5);
    assert!(cx.read(|cx| view.read(cx).filter(cx).smart_categories.is_empty()));
}

#[gpui_kit::test]
fn the_filters_popover_finds_a_value_by_name(cx: &mut TestAppContext) {
    use crate::filters_panel::{FilterModel, FiltersPanel};

    let _backend = start(cx);
    let model = cx.update(|cx| cx.new(|_| FilterModel::new(crate::filter::ViewFilter::default())));
    let (window, panel) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(800.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|cx| FiltersPanel::new(model.clone(), cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    // Nothing searched: the sections, and no values worked out.
    assert_eq!(cx.read(|cx| panel.read(cx).found_values(cx)), None);

    // The play status is found by name, with its count. Tests share one
    // state folder, so another test may have given some games a status.
    cx.update_window(window, |_, window, cx| {
        panel.update(cx, |p, cx| p.search_for("not pla", window, cx))
    })
    .unwrap();
    draw(cx);
    let found = cx
        .read(|cx| panel.read(cx).found_values(cx))
        .expect("searched");
    assert!(
        found.len() == 1 && found.iter().all(|(_, count)| *count > 0),
        "{found:?}"
    );
}

#[gpui_kit::test]
fn picking_a_range_with_the_keyboard(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.show_layout_for_test(irori_settings_schema::settings::LibraryLayout::List, cx)
        })
    });
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);
    let state = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).selection_state());

    // Shift+Down from the first game picks it and the ones stepped onto.
    cx.simulate_keystrokes(window, "home shift-down shift-down");
    draw(cx);
    assert_eq!(
        state(cx),
        (
            vec!["Alan Wake".into(), "Celeste".into(), "Hades".into()],
            true
        )
    );
    // Stepping back unpicks what the range leaves.
    cx.simulate_keystrokes(window, "shift-up");
    draw(cx);
    assert_eq!(state(cx).0, ["Alan Wake", "Celeste"]);
    // A plain move ends the range; Shift+Space ticks one game alone.
    cx.simulate_keystrokes(window, "down down down shift-space");
    draw(cx);
    assert_eq!(state(cx).0, ["Alan Wake", "Celeste", "Outer Wilds"]);
    // Shift+End picks from there to the last game.
    cx.simulate_keystrokes(window, "up shift-end");
    draw(cx);
    assert_eq!(
        state(cx).0,
        ["Alan Wake", "Celeste", "Inside", "Outer Wilds"]
    );
}

#[gpui_kit::test]
fn the_view_follows_the_window_width_when_asked(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1600.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let layout = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| view.read(cx).view_state(window).0)
            .unwrap()
    };
    let resize = |cx: &mut TestAppContext, width: f32| {
        cx.simulate_window_resize(window, size(px(width), px(800.)));
        settle(cx);
    };
    settle(cx);
    assert_eq!(layout(cx), LibraryLayout::Grid, "off: nothing switches");
    cx.update(|cx| view.update(cx, |v, cx| v.set_auto_layout_for_test(true, cx)));
    settle(cx);
    assert_eq!(layout(cx), LibraryLayout::Focus, "wide: Focus");
    resize(cx, 700.);
    assert_eq!(layout(cx), LibraryLayout::Grid, "narrow: the grid");
    // A view picked by hand holds while the window stays on its side.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    resize(cx, 720.);
    assert_eq!(layout(cx), LibraryLayout::Focus);
    resize(cx, 1600.);
    assert_eq!(layout(cx), LibraryLayout::Focus);
    cx.update(|cx| view.update(cx, |v, cx| v.set_auto_layout_for_test(false, cx)));
}

#[gpui_kit::test]
fn continue_playing_caps_at_five_and_scales_without_clipping(cx: &mut TestAppContext) {
    use irori_settings_schema::LibraryTopSection;

    let games: Vec<Arc<GameInfo>> = (1..=8)
        .map(|i| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: i.to_string(),
                    title: format!("Recent Game {i}"),
                    is_installed: true,
                    installable: true,
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let _backend = start_with_games(cx, games);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.library_top_section = LibraryTopSection::RecentlyPlayed;
            app.max_recent_games = 8;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            let mut u = (*l.user).clone();
            u.recent = (1..=8)
                .map(|i| GameId::new(Runner::Gog, i.to_string()).key())
                .collect();
            l.user = Arc::new(u);
            cx.notify();
        });
    });

    let open_and_measure = |width_px: f32, expected_count: usize, cx: &mut TestAppContext| {
        let (window, _view) = cx
            .update(|cx| {
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            Default::default(),
                            size(px(width_px), px(900.)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
                )
            })
            .expect("window opens");

        for _ in 0..2 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }

        const SELECTORS: [&str; 8] = [
            "top-card:gog:1",
            "top-card:gog:2",
            "top-card:gog:3",
            "top-card:gog:4",
            "top-card:gog:5",
            "top-card:gog:6",
            "top-card:gog:7",
            "top-card:gog:8",
        ];
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let mut bounds = Vec::new();
        for (ix, &sel) in SELECTORS.iter().enumerate() {
            let b = vcx.debug_bounds(sel);
            if ix < expected_count {
                bounds.push(
                    b.unwrap_or_else(|| panic!("expected {sel} to render at width {width_px}px")),
                );
            } else {
                assert!(
                    b.is_none(),
                    "did not expect {sel} to render at width {width_px}px (cap {expected_count})"
                );
            }
        }
        let last = bounds.last().expect("at least one card");
        assert!(
            last.right() <= px(width_px),
            "last card clipped past right edge at {width_px}px: {last:?}"
        );
        assert!(
            bounds[0].size.width > bounds[1].size.width,
            "first card should stay featured at {width_px}px: {:?}",
            bounds.iter().map(|b| b.size.width).collect::<Vec<_>>()
        );
    };

    // Ultrawide: caps at 4 cards and fills the row cleanly without clipping.
    open_and_measure(3200.0, 4, cx);
    // Medium laptop width: keeps 4 cards cleanly.
    open_and_measure(1080.0, 4, cx);
    // Narrow split-screen width: steps down to 3 cards cleanly.
    open_and_measure(760.0, 3, cx);
}

#[gpui_kit::test]
fn the_filters_popover_opens_below_trigger_and_closes_on_list_scroll(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    use irori_settings_schema::LibraryTopSection;

    let _backend = start(cx);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).library_top_section = LibraryTopSection::RecentlyPlayed;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            let mut u = (*l.user).clone();
            let key = GameId::new(Runner::Gog, "2").key();
            if !u.recent.contains(&key) {
                u.recent.insert(0, key);
            }
            l.user = Arc::new(u);
            cx.notify();
        });
    });

    let win_h = px(1032.);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1920.), win_h),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    draw(cx);

    let trigger = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-filters-trigger")
            .expect("filters trigger is rendered")
    };
    assert!(
        trigger.bottom() > px(250.),
        "expected Continue playing row to push toolbar down, got trigger={trigger:?}"
    );

    // Click the Filters button and check its placement on the very first draw.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(trigger.center(), Default::default());
    }
    draw(cx);
    let first = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-filters-panel")
            .expect("filters popover opened")
    };
    assert!(
        first.top() >= trigger.bottom(),
        "popover overlapped trigger/Continue playing on first frame: trigger={trigger:?} panel={first:?}"
    );
    assert!(
        first.bottom() <= win_h,
        "popover extended past bottom of 1080p window: panel={first:?}"
    );

    // Redrawing must not jump or resize the popover (no feedback loop).
    draw(cx);
    let second = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-filters-panel")
            .expect("filters popover stayed open")
    };
    assert!(
        (second.top() - first.top()).abs() <= px(0.5)
            && (second.size.height - first.size.height).abs() <= px(0.5),
        "popover jumped between frames: first={first:?} second={second:?}"
    );

    // Scrolling inside the Filters popover must keep it open.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: second.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-filters-panel").is_some(),
            "scrolling inside the popover closed it"
        );
    }

    // Scrolling the library list outside the popover must dismiss it cleanly.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: point(px(1500.), px(700.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-filters-panel").is_none(),
            "scrolling the library list left the popover open"
        );
    }
    let _ = view;
}

#[gpui_kit::test]
fn slim_toolbar_look_popover_and_background_fits_unclipped(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Clicking Look opens the layout-aware popover tailored to Grid, and the
    // entire Grid Look body—including Background—fits unclipped inside 1400×900.
    let look_trigger = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let b = vcx
            .debug_bounds("library-look-trigger")
            .expect("Look trigger is rendered");
        vcx.simulate_click(b.center(), Default::default());
        b
    };
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let panel = vcx
            .debug_bounds("library-look-panel")
            .expect("Look panel rendered");
        assert!(vcx.debug_bounds("look-section-tile-size").is_some());
        assert!(vcx.debug_bounds("look-section-focus-size").is_none());
        assert!(vcx.debug_bounds("look-section-columns").is_none());
        assert!(
            panel.bottom() <= px(900.),
            "Grid Look popover must fit within 1400×900 window: panel={panel:?}"
        );
        let backdrop_tab = vcx
            .debug_bounds("look-tab-backdrop")
            .expect("Backdrop tab rendered in Grid Look");
        vcx.simulate_click(backdrop_tab.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let panel = vcx
            .debug_bounds("library-look-panel")
            .expect("Look panel rendered");
        let body = vcx
            .debug_bounds("library-look-body")
            .expect("Look body rendered");
        let bg = vcx
            .debug_bounds("look-section-background")
            .expect("Background section rendered on Backdrop tab");
        assert!(
            bg.bottom() <= body.bottom() + px(1.),
            "Background section must not clip past Look body: bg={bg:?} body={body:?}"
        );
        assert!(
            panel.bottom() <= px(900.),
            "Backdrop tab must fit within 1400×900 window: panel={panel:?}"
        );
        let layout_tab = vcx
            .debug_bounds("look-tab-layout")
            .expect("Layout tab rendered");
        vcx.simulate_click(layout_tab.center(), Default::default());
    }
    settle(cx);

    // Switching to Focus adapts the Look popover to Focus controls.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-section-focus-size").is_some());
        assert!(vcx.debug_bounds("look-section-focus-columns").is_some());
        assert!(vcx.debug_bounds("look-section-tile-size").is_none());
        assert!(vcx.debug_bounds("look-section-columns").is_none());
    }

    // Switching to List adapts the Look popover to List columns.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-section-columns").is_some());
        assert!(vcx.debug_bounds("look-section-tile-size").is_none());
        assert!(vcx.debug_bounds("look-section-focus-size").is_none());
    }

    // Close Look popover and return to Grid.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(look_trigger.center(), Default::default());
    }
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Grid, cx)));
    settle(cx);
}

#[gpui_kit::test]
fn look_backdrop_info_panel_segmented_control_toggles_pref_and_hides_in_list(
    cx: &mut TestAppContext,
) {
    use irori_settings_schema::settings::LibraryLayout;

    let backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..4 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    assert!(!backend.settings.app().ui.library_info_panel_solid);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-look-trigger")
            .expect("Look trigger rendered");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let backdrop_tab = vcx
            .debug_bounds("look-tab-backdrop")
            .expect("Backdrop tab rendered");
        vcx.simulate_click(backdrop_tab.center(), Default::default());
    }
    settle(cx);

    // Grid shows the Info panel segmented control and persists Solid on click.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let panel = vcx
            .debug_bounds("library-look-panel")
            .expect("Look panel rendered");
        assert!(
            panel.bottom() <= px(900.),
            "Backdrop tab with Info panel control must fit within 1400x900: panel={panel:?}"
        );
        assert!(vcx.debug_bounds("look-section-info-panel").is_some());
        assert!(vcx.debug_bounds("look-info-panel-translucent").is_some());
        let solid = vcx
            .debug_bounds("look-info-panel-solid")
            .expect("Solid segment rendered in Grid Backdrop tab");
        vcx.simulate_click(solid.center(), Default::default());
    }
    settle(cx);
    assert!(
        backend.settings.app().ui.library_info_panel_solid,
        "clicking Solid persists library_info_panel_solid = true"
    );

    // Focus also shows the Info panel control and switches back to Translucent.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-section-info-panel").is_some());
        let translucent = vcx
            .debug_bounds("look-info-panel-translucent")
            .expect("Translucent segment rendered in Focus Backdrop tab");
        vcx.simulate_click(translucent.center(), Default::default());
    }
    settle(cx);
    assert!(
        !backend.settings.app().ui.library_info_panel_solid,
        "clicking Translucent persists library_info_panel_solid = false"
    );

    // List has no side info panel, so the section stays hidden there.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("look-section-info-panel").is_none(),
            "List layout hides Info panel surface control"
        );
    }
}

#[gpui_kit::test]
fn saved_views_stay_in_palette_and_tabs_auto_save_visualization_per_tab(cx: &mut TestAppContext) {
    use crate::filter::Grouping;
    use crate::views::TabKey;
    use irori_services::{LibrarySort, Match, Rule, SmartCategory};
    use irori_settings_schema::settings::{CoverShape, LibraryLayout, ListRowSize};

    let backend = start(cx);
    let col_id = backend.userdata.save_smart_category(
        Some("s-souls"),
        SmartCategory::new(
            "Souls-like",
            Match::Any,
            vec![Rule::Tags {
                tags: vec!["Souls-like".into()],
            }],
            vec![],
        ),
    );
    assert_eq!(col_id, "s-souls");
    cx.run_until_parked();

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Legacy saved views do NOT appear in the top tab strip (only presets +
    // collections + direct "+ New collection" button), yet apply_view still
    // works from the command palette.
    let (grid_id, list_id) = cx.update(|cx| {
        let model = crate::views::saved_views(cx);
        model.update(cx, |m, cx| {
            m.update(
                |v| {
                    let g = v
                        .add("All Grid", &Default::default(), Some(LibraryLayout::Grid))
                        .unwrap();
                    let l = v
                        .add("All List", &Default::default(), Some(LibraryLayout::List))
                        .unwrap();
                    (g, l)
                },
                cx,
            )
        })
    });
    assert_eq!((grid_id, list_id), (2, 3));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-edit-tabs-trigger").is_none());
        assert!(vcx.debug_bounds("chip-recently-added").is_some());
        assert!(vcx.debug_bounds("view-tab:2").is_none());
        assert!(vcx.debug_bounds("view-tab:3").is_none());
    }

    // Command palette apply_view still switches layouts cleanly.
    cx.update(|cx| crate::views::apply_view(list_id, cx));
    settle(cx);
    assert_eq!(
        cx.update_window(window, |_, window, cx| view.read(cx).view_state(window).0)
            .unwrap(),
        LibraryLayout::List
    );
    cx.update(|cx| crate::views::apply_view(grid_id, cx));
    settle(cx);
    assert_eq!(
        cx.update_window(window, |_, window, cx| view.read(cx).view_state(window).0)
            .unwrap(),
        LibraryLayout::Grid
    );

    // 1. Click the dynamic collection tab and customize it: Grid + Banner + 13.5rem + Score.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("collection-tab:s-souls")
            .expect("collection tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_layout(LibraryLayout::Grid, cx);
            v.set_cover_shape(CoverShape::Banner, cx);
            v.set_tile_size(13.5, cx);
            v.update_filter(|f| f.sort = LibrarySort::Score, cx);
        });
    });
    settle(cx);

    // 2. Switch to Installed and customize it independently: List + Large + LastPlayed + Status group.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("chip-installed")
            .expect("Installed tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_layout(LibraryLayout::List, cx);
            v.set_list_row_size(ListRowSize::Large, cx);
            v.update_filter(
                |f| {
                    f.sort = LibrarySort::LastPlayed;
                    f.group = Grouping::Status;
                },
                cx,
            );
        });
    });
    settle(cx);

    // 3. Return to the collection: exact Grid + Banner + 13.5rem + Score restored!
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("collection-tab:s-souls")
            .expect("collection tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        let f = v.filter(cx);
        assert_eq!(v.current_layout(), LibraryLayout::Grid);
        assert_eq!(v.current_cover_shape(), CoverShape::Banner);
        assert!((v.current_tile_rem() - 13.5).abs() < 1e-4);
        assert_eq!(f.sort, LibrarySort::Score);
        assert_eq!(f.group, Grouping::None);
    });

    // 4. Return to Installed: exact List + Large + LastPlayed + Status restored!
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("chip-installed")
            .expect("Installed tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        let f = v.filter(cx);
        assert_eq!(v.current_layout(), LibraryLayout::List);
        assert_eq!(v.current_list_row_size(), ListRowSize::Large);
        assert_eq!(f.sort, LibrarySort::LastPlayed);
        assert_eq!(f.group, Grouping::Status);
    });

    // 5. Switch to Favorites (untouched): inherits clean global defaults, zero cross-tab leak!
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("chip-favourites")
            .expect("Favorites tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        let f = v.filter(cx);
        assert_eq!(v.current_layout(), LibraryLayout::Grid);
        assert_eq!(v.current_cover_shape(), CoverShape::Portrait);
        assert_eq!(f.sort, LibrarySort::Title);
        assert_eq!(f.group, Grouping::None);
    });
    assert!(cx.update(|cx| {
        crate::views::saved_views(cx)
            .read(cx)
            .views()
            .prefs_for(&TabKey::Collection(col_id))
            .is_some()
    }));
}

#[gpui_kit::test]
fn filters_popover_shows_hidden_directly_without_released_or_more_accordion(
    cx: &mut TestAppContext,
) {
    use crate::filters_panel::{FilterModel, FiltersPanel};

    let _backend = start(cx);
    let model = cx.update(|cx| cx.new(|_| FilterModel::new(crate::filter::ViewFilter::default())));
    let (window, _panel) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(800.), px(1200.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|cx| {
                        let panel = FiltersPanel::new(model.clone(), cx);
                        panel.anchor_bottom().set(Some(px(40.)));
                        panel
                    })
                },
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);

    // Hidden games renders directly without a More filters accordion, and
    // Released plus previously trimmed sections stay absent.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-filters-more-toggle").is_none(),
            "More filters toggle must be removed"
        );
        assert!(
            vcx.debug_bounds("library-filters-more-body").is_none(),
            "More filters accordion body must be removed"
        );
        for selector in ["released-0", "released-1", "released-2", "released-3"] {
            assert!(
                vcx.debug_bounds(selector).is_none(),
                "Released segment {selector} must be removed from Filters popover"
            );
        }
        assert!(
            vcx.debug_bounds("hidden-0").is_some(),
            "Hidden games Hide segment must render directly"
        );
        let show_hidden = vcx
            .debug_bounds("hidden-1")
            .expect("Hidden games Show segment must render directly");
        assert!(
            vcx.debug_bounds("hidden-2").is_some(),
            "Hidden games Only segment must render directly"
        );
        // Removed sections must not appear in the Filters popover.
        assert!(vcx.debug_bounds("game-mode-coop").is_none());
        assert!(vcx.debug_bounds("controller-Full").is_none());
        assert!(vcx.debug_bounds("age-0").is_none());

        // Clicking Hidden games: Show works directly without expanding anything.
        vcx.simulate_click(show_hidden.center(), Default::default());
    }
    draw(cx);
    assert_eq!(
        cx.read_entity(&model, |m, _| m.filter().hidden),
        crate::filter::HiddenMode::Show,
    );

    // A very long Steam tag truncates cleanly inside the popover width, and
    // activating legacy filter fields (including Released) never resurfaces
    // Released controls or a More filters accordion.
    const LONG_TAG: &str =
        "Super Extremely Long Independent Action Adventure Steam Store Tag International Edition";
    const LONG_TAG_SELECTOR: &str =
        "drill-tag-superextremelylongindependentactionadventuresteamstoretaginternationaledition";
    assert_eq!(
        format!("drill-tag-{}", irori_services::search::tag_key(LONG_TAG)),
        LONG_TAG_SELECTOR
    );
    cx.update(|cx| {
        model.update(cx, |m, cx| {
            m.update(
                |f| {
                    f.released = crate::filter::ReleaseWindow::ThisYear;
                    f.tags.insert(LONG_TAG.into());
                    f.favourites_only = true;
                    f.offline_only = true;
                    f.developers.insert("Valve".into());
                    f.publishers.insert("Devolver".into());
                },
                cx,
            );
        });
    });
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-filters-more-toggle").is_none());
        assert!(vcx.debug_bounds("library-filters-more-body").is_none());
        assert!(vcx.debug_bounds("released-0").is_none());
        assert!(vcx.debug_bounds("released-1").is_none());
        assert!(vcx.debug_bounds("hidden-0").is_some());
        let tags_pill = vcx
            .debug_bounds("filter-facet-tags")
            .expect("tags facet pill rendered");
        vcx.simulate_click(tags_pill.center(), Default::default());
    }
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let panel_bounds = vcx
            .debug_bounds("library-filters-panel")
            .expect("filters panel rendered");
        let chip_bounds = vcx
            .debug_bounds(LONG_TAG_SELECTOR)
            .expect("long tag row rendered in drilldown");
        assert!(
            chip_bounds.right() <= panel_bounds.right(),
            "long tag row must not overflow popover: row={chip_bounds:?} panel={panel_bounds:?}"
        );
    }
}

#[gpui_kit::test]
fn look_popover_slider_clearance_and_single_line_segments(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-look-trigger")
            .expect("Look trigger rendered");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let body = vcx
            .debug_bounds("library-look-body")
            .expect("Look body rendered");
        let slider_wrap = vcx
            .debug_bounds("look-tile-slider-wrap")
            .expect("Tile size slider wrap rendered");
        assert!(
            slider_wrap.left() - body.left() >= px(12.),
            "slider must leave clearance for left thumb + hover ring: wrap={slider_wrap:?} body={body:?}"
        );
        assert!(
            body.right() - slider_wrap.right() >= px(12.),
            "slider must leave clearance on right edge too: wrap={slider_wrap:?} body={body:?}"
        );
    }

    // Top of page (3 segments: Continue, Favourites, Off) is directly on the default Layout tab.
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    let panel = vcx
        .debug_bounds("library-look-panel")
        .expect("Look panel rendered");
    assert!(vcx.debug_bounds("look-top-installed").is_none());
    let top_ids = ["look-top-recent", "look-top-favourites", "look-top-none"];
    let top_bounds: Vec<_> = top_ids
        .iter()
        .map(|id| vcx.debug_bounds(id).expect(id))
        .collect();
    for pair in top_bounds.windows(2) {
        assert!(
            (pair[0].origin.y - pair[1].origin.y).abs() <= px(1.),
            "Top of page segments must share one line: {top_bounds:?}"
        );
        assert!(
            pair[1].left() >= pair[0].right(),
            "Top of page segments must not overlap: {top_bounds:?}"
        );
    }
    assert!(
        top_bounds.last().unwrap().right() <= panel.right(),
        "Top of page segments must stay within Look panel"
    );
    assert!(
        (top_bounds[0].size.width - top_bounds[1].size.width).abs() <= px(2.)
            && (top_bounds[1].size.width - top_bounds[2].size.width).abs() <= px(2.),
        "Top of page segments should share equal widths: {top_bounds:?}"
    );

    // Under covers (4 segments: Full | Title | Hover | None) also stays on one line.
    let cap_ids = [
        "look-cap-full",
        "look-cap-title",
        "look-cap-hover",
        "look-cap-none",
    ];
    let cap_bounds: Vec<_> = cap_ids
        .iter()
        .map(|id| vcx.debug_bounds(id).expect(id))
        .collect();
    for pair in cap_bounds.windows(2) {
        assert!(
            (pair[0].origin.y - pair[1].origin.y).abs() <= px(1.),
            "Under covers segments must share one line: {cap_bounds:?}"
        );
        assert!(
            pair[1].left() >= pair[0].right(),
            "Under covers segments must not overlap: {cap_bounds:?}"
        );
    }
    assert!(
        cap_bounds.last().unwrap().right() <= panel.right(),
        "Under covers segments must stay within Look panel"
    );
}

#[gpui_kit::test]
fn sort_popover_aligns_options_and_toggles_direction(cx: &mut TestAppContext) {
    use irori_services::LibrarySort;

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Click unified Filters & Sort trigger, switch to Sort & Group tab; all
    // sorts and groupings are directly visible without a collapsed drawer.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-filters-trigger")
            .expect("Filters trigger rendered");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let sort_tab = vcx
            .debug_bounds("filters-tab-sort")
            .expect("Sort & Group tab rendered");
        vcx.simulate_click(sort_tab.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-sort-panel").is_some());
        let last = vcx.debug_bounds("sort-opt-LastPlayed").unwrap();
        let title = vcx.debug_bounds("sort-opt-Title").unwrap();
        let time = vcx.debug_bounds("sort-opt-Playtime").unwrap();
        let score = vcx.debug_bounds("sort-opt-Score").unwrap();
        let store = vcx.debug_bounds("group-opt-Store").unwrap();
        let size = vcx.debug_bounds("group-opt-Size").unwrap();
        let reset = vcx.debug_bounds("filter-reset").unwrap();
        assert!(vcx.debug_bounds("sort-dir-toggle").unwrap().bottom() <= last.top());
        assert!(last.right() < title.left() && title.right() < time.left());
        assert_eq!(last.top(), time.top());
        assert!(last.bottom() < score.top());
        assert_eq!(last.left(), score.left());
        assert_eq!(time.left(), store.left());
        assert!(size.bottom() <= reset.top(), "{size:?} {reset:?}");

        assert!(
            vcx.debug_bounds("sort-opt-Rating").is_some(),
            "secondary sort pills sit directly underneath the primary rail"
        );
        assert!(
            vcx.debug_bounds("group-opt-Developer").is_some(),
            "Developer grouping sits directly in Group by pills"
        );
        assert!(
            vcx.debug_bounds("group-opt-Year").is_some(),
            "Release year grouping sits directly in Group by pills"
        );
        // Switching to Playtime (naturally descending) resets descending=false;
        // clicking the circular direction toggle flips descending=true.
        let playtime = vcx
            .debug_bounds("sort-opt-Playtime")
            .expect("Playtime sort rail item");
        vcx.simulate_click(playtime.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| {
            let f = view.read(cx).filter(cx);
            (f.sort, f.descending)
        }),
        (LibrarySort::Playtime, false)
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let dir = vcx
            .debug_bounds("sort-dir-toggle")
            .expect("Circular direction toggle button");
        vcx.simulate_click(dir.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| {
            let f = view.read(cx).filter(cx);
            (f.sort, f.descending)
        }),
        (LibrarySort::Playtime, true)
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let title = vcx.debug_bounds("sort-opt-Title").expect("Title sort pill");
        vcx.simulate_click(title.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| {
            let f = view.read(cx).filter(cx);
            (f.sort, f.descending)
        }),
        (LibrarySort::Title, false)
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let dir = vcx
            .debug_bounds("sort-dir-toggle")
            .expect("Circular direction toggle button");
        vcx.simulate_click(dir.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| {
            let f = view.read(cx).filter(cx);
            (f.sort, f.descending)
        }),
        (LibrarySort::Title, true)
    );
}

#[gpui_kit::test]
fn edit_tabs_popover_reorders_hides_and_protects_locked_tabs(cx: &mut TestAppContext) {
    use crate::views::{TabKey, saved_views};

    let _backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Tabs render directly in the borderless strip without an Edit tabs button.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-edit-tabs-trigger").is_none());
        assert!(vcx.debug_bounds("chip-all").is_some());
        assert!(vcx.debug_bounds("chip-installed").is_some());
        assert!(vcx.debug_bounds("chip-favourites").is_some());
        assert!(vcx.debug_bounds("chip-recently-added").is_some());
    }

    // Any tab (including All and Installed) can be hidden, while the last
    // remaining visible tab stays protected.
    cx.update(|cx| {
        saved_views(cx).update(cx, |m, cx| {
            m.update(
                |v| {
                    assert!(v.set_tab_hidden(&TabKey::Favorites, true, &[]));
                    assert!(v.set_tab_hidden(&TabKey::RecentlyAdded, true, &[]));
                    assert!(v.set_tab_hidden(&TabKey::All, true, &[]));
                    assert!(
                        !v.set_tab_hidden(&TabKey::Installed, true, &[]),
                        "last visible tab cannot be hidden"
                    );
                    assert!(v.set_tab_hidden(&TabKey::All, false, &[]));
                    v.move_tab(&TabKey::Installed, &TabKey::All, &[]);
                },
                cx,
            );
        });
    });
    settle(cx);
    let visible = cx.update(|cx| saved_views(cx).read(cx).views().visible_tabs(&[]));
    assert_eq!(visible, vec![TabKey::Installed, TabKey::All]);
}

#[gpui_kit::test]
fn list_look_popover_switches_row_size(cx: &mut TestAppContext) {
    use crate::views::{TabKey, saved_views};
    use irori_settings_schema::{LibraryLayout, ListRowSize};

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_layout_for_test(LibraryLayout::List, cx));
    });
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-look-trigger")
            .expect("Look trigger rendered");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-section-row-size").is_some());
        let large = vcx
            .debug_bounds("look-row-large")
            .expect("Large row size segment");
        vcx.simulate_click(large.center(), Default::default());
    }
    settle(cx);

    assert_eq!(
        cx.read(|cx| view.read(cx).current_list_row_size()),
        ListRowSize::Large
    );
    assert_eq!(
        cx.update(|cx| {
            saved_views(cx)
                .read(cx)
                .views()
                .prefs_for(&TabKey::All)
                .and_then(|p| p.list_row_size)
        }),
        Some(ListRowSize::Large)
    );
}

#[gpui_kit::test]
fn deleting_active_collection_clears_filter_and_routes_advanced_rules(cx: &mut TestAppContext) {
    use crate::dialogs::collection::{delete_collection_with_undo, open_collection_dialog};
    use crate::views::{TabKey, saved_views};
    use gpui_kit::component::WindowExt as _;
    use irori_services::{Match, Rule, SmartCategory};
    use irori_settings_schema::settings::CoverShape;

    let backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // 1. Create, activate and customize a dynamic collection, then delete it:
    // active filters and per-tab prefs must drop the deleted smart ID.
    let col_id = backend.userdata.save_smart_category(
        None,
        SmartCategory::new(
            "Souls-like",
            Match::Any,
            vec![Rule::Tags {
                tags: vec!["Souls-like".into()],
            }],
            vec![],
        ),
    );
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.apply_collection_tab(col_id.clone(), cx);
            v.set_cover_shape(CoverShape::Banner, cx);
        });
    });
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).filter(cx).smart_categories.contains(&col_id)));

    cx.update_window(window, |_, window, cx| {
        delete_collection_with_undo(col_id.clone(), window, cx);
    })
    .unwrap();
    settle(cx);
    let after = cx.read(|cx| view.read(cx).filter(cx));
    assert!(
        !after.smart_categories.contains(&col_id),
        "deleting active collection must clear its ID from ViewFilter"
    );
    assert_eq!(after.active_count(), 0);
    assert!(cx.update(|cx| {
        saved_views(cx)
            .read(cx)
            .views()
            .prefs_for(&TabKey::Collection(col_id.clone()))
            .is_none()
    }));

    // 2. Editing a rule-based (non-tag) smart category via open_collection_dialog
    // must route to the full SmartEditor rather than CollectionDialog so rules
    // are never silently stripped.
    let adv_id = backend.userdata.save_smart_category(
        None,
        SmartCategory::new(
            "Installed Only",
            Match::All,
            vec![Rule::Installed { installed: true }],
            vec![],
        ),
    );
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        open_collection_dialog(Some(adv_id.clone()), window, cx);
    })
    .unwrap();
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-dialog").is_none(),
            "advanced smart categories must not open in tag-only CollectionDialog"
        );
    }
    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    settle(cx);
}

#[gpui_kit::test]
fn collection_dialog_scrolls_all_tags_and_supports_icon_and_manual_games(cx: &mut TestAppContext) {
    use crate::dialogs::collection::open_collection_dialog_with_games;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};

    let _backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    cx.update_window(window, |_, window, cx| {
        open_collection_dialog_with_games(None, vec!["steam:10".into()], window, cx);
    })
    .unwrap();
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let dialog_bounds = vcx
            .debug_bounds("collection-dialog")
            .expect("collection dialog must render");
        assert!(dialog_bounds.size.width > px(500.));
        assert!(
            vcx.debug_bounds("collection-colour-none").is_some(),
            "none colour option must render"
        );
        assert!(
            vcx.debug_bounds("collection-colour-teal").is_some(),
            "expanded curated colour swatch (teal) must render"
        );
        assert!(
            vcx.debug_bounds("collection-colour-custom").is_some(),
            "custom Hue colour wheel trigger must render"
        );
        assert!(
            vcx.debug_bounds("collection-icon-picker").is_some(),
            "icon picker must render"
        );
        assert!(
            vcx.debug_bounds("collection-icon-flame").is_some(),
            "curated flame icon must render"
        );
        assert!(
            vcx.debug_bounds("collection-icon-more").is_some(),
            "more icons popover trigger must render"
        );
        assert!(
            vcx.debug_bounds("collection-games-picker").is_some(),
            "manual games column must render"
        );

        let viewport_bounds = vcx
            .debug_bounds("collection-tag-viewport")
            .expect("tag viewport must render");
        assert!(
            viewport_bounds.size.height <= px(280.),
            "tag viewport must be bounded (~15.5rem), got {:?}",
            viewport_bounds.size.height
        );
        let last_tag_before = vcx
            .debug_bounds("collection-tag-vr")
            .expect("late alphabetical tag 'VR' must be laid out in picker")
            .origin
            .y;
        assert!(
            last_tag_before > viewport_bounds.bottom(),
            "80+ tags must overflow the 15.5rem viewport before scrolling"
        );

        // Scroll downward inside the visible tag viewport and confirm the late tag moves up.
        vcx.simulate_event(ScrollWheelEvent {
            position: viewport_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let last_tag_after = vcx
            .debug_bounds("collection-tag-vr")
            .expect("tag 'VR' still present after scrolling")
            .origin
            .y;
        assert!(
            last_tag_after < last_tag_before,
            "collection-tag-picker must actually scroll (before={last_tag_before:?}, after={last_tag_after:?})"
        );
    }

    // Open the extended icon picker popover and verify it scrolls all the way
    // to the final row without clipping and allows picking the last icon.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let more_btn = vcx
            .debug_bounds("collection-icon-more")
            .expect("more icons trigger must render");
        vcx.simulate_click(more_btn.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let viewport = vcx
            .debug_bounds("collection-icon-popover-viewport")
            .expect("icon popover viewport must render");
        assert!(
            viewport.size.height <= px(225.),
            "icon popover viewport must stay bounded (~13.5rem), got {:?}",
            viewport.size.height
        );

        let first_icon = vcx
            .debug_bounds("collection-more-icon-flame")
            .expect("first icon must render");
        assert!(
            first_icon.top() >= viewport.top() && first_icon.bottom() <= viewport.bottom(),
            "first icon must be visible at top of viewport: icon={first_icon:?} viewport={viewport:?}"
        );

        let last_icon_before = vcx
            .debug_bounds("collection-more-icon-flag")
            .expect("last icon (flag) must be laid out in icon popover");
        let last_rel_before = last_icon_before.origin.y - viewport.origin.y;
        assert!(
            last_icon_before.bottom() > viewport.bottom(),
            "64-icon grid must overflow the 13.5rem viewport before scrolling: last={last_icon_before:?} viewport={viewport:?}"
        );

        vcx.simulate_event(ScrollWheelEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let viewport_after = vcx
            .debug_bounds("collection-icon-popover-viewport")
            .expect("icon popover viewport must remain rendered after scrolling");
        let last_icon_after = vcx
            .debug_bounds("collection-more-icon-flag")
            .expect("last icon (flag) must remain laid out after scrolling");
        let last_rel_after = last_icon_after.origin.y - viewport_after.origin.y;
        assert!(
            last_rel_after < last_rel_before,
            "icon popover grid must scroll vertically (before={last_rel_before:?}, after={last_rel_after:?})"
        );
        assert!(
            last_icon_after.top() >= viewport_after.top()
                && last_icon_after.bottom() <= viewport_after.bottom(),
            "last icon must scroll completely inside viewport without clipping: last={last_icon_after:?} viewport={viewport_after:?}"
        );

        let row7_icon = vcx
            .debug_bounds("collection-more-icon-medal")
            .expect("row 7 icon (medal) must render after scrolling");
        assert!(
            row7_icon.top() >= viewport_after.top()
                && row7_icon.bottom() <= viewport_after.bottom(),
            "row 7 icon must be fully visible after scrolling: medal={row7_icon:?} viewport={viewport_after:?}"
        );

        // Pick the last icon once scrolled into view; popover closes and quick row surfaces it.
        vcx.simulate_click(last_icon_after.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        assert!(
            vcx.debug_bounds("collection-icon-popover-body").is_none(),
            "picking an icon from the popover must close it"
        );
        assert!(
            vcx.debug_bounds("collection-icon-flag").is_some(),
            "picked extended icon (flag) must appear in the quick icon row"
        );
    }

    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    settle(cx);
}

#[gpui_kit::test]
fn shuffle_dialog_opens_from_toolbar(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Clicking "Surprise me" opens the upgraded Shuffle showcase modal.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let b = vcx
            .debug_bounds("library-random-trigger")
            .expect("Surprise me button rendered");
        vcx.simulate_click(b.center(), Default::default());
    }
    // Wait until the Dialog entrance animation settles so `shuffle-close` is
    // no longer translating vertically between MouseDown and MouseUp on slower
    // runners (macOS CI).
    let settle_deadline = Instant::now() + Duration::from_secs(3);
    let mut prev_close_bounds = None;
    let mut stable_frames = 0u8;
    let close_bounds = loop {
        settle(cx);
        let cur = {
            let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
            vcx.debug_bounds("shuffle-close")
                .expect("subtle close button rendered")
        };
        if prev_close_bounds == Some(cur) {
            stable_frames += 1;
            if stable_frames >= 2 {
                break cur;
            }
        } else {
            prev_close_bounds = Some(cur);
            stable_frames = 0;
        }
        if Instant::now() >= settle_deadline {
            break cur;
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let dialog_bounds = vcx
            .debug_bounds("library-shuffle-dialog")
            .expect("Surprise me opens the shuffle showcase dialog");
        assert!(
            dialog_bounds.size.width >= px(500.),
            "showcase modal must be widened (~38 rem), got {dialog_bounds:?}"
        );
        assert!(vcx.debug_bounds("shuffle-again").is_some());
        vcx.simulate_click(close_bounds.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-shuffle-dialog").is_none(),
            "clicking close button dismisses shuffle modal"
        );
    }

    // 6. Under reduced motion the shuffle lands immediately, acquires focus,
    // Space reshuffles (even after clicking Shuffle again), and Enter runs the
    // primary action and closes the modal.
    cx.update(|cx| {
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let mut next = (*s.app).clone();
            next.ui.reduce_motion = true;
            s.app = Arc::new(next);
            cx.notify();
        });
    });
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let b = vcx
            .debug_bounds("library-random-trigger")
            .expect("Surprise me button rendered");
        vcx.simulate_click(b.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-shuffle-dialog").is_some());
        assert!(
            vcx.debug_bounds("shuffle-winner-title").is_some(),
            "reduced motion lands immediately on the winner showcase"
        );
        assert!(vcx.debug_bounds("shuffle-open").is_some());
    }
    cx.simulate_keystrokes(window, "space");
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("shuffle-winner-title").is_some(),
            "Space reshuffles in place without dismissing the modal"
        );
        let again = vcx
            .debug_bounds("shuffle-again")
            .expect("Shuffle again button");
        vcx.simulate_click(again.center(), Default::default());
    }
    settle(cx);
    cx.simulate_keystrokes(window, "enter");
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-shuffle-dialog").is_none(),
            "Enter after Shuffle again must trigger primary action and dismiss modal"
        );
    }
}

#[gpui_kit::test]
fn focus_view_renders_store_badges_on_active_and_always_show(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::LibraryLayout;

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1600.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let set_badge_prefs = |cx: &mut TestAppContext, show: bool, always: bool| {
        cx.update(|cx| {
            let settings = irori_ui::models(cx).settings.clone();
            settings.update(cx, |s, cx| {
                let mut next = (*s.app).clone();
                next.ui.show_store_badges = show;
                next.ui.store_badges_always = always;
                s.app = Arc::new(next);
                cx.notify();
            });
        });
    };

    settle(cx);
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Focus, cx)));
    settle(cx);

    let g1 = GameId::new(Runner::Gog, "1");
    assert_eq!(g1.key(), "gog:1");
    const BADGE1: &str = "tile-badges:gog:1";
    const BADGE2: &str = "tile-badges:gog:2";

    // Default prefs (show_store_badges = true, store_badges_always = false):
    // badges stay hidden until a Focus cover is focused/hovered.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds(BADGE1).is_none());
        assert!(vcx.debug_bounds(BADGE2).is_none());
    }

    // Clicking a cover in Focus view focuses the grid on it and shows its store badge.
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.click_for_test(&g1, Default::default(), 1, window, cx)
        })
    })
    .unwrap();
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds(BADGE1).is_some(),
            "focused cover in Focus view must render its store badge"
        );
        assert!(
            vcx.debug_bounds(BADGE2).is_none(),
            "inactive covers stay clean when store_badges_always is off"
        );
    }

    // Enabling "Always show" renders store badges across every Focus cover.
    set_badge_prefs(cx, true, true);
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds(BADGE1).is_some(),
            "first Focus cover must show its store badge with Always show on"
        );
        assert!(
            vcx.debug_bounds(BADGE2).is_some(),
            "unfocused Focus covers must show store badges with Always show on"
        );
    }

    // Turning off "Store badges" hides them in Focus view even when Always show is set.
    set_badge_prefs(cx, false, true);
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds(BADGE1).is_none());
        assert!(vcx.debug_bounds(BADGE2).is_none());
    }
}

#[gpui_kit::test]
fn wide_banner_scales_cover_action_buttons_only_for_banner_shape(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::{CoverShape, LibraryLayout};

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };

    let g1 = GameId::new(Runner::Gog, "1");
    settle(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.show_layout_for_test(LibraryLayout::Grid, cx);
            v.hover_for_test(&g1, true, cx);
        });
    });

    let measure = |shape: CoverShape, cx: &mut TestAppContext| {
        cx.update(|cx| view.update(cx, |v, cx| v.set_cover_shape(shape, cx)));
        settle(cx);
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let play = vcx
            .debug_bounds("tile-primary:gog:1")
            .expect("hovered tile renders primary Play/Install button");
        let more = vcx
            .debug_bounds("tile-more-wrap:gog:1")
            .expect("hovered tile renders circular more button");
        (play.size, more.size)
    };

    let (portrait_play, portrait_more) = measure(CoverShape::Portrait, cx);
    let (square_play, square_more) = measure(CoverShape::Square, cx);
    let (banner_play, banner_more) = measure(CoverShape::Banner, cx);

    // Portrait and Square keep identical default heights.
    assert_eq!(portrait_play.height, square_play.height);
    assert_eq!(portrait_more, square_more);

    // Wide banner enlarges both Play and "..." while keeping "..." circular.
    assert!(
        banner_play.height > portrait_play.height,
        "banner Play height ({:?}) should exceed portrait ({:?})",
        banner_play.height,
        portrait_play.height
    );
    assert!(
        banner_play.width > portrait_play.width,
        "banner Play width ({:?}) should exceed portrait ({:?})",
        banner_play.width,
        portrait_play.width
    );
    assert!(
        banner_more.height > portrait_more.height && banner_more.width > portrait_more.width,
        "banner more button ({banner_more:?}) should exceed portrait ({portrait_more:?})"
    );
    assert!(
        (f32::from(banner_more.width) - f32::from(banner_more.height)).abs() <= 1.0,
        "banner more button must remain circular, got {banner_more:?}"
    );
}

#[gpui_kit::test]
fn collection_pin_to_sidebar_toggles_and_preserves_look(cx: &mut TestAppContext) {
    use crate::dialogs::collection::open_collection_dialog;
    use gpui_kit::component::WindowExt as _;
    use irori_services::{CategoryLook, CategoryRef, Match, Rule, SmartCategory};

    let backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    let mut zombies = SmartCategory::new(
        "Zombies",
        Match::Any,
        vec![Rule::Tags {
            tags: vec!["Zombies".into()],
        }],
        vec![],
    );
    zombies.look = CategoryLook {
        pinned: false,
        colour: Some("red".into()),
        icon: Some("skull".into()),
        ..Default::default()
    };
    let col_id = backend
        .userdata
        .save_smart_category(Some("s-zombies"), zombies);
    settle(cx);

    // 1. Activate the collection tab to expose its inline overflow menu (`…`)
    //    and toggle pinning while keeping look fields intact.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-edit-tabs-trigger").is_none(),
            "Edit tabs trigger must no longer be rendered"
        );
        let tab = vcx
            .debug_bounds("collection-tab:s-zombies")
            .expect("Zombies collection tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-tab-more:s-zombies").is_some(),
            "inline overflow actions button rendered on active collection tab"
        );
    }
    let wait_pinned = |cx: &mut TestAppContext, expected: bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            settle(cx);
            let entry = cx.read(|cx| {
                crate::category_list(cx)
                    .into_iter()
                    .find(|e| e.category == CategoryRef::Smart(col_id.clone()))
                    .expect("Zombies entry exists")
            });
            if entry.pinned == expected || Instant::now() >= deadline {
                return entry;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    cx.update(|cx| {
        crate::set_category_pinned(&CategoryRef::Smart(col_id.clone()), true, cx);
    });
    let entry = wait_pinned(cx, true);
    assert!(entry.pinned, "clicking pin button must pin collection");
    assert_eq!(entry.colour.as_deref(), Some("red"));
    assert_eq!(entry.icon.as_deref(), Some("skull"));

    // 2. Unpin via the public helper (used by tab menu and sidebar context menu).
    cx.update(|cx| {
        crate::set_category_pinned(&CategoryRef::Smart(col_id.clone()), false, cx);
    });
    let entry = wait_pinned(cx, false);
    assert!(!entry.pinned, "unpinning must clear pinned flag");
    assert_eq!(entry.colour.as_deref(), Some("red"));
    assert_eq!(entry.icon.as_deref(), Some("skull"));

    // 3. Edit collection dialog renders the sidebar pin checkbox.
    cx.update_window(window, |_, window, cx| {
        open_collection_dialog(Some(col_id.clone()), window, cx);
    })
    .unwrap();
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-pin-sidebar").is_some(),
            "collection dialog must render Pin to the sidebar checkbox"
        );
    }
    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    settle(cx);
}

#[gpui_kit::test]
fn look_popover_categories_pill_and_open_look_helper(cx: &mut TestAppContext) {
    let backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    settle(cx);

    // Calling open_look navigates to Library and opens the Look popover.
    cx.update(crate::open_look);
    settle(cx);

    assert!(!backend.settings.app().ui.cover_categories);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let cards = vcx
            .debug_bounds("look-tab-cards")
            .expect("Cards tab rendered in Grid Look popover");
        vcx.simulate_click(cards.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let pill = vcx
            .debug_bounds("look-categories")
            .expect("Categories pill rendered in Grid Look popover");
        vcx.simulate_click(pill.center(), Default::default());
    }
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.settings.app().ui.cover_categories && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    assert!(
        backend.settings.app().ui.cover_categories,
        "clicking Categories pill in Look must enable coverCategories"
    );

    // Clicking again turns it back off.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let pill = vcx
            .debug_bounds("look-categories")
            .expect("Categories pill stays rendered");
        vcx.simulate_click(pill.center(), Default::default());
    }
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.settings.app().ui.cover_categories && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    assert!(!backend.settings.app().ui.cover_categories);

    // Playtime pill toggles coverPlaytime off, and Reset restores it to true.
    assert!(backend.settings.app().ui.cover_playtime);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let pill = vcx
            .debug_bounds("look-playtime")
            .expect("Playtime pill rendered in Grid Look popover");
        vcx.simulate_click(pill.center(), Default::default());
    }
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.settings.app().ui.cover_playtime && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    assert!(
        !backend.settings.app().ui.cover_playtime,
        "clicking Playtime pill in Look must disable coverPlaytime"
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let reset = vcx
            .debug_bounds("library-look-reset")
            .expect("Reset button rendered in Grid Look popover");
        vcx.simulate_click(reset.center(), Default::default());
    }
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.settings.app().ui.cover_playtime && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    assert!(
        backend.settings.app().ui.cover_playtime,
        "clicking Reset in Look must restore coverPlaytime default (true)"
    );
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let undo = vcx.debug_bounds("library-look-undo").expect("Undo reset");
        vcx.simulate_click(undo.center(), Default::default());
    }
    settle(cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.settings.app().ui.cover_playtime && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    assert!(!backend.settings.app().ui.cover_playtime);
}

#[gpui_kit::test]
fn collection_dialog_unified_games_pane_shows_tag_matches_exclude_restore_and_manual_search(
    cx: &mut TestAppContext,
) {
    use crate::dialogs::collection::open_collection_dialog;
    use gpui_kit::component::WindowExt as _;

    let tagged_game = |app: &str, title: &str, tags: &[&str]| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                installable: true,
                store_tags: tags.iter().map(|s| Arc::from(*s)).collect(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let _backend = start_with_games(
        cx,
        vec![
            tagged_game("1", "Left 4 Dead 2", &["Zombies", "Co-op"]),
            tagged_game("2", "Resident Evil 2", &["Zombies", "Horror"]),
            tagged_game("3", "Hades", &["Roguelike"]),
        ],
    );
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    cx.update_window(window, |_, window, cx| {
        open_collection_dialog(None, window, cx);
    })
    .unwrap();
    settle(cx);

    // 1. Starts with Games heading and empty state before picking tags or manual games.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-games-heading").is_some(),
            "Games heading must render"
        );
        assert!(
            vcx.debug_bounds("collection-games-empty").is_some(),
            "empty hint must render when no tags or games are selected"
        );
        assert!(
            vcx.debug_bounds("collection-games-count").is_none(),
            "active count badge must stay hidden at 0 games"
        );

        // Filter tags to "Zombies" and click the chip so both Zombies games match.
        let tag_input = vcx
            .debug_bounds("collection-tag-input")
            .expect("tag filter input must render");
        vcx.simulate_click(tag_input.center(), Default::default());
        vcx.simulate_input("Zombies");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let zombies_chip = vcx
            .debug_bounds("collection-tag-zombies")
            .expect("Zombies tag chip must render after filtering");
        vcx.simulate_click(zombies_chip.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }
    settle(cx);

    // 2. Without searching in the Games pane, both Zombies games appear immediately as By tag rows.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-games-empty").is_none(),
            "empty hint must disappear once a tag matches games"
        );
        assert!(
            vcx.debug_bounds("collection-games-count").is_some(),
            "active count badge must appear for tag-matched games"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:1").is_some(),
            "Left 4 Dead 2 must appear immediately in Games pane as By tag"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-badge-gog:1")
                .is_none(),
            "Rule matches expose their origin on hover without an extra badge"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:2").is_some(),
            "Resident Evil 2 must appear immediately in Games pane as By tag"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:3").is_none(),
            "unmatched game Hades must not appear in unified Games pane"
        );

        // 3. Exclude Left 4 Dead 2; it moves to the Excluded section with a Restore button.
        let excl_btn = vcx
            .debug_bounds("collection-game-exclude-gog:1")
            .expect("exclude button must render for By tag game");
        vcx.simulate_click(excl_btn.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:1").is_none(),
            "excluded game must leave active By tag rows"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:2").is_some(),
            "other Zombies game must stay in active By tag rows"
        );
        assert!(
            vcx.debug_bounds("collection-games-excluded-header")
                .is_some(),
            "Excluded header must appear when a game is excluded"
        );
        assert!(
            vcx.debug_bounds("collection-game-excluded-gog:1").is_some(),
            "Left 4 Dead 2 must appear in the Excluded section"
        );

        // 4. Restore Left 4 Dead 2; it returns to By tag and the Excluded section disappears.
        let restore_btn = vcx
            .debug_bounds("collection-game-restore-gog:1")
            .expect("Restore button must render for excluded game");
        vcx.simulate_click(restore_btn.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:1").is_some(),
            "restored game must return to active By tag rows"
        );
        assert!(
            vcx.debug_bounds("collection-games-excluded-header")
                .is_none(),
            "Excluded header must disappear when no games remain excluded"
        );

        // 5. Search for Hades, add it manually, clear search, and verify manual + By tag coexist.
        let search_box = vcx
            .debug_bounds("collection-game-search")
            .expect("top game search bar must render");
        vcx.simulate_click(search_box.center(), Default::default());
        vcx.simulate_input("Hades");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let add_btn = vcx
            .debug_bounds("collection-game-add-gog:3")
            .expect("Add button must render for matching search result Hades");
        vcx.simulate_click(add_btn.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert!(
            vcx.debug_bounds("collection-game-manual-gog:3").is_some(),
            "Hades must switch to Added state after clicking Add"
        );

        // Clear the search query to return to the unified Games list.
        let clear_search = if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        };
        vcx.simulate_click(search_box.center(), Default::default());
        vcx.simulate_keystrokes(clear_search);
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-game-manual-gog:3").is_some(),
            "manually added Hades must appear in unified Games pane"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:1").is_some(),
            "By tag Left 4 Dead 2 must stay visible alongside manual games"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:2").is_some(),
            "By tag Resident Evil 2 must stay visible alongside manual games"
        );

        // 6. Remove Hades from the unified list; By tag games remain intact.
        let remove_btn = vcx
            .debug_bounds("collection-game-remove-gog:3")
            .expect("Remove button must render for manually added Hades");
        vcx.simulate_click(remove_btn.center(), Default::default());
    }
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("collection-game-manual-gog:3").is_none(),
            "removed manual game must disappear from unified Games pane"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:1").is_some(),
            "By tag Left 4 Dead 2 must remain after removing manual game"
        );
        assert!(
            vcx.debug_bounds("collection-game-by-tag-gog:2").is_some(),
            "By tag Resident Evil 2 must remain after removing manual game"
        );
    }

    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    settle(cx);
}

#[gpui_kit::test]
fn library_controller_navigation_covers_grid_search_toolbar_tabs_list_and_drawer(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::{h_flex, v_flex};
    use gpui_kit::{
        InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
        rems,
    };
    use irori_settings_schema::settings::LibraryLayout;
    use irori_ui::focus_zones::{self, Direction, NextTab, PrevTab, ZoneSlot};

    struct ZonedShell {
        sb: gpui_kit::FocusHandle,
        sb_item: gpui_kit::FocusHandle,
        content: gpui_kit::FocusHandle,
        library: Entity<LibraryView>,
    }
    impl Render for ZonedShell {
        fn render(&mut self, w: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            focus_zones::clear_sub_nav(w, cx);
            focus_zones::register_zone(ZoneSlot::Sidebar, &self.sb, w, cx);
            focus_zones::register_zone(ZoneSlot::Content, &self.content, w, cx);
            let sb = v_flex()
                .id("test-sb")
                .w(rems(12.))
                .h_full()
                .track_focus(&self.sb)
                .child(div().id("test-sb-lib").track_focus(&self.sb_item));
            let ct = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .track_focus(&self.content)
                .child(self.library.clone());
            h_flex().size_full().child(sb).child(ct)
        }
    }

    let _backend = start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(720.), px(800.)),
        ))),
        ..Default::default()
    };
    let (window, shell) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                let library = cx.new(|cx| LibraryView::new(w, cx));
                cx.new(|cx| ZonedShell {
                    sb: cx.focus_handle(),
                    sb_item: cx.focus_handle().tab_stop(true),
                    content: cx.focus_handle(),
                    library,
                })
            })
        })
        .expect("window opens");

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);

    let (view, sb_item) = cx.read(|cx| {
        let s = shell.read(cx);
        (s.library.clone(), s.sb_item.clone())
    });
    let (grid, search) = cx.read(|cx| {
        let v = view.read(cx);
        (v.grid_focus_handle(), v.search_focus_handle(cx))
    });
    let pad = |cx: &mut TestAppContext, dir: Direction| {
        let key = match dir {
            Direction::Up => "up",
            Direction::Down => "down",
            Direction::Left => "left",
            Direction::Right => "right",
        };
        cx.update_window(window, |_, w, cx| {
            if !w.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx) {
                focus_zones::route_direction(dir, w, cx);
            }
        })
        .unwrap();
        draw(cx);
    };
    let focused = |cx: &mut TestAppContext, h: &gpui_kit::FocusHandle| {
        cx.update_window(window, |_, w, _| h.is_focused(w)).unwrap()
    };
    let game_id = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).focused_game().cloned());
    let gog1 = Some(GameId::new(Runner::Gog, "1"));

    // 1. Right from Sidebar lands on grid with game 1; row 2 col 0 Left returns to Sidebar.
    cx.update_window(window, |_, w, cx| sb_item.focus(w, cx))
        .unwrap();
    draw(cx);
    pad(cx, Direction::Right);
    assert!(focused(cx, &grid) && game_id(cx) == gog1);
    pad(cx, Direction::Down);
    assert_ne!(game_id(cx), gog1);
    pad(cx, Direction::Left);
    assert!(focused(cx, &sb_item));
    pad(cx, Direction::Right);
    assert!(focused(cx, &grid));

    // 2. Bottom row Down stops on grid; top row Up enters Toolbar (collapsed Search trigger);
    // Enter expands & focuses Search; Down escapes Search back to grid.
    for _ in 0..5 {
        pad(cx, Direction::Down);
    }
    assert!(focused(cx, &grid));
    for _ in 0..5 {
        pad(cx, Direction::Up);
        if !focused(cx, &grid) {
            break;
        }
    }
    assert!(!focused(cx, &grid) && !focused(cx, &sb_item));
    cx.simulate_keystrokes(window, "enter");
    draw(cx);
    assert!(focused(cx, &search));
    pad(cx, Direction::Down);
    assert!(focused(cx, &grid));

    // 3. Up enters Toolbar; Right moves across Toolbar; Up enters View Tabs; Left returns to Sidebar.
    pad(cx, Direction::Up);
    pad(cx, Direction::Right);
    assert!(!focused(cx, &search) && !focused(cx, &sb_item));
    pad(cx, Direction::Up);
    pad(cx, Direction::Left);
    assert!(focused(cx, &sb_item));

    // 4. LB/RB (`PrevTab` / `NextTab`) cycle Library view tabs.
    let install = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).filter(cx).install);
    pad(cx, Direction::Right);
    assert_eq!(install(cx), InstallFilter::Any);
    cx.update_window(window, |_, w, cx| {
        assert!(w.is_action_available(&NextTab, cx));
        w.dispatch_action(Box::new(NextTab), cx);
    })
    .unwrap();
    draw(cx);
    assert_eq!(install(cx), InstallFilter::Installed);
    cx.update_window(window, |_, w, cx| w.dispatch_action(Box::new(PrevTab), cx))
        .unwrap();
    draw(cx);
    assert_eq!(install(cx), InstallFilter::Any);

    // 5. List layout: Left on any row jumps straight to Sidebar.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));
    draw(cx);
    cx.update_window(window, |_, w, cx| grid.focus(w, cx))
        .unwrap();
    draw(cx);
    pad(cx, Direction::Down);
    pad(cx, Direction::Left);
    assert!(focused(cx, &sb_item));

    // 6. Open Drawer: Right past rightmost grid column enters Drawer, Left returns to Grid.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::Grid, cx)));
    draw(cx);
    pad(cx, Direction::Right);
    cx.simulate_keystrokes(window, "i");
    draw(cx);
    assert!(
        cx.update_window(window, |_, w, cx| view.read(cx).view_state(w).1)
            .unwrap()
    );
    for _ in 0..6 {
        pad(cx, Direction::Right);
        if !focused(cx, &grid) {
            break;
        }
    }
    assert!(!focused(cx, &grid) && !focused(cx, &sb_item));
    pad(cx, Direction::Left);
    assert!(focused(cx, &grid));
}

#[gpui_kit::test]
fn inline_filter_chips_and_narrowed_count_appear_only_when_narrowed(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Default All view: no redundant right-side count and no filter chips.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-narrowed-count").is_none());
        assert!(vcx.debug_bounds("library-clear-filter-chips").is_none());
        assert!(vcx.debug_bounds("library-filter-chip-store").is_none());
    }

    // Switching to Installed tab: tab already shows the count, so no redundant chip or count.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(|f| f.install = InstallFilter::Installed, cx);
        });
    });
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-narrowed-count").is_none());
        assert!(vcx.debug_bounds("library-clear-filter-chips").is_none());
    }

    // Adding a store filter surfaces inline removable chips and the narrowed count.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_filter(
                |f| f.store = irori_services::StoreFilter::Store(Runner::Gog),
                cx,
            );
        });
    });
    settle(cx);
    let chip_center = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-narrowed-count").is_some());
        assert!(vcx.debug_bounds("library-clear-filter-chips").is_some());
        vcx.debug_bounds("library-filter-chip-store")
            .expect("inline store chip rendered")
            .center()
    };

    // Clicking the store chip removes only that criterion and restores Installed cleanly.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(chip_center, Default::default());
    }
    settle(cx);
    let filter = cx.read(|cx| view.read(cx).filter(cx));
    assert_eq!(filter.store, irori_services::StoreFilter::All);
    assert_eq!(filter.install, InstallFilter::Installed);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-filter-chip-store").is_none());
        assert!(vcx.debug_bounds("library-narrowed-count").is_none());
    }
}

#[gpui_kit::test]
fn scrolling_up_at_top_in_list_view_keeps_toolbar_above_column_headers(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    use irori_settings_schema::{LibraryTopSection, settings::LibraryLayout};

    let _backend = start(cx);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).library_top_section = LibraryTopSection::RecentlyPlayed;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            let mut u = (*l.user).clone();
            let key = GameId::new(Runner::Gog, "2").key();
            if !u.recent.contains(&key) {
                u.recent.insert(0, key);
            }
            l.user = Arc::new(u);
            cx.notify();
        });
    });

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(450.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");

    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    draw(cx);

    let bounds_of = |cx: &mut TestAppContext, selector: &'static str| {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected {selector} to be rendered"))
    };

    let baseline_toolbar = bounds_of(cx, "library-list-toolbar");
    let baseline_header = bounds_of(cx, "library-list-header");
    assert!(
        baseline_toolbar.bottom() <= baseline_header.top() + px(0.5),
        "baseline toolbar overlapped list header: toolbar={baseline_toolbar:?} header={baseline_header:?}"
    );

    let (_, _, items_h, viewport_h) = cx.read(|cx| view.read(cx).scroll_state());
    assert!(
        items_h > viewport_h + px(100.),
        "test fixture must overflow vertically to exercise scrolling: items={items_h:?} viewport={viewport_h:?}"
    );

    // 1. Scroll up while already at the top of the list without moving the
    //    mouse cursor (issue #391).
    let wheel_pos = baseline_header.center();
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    let after_top_scroll_up = bounds_of(cx, "library-list-toolbar");
    let header_after_up = bounds_of(cx, "library-list-header");
    assert!(
        (after_top_scroll_up.top() - baseline_toolbar.top()).abs() <= px(0.5),
        "toolbar shifted when scrolling up at top: baseline={baseline_toolbar:?} after={after_top_scroll_up:?}"
    );
    assert!(
        after_top_scroll_up.bottom() <= header_after_up.top() + px(0.5),
        "toolbar overlapped list column headers after scrolling up: toolbar={after_top_scroll_up:?} header={header_after_up:?}"
    );

    // 2. Scroll down, then scroll back up past the top without moving the
    //    mouse cursor.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    let scrolled_toolbar = bounds_of(cx, "library-list-toolbar");
    assert!(
        scrolled_toolbar.top() < baseline_toolbar.top() - px(20.),
        "expected downward scroll to move toolbar up: baseline={baseline_toolbar:?} scrolled={scrolled_toolbar:?}"
    );

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(240.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    let returned_toolbar = bounds_of(cx, "library-list-toolbar");
    let returned_header = bounds_of(cx, "library-list-header");
    assert!(
        (returned_toolbar.top() - baseline_toolbar.top()).abs() <= px(0.5),
        "toolbar overshot below resting position when scrolling back up: baseline={baseline_toolbar:?} returned={returned_toolbar:?}"
    );
    assert!(
        returned_toolbar.bottom() <= returned_header.top() + px(0.5),
        "toolbar overlapped column headers after scrolling back up: toolbar={returned_toolbar:?} header={returned_header:?}"
    );

    // 3. Scroll down far past the bottom of a short list: the toolbar must
    //    stop at the list's clamped maximum scroll offset instead of jumping
    //    higher over the top row.
    let max_scroll = (items_h - viewport_h).max(px(0.));
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    let bottom_toolbar = bounds_of(cx, "library-list-toolbar");
    let bottom_header = bounds_of(cx, "library-list-header");
    let expected_shift = max_scroll.min(baseline_toolbar.top());
    assert!(
        (baseline_toolbar.top() - bottom_toolbar.top() - expected_shift).abs() <= px(1.5),
        "toolbar overshot on downward overscroll: baseline={baseline_toolbar:?} bottom={bottom_toolbar:?} max_scroll={max_scroll:?}"
    );
    assert!(
        bottom_toolbar.bottom() <= bottom_header.top() + px(0.5),
        "toolbar overlapped column headers after downward overscroll: toolbar={bottom_toolbar:?} header={bottom_header:?}"
    );
}

#[gpui_kit::test]
fn top_section_heading_aligns_with_header_actions_without_empty_gap(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    use irori_settings_schema::LibraryTopSection;

    let games: Vec<Arc<GameInfo>> = (1..=24)
        .map(|i| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: i.to_string(),
                    title: format!("Library Game {i:02}"),
                    is_installed: i <= 6,
                    installable: true,
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let _backend = start_with_games(cx, games);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.library_top_section = LibraryTopSection::RecentlyPlayed;
            app.ui.library_quick_controls = true;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            let mut u = (*l.user).clone();
            u.recent = (1..=3)
                .map(|i| GameId::new(Runner::Gog, i.to_string()).key())
                .collect();
            u.favourites = (1..=3)
                .map(|i| GameId::new(Runner::Gog, i.to_string()).key())
                .collect();
            l.user = Arc::new(u);
            cx.notify();
        });
    });

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    cx.update(|cx| view.update(cx, |v, cx| v.set_auto_layout_for_test(false, cx)));

    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let bounds_of = |cx: &mut TestAppContext, selector: &'static str| {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected {selector} to be rendered"))
    };

    // 1. Continue playing at scroll 0: eyebrow flush at top, banners
    //    immediately underneath, and actions always anchored inside the unified
    //    toolbar (zero teleporting on scroll).
    settle(cx);
    let heading = bounds_of(cx, "library-top-heading");
    let collapse = bounds_of(cx, "library-top-collapse");
    let actions = bounds_of(cx, "library-header-actions");
    let first_card = bounds_of(cx, "top-card:gog:1");
    let resting_toolbar = bounds_of(cx, "library-list-toolbar");
    assert!(
        heading.top() <= px(1.),
        "expected no empty header band above Continue playing heading, got {heading:?}"
    );
    assert!(
        collapse.top() >= heading.top() - px(0.5)
            && collapse.bottom() <= heading.bottom() + px(0.5),
        "expected collapse trigger inside Continue playing eyebrow: heading={heading:?} collapse={collapse:?}"
    );
    assert!(
        actions.top() >= resting_toolbar.top() - px(0.5)
            && actions.bottom() <= resting_toolbar.bottom() + px(0.5),
        "expected actions inside unified toolbar at scroll 0: toolbar={resting_toolbar:?} actions={actions:?}"
    );
    assert!(
        first_card.top() >= heading.bottom() - px(0.5)
            && first_card.top() - heading.bottom() <= px(8.),
        "expected banners immediately below Continue playing heading: heading={heading:?} card={first_card:?}"
    );

    // 2. Scroll past the Continue playing row: the sticky toolbar pins at the
    //    very top and keeps Refresh / Add at the exact same height.
    let wheel_pos = resting_toolbar.center();
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    settle(cx);
    let stuck_toolbar = bounds_of(cx, "library-list-toolbar");
    let stuck_actions = bounds_of(cx, "library-header-actions");
    assert!(
        stuck_toolbar.top() <= px(1.),
        "expected pinned toolbar at top edge with no empty band above: {stuck_toolbar:?}"
    );
    assert!(
        (stuck_toolbar.size.height - resting_toolbar.size.height).abs() <= px(1.),
        "pinning toolbar must not change height: resting={resting_toolbar:?} stuck={stuck_toolbar:?}"
    );
    assert!(
        stuck_actions.top() >= stuck_toolbar.top() - px(0.5)
            && stuck_actions.bottom() <= stuck_toolbar.bottom() + px(0.5),
        "expected actions inside pinned toolbar when scrolled: toolbar={stuck_toolbar:?} actions={stuck_actions:?}"
    );

    // 3. Scroll back to top: actions remain anchored inside the unified toolbar.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: wheel_pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(600.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    settle(cx);
    let returned_toolbar = bounds_of(cx, "library-list-toolbar");
    let returned_actions = bounds_of(cx, "library-header-actions");
    assert!(
        returned_actions.top() >= returned_toolbar.top() - px(0.5)
            && returned_actions.bottom() <= returned_toolbar.bottom() + px(0.5),
        "expected actions to stay inside unified toolbar after scrolling up: toolbar={returned_toolbar:?} actions={returned_actions:?}"
    );

    // 4. Favorites top section uses the same unified eyebrow, wide banners,
    //    and toolbar actions without an empty header band.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).library_top_section = LibraryTopSection::Favourites;
            cx.notify();
        });
    });
    settle(cx);
    let fav_heading = bounds_of(cx, "library-top-heading");
    let fav_toolbar = bounds_of(cx, "library-list-toolbar");
    let fav_actions = bounds_of(cx, "library-header-actions");
    let fav_card = bounds_of(cx, "top-card:gog:1");
    assert!(
        fav_heading.top() <= px(1.),
        "expected no empty header band above Favorites heading, got {fav_heading:?}"
    );
    assert!(
        fav_card.top() >= fav_heading.bottom() - px(0.5),
        "expected Favorites wide banner below eyebrow: heading={fav_heading:?} card={fav_card:?}"
    );
    assert!(
        fav_actions.top() >= fav_toolbar.top() - px(0.5)
            && fav_actions.bottom() <= fav_toolbar.bottom() + px(0.5),
        "expected actions inside unified toolbar for Favorites: toolbar={fav_toolbar:?} actions={fav_actions:?}"
    );
    assert!(
        (fav_actions.right() - actions.right()).abs() <= px(1.),
        "expected Favorites toolbar actions pinned to right edge: continue={actions:?} fav={fav_actions:?}"
    );

    // 5. Continue playing with view tabs disabled still keeps actions inside
    //    the unified toolbar without an extra header band.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.library_top_section = LibraryTopSection::RecentlyPlayed;
            app.ui.library_quick_controls = false;
            cx.notify();
        });
    });
    settle(cx);
    let no_tabs_heading = bounds_of(cx, "library-top-heading");
    let no_tabs_toolbar = bounds_of(cx, "library-list-toolbar");
    let no_tabs_actions = bounds_of(cx, "library-header-actions");
    assert!(
        no_tabs_heading.top() <= px(1.),
        "expected no empty header band when tabs are off, got {no_tabs_heading:?}"
    );
    assert!(
        no_tabs_actions.top() >= no_tabs_toolbar.top() - px(0.5)
            && no_tabs_actions.bottom() <= no_tabs_toolbar.bottom() + px(0.5),
        "expected actions inside unified toolbar when tabs are off: toolbar={no_tabs_toolbar:?} actions={no_tabs_actions:?}"
    );

    // 6. Top section disabled keeps the standard compact header layout.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.library_top_section = LibraryTopSection::Disabled;
            app.ui.library_quick_controls = true;
            cx.notify();
        });
    });
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-top-heading").is_none());
    }
    let disabled_actions = bounds_of(cx, "library-header-actions");
    assert!(
        disabled_actions.top() <= px(24.),
        "expected header actions in top tabs row when top section is off: {disabled_actions:?}"
    );
}

#[gpui_kit::test]
fn ctrl_h_toggles_hidden_games_and_respects_pin_lock(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    let backend = start(cx);
    let hidden_game = GameId::new(Runner::Gog, "3");
    backend.userdata.set_hidden(&hidden_game, true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cx.read(|cx| {
        models(cx)
            .library
            .read(cx)
            .user
            .hidden
            .contains(&hidden_game.key())
    }) {
        assert!(
            Instant::now() < deadline,
            "hidden game update never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let titles = |cx: &mut TestAppContext| -> Vec<String> {
        cx.read(|cx| {
            view.read(cx)
                .visible_games()
                .iter()
                .map(|g| g.title.clone())
                .collect()
        })
    };

    draw(cx);
    cx.update_window(window, |_, window, cx| {
        view.read(cx).grid_focus_handle().focus(window, cx);
    })
    .unwrap();
    draw(cx);

    // Hidden games are excluded by default.
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Hide));
    assert!(!titles(cx).contains(&"Hades".to_string()));

    // Ctrl+H reveals hidden games alongside the rest of the library.
    cx.simulate_keystrokes(window, "ctrl-h");
    draw(cx);
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Show));
    assert!(titles(cx).contains(&"Hades".to_string()));
    assert!(titles(cx).contains(&"Alan Wake".to_string()));

    // Ctrl+H again hides them immediately.
    cx.simulate_keystrokes(window, "ctrl-h");
    draw(cx);
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Hide));
    assert!(!titles(cx).contains(&"Hades".to_string()));

    // From Only hidden, Ctrl+H also returns directly to Hide.
    cx.update_window(window, |_, window, cx| {
        crate::set_hidden_mode(crate::HiddenMode::Only, window, cx);
    })
    .unwrap();
    draw(cx);
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Only));
    assert_eq!(titles(cx), ["Hades"]);

    cx.simulate_keystrokes(window, "ctrl-h");
    draw(cx);
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Hide));
    assert!(!titles(cx).contains(&"Hades".to_string()));

    // When a PIN locks hidden games, Ctrl+H opens the unlock dialog instead
    // of revealing them.
    backend
        .set_hidden_pin(None, Some("1234"))
        .expect("PIN saved");
    backend.lock_hidden();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cx.read(irori_ui_dialogs::hidden_lock::locked) {
        assert!(Instant::now() < deadline, "hidden lock never arrived");
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
    draw(cx);
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Hide));
    assert!(
        !cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    );

    cx.simulate_keystrokes(window, "ctrl-h");
    draw(cx);
    assert!(
        cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap(),
        "Ctrl+H must prompt for the PIN when hidden games are locked"
    );
    assert_eq!(cx.read(crate::hidden_mode), Some(crate::HiddenMode::Hide));
    assert!(!titles(cx).contains(&"Hades".to_string()));
}

#[gpui_kit::test]
fn viewer_mode_hides_card_play_and_space_opens_game_page(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);

    // Focus the grid and move to Celeste (`gog:2`, installed).
    cx.update_window(window, |_, window, cx| {
        let grid = view.read(cx).grid_focus_handle();
        grid.focus(window, cx);
    })
    .unwrap();
    draw(cx);
    cx.simulate_keystrokes(window, "down right");
    draw(cx);
    let celeste = GameId::new(Runner::Gog, "2");
    assert_eq!(
        cx.read(|cx| view.read(cx).focused_game().cloned()),
        Some(celeste.clone())
    );

    // Outside Viewer mode, the focused installed card shows its Play primary CTA.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("tile-primary:gog:2").is_some(),
            "Play button should render on focused installed card outside Viewer mode"
        );
    }

    // Turn on Viewer mode: the Play button disappears immediately.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.viewer_mode = true;
            cx.notify();
        });
    });
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("tile-primary:gog:2").is_none(),
            "Play button must be hidden on card in Viewer mode"
        );
    }

    // Pressing Space on the focused game in Viewer mode opens the Game Page instead of launching.
    cx.simulate_keystrokes(window, "space");
    draw(cx);
    assert_eq!(
        cx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Game(celeste)
    );
}

#[gpui_kit::test]
fn display_popover_unifies_browse_and_focus_and_resets_active_tab(cx: &mut TestAppContext) {
    use crate::views::{TabKey, saved_views};
    use irori_settings_schema::settings::{FocusSidebarMode, LibraryLayout};

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Open Display popover: top strip offers direct Grid | List | Focus modes.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-look-trigger")
            .expect("Display trigger");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-layout-grid").is_some());
        assert!(vcx.debug_bounds("look-layout-list").is_some());
        assert!(vcx.debug_bounds("look-mode-focus").is_some());
        let cards_tab = vcx
            .debug_bounds("look-tab-cards")
            .expect("Cards tab visible in Grid mode");
        vcx.simulate_click(cards_tab.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("look-cards-preview").is_some(),
            "Cards tab must render live mini-card preview"
        );
        let list_btn = vcx
            .debug_bounds("look-layout-list")
            .expect("Top List mode button");
        vcx.simulate_click(list_btn.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).layout_for_test()),
        LibraryLayout::List
    );

    // Switch to Focus, then switch Focus sidebar to List: Row style is gone and Cards tab hides.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("look-tab-cards").is_none(),
            "Cards tab must hide in List mode"
        );
        let focus_btn = vcx
            .debug_bounds("look-mode-focus")
            .expect("Focus mode button");
        vcx.simulate_click(focus_btn.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).layout_for_test()),
        LibraryLayout::Focus
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-tab-cards").is_some());
        let sidebar_list = vcx
            .debug_bounds("look-focus-sidebar-list")
            .expect("Focus List sidebar style");
        vcx.simulate_click(sidebar_list.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("look-section-focus-list-lines").is_none(),
            "Row style control must be removed"
        );
        assert!(
            vcx.debug_bounds("look-tab-cards").is_none(),
            "Cards tab must hide in Focus List mode"
        );
        // Switching directly to List from the 3-mode top strip activates List.
        let list_btn = vcx
            .debug_bounds("look-layout-list")
            .expect("List mode button");
        vcx.simulate_click(list_btn.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).layout_for_test()),
        LibraryLayout::List
    );

    // Reset clears active tab's visual overrides and restores default Grid layout.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let reset = vcx
            .debug_bounds("library-look-reset")
            .expect("Reset button");
        vcx.simulate_click(reset.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).layout_for_test()),
        LibraryLayout::Grid
    );
    let tab_prefs = cx.update(|cx| {
        saved_views(cx)
            .read(cx)
            .views()
            .prefs_for(&TabKey::All)
            .cloned()
    });
    assert!(
        tab_prefs.as_ref().is_none_or(
            |p| p.layout.is_none() && p.focus_sidebar_mode != Some(FocusSidebarMode::List)
        ),
        "Reset must clear per-tab visual overrides, got {tab_prefs:?}"
    );
}

#[gpui_kit::test]
fn filters_popover_tabs_and_quick_filters_toggle_criteria(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let trigger = vcx
            .debug_bounds("library-filters-trigger")
            .expect("Filters trigger");
        vcx.simulate_click(trigger.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("filters-tab-filters").is_some());
        assert!(vcx.debug_bounds("filters-tab-sort").is_some());
        // Quick filters (Favorites, Works offline) sit promoted directly at top.
        assert!(vcx.debug_bounds("filter-quick-favourites").is_some());
        assert!(
            vcx.debug_bounds("filter-quick-updates").is_none(),
            "Has updates stays hidden when no updates are pending"
        );
        // Removed sections stay out of the primary popover.
        assert!(vcx.debug_bounds("platform-0").is_none());
        assert!(vcx.debug_bounds("filter-section-modes").is_none());
        assert!(vcx.debug_bounds("filter-section-controller").is_none());
        assert!(vcx.debug_bounds("filter-section-genre").is_none());
        assert!(vcx.debug_bounds("filter-quick-hide-third-party").is_none());
        // Hide missing sits directly in Filter by when an installed game is missing.
        assert!(
            vcx.debug_bounds("filter-quick-hide-missing").is_some(),
            "Hide missing appears when an installed game's files are missing (Hades fixture)"
        );
        // Clicking Tags opens the rich drill-down view (library + POPULAR_TAGS).
        let tags_pill = vcx
            .debug_bounds("filter-facet-tags")
            .expect("Tags facet pill rendered");
        let store = vcx
            .debug_bounds("filter-facet-store")
            .expect("Store filter");
        assert_eq!(store.top(), tags_pill.top());
        assert!(store.right() < tags_pill.left());
        assert!((store.size.width - tags_pill.size.width).abs() <= px(1.));
        vcx.simulate_click(tags_pill.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("library-filters-drilldown").is_some());
        assert!(vcx.debug_bounds("filter-drill-prefix-chip").is_some());
        assert!(
            vcx.debug_bounds("drill-tag-action").is_some(),
            "POPULAR_TAGS are offered in the Tags drill-down"
        );
        let back = vcx
            .debug_bounds("filter-drill-back")
            .expect("Drill-down back button");
        vcx.simulate_click(back.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let offline = vcx
            .debug_bounds("filter-quick-offline")
            .expect("Works offline quick filter");
        vcx.simulate_click(offline.center(), Default::default());
    }
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).filter(cx).offline_only));

    // Play status is directly open with semantic icon pills and uses single-select:
    // picking a second status replaces the first, clicking active clears it.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let playing = vcx
            .debug_bounds("play-status-Playing")
            .expect("Playing status chip directly visible");
        vcx.simulate_click(playing.center(), Default::default());
    }
    settle(cx);
    assert_eq!(cx.read(|cx| view.read(cx).filter(cx).statuses.len()), 1);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let beaten = vcx
            .debug_bounds("play-status-Beaten")
            .expect("Beaten status chip");
        vcx.simulate_click(beaten.center(), Default::default());
    }
    settle(cx);
    {
        let statuses = cx.read(|cx| view.read(cx).filter(cx).statuses.clone());
        assert_eq!(statuses.len(), 1);
        assert!(statuses.contains(&irori_services::EffectiveStatus::Beaten));
    }
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let beaten = vcx
            .debug_bounds("play-status-Beaten")
            .expect("Beaten status chip");
        vcx.simulate_click(beaten.center(), Default::default());
    }
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).filter(cx).statuses.is_empty()));

    // Global Reset clears BOTH active filters and custom sort/group in one click.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let sort_tab = vcx
            .debug_bounds("filters-tab-sort")
            .expect("Sort & Group tab");
        vcx.simulate_click(sort_tab.center(), Default::default());
    }
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let playtime = vcx
            .debug_bounds("sort-opt-Playtime")
            .expect("Playtime sort pill");
        vcx.simulate_click(playtime.center(), Default::default());
    }
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).filter(cx).sort),
        irori_services::LibrarySort::Playtime
    );
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let reset_all = vcx
            .debug_bounds("filter-reset")
            .expect("Global Reset button");
        vcx.simulate_click(reset_all.center(), Default::default());
    }
    settle(cx);
    let f = cx.read(|cx| view.read(cx).filter(cx));
    assert_eq!(f.sort, irori_services::LibrarySort::default());
    assert_eq!(f.group, crate::filter::Grouping::None);
    assert!(
        !f.offline_only,
        "Global Reset must clear active filters alongside sort & group"
    );
}

#[test]
fn release_years_extracts_newest_first_filters_and_resets() {
    use crate::filter::{ViewFilter, present_release_years};
    let mut a = (*crate::filter::tests::game(Runner::Steam, "1", "Alpha", true)).clone();
    a.release_date = Some("2022-05-01".into());
    let mut b = (*crate::filter::tests::game(Runner::Steam, "2", "Beta", true)).clone();
    b.release_date = Some("2025-11-12".into());
    let mut c = (*crate::filter::tests::game(Runner::Steam, "3", "Gamma", true)).clone();
    c.release_date = None;
    let snap = crate::filter::tests::snapshot(vec![
        std::sync::Arc::new(a),
        std::sync::Arc::new(b),
        std::sync::Arc::new(c),
    ]);
    assert_eq!(present_release_years(&snap), vec![2025, 2022]);

    let mut f = ViewFilter::default();
    f.release_years.insert(2025);
    assert_eq!(f.active_count(), 1);
    let mut filtered = crate::filter::FilteredGames::default();
    let shown = filtered.get_in(
        &f,
        &[Runner::Steam],
        &snap,
        &std::sync::Arc::new(irori_services::UserData::default()),
        &Default::default(),
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "Beta");

    f.reset_filters();
    assert!(f.release_years.is_empty());
}

#[gpui_kit::test]
fn edit_tabs_overflow_delete_removes_collection(cx: &mut TestAppContext) {
    use irori_services::{Match, Rule, SmartCategory};

    let backend = start(cx);
    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    let col = SmartCategory::new(
        "Story Rich",
        Match::Any,
        vec![Rule::Tags {
            tags: vec!["Story Rich".into()],
        }],
        vec![],
    );
    let col_id = backend.userdata.save_smart_category(Some("s-story"), col);
    settle(cx);

    // 1. Activate the collection tab so its inline overflow menu (`…`) renders.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let tab = vcx
            .debug_bounds("collection-tab:s-story")
            .expect("collection tab rendered");
        vcx.simulate_click(tab.center(), Default::default());
    }
    settle(cx);

    // 2. Open the collection's inline overflow menu (`…`).
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let more = vcx
            .debug_bounds("collection-tab-more:s-story")
            .expect("inline overflow menu button rendered");
        vcx.simulate_click(more.center(), Default::default());
    }
    settle(cx);

    // 3. Click Delete inside the overflow menu.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let banner = vcx
            .debug_bounds("collection-context-banner")
            .expect("collection banner");
        assert_eq!(banner.size.width, vcx.update(|w, _| w.rem_size() * 20.));
        let delete = vcx
            .debug_bounds("collection-tab-delete:s-story")
            .expect("Delete item rendered inside overflow menu");
        vcx.simulate_click(delete.center(), Default::default());
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        settle(cx);
        let exists = cx.read(|cx| {
            models(cx)
                .library
                .read(cx)
                .user
                .smart_categories
                .contains_key(&col_id)
        });
        if !exists || std::time::Instant::now() >= deadline {
            assert!(
                !exists,
                "clicking Delete in Edit tabs overflow menu must remove the collection"
            );
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn open_with_status_before_library_mount_applies_filter_on_first_mount(cx: &mut TestAppContext) {
    let _backend = start(cx);
    // Call Backlog -> Library status jump before LibraryView has ever mounted.
    cx.update(|cx| {
        assert!(crate::active_filters(cx).is_none());
        crate::open_with_status(irori_services::EffectiveStatus::PlanToPlay, cx);
    });
    let (_window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1200.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("library window opens");
    cx.run_until_parked();
    let statuses = cx.read(|cx| {
        crate::active_filters(cx)
            .expect("filters active after mount")
            .read(cx)
            .filter()
            .statuses
            .clone()
    });
    assert_eq!(
        statuses,
        [irori_services::EffectiveStatus::PlanToPlay].into(),
        "open_with_status queued before LibraryView mount must apply on first mount"
    );
}

#[gpui_kit::test]
fn game_context_banner_stays_in_popup(cx: &mut TestAppContext) {
    use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use irori_ui::components::context_game::{MENU_WIDTH_REM, game_identity};
    let _backend = start(cx);
    for (scale, title) in [
        (
            18.,
            "Batman™ Arkham City - Game of the Year Edition".to_owned(),
        ),
        (24., "W".repeat(120)),
        (16., "Hades".to_owned()),
    ] {
        let game = Arc::new(
            GameInfo {
                title,
                runner: Some(Runner::Gog),
                app_name: "example".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let (window, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                    let images = irori_ui::art::LruImageCache::new(4, cx);
                    w.set_rem_size(px(scale));
                    let width = w.rem_size() * MENU_WIDTH_REM;
                    let menu = PopupMenu::build(w, cx, |menu, _, _| {
                        menu.min_w(width)
                            .max_w(width)
                            .item(
                                PopupMenuItem::element(move |w, cx| {
                                    game_identity(
                                        &game,
                                        "Steam · 4 min".into(),
                                        gpui_kit::transparent_black(),
                                        &images,
                                        width,
                                        w,
                                        cx,
                                    )
                                })
                                .disabled(true),
                            )
                            .item(PopupMenuItem::new("Play").icon(gpui_kit::assets::IconName::Play))
                    });
                    cx.new(|_| TestPopup(menu))
                })
            })
            .unwrap();
        struct TestPopup(Entity<PopupMenu>);
        impl gpui_kit::Render for TestPopup {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                div().flex().items_start().child(
                    div()
                        .debug_selector(|| "menu-box".into())
                        .child(self.0.clone()),
                )
            }
        }
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        let banner = v.debug_bounds("context-banner").unwrap();
        let menu = v.debug_bounds("menu-box").unwrap();
        assert!(
            (banner.left() - menu.left()).abs() <= px(1.)
                && (banner.right() - menu.right()).abs() <= px(1.)
                && (banner.top() - menu.top()).abs() <= px(1.),
            "{banner:?} vs {menu:?}"
        );
    }
}

#[gpui_kit::test]
fn compact_portrait_tile_play_button_never_truncates(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::{CoverShape, Density, LibraryLayout};

    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1400.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };

    // Celeste (`gog:2`) is installed so its hover primary action is "Play".
    let celeste = GameId::new(Runner::Gog, "2");
    settle(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.show_layout_for_test(LibraryLayout::Grid, cx);
            v.set_cover_shape(CoverShape::Portrait, cx);
            v.hover_for_test(&celeste, true, cx);
        });
    });

    // 1. Default and compact (~9 rem) tiles fit "Play" cleanly without truncation.
    for tile_size in [11.0_f32, 9.0_f32] {
        cx.update(|cx| view.update(cx, |v, cx| v.set_tile_size(tile_size, cx)));
        settle(cx);
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let unclipped_play = vcx.update(|window, _| {
            let label = irori_ui::i18n::t("library.command.play");
            let font_size = window.rem_size() * 0.875;
            let run = window.text_style().to_run(label.len());
            window
                .text_system()
                .shape_line(label, font_size, &[run], None)
                .width
        });
        let primary = vcx
            .debug_bounds("tile-primary:gog:2")
            .expect("hovered tile renders Play button");
        let label = vcx
            .debug_bounds("tile-primary-label:gog:2")
            .expect("Play label should render on default/9-rem portrait tile");
        let more = vcx
            .debug_bounds("tile-more-wrap:gog:2")
            .expect("hovered tile renders more button");
        assert!(
            label.size.width >= unclipped_play - px(0.5),
            "tile_size={tile_size}: Play label ({:?}) must not truncate below ({unclipped_play:?})",
            label.size.width
        );
        assert!(
            primary.right() <= more.left() + px(1.0),
            "tile_size={tile_size}: Play ({primary:?}) must not overlap more button ({more:?})"
        );
    }

    // 2. Minimum compact portrait tile (MIN_TILE_REM + Compact density) switches
    // gracefully to an icon-only pill with tooltip instead of showing `▶ …`.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.density = Density::Compact;
            cx.notify();
        });
        view.update(cx, |v, cx| v.set_tile_size(crate::grid::MIN_TILE_REM, cx));
    });
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let primary = vcx
            .debug_bounds("tile-primary:gog:2")
            .expect("minimum portrait tile still renders icon-only Play button");
        let more = vcx
            .debug_bounds("tile-more-wrap:gog:2")
            .expect("minimum portrait tile renders more button");
        assert!(
            vcx.debug_bounds("tile-primary-label:gog:2").is_none(),
            "minimum compact portrait tile must use icon-only Play pill instead of truncating to `▶ …`"
        );
        assert!(
            primary.right() <= more.left() + px(1.0),
            "icon-only Play ({primary:?}) must sit beside more button ({more:?})"
        );
        assert!(
            (f32::from(primary.size.height) - f32::from(more.size.height)).abs() <= 3.0,
            "icon-only Play height ({:?}) should stay aligned with more button ({:?})",
            primary.size.height,
            more.size.height
        );
    }

    // 3. A longer label ("Install" on `gog:1`, 7 chars like German "Spielen")
    // also switches to icon-only on a narrow compact tile instead of truncating.
    let alan = GameId::new(Runner::Gog, "1");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.hover_for_test(&celeste, false, cx);
            v.hover_for_test(&alan, true, cx);
        });
    });
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("tile-primary:gog:1").is_some());
        assert!(
            vcx.debug_bounds("tile-primary-label:gog:1").is_none(),
            "narrow compact tile must hide longer Install label instead of truncating"
        );
    }
}

#[gpui_kit::test]
fn drawer_game_switch_preserves_slot_identity_and_shares_panel_image_cache(
    cx: &mut TestAppContext,
) {
    use gpui_kit::EntityId;
    use std::sync::Mutex;

    let _backend = start(cx);
    type PanelCalls = Arc<Mutex<Vec<(GameId, Option<EntityId>)>>>;
    let recorded: PanelCalls = Arc::new(Mutex::new(Vec::new()));
    let recorded_hook = Arc::clone(&recorded);
    cx.update(|cx| {
        cx.set_global(irori_ui::hooks::Hooks {
            game_panel: Some(Arc::new(move |id, _panel, cache, _window, cx| {
                recorded_hook
                    .lock()
                    .unwrap()
                    .push((id, cache.as_ref().map(gpui_kit::Entity::entity_id)));
                cx.new(|_| gpui_kit::Empty).into()
            })),
            ..Default::default()
        });
    });

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    let game = |app: &str| GameId::new(Runner::Gog, app);
    let click = |cx: &mut TestAppContext, app_id: &str| {
        cx.update_window(window, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.click_for_test(&game(app_id), Default::default(), 1, w, cx)
            });
        })
        .unwrap();
        draw(cx);
    };

    // Opening the drawer on game 1 mounts its slot with no leaving view.
    click(cx, "1");
    let (slot1_initial, leaving1) = cx.read(|cx| view.read(cx).panels.slot_ids_for_test());
    assert!(slot1_initial.is_some());
    assert!(leaving1.is_none());
    assert!(cx.read(|cx| view.read(cx).panels.has_image_cache_for_test()));

    // Switching to game 2 keeps game 1's exact slot ID as leaving (no remount).
    click(cx, "2");
    let (slot2_entering, leaving_after_switch) =
        cx.read(|cx| view.read(cx).panels.slot_ids_for_test());
    assert_eq!(
        leaving_after_switch, slot1_initial,
        "outgoing game must keep its original slot ElementId during crossfade"
    );
    assert!(slot2_entering.is_some());
    assert_ne!(slot2_entering, slot1_initial);

    // Wait for the leave settle timer (180 ms) to clear `leaving`; game 2's
    // slot ID must remain identical after settling.
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    draw(cx);
    let (slot2_settled, leaving_after_settle) =
        cx.read(|cx| view.read(cx).panels.slot_ids_for_test());
    assert_eq!(
        slot2_settled, slot2_entering,
        "incoming game must keep the exact same slot ElementId after leaving clears"
    );
    assert!(leaving_after_settle.is_none());

    // Both game panels reused the exact same bounded LruImageCache entity.
    let calls = recorded.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].1.is_some());
    assert_eq!(
        calls[0].1, calls[1].1,
        "embedded game panels must share one bounded LruImageCache"
    );

    // Closing the drawer drops the shared image cache so closed state holds 0 textures.
    cx.simulate_keystrokes(window, "escape");
    draw(cx);
    assert!(!cx.read(|cx| view.read(cx).panels.has_image_cache_for_test()));
}

fn write_test_rgba_png(path: &Path, width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xffff_ffff;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }
    fn adler32(bytes: &[u8]) -> u32 {
        let (mut a, mut b): (u32, u32) = (1, 0);
        for &byte in bytes {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_input = Vec::with_capacity(4 + data.len());
        crc_input.extend_from_slice(kind);
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    }

    let mut raw = Vec::with_capacity((height as usize) * (1 + (width as usize) * 4));
    for y in 0..height {
        raw.push(0); // filter type 0 (None)
        for x in 0..width {
            raw.extend_from_slice(&pixel(x, y));
        }
    }
    assert!(raw.len() <= u16::MAX as usize, "single stored zlib block");
    let len = raw.len() as u16;
    let mut zlib = Vec::with_capacity(2 + 5 + raw.len() + 4);
    zlib.extend_from_slice(&[0x78, 0x01, 0x01]); // CMF, FLG, final stored block
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png).expect("write test png");
}

#[gpui_kit::test]
fn emulated_physical_media_per_tab_rendering_preview_and_fallback(cx: &mut TestAppContext) {
    use crate::views::TabKey;

    struct MultiRunnerStore {
        runner: Runner,
        games: Vec<Arc<GameInfo>>,
    }
    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for MultiRunnerStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            Some(UserInfo {
                account_id: "1".into(),
                display_name: "Tester".into(),
            })
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("not supported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            bail!("not supported")
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            bail!("not supported")
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
            bail!("not supported")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            bail!("not supported")
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            bail!("not supported")
        }
    }

    let _guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    cx.executor().allow_parking();

    let media_dir = Paths::get().cache.join("test-physical-media");
    std::fs::create_dir_all(&media_dir).unwrap();
    let cart_path = media_dir.join("snes-cart.png");
    let disc_path = media_dir.join("ps1-disc.png");
    let opaque_path = media_dir.join("opaque.png");

    // Valid transparent cartridge cutout (transparent border, solid rectangle center).
    write_test_rgba_png(&cart_path, 16, 16, |x, y| {
        if (3..13).contains(&x) && (2..14).contains(&y) {
            [180, 180, 190, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    // Valid transparent disc cutout (transparent border, circular disc center).
    write_test_rgba_png(&disc_path, 16, 16, |x, y| {
        let dx = x as i32 - 8;
        let dy = y as i32 - 8;
        let d2 = dx * dx + dy * dy;
        if (4..=36).contains(&d2) {
            [210, 215, 230, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    // Invalid opaque PNG (no transparent border -> rejected by validate_and_trim_cutout).
    write_test_rgba_png(&opaque_path, 16, 16, |_, _| [100, 120, 140, 255]);

    let pc_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "pc-1".into(),
            title: "Celeste".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let cart_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "snes/zelda".into(),
            title: "A Link to the Past".into(),
            system: Some("snes".into()),
            is_installed: true,
            art_media: vec![cart_path.to_string_lossy().into_owned()],
            ..Default::default()
        }
        .finalize(),
    );
    let disc_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "ps1/ff7".into(),
            title: "Final Fantasy VII".into(),
            system: Some("ps1".into()),
            is_installed: true,
            art_media: vec![disc_path.to_string_lossy().into_owned()],
            ..Default::default()
        }
        .finalize(),
    );
    let empty_media_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "n64/empty".into(),
            title: "Mario 64".into(),
            system: Some("n64".into()),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let opaque_media_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "gba/opaque".into(),
            title: "Metroid Fusion".into(),
            system: Some("gba".into()),
            is_installed: true,
            art_media: vec![opaque_path.to_string_lossy().into_owned()],
            ..Default::default()
        }
        .finalize(),
    );

    let gog_store: DynStore = Arc::new(MultiRunnerStore {
        runner: Runner::Gog,
        games: vec![pc_game],
    });
    let emu_store: DynStore = Arc::new(MultiRunnerStore {
        runner: Runner::Emulation,
        games: vec![cart_game, disc_game, empty_media_game, opaque_media_game],
    });
    let backend =
        Backend::start_for_tests(move |_, _| vec![gog_store, emu_store]).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let len = cx.read(|cx| models(cx).library.read(cx).snapshot.len());
        if len == 5 {
            break;
        }
        assert!(Instant::now() < deadline, "library never loaded ({len}/5)");
        std::thread::sleep(Duration::from_millis(10));
    }

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    settle(cx);

    // Default is OFF on All tab.
    assert!(!cx.read(|cx| view.read(cx).current_emulated_physical_media()));
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("tile-physical-media:emulation:snes/zelda")
                .is_none()
        );
    }

    // Switch to Emulated tab (ungrouped so all 4 systems render in row 0) and
    // enable physical media covers ONLY on Emulated.
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.apply_tab(TabKey::Emulated, Some(w), cx);
            v.update_filter(|f| f.group = crate::filter::Grouping::None, cx);
            v.set_emulated_physical_media(true, cx);
            v.open_look_popover(cx);
        });
    })
    .unwrap();
    settle(cx);

    // Click the Cards tab inside Display popover.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let cards_tab = vcx
            .debug_bounds("look-tab-cards")
            .expect("Cards tab rendered");
        vcx.simulate_click(cards_tab.center(), Default::default());
    }

    // Wait for ArtStore background physical cutout resolution and redraw.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(cx);
        let (cart_ok, disc_ok, prev_ok, row_ok, tile_ok) = {
            let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
            (
                vcx.debug_bounds("tile-physical-media:emulation:snes/zelda")
                    .is_some(),
                vcx.debug_bounds("tile-physical-media:emulation:ps1/ff7")
                    .is_some(),
                vcx.debug_bounds("look-cards-preview-physical").is_some(),
                vcx.debug_bounds("look-physical-media-row").is_some(),
                vcx.debug_bounds("tile:emulation:snes/zelda").is_some(),
            )
        };
        if cart_ok && disc_ok && prev_ok {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out: cart_ok={cart_ok} disc_ok={disc_ok} prev_ok={prev_ok} row_ok={row_ok} tile_ok={tile_ok}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    // Verify Cards tab switch row is visible, valid cartridge + disc render cutouts,
    // and empty/opaque art_media fall back silently to standard GameCover.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("look-physical-media-row").is_some());
        assert!(vcx.debug_bounds("tile:emulation:n64/empty").is_some());
        assert!(
            vcx.debug_bounds("tile-physical-media:emulation:n64/empty")
                .is_none()
        );
        assert!(vcx.debug_bounds("tile:emulation:gba/opaque").is_some());
        assert!(
            vcx.debug_bounds("tile-physical-media:emulation:gba/opaque")
                .is_none()
        );
    }

    // Switching back to All tab keeps emulated_physical_media OFF (per-tab isolation).
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| v.apply_tab(TabKey::All, Some(w), cx));
    })
    .unwrap();
    settle(cx);
    assert!(!cx.read(|cx| view.read(cx).current_emulated_physical_media()));
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("tile-physical-media:emulation:snes/zelda")
                .is_none()
        );
        assert!(vcx.debug_bounds("tile-physical-media:gog:pc-1").is_none());
    }

    // Returning to Emulated tab restores physical media ON.
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |v, cx| v.apply_tab(TabKey::Emulated, Some(w), cx));
    })
    .unwrap();
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).current_emulated_physical_media()));
}

#[gpui_kit::test]
fn cards_tab_hides_physical_media_toggle_without_emulated_games(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            cx.update_window(window, |_, w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    cx.update(|cx| view.update(cx, |v, cx| v.open_look_popover(cx)));
    settle(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        let cards_tab = vcx
            .debug_bounds("look-tab-cards")
            .expect("Cards tab rendered");
        vcx.simulate_click(cards_tab.center(), Default::default());
    }
    settle(cx);
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    assert!(vcx.debug_bounds("look-cards-preview").is_some());
    assert!(
        vcx.debug_bounds("look-physical-media-row").is_none(),
        "non-emulation libraries should not show the physical media toggle"
    );
}

#[gpui_kit::test]
fn library_smooth_scroll_preserves_viewport_and_glides_on_discrete_wheel(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    use irori_settings_schema::settings::LibraryLayout;

    let games: Vec<Arc<GameInfo>> = (1..=40)
        .map(|i| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: i.to_string(),
                    title: format!("Game {i:02}"),
                    is_installed: i % 2 == 0,
                    installable: true,
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let _backend = start_with_games(cx, games);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(820.), px(380.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");

    let draw = |cx: &mut TestAppContext| {
        for _ in 0..2 {
            cx.update_window(window, |_, w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let scroll = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).scroll_state());
    let next_frame = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, w, cx| w.simulate_next_frame(cx))
            .unwrap()
    };

    // Verify SmoothScroll::wrap preserves VirtualList flex height across Grid, List, and Focus.
    for layout in [
        LibraryLayout::Grid,
        LibraryLayout::List,
        LibraryLayout::Focus,
    ] {
        cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(layout, cx)));
        draw(cx);
        let (_, content, items, viewport) = scroll(cx);
        assert!(
            viewport > px(150.),
            "layout {layout:?} collapsed viewport height: {viewport:?}"
        );
        assert!(
            content > viewport && (content - items).abs() < px(1.),
            "layout {layout:?} lost scrollable content height: content={content:?}, items={items:?}, viewport={viewport:?}"
        );
    }

    // Return to List layout and flush the one-shot `content_in` fade before testing scroll frames.
    cx.update(|cx| view.update(cx, |v, cx| v.show_layout_for_test(LibraryLayout::List, cx)));
    draw(cx);
    std::thread::sleep(Duration::from_millis(180));
    while next_frame(cx) > 0 {
        draw(cx);
    }
    assert_eq!(next_frame(cx), 0, "idle library must schedule zero frames");

    let col_bounds = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-grid-column")
            .expect("library grid column rendered")
    };
    let list_center = col_bounds.center();

    // Discrete wheel notch (ScrollDelta::Lines) must not teleport immediately, and must glide.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: list_center,
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    assert_eq!(
        scroll(cx).0,
        px(0.),
        "discrete notch must defer motion to smooth animation frames"
    );
    std::thread::sleep(Duration::from_millis(25));
    assert!(
        next_frame(cx) > 0,
        "discrete notch must schedule smooth scroll frame"
    );
    draw(cx);
    let mid = scroll(cx).0;
    assert!(
        mid > px(0.),
        "smooth scroll must advance offset after first tick: {mid:?}"
    );

    // Pixel delta (trackpad / MiddleScroll) cancels the active glide and applies immediately.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: list_center,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    let after_pixels = scroll(cx).0;
    assert!(
        (after_pixels - (mid + px(40.))).abs() < px(1.5),
        "pixel delta must apply immediately without double-smoothing: mid={mid:?} after={after_pixels:?}"
    );
    // Drain the cancelled pending callback and verify zero further frames remain.
    let _ = next_frame(cx);
    draw(cx);
    assert_eq!(
        next_frame(cx),
        0,
        "pixel delta must leave zero active smooth-scroll frames"
    );

    // Keyboard PageDown cancels an active wheel glide cleanly (offset must not keep gliding).
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: list_center,
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    cx.update_window(window, |_, w, cx| {
        let focus = view.read(cx).grid_focus_handle();
        w.focus(&focus, cx);
        w.dispatch_action(Box::new(crate::SelectPageDown), cx);
    })
    .unwrap();
    draw(cx);
    let after_page_down = scroll(cx).0;
    std::thread::sleep(Duration::from_millis(25));
    let _ = next_frame(cx);
    draw(cx);
    assert_eq!(
        scroll(cx).0,
        after_page_down,
        "SelectPageDown must cancel active smooth-scroll glide without further drift"
    );

    // With reduce_motion enabled, discrete Lines wheel jumps immediately with zero frames.
    cx.update(|cx| cx.set_reduce_motion(true));
    draw(cx);
    let before_reduced = scroll(cx).0;
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: list_center,
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    assert!(
        scroll(cx).0 > before_reduced,
        "reduce_motion must still scroll immediately on discrete wheel"
    );
    assert_eq!(
        next_frame(cx),
        0,
        "reduce_motion must schedule zero smooth-scroll frames"
    );
}

#[gpui_kit::test]
fn library_smooth_scroll_passes_horizontal_wheel_over_shelves_and_respects_popovers(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Modifiers, ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    use irori_settings_schema::LibraryTopSection;

    let games: Vec<Arc<GameInfo>> = (1..=48)
        .map(|i| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: i.to_string(),
                    title: format!("Shelf Game {i:02}"),
                    is_installed: i % 2 == 0,
                    installable: true,
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let _backend = start_with_games(cx, games);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).library_top_section = LibraryTopSection::RecentlyPlayed;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            let mut u = (*l.user).clone();
            let key = GameId::new(Runner::Gog, "2").key();
            if !u.recent.contains(&key) {
                u.recent.insert(0, key);
            }
            l.user = Arc::new(u);
            cx.notify();
        });
    });

    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1920.), px(1032.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LibraryView::new(window, cx)),
            )
        })
        .expect("window opens");

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let next_frame = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, w, cx| w.simulate_next_frame(cx))
            .unwrap()
    };

    draw(cx);
    draw(cx);
    std::thread::sleep(Duration::from_millis(180));
    while next_frame(cx) > 0 {
        draw(cx);
    }

    // Horizontal wheel & Shift+Wheel over the top shelf must pass through without starting a vertical glide.
    let top_heading = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-top-heading")
            .expect("top shelf heading rendered")
    };
    for modifiers in [
        Modifiers::default(),
        Modifiers {
            shift: true,
            ..Default::default()
        },
    ] {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: top_heading.center(),
            delta: ScrollDelta::Lines(point(-3.0, 0.0)),
            modifiers,
            touch_phase: TouchPhase::Moved,
        });
    }
    assert_eq!(cx.read(|cx| view.read(cx).scroll_state()).0, px(0.));
    assert_eq!(
        next_frame(cx),
        0,
        "horizontal wheel / Shift+Wheel must not trigger vertical smooth scroll"
    );

    // Open Filters popover: discrete wheel inside it keeps it open and does not glide the list.
    let trigger = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-filters-trigger")
            .expect("filters trigger rendered")
    };
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_click(trigger.center(), Default::default());
    }
    draw(cx);
    let panel = {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.debug_bounds("library-filters-panel")
            .expect("filters popover opened")
    };
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: panel.center(),
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-filters-panel").is_some(),
            "discrete wheel inside occluded Filters popover must keep it open"
        );
    }

    // Discrete wheel outside the popover dismisses it cleanly and starts the list glide.
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_event(ScrollWheelEvent {
            position: point(px(1500.), px(700.)),
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        });
    }
    draw(cx);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds("library-filters-panel").is_none(),
            "discrete wheel on library list must dismiss Filters popover"
        );
    }
    assert!(
        next_frame(cx) > 0,
        "discrete wheel on library list must start smooth scroll glide"
    );
}
