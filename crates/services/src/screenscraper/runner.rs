//! Single-game and batch ScreenScraper download runner with `Semaphore(maxthreads)`,
//! `CancellationToken`, auto-pause while a game is playing, daily quota stop,
//! non-destructive queue draining, and localized completion notices.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use irori_core::process::CancellationToken;
use irori_core::{Event, GameInfo, Notice, NoticeLevel};
use irori_extras::screenscraper::{
    Client, GameQuery, ScrapeError, UserCredentials, hash_rom, system_id,
};
use tokio::sync::Semaphore;
use tokio::sync::broadcast::error::RecvError;

use crate::Backend;

use super::ScrapeOptions;
use super::store::{self, ScreenScraperEntry};

fn is_blank(slot: &Option<String>) -> bool {
    slot.as_deref().is_none_or(|s| s.trim().is_empty())
}

fn notify_progress(b: &Backend) {
    b.bus.emit(Event::LibraryUpdated(b.library().revision));
}

pub(super) async fn run_batch(
    b: Backend,
    creds: UserCredentials,
    max_threads: u32,
    cancel: CancellationToken,
) {
    notify_progress(&b);
    let client = Arc::new(Client::new());
    let sem = Arc::new(Semaphore::new(max_threads.clamp(1, 8) as usize));
    let compact = b.settings.app().screenscraper.prefer_compact_video;
    let mut handles = Vec::new();
    let quota_flag = Arc::new(AtomicBool::new(false));
    let updated = Arc::new(AtomicUsize::new(0));
    let not_found = Arc::new(AtomicUsize::new(0));

    let has_manual = loop {
        let stop_now = cancel.is_cancelled() || quota_flag.load(Ordering::Relaxed);
        let next = if stop_now {
            None
        } else {
            b.screenscraper.queue.lock().pop_next()
        };

        let Some((id, opts)) = next else {
            for h in handles.drain(..) {
                if let Err(e) = h.await {
                    tracing::debug!("screenscraper worker task failed: {e}");
                }
            }
            let force = cancel.is_cancelled() || quota_flag.load(Ordering::Relaxed);
            if let Some(manual) = b.screenscraper.queue.lock().try_finish(force) {
                break manual;
            }
            continue;
        };

        // Pause cleanly while any game is playing, waking on EventBus updates.
        let mut rx = b.bus.subscribe();
        let mut was_paused = false;
        while !b.running_games().is_empty() && !cancel.is_cancelled() {
            if !was_paused {
                was_paused = true;
                b.screenscraper.update_progress(|p| p.paused = true);
                notify_progress(&b);
            }
            tokio::select! {
                _ = cancel.cancelled() => break,
                ev = rx.recv() => match ev {
                    Ok(Event::Status(_) | Event::StatusCleared(_) | Event::GameExited { .. })
                    | Err(RecvError::Lagged(_)) => {}
                    Ok(_) => {}
                    Err(RecvError::Closed) => break,
                },
            }
        }
        drop(rx);
        if was_paused {
            b.screenscraper.update_progress(|p| p.paused = false);
            notify_progress(&b);
        }
        if cancel.is_cancelled() {
            continue;
        }
        let permit = match sem.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => continue,
        };
        let (b, client, creds, cancel, quota_flag, updated, not_found) = (
            b.clone(),
            client.clone(),
            creds.clone(),
            cancel.clone(),
            quota_flag.clone(),
            updated.clone(),
            not_found.clone(),
        );
        handles.push(irori_core::task::spawn(async move {
            let _permit = permit;
            if cancel.is_cancelled() || quota_flag.load(Ordering::Relaxed) {
                return;
            }
            if let Some(game) = b.game(&id) {
                match scrape_one(&b, &client, &creds, &game, opts, compact, &cancel).await {
                    Ok(ScrapeOutcome::Updated) => {
                        updated.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(ScrapeOutcome::UpToDate) => {}
                    Err(ScrapeError::NotFound) => {
                        not_found.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(ScrapeError::QuotaExceeded) => {
                        quota_flag.store(true, Ordering::Relaxed);
                        b.screenscraper.update_progress(|p| p.quota_reached = true);
                    }
                    Err(e) => {
                        tracing::debug!("ScreenScraper skipped {}: {e}", id.key());
                    }
                }
            }
            b.screenscraper.update_progress(|p| p.done += 1);
            notify_progress(&b);
        }));
    };

    let quota_reached = quota_flag.load(Ordering::Relaxed);
    let (done, total) = {
        let mut p = b.screenscraper.progress.write();
        p.active = false;
        p.paused = false;
        p.quota_reached = quota_reached;
        (p.done, p.total)
    };
    b.rebuild_library();

    if let Some(notice) = completion_notice(
        cancel.is_cancelled(),
        quota_reached,
        has_manual,
        updated.load(Ordering::Relaxed),
        not_found.load(Ordering::Relaxed),
        done,
        total,
    ) {
        b.bus.emit(Event::Notice(notice));
    }
}

fn completion_notice(
    cancelled: bool,
    quota_reached: bool,
    has_manual: bool,
    updated: usize,
    not_found: usize,
    done: usize,
    total: usize,
) -> Option<Notice> {
    if cancelled {
        return None;
    }
    if quota_reached {
        let done_s = done.to_string();
        let total_s = total.to_string();
        return Some(
            Notice::new(
                NoticeLevel::Warning,
                format!(
                    "Daily ScreenScraper limit reached. {done} of {total} done. Run Download media tomorrow to finish."
                ),
            )
            .keys(
                "shell.notice.screenscraper_quota_reached",
                None,
                &[("done", &done_s), ("total", &total_s)],
            ),
        );
    }
    if updated > 0 {
        let count_s = updated.to_string();
        let nf_s = not_found.to_string();
        let (title_key, title) = if updated == 1 {
            (
                "shell.notice.screenscraper_done_one",
                "Media downloaded for 1 game.".to_string(),
            )
        } else {
            (
                "shell.notice.screenscraper_done_other",
                format!("Media downloaded for {updated} games."),
            )
        };
        let (msg_key, msg) = if not_found == 0 {
            (None, None)
        } else if not_found == 1 {
            (
                Some("shell.notice.screenscraper_not_found_one"),
                Some("ScreenScraper didn't recognize 1 game.".to_string()),
            )
        } else {
            (
                Some("shell.notice.screenscraper_not_found_other"),
                Some(format!("ScreenScraper didn't recognize {not_found} games.")),
            )
        };
        let mut n = Notice::new(NoticeLevel::Success, title).keys(
            title_key,
            msg_key,
            &[("count", &count_s), ("not_found", &nf_s)],
        );
        if let Some(m) = msg {
            n = n.message(m);
        }
        return Some(n);
    }
    if not_found > 0 {
        let nf_s = not_found.to_string();
        let (key, title) = if not_found == 1 {
            (
                "shell.notice.screenscraper_not_found_one",
                "ScreenScraper didn't recognize 1 game.".to_string(),
            )
        } else {
            (
                "shell.notice.screenscraper_not_found_other",
                format!("ScreenScraper didn't recognize {not_found} games."),
            )
        };
        return Some(Notice::new(NoticeLevel::Info, title).keys(
            key,
            None,
            &[("not_found", &nf_s)],
        ));
    }
    if has_manual {
        return Some(
            Notice::new(NoticeLevel::Info, "Everything is already up to date.").keys(
                "shell.notice.screenscraper_up_to_date",
                None,
                &[],
            ),
        );
    }
    None
}

enum ScrapeOutcome {
    Updated,
    UpToDate,
}

async fn scrape_one(
    b: &Backend,
    client: &Client,
    creds: &UserCredentials,
    game: &GameInfo,
    opts: ScrapeOptions,
    compact_video: bool,
    cancel: &CancellationToken,
) -> Result<ScrapeOutcome, ScrapeError> {
    let id = game.id();
    let mut entry = b.screenscraper_entry(&id).unwrap_or_default();
    let before = entry.clone();

    let need_video = opts.videos && (opts.replace || entry.video.is_none());
    let need_cover =
        opts.artwork && (opts.replace || (entry.cover.is_none() && is_blank(&game.art_cover)));
    let need_logo =
        opts.artwork && (opts.replace || (entry.logo.is_none() && is_blank(&game.art_logo)));
    let need_fanart = opts.artwork
        && (opts.replace || (entry.fanart.is_none() && is_blank(&game.art_background)));
    let need_shot = opts.artwork && (opts.replace || entry.screenshot.is_none());
    let need_art = need_cover || need_logo || need_fanart || need_shot;
    let need_details = opts.details
        && (opts.replace
            || (entry.synopsis.is_none() && is_blank(&game.description))
            || (entry.developer.is_none() && is_blank(&game.developer))
            || (entry.publisher.is_none() && is_blank(&game.publisher))
            || (entry.genres.is_empty() && game.genres.is_empty())
            || (entry.release_date.is_none() && is_blank(&game.release_date)));
    if !need_video && !need_art && !need_details {
        return Ok(ScrapeOutcome::UpToDate);
    }
    let rom_path = game.install.as_ref().map(|i| PathBuf::from(&i.executable));
    let hashes = match rom_path.as_deref() {
        Some(p) => hash_rom(p).await,
        None => None,
    };
    let rom_size = hashes.as_ref().map(|h| h.size).or_else(|| {
        rom_path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()))
    });
    let rom_name = rom_path
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| game.title.clone());
    let query = GameQuery {
        system_id: game.system.as_deref().and_then(system_id),
        rom_name,
        rom_size,
        crc: hashes.as_ref().map(|h| h.crc.clone()),
        md5: hashes.as_ref().map(|h| h.md5.clone()),
        sha1: hashes.as_ref().map(|h| h.sha1.clone()),
    };
    let rec = client.game_infos(creds, &query).await?;
    let rel_dir = store::game_dir_rel(&id);
    let root = store::root();

    let download = |url: Option<&str>, file: &str| {
        let rel = rel_dir.join(file).to_string_lossy().into_owned();
        let dest = root.join(&rel);
        url.map(|u| (u.to_string(), rel, dest))
    };
    if need_video {
        let chosen = if compact_video {
            rec.media
                .video_normalized
                .as_deref()
                .or(rec.media.video.as_deref())
        } else {
            rec.media
                .video
                .as_deref()
                .or(rec.media.video_normalized.as_deref())
        };
        if let Some((u, rel, dest)) = download(chosen, "video.mp4") {
            client.download_atomic(&u, &dest, cancel).await?;
            entry.video = Some(rel);
        }
    }
    if need_art {
        let mut replaced_any_art = false;
        for (wanted, slot, url, name) in [
            (
                need_cover,
                &mut entry.cover,
                rec.media.box_2d.as_deref(),
                "cover.png",
            ),
            (
                need_logo,
                &mut entry.logo,
                rec.media.wheel.as_deref(),
                "logo.png",
            ),
            (
                need_fanart,
                &mut entry.fanart,
                rec.media.fanart.as_deref(),
                "fanart.jpg",
            ),
            (
                need_shot,
                &mut entry.screenshot,
                rec.media.screenshot.as_deref(),
                "screenshot.jpg",
            ),
        ] {
            if wanted
                && let Some((u, rel, dest)) = download(url, name)
                && client.download_atomic(&u, &dest, cancel).await.is_ok()
            {
                *slot = Some(rel);
                if opts.replace {
                    replaced_any_art = true;
                }
            }
        }
        if replaced_any_art {
            entry.art_override = true;
        }
    }
    if need_details {
        apply_details(&mut entry, &rec, opts.replace);
    }
    let changed = entry != before;
    if changed && !entry.is_empty() {
        b.screenscraper_save_entry(&id, entry).await;
    }
    Ok(if changed {
        ScrapeOutcome::Updated
    } else {
        ScrapeOutcome::UpToDate
    })
}

