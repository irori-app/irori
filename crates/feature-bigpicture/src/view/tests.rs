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

    // Enter opens the game's page; Right on Favourite (below Play, Play with
    // logs, PlayStatus, and Performance) toggles it.
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.is_page_open());
        assert_eq!(
            v.page.as_ref().map(|p| &p.id),
            Some(&GameId::new(Runner::Gog, "a"))
        );
    });
    for _ in 0..4 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Right);
    let alpha = GameId::new(Runner::Gog, "a");
    wait_for(cx, |cx| models(cx).library.read(cx).is_favourite(&alpha));

    // Uninstall asks first; Back answers the question, not the page.
    // (Show log, Uninstall.)
    cx.simulate_keystrokes(handle, "down down enter");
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

    // Back on the Library returns Home; default shelves show Installed (+ collections).
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Home);
        let kinds: Vec<RowKind> = v.rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, vec![RowKind::Installed]);
        assert!(
            !irori_ui::models(cx)
                .library
                .read(cx)
                .user
                .favourites
                .is_empty()
        );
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

    // Charlie's page: Play, Play with logs, PlayStatus, Performance, Favourite, Show log.
    // Opened directly: tests share a data folder, so Home's shelves depend on
    // what the others favourited.
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    for _ in 0..5 {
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

    // Alpha's page: Play, Play with logs, PlayStatus, Performance, Favourite, Show log.
    view.update(cx, |v, cx| v.open_page(alpha.clone(), cx));
    for _ in 0..5 {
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
        assert_eq!(rows[6], PageRow::LogErrors);
        assert_eq!(rows[7], PageRow::LogFilter);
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

    // Menu tab opens the theme editor directly (no longer inside Controllers).
    cx.simulate_keystrokes(handle, "m");
    let themes_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == crate::quick_access::QuickRow::Menu(crate::model::MenuItem::Themes))
            .unwrap()
    });
    for _ in 0..themes_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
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
    cx.simulate_keystrokes(handle, "m");
    for _ in 0..themes_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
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
    // Opening the menu asks again; Power row at the bottom opens the Steam-style Power modal.
    cx.simulate_keystrokes(handle, "m");
    wait_for(cx, |cx| !view.read(cx).power.is_empty());
    let rows = cx.read(|cx| view.read(cx).quick_rows(cx));
    assert_eq!(rows.last(), Some(&crate::quick_access::QuickRow::OpenPower));
    for _ in 0..rows.len() {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PowerMenu { ix: 0 })));

    // Power off (index 1, after Sleep) asks first with Cancel focused; Cancel does nothing.
    cx.dispatch_action(handle, gamepad::Down);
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

    // Confirming Sleep (index 0 in Power modal) executes it through the backend.
    view.update(cx, |v, cx| v.open_power_menu(cx));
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
    cx.simulate_keystrokes(handle, "m pagedown pagedown");
    cx.run_until_parked();
    let ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == crate::quick_access::QuickRow::AudioOutput)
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
    use super::NavSnap;
    use crate::nav_sound::Cue;
    use gamepad::GamepadInput as I;
    let idle = NavSnap::default();
    let menu = NavSnap {
        has_overlay: true,
        ..Default::default()
    };
    let modal = NavSnap {
        has_overlay: true,
        overlay_is_modal: true,
        ..Default::default()
    };
    let kb = NavSnap {
        osk_or_search: true,
        ..Default::default()
    };
    assert_eq!(
        super::resolve_nav_cue(I::Down, &idle, &idle, true, false),
        Some(Cue::Move)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Down, &idle, &idle, false, false),
        Some(Cue::Bump),
        "at an edge"
    );
    assert_eq!(
        super::resolve_nav_cue(I::Down, &idle, &idle, false, true),
        Some(Cue::Move),
        "editor"
    );
    assert_eq!(
        super::resolve_nav_cue(I::Confirm, &idle, &idle, false, false),
        Some(Cue::Confirm)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Back, &idle, &idle, true, false),
        Some(Cue::Back)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Back, &idle, &idle, false, false),
        None
    );
    assert_eq!(
        super::resolve_nav_cue(I::NextPage, &idle, &idle, true, false),
        Some(Cue::Tab)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Menu, &idle, &menu, true, false),
        Some(Cue::MenuOpen)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Confirm, &menu, &modal, true, false),
        Some(Cue::MenuOpen)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Back, &menu, &idle, true, false),
        Some(Cue::MenuClose)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Search, &idle, &kb, true, false),
        Some(Cue::KeyboardOpen)
    );
    assert_eq!(
        super::resolve_nav_cue(I::Back, &kb, &idle, true, false),
        Some(Cue::MenuClose)
    );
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
                hltb: super::page::HltbSummary::from_hours(11, 18, 28),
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
fn unified_four_tab_sidebar_navigates_with_controller(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Guide opens the unified left sidebar on the Menu tab.
    cx.dispatch_action(handle, gamepad::Guide);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(v.quick_tab, crate::quick_access::QuickTab::Menu);
    });
    draw(cx);
    // Navigate down from Home -> Library and confirm.
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Library);
        assert_eq!(v.overlay, None);
    });

    // Menu opens the same unified sidebar; shoulders switch through all 4 tabs.
    cx.dispatch_action(handle, gamepad::Menu);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(v.quick_tab, crate::quick_access::QuickTab::Menu);
    });
    for expected in [
        crate::quick_access::QuickTab::Performance,
        crate::quick_access::QuickTab::Audio,
        crate::quick_access::QuickTab::Controllers,
        crate::quick_access::QuickTab::Menu,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.read(|cx| {
            assert_eq!(view.read(cx).quick_tab, expected);
            if expected == crate::quick_access::QuickTab::Controllers {
                let rows = view.read(cx).quick_rows(cx);
                assert!(rows.contains(&crate::quick_access::QuickRow::GlyphStyle));
                assert!(rows.contains(&crate::quick_access::QuickRow::ConfirmButton));
                assert!(rows.contains(&crate::quick_access::QuickRow::HidePointer));
                assert!(rows.contains(&crate::quick_access::QuickRow::GameRemapEnabled));
                assert!(
                    !rows
                        .iter()
                        .any(|r| matches!(r, crate::quick_access::QuickRow::Menu(_)))
                );
            }
        });
        draw(cx);
    }

    // Menu tab toggles offline mode via controller.
    let offline_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == crate::quick_access::QuickRow::OfflineMode)
            .unwrap()
    });
    for _ in 0..offline_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    assert!(!cx.read(|cx| irori_ui::backend(cx).working_offline()));
    cx.dispatch_action(handle, gamepad::Confirm);
    assert!(cx.read(|cx| irori_ui::backend(cx).working_offline()));
    cx.dispatch_action(handle, gamepad::Confirm);
    assert!(!cx.read(|cx| irori_ui::backend(cx).working_offline()));

    // Guide closes the sidebar cleanly.
    cx.dispatch_action(handle, gamepad::Guide);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn session_restores_tab_and_page_when_reentering_big_picture(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Library));
    cx.dispatch_action(handle, gamepad::Confirm);
    let page_id = cx.read(|cx| view.read(cx).page.as_ref().map(|p| p.id.clone()));
    assert!(page_id.is_some());

    // Saving session state and constructing a fresh BigPictureView restores tab & page.
    let saved = cx.read(|cx| {
        let v = view.read(cx);
        crate::session::BigPictureSession {
            tab: v.tab,
            grid: v.grid.clone(),
            home_focus: v.home_focus,
            library_filter: v.library.filter.clone(),
            library_ix: v.library.ix,
            page_id: v.page.as_ref().map(|p| p.id.clone()),
            show_log: v.show_log,
        }
    });
    cx.update(|cx| crate::session::save(saved, cx));

    let view2 = cx
        .update_window(handle, |_, w, cx| cx.new(|cx| BigPictureView::new(w, cx)))
        .unwrap();
    cx.read(|cx| {
        let v2 = view2.read(cx);
        assert_eq!(v2.tab, Tab::Library);
        assert_eq!(v2.page.as_ref().map(|p| p.id.clone()), page_id);
    });
}

