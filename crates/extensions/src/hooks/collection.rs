//! `collection.filter` extension hook dispatch for dynamic extension collections.

use irori_core::process::CancellationToken;

use crate::ext_host::ExtHostManager;

use super::{CollectionFilterInput, ExtensionCollectionResult};

impl ExtHostManager {
    /// Evaluate enabled `collection.filter` extensions against `games`.
    pub async fn eval_collection_filters(
        &self,
        games: &[CollectionFilterInput],
        cancel: CancellationToken,
    ) -> Vec<ExtensionCollectionResult> {
        if self.is_suppressed() || cancel.is_cancelled() || games.is_empty() {
            return Vec::new();
        }
        Vec::new()
    }
}
