//! Behavioral regression tests for Pass 2 high-churn surfaces in `irori-manage`.
//!
//! All tests run deterministically offline against `VisualTestContext` and
//! `Backend::start_for_tests` under temporary directories without network or `$HOME`.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px,
    size,
};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, RemoveArgs, Runner, Store, StoreAccount,
    UpdateRequest, UserInfo, async_trait,
};
use irori_runtime::aurelia::{AureliaSource, LocatedAurelia};
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
use irori_ui::store_ports::emulation::RommStatusSnapshot;
use irori_ui::store_ports::steam::AureliaSessionState;
use irori_ui::{backend, models};

use crate::AccountsView;
use crate::accounts::{PendingTls, RommDetailPanel, aurelia_ops};

struct Pass2TestStore {
    runner: Runner,
    accounts: Vec<StoreAccount>,
    user: Option<UserInfo>,
}

impl Pass2TestStore {
    fn steam_with_accounts() -> DynStore {
        Arc::new(Self {
            runner: Runner::Steam,
            accounts: vec![
                StoreAccount {
                    slot: MAIN_ACCOUNT.into(),
                    account_id: "76561198000000001".into(),
                    display_name: "DeckMain".into(),
                    signed_in: true,
                    games: 42,
                    ..Default::default()
                },
                StoreAccount {
                    slot: "alt".into(),
                    account_id: "76561198000000002".into(),
                    display_name: "DeckAlt".into(),
                    signed_in: true,
                    games: 9,
                    ..Default::default()
                },
            ],
            user: Some(UserInfo {
                account_id: "local".into(),
                display_name: "On disk".into(),
            }),
        })
    }

    fn gog_multi_account() -> DynStore {
        Arc::new(Self {
            runner: Runner::Gog,
            accounts: vec![
                StoreAccount {
                    slot: MAIN_ACCOUNT.into(),
                    account_id: "gog-1".into(),
                    display_name: "Alice".into(),
                    signed_in: true,
                    games: 18,
                    ..Default::default()
                },
                StoreAccount {
                    slot: "alt".into(),
                    account_id: "gog-2".into(),
                    display_name: "Bob".into(),
                    signed_in: true,
                    games: 4,
                    ..Default::default()
                },
            ],
            user: None,
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for Pass2TestStore {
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
        true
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

struct RootShell {
    child: Option<gpui_kit::AnyView>,
}

impl Render for RootShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full();
        if let Some(child) = &self.child {
            root = root.child(child.clone());
        }
        root
    }
}

pub(crate) fn open_root_window<V: Render + 'static>(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (VisualTestContext, Entity<V>) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let mut inner: Option<Entity<V>> = None;
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let child = cx.new(|cx| build(window, cx));
            inner = Some(child.clone());
            let shell = cx.new(|_| RootShell {
                child: Some(child.into()),
            });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("root window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    (vcx, inner.expect("child entity created"))
}

pub(crate) fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    draw(vcx);
}

fn press_escape(vcx: &mut VisualTestContext) {
    vcx.simulate_keystrokes("escape");
    draw(vcx);
}

fn wait_for_selector(vcx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..80 {
        if vcx.debug_bounds(selector).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }
    panic!("timed out waiting for selector `{selector}`");
}

pub(crate) fn assert_within_viewport(
    vcx: &mut VisualTestContext,
    selector: &'static str,
    max_w: f32,
    max_h: f32,
) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} must be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{selector} has empty bounds: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.)
            && bounds.origin.y >= px(-1.)
            && bounds.origin.x + bounds.size.width <= px(max_w + 1.)
            && bounds.origin.y + bounds.size.height <= px(max_h + 1.),
        "{selector} overflowed {max_w}x{max_h} viewport: {bounds:?}"
    );
}

