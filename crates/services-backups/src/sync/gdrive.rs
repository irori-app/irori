//! Native Google Drive sync authentication, sealed credential storage, and
//! target construction.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, Paths, SessionExpired, cmd_spec::CancellationToken};
use irori_settings_schema::SyncMode;
use irori_sync::{
    GDriveCredentials, GDriveEndpoints, GDriveOAuthApp, GDriveSignInPending, GoogleDrive,
    PersistCredentialsFn,
};
use parking_lot::{Mutex, RwLock};

use crate::Svc;

use super::target::{DIR, Target};

/// Timeout for the user to finish Google OAuth sign-in in their browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Short timeout for best-effort token revocation on sign-out.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(10);

const OAUTH_UNCONFIGURED_MSG: &str = "Google Drive sign-in is not configured in this build. Enter your own Google OAuth client ID in Settings > Sync.";

/// Cached non-secret Google Drive account email so UI-thread queries
/// (`sync_status` -> `gdrive_target_key`) perform zero disk or keyring I/O.
static CACHED_GDRIVE_ACCOUNT: RwLock<Option<String>> = RwLock::new(None);

/// Whether [`CACHED_GDRIVE_ACCOUNT`] has been populated at least once in this
/// process (by a read, sign-in, sign-out, or target build).
static CACHED_GDRIVE_ACCOUNT_INIT: AtomicBool = AtomicBool::new(false);

/// Monotonic generation bumped on every sign-out so an in-flight token refresh
/// cannot resurrect a deleted `gdrive.json` or overwrite a newer sign-in.
static GDRIVE_AUTH_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Serializes local `gdrive.json` writes/deletes against sign-out. Never held
/// across `.await` and never acquired on the GPUI UI thread.
static GDRIVE_CREDS_LOCK: Mutex<()> = Mutex::new(());

/// Authorization URL for the currently active browser sign-in, so the UI's
/// "Open again" button can reopen the same loopback OAuth session.
static ACTIVE_SIGN_IN_URL: Mutex<Option<String>> = Mutex::new(None);

struct ActiveSignInUrlGuard;

impl ActiveSignInUrlGuard {
    fn set(url: String) -> Self {
        *ACTIVE_SIGN_IN_URL.lock() = Some(url);
        Self
    }
}

impl Drop for ActiveSignInUrlGuard {
    fn drop(&mut self) {
        *ACTIVE_SIGN_IN_URL.lock() = None;
    }
}

fn set_cached_gdrive_account(email: Option<String>) {
    let cleaned = email
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty());
    *CACHED_GDRIVE_ACCOUNT.write() = cleaned;
    CACHED_GDRIVE_ACCOUNT_INIT.store(true, Ordering::Release);
}

#[cfg(test)]
pub(super) fn reset_gdrive_account_cache_for_test() {
    *CACHED_GDRIVE_ACCOUNT.write() = None;
    CACHED_GDRIVE_ACCOUNT_INIT.store(false, Ordering::Release);
}

pub(super) fn current_auth_generation() -> u64 {
    GDRIVE_AUTH_GENERATION.load(Ordering::Acquire)
}

pub(super) fn gdrive_creds_file() -> PathBuf {
    Paths::get().config.join("sync").join("gdrive.json")
}

pub(super) fn gdrive_oauth_file() -> PathBuf {
    Paths::get().config.join("sync").join("gdrive_oauth.json")
}

fn load_custom_gdrive_oauth_app() -> Option<GDriveOAuthApp> {
    irori_secrets::load::<GDriveOAuthApp>(&gdrive_oauth_file())
        .filter(GDriveOAuthApp::is_configured)
}

/// Prefer a user-configured BYOK OAuth app when set; otherwise fall back to
/// the compile-time built-in OAuth app (if present).
pub(super) fn resolve_gdrive_oauth_app() -> Option<GDriveOAuthApp> {
    load_custom_gdrive_oauth_app().or_else(GDriveOAuthApp::builtin)
}

/// Normalize a user-provided Google Drive subfolder the same way
/// [`GoogleDrive::root_folder`] does, so cached target keys match identically.
pub(super) fn gdrive_root_folder(subfolder: &str) -> String {
    let mut parts: Vec<&str> = subfolder
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.first().copied() != Some(DIR) {
        parts.insert(0, DIR);
    }
    parts.join("/")
}

/// Build an atomic persistence callback that seals refreshed credentials into
/// `path` via `irori-secrets`, skipping writes if the user signed out while
/// the refresh was in flight.
pub(super) fn make_persist_cb(path: PathBuf, auth_generation: u64) -> PersistCredentialsFn {
    Arc::new(move |updated: &GDriveCredentials| {
        let _guard = GDRIVE_CREDS_LOCK.lock();
        if GDRIVE_AUTH_GENERATION.load(Ordering::Acquire) != auth_generation || !path.exists() {
            return Ok(());
        }
        irori_secrets::write_json(&path, updated)
            .context("The refreshed Google Drive sign-in couldn’t be saved")?;
        set_cached_gdrive_account(Some(updated.account_email.clone()));
        Ok(())
    })
}

