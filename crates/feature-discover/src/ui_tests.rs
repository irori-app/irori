//! Offline GPUI tests for `irori-discover`.

use std::path::Path;

use crate::deals::{DealsSection, seed_deals_cache_with_bundles_for_test};
use crate::news::{NewsSection, NewsSubTab};
use anyhow::bail;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, RemoveArgs, Runner, Store, StoreAccount,
    UpdateRequest, UserInfo, async_trait,
};
use irori_extras::discounts::{
    CatalogPrice, CatalogProduct, DealBundle, DealStore, FreeGame, FreeStore, Money,
};
use irori_services_discover::{
    ArticleContent, FeedArticle, GameNewsEntry, NewsKind, ReleasesSnapshot, SteamNewsItem,
    StoreReleaseItem,
};
use irori_settings_schema::{LaunchRequest, OpContext};
use irori_ui::backend;

use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use irori_core::Paths;
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_settings_schema::DynStore;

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
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::i18n::register();
    });
}

struct TestStore {
    runner: Runner,
    accounts: Vec<StoreAccount>,
    user: Option<UserInfo>,
    games: Vec<Arc<GameInfo>>,
}

impl TestStore {
    /// A store with one signed-in account.
    fn signed_in(runner: Runner, name: &str) -> DynStore {
        Self::with_games(runner, name, Vec::new())
    }

    /// A signed-in store with pre-seeded library games.
    fn with_games(runner: Runner, name: &str, games: Vec<GameInfo>) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "1".into(),
                display_name: name.into(),
                signed_in: true,
                games: games.len().max(8),
                ..Default::default()
            }],
            user: None,
            games: games.into_iter().map(Arc::new).collect(),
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

#[gpui_kit::test]
fn steam_friends_window_lists_friends_and_offers_only_real_joins(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;
    use irori_steam::SteamStore;
    use irori_ui::store_ports::steam::{FriendLink, FriendState, Friends, SteamFriend};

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
    let port = crate::test_ports::steam_port(store);
    cx.update(|cx| crate::install_steam_store(port.clone(), cx));
    assert!(
        !cx.update(|cx| crate::steam_friends_available(cx)),
        "no account, no friends window"
    );
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                crate::friends::FriendsDialog::new(
                    Some(port),
                    None,
                    None,
                    crate::FriendsSource::Steam,
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    // The store answers on the backend's runtime, outside the test executor.
    let mut explained = false;
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).failure()).is_some() {
            explained = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(explained, "signed out explains itself");

    let friend =
        |steamid: u64, playing: Option<(u32, &str)>, join: Option<FriendLink>| SteamFriend {
            steamid,
            name: format!("Friend {steamid}"),
            avatar: String::new(),
            profile: format!("https://steamcommunity.com/profiles/{steamid}"),
            state: FriendState::Online,
            playing: playing.map(|(a, n)| (a, n.to_string())),
            join,
        };
    let friends = Friends {
        list: vec![
            friend(
                1,
                Some((730, "Counter-Strike 2")),
                Some(FriendLink::JoinLobby {
                    app: 730,
                    lobby: 5,
                    friend: 1,
                }),
            ),
            friend(2, Some((620, "Portal 2")), None),
            friend(3, None, None),
        ],
        read_at: None,
    };
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show(friends, cx)));
    vcx.run_until_parked();
    for selector in ["friend-1", "friend-2", "friend-3"] {
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} is listed");
    }
    assert!(vcx.debug_bounds("friend-join-1").is_some());
    assert!(vcx.debug_bounds("friend-join-2").is_none());
    assert!(vcx.debug_bounds("friend-join-3").is_none());

    // Without the launchers store there is no Xbox tab; the other sources
    // explain themselves.
    let (tabs, shown) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (tabs, shown),
        (
            vec![crate::FriendsSource::Steam, crate::FriendsSource::Other],
            crate::FriendsSource::Steam
        )
    );
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show_tab(crate::FriendsSource::Other, cx)));
    vcx.run_until_parked();
    for selector in [
        "friends-other-discord",
        "friends-other-epic",
        "friends-other-gog",
        "friends-other-launchers",
    ] {
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} is shown");
    }
    assert!(vcx.debug_bounds("friend-1").is_none());
}

