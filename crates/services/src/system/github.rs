//! Personal GitHub API token for release checks, kept in
//! `<config>/github.json` through `irori_secrets` and never persisted in
//! `settings.json` or logged.
//!
//! Preloaded off the UI thread at startup only when `<config>/github.json`
//! already exists, avoiding OS keyring prompts and making zero network calls
//! at startup.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use irori_core::{Event, Paths};
use irori_core_io::github_releases::{self, TokenQuota};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::Backend;

#[derive(Serialize, Deserialize)]
struct GithubSecret {
    api_token: String,
}

#[derive(Default)]
pub(crate) struct GithubState {
    /// Serialises secret file reads and writes.
    io: tokio::sync::Mutex<()>,
    /// `None` until loaded from disk; then whether a personal token is saved
    /// in `irori_secrets` (readable without blocking on the GPUI UI thread).
    saved: RwLock<Option<bool>>,
}

impl GithubState {
    pub(crate) fn clear_cache(&self) {
        *self.saved.write() = None;
    }
}

fn secret_file() -> PathBuf {
    Paths::get().config.join("github.json")
}

impl Backend {
    /// Load any saved GitHub API token from `irori_secrets` into
    /// `irori_core_io::github_releases`. Returns whether a token is saved.
    async fn load_github_api_token(&self) -> bool {
        if let Some(loaded) = *self.github.saved.read() {
            return loaded;
        }
        let _io = self.github.io.lock().await;
        if let Some(loaded) = *self.github.saved.read() {
            return loaded;
        }

        let token =
            irori_core::task::spawn_blocking(
                || irori_secrets::load::<GithubSecret>(&secret_file()),
            )
            .await
            .ok()
            .flatten()
            .and_then(|s| github_releases::validate_token(&s.api_token).ok());
        let saved = token.is_some();
        github_releases::set_api_token(token);
        *self.github.saved.write() = Some(saved);
        saved
    }

    /// Preload optional third-party API secrets whose files already exist on
    /// disk, off the UI thread and with zero network calls.
    pub(crate) async fn preload_optional_secrets(&self) {
        self.metadata.preload_steamgrid_key().await;
        self.preload_github_token().await;
        self.web.preload_debrid_keys().await;
    }

    /// Preload the GitHub API token in the background strictly when
    /// `<config>/github.json` already exists, avoiding OS keyring prompts on
    /// fresh setups and performing zero network requests on startup.
    async fn preload_github_token(&self) {
        let has_file = irori_core::task::spawn_blocking(|| secret_file().exists())
            .await
            .unwrap_or(false);
        if has_file {
            let _ = self.load_github_api_token().await;
            self.bus.emit(Event::SettingsChanged);
        } else {
            *self.github.saved.write() = Some(false);
        }
    }

    /// Whether a personal GitHub API token is saved in `irori_secrets`
    /// (non-blocking UI accessor).
    pub fn github_token_saved_cached(&self) -> bool {
        self.github.saved.read().unwrap_or(false)
    }

    /// Whether `GITHUB_TOKEN` is set in the process environment.
    pub fn github_env_token_present(&self) -> bool {
        github_releases::has_env_token()
    }

    /// Save a personal GitHub API token in `irori_secrets` (and apply it
    /// immediately, clearing any exhausted local GitHub rate-limit budget), or
    /// remove it when `token` is `None` or blank.
    pub async fn set_github_api_token(&self, token: Option<String>) -> Result<()> {
        let _io = self.github.io.lock().await;
        let cleaned = token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let saved = match cleaned {
            Some(raw) => {
                let validated = github_releases::validate_token(&raw)?;
                let to_save = GithubSecret {
                    api_token: validated.clone(),
                };
                irori_core::task::spawn_blocking(move || {
                    irori_secrets::write_json(&secret_file(), &to_save)
                })
                .await
                .context("saving GitHub API token stopped")?
                .context("Could not save the GitHub API token")?;
                github_releases::set_api_token(Some(validated));
                true
            }
            None => {
                irori_core::task::spawn_blocking(|| match std::fs::remove_file(secret_file()) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                })
                .await
                .context("removing GitHub API token stopped")?
                .context("Could not remove the GitHub API token")?;
                github_releases::set_api_token(None);
                false
            }
        };
        *self.github.saved.write() = Some(saved);
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Verify a candidate or saved GitHub API token strictly on demand against
    /// `https://api.github.com/rate_limit`.
    pub async fn test_github_api_token(
        &self,
        override_token: Option<String>,
    ) -> Result<TokenQuota> {
        let cleaned = override_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        if cleaned.is_none() && self.github.saved.read().is_none() {
            let has_file = irori_core::task::spawn_blocking(|| secret_file().exists())
                .await
                .unwrap_or(false);
            if has_file {
                let _ = self.load_github_api_token().await;
            }
        }
        github_releases::test_github_token_with(cleaned.as_deref()).await
    }

    /// Whether the user has already clicked the GitHub star prompt on an update toast.
    pub fn github_star_clicked(&self) -> bool {
        self.app_update.github_star_clicked()
    }

    /// Persist that the user clicked the GitHub star button so future update
    /// toasts stop showing the star prompt.
    pub fn mark_github_star_clicked(&self) {
        self.app_update.mark_github_star_clicked();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static GITHUB_SECRET_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn saves_preloads_clears_github_token_and_resets_budget() {
        let _lock = GITHUB_SECRET_TEST_LOCK.lock().await;
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();

        // Clean slate before this test (shared process Paths).
        backend.set_github_api_token(None).await.unwrap();
        assert!(!backend.github_token_saved_cached());
        assert!(!github_releases::has_stored_token());
        assert!(!secret_file().exists());

        // Preloading when no file exists leaves saved=false without creating a file.
        *backend.github.saved.write() = None;
        backend.preload_github_token().await;
        assert!(!backend.github_token_saved_cached());
        assert!(!secret_file().exists());

        // Seed an exhausted unauthenticated rate-limit budget.
        let future_reset = irori_core::util::unix_now() + 3600;
        github_releases::update_state(|s| {
            s.github = Some(github_releases::Budget {
                limit: 60,
                remaining: 0,
                reset: future_reset,
            });
        });
        assert_eq!(
            github_releases::exhausted_until(irori_core::util::unix_now()),
            Some(future_reset)
        );

        // Saving writes only to `<config>/github.json`, applies the token, and clears the stale budget.
        backend
            .set_github_api_token(Some("  github_pat_test_secret_123  ".into()))
            .await
            .unwrap();
        assert!(backend.github_token_saved_cached());
        assert!(github_releases::has_stored_token());
        assert!(secret_file().is_file());
        assert_eq!(
            github_releases::exhausted_until(irori_core::util::unix_now()),
            None
        );

        // Verify the token is never written into settings.json.
        let settings_json = serde_json::to_string(&backend.settings.app()).unwrap();
        assert!(!settings_json.contains("github_pat_test_secret_123"));

        // Preloading from disk restores the saved token into memory.
        github_releases::set_api_token(None);
        *backend.github.saved.write() = None;
        backend.preload_github_token().await;
        assert!(backend.github_token_saved_cached());
        assert!(github_releases::has_stored_token());

        // Malformed tokens with whitespace/newlines are rejected cleanly.
        assert!(
            backend
                .set_github_api_token(Some("bad\ntoken".into()))
                .await
                .is_err()
        );

        // Clearing removes the secret file and in-memory token.
        backend.set_github_api_token(None).await.unwrap();
        assert!(!secret_file().exists());
        assert!(!backend.github_token_saved_cached());
        assert!(!github_releases::has_stored_token());
    }
}
