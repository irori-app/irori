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
use crate::model::{GameAction, MenuItem, PageRow, RowKind, Sort, StatusFilter};
use irori_bp_overlay::quick_access::{self, QuickRow};
use irori_ui::gamepad;
use irori_ui_bigpicture::hooks::SystemSheet;
use irori_ui_bigpicture::types::{PerfRow, PerfSnapshot, PickerKind};

impl BigPictureView {
    pub(super) fn qa(&self) -> Entity<quick_access::QuickAccessDrawer> {
        quick_access::entity(self.quick_access.as_deref().expect("quick_access mounted"))
            .expect("QuickAccessDrawer entity")
    }

    pub(super) fn tuning_view(&self) -> Entity<irori_bp_tuning::BpTuningView> {
        irori_bp_tuning::entity(self.tuning.as_deref().expect("tuning mounted"))
            .expect("BpTuningView entity")
    }

    pub(super) fn store_view(&self) -> Entity<irori_bp_store::BpStoreView> {
        irori_bp_store::entity(self.store.as_deref().expect("store mounted"))
            .expect("BpStoreView entity")
    }

    pub(super) fn quick_rows(&self, cx: &gpui_kit::App) -> Vec<QuickRow> {
        let _g = self.enter_bridge_read(cx);
        self.qa().read(cx).rows_now(cx)
    }

    pub(super) fn perf_snapshot(&self, cx: &gpui_kit::App) -> PerfSnapshot {
        self.tuning_view().read(cx).perf_snapshot(cx)
    }

    pub(super) fn perf_studio_rows(&self, cx: &gpui_kit::App) -> Vec<PerfRow> {
        self.tuning_view().read(cx).perf_studio_rows(cx)
    }

    pub(super) fn perf_studio_apply_row(
        &mut self,
        row: PerfRow,
        step: isize,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(None, cx, |this, _, cx| {
            this.tuning_view()
                .update(cx, |t, cx| t.perf_studio_apply_row(row, step, cx));
        });
    }

    pub(super) fn open_display_sheet(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.open_system_sheet(SystemSheet::Display, cx);
    }

    pub(super) fn open_wifi_sheet(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.open_system_sheet(SystemSheet::Wifi, cx);
    }

    pub(super) fn open_bluetooth_sheet(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.open_system_sheet(SystemSheet::Bluetooth, cx);
    }

    pub(super) fn activate_quick_row(
        &mut self,
        row: QuickRow,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let Some(w) = w.as_deref_mut() {
                this.qa().update(cx, |qa, cx| qa.activate_row(row, w, cx));
            }
        });
    }

    pub(super) fn change_quick_row(
        &mut self,
        row: QuickRow,
        step: isize,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let Some(w) = w.as_deref_mut() {
                this.qa()
                    .update(cx, |qa, cx| qa.change_row(row, step, w, cx));
            }
        });
    }

    pub(super) fn apply_picker_selection(
        &mut self,
        kind: PickerKind,
        ix: usize,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(Some(window), cx, |this, w, cx| {
            if let Some(w) = w.as_deref_mut() {
                this.tuning_view()
                    .update(cx, |t, cx| t.apply_picker_selection(kind, ix, w, cx));
            }
        });
    }

    pub(super) fn options_perf_rows(
        &self,
        tab: super::OptionsTab,
        game: &GameInfo,
        cx: &gpui_kit::App,
    ) -> Vec<PerfRow> {
        self.tuning_view().read(cx).options_perf_rows(tab, game, cx)
    }

    pub(super) fn perf_row_meta(
        &self,
        row: &PerfRow,
        snap: &PerfSnapshot,
        cx: &gpui_kit::App,
    ) -> (
        gpui_kit::SharedString,
        irori_ui_bigpicture::types::RowControl,
    ) {
        self.tuning_view().read(cx).perf_row_meta(row, snap)
    }

    pub(super) fn set_unified_fps_limit(
        &mut self,
        cap: Option<u32>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(None, cx, |this, _, cx| {
            this.tuning_view()
                .update(cx, |t, cx| t.set_unified_fps_limit(cap, cx));
        });
    }

    pub(super) fn set_unified_fps_limit_method(
        &mut self,
        method: irori_core::FpsLimitMethod,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.with_bridge(None, cx, |this, _, cx| {
            this.tuning_view()
                .update(cx, |t, cx| t.set_unified_fps_limit_method(method, cx));
        });
    }
}

struct FakeStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store for FakeStore {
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
/// Lock order when taking both locks: `USERDATA_LOCK` before `SETTINGS_LOCK`.
pub(super) static USERDATA_LOCK: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

/// Serializes tests that mutate shared on-disk `settings.json` against
/// parallel tests loading `SettingsService`.
pub(super) static SETTINGS_LOCK: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

struct ExclusiveSettingsGuard {
    backend: Backend,
    saved_app: irori_core::AppSettings,
    _lock: parking_lot::RwLockWriteGuard<'static, ()>,
}

impl Drop for ExclusiveSettingsGuard {
    fn drop(&mut self) {
        let saved_app = self.saved_app.clone();
        self.backend
            .settings
            .update_app(move |app| *app = saved_app);
    }
}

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
                runner: runner.clone(),
                games: games
                    .iter()
                    .filter(|g| g.runner_ref() == &runner)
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
    let _settings = SETTINGS_LOCK.read();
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

pub(super) fn open_with_backend(
    cx: &mut TestAppContext,
    backend: Backend,
) -> (AnyWindowHandle, Entity<BigPictureView>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    cx.update(|cx| {
        irori_ui_bigpicture::enable_test_mode();
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_bp_overlay::quick_access::install_hooks(cx);
        irori_bp_tuning::init(cx);
        irori_bp_store::init(cx);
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
    let backend = {
        let _settings = SETTINGS_LOCK.read();
        start_backend_unlocked()
    };
    let guard = ExclusiveUserdataGuard {
        backend: backend.clone(),
        _lock: lock,
    };
    let (handle, view) = open_with_backend(cx, backend);
    (guard, handle, view)
}

fn open_exclusive_settings(
    cx: &mut TestAppContext,
) -> (
    ExclusiveSettingsGuard,
    AnyWindowHandle,
    Entity<BigPictureView>,
) {
    let (backend, lock) = {
        let _userdata = USERDATA_LOCK.read();
        let lock = SETTINGS_LOCK.write();
        let backend = start_backend_unlocked();
        (backend, lock)
    };
    let saved_app = (*backend.settings.app()).clone();
    let guard = ExclusiveSettingsGuard {
        backend: backend.clone(),
        saved_app,
        _lock: lock,
    };
    let (handle, view) = open_with_backend(cx, backend);
    (guard, handle, view)
}

#[gpui_kit::test]
fn pending_backdrops_skip_intermediate_games_and_identical_art(cx: &mut TestAppContext) {
    let (_, view) = open(cx);
    let art = |url: &str| {
        Some(Arc::new(GameInfo {
            art_background: Some(url.to_owned()),
            ..GameInfo::default()
        }))
    };
    view.update(cx, |v, _| {
        v.replace_hero(art("a"));
        assert!(v.hero_blend.is_none());
        v.replace_hero(art("b"));
        assert!(v.hero_blend.is_some());
        v.replace_hero(art("a"));
        assert!(v.hero_blend.is_none(), "B was never painted");
        v.replace_hero(art("a"));
        assert!(v.hero_blend.is_none());
        v.replace_hero(None);
        assert!(v.hero.is_none());
        assert!(v.hero_blend.is_none());
    });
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

    // Enter opens the game's page; Right×3 + Confirm on Favourite toggles it.
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.is_page_open());
        assert_eq!(
            v.page.as_ref().map(|p| &p.id),
            Some(&GameId::new(Runner::Gog, "a"))
        );
    });
    for _ in 0..3 {
        cx.dispatch_action(handle, gamepad::Right);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    let alpha = GameId::new(Runner::Gog, "a");
    wait_for(cx, |cx| models(cx).library.read(cx).is_favourite(&alpha));

    // Uninstall lives in Options -> Manage and asks first; Back answers the
    // question, not the page.
    cx.dispatch_action(handle, gamepad::Left); // Options
    cx.dispatch_action(handle, gamepad::Confirm);
    let manage_len = cx.read(|cx| {
        let v = view.read(cx);
        let g = v.page_game(cx).unwrap();
        v.options_items(&g, v.page_state(&g, cx), super::OptionsTab::Manage, cx)
            .len()
    });
    for _ in 0..manage_len {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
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
    // Back returns from Options to Hero.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().map(|p| p.view),
            Some(super::PageView::Hero)
        );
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

    // Charlie's page: open Options -> Manage -> Show live log.
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    cx.dispatch_action(handle, gamepad::Right); // Status
    cx.dispatch_action(handle, gamepad::Right); // Options
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.page.as_ref().unwrap().view, super::PageView::Options);
        assert!(v.log.is_none());
    });
    // Row 0 is PlayWithLogs, row 1 is ShowLiveLog.
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    // Back returns to Hero where the live log renders.
    cx.dispatch_action(handle, gamepad::Back);
    draw(cx);
    wait_for(cx, |cx| view.read(cx).log_lines() == Some(2));

    // Leaving the page drops the panel; Back on Hero with show_log hides the log first,
    // then a second Back closes the page.
    cx.dispatch_action(handle, gamepad::Back);
    draw(cx);
    cx.read(|cx| assert!(!view.read(cx).show_log && view.read(cx).log.is_none()));
    view.update(cx, |v, cx| {
        v.show_log = true;
        cx.notify();
    });
    draw(cx);
    cx.read(|cx| assert!(view.read(cx).log.is_some()));
    view.update(cx, |v, cx| {
        v.page = None;
        cx.notify();
    });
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

    // Open Alpha's page and turn Show live log on.
    view.update(cx, |v, cx| {
        v.open_page(alpha.clone(), cx);
        v.show_log = true;
        cx.notify();
    });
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

    // Under Options -> Manage while Show live log is on: errors only + text filter.
    cx.read(|cx| {
        let v = view.read(cx);
        let game = v.page_game(cx).expect("page game");
        let items = v.options_items(
            &game,
            BigPictureView::game_state(&game, cx),
            super::OptionsTab::Manage,
            cx,
        );
        assert!(items.contains(&super::page::options::OptionItem::LogErrorsOnly));
        assert!(items.contains(&super::page::options::OptionItem::LogFilter));
        assert!(
            v.hints(cx)
                .iter()
                .any(|(inputs, _)| inputs.contains(&gamepad::GamepadInput::NextPage)),
            "a hint says the shoulders scroll the log"
        );
    });
    // Enter Options -> Manage, toggle LogErrorsOnly (ix 2), then activate LogFilter (ix 3).
    cx.dispatch_action(handle, gamepad::Right); // Status
    cx.dispatch_action(handle, gamepad::Right); // Options
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Down); // ShowLiveLog
    cx.dispatch_action(handle, gamepad::Down); // LogErrorsOnly
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    // Activate LogFilter (ix 3), which returns to Hero and opens the filter input.
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| assert_eq!(view.read(cx).log_lines(), Some(15)));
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
            HomeLayout::Shelves | HomeLayout::Wall | HomeLayout::Tiles => (-60., 0.),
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

    // A game's page lets native scrolling handle the wheel instead of hijacking bar focus.
    cx.simulate_keystrokes(handle, "enter");
    cx.read(|cx| assert!(view.read(cx).is_page_open()));
    let bar_ix =
        |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).page.as_ref().unwrap().bar_ix);
    wheel(cx, handle, -600., 0.);
    assert_eq!(bar_ix(cx), 0);
    wheel(cx, handle, 0., -60.);
    assert_eq!(bar_ix(cx), 0);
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
        let vertical = matches!(layout, HomeLayout::Compact | HomeLayout::Crossbar);
        if vertical {
            cx.dispatch_action(handle, gamepad::Down);
        } else {
            cx.dispatch_action(handle, gamepad::Right);
        }
        draw(cx);
        assert_eq!(focused_title(&view, cx), "Charlie", "{layout:?}");
        cx.simulate_keystrokes(handle, if vertical { "up" } else { "left" });
    }
    view.update(cx, |v, _| v.look.layout = HomeLayout::Shelves);

    // The theme editor lives under Customize, together with scale and launch artwork.
    cx.simulate_keystrokes(handle, "m");
    let customize = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == QuickRow::Customize)
            .unwrap()
    });
    for _ in 0..customize {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    let themes_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| {
                *r == irori_bp_overlay::quick_access::QuickRow::Menu(crate::model::MenuItem::Themes)
            })
            .unwrap()
    });
    assert_eq!(themes_ix, 0, "Appearance should be first under Customize");
    for _ in 0..themes_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(view.read(cx).look.editor.is_some()));
    draw(cx);

    // Left / Right never mutate Appearance rows; row 0 is Looks, row 1 is Layout.
    cx.simulate_keystrokes(handle, "right");
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert_eq!(look.layout(), HomeLayout::Shelves);
    });
    cx.dispatch_action(handle, gamepad::Down); // Layout (row 1)
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    // Visible layouts: Cinema (0), Shelves (1), Wall (2), Compact (3).
    cx.dispatch_action(handle, gamepad::Right); // Wall
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert!(view.read(cx).overlay.is_none());
        assert_eq!(look.layout(), HomeLayout::Wall);
        assert_eq!(look.layout, HomeLayout::Shelves);
    });
    draw(cx);

    // Pick Hearth (index 2 in 4-scheme gallery: Follow app, Noir, Hearth, Glacier) via Picker.
    // Switching colour scheme must NOT change Layout.
    cx.dispatch_action(handle, gamepad::Down); // Cover shape
    cx.dispatch_action(handle, gamepad::Down); // Colour scheme row
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right); // Noir
    cx.dispatch_action(handle, gamepad::Right); // Hearth
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert_eq!(look.theme().name, "Hearth");
        assert_eq!(look.layout(), HomeLayout::Wall);
    });
    // Pick a new accent color via visual Picker (including Hue bar slide via Down + Right).
    cx.dispatch_action(handle, gamepad::Down); // Accent
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Down); // focus continuous Hue bar
    cx.dispatch_action(handle, gamepad::Right); // slide Hue +5 deg
    cx.dispatch_action(handle, gamepad::Confirm);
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

    // Open Home shelves sub-picker (5 primary shelves) and toggle Favourites without closing picker.
    cx.dispatch_action(handle, gamepad::Down); // Expand cover
    cx.dispatch_action(handle, gamepad::Down); // Background
    cx.dispatch_action(handle, gamepad::Down); // Artwork blur
    cx.dispatch_action(handle, gamepad::Down); // Artwork opacity
    cx.dispatch_action(handle, gamepad::Down); // Animated artwork
    cx.dispatch_action(handle, gamepad::Down); // Home shelves
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    cx.dispatch_action(handle, gamepad::Down); // Favourites (index 1 of PRIMARY)
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
        assert!(
            view.read(cx)
                .look
                .theme()
                .shelves
                .contains(&crate::theme::ShelfKind::Favourites)
        );
    });
    cx.simulate_keystrokes(handle, "escape"); // close Home shelves picker
    cx.read(|cx| assert!(view.read(cx).overlay.is_none()));
    draw(cx);

    // Closing saves directly to UiPrefs without creating any `*-mine*` file on disk.
    cx.simulate_keystrokes(handle, "escape");
    cx.read(|cx| {
        let look = &view.read(cx).look;
        assert!(look.editor.is_none());
        assert_eq!(look.active, ThemeRef::BuiltIn("hearth".into()));
        assert_eq!(look.layout, HomeLayout::Wall);
        assert!(look.accent.is_some());
    });
    wait_for(cx, |cx| {
        let ui = &models(cx).settings.read(cx).app.ui;
        ui.big_picture_theme == "builtin:hearth"
            && ui.big_picture_layout == "wall"
            && !ui.big_picture_accent.is_empty()
            && ui
                .big_picture_shelves
                .as_ref()
                .is_some_and(|s| s.iter().any(|id| id == "favourites"))
    });
    let legacy_file = store::themes_dir().join("hearth-mine.irori-theme.json");
    assert!(
        !legacy_file.exists(),
        "must never auto-clone *-mine* theme files"
    );
    draw(cx);

    // Re-opening Appearance and choosing Reset to defaults restores Irori's defaults.
    cx.simulate_keystrokes(handle, "m");
    for _ in 0..customize {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    for _ in 0..themes_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    for _ in 0..12 {
        cx.simulate_keystrokes(handle, "down");
    }
    cx.simulate_keystrokes(handle, "enter"); // Reset to defaults
    cx.read(|cx| {
        let editor = view.read(cx).look.editor.as_ref().unwrap();
        assert_eq!(editor.source, ThemeRef::BuiltIn("irori".into()));
        assert_eq!(editor.layout, HomeLayout::default());
        assert!(editor.accent_override.is_none());
        assert!(editor.backdrop_override.is_none());
        assert_eq!(
            editor.backdrop_blur,
            irori_ui_bigpicture::backdrop_style::BackdropBlur::Auto
        );
        assert!(editor.backdrop_opacity.is_none());
        assert_eq!(
            editor.animated_artwork,
            irori_core::settings::AnimatedArtworkMode::Off
        );
        assert!(editor.shelves_override.is_none());
    });
    cx.simulate_keystrokes(handle, "escape");
    cx.read(|cx| assert!(view.read(cx).look.editor.is_none()));
    wait_for(cx, |cx| {
        let ui = &models(cx).settings.read(cx).app.ui;
        ui.big_picture_theme.is_empty()
            && ui.big_picture_accent.is_empty()
            && ui.big_picture_shelves.is_none()
    });

    // Bottom hint bar must not duplicate LB/RB tab switcher shown in the top bar.
    cx.read(|cx| {
        let hints = view.read(cx).hints(cx);
        assert!(
            !hints.iter().any(|(inputs, _)| {
                inputs
                    == &[
                        gamepad::GamepadInput::PrevPage,
                        gamepad::GamepadInput::NextPage,
                    ]
            }),
            "footer hints should not duplicate header LB/RB tab switcher"
        );
    });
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
    assert_eq!(
        rows.last(),
        Some(&irori_bp_overlay::quick_access::QuickRow::OpenPower)
    );
    for _ in 0..rows.len() {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::PowerMenu { ix: usize::MAX })
        )
    });

    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(view.read(cx).overlay.is_none()));
    assert!(power.done.lock().is_empty());
    view.update(cx, |v, cx| v.open_power_menu(cx));
    // Power off (index 1, after Sleep) asks first with Cancel focused; Cancel does nothing.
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

    // Confirming Sleep (index 0 in Power modal) executes it through the backend.
    view.update(cx, |v, cx| v.open_power_menu(cx));
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Up);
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
            .position(|r| *r == irori_bp_overlay::quick_access::QuickRow::AudioOutput)
            .unwrap()
    });
    for _ in 0..ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.menu_label(MenuItem::SoundOutput).contains("tv speakers"));
        assert!(
            !v.hints(cx).iter().any(|(inputs, _)| inputs
                == &vec![gamepad::GamepadInput::Left, gamepad::GamepadInput::Right]),
            "selectors must not advertise Left/Right inline stepping"
        );
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.switching_output, "nothing to switch to");
        assert_eq!(v.overlay, Some(Overlay::Menu { ix }), "the menu stays");
    });

    // Multiple outputs open the centered AudioOutput picker and restore Menu on Back.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.outputs = Outputs::Ready(vec![output("tv", true), output("headset", false)]);
            cx.notify();
        })
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .unwrap()
                .kind,
            irori_ui_bigpicture::types::PickerKind::QuickChoice {
                row: irori_ui_bigpicture::types::QuickChoiceRow::AudioOutput,
            }
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix })));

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
        irori_ui_bigpicture::enable_test_mode();
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_bp_overlay::quick_access::install_hooks(cx);
        irori_bp_tuning::init(cx);
        irori_bp_store::init(cx);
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
fn page_views_render_in_dark_and_light_themes(cx: &mut TestAppContext) {
    use irori_core::settings::{ThemePreference, UiPrefs};
    use irori_services::{GameAchievements, Unlock};
    use irori_services_discover::{GameNewsResult, NewsKind, SteamNewsItem};

    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    view.update(cx, |v, cx| v.open_page(GameId::new(Runner::Gog, "a"), cx));
    draw(cx);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.view, super::PageView::Hero);
        assert_eq!(p.zone, super::HeroZone::ActionBar);
    });

    // Populate cached extras to exercise Hero, Options (all 8 tabs), Achievements, and News.
    view.update(cx, |v, cx| {
        if let Some(page) = &mut v.page {
            page._load_task = None;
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
                news: Some(GameNewsResult {
                    app_id: 1234,
                    via_steam: false,
                    items: vec![SteamNewsItem {
                        gid: "1".into(),
                        appid: 1234,
                        title: "Patch 1.2 Notes".into(),
                        url: String::new(),
                        is_external_url: false,
                        author: "Studio".into(),
                        contents: "Fixed crashes and improved frame pacing.".into(),
                        feedlabel: "Product Update".into(),
                        feedname: "steam_community_announcements".into(),
                        date: 1_760_000_000,
                        tags: Vec::new(),
                        kind: NewsKind::PatchNotes,
                    }],
                    offline: false,
                    rate_limited: false,
                }),
                ..Default::default()
            };
        }
        cx.notify();
    });

    // Render Hero, Options (all 8 tabs), Achievements, and News in Dark and Light themes.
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

        // Hero
        view.update(cx, |v, cx| {
            v.page.as_mut().unwrap().view = super::PageView::Hero;
            cx.notify();
        });
        draw(cx);

        // Options across all 8 tabs
        let game = cx.read(|cx| view.read(cx).page_game(cx).unwrap());
        view.update(cx, |v, cx| v.enter_options_view(&game, cx));
        for tab in super::OptionsTab::ALL {
            view.update(cx, |v, cx| v.set_options_tab(tab, cx));
            draw(cx);
        }

        // Inline Hero tabs (Overview, Achievements, News, Details)
        for tab in [
            super::HeroTab::Overview,
            super::HeroTab::Achievements,
            super::HeroTab::News,
            super::HeroTab::Details,
        ] {
            view.update(cx, |v, cx| {
                let p = v.page.as_mut().unwrap();
                p.select_hero_tab(tab, tab != super::HeroTab::Overview);
                cx.notify();
            });
            draw(cx);
        }
    }
}

