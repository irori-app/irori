//! UI integration tests for `irori-manage` (accounts, Steam, launchers, Stores hub).

use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Once, RwLock};

use anyhow::{Result, bail};
use futures::future::BoxFuture;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, Paths, RemoveArgs, Runner, Store, StoreAccount,
    UpdateRequest, UserInfo, async_trait,
};
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

use crate::AccountsView;

struct StubTabView;

impl gpui_kit::Render for StubTabView {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
    }
}

fn install_stub_store_tab_hooks(cx: &mut gpui_kit::App) {
    use irori_ui::hooks::{
        AddonsHooks, CacheableTabHandle, DealsTabHandle, Hooks, ModStoreTabHandle,
    };
    irori_ui::hooks::install(
        Hooks {
            deals_tab: Some(Arc::new(|_, cx| DealsTabHandle {
                view: cx.new(|_| StubTabView).into(),
                open_wishlist: Rc::new(|_, _| {}),
                clear_image_cache: Rc::new(|_, _| {}),
                render_hub_actions: Rc::new(|_, _| Vec::new()),
            })),
            news_tab: Some(Arc::new(|_, cx| CacheableTabHandle {
                view: cx.new(|_| StubTabView).into(),
                clear_image_cache: Rc::new(|_, _| {}),
                render_hub_actions: Rc::new(|_, _| Vec::new()),
            })),
            recomps_tab: Some(Arc::new(|_, cx| CacheableTabHandle {
                view: cx.new(|_| StubTabView).into(),
                clear_image_cache: Rc::new(|_, _| {}),
                render_hub_actions: Rc::new(|_, _| Vec::new()),
            })),
            mod_store_tab: Some(Arc::new(|_, _, cx| {
                let entity = cx.new(|_| StubTabView);
                let obs_entity = entity.clone();
                ModStoreTabHandle {
                    view: entity.into(),
                    select_game: Rc::new(|_, _, _| {}),
                    open_configs: Rc::new(|_, _, _| {}),
                    open_collection: Rc::new(|_, _, _| {}),
                    clear_image_cache: Rc::new(|_, _| {}),
                    observe: Rc::new(move |f, cx| cx.observe(&obs_entity, move |_, cx| f(cx))),
                    render_hub_actions: Rc::new(|_, _| Vec::new()),
                }
            })),
            addons: AddonsHooks {
                extensions_manage_tab: Some(Arc::new(|_, cx| CacheableTabHandle {
                    view: cx.new(|_| StubTabView).into(),
                    clear_image_cache: Rc::new(|_, _| {}),
                    render_hub_actions: Rc::new(|_, _| Vec::new()),
                })),
                ..AddonsHooks::default()
            },
            ..Hooks::default()
        },
        cx,
    );
}

struct FakePower;

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async {
            vec![
                (PowerAction::Sleep, Permission::Yes),
                (PowerAction::PowerOff, Permission::Yes),
            ]
        })
    }

    fn perform(&self, _: PowerAction) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// Coordinates tests that temporarily mutate shared `Paths` settings on disk
/// (such as toggling `xbox`) so parallel `setup_with` calls never read a
/// transient state from the process-wide test config directory.
static SHARED_SETTINGS_LOCK: RwLock<()> = RwLock::new(());

pub(crate) fn write_settings_lock() -> std::sync::RwLockWriteGuard<'static, ()> {
    SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    setup_with(cx, Vec::new);
}

pub(crate) fn setup_with(cx: &mut TestAppContext, stores: impl FnOnce() -> Vec<DynStore>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    static PATHS: Once = Once::new();
    PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&dir));
    });
    let backend = {
        let _guard = SHARED_SETTINGS_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Backend::start_for_tests(|_, _| stores()).expect("backend starts")
    };
    // Never probe the host's real power manager (`logind`/D-Bus) asynchronously
    // during UI tests, which would race header layout and click assertions.
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        install_stub_store_tab_hooks(cx);
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

struct TestStore {
    runner: Runner,
    accounts: Vec<StoreAccount>,
    user: Option<UserInfo>,
}

impl TestStore {
    /// A store nobody is signed in to.
    fn signed_out(runner: Runner) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: Vec::new(),
            user: None,
        })
    }

    /// A store with one signed-in account.
    fn signed_in(runner: Runner, name: &str) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "1".into(),
                display_name: name.into(),
                signed_in: true,
                games: 8,
                ..Default::default()
            }],
            user: None,
        })
    }

    /// A local store detected on disk (such as Steam without a web account).
    fn local_found(runner: Runner) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: Vec::new(),
            user: Some(UserInfo {
                account_id: "local".into(),
                display_name: "On disk".into(),
            }),
        })
    }

    /// A GOG with two accounts: one signed in, one logged out that still has
    /// a game installed with it.
    fn two_accounts() -> DynStore {
        Arc::new(Self {
            runner: Runner::Gog,
            accounts: vec![
                StoreAccount {
                    slot: MAIN_ACCOUNT.into(),
                    account_id: "1".into(),
                    display_name: "Alice".into(),
                    signed_in: true,
                    games: 12,
                    ..Default::default()
                },
                StoreAccount {
                    slot: "2".into(),
                    account_id: "2".into(),
                    display_name: "Bob".into(),
                    installed: 1,
                    ..Default::default()
                },
            ],
            user: None,
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for TestStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        self.user.clone().or_else(|| {
            self.accounts
                .iter()
                .find(|a| a.signed_in)
                .map(|a| UserInfo {
                    account_id: a.account_id.clone(),
                    display_name: a.display_name.clone(),
                })
        })
    }
    fn accounts(&self) -> Vec<StoreAccount> {
        self.accounts.clone()
    }
    fn can_add_account(&self) -> bool {
        !self.accounts.is_empty()
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("unused")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        Vec::new()
    }
    fn game(&self, _: &str) -> Option<Arc<GameInfo>> {
        None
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
        bail!("unused")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("unused")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("unused")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("unused")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unused")
    }
}

#[gpui_kit::test]
fn accounts_page_lists_every_account_of_a_store(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::two_accounts()]);
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let alice = vcx
        .debug_bounds("account-gog-main")
        .expect("the signed-in account is listed");
    let bob = vcx
        .debug_bounds("account-gog-2")
        .expect("the logged-out account with an install is listed");
    assert!(alice.top() < bob.top(), "in the store's order");
    assert!(vcx.debug_bounds("add-account").is_some());
}

