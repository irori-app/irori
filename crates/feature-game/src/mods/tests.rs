//! Offline GPUI regression tests for [`ModsPanel`] and its dialogs.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
use irori_core::{
    DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs,
    Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_services::Backend;

use super::ModsPanel;

struct SingleGameStore {
    game: Arc<GameInfo>,
}

#[async_trait]
impl Store for SingleGameStore {
    fn runner(&self) -> Runner {
        self.game.runner()
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
        anyhow::bail!("not supported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.game.clone()]
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        (app_name == self.game.app_name).then(|| self.game.clone())
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> anyhow::Result<InstallInfo> {
        Ok(InstallInfo {
            app_name: app_name.into(),
            platform,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

fn settle() {
    std::thread::sleep(Duration::from_millis(50));
}

#[gpui_kit::test]
fn open_nexus_from_panel_update_does_not_panic(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = crate::ui_tests::test_root();
    let install_dir = root.join("nexus-regression-game");
    std::fs::create_dir_all(&install_dir).expect("create install dir");

    // Pre-seed fresh Thunderstore ecosystem cache so ModsPanel never hits the network.
    let ts_cache = Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json");
    irori_core::json_store::write(
        &ts_cache,
        &serde_json::json!({
            "communities": [],
            "loaderPackages": []
        }),
    )
    .expect("seed thunderstore cache");

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "nexus-regression-1".into(),
            title: "Skyrim Special Edition".into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let store_game = game.clone();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SingleGameStore { game: store_game }) as DynStore]
    })
    .expect("start offline backend");

    let deadline = Instant::now() + Duration::from_secs(10);
    while backend.library().get(&game_id).is_none() {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    let shared = backend.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });

    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| ModsPanel::new(game.clone(), window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();

    // Exact call pattern used by the Mods tab "Add -> Nexus Mods" menu item:
    // `e.update(cx, |p, cx| ModsPanel::open_nexus(p, w, cx))`.
    let has_dialog = cx
        .update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.open_nexus(window, cx));
            window.has_active_dialog(cx)
        })
        .expect("update window");
    assert!(has_dialog, "Nexus Mods dialog should open");

    settle();
    cx.run_until_parked();

    let still_open = cx
        .update_window(handle, |_, window, cx| window.has_active_dialog(cx))
        .expect("window");
    assert!(
        still_open,
        "Nexus Mods dialog should remain open after render"
    );
}