#[gpui_kit::test]
fn controller_search_opens_virtual_keyboard_and_filters_live(cx: &mut TestAppContext) {
    use irori_ui::gamepad::GamepadInput;
    let (handle, view) = open(cx);
    let pad = |input: GamepadInput, cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            irori_bp_overlay::gamepad::route_in_window(input, window, cx);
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

    // L2 / R2 (PrevTrigger / NextTrigger) switch directly between shelves/collections
    // with wrapping while keeping focus on Games.
    cx.dispatch_action(handle, gamepad::NextTrigger);
    assert_eq!(focused_title(&view, cx), "Alpha");
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    cx.dispatch_action(handle, gamepad::PrevTrigger);
    assert_eq!(focused_title(&view, cx), "Bravo");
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
        assert_eq!(
            v.quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::Menu
        );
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

    // Menu opens the same unified sidebar; shoulders switch through all 5 tabs.
    cx.dispatch_action(handle, gamepad::Menu);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(
            v.quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::Menu
        );
    });
    for expected in [
        irori_bp_overlay::quick_access::QuickTab::Performance,
        irori_bp_overlay::quick_access::QuickTab::Audio,
        irori_bp_overlay::quick_access::QuickTab::Controllers,
        irori_bp_overlay::quick_access::QuickTab::System,
        irori_bp_overlay::quick_access::QuickTab::Menu,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.read(|cx| {
            assert_eq!(view.read(cx).quick_tab(cx), expected);
            if expected == irori_bp_overlay::quick_access::QuickTab::Controllers {
                let rows = view.read(cx).quick_rows(cx);
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::GlyphStyle));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::ConfirmButton));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::HidePointer));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::GameRemapEnabled));
                assert!(
                    !rows
                        .iter()
                        .any(|r| matches!(r, irori_bp_overlay::quick_access::QuickRow::Menu(_)))
                );
            }
            if expected == irori_bp_overlay::quick_access::QuickTab::System {
                let rows = view.read(cx).quick_rows(cx);
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenWifi));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenBluetooth));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenDisplay));
                assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OfflineMode));
            }
        });
        draw(cx);
    }

    // System tab toggles offline mode via controller (LB from Menu wraps to System).
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::System
        );
    });
    let offline_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == irori_bp_overlay::quick_access::QuickRow::OfflineMode)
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
    // Left/Right never mutates PlayStatus inline; Confirm opens the centered Picker
    // and returns cleanly to Overlay::ManageGame on selection.
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| assert_eq!(irori_ui::play_status::of(&alpha, cx), None));
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| irori_ui::play_status::of(&alpha, cx).is_some());
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::ManageGame {
                id: alpha.clone(),
                ix: 0
            })
        )
    });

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
            view.read(cx).quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::Performance
        );
        let rows = view.read(cx).quick_rows(cx);
        assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenPerfHud));
        assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenPerfUpscaling));
        assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::OpenPerfSystem));
    });
    draw(cx);

    // Confirm on first card (HUD) opens Performance Studio on Hud tab.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio));
        let st = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio
            .as_ref()
            .unwrap();
        assert_eq!(st.tab, irori_ui_bigpicture::types::PerfTab::Hud);
    });
    draw(cx);

    // Toggle HUD on, step preset, and open Scope Picker (Y) to switch to focused game.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Search);
    cx.read(|cx| {
        let st = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio
            .as_ref()
            .unwrap();
        assert!(st.scope_picker.is_some(), "Y opens inline game switcher");
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let st = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio
            .as_ref()
            .unwrap();
        assert!(st.scope_picker.is_none());
        assert!(matches!(
            st.scope,
            irori_ui_bigpicture::types::PerfScope::Game(_, _)
        ));
    });
    draw(cx);

    // Cycle through all remaining 4 tabs (FrameGen, PostFx, Upscaling, System) and render each.
    for expected in [
        irori_ui_bigpicture::types::PerfTab::FrameGen,
        irori_ui_bigpicture::types::PerfTab::PostFx,
        irori_ui_bigpicture::types::PerfTab::Upscaling,
        irori_ui_bigpicture::types::PerfTab::System,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.read(|cx| {
            let st = view
                .read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .unwrap();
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
        assert!(view.read(cx).tuning_view().read(cx).perf_studio.is_none());
    });
}

#[gpui_kit::test]
fn performance_studio_syncs_desktop_custom_preset_gpu_junction_and_upscalers(
    cx: &mut TestAppContext,
) {
    let (_settings, handle, view) = open_exclusive_settings(cx);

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
        v.open_perf_studio(irori_ui_bigpicture::types::PerfTab::Hud, cx);
    });
    // Cycle Preset from MinimalFps -> HorizontalCompact -> BalancedGaming -> FullDiagnostics -> Custom.
    for _ in 0..4 {
        view.update(cx, |v, cx| {
            v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::HudPreset, 1, cx);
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
        let (_, ctrl) = v.perf_row_meta(&irori_ui_bigpicture::types::PerfRow::MetricGpu, &snap, cx);
        assert!(matches!(
            ctrl,
            irori_ui_bigpicture::types::RowControl::Toggle(true)
        ));
    });
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::MetricGpu, 1, cx);
    });
    wait_for(cx, |cx| {
        let m = &models(cx).settings.read(cx).app.hud.mangohud;
        !m.gpu_stats && !m.vram && !m.gpu_temp && !m.gpu_junction_temp
    });
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::MetricGpu, 1, cx);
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
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::HudOrientation, 1, cx);
    });
    wait_for(cx, |cx| {
        let m = &models(cx).settings.read(cx).app.hud.mangohud;
        m.orientation == irori_core::HudOrientation::Horizontal
            && m.preset == irori_core::HudPreset::CustomHorizontal
    });

    // Cycle OptiScaler DX12 upscaler (auto -> xess) and OptiScaler FSR 4 mode (Off -> RDNA 4 -> RDNA 2/3).
    view.update(cx, |v, cx| {
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::OptiDx12Upscaler, 1, cx);
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::OptiFsr4Mode, 1, cx);
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::OptiFsr4Mode, 1, cx);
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
    use irori_ui::hooks::{Hooks, SteamLaunchState};
    use irori_ui_bigpicture::types::SteamSyncStatus;
    use irori_ui_bigpicture::types::{PerfRow, PerfScope, PerfTab};

    let (_settings, handle, view) = open_exclusive_settings(cx);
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
    let readback = applied.clone();

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.hud.mode = irori_core::GlobalHudMode::Off;
            app.game.vkbasalt.enabled = false;
            app.game.gamescope.enabled = Some(false);
        });
        irori_ui::hooks::install(
            Hooks {
                steam_launch_state: Some(Arc::new(move |_app_id, _cx| {
                    irori_ui::BackendTask::ready(Ok(SteamLaunchState {
                        line: readback
                            .lock()
                            .last()
                            .map(|c| c.1.clone())
                            .unwrap_or_else(|| Some("-novid".into())),
                        steam_running: true,
                        can_close_steam: true,
                    }))
                })),
                apply_steam_launch: Some(Arc::new(move |app_id, action, _cx| {
                    let irori_ui::hooks::SteamLaunchAction::Apply {
                        expected,
                        line,
                        restart,
                    } = action
                    else {
                        panic!("unexpected relaunch")
                    };
                    assert_eq!(expected.as_deref(), Some("-novid"));
                    applied_hook.lock().push((app_id, line, restart, restart));
                    irori_ui::BackendTask::ready(Ok(irori_ui::hooks::SteamLaunchResult::Complete))
                })),
                ..Default::default()
            },
            cx,
        );
    });

    wait_for(cx, |cx| {
        let app = &models(cx).settings.read(cx).app;
        app.hud.mode == irori_core::GlobalHudMode::Off
            && !app.game.vkbasalt.enabled
            && app.game.gamescope.enabled == Some(false)
    });

    // Open Performance Studio on HUD tab: with HUD Off, Windows shows the
    // external RTSS status card + HudEnabled (no Irori-managed FpsLimit),
    // while Linux/macOS show HudEnabled + FpsLimit.
    view.update(cx, |v, cx| v.open_perf_studio(PerfTab::Hud, cx));
    cx.read(|cx| {
        let expected = if cfg!(target_os = "windows") {
            vec![PerfRow::RtssStatus, PerfRow::HudEnabled]
        } else {
            vec![PerfRow::HudEnabled, PerfRow::FpsLimit]
        };
        assert_eq!(view.read(cx).perf_studio_rows(cx), expected);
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
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, _| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.tab = PerfTab::PostFx;
            }
        });
    });
    if cfg!(target_os = "linux") {
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).perf_studio_rows(cx),
                vec![PerfRow::VkBasaltEnabled]
            );
        });
    }
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, _| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.tab = PerfTab::Upscaling;
            }
        });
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
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.tab = PerfTab::Hud;
                    st.scope = PerfScope::Game(steam_id.clone(), "Cyberpunk 2077".into());
                    st.game_settings = Some(irori_core::GameSettings::default());
                }
                t.refresh_perf_game_probes(cx);
            });
        });
        wait_for(cx, |cx| {
            view.read(cx)
                .tuning_view()
                .read(cx)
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
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, _| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.ix = 0;
                }
            });
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .perf_studio
                    .as_ref()
                    .unwrap()
                    .steam_confirm,
                Some(1)
            );
        });
        draw(cx);

        // Cancel is safe by default. Move to Apply explicitly.
        cx.dispatch_action(handle, gamepad::Confirm);
        assert!(applied.lock().is_empty());
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.dispatch_action(handle, gamepad::Left);
        cx.dispatch_action(handle, gamepad::Confirm);
        wait_for(cx, |cx| {
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .is_some_and(|st| st.steam_sync == SteamSyncStatus::Synced)
        });
        let calls = applied.lock().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "1091500");
        assert!(calls[0].1.as_deref().is_some_and(|s| s.contains("-novid")));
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
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .expect("mod_store open");
        assert_eq!(ms.focus, irori_bp_store::mod_store::ModStoreFocus::Games);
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
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .unwrap();
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie.clone()));
        assert!(!ms.is_current_game_steam());
        assert!(
            !irori_bp_store::mod_store::ModSourceTab::visible_for_game(false)
                .contains(&irori_bp_store::mod_store::ModSourceTab::Workshop)
        );
        assert!(
            irori_bp_store::mod_store::ModSourceTab::visible_for_game(true)
                .contains(&irori_bp_store::mod_store::ModSourceTab::Workshop)
        );
    });

    // Cycle source tabs on non-Steam game: All -> Installed -> Thunderstore.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .tab,
            irori_bp_store::mod_store::ModSourceTab::Installed
        );
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .tab,
            irori_bp_store::mod_store::ModSourceTab::Thunderstore
        );
    });

    // Confirm moves focus into the Mods pane; Left returns to Games; Back steps back then closes.
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .focus,
            irori_bp_store::mod_store::ModStoreFocus::Mods
        );
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .focus,
            irori_bp_store::mod_store::ModStoreFocus::Games
        );
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .focus,
            irori_bp_store::mod_store::ModStoreFocus::Mods
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .unwrap()
                .focus,
            irori_bp_store::mod_store::ModStoreFocus::Games
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Reopening from Menu remembers the last browsed game (Charlie) within the session.
    view.update(cx, |v, cx| v.open_mod_store(None, cx));
    cx.read(|cx| {
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .unwrap();
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie));
        assert_eq!(ms.focus, irori_bp_store::mod_store::ModStoreFocus::Games);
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
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .unwrap();
        assert_eq!(ms.focus, irori_bp_store::mod_store::ModStoreFocus::Mods);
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
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .expect("mod store open");
        assert!(ms.osk.is_some(), "OSK should open for game filter");
        assert!(ms.osk_for_games);
    });

    // Apply a game filter query and verify the left rail narrows cleanly.
    view.update(cx, |v, cx| {
        v.store_view().update(cx, |s, cx| {
            if let Some(ms) = &mut s.mod_store {
                ms.game_query = "charlie".into();
                ms.game_ix = 0;
            }
            cx.notify();
        });
        cx.notify();
    });
    draw(cx);
    cx.read(|cx| {
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .unwrap();
        assert_eq!(ms.filtered_game_indices().len(), 1);
        assert_eq!(ms.current_game().map(|g| g.id()), Some(charlie));
    });
}

