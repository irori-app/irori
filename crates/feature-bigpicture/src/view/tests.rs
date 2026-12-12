//! Big Picture driven end to end in a test window over an in-memory store:
//! keyboard and gamepad actions through Home, the Library tab's chips and
//! search, a game's page, the quick menu and the uninstall question, and
//! mouse clicks on covers. A fake power system stands in for the computer,
//! so the power menu never asks the real one.

use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use futures::future::BoxFuture;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    px, size,
};
use irori_core::{
    DynStore, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs,
    Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_ui::models;

use super::tile::CoverSlot;
use super::{BigPictureView, LibraryFocus, Overlay, Tab};
use crate::gamepad;
use crate::model::{GameAction, MenuItem, PagePaneTab, PageRow, RowKind, Sort, StatusFilter};

struct FakeStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store for FakeStore {
    fn runner(&self) -> Runner {
        self.runner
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
        bail!("unsupported")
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
        Ok(InstallInfo::default())
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("unsupported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("unsupported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("unsupported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("unsupported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("unsupported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unsupported")
    }
}

/// A computer that allows `offers` and records what it was asked to do.
#[derive(Default)]
pub(crate) struct FakePower {
    offers: Vec<PowerAction>,
    done: parking_lot::Mutex<Vec<PowerAction>>,
}

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        let offers = self.offers.iter().map(|a| (*a, Permission::Yes)).collect();
        Box::pin(async move { offers })
    }

    fn perform(&self, action: PowerAction) -> BoxFuture<'_, Result<()>> {
        self.done.lock().push(action);
        Box::pin(async { Ok(()) })
    }
}

fn game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            is_installed: installed,
            installable: true,
            ..Default::default()
        }
        .finalize(),
    )
}

fn library() -> Vec<Arc<GameInfo>> {
    vec![
        game(Runner::Gog, "a", "Alpha", true),
        game(Runner::Gog, "b", "Bravo", false),
        game(Runner::Legendary, "c", "Charlie", true),
    ]
}

/// Serializes tests that remove the shared `bigpicture-welcome-done` marker
/// against parallel tests that open `BigPictureView` expecting it to exist.
static WELCOME_MARKER_LOCK: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

/// Serializes tests that mutate shared on-disk `userdata.json` (favourites or
/// user collections) against parallel tests loading `UserDataService`.
static USERDATA_LOCK: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

struct ExclusiveUserdataGuard {
    backend: Backend,
    _lock: parking_lot::RwLockWriteGuard<'static, ()>,
}

impl Drop for ExclusiveUserdataGuard {
    fn drop(&mut self) {
        let alpha = GameId::new(Runner::Gog, "a");
        let bravo = GameId::new(Runner::Gog, "b");
        self.backend.userdata.set_favourite(&alpha, false);
        self.backend.userdata.set_category(&bravo, "Cozy", false);
        self.backend.userdata.set_category_look(
            &irori_services::CategoryRef::Manual("Cozy".into()),
            irori_services::CategoryLook::default(),
        );
    }
}

fn init_test_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root =
            std::env::temp_dir().join(format!("irori-bigpicture-test-{}", std::process::id()));
        Paths::init(Paths::under(&root));
    });
}

fn start_backend_unlocked() -> Backend {
    init_test_paths();
    // Existing Home/Library tests open Big Picture directly into the shelves.
    {
        let _welcome = WELCOME_MARKER_LOCK.read();
        let _ = super::welcome::mark_welcome_done();
    }
    let backend = Backend::start_for_tests(|_, _| {
        let games = library();
        let store = |runner: Runner| -> DynStore {
            Arc::new(FakeStore {
                runner,
                games: games
                    .iter()
                    .filter(|g| g.runner() == runner)
                    .cloned()
                    .collect(),
            })
        };
        vec![store(Runner::Gog), store(Runner::Legendary)]
    })
    .expect("backend starts");
    // Never ask the real computer what it allows, let alone power it off.
    backend.set_power_system(Arc::new(FakePower::default()));
    let deadline = Instant::now() + Duration::from_secs(15);
    while backend.library().len() != 3 {
        assert!(Instant::now() < deadline, "test library did not load");
        std::thread::sleep(Duration::from_millis(10));
    }
    backend
}

pub(crate) fn start_backend() -> Backend {
    let _userdata = USERDATA_LOCK.read();
    start_backend_unlocked()
}

fn focused_title(view: &Entity<BigPictureView>, cx: &TestAppContext) -> String {
    cx.read(|cx| {
        view.read(cx)
            .focused_game()
            .map(|g| g.title.clone())
            .unwrap_or_default()
    })
}

/// Let the backend's events reach the models until `done` holds.
pub(crate) fn wait_for(cx: &mut TestAppContext, done: impl Fn(&gpui_kit::App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| done(cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open_with_backend(
    cx: &mut TestAppContext,
    backend: Backend,
) -> (AnyWindowHandle, Entity<BigPictureView>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::register_catalogs();
        crate::bind_keys(cx);
    });
    let (handle, view) = {
        let _welcome = WELCOME_MARKER_LOCK.read();
        let _ = super::welcome::mark_welcome_done();
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| BigPictureView::new(window, cx)),
            )
            .expect("open test window")
        })
    };
    cx.run_until_parked();
    (handle, view)
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<BigPictureView>) {
    open_with_backend(cx, start_backend())
}

fn open_exclusive_userdata(
    cx: &mut TestAppContext,
) -> (
    ExclusiveUserdataGuard,
    AnyWindowHandle,
    Entity<BigPictureView>,
) {
    let lock = USERDATA_LOCK.write();
    let backend = start_backend_unlocked();
    let guard = ExclusiveUserdataGuard {
        backend: backend.clone(),
        _lock: lock,
    };
    let (handle, view) = open_with_backend(cx, backend);
    (guard, handle, view)
}

