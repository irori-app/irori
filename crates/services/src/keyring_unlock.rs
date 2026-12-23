//! Retrying OS keyring unlock and reloading saved store accounts without
//! restarting Irori.

use irori_core::{Event, Notice, NoticeLevel, Runner};

use crate::Backend;

/// Translation key of the warning raised when saved logins could not be opened.
pub const LOGINS_LOCKED_NOTICE: &str = "shell.notice.logins_locked";

/// Notice raised when a sealed login file could not be opened on startup.
pub(crate) fn logins_locked_notice() -> Notice {
    Notice::new(NoticeLevel::Warning, "Your saved logins couldn’t be opened")
        .message("Unlock your system keyring and retry, or log in to your stores again.")
        .keys(
            LOGINS_LOCKED_NOTICE,
            Some("shell.notice.logins_locked_message"),
            &[],
        )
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

        for runner in runners {
            if runner.has_account() {
                self.bus.emit(Event::AccountChanged(runner));
            }
        }
        self.rebuild_library();
        self.bus
            .emit(Event::LibraryUpdated(self.library().revision));

        if !self.isolated {
            let b = self.clone();
            self.spawn(async move { b.preload_steamgrid_key().await });
        }

        if irori_secrets::unreadable_logins() {
            return false;
        }

        self.bus.notice(logins_unlocked_notice());
        true
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use anyhow::{Result, bail};
    use irori_core::{
        Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        LaunchPlan, LaunchRequest, LoginFlow, NoticeLevel, OpContext, Outcome, RemoveArgs, Runner,
        Store, UpdateRequest, UserInfo, async_trait,
    };

    use super::*;

    struct ReloadableStore {
        unlocked: AtomicBool,
        init_calls: AtomicUsize,
        logged_in: AtomicBool,
    }

    #[async_trait]
    impl Store for ReloadableStore {
        fn runner(&self) -> Runner {
            Runner::Gog
        }

        async fn init(&self) -> Result<()> {
            self.init_calls.fetch_add(1, Ordering::SeqCst);
            if self.unlocked.load(Ordering::SeqCst) {
                self.logged_in.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        fn user(&self) -> Option<UserInfo> {
            self.logged_in.load(Ordering::SeqCst).then(|| UserInfo {
                account_id: "u1".into(),
                display_name: "Alice".into(),
            })
        }

        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }

        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("unused")
        }

        async fn logout(&self) -> Result<()> {
            Ok(())
        }

        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }

        fn games(&self) -> Vec<Arc<GameInfo>> {
            Vec::new()
        }

        fn game(&self, _: &str) -> Option<Arc<GameInfo>> {
            None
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
            bail!("unused")
        }

        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }

        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("unused")
        }

        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("unused")
        }

        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("unused")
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
            bail!("unused")
        }
    }

    #[test]
    fn locked_notice_uses_expected_keys() {
        let notice = logins_locked_notice();
        assert_eq!(notice.level, NoticeLevel::Warning);
        assert_eq!(notice.title_key, Some(LOGINS_LOCKED_NOTICE));
        assert_eq!(
            notice.message_key,
            Some("shell.notice.logins_locked_message")
        );
    }

    #[test]
    fn retry_keyring_unlock_reloads_stores_and_announces_success() {
        crate::tests::isolate_paths();
        let store = Arc::new(ReloadableStore {
            unlocked: AtomicBool::new(false),
            init_calls: AtomicUsize::new(0),
            logged_in: AtomicBool::new(false),
        });
        let store_for_start = store.clone();
        let backend = Backend::start_for_tests(move |_, _| vec![store_for_start]).unwrap();

        backend.rt.block_on(async {
            let mut rx = backend.subscribe();
            while !backend.stores_ready() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            // Drain startup events.
            while rx.try_recv().is_ok() {}
            assert!(store.user().is_none());
            let initial_inits = store.init_calls.load(Ordering::SeqCst);
            assert!(initial_inits >= 1);

            // Simulate the keyring unlocking and the user clicking "Retry unlock".
            store.unlocked.store(true, Ordering::SeqCst);
            assert!(backend.retry_keyring_unlock().await);
            assert_eq!(store.init_calls.load(Ordering::SeqCst), initial_inits + 1);
            assert_eq!(
                store.user().map(|u| u.display_name),
                Some("Alice".to_string())
            );

            let mut saw_account_changed = false;
            let mut saw_library_updated = false;
            let mut saw_unlocked_notice = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Event::AccountChanged(Runner::Gog) => saw_account_changed = true,
                    Event::LibraryUpdated(_) => saw_library_updated = true,
                    Event::Notice(n)
                        if n.level == NoticeLevel::Success
                            && n.title_key == Some("shell.notice.logins_unlocked") =>
                    {
                        saw_unlocked_notice = true;
                    }
                    _ => {}
                }
            }
            assert!(saw_account_changed);
            assert!(saw_library_updated);
            assert!(saw_unlocked_notice);
        });
    }
}