#[gpui_kit::test]
fn account_cards_are_all_as_tall_as_the_tallest(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::two_accounts(),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
        ]
    });
    // Narrow enough for two rows in the available section.
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    // Card grids measure their width during paint and call `window.refresh()`.
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let gog = card("account-gog");
    let legendary = card("account-legendary");
    let nile = card("account-nile");
    let zoom = card("account-zoom");
    assert!(
        gog.bottom() < legendary.top(),
        "connected stores appear above available stores"
    );
    assert!(
        zoom.top() > legendary.bottom(),
        "available cards take two rows on narrow windows"
    );
    for other in [nile, zoom] {
        assert_eq!(other.size.height, legendary.size.height);
    }
}

#[gpui_kit::test]
fn accounts_page_separates_sections_and_features_steam_on_wide_window(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::two_accounts(),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2200.), px(1000.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    // Card grids measure their width during paint and call `window.refresh()`.
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let rail = card("stores-source-rail");
    let detail = card("stores-detail-canvas");
    let legendary = card("account-legendary");
    let gog = card("account-gog");
    let steam = card("account-steam");
    let nile = card("account-nile");
    let zoom = card("account-zoom");

    assert!(
        rail.right() < detail.left(),
        "Master-Detail places the source rail to the left of the detail canvas"
    );
    assert!(
        legendary.top() < gog.top() && gog.top() < steam.top(),
        "connected stores stack in display order inside the rail"
    );
    assert!(
        nile.top() > steam.bottom(),
        "available stores follow connected stores in the rail"
    );
    assert!(
        zoom.top() > nile.bottom(),
        "available stores stack cleanly in the rail"
    );
    let itch = card("account-itch");
    assert!(
        itch.top() > zoom.bottom(),
        "itch.io is enabled by default and appears in available stores"
    );
    assert!(
        vcx.debug_bounds("account-xbox").is_none(),
        "turned-off stores start collapsed inside the hidden footer drawer"
    );
    click(&mut vcx, "stores-hidden-toggle");
    assert!(
        vcx.debug_bounds("account-xbox").is_some(),
        "opening the hidden popover reveals turned-off stores"
    );
    assert!(
        vcx.debug_bounds("stores-undetected-importers-heading")
            .is_some(),
        "opening the hidden popover separates undetected importers under their own heading"
    );
    click(&mut vcx, "account-xbox");
    assert!(
        vcx.debug_bounds("store-detail-xbox").is_some(),
        "clicking a hidden store in the popover selects it in the detail canvas"
    );
    assert!(
        vcx.debug_bounds("accounts-summary").is_some(),
        "connected header shows consolidated store and game summary"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_some(),
        "connected header exposes global Sync all action"
    );
}

#[gpui_kit::test]
fn accounts_page_caps_available_grid_columns_on_ultrawide(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let rail = card("stores-source-rail");
    let detail = card("stores-detail-canvas");
    let legendary = card("account-legendary");
    let gog = card("account-gog");
    let nile = card("account-nile");
    let zoom = card("account-zoom");
    assert!(rail.right() < detail.left());
    assert!(legendary.top() < gog.top());
    assert!(gog.top() < nile.top());
    assert!(nile.top() < zoom.top());
    assert!(
        vcx.debug_bounds("accounts-summary").is_none(),
        "no connected summary pill when every store is signed out"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_none(),
        "no Sync all button when no stores are connected"
    );
}

fn wait_for_settings_model(
    vcx: &mut VisualTestContext,
    msg: &str,
    pred: impl Fn(&irori_settings_schema::AppSettings) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !vcx.update(|_, cx| pred(&irori_ui::models(cx).settings.read(cx).app)) {
        assert!(std::time::Instant::now() < deadline, "{msg}");
        std::thread::sleep(std::time::Duration::from_millis(10));
        vcx.run_until_parked();
    }
}