#[gpui_kit::test]
fn mod_store_manage_sheet_and_uninstall_options_work_with_controller(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };
    let alpha = GameId::new(Runner::Gog, "a");

    // Open Manage sheet for an installed game, cycle PlayStatus, draw, then open Mod Store.
    view.update(cx, |v, cx| v.open_manage_sheet(alpha.clone(), cx));
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::ManageGame {
                id: alpha.clone(),
                ix: 0
            })
        )
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Right);
    wait_for(cx, |cx| irori_ui::play_status::of(&alpha, cx).is_some());

    // Open Uninstall options sheet and toggle Delete files option (row 2).
    view.update(cx, |v, cx| v.open_uninstall_sheet(alpha.clone(), cx));
    draw(cx);
    assert!(cx.read(|cx| view.read(cx).uninstall_opts.delete_files));
    cx.dispatch_action(handle, gamepad::Down); // 1 (Confirm)
    cx.dispatch_action(handle, gamepad::Down); // 2 (Delete files)
    cx.dispatch_action(handle, gamepad::Confirm);
    assert!(!cx.read(|cx| view.read(cx).uninstall_opts.delete_files));
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Open Mod Store from Main Drawer (index 2: Home, Library, Mods) and switch tabs.
    cx.dispatch_action(handle, gamepad::Guide);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::ModStore)));
    draw(cx);
    cx.dispatch_action(handle, gamepad::NextPage);
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn performance_studio_opens_from_sidebar_and_cycles_all_tabs(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Open left sidebar -> RB to Performance -> verify 5 summary doors.
    cx.dispatch_action(handle, gamepad::Menu);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).quick_tab,
            crate::quick_access::QuickTab::Performance
        );
        let rows = view.read(cx).quick_rows(cx);
        assert!(rows.contains(&crate::quick_access::QuickRow::OpenPerfHud));
        assert!(rows.contains(&crate::quick_access::QuickRow::OpenPerfUpscaling));
        assert!(rows.contains(&crate::quick_access::QuickRow::OpenPerfSystem));
    });
    draw(cx);

    // Confirm on first card (HUD) opens Performance Studio on Hud tab.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio));
        let st = view.read(cx).perf_studio.as_ref().unwrap();
        assert_eq!(st.tab, super::perf_studio::PerfTab::Hud);
    });
    draw(cx);

    // Toggle HUD on, step preset, and open Scope Picker (Y) to switch to focused game.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Search);
    cx.read(|cx| {
        let st = view.read(cx).perf_studio.as_ref().unwrap();
        assert!(st.scope_picker.is_some(), "Y opens inline game switcher");
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let st = view.read(cx).perf_studio.as_ref().unwrap();
        assert!(st.scope_picker.is_none());
        assert!(matches!(
            st.scope,
            super::perf_studio::PerfScope::Game(_, _)
        ));
    });
    draw(cx);

    // Cycle through all remaining 4 tabs (FrameGen, PostFx, Upscaling, System) and render each.
    for expected in [
        super::perf_studio::PerfTab::FrameGen,
        super::perf_studio::PerfTab::PostFx,
        super::perf_studio::PerfTab::Upscaling,
        super::perf_studio::PerfTab::System,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.read(|cx| {
            let st = view.read(cx).perf_studio.as_ref().unwrap();
            assert_eq!(st.tab, expected);
        });
        cx.dispatch_action(handle, gamepad::Right);
        draw(cx);
    }

    // Reset active tab (Alt / X), then close with Back.
    cx.dispatch_action(handle, gamepad::Alt);
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).perf_studio.is_none());
    });
}

