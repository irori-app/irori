//! Per-account browser profiles. Only opaque directory identifiers are bound
//! here. The browser owns its website data and Irori owns the account login.
use anyhow::Result;
use irori_core::{Paths, Runner, StoreAccount};
use irori_core_io::{fs_guard, json_store, store_helpers::blocking_try};
use irori_services::Backend;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

// Serialize the short read/replace of the profile reference, never a login.
static BINDINGS: Mutex<()> = Mutex::new(());

pub(crate) fn shared(runner: &Runner) -> bool {
    matches!(
        runner,
        Runner::Legendary | Runner::Gog | Runner::Nile | Runner::Zoom
    )
}

fn preferred<'a>(accounts: &'a [StoreAccount], default: Option<&str>) -> Option<&'a str> {
    let signed = accounts
        .iter()
        .filter(|a| a.signed_in && !a.account_id.is_empty());
    signed
        .clone()
        .find(|a| Some(a.account_id.as_str()) == default)
        .or_else(|| signed.into_iter().next())
        .map(|a| a.account_id.as_str())
}

fn directory(root: &Path, id: Uuid) -> PathBuf {
    root.join("profiles").join(id.to_string())
}

async fn prepare(path: &Path) -> Result<()> {
    let mut builder = tokio::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        builder.mode(0o700);
    }
    builder.recursive(true).create(path).await?;
    Ok(())
}

fn discard(root: &Path, id: Uuid) {
    #[cfg(target_os = "macos")]
    if objc2::available!(macos = 14.0) {
        use wry::WebViewExtDarwin as _;
        dispatch2::DispatchQueue::main().exec_async(move || {
            wry::WebView::remove_data_store(id.as_bytes(), |result| {
                if result.is_err() {
                    tracing::warn!("Could not clear website data");
                }
            });
        });
    }
    if let Err(e) = fs_guard::remove_dir_all(directory(root, id))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("Could not clear unused store browser profile: {e}");
    }
}

// Store-supplied account names are never path components. A detached profile
// cannot be selected by a later login, even if a browser still locks its files.
fn reference(root: &Path, account: &str) -> PathBuf {
    let key = Uuid::new_v5(&Uuid::NAMESPACE_OID, account.as_bytes());
    root.join("accounts").join(format!("{key}.json"))
}

fn resolve(root: &Path, account: &str) -> Result<PathBuf> {
    let _guard = BINDINGS.lock().unwrap_or_else(|e| e.into_inner());
    let file = reference(root, account);
    let id = match json_store::read::<Uuid>(&file)? {
        Some(id) => id,
        None => {
            let id = Uuid::new_v4();
            json_store::write(&file, &id)?;
            id
        }
    };
    Ok(directory(root, id))
}

fn replace(root: &Path, account: &str, new: Option<Uuid>) -> Result<()> {
    let guard = BINDINGS.lock().unwrap_or_else(|e| e.into_inner());
    let file = reference(root, account);
    let old = json_store::read::<Uuid>(&file)?;
    if let Some(id) = new {
        json_store::write(&file, &id)?;
    } else if old.is_some() {
        irori_core_io::store_helpers::remove_file_quietly(&file);
        if json_store::read::<Uuid>(&file)?.is_some() {
            // Invalidate a locked reference even if deletion was denied.
            json_store::write(&file, &Uuid::new_v4())?;
        }
    }
    drop(guard);
    if let Some(old) = old.filter(|id| Some(*id) != new) {
        discard(root, old);
    }
    Ok(())
}

/// Resolve the same default account as the Accounts screen, off the UI thread.
pub(crate) fn for_store(backend: &Backend, runner: &Runner) -> Result<PathBuf> {
    let root = Paths::get().store_window_dir(runner);
    if !shared(runner) {
        return Ok(root);
    }
    let accounts = backend
        .store(runner)
        .map(|s| s.accounts())
        .unwrap_or_default();
    let app = backend.settings.app();
    let default = app
        .store_default_accounts
        .get(runner.id())
        .map(String::as_str);
    match preferred(&accounts, default) {
        Some(account) => resolve(&root, account),
        None => Ok(root.join("guest")),
    }
}