#[gpui_kit::test]
fn connected_stores_rail_orders_by_priority_and_resets(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::signed_in(Runner::Gog, "GogPlayer"),
            TestStore::signed_in(Runner::Nile, "AmazonPlayer"),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.ui.reset_store_priority());
    });
    let reset_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !cx.read(|cx| {
        irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .store_priority
            .is_empty()
    }) {
        assert!(
            std::time::Instant::now() < reset_deadline,
            "resetting store_priority updates SettingsModel"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.run_until_parked();
    }
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        }
    };
    settle(&mut vcx);

    // Primary store star controls are removed from both detail canvas and rail.
    click(&mut vcx, "account-gog");
    assert!(vcx.debug_bounds("store-install-folder-gog").is_some());
    assert!(vcx.debug_bounds("primary-store-gog").is_none());
    assert!(vcx.debug_bounds("rail-primary-star-gog").is_none());

    // Default order matches Runner::ALL, with the reorder hint shown and Reset hidden.
    assert!(vcx.debug_bounds("stores-priority-hint").is_some());
    assert!(vcx.debug_bounds("stores-priority-reset").is_none());
    let epic = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog = vcx.debug_bounds("account-gog").expect("gog row");
    let nile = vcx.debug_bounds("account-nile").expect("amazon row");
    assert!(epic.top() < gog.top());
    assert!(gog.top() < nile.top());

    // Dropping Amazon Games onto Epic Games promotes Amazon to the top and saves store_priority.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.drop_connected_store(Runner::Nile, Runner::Legendary, cx);
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "dropping a connected store saves ui.store_priority and updates SettingsModel",
        |app| app.ui.store_priority.first().cloned() == Some(Runner::Nile),
    );
    settle(&mut vcx);

    let nile_after = vcx.debug_bounds("account-nile").expect("amazon row");
    let epic_after = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog_after = vcx.debug_bounds("account-gog").expect("gog row");
    assert!(
        nile_after.top() < epic_after.top() && epic_after.top() < gog_after.top(),
        "connected stores rail renders in saved store_priority order"
    );
    assert!(vcx.debug_bounds("rail-primary-star-nile").is_none());
    assert!(vcx.debug_bounds("stores-priority-reset").is_some());

    // Clicking Reset restores default Runner::ALL order and clears custom priority.
    click(&mut vcx, "stores-priority-reset");
    wait_for_settings_model(
        &mut vcx,
        "clicking Reset clears ui.store_priority and updates SettingsModel",
        |app| app.ui.store_priority.is_empty(),
    );
    settle(&mut vcx);

    let epic_reset = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog_reset = vcx.debug_bounds("account-gog").expect("gog row");
    let nile_reset = vcx.debug_bounds("account-nile").expect("amazon row");
    assert!(epic_reset.top() < gog_reset.top());
    assert!(gog_reset.top() < nile_reset.top());
    assert!(vcx.debug_bounds("stores-priority-reset").is_none());
}

#[gpui_kit::test]
fn accounts_opt_in_stores_show_turn_off_and_xbox_shows_region(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_in(Runner::Xbox, "Edward"),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| s.xbox = true);
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-zoom");
    assert!(vcx.debug_bounds("turn-off-zoom").is_some());

    click(&mut vcx, "account-xbox");
    assert!(vcx.debug_bounds("turn-off-xbox").is_some());
    assert_eq!(
        vcx.debug_bounds("accounts-xbox-market").is_some(),
        cfg!(target_os = "linux")
    );

    // Toggle Xbox (not Zoom) so parallel Accounts tests that expect Zoom
    // enabled under the shared test settings directory cannot race.
    click(&mut vcx, "turn-off-xbox");
    // Wait for SettingsService + EventBus propagation into SettingsModel,
    // then redraw so debug_bounds reflects the post-update AccountsView.
    wait_for_settings_model(
        &mut vcx,
        "clicking Turn off disables the opt-in store",
        |app| !app.xbox,
    );
    for _ in 0..3 {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }
    assert!(
        !vcx.update(|_, cx| irori_ui::backend(cx).settings.app().xbox),
        "clicking Turn off disables the opt-in store"
    );
    assert!(vcx.debug_bounds("turn-off-xbox").is_none());
    assert!(vcx.debug_bounds("accounts-xbox-market").is_none());
}

#[gpui_kit::test]
fn accounts_battlenet_shows_safety_notice_and_switches_region(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![TestStore::signed_in(Runner::BattleNet, "Thrall#1234")]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.battlenet = true;
            s.battlenet_region = "us".into();
            s.battlenet_services = false;
        });
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-battlenet");
    assert!(vcx.debug_bounds("store-detail-battlenet").is_some());
    assert!(
        vcx.debug_bounds("battlenet-account-safety-notice")
            .is_some()
    );
    assert!(vcx.debug_bounds("store-battlenet-settings").is_some());
    assert!(vcx.debug_bounds("battlenet-region-selector").is_some());
    for sel in [
        "battlenet-region-us",
        "battlenet-region-eu",
        "battlenet-region-kr",
        "battlenet-region-tw",
    ] {
        assert!(
            vcx.debug_bounds(sel).is_some(),
            "missing Battle.net region button {sel}"
        );
    }

    click(&mut vcx, "battlenet-region-eu");
    wait_for_settings_model(
        &mut vcx,
        "clicking EU updates iroriBattlenetRegion",
        |app| app.battlenet_region == "eu",
    );
    assert_eq!(
        vcx.update(|_, cx| irori_ui::backend(cx)
            .settings
            .app()
            .battlenet_region
            .clone()),
        "eu"
    );

    click(&mut vcx, "turn-off-battlenet");
    wait_for_settings_model(&mut vcx, "clicking Turn off disables Battle.net", |app| {
        !app.battlenet
    });
    for _ in 0..3 {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }
    assert!(vcx.debug_bounds("store-battlenet-settings").is_none());
    assert!(
        vcx.debug_bounds("battlenet-account-safety-notice")
            .is_some(),
        "safety notice remains visible while Battle.net is turned off"
    );
}

#[gpui_kit::test]
fn accounts_battlenet_services_toggle_warns_and_opens_authorize_dialog(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    setup_with(cx, || {
        vec![TestStore::signed_in(Runner::BattleNet, "Thrall#1234")]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.battlenet = true;
            s.battlenet_services = false;
        });
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        }
    };
    settle(&mut vcx);

    click(&mut vcx, "account-battlenet");
    assert!(vcx.debug_bounds("battlenet-services-switch").is_some());
    assert!(vcx.debug_bounds("battlenet-services-warning").is_some());
    assert!(
        vcx.debug_bounds("battlenet-services-authorize").is_none(),
        "Authorize auto-login button stays hidden while services are off"
    );

    // Toggling ON while signed in persists iroriBattlenetServices and opens the login dialog.
    click(&mut vcx, "battlenet-services-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling services ON updates iroriBattlenetServices",
        |app| app.battlenet_services,
    );
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "toggling auto-login ON while already signed in opens the login dialog"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("battlenet-services-authorize").is_some(),
        "Authorize auto-login button is shown while services are on"
    );

    // Clicking Authorize auto-login also opens the login dialog.
    click(&mut vcx, "battlenet-services-authorize");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking Authorize auto-login opens the login dialog"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    settle(&mut vcx);

    // Toggling OFF disables services without opening a dialog and hides Authorize.
    click(&mut vcx, "battlenet-services-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling services OFF clears iroriBattlenetServices",
        |app| !app.battlenet_services,
    );
    assert!(
        !vcx.update(|window, cx| window.has_active_dialog(cx)),
        "toggling auto-login OFF does not open a dialog"
    );
    settle(&mut vcx);
    assert!(vcx.debug_bounds("battlenet-services-authorize").is_none());

    // Restore defaults for subsequent tests.
    vcx.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.battlenet = false;
            s.battlenet_services = false;
        });
    });
    vcx.run_until_parked();
}

