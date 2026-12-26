//! `feed.items` extension hook dispatch for community news and release feeds.

use irori_core::process::CancellationToken;

use crate::ext_host::ExtHostManager;

use super::FeedItemRecord;

impl ExtHostManager {
    /// Fetch validated `feed.items` entries from enabled feed extensions.
    pub async fn fetch_feed_items(
        &self,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<FeedItemRecord> {
        if offline_mode || self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        Vec::new()
    }
}