#[gpui_kit::test]
fn xbox_friends_have_a_tab_of_their_own(cx: &mut TestAppContext) {
    use irori_core::EventBus;
    use irori_launchers::LaunchersStore;
    use irori_settings_schema::AppSettings;
    use irori_ui::store_ports::launchers::{XboxFriend, XboxFriends, XboxOnlineState};

    setup(cx);
    if std::env::var_os(irori_launchers::XBOX_CLIENT_ID_VAR).is_some() {
        // A packager's build may turn the Xbox account off.
        return;
    }
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let port = crate::test_ports::launchers_port(store);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                crate::friends::FriendsDialog::new(
                    None,
                    Some(port),
                    None,
                    crate::FriendsSource::Xbox,
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let mut explained = false;
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).failure()).is_some() {
            explained = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(explained, "signed out explains itself");
    let (tabs, shown) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (tabs, shown),
        (
            vec![crate::FriendsSource::Xbox, crate::FriendsSource::Other],
            crate::FriendsSource::Xbox
        )
    );

    let friend = |xuid: &str, playing: Option<&str>| XboxFriend {
        xuid: xuid.into(),
        gamertag: format!("Tag {xuid}"),
        picture: String::new(),
        state: XboxOnlineState::Online,
        playing: playing.map(str::to_string),
        follows_back: true,
        favorite: false,
    };
    let friends = XboxFriends {
        list: vec![friend("31", Some("Halo Infinite")), friend("32", None)],
        read_at: None,
    };
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show_xbox(friends, cx)));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("xbox-friend-31").is_some());
    assert!(vcx.debug_bounds("xbox-friend-32").is_some());
    // Read only: nothing to join or message.
    assert!(vcx.debug_bounds("friend-join-31").is_none());
}

#[gpui_kit::test]
fn deals_free_claim_and_store_deals_open_default_browser(cx: &mut TestAppContext) {
    use irori_extras::discounts::{CatalogPrice, CatalogProduct, DealStore, FreeGame, FreeStore};

    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicUser"),
            TestStore::signed_in(Runner::Gog, "GogUser"),
        ]
    });
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        crate::deals::seed_deals_cache_for_test(
            vec![FreeGame {
                id: "epic-free".into(),
                title: "Bread and Fred".into(),
                store: FreeStore::Epic,
                image_url: None,
                claim_url: "https://store.epicgames.com/en-US/p/bread-and-fred".into(),
                original_price: Some("$14.99".into()),
                ends_at: None,
                upcoming: false,
                steam_app_id: None,
                from_gamerpower: false,
            }],
            vec![CatalogProduct {
                id: "gog-deal".into(),
                title: "Hades".into(),
                store: DealStore::Gog,
                store_link: "https://www.gog.com/en/game/hades".into(),
                price: CatalogPrice {
                    r#final: "$9.99".into(),
                    base: "$24.99".into(),
                    discount: "-60%".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            cx,
        );
    });

    let (mut vcx, _view) = open_root_window(cx, 1400., 900., crate::deals::DealsSection::new);
    click(&mut vcx, "deal-grid-art-gog-deal");
    click(&mut vcx, "deals-buy-best");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://www.gog.com/en/game/hades"),
        "clicking Buy on a connected GOG deal falls back to default browser without helper"
    );

    click(&mut vcx, "deals-compact-close");
    click(&mut vcx, "deals-tab-free");
    click(&mut vcx, "free-claim-epic-free");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.epicgames.com/en-US/p/bread-and-fred"),
        "clicking Claim on the Free tab falls back to default browser without helper"
    );
}

