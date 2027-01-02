//! `SteamPort` implementation backed by `irori_steam::SteamStore`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;
use irori_runtime::aurelia::LocatedAurelia;
use irori_settings_schema::{AppSettings, MacSteamBottleConfig, OpContext, WineInstallation};
use irori_steam::aurelia::{AureliaClient, AureliaQrEvent as RawQrEvent, AureliaSessionState as RawSession};
use irori_steam::{
    ClientLibraryError as RawLibErr, ClientLibraryMode as RawMode, FriendLink as RawLink,
    FriendState as RawFriendState, SteamStore,
};
use irori_ui::store_ports::steam::{
    AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryError,
    ClientLibraryMode, ClientLibraryState, CompatTools, DetectedBottle, FriendLink, FriendState,
    Friends, LaunchOptionsState, SteamCollectionPreview, SteamCollectionsInfo, SteamFriend,
    SteamGuideOverlayState, SteamHiddenGames, SteamPort, SteamRunning,
};

struct SteamPortImpl(Arc<SteamStore>);

pub(super) fn new(store: Arc<SteamStore>) -> Arc<dyn SteamPort> {
    Arc::new(SteamPortImpl(store))
}

bidir_enum!(from_store_mode, to_store_mode, RawMode, ClientLibraryMode, { Off, Once, Keep });
bidir_enum!(from_store_link, to_store_link, RawLink, FriendLink, {
    FriendsList, Message(id), JoinLobby { app, lobby, friend }, Connect(addr)
});
bidir_enum!(from_store_session, to_store_session, RawSession, AureliaSessionState, {
    Unknown, LoggedOut, LoggedIn { account, steam_id }, Offline
});
oneway_enum!(from_friend_state, RawFriendState => FriendState, { Online, Busy, Away, Offline });
oneway_enum!(from_qr_event, RawQrEvent => AureliaQrEvent, { Challenge(url), Scanned });

fn map_client_library_error(err: anyhow::Error) -> anyhow::Error {
    let Some(e) = err.chain().find_map(|c| c.downcast_ref::<RawLibErr>()) else {
        return err;
    };
    anyhow::Error::new(match *e {
        RawLibErr::NotRunning => ClientLibraryError::NotRunning,
        RawLibErr::DebuggingOff { millennium } => ClientLibraryError::DebuggingOff { millennium },
        RawLibErr::NotSteam { port } => ClientLibraryError::NotSteam { port },
        RawLibErr::Starting => ClientLibraryError::Starting,
        RawLibErr::Unsupported => ClientLibraryError::Unsupported,
        RawLibErr::SteamSession => ClientLibraryError::SteamSession,
    })
}

fn map_steam_running_error(err: anyhow::Error) -> anyhow::Error {
    if err.chain().any(|c| c.downcast_ref::<irori_steam::SteamRunning>().is_some()) {
        anyhow::Error::new(SteamRunning)
    } else {
        err
    }
}

impl SteamPortImpl {
    fn resolve_aurelia(&self, fallback: Option<LocatedAurelia>) -> Result<AureliaClient> {
        self.0
            .aurelia_client()
            .or_else(|| fallback.as_ref().map(AureliaClient::from_located))
            .ok_or_else(|| anyhow::anyhow!("Aurelia CLI is not available"))
    }
}