#[gpui_kit::test]
fn media_activity_hub_navigates_all_tabs_filters_lightbox_and_note_reader(cx: &mut TestAppContext) {
    use std::path::PathBuf;

    use chrono::NaiveDate;
    use irori_services::{JournalEntry, Screenshot, ScreenshotIndex, Session};

    use irori_bp_store::media_activity::{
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
            Some(&irori_bp_overlay::quick_access::QuickRow::NavMediaActivity),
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
            .store_view()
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
        v.store_view().update(cx, |s, cx| {
            if let Some(st) = &mut s.media_activity {
                st.loading = false;
                st.clear_task();
                st.sessions = vec![
                    Session {
                        game: alpha.key(),
                        started: "2026-12-12T10:00:00+00:00".into(),
                        seconds: 3600,
                        ..Default::default()
                    },
                    Session {
                        game: charlie.key(),
                        started: "2026-12-11T10:00:00+00:00".into(),
                        seconds: 1800,
                        ..Default::default()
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
        cx.notify();
    });
    draw(cx);

    // Activity tab: Alt (X) cycles period (Month -> Year), Search (Y) cycles scope (Installed -> All).
    cx.dispatch_action(handle, gamepad::Alt);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .period,
            ActivityPeriod::Year
        );
    });
    cx.dispatch_action(handle, gamepad::Search);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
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
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .tab,
            MediaActivityTab::Media
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Alt);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .media_filter,
            MediaFilter::Screenshots
        );
    });
    cx.dispatch_action(handle, gamepad::Search);
    draw(cx);
    cx.read(|cx| {
        let st = view
            .read(cx)
            .store_view()
            .read(cx)
            .media_activity
            .as_ref()
            .expect("media activity open");
        assert!(st.osk.is_some(), "OSK should open for Media game filter");
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .and_then(|st| st.osk)
                .is_none()
        );
    });

    // Confirm on the screenshot opens fullscreen lightbox; Back closes lightbox.
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .lightbox,
            Some(0)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .lightbox,
            None
        );
    });

    // RB -> Achievements tab renders cleanly.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .unwrap()
                .tab,
            MediaActivityTab::Achievements
        );
    });
    draw(cx);

    // RB -> Journal & Backlog tab; Confirm opens Note Reader; Back closes it; Alt cycles filter.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let st = view
            .read(cx)
            .store_view()
            .read(cx)
            .media_activity
            .as_ref()
            .unwrap();
        assert_eq!(st.tab, MediaActivityTab::JournalBacklog);
        assert_eq!(st.journal_filter, JournalBacklogFilter::Notes);
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw(cx);
    cx.read(|cx| {
        let reader = view
            .read(cx)
            .store_view()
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
                .store_view()
                .read(cx)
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
                .store_view()
                .read(cx)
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
        assert!(view.read(cx).store_view().read(cx).media_activity.is_none());
    });
}

#[test]
fn drawer_return_keeps_the_verified_game_and_rejects_restarts() {
    let started = std::time::Instant::now();
    let game = GameId::new(Runner::Gog, "a");
    let newer = GameId::new(Runner::Gog, "b");
    let bound = (game.clone(), started);
    let latest = || Some(newer.clone());
    assert_eq!(
        super::commands::select_return(None, |_| None, latest),
        latest()
    );
    assert_eq!(
        super::commands::select_return(Some(&bound), |_| Some(started), latest),
        Some(game)
    );
    for session in [None, Some(started + std::time::Duration::from_secs(1))] {
        assert_eq!(
            super::commands::select_return(Some(&bound), |_| session, latest),
            None
        );
    }
}

#[gpui_kit::test]
fn ingame_switch_opens_menu_without_splash_and_guide_does_not_open_from_desktop(
    cx: &mut TestAppContext,
) {
    let (_settings, handle, view) = open_exclusive_settings(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Returning to Big Picture from a running game lands directly on Home with
    // no startup splash and no auto-opened Quick Access sidebar, and guards
    // against stray Start/Menu presses during the brief handoff window.
    cx.update(|cx| irori_bp_overlay::overlay::switch_to_big_picture_from_game(alpha.clone(), cx));
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.intro.is_none(), "in-game switch must never play splash");
        assert!(
            v.overlay.is_none(),
            "in-game switch must land on Home without auto-opening the Quick Menu"
        );
        assert_eq!(v.tab, Tab::Home);
    });
    cx.dispatch_action(handle, gamepad::Menu);
    cx.read(|cx| {
        assert!(
            view.read(cx).overlay.is_none(),
            "Menu press right after in-game return must be ignored by the transition guard"
        );
    });

    // Leaving Big Picture to Desktop: Guide must NOT hijack into Big Picture
    // by default (`HoldButton::Start`), keeping Guide/Home free for Steam.
    cx.update(|cx| irori_ui::nav::navigate(irori_ui::Route::Library, cx));
    cx.update(|cx| irori_bp_overlay::gamepad::dispatch_input(gamepad::GamepadInput::Guide, cx));
    cx.read(|cx| {
        assert_eq!(
            irori_ui::nav::navigator(cx).read(cx).current(),
            &irori_ui::Route::Library,
            "Guide/Home must remain free for Steam outside Big Picture by default"
        );
    });

    // Opting into `HoldButton::Guide` opens Big Picture on a short Guide press
    // while Irori's Desktop window is focused and no game is running.
    cx.update_window(handle, |_, w, _| w.activate_window())
        .unwrap();
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.ui.big_picture_hold_button = irori_core::settings::HoldButton::Guide;
        });
    });
    wait_for(cx, |cx| {
        irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .big_picture_hold_button
            == irori_core::settings::HoldButton::Guide
    });
    cx.update(|cx| irori_bp_overlay::gamepad::dispatch_input(gamepad::GamepadInput::Guide, cx));
    cx.read(|cx| {
        assert_eq!(
            irori_ui::nav::navigator(cx).read(cx).current(),
            &irori_ui::Route::BigPicture,
            "HoldButton::Guide must open Big Picture from a focused Desktop window"
        );
    });

    // Even with `HoldButton::Guide`, Guide must not hijack while a game runs.
    cx.update(|cx| {
        irori_ui::nav::navigate(irori_ui::Route::Library, cx);
        irori_ui::backend(cx)
            .statuses
            .set(&alpha, irori_core::StatusKind::Playing);
    });
    wait_for(cx, |cx| {
        irori_ui::models(cx).statuses.read(cx).is_playing(&alpha)
    });
    cx.update(|cx| irori_bp_overlay::gamepad::dispatch_input(gamepad::GamepadInput::Guide, cx));
    cx.read(|cx| {
        assert_eq!(
            irori_ui::nav::navigator(cx).read(cx).current(),
            &irori_ui::Route::Library,
            "HoldButton::Guide must not hijack Desktop mode while a game is running"
        );
    });
}

