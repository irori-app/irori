//! Fail-open `launch.before` (with opt-in authorized veto) and `launch.after` hooks.

use std::collections::BTreeMap;

use irori_core::{GameId, GameInfo, async_trait};
use irori_extensions::hooks::{LaunchAfterRequest, launch::LaunchBeforeHookState};
use irori_settings_schema::{AppSettings as App, GameSettings as Gs};

use crate::{Backend, extensions::LaunchHook};

#[derive(Default)]
pub(crate) struct ExtensionLaunchHook(LaunchBeforeHookState);

#[async_trait]
impl LaunchHook for ExtensionLaunchHook {
    async fn apply_wine_env(
        &self,
        b: &Backend,
        id: &GameId,
        g: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        self.0
            .apply_wine(
                &b.ext_host,
                &b.bus,
                id,
                &g.title,
                b.sandbox_of(id).is_enabled(),
                env,
            )
            .await;
    }
    async fn before_spawn(&self, b: &Backend, id: &GameId, t: &str, _: &App, _: &Gs, sb: bool) {
        self.0.before_spawn(&b.ext_host, &b.bus, id, t, sb).await;
    }
    fn take_launch_veto(&self, id: &GameId) -> Option<(String, String)> {
        self.0.take_veto(id)
    }
    async fn on_session_finished(&self, b: &Backend, id: &GameId, title: &str, _: &Gs, _: bool) {
        b.ext_host
            .run_launch_after(
                &LaunchAfterRequest::from_game(id, title),
                irori_core::CancellationToken::new(),
            )
            .await;
    }
}

#[cfg(test)]
#[path = "ext_launch_hook_tests.rs"]
mod tests;