#[gpui_kit::test]
fn home_library_page_and_overlays_follow_keyboard_and_gamepad(cx: &mut TestAppContext) {
    let (_userdata, handle, view) = open_exclusive_userdata(cx);

    let fullscreen = cx
        .update_window(handle, |_, window, _| window.is_fullscreen())
        .unwrap();
    assert!(fullscreen, "Big Picture enters fullscreen");
    cx.read(|cx| {
        let kinds: Vec<RowKind> = view.read(cx).rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, vec![RowKind::Installed]);
    });
    assert_eq!(focused_title(&view, cx), "Alpha");

    // Home: gamepad actions and keys drive the same focus; shelves don't wrap.
    cx.dispatch_action(handle, gamepad::Right);
    assert_eq!(focused_title(&view, cx), "Charlie");
    cx.simulate_keystrokes(handle, "right");
    assert_eq!(focused_title(&view, cx), "Charlie", "no wrap at the end");
    cx.simulate_keystrokes(handle, "down");
    assert_eq!(focused_title(&view, cx), "Charlie", "nothing below");

    // The shoulders switch to the Library, which lists every game A–Z.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Library));
    assert_eq!(focused_title(&view, cx), "Alpha");
    cx.simulate_keystrokes(handle, "right");
    assert_eq!(focused_title(&view, cx), "Bravo");

    // Up from the first row reaches the chips; Status filters to installed.
    cx.simulate_keystrokes(handle, "up");
    cx.read(|cx| assert_eq!(view.read(cx).library.focus, LibraryFocus::Chips(0)));
    cx.simulate_keystrokes(handle, "right right enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.library.filter.status, StatusFilter::Installed);
        let titles: Vec<&str> = v.library.games.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, vec!["Alpha", "Charlie"]);
    });
    cx.simulate_keystrokes(handle, "down right");
    assert_eq!(focused_title(&view, cx), "Charlie");

    // Search: letters go to the field (M doesn't open the menu), Enter
    // returns to the results. (Show, Sort, Install, Search — Category removed.)
    cx.simulate_keystrokes(handle, "up right right right enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.library.searching, "keyboard opens inline search");
        assert!(v.library.osk.is_none(), "keyboard never opens OSK");
    });
    // The library revision and user data the Show choices were read for.
    let show_key = |v: &BigPictureView| v.show_options.as_ref().map(|(key, _)| *key);
    let (computes, key) = cx.read(|cx| {
        let v = view.read(cx);
        (v.show_option_computes(), show_key(v))
    });
    cx.simulate_input(handle, "alm");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_overlay_open(), "M typed into the field");
        assert!(v.library.games.is_empty());
        // Typing filters the list but doesn't read the library again for
        // the Show choices. (The backend may still be settling and change
        // the library meanwhile, which does read it again.)
        if show_key(v) == key {
            assert_eq!(v.show_option_computes(), computes);
        }
    });
    cx.simulate_keystrokes(handle, "backspace backspace");
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.library.searching);
        assert_eq!(v.library.focus, LibraryFocus::Grid);
        assert_eq!(v.library.filter.query, "a");
    });
    assert_eq!(focused_title(&view, cx), "Alpha");

    // Enter opens the game's page; Right on Favourite (below Play and Play
    // with logs) toggles it.
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.is_page_open());
        assert_eq!(
            v.page.as_ref().map(|p| &p.id),
            Some(&GameId::new(Runner::Gog, "a"))
        );
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Right);
    let alpha = GameId::new(Runner::Gog, "a");
    wait_for(cx, |cx| models(cx).library.read(cx).is_favourite(&alpha));

    // Uninstall asks first; Back answers the question, not the page.
    // (Settings, Show log, Uninstall — non-interactive Playtime row removed.)
    cx.simulate_keystrokes(handle, "down down down enter");
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::Uninstall {
                id: alpha.clone(),
                choice: 0
            })
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_overlay_open());
        assert!(v.is_page_open());
    });

    // Menu opens the quick menu over the page; Back closes it, then the page.
    cx.simulate_keystrokes(handle, "m");
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 })));
    cx.dispatch_action(handle, gamepad::Back);
    cx.simulate_keystrokes(handle, "escape");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_page_open());
        assert_eq!(v.tab, Tab::Library);
    });

    // Back on the Library returns Home, where Favourites now has Alpha.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Home);
        let kinds: Vec<RowKind> = v.rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, vec![RowKind::Favourites, RowKind::Installed]);
    });
}

#[gpui_kit::test]
fn page_rows_and_quick_actions(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    // Bravo isn't installed: its page leads with Install and has no
    // Uninstall.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.dispatch_action(handle, gamepad::Right);
    assert_eq!(focused_title(&view, cx), "Bravo");
    // Another order keeps the focused game.
    cx.simulate_keystrokes(handle, "up right enter");
    cx.read(|cx| assert_eq!(view.read(cx).library.filter.sort, Sort::RecentlyPlayed));
    assert_eq!(focused_title(&view, cx), "Bravo");
    cx.simulate_keystrokes(handle, "down");
    assert_eq!(focused_title(&view, cx), "Bravo");
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        let game = v.page_game(cx).expect("page game");
        let state = BigPictureView::game_state(&game, cx);
        let rows = crate::model::page_rows(state, 1, false, 0, false);
        assert_eq!(rows[0], PageRow::Action(GameAction::Install));
        assert!(!rows.contains(&PageRow::Action(GameAction::Uninstall)));
        assert!(!v.hints(cx).is_empty());
    });
    // Guide leaves the page and Big Picture's overlays alike.
    cx.dispatch_action(handle, gamepad::Menu);
    cx.dispatch_action(handle, gamepad::Guide);
    cx.read(|cx| assert!(!view.read(cx).is_overlay_open()));
}

#[gpui_kit::test]
fn show_log_puts_the_game_log_beside_the_rows(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    let charlie = GameId::new(Runner::Legendary, "c");
    let path = Paths::get().game_log_file(&charlie);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "Starting\nerr: missing dll\n").unwrap();

    // Charlie's page: Play, Play with logs, Favourite, Settings, Show log.
    // Opened directly: tests share a data folder, so Home's shelves depend on
    // what the others favourited.
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    for _ in 0..4 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.read(|cx| {
        let v = view.read(cx);
        let game = v.page_game(cx).expect("page game");
        let rows =
            crate::model::page_rows(BigPictureView::game_state(&game, cx), 1, false, 0, false);
        assert_eq!(rows[1], PageRow::Action(GameAction::PlayWithLog));
        assert_eq!(rows[v.page.as_ref().unwrap().ix], PageRow::Log);
        assert!(v.log.is_none());
    });
    cx.dispatch_action(handle, gamepad::Right);
    draw(cx);
    wait_for(cx, |cx| view.read(cx).log_lines() == Some(2));

    // Leaving the page drops the panel; the next page shows its log again.
    cx.dispatch_action(handle, gamepad::Back);
    draw(cx);
    cx.read(|cx| assert!(view.read(cx).log.is_none()));
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    draw(cx);
    cx.read(|cx| assert!(view.read(cx).log.is_some()));
    // Turning it off brings the details back.
    view.update(cx, |v, cx| {
        v.show_log = false;
        cx.notify();
    });
    draw(cx);
    cx.read(|cx| assert!(view.read(cx).log.is_none()));
}

