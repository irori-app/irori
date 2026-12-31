#![cfg(test)]

use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::{Result, bail};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest,
    UserInfo,
};
use irori_settings_schema::{LaunchRequest, OpContext};

pub(crate) fn init_test_paths() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        if !Paths::init(Paths::under(tmp.path())) {
            tracing::debug!("Paths already initialized in test process");
        }
        tmp
    });
    dir.path()
}

pub(crate) struct StubStore {
    pub runner: Runner,
    pub games: Vec<Arc<GameInfo>>,
}

impl StubStore {
    pub fn new(runner: Runner, games: Vec<GameInfo>) -> Self {
        Self {
            runner,
            games: games.into_iter().map(Arc::new).collect(),
        }
    }
}

pub(crate) fn win_game(runner: Runner, app: &str, title: &str) -> GameInfo {
    GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        is_installed: true,
        platforms: vec![InstallPlatform::Windows],
        install: Some(InstalledInfo {
            install_path: "/tmp/fake-install".into(),
            executable: "game.exe".into(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    }
    .finalize()
}

#[irori_core::async_trait]
impl Store<irori_settings_schema::GameSettings> for StubStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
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
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}
