//! Cloud debrid runner for `.torrent` files and `magnet:` URIs: submits to the
//! configured provider, tracks cloud caching progress, downloads resolved HTTPS
//! file(s) natively through `irori-depot`, refreshes expired links on resume,
//! and performs optional post-download cloud slot cleanup.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::CancellationToken;
use irori_depot::{FileEntry, Finished, Job, Options};
use irori_settings_schema::DebridProvider;
use irori_web_downloads::debrid::{DebridProgressUpdate, DebridResolution, DebridSource};

use super::http_probe::{
    fetch_remote_torrent_bytes, journal_path, persist_torrent_bytes, unique_file_name,
};
use super::model::{WebDownload, WebDownloadKind, WebDownloadState};
use super::setup_cleanup::unique_child_dir;
use super::{StopReason, torrent_meta};
use crate::WebDownloadsService;

impl WebDownloadsService {
    pub(super) async fn run_debrid_item(
        &self,
        item: &WebDownload,
        provider: DebridProvider,
        cancel: &CancellationToken,
    ) -> Result<Option<(PathBuf, Option<String>)>> {
        let api_key = self.load_debrid_api_key(provider).await?.with_context(|| {
            format!(
                "No API key is saved for {}. Add one in Settings -> General -> Downloads.",
                provider.display_name()
            )
        })?;
        let client = self.build_debrid_client(provider, api_key)?;

        let torrent_bytes = match &item.stored_torrent {
            Some(path) if path.is_file() => Some(
                tokio::fs::read(path)
                    .await
                    .with_context(|| format!("reading {}", path.display()))?,
            ),
            _ if item.kind == WebDownloadKind::TorrentFile
                && (item.source.starts_with("http://") || item.source.starts_with("https://")) =>
            {
                let bytes = fetch_remote_torrent_bytes(&item.source, cancel).await?;
                let preview = torrent_meta::parse_torrent(&bytes)?;
                let stored = persist_torrent_bytes(&item.id, &bytes)?;
                let mut state = self.web_downloads.lock();
                if let Some(entry) = state.active.iter_mut().find(|w| w.id == item.id) {
                    entry.stored_torrent = Some(stored);
                    if !entry.custom_title {
                        entry.title = preview.name;
                    }
                }
                state.save();
                Some(bytes)
            }
            _ => None,
        };

        let torrent_filename = format!(
            "{}.torrent",
            irori_core_io::fs_part::sanitize_download_name(&item.title)
        );
        let source = match torrent_bytes.as_deref() {
            Some(bytes) => DebridSource::TorrentBytes {
                filename: &torrent_filename,
                bytes,
            },
            None if item.kind == WebDownloadKind::Magnet => DebridSource::Magnet(&item.source),
            None => bail!("Torrent file is missing on disk"),
        };

        let existing_remote = item.remote_id.clone();
        let resolution = match self
            .resolve_debrid_with_updates(&client, item, existing_remote.as_deref(), source, cancel)
            .await
        {
            Ok(res) => res,
            Err(err) => {
                if self.is_cancel_or_remove(&item.id)
                    && let Some(rid) = self.current_remote_id(&item.id)
                {
                    let _ = client.delete_remote(&rid).await;
                }
                return Err(err);
            }
        };

        let finished = match self
            .download_resolved_debrid_files(item, &resolution, cancel)
            .await
        {
            Ok(outcome) => outcome,
            Err(err) if is_expired_link_error(&err) && !cancel.is_cancelled() => {
                // Unrestricted CDN URLs expire across long pauses; refresh once from `remote_id`.
                let refreshed = self
                    .resolve_debrid_with_updates(
                        &client,
                        item,
                        Some(&resolution.remote_id),
                        source,
                        cancel,
                    )
                    .await?;
                self.download_resolved_debrid_files(item, &refreshed, cancel)
                    .await?
            }
            Err(err) => {
                if self.is_cancel_or_remove(&item.id) {
                    let _ = client.delete_remote(&resolution.remote_id).await;
                }
                return Err(err);
            }
        };

        match finished {
            Some((output_path, title)) => {
                if self.settings.app().web_downloads.debrid_clean_remote
                    && let Err(err) = client.delete_remote(&resolution.remote_id).await
                {
                    tracing::warn!(
                        provider = provider.display_name(),
                        "cleaning up remote debrid slot: {err:#}"
                    );
                }
                Ok(Some((output_path, title)))
            }
            None => {
                if self.is_cancel_or_remove(&item.id) {
                    let _ = client.delete_remote(&resolution.remote_id).await;
                }
                Ok(None)
            }
        }
    }

    async fn resolve_debrid_with_updates(
        &self,
        client: &irori_web_downloads::debrid::DebridClient,
        item: &WebDownload,
        existing_remote_id: Option<&str>,
        source: DebridSource<'_>,
        cancel: &CancellationToken,
    ) -> Result<DebridResolution> {
        let id = item.id.clone();
        let b = self.clone();
        client
            .resolve_until_ready(
                existing_remote_id,
                source,
                &item.selected_files,
                cancel,
                move |update: DebridProgressUpdate| {
                    let mut state = b.web_downloads.lock();
                    if let Some(entry) = state.active.iter_mut().find(|w| w.id == id) {
                        let remote_changed =
                            entry.remote_id.as_deref() != Some(update.remote_id.as_str());
                        entry.remote_id = Some(update.remote_id);
                        entry.state = if update.caching {
                            WebDownloadState::CloudCaching
                        } else {
                            WebDownloadState::CloudResolving
                        };
                        entry.cloud_progress = update.progress_pct;
                        entry.download_speed = update.speed_bytes_per_sec.unwrap_or(0);
                        entry.eta_secs = None;
                        if !entry.custom_title
                            && let Some(t) = update.title
                            && !t.trim().is_empty()
                        {
                            entry.title = t;
                        }
                        if remote_changed {
                            state.save();
                        }
                    }
                },
            )
            .await
    }