#[gpui_kit::test]
fn game_page_hero_picker_lightbox_achievements_options_and_news(cx: &mut TestAppContext) {
    use irori_core::ExtraInfo;
    use irori_services::PlayStatus;
    use irori_services_backups::{BackupItem, GameBackups};
    use irori_services_discover::{GameNewsResult, NewsKind, SteamNewsItem};

    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Verify PageLayout breakpoint.
    assert_eq!(
        super::page::PageLayout::of(63.9),
        super::page::PageLayout::Narrow
    );
    assert_eq!(
        super::page::PageLayout::of(64.0),
        super::page::PageLayout::Wide
    );

    // Open the first installed game's page.
    let game_id = cx.read(|cx| view.read(cx).focused_game().unwrap().id());
    view.update(cx, |v, cx| v.open_page(game_id.clone(), cx));
    draw(cx);

    // Seed rich extras: screenshots, HLTB, achievements, news, and Ludusavi backups.
    view.update(cx, |v, cx| {
        if let Some(page) = &mut v.page {
            page._load_task = None;
            page.extras.extra = Some(ExtraInfo {
                screenshots: vec![
                    "https://example.test/s1.jpg".into(),
                    "https://example.test/s2.jpg".into(),
                    "https://example.test/s3.jpg".into(),
                ],
                short_description: Some("A deep action adventure.".into()),
                ..Default::default()
            });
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
            page.extras.news = Some(GameNewsResult {
                app_id: 1234,
                via_steam: false,
                items: vec![
                    SteamNewsItem {
                        gid: "n1".into(),
                        appid: 1234,
                        title: "Hotfix 1.0.1".into(),
                        url: String::new(),
                        is_external_url: false,
                        author: "Dev".into(),
                        contents: "Balance updates.".into(),
                        feedlabel: "Patch".into(),
                        feedname: "steam_community_announcements".into(),
                        date: 1_760_000_000,
                        tags: Vec::new(),
                        kind: NewsKind::PatchNotes,
                    },
                    SteamNewsItem {
                        gid: "n2".into(),
                        appid: 1234,
                        title: "Dev Blog".into(),
                        url: String::new(),
                        is_external_url: false,
                        author: "Dev".into(),
                        contents: "Behind the scenes.".into(),
                        feedlabel: "News".into(),
                        feedname: "steam_community_announcements".into(),
                        date: 1_750_000_000,
                        tags: Vec::new(),
                        kind: NewsKind::News,
                    },
                ],
                offline: false,
                rate_limited: false,
            });
            page.extras.ludusavi_installed = Some(true);
            page.extras.ludusavi_backups = Some(GameBackups {
                backups: vec![BackupItem {
                    id: "backup-1".into(),
                    when: "2026-12-10T18:30:00Z".into(),
                    bytes: 4096,
                    differential: false,
                    locked: false,
                    comment: Some("Before final boss".into()),
                }],
                ..Default::default()
            });
        }
        cx.notify();
    });

    // 1. Status picker: Right moves Hero bar focus to Status (never cycles PlayStatus),
    // Confirm opens Overlay::Picker, Down + Confirm selects Playing.
    let status_before = cx.read(|cx| irori_ui::play_status::of(&game_id, cx));
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(view.read(cx).page.as_ref().unwrap().bar_ix, 1);
        assert_eq!(irori_ui::play_status::of(&game_id, cx), status_before);
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    draw(cx);
    // Index 0 = None, Index 1 = PlayStatus::ALL[0] (Playing).
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, cx| {
            if let Some(p) = t.picker.as_mut() {
                p.ix = 0;
            }
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| {
        irori_ui::play_status::of(&game_id, cx) == Some(PlayStatus::ALL[0])
    });
    cx.read(|cx| {
        assert!(view.read(cx).overlay.is_none());
        assert_eq!(
            irori_ui::play_status::of(&game_id, cx),
            Some(PlayStatus::ALL[0])
        );
    });
    cx.update(|cx| irori_ui::play_status::set(&game_id, status_before, cx));
    wait_for(cx, |cx| {
        irori_ui::play_status::of(&game_id, cx) == status_before
    });

    // 2. Top-bar TabBar is above ActionBar; Down from ActionBar enters Overview content
    //    directly: ActionBar -> About -> AchievementsCard -> Screenshots.
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::TabBar
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::ActionBar
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::About
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::AchievementsCard
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::Screenshots
        )
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().screenshot_lightbox,
            Some(0)
        )
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().screenshot_lightbox,
            Some(1)
        )
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().screenshot_lightbox,
            Some(2)
        )
    });
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().screenshot_lightbox,
            Some(1)
        )
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().screenshot_lightbox,
            None
        )
    });

    // 3. Full-height Achievements tab: Up returns to AchievementsCard, Confirm switches to
    //    HeroTab::Achievements (still PageView::Hero), LT/RT filters, rarity rail, reveal hidden.
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().zone,
            super::HeroZone::AchievementsCard
        );
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.view, super::PageView::Hero);
        assert_eq!(p.hero_tab, super::HeroTab::Achievements);
        assert_eq!(p.zone, super::HeroZone::TabContent);
        assert_eq!(p.ach_filter, super::AchievementFilter::All);
    });
    draw(cx);
    // RT twice -> Locked. Sorted by rarity desc: h1 (14%) then l1 (4.2%).
    cx.dispatch_action(handle, gamepad::NextTrigger);
    cx.dispatch_action(handle, gamepad::NextTrigger);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().ach_filter,
            super::AchievementFilter::Locked
        )
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .page
                .as_ref()
                .unwrap()
                .ach_revealed
                .contains("h1")
        )
    });
    // Left enters rarity rail; Confirm toggles UltraRare; Back clears rarity first while staying on Hero.
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().ach_focus,
            super::AchFocus::Rail
        )
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().ach_rarity,
            Some(super::page::RarityTier::UltraRare)
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.ach_rarity, None);
        assert_eq!(p.view, super::PageView::Hero);
        assert_eq!(p.hero_tab, super::HeroTab::Achievements);
    });

    // 4. Full-height News & Details tabs via LB/RB: RB -> News (Left enters post list), RB -> Details, RB -> Overview.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.view, super::PageView::Hero);
        assert_eq!(p.hero_tab, super::HeroTab::News);
        assert_eq!(p.zone, super::HeroZone::TabContent);
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().news_focus,
            super::NewsFocus::List
        )
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.hero_tab, super::HeroTab::Details);
        assert_eq!(
            p.available_tabs(true),
            vec![
                super::HeroTab::Overview,
                super::HeroTab::Achievements,
                super::HeroTab::News,
                super::HeroTab::Details,
            ]
        );
        assert_eq!(
            p.available_tabs(false),
            vec![
                super::HeroTab::Overview,
                super::HeroTab::Achievements,
                super::HeroTab::Details,
            ]
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let p = view.read(cx).page.as_ref().unwrap();
        assert_eq!(p.hero_tab, super::HeroTab::Overview);
        assert_eq!(p.zone, super::HeroZone::ActionBar);
    });

    // 5. Options view: Compatibility toggles + Saves restore list -> confirmation dialog + embedded Perf Studio.
    view.update(cx, |v, cx| {
        let p = v.page.as_mut().unwrap();
        p.zone = super::HeroZone::ActionBar;
        p.bar_ix = 2; // Options
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.page.as_ref().unwrap().view, super::PageView::Options);
        assert_eq!(
            v.tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .unwrap()
                .scope
                .game_id(),
            Some(&game_id)
        );
    });
    // Switch to Compatibility via RB, toggle WineD3D (ix 2).
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().opt_tab,
            super::OptionsTab::Compatibility
        )
    });
    cx.dispatch_action(handle, gamepad::Down); // NVAPI
    cx.dispatch_action(handle, gamepad::Down); // WineD3D
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let gs = view.read(cx).effective_game_settings(&game_id, cx);
        assert!(!gs.auto_install_dxvk && !gs.auto_install_vkd3d);
    });
    // Switch to Saves via RB, select Restore backup (ix 2) -> opens RestoreList -> Confirm opens RestoreConfirm defaulting to Cancel (0).
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().opt_tab,
            super::OptionsTab::Saves
        )
    });
    cx.dispatch_action(handle, gamepad::Down); // BackupNow
    cx.dispatch_action(handle, gamepad::Down); // RestoreBackup
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
        assert!(matches!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .unwrap()
                .kind,
            irori_ui_bigpicture::types::PickerKind::RestoreList { .. }
        ));
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let picker = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .picker
            .as_ref()
            .unwrap();
        assert!(matches!(
            picker.kind,
            irori_ui_bigpicture::types::PickerKind::RestoreConfirm { .. }
        ));
        assert_eq!(
            picker.ix, 0,
            "Cancel must be focused by default on restore confirmation"
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert!(view.read(cx).overlay.is_none()));

    if cfg!(target_os = "linux") {
        // Verify 10-tab Options rail has zero global Background rows.
        assert_eq!(super::OptionsTab::ALL.len(), 10);
        let game = cx.read(|cx| view.read(cx).page_game(cx).unwrap());
        let state = cx.read(|cx| view.read(cx).page_state(&game, cx));
        for tab in super::OptionsTab::ALL {
            let items = cx.read(|cx| view.read(cx).options_items(&game, state, tab, cx));
            assert!(
                !items.iter().any(|it| matches!(
                    it,
                    super::page::options::OptionItem::Perf(
                        irori_ui_bigpicture::types::PerfRow::BgMute
                            | irori_ui_bigpicture::types::PerfRow::BgFpsCap
                            | irori_ui_bigpicture::types::PerfRow::BgPausePlaytime
                    )
                )),
                "per-game Options must not expose global Background rows on {tab:?}"
            );
        }

        // Performance tab: unified FPS limit supports 180 + preserves custom Desktop caps (e.g. 171),
        // syncs Desktop DXVK cap + MangoHud cap, Customize HUD opens the dedicated 2-column modal,
        // and X resets back to InheritGlobal.
        assert!(irori_ui::perf::perf_domain::PERF_FPS_CAPS.contains(&Some(180)));
        let custom_caps = irori_ui::perf::perf_domain::fps_cap_options(Some(171));
        assert!(custom_caps.contains(&Some(171)));
        assert!(custom_caps.contains(&Some(180)));

        view.update(cx, |v, cx| {
            v.set_options_tab(super::OptionsTab::Performance, cx);
            v.set_unified_fps_limit(Some(180), cx);
        });
        cx.read(|cx| {
            let gs = view.read(cx).effective_game_settings(&game_id, cx);
            assert!(gs.enable_dxvk_fps_limit);
            assert_eq!(gs.dxvk_fps_cap, "180");
            assert_eq!(
                gs.game_hud
                    .custom_mangohud
                    .as_ref()
                    .and_then(|p| p.fps_limit),
                Some(180)
            );
            assert_eq!(
                view.read(cx).perf_snapshot(cx).hud_profile.fps_limit,
                Some(180)
            );
        });
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut()
                    && let Some(gs) = st.game_settings.as_mut()
                {
                    gs.game_hud.mode = irori_core::GameHudMode::Custom;
                    let mut p = irori_core::MangoHudProfile::from_preset(
                        irori_core::HudPreset::BalancedGaming,
                    );
                    p.fps_limit = Some(180);
                    gs.game_hud.custom_mangohud = Some(p);
                }
                cx.notify();
            });
            cx.notify();
        });
        let perf_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::Performance, &game, cx)
        });
        let custom_ix = perf_rows
            .iter()
            .position(|r| *r == irori_ui_bigpicture::types::PerfRow::HudCustomize)
            .expect("HudCustomize should appear when HUD is enabled");
        assert!(
            !perf_rows.contains(&irori_ui_bigpicture::types::PerfRow::MetricFps),
            "raw metric rows belong in Overlay::HudCustomizer, not inline below HudCustomize"
        );
        view.update(cx, |v, cx| {
            v.page.as_mut().unwrap().opt_ix = custom_ix;
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::HudCustomizer)));
        draw(cx);
        // Jump to VRAM row inside HudCustomizer and toggle it -> switches Preset to Custom.
        let vram_ix = irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::ALL
            .iter()
            .position(|r| *r == irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::Vram)
            .unwrap();
        let vram_before = cx.read(|cx| view.read(cx).perf_snapshot(cx).hud_profile.vram);
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                t.hud_customizer.as_mut().unwrap().ix = vram_ix;
                cx.notify();
            });
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            let p = view.read(cx).perf_snapshot(cx).hud_profile;
            assert_eq!(p.vram, !vram_before);
            assert!(matches!(
                p.preset,
                irori_core::HudPreset::Custom | irori_core::HudPreset::CustomHorizontal
            ));
        });
        // RB cycles presets live inside the modal, X resets to Balanced, B closes modal.
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.dispatch_action(handle, gamepad::Alt);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).perf_snapshot(cx).hud_profile.preset,
                irori_core::HudPreset::BalancedGaming
            );
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| assert!(view.read(cx).overlay.is_none()));

        // Alt (X) on Performance tab resets back to InheritGlobal & uncapped.
        cx.dispatch_action(handle, gamepad::Alt);
        cx.read(|cx| {
            let st = view
                .read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .unwrap();
            let gs = st.game_settings.as_ref().unwrap();
            assert_eq!(gs.game_hud.mode, irori_core::GameHudMode::InheritGlobal);
            assert!(!gs.enable_dxvk_fps_limit);
            assert!(gs.dxvk_fps_cap.is_empty());
        });

        // Display & Scaling: OptiScaler is gated on installed Windows builds (`supports_reshade`)
        // and hides its tuning sub-rows until `optiscaler_installed == Some(true)`.
        let mut win_game = (*game).clone();
        win_game.is_installed = true;
        win_game.is_linux_native = false;
        win_game.install = Some(irori_core::InstalledInfo {
            install_path: "/tmp/fake-win-game".into(),
            platform: irori_core::InstallPlatform::Windows,
            ..Default::default()
        });

        view.update(cx, |v, cx| {
            v.set_options_tab(super::OptionsTab::DisplayScaling, cx);
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.optiscaler_installed = Some(false);
                }
                cx.notify();
            });
            cx.notify();
        });
        let ds_before_opti = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::DisplayScaling, &win_game, cx)
        });
        assert!(ds_before_opti.contains(&irori_ui_bigpicture::types::PerfRow::XessUpgrade));
        assert!(ds_before_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiInstall));
        assert!(ds_before_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiProxyDll));
        assert!(!ds_before_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiDx12Upscaler));
        assert!(!ds_before_opti.contains(&irori_ui_bigpicture::types::PerfRow::FgMethod));

        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.optiscaler_installed = Some(true);
                    st.optiscaler_enabled = Some(true);
                }
                cx.notify();
            });
            cx.notify();
        });
        let ds_after_opti = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::DisplayScaling, &win_game, cx)
        });
        assert!(ds_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiPatcher));
        assert!(ds_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiDx12Upscaler));
        assert!(ds_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiLowLatency));
        assert!(ds_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiSpoofDxgi));
        assert!(ds_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiSpoofStreamline));

        // Dedicated Frame Gen tab holds layer Frame Gen and OptiFG when installed.
        let fg_after_opti = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::FrameGen, &win_game, cx)
        });
        assert!(fg_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::FgMethod));
        assert!(fg_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiFgInput));
        assert!(fg_after_opti.contains(&irori_ui_bigpicture::types::PerfRow::OptiFgOutput));

        // Native Linux game never shows OptiScaler rows even if state were set.
        let mut native_game = win_game.clone();
        native_game.is_linux_native = true;
        native_game.install = Some(irori_core::InstalledInfo {
            install_path: "/tmp/fake-linux-game".into(),
            platform: irori_core::InstallPlatform::Linux,
            ..Default::default()
        });
        native_game.platforms = vec![irori_core::InstallPlatform::Linux];
        let native_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::DisplayScaling, &native_game, cx)
        });
        assert!(!native_rows.contains(&irori_ui_bigpicture::types::PerfRow::OptiInstall));
        assert!(!native_rows.contains(&irori_ui_bigpicture::types::PerfRow::OptiDx12Upscaler));

        // Centered Picker works for multi-choice rows in dedicated Frame Gen tab.
        view.update(cx, |v, cx| {
            v.set_options_tab(super::OptionsTab::FrameGen, cx);
        });
        let live_fg_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::FrameGen, &game, cx)
        });
        let fg_ix = live_fg_rows
            .iter()
            .position(|r| *r == irori_ui_bigpicture::types::PerfRow::FgMethod)
            .expect("FgMethod should appear on FrameGen tab");
        view.update(cx, |v, cx| {
            v.page.as_mut().unwrap().opt_ix = fg_ix;
            cx.notify();
        });
        // Left on a selector row in Options always returns to the left rail without mutating it,
        // and Right never mutates it inline.
        cx.dispatch_action(handle, gamepad::Right);
        cx.read(|cx| assert!(!view.read(cx).perf_snapshot(cx).lsfg.enabled));
        cx.dispatch_action(handle, gamepad::Left);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).page.as_ref().unwrap().opt_focus,
                super::OptionsFocus::Rail
            );
            assert!(!view.read(cx).perf_snapshot(cx).lsfg.enabled);
        });
        cx.dispatch_action(handle, gamepad::Right); // back to Content
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .unwrap()
                    .kind,
                irori_ui_bigpicture::types::PickerKind::PerfChoice {
                    row: irori_ui_bigpicture::types::PerfChoiceRow::FgMethod,
                }
            );
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Down); // LSFG-VK
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            assert!(view.read(cx).overlay.is_none());
            assert!(view.read(cx).perf_snapshot(cx).lsfg.enabled);
        });
        // Reset FrameGen cleanly with X so subsequent assertions start clean.
        cx.dispatch_action(handle, gamepad::Alt);
        cx.read(|cx| assert!(!view.read(cx).perf_snapshot(cx).lsfg.enabled));

        // Post-FX: enable vkBasalt, open CAS sharpening 0-100% Slider modal,
        // verify +5% / +1% steps, Cancel revert, and Confirm persist.
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, _| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.vkbasalt_status.availability.available = true;
                }
            });
            v.set_options_tab(super::OptionsTab::PostFx, cx);
        });
        cx.dispatch_action(handle, gamepad::Confirm); // enable vkBasalt
        let postfx_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::PostFx, &game, cx)
        });
        let cas_ix = postfx_rows
            .iter()
            .position(|r| *r == irori_ui_bigpicture::types::PerfRow::VkCas)
            .expect("VkCas should appear when vkBasalt is enabled");
        view.update(cx, |v, cx| {
            v.page.as_mut().unwrap().opt_ix = cas_ix;
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .unwrap()
                    .kind,
                irori_ui_bigpicture::types::PickerKind::Slider {
                    row: irori_ui_bigpicture::types::PerfSliderRow::VkCas,
                }
            );
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Right); // +5% -> 5
        cx.dispatch_action(handle, gamepad::NextPage); // +1% -> 6
        cx.read(|cx| assert_eq!(view.read(cx).perf_snapshot(cx).vkbasalt.cas, 6));
        cx.dispatch_action(handle, gamepad::Back); // Cancel reverts to 0
        cx.read(|cx| {
            assert!(view.read(cx).overlay.is_none());
            assert_eq!(view.read(cx).perf_snapshot(cx).vkbasalt.cas, 0);
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.dispatch_action(handle, gamepad::Right); // 5%
        cx.dispatch_action(handle, gamepad::Right); // 10%
        cx.dispatch_action(handle, gamepad::Confirm); // Apply & close
        cx.read(|cx| {
            assert!(view.read(cx).overlay.is_none());
            assert_eq!(view.read(cx).perf_snapshot(cx).vkbasalt.cas, 10);
        });

        // Clicking an already-installed ShaderPack opens Reinstall / Uninstall action picker
        // defaulting to Reinstall (0) so Uninstall requires an explicit Down step.
        let std_pack = irori_services_media_tuning::vkbasalt_packs::ShaderPackId::StandardEffects;
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, _| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.vkbasalt_status.installed_packs = vec![std_pack];
                }
            });
            let pack_ix = v
                .options_perf_rows(super::OptionsTab::PostFx, &game, cx)
                .iter()
                .position(|r| *r == irori_ui_bigpicture::types::PerfRow::ShaderPack(std_pack))
                .expect("StandardEffects pack row should appear in PostFx");
            v.page.as_mut().unwrap().opt_ix = pack_ix;
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            let picker = view
                .read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .unwrap();
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert_eq!(
                picker.kind,
                irori_ui_bigpicture::types::PickerKind::ShaderPackAction { pack: std_pack }
            );
            assert_eq!(picker.ix, 0, "Reinstall must be focused by default");
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Down);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .unwrap()
                    .ix,
                1
            )
        });
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| assert!(view.read(cx).overlay.is_none()));

        // Conflict warnings: Gamescope + Frame Gen uncapped + missing Lossless.dll.
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.frame_gen_status.lsfg_dll_found = false;
                    if let Some(gs) = st.game_settings.as_mut() {
                        gs.gamescope.enabled = Some(true);
                        gs.lsfg.enabled = true;
                        gs.lsfg.layer = irori_core::LAYER_LSFG_VK.into();
                    }
                }
                cx.notify();
            });
            cx.notify();
        });
        cx.read(|cx| {
            let v = view.read(cx);
            let snap = v.perf_snapshot(cx);
            let conflicts = irori_bp_tuning::perf_studio::perf_conflicts(
                &snap,
                v.tuning_view().read(cx).perf_studio.as_ref().unwrap(),
            );
            assert!(
                conflicts.contains(&irori_ui_bigpicture::types::PerfConflict::GamescopeAndFrameGen)
            );
            assert!(
                conflicts.contains(&irori_ui_bigpicture::types::PerfConflict::FrameGenUncapped)
            );
            assert!(conflicts.contains(&irori_ui_bigpicture::types::PerfConflict::LsfgMissingDll));
        });

        // Steam OutOfSync: Y opens SteamApplyConfirm { exit_after: false },
        // and B exit guard opens SteamApplyConfirm { exit_after: true }.
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.steam_sync = irori_ui_bigpicture::types::SteamSyncStatus::OutOfSync {
                        steam_running: true,
                        can_close_steam: true,
                    };
                }
                cx.notify();
            });
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Search);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .unwrap()
                    .kind,
                irori_ui_bigpicture::types::PickerKind::SteamApplyConfirm { exit_after: false }
            );
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| assert!(view.read(cx).overlay.is_none()));

        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .unwrap()
                    .kind,
                irori_ui_bigpicture::types::PickerKind::SteamApplyConfirm { exit_after: true }
            );
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| assert!(view.read(cx).overlay.is_none()));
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
    let settings_lock = SETTINGS_LOCK.write();
    let backend = Backend::start_for_tests(move |_, _| vec![store.clone() as DynStore])
        .expect("backend starts");
    let _settings = ExclusiveSettingsGuard {
        backend: backend.clone(),
        saved_app: (*backend.settings.app()).clone(),
        _lock: settings_lock,
    };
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
                    irori_ui::BackendTask::ready(Ok(irori_ui::hooks::RommSyncSummary {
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

    // When RomM is not configured, Quick Menu omits SyncRomm and Manage omits SyncRomm.
    cx.read(|cx| {
        assert!(!view.read(cx).menu(cx).contains(&MenuItem::SyncRomm));
    });
    let romm_id_uninstalled = GameId::new(Runner::Emulation, "romm:501");
    view.update(cx, |v, cx| v.open_page(romm_id_uninstalled.clone(), cx));
    cx.read(|cx| {
        let v = view.read(cx);
        let state = v.page_state(&romm_uninstalled, cx);
        let bar = super::page::hero_bar_buttons(state);
        assert_eq!(
            bar[0],
            super::page::HeroBarButton::Primary(GameAction::Install)
        );
        let items = v.options_items(&romm_uninstalled, state, super::OptionsTab::Manage, cx);
        assert!(!items.contains(&super::page::options::OptionItem::SyncRomm));
    });

    // Enable RomM hook: Quick Menu shows SyncRomm and Manage shows SyncRomm.
    configured.store(true, Ordering::Relaxed);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.menu(cx).contains(&MenuItem::SyncRomm));
        let state = v.page_state(&romm_uninstalled, cx);
        let bar = super::page::hero_bar_buttons(state);
        assert_eq!(
            bar[0],
            super::page::HeroBarButton::Primary(GameAction::Install)
        );
        let items = v.options_items(&romm_uninstalled, state, super::OptionsTab::Manage, cx);
        assert!(items.contains(&super::page::options::OptionItem::SyncRomm));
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

    // Installed RomM game leads with Play (and Manage still offers SyncRomm + Uninstall).
    let romm_id_installed = GameId::new(Runner::Emulation, "romm:502");
    view.update(cx, |v, cx| v.open_page(romm_id_installed, cx));
    cx.read(|cx| {
        let v = view.read(cx);
        let state = v.page_state(&romm_installed, cx);
        let bar = super::page::hero_bar_buttons(state);
        assert_eq!(
            bar[0],
            super::page::HeroBarButton::Primary(GameAction::Play)
        );
        let items = v.options_items(&romm_installed, state, super::OptionsTab::Manage, cx);
        assert!(items.contains(&super::page::options::OptionItem::SyncRomm));
        assert!(items.contains(&super::page::options::OptionItem::Uninstall));
    });
}

#[gpui_kit::test]
fn running_game_returns_home_focuses_tile_and_hero_shows_resume_and_stop(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    let charlie = GameId::new(Runner::Legendary, "c");
    let alpha = GameId::new(Runner::Gog, "a");

    // Open Charlie's Hero page from Library tab so we verify both page close and tab switch.
    view.update(cx, |v, cx| {
        v.set_tab(Tab::Library, cx);
        v.open_page(charlie.clone(), cx);
    });
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Library);
        assert_eq!(v.page.as_ref().map(|p| &p.id), Some(&charlie));
    });

    // Transitioning Charlie to StatusKind::Playing returns Big Picture to Home and focuses Charlie.
    cx.read(|cx| {
        irori_ui::backend(cx)
            .statuses
            .set(&charlie, irori_core::StatusKind::Playing);
    });
    wait_for(cx, |cx| {
        let v = view.read(cx);
        v.page.is_none()
            && v.tab == Tab::Home
            && v.focused_game().map(|g| g.id()) == Some(charlie.clone())
    });
    draw(cx);

    // Opening the running game's Hero page manually stays open and shows Resume + Stop side by side.
    view.update(cx, |v, cx| v.open_page(charlie.clone(), cx));
    cx.read(|cx| {
        let v = view.read(cx);
        let game = v.find_game(&charlie).unwrap();
        let state = v.page_state(game, cx);
        assert!(state.playing);
        let bar = super::page::hero_bar_buttons(state);
        assert_eq!(
            bar,
            vec![
                super::page::HeroBarButton::Primary(GameAction::BackToGame),
                super::page::HeroBarButton::Stop,
                super::page::HeroBarButton::Status,
                super::page::HeroBarButton::Options,
                super::page::HeroBarButton::Favourite,
            ]
        );
        let hints = v.hints(cx);
        assert!(
            hints
                .iter()
                .any(|(inputs, _)| inputs.as_slice() == [gamepad::GamepadInput::Alt]),
            "running Hero page must advertise X (Back to game) hint"
        );
    });
    draw(cx);

    // When Play with logs is open (`show_log == true`), a newly started game keeps the log open.
    view.update(cx, |v, cx| {
        v.open_page(alpha.clone(), cx);
        v.show_log = true;
        cx.notify();
    });
    cx.read(|cx| {
        irori_ui::backend(cx)
            .statuses
            .set(&alpha, irori_core::StatusKind::Playing);
    });
    wait_for(cx, |cx| {
        irori_ui::models(cx).statuses.read(cx).is_playing(&alpha)
    });
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(
            v.page.as_ref().map(|p| &p.id),
            Some(&alpha),
            "Play with logs must remain on the game page"
        );
        assert!(v.show_log);
    });
}