#[gpui_kit::test]
fn the_log_pages_with_the_shoulders_and_filters_from_the_page(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    // Alpha's own log: the other log test writes Charlie's.
    let alpha = GameId::new(Runner::Gog, "a");
    let lines: Vec<String> = (0..150)
        .map(|i| {
            if i % 10 == 0 {
                format!("err: failure {i}")
            } else {
                format!("frame {i}")
            }
        })
        .collect();
    let path = Paths::get().game_log_file(&alpha);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, lines.join("\n")).unwrap();

    // Alpha's page: Play, Play with logs, Favourite, Settings, Show log.
    view.update(cx, |v, cx| v.open_page(alpha.clone(), cx));
    for _ in 0..4 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Right);
    draw(cx);
    wait_for(cx, |cx| view.read(cx).log_lines() == Some(150));
    // The log follows its newest line; drawing again applies the scroll.
    draw(cx);
    draw(cx);
    let offset = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).log_offset().unwrap());
    let bottom = offset(cx);
    assert!(bottom > 0.0, "the log starts at its newest line");

    // The shoulders (and Page Up / Page Down) page through it, not the tabs.
    cx.dispatch_action(handle, gamepad::PrevPage);
    let up = offset(cx);
    assert!(up < bottom, "a page up: {up} < {bottom}");
    cx.simulate_keystrokes(handle, "pageup");
    assert!(offset(cx) < up);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(offset(cx), bottom, "paging stops at the newest line");
    cx.read(|cx| assert!(view.read(cx).is_page_open()));

    // Under Show log: errors and warnings only, then the text filter.
    cx.read(|cx| {
        let v = view.read(cx);
        let game = v.page_game(cx).expect("page game");
        let rows =
            crate::model::page_rows(BigPictureView::game_state(&game, cx), 1, true, 0, false);
        assert_eq!(rows[5], PageRow::LogErrors);
        assert_eq!(rows[6], PageRow::LogFilter);
        assert!(
            v.hints(cx)
                .iter()
                .any(|(inputs, _)| inputs.contains(&gamepad::GamepadInput::NextPage)),
            "a hint says the shoulders scroll the log"
        );
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Right);
    draw(cx);
    cx.read(|cx| assert_eq!(view.read(cx).log_lines(), Some(15)));

    // The filter field takes letters (M doesn't open the menu); Enter
    // returns to the page with the filter kept.
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(view.read(cx).log_filter.editing));
    cx.simulate_input(handle, "failure 14");
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_overlay_open());
        assert_eq!(v.log_lines(), Some(1));
    });
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.log_filter.editing);
        assert!(v.is_page_open());
    });
    // Errors off again: the text alone filters.
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Left);
    draw(cx);
    cx.read(|cx| assert_eq!(view.read(cx).log_lines(), Some(1)));
}

#[gpui_kit::test]
fn a_click_opens_a_cover_and_buttons_act_on_their_own_game(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let click = |slot: CoverSlot, count: usize, cx: &mut TestAppContext| {
        view.update(cx, |v, cx| v.click_cover(slot, count, cx));
    };
    let page =
        |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).page.as_ref().map(|p| p.id.clone()));
    // Tests share a data folder, so another may have added a Favourites
    // shelf: find the covers on the Installed one.
    let shelf = |title: &str, cx: &mut TestAppContext| {
        cx.read(|cx| {
            let rows = &view.read(cx).rows;
            let row = rows
                .iter()
                .position(|r| r.kind == RowKind::Installed)
                .expect("Installed shelf");
            let col = rows[row]
                .games
                .iter()
                .position(|g| g.title == title)
                .expect("game on the shelf");
            CoverSlot::Shelf { row, col }
        })
    };
    let charlie = GameId::new(Runner::Legendary, "c");

    // One click focuses Charlie (the backdrop follows the focus) and opens
    // its page.
    let shelf_charlie = shelf("Charlie", cx);
    click(shelf_charlie, 1, cx);
    assert_eq!(focused_title(&view, cx), "Charlie");
    assert_eq!(page(cx), Some(charlie));
    cx.dispatch_action(handle, gamepad::Back);
    assert_eq!(page(cx), None);

    // The second click of a double click does nothing more.
    let shelf_alpha = shelf("Alpha", cx);
    click(shelf_alpha, 2, cx);
    assert_eq!(page(cx), None);
    click(shelf_alpha, 1, cx);
    assert_eq!(page(cx), Some(GameId::new(Runner::Gog, "a")));
    cx.dispatch_action(handle, gamepad::Back);

    // Library (Alpha, Bravo, Charlie; Alpha focused): after clicking Charlie
    // then Bravo, Bravo's button acts on Bravo, and a button drawn for a game
    // no longer in its place acts on nothing.
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(focused_title(&view, cx), "Alpha");
    click(CoverSlot::Grid(2), 1, cx);
    assert_eq!(focused_title(&view, cx), "Charlie");
    cx.dispatch_action(handle, gamepad::Back);
    click(CoverSlot::Grid(1), 1, cx);
    assert_eq!(focused_title(&view, cx), "Bravo");
    cx.dispatch_action(handle, gamepad::Back);
    assert_eq!(page(cx), None);
    let bravo = GameId::new(Runner::Gog, "b");
    let target = view.update(cx, |v, cx| {
        v.select_cover_game(CoverSlot::Grid(1), &bravo, cx)
    });
    assert_eq!(target.map(|g| g.id()), Some(bravo.clone()));
    let alpha = GameId::new(Runner::Gog, "a");
    let stale = view.update(cx, |v, cx| {
        v.select_cover_game(CoverSlot::Grid(1), &alpha, cx)
    });
    assert!(stale.is_none());
    // The button also selects its cover, so Alt and the hints follow it.
    let target = view.update(cx, |v, cx| {
        v.select_cover_game(CoverSlot::Grid(0), &alpha, cx)
    });
    assert_eq!(target.map(|g| g.id()), Some(alpha));
    assert_eq!(focused_title(&view, cx), "Alpha");
}