/// Steam without an account offers to read its library from the Steam
/// client; once games were read, the card counts them and offers to remove
/// them.
#[gpui_kit::test]
fn steam_card_reads_the_library_from_the_client(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    // The store finds Steam in `init`, on the backend's own runtime, which a
    // busy runner may not have reached yet.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !store.client_library_state().steam_found && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(cx.update(|cx| crate::suggest_steam_client_library(cx)));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("steam-library-read").is_some());
    assert!(vcx.debug_bounds("steam-library-forget").is_none());
    assert!(vcx.debug_bounds("steam-library-off").is_none());
    // Steam keeps no collections here, so the card says Irori can't see
    // the games hidden in Steam.
    assert!(vcx.debug_bounds("steam-hidden-note").is_some());
    let note = vcx.update(|_, cx| {
        crate::accounts::store_cards(cx)
            .into_iter()
            .find(|c| c.runner == Runner::Steam)
            .and_then(|c| c.steam_hidden)
    });
    assert_eq!(
        note,
        Some(irori_ui::i18n::t("manage.steam_hidden.unknown_local"))
    );
}

#[gpui_kit::test]
fn steam_sync_playtime_button_imports_local_playtime(cx: &mut TestAppContext) {
    use irori_core::{EventBus, GameId};
    use irori_settings_schema::AppSettings;

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    let steamapps = steam.join("steamapps");
    let userdata_cfg = steam.join("userdata").join("12345").join("config");
    std::fs::create_dir_all(&steamapps).expect("mkdir steamapps");
    std::fs::create_dir_all(&userdata_cfg).expect("mkdir userdata");
    std::fs::write(
        steamapps.join("appmanifest_620.acf"),
        r#""AppState"
{
    "appid" "620"
    "name" "Portal 2"
    "installdir" "Portal 2"
    "StateFlags" "4"
}"#,
    )
    .expect("write manifest");
    std::fs::write(
        userdata_cfg.join("localconfig.vdf"),
        r#""UserLocalConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "apps"
                {
                    "620"
                    {
                        "Playtime" "145"
                        "LastPlayed" "1700000000"
                    }
                }
            }
        }
    }
}"#,
    )
    .expect("write localconfig");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir cache");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !store.client_library_state().steam_found && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let btn = vcx
        .debug_bounds("steam-sync-playtime")
        .expect("Steam detail renders Sync playtime button");
    vcx.simulate_click(btn.center(), Default::default());

    let key = GameId::new(Runner::Steam, "620").key();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        vcx.run_until_parked();
        let mins = vcx.update(|_, cx| {
            irori_ui::backend(cx)
                .userdata
                .snapshot()
                .playtime
                .get(&key)
                .map_or(0, |r| r.total_minutes)
        });
        if mins == 145 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clicking Sync playtime must import local Steam playtime (got {mins} min)"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn ea_card_recognizes_versioned_install_layout(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_launchers::{LauncherKind, LaunchersStore};
    use irori_settings_schema::{AppSettings, WineInstallation};

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let drive = dir.join("EA app/drive_c");
    let ea_root = drive.join("Program Files/Electronic Arts/EA Desktop");
    std::fs::create_dir_all(ea_root.join("EA Desktop?")).expect("mkdir");
    let program = ea_root.join("13.841.1.6356/EA Desktop/EADesktop.exe");
    std::fs::create_dir_all(program.parent().expect("parent")).expect("mkdir");
    std::fs::write(&program, b"MZ").expect("write");

    let manifest = drive.join(
        "Program Files/EA Games/Need for Speed(TM) Most Wanted/__Installer/installerdata.xml",
    );
    std::fs::create_dir_all(manifest.parent().expect("parent")).expect("mkdir");
    std::fs::write(
        &manifest,
        r#"<?xml version="1.0" encoding="UTF-8"?><DiPManifest><contentIDs><contentID>71628</contentID></contentIDs><gameTitles><gameTitle locale="en_US">Need for Speed(TM) Most Wanted</gameTitle></gameTitles></DiPManifest>"#,
    )
    .expect("write manifest");

    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    let adopted = store.clone();
    let prefix = dir.join("EA app");
    let b = cx.update(|cx| irori_ui::backend(cx));
    b.settings.update_app(|s| s.third_party_launchers = true);
    futures::executor::block_on(
        b.spawn(async move { adopted.adopt(LauncherKind::EaApp, prefix, Some(wine)).await }),
    )
    .expect("task runs")
    .expect("adopts versioned EA app");

    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-ea-close").is_some(),
        "versioned EA app should render installed actions instead of Setup"
    );
    assert!(
        vcx.debug_bounds("launcher-ea-more").is_some(),
        "versioned EA app should render overflow menu"
    );
    assert!(
        vcx.debug_bounds("launcher-ea-set-up").is_none(),
        "versioned EA app must not fall back to Setup button"
    );
}

