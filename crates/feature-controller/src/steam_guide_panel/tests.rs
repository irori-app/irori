use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_core::anyhow::{self, Result};
use irori_core::cmd_spec::CancellationToken;
use irori_runtime::aurelia::LocatedAurelia;
use irori_services::Backend;
use irori_settings_schema::{AppSettings, MacSteamBottleConfig, OpContext, WineInstallation};
use irori_ui::store_ports::steam::{
    AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryMode,
    ClientLibraryState, DetectedBottle, FriendLink, Friends, LaunchOptionsState,
    SteamCollectionsInfo, SteamGuideOverlayState, SteamHiddenGames, SteamPort, SteamRunning,
};

use super::*;

struct FakeSteamPort {
    disabled: AtomicBool,
    running: AtomicBool,
    close_calls: AtomicUsize,
}

#[irori_core::async_trait]
impl SteamPort for FakeSteamPort {
    async fn launch_options(&self, _: &str) -> Result<LaunchOptionsState> {
        Ok(LaunchOptionsState {
            line: None,
            steam_running: self.running.load(Ordering::Relaxed),
            can_close_steam: true,
            ..Default::default()
        })
    }
    async fn set_launch_options(&self, _: &str, _: Option<String>) -> Result<()> {
        Ok(())
    }
    fn steam_library_folders(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    async fn guide_overlay_state(&self) -> Result<SteamGuideOverlayState> {
        Ok(SteamGuideOverlayState {
            available: true,
            accounts: 2,
            disabled: self.disabled.load(Ordering::Relaxed),
            steam_running: self.running.load(Ordering::Relaxed),
            can_close_steam: true,
        })
    }
    async fn set_guide_overlay_disabled(&self, disabled: bool) -> Result<usize> {
        if self.running.load(Ordering::Relaxed) {
            return Err(SteamRunning.into());
        }
        self.disabled.store(disabled, Ordering::Relaxed);
        Ok(2)
    }
    async fn close_steam(&self) -> Result<()> {
        self.close_calls.fetch_add(1, Ordering::Relaxed);
        self.running.store(false, Ordering::Relaxed);
        Ok(())
    }
    fn has_account(&self) -> bool {
        true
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
            steam_found: true,
        }
    }
    fn hidden_games(&self) -> SteamHiddenGames {
        Default::default()
    }
    fn collections_info(&self) -> SteamCollectionsInfo {
        Default::default()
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
        Ok(AureliaQrLoginResult::default())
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
        anyhow::bail!("unused")
    }
    async fn open_mac_bottle_steam(&self) -> Result<()> {
        Ok(())
    }
    async fn kill_mac_bottle(&self) -> Result<()> {
        Ok(())
    }
}

#[gpui_kit::test]
fn steam_guide_overlay_toggle_defaults_off_and_updates_when_steam_is_closed(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let root = tempfile::tempdir().expect("temp dir").keep();
    irori_core::Paths::init(irori_core::Paths::under(&root));
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    cx.executor().allow_parking();
    let fake = Arc::new(FakeSteamPort {
        disabled: AtomicBool::new(false),
        running: AtomicBool::new(false),
        close_calls: AtomicUsize::new(0),
    });
    let fake_port: Arc<dyn SteamPort> = fake.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        irori_ui::store_ports::install_steam_port(Some(fake_port), cx);
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(600.)),
        ))),
        ..Default::default()
    };
    let (handle, panel) = cx.update(|cx| {
        let mut view = None;
        let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let p = cx.new(|cx| SteamGuideOverlayPanel::new(window, cx));
                view = Some(p.clone());
                gpui_kit::component::Root::new(p, window, cx)
            })
        })
        .expect("open window");
        (handle, view.expect("panel"))
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        vcx.run_until_parked();
        if vcx.read(|cx| !panel.read(cx).loading) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert!(!p.loading);
        assert!(p.state.available);
        assert_eq!(p.state.accounts, 2);
        assert!(!p.state.disabled, "toggle defaults to off");
    });

    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.request_toggle(true, window, cx));
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        vcx.run_until_parked();
        if vcx.read(|cx| panel.read(cx).state.disabled && !panel.read(cx).saving) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(fake.disabled.load(Ordering::Relaxed));
    assert_eq!(fake.close_calls.load(Ordering::Relaxed), 0);

    // When Steam is running, request_toggle opens the confirmation dialog instead of writing immediately.
    fake.running.store(true, Ordering::Relaxed);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.request_toggle(false, window, cx));
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        vcx.run_until_parked();
        if vcx.read(|cx| !panel.read(cx).saving && panel.read(cx).state.steam_running) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        fake.disabled.load(Ordering::Relaxed),
        "must not write while Steam is running before confirmation"
    );
}
