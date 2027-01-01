//! Test adapters wrapping `SteamStore` and `LaunchersStore` in `irori_ui::store_ports`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::process::CancellationToken;
use irori_core::{
    AppSettings, EnvVar, MacSteamBottleConfig, OpContext, Store as _, WineInstallation,
};
use irori_launchers::LaunchersStore;
use irori_runtime::aurelia::LocatedAurelia;
use irori_steam::SteamStore;
use irori_ui::store_ports::launchers::{
    LauncherKind, LauncherSetup, LauncherSignIn, LauncherStatus, LaunchersPort, XboxAccountStatus,
    XboxFriend, XboxFriends, XboxOnlineState, XboxStatus,
};
use irori_ui::store_ports::steam::{
    AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryError,
    ClientLibraryMode, ClientLibraryState, DetectedBottle, FriendLink, FriendState, Friends,
    LaunchOptionsState, SteamCollectionPreview, SteamCollectionsInfo, SteamFriend,
    SteamHiddenGames, SteamPort, SteamRunning,
};

pub(crate) struct TestSocial {
    pub owner: std::sync::atomic::AtomicU64,
    pub snapshot: Friends,
    pub connection: std::sync::Mutex<Option<irori_ui::store_ports::steam::SteamChat>>,
    pub cancel: std::sync::Mutex<Option<CancellationToken>>,
}

struct TestSteam(Arc<SteamStore>, Option<Arc<TestSocial>>);

pub(crate) fn social_fixture(dir: &std::path::Path) -> (Arc<TestSocial>, Arc<dyn SteamPort>) {
    use irori_core::EventBus;
    use std::sync::{Mutex, atomic::AtomicU64};
    use std::time::Instant;
    let settings = Arc::new(AppSettings::default());
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || settings.clone()),
        dir.join("Steam"),
        &dir.join("data"),
        irori_steam_api::Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    let fixture = Arc::new(TestSocial {
        owner: AtomicU64::new(10),
        snapshot: Friends {
            read_at: Some(Instant::now()),
            list: (20..=25)
                .map(|id| SteamFriend {
                    steamid: id,
                    name: format!("Player {id}"),
                    state: if id < 22 {
                        FriendState::Online
                    } else {
                        FriendState::Offline
                    },
                    avatar: String::new(),
                    profile: String::new(),
                    playing: (id == 20).then(|| (1, "Portal".into())),
                    join: None,
                })
                .collect(),
        },
        connection: Mutex::new(None),
        cancel: Mutex::new(None),
    });
    let port = social_port(store, fixture.clone());
    (fixture, port)
}

pub(crate) fn social_port(store: Arc<SteamStore>, social: Arc<TestSocial>) -> Arc<dyn SteamPort> {
    Arc::new(TestSteam(store, Some(social)))
}

pub(crate) fn steam_port(store: Arc<SteamStore>) -> Arc<dyn SteamPort> {
    Arc::new(TestSteam(store, None))
}

fn to_store_mode(mode: ClientLibraryMode) -> irori_steam::ClientLibraryMode {
    match mode {
        ClientLibraryMode::Off => irori_steam::ClientLibraryMode::Off,
        ClientLibraryMode::Once => irori_steam::ClientLibraryMode::Once,
        ClientLibraryMode::Keep => irori_steam::ClientLibraryMode::Keep,
    }
}

fn from_store_mode(mode: irori_steam::ClientLibraryMode) -> ClientLibraryMode {
    match mode {
        irori_steam::ClientLibraryMode::Off => ClientLibraryMode::Off,
        irori_steam::ClientLibraryMode::Once => ClientLibraryMode::Once,
        irori_steam::ClientLibraryMode::Keep => ClientLibraryMode::Keep,
    }
}

fn map_client_library_error(err: anyhow::Error) -> anyhow::Error {
    if let Some(e) = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<irori_steam::ClientLibraryError>())
    {
        let mapped = match e {
            irori_steam::ClientLibraryError::NotRunning => ClientLibraryError::NotRunning,
            irori_steam::ClientLibraryError::DebuggingOff { millennium } => {
                ClientLibraryError::DebuggingOff {
                    millennium: *millennium,
                }
            }
            irori_steam::ClientLibraryError::NotSteam { port } => {
                ClientLibraryError::NotSteam { port: *port }
            }
            irori_steam::ClientLibraryError::Starting => ClientLibraryError::Starting,
            irori_steam::ClientLibraryError::Unsupported => ClientLibraryError::Unsupported,
            irori_steam::ClientLibraryError::SteamSession => ClientLibraryError::SteamSession,
        };
        return anyhow::Error::new(mapped);
    }
    err
}

