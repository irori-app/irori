//! Off-thread factory reset runner for `action.reset-settings` (hosted in
//! `Settings -> Advanced -> System`).

use anyhow::Context as _;
use gpui_kit::App;
use irori_core::settings::AppSettings;
use irori_ui::{BackendTask, backend};

/// Resets global settings, per-game overrides, and stored API keys off the UI thread.
pub(crate) fn spawn_reset_all_settings(cx: &App) -> BackendTask<anyhow::Result<()>> {
    let b = backend(cx);
    irori_ui::run(cx, async move {
        // Both calls write files synchronously.
        let b_sync = b.clone();
        irori_core::task::spawn_blocking(move || {
            b_sync.settings.replace_app(AppSettings::default());
            b_sync.settings.reset_all_games();
        })
        .await
        .context("resetting settings")?;
        b.set_steamgrid_api_key(None).await?;
        b.set_github_api_token(None).await
    })
}
