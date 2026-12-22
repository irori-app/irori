//! Behavioral regression tests for Pass 2 high-churn surfaces in `irori-manage`.
//!
//! All tests run deterministically offline against `VisualTestContext` and
//! `Backend::start_for_tests` under temporary directories without network or `$HOME`.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Keystroke, Modifiers,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{
    AppSettings, DynStore, EventBus, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, MAIN_ACCOUNT, OpContext,
    Outcome, RemoveArgs, Runner, Store, StoreAccount, UpdateRequest, UserInfo, async_trait,
};
use irori_extras::discounts::{
    CatalogPrice, CatalogProduct, DealBundle, DealStore, FreeGame, FreeStore, Money,
};
use irori_recomp::{Layout, RecompStore};
use irori_runtime::aurelia::{AureliaSource, LocatedAurelia};
use irori_services::{
    ArticleContent, FeedArticle, GameNewsEntry, ModStoreAction, ModStoreCard, ModStoreSearchPage,
    ModsView, NewsKind, ReleasesSnapshot, SteamNewsItem, StoreModEntry, StoreModProviderKind,
    StoreModSource, StoreNexusUser, StoreReleaseItem,
};
use irori_ui::store_ports::emulation::RommStatusSnapshot;
use irori_ui::store_ports::steam::AureliaSessionState;
use irori_ui::{backend, models};

use crate::accounts::{PendingTls, RommDetailPanel, aurelia_ops};
use crate::deals::{DealsSection, seed_deals_cache_with_bundles_for_test};
use crate::emulators::{open_bios_dialog, open_platform_dialog};
use crate::mod_store::{
    CatalogViewMode, HERO_LEFT_SCRIM_STOP, HERO_RIGHT_SCRIM_STOP, ModStoreSection,
};
use crate::news::{NewsSection, NewsSubTab};
use crate::onboarding::{DriveChoice, OnboardingStep};
use crate::recomps::{DisplayGroup, open_detail_dialog, open_recomp_folders_dialog};
use crate::wine::{WineConfirmSpec, open_wine_confirm_dialog};
use crate::{
    AccountsView, OnboardingEvent, OnboardingView, StoresView, install_recomp_store,
    open_emulation_setup,
};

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

fn open_dialog_host(cx: &mut TestAppContext, w: f32, h: f32) -> VisualTestContext {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let shell = cx.new(|_| RootShell { child: None });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("dialog host window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    vcx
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

fn assert_within_viewport(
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
        bounds.right() <= px(max_w + 2.0),
        "{selector} overflows right edge ({max_w}): {bounds:?}"
    );
    assert!(
        bounds.bottom() <= px(max_h + 2.0),
        "{selector} overflows bottom edge ({max_h}): {bounds:?}"
    );
}

fn seed_recomp_store() -> (tempfile::TempDir, Arc<RecompStore>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("recomp-pass2");
    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some("http://127.0.0.1:9/pc-catalog.json".into()),
        github_api_base: Some("http://127.0.0.1:9".into()),
    };
    std::fs::create_dir_all(&layout.cache).expect("cache dir");
    let sample = serde_json::json!({
        "catalogVersion": 1,
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "ps2", "name": "PlayStation 2"},
            {"id": "pc", "name": "PC"}
        ],
        "titles": [{
            "id": "oot",
            "name": "Ocarina of Time",
            "origin": "n64",
            "pick": "pc:shipwright",
            "why": "Full feature set and mod support",
            "pc": ["shipwright", "oot-recomp"]
        }],
        "apps": [
            {
                "id": "shipwright",
                "name": "Ship of Harkinian",
                "title": "oot",
                "origin": "n64",
                "repo": "HarbourMasters/Shipwright",
                "stars": 4200,
                "downloads": 2600000,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Ocarina of Time ROM (.z64)",
                "tags": ["Widescreen", "High FPS"],
                "features": ["Save states", "Custom asset mods"],
                "about": {"rating": 92, "genres": ["Adventure"], "released": "1998"}
            },
            {
                "id": "oot-recomp",
                "name": "OoT Recompiled",
                "title": "oot",
                "origin": "n64",
                "repo": "example/oot-recomp",
                "stars": 900,
                "systems": ["linux", "windows"]
            },
            {
                "id": "jak-pc",
                "name": "OpenGOAL: Jak and Daxter",
                "origin": "ps2",
                "repo": "open-goal/jak-project",
                "stars": 5100,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Jak and Daxter PS2 ISO"
            },
            {
                "id": "openra",
                "name": "OpenRA",
                "origin": "pc",
                "repo": "OpenRA/OpenRA",
                "stars": 15000,
                "systems": ["linux", "windows", "macos"]
            }
        ]
    });
    std::fs::write(layout.catalog_file(), serde_json::to_vec(&sample).unwrap())
        .expect("write catalog");

    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout);
    let rt = tokio::runtime::Runtime::new().expect("rt");
    rt.block_on(store.init()).expect("disk-only init");
    (tmp, store)
}

