//! `SteamPort` implementation backed by `irori_steam::SteamStore`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::process::CancellationToken;
use irori_core::{AppSettings, MacSteamBottleConfig, OpContext, WineInstallation};
use irori_runtime::aurelia::LocatedAurelia;
use irori_steam::SteamStore;
use irori_steam::aurelia::AureliaClient;
use irori_ui::store_ports::steam::{
    AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryError,
    ClientLibraryMode, ClientLibraryState, DetectedBottle, FriendLink, FriendState, Friends,
    LaunchOptionsState, SteamCollectionPreview, SteamCollectionsInfo, SteamFriend,
    SteamHiddenGames, SteamPort, SteamRunning,
};

struct SteamPortImpl(Arc<SteamStore>);

pub(super) fn new(store: Arc<SteamStore>) -> Arc<dyn SteamPort> {
    Arc::new(SteamPortImpl(store))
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

fn map_steam_running_error(err: anyhow::Error) -> anyhow::Error {
    if err
        .chain()
        .any(|cause| cause.downcast_ref::<irori_steam::SteamRunning>().is_some())
    {
        anyhow::Error::new(SteamRunning)
    } else {
        err
    }
}

fn from_store_link(link: irori_steam::FriendLink) -> FriendLink {
    match link {
        irori_steam::FriendLink::FriendsList => FriendLink::FriendsList,
        irori_steam::FriendLink::Message(id) => FriendLink::Message(id),
        irori_steam::FriendLink::JoinLobby { app, lobby, friend } => {
            FriendLink::JoinLobby { app, lobby, friend }
        }
        irori_steam::FriendLink::Connect(addr) => FriendLink::Connect(addr),
    }
}

fn to_store_link(link: FriendLink) -> irori_steam::FriendLink {
    match link {
        FriendLink::FriendsList => irori_steam::FriendLink::FriendsList,
        FriendLink::Message(id) => irori_steam::FriendLink::Message(id),
        FriendLink::JoinLobby { app, lobby, friend } => {
            irori_steam::FriendLink::JoinLobby { app, lobby, friend }
        }
        FriendLink::Connect(addr) => irori_steam::FriendLink::Connect(addr),
    }
}

fn from_store_session(s: irori_steam::aurelia::AureliaSessionState) -> AureliaSessionState {
    match s {
        irori_steam::aurelia::AureliaSessionState::Unknown => AureliaSessionState::Unknown,
        irori_steam::aurelia::AureliaSessionState::LoggedOut => AureliaSessionState::LoggedOut,
        irori_steam::aurelia::AureliaSessionState::LoggedIn { account, steam_id } => {
            AureliaSessionState::LoggedIn { account, steam_id }
        }
        irori_steam::aurelia::AureliaSessionState::Offline => AureliaSessionState::Offline,
    }
}

fn to_store_session(s: AureliaSessionState) -> irori_steam::aurelia::AureliaSessionState {
    match s {
        AureliaSessionState::Unknown => irori_steam::aurelia::AureliaSessionState::Unknown,
        AureliaSessionState::LoggedOut => irori_steam::aurelia::AureliaSessionState::LoggedOut,
        AureliaSessionState::LoggedIn { account, steam_id } => {
            irori_steam::aurelia::AureliaSessionState::LoggedIn { account, steam_id }
        }
        AureliaSessionState::Offline => irori_steam::aurelia::AureliaSessionState::Offline,
    }
}

#[irori_core::async_trait]
impl SteamPort for SteamPortImpl {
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
            .map_err(map_steam_running_error)
    }

    async fn close_steam(&self) -> Result<()> {
        self.0.close_steam().await
    }

    fn has_account(&self) -> bool {
        self.0.has_account()
    }

    async fn friends(&self, force: bool) -> Result<Option<Friends>> {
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
                    join: item.join.map(from_store_link),
                })
                .collect(),
            read_at: f.read_at,
        }))
    }

    async fn open_friend_link(&self, link: FriendLink) -> Result<()> {
        self.0.open_friend_link(to_store_link(link)).await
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
        from_store_session(self.0.aurelia_session())
    }

    fn set_aurelia_session(&self, state: AureliaSessionState) {
        self.0.set_aurelia_session(to_store_session(state));
    }

    fn set_located_aurelia(&self, located: Option<LocatedAurelia>) {
        self.0.set_located_aurelia(located);
    }

    fn mark_aurelia_logged_out(&self) {
        self.0.mark_aurelia_logged_out();
    }

    async fn refresh_aurelia_binary(&self) -> Option<LocatedAurelia> {
        self.0.refresh_aurelia_binary().await
    }

    async fn refresh_aurelia_session(&self) -> AureliaSessionState {
        from_store_session(self.0.refresh_aurelia_session().await)
    }

    fn has_aurelia_client(&self) -> bool {
        self.0.aurelia_client().is_some()
    }

    async fn aurelia_logout(&self, fallback: Option<LocatedAurelia>) -> Result<()> {
        let client = self
            .0
            .aurelia_client()
            .or_else(|| fallback.as_ref().map(AureliaClient::from_located))
            .ok_or_else(|| anyhow::anyhow!("Aurelia CLI is not available"))?;
        client.logout().await?;
        self.0.mark_aurelia_logged_out();
        Ok(())
    }

    async fn aurelia_login_qr(
        &self,
        fallback: Option<LocatedAurelia>,
        on_event: Box<dyn Fn(AureliaQrEvent) + Send + Sync>,
        cancel: CancellationToken,
    ) -> Result<AureliaQrLoginResult> {
        let client = self
            .0
            .aurelia_client()
            .or_else(|| fallback.as_ref().map(AureliaClient::from_located))
            .ok_or_else(|| anyhow::anyhow!("Aurelia CLI is not available"))?;
        let res = client
            .login_qr(
                move |ev| match ev {
                    irori_steam::aurelia::AureliaQrEvent::Challenge(url) => {
                        on_event(AureliaQrEvent::Challenge(url));
                    }
                    irori_steam::aurelia::AureliaQrEvent::Scanned => {
                        on_event(AureliaQrEvent::Scanned);
                    }
                },
                cancel,
            )
            .await?;
        Ok(AureliaQrLoginResult {
            account: res.account,
            steam_id: res.steam_id,
        })
    }

    async fn detect_mac_bottles(&self) -> Vec<DetectedBottle> {
        self.0
            .detect_mac_bottles()
            .await
            .into_iter()
            .map(|b| DetectedBottle {
                kind: b.kind,
                name: b.name,
                prefix_path: b.prefix_path,
                steam_dir: b.steam_dir,
                steam_exe: b.steam_exe,
                wine_bin: b.wine_bin,
                installed_games: b.installed_games,
            })
            .collect()
    }

    async fn list_mac_bottle_runtimes(&self) -> Vec<WineInstallation> {
        self.0.list_mac_bottle_runtimes().await
    }

    async fn create_managed_mac_bottle_with(
        &self,
        custom_wine: Option<WineInstallation>,
        prefix_name: Option<String>,
        ctx: &OpContext,
    ) -> Result<MacSteamBottleConfig> {
        self.0
            .create_managed_mac_bottle_with(custom_wine, prefix_name, ctx)
            .await
    }

    async fn open_mac_bottle_steam(&self) -> Result<()> {
        self.0.open_mac_bottle_steam().await
    }

    async fn kill_mac_bottle(&self) -> Result<()> {
        self.0.kill_mac_bottle().await
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use super::*;

    #[test]
    fn error_mappers_preserve_typed_errors_across_context_chains() {
        let cases = [
            (
                irori_steam::ClientLibraryError::NotRunning,
                ClientLibraryError::NotRunning,
            ),
            (
                irori_steam::ClientLibraryError::DebuggingOff { millennium: false },
                ClientLibraryError::DebuggingOff { millennium: false },
            ),
            (
                irori_steam::ClientLibraryError::DebuggingOff { millennium: true },
                ClientLibraryError::DebuggingOff { millennium: true },
            ),
            (
                irori_steam::ClientLibraryError::NotSteam { port: 8080 },
                ClientLibraryError::NotSteam { port: 8080 },
            ),
            (
                irori_steam::ClientLibraryError::Starting,
                ClientLibraryError::Starting,
            ),
            (
                irori_steam::ClientLibraryError::Unsupported,
                ClientLibraryError::Unsupported,
            ),
            (
                irori_steam::ClientLibraryError::SteamSession,
                ClientLibraryError::SteamSession,
            ),
        ];

        for (src, expected) in cases {
            let wrapped = anyhow::Error::new(src).context("reading steam client");
            let mapped = map_client_library_error(wrapped);
            assert_eq!(mapped.downcast_ref::<ClientLibraryError>(), Some(&expected));
        }

        let other = anyhow::anyhow!("unrelated steam error");
        let passed = map_client_library_error(other);
        assert!(passed.downcast_ref::<ClientLibraryError>().is_none());
        assert!(format!("{passed:#}").contains("unrelated steam error"));

        let running = anyhow::Error::new(irori_steam::SteamRunning).context("saving launch opts");
        let mapped_running = map_steam_running_error(running);
        assert!(mapped_running.downcast_ref::<SteamRunning>().is_some());

        let non_running = map_steam_running_error(anyhow::anyhow!("io error"));
        assert!(non_running.downcast_ref::<SteamRunning>().is_none());
    }

    #[test]
    fn enum_round_trips_preserve_all_variants() {
        for mode in [
            ClientLibraryMode::Off,
            ClientLibraryMode::Once,
            ClientLibraryMode::Keep,
        ] {
            assert_eq!(from_store_mode(to_store_mode(mode)), mode);
        }

        let links = [
            FriendLink::FriendsList,
            FriendLink::Message(76561197960265729),
            FriendLink::JoinLobby {
                app: 620,
                lobby: 99,
                friend: 76561197960265729,
            },
            FriendLink::Connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 27015)),
        ];
        for link in links {
            assert_eq!(from_store_link(to_store_link(link)), link);
        }

        let sessions = [
            AureliaSessionState::Unknown,
            AureliaSessionState::LoggedOut,
            AureliaSessionState::LoggedIn {
                account: Some("alice".into()),
                steam_id: Some(76561197960265729),
            },
            AureliaSessionState::Offline,
        ];
        for session in sessions {
            assert_eq!(
                from_store_session(to_store_session(session.clone())),
                session
            );
        }
    }

    #[tokio::test]
    async fn steam_port_offline_state_and_aurelia_session_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let steam_dir = dir.path().join("steam");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&steam_dir).unwrap();
        let store = SteamStore::with_layout(
            irori_core::EventBus::new(),
            Arc::new(|| Arc::new(AppSettings::default())),
            steam_dir.clone(),
            &data_dir,
            Default::default(),
        );
        let port = new(store);

        assert!(!port.has_account());
        assert_eq!(port.steam_dir_path(), steam_dir);
        assert_eq!(port.client_library_state().mode, ClientLibraryMode::Off);
        assert!(!port.hidden_games().known);
        assert!(!port.collections_info().known);
        assert!(!port.has_aurelia_client());

        assert_eq!(port.aurelia_session(), AureliaSessionState::Unknown);
        let logged_in = AureliaSessionState::LoggedIn {
            account: Some("player".into()),
            steam_id: Some(76561197960265729),
        };
        port.set_aurelia_session(logged_in.clone());
        assert_eq!(port.aurelia_session(), logged_in);
        port.mark_aurelia_logged_out();
        assert_eq!(port.aurelia_session(), AureliaSessionState::LoggedOut);

        let api_input =
            port.api_key_login_input(76561197960265729, "0123456789abcdef0123456789abcdef");
        assert!(api_input.contains("76561197960265729"));
        assert!(port.web_login_input("{}").is_err());
        assert!(port.aurelia_logout(None).await.is_err());
        assert!(
            port.aurelia_login_qr(None, Box::new(|_| {}), CancellationToken::new())
                .await
                .is_err()
        );

        // Constant and helper parity with `irori_steam`.
        assert_eq!(
            irori_ui::store_ports::steam::STEAM_LOGIN_URL,
            irori_steam::signin::STEAM_LOGIN_URL
        );
        assert_eq!(
            irori_ui::store_ports::steam::STEAM_API_KEY_URL,
            irori_steam::signin::STEAM_API_KEY_URL
        );
        assert_eq!(
            irori_ui::store_ports::steam::STEAM_PRIVACY_URL,
            irori_steam::signin::STEAM_PRIVACY_URL
        );
        for raw in [
            "76561197960265729",
            "https://steamcommunity.com/profiles/76561197960265729/",
            "12345",
        ] {
            assert_eq!(
                irori_ui::store_ports::steam::parse_steamid_input(raw).ok(),
                irori_steam::signin::parse_steamid_input(raw).ok()
            );
        }
        for key in ["0123456789abcdef0123456789ABCDEF", "too-short"] {
            assert_eq!(
                irori_ui::store_ports::steam::validate_api_key(key).ok(),
                irori_steam::signin::validate_api_key(key).ok()
            );
        }
        let wine_bin = std::path::Path::new(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
        );
        assert_eq!(
            irori_ui::store_ports::steam::runtime_display_name(wine_bin),
            irori_steam::bottle::runtime_display_name(wine_bin)
        );
    }
}
