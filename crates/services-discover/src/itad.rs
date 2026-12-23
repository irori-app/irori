//! Optional user-supplied IsThereAnyDeal (ITAD) API v2 key for on-demand
//! 12-month price history lookups on rare search items outside the regional
//! snapshot, sealed in `<config>/itad.json` via `irori_secrets` and never
//! logged or stored in `settings.json`.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use irori_core::Paths;
use serde::{Deserialize, Serialize};

use crate::Svc;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ItadSecret {
    api_key: String,
}

#[derive(Default)]
pub(crate) struct ItadState {
    /// `None` until loaded from disk; then the trimmed key (if any).
    api_key: tokio::sync::Mutex<Option<Option<String>>>,
}

impl ItadState {
    pub(crate) async fn clear_cache(&self) {
        *self.api_key.lock().await = None;
    }
}

fn secret_file() -> PathBuf {
    Paths::get().config.join("itad.json")
}

impl Svc<'_> {
    fn itad(&self) -> std::sync::Arc<ItadState> {
        self.get_or_init_extension(ItadState::default)
    }

    /// Load and return the saved ITAD API key, if any.
    pub async fn itad_api_key(&self) -> Option<String> {
        let itad = self.itad();
        let mut guard = itad.api_key.lock().await;
        if guard.is_none() {
            let loaded = irori_core::task::spawn_blocking(|| {
                irori_secrets::load::<ItadSecret>(&secret_file())
            })
            .await
            .ok()
            .flatten()
            .map(|s| s.api_key.trim().to_string())
            .filter(|k| !k.is_empty());
            *guard = Some(loaded);
        }
        guard.clone().flatten()
    }

    /// Whether a personal ITAD API key is currently saved.
    pub async fn itad_key_saved(&self) -> bool {
        self.itad_api_key().await.is_some()
    }

    /// Save a personal ITAD API key, or with `None`/empty remove the saved one.
    pub async fn set_itad_api_key(&self, key: Option<String>) -> Result<()> {
        let cleaned = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let next = match cleaned {
            Some(api_key) => {
                let to_save = ItadSecret {
                    api_key: api_key.clone(),
                };
                irori_core::task::spawn_blocking(move || {
                    irori_secrets::write_json(&secret_file(), &to_save)
                })
                .await
                .context("saving ITAD API key stopped")?
                .context("Could not save the ITAD API key")?;
                Some(api_key)
            }
            None => {
                irori_core::task::spawn_blocking(|| match std::fs::remove_file(secret_file()) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                })
                .await
                .context("removing ITAD API key stopped")?
                .context("Could not remove the ITAD API key")?;
                None
            }
        };
        let itad = self.itad();
        *itad.api_key.lock().await = Some(next);
        Ok(())
    }
}