#[gpui_kit::test]
fn optiscaler_channel_before_install_manual_overwrite_and_hud_customizer_stage(
    cx: &mut TestAppContext,
) {
    let (_settings, handle, view) = open_exclusive_settings(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    let alpha_id = GameId::new(Runner::Gog, "a");
    let win_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "400".into(),
            title: "Portal".into(),
            is_installed: true,
            installable: true,
            install: Some(irori_core::InstalledInfo {
                install_path: "/games/Portal".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );

    view.update(cx, |v, cx| {
        v.open_page(alpha_id.clone(), cx);
        v.enter_options_view(&win_game, cx);
        v.set_options_tab(super::OptionsTab::DisplayScaling, cx);
        v.tuning_view().update(cx, |t, cx| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.optiscaler_installed = Some(false);
                st.optiscaler_unmanaged =
                    Some(irori_services_media_tuning::ExistingDllKind::Optiscaler);
            }
            cx.notify();
        });
        cx.notify();
    });

    if irori_services_media_tuning::supports_reshade(&win_game) {
        let rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::DisplayScaling, &win_game, cx)
        });
        assert!(
            rows.contains(&irori_ui_bigpicture::types::PerfRow::OptiInstall),
            "OptiInstall row must be present for Windows games"
        );
        assert!(
            rows.contains(&irori_ui_bigpicture::types::PerfRow::OptiChannel),
            "OptiChannel must stay selectable before OptiScaler is installed"
        );

        // Activating OptiInstall when an unmanaged OptiScaler install is detected opens the overwrite picker.
        let opti_ix = rows
            .iter()
            .position(|r| *r == irori_ui_bigpicture::types::PerfRow::OptiInstall)
            .unwrap();
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.page.as_mut().unwrap().opt_ix = opti_ix;
                v.activate_option_item(
                    super::page::options::OptionItem::Perf(
                        irori_ui_bigpicture::types::PerfRow::OptiInstall,
                    ),
                    &win_game,
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.overlay, Some(Overlay::Picker));
            let tv = v.tuning_view();
            let picker = tv.read(cx).picker.as_ref().unwrap();
            assert_eq!(
                picker.kind,
                irori_ui_bigpicture::types::PickerKind::OptiscalerOverwrite {
                    file: "dxgi.dll".to_string(),
                    kind: irori_services_media_tuning::ExistingDllKind::Optiscaler,
                }
            );
            assert_eq!(picker.ix, 0, "Cancel must be selected by default");
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Back);
    }

    // HUD customizer exposes 28 rows on Linux/macOS (23 on Windows, hiding
    // Linux-only Wine/GameMode/FSR/PresentMode rows) and hides Position in Horizontal.
    let vertical_rows = irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::visible(
        irori_core::HudOrientation::Vertical,
    );
    let horizontal_rows = irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::visible(
        irori_core::HudOrientation::Horizontal,
    );
    let expected_vertical = if cfg!(target_os = "windows") { 23 } else { 28 };
    assert_eq!(vertical_rows.len(), expected_vertical);
    assert!(
        vertical_rows
            .contains(&irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::Position)
    );
    assert_eq!(horizontal_rows.len(), expected_vertical - 1);
    assert!(
        !horizontal_rows
            .contains(&irori_bp_tuning::perf_studio::hud_customizer::HudCustomRow::Position)
    );
    view.update(cx, |v, cx| {
        v.open_hud_customizer(cx);
    });
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::HudCustomizer)));
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);

    // Setting an FPS cap reveals PerfRow::FpsLimitMethod (Early/Late) right below FPS limit
    // when Gamescope is OFF, and hides it when Gamescope is ON.
    view.update(cx, |v, cx| {
        v.set_options_tab(super::OptionsTab::Performance, cx);
        v.tuning_view().update(cx, |t, _| {
            if let Some(gs) = t
                .perf_studio
                .as_mut()
                .and_then(|s| s.game_settings.as_mut())
            {
                gs.gamescope.enabled = Some(false);
            }
        });
        v.set_unified_fps_limit(Some(60), cx);
    });
    if irori_ui_bigpicture::types::has_mangohud_bin() && cfg!(target_os = "linux") {
        let perf_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::Performance, &win_game, cx)
        });
        assert_eq!(
            perf_rows.first(),
            Some(&irori_ui_bigpicture::types::PerfRow::FpsLimit)
        );
        assert_eq!(
            perf_rows.get(1),
            Some(&irori_ui_bigpicture::types::PerfRow::FpsLimitMethod)
        );
        view.update(cx, |v, cx| {
            v.set_unified_fps_limit_method(irori_core::FpsLimitMethod::Late, cx);
        });
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).perf_snapshot(cx).hud_profile.fps_limit_method,
                irori_core::FpsLimitMethod::Late
            );
        });
        // Enabling Gamescope hides MangoHud-only Early/Late row.
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(gs) = t
                    .perf_studio
                    .as_mut()
                    .and_then(|s| s.game_settings.as_mut())
                {
                    gs.gamescope.enabled = Some(true);
                }
                cx.notify();
            });
            cx.notify();
        });
        let gs_perf_rows = cx.read(|cx| {
            view.read(cx)
                .options_perf_rows(super::OptionsTab::Performance, &win_game, cx)
        });
        assert!(
            !gs_perf_rows.contains(&irori_ui_bigpicture::types::PerfRow::FpsLimitMethod),
            "Early/Late must hide when Gamescope is enabled"
        );
        assert!(
            !gs_perf_rows.contains(&irori_ui_bigpicture::types::PerfRow::HudPosition),
            "Position lives inside Customize HUD and must not duplicate in Performance -> Overlay"
        );
    }

    // Preset picker opens in 2-column mode with live preview on the right and renders cleanly.
    view.update(cx, |v, cx| {
        v.open_picker(
            irori_ui_bigpicture::types::PickerKind::PerfChoice {
                row: irori_ui_bigpicture::types::PerfChoiceRow::HudPreset,
            },
            cx,
        );
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);

    // Unavailable AMD Anti-Lag emits a transient toast instead of sticking a red banner,
    // and tab switches / re-entering Options clear any lingering perf status banner.
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, _| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.mesa_anti_lag_available = false;
                st.status_msg = None;
                st.pending_toast = None;
            }
        });
        v.perf_studio_apply_row(irori_ui_bigpicture::types::PerfRow::AmdAntiLag, 1, cx);
        let tv = v.tuning_view();
        let st = tv.read(cx).perf_studio.as_ref().unwrap();
        assert!(
            st.status_msg.is_none(),
            "unavailable toggle must not pin a persistent red banner"
        );
        assert!(
            st.pending_toast.as_ref().is_some_and(|(_, is_err)| *is_err),
            "unavailable toggle should emit an error toast"
        );
    });
    draw(cx);
    cx.read(|cx| {
        let st = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio
            .as_ref()
            .unwrap();
        assert!(st.status_msg.is_none());
        assert!(
            st.pending_toast.is_none(),
            "render should drain pending_toast"
        );
    });
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, _| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.status_msg = Some((gpui_kit::SharedString::new_static("stale"), true));
            }
        });
        v.set_options_tab(super::OptionsTab::PostFx, cx);
    });
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .unwrap()
                .status_msg
                .is_none(),
            "switching Options tabs must clear stale perf status_msg"
        );
    });
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, _| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.status_msg = Some((gpui_kit::SharedString::new_static("stale"), true));
            }
        });
        v.ensure_game_perf_state(
            alpha_id.clone(),
            "Alpha".into(),
            irori_ui_bigpicture::types::PerfTab::Hud,
            cx,
        );
    });
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .unwrap()
                .status_msg
                .is_none(),
            "re-entering Options for the same game must clear stale perf status_msg"
        );
    });

    // Launching game Alpha while Charlie is running opens SwitchRunningGame modal with Charlie's cover.
    let charlie = GameId::new(Runner::Legendary, "c");
    cx.read(|cx| {
        irori_ui::backend(cx)
            .statuses
            .set(&charlie, irori_core::StatusKind::Playing);
    });
    wait_for(cx, |cx| {
        irori_ui::models(cx).statuses.read(cx).is_playing(&charlie)
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            let alpha_game = v.find_game(&alpha_id).unwrap().clone();
            v.run_game_action(GameAction::Play, alpha_game, None, false, window, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::Picker));
        let tv = v.tuning_view();
        let picker = tv.read(cx).picker.as_ref().unwrap();
        assert_eq!(
            picker.kind,
            irori_ui_bigpicture::types::PickerKind::SwitchRunningGame {
                running: charlie.clone(),
                next: alpha_id.clone(),
                platform: None,
                vanilla: false,
                with_log: false,
            }
        );
        assert_eq!(picker.ix, 0, "Cancel must be focused by default");
    });
    draw(cx);
}

/// Open and following its launch: a splash fading out counts as closed.
fn splash_open(view: &Entity<BigPictureView>, cx: &TestAppContext) -> bool {
    cx.read(|cx| {
        view.read(cx)
            .launch_splash
            .as_ref()
            .is_some_and(|s| !s.is_leaving())
    })
}

#[gpui_kit::test]
fn play_covers_the_screen_until_the_launch_ends(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            let game = v.find_game(&alpha).unwrap().clone();
            v.run_game_action(GameAction::Play, game, None, false, window, cx);
        });
    })
    .unwrap();
    assert!(splash_open(&view, cx), "Play opens the launch splash");
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    // The fake store refuses to launch: the failed launch takes the splash away.
    wait_for(cx, |cx| {
        view.read(cx)
            .launch_splash
            .as_ref()
            .is_none_or(|s| s.is_leaving())
    });

    // With the log in view, the log stays visible instead.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_log = true;
            let game = v.find_game(&alpha).unwrap().clone();
            v.run_game_action(GameAction::Play, game, None, false, window, cx);
        });
    })
    .unwrap();
    assert!(!splash_open(&view, cx), "no splash over the log");

    // Turned off, Play leaves Big Picture as it is.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, _| {
            let mut app = (*s.app).clone();
            app.big_picture.launch_splash = irori_core::big_picture_prefs::LaunchSplashLayout::Off;
            s.app = std::sync::Arc::new(app);
        });
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_log = false;
            let game = v.find_game(&alpha).unwrap().clone();
            v.run_game_action(GameAction::Play, game, None, false, window, cx);
        });
    })
    .unwrap();
    assert!(!splash_open(&view, cx), "the splash is off");
}

#[gpui_kit::test]
fn the_splash_follows_the_launch_status(cx: &mut TestAppContext) {
    let (_handle, view) = open(cx);
    let backend = cx.read(irori_ui::backend);
    let alpha = GameId::new(Runner::Gog, "a");
    let status_is = |kind: Option<irori_core::StatusKind>| {
        let alpha = alpha.clone();
        move |cx: &gpui_kit::App| models(cx).statuses.read(cx).get(&alpha).map(|s| s.kind) == kind
    };
    let open_splash = |cx: &mut TestAppContext| {
        view.update(cx, |v, cx| {
            let game = v.find_game(&alpha).unwrap().clone();
            v.open_launch_splash(game, cx);
        });
    };

    // Irori has the screen, as when Play is pressed (test windows start
    // inactive).
    view.update(cx, |v, _| v.was_window_active = true);

    // A launch that ends without the game running closes it at once.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Launching);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Launching)));
    assert!(splash_open(&view, cx), "Launching keeps the splash");
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));
    assert!(!splash_open(&view, cx), "a failed launch closes the splash");

    // Playing keeps it until the game's window takes the screen from Irori.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Playing);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Playing)));
    let playing = |cx: &TestAppContext| {
        cx.read(|cx| {
            view.read(cx)
                .launch_splash
                .as_ref()
                .is_some_and(|s| s.is_playing() && !s.is_leaving())
        })
    };
    assert!(playing(cx), "the splash waits for the game's window");
    cx.executor().advance_clock(Duration::from_secs(30));
    cx.run_until_parked();
    assert!(playing(cx), "while the game's window is on its way");
    view.update(cx, |v, cx| v.launch_splash_lost_focus(cx));
    assert!(
        !splash_open(&view, cx),
        "the game's window taking over ends it"
    );
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));

    // With no word that Irori lost the screen, it gives up after the cap.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Playing);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Playing)));
    assert!(playing(cx));
    cx.executor()
        .advance_clock(super::launch_splash::PLAYING_CAP + Duration::from_millis(50));
    cx.run_until_parked();
    assert!(!splash_open(&view, cx), "the cap ends it");
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));

    // Losing the screen while the game is still on its way (to its
    // launcher, say) keeps it; reaching Playing then ends it at once.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Launching);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Launching)));
    view.update(cx, |v, cx| {
        v.was_window_active = false;
        v.launch_splash_lost_focus(cx);
    });
    assert!(splash_open(&view, cx), "a launcher's window doesn't end it");
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Playing);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Playing)));
    assert!(
        !splash_open(&view, cx),
        "nothing to cover once the game has the screen"
    );
    view.update(cx, |v, _| v.was_window_active = true);
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));

    // The launch task returns once the game is spawned: that alone doesn't
    // close the splash while the game is Playing, but does when no status
    // follows the launch.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Playing);
    wait_for(cx, status_is(Some(irori_core::StatusKind::Playing)));
    view.update(cx, |v, cx| v.launch_task_finished(&alpha, true, cx));
    assert!(splash_open(&view, cx), "a spawned game keeps the splash");
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));
    assert!(!splash_open(&view, cx));
    open_splash(cx);
    view.update(cx, |v, cx| v.launch_task_finished(&alpha, true, cx));
    assert!(
        !splash_open(&view, cx),
        "a launch nothing follows ends with its task"
    );

    // A native game reaches Playing before its launch task returns, while
    // the status events may still be on their way to the UI's models.
    open_splash(cx);
    backend
        .statuses
        .set(&alpha, irori_core::StatusKind::Playing);
    view.update(cx, |v, cx| v.launch_task_finished(&alpha, true, cx));
    assert!(
        splash_open(&view, cx),
        "a status the models haven't caught up with yet still counts"
    );
    backend.statuses.clear(&alpha);
    wait_for(cx, status_is(None));
}

