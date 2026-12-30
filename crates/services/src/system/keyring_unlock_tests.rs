use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Result, bail};
use irori_core::{
    Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, NoticeLevel, Outcome, RemoveArgs, Runner, Store, UpdateRequest,
    UserInfo, async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext};

use super::*;

struct ReloadableStore {
    unlocked: AtomicBool,
    init_calls: AtomicUsize,
    logged_in: AtomicBool,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for ReloadableStore {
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
fn locked_and_mismatch_notices_use_distinct_message_keys() {
    let locked = logins_unreadable_notice(irori_secrets::UnreadableReason::LockedOrUnavailable);
    assert_eq!(locked.level, NoticeLevel::Warning);
    assert_eq!(locked.title_key, Some(LOGINS_LOCKED_NOTICE));
    assert_eq!(
        locked.message_key,
        Some("shell.notice.logins_locked_message")
    );

    let mismatch = logins_unreadable_notice(irori_secrets::UnreadableReason::KeyMismatch);
    assert_eq!(mismatch.level, NoticeLevel::Warning);
    assert_eq!(mismatch.title_key, Some(LOGINS_LOCKED_NOTICE));
    assert_eq!(
        mismatch.message_key,
        Some("shell.notice.logins_key_mismatch_message")
    );
}

#[test]
fn retry_keyring_unlock_awaits_optional_secrets_and_refreshes_caches() {
    let _guard = KEYRING_SECRET_TEST_LOCK.lock().unwrap();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let cfg = irori_core::Paths::get().config.clone();
    let sgdb_path = cfg.join("steamgriddb.json");
    let gh_path = cfg.join("github.json");
    let debrid_path = cfg.join("debrid.json");

    backend.rt.block_on(async {
        while !backend.stores_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        // Seed a sealed steamgriddb.json that cannot open in plain test mode:
        // retry_keyring_unlock must await preload_optional_secrets() before
        // checking unreadable_logins() and return false deterministically.
        let sealed_dummy =
            r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
        std::fs::write(&sgdb_path, sealed_dummy).unwrap();
        assert!(!backend.retry_keyring_unlock().await);
        assert!(irori_secrets::unreadable_logins());

        // Now make all optional secret files readable and verify caches refresh
        // during retry_keyring_unlock() without needing a restart.
        std::fs::write(&sgdb_path, r#"{"api_key":"sgdb-refreshed-key-123"}"#).unwrap();
        std::fs::write(&gh_path, r#"{"api_token":"github_pat_refreshed_123"}"#).unwrap();
        std::fs::write(
            &debrid_path,
            r#"{"keys":{"real_debrid":"RD_REFRESHED_TOKEN_123456"}}"#,
        )
        .unwrap();

        assert!(backend.retry_keyring_unlock().await);
        assert!(!irori_secrets::unreadable_logins());
        assert!(backend.metadata.steamgrid_key_saved_cached());
        assert!(backend.github_token_saved_cached());
        assert!(
            backend
                .web
                .debrid_key_saved_cached(irori_settings_schema::DebridProvider::RealDebrid)
        );

        // Clean up test secret files.
        let _ = std::fs::remove_file(&sgdb_path);
        let _ = std::fs::remove_file(&gh_path);
        let _ = std::fs::remove_file(&debrid_path);
    });
}

#[test]
fn retry_keyring_unlock_reloads_stores_and_announces_success() {
    let _guard = KEYRING_SECRET_TEST_LOCK.lock().unwrap();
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