/// A mouse wheel over the window: `dy` toward the bottom when negative,
/// `dx` toward the right.
fn wheel(cx: &mut TestAppContext, handle: AnyWindowHandle, dx: f32, dy: f32) {
    use gpui_kit::{PlatformInput, ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        window.dispatch_event(
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: point(px(640.), px(400.)),
                delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                modifiers: Default::default(),
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_wheel_moves_through_every_layout_the_library_and_the_page(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;

    let (_userdata, handle, view) = open_exclusive_userdata(cx);
    // Tests share a data folder: a Favourites shelf another test left
    // (Alpha alone) would come first and leave the wheel nowhere to go.
    let alpha = GameId::new(Runner::Gog, "a");
    cx.update(|cx| irori_ui::backend(cx).userdata.set_favourite(&alpha, false));
    wait_for(cx, |cx| {
        let kinds: Vec<RowKind> = view.read(cx).rows.iter().map(|r| r.kind.clone()).collect();
        kinds == [RowKind::Installed]
    });
    for layout in HomeLayout::ALL {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            cx.notify();
        });
        assert_eq!(focused_title(&view, cx), "Alpha", "{layout:?}");
        // Along the shelf: sideways on Shelves and the Wall, and the way
        // the shelf runs on the others.
        let (dx, dy) = match layout {
            HomeLayout::Shelves | HomeLayout::Wall => (-60., 0.),
            _ => (0., -60.),
        };
        wheel(cx, handle, dx / 2., dy / 2.);
        assert_eq!(focused_title(&view, cx), "Alpha", "{layout:?}: half a step");
        wheel(cx, handle, dx / 2., dy / 2.);
        assert_eq!(focused_title(&view, cx), "Charlie", "{layout:?}");
        // Further on there is nothing, and turning back answers at once.
        wheel(cx, handle, dx * 4., dy * 4.);
        assert_eq!(focused_title(&view, cx), "Charlie", "{layout:?}: the end");
        wheel(cx, handle, -dx, -dy);
        assert_eq!(focused_title(&view, cx), "Alpha", "{layout:?}: back");
    }
    view.update(cx, |v, _| v.look.layout = HomeLayout::Shelves);

    // The Library's grid: one row of three.
    cx.simulate_keystrokes(handle, "pagedown");
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Library));
    wheel(cx, handle, -60., 0.);
    assert_eq!(focused_title(&view, cx), "Bravo");

    // A game's page goes through its rows, and only vertically.
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| assert!(view.read(cx).is_page_open()));
    let row = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).page.as_ref().unwrap().ix);
    wheel(cx, handle, -600., 0.);
    assert_eq!(row(cx), 0, "sideways would change a row's value");
    wheel(cx, handle, 0., -60.);
    assert_eq!(row(cx), 1);
    wheel(cx, handle, 0., 60.);
    assert_eq!(row(cx), 0);
}

#[gpui_kit::test]
fn every_layout_draws_and_moves_and_the_editor_changes_them_live(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    use crate::theme::store::{self, ThemeRef};

    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };

    // Every layout draws, and the arrows walk the shelf in each (Compact's
    // list runs down).
    for layout in HomeLayout::ALL {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            cx.notify();
        });
        draw(cx);
        assert_eq!(focused_title(&view, cx), "Alpha", "{layout:?}");
        if layout == HomeLayout::Compact {
            cx.dispatch_action(handle, gamepad::Down);
        } else {
            cx.dispatch_action(handle, gamepad::Right);
        }
        draw(cx);
        assert_eq!(focused_title(&view, cx), "Charlie", "{layout:?}");
        cx.simulate_keystrokes(
            handle,
            if layout == HomeLayout::Compact {
                "up"
            } else {
                "left"
            },
        );
    }
    view.update(cx, |v, _| v.look.layout = HomeLayout::Shelves);

    // The quick menu opens the editor (after Interface size and Layout).
    cx.simulate_keystrokes(handle, "m down down enter");
    cx.read(|cx| assert!(view.read(cx).look.editor.is_some()));
    draw(cx);

    // Layout changes live, without touching the setting yet.
    cx.simulate_keystrokes(handle, "down right");
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert_eq!(look.layout(), HomeLayout::Spotlight);
        assert_eq!(look.layout, HomeLayout::Shelves);
    });
    draw(cx);

    // The next gallery theme brings its own layout; a new accent changes it.
    cx.simulate_keystrokes(handle, "up right");
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert_eq!(look.theme().name, "Hearth");
        assert_eq!(look.layout(), HomeLayout::Spotlight);
    });
    cx.simulate_keystrokes(handle, "down down right");
    draw(cx);

    // Page Up (LB) takes the accent back, Page Down (RB) makes it again.
    let changed = cx.read(|cx| view.read(cx).look.editor.as_ref().unwrap().draft.clone());
    cx.simulate_keystrokes(handle, "pageup");
    cx.read(|cx| {
        let editor = view.read(cx).look.editor.as_ref().unwrap();
        assert_ne!(editor.draft, changed, "undone");
        assert_eq!(editor.draft.name, "Hearth");
        assert_eq!(editor.undone.len(), 1);
    });
    cx.simulate_keystrokes(handle, "pagedown");
    cx.read(|cx| {
        let editor = view.read(cx).look.editor.as_ref().unwrap();
        assert_eq!(editor.draft, changed, "redone");
        assert!(editor.undone.is_empty());
    });
    draw(cx);

    // Closing keeps the change as the user's own copy, and uses it.
    cx.simulate_keystrokes(handle, "escape");
    let copy = ThemeRef::User("hearth-mine".into());
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert!(look.editor.is_none());
        assert_eq!(look.active, copy);
        assert_eq!(look.theme.name, "Hearth (mine)");
    });
    wait_for(cx, |cx| {
        models(cx).settings.read(cx).app.ui.big_picture_theme == "user:hearth-mine"
    });
    let file = store::themes_dir().join("hearth-mine.irori-theme.json");
    wait_for(cx, |_| file.is_file());
    draw(cx);

    // Deleting it asks first, then goes back to Irori's own theme.
    cx.simulate_keystrokes(handle, "m down down enter");
    for _ in 0..30 {
        cx.simulate_keystrokes(handle, "down");
    }
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::DeleteTheme {
                id: "hearth-mine".into(),
                choice: 0
            })
        );
    });
    draw(cx);
    cx.simulate_keystrokes(handle, "right enter");
    wait_for(cx, |_| !file.exists());
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert!(look.user.is_empty());
        assert_eq!(look.active.setting(), "");
    });
    cx.simulate_keystrokes(handle, "escape");
    cx.read(|cx| assert!(view.read(cx).look.editor.is_none()));
}

