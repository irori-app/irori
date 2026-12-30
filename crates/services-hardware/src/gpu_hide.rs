//! [`crate::HardwareService`] entry points for hiding a GPU from a Windows game session.

use anyhow::Result;
use irori_core::GameId;
pub use irori_platform::gpu_hide::*;

impl crate::HardwareService {
    /// The graphics cards a game can hide, for its settings. Empty outside
    /// Windows.
    pub async fn hideable_gpus(&self) -> Result<Vec<Adapter>> {
        let Some(devices) = system_devices() else {
            return Ok(Vec::new());
        };
        self.spawn_blocking(move || devices.adapters()).await?
    }

    /// Before a launch: hide the card the game's settings name.
    pub async fn hide_gpu_for_launch(&self, id: &GameId, setting: &str) -> Option<Hidden> {
        let devices = system_devices()?;
        if setting.trim().is_empty() {
            return None;
        }
        let (id, setting) = (id.clone(), setting.to_string());
        self.spawn_blocking(move || hide(&*devices, &journal_path(), &id, &setting))
            .await
            .ok()
    }

    /// At start: enable what a session left disabled, and say so when it
    /// can't.
    pub async fn recover_hidden_gpus(&self) {
        let Some(devices) = system_devices() else {
            return;
        };
        let journal = journal_path();
        if !journal.exists() {
            return;
        }
        let left = self
            .spawn_blocking(move || recover(&*devices, &journal))
            .await
            .unwrap_or_default();
        if !left.is_empty() {
            let cards = left.join(", ");
            self.bus.startup_notice(
                irori_core::Notice::new(
                    irori_core::NoticeLevel::Warning,
                    "A graphics card is still turned off",
                )
                .message(format!(
                    "Irori hid {cards} from a game and couldn’t turn it back on. Turn it on in \
                     Device Manager, or restart Windows."
                ))
                .keys(
                    "shell.notice.gpu_still_hidden",
                    Some("shell.notice.gpu_still_hidden_message"),
                    &[("cards", &cards)],
                ),
            );
        }
    }
}
