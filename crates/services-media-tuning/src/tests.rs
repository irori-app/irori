//! Shared test helpers for `irori-services-media-tuning` unit tests.

use std::path::Path;
use std::sync::{Arc, Once};

use anyhow::{Result, bail};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext};

pub(crate) fn isolate_paths() {
    static ONCE: Once = Once::new();
    let root = std::env::temp_dir().join(format!(
        "irori-services-media-tuning-{}",
        std::process::id()
    ));
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
}

pub(crate) struct PlayStore {
    pub(crate) game: Arc<GameInfo>,
    pub(crate) command: irori_core::cmd_spec::CommandSpec,
    pub(crate) saves_fail: bool,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for PlayStore {
    fn runner(&self) -> Runner {
        self.game.runner()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo::default())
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
        vec![self.game.clone()]
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        (app == self.game.app_name).then(|| self.game.clone())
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
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn sync_saves(
        &self,
        _: &str,
        _: irori_core::SyncDirection,
        _: &str,
        _: OpContext,
    ) -> Result<String> {
        if self.saves_fail {
            bail!("saves failed")
        }
        Ok(String::new())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        Ok(LaunchPlan {
            command: self.command.clone(),
            watch: None,
            track_wineserver: false,
        })
    }
}