/// Stands in for the settings feature's view: one control to reach.
struct FakeSettings {
    control: gpui_kit::FocusHandle,
}

impl gpui_kit::Render for FakeSettings {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _};
        gpui_kit::div().child(
            gpui_kit::div()
                .id("fake-control")
                .track_focus(&self.control)
                .child("Wine version"),
        )
    }
}

/// The settings the hook made last, and how they close.
struct OpenedSettings(irori_ui::hooks::CloseFn, Entity<FakeSettings>);

impl gpui_kit::Global for OpenedSettings {}

#[gpui_kit::test]
fn game_settings_open_inside_big_picture(cx: &mut TestAppContext) {
    use irori_ui::hooks::Hooks;
    use irori_ui::{Route, nav};

    let (handle, view) = open(cx);
    cx.update(|cx| {
        irori_ui::hooks::install(
            Hooks {
                game_settings: Some(Arc::new(|_, close, _, cx| {
                    let fake = cx.new(|cx| FakeSettings {
                        control: cx.focus_handle().tab_stop(true),
                    });
                    cx.set_global(OpenedSettings(close, fake.clone()));
                    fake.into()
                })),
                ..Default::default()
            },
            cx,
        )
    });
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    let route =
        |cx: &mut TestAppContext| cx.read(|cx| nav::navigator(cx).read(cx).current().clone());
    let page_ix = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).page.as_ref().unwrap().ix);
    let before = route(cx);

    // Charlie's page: Play, Play with logs, Favourite, Settings, Show log.
    let charlie = GameId::new(Runner::Legendary, "c");
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    for _ in 0..3 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.is_settings_open(), "the settings open in Big Picture");
        assert!(v.is_page_open());
    });
    assert_eq!(route(cx), before, "Big Picture stays");
    assert!(!matches!(route(cx), Route::GameSettings(..)));

    // A controller's directions move into the settings, not along the page.
    let route_input = |input: gamepad::GamepadInput, cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            gamepad::route_in_window(input, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
    };
    route_input(gamepad::GamepadInput::Down, cx);
    let fake = cx.read(|cx| cx.global::<OpenedSettings>().1.clone());
    let in_settings = cx
        .update_window(handle, |_, window, cx| {
            fake.read(cx).control.is_focused(window)
        })
        .unwrap();
    assert!(in_settings, "Down reaches the settings' first control");
    assert_eq!(page_ix(cx), 3, "the page behind keeps its row");

    // Back returns to the page, which has the keys again.
    route_input(gamepad::GamepadInput::Back, cx);
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_settings_open());
        assert!(v.is_page_open(), "Back closes only the settings");
    });
    cx.dispatch_action(handle, gamepad::Down);
    assert_eq!(page_ix(cx), 4);

    // The settings' own Back button closes them the same way.
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(view.read(cx).is_settings_open()));
    let close = cx.read(|cx| cx.global::<OpenedSettings>().0.clone());
    cx.update_window(handle, |_, window, cx| close(window, cx))
        .unwrap();
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_settings_open());
        assert!(v.is_page_open());
    });
    assert_eq!(route(cx), before);
}

#[gpui_kit::test]
fn power_actions_ask_first_and_wait_for_the_backend(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    // The harness's computer allows nothing: the menu offers nothing.
    cx.simulate_keystrokes(handle, "m");
    cx.read(|cx| {
        let items = view.read(cx).menu(cx);
        assert!(!items.iter().any(|i| matches!(i, MenuItem::Power(_))));
    });
    cx.dispatch_action(handle, gamepad::Back);

    let power = Arc::new(FakePower {
        offers: vec![PowerAction::Sleep, PowerAction::PowerOff],
        ..Default::default()
    });
    cx.update(|cx| irori_ui::backend(cx).set_power_system(power.clone()));
    // Opening the menu asks again; the allowed actions come last, in order.
    cx.simulate_keystrokes(handle, "m");
    wait_for(cx, |cx| !view.read(cx).power.is_empty());
    let items = cx.read(|cx| view.read(cx).menu(cx));
    let n = items.len();
    assert_eq!(
        items[n - 2..],
        [
            MenuItem::Power(PowerAction::PowerOff),
            MenuItem::Power(PowerAction::Sleep)
        ]
    );

    // Power off asks first, with Cancel focused; Cancel does nothing.
    for _ in 0..n {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::Power {
                action: PowerAction::PowerOff,
                choice: 0
            })
        )
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(!view.read(cx).is_overlay_open()));
    assert!(power.done.lock().is_empty(), "Cancel took no action");

    // Confirming takes it, through the backend.
    cx.simulate_keystrokes(handle, "m");
    for _ in 0..n {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::Power {
                action: PowerAction::Sleep,
                choice: 0
            })
        )
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| view.read(cx).power_pending.is_none());
    assert_eq!(*power.done.lock(), [PowerAction::Sleep]);
    cx.read(|cx| assert!(!view.read(cx).is_overlay_open()));
}

#[gpui_kit::test]
fn sound_output_entry_names_the_output_and_explains_what_it_cant_do(cx: &mut TestAppContext) {
    use super::sound::Outputs;
    use irori_services::audio::AudioOutput;
    let (handle, view) = open(cx);
    let output = |id: &str, current| AudioOutput {
        id: id.into(),
        name: format!("{id} speakers"),
        current,
    };
    // One output: the menu and the top bar name it; switching says there
    // is nothing to switch to, without asking the backend.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.outputs = Outputs::Ready(vec![output("tv", true)]);
            cx.notify();
        })
    });
    cx.simulate_keystrokes(handle, "m");
    cx.run_until_parked();
    let ix = cx.read(|cx| {
        let items = view.read(cx).menu(cx);
        items
            .iter()
            .position(|i| *i == MenuItem::SoundOutput)
            .unwrap()
    });
    for _ in 0..ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.menu_label(MenuItem::SoundOutput).contains("tv speakers"));
        assert!(
            v.hints(cx).iter().any(|(inputs, _)| inputs
                == &vec![gamepad::GamepadInput::Left, gamepad::GamepadInput::Right]),
            "Left and Right switch it"
        );
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.switching_output, "nothing to switch to");
        assert_eq!(v.overlay, Some(Overlay::Menu { ix }), "the menu stays");
    });

    // Outputs that couldn't be read: the entry says so and switching doesn't
    // start.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.outputs = Outputs::Failed("pactl is missing".into());
            cx.notify();
        })
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.switching_output);
        assert!(
            v.menu_label(MenuItem::SoundOutput)
                .contains(irori_ui::i18n::t("bigpicture.overlay.output_unavailable").as_str())
        );
    });
}