#[gpui_kit::test]
fn performance_studio_syncs_desktop_custom_preset_gpu_junction_and_upscalers(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx);

    // Seed a Desktop global custom vertical preset with edge GPU temp + VRAM
    // (the exact case that previously made the GPU toggle falsely report Off).
    let mut desktop_custom =
        irori_core::MangoHudProfile::from_preset(irori_core::HudPreset::Custom);
    desktop_custom.gpu_stats = true;
    desktop_custom.gpu_temp = true;
    desktop_custom.gpu_junction_temp = false;
    desktop_custom.vram = true;
    desktop_custom.gpu_fan = true;
    desktop_custom.ram = true;
    desktop_custom.fps_1_low = true;
    let snap = desktop_custom.custom_snapshot();
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.hud.custom_preset = Some(snap);
            app.hud
                .mangohud
                .apply_preset(irori_core::HudPreset::MinimalFps);
        });
    });

    // Open Performance Studio on HUD tab and switch preset to Custom V.
    view.update(cx, |v, cx| {
        v.open_perf_studio(super::perf_studio::PerfTab::Hud, cx);
    });
    // Cycle Preset from MinimalFps -> HorizontalCompact -> BalancedGaming -> FullDiagnostics -> Custom.
    for _ in 0..4 {
        view.update(cx, |v, cx| {
            v.perf_studio_apply_row(super::perf_studio::PerfRow::HudPreset, 1, cx);
        });
    }
    wait_for(cx, |cx| {
        let app = &models(cx).settings.read(cx).app;
        app.hud.mangohud.preset == irori_core::HudPreset::Custom && app.hud.mangohud.gpu_fan
    });
    cx.read(|cx| {
        let p = &models(cx).settings.read(cx).app.hud.mangohud;
        assert!(p.gpu_fan, "should hydrate Desktop's saved custom_preset");
        assert!(p.ram);
        assert!(p.fps_1_low);
    });

    // Desktop's custom preset already has GPU stats enabled, so toggling GPU
    // once turns all GPU fields off and toggling a second time enables GPU with
    // junction temperature (not edge temp) and mirrors to app.hud.custom_preset.
    cx.read(|cx| {
        let v = view.read(cx);
        let snap = v.perf_snapshot(cx);
        let (_, ctrl) = v.perf_row_meta(&super::perf_studio::PerfRow::MetricGpu, &snap);
        assert!(matches!(
            ctrl,
            super::perf_studio::rows::RowControl::Toggle(true)
        ));
    });
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(super::perf_studio::PerfRow::MetricGpu, 1, cx);
    });
    wait_for(cx, |cx| {
        let m = &models(cx).settings.read(cx).app.hud.mangohud;
        !m.gpu_stats && !m.vram && !m.gpu_temp && !m.gpu_junction_temp
    });
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(super::perf_studio::PerfRow::MetricGpu, 1, cx);
    });
    wait_for(cx, |cx| {
        models(cx)
            .settings
            .read(cx)
            .app
            .hud
            .mangohud
            .gpu_junction_temp
    });
    cx.read(|cx| {
        let hud = &models(cx).settings.read(cx).app.hud;
        assert!(hud.mangohud.gpu_stats);
        assert!(hud.mangohud.gpu_junction_temp);
        assert!(!hud.mangohud.gpu_temp);
        assert!(hud.mangohud.vram);
        assert!(
            hud.custom_preset
                .as_ref()
                .is_some_and(|c| c.gpu_junction_temp && !c.gpu_temp)
        );
    });

    // Toggling Orientation on Custom switches cleanly to CustomHorizontal.
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(super::perf_studio::PerfRow::HudOrientation, 1, cx);
    });
    wait_for(cx, |cx| {
        let m = &models(cx).settings.read(cx).app.hud.mangohud;
        m.orientation == irori_core::HudOrientation::Horizontal
            && m.preset == irori_core::HudPreset::CustomHorizontal
    });

    // Cycle OptiScaler DX12 upscaler (auto -> xess) and OptiScaler FSR 4 mode (Off -> RDNA 4 -> RDNA 2/3).
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(super::perf_studio::PerfRow::OptiDx12Upscaler, 1, cx);
        v.perf_studio_apply_row(super::perf_studio::PerfRow::OptiFsr4Mode, 1, cx);
        v.perf_studio_apply_row(super::perf_studio::PerfRow::OptiFsr4Mode, 1, cx);
    });
    wait_for(cx, |cx| {
        let g = &models(cx).settings.read(cx).app.game;
        g.optiscaler.dx12_upscaler == "xess"
            && g.optiscaler.force_fsr4_i8
            && g.fsr4_rdna3_upgrade
            && !g.fsr4_upgrade
    });

    // Cleanly close Studio.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn performance_studio_collapses_off_sections_and_syncs_steam_launch_options(
    cx: &mut TestAppContext,
) {
    use super::perf_studio::steam_sync::SteamSyncStatus;
    use super::perf_studio::{PerfRow, PerfScope, PerfTab};
    use irori_ui::hooks::{Hooks, SteamLaunchState};

    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Track applied Steam launch calls: (app_id, line, close_steam, relaunch_silent).
    type SteamCall = (String, Option<String>, bool, bool);
    let applied = Arc::new(parking_lot::Mutex::new(Vec::<SteamCall>::new()));
    let applied_hook = applied.clone();

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.hud.mode = irori_core::GlobalHudMode::Off;
            app.game.vkbasalt.enabled = false;
            app.game.gamescope.enabled = Some(false);
        });
        irori_ui::hooks::install(
            Hooks {
                steam_launch_state: Some(Arc::new(|_app_id, _cx| {
                    gpui_kit::Task::ready(Ok(SteamLaunchState {
                        line: None,
                        steam_running: true,
                        can_close_steam: true,
                    }))
                })),
                apply_steam_launch: Some(Arc::new(
                    move |app_id, line, close_steam, relaunch_silent, _cx| {
                        applied_hook
                            .lock()
                            .push((app_id, line, close_steam, relaunch_silent));
                        gpui_kit::Task::ready(Ok(()))
                    },
                )),
                ..Default::default()
            },
            cx,
        );
    });

    // Open Performance Studio on HUD tab: with HUD Off, only HudEnabled + FpsLimit appear.
    view.update(cx, |v, cx| v.open_perf_studio(PerfTab::Hud, cx));
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).perf_studio_rows(cx),
            vec![PerfRow::HudEnabled, PerfRow::FpsLimit]
        );
    });

    // Enable HUD -> split MetricFps and MetricFrametimeGraph rows appear.
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(PerfRow::HudEnabled, 1, cx)
    });
    wait_for(cx, |cx| {
        models(cx).settings.read(cx).app.hud.mode == irori_core::GlobalHudMode::IroriProfile
    });
    cx.read(|cx| {
        let rows = view.read(cx).perf_studio_rows(cx);
        assert!(rows.contains(&PerfRow::MetricFps));
        assert!(rows.contains(&PerfRow::MetricFrametimeGraph));
    });

    // Switch to PostFx (Off -> collapsed) and Upscaling (Gamescope Off -> collapsed; On + FSR -> exposes GamescopeResolution).
    view.update(cx, |v, _cx| {
        if let Some(st) = v.perf_studio.as_mut() {
            st.tab = PerfTab::PostFx;
        }
    });
    if cfg!(target_os = "linux") {
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).perf_studio_rows(cx),
                vec![PerfRow::VkBasaltEnabled]
            );
        });
    }
    view.update(cx, |v, _cx| {
        if let Some(st) = v.perf_studio.as_mut() {
            st.tab = PerfTab::Upscaling;
        }
    });
    if cfg!(target_os = "linux") {
        cx.read(|cx| {
            let rows = view.read(cx).perf_studio_rows(cx);
            assert!(rows.contains(&PerfRow::GamescopeEnabled));
            assert!(!rows.contains(&PerfRow::GamescopeUpscale));
            assert!(!rows.contains(&PerfRow::GamescopeResolution));
        });
        view.update(cx, |v, cx| {
            v.perf_studio_apply_row(PerfRow::GamescopeEnabled, 1, cx);
            v.perf_studio_apply_row(PerfRow::GamescopeUpscale, 1, cx);
        });
        wait_for(cx, |cx| {
            let gs = &models(cx).settings.read(cx).app.game.gamescope;
            gs.is_enabled() && gs.enable_upscaling
        });
        cx.read(|cx| {
            assert!(
                view.read(cx)
                    .perf_studio_rows(cx)
                    .contains(&PerfRow::GamescopeResolution)
            );
        });
        view.update(cx, |v, cx| {
            v.perf_studio_apply_row(PerfRow::GamescopeResolution, 1, cx);
        });
        wait_for(cx, |cx| {
            let gs = &models(cx).settings.read(cx).app.game.gamescope;
            gs.game_width == "1280" && gs.game_height == "720"
        });
    }

    // Scope Studio to a Steam game: on Linux, probe sees localconfig None while
    // HUD/Gamescope is on -> OutOfSync, and confirming syncs Launch Options.
    if cfg!(target_os = "linux") {
        let steam_id = GameId::new(Runner::Steam, "1091500");
        view.update(cx, |v, cx| {
            if let Some(st) = v.perf_studio.as_mut() {
                st.tab = PerfTab::Hud;
                st.scope = PerfScope::Game(steam_id.clone(), "Cyberpunk 2077".into());
                st.game_settings = Some(irori_core::GameSettings::default());
            }
            v.refresh_perf_game_probes(cx);
        });
        wait_for(cx, |cx| {
            view.read(cx)
                .perf_studio
                .as_ref()
                .is_some_and(|st| st.steam_sync.is_out_of_sync())
        });
        cx.read(|cx| {
            let rows = view.read(cx).perf_studio_rows(cx);
            assert_eq!(rows.first(), Some(&PerfRow::SteamApply));
        });
        draw(cx);

        // Activating SteamApply while Steam is running opens inline 10-foot confirmation.
        view.update(cx, |v, _cx| {
            if let Some(st) = v.perf_studio.as_mut() {
                st.ix = 0;
            }
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).perf_studio.as_ref().unwrap().steam_confirm,
                Some(0)
            );
        });
        draw(cx);

        // Confirm closes Steam, writes composed Launch Options, relaunches silently, and marks Synced.
        cx.dispatch_action(handle, gamepad::Confirm);
        wait_for(cx, |cx| {
            view.read(cx)
                .perf_studio
                .as_ref()
                .is_some_and(|st| st.steam_sync == SteamSyncStatus::Synced)
        });
        let calls = applied.lock().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "1091500");
        assert!(
            calls[0]
                .1
                .as_deref()
                .is_some_and(|s| s.contains("%command%"))
        );
        assert!(calls[0].2, "must close Steam when running");
        assert!(
            calls[0].3,
            "must relaunch Steam silently when it was running"
        );
    }
}