/// A new login must never inherit the previous user's website identity.
/// Only successful in-app logins can publish a profile to the store pane.
pub(crate) struct Pending {
    backend: Backend,
    root: PathBuf,
    id: Uuid,
    bound: AtomicBool,
}

impl Pending {
    pub(crate) fn begin(backend: Backend, runner: &Runner) -> Option<Arc<Self>> {
        shared(runner).then(|| {
            Arc::new(Self {
                backend,
                root: Paths::get().store_window_dir(runner),
                id: Uuid::new_v4(),
                bound: AtomicBool::new(false),
            })
        })
    }

    pub(crate) async fn prepare(self: &Arc<Self>) -> Result<PathBuf> {
        let path = directory(&self.root, self.id);
        prepare(&path).await?;
        Ok(path)
    }

    pub(crate) async fn bind(self: Arc<Self>, account: String) {
        if account.is_empty() {
            return;
        }
        if let Err(e) = blocking_try(move || {
            replace(&self.root, &account, Some(self.id))?;
            self.bound.store(true, Ordering::Release);
            Ok(())
        })
        .await
        {
            tracing::warn!("Could not remember store browser profile: {e}");
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.bound.load(Ordering::Acquire) {
            let (root, id) = (self.root.clone(), self.id);
            drop(self.backend.spawn_blocking(move || discard(&root, id)));
        }
    }
}

pub(crate) async fn logout(store: irori_settings_schema::DynStore, slot: String) -> Result<()> {
    let runner = store.runner();
    let account = if shared(&runner) {
        store
            .accounts()
            .into_iter()
            .find(|a| a.slot == slot)
            .map(|a| a.account_id)
    } else {
        None
    };
    store.account_logout(&slot).await?;
    if let Some(account) = account.filter(|a| !a.is_empty()) {
        blocking_try(move || replace(&Paths::get().store_window_dir(&runner), &account, None))
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_supported_web_logins_share_profiles() {
        for runner in [Runner::Gog, Runner::Legendary, Runner::Nile, Runner::Zoom] {
            assert!(shared(&runner));
        }
        for runner in [
            Runner::Steam,
            Runner::BattleNet,
            Runner::Xbox,
            Runner::Itch,
            Runner::Psn,
            Runner::GameJolt,
        ] {
            assert!(!shared(&runner));
        }
    }

    #[test]
    fn signed_in_default_wins_and_logged_out_accounts_are_skipped() {
        let mut accounts = ["first", "second"].map(|name| StoreAccount {
            account_id: name.into(),
            signed_in: true,
            ..Default::default()
        });
        assert_eq!(preferred(&accounts, Some("second")), Some("second"));
        accounts[1].signed_in = false;
        assert_eq!(preferred(&accounts, Some("second")), Some("first"));
        accounts[0].signed_in = false;
        assert_eq!(preferred(&accounts, None), None);
    }

    #[tokio::test]
    async fn only_a_bound_profile_is_visible_and_logout_is_isolated() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let first = resolve(root, "alpha").unwrap();
        let second = resolve(root, "../beta").unwrap();
        assert_ne!(first, second);
        assert!(second.starts_with(root.join("profiles")));
        let id = Uuid::new_v4();
        let pending = directory(root, id);
        for path in [&first, &second, &pending] {
            prepare(path).await.unwrap();
        }
        assert_eq!(resolve(root, "alpha").unwrap(), first);
        replace(root, "alpha", Some(id)).unwrap();
        assert_eq!(resolve(root, "alpha").unwrap(), pending);
        assert!(!first.exists());
        replace(root, "alpha", None).unwrap();
        assert!(!pending.exists());
        assert_ne!(resolve(root, "alpha").unwrap(), pending);
        assert_eq!(resolve(root, "../beta").unwrap(), second);
        assert!(second.exists());
    }
}