// ============================================================================
// 1. Stores Hub: Accounts (Steam, Aurelia, multi-account detail, RomM)
// ============================================================================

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

#[gpui_kit::test]
fn pass2_deals_tabs_claim_links_and_compact_comparison_modal(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let free_game = FreeGame {
        id: "epic-free-1".into(),
        title: "Control Ultimate Edition".into(),
        store: FreeStore::Epic,
        claim_url: "https://store.epicgames.com/en-US/p/control".into(),
        image_url: None,
        original_price: Some("$39.99".into()),
        ends_at: None,
        steam_app_id: None,
        upcoming: false,
        from_gamerpower: false,
    };
    let deal = CatalogProduct {
        id: "steam-hades2".into(),
        title: "Hades II".into(),
        store: DealStore::Steam,
        store_name: Some("Steam".into()),
        store_link: "https://store.steampowered.com/app/1145350/Hades_II/".into(),
        steam_app_id: Some("1145350".into()),
        steam_review_pct: Some(96),
        is_historical_low: true,
        price: CatalogPrice {
            base: "$29.99".into(),
            r#final: "$19.99".into(),
            discount: "-33%".into(),
            base_money: Some(Money {
                amount: "29.99".into(),
                currency: "USD".into(),
            }),
            final_money: Some(Money {
                amount: "19.99".into(),
                currency: "USD".into(),
            }),
        },
        ..Default::default()
    };
    let bundle = DealBundle {
        id: "humble-indie-1".into(),
        title: "Indie Gems Bundle".into(),
        store: "Humble Bundle".into(),
        url: "https://www.humblebundle.com/games/indie-gems".into(),
        min_price_cents: Some(1200),
        currency: "USD".into(),
        games: vec![
            "Celeste".into(),
            "Hollow Knight".into(),
            "Hades".into(),
            "Dead Cells".into(),
            "Balatro".into(),
        ],
        total_games: 5,
        ends_at: None,
    };

    cx.update(|cx| {
        backend(cx)
            .settings
            .update_app(|s| s.deals_hidden_stores.clear());
        seed_deals_cache_with_bundles_for_test(
            vec![free_game],
            vec![deal.clone()],
            vec![bundle],
            cx,
        );
    });

    // Narrow 960x600 (< SIDE_PANEL_MIN_PX = 1040px) triggers compact comparison modal.
    let (mut vcx, _view) = open_root_window(cx, 960., 600., DealsSection::new);

    assert!(vcx.debug_bounds("deals-tab-sales").is_some());
    assert!(vcx.debug_bounds("deals-tab-free").is_some());
    assert!(vcx.debug_bounds("deals-tab-bundles").is_some());
    assert!(vcx.debug_bounds("deal-grid-art-steam-hades2").is_some());

    // Switch to Free tab and click claim button -> verifies opened URL.
    click(&mut vcx, "deals-tab-free");
    assert!(vcx.debug_bounds("free-claim-epic-free-1").is_some());
    click(&mut vcx, "free-claim-epic-free-1");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.epicgames.com/en-US/p/control")
    );

    // Switch to Bundles tab -> renders bundle card cleanly.
    click(&mut vcx, "deals-tab-bundles");
    assert!(vcx.debug_bounds("free-claim-epic-free-1").is_none());

    // Switch back to Deals (Sales) tab and open compact comparison modal via card click.
    click(&mut vcx, "deals-tab-sales");
    assert!(vcx.debug_bounds("deal-grid-art-steam-hades2").is_some());
    click(&mut vcx, "deal-grid-art-steam-hades2");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking a deal card at 960x600 opens compact comparison modal"
    );
    assert_within_viewport(&mut vcx, "deals-compact-close", 960., 600.);

    // Click best-offer Buy link inside compact comparison modal.
    let buy_bounds = vcx
        .debug_bounds("deals-buy-best")
        .expect("deals-buy-best renders inside compact comparison modal");
    let close_bounds = vcx
        .debug_bounds("deals-compact-close")
        .expect("deals-compact-close renders in modal footer");
    assert!(
        buy_bounds.size.width > px(0.) && buy_bounds.size.height > px(0.),
        "deals-buy-best has non-empty bounds: buy={buy_bounds:?}, close={close_bounds:?}"
    );
    click(&mut vcx, "deals-buy-best");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.steampowered.com/app/1145350/Hades_II/"),
        "clicking deals-buy-best opens best offer URL (buy={buy_bounds:?}, close={close_bounds:?})"
    );

    // Close modal via close_modal_button ("deals-compact-close").
    click(&mut vcx, "deals-compact-close");
    assert!(
        !vcx.update(|window, cx| window.has_active_dialog(cx)),
        "compact comparison modal closes on close button click"
    );
}