#[test]
fn inputs_sound_only_when_they_do_something() {
    use crate::nav_sound::Cue;
    use gamepad::GamepadInput as I;
    assert_eq!(super::nav_cue(I::Down, true, false), Some(Cue::Move));
    assert_eq!(super::nav_cue(I::Down, false, false), None, "at an edge");
    assert_eq!(
        super::nav_cue(I::Down, false, true),
        Some(Cue::Move),
        "editor"
    );
    assert_eq!(super::nav_cue(I::Confirm, false, false), Some(Cue::Confirm));
    assert_eq!(super::nav_cue(I::Back, true, false), Some(Cue::Back));
    assert_eq!(super::nav_cue(I::Back, false, false), None);
    assert_eq!(super::nav_cue(I::NextPage, true, false), Some(Cue::Tab));
    assert_eq!(super::nav_cue(I::Menu, true, false), Some(Cue::Confirm));
}

#[gpui_kit::test]
fn big_picture_welcome_walks_two_steps_with_controller(cx: &mut TestAppContext) {
    struct RestoreWelcomeMarker;
    impl Drop for RestoreWelcomeMarker {
        fn drop(&mut self) {
            let _ = super::welcome::mark_welcome_done();
        }
    }

    let (handle, view) = open(cx);
    // Hold the exclusive marker lock while removing `bigpicture-welcome-done`
    // so parallel tests opening `BigPictureView` never observe a missing marker.
    let _welcome = WELCOME_MARKER_LOCK.write();
    let _restore = RestoreWelcomeMarker;
    // Re-open the first-run welcome state as on a fresh Game Mode boot.
    cx.update(|cx| {
        let marker = Paths::get().state_dir().join("bigpicture-welcome-done");
        let _ = std::fs::remove_file(marker);
        view.update(cx, |v, cx| {
            v.welcome = Some(super::welcome::WelcomeState::default());
            cx.notify();
        });
    });
    cx.run_until_parked();

    // Intro starts focused on Continue (ix = 1); Up moves to Language (ix = 0).
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        let w = view.read(cx).welcome.expect("welcome active");
        assert_eq!(w.step, super::welcome::WelcomeStep::Intro);
        assert_eq!(w.ix, 0);
        assert!(
            view.read(cx).hints(cx).iter().any(|(inputs, _)| {
                inputs == &vec![gamepad::GamepadInput::Left, gamepad::GamepadInput::Right]
            }),
            "language row exposes Left/Right hint"
        );
    });

    // Confirm on language moves to Continue; Confirm again advances to Sources.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let w = view.read(cx).welcome.expect("welcome on step 2");
        assert_eq!(w.step, super::welcome::WelcomeStep::Sources);
        assert_eq!(w.ix, 0);
    });

    // Library has 3 games, so action 0 is "Start playing". Confirm finishes welcome.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert!(view.read(cx).welcome.is_none());
        assert!(!super::welcome::should_show_welcome());
    });
}

#[gpui_kit::test]
fn empty_big_picture_supports_controller_navigation(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("empty backend starts");
    backend.set_power_system(Arc::new(FakePower::default()));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::register_catalogs();
        crate::bind_keys(cx);
    });
    let (handle, view) = {
        let _welcome = WELCOME_MARKER_LOCK.read();
        let _ = super::welcome::mark_welcome_done();
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| BigPictureView::new(window, cx)),
            )
            .expect("open empty big picture window")
        })
    };
    cx.run_until_parked();

    cx.read(|cx| {
        assert!(view.read(cx).welcome.is_none());
        assert_eq!(view.read(cx).empty_ix, 0);
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| assert_eq!(view.read(cx).empty_ix, 1));
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| assert_eq!(view.read(cx).empty_ix, 2));
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| assert_eq!(view.read(cx).empty_ix, 1));
}