#[gpui_kit::test]
fn pass2_accounts_steam_detail_and_aurelia_render_at_16_9_and_960x600(cx: &mut TestAppContext) {
    crate::ui_tests::setup_with(cx, || vec![Pass2TestStore::steam_with_accounts()]);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let tmp = tempfile::tempdir().expect("tempdir");
    let fake_bin = tmp.path().join("aurelia");
    std::fs::write(&fake_bin, b"stub").expect("write stub");

    cx.update(|cx| {
        backend(cx).settings.update_app(|s| {
            s.steam_sync_collections = false;
            s.steam_use_aurelia = false;
        });
        let ops = aurelia_ops(cx);
        ops.update(cx, |s, cx| {
            s.located = Some(LocatedAurelia {
                path: fake_bin.clone(),
                source: AureliaSource::Custom,
                on_host: false,
            });
            s.checked = true;
            s.risk_acknowledged = false;
            s.session = AureliaSessionState::LoggedOut;
            cx.notify();
        });
    });

    let (mut vcx, _view) = open_root_window(cx, 1920., 1080., AccountsView::new);

    // 16:9 viewport: Steam detail hero, accounts, install folder, collections, and Aurelia card render.
    assert!(vcx.debug_bounds("store-detail-steam").is_some());
    assert!(vcx.debug_bounds("account-steam-main").is_some());
    assert!(vcx.debug_bounds("account-steam-alt").is_some());
    assert!(vcx.debug_bounds("store-install-folder-steam").is_some());
    assert!(vcx.debug_bounds("steam-collections-card").is_some());
    assert!(vcx.debug_bounds("steam-aurelia-section").is_some());
    assert!(vcx.debug_bounds("steam-sync-playtime").is_some());
    assert!(vcx.debug_bounds("add-account").is_some());

    // Inspecting the optional integration must not opt in or accept the warning.
    assert_within_viewport(&mut vcx, "steam-aurelia-expand", 1920., 1080.);
    click(&mut vcx, "steam-aurelia-expand");
    assert!(vcx.debug_bounds("steam-aurelia-collapse").is_some());
    vcx.update(|_, cx| {
        assert!(!backend(cx).settings.app().steam_use_aurelia);
        assert!(!aurelia_ops(cx).read(cx).risk_acknowledged);
    });
    click(&mut vcx, "steam-aurelia-collapse");
    assert!(vcx.debug_bounds("steam-aurelia-expand").is_some());

    // Toggle Steam Collections auto-sync switch and verify persisted setting flips.
    let before_sync = vcx.update(|_, cx| models(cx).settings.read(cx).app.steam_sync_collections);
    assert!(!before_sync);
    click(&mut vcx, "steam-collections-auto-sync-switch");
    std::thread::sleep(std::time::Duration::from_millis(40));
    vcx.run_until_parked();
    let after_sync = vcx.update(|_, cx| backend(cx).settings.app().steam_sync_collections);
    assert!(
        after_sync,
        "clicking steam-collections-auto-sync-switch updates setting"
    );

    // Verify Aurelia card also renders cleanly in enabled + logged-in state.
    vcx.update(|_, cx| {
        backend(cx)
            .settings
            .update_app(|s| s.steam_use_aurelia = true);
        let ops = aurelia_ops(cx);
        ops.update(cx, |s, cx| {
            s.risk_acknowledged = true;
            s.session = AureliaSessionState::LoggedIn {
                account: Some("steam_user".into()),
                steam_id: Some(76561198000000001),
            };
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("steam-aurelia-section").is_some());

    // Resize to narrow 960x600 and confirm Steam hero + cards fit within viewport width.
    vcx.simulate_resize(size(px(960.), px(600.)));
    draw(&mut vcx);
    let hero = vcx
        .debug_bounds("store-detail-steam")
        .expect("steam hero stays visible at 960x600");
    assert!(
        hero.right() <= px(962.),
        "steam detail hero must not overflow 960px width: {hero:?}"
    );
    assert!(vcx.debug_bounds("account-steam-main").is_some());
    assert!(vcx.debug_bounds("steam-aurelia-section").is_some());

    // Restore settings mutated by this test.
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.steam_sync_collections = false;
            s.steam_use_aurelia = false;
        });
    });
}