// ============================================================================
// 3. Stores Hub: News (tabs, reader + sidebar, sources_dialog)
// ============================================================================

#[gpui_kit::test]
fn pass2_news_tabs_reader_sidebar_and_sources_dialog(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let (mut vcx, news) = open_root_window(cx, 1280., 800., NewsSection::new_offline_for_test);

    // Seed My Games entry with multiple headings so reader + TOC + About sidebar render.
    let my_game_entry = GameNewsEntry {
        game_id: GameId::new(Runner::Steam, "1145350"),
        title: "Hades II".into(),
        store: Runner::Steam,
        via_steam: false,
        app_id: 1145350,
        is_installed: true,
        item: SteamNewsItem {
            gid: "patch-120".into(),
            title: "Major Update 1.2 Notes".into(),
            url: "https://store.steampowered.com/news/app/1145350/view/patch-120".into(),
            author: "Supergiant".into(),
            contents: "[h2]Combat Tuning[/h2]Updated boon synergies.\n[h2]Bug Fixes[/h2]Fixed crash on suspend.".into(),
            feedlabel: "Community Announcements".into(),
            feedname: "steam_community_announcements".into(),
            appid: 1145350,
            is_external_url: false,
            tags: Vec::new(),
            date: 1_760_000_000,
            kind: NewsKind::PatchNotes,
        },
    };
    vcx.update(|_, cx| {
        news.update(cx, |n, cx| {
            n.seed_my_games_for_test(vec![my_game_entry], cx)
        });
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| news.read(cx).subtab_for_test()),
        NewsSubTab::MyGames
    );
    assert!(vcx.debug_bounds("news-unified-header").is_some());
    assert!(vcx.debug_bounds("news-my-games-toolbar").is_some());
    assert!(vcx.debug_bounds("news-my-games-hero").is_some());
    assert!(vcx.debug_bounds("news-my-games-reader-column").is_some());

    // Switch to Gaming tab with an open article + multi-heading HTML body (reader + TOC sidebar).
    let article = FeedArticle {
        id: "art-1".into(),
        source_id: "eurogamer".into(),
        source_name: "Eurogamer".into(),
        title: "Inside the Next Big RPG Update".into(),
        url: "https://www.eurogamer.net/inside-next-rpg".into(),
        author: "Staff".into(),
        summary: "Deep dive into the upcoming expansion.".into(),
        body_html: String::new(),
        image_url: None,
        published_at: 1_760_000_500,
    };
    let content = ArticleContent {
        body_html: "<h2>New World Regions</h2><p>Two new zones arrive this month.</p><h2>Performance</h2><p>Frame pacing improved on Linux.</p>".into(),
        image_url: None,
        used_reader_mode: true,
        is_summary: false,
    };
    vcx.update(|_, cx| {
        news.update(cx, |n, cx| {
            n.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            n.seed_gaming_news_for_test(
                vec![article.clone()],
                Some((article.clone(), content)),
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| news.read(cx).subtab_for_test()),
        NewsSubTab::GamingNews
    );
    assert!(vcx.debug_bounds("gaming-reader-panel").is_some());
    assert!(vcx.debug_bounds("gaming-reader-column").is_some());

    // Close reader before opening Sources dialog (matches production UI, where the
    // `Sources` header button is shown in the Gaming list view and hidden while reading).
    vcx.update(|_, cx| {
        news.update(cx, |n, cx| {
            n.seed_gaming_news_for_test(vec![article], None, cx);
        });
    });
    draw(&mut vcx);

    // Open and close sources_dialog (open_modal_shell) and verify clamped footer at 1280x800.
    vcx.update(|window, cx| {
        news.update(cx, |n, cx| n.open_sources_dialog_for_test(window, cx));
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_within_viewport(&mut vcx, "gaming-sources-done", 1280., 800.);
    click(&mut vcx, "gaming-sources-done");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Switch to Releases tab with a seeded release and verify it renders without errors.
    let today_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1_760_000_000, |d| d.as_secs());
    vcx.update(|_, cx| {
        news.update(cx, |n, cx| {
            n.select_subtab_offline_for_test(NewsSubTab::Releases, cx);
            n.seed_releases_for_test(
                ReleasesSnapshot {
                    coming_soon: vec![StoreReleaseItem {
                        appid: 99001,
                        name: "Starlight Tactics".into(),
                        release_date: Some(today_ts),
                        is_full_release: true,
                        review_count: Some(1200),
                        ..Default::default()
                    }],
                    new_this_week: Vec::new(),
                    offline: false,
                    rate_limited: false,
                },
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| news.read(cx).subtab_for_test()),
        NewsSubTab::Releases
    );
    assert!(vcx.debug_bounds("news-unified-header").is_some());

    // Also verify sources_dialog clamps cleanly in a narrow 960x600 window.
    let (mut narrow_vcx, narrow_news) =
        open_root_window(cx, 960., 600., NewsSection::new_offline_for_test);
    narrow_vcx.update(|window, cx| {
        narrow_news.update(cx, |n, cx| n.open_sources_dialog_for_test(window, cx));
    });
    draw(&mut narrow_vcx);
    assert!(narrow_vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_within_viewport(&mut narrow_vcx, "gaming-sources-done", 960., 600.);
    click(&mut narrow_vcx, "gaming-sources-done");
    assert!(!narrow_vcx.update(|window, cx| window.has_active_dialog(cx)));
}

// ============================================================================
// 4. Stores Hub: Mod Store & Recomps (filters, cards, modals)
// ============================================================================

#[gpui_kit::test]
fn pass2_mod_store_filters_cards_nexus_connect_and_dep_remove_modal(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let game = Arc::new(GameInfo {
        app_name: "3241660".into(),
        title: "R.E.P.O.".into(),
        runner: Some(Runner::Steam),
        is_installed: true,
        ..GameInfo::default()
    });
    let card_lib = ModStoreCard {
        id: "ts:Zehs-REPOLib".into(),
        name: "REPOLib".into(),
        author: "Zehs".into(),
        summary: "Library for adding content".into(),
        version: Some("4.5.1".into()),
        downloads: 12_000_000,
        likes: 200,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["Libraries".into()],
        dependencies: Vec::new(),
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Zehs".into(),
            name: "REPOLib".into(),
            version: "4.5.1".into(),
            dep_count: 0,
        },
        installed_mod_id: Some("repolib".into()),
        installed_version: Some("4.5.1".into()),
        has_update: false,
    };
    let card_ui = ModStoreCard {
        id: "ts:Team-BetterHUD".into(),
        name: "BetterHUD".into(),
        author: "Team".into(),
        summary: "Compact HUD improvements".into(),
        version: Some("1.2.0".into()),
        downloads: 450_000,
        likes: 90,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["UI".into()],
        dependencies: vec!["Zehs-REPOLib".into()],
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Team".into(),
            name: "BetterHUD".into(),
            version: "1.2.0".into(),
            dep_count: 1,
        },
        installed_mod_id: None,
        installed_version: None,
        has_update: false,
    };

    let (mut vcx, section) = open_root_window(cx, 1280., 800., |window, cx| {
        ModStoreSection::new(None, window, cx)
    });
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_catalog_for_test(
                Arc::clone(&game),
                ModStoreSearchPage {
                    cards: vec![card_lib, card_ui],
                    total: 2,
                    has_more: false,
                    thunderstore_community: Some("repo".into()),
                    gamebanana_game_id: None,
                    nexus_domain: None,
                    workshop_next_cursor: None,
                    warnings: Vec::new(),
                },
                cx,
            );
        });
    });
    draw(&mut vcx);

    // Verify Mod Store hero directional scrims leave center artwork clear (no center overlap).
    assert!(
        (HERO_LEFT_SCRIM_STOP - 0.42).abs() < f32::EPSILON
            && (HERO_RIGHT_SCRIM_STOP - 0.34).abs() < f32::EPSILON
            && HERO_LEFT_SCRIM_STOP + HERO_RIGHT_SCRIM_STOP < 1.0,
        "mod store hero scrims must leave the center unobstructed: left={HERO_LEFT_SCRIM_STOP}, right={HERO_RIGHT_SCRIM_STOP}"
    );

    // Category filter & Grid/List view mode toggle update cached filtered cards cleanly.
    let categories = vcx.update(|_, cx| section.read(cx).categories_for_test());
    assert!(categories.iter().any(|c| c == "Libraries"));
    assert!(categories.iter().any(|c| c == "UI"));
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).filtered_card_count_for_test()),
        2
    );

    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.select_category_for_test(Some("UI".into()), cx);
            s.set_view_mode_for_test(CatalogViewMode::List, cx);
        });
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).filtered_card_count_for_test()),
        1
    );
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).view_mode_for_test()),
        CatalogViewMode::List
    );

    // Open nexus_connect modal in disconnected state and dismiss with Escape.
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| s.open_nexus_connect_for_test(window, cx));
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Open nexus_connect modal in connected state (open_modal_shell) at 960x600.
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.set_nexus_user_for_test(
                Some(StoreNexusUser {
                    name: "ModderOne".into(),
                    is_premium: true,
                }),
                cx,
            );
            s.open_nexus_connect_for_test(window, cx);
        });
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Installed row rendering + dependency-removal confirmation modal (open_confirm_modal).
    let mut installed_view = ModsView::default();
    installed_view.list.mods = vec![
        StoreModEntry {
            id: "repolib".into(),
            name: "REPOLib".into(),
            version: Some("4.5.1".into()),
            author: Some("Zehs".into()),
            summary: Some("Core library".into()),
            addon: false,
            enabled: true,
            source: StoreModSource::Thunderstore {
                community: "repo".into(),
                namespace: "Zehs".into(),
                name: "REPOLib".into(),
            },
            size: 1024,
            files: 1,
            installed_at: "2026-01-01T00:00:00Z".into(),
            dependencies: Vec::new(),
        },
        StoreModEntry {
            id: "betterhud".into(),
            name: "BetterHUD".into(),
            version: Some("1.2.0".into()),
            author: Some("Team".into()),
            summary: None,
            addon: false,
            enabled: true,
            source: StoreModSource::Archive {
                file_name: "betterhud.zip".into(),
            },
            size: 512,
            files: 1,
            installed_at: "2026-01-02T00:00:00Z".into(),
            dependencies: vec!["repolib".into()],
        },
    ];
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_installed_for_test(Arc::clone(&game), installed_view, cx);
        });
    });
    draw(&mut vcx);

    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.open_dep_remove_for_test(
                "repolib".into(),
                "REPOLib".into(),
                vec!["BetterHUD".into()],
                window,
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "installed/row dep remove confirm modal opens"
    );
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn pass2_recomps_filters_cards_detail_and_folders_modals(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();
    let (_tmp, store) = seed_recomp_store();
    cx.update(|cx| install_recomp_store(crate::test_ports::recomp_port(Arc::clone(&store)), cx));

    let (mut vcx, _stores) = open_root_window(cx, 1280., 860., StoresView::new);

    // Switch to Recomp tab and verify cards + scope filter pills.
    click(&mut vcx, "stores-tab-recomp");
    wait_for_selector(&mut vcx, "recomp-command-bar");
    wait_for_selector(&mut vcx, "recomp-scope-consoles");
    assert!(vcx.debug_bounds("recomp-scope-pc").is_some());

    // Filter to PC scope -> OpenRA card renders, console picks hide.
    click(&mut vcx, "recomp-scope-pc");
    wait_for_selector(&mut vcx, "recomp-card-openra");
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());

    // Switch back to All scope.
    click(&mut vcx, "recomp-scope-all");
    draw(&mut vcx);

    // Open recomps/detail modal (open_modal_shell) with competing variants in 960x600.
    let catalog = store.catalog_snapshot().expect("seeded catalog");
    let shipwright = catalog
        .apps
        .iter()
        .find(|a| a.id == "shipwright")
        .cloned()
        .expect("shipwright entry");
    let oot_alt = catalog
        .apps
        .iter()
        .find(|a| a.id == "oot-recomp")
        .cloned()
        .expect("oot-recomp entry");
    let group = DisplayGroup {
        title: "Ocarina of Time".into(),
        primary: crate::test_ports::recomp_entry(&shipwright),
        alternatives: vec![crate::test_ports::recomp_entry(&oot_alt)],
        why: Some("Full feature set and mod support".into()),
    };

    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.update(|window, cx| {
        open_detail_dialog(group, Some("Nintendo 64".into()), None, window, cx);
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Open recomps/folders modal (open_modal_shell) in 960x600 and close cleanly.
    vcx.update(open_recomp_folders_dialog);
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}

// ============================================================================
// 5. Emulators, Wine, and Onboarding in narrow 960x600 viewport
// ============================================================================

#[gpui_kit::test]
fn pass2_emulators_setup_bios_and_platform_dialogs_narrow_960x600(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let mut vcx = open_dialog_host(cx, 960., 600.);

    // 1. emulators/setup: open, check bounds & visible footer, close via Escape.
    vcx.update(open_emulation_setup);
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "emulation-setup-dialog");
    assert_within_viewport(&mut vcx, "emulation-setup-dialog", 960., 600.);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // 2. emulators/bios_dialog: open, wait for loaded system rows, check width & footer.
    vcx.update(open_bios_dialog);
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "bios-dialog");
    wait_for_selector(&mut vcx, "bios-systems-other");
    let bios_bounds = vcx
        .debug_bounds("bios-dialog")
        .expect("bios-dialog renders");
    assert!(
        bios_bounds.right() <= px(962.),
        "bios-dialog overflows 960px width: {bios_bounds:?}"
    );
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // 3. emulators/platform_dialog: open for PS2, verify migrated rows & visible footer button.
    vcx.update(|window, cx| open_platform_dialog("ps2".into(), window, cx));
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "platform-dialog");
    wait_for_selector(&mut vcx, "platform-add-custom");
    let plat_bounds = vcx
        .debug_bounds("platform-dialog")
        .expect("platform-dialog renders");
    assert!(
        plat_bounds.right() <= px(962.),
        "platform-dialog overflows 960px width: {plat_bounds:?}"
    );
    assert_within_viewport(&mut vcx, "platform-add-custom", 960., 600.);
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn pass2_wine_confirm_modals_clicks_and_footer_narrow_960x600(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let mut vcx = open_dialog_host(cx, 960., 600.);

    // Cancel path: closes modal and does not invoke on_confirm.
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cancel = Arc::clone(&hits);
    vcx.update(|window, cx| {
        open_wine_confirm_dialog(
            WineConfirmSpec {
                id_prefix: "wine-rm",
                icon: IconName::Trash,
                title: "Remove GE-Proton 9-25?".into(),
                description: "This removes the runner files from disk.".into(),
                detail: Some("/tmp/runners/GE-Proton9-25".into()),
                confirm_label: "Remove".into(),
                danger: true,
            },
            move |_, _| {
                hits_cancel.fetch_add(1, Ordering::SeqCst);
            },
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "wine-rm-cancel", 960., 600.);
    assert_within_viewport(&mut vcx, "wine-rm-confirm", 960., 600.);
    click(&mut vcx, "wine-rm-cancel");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Confirm path: closes modal and invokes on_confirm via window.defer.
    let hits_confirm = Arc::clone(&hits);
    vcx.update(|window, cx| {
        open_wine_confirm_dialog(
            WineConfirmSpec {
                id_prefix: "wine-rb",
                icon: IconName::RotateCcw,
                title: "Rollback prefix?".into(),
                description: "Restore previous Wine runner for this prefix.".into(),
                detail: Some("/tmp/prefixes/cyberpunk".into()),
                confirm_label: "Rollback".into(),
                danger: false,
            },
            move |_, _| {
                hits_confirm.fetch_add(1, Ordering::SeqCst);
            },
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "wine-rb-cancel", 960., 600.);
    assert_within_viewport(&mut vcx, "wine-rb-confirm", 960., 600.);
    click(&mut vcx, "wine-rb-confirm");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn pass2_onboarding_all_steps_clicks_and_visible_footer_narrow_960x600(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let (mut vcx, view) = open_root_window(cx, 960., 600., |window, cx| {
        let mut v = OnboardingView::with_heroic(true, window, cx);
        v.seed_drives_for_test(
            vec![
                DriveChoice {
                    label: "/ · System".into(),
                    path: "/tmp/irori-sys".into(),
                    free: Some(120 * 1024 * 1024 * 1024),
                    total: Some(500 * 1024 * 1024 * 1024),
                    is_default: true,
                },
                DriveChoice {
                    label: "/mnt/Games".into(),
                    path: "/tmp/irori-games".into(),
                    free: Some(600 * 1024 * 1024 * 1024),
                    total: Some(1000 * 1024 * 1024 * 1024),
                    is_default: false,
                },
            ],
            cx,
        );
        v
    });

    let finished = Rc::new(std::cell::Cell::new(false));
    let finished_sink = Rc::clone(&finished);
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &OnboardingEvent, _| {
            if *e == OnboardingEvent::Finished {
                finished_sink.set(true);
            }
        })
    });

    // Step 1: Sources — card and footer controls fit inside 960x600.
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Sources
    );
    assert!(vcx.debug_bounds("onboarding-launcher-heroic").is_some());
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-skip", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);

    // Advance to Step 2: InstallFolder — select secondary drive and verify Back + Next stay visible.
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::InstallFolder
    );
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-back", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-drive-1", 960., 600.);
    click(&mut vcx, "onboarding-drive-1");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).install_path_for_test().to_string()),
        "/tmp/irori-games"
    );

    // Back returns to Sources, then Next -> Next walks to Done.
    click(&mut vcx, "onboarding-back");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Sources
    );
    click(&mut vcx, "onboarding-next");
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Done
    );
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-back", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);

    // Finish emits OnboardingEvent::Finished (also verify keyboard Enter works or click Next).
    let marker = irori_core::Paths::get().state_dir().join("onboarding-done");
    let had_marker = marker.exists();
    let _ = Keystroke::parse("enter");
    click(&mut vcx, "onboarding-next");
    assert!(
        finished.get(),
        "finishing onboarding emits OnboardingEvent::Finished"
    );
    if !had_marker {
        let _ = std::fs::remove_file(&marker);
    }
}