#[irori_core::async_trait]
impl SteamPort for TestSteam {
    async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState> {
        let s = self.0.launch_options(app_name).await?;
        Ok(LaunchOptionsState {
            line: s.line,
            steam_running: s.steam_running,
            can_close_steam: s.can_close_steam,
        })
    }
    async fn set_launch_options(&self, app_name: &str, line: Option<String>) -> Result<()> {
        self.0
            .set_launch_options(app_name, line)
            .await
            .map_err(|e| {
                if e.chain()
                    .any(|cause| cause.downcast_ref::<irori_steam::SteamRunning>().is_some())
                {
                    anyhow::Error::new(SteamRunning)
                } else {
                    e
                }
            })
    }
    async fn close_steam(&self) -> Result<()> {
        self.0.close_steam().await
    }
    fn has_account(&self) -> bool {
        self.0.has_account()
    }
    fn friends_identity(&self) -> Option<(u64, u64)> {
        self.1
            .as_ref()
            .map(|s| (s.owner.load(std::sync::atomic::Ordering::SeqCst), 1))
    }
    async fn unread_sessions(
        &self,
        identity: (u64, u64),
    ) -> Result<Vec<irori_ui::store_ports::steam::UnreadSession>> {
        assert_eq!(self.friends_identity(), Some(identity));
        Ok(vec![irori_ui::store_ports::steam::UnreadSession {
            friend: 20,
            timestamp: 23,
            count: 3,
        }])
    }
    fn chat_available(&self) -> bool {
        self.1.is_some()
    }
    async fn open_chat(
        &self,
        identity: (u64, u64),
        friend: u64,
        cancel: CancellationToken,
    ) -> Result<irori_ui::store_ports::steam::SteamChat> {
        let data = self.1.as_ref().expect("social fixture");
        assert_eq!((identity, friend), ((10, 1), 20));
        *data.cancel.lock().unwrap() = Some(cancel);
        Ok(data.connection.lock().unwrap().take().expect("one chat"))
    }
    async fn friends(&self, force: bool) -> Result<Option<Friends>> {
        if let Some(data) = &self.1 {
            return Ok((self.friends_identity() == Some((10, 1))).then(|| data.snapshot.clone()));
        }
        Ok(self.0.friends(force).await?.map(|f| Friends {
            list: f
                .list
                .into_iter()
                .map(|item| SteamFriend {
                    steamid: item.steamid,
                    name: item.name,
                    avatar: item.avatar,
                    profile: item.profile,
                    state: match item.state {
                        irori_steam::FriendState::Online => FriendState::Online,
                        irori_steam::FriendState::Busy => FriendState::Busy,
                        irori_steam::FriendState::Away => FriendState::Away,
                        irori_steam::FriendState::Offline => FriendState::Offline,
                    },
                    playing: item.playing,
                    join: item.join.map(|l| match l {
                        irori_steam::FriendLink::FriendsList => FriendLink::FriendsList,
                        irori_steam::FriendLink::Message(id) => FriendLink::Message(id),
                        irori_steam::FriendLink::JoinLobby { app, lobby, friend } => {
                            FriendLink::JoinLobby { app, lobby, friend }
                        }
                        irori_steam::FriendLink::Connect(addr) => FriendLink::Connect(addr),
                    }),
                })
                .collect(),
            read_at: f.read_at,
        }))
    }
    async fn open_friend_link(&self, _: FriendLink) -> Result<()> {
        Ok(())
    }
    fn client_library_state(&self) -> ClientLibraryState {
        let s = self.0.client_library_state();
        ClientLibraryState {
            mode: from_store_mode(s.mode),
            marker: s.marker,
            own_marker: s.own_marker,
            games: s.games,
            read_at: s.read_at,
            hint_dismissed: s.hint_dismissed,
            can_restart_steam: s.can_restart_steam,
            signed_in: s.signed_in,
            steam_found: s.steam_found,
        }
    }
    fn hidden_games(&self) -> SteamHiddenGames {
        let h = self.0.hidden_games();
        SteamHiddenGames {
            known: h.known,
            count: h.count,
            signed_in: h.signed_in,
            steam_found: h.steam_found,
        }
    }
    fn collections_info(&self) -> SteamCollectionsInfo {
        let c = self.0.collections_info();
        SteamCollectionsInfo {
            known: c.known,
            favourites: c.favourites,
            collections: c.collections,
            collection_items: c
                .collection_items
                .into_iter()
                .map(|i| SteamCollectionPreview {
                    name: i.name,
                    game_count: i.game_count,
                })
                .collect(),
            signed_in: c.signed_in,
            steam_found: c.steam_found,
        }
    }
    async fn dismiss_client_library_hint(&self) -> Result<()> {
        self.0.dismiss_client_library_hint().await
    }
    async fn enable_client_library(&self, mode: ClientLibraryMode) -> Result<()> {
        self.0.enable_client_library(to_store_mode(mode)).await
    }
    async fn read_client_library(&self, restart: bool) -> Result<usize> {
        self.0
            .read_client_library(restart)
            .await
            .map_err(map_client_library_error)
    }
    async fn disable_client_library(&self) -> Result<()> {
        self.0.disable_client_library().await
    }
    async fn forget_client_library(&self) -> Result<()> {
        self.0.forget_client_library().await
    }
    fn steam_dir_path(&self) -> PathBuf {
        self.0.steam_dir_path()
    }
    fn steam_library_folders(&self) -> Vec<PathBuf> {
        self.0.steam_library_folders()
    }
    fn local_remembered_steamids(&self) -> HashSet<String> {
        self.0.local_remembered_steamids()
    }
    fn detected_local_steamid(&self, settings: &AppSettings) -> Option<String> {
        irori_steam::signin::detected_local_steamid(settings)
    }
    fn web_login_input(&self, webview_payload_json: &str) -> Result<String> {
        irori_steam::signin::web_login_input(webview_payload_json)
    }
    fn api_key_login_input(&self, steamid: u64, api_key: &str) -> String {
        irori_steam::signin::api_key_login_input(steamid, api_key)
    }
    fn aurelia_session(&self) -> AureliaSessionState {
        AureliaSessionState::Unknown
    }
    fn set_aurelia_session(&self, _: AureliaSessionState) {}
    fn set_located_aurelia(&self, _: Option<LocatedAurelia>) {}
    fn mark_aurelia_logged_out(&self) {}
    async fn refresh_aurelia_binary(&self) -> Option<LocatedAurelia> {
        None
    }
    async fn refresh_aurelia_session(&self) -> AureliaSessionState {
        AureliaSessionState::Unknown
    }
    fn has_aurelia_client(&self) -> bool {
        false
    }
    async fn aurelia_logout(&self, _: Option<LocatedAurelia>) -> Result<()> {
        Ok(())
    }
    async fn aurelia_login_qr(
        &self,
        _: Option<LocatedAurelia>,
        _: Box<dyn Fn(AureliaQrEvent) + Send + Sync>,
        _: CancellationToken,
    ) -> Result<AureliaQrLoginResult> {
        anyhow::bail!("unused in manage tests")
    }
    async fn detect_mac_bottles(&self) -> Vec<DetectedBottle> {
        Vec::new()
    }
    async fn list_mac_bottle_runtimes(&self) -> Vec<WineInstallation> {
        Vec::new()
    }
    async fn create_managed_mac_bottle_with(
        &self,
        _: Option<WineInstallation>,
        _: Option<String>,
        _: &OpContext,
    ) -> Result<MacSteamBottleConfig> {
        anyhow::bail!("unused in manage tests")
    }
    async fn open_mac_bottle_steam(&self) -> Result<()> {
        Ok(())
    }
    async fn kill_mac_bottle(&self) -> Result<()> {
        Ok(())
    }
}