#[gpui_kit::test]
fn b_on_the_splash_skips_it_without_cancelling_and_nothing_else_acts(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    let backend = cx.read(irori_ui::backend);
    let alpha = GameId::new(Runner::Gog, "a");
    let (guard, token) = backend.statuses.launch_guard(&alpha);
    wait_for(cx, |cx| models(cx).statuses.read(cx).get(&alpha).is_some());
    view.update(cx, |v, cx| {
        let game = v.find_game(&alpha).unwrap().clone();
        v.open_launch_splash(game, cx);
    });
    let tab = cx.read(|cx| view.read(cx).tab);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.on_input(gamepad::GamepadInput::NextPage, window, cx);
            v.on_input(gamepad::GamepadInput::Confirm, window, cx);
        });
    })
    .unwrap();
    assert_eq!(cx.read(|cx| view.read(cx).tab), tab, "inputs don't leak");
    assert!(!token.is_cancelled());
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.on_input(gamepad::GamepadInput::Back, window, cx)
        });
    })
    .unwrap();
    assert!(!token.is_cancelled(), "B leaves the launch running");
    assert!(
        cx.read(|cx| {
            view.read(cx)
                .launch_splash
                .as_ref()
                .is_some_and(|s| s.is_leaving())
        }),
        "B skips the splash"
    );

    // It fades out, ignoring input meanwhile, then is gone.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.on_input(gamepad::GamepadInput::Back, window, cx);
            v.on_input(gamepad::GamepadInput::NextPage, window, cx);
        });
    })
    .unwrap();
    assert_eq!(
        cx.read(|cx| view.read(cx).tab),
        tab,
        "no input during the fade"
    );
    assert!(cx.read(|cx| view.read(cx).launch_splash.is_some()));
    cx.executor()
        .advance_clock(super::launch_splash::FADE_OUT + Duration::from_millis(50));
    cx.run_until_parked();
    assert!(cx.read(|cx| view.read(cx).launch_splash.is_none()));
    drop(guard);
}

#[gpui_kit::test]
fn with_reduced_motion_the_splash_leaves_at_once(cx: &mut TestAppContext) {
    let (_handle, view) = open(cx);
    let alpha = GameId::new(Runner::Gog, "a");
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, _| {
            let mut app = (*s.app).clone();
            app.ui.reduce_motion = true;
            s.app = std::sync::Arc::new(app);
        });
    });
    view.update(cx, |v, cx| {
        let game = v.find_game(&alpha).unwrap().clone();
        v.open_launch_splash(game, cx);
        v.close_launch_splash(cx);
    });
    assert!(
        cx.read(|cx| view.read(cx).launch_splash.is_none()),
        "no fade-out to wait for"
    );
}

#[gpui_kit::test]
fn the_quick_menu_sets_where_the_launch_splash_goes(cx: &mut TestAppContext) {
    use irori_bp_overlay::quick_access::{QuickRow, QuickTab};
    use irori_core::big_picture_prefs::LaunchSplashLayout;
    // It saves settings.json, which the other tests read.
    let (_settings, handle, view) = open_exclusive_settings(cx);
    // With the other rows on how Big Picture looks, not under Audio.
    view.update(cx, |v, cx| {
        v.qa().update(cx, |q, _| q.tab = QuickTab::Audio)
    });
    let rows = cx.read(|cx| view.read(cx).quick_rows(cx));
    assert!(!rows.contains(&QuickRow::LaunchSplash));
    view.update(cx, |v, cx| v.qa().update(cx, |q, _| q.tab = QuickTab::Menu));
    let rows = cx.read(|cx| view.read(cx).quick_rows(cx));
    assert!(rows.contains(&QuickRow::Customize));
    assert!(!rows.contains(&QuickRow::LaunchSplash));
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_quick_row(QuickRow::Customize, window, cx)
        });
    })
    .unwrap();
    let rows = cx.read(|cx| view.read(cx).quick_rows(cx));
    let size = rows
        .iter()
        .position(|r| matches!(r, QuickRow::Menu(crate::model::MenuItem::InterfaceSize(_))));
    assert!(size.is_some());
    let splash = rows.iter().position(|r| *r == QuickRow::LaunchSplash);
    assert_eq!(
        splash,
        size.map(|i| i + 1),
        "right under the interface size"
    );

    let layout = |cx: &TestAppContext| {
        cx.read(|cx| models(cx).settings.read(cx).app.big_picture.launch_splash)
    };
    assert_eq!(
        layout(cx),
        LaunchSplashLayout::Centred,
        "centred by default"
    );
    for (step, expected) in [
        (1, LaunchSplashLayout::Cinema),
        (1, LaunchSplashLayout::Off),
        (1, LaunchSplashLayout::Centred),
        (-1, LaunchSplashLayout::Off),
    ] {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.change_quick_row(QuickRow::LaunchSplash, step, window, cx);
            });
        })
        .unwrap();
        // Saved in the background, then read back through the models.
        wait_for(cx, |cx| {
            models(cx).settings.read(cx).app.big_picture.launch_splash == expected
        });
    }

    // Confirm opens the list of the three choices instead.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_quick_row(QuickRow::LaunchSplash, window, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        let kind = view
            .read(cx)
            .tuning_view()
            .read(cx)
            .picker
            .as_ref()
            .map(|p| p.kind.clone());
        assert_eq!(
            kind,
            Some(irori_ui_bigpicture::types::PickerKind::QuickChoice {
                row: irori_ui_bigpicture::types::QuickChoiceRow::LaunchSplash,
            })
        );
    });
}

#[gpui_kit::test]
fn back_on_home_never_exits_big_picture_and_system_sheets_and_game_osk_render(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    };

    // Pressing Back on Home while idle stays on Route::BigPicture (never exits).
    cx.update(|cx| irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx));
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            irori_ui::nav::navigator(cx).read(cx).current(),
            &irori_ui::Route::BigPicture
        );
        assert_eq!(view.read(cx).tab, Tab::Home);
    });

    // Open Display, Wi-Fi, and Bluetooth sheets from System tab and verify Back returns to System.
    view.update(cx, |v, cx| v.open_display_sheet(cx));
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::DisplaySheet)));
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(
            view.read(cx).quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::System
        );
    });

    view.update(cx, |v, cx| v.open_wifi_sheet(cx));
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::WifiSheet)));
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::System
        )
    });

    view.update(cx, |v, cx| v.open_bluetooth_sheet(cx));
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::BluetoothSheet)));
    draw(cx);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).quick_tab(cx),
            irori_bp_overlay::quick_access::QuickTab::System
        )
    });

    // Compose & Send in-game OSK types characters, toggles Press Enter, and closes on Back.
    view.update(cx, |v, cx| v.open_game_osk_modal(cx));
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::GameOsk)));
    cx.dispatch_action(handle, gamepad::Confirm); // 'q'
    cx.dispatch_action(handle, gamepad::Menu); // toggle Press Enter off
    draw(cx);
    cx.read(|cx| {
        let tv = view.read(cx).tuning_view();
        let sh = &tv.read(cx).system_hub;
        assert_eq!(sh.game_osk_buffer, "q");
        assert!(!sh.game_osk_press_enter);
    });
    // Repeat compose OSK chord request toggles the open GameOsk closed instead of wiping text.
    cx.update(irori_ui_bigpicture::overlay_state::request_compose_osk);
    draw(cx);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Wi-Fi password OSK: pressing Up from row 0 must stay on the prompt without submitting.
    view.update(cx, |v, cx| {
        v.open_wifi_sheet(cx);
        v.tuning_view().update(cx, |t, cx| {
            t.system_hub.wifi_prompt_ssid = Some("HomeFiber_5G".into());
            t.system_hub.wifi_osk = Some(crate::osk::OskState::for_password());
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Up);
    draw(cx);
    cx.read(|cx| {
        let tv = view.read(cx).tuning_view();
        let sh = &tv.read(cx).system_hub;
        assert_eq!(sh.wifi_prompt_ssid.as_deref(), Some("HomeFiber_5G"));
        assert!(sh.wifi_connecting.is_none());
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .system_hub
                .wifi_prompt_ssid,
            None
        )
    });
}

#[gpui_kit::test]
fn options_controller_tab_profiles_presets_and_sc_controller_work_end_to_end(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    let alpha_id = GameId::new(Runner::Gog, "a");

    // Open game page and enter Options -> Controller tab.
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| {
            let alpha = v.find_game(&alpha_id).unwrap().clone();
            v.open_page(alpha_id.clone(), cx);
            v.enter_options_view(&alpha, cx);
            v.set_options_tab(super::OptionsTab::Controller, cx);
        });
    })
    .unwrap();
    draw(cx);

    // Without SC Controller daemon, only ControllerProfile + ControllerCreatePreset appear.
    let (alpha, state) = cx.read(|cx| {
        let v = view.read(cx);
        let g = v.find_game(&alpha_id).unwrap().clone();
        let st = v.page_state(&g, cx);
        (g, st)
    });
    cx.read(|cx| {
        let items = view
            .read(cx)
            .options_items(&alpha, state, super::OptionsTab::Controller, cx);
        let mut expected = vec![
            super::page::options::OptionItem::ControllerProfile,
            super::page::options::OptionItem::ControllerCreatePreset,
        ];
        if cfg!(target_os = "linux") {
            expected.push(super::page::options::OptionItem::VirtualXboxPad);
        }
        assert_eq!(items, expected);
    });

    // Select "Off for this game" via PickerKind::GameControllerProfile (index 1).
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_option_item(
                super::page::options::OptionItem::ControllerProfile,
                &alpha,
                window,
                cx,
            );
            assert_eq!(
                v.tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .map(|p| p.kind.clone()),
                Some(
                    irori_ui_bigpicture::types::PickerKind::GameControllerProfile {
                        id: alpha_id.clone()
                    }
                )
            );
            v.apply_picker_selection(
                irori_ui_bigpicture::types::PickerKind::GameControllerProfile {
                    id: alpha_id.clone(),
                },
                1,
                window,
                cx,
            );
        });
    })
    .unwrap();
    wait_for(cx, |cx| {
        view.read(cx)
            .effective_game_settings(&alpha_id, cx)
            .controller_profile
            == irori_core::controller_prefs::GAME_PROFILE_OFF
    });

    // Create and assign a Nintendo A/B preset in 1 click via PickerKind::ControllerPreset (index 1).
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_option_item(
                super::page::options::OptionItem::ControllerCreatePreset,
                &alpha,
                window,
                cx,
            );
            assert_eq!(
                v.tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .map(|p| p.kind.clone()),
                Some(irori_ui_bigpicture::types::PickerKind::ControllerPreset {
                    id: alpha_id.clone()
                })
            );
            v.apply_picker_selection(
                irori_ui_bigpicture::types::PickerKind::ControllerPreset {
                    id: alpha_id.clone(),
                },
                1,
                window,
                cx,
            );
        });
    })
    .unwrap();
    wait_for(cx, |cx| {
        !irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .controller
            .game_profiles
            .is_empty()
    });
    cx.read(|cx| {
        let ctrl = &irori_ui::models(cx).settings.read(cx).app.controller;
        let created = &ctrl.game_profiles[0];
        assert_eq!(created.name, "Nintendo A/B");
        assert_eq!(
            ctrl.active_game_profile, None,
            "creating a per-game preset must not overwrite the global active_game_profile"
        );
        assert_eq!(
            view.read(cx)
                .effective_game_settings(&alpha_id, cx)
                .controller_profile,
            created.id
        );
    });

    // Quick Access -> Controllers tab exposes GameRemapProfile when viewing a game with override.
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| {
            v.open_quick_access(irori_bp_overlay::quick_access::QuickTab::Controllers, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        let rows = view.read(cx).quick_rows(cx);
        assert!(rows.contains(&irori_bp_overlay::quick_access::QuickRow::GameRemapProfile));
        assert_eq!(
            rows.contains(&irori_bp_overlay::quick_access::QuickRow::VirtualXboxPad),
            cfg!(target_os = "linux")
        );
    });
    if cfg!(target_os = "linux") {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.apply_picker_selection(
                    irori_ui_bigpicture::types::PickerKind::VirtualXboxPad {
                        id: alpha_id.clone(),
                    },
                    1,
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        wait_for(cx, |cx| {
            view.read(cx)
                .effective_game_settings(&alpha_id, cx)
                .virtual_xbox_pad
                == Some(true)
        });
    }
    draw(cx);
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| {
            v.overlay = None;
            if let Some(page) = v.page.as_mut() {
                page.extras.sc_controller = irori_services::sc_controller::ScControllerStatus {
                    available: true,
                    profiles: vec!["Desktop".into(), "Elden Ring".into()],
                };
            }
            cx.notify();
        });
    })
    .unwrap();

    // When SC Controller daemon is available, ScControllerProfile row appears and persists.
    cx.read(|cx| {
        let items = view
            .read(cx)
            .options_items(&alpha, state, super::OptionsTab::Controller, cx);
        assert!(items.contains(&super::page::options::OptionItem::ScControllerProfile));
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.apply_picker_selection(
                irori_ui_bigpicture::types::PickerKind::ScControllerProfile {
                    id: alpha_id.clone(),
                },
                2,
                window,
                cx,
            );
        });
    })
    .unwrap();
    wait_for(cx, |cx| {
        view.read(cx)
            .effective_game_settings(&alpha_id, cx)
            .sc_controller_profile
            .as_deref()
            == Some("Elden Ring")
    });
    draw(cx);
}

#[gpui_kit::test]
fn console_layouts_navigate_dock_bar_crossbar_and_tiles_cleanly(cx: &mut TestAppContext) {
    use super::HomeFocus;
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };

    // Dock: Down enters DockBar(0), Right moves to DockBar(1) (Media Hub), Confirm opens it.
    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Dock;
        cx.notify();
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::DockBar(0)));
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::DockBar(1)));
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    draw(cx);

    // Tiles: Up from row 0 enters ShelfBar when multiple shelves exist.
    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Tiles;
        cx.notify();
    });
    draw(cx);
    let multi_row = cx.read(|cx| view.read(cx).rows.len() > 1);
    if multi_row {
        cx.dispatch_action(handle, gamepad::Up);
        cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::ShelfBar));
        cx.dispatch_action(handle, gamepad::Down);
        cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    }

    // Showcase and Crossbar draw cleanly without panic.
    for layout in [HomeLayout::Showcase, HomeLayout::Crossbar] {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            cx.notify();
        });
        draw(cx);
    }
}