#[gpui_kit::test]
fn startup_intro_renders_and_skips_cleanly_on_any_input(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);

    // Trigger startup splash explicitly (auto-skipped in cfg!(test) by default).
    let _ = cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.start_intro_for_test(w, cx));
    });
    cx.read(|cx| assert!(view.read(cx).intro.is_some()));

    // Render with the splash active so all 4 SVG layers and wordmark execute.
    let _ = cx.update_window(handle, |_, w, cx| {
        let _ = w.draw(cx);
    });

    // Guide (Home button) and directional nudges must not skip the splash or leak to Home.
    cx.dispatch_action(handle, gamepad::Guide);
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(
            v.intro.is_some(),
            "Guide/directional input must not cancel the startup splash"
        );
        assert!(
            v.overlay.is_none(),
            "Guide must not open sidebar during splash"
        );
    });

    // Confirm during splash must dismiss the splash without opening a game page.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(
            v.intro.is_none(),
            "splash should dismiss immediately on deliberate Confirm past grace period"
        );
        assert!(
            v.page.is_none(),
            "skip input must not leak to Home and open a game page"
        );
    });

    // During LeadIn (just opened), even Confirm must be ignored so bounces never skip the logo.
    let _ = cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.start_intro_lead_in_for_test(w, cx));
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(
            v.intro.is_some(),
            "splash must not skip during initial LeadIn anti-bounce window"
        );
        assert!(v.page.is_none());
    });
}

