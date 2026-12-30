//! Launch-hook dispatch helpers invoked across [`Backend::launch_with_inner`]
//! and [`Backend::finish_session`].

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use irori_core::{GameId, GameInfo};
use irori_settings_schema::{AppSettings, GameSettings, SandboxSettings};

use crate::Backend;
use crate::extensions::SessionHandle;

impl Backend {
    pub(super) async fn run_before_prepare_hooks(&self, id: &GameId) {
        for hook in self.extensions.launch_hooks() {
            hook.before_prepare(self, id).await;
        }
    }

    pub(super) async fn run_apply_wine_env_hooks(
        &self,
        id: &GameId,
        game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        for hook in self.extensions.launch_hooks() {
            hook.apply_wine_env(self, id, game, env).await;
        }
    }

    pub(super) async fn run_deploy_before_launch_hooks(
        &self,
        id: &GameId,
        game: &GameInfo,
        log_file: &Path,
    ) -> Result<bool> {
        let mut mods = false;
        for hook in self.extensions.launch_hooks() {
            if hook.deploy_before_launch(self, id, game, log_file).await? {
                mods = true;
            }
        }
        Ok(mods)
    }

    pub(super) async fn run_restore_after_launch_hooks(&self, id: &GameId, title: &str) {
        for hook in self.extensions.launch_hooks() {
            hook.restore_after_launch(self, id, title).await;
        }
    }

    pub(super) async fn run_before_spawn_hooks(
        &self,
        id: &GameId,
        title: &str,
        app: &AppSettings,
        settings: &GameSettings,
        sandbox: Option<SandboxSettings>,
    ) {
        let sandboxed = super::sandbox_spawn::uses_sandbox_account(sandbox);
        for hook in self.extensions.launch_hooks() {
            hook.before_spawn(self, id, title, app, settings, sandboxed)
                .await;
        }
    }

    pub(super) async fn run_spawn_failed_hooks(&self, id: &GameId) {
        for hook in self.extensions.launch_hooks() {
            hook.on_spawn_failed(self, id).await;
        }
    }

    pub(super) fn run_session_pid_hooks(&self, id: &GameId, pid: u32) {
        for hook in self.extensions.launch_hooks() {
            hook.on_session_pid(self, id, pid);
        }
    }

    pub(super) fn run_session_started_hooks(
        &self,
        id: &GameId,
        game: &GameInfo,
        settings: &GameSettings,
        pid: u32,
        sound_app: Option<String>,
    ) -> Vec<Box<dyn SessionHandle>> {
        self.extensions
            .launch_hooks()
            .into_iter()
            .filter_map(|hook| {
                hook.on_session_started(self, id, game, settings, pid, sound_app.clone())
            })
            .collect()
    }

    pub(super) async fn run_session_ending_hooks(&self, id: &GameId) {
        for hook in self.extensions.launch_hooks() {
            hook.on_session_ending(self, id).await;
        }
    }

    pub(super) async fn run_session_finished_hooks(
        &self,
        id: &GameId,
        title: &str,
        settings: &GameSettings,
        mods: bool,
    ) {
        for hook in self.extensions.launch_hooks() {
            hook.on_session_finished(self, id, title, settings, mods)
                .await;
        }
    }
}