#[gpui_kit::test]
fn generator_switch_cancels_applies_and_undoes_on_the_same_profile(cx: &mut TestAppContext) {
    use irori_ui_bigpicture::types::{FrameGenMethod, GeneratorSettings, apply_frame_gen_method};
    let (h, view) = open(cx);
    view.update(cx, |v, cx| {
        let game = v.focused_game().unwrap().clone();
        v.open_page(game.id(), cx);
        v.enter_options_view(&game, cx);
    });
    let stage = |cx: &mut TestAppContext| {
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, _| {
                let st = t.perf_studio.as_mut().unwrap();
                // Undo persists the starting MAKO profile. Keep it off the shared Alpha fixture.
                st.scope = irori_ui_bigpicture::types::PerfScope::Game(
                    GameId::new(Runner::Gog, "generator-switch"),
                    "Generator test".into(),
                );
                st.optiscaler_installed = Some(true);
                st.optiscaler_enabled = Some(true);
                let g = st.game_settings.get_or_insert_with(Default::default);
                apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, FrameGenMethod::Mako);
                g.lsfg.target_fps = 96;
                g.optiscaler.fg_output = "nofg".into();
            });
            v.perf_studio_apply_row(PerfRow::OptiFgOutput, 1, cx);
        })
    };
    let snapshot = |cx: &TestAppContext| {
        cx.read(|cx| {
            let t = view.read(cx).tuning_view();
            let tune = t.read(cx);
            let gs = tune
                .perf_studio
                .as_ref()
                .unwrap()
                .game_settings
                .as_ref()
                .unwrap();
            (
                GeneratorSettings::read(gs),
                tune.picker.as_ref().and_then(|p| match &p.kind {
                    PickerKind::GeneratorSwitch(c) => Some(c.applied),
                    _ => None,
                }),
            )
        })
    };
    stage(cx);
    let (original, showing) = snapshot(cx);
    assert_eq!(showing, Some(false));
    assert!(original.lsfg.enabled);
    assert_eq!(original.output, "nofg");
    cx.dispatch_action(h, gamepad::Confirm);
    assert_eq!(snapshot(cx), (original.clone(), None));
    stage(cx);
    cx.dispatch_action(h, gamepad::Down);
    cx.dispatch_action(h, gamepad::Confirm);
    let (applied, showing) = snapshot(cx);
    assert_eq!(showing, Some(true));
    assert_eq!(applied.output, "optifg");
    assert!(!applied.lsfg.enabled);
    cx.dispatch_action(h, gamepad::Down);
    cx.dispatch_action(h, gamepad::Confirm);
    assert_eq!(snapshot(cx), (original, None));
}

#[gpui_kit::test]
fn options_manage_theme_music_and_main_track_picker_end_to_end(cx: &mut TestAppContext) {
    use super::page::options::OptionItem;
    let (_userdata, handle, view) = open_exclusive_userdata(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    let (alpha, alpha_id) = cx.read(|cx| {
        let g = view.read(cx).library.games.first().unwrap().clone();
        (g.clone(), g.id())
    });

    // Open game page -> Options -> Manage.
    view.update(cx, |v, cx| {
        v.open_page(alpha_id.clone(), cx);
        v.enter_options_view(&alpha, cx);
        if let Some(p) = v.page.as_mut() {
            p._load_task = None;
            p.extras.theme_tracks = vec!["01_only.mp3".into()];
        }
        cx.notify();
    });
    let state = cx.read(|cx| view.read(cx).page_state(&alpha, cx));
    cx.read(|cx| {
        let items = view
            .read(cx)
            .options_items(&alpha, state, super::OptionsTab::Manage, cx);
        assert!(items.contains(&OptionItem::ThemeMusic));
        assert!(
            !items.contains(&OptionItem::ThemeMainTrack),
            "single-track folder must not show ThemeMainTrack"
        );
    });

    // Folder with >= 2 tracks shows ThemeMainTrack immediately below ThemeMusic.
    view.update(cx, |v, cx| {
        if let Some(p) = v.page.as_mut() {
            p.extras.theme_tracks = vec![
                "01_intro.mp3".into(),
                "02_main_theme.flac".into(),
                "03_credits.ogg".into(),
            ];
        }
        cx.notify();
    });
    cx.read(|cx| {
        let items = view
            .read(cx)
            .options_items(&alpha, state, super::OptionsTab::Manage, cx);
        let tm_ix = items
            .iter()
            .position(|i| *i == OptionItem::ThemeMusic)
            .expect("ThemeMusic row");
        assert_eq!(items.get(tm_ix + 1), Some(&OptionItem::ThemeMainTrack));
    });
    draw(cx);

    // Activating ThemeMainTrack opens PickerKind::ThemeMainTrack; Down x2 + Confirm picks track #2.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_option_item(OptionItem::ThemeMainTrack, &alpha, window, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).overlay,
            Some(super::Overlay::Picker)
        ))
    });
    draw(cx);

    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| {
        irori_ui::models(cx)
            .library
            .read(cx)
            .preview_audio_main_track(&alpha_id)
            == Some("02_main_theme.flac")
    });
    cx.read(|cx| assert!(view.read(cx).overlay.is_none()));

    // Opening ThemeMusic file picker from Options and pressing Back returns to Options (not ManageGame).
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.activate_option_item(OptionItem::ThemeMusic, &alpha, window, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).overlay,
            Some(super::Overlay::FilePicker)
        ))
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert!(
            view.read(cx).overlay.is_none(),
            "closing ThemeMusic picker from Options must return to PageView::Options"
        );
        assert_eq!(
            view.read(cx).page.as_ref().map(|p| p.view),
            Some(super::PageView::Options)
        );
    });
}
#[cfg(debug_assertions)]
#[gpui_kit::test]
fn menu_covers_follow_the_saved_shape_instead_of_forcing_portrait(cx: &mut TestAppContext) {
    use crate::theme::CoverShape;
    let (window, view) = open(cx);
    let mut visual = gpui_kit::VisualTestContext::from_window(window, cx);
    cx.simulate_keystrokes(window, "m");
    for shape in [
        CoverShape::Square,
        CoverShape::Landscape,
        CoverShape::Portrait,
        CoverShape::Auto,
    ] {
        view.update(cx, |v, cx| {
            v.look.cover_shape = Some(shape);
            v.look.resolve();
            cx.notify();
        });
        visual.update(|w, cx| w.draw(cx).clear(cx));
        let tile = visual
            .debug_bounds("bp-menu-cover-0")
            .expect("focused cover beside the Menu")
            .size;
        let actual = f32::from(tile.height) / f32::from(tile.width);
        assert!(
            (actual - shape.ratio()).abs() < 0.02,
            "{shape:?} had aspect {actual}"
        );
    }
}

#[gpui_kit::test]
fn hearth_draws_shelf_restores_focus_and_releases_its_index(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    use crate::theme::store::ThemeRef;

    let (_guard, handle, view) = open_exclusive_userdata(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };
    view.update(cx, |v, cx| {
        v.look.active = ThemeRef::BuiltIn("hearth".into());
        v.look.layout = HomeLayout::Shelves;
        v.look.expand_focused_cover = false;
        v.look.resolve();
        cx.notify();
    });
    draw(cx);
    assert_eq!(focused_title(&view, cx), "Alpha");
    for layout in [
        HomeLayout::Shelves,
        HomeLayout::Spotlight,
        HomeLayout::Cinema,
        HomeLayout::Carousel,
        HomeLayout::Showcase,
    ] {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.look.expand_focused_cover = true;
            v.look.resolve();
            cx.notify();
        });
        draw(cx);
        cx.dispatch_action(handle, gamepad::Down);
        draw(cx);
        cx.read(|cx| assert!(view.read(cx).hearth_index.is_some(), "{layout:?}"));
        cx.dispatch_action(handle, gamepad::Back);
        assert_eq!(focused_title(&view, cx), "Alpha");
    }
    view.update(cx, |v, cx| {
        for layout in [
            HomeLayout::Tiles,
            HomeLayout::Wall,
            HomeLayout::Dock,
            HomeLayout::Compact,
            HomeLayout::Crossbar,
        ] {
            v.look.layout = layout;
            v.look.resolve();
            assert!(!v.hearth_index_enabled());
        }
        v.look.layout = HomeLayout::Shelves;
        v.look.expand_focused_cover = false;
        v.look.resolve();
        cx.notify();
    });
    draw(cx);
    cx.dispatch_action(handle, gamepad::Down);
    draw(cx);
    cx.read(|cx| assert!(view.read(cx).hearth_index.is_some()));
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Down);
    draw(cx);
    assert_eq!(focused_title(&view, cx), "Charlie");
    cx.dispatch_action(handle, gamepad::Back);
    assert_eq!(focused_title(&view, cx), "Alpha");
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::NextPage);
    draw(cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, Tab::Library);
        assert!(v.hearth_index.is_none());
    });
}

#[gpui_kit::test]
fn existing_layouts_keep_the_active_game_under_repeated_input_and_motion_reduction(
    cx: &mut TestAppContext,
) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    for reduced in [true, false] {
        cx.update(|cx| cx.set_reduce_motion(reduced));
        for layout in HomeLayout::VISIBLE {
            view.update(cx, |v, cx| {
                v.look.layout = layout;
                v.look.layout_explicit = true;
                cx.notify();
            });
            let draw = |cx: &mut TestAppContext| {
                cx.update_window(handle, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .unwrap();
            };
            draw(cx);
            let vertical = matches!(layout, HomeLayout::Compact | HomeLayout::Crossbar);
            let step = |next: bool, cx: &mut TestAppContext| {
                match (vertical, next) {
                    (true, true) => cx.dispatch_action(handle, gamepad::Down),
                    (true, false) => cx.dispatch_action(handle, gamepad::Up),
                    (false, true) => cx.dispatch_action(handle, gamepad::Right),
                    (false, false) => cx.dispatch_action(handle, gamepad::Left),
                }
                draw(cx);
            };
            for _ in 0..3 {
                step(true, cx);
                assert_eq!(focused_title(&view, cx), "Charlie", "{layout:?}");
                step(false, cx);
                assert_eq!(focused_title(&view, cx), "Alpha", "{layout:?}");
            }
        }
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn position_thumb_moves_without_a_frame_delay_when_motion_is_reduced(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Shelves;
        v.look.layout_explicit = true;
        cx.notify();
    });
    let x = |cx: &mut TestAppContext| {
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        vcx.debug_bounds("bp-home-thumb")
            .expect("active shelf cursor")
            .origin
            .x
    };
    let start = x(cx);
    cx.dispatch_action(handle, gamepad::Right);
    assert!(x(cx) > start);
    cx.dispatch_action(handle, gamepad::Left);
    assert_eq!(x(cx), start);
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn dock_centres_the_first_and_last_game_and_returns_from_actions(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Dock;
        v.look.layout_explicit = true;
        cx.notify();
    });
    let centred = |cx: &mut TestAppContext| {
        let ix = cx.read(|cx| view.read(cx).home_focused().unwrap().1);
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        let mid = vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            irori_ui::style::visible_size(w).width / 2.
        });
        let rect = vcx
            .debug_bounds(if ix == 0 {
                "bp-dock-tile-ix-0"
            } else {
                "bp-dock-tile-ix-1"
            })
            .unwrap();
        assert!(
            (f32::from(rect.center().x - mid)).abs() < 1.5,
            "centre {:?}, screen midpoint {:?}",
            rect.center().x,
            mid
        );
    };
    centred(cx);
    cx.dispatch_action(handle, gamepad::Right);
    centred(cx);
    let selected = focused_title(&view, cx);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Up);
    centred(cx);
    assert_eq!(focused_title(&view, cx), selected);
}

#[test]
fn tiles_have_their_own_grid_at_tv_scale() {
    let m = crate::layout::Metrics::styled(80., 45., Default::default());
    assert_eq!(super::BigPictureView::tiles_cols(m), 3);
    assert!(m.wall().cols > super::BigPictureView::tiles_cols(m));
}

#[gpui_kit::test]
fn axis_and_compact_restore_the_game_when_switching_collections(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    use crate::model::{Row, RowKind};
    let (handle, view) = open(cx);
    for layout in [
        HomeLayout::Compact,
        HomeLayout::Crossbar,
        HomeLayout::Shelves,
    ] {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.look.layout_explicit = true;
            v.rows = vec![
                Row {
                    kind: RowKind::Installed,
                    games: library(),
                },
                Row {
                    kind: RowKind::Favourites,
                    games: library().into_iter().take(1).collect(),
                },
            ];
            v.grid.set(0, 0, &v.lens());
            cx.notify();
        });
        if layout == HomeLayout::Shelves {
            cx.dispatch_action(handle, gamepad::Right);
            cx.dispatch_action(handle, gamepad::Down);
        } else {
            cx.dispatch_action(handle, gamepad::Down);
            cx.dispatch_action(handle, gamepad::Right);
        }
        assert_eq!(focused_title(&view, cx), "Alpha");
        if layout == HomeLayout::Shelves {
            cx.dispatch_action(handle, gamepad::Up);
        } else {
            cx.dispatch_action(handle, gamepad::Left);
        }
        assert_eq!(focused_title(&view, cx), "Bravo");
    }
}

#[gpui_kit::test]
fn grid_does_not_drop_focus_in_an_incomplete_last_row(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    for layout in [HomeLayout::Wall, HomeLayout::Tiles] {
        let cols = cx
            .update_window(handle, |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.look.layout = layout;
                    v.look.layout_explicit = true;
                    let m = v.metrics(w);
                    let n = if layout == HomeLayout::Wall {
                        m.wall().cols
                    } else {
                        super::BigPictureView::tiles_cols(m)
                    };
                    v.rows.truncate(1);
                    v.rows[0].games = (0..=n * 2)
                        .map(|i| game(Runner::Gog, &format!("g{i}"), &format!("jogo {i}"), true))
                        .collect();
                    v.grid.set(0, n * 2 - 1, &v.lens());
                    cx.notify();
                    n
                })
            })
            .unwrap();
        cx.dispatch_action(handle, gamepad::Down);
        assert_eq!(focused_title(&view, cx), format!("jogo {}", cols * 2));
        cx.dispatch_action(handle, gamepad::Up);
        assert_eq!(focused_title(&view, cx), format!("jogo {cols}"));
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn tiles_show_the_active_cover_beside_the_inspector(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Tiles;
        v.look.layout_explicit = true;
        cx.notify();
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let size = vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        irori_ui::style::visible_size(w)
    });
    let cover = vcx.debug_bounds("bp-cover-focused").expect("focused tile");
    let grid = vcx.debug_bounds("bp-tiles-region").expect("grid");
    assert!(
        grid.size.height > size.height * 0.45,
        "height {:?}",
        grid.size.height
    );
    assert!(grid.origin.x > size.width * 0.25);
    assert!(grid.contains(&cover.center()));
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn wall_pins_the_active_heading_across_large_scrolls(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Wall;
        v.look.layout_explicit = true;
        v.rows.truncate(1);
        v.rows[0].games = (0..125)
            .map(|i| game(Runner::Gog, &format!("g{i}"), &format!("Game {i}"), true))
            .collect();
        v.grid.set(0, 0, &v.lens());
        cx.notify();
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    for index in [0, 119, 34, 0] {
        vcx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.grid.set(0, index, &v.lens());
                cx.notify();
            });
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let y = vcx
            .debug_bounds("bp-wall-pinned")
            .expect("pinned section")
            .origin
            .y;
        let region = vcx.debug_bounds("bp-wall-region").expect("wall viewport");
        assert_eq!(region.origin.y, y);
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn crossbar_scrolls_covers_through_one_anchor_in_both_directions(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Crossbar;
        v.look.layout_explicit = true;
        cx.notify();
    });
    let selected = |cx: &mut TestAppContext, selector: &'static str| {
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        vcx.debug_bounds(selector).expect("crossbar cover")
    };
    let start = selected(cx, "bp-crossbar-thumb-0");
    cx.dispatch_action(handle, gamepad::Down);
    let next = selected(cx, "bp-crossbar-thumb-1");
    assert_eq!(start.center(), next.center());
    assert!(next.size.height > px(70.));
    cx.dispatch_action(handle, gamepad::Up);
    assert_eq!(start, selected(cx, "bp-crossbar-thumb-0"));
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn dock_recedes_with_distance_without_overlapping_the_active_cover(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Dock;
        v.look.layout_explicit = true;
        v.rows[0].games = library();
        v.grid.set(0, 0, &v.lens());
        cx.notify();
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    let active = vcx.debug_bounds("bp-dock-tile-ix-0").unwrap();
    let near = vcx.debug_bounds("bp-dock-tile-ix-1").unwrap();
    let far = vcx.debug_bounds("bp-dock-tile-ix-2").unwrap();
    assert!(active.size.height > near.size.height && near.size.height > far.size.height);
    assert!(active.right() < near.left() && near.right() < far.left());
}