struct TestLaunchers(Arc<LaunchersStore>);

pub(crate) fn launchers_port(store: Arc<LaunchersStore>) -> Arc<dyn LaunchersPort> {
    Arc::new(TestLaunchers(store))
}

fn to_launcher_kind(kind: LauncherKind) -> irori_launchers::LauncherKind {
    match kind {
        LauncherKind::BattleNet => irori_launchers::LauncherKind::BattleNet,
        LauncherKind::EaApp => irori_launchers::LauncherKind::EaApp,
        LauncherKind::Ubisoft => irori_launchers::LauncherKind::Ubisoft,
        LauncherKind::Rockstar => irori_launchers::LauncherKind::Rockstar,
        LauncherKind::TapTap => irori_launchers::LauncherKind::TapTap,
    }
}

fn from_launcher_kind(kind: irori_launchers::LauncherKind) -> LauncherKind {
    match kind {
        irori_launchers::LauncherKind::BattleNet => LauncherKind::BattleNet,
        irori_launchers::LauncherKind::EaApp => LauncherKind::EaApp,
        irori_launchers::LauncherKind::Ubisoft => LauncherKind::Ubisoft,
        irori_launchers::LauncherKind::Rockstar => LauncherKind::Rockstar,
        irori_launchers::LauncherKind::TapTap => LauncherKind::TapTap,
    }
}