#[gpui_kit::test]
fn mod_hub_decouples_menu_from_home_and_switches_games(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    let charlie = GameId::new(Runner::Legendary, "c");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Move Home focus onto Charlie before opening Menu -> Mods.
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).focused_game().map(|g| g.id()),
            Some(charlie.clone())
        );
    });

    // Open Menu -> Mods (row 2: Home, Library, Mods).
    cx.dispatch_action(handle, gamepad::Guide);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);

    cx.read(|cx| {
        let ms = view.read(cx).mod_store.as_ref().expect("mod_store open");
        assert_eq!(ms.focus, super::mod_store::ModStoreFocus::Games);
        assert!(ms.opened_from_menu);
        assert_eq!(
            ms.games.len(),
            2,
            "only installed games should appear in the Mod Hub rail"
        );
        assert_eq!(
            ms.current_game().map(|g| g.id()),
            Some(alpha.clone()),
            "Menu -> Mods must not lock onto Home's focused game"
        );
    });

    // Step down to Charlie (Legendary / non-Steam): Workshop tab must not appear.
    cx.dispatch_action(handle, gamepad::Down);
    draw(cx);
    cx.read(|cx| {
        let ms = view.read(cx).mod_store.as_ref().unwrap();
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie.clone()));
        assert!(!ms.is_current_game_steam());
        assert!(
            !super::mod_store::ModSourceTab::visible_for_game(false)
                .contains(&super::mod_store::ModSourceTab::Workshop)
        );
        assert!(
            super::mod_store::ModSourceTab::visible_for_game(true)
                .contains(&super::mod_store::ModSourceTab::Workshop)
        );
    });

    // Cycle source tabs on non-Steam game: All -> Installed -> Thunderstore.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().tab,
            super::mod_store::ModSourceTab::Installed
        );
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().tab,
            super::mod_store::ModSourceTab::Thunderstore
        );
    });

    // Confirm moves focus into the Mods pane; Left returns to Games; Back steps back then closes.
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().focus,
            super::mod_store::ModStoreFocus::Mods
        );
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().focus,
            super::mod_store::ModStoreFocus::Games
        );
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().focus,
            super::mod_store::ModStoreFocus::Mods
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).mod_store.as_ref().unwrap().focus,
            super::mod_store::ModStoreFocus::Games
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Reopening from Menu remembers the last browsed game (Charlie) within the session.
    view.update(cx, |v, cx| v.open_mod_store(None, cx));
    cx.read(|cx| {
        let ms = view.read(cx).mod_store.as_ref().unwrap();
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie));
        assert_eq!(ms.focus, super::mod_store::ModStoreFocus::Games);
    });
}