#[gpui_kit::test]
fn pass2_scummvm_import_dialog_renders_and_fits_steam_deck_and_narrow_viewports(
    cx: &mut TestAppContext,
) {
    crate::ui_tests::setup(cx);

    let mut games = Vec::new();
    for i in 0..96 {
        games.push(irori_extras::scummvm_import::ScummvmPlannedGame {
            target: format!("game-target-{i:03}"),
            title: format!("Adventure Game {i:03}"),
            tags: vec!["DOS".into(), "English".into()],
            stem: format!("Adventure Game {i:03} (DOS/English)"),
            path: std::path::PathBuf::from(format!("/mnt/games/scummvm/game-{i:03}")),
            path_exists: i < 90,
            game_id: Some(format!("game{i}")),
            engine_id: Some("scumm".into()),
            config_path: std::path::PathBuf::from("/cfg/scummvm.ini"),
            source: irori_extras::scummvm_import::ScummvmConfigSource::System,
        });
    }
    let plan = irori_extras::scummvm_import::ScummvmPlan {
        configs: Vec::new(),
        games,
        warnings: Vec::new(),
    };

    for (w, h) in [
        (1280., 800.),  // 16:10 Steam Deck
        (1920., 1080.), // 16:9 desktop
        (2560., 1080.), // 21:9 ultrawide
        (960., 600.),   // narrow desktop
    ] {
        let mut vcx = open_dialog_host(cx, w, h);
        let plan_clone = plan.clone();
        vcx.update(|window, cx| {
            crate::scummvm_import::open_scummvm_import_dialog(
                plan_clone,
                Box::new(|_, _, _| {}),
                window,
                cx,
            );
        });
        draw(&mut vcx);
        assert_within_viewport(&mut vcx, "scummvm-import-dialog", w, h);
        assert_within_viewport(&mut vcx, "scummvm-import-toggle-all", w, h);
        assert_within_viewport(&mut vcx, "scummvm-import-confirm", w, h);
        vcx.update(|window, cx| window.close_dialog(cx));
        draw(&mut vcx);
    }

    // Empty config renders the dedicated empty state without crashing.
    let mut vcx = open_dialog_host(cx, 1280., 800.);
    vcx.update(|window, cx| {
        crate::scummvm_import::open_scummvm_import_dialog(
            irori_extras::scummvm_import::ScummvmPlan::default(),
            Box::new(|_, _, _| {}),
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "scummvm-import-empty", 1280., 800.);
}
