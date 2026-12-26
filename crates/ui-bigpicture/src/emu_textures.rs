//! Pure state, progress throttling, and copy formatting for Big Picture's
//! `Game Page -> Options -> Texture packs` tab.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use gpui_kit::{SharedString, Task};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services_emulation::{
    RemoteTexturePack, TextureInstallProgress, TexturePackStatus, TextureStage,
};
use irori_ui::i18n::{t, t_args};

/// Minimum byte increment between UI progress notifications during streamed
/// HD texture pack downloads.
pub const PROGRESS_NOTIFY_STEP_BYTES: u64 = 512 * 1024;

/// Human-readable megabyte/gigabyte formatter for 10-foot texture pack rows.
pub fn format_mb(bytes: u64) -> SharedString {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * MB;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB).into()
    } else if bytes >= 1024 * 1024 {
        format!("{:.0} MB", bytes as f64 / MB).into()
    } else {
        format!("{} KB", (bytes / 1024).max(1)).into()
    }
}

/// Compact numeric tag for [`TextureStage`] used for atomic change detection.
pub fn stage_code(stage: TextureStage) -> u8 {
    match stage {
        TextureStage::CheckingSpace => 0,
        TextureStage::Downloading => 1,
        TextureStage::Verifying => 2,
        TextureStage::Extracting => 3,
        TextureStage::EnablingIni => 4,
    }
}

/// Throttled callback for streamed texture pack installation progress.
pub type TextureProgressCb = Arc<dyn Fn(TextureInstallProgress) + Send + Sync>;

/// Initial progress snapshot, watch receiver, and throttled callback.
pub struct TextureProgressWatch {
    pub initial: Option<TextureInstallProgress>,
    pub rx: tokio::sync::watch::Receiver<Option<TextureInstallProgress>>,
    pub on_progress: TextureProgressCb,
}

/// Create a throttled watch-channel progress sink for streamed downloads.
pub fn progress_watch(total_bytes: u64) -> TextureProgressWatch {
    let initial = Some(TextureInstallProgress {
        stage: TextureStage::CheckingSpace,
        downloaded: 0,
        total: (total_bytes > 0).then_some(total_bytes),
    });
    let (tx, rx) = tokio::sync::watch::channel(initial);
    let last_stage = AtomicU8::new(stage_code(TextureStage::CheckingSpace));
    let last_bytes = AtomicU64::new(0);
    let on_progress: TextureProgressCb = Arc::new(move |p| {
        let sc = stage_code(p.stage);
        let prev_stage = last_stage.load(Ordering::Relaxed);
        let prev_bytes = last_bytes.load(Ordering::Relaxed);
        let done = p.total.is_some_and(|t| t > 0 && p.downloaded >= t);
        if sc != prev_stage
            || done
            || p.downloaded.saturating_sub(prev_bytes) >= PROGRESS_NOTIFY_STEP_BYTES
        {
            last_stage.store(sc, Ordering::Relaxed);
            last_bytes.store(p.downloaded, Ordering::Relaxed);
            tx.send_modify(|slot| *slot = Some(p));
        }
    });
    TextureProgressWatch {
        initial,
        rx,
        on_progress,
    }
}

/// Per-game loaded HD texture pack state cached on `BigPictureView`.
#[derive(Default)]
pub struct BpTexturesState {
    pub game_id: Option<GameId>,
    pub loading: bool,
    pub busy_cancel: Option<CancellationToken>,
    pub progress: Option<TextureInstallProgress>,
    pub progress_task: Option<Task<()>>,
    pub confirm_remove: bool,
    pub removing: bool,
    pub data: Option<TexturePackStatus>,
    pub error: Option<SharedString>,
}

impl BpTexturesState {
    /// Progress subtitle for the `Cancel` row while downloading.
    pub fn cancel_subtitle(&self) -> Option<SharedString> {
        self.progress
            .and_then(|p| p.total.filter(|t| *t > 0).map(|t| (p.downloaded, t)))
            .map(|(dl, tot)| SharedString::from(format!("{} / {}", format_mb(dl), format_mb(tot))))
    }

    /// Subtitle for the `Search online` refresh row.
    pub fn refresh_subtitle(&self) -> SharedString {
        let count = self.data.as_ref().map(|d| d.available.len()).unwrap_or(0);
        if self.loading {
            t("bigpicture.textures.loading")
        } else if let Some(err) = self.error.clone() {
            err
        } else if count == 1 {
            t("bigpicture.textures.available_count_one")
        } else {
            t_args(
                "bigpicture.textures.available_count",
                &[("count", count.to_string().as_str())],
            )
        }
    }

    /// Title, subtitle, and badge for the 1-click / 2-step `Remove` row.
    pub fn remove_copy(&self) -> Option<(SharedString, SharedString, (SharedString, bool))> {
        let inst = self.data.as_ref()?.installed.as_ref()?;
        let size = format_mb(inst.size_bytes);
        if self.confirm_remove {
            Some((
                t("bigpicture.textures.confirm_remove"),
                t_args(
                    "bigpicture.textures.confirm_remove_desc",
                    &[("name", inst.name.as_str()), ("size", size.as_str())],
                ),
                (t("bigpicture.textures.confirm_badge"), false),
            ))
        } else {
            Some((
                t("bigpicture.textures.remove"),
                SharedString::from(format!("{} · {size}", inst.name)),
                (t("bigpicture.textures.installed_badge"), true),
            ))
        }
    }

    /// Look up a remote texture pack by id and format its display subtitle.
    pub fn remote_pack_copy(&self, pack_id: &str) -> Option<(SharedString, SharedString)> {
        let pack = self.find_remote(pack_id)?;
        let sub = if pack.size_bytes > 0 {
            SharedString::from(format!("{} · {}", format_mb(pack.size_bytes), pack.source))
        } else {
            SharedString::from(pack.source.clone())
        };
        Some((SharedString::from(pack.name.clone()), sub))
    }

    /// Find an available remote texture pack by id.
    pub fn find_remote(&self, pack_id: &str) -> Option<&RemoteTexturePack> {
        self.data
            .as_ref()?
            .available
            .iter()
            .find(|p| p.id == pack_id)
    }
}
