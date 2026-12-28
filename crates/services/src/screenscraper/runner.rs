//! Durable single-consumer queue. Keep the active job in the journal until committed.
use crate::screenscraper::RomMedia as _;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use irori_core::process::CancellationToken;
use irori_core::{Event, GameInfo, Notice, NoticeLevel};
use irori_extras::screenscraper::{
    Client, GameQuery, ScrapeError, UserCredentials, hash_rom, system_id,
};

use crate::Backend;

use super::ScrapeOptions;
use super::store::{self, ScreenScraperEntry};

fn is_blank(slot: &Option<String>) -> bool {
    slot.as_deref().is_none_or(|s| s.trim().is_empty())
}

fn notify_progress(b: &Backend) {
    b.bus.emit(Event::LibraryUpdated(b.library().revision));
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) async fn run_batch(b: Backend, cancel: CancellationToken) {
    b.ensure_screenscraper_dev_loaded().await;
    let client = Client::new();
    let mut creds = None;
    let (mut updated, mut missing) = (0, 0);
    loop {
        let enabled = b.settings.app().screenscraper.enabled;
        let automatic = enabled && b.activity.maintenance_ready();
        let (id, opts, manual, paused, retry_at) = {
            let mut q = b.screenscraper.queue.lock();
            if cancel.is_cancelled() {
                return;
            }
            let Some((id, opts, manual)) = q.next_item(automatic) else {
                let manual = q.try_finish(false).unwrap_or(false);
                let mut p = b.screenscraper.progress.write();
                p.active = false;
                p.paused = false;
                let notice =
                    completion_notice(false, false, manual, updated, missing, p.done, p.total);
                drop(p);
                drop(q);
                b.media_changed();
                b.rebuild_library();
                if let Some(n) = notice {
                    b.bus.emit(Event::Notice(n));
                }
                return;
            };
            (id.clone(), opts, manual, q.paused, q.retry_at)
        };
        let retry = retry_at.saturating_sub(now());
        if paused || retry > 0 || !b.is_online() || (!manual && !automatic) {
            if !b.screenscraper_progress().paused {
                b.screenscraper.update_progress(|p| p.paused = true);
                notify_progress(&b);
            }
            // A manual enqueue, resume, connectivity change or cancellation
            // always wakes us. No periodic game or network polling.
            tokio::select! {
                () = cancel.cancelled() => return,
                () = b.screenscraper.wake.notified() => {},
                () = tokio::time::sleep(Duration::from_secs(retry.min(3600))), if retry > 0 => {},
                () = b.activity.wait_maintenance(), if enabled && !manual && !automatic => {},
            }
            continue;
        }
        b.screenscraper.update_progress(|p| {
            p.paused = false;
            p.quota_reached = false;
        });
        if creds.is_none() {
            creds = super::jobs::credentials().await.ok();
        }
        // A lookup of credentials may have yielded to another launch,
        // a pause or a new user request.
        if cancel.is_cancelled() || !b.is_online() || (!manual && !b.activity.maintenance_ready()) {
            continue;
        }
        {
            let q = b.screenscraper.queue.lock();
            if q.paused
                || q.retry_at > now()
                || !q
                    .items
                    .iter()
                    .any(|(key, options)| *key == id && *options == opts)
            {
                continue;
            }
        }
        let result = match (&creds, b.game(&id)) {
            _ if !manual && b.skip_media(&id.key()) => Ok(ScrapeOutcome::UpToDate),
            (_, None) => Ok(ScrapeOutcome::UpToDate),
            (None, _) => Err(ScrapeError::Unauthorized),
            (Some(c), Some(g)) => {
                scrape_one(
                    &b,
                    &client,
                    c,
                    &g,
                    opts,
                    b.settings.app().screenscraper.prefer_compact_video,
                    &cancel,
                )
                .await
            }
        };
        let mut q = b.screenscraper.queue.lock();
        if cancel.is_cancelled() {
            return;
        }
        let Some(pos) = q.items.iter().position(|(k, _)| k == &id) else {
            continue;
        };
        if q.items[pos].1 != opts {
            continue;
        }
        q.quota = false;
        match result {
            Err(ScrapeError::QuotaExceeded) => {
                q.quota = true;
                q.retry_at = now() + 3600;
                b.screenscraper.update_progress(|p| p.quota_reached = true);
            }
            Err(
                ScrapeError::Unauthorized
                | ScrapeError::InvalidDevCredentials
                | ScrapeError::NotConfigured,
            ) => {
                creds = None;
                q.paused = true;
                q.login_required = true;
                b.screenscraper.update_progress(|p| p.needs_login = true);
            }
            Err(ScrapeError::Http(_)) if q.failures < 3 => {
                q.failures += 1;
                q.retry_at = now() + (1 << q.failures);
            }
            outcome => {
                q.items.remove(pos);
                q.requested.remove(&id);
                q.failures = 0;
                match outcome {
                    Ok(ScrapeOutcome::Updated) => updated += 1,
                    Ok(ScrapeOutcome::Review(candidates)) => q.reviews.push_back(super::Review {
                        game: id,
                        candidates,
                        options: opts,
                    }),
                    Ok(ScrapeOutcome::UpToDate) => {}
                    Err(ScrapeError::NotFound) => missing += 1,
                    Err(_) => {
                        q.failed.push((id, opts));
                    }
                }
                b.screenscraper.update_progress(|p| p.done += 1);
            }
        }
        drop(q);
        b.media_changed();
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

fn unique_title(items: &[super::Candidate], title: &str, system: Option<u32>) -> Option<u64> {
    let sys = system?;
    let mut hits = items.iter().filter(|c| {
        c.system == Some(sys) && c.title.trim().to_lowercase() == title.trim().to_lowercase()
    });
    let id = hits.next()?.id;
    hits.all(|c| c.id == id).then_some(id)
}
enum ScrapeOutcome {
    Review(Vec<super::Candidate>),
    Updated,
    UpToDate,
}

async fn rom_query(game: &GameInfo) -> GameQuery {
    let id = game.id();
    let rom_path = game
        .install
        .as_ref()
        .filter(|_| id.runner == irori_core::Runner::Emulation)
        .map(|i| PathBuf::from(&i.executable));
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
    GameQuery {
        system_id: game.system.as_deref().and_then(system_id),
        rom_name,
        rom_size,
        crc: hashes.as_ref().map(|h| h.crc.clone()),
        md5: hashes.as_ref().map(|h| h.md5.clone()),
        sha1: hashes.as_ref().map(|h| h.sha1.clone()),
    }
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
    for slot in [
        &mut entry.cover,
        &mut entry.logo,
        &mut entry.video,
        &mut entry.fanart,
        &mut entry.screenshot,
    ] {
        if slot
            .as_deref()
            .and_then(store::resolve_rel)
            .is_none_or(|p| !p.is_file())
        {
            *slot = None;
        }
    }
    let data = b.userdata.snapshot();
    let manual = data.overrides.get(&id.key());

    let need_video = manual.is_none_or(|o| o.preview_video.is_none())
        && opts.videos
        && (opts.replace || entry.video.is_none());
    let need_cover = !manual.is_some_and(|o| {
        o.art_cover.is_some() || o.cleared_art.contains(&irori_core::ArtSlotKind::Cover)
    }) && opts.artwork
        && (opts.replace || (entry.cover.is_none() && is_blank(&game.art_cover)));
    let need_logo = !manual.is_some_and(|o| {
        o.art_logo.is_some() || o.cleared_art.contains(&irori_core::ArtSlotKind::Logo)
    }) && opts.artwork
        && (opts.replace || (entry.logo.is_none() && is_blank(&game.art_logo)));
    let need_fanart = !manual.is_some_and(|o| {
        o.art_background.is_some() || o.cleared_art.contains(&irori_core::ArtSlotKind::Background)
    }) && opts.artwork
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
    let query = rom_query(game).await;
    let approved = b
        .screenscraper
        .queue
        .lock()
        .approved
        .get(&id.key())
        .copied();
    let rec = if let Some(key) = approved {
        client.by_id(creds, key).await?
    } else {
        let found = match client.game_infos(creds, &query).await {
            Ok(rec) => Some(rec),
            Err(ScrapeError::NotFound) => None,
            Err(e) => return Err(e),
        };
        if let Some(rec) =
            found.filter(|r| r.verified && query.system_id.is_none_or(|sys| r.system == Some(sys)))
        {
            rec
        } else {
            let records = match client
                .search_games(creds, &game.title, query.system_id)
                .await
            {
                Ok(v) => v,
                Err(ScrapeError::NotFound) => vec![],
                Err(e) => return Err(e),
            };
            let choices = super::jobs::candidates(&records);
            let Some(key) = unique_title(&choices, &game.title, query.system_id) else {
                return Ok(ScrapeOutcome::Review(choices));
            };
            client.by_id(creds, key).await?
        }
    };
    if approved.is_none() && query.system_id.is_some() && rec.system != query.system_id {
        return Ok(ScrapeOutcome::Review(vec![]));
    }
    if cancel.is_cancelled() {
        return Ok(ScrapeOutcome::UpToDate);
    }

    let rel_dir = store::game_dir_rel(&id);
    let root = store::root();

    let download = |url: Option<&str>, file: &str| {
        let rel = rel_dir.join(file).to_string_lossy().into_owned();
        let dest = root.join(&rel);
        url.map(|u| (u.to_string(), rel, dest))
    };
    let mut failure = None;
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
            if wanted && let Some((u, rel, dest)) = download(url, name) {
                if let Err(err) = client.download_atomic(&u, &dest, cancel).await {
                    let stop =
                        matches!(err, ScrapeError::QuotaExceeded | ScrapeError::Unauthorized);
                    failure = Some(err);
                    if stop || cancel.is_cancelled() {
                        break;
                    }
                    continue;
                }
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
    if cancel.is_cancelled() {
        return Ok(ScrapeOutcome::UpToDate);
    }
    if entry != before && !entry.is_empty() {
        b.screenscraper_save_entry(&id, entry.clone()).await?;
    }
    if let Some(err) = failure {
        return Err(err);
    }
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
            b.screenscraper_save_entry(&id, entry.clone()).await?;
        }
    }
    let changed = entry != before;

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
#[cfg(test)]
mod confidence_tests {
    use super::*;
    #[test]
    fn screenscraper_requires_unique_game_on_matching_system() {
        let game = super::super::Candidate {
            id: 42,
            title: "Game II".into(),
            system: Some(3),
        };
        let list = std::slice::from_ref(&game);
        assert_eq!(unique_title(list, "game II", Some(3)), Some(42));
        assert_eq!(unique_title(list, "game II", Some(4)), None);
        assert_eq!(unique_title(list, "game II", None), None);
        assert_eq!(unique_title(list, "game", Some(3)), None);
        assert_eq!(unique_title(list, "game II Deluxe", Some(3)), None);
        let mut second = game.clone();
        second.id = 55;
        assert_eq!(unique_title(&[game, second], "Game II", Some(3)), None);
    }
}