#[gpui_kit::test]
fn pass2_accounts_detail_card_actions_at_16_9_and_960x600(cx: &mut TestAppContext) {
    crate::ui_tests::setup_with(cx, || vec![Pass2TestStore::gog_multi_account()]);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let (mut vcx, _view) = open_root_window(cx, 1920., 1080., AccountsView::new);

    assert!(vcx.debug_bounds("store-detail-gog").is_some());
    assert!(vcx.debug_bounds("account-gog-main").is_some());
    assert!(vcx.debug_bounds("account-gog-alt").is_some());
    assert!(vcx.debug_bounds("add-account").is_some());
    assert!(vcx.debug_bounds("disconnect-gog").is_some());

    // Clicking Disconnect opens the confirmation dialog; Escape dismisses it cleanly.
    click(&mut vcx, "disconnect-gog");
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Narrow 960x600 check: detail card and both account rows stay within width.
    vcx.simulate_resize(size(px(960.), px(600.)));
    draw(&mut vcx);
    let gog_hero = vcx
        .debug_bounds("store-detail-gog")
        .expect("gog detail card visible at 960x600");
    let main_row = vcx
        .debug_bounds("account-gog-main")
        .expect("main account row visible at 960x600");
    assert!(
        gog_hero.right() <= px(962.) && main_row.right() <= px(962.),
        "gog detail cards must fit 960px width: hero={gog_hero:?}, main={main_row:?}"
    );
}

#[gpui_kit::test]
fn pass2_accounts_romm_detail_connection_and_tls_alerts_at_16_9_and_960x600(
    cx: &mut TestAppContext,
) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    cx.update(|cx| {
        backend(cx).settings.update_app(|s| s.romm = true);
    });

    let (mut vcx, panel) = open_root_window(cx, 1920., 1080., RommDetailPanel::new);
    assert!(vcx.debug_bounds("romm-detail-panel").is_some());

    let connection = vcx.debug_bounds("romm-connection-card").unwrap();
    let folder = vcx.debug_bounds("romm-download-folder-card").unwrap();
    assert!(folder.left() >= connection.right());

    // Exercise Untrusted TLS confirmation alert box (tone_alert_box).
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.set_pending_tls_for_test(
                Some(PendingTls::Untrusted {
                    sha256: "AA:BB:CC:DD:EE:FF".into(),
                }),
                cx,
            );
            p.set_pending_insecure_for_test(true, cx);
            p.set_inline_error_for_test(Some("Connection refused".into()), cx);
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("romm-tls-confirm").is_some());
    assert!(vcx.debug_bounds("romm-insecure-confirm").is_some());

    // Switch to Changed TLS certificate alert variant and check narrow 960x600 layout.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.set_pending_tls_for_test(
                Some(PendingTls::Changed {
                    expected: "11:22:33".into(),
                    actual: "44:55:66".into(),
                }),
                cx,
            );
        });
    });
    vcx.simulate_resize(size(px(960.), px(600.)));
    draw(&mut vcx);
    let panel_bounds = vcx
        .debug_bounds("romm-detail-panel")
        .expect("romm panel visible at 960x600");
    let tls_bounds = vcx
        .debug_bounds("romm-tls-confirm")
        .expect("tls changed alert visible at 960x600");
    let insecure_bounds = vcx
        .debug_bounds("romm-insecure-confirm")
        .expect("insecure remote alert visible at 960x600");
    assert!(
        panel_bounds.right() <= px(962.)
            && tls_bounds.right() <= px(962.)
            && insecure_bounds.right() <= px(962.),
        "romm connection alerts must fit 960px width"
    );

    let connection = vcx.debug_bounds("romm-connection-card").unwrap();
    let folder = vcx.debug_bounds("romm-download-folder-card").unwrap();
    assert!(folder.left() >= connection.right());

    // This isolated panel has no rail. Reproduce the space left for it beside the rail.
    vcx.simulate_resize(size(px(640.), px(600.)));
    draw(&mut vcx);
    let connection = vcx.debug_bounds("romm-connection-card").unwrap();
    let folder = vcx.debug_bounds("romm-download-folder-card").unwrap();
    assert!(folder.top() >= connection.bottom());
    assert!(folder.right() <= px(641.) && connection.right() <= px(641.));
    // Ensure RommStatusSnapshot default stays clean and restore romm opt-in setting.
    assert!(!RommStatusSnapshot::default().connected);
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| s.romm = false);
    });
}

// ============================================================================
// 2. Stores Hub: Deals (tabs, claim/link actions, compact comparison modal)
// ============================================================================

