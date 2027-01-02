//! Metadata v2 extension dispatch (`metadata.find`, `metadata.fetch`, `metadata.test`)
//! wired through [`MetadataService`]. Respects offline mode, suppression, and zero-spawn idle.

use irori_core::cmd_spec::CancellationToken;
use irori_extensions::hooks::metadata_v2::{
    MetadataCallStatus, MetadataFindHit, MetadataFindRequest,
};
use serde_json::Value;

use crate::MetadataService;

impl MetadataService {
    /// Query all enabled extensions subscribing to `metadata.find`.
    /// Spawns zero workers when offline, suppressed, or no extension subscribes.
    pub async fn find_extension_metadata(
        &self,
        req: &MetadataFindRequest,
        cancel: CancellationToken,
    ) -> Vec<(String, MetadataCallStatus<Vec<MetadataFindHit>>)> {
        if !self.is_online() || self.ext_host.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        let subs = self.ext_host.subscribers("metadata.find");
        let mut out = Vec::with_capacity(subs.len());
        for m in subs {
            let status = self
                .ext_host
                .run_metadata_find(&m.id, req, cancel.clone())
                .await;
            out.push((m.id, status));
        }
        out
    }

    /// Fetch detailed metadata (with sanitized `description_html`) from `ext_id`.
    pub async fn fetch_extension_metadata(
        &self,
        ext_id: &str,
        remote_id: &str,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Value> {
        if !self.is_online() || self.ext_host.is_suppressed() {
            return MetadataCallStatus::Unreachable("offline or extensions suppressed".into());
        }
        self.ext_host
            .run_metadata_fetch(ext_id, remote_id, cancel)
            .await
    }

    /// Run `metadata.test` health/auth probe against `ext_id`.
    pub async fn test_extension_metadata(
        &self,
        ext_id: &str,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Value> {
        if !self.is_online() || self.ext_host.is_suppressed() {
            return MetadataCallStatus::Unreachable("offline or extensions suppressed".into());
        }
        self.ext_host.run_metadata_test(ext_id, cancel).await
    }
}

#[cfg(test)]
#[path = "ext_metadata_v2_tests.rs"]
mod tests;
