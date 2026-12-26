//! Retrying OS keyring unlock and reloading saved store accounts without
//! restarting Irori.

use irori_core::{Event, Notice, NoticeLevel, Runner};

use crate::Backend;

/// Translation key of the warning raised when saved logins could not be opened.
pub const LOGINS_LOCKED_NOTICE: &str = "shell.notice.logins_locked";

/// Notice tailored to why a sealed secret file could not be opened on startup.
pub(crate) fn logins_unreadable_notice(reason: irori_secrets::UnreadableReason) -> Notice {
    match reason {
        irori_secrets::UnreadableReason::LockedOrUnavailable => {
            Notice::new(NoticeLevel::Warning, "Your saved logins couldn’t be opened")
                .message("Unlock your system keyring and retry, or log in to your stores again.")
                .keys(
                    LOGINS_LOCKED_NOTICE,
                    Some("shell.notice.logins_locked_message"),
                    &[],
                )
        }
        irori_secrets::UnreadableReason::KeyMismatch => {
            Notice::new(NoticeLevel::Warning, "Your saved logins couldn’t be opened")
                .message(
                    "Your system keyring key no longer matches these saved logins. Restore the previous key and retry, or log in to your stores again.",
                )
                .keys(
                    LOGINS_LOCKED_NOTICE,
                    Some("shell.notice.logins_key_mismatch_message"),
                    &[],
                )
        }
    }
}

/// Current startup notice for unreadable saved logins, if any.
pub(crate) fn current_unreadable_notice() -> Option<Notice> {
    irori_secrets::unreadable_reason().map(logins_unreadable_notice)
}

fn logins_unlocked_notice() -> Notice {
    Notice::new(NoticeLevel::Success, "Saved logins unlocked")
        .message("Your store accounts have been reloaded.")
        .keys(
            "shell.notice.logins_unlocked",
            Some("shell.notice.logins_unlocked_message"),
            &[],
        )
}

impl Backend {
    /// Whether any sealed login file failed to open because the OS keyring was
    /// locked or unavailable at startup.
    pub fn unreadable_logins(&self) -> bool {
        irori_secrets::unreadable_logins()
    }

    /// Retry reading the encryption key from the system keyring and reload
    /// store accounts and cached secret-backed API keys when the keyring unlocks.
    ///
    /// Returns `true` when the keyring unlocked and all reloaded logins opened
    /// cleanly, or `false` if the keyring is still locked or any sealed login
    /// remains unreadable.
    pub async fn retry_keyring_unlock(&self) -> bool {
        let unlocked = self
            .spawn_blocking(irori_secrets::retry_unlock)
            .await
            .unwrap_or(false);
        if !unlocked {
            return false;
        }

        self.steamgrid.clear_cache();
        self.github.clear_cache();
        self.debrid.clear_cache();
        self.igdb.clear_cache().await;
        for hook in self.extensions.keyring_unlock_hooks() {
            hook.on_keyring_unlock(self).await;
        }
        let b = self.clone();
        let _ = self.spawn_blocking(move || b.hidden_lock.reload()).await;

        let runners: Vec<Runner> = self.stores.keys().copied().collect();
        let inits = self.stores.values().map(|s| {
            let s = s.clone();
            async move {
                if let Err(e) = s.init().await {
                    tracing::error!("reloading {}: {e:#}", s.runner().store_name());
                }
            }
        });
        futures::future::join_all(inits).await;

        // Await optional secret caches before checking `unreadable_logins()` so
        // an unreadable steamgriddb/github/debrid secret cannot race past the check.
        self.preload_optional_secrets().await;

        for runner in runners {
            if runner.has_account() {
                self.bus.emit(Event::AccountChanged(runner));
            }
        }
        self.rebuild_library();
        self.bus
            .emit(Event::LibraryUpdated(self.library().revision));

        if irori_secrets::unreadable_logins() {
            return false;
        }

        self.bus.notice(logins_unlocked_notice());
        true
    }
}

#[cfg(test)]
pub(crate) static KEYRING_SECRET_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[path = "keyring_unlock_tests.rs"]
mod tests;