#[gpui_kit::test]
fn pass2_accounts_preview_switches_store_and_handles_missing_art(cx: &mut TestAppContext) {
    crate::ui_tests::setup_with(cx, || {
        vec![
            Pass2TestStore::steam_with_accounts(),
            Pass2TestStore::gog_multi_account(),
        ]
    });
    let _settings_guard = crate::ui_tests::write_settings_lock();
    let (mut vcx, view) = open_root_window(cx, 1920., 1080., AccountsView::new);
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("banner.png");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([33, 99, 172, 255]))
        .save(&path)
        .expect("fixture");
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| this.select_store_runner(Runner::Steam, cx));
        models(cx).library.clone().update(cx, |lib, cx| {
            let mut snapshot = irori_services::LibrarySnapshot::default();
            for index in 0..21 {
                let game = Arc::new(GameInfo {
                    runner: Some(Runner::Steam),
                    app_name: index.to_string(),
                    title: if index == 1 {
                        "A very long game title with an even longer subtitle and a collector’s edition".into()
                    } else {
                        format!("Game {index}")
                    },
                    is_installed: true,
                    art_background: Some(path.to_string_lossy().into_owned()),
                    ..Default::default()
                });
                if index == 1 {
                    let record = Arc::make_mut(&mut lib.user)
                        .playtime
                        .entry(game.id().key())
                        .or_default();
                    record.last_played = Some("2024-04-05T12:00:00Z".into());
                    record.total_minutes = 125;
                }
                snapshot.games.push(game);
            }
            snapshot.other_copies.push(Arc::new(GameInfo {
                runner: Some(Runner::Gog),
                app_name: "1".into(),
                title: "XIII".into(),
                is_installed: true,
                ..Default::default()
            }));
            lib.snapshot = Arc::new(snapshot);
            cx.notify();
        });
    });
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "store-recent-art");
    assert_within_viewport(&mut vcx, "store-recent-session", 1920., 1080.);
    let steam_height = vcx.debug_bounds("store-detail-steam").unwrap().size.height;
    let long_title = vcx.debug_bounds("store-recent-session").unwrap();
    assert!(long_title.size.height <= px(85.), "{long_title:?}");
    assert_within_viewport(&mut vcx, "store-installed-cover", 1920., 1080.);
    click(&mut vcx, "stores-covers-next");
    assert!(vcx.debug_bounds("stores-covers-prev").is_some());
    vcx.update(|_, cx| view.update(cx, |this, cx| this.select_store_runner(Runner::Gog, cx)));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("store-brand-art").is_some());
    assert!(vcx.debug_bounds("store-recent-session").is_none());
    let no_history = vcx.debug_bounds("store-detail-gog").unwrap().size.height;
    assert!(vcx.debug_bounds("stores-covers-next").is_none());
    assert!(vcx.debug_bounds("store-installed-cover").is_some());
    vcx.update(|_, cx| {
        models(cx).library.clone().update(cx, |lib, cx| {
            Arc::make_mut(&mut lib.user)
                .playtime
                .entry(GameId::new(Runner::Gog, "1").key())
                .or_default()
                .last_played = Some("2025-06-07T10:30:00Z".into());
            cx.notify();
        });
    });
    // A four-letter title used to squeeze the date into a column and stretch the hero.
    draw(&mut vcx);
    let short_title = vcx.debug_bounds("store-recent-session").unwrap();
    assert!(short_title.size.width >= px(200.), "{short_title:?}");
    assert_eq!(short_title.size, long_title.size);
    let gog_height = vcx.debug_bounds("store-detail-gog").unwrap().size.height;
    assert_eq!(gog_height, steam_height);
    assert_eq!(gog_height, no_history);

    vcx.simulate_resize(size(px(960.), px(600.)));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("store-brand-art").is_some());
    assert_within_viewport(&mut vcx, "store-recent-session", 960., 600.);
    let narrow = vcx.debug_bounds("store-recent-session").unwrap();
    assert_eq!(narrow.size, short_title.size);
}

struct OfflineEpic;

#[async_trait]
impl irori_ui::store_ports::epic::EpicToolsPort for OfflineEpic {
    async fn eos_overlay_status(&self) -> irori_ui::store_ports::epic::EosOverlayStatus {
        Default::default()
    }
    async fn eos_overlay_refresh_info(&self) -> Result<()> {
        Ok(())
    }
    async fn eos_overlay_latest_version(&self) -> Result<Option<String>> {
        Ok(None)
    }
    async fn eos_overlay_is_enabled(&self, _: &Path) -> Result<bool> {
        Ok(false)
    }
    async fn eos_overlay_install(&self, _: OpContext) -> Result<Outcome> {
        bail!("offline")
    }
    async fn eos_overlay_update(&self, _: OpContext) -> Result<Outcome> {
        bail!("offline")
    }
    async fn eos_overlay_enable(&self, _: &Path) -> Result<()> {
        bail!("offline")
    }
    async fn eos_overlay_disable(&self, _: &Path) -> Result<()> {
        bail!("offline")
    }
    async fn eos_overlay_remove(&self) -> Result<()> {
        bail!("offline")
    }
    async fn egl_sync(&self, _: Option<&Path>) -> Result<String> {
        bail!("offline")
    }
}