#[gpui_kit::test]
fn news_section_caps_reader_width_and_collapses_empty_release_days(cx: &mut TestAppContext) {
    use chrono::{Datelike as _, Duration, Utc};
    use irori_services_discover::{
        FeedArticle, GameNewsEntry, NewsFeedSnapshot, NewsKind, ReleasesSnapshot, SteamNewsItem,
        StoreReleaseItem,
    };

    use crate::news::{NewsSection, NewsSubTab};

    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1920.), px(1080.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| NewsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Seed one Steam patch note so the My games reader renders immediately offline.
    let now_ts = u64::try_from(Utc::now().timestamp().max(0)).unwrap_or(0);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            // Invalidate the initial background load spawned by `NewsSection::new`
            // so it cannot overwrite the seeded offline snapshot mid-test.
            this.load_gen = this.load_gen.wrapping_add(1);
            this.my_games.initial_loading = false;
            this.my_games.loaded = true;
            this.my_games.snapshot = NewsFeedSnapshot {
                entries: vec![GameNewsEntry {
                    game_id: GameId::new(Runner::Steam, "570"),
                    title: "Dota 2".into(),
                    store: Runner::Steam,
                    via_steam: false,
                    app_id: 570,
                    is_installed: true,
                    item: SteamNewsItem {
                        gid: "g1".into(),
                        title: "Cosmic Chaos Update".into(),
                        url: "https://store.steampowered.com/news/app/570/view/g1".into(),
                        author: "Valve".into(),
                        contents: "Patch notes body paragraph.".into(),
                        feedlabel: "Community Announcements".into(),
                        feedname: "steam_community_announcements".into(),
                        appid: 570,
                        is_external_url: false,
                        tags: Vec::new(),
                        date: now_ts,
                        kind: NewsKind::PatchNotes,
                    },
                }],
                ..NewsFeedSnapshot::default()
            };
            this.my_games.sync_selection(&this.news_state);
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("news-unified-header").is_some());
    assert!(vcx.debug_bounds("news-my-games-toolbar").is_some());
    let reader_panel = vcx
        .debug_bounds("news-my-games-reader-panel")
        .expect("reader panel renders");
    let reader_col = vcx
        .debug_bounds("news-my-games-reader-column")
        .expect("reader column renders");
    assert!(
        reader_col.size.width > px(680.)
            && reader_col.size.width <= px(900.)
            && reader_col.size.width < reader_panel.size.width,
        "my-games reader keeps a readable measure on wide screens: col={reader_col:?}, panel={reader_panel:?}"
    );
    assert!(
        vcx.debug_bounds("news-my-games-hero").is_some(),
        "my-games reader renders ambient hero header"
    );

    // Switch to Releases with one release on Monday of the current week so empty
    // non-today columns collapse into compact rails.
    let today = Utc::now().date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let monday_ts = monday
        .and_hms_opt(12, 0, 0)
        .expect("valid noon")
        .and_utc()
        .timestamp() as u64;

    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.subtab = NewsSubTab::Releases;
            this.releases.loaded = true;
            this.releases.initial_loading = false;
            this.releases.apply_snapshot(ReleasesSnapshot {
                new_this_week: vec![StoreReleaseItem {
                    appid: 42,
                    name: "Monday Launch".into(),
                    release_date: Some(monday_ts),
                    windows: true,
                    genres: vec!["Action".into()],
                    store_url: "https://store.steampowered.com/app/42".into(),
                    ..Default::default()
                }],
                coming_soon: Vec::new(),
                offline: false,
                rate_limited: false,
            });
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    let releases_toolbar = vcx
        .debug_bounds("news-releases-toolbar")
        .expect("releases toolbar renders");
    let day_strip = vcx
        .debug_bounds("releases-day-strip")
        .expect("releases should render the Week + 7-day strip");
    let releases_body = vcx
        .debug_bounds("releases-body-viewport")
        .expect("releases body viewport renders");
    let highlights = vcx
        .debug_bounds("releases-highlights")
        .expect("releases Week view should render the Highlights Bento when releases exist");
    assert!(
        day_strip.size.height < px(64.),
        "releases day strip must keep compact row height instead of filling the viewport: {day_strip:?}"
    );
    assert!(
        day_strip.top() >= releases_toolbar.bottom()
            && day_strip.top() - releases_toolbar.bottom() < px(32.),
        "releases day strip must sit directly below the toolbar: toolbar={releases_toolbar:?}, strip={day_strip:?}"
    );
    assert!(
        releases_body.size.height > px(600.),
        "releases scrollable body must occupy the remaining viewport below the day strip: {releases_body:?}"
    );
    assert!(
        highlights.top() >= releases_body.top() && highlights.top() < releases_body.top() + px(32.),
        "releases Highlights Bento must start inside the visible body viewport: body={releases_body:?}, highlights={highlights:?}"
    );

    // Selecting a specific day hides Highlights and shows that day's grid directly.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.releases.selected_day = Some(monday);
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("releases-highlights").is_none(),
        "selecting a single day should hide the Week Highlights Bento"
    );

    // Switch to Press (GamingNews) with 24 articles (4 Bento + 20 grid) and
    // verify variable-height rows place "Latest stories" and the first grid row
    // tightly below the Bento with no empty gap.
    let sources = [
        ("polygon", "Polygon"),
        ("rps", "Rock Paper Shotgun"),
        ("eurogamer", "Eurogamer"),
        ("gamingonlinux", "GamingOnLinux"),
    ];
    let articles: Vec<FeedArticle> = (0..24)
        .map(|ix| {
            let (source_id, source_name) = sources[ix % sources.len()];
            FeedArticle {
                id: format!("press-{ix}"),
                source_id: source_id.into(),
                source_name: source_name.into(),
                title: format!("Press Story #{ix}"),
                summary: format!("Summary for story {ix}."),
                url: format!("https://example.com/press/{ix}"),
                published_at: now_ts.saturating_sub((ix as u64 + 1) * 600),
                ..Default::default()
            }
        })
        .collect();
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.subtab = NewsSubTab::GamingNews;
            this.gaming.loaded = true;
            this.gaming.initial_loading = false;
            this.gaming.articles = articles;
            this.gaming.reset_pagination();
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    let gaming_toolbar = vcx
        .debug_bounds("news-gaming-toolbar")
        .expect("gaming toolbar renders");
    let gaming_viewport = vcx
        .debug_bounds("gaming-list-viewport")
        .expect("gaming list viewport renders");
    let bento = vcx
        .debug_bounds("gaming-press-bento")
        .expect("gaming press bento renders");
    let latest_heading = vcx
        .debug_bounds("gaming-latest-stories-heading")
        .expect("gaming Latest stories heading renders");
    let first_grid_row = vcx
        .debug_bounds("gaming-first-grid-row")
        .expect("gaming first grid row renders");
    assert!(
        gaming_toolbar.size.height < px(64.),
        "gaming toolbar must keep compact height: {gaming_toolbar:?}"
    );
    assert!(
        gaming_viewport.size.height > px(600.),
        "gaming list viewport must fill remaining height: {gaming_viewport:?}"
    );
    assert!(
        latest_heading.size.height < px(48.),
        "Latest stories heading must keep compact height instead of inheriting Bento height: {latest_heading:?}"
    );
    assert!(
        latest_heading.top() >= bento.bottom() - px(1.)
            && latest_heading.top() - bento.bottom() < px(16.),
        "Latest stories heading must sit directly below Bento: bento={bento:?}, heading={latest_heading:?}"
    );
    assert!(
        first_grid_row.top() >= latest_heading.bottom() - px(1.)
            && first_grid_row.top() - latest_heading.bottom() < px(16.),
        "first Press grid row must sit immediately below Latest stories without a gap: heading={latest_heading:?}, row={first_grid_row:?}"
    );
    assert!(
        first_grid_row.bottom() <= gaming_viewport.bottom(),
        "first Press grid row must be fully visible inside the viewport: viewport={gaming_viewport:?}, row={first_grid_row:?}"
    );

    // Scrolling down in Press moves the Bento upward smoothly.
    let initial_bento_top = bento.top();
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: gaming_viewport.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-160.))),
        ..Default::default()
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let scrolled_bento = vcx
        .debug_bounds("gaming-press-bento")
        .expect("bento still mounted after small scroll");
    assert!(
        scrolled_bento.top() < initial_bento_top,
        "Press list must scroll smoothly: before={initial_bento_top:?}, after={:?}",
        scrolled_bento.top()
    );
}