/// The Rockstar card of a prefix adopted with a game and a signed-in
/// account offers Close and Remove from Irori; removing brings Set up back
/// and leaves the prefix on disk.
#[cfg(not(windows))]
#[gpui_kit::test]
fn rockstar_card_after_adopting_a_prefix(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_launchers::{LauncherKind, LaunchersStore};
    use irori_settings_schema::{AppSettings, WineInstallation};

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let drive = dir.join("Rockstar/drive_c");
    let program = drive.join(LauncherKind::Rockstar.exe_path());
    std::fs::create_dir_all(program.parent().expect("parent")).expect("mkdir");
    std::fs::write(&program, b"MZ").expect("write");
    let log = drive.join("users/me/Documents/Rockstar Games/Launcher/launcher.log");
    std::fs::create_dir_all(log.parent().expect("parent")).expect("mkdir");
    std::fs::write(
        &log,
        "[t] [DISPLAY] [Main ] [launcher] Presence Event - Signed In\n",
    )
    .expect("write");

    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    let adopted = store.clone();
    let prefix = dir.join("Rockstar");
    let b = cx.update(|cx| irori_ui::backend(cx));
    b.settings.update_app(|s| s.third_party_launchers = true);
    futures::executor::block_on(b.spawn(async move {
        adopted
            .adopt(LauncherKind::Rockstar, prefix, Some(wine))
            .await
    }))
    .expect("task runs")
    .expect("adopts the prefix");

    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("launcher-rockstar-signed-in").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-close").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-set-up").is_none());
    assert!(
        vcx.debug_bounds("launcher-ea-installed-only").is_some(),
        "the EA app's card says why owned games it hasn't installed aren't listed"
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-installed-only")
            .is_some(),
        "Battle.net's card says only installed games are listed"
    );
    assert!(
        vcx.debug_bounds("launcher-rockstar-installed-only")
            .is_some(),
        "Rockstar's card says only installed games are listed"
    );
    assert!(
        vcx.debug_bounds("launcher-ubisoft-installed-only")
            .is_none(),
        "Ubisoft Connect lists owned games from its local cache too"
    );
    vcx.simulate_resize(size(px(1400.), px(900.)));
    vcx.run_until_parked();
    if cfg!(target_os = "linux") {
        assert!(
            vcx.debug_bounds("launcher-xbox-card").is_none(),
            "Linux hosts Xbox Live inside the unified Xbox store card instead of a Windows-only launcher card"
        );
    } else {
        assert!(
            vcx.debug_bounds("launcher-xbox-windows-only").is_some(),
            "the Xbox app's card says it is Windows-only"
        );
        let card = vcx
            .debug_bounds("launcher-xbox-card")
            .expect("the Xbox card");
        let note = vcx
            .debug_bounds("launcher-xbox-windows-only")
            .expect("the note");
        assert!(
            note.left() >= card.left() && note.right() <= card.right(),
            "{note:?} stays within {card:?}"
        );
        assert!(
            note.size.width >= card.size.width * 0.8,
            "{note:?} fills {card:?}"
        );
        if std::env::var_os(irori_launchers::XBOX_CLIENT_ID_VAR).is_none() {
            let sign_in = vcx
                .debug_bounds("launcher-xbox-sign-in")
                .expect("the Xbox account's sign-in");
            assert!(sign_in.right() <= card.right());
        }
    }

    click(&mut vcx, "launcher-rockstar-remove");
    for _ in 0..50 {
        if vcx.debug_bounds("launcher-rockstar-set-up").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        vcx.run_until_parked();
    }
    assert!(vcx.debug_bounds("launcher-rockstar-set-up").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-close").is_none());
    assert!(program.is_file(), "the prefix stays on disk");
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn launcher_detail_shows_editable_prefix_with_browse_and_reset(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_launchers::LaunchersStore;
    use irori_settings_schema::AppSettings;

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let install_root = dir.join("Library");
    let expected_default = install_root.join("Prefixes").join("Battle.net");
    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        default_install_path: install_root.display().to_string(),
        default_wine_prefix_dir: String::new(),
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut section = crate::launchers::LaunchersSection::new(window, cx);
                section.set_focused(
                    Some(crate::launchers::LauncherFocus::Launcher(
                        irori_ui::store_ports::launchers::LauncherKind::BattleNet,
                    )),
                    cx,
                );
                section
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1400.), px(900.)));
    vcx.run_until_parked();

    // Pre-filled with default prefix (via wine_prefixes_root), 1-click Setup visible, Reset hidden.
    assert!(vcx.debug_bounds("launcher-battlenet-set-up").is_some());
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-input")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-browse")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_none(),
        "Reset stays hidden while the prefix matches the default"
    );
    let initial_value = vcx.update(|_, cx| {
        view.read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(initial_value, expected_default.display().to_string());

    // Edit prefix to a custom location -> Reset appears and stays inside card on narrow too.
    let custom_prefix = dir.join("custom-prefixes/BattleNet");
    vcx.update(|window, cx| {
        let input = view
            .read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .clone();
        input.update(cx, |state, cx| {
            state.set_value(custom_prefix.display().to_string(), window, cx);
        });
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_some(),
        "Reset appears once the user edits the prefix away from default"
    );

    // Narrow viewport check (960x600): controls stay within card bounds.
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.run_until_parked();
    let card_bounds = vcx
        .debug_bounds("launcher-prefix-card")
        .expect("prefix card");
    let browse_bounds = vcx
        .debug_bounds("launcher-battlenet-prefix-browse")
        .expect("browse button");
    let reset_bounds = vcx
        .debug_bounds("launcher-battlenet-prefix-reset")
        .expect("reset button");
    assert!(browse_bounds.right() <= card_bounds.right());
    assert!(reset_bounds.right() <= card_bounds.right());

    // 1-click Reset restores the default prefix and hides Reset again.
    click(&mut vcx, "launcher-battlenet-prefix-reset");
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_none(),
        "Reset disappears after restoring the default prefix"
    );
    let restored_value = vcx.update(|_, cx| {
        view.read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(restored_value, expected_default.display().to_string());
}

#[gpui_kit::test]
fn steam_sign_in_view_renders_both_tabs_and_validates_api_key(cx: &mut TestAppContext) {
    use crate::login::steam::{Mode, SteamSignInView, SteamSignedIn};
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;
    use irori_steam::SteamStore;

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("Steam"),
        &dir.join("data"),
        irori_steam_api::Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    cx.update(|cx| crate::install_steam_library_store(crate::test_ports::steam_port(store), cx));
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = emitted.clone();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let view = cx.new(|cx| SteamSignInView::new(window, cx));
            cx.subscribe(&view, move |_, event: &SteamSignedIn, _| {
                sink.lock().unwrap().push(event.0.clone());
            })
            .detach();
            view
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Default tab is Steam website, showing the full-width tab bar with
    // equal-width tabs and either the open button (when irori-sign-in is
    // present) or the API key fallback button.
    let bar = vcx
        .debug_bounds("steam-sign-in-mode")
        .expect("steam mode tab bar rendered");
    let web_tab = vcx
        .debug_bounds("steam-tab-web")
        .expect("steam web tab rendered");
    let api_tab = vcx
        .debug_bounds("steam-tab-api")
        .expect("steam api tab rendered");
    assert_eq!(web_tab.top(), api_tab.top());
    assert!((web_tab.size.width - api_tab.size.width).abs() < px(2.));
    assert!((web_tab.size.width + api_tab.size.width) > bar.size.width * 0.9);
    assert!(
        vcx.debug_bounds("steam-web-open").is_some()
            || vcx.debug_bounds("steam-web-use-api-key").is_some()
    );

    // Switch to the guided Steam Web API key tab.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_mode(Mode::ApiKey, window, cx));
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("steam-api-open-key-page").is_some());
    assert!(vcx.debug_bounds("steam-api-open-privacy-page").is_some());
    assert!(vcx.debug_bounds("steam-api-connect").is_some());

    // Invalid API key reports an inline error and does not emit.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_api_inputs_for_test("76561197960265729", "too-short", window, cx);
        });
    });
    vcx.run_until_parked();
    click(&mut vcx, "steam-api-connect");
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| view.read(cx).error().is_some()));
    assert!(emitted.lock().unwrap().is_empty());

    // Valid SteamID64 + 32-char hex API key emits the API key login payload.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_api_inputs_for_test(
                "76561197960265729",
                "0123456789ABCDEF0123456789ABCDEF",
                window,
                cx,
            );
        });
    });
    vcx.run_until_parked();
    click(&mut vcx, "steam-api-connect");
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| view.read(cx).error().is_none()));
    let sent = emitted.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("apiKey"));
    assert!(sent[0].contains("76561197960265729"));
}

