//! `metadata.resolve` extension hook dispatch for additional game metadata.

use irori_core::process::CancellationToken;

use crate::ext_host::ExtHostManager;

use super::{ExtensionMetadataResult, MetadataResolveRequest};

impl ExtHostManager {
    /// Resolve additional metadata from enabled `metadata.resolve` extensions.
    pub async fn resolve_metadata(
        &self,
        req: &MetadataResolveRequest,
        cancel: CancellationToken,
    ) -> Vec<ExtensionMetadataResult> {
        if self.is_suppressed() || cancel.is_cancelled() || req.title.is_empty() {
            return Vec::new();
        }
        Vec::new()
    }

    /// Convenience wrapper building a [`MetadataResolveRequest`] before calling
    /// [`Self::resolve_metadata`].
    pub async fn resolve_metadata_for(
        &self,
        runner: &str,
        app_name: &str,
        title: &str,
        release_year: Option<u32>,
        cancel: CancellationToken,
    ) -> Vec<ExtensionMetadataResult> {
        let req = MetadataResolveRequest {
            runner: runner.to_owned(),
            app_name: app_name.to_owned(),
            title: title.to_owned(),
            release_year,
        };
        self.resolve_metadata(&req, cancel).await
    }
}
