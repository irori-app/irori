//! [`Backend`] entry points for turning the display off during overnight downloads.

use anyhow::Result;
use irori_core::Event;
pub use irori_platform::screen::*;
use tokio::sync::broadcast::error::RecvError;

use crate::Backend;
use crate::inhibit::Inhibitor;

impl Backend {
    /// Whether the screen can be turned off here (see the module notes).
    pub fn can_turn_screen_off(&self) -> bool {
        method().is_some()
    }

    /// Turn the screen off now; it comes back at the next input. While
    /// downloads run, the computer stays awake until they are done.
    pub async fn turn_screen_off(&self) -> Result<()> {
        execute_turn_off().await?;
        self.stay_awake_for_downloads();
        Ok(())
    }

    /// Keep the computer from sleeping until store, file, and web downloads
    /// (including extractions and setup installers) are done or paused, while
    /// the display may sleep.
    fn stay_awake_for_downloads(&self) {
        let running = |b: &Backend| b.has_active_transfers();
        if !running(self)
            || self
                .screen_off_hold
                .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return;
        }
        let b = self.clone();
        self.spawn(async move {
            let mut rx = b.subscribe();
            let awake = Inhibitor::acquire_system("Downloading games").await;
            while running(&b) {
                match rx.recv().await {
                    Ok(Event::DownloadQueueChanged) | Err(RecvError::Lagged(_)) => {}
                    Ok(_) => {}
                    Err(RecvError::Closed) => break,
                }
            }
            if let Some(awake) = awake {
                awake.release().await;
            }
            b.screen_off_hold
                .store(false, std::sync::atomic::Ordering::Release);
        });
    }
}
