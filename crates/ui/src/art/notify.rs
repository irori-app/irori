//! GPUI bridge for desktop notification thumbnails, delegating all disk and
//! image work to [`irori_services::art_cache::notify`].

use std::path::PathBuf;

use gpui_kit::{App, Task};
pub(crate) use irori_services::art_cache::paths::NOTIFICATION_FIT_SIZE;

use super::acquire_download;
use super::scheduler::{ArtPriority, ArtScheduler, JobKey};
use super::try_art_store;

/// A thumbnail of `url` at least `width` pixels wide for a desktop
/// notification: probed or produced off the UI thread with an optional square
/// fit. Returns `None` when it isn't ready within the notification art timeout.
pub(crate) fn notification_thumb(
    url: &str,
    width: u32,
    fit: Option<u32>,
    cx: &App,
) -> Task<Option<PathBuf>> {
    let Some(backend) = crate::state::try_backend(cx) else {
        return Task::ready(None);
    };
    let url = url.to_owned();
    let scheduler =
        try_art_store(cx).map_or_else(|| ArtScheduler::new(1), |s| s.read(cx).scheduler.clone());
    let job = backend.spawn(async move {
        let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
        let sched_dl = scheduler.clone();
        let res = irori_services::art_cache::notify::resolve_notification_thumb(
            &url,
            width,
            fit,
            move || async move { acquire_download(&sched_dl, job_id).await },
        )
        .await;
        scheduler.complete_without_download(job_id);
        res
    });
    cx.background_executor()
        .spawn(async move { job.await.ok().flatten() })
}
