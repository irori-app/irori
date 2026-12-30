//! Fail-open `launch.before` extension hook registered on [`Backend`] startup.
use crate::{Backend, extensions::LaunchHook};
use irori_core::{GameId, GameInfo, async_trait};
use irori_extensions::hooks::launch::LaunchBeforeHookState;
use irori_settings_schema::{AppSettings as App, GameSettings as Gs};
use std::collections::BTreeMap;
type Env = BTreeMap<String, String>;
#[derive(Default)]
pub(crate) struct ExtensionLaunchHook(LaunchBeforeHookState);
#[async_trait]
impl LaunchHook for ExtensionLaunchHook {
    async fn apply_wine_env(&self, b: &Backend, id: &GameId, g: &GameInfo, env: &mut Env) {
        let sb = b.sandbox_of(id).is_enabled();
        self.0
            .apply_wine(&b.ext_host, &b.bus, id, &g.title, sb, env)
            .await;
    }
    async fn before_spawn(&self, b: &Backend, id: &GameId, t: &str, _: &App, _: &Gs, sb: bool) {
        self.0.before_spawn(&b.ext_host, &b.bus, id, t, sb).await;
    }
}
#[cfg(test)]
#[path = "ext_launch_hook_tests.rs"]
mod tests;