#[gpui_kit::test]
fn deals_hide_stores_filters_hidden_store_cards(cx: &mut TestAppContext) {
    use irori_extras::discounts::{CatalogProduct, DealStore};

    let make_deal = |id: &str, title: &str, store: DealStore| CatalogProduct {
        id: id.into(),
        title: title.into(),
        store,
        store_link: "https://example.com/deal".into(),
        ..Default::default()
    };

    setup_with(cx, Vec::new);
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.deals_hidden_stores = vec!["fanatical".into()]);
        crate::deals::seed_deals_cache_for_test(
            Vec::new(),
            vec![
                make_deal("fanatical-deal", "Hades II", DealStore::Fanatical),
                make_deal("steam-deal", "It Takes Two", DealStore::Steam),
            ],
            cx,
        );
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::deals::DealsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("deal-grid-art-steam-deal").is_some());
    assert!(vcx.debug_bounds("deal-grid-art-fanatical-deal").is_none());
    assert!(vcx.debug_bounds("deals-stores-menu").is_some());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.deals_hidden_stores.clear());
    });
}

#[gpui_kit::test]
fn deals_owned_badge_renders_only_for_owned_games_and_respects_hide_owned(cx: &mut TestAppContext) {
    let owned_game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "hades-gog".into(),
        title: "Hades".into(),
        ..Default::default()
    };
    setup_with(cx, || {
        vec![TestStore::with_games(
            Runner::Gog,
            "GogUser",
            vec![owned_game],
        )]
    });
    let _settings_guard = write_settings_lock();

    let make_deal = |id: &str, title: &str, store: DealStore| CatalogProduct {
        id: id.into(),
        title: title.into(),
        store,
        store_link: "https://example.com/deal".into(),
        price: CatalogPrice {
            r#final: "$9.99".into(),
            base: "$24.99".into(),
            discount: "-60%".into(),
            ..Default::default()
        },
        ..Default::default()
    };

    cx.update(|cx| {
        backend(cx).settings.update_app(|s| {
            s.deals_hide_owned = false;
            s.deals_hidden_stores.clear();
        });
        crate::deals::seed_deals_cache_for_test(
            Vec::new(),
            vec![
                make_deal("deal-hades", "Hades", DealStore::Steam),
                make_deal("deal-celeste", "Celeste", DealStore::Gog),
            ],
            cx,
        );
    });

    let (mut vcx, _view) = open_root_window(cx, 1400., 900., DealsSection::new);

    // With hide_owned == false, both deals render; only the owned deal shows the badge.
    assert!(vcx.debug_bounds("deal-grid-art-deal-hades").is_some());
    assert!(vcx.debug_bounds("deal-grid-art-deal-celeste").is_some());
    assert!(
        vcx.debug_bounds("deal-owned-deal-hades").is_some(),
        "owned deal must render the owned icon badge when hide_owned is false"
    );
    assert!(
        vcx.debug_bounds("deal-owned-deal-celeste").is_none(),
        "unowned deal must not render the owned icon badge"
    );

    // Selecting the owned deal shows the owned pill in the comparison panel;
    // selecting the unowned deal hides it.
    click(&mut vcx, "deal-grid-art-deal-hades");
    assert!(
        vcx.debug_bounds("deals-panel-owned").is_some(),
        "comparison panel must display the owned badge for an owned deal"
    );
    if vcx.debug_bounds("deals-compact-close").is_some() {
        click(&mut vcx, "deals-compact-close");
    }
    click(&mut vcx, "deal-grid-art-deal-celeste");
    assert!(
        vcx.debug_bounds("deals-panel-owned").is_none(),
        "comparison panel must not display the owned badge for an unowned deal"
    );
    if vcx.debug_bounds("deals-compact-close").is_some() {
        click(&mut vcx, "deals-compact-close");
    }

    // Enabling hide_owned == true continues to filter owned deals out unchanged.
    vcx.update(|_, cx| {
        backend(cx)
            .settings
            .update_app(|s| s.deals_hide_owned = true);
    });
    draw(&mut vcx);

    assert!(
        vcx.debug_bounds("deal-grid-art-deal-hades").is_none(),
        "hide_owned == true must filter owned deals out"
    );
    assert!(vcx.debug_bounds("deal-owned-deal-hades").is_none());
    assert!(vcx.debug_bounds("deal-grid-art-deal-celeste").is_some());
}