    async fn download_resolved_debrid_files(
        &self,
        item: &WebDownload,
        resolution: &DebridResolution,
        cancel: &CancellationToken,
    ) -> Result<Option<(PathBuf, Option<String>)>> {
        tokio::fs::create_dir_all(&item.destination)
            .await
            .with_context(|| format!("creating {}", item.destination.display()))?;

        let (root_dir, output_path, entries, display_title) = if resolution.files.len() == 1 {
            let file = resolution
                .files
                .first()
                .context("no resolved files to download")?;
            let bare_name = file
                .relative_path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&file.relative_path);
            let sanitized = irori_core_io::fs_part::sanitize_download_name(bare_name);
            let final_name = match &item.output_path {
                Some(existing) if existing.parent() == Some(item.destination.as_path()) => existing
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| unique_file_name(&item.destination, &sanitized)),
                _ => unique_file_name(&item.destination, &sanitized),
            };
            let normalized = irori_depot::path::normalize(&final_name)?;
            let entry = FileEntry::whole(
                normalized,
                file.size_bytes,
                None,
                vec![file.download_url.clone()],
            );
            let out = item.destination.join(&final_name);
            let title = (!item.custom_title).then_some(final_name);
            (item.destination.clone(), out, vec![entry], title)
        } else {
            let folder_base = irori_core_io::fs_part::sanitize_download_name(&resolution.title);
            let target_dir = match &item.output_path {
                Some(existing) if existing.starts_with(&item.destination) => existing.clone(),
                _ => unique_child_dir(&item.destination, &folder_base),
            };
            tokio::fs::create_dir_all(&target_dir)
                .await
                .with_context(|| format!("creating {}", target_dir.display()))?;
            let mut entries = Vec::with_capacity(resolution.files.len());
            for file in &resolution.files {
                let normalized = irori_depot::path::normalize(&file.relative_path)?;
                entries.push(FileEntry::whole(
                    normalized,
                    file.size_bytes,
                    None,
                    vec![file.download_url.clone()],
                ));
            }
            let title = (!item.custom_title).then(|| resolution.title.clone());
            (target_dir.clone(), target_dir, entries, title)
        };

        let total_size: u64 = entries
            .iter()
            .fold(0u64, |acc, f| acc.saturating_add(f.size));
        {
            let mut state = self.web_downloads.lock();
            if let Some(entry) = state.active.iter_mut().find(|w| w.id == item.id) {
                entry.state = WebDownloadState::Running;
                entry.cloud_progress = None;
                entry.remote_id = Some(resolution.remote_id.clone());
                entry.output_path = Some(output_path.clone());
                if total_size > 0 {
                    entry.bytes_total = total_size;
                }
                if !entry.custom_title && !resolution.title.trim().is_empty() {
                    entry.title = resolution.title.clone();
                }
                entry.download_speed = 0;
            }
            state.save();
        }
        self.bus.emit(irori_core::Event::DownloadQueueChanged);
        self.reconcile_bandwidth_limits();

        let opts = Options {
            workers: 0,
            rate_limiter: Some(self.rate_limiter.clone()),
            journal: Some(journal_path(&item.id)),
            allow_unknown_size: true,
            ..Options::default()
        };

        let (b, id) = (self.clone(), item.id.clone());
        let progress = Arc::new(move |p: irori_depot::Progress| {
            let mut state = b.web_downloads.lock();
            if let Some(entry) = state.active.iter_mut().find(|w| w.id == id) {
                entry.state = WebDownloadState::Running;
                entry.cloud_progress = None;
                entry.bytes_done = p.bytes_done;
                if p.bytes_total > 0 {
                    entry.bytes_total = p.bytes_total;
                }
                entry.download_speed = p.download_speed;
                entry.eta_secs = p.eta_secs;
            }
        });

        let finished = irori_depot::download(
            &irori_core_io::http::download_client(),
            Job {
                root: &root_dir,
                files: &entries,
                remove: &[],
            },
            &opts,
            progress,
            cancel,
        )
        .await?;

        match finished {
            Finished::Done => Ok(Some((output_path, display_title))),
            Finished::Cancelled => Ok(None),
        }
    }

    fn is_cancel_or_remove(&self, id: &super::WebDownloadId) -> bool {
        matches!(
            self.web_downloads
                .lock()
                .running
                .get(id)
                .and_then(|r| r.stop),
            Some(StopReason::Cancel { .. } | StopReason::Remove)
        )
    }

    fn current_remote_id(&self, id: &super::WebDownloadId) -> Option<String> {
        self.web_downloads
            .lock()
            .active
            .iter()
            .find(|w| &w.id == id)
            .and_then(|w| w.remote_id.clone())
    }
}

fn is_expired_link_error(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}");
    msg.contains("403") || msg.contains("404") || msg.contains("410")
}
