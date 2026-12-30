//! [`Backend`] entry points for per-program Windows graphics preferences.

use std::path::Path;

use irori_core::{CommandSpec, GameId};
pub use irori_platform::gpu_preference::*;
use irori_settings_schema::GameSettings;

use crate::Backend;

impl Backend {
    /// Before a launch: set Windows' graphics preference of the program the
    /// game starts, or restore what Irori set when the game no longer asks
    /// for one. A failure is logged and never stops the game.
    pub(crate) async fn apply_gpu_preference(
        &self,
        id: &GameId,
        install_path: &str,
        settings: &GameSettings,
        command: &CommandSpec,
    ) -> Option<String> {
        let registry = system_registry()?;
        let preference = WindowsGpuPreference::from_setting(&settings.windows_gpu);
        let program = game_program(command, install_path);
        let id = id.clone();
        let result = self
            .spawn_blocking(move || {
                with_journal(|journal| match (preference, &program) {
                    (Some(p), Some(program)) => journal.apply(&*registry, &id, program, p),
                    (Some(_), None) => Ok(()),
                    (None, _) => journal.restore_game(&*registry, &id),
                })
                .map(|()| preference.zip(program))
            })
            .await;
        match result {
            Ok(Ok(Some((p, program)))) => Some(format!(
                "Windows graphics preference: GpuPreference={} for {program}\n",
                p.number()
            )),
            Ok(Ok(None)) if preference.is_some() => {
                Some("Windows graphics preference: the game's program wasn't found in its install folder; left to Windows\n".into())
            }
            Ok(Ok(None)) => None,
            Ok(Err(e)) => {
                tracing::warn!("Windows graphics preference: {e:#}");
                Some(format!("Windows graphics preference not set: {e:#}\n"))
            }
            Err(e) => {
                tracing::warn!("Windows graphics preference: {e}");
                None
            }
        }
    }

    /// After the settings changed: write the new preference to the programs
    /// Irori set before, and restore those whose game no longer asks for one
    /// or whose program is gone.
    pub(crate) async fn reconcile_gpu_preferences(&self) {
        let Some(registry) = system_registry() else {
            return;
        };
        let settings = self.settings.clone();
        let result = self
            .spawn_blocking(move || {
                with_journal(|journal| {
                    if journal.entries.is_empty() {
                        return Ok(());
                    }
                    journal.reconcile(
                        &*registry,
                        |id| WindowsGpuPreference::from_setting(&settings.game(id).windows_gpu),
                        |program| Path::new(program).is_file(),
                    )
                })
            })
            .await;
        match result {
            Ok(Err(e)) => tracing::warn!("Windows graphics preferences: {e:#}"),
            Err(e) => tracing::warn!("Windows graphics preferences: {e}"),
            Ok(Ok(())) => {}
        }
    }
}

/// Extract the executable filename from a game's resolved launch program for audio tracking.
pub(crate) fn sound_app_name(game: &irori_core::GameInfo, command: &CommandSpec) -> Option<String> {
    game.install
        .as_ref()
        .and_then(|i| game_program(command, &i.install_path))
        .and_then(|p| {
            p.rsplit(['/', '\\'])
                .next()
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
        })
}