#[gpui_kit::test]
fn pass2_deals_tabs_claim_links_and_compact_comparison_modal(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();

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
    setup(cx);
    let _settings_guard = write_settings_lock();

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

    // Sources reflows the feed and the close button stays visible at 1280x800.
    vcx.update(|window, cx| {
        news.update(cx, |n, cx| n.open_sources_dialog_for_test(window, cx));
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-sources-panel").is_some());
    assert_within_viewport(&mut vcx, "gaming-sources-close", 1280., 800.);
    click(&mut vcx, "gaming-sources-close");
    assert!(vcx.debug_bounds("gaming-sources-panel").is_none());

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
        narrow_news.update(cx, |n, cx| {
            n.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            n.open_sources_dialog_for_test(window, cx);
        });
    });
    draw(&mut narrow_vcx);
    assert!(narrow_vcx.debug_bounds("gaming-sources-panel").is_some());
    assert_within_viewport(&mut narrow_vcx, "gaming-sources-close", 960., 600.);
    click(&mut narrow_vcx, "gaming-sources-close");
    assert!(narrow_vcx.debug_bounds("gaming-sources-panel").is_none());
}

// ============================================================================
// 4. Stores Hub: Mod Store & Recomps (filters, cards, modals)
// ============================================================================

#[gpui_kit::test]
fn deals_itch_filter_and_in_app_actions_work_for_owned_and_free_itch(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicU64, Ordering};

    struct MockItchPort {
        prepared: Arc<AtomicU64>,
    }

    impl irori_services_discover::ItchDiscoverPort for MockItchPort {
        fn is_signed_in(&self) -> bool {
            true
        }

        fn search_games<'a>(
            &'a self,
            _query: &'a str,
        ) -> BoxFuture<'a, Result<Vec<CatalogProduct>>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn prepare_free_install<'a>(&'a self, game_id: u64) -> BoxFuture<'a, Result<GameId>> {
            let prepared = self.prepared.clone();
            Box::pin(async move {
                prepared.store(game_id, Ordering::SeqCst);
                Ok(GameId::new(Runner::Itch, game_id.to_string()))
            })
        }
    }

    let prepared = Arc::new(AtomicU64::new(0));
    let installed_game = GameInfo {
        runner: Some(Runner::Itch),
        app_name: "101".into(),
        title: "Owned Installed Indie".into(),
        is_installed: true,
        installable: true,
        ..Default::default()
    };
    let uninstalled_game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "202".into(),
        title: "Owned Uninstalled RPG".into(),
        is_installed: false,
        installable: true,
        ..Default::default()
    };
    setup_with(cx, move || {
        vec![
            TestStore::with_games(Runner::Itch, "ItchUser", vec![installed_game]),
            TestStore::with_games(Runner::Gog, "GogUser", vec![uninstalled_game]),
        ]
    });
    let _guard = write_settings_lock();
    let p_clone = prepared.clone();
    cx.update(|cx| {
        let b = backend(cx);
        b.settings.update_app(|s| {
            s.deals_hide_owned = false;
            s.itch_io = true;
        });
        irori_services_discover::register_itch_port(
            &b,
            Arc::new(MockItchPort { prepared: p_clone }),
        );
        let products = vec![
            CatalogProduct {
                id: "itch-101".into(),
                title: "Owned Installed Indie".into(),
                store: DealStore::Itch,
                itch_game_id: Some(101),
                is_free: true,
                store_link: "https://dev.itch.io/owned-indie".into(),
                operating_systems: vec!["linux".into()],
                ..Default::default()
            },
            CatalogProduct {
                id: "itch-900".into(),
                title: "Free Downloadable Indie".into(),
                store: DealStore::Itch,
                itch_game_id: Some(900),
                is_free: true,
                store_link: "https://dev.itch.io/free-indie".into(),
                operating_systems: vec!["linux".into()],
                ..Default::default()
            },
            CatalogProduct {
                id: "202".into(),
                title: "Owned Uninstalled RPG".into(),
                store: DealStore::Gog,
                price: CatalogPrice {
                    r#final: "$9.99".into(),
                    discount: "-50%".into(),
                    final_money: Some(Money {
                        amount: "9.99".into(),
                        currency: "USD".into(),
                    }),
                    ..Default::default()
                },
                store_link: "https://www.gog.com/en/game/rpg".into(),
                ..Default::default()
            },
            CatalogProduct {
                id: "steam-999".into(),
                title: "Paid Unowned Game".into(),
                store: DealStore::Steam,
                steam_app_id: Some("999".into()),
                price: CatalogPrice {
                    r#final: "$19.99".into(),
                    discount: "-20%".into(),
                    final_money: Some(Money {
                        amount: "19.99".into(),
                        currency: "USD".into(),
                    }),
                    ..Default::default()
                },
                store_link: "https://store.steampowered.com/app/999/".into(),
                ..Default::default()
            },
        ];
        seed_deals_cache_with_bundles_for_test(Vec::new(), products, Vec::new(), cx);
    });

    let (mut vcx, _view) = open_root_window(cx, 1440., 900., DealsSection::new);
    draw(&mut vcx);

    // Owned and free downloadable itch.io cards show inline in-app action pills; paid unowned does not.
    assert!(vcx.debug_bounds("deal-action-itch-101").is_some());
    assert!(vcx.debug_bounds("deal-action-itch-900").is_some());
    assert!(vcx.debug_bounds("deal-action-202").is_some());
    assert!(vcx.debug_bounds("deal-action-steam-999").is_none());

    // Clicking the free downloadable itch.io card opens Comparison with both Install and Open store.
    click(&mut vcx, "deal-grid-art-itch-900");
    assert!(vcx.debug_bounds("deals-buy-best").is_some());
    assert!(vcx.debug_bounds("deals-open-store-ext").is_some());
    click(&mut vcx, "deals-buy-best");
    vcx.executor().run_until_parked();
    assert_eq!(prepared.load(Ordering::SeqCst), 900);

    // Close modal, open owned installed card, verify Open in library secondary CTA is present.
    vcx.update(|w, cx| w.close_dialog(cx));
    draw(&mut vcx);
    click(&mut vcx, "deal-grid-art-itch-101");
    assert!(vcx.debug_bounds("deals-buy-best").is_some());
    assert!(vcx.debug_bounds("deals-open-library").is_some());
}