#[gpui_kit::test]
fn mod_hub_from_game_focuses_mods_and_game_osk_filters_rail(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let charlie = GameId::new(Runner::Legendary, "c");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Opening directly for a game starts on Mods and Back closes directly.
    view.update(cx, |v, cx| v.open_mod_store(Some(charlie.clone()), cx));
    draw(cx);
    cx.read(|cx| {
        let ms = view.read(cx).mod_store.as_ref().unwrap();
        assert_eq!(ms.focus, super::mod_store::ModStoreFocus::Mods);
        assert!(!ms.opened_from_menu);
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie.clone()));
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Open from Menu and press Search (Y) on the Games rail -> opens game-filter OSK.
    view.update(cx, |v, cx| v.open_mod_store(None, cx));
    cx.dispatch_action(handle, gamepad::Search);
    draw(cx);
    cx.read(|cx| {
        let (target, _) = view
            .read(cx)
            .active_osk()
            .expect("OSK should open for game filter");
        assert_eq!(target, super::osk::OskTarget::ModStoreGames);
    });

    // Apply a game filter query and verify the left rail narrows cleanly.
    view.update(cx, |v, cx| {
        if let Some(ms) = &mut v.mod_store {
            ms.game_query = "charlie".into();
            ms.game_ix = 0;
        }
        cx.notify();
    });
    draw(cx);
    cx.read(|cx| {
        let ms = view.read(cx).mod_store.as_ref().unwrap();
        assert_eq!(ms.filtered_game_indices().len(), 1);
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie));
    });
}