#[gpui_kit::test]
fn page_pane_tabs_cycle_and_render_in_dark_and_light_themes(cx: &mut TestAppContext) {
    use irori_core::settings::{ThemePreference, UiPrefs};
    use irori_services::{GameAchievements, Unlock};

    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };
    let pane_tab =
        |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).page.as_ref().unwrap().pane_tab);
    let set_tab = |tab: PagePaneTab, cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| v.set_pane_tab(tab, w, cx));
        })
        .unwrap();
    };

    view.update(cx, |v, cx| v.open_page(GameId::new(Runner::Gog, "a"), cx));
    draw(cx);
    assert_eq!(pane_tab(cx), PagePaneTab::Overview);
    cx.read(|cx| {
        let hints = view.read(cx).hints(cx);
        let switch = irori_ui::i18n::t("bigpicture.hint.switch_info");
        let pair = vec![
            gamepad::GamepadInput::PrevPage,
            gamepad::GamepadInput::NextPage,
        ];
        assert!(hints.iter().any(|(i, l)| i == &pair && l == &switch));
    });

    // Populate cached extras to exercise every tab without disk or network I/O.
    view.update(cx, |v, cx| {
        if let Some(page) = &mut v.page {
            page.extras = super::page::PageExtras {
                compat: Some(super::page::CachedCompat {
                    protondb: Some("Gold"),
                    steam_deck: Some("Verified"),
                }),
                achievements: Some(GameAchievements {
                    total: 25,
                    unlocked: 3,
                    recent: vec![Unlock {
                        id: "first".into(),
                        name: "First Tithe".into(),
                        icon: String::new(),
                        at: "2026-11-28T20:00:00Z".into(),
                        rarity: 78.4,
                        points: 10,
                        hardcore: false,
                    }],
                    ..Default::default()
                }),
                hltb_main_hours: Some(11),
                overrides_count: Some(2),
                mods: Default::default(),
                ..Default::default()
            };
        }
        cx.notify();
    });

    // LB / RB and PageUp / PageDown cycle through every tab and wrap.
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(pane_tab(cx), PagePaneTab::Achievements);
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(pane_tab(cx), PagePaneTab::Compatibility);
    cx.simulate_keystrokes(handle, "pagedown");
    assert_eq!(pane_tab(cx), PagePaneTab::Details);
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(pane_tab(cx), PagePaneTab::Overview);
    cx.dispatch_action(handle, gamepad::PrevPage);
    assert_eq!(pane_tab(cx), PagePaneTab::Details);
    cx.simulate_keystrokes(handle, "pageup");
    assert_eq!(pane_tab(cx), PagePaneTab::Compatibility);

    // Direct tab activation (click handler path) and overlay suppression.
    set_tab(PagePaneTab::Achievements, cx);
    assert_eq!(pane_tab(cx), PagePaneTab::Achievements);
    cx.dispatch_action(handle, gamepad::Menu);
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(pane_tab(cx), PagePaneTab::Achievements);
    cx.dispatch_action(handle, gamepad::Back);

    // Render all 4 tabs cleanly under both dark and light themes.
    // Pin the neutral default Big Picture theme on each pass so parallel tests
    // that briefly save a dark user palette to shared test settings cannot
    // override the light-mode colours.
    for pref in [ThemePreference::Dark, ThemePreference::Light] {
        let prefs = UiPrefs {
            theme: pref,
            theme_name: String::new(),
            ..Default::default()
        };
        cx.update_window(handle, |_, w, cx| {
            irori_ui::theme::apply(&prefs, Some(w), cx)
        })
        .unwrap();
        view.update(cx, |v, _| {
            v.look.active =
                crate::theme::store::ThemeRef::BuiltIn(crate::theme::gallery::DEFAULT_ID.into());
            v.look.theme = crate::theme::Theme::default();
        });
        let is_dark = cx.read(|cx| {
            super::Colors::of(cx, view.read(cx).look.theme())
                .background
                .l
                < 0.5
        });
        assert_eq!(is_dark, pref == ThemePreference::Dark);
        for tab in PagePaneTab::ALL {
            set_tab(tab, cx);
            draw(cx);
        }
    }
}

#[gpui_kit::test]
fn controller_search_opens_virtual_keyboard_and_filters_live(cx: &mut TestAppContext) {
    use crate::gamepad::GamepadInput;
    let (handle, view) = open(cx);
    let pad = |input: GamepadInput, cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            gamepad::route_in_window(input, window, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };

    // Switch to Library and move up onto the Search chip via controller.
    pad(GamepadInput::NextPage, cx);
    pad(GamepadInput::Up, cx);
    pad(GamepadInput::Right, cx);
    pad(GamepadInput::Right, cx);
    pad(GamepadInput::Right, cx);
    pad(GamepadInput::Confirm, cx);

    // Controller activation opens the OSK rather than the keyboard InputState.
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.library.osk.is_some(), "controller opens OSK");
        assert!(!v.library.searching, "keyboard input stays closed");
    });

    // Move to 'B' (row 2, col 5: 123, Z, X, C, V, B) and type it -> filters to "Bravo".
    pad(GamepadInput::Down, cx);
    pad(GamepadInput::Down, cx);
    for _ in 0..5 {
        pad(GamepadInput::Right, cx);
    }
    pad(GamepadInput::Confirm, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.library.filter.query, "b");
        let titles: Vec<&str> = v.library.games.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, vec!["Bravo"]);
    });

    // X (Alt) deletes the character and restores all 3 games live.
    pad(GamepadInput::Alt, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.library.filter.query.is_empty());
        assert_eq!(v.library.games.len(), 3);
    });

    // Draw the OSK frame to verify rendering without errors, then B closes to grid.
    cx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    pad(GamepadInput::Back, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.library.osk.is_none());
        assert_eq!(v.library.focus, LibraryFocus::Grid);
    });

    // Return to Home, press Y (Search) -> stays on Home and opens the Home OSK
    // scoped to the active Home shelf/collection (Installed: Alpha, Bravo).
    pad(GamepadInput::PrevPage, cx);
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Home));
    pad(GamepadInput::Search, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Home);
        assert!(v.home_search.osk.is_some(), "Y on Home opens Home OSK");
        assert!(v.library.osk.is_none(), "Library OSK stays closed");
    });

    // Type 'B' on the Home OSK -> Bravo is NOT installed, so 0 matches in Installed.
    pad(GamepadInput::Down, cx);
    pad(GamepadInput::Down, cx);
    for _ in 0..5 {
        pad(GamepadInput::Right, cx);
    }
    pad(GamepadInput::Confirm, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.home_search.query, "b");
        assert!(
            v.home_search.games.is_empty(),
            "uninstalled Bravo is excluded when searching Installed"
        );
    });

    // Backspace 'b' and type 'C' (2 left from 'B') -> matches Installed "Charlie".
    pad(GamepadInput::Alt, cx);
    pad(GamepadInput::Left, cx);
    pad(GamepadInput::Left, cx);
    pad(GamepadInput::Confirm, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.home_search.query, "c");
        let titles: Vec<&str> = v
            .home_search
            .games
            .iter()
            .map(|g| g.title.as_str())
            .collect();
        assert_eq!(titles, vec!["Charlie"]);
    });

    // Draw the Home Cinema + OSK frame, close OSK with B, then clear filter with B.
    cx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    pad(GamepadInput::Back, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.home_search.osk.is_none());
        assert_eq!(v.home_search.query, "c");
    });
    pad(GamepadInput::Back, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.home_search.query.is_empty());
    });

    // Start (Menu) opens the quick menu overlay.
    pad(GamepadInput::Menu, cx);
    cx.read(|cx| {
        assert!(matches!(view.read(cx).overlay, Some(Overlay::Menu { .. })));
    });
}

