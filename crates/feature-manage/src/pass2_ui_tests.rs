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
    DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LaunchRequest, LoginFlow, MAIN_ACCOUNT, OpContext, Outcome, RemoveArgs, Runner,
    Store, StoreAccount, UpdateRequest, UserInfo, async_trait,
};
use irori_runtime::aurelia::{AureliaSource, LocatedAurelia};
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
impl Store for Pass2TestStore {
    fn runner(&self) -> Runner {
        self.runner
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

fn open_root_window<V: Render + 'static>(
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

fn draw(vcx: &mut VisualTestContext) {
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

    // Ensure RommStatusSnapshot default stays clean and restore romm opt-in setting.
    assert!(!RommStatusSnapshot::default().connected);
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| s.romm = false);
    });
}

// ============================================================================
// 2. Stores Hub: Deals (tabs, claim/link actions, compact comparison modal)
// ============================================================================