/// Translate a Google Drive [`SessionExpired`] error into a clear message
/// pointing to Settings > Sync while keeping [`SessionExpired`] in the chain.
pub(super) fn map_sync_error(err: anyhow::Error) -> anyhow::Error {
    if SessionExpired::of(&err).is_some() {
        err.context("Google Drive session expired. Sign in again in Settings > Sync.")
    } else {
        err
    }
}

fn remove_secret_file(path: &PathBuf) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

impl Svc {
    /// Email address of the signed-in Google Drive account, if any. Reads a
    /// secret file and refreshes the in-memory cache: call off the UI thread.
    pub fn gdrive_account(&self) -> Option<String> {
        let email = irori_secrets::load::<GDriveCredentials>(&gdrive_creds_file())
            .map(|c| c.account_email.trim().to_string())
            .filter(|e| !e.is_empty());
        set_cached_gdrive_account(email.clone());
        email
    }

    /// Whether this build includes compile-time Google Drive OAuth credentials.
    pub fn gdrive_has_builtin_oauth(&self) -> bool {
        GDriveOAuthApp::builtin().is_some()
    }

    /// Whether the user has saved custom (BYOK) Google Drive OAuth credentials.
    /// Reads a secret file: call off the UI thread.
    pub fn gdrive_has_custom_oauth(&self) -> bool {
        load_custom_gdrive_oauth_app().is_some()
    }

    /// Whether either a custom BYOK or built-in Google Drive OAuth app is
    /// available for 1-click sign-in. Reads a secret file: call off the UI thread.
    pub fn gdrive_oauth_configured(&self) -> bool {
        resolve_gdrive_oauth_app().is_some()
    }

    /// The non-secret `client_id` from a saved custom BYOK OAuth app, if any.
    /// Never exposes `client_secret`. Reads a secret file: call off the UI thread.
    pub fn gdrive_custom_client_id(&self) -> Option<String> {
        load_custom_gdrive_oauth_app().map(|app| app.client_id)
    }

    /// Save or clear a custom BYOK Google Drive OAuth app in `gdrive_oauth.json`.
    pub fn set_gdrive_oauth_app(&self, app: Option<GDriveOAuthApp>) -> Result<()> {
        match app {
            Some(mut app) => {
                app.client_id = app.client_id.trim().to_string();
                app.client_secret = app.client_secret.trim().to_string();
                if !app.is_configured() {
                    bail!("Enter a Google Drive OAuth client ID");
                }
                irori_secrets::write_json(&gdrive_oauth_file(), &app)
                    .context("The Google Drive OAuth settings couldn’t be saved")?;
            }
            None => remove_secret_file(&gdrive_oauth_file())?,
        }
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Read a Google Cloud Console desktop OAuth JSON file, seal it in
    /// `gdrive_oauth.json`, and return only the non-secret `client_id`.
    /// Call off the UI thread.
    pub fn import_gdrive_oauth_json_file(&self, path: &std::path::Path) -> Result<String> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        let app = GDriveOAuthApp::from_google_json(&raw)?;
        let client_id = app.client_id.clone();
        self.set_gdrive_oauth_app(Some(app))?;
        Ok(client_id)
    }

