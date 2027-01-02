//! Store handles and narrow store bridges the shell hands to the settings
//! feature for store-specific panels (the backend only exposes `dyn Store<irori_settings_schema::GameSettings>`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use gpui_kit::{App, Global};
use irori_ui::store_ports::steam::SteamPort;

/// Boxed `Send` future returned by [`LaunchBoxStore`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Narrow bridge from the ROM library store for the LaunchBox settings panel.
pub trait LaunchBoxStore: Send + Sync {
    /// Bytes used on disk by the stored LaunchBox metadata list, if present.
    fn launchbox_stored(&self) -> BoxFuture<'_, Option<u64>>;
    /// Whether the stored LaunchBox metadata list includes physical media entries.
    fn launchbox_has_physical_media(&self) -> BoxFuture<'_, bool>;
    /// Remove the stored LaunchBox metadata list from disk.
    fn remove_launchbox(&self) -> BoxFuture<'_, anyhow::Result<()>>;
}

/// Give the settings feature the Steam capability port, enabling launch
/// options editing for Steam games.
///
/// Call once at startup, after `irori_ui::init` and before the settings page
/// is first opened; forms built earlier keep hiding the groups. Passing
/// `None` (the store disabled) hides its group. A later call replaces the
/// handles.
pub fn install_store_handles(steam: Option<Arc<dyn SteamPort>>, cx: &mut App) {
    irori_ui::store_ports::install_steam_port(steam, cx);
}

struct EmulationHandle(Arc<dyn LaunchBoxStore>);

impl Global for EmulationHandle {}

/// Give the settings feature the LaunchBox storage bridge, for the LaunchBox
/// panel of Advanced -> Artwork (the stored game list and removing it).
pub fn install_emulation_store(store: Arc<dyn LaunchBoxStore>, cx: &mut App) {
    cx.set_global(EmulationHandle(store));
}

/// The LaunchBox storage bridge, when the shell installed it.
pub(crate) fn emulation(cx: &App) -> Option<Arc<dyn LaunchBoxStore>> {
    cx.try_global::<EmulationHandle>().map(|h| h.0.clone())
}

/// The Steam port, when the shell installed it.
pub(crate) fn steam(cx: &App) -> Option<Arc<dyn SteamPort>> {
    irori_ui::store_ports::steam_port(cx)
}

#[cfg(test)]
pub(crate) fn test_steam_port(store: Arc<irori_steam::SteamStore>) -> Arc<dyn SteamPort> {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use anyhow::Result;
    use irori_core::CancellationToken;
    use irori_runtime::aurelia::LocatedAurelia;
    use irori_settings_schema::{AppSettings, MacSteamBottleConfig, OpContext, WineInstallation};
    use irori_ui::store_ports::steam::{
        AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryMode,
        ClientLibraryState, DetectedBottle, FriendLink, Friends, LaunchOptionsState,
        SteamCollectionsInfo, SteamGuideOverlayState, SteamHiddenGames, SteamRunning,
    };

    struct TestSteamPort(Arc<irori_steam::SteamStore>);

    #[irori_core::async_trait]
    impl SteamPort for TestSteamPort {
        async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState> {
            self.0.launch_options(app_name).await
        }
        async fn apply_edit(
            &self,
            app: &str,
            edit: irori_settings_schema::steam_sync::SteamEdit,
            restart: bool,
        ) -> Result<bool> {
            self.0
                .apply_checked_launch_options(app, edit, restart)
                .await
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
        async fn guide_overlay_state(&self) -> Result<SteamGuideOverlayState> {
            let s = self.0.guide_overlay_state().await?;
            Ok(SteamGuideOverlayState {
                available: s.available,
                accounts: s.accounts,
                disabled: s.disabled,
                steam_running: s.steam_running,
                can_close_steam: s.can_close_steam,
            })
        }
        async fn set_guide_overlay_disabled(&self, disabled: bool) -> Result<usize> {
            self.0
                .set_guide_overlay_disabled(disabled)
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
        fn has_account(&self) -> bool {
            false
        }
        async fn friends(&self, _: bool) -> Result<Option<Friends>> {
            Ok(None)
        }
        async fn open_friend_link(&self, _: FriendLink) -> Result<()> {
            Ok(())
        }
        fn client_library_state(&self) -> ClientLibraryState {
            ClientLibraryState {
                mode: ClientLibraryMode::Off,
                marker: false,
                own_marker: false,
                games: 0,
                read_at: None,
                hint_dismissed: false,
                can_restart_steam: false,
                signed_in: false,
                steam_found: false,
            }
        }
        fn hidden_games(&self) -> SteamHiddenGames {
            SteamHiddenGames {
                known: false,
                count: 0,
                signed_in: false,
                steam_found: false,
            }
        }
        fn collections_info(&self) -> SteamCollectionsInfo {
            SteamCollectionsInfo {
                known: false,
                favourites: 0,
                collections: 0,
                collection_items: Vec::new(),
                signed_in: false,
                steam_found: false,
            }
        }
        async fn dismiss_client_library_hint(&self) -> Result<()> {
            Ok(())
        }
        async fn enable_client_library(&self, _: ClientLibraryMode) -> Result<()> {
            Ok(())
        }
        async fn read_client_library(&self, _: bool) -> Result<usize> {
            Ok(0)
        }
        async fn disable_client_library(&self) -> Result<()> {
            Ok(())
        }
        async fn forget_client_library(&self) -> Result<()> {
            Ok(())
        }
        fn steam_dir_path(&self) -> PathBuf {
            PathBuf::new()
        }
        fn steam_library_folders(&self) -> Vec<PathBuf> {
            self.0.steam_library_folders()
        }
        fn local_remembered_steamids(&self) -> HashSet<String> {
            HashSet::new()
        }
        fn detected_local_steamid(&self, _: &AppSettings) -> Option<String> {
            None
        }
        fn web_login_input(&self, _: &str) -> Result<String> {
            Ok(String::new())
        }
        fn api_key_login_input(&self, _: u64, _: &str) -> String {
            String::new()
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
            anyhow::bail!("unused in settings tests")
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
            anyhow::bail!("unused in settings tests")
        }
        async fn open_mac_bottle_steam(&self) -> Result<()> {
            Ok(())
        }
        async fn kill_mac_bottle(&self) -> Result<()> {
            Ok(())
        }
    }

    Arc::new(TestSteamPort(store))
}