#[gpui_kit::test]
fn pass2_accounts_other_store_libraries_and_settings(cx: &mut TestAppContext) {
    use crate::accounts::ACCOUNT_STORES;
    use irori_ui_dialogs::store_cards::set_store_enabled;
    crate::ui_tests::setup_with(cx, || {
        ACCOUNT_STORES
            .into_iter()
            .filter(|r| *r != Runner::Steam)
            .map(|runner| {
                Arc::new(Pass2TestStore {
                    runner: runner.clone(),
                    accounts: vec![StoreAccount {
                        slot: MAIN_ACCOUNT.into(),
                        account_id: runner.id().into(),
                        display_name: "Player".into(),
                        signed_in: true,
                        games: 2,
                        ..Default::default()
                    }],
                    user: None,
                }) as DynStore
            })
            .collect()
    });
    let _guard = crate::ui_tests::write_settings_lock();
    let before = cx.update(|cx| {
        let settings = &backend(cx).settings;
        let old = settings.app();
        settings.update_app(|s| {
            for r in ACCOUNT_STORES {
                set_store_enabled(s, &r, true);
            }
        });
        crate::accounts::epic_tools::install_epic_store(Some(Arc::new(OfflineEpic)), cx);
        old
    });
    let (mut vcx, view) = open_root_window(cx, 1920., 1080., AccountsView::new);
    vcx.update(|_, cx| {
        models(cx).library.clone().update(cx, |lib, cx| {
            let mut snapshot = irori_services::LibrarySnapshot::default();
            for runner in ACCOUNT_STORES {
                for index in 0..2 {
                    snapshot.games.push(Arc::new(GameInfo {
                        runner: Some(runner.clone()),
                        title: format!("Game {index}"),
                        app_name: index.to_string(),
                        is_installed: runner != Runner::Gog && index == 0,
                        ..Default::default()
                    }));
                }
            }
            lib.snapshot = Arc::new(snapshot);
            cx.notify();
        })
    });
    for (w, h) in [(1920., 1080.), (960., 600.)] {
        vcx.simulate_resize(size(px(w), px(h)));
        macro_rules! store {
            ($runner:ident, $id:literal) => {
                (
                    Runner::$runner,
                    concat!("store-detail-", $id),
                    concat!("accounts-card-", $id),
                    concat!("store-install-folder-", $id),
                )
            };
        }
        let stores = [
            store!(Legendary, "legendary"),
            store!(Gog, "gog"),
            store!(Nile, "nile"),
            store!(Zoom, "zoom"),
            store!(Itch, "itch"),
            store!(GameJolt, "gamejolt"),
            store!(Xbox, "xbox"),
            store!(Psn, "psn"),
            store!(BattleNet, "battlenet"),
        ];
        assert_eq!(stores.len() + 1, ACCOUNT_STORES.len());
        for (runner, hero, account_panel, folder_panel) in stores {
            vcx.update(|_, cx| {
                view.update(cx, |this, cx| this.select_store_runner(runner.clone(), cx))
            });
            draw(&mut vcx);
            assert_within_viewport(&mut vcx, hero, w, h);
            let accounts = vcx
                .debug_bounds(account_panel)
                .unwrap_or_else(|| panic!("{runner:?}"));
            let folder = vcx.debug_bounds(folder_panel);
            assert_eq!(folder.is_some(), !runner.is_read_only());
            if let Some(folder) = folder {
                assert!(folder.right() <= px(w + 1.), "{runner:?} {folder:?}");
                if w > 1500. {
                    assert!(
                        folder.left() >= accounts.right(),
                        "{runner:?} {folder:?} {accounts:?}"
                    );
                } else {
                    assert!(
                        folder.top() >= accounts.bottom(),
                        "{runner:?} {folder:?} {accounts:?}"
                    );
                }
            }
            assert!(vcx.debug_bounds("store-brand-art").is_some());
            assert!(vcx.debug_bounds("store-recent-session").is_none());
            if matches!(runner, Runner::Gog | Runner::Psn) {
                assert!(
                    vcx.debug_bounds("store-library-cover").is_some(),
                    "{runner:?}"
                );
                assert!(vcx.debug_bounds("store-shelf-installed").is_none());
            } else {
                assert!(
                    vcx.debug_bounds("store-installed-cover").is_some(),
                    "{runner:?}"
                );
            }
            if runner == Runner::Nile && w > 1500. {
                click(&mut vcx, "store-shelf-library");
                assert!(vcx.debug_bounds("store-library-cover").is_some());
                click(&mut vcx, "store-shelf-installed");
                assert!(vcx.debug_bounds("store-installed-cover").is_some());
            }
            let extras: &[&'static str] = match runner {
                Runner::Gog => &["store-gog-settings"],
                Runner::Legendary => &["store-epic-egl-sync", "store-epic-eos-overlay"],
                Runner::GameJolt => &["store-gamejolt-settings"],
                Runner::BattleNet => &["store-battlenet-settings"],
                #[cfg(target_os = "linux")]
                Runner::Xbox => &["accounts-xbox-market"],
                _ => &[],
            };
            for &extra in extras {
                let bounds = vcx.debug_bounds(extra).unwrap_or_else(|| panic!("{extra}"));
                assert!(
                    bounds.right() <= px(w + 1.) && bounds.size.height > px(0.),
                    "{extra} {bounds:?}"
                );
            }
        }
    }
    vcx.update(|_, cx| backend(cx).settings.update_app(|s| *s = (*before).clone()));
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn pass2_accounts_pc_launchers_keep_setup_and_wine_controls(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_launchers::LaunchersStore;
    use irori_settings_schema::AppSettings;
    use irori_ui::store_ports::launchers::LauncherKind;
    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(AppSettings {
        third_party_launchers: true,
        default_install_path: dir.path().join("library").display().to_string(),
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || settings.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (mut vcx, view) = open_root_window(cx, 1920., 1080., |window, cx| {
        let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
        AccountsView::new_embedded(launchers, window, cx)
    });
    // Uninstalled Battle.net launcher is hidden from "Other launchers" until selected or installed.
    assert!(
        vcx.debug_bounds("wine-launcher-rail-battlenet").is_none(),
        "uninstalled Battle.net launcher stays hidden in rail by default"
    );
    assert!(
        vcx.debug_bounds("wine-launcher-rail-ea").is_some(),
        "EA app stays visible in Other launchers rail"
    );
    for (w, h) in [(1920., 1080.), (960., 600.)] {
        vcx.simulate_resize(size(px(w), px(h)));
        for (kind, hero, setup) in [
            (
                LauncherKind::BattleNet,
                "launcher-detail-battlenet",
                "launcher-battlenet-set-up",
            ),
            (
                LauncherKind::EaApp,
                "launcher-detail-ea",
                "launcher-ea-set-up",
            ),
            (
                LauncherKind::Ubisoft,
                "launcher-detail-ubisoft",
                "launcher-ubisoft-set-up",
            ),
            (
                LauncherKind::Rockstar,
                "launcher-detail-rockstar",
                "launcher-rockstar-set-up",
            ),
            (
                LauncherKind::TapTap,
                "launcher-detail-taptap",
                "launcher-taptap-set-up",
            ),
        ] {
            vcx.update(|_, cx| view.update(cx, |this, cx| this.select_wine_launcher(kind, cx)));
            draw(&mut vcx);
            for id in [
                hero,
                setup,
                "launcher-prefix-card",
                "launcher-wine-default-card",
            ] {
                assert_within_viewport(&mut vcx, id, w, h);
            }
            assert!(vcx.debug_bounds("store-brand-art").is_some());
            let prefix = vcx.debug_bounds("launcher-prefix-card").unwrap();
            let wine = vcx.debug_bounds("launcher-wine-default-card").unwrap();
            if w > 1500. {
                assert!(wine.left() >= prefix.right());
            } else {
                assert!(wine.top() >= prefix.bottom());
            }
        }
    }
}

#[gpui_kit::test]
fn stores_buttons_account_menu_and_bulk_confirmation_cancel(cx: &mut TestAppContext) {
    crate::ui_tests::setup_with(cx, || vec![Pass2TestStore::gog_multi_account()]);
    let (mut vcx, _view) = open_root_window(cx, 960., 600., AccountsView::new);
    for selector in [
        "acc-more-gog-main",
        "acc-refresh-gog-main",
        "acc-more-gog-alt",
        "accounts-disconnect-all",
    ] {
        assert_within_viewport(&mut vcx, selector, 960., 600.);
    }
    let before = vcx.update(|window, cx| window.focused(cx));
    click(&mut vcx, "acc-more-gog-main");
    let menu = vcx.update(|window, cx| window.focused(cx));
    assert!(menu.is_some() && menu != before);
    // The existing account can start a new web sign-in without logging out.
    vcx.simulate_keystrokes("down enter");
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    click(&mut vcx, "acc-more-gog-main");
    vcx.simulate_keystrokes("down down enter");
    draw(&mut vcx);
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "account logout requires confirmation"
    );
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    click(&mut vcx, "accounts-disconnect-all");
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(vcx.debug_bounds("account-gog-main").is_some());
    assert!(vcx.debug_bounds("account-gog-alt").is_some());
}

#[gpui_kit::test]
fn stores_buttons_collection_pickers_respect_selection_and_cancel(cx: &mut TestAppContext) {
    use crate::steam_collections_popover::{render_import_popover, render_remove_popover};
    use crate::steam_library::steam_library_ops;
    use irori_ui::store_ports::steam::{SteamCollectionPreview, SteamCollectionsInfo};
    struct Pickers(SteamCollectionsInfo);
    impl Render for Pickers {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            gpui_kit::component::h_flex()
                .gap_2()
                .p_4()
                .child(render_import_popover(&self.0, false, cx))
                .children(render_remove_popover(cx))
        }
    }

    crate::ui_tests::setup(cx);
    let ops = cx.update(steam_library_ops);
    cx.update(|cx| {
        ops.update(cx, |o, _| {
            o.sync_snapshot_loaded = true;
            o.sync_snapshot.imported_favourites = 1;
            o.sync_snapshot.imported_collections = vec![("Collection".into(), 3)];
        })
    });
    let (mut vcx, _) = open_root_window(cx, 960., 600., |_, _| {
        Pickers(SteamCollectionsInfo {
            known: true,
            steam_found: true,
            favourites: 1,
            collections: 1,
            collection_items: vec![SteamCollectionPreview {
                name: "Collection".into(),
                game_count: 3,
            }],
            ..Default::default()
        })
    });
    for (trigger, all, none, confirm, importing) in [
        (
            "steam-collections-import",
            "steam-col-pick-all",
            "steam-col-pick-none",
            "steam-col-import-confirm",
            true,
        ),
        (
            "steam-collections-remove",
            "steam-col-rm-all",
            "steam-col-rm-none",
            "steam-col-remove-confirm",
            false,
        ),
    ] {
        click(&mut vcx, trigger);
        for selector in [all, none, confirm] {
            assert_within_viewport(&mut vcx, selector, 960., 600.);
        }
        click(&mut vcx, none);
        vcx.update(|_, cx| {
            let o = ops.read(cx);
            if importing {
                assert!(!o.import_favs && o.import_cols.is_empty());
            } else {
                assert!(!o.remove_favs && o.remove_cols.is_empty());
            }
        });
        click(&mut vcx, all);
        vcx.update(|_, cx| {
            let o = ops.read(cx);
            if importing {
                assert!(o.import_favs && o.import_cols.contains("Collection"));
            } else {
                assert!(!o.remove_favs && o.remove_cols.contains("Collection"));
            }
        });
        press_escape(&mut vcx);
        assert!(vcx.debug_bounds(confirm).is_none());
    }
}

#[gpui_kit::test]
fn pass2_steam_shelf_switches_to_library_and_hero_clips_backdrop_corners(cx: &mut TestAppContext) {
    crate::ui_tests::setup_with(cx, || vec![Pass2TestStore::steam_with_accounts()]);
    let _settings_guard = crate::ui_tests::write_settings_lock();
    let (mut vcx, view) = open_root_window(cx, 1920., 1080., AccountsView::new);
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("hero.png");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([24, 88, 160, 255]))
        .save(&path)
        .expect("hero fixture");
    let art_path = path.to_string_lossy().into_owned();
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| this.select_store_runner(Runner::Steam, cx));
        models(cx).library.clone().update(cx, |lib, cx| {
            let mut snapshot = irori_services::LibrarySnapshot::default();
            for index in 0..4 {
                let game = Arc::new(GameInfo {
                    runner: Some(Runner::Steam),
                    app_name: index.to_string(),
                    title: format!("Steam Game {index}"),
                    is_installed: index < 2,
                    art_background: Some(art_path.clone()),
                    ..Default::default()
                });
                if index == 0 {
                    let record = Arc::make_mut(&mut lib.user)
                        .playtime
                        .entry(game.id().key())
                        .or_default();
                    record.last_played = Some("2026-01-04T12:00:00Z".into());
                    record.total_minutes = 90;
                }
                snapshot.games.push(game);
            }
            lib.snapshot = Arc::new(snapshot);
            cx.notify();
        });
    });
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "store-recent-art");

    // Steam with both installed and uninstalled games offers the same Installed / Library
    // shelf switcher as the other stores.
    assert!(vcx.debug_bounds("store-shelf-installed").is_some());
    assert!(vcx.debug_bounds("store-shelf-library").is_some());
    assert!(vcx.debug_bounds("store-installed-cover").is_some());
    assert!(vcx.debug_bounds("store-library-cover").is_none());

    click(&mut vcx, "store-shelf-library");
    assert!(vcx.debug_bounds("store-library-cover").is_some());
    assert!(vcx.debug_bounds("store-installed-cover").is_none());

    click(&mut vcx, "store-shelf-installed");
    assert!(vcx.debug_bounds("store-installed-cover").is_some());
    assert!(vcx.debug_bounds("store-library-cover").is_none());

    // Hero backdrop image and scrims must match the inner hero frame and carry rounded corners
    // so no sharp rectangular corners poke past the rounded border at top or bottom.
    let hero_bounds = vcx
        .debug_bounds("store-detail-steam")
        .expect("steam hero bounds");
    let art_bounds = vcx
        .debug_bounds("store-recent-art")
        .expect("steam hero art bounds");
    let img_bounds = vcx
        .debug_bounds("store-recent-art-img")
        .expect("steam hero art image bounds");
    assert_eq!(
        img_bounds, art_bounds,
        "hero backdrop image must match the backdrop frame rather than overflowing by aspect ratio"
    );
    vcx.update(|window, cx| {
        use gpui_kit::component::ActiveTheme as _;
        let scale = window.scale_factor();
        let expected_inset = (art_bounds.origin.x - hero_bounds.origin.x).max(px(0.));
        let expected_radius = (cx.theme().radius_lg - expected_inset).max(px(0.));
        let scaled_art = art_bounds.scale(scale);
        let scrim_quads: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|q| q.bounds == scaled_art && q.border_widths.top.0 == 0.)
            .collect();
        assert!(
            scrim_quads.len() >= 2,
            "expected two hero backdrop scrim quads matching art bounds {scaled_art:?} (hero={hero_bounds:?}, art={art_bounds:?}), found {}",
            scrim_quads.len()
        );
        let min_radius = (expected_radius - px(0.5)).max(px(0.)).scale(scale);
        for q in &scrim_quads {
            assert!(
                q.corner_radii.top_left >= min_radius
                    && q.corner_radii.top_right >= min_radius
                    && q.corner_radii.bottom_left >= min_radius
                    && q.corner_radii.bottom_right >= min_radius,
                "hero backdrop scrim quad must be rounded (expected >= {min_radius:?}, got {:?})",
                q.corner_radii
            );
        }
    });

    // When Steam has only uninstalled library games, show Library covers directly without a switcher.
    vcx.update(|_, cx| {
        models(cx).library.clone().update(cx, |lib, cx| {
            let mut snapshot = irori_services::LibrarySnapshot::default();
            snapshot.games.push(Arc::new(GameInfo {
                runner: Some(Runner::Steam),
                app_name: "99".into(),
                title: "Backlog Steam Game".into(),
                is_installed: false,
                ..Default::default()
            }));
            lib.snapshot = Arc::new(snapshot);
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("store-library-cover").is_some());
    assert!(vcx.debug_bounds("store-shelf-installed").is_none());
}