#[gpui_kit::test]
fn steam_library_dialog_keeps_cancel_button_inside_footer(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        crate::steam_library::open_steam_library_dialog(window, cx);
    });
    vcx.run_until_parked();

    let footer = vcx
        .debug_bounds("steam-library-dialog-footer")
        .expect("dialog footer rendered");
    let cancel = vcx
        .debug_bounds("steam-library-dialog-cancel")
        .expect("dialog cancel button rendered");
    assert!(
        cancel.left() >= footer.left(),
        "cancel button must stay within dialog footer left edge"
    );
    assert!(
        cancel.right() <= footer.right(),
        "cancel button must stay within dialog footer right edge"
    );
}

#[gpui_kit::test]
fn accounts_page_exposes_disconnect_actions_and_steam_one_click_connect(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("disconnect-legendary").is_some());
    assert!(vcx.debug_bounds("accounts-disconnect-all").is_some());

    // Clicking Disconnect opens the confirmation dialog.
    click(&mut vcx, "disconnect-legendary");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking Disconnect asks for confirmation"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    vcx.run_until_parked();

    // Select Steam in the rail and verify Disconnect -> Connect toggle.
    click(&mut vcx, "account-steam");
    assert!(vcx.debug_bounds("disconnect-steam").is_some());

    // Turning steam_local off returns Steam to Available with 1-click Connect.
    vcx.update(|window, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("connect-steam").is_some());
    assert!(vcx.debug_bounds("disconnect-steam").is_none());

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn stores_page_offers_steam_connect_without_false_connected_badge(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_out(Runner::Steam)]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("store-connected-steam").is_none(),
        "disconnected Steam must not show a false Connected badge"
    );
    assert!(
        vcx.debug_bounds("connect-steam").is_some(),
        "Stores page offers 1-click Connect for disconnected Steam"
    );
    assert!(
        vcx.debug_bounds("store-open-steam").is_some(),
        "Stores page keeps storefront access on disconnected store tiles"
    );

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn steam_library_dialog_offers_installed_only_when_steam_local_is_off(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        // Skip the 250ms dialog SlideDown entrance animation so simulating a
        // click on a slow runner never misses the card mid-slide.
        cx.set_reduce_motion(true);
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx);
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let (handle, _) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(1200.), px(900.)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let empty = cx.new(|_| StubTabView);
            cx.new(|cx| gpui_kit::component::Root::new(empty, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    wait_for_settings_model(&mut vcx, "steam_local disabled", |a| !a.steam_local);
    vcx.update(crate::open_steam_library_dialog);
    vcx.run_until_parked();

    let footer = vcx
        .debug_bounds("steam-library-dialog-footer")
        .expect("dialog footer rendered");
    let cancel = vcx
        .debug_bounds("steam-library-dialog-cancel")
        .expect("cancel button rendered");
    let confirm = vcx
        .debug_bounds("steam-library-dialog-confirm")
        .expect("primary confirm button rendered");
    assert!(
        cancel.left() >= footer.left()
            && confirm.right() <= footer.right()
            && cancel.top() == confirm.top(),
        "footer has a single clean row of 2 buttons: footer={footer:?}, cancel={cancel:?}, confirm={confirm:?}"
    );
    assert!(
        vcx.debug_bounds("steam-library-sign-in").is_some(),
        "Sign in with account pill renders on the left of the dialog footer"
    );
    assert!(
        vcx.debug_bounds("steam-library-dialog-warning").is_some(),
        "remote debugging note renders when Full library is selected"
    );
    assert!(
        vcx.debug_bounds("steam-library-auto-sync").is_some(),
        "auto-sync switch renders inline inside Full library"
    );
    assert!(
        vcx.debug_bounds("steam-library-dialog-installed-only")
            .is_some(),
        "Installed games only option renders when steam_local is off"
    );

    // Selecting Installed games only hides the auto-sync switch and restart note.
    click(&mut vcx, "steam-library-dialog-installed-only");
    assert!(
        vcx.debug_bounds("steam-library-dialog-warning").is_none(),
        "remote debugging note hides when Installed games only is selected"
    );
    assert!(
        vcx.debug_bounds("steam-library-auto-sync").is_none(),
        "auto-sync switch hides when Installed games only is selected"
    );

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn stores_capsule_tabs_share_compact_header_row_with_actions(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Gog, "Edward")]);
    let _settings_guard = write_settings_lock();
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let tabs = vcx
        .debug_bounds("stores-tabs")
        .expect("capsule tabs bar renders");
    let actions = vcx
        .debug_bounds("stores-header-actions")
        .expect("connected Stores actions render");
    assert!(vcx.debug_bounds("stores-tab-stores").is_some());
    assert!(vcx.debug_bounds("stores-tab-deals").is_some());
    assert!(vcx.debug_bounds("stores-tab-news").is_some());
    assert!(vcx.debug_bounds("stores-tab-recomp").is_some());
    assert!(vcx.debug_bounds("accounts-summary").is_some());
    assert!(vcx.debug_bounds("accounts-sync-all").is_some());
    assert!(
        actions.left() >= tabs.right()
            && actions.top() < tabs.bottom()
            && tabs.top() < actions.bottom(),
        "capsule tabs and Stores actions share one compact header row: tabs={tabs:?}, actions={actions:?}"
    );

    click(&mut vcx, "stores-tab-news");
    assert!(vcx.debug_bounds("stores-tabs").is_some());
    assert!(
        vcx.debug_bounds("accounts-summary").is_none(),
        "Stores summary hides on News tab"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_none(),
        "Sync all hides on News tab"
    );

    click(&mut vcx, "stores-tab-stores");
    assert!(vcx.debug_bounds("accounts-summary").is_some());
    assert!(vcx.debug_bounds("accounts-sync-all").is_some());
}