#[irori_core::async_trait]
impl LaunchersPort for TestLaunchers {
    fn default_prefix(&self, launcher: LauncherKind) -> PathBuf {
        self.0.default_prefix(to_launcher_kind(launcher))
    }
    fn statuses(&self) -> Vec<LauncherStatus> {
        self.0
            .statuses()
            .into_iter()
            .map(|s| LauncherStatus {
                launcher: from_launcher_kind(s.launcher),
                setup: s.setup.map(|st| LauncherSetup {
                    prefix: st.prefix,
                    wine: st.wine,
                    set_up_at: st.set_up_at,
                    settings: st.settings,
                }),
                installed: s.installed,
                games: s.games,
                sign_in: match s.sign_in {
                    irori_launchers::LauncherSignIn::SignedIn => LauncherSignIn::SignedIn,
                    irori_launchers::LauncherSignIn::SignedOut => LauncherSignIn::SignedOut,
                    irori_launchers::LauncherSignIn::Unknown => LauncherSignIn::Unknown,
                },
            })
            .collect()
    }
    fn xbox_status(&self) -> XboxStatus {
        let s = self.0.xbox_status();
        XboxStatus {
            supported: s.supported,
            app_installed: s.app_installed,
            games: s.games,
        }
    }
    fn xbox_account_status(&self) -> XboxAccountStatus {
        let s = self.0.xbox_account_status();
        XboxAccountStatus {
            available: s.available,
            gamertag: s.gamertag,
            expired: s.expired,
            titles: s.titles,
        }
    }
    fn has_xbox_account(&self) -> bool {
        self.0.has_xbox_account()
    }
    fn xbox_friends_identity(&self) -> Option<(String, u64)> {
        self.0.xbox_friends_identity()
    }

    async fn xbox_friends(&self, force: bool) -> Result<Option<XboxFriends>> {
        Ok(self.0.xbox_friends(force).await?.map(|f| XboxFriends {
            list: f
                .list
                .into_iter()
                .map(|item| XboxFriend {
                    xuid: item.xuid,
                    gamertag: item.gamertag,
                    picture: item.picture,
                    state: match item.state {
                        irori_launchers::XboxOnlineState::Online => XboxOnlineState::Online,
                        irori_launchers::XboxOnlineState::Away => XboxOnlineState::Away,
                        irori_launchers::XboxOnlineState::Offline => XboxOnlineState::Offline,
                        irori_launchers::XboxOnlineState::Unknown => XboxOnlineState::Unknown,
                    },
                    playing: item.playing,
                    follows_back: item.follows_back,
                    favorite: item.favorite,
                })
                .collect(),
            read_at: f.read_at,
        }))
    }
    async fn open_xbox_app(&self) -> Result<()> {
        self.0.open_xbox_app().await
    }
    fn wine_launchers(&self) -> Vec<LauncherKind> {
        self.0
            .wine_launchers()
            .into_iter()
            .map(from_launcher_kind)
            .collect()
    }
    fn known_launchers(&self) -> Vec<LauncherKind> {
        self.0
            .known_launchers()
            .into_iter()
            .map(from_launcher_kind)
            .collect()
    }
    fn program(&self, launcher: LauncherKind) -> Option<PathBuf> {
        self.0.program(to_launcher_kind(launcher))
    }
    async fn set_up(
        &self,
        launcher: LauncherKind,
        wine: Option<WineInstallation>,
        prefix: Option<PathBuf>,
        ctx: &OpContext,
    ) -> Result<()> {
        self.0
            .set_up(to_launcher_kind(launcher), wine, prefix, ctx)
            .await
    }
    async fn open(&self, launcher: LauncherKind) -> Result<()> {
        self.0.open(to_launcher_kind(launcher)).await
    }
    async fn adopt(
        &self,
        launcher: LauncherKind,
        prefix: PathBuf,
        wine: Option<WineInstallation>,
    ) -> Result<()> {
        self.0.adopt(to_launcher_kind(launcher), prefix, wine).await
    }
    async fn close(&self, launcher: LauncherKind) -> Result<()> {
        self.0.close(to_launcher_kind(launcher)).await
    }
    fn wine_settings(&self, launcher: LauncherKind) -> Option<(WineInstallation, Vec<EnvVar>)> {
        self.0.wine_settings(to_launcher_kind(launcher))
    }
    async fn set_wine_settings(
        &self,
        launcher: LauncherKind,
        wine: WineInstallation,
        variables: Vec<EnvVar>,
    ) -> Result<()> {
        self.0
            .set_wine_settings(to_launcher_kind(launcher), wine, variables)
            .await
    }
    async fn forget(&self, launcher: LauncherKind) -> Result<()> {
        self.0.forget(to_launcher_kind(launcher)).await
    }
    async fn refresh(&self, full: bool) -> Result<()> {
        self.0.refresh(full).await
    }
    async fn logout(&self) -> Result<()> {
        self.0.logout().await
    }
}