fn apply_details(
    entry: &mut ScreenScraperEntry,
    rec: &irori_extras::screenscraper::GameRecord,
    replace: bool,
) {
    if (replace || entry.synopsis.is_none()) && rec.synopsis.is_some() {
        entry.synopsis = rec.synopsis.clone();
    }
    if (replace || entry.developer.is_none()) && rec.developer.is_some() {
        entry.developer = rec.developer.clone();
    }
    if (replace || entry.publisher.is_none()) && rec.publisher.is_some() {
        entry.publisher = rec.publisher.clone();
    }
    if (replace || entry.genres.is_empty()) && !rec.genres.is_empty() {
        entry.genres = rec.genres.clone();
    }
    if (replace || entry.release_date.is_none()) && rec.release_date.is_some() {
        entry.release_date = rec.release_date.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_notices_distinguish_manual_auto_not_found_and_quota() {
        assert!(completion_notice(true, false, true, 5, 0, 5, 10).is_none());
        assert!(completion_notice(false, false, false, 0, 0, 3, 3).is_none());

        let up = completion_notice(false, false, true, 0, 0, 3, 3).unwrap();
        assert_eq!(up.title_key, Some("shell.notice.screenscraper_up_to_date"));

        let quota = completion_notice(false, true, false, 2, 0, 2, 10).unwrap();
        assert_eq!(quota.level, NoticeLevel::Warning);
        assert_eq!(
            quota.title_key,
            Some("shell.notice.screenscraper_quota_reached")
        );

        let mixed = completion_notice(false, false, true, 4, 2, 6, 6).unwrap();
        assert_eq!(mixed.level, NoticeLevel::Success);
        assert_eq!(
            mixed.title_key,
            Some("shell.notice.screenscraper_done_other")
        );
        assert_eq!(
            mixed.message_key,
            Some("shell.notice.screenscraper_not_found_other")
        );

        let only_nf = completion_notice(false, false, false, 0, 1, 1, 1).unwrap();
        assert_eq!(only_nf.level, NoticeLevel::Info);
        assert_eq!(
            only_nf.title_key,
            Some("shell.notice.screenscraper_not_found_one")
        );
    }
}