#[irori_core::async_trait]
impl SteamPort for SteamPortImpl {
    async fn compat_tools(&self, app: &str) -> Result<CompatTools> {
        let s = self.0.compat_tools(app).await?;
        Ok(CompatTools {
            installed: s.tools.into_iter().map(|t| (t.name, t.display_name)).collect(),
            current: s.current,
            running: s.steam_running,
            can_close: s.can_close_steam,
        })
    }
    async fn set_compat_tool(&self, app: &str, tool: Option<&str>) -> Result<()> {
        self.0.set_compat_tool(app, tool).await.map_err(map_steam_running_error)
    }
    async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState> {
        let s = self.0.launch_options(app_name).await?;
        Ok(move_fields!(s => LaunchOptionsState { line, steam_running, can_close_steam }))
    }
    async fn set_launch_options(&self, app_name: &str, line: Option<String>) -> Result<()> {
        self.0.set_launch_options(app_name, line).await.map_err(map_steam_running_error)
    }
    async fn guide_overlay_state(&self) -> Result<SteamGuideOverlayState> {
        let s = self.0.guide_overlay_state().await?;
        Ok(move_fields!(s => SteamGuideOverlayState { available, accounts, disabled, steam_running, can_close_steam }))
    }
    async fn set_guide_overlay_disabled(&self, disabled: bool) -> Result<usize> {
        self.0.set_guide_overlay_disabled(disabled).await.map_err(map_steam_running_error)
    }
    async fn close_steam(&self) -> Result<()> {
        self.0.close_steam().await
    }
    fn has_account(&self) -> bool {
        self.0.has_account()
    }
    async fn friends(&self, force: bool) -> Result<Option<Friends>> {
        Ok(self.0.friends(force).await?.map(|f| Friends {
            list: f.list.into_iter().map(|item| move_fields!(item => SteamFriend {
                steamid, name, avatar, profile, playing;
                state: from_friend_state(item.state),
                join: item.join.map(from_store_link),
            })).collect(),
            read_at: f.read_at,
        }))
    }
    async fn open_friend_link(&self, link: FriendLink) -> Result<()> {
        self.0.open_friend_link(to_store_link(link)).await
    }
    fn client_library_state(&self) -> ClientLibraryState {
        let s = self.0.client_library_state();
        move_fields!(s => ClientLibraryState {
            marker, own_marker, games, read_at, hint_dismissed, can_restart_steam, signed_in, steam_found;
            mode: from_store_mode(s.mode),
        })
    }
    fn hidden_games(&self) -> SteamHiddenGames {
        let h = self.0.hidden_games();
        move_fields!(h => SteamHiddenGames { known, count, signed_in, steam_found })
    }
    fn collections_info(&self) -> SteamCollectionsInfo {
        let c = self.0.collections_info();
        move_fields!(c => SteamCollectionsInfo {
            known, favourites, collections, signed_in, steam_found;
            collection_items: c.collection_items.into_iter().map(|i| move_fields!(i => SteamCollectionPreview { name, game_count })).collect(),
        })
    }
    async fn dismiss_client_library_hint(&self) -> Result<()> {
        self.0.dismiss_client_library_hint().await
    }
    async fn enable_client_library(&self, mode: ClientLibraryMode) -> Result<()> {
        self.0.enable_client_library(to_store_mode(mode)).await
    }
    async fn read_client_library(&self, restart: bool) -> Result<usize> {
        self.0.read_client_library(restart).await.map_err(map_client_library_error)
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
        self.resolve_aurelia(fallback)?.logout().await?;
        self.0.mark_aurelia_logged_out();
        Ok(())
    }
    async fn aurelia_login_qr(
        &self,
        fallback: Option<LocatedAurelia>,
        on_event: Box<dyn Fn(AureliaQrEvent) + Send + Sync>,
        cancel: CancellationToken,
    ) -> Result<AureliaQrLoginResult> {
        let res = self.resolve_aurelia(fallback)?.login_qr(move |ev| on_event(from_qr_event(ev)), cancel).await?;
        Ok(move_fields!(res => AureliaQrLoginResult { account, steam_id }))
    }
    async fn detect_mac_bottles(&self) -> Vec<DetectedBottle> {
        self.0.detect_mac_bottles().await.into_iter().map(|b| move_fields!(b => DetectedBottle {
            kind, name, prefix_path, steam_dir, steam_exe, wine_bin, installed_games
        })).collect()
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
        self.0.create_managed_mac_bottle_with(custom_wine, prefix_name, ctx).await
    }
    async fn open_mac_bottle_steam(&self) -> Result<()> {
        self.0.open_mac_bottle_steam().await
    }
    async fn kill_mac_bottle(&self) -> Result<()> {
        self.0.kill_mac_bottle().await
    }
}

#[cfg(test)]
mod tests;