    /// Run an interactive RFC 8252 loopback OAuth 2.0 sign-in in the system
    /// browser, seal the resulting credentials, and return the account email.
    pub async fn sign_in_gdrive(&self, cancel: CancellationToken) -> Result<String> {
        self.ensure_online()?;
        let app = self
            .spawn_blocking(resolve_gdrive_oauth_app)
            .await
            .context("Failed reading Google Drive OAuth configuration")?
            .context(OAUTH_UNCONFIGURED_MSG)?;
        if cancel.is_cancelled() {
            bail!("Google Drive sign-in was cancelled");
        }
        let pending = GDriveSignInPending::start(app).await?;
        let auth_url = pending.auth_url().to_string();
        let _active_url = ActiveSignInUrlGuard::set(auth_url.clone());
        self.spawn_blocking(move || open::that_detached(&auth_url))
            .await
            .context("Failed starting system browser task")?
            .context("Could not open your browser for Google Drive sign-in")?;
        let creds = pending.finish(cancel, SIGN_IN_TIMEOUT).await?;
        drop(_active_url);
        let email = creds.account_email.clone();
        self.spawn_blocking(move || {
            let _guard = GDRIVE_CREDS_LOCK.lock();
            irori_secrets::write_json(&gdrive_creds_file(), &creds)
                .context("The Google Drive sign-in couldn’t be saved")?;
            set_cached_gdrive_account(Some(creds.account_email));
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        self.sync().clear_session_expired();
        self.bus.emit(Event::SettingsChanged);
        Ok(email)
    }

    /// Reopen the active in-flight Google Drive sign-in URL in the system
    /// browser without restarting the loopback listener. Call off the UI thread.
    pub fn reopen_gdrive_sign_in_browser(&self) -> Result<()> {
        let Some(url) = ACTIVE_SIGN_IN_URL.lock().clone() else {
            bail!("No Google Drive sign-in is currently waiting for your browser");
        };
        open::that_detached(&url)
            .context("Could not reopen your browser for Google Drive sign-in")?;
        Ok(())
    }

    /// Remove stored Google Drive credentials and spawn a best-effort detached
    /// token revocation when online. Performs blocking secret/filesystem I/O:
    /// callers must run this off the GPUI UI thread (for example via
    /// `spawn_blocking` or `irori_ui::run`).
    pub fn sign_out_gdrive(&self) -> Result<()> {
        let should_revoke = !self.working_offline() && !self.is_isolated();
        self.sign_out_gdrive_inner(should_revoke.then(GDriveEndpoints::default))
    }

    pub(super) fn sign_out_gdrive_inner(&self, revoke_to: Option<GDriveEndpoints>) -> Result<()> {
        super::cancel_gdrive_save_setup(self);
        let existing = {
            let _guard = GDRIVE_CREDS_LOCK.lock();
            GDRIVE_AUTH_GENERATION.fetch_add(1, Ordering::AcqRel);
            set_cached_gdrive_account(None);
            let existing = irori_secrets::load::<GDriveCredentials>(&gdrive_creds_file());
            remove_secret_file(&gdrive_creds_file())?;
            existing
        };
        self.bus.emit(Event::SettingsChanged);
        if let (Some(endpoints), Some(creds)) = (revoke_to, existing) {
            let token = if !creds.refresh_token.trim().is_empty() {
                creds.refresh_token
            } else {
                creds.access_token
            };
            if !token.trim().is_empty() {
                self.spawn_erased(Box::pin(async move {
                    match tokio::time::timeout(
                        REVOKE_TIMEOUT,
                        irori_sync::revoke_token(&endpoints, &token),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            tracing::debug!("Google Drive token revocation skipped: {e:#}");
                        }
                        Err(_) => {
                            tracing::debug!("Google Drive token revocation timed out");
                        }
                    }
                }));
            }
        }
        Ok(())
    }

    /// Construct a [`Target::GoogleDrive`] from the resolved OAuth app, sealed
    /// credentials, and configured subfolder. Must be called off the UI thread.
    pub(super) fn build_gdrive_target(&self) -> Result<Target> {
        let app = resolve_gdrive_oauth_app().context(OAUTH_UNCONFIGURED_MSG)?;
        let (creds, auth_generation) = {
            let _guard = GDRIVE_CREDS_LOCK.lock();
            let creds = irori_secrets::read_json::<GDriveCredentials>(&gdrive_creds_file())
                .context("The Google Drive sign-in couldn’t be opened")?
                .filter(|c| !c.refresh_token.trim().is_empty() || !c.access_token.trim().is_empty())
                .context("Sign in to Google Drive in Settings > Sync first")?;
            set_cached_gdrive_account(Some(creds.account_email.clone()));
            (creds, current_auth_generation())
        };
        let subfolder = self.settings.app().sync.gdrive_folder.clone();
        let persist_cb = make_persist_cb(gdrive_creds_file(), auth_generation);
        Ok(Target::GoogleDrive(GoogleDrive::new(
            app,
            creds,
            subfolder,
            Some(persist_cb),
        )))
    }

    /// Warm the in-memory Google Drive account cache once on cold start when
    /// [`SyncMode::GoogleDrive`] is active, without blocking Tokio workers.
    pub(crate) async fn ensure_gdrive_account_cached(&self) {
        if self.settings.app().sync.mode != SyncMode::GoogleDrive
            || CACHED_GDRIVE_ACCOUNT_INIT.load(Ordering::Acquire)
        {
            return;
        }
        let b = self.clone();
        if let Err(e) = self.spawn_blocking(move || b.gdrive_account()).await {
            tracing::warn!("Google Drive account cache warmup failed: {e}");
        }
    }

    /// Compute the target cache key for Google Drive matching [`Target::key`]
    /// from the in-memory account cache (zero disk or keyring I/O).
    pub(super) fn gdrive_target_key(&self, subfolder: &str) -> String {
        let email = CACHED_GDRIVE_ACCOUNT.read().clone().unwrap_or_default();
        format!("gdrive:{email}:{}", gdrive_root_folder(subfolder))
    }
}

#[cfg(test)]
#[path = "gdrive_tests.rs"]
mod tests;