#[gpui_kit::test]
fn cinema_shelf_rail_navigates_horizontally_across_user_collections(cx: &mut TestAppContext) {
    use super::HomeFocus;
    use crate::layout::HomeLayout;
    let (_userdata, handle, view) = open_exclusive_userdata(cx);
    let b = cx.read(irori_ui::backend);
    // Add an unpinned user collection with a custom icon.
    let bravo = GameId::new(Runner::Gog, "b");
    b.userdata.set_category(&bravo, "Cozy", true);
    b.userdata.set_category_look(
        &irori_services::CategoryRef::Manual("Cozy".into()),
        irori_services::CategoryLook {
            icon: Some("coffee".into()),
            colour: Some("green".into()),
            pinned: false,
            ..Default::default()
        },
    );
    wait_for(cx, |cx| {
        view.read(cx)
            .rows
            .iter()
            .any(|r| r.kind.is_collection() && r.kind.title() == "Cozy")
    });

    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Cinema;
        cx.notify();
    });
    cx.run_until_parked();

    // Starts on Games; Up moves focus onto the horizontal shelf/collection rail.
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::ShelfBar));

    // Right moves along the horizontal rail onto the Cozy collection shelf.
    cx.dispatch_action(handle, gamepad::Right);
    assert_eq!(focused_title(&view, cx), "Bravo");

    // Draw Cinema with ShelfBar focused, then Down returns focus to Games.
    cx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
}

#[gpui_kit::test]
fn romm_quick_menu_and_game_page_actions_follow_configuration(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct RommCapturingStore {
        games: parking_lot::RwLock<Vec<Arc<GameInfo>>>,
        installed_dir: parking_lot::Mutex<Option<std::path::PathBuf>>,
    }

    #[async_trait]
    impl Store for RommCapturingStore {
        fn runner(&self) -> Runner {
            Runner::Emulation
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
            bail!("unsupported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.read().clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games
                .read()
                .iter()
                .find(|g| g.app_name == app_name)
                .cloned()
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                download_size: 4096,
                disk_size: 4096,
                is_native: true,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, req: &InstallRequest, _: OpContext) -> Result<Outcome> {
            *self.installed_dir.lock() = Some(req.path.clone());
            Ok(Outcome::Done)
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("unsupported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("unsupported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
            bail!("unsupported")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            Ok(())
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            bail!("unsupported")
        }
    }

    init_test_paths();
    let romm_uninstalled = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "romm:501".into(),
            title: "Chrono Trigger".into(),
            is_installed: false,
            installable: true,
            system: Some("snes".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let romm_installed = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "romm:502".into(),
            title: "Super Metroid".into(),
            is_installed: true,
            installable: true,
            system: Some("snes".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let store = Arc::new(RommCapturingStore {
        games: parking_lot::RwLock::new(vec![romm_uninstalled.clone(), romm_installed.clone()]),
        installed_dir: parking_lot::Mutex::new(None),
    });
    let store_ref = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![store.clone() as DynStore])
        .expect("backend starts");
    backend.set_power_system(Arc::new(FakePower::default()));
    let romm_dir = Paths::get().config.join("romm-downloads");
    backend.settings.update_app(|app| {
        app.romm_download_folder = romm_dir.display().to_string();
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    while backend.library().len() != 2 {
        assert!(Instant::now() < deadline, "test library did not load");
        std::thread::sleep(Duration::from_millis(10));
    }

    let (handle, view) = open_with_backend(cx, backend);

    let configured = Arc::new(AtomicBool::new(false));
    let sync_calls = Arc::new(AtomicUsize::new(0));
    let cfg_hook = configured.clone();
    let sync_hook = sync_calls.clone();
    cx.update(|cx| {
        irori_ui::hooks::install(
            irori_ui::hooks::Hooks {
                romm_configured: Some(Arc::new(move |_| cfg_hook.load(Ordering::Relaxed))),
                sync_romm: Some(Arc::new(move |_| {
                    sync_hook.fetch_add(1, Ordering::Relaxed);
                    gpui_kit::Task::ready(Ok(irori_ui::hooks::RommSyncSummary {
                        platforms: 1,
                        games: 2,
                        added: 0,
                        removed: 0,
                    }))
                })),
                ..Default::default()
            },
            cx,
        );
    });

    // When RomM is not configured, Quick Menu omits SyncRomm and page omits SyncRomm.
    cx.read(|cx| {
        assert!(!view.read(cx).menu(cx).contains(&MenuItem::SyncRomm));
    });
    let romm_id_uninstalled = GameId::new(Runner::Emulation, "romm:501");
    view.update(cx, |v, cx| v.open_page(romm_id_uninstalled.clone(), cx));
    cx.read(|cx| {
        let v = view.read(cx);
        let rows = v.current_page_rows(&romm_uninstalled, cx);
        assert_eq!(rows[0], PageRow::Action(GameAction::Install));
        assert!(!rows.contains(&PageRow::Action(GameAction::SyncRomm)));
    });

    // Enable RomM hook: Quick Menu shows SyncRomm and page shows SyncRomm.
    configured.store(true, Ordering::Relaxed);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.menu(cx).contains(&MenuItem::SyncRomm));
        let rows = v.current_page_rows(&romm_uninstalled, cx);
        assert_eq!(rows[0], PageRow::Action(GameAction::Install));
        assert!(rows.contains(&PageRow::Action(GameAction::SyncRomm)));
    });

    // Activating MenuItem::SyncRomm invokes the sync_romm hook.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_menu_item(MenuItem::SyncRomm, window, cx);
        });
    })
    .unwrap();
    wait_for(cx, |_| sync_calls.load(Ordering::Relaxed) == 1);

    // Pressing Confirm (A) on the uninstalled RomM page installs into effective_romm_download_folder.
    cx.dispatch_action(handle, gamepad::Confirm);
    let deadline = Instant::now() + Duration::from_secs(10);
    while store_ref.installed_dir.lock().is_none() {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "RomM install did not reach store"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        store_ref.installed_dir.lock().as_deref(),
        Some(romm_dir.as_path())
    );

    // Installed RomM game leads with Play (and still offers SyncRomm + Uninstall).
    let romm_id_installed = GameId::new(Runner::Emulation, "romm:502");
    view.update(cx, |v, cx| v.open_page(romm_id_installed, cx));
    cx.read(|cx| {
        let v = view.read(cx);
        let rows = v.current_page_rows(&romm_installed, cx);
        assert_eq!(rows[0], PageRow::Action(GameAction::Play));
        assert!(rows.contains(&PageRow::Action(GameAction::SyncRomm)));
        assert!(rows.contains(&PageRow::Action(GameAction::Uninstall)));
    });
}