#[gpui_kit::test]
fn stores_open_store_opens_default_browser_without_duplicate_button(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicUser"),
            TestStore::signed_in(Runner::Gog, "GogUser"),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let _settings_guard = write_settings_lock();
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "store-open-legendary");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.epicgames.com/"),
        "clicking Open store on Epic opens the default browser"
    );

    click(&mut vcx, "account-gog");
    click(&mut vcx, "store-open-gog");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://www.gog.com/"),
        "clicking Open store on GOG opens the default browser"
    );

    vcx.update(|_, cx| {
        let stores = crate::store_window_stores(cx);
        assert!(stores.contains(&Runner::Legendary));
        assert!(stores.contains(&Runner::Gog));
        assert!(stores.contains(&Runner::Steam));
        crate::open_store_in_browser(Runner::Steam, cx);
    });
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.steampowered.com/"),
        "palette open_store_in_browser opens Steam in the default browser"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn accounts_importer_detail_exposes_custom_folder_change_and_reset(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let custom_faugus = dir.path().join("disk2/faugus-launcher");
    std::fs::create_dir_all(&custom_faugus).expect("mkdir");
    std::fs::write(custom_faugus.join("games.json"), b"[]").expect("write");

    setup_with(cx, || vec![TestStore::signed_out(Runner::Legendary)]);
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.launcher_paths.faugus = custom_faugus.to_string_lossy().into_owned();
        });
    });

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Wait for background importer probe to settle on the Tokio blocking pool.
    for _ in 0..20 {
        if vcx.debug_bounds("importer-rail-faugus").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    click(&mut vcx, "importer-rail-faugus");
    assert!(
        vcx.debug_bounds("importer-detail-faugus").is_some(),
        "custom Faugus folder is detected and selectable in the detected importers rail"
    );
    assert!(vcx.debug_bounds("importer-folder-change-faugus").is_some());
    assert!(vcx.debug_bounds("importer-folder-reset-faugus").is_some());

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.launcher_paths = Default::default();
        });
    });
}

#[gpui_kit::test]
fn steam_detail_toggles_silent_launch_setting(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Steam, "gordon")]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_silent_launch = true);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-steam");
    assert!(
        vcx.debug_bounds("steam-silent-launch-switch").is_some(),
        "Stores > Steam renders the silent launch switch"
    );
    wait_for_settings_model(
        &mut vcx,
        "initial steam_silent_launch propagates to SettingsModel",
        |app| app.steam_silent_launch,
    );
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch));

    click(&mut vcx, "steam-silent-launch-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch disables steam_silent_launch",
        |app| !app.steam_silent_launch,
    );
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        !cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch),
        "clicking the switch disables steam_silent_launch"
    );

    click(&mut vcx, "steam-silent-launch-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch again re-enables steam_silent_launch",
        |app| app.steam_silent_launch,
    );
    assert!(
        cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch),
        "clicking the switch again re-enables steam_silent_launch"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn steam_detail_toggles_auto_close_window_setting_on_linux(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Steam, "gordon")]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_auto_close_window = false);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-steam");
    assert!(
        vcx.debug_bounds("steam-auto-close-window-switch").is_some(),
        "Stores > Steam renders the Linux auto-close window switch"
    );
    wait_for_settings_model(
        &mut vcx,
        "initial steam_auto_close_window propagates to SettingsModel",
        |app| !app.steam_auto_close_window,
    );

    click(&mut vcx, "steam-auto-close-window-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch enables steam_auto_close_window",
        |app| app.steam_auto_close_window,
    );
    assert!(cx.update(|cx| irori_ui::backend(cx).settings.app().steam_auto_close_window));

    click(&mut vcx, "steam-auto-close-window-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch again disables steam_auto_close_window",
        |app| !app.steam_auto_close_window,
    );
    assert!(!cx.update(|cx| irori_ui::backend(cx).settings.app().steam_auto_close_window));
}

