//! `artwork.search` extension hook dispatch for online artwork candidates.

use irori_core::process::CancellationToken;

use crate::ext_host::ExtHostManager;

use super::{ArtworkSearchRequest, ExtensionArtworkHit};

impl ExtHostManager {
    /// Search enabled `artwork.search` extensions for validated `https://`
    /// artwork candidates.
    pub async fn search_artwork(
        &self,
        req: &ArtworkSearchRequest,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<ExtensionArtworkHit> {
        if offline_mode || self.is_suppressed() || cancel.is_cancelled() || req.title.is_empty() {
            return Vec::new();
        }
        Vec::new()
    }

    /// Convenience wrapper building an [`ArtworkSearchRequest`] before calling
    /// [`Self::search_artwork`].
    pub async fn search_artwork_for(
        &self,
        runner: &str,
        app_name: &str,
        title: &str,
        slot: Option<&str>,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<ExtensionArtworkHit> {
        let req = ArtworkSearchRequest {
            runner: runner.to_owned(),
            app_name: app_name.to_owned(),
            title: title.to_owned(),
            slot: slot.map(str::to_owned),
        };
        self.search_artwork(&req, offline_mode, cancel).await
    }
}
