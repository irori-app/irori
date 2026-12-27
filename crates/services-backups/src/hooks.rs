//! Save-snapshot hook wired into `irori-services` by `register`.

use std::path::Path;

use anyhow::Context as _;
use irori_core::{GameId, async_trait};
use irori_services::{Backend, SaveSnapshotHook};

use crate::{Svc, save_snapshots};

pub(crate) struct BackupsSaveSnapshotHook;

#[async_trait]
impl SaveSnapshotHook for BackupsSaveSnapshotHook {
    async fn take_snapshot(&self, backend: &Backend, id: &GameId, saves: &str, reason: &str) {
        let keep = backend.settings.app().save_snapshots;
        let (id, saves, reason) = (id.clone(), saves.to_string(), reason.to_string());
        let taken = backend
            .spawn_blocking(move || {
                save_snapshots::take(&id, &saves, &reason, keep)
                    .with_context(|| format!("snapshot of {id}'s saves"))
            })
            .await;
        match taken {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!("{e:#}"),
            Err(e) => tracing::warn!("snapshot of saves: {e}"),
        }
    }

    async fn before_prefix_tool(
        &self,
        backend: &Backend,
        prefix: &Path,
        tool: &str,
    ) -> anyhow::Result<()> {
        Svc(backend.clone())
            .maybe_auto_snapshot_before_tools(prefix, tool)
            .await
    }
}