#[gpui_kit::test]
fn media_activity_hub_navigates_all_tabs_filters_lightbox_and_note_reader(cx: &mut TestAppContext) {
    use std::path::PathBuf;

    use chrono::NaiveDate;
    use irori_services::{JournalEntry, Screenshot, ScreenshotIndex, Session};

    use super::media_activity::{
        ActivityPeriod, ActivityScope, JournalBacklogFilter, MediaActivityTab, MediaFilter,
    };

    let (_userdata, handle, view) = open_exclusive_userdata(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    let charlie = GameId::new(Runner::Legendary, "c");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Add a journal note on Alpha so the Journal & Backlog tab has a readable entry.
    let note_day = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
    cx.update(|cx| {
        irori_ui::backend(cx).userdata.set_journal_entry(
            &alpha,
            note_day,
            JournalEntry {
                text: "Defeated the first boss with a parry build.".into(),
                ..Default::default()
            },
        );
    });
    wait_for(cx, |cx| {
        !models(cx)
            .library
            .read(cx)
            .user
            .journal_day(&alpha.key(), note_day)
            .is_empty()
    });

    // Open Menu and verify Downloads is gone and Media & Activity sits at row 3.
    cx.dispatch_action(handle, gamepad::Guide);
    draw(cx);
    cx.read(|cx| {
        let rows = view.read(cx).quick_rows(cx);
        assert_eq!(
            rows.get(3),
            Some(&crate::quick_access::QuickRow::NavMediaActivity),
            "Media & Activity should be directly after Home, Library, Mods"
        );
    });

    // Navigate down 3 times (Home -> Library -> Mods -> Media & Activity) and confirm.
    for _ in 0..3 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::MediaActivity));
        let st = view
            .read(cx)
            .media_activity
            .as_ref()
            .expect("media_activity open");
        assert_eq!(st.tab, MediaActivityTab::Activity);
        assert_eq!(st.period, ActivityPeriod::Month);
        assert_eq!(st.activity_scope, ActivityScope::Installed);
    });

    // Seed synthetic sessions and captures so every tab renders populated content.
    view.update(cx, |v, cx| {
        if let Some(st) = &mut v.media_activity {
            st.loading = false;
            st._task = None;
            st.sessions = vec![
                Session {
                    game: alpha.key(),
                    started: "2026-12-12T10:00:00+00:00".into(),
                    seconds: 3600,
                    crashed: false,
                    exit_code: None,
                },
                Session {
                    game: charlie.key(),
                    started: "2026-12-11T10:00:00+00:00".into(),
                    seconds: 1800,
                    crashed: false,
                    exit_code: None,
                },
            ];
            st.screenshots = ScreenshotIndex {
                shots: vec![
                    Screenshot {
                        path: PathBuf::from("/tmp/irori-test-alpha.png"),
                        taken: 1_700_000_200,
                        game: alpha.key(),
                        video: false,
                    },
                    Screenshot {
                        path: PathBuf::from("/tmp/irori-test-charlie.mp4"),
                        taken: 1_700_000_100,
                        game: charlie.key(),
                        video: true,
                    },
                ],
                folders: Vec::new(),
            };
        }
        cx.notify();
    });
    draw(cx);

    // Activity tab: Alt (X) cycles period (Month -> Year), Search (Y) cycles scope (Installed -> All).
    cx.dispatch_action(handle, gamepad::Alt);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().period,
            ActivityPeriod::Year
        );
    });
    cx.dispatch_action(handle, gamepad::Search);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .activity_scope,
            ActivityScope::All
        );
    });
    draw(cx);

    // RB switches to Media tab; Alt cycles media filter; Search (Y) opens game-filter OSK.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().tab,
            MediaActivityTab::Media
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Alt);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().media_filter,
            MediaFilter::Screenshots
        );
    });
    cx.dispatch_action(handle, gamepad::Search);
    draw(cx);
    cx.read(|cx| {
        let (target, _) = view
            .read(cx)
            .active_osk()
            .expect("OSK should open for Media game filter");
        assert_eq!(target, super::osk::OskTarget::MediaActivityGames);
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert!(view.read(cx).active_osk().is_none()));

    // Confirm on the screenshot opens fullscreen lightbox; Back closes lightbox.
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().lightbox,
            Some(0)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().lightbox,
            None
        );
    });

    // RB -> Achievements tab renders cleanly.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).media_activity.as_ref().unwrap().tab,
            MediaActivityTab::Achievements
        );
    });
    draw(cx);

    // RB -> Journal & Backlog tab; Confirm opens Note Reader; Back closes it; Alt cycles filter.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let st = view.read(cx).media_activity.as_ref().unwrap();
        assert_eq!(st.tab, MediaActivityTab::JournalBacklog);
        assert_eq!(st.journal_filter, JournalBacklogFilter::Notes);
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        let reader = view
            .read(cx)
            .media_activity
            .as_ref()
            .unwrap()
            .note_reader
            .as_ref()
            .expect("Note reader should open on Confirm");
        assert_eq!(reader.game_id, Some(alpha));
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .note_reader
                .is_none()
        );
    });
    cx.dispatch_action(handle, gamepad::Alt);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .journal_filter,
            JournalBacklogFilter::Playing
        );
    });
    draw(cx);

    // Back closes Media & Activity cleanly.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).media_activity.is_none());
    });
}