#[gpui_kit::test]
fn steam_detail_toggles_steam_china_and_edits_collapsed_launch_flags(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Steam, "gordon")]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.steam_china = false;
            s.steam_client_args.clear();
        });
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-steam");
    let card_bounds = vcx
        .debug_bounds("store-install-folder-steam")
        .expect("Steam folder card renders");

    // 1-click Steam China toggle sits inside the Steam folder card and persists.
    let china_bounds = vcx
        .debug_bounds("steam-china-switch")
        .expect("Stores > Steam renders the Steam China switch");
    assert!(
        china_bounds.right() <= card_bounds.right() + px(1.),
        "Steam China switch fits inside Steam folder card"
    );
    click(&mut vcx, "steam-china-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling steam-china-switch enables steam_china",
        |app| app.steam_china,
    );
    click(&mut vcx, "steam-china-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling steam-china-switch again disables steam_china",
        |app| !app.steam_china,
    );

    // Freeform launch flags stay collapsed by default with no 0-count badge.
    assert!(
        vcx.debug_bounds("steam-client-args-input").is_none(),
        "Steam launch flags input starts collapsed"
    );
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_none(),
        "No count badge renders when launch flags are empty"
    );

    // Expanding the disclosure reveals the input inside the Steam folder card.
    click(&mut vcx, "steam-client-args-toggle");
    let input_bounds = vcx
        .debug_bounds("steam-client-args-input")
        .expect("Expanding disclosure reveals the Steam launch flags input");
    assert!(
        input_bounds.right() <= card_bounds.right() + px(1.),
        "Steam launch flags input fits inside Steam folder card"
    );

    // Typing flags and pressing Enter trims, persists, and shows the count badge.
    vcx.update(|window, cx| {
        let input = view.read(cx).steam_client_args_input().clone();
        input.update(cx, |state, cx| {
            state.set_value("  -nochatui  ", window, cx);
            cx.emit(gpui_kit::component::input::InputEvent::PressEnter {
                secondary: false,
                shift: false,
            });
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "PressEnter commits trimmed steam_client_args",
        |app| app.steam_client_args == "-nochatui",
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_some(),
        "Active flag count badge appears when launch flags are set"
    );
    assert_eq!(
        cx.update(|cx| {
            irori_ui::backend(cx)
                .settings
                .app()
                .steam_client_args
                .clone()
        }),
        "-nochatui"
    );

    // Clearing the field via the clear button path (`clean`) emits Change,
    // persists immediately without requiring blur, and hides the count badge.
    vcx.update(|window, cx| {
        let input = view.read(cx).steam_client_args_input().clone();
        input.update(cx, |state, cx| {
            state.clean(window, cx);
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "clearing steam_client_args persists immediately",
        |app| app.steam_client_args.is_empty(),
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_none(),
        "Active flag count badge hides when launch flags are cleared"
    );
    assert!(cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .app()
            .steam_client_args
            .is_empty()
    }));
}

#[gpui_kit::test]
fn stores_recomp_tab_is_lazy_and_hides_when_disabled_or_unhooked(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    setup(cx);
    let _settings_guard = write_settings_lock();

    let mounts = Arc::new(AtomicUsize::new(0));
    let mounts_hook = mounts.clone();
    cx.update(|cx| {
        use irori_ui::hooks::{CacheableTabHandle, Hooks};
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.recomps = true);
        irori_ui::hooks::install(
            Hooks {
                recomps_tab: Some(Arc::new(move |_, cx| {
                    mounts_hook.fetch_add(1, Ordering::SeqCst);
                    CacheableTabHandle {
                        view: cx.new(|_| StubTabView).into(),
                        clear_image_cache: Rc::new(|_, _| {}),
                        render_hub_actions: Rc::new(|_, _| Vec::new()),
                    }
                })),
                ..Hooks::default()
            },
            cx,
        );
    });

    let (window, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1100.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| crate::StoresView::new(window, cx)),
            )
        })
        .expect("stores window opens");
    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    assert!(
        vcx.debug_bounds("stores-tab-recomp").is_some(),
        "Recomp tab renders when setting and hook are both enabled"
    );
    assert_eq!(
        mounts.load(Ordering::SeqCst),
        0,
        "Recomp tab must stay lazy until first click"
    );

    click(&mut vcx, "stores-tab-recomp");
    assert_eq!(
        mounts.load(Ordering::SeqCst),
        1,
        "Clicking Recomp tab mounts it exactly once"
    );

    // Turning off `recomps` hides `stores-tab-recomp`.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.recomps = false);
    });
    wait_for_settings_model(
        &mut vcx,
        "recomps setting propagates to StoresView",
        |app| !app.recomps,
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("stores-tab-recomp").is_none(),
        "Disabling recomps hides the Recomp tab in StoresView"
    );

    // Re-enabling `recomps` without a registered `recomps_tab` hook keeps it hidden.
    vcx.update(|window, cx| {
        irori_ui::hooks::install(irori_ui::hooks::Hooks::default(), cx);
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.recomps = true);
        let _ = window.draw(cx);
    });
    wait_for_settings_model(&mut vcx, "recomps re-enabled in settings model", |app| {
        app.recomps
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("stores-tab-recomp").is_none(),
        "Missing recomps_tab hook must hide Recomp tab even when setting is enabled"
    );
}