#[test]
fn home_actions_have_space_in_the_tiles_inspector_only_on_wide_screens() {
    for (width, height, expected) in [
        (50., 33.75, false),
        (61., 45., false),
        (80., 45., true),
        (85., 36., false),
        (120., 67.5, true),
    ] {
        let m = crate::layout::Metrics::styled(width, height, Default::default());
        assert_eq!(super::BigPictureView::tile_actions(m), expected);
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn projected_tracks_keep_the_last_game_visible_with_one_two_or_fifty_titles(
    cx: &mut TestAppContext,
) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    for layout in [HomeLayout::Dock, HomeLayout::Crossbar] {
        let bounds = match layout {
            HomeLayout::Dock => [
                (1usize, "bp-dock-tile-ix-0", "bp-dock-tile-ix-1"),
                (2, "bp-dock-tile-ix-1", "bp-dock-tile-ix-2"),
                (50, "bp-dock-tile-ix-49", "bp-dock-tile-ix-50"),
            ],
            _ => [
                (1usize, "bp-crossbar-thumb-0", "bp-crossbar-thumb-1"),
                (2, "bp-crossbar-thumb-1", "bp-crossbar-thumb-2"),
                (50, "bp-crossbar-thumb-49", "bp-crossbar-thumb-50"),
            ],
        };
        for (count, existing, missing) in bounds {
            let last = count - 1;
            view.update(cx, |v, cx| {
                v.look.layout = layout;
                v.look.layout_explicit = true;
                v.rows[0].games = (0..count)
                    .map(|i| {
                        game(
                            Runner::Gog,
                            &format!("title{i}"),
                            &format!("Game {i}"),
                            true,
                        )
                    })
                    .collect();
                v.grid.set(0, last, &v.lens());
                cx.notify();
            });
            let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
            let viewport = vcx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                irori_ui::style::visible_size(w)
            });
            let item = vcx.debug_bounds(existing).expect("last game");
            assert!(item.left() >= px(0.) && item.top() >= px(0.));
            assert!(item.right() <= viewport.width && item.bottom() <= viewport.height);
            assert!(vcx.debug_bounds(missing).is_none());
        }
    }
}

#[gpui_kit::test]
fn triggers_skip_empty_collections_and_keep_each_game(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    use crate::model::{Row, RowKind};
    let (handle, view) = open(cx);
    for layout in HomeLayout::VISIBLE {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.look.layout_explicit = true;
            v.look.resolve();
            v.rows = vec![
                Row {
                    kind: RowKind::Installed,
                    games: library(),
                },
                Row {
                    kind: RowKind::Favourites,
                    games: vec![],
                },
                Row {
                    kind: RowKind::RecentlyAdded,
                    games: library().into_iter().take(1).collect(),
                },
            ];
            v.grid.set(0, 1, &v.lens());
            cx.notify();
        });
        for _ in 0..2 {
            cx.dispatch_action(handle, gamepad::NextTrigger);
            assert_eq!(
                cx.read(|cx| view.read(cx).home_focused()),
                Some((2, 0)),
                "{layout:?}"
            );
            cx.dispatch_action(handle, gamepad::PrevTrigger);
            assert_eq!(
                cx.read(|cx| view.read(cx).home_focused()),
                Some((0, 1)),
                "{layout:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn no_results_offers_clear_and_never_opens_an_unrelated_game(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    for layout in HomeLayout::VISIBLE {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.look.layout_explicit = true;
            v.look.resolve();
            v.home_search.row_id = Some(v.rows[0].kind.id());
            v.home_search.query = "無い".into();
            v.home_search.games.clear();
            cx.notify();
        });
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        assert!(
            vcx.debug_bounds("bp-clear-no-results").is_some(),
            "{layout:?}"
        );
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            let v = view.read(cx);
            assert!(v.home_search.query.is_empty());
            assert!(!v.is_page_open());
            assert!(v.tab_game().is_some());
        });
    }
}

#[gpui_kit::test]
fn dock_icons_keep_equal_targets_and_describe_the_focused_action(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Dock;
        v.look.layout_explicit = true;
        v.look.resolve();
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Down);
    let mut last = None;
    for (ix, key) in [
        "bigpicture.dock.achievements",
        "bigpicture.dock.media",
        "bigpicture.dock.quick_access",
        "bigpicture.dock.appearance",
        "bigpicture.dock.power",
    ]
    .into_iter()
    .enumerate()
    {
        if ix > 0 {
            cx.dispatch_action(handle, gamepad::Right);
        }
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.home_focus, super::HomeFocus::DockBar(ix));
            if ix == 0 {
                assert!(
                    v.hints(cx)
                        .first()
                        .unwrap()
                        .1
                        .contains(v.tab_game().unwrap().title.as_str())
                );
            } else {
                assert_eq!(v.hints(cx).first().unwrap().1, irori_ui::i18n::t(key));
            }
        });
        let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
        visual.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let bounds = visual
            .debug_bounds(
                [
                    "bp-dock-action-0",
                    "bp-dock-action-1",
                    "bp-dock-action-2",
                    "bp-dock-action-3",
                    "bp-dock-action-4",
                ][ix],
            )
            .unwrap();
        assert_eq!(bounds.size.width, bounds.size.height);
        if let Some(prev) = last {
            assert!(bounds.left() > prev);
        }
        last = Some(bounds.right());
    }
    cx.dispatch_action(handle, gamepad::Back);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
    visual.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    let point = visual.debug_bounds("bp-dock-action-0").unwrap().center();
    visual.simulate_mouse_move(point, None, Default::default());
    visual.simulate_click(point, Default::default());
    cx.read(|cx| {
        let v = view.read(cx);
        let p = v.page.as_ref().unwrap();
        assert_eq!(p.id, v.tab_game().unwrap().id());
        assert_eq!(p.hero_tab, super::HeroTab::Achievements);
        assert_eq!(p.active_hero_tab(false), super::HeroTab::Achievements);
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.is_page_open());
        assert_eq!(v.tab, Tab::Home);
        assert_eq!(v.home_focus, super::HomeFocus::DockBar(0));
    });
}

#[gpui_kit::test]
fn global_icon_targets_and_shoulder_navigation_work_in_each_layout(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_eq!(HomeLayout::VISIBLE.len(), 8);
    for layout in HomeLayout::VISIBLE {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.look.layout_explicit = true;
            v.look.resolve();
            cx.notify();
        });
        for (id, tab) in [("bp-tab-library", Tab::Library), ("bp-tab-home", Tab::Home)] {
            let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
            visual.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
            let home = visual.debug_bounds("bp-tab-home").unwrap();
            let library = visual.debug_bounds("bp-tab-library").unwrap();
            assert_eq!(home.size, library.size);
            assert!(home.right() < library.left(), "{layout:?}");
            let point = visual.debug_bounds(id).unwrap().center();
            visual.simulate_mouse_move(point, None, Default::default());
            visual.simulate_click(point, Default::default());
            cx.read(|cx| assert_eq!(view.read(cx).tab, tab, "{layout:?}"));
        }
        cx.dispatch_action(handle, gamepad::NextPage);
        cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Library, "{layout:?}"));
        cx.dispatch_action(handle, gamepad::PrevPage);
        cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Home, "{layout:?}"));
    }
}

#[gpui_kit::test]
fn dock_uses_live_selection_and_returns_to_same_tile_without_waiting_for_art(
    cx: &mut TestAppContext,
) {
    use super::{HeroTab, HomeFocus};
    use irori_bp_store::media_activity::MediaActivityTab;
    let (handle, view) = open(cx);
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Dock;
        v.look.layout_explicit = true;
        v.look.resolve();
        cx.notify();
    });
    let first = cx.read(|cx| view.read(cx).tab_game().unwrap().id());
    cx.dispatch_action(handle, gamepad::Right);
    let (selected, position) = cx.read(|cx| {
        let v = view.read(cx);
        (v.tab_game().unwrap().id(), v.home_focused())
    });
    assert_ne!(first, selected);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        let page = v.page.as_ref().unwrap();
        assert_eq!(page.id, selected);
        assert_eq!(page.active_hero_tab(false), HeroTab::Achievements);
        assert!(page.available_tabs(false).contains(&HeroTab::Achievements));
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().hero_tab,
            HeroTab::Details
        )
    });
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.home_focus, HomeFocus::DockBar(0));
        assert_eq!(v.tab_game().unwrap().id(), selected);
        assert_eq!(v.home_focused(), position);
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.overlay, Some(Overlay::MediaActivity));
        assert_eq!(
            v.store_view().read(cx).media_activity.as_ref().unwrap().tab,
            MediaActivityTab::Media
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::DockBar(1)));
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        let page = view.read(cx).page.as_ref().unwrap();
        assert_eq!(page.hero_tab, HeroTab::Overview);
        assert!(page.dock_request.is_none());
    });
}

#[test]
fn trophy_needs_a_complete_catalogue_and_a_real_denominator() {
    use irori_ui_bigpicture::console_nav::Trophy;
    let entry = |total, unlocked, partial| irori_services::GameAchievements {
        total,
        unlocked,
        partial,
        ..Default::default()
    };
    assert_eq!(Trophy::from_cache(None, false), Trophy::Unknown);
    assert_eq!(Trophy::from_cache(None, true), Trophy::Empty);
    for (input, expected) in [
        (entry(0, 0, false), Trophy::Unknown),
        (entry(4, 0, false), Trophy::Locked),
        (entry(4, 3, false), Trophy::Progress(75.)),
        (entry(4, 4, false), Trophy::Complete),
        (entry(4, 4, true), Trophy::Unknown),
        (entry(4, 5, false), Trophy::Unknown),
        (entry(0, 1, false), Trophy::Unknown),
    ] {
        assert_eq!(Trophy::from_cache(Some(&input), false), expected);
    }
}

#[gpui_kit::test]
fn incomplete_unlocks_do_not_suggest_completion(cx: &mut TestAppContext) {
    use irori_ui_bigpicture::ach_summary::percentage;
    assert_eq!(percentage(999, 1000), "99%");
    assert_eq!(percentage(1000, 1000), "100%");
    assert_eq!(percentage(5, 8), "63%");
    let (handle, view) = open(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    view.update(cx, |v, _| {
        let page = v.page.as_mut().unwrap();
        page._load_task = None;
        page.extras.achievements = Some(irori_services::GameAchievements {
            partial: true,
            total: 8,
            unlocked: 8,
            ..Default::default()
        });
        assert!(page.achievements_tab_badge().is_none());
        page.extras.achievement_list = Some(Arc::new(vec![irori_core::Achievement {
            partial_catalogue: true,
            ..Default::default()
        }]));
        assert!(page.achievements_tab_badge().is_none());
        page.extras.achievement_list = None;
        page.extras.achievements.as_mut().unwrap().partial = false;
        assert_eq!(page.achievements_tab_badge().as_deref(), Some("8/8"));
    });
}

#[gpui_kit::test]
fn trophy_hints_follow_the_loaded_controls(cx: &mut TestAppContext) {
    use irori_ui::gamepad::GamepadInput::*;
    let (handle, view) = open(cx);
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Dock;
        v.look.layout_explicit = true;
        v.look.resolve();
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    view.update(cx, |v, cx| {
        let p = v.page.as_mut().unwrap();
        p._load_task = None;
        p.extras.achievement_list = None;
        let hints = v.hints(cx);
        assert!(hints.iter().any(|(inputs, _)| inputs.contains(&Back)));
        assert!(
            hints
                .iter()
                .flat_map(|(keys, _)| keys)
                .all(|k| !matches!(k, Confirm | Alt | Search | NextTrigger | PrevTrigger))
        );
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.dispatch_action(handle, gamepad::Confirm);
    view.update(cx, |v, cx| {
        let p = v.page.as_mut().unwrap();
        assert_eq!(p.ach_focus, super::AchFocus::Grid);
        assert!(p.ach_rarity.is_none());
        p.extras.achievement_list = Some(Arc::new(vec![irori_core::Achievement::default()]));
        let hints = v.hints(cx);
        assert!(hints.iter().any(|(inputs, label)| inputs.contains(&Search)
            && *label == irori_ui::i18n::t("bigpicture.chip.sort")));
        assert!(
            hints
                .iter()
                .any(|(inputs, _)| inputs.contains(&NextTrigger))
        );
        assert!(hints.iter().all(|(inputs, _)| !inputs.contains(&Alt)));
    });
}

fn r13_open_dock(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<BigPictureView>) {
    let (handle, view) = open(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.look.layout = crate::layout::HomeLayout::Dock;
        v.look.layout_explicit = true;
        v.look.resolve();
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Down);
    (handle, view)
}

#[gpui_kit::test]
fn r13_dock_cancel_restores_source_for_every_button(cx: &mut TestAppContext) {
    let (handle, view) = r13_open_dock(cx);
    let game = cx.read(|cx| view.read(cx).tab_game().unwrap().id());
    for ix in 0..5 {
        if ix > 0 {
            cx.dispatch_action(handle, gamepad::Right);
        }
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.home_focus, super::HomeFocus::DockBar(ix));
            assert_eq!(v.tab_game().unwrap().id(), game);
        });
    }
}

#[gpui_kit::test]
fn r13_focused_trophy_differentiates_an_empty_answer_from_no_answer(cx: &mut TestAppContext) {
    let (_, view) = r13_open_dock(cx);
    view.update(cx, |v, cx| {
        let before = v.hints(cx).first().unwrap().1.clone();
        v.empty_achievements = Some(v.tab_game().unwrap().id());
        let after = v.hints(cx).first().unwrap().1.clone();
        assert_ne!(before, after);
    });
}

#[gpui_kit::test]
fn dock_loads_other_sections_only_after_leaving_achievements(cx: &mut TestAppContext) {
    let (handle, view) = r13_open_dock(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    view.update(cx, |v, cx| {
        let page = v.page.as_mut().unwrap();
        assert!(page.achievement_task.is_some());
        assert!(page._load_task.is_none());
        assert!(page.extras.related.is_empty());
        v.resume_page_extras(cx);
        assert!(v.page.as_ref().unwrap()._load_task.is_none());
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        let page = view.read(cx).page.as_ref().unwrap();
        assert_eq!(page.hero_tab, super::HeroTab::Details);
        assert!(page._load_task.is_some());
    });
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).page.as_ref().unwrap().hero_tab,
            super::HeroTab::Achievements
        )
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, super::HomeFocus::DockBar(0)));
}

#[gpui_kit::test]
fn dock_progress_is_exact_and_partial_totals_are_never_presented_as_complete(
    cx: &mut TestAppContext,
) {
    let (_handle, _view) = r13_open_dock(cx);
    use irori_ui_bigpicture::console_nav::{Trophy, trophy_caption};
    let title = "Conquistas de um jogo";
    for (n, partial, expected) in [
        (0, false, "0/8"),
        (5, false, "5/8"),
        (8, false, "8/8"),
        (8, true, "8+"),
    ] {
        let summary = irori_services::GameAchievements {
            unlocked: n,
            total: 8,
            partial,
            ..Default::default()
        };
        let (state, caption) = trophy_caption(title.into(), Some(&summary), false, true);
        assert_eq!(state == Trophy::Complete, !partial && n == 8);
        assert!(caption.starts_with(expected) && caption.ends_with(title));
        if partial {
            assert!(!caption.contains('/'));
        }
    }
    let unknown = trophy_caption(title.into(), None, false, true);
    let empty = trophy_caption(title.into(), None, true, true);
    assert_ne!(unknown.1, empty.1);
    assert_ne!(
        unknown.1,
        trophy_caption(title.into(), None, false, false).1
    );
}

#[gpui_kit::test]
fn changing_layout_from_dock_restores_game_focus(cx: &mut TestAppContext) {
    let (handle, view) = r13_open_dock(cx);
    for _ in 0..3 {
        cx.dispatch_action(handle, gamepad::Right);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    view.update(cx, |v, cx| {
        v.look.editor.as_mut().unwrap().layout = crate::layout::HomeLayout::Cinema;
        v.close_editor(cx);
        assert_eq!(v.home_focus, super::HomeFocus::Games);
    });
}