#[gpui_kit::test]
fn ingame_switch_opens_menu_without_splash_and_guide_does_not_open_from_desktop(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Returning to Big Picture from a running game opens QuickTab::Menu with
    // no startup splash so Resume is at row 0 and Performance is 1 RB away.
    cx.update(|cx| crate::overlay::switch_to_big_picture_from_game(alpha.clone(), cx));
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.intro.is_none(), "in-game switch must never play splash");
        assert_eq!(v.overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(v.quick_tab, crate::quick_access::QuickTab::Menu);
    });

    // Leaving Big Picture to Desktop: Guide must NOT hijack into Big Picture
    // (only Hold to open Big Picture opens it from Desktop).
    cx.update(|cx| irori_ui::nav::navigate(irori_ui::Route::Library, cx));
    cx.update(|cx| gamepad::dispatch_input(gamepad::GamepadInput::Guide, cx));
    cx.read(|cx| {
        assert_eq!(
            irori_ui::nav::navigator(cx).read(cx).current(),
            &irori_ui::Route::Library,
            "Guide/Home must remain free for Steam outside Big Picture"
        );
    });
}

#[gpui_kit::test]
fn game_page_right_pane_achievements_lightbox_and_perf_shortcut(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Open the first installed game's page.
    let game_id = cx.read(|cx| view.read(cx).focused_game().unwrap().id());
    view.update(cx, |v, cx| v.open_page(game_id.clone(), cx));
    draw(cx);

    // Seed rich extras: 3-milestone HLTB, full unlocked + locked + hidden achievements.
    view.update(cx, |v, cx| {
        if let Some(page) = &mut v.page {
            page._load_task = None;
            page.extras.hltb = super::page::HltbSummary::from_hours(10, 16, 25);
            page.extras.achievement_list = Some(Arc::new(vec![
                irori_core::Achievement {
                    id: "u1".into(),
                    name: "First Step".into(),
                    description: "Finish tutorial".into(),
                    visible: true,
                    rarity: 68.5,
                    unlocked_at: Some("2026-12-01T10:00:00Z".into()),
                    ..Default::default()
                },
                irori_core::Achievement {
                    id: "l1".into(),
                    name: "Rare Boss".into(),
                    description: "Defeat secret boss".into(),
                    visible: true,
                    rarity: 4.2,
                    ..Default::default()
                },
                irori_core::Achievement {
                    id: "h1".into(),
                    name: "Hidden Ending".into(),
                    description: "True ending spoiler".into(),
                    visible: false,
                    rarity: 14.0,
                    ..Default::default()
                },
            ]));
        }
        cx.notify();
    });

    // Action Dock includes PlayStatus and Performance rows.
    let rows = cx.read(|cx| {
        let v = view.read(cx);
        let g = v.page_game(cx).unwrap();
        v.current_page_rows(&g, cx)
    });
    assert!(rows.contains(&PageRow::PlayStatus));
    assert!(rows.contains(&PageRow::Performance));

    // Switch to Achievements tab via RB, enter right pane via D-pad Right from Play.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.pane_tab, PagePaneTab::Achievements);
        assert_eq!(p.focus, super::PageFocus::Pane);
        assert_eq!(p.ach_filter, super::AchievementFilter::All);
    });
    draw(cx);

    // Cycle filter All -> Unlocked -> Locked -> back to Locked list, reveal hidden achievement.
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.ach_filter, super::AchievementFilter::Locked);
    });
    // Sorted by rarity descending among locked: h1 (14.0%) comes first, then l1 (4.2%).
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert!(p.ach_revealed.contains("h1"));
    });
    draw(cx);

    // Back returns from Pane to Dock without closing the Game Page.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.focus, super::PageFocus::Dock);
    });

    // Activating Performance row opens Performance Studio directly scoped to this game.
    let perf_ix = rows
        .iter()
        .position(|r| *r == PageRow::Performance)
        .unwrap();
    view.update(cx, |v, cx| {
        if let Some(p) = &mut v.page {
            p.ix = perf_ix;
        }
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::PerfStudio));
        let st = v.perf_studio.as_ref().unwrap();
        assert_eq!(st.scope.game_id(), Some(&game_id));
    });
    if cfg!(target_os = "linux") {
        // Verify Upscaling has XessUpgrade and System (in Game scope) has AmdAntiLag + MesaGlthread.
        view.update(cx, |v, cx| {
            if let Some(st) = v.perf_studio.as_mut() {
                st.tab = super::perf_studio::PerfTab::Upscaling;
            }
            cx.notify();
        });
        let up_rows = cx.read(|cx| view.read(cx).perf_studio_rows(cx));
        assert!(up_rows.contains(&super::perf_studio::PerfRow::XessUpgrade));

        view.update(cx, |v, cx| {
            if let Some(st) = v.perf_studio.as_mut() {
                st.tab = super::perf_studio::PerfTab::System;
            }
            cx.notify();
        });
        let sys_rows = cx.read(|cx| view.read(cx).perf_studio_rows(cx));
        assert!(sys_rows.contains(&super::perf_studio::PerfRow::AmdAntiLag));
        assert!(sys_rows.contains(&super::perf_studio::PerfRow::MesaGlthread));
    }
    draw(cx);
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
