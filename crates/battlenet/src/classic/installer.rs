// SPDX-License-Identifier: GPL-3.0-or-later
//! Async HTTPS downloader and MPQ unpacker for classic Battle.net games.
//!
//! Fetches Blizzard's legacy downloader stub over HTTPS, parses its embedded
//! bencoded metadata (`PSER`) and cookie (`IKOC`) without ever executing the
//! stub, downloads only the pieces overlapping `Installer Tome.mpq` over HTTP(S)
//! with SHA-1 verification and bounded concurrency (zero P2P BitTorrent), then
//! unpacks the MPQ archive and injects the encrypted CD key and owner name.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha1::{Digest as _, Sha1};
use tokio::task::JoinSet;

use crate::classic::io_at::write_all_at;
use crate::classic::stub::{SHA1_LEN, StubMetadata, is_loopback_url, is_name};
use crate::classic::{self, CdKey, Classic, LOCALES, OWNER_FILE, PROGRAM, TOME, key, mpq};
use crate::error::{Error, Result};
use crate::installer::disk::{CLASSIC_SPACE_RESERVE, ensure_free_space};
use crate::installer::retry::{
    DEFAULT_MAX_ATTEMPTS, GetRequest, get_with_retry, sleep_cancelable, wait_next_or_cancel,
};
use crate::installer::{DEFAULT_MAX_CONCURRENCY, InstallPhase, InstallProgress};
use crate::product_config::find_case_insensitive;

/// Default Blizzard legacy downloader base URL.
pub const DEFAULT_LEGACY_BASE_URL: &str = "https://downloader.battle.net";

/// Legacy stub download path.
const LEGACY_STUB_PATH: &str = "/download/getLegacy";

/// Maximum accepted size for a legacy downloader stub (32 MiB; real stubs are < 3 MiB).
const PROGRAM_LIMIT: u64 = 32 << 20;

const PIECE_ATTEMPTS: u32 = 4;

/// Options for [`download_classic`].
#[derive(Debug, Clone)]
pub struct ClassicInstallOptions {
    /// Classic game to install (typically `classic::find("d2")`).
    pub classic: &'static Classic,
    /// When `true` and `classic` has an expansion (`d2lod`), download it as well.
    pub include_expansion: bool,
    /// One of [`LOCALES`] (e.g. `"enUS"`).
    pub locale: String,
    /// Target installation folder on disk.
    pub install_dir: PathBuf,
    /// Maximum concurrent piece downloads (clamped to `1..=32`).
    pub max_concurrency: usize,
    /// Optional override for [`DEFAULT_LEGACY_BASE_URL`] (for offline tests).
    pub legacy_base_url: Option<String>,
}

impl ClassicInstallOptions {
    /// Construct classic download options with default concurrency.
    pub fn new(
        classic: &'static Classic,
        include_expansion: bool,
        locale: impl Into<String>,
        install_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            classic,
            include_expansion,
            locale: locale.into(),
            install_dir: install_dir.into(),
            max_concurrency: DEFAULT_MAX_CONCURRENCY,
            legacy_base_url: None,
        }
    }

    fn concurrency(&self) -> usize {
        self.max_concurrency.clamp(1, 32)
    }
}

/// Summary returned by [`download_classic`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassicDownloadSummary {
    /// Classic products whose `Installer Tome.mpq` is staged and ready for [`set_up`].
    pub staged: Vec<&'static Classic>,
    /// Total bytes across all requested tome pieces.
    pub total_bytes: u64,
    /// Bytes newly downloaded over HTTP during this run.
    pub downloaded_bytes: u64,
}

/// Download `Installer Tome.mpq` for `options.classic` (and its expansion if
/// requested) into per-product staging subdirectories inside `options.install_dir`.
///
/// Resumes cleanly by verifying intact pieces already present on disk.
pub async fn download_classic<F>(
    client: &reqwest::Client,
    options: &ClassicInstallOptions,
    cancel: Option<&AtomicBool>,
    on_progress: F,
) -> Result<ClassicDownloadSummary>
where
    F: Fn(InstallProgress),
{
    if !LOCALES.contains(&options.locale.as_str()) {
        return Err(Error::format(
            "classic locale",
            format!("unsupported classic locale `{}`", options.locale),
        ));
    }
    let base_url = options
        .legacy_base_url
        .as_deref()
        .unwrap_or(DEFAULT_LEGACY_BASE_URL)
        .trim_end_matches('/');
    let allow_loopback = options
        .legacy_base_url
        .as_deref()
        .is_some_and(is_loopback_url);

    let wanted = select_products(options);
    on_progress(InstallProgress {
        phase: InstallPhase::Resolving,
        bytes_done: 0,
        bytes_total: 0,
        files_done: 0,
        files_total: wanted.len(),
    });

    let mut plan = Vec::with_capacity(wanted.len());
    for game in &wanted {
        check_cancel(cancel)?;
        let stub_url = format!(
            "{base_url}{LEGACY_STUB_PATH}?os=win&locale={}&product={}",
            options.locale, game.code
        );
        let program = fetch_bytes(client, &stub_url, None, PROGRAM_LIMIT, cancel).await?;
        let installer =
            Arc::new(StubMetadata::read(&program, allow_loopback).ok_or_else(|| {
                Error::format("classic installer", "invalid legacy downloader metadata")
            })?);
        drop(program);
        let staging = game.download_in(&options.install_dir);
        let missing =
            find_missing_pieces_async(Arc::clone(&installer), staging.clone(), cancel).await?;
        plan.push((*game, installer, staging, missing));
    }

    let total_bytes: u64 = plan
        .iter()
        .map(|(_, inst, _, _)| inst.tome_pieces_bytes())
        .sum();
    let total_pieces: usize = plan.iter().map(|(_, inst, _, _)| inst.pieces().len()).sum();
    let missing_bytes: u64 = plan
        .iter()
        .map(|(_, inst, _, miss)| inst.pieces_bytes(miss))
        .sum();
    let missing_pieces: usize = plan.iter().map(|(_, _, _, miss)| miss.len()).sum();
    ensure_free_space(&options.install_dir, missing_bytes, CLASSIC_SPACE_RESERVE)?;

    let mut state = DownloadCounters {
        bytes_done: total_bytes.saturating_sub(missing_bytes),
        bytes_total: total_bytes,
        pieces_done: total_pieces.saturating_sub(missing_pieces),
        pieces_total: total_pieces,
        downloaded_bytes: 0,
    };
    emit_download_progress(&on_progress, &state);

    let concurrency = options.concurrency();
    for (_, installer, staging, missing) in &plan {
        let mut sink = PieceSink {
            installer,
            counters: &mut state,
            on_progress: &on_progress,
        };
        download_tome(client, staging, missing, concurrency, cancel, &mut sink).await?;
    }

    on_progress(InstallProgress {
        phase: InstallPhase::Finalizing,
        bytes_done: state.bytes_done,
        bytes_total: state.bytes_total,
        files_done: state.pieces_done,
        files_total: state.pieces_total,
    });

    Ok(ClassicDownloadSummary {
        staged: wanted,
        total_bytes,
        downloaded_bytes: state.downloaded_bytes,
    })
}

/// Sanitize an arbitrary BattleTag or display name into a valid printable ASCII
/// owner name (1..=[`key::LONGEST`] bytes) for Diablo II's encrypted owner file.
pub fn sanitize_owner(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .bytes()
        .filter(|b| (b' '..=b'~').contains(b))
        .take(key::LONGEST)
        .map(char::from)
        .collect();
    if cleaned.is_empty() {
        "Player".to_owned()
    } else {
        cleaned
    }
}

/// Unpack a staged `Installer Tome.mpq` for `classic` into `root`, inject
/// `cd_key` and `owner`, and delete the staging directory on success.
///
/// Writes `Diablo II.exe` last so an interrupted setup never appears installed.
pub fn set_up(classic: &Classic, root: &Path, cd_key: &CdKey, owner: &str) -> Result<()> {
    let download = classic.download_in(root);
    let tome_path = download.join(TOME);
    let tome = mpq::Archive::open(&tome_path).map_err(|e| Error::io(&tome_path, e))?;
    let unpacked = download.join("unpacked");
    if unpacked.exists() {
        remove_flat_dir(&unpacked)?;
    }
    fs::create_dir_all(&unpacked).map_err(|e| Error::io(&unpacked, e))?;

    let names = tome.names().map_err(|e| Error::io(&tome_path, e))?;
    let mut files = extract_game_files(&tome, &names, &unpacked)?;

    let container = find_case_insensitive(&unpacked, Path::new(classic.container));
    if !container.exists() {
        let existing = find_case_insensitive(root, Path::new(classic.container));
        fs::copy(&existing, &container).map_err(|e| Error::io(&existing, e))?;
        files.push(classic.container.to_owned());
    }

    let is_complete = [classic.file, classic.container, PROGRAM]
        .iter()
        .all(|wanted| files.iter().any(|file| file.eq_ignore_ascii_case(wanted)));
    let encrypted_key = key::encrypted(cd_key.reveal())
        .ok_or_else(|| Error::format("classic CD key", "CD key could not be encrypted"))?;
    let encrypted_owner = key::encrypted(owner)
        .ok_or_else(|| Error::format("classic owner", "owner name must be 1..=63 ASCII bytes"))?;
    if !is_complete {
        return Err(Error::format(
            "classic archive",
            format!("incomplete Installer Tome.mpq for `{}`", classic.product),
        ));
    }

    inject_parts_and_secrets(
        &tome,
        &names,
        classic,
        &container,
        &encrypted_key,
        &encrypted_owner,
    )?;
    drop(tome);

    // Move `Diablo II.exe` last so the folder counts as installed only when complete.
    files.sort_by_key(|file| file.eq_ignore_ascii_case(PROGRAM));
    fs::create_dir_all(root).map_err(|e| Error::io(root, e))?;
    for file in &files {
        let src = unpacked.join(file);
        let dst = find_case_insensitive(root, Path::new(file));
        replace_file(&src, &dst)?;
    }
    if let Err(err) = remove_staging_dir(&download) {
        tracing::warn!(
            "could not delete classic staging folder {}: {err}",
            download.display()
        );
    }
    Ok(())
}

/// Read a single file from an MPQ archive.
pub fn file_in_archive(path: &Path, name: &str) -> std::io::Result<Vec<u8>> {
    mpq::file_in_archive(path, name)
}

fn select_products(options: &ClassicInstallOptions) -> Vec<&'static Classic> {
    let expansion = if options.include_expansion {
        classic::expansion_of(options.classic.product)
    } else {
        None
    };
    let skip_base = options.classic.needs.is_none()
        && expansion.is_some()
        && options.classic.version_in(&options.install_dir).is_some();
    let mut wanted = Vec::new();
    if !skip_base {
        wanted.push(options.classic);
    }
    if let Some(exp) = expansion {
        wanted.push(exp);
    }
    wanted
}

struct DownloadCounters {
    bytes_done: u64,
    bytes_total: u64,
    pieces_done: usize,
    pieces_total: usize,
    downloaded_bytes: u64,
}

fn emit_download_progress<F: Fn(InstallProgress)>(on_progress: &F, counters: &DownloadCounters) {
    on_progress(InstallProgress {
        phase: InstallPhase::Downloading,
        bytes_done: counters.bytes_done,
        bytes_total: counters.bytes_total,
        files_done: counters.pieces_done,
        files_total: counters.pieces_total,
    });
}

struct PieceSink<'a, F> {
    installer: &'a StubMetadata,
    counters: &'a mut DownloadCounters,
    on_progress: &'a F,
}

async fn download_tome<F: Fn(InstallProgress)>(
    client: &reqwest::Client,
    staging: &Path,
    missing: &[usize],
    concurrency: usize,
    cancel: Option<&AtomicBool>,
    sink: &mut PieceSink<'_, F>,
) -> Result<()> {
    let tome_path = staging.join(TOME);
    fs::create_dir_all(staging).map_err(|e| Error::io(staging, e))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&tome_path)
        .map_err(|e| Error::io(&tome_path, e))?;
    file.set_len(sink.installer.tome().size)
        .map_err(|e| Error::io(&tome_path, e))?;

    let task_cancel = Arc::new(AtomicBool::new(
        cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
    ));
    let mut active: JoinSet<Result<(usize, Vec<u8>)>> = JoinSet::new();
    for &piece in missing {
        if check_cancel(cancel).is_err() {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            return Err(Error::Cancelled);
        }
        while active.len() >= concurrency {
            drain_piece(&mut active, &file, &tome_path, cancel, &task_cancel, sink).await?;
        }
        let client = client.clone();
        let url = format!("{}/{piece}", sink.installer.server);
        let cookie = sink.installer.cookie.clone();
        let expected_hash = sink.installer.piece_hash(piece);
        let limit = sink.installer.piece;
        let flag = Arc::clone(&task_cancel);
        active.spawn(async move {
            let bytes = fetch_verified_piece(
                &client,
                &url,
                &cookie,
                expected_hash,
                limit,
                Some(flag.as_ref()),
            )
            .await?;
            Ok((piece, bytes))
        });
    }
    while !active.is_empty() {
        drain_piece(&mut active, &file, &tome_path, cancel, &task_cancel, sink).await?;
    }
    file.sync_data().map_err(|e| Error::io(&tome_path, e))
}

async fn drain_piece<F: Fn(InstallProgress)>(
    active: &mut JoinSet<Result<(usize, Vec<u8>)>>,
    file: &File,
    tome_path: &Path,
    cancel: Option<&AtomicBool>,
    task_cancel: &AtomicBool,
    sink: &mut PieceSink<'_, F>,
) -> Result<()> {
    let Some(joined) = wait_next_or_cancel(active, cancel, task_cancel).await? else {
        return Ok(());
    };
    match joined {
        Ok(Ok((piece, content))) => {
            if let Some(part) = sink.installer.part(piece) {
                let slice = content
                    .get(part.in_piece..part.in_piece.saturating_add(part.size))
                    .ok_or_else(|| Error::format("classic piece", "piece slice out of bounds"))?;
                write_all_at(file, slice, part.in_file).map_err(|e| Error::io(tome_path, e))?;
            }
            let size = content.len() as u64;
            sink.counters.bytes_done = sink.counters.bytes_done.saturating_add(size);
            sink.counters.downloaded_bytes = sink.counters.downloaded_bytes.saturating_add(size);
            sink.counters.pieces_done = sink.counters.pieces_done.saturating_add(1);
            emit_download_progress(sink.on_progress, sink.counters);
            Ok(())
        }
        Ok(Err(err)) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(err)
        }
        Err(join_err) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(Error::format(
                "classic piece worker",
                format!("download task failed: {join_err}"),
            ))
        }
    }
}

async fn fetch_verified_piece(
    client: &reqwest::Client,
    url: &str,
    cookie: &str,
    expected_hash: [u8; SHA1_LEN],
    limit: u64,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    let mut attempt = 1u32;
    loop {
        check_cancel(cancel)?;
        let bytes = fetch_bytes(client, url, Some(cookie), limit, cancel).await?;
        let actual = Sha1::digest(&bytes);
        if actual.as_slice() == expected_hash {
            return Ok(bytes);
        }
        let err = Error::Integrity {
            what: "classic installer piece".to_owned(),
            expected: hex::encode(expected_hash),
            actual: hex::encode(actual),
        };
        if attempt >= PIECE_ATTEMPTS {
            return Err(err);
        }
        sleep_cancelable(Duration::from_millis(400u64 << attempt), cancel).await?;
        attempt += 1;
    }
}

async fn fetch_bytes(
    client: &reqwest::Client,
    url: &str,
    cookie: Option<&str>,
    limit: u64,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    let req = GetRequest {
        url,
        context: "classic downloader",
        range: None,
        cookie,
        expected_status: None,
        limit,
        max_attempts: DEFAULT_MAX_ATTEMPTS,
    };
    get_with_retry(client, &req, cancel).await
}

async fn find_missing_pieces_async(
    installer: Arc<StubMetadata>,
    staging: PathBuf,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<usize>> {
    let task_cancel = Arc::new(AtomicBool::new(
        cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
    ));
    let task_cancel_bg = Arc::clone(&task_cancel);
    let mut handle = tokio::task::spawn_blocking(move || {
        find_missing_pieces(&installer, &staging, Some(&task_cancel_bg))
    });
    let Some(flag) = cancel else {
        return handle
            .await
            .map_err(|e| Error::format("classic scanner", format!("scan task failed: {e}")))?;
    };
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    loop {
        tokio::select! {
            res = &mut handle => {
                return res
                    .map_err(|e| Error::format("classic scanner", format!("scan task failed: {e}")))?;
            }
            _ = tick.tick() => {
                if flag.load(Ordering::Relaxed) {
                    task_cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

fn find_missing_pieces(
    installer: &StubMetadata,
    staging: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<usize>> {
    let mut missing = Vec::new();
    let existing = File::open(staging.join(TOME)).ok();
    for piece in installer.pieces() {
        check_cancel(cancel)?;
        let intact = existing
            .as_ref()
            .is_some_and(|file| installer.is_piece_intact(file, piece));
        if !intact {
            missing.push(piece);
        }
    }
    Ok(missing)
}

fn extract_game_files(
    tome: &mpq::Archive,
    names: &[String],
    unpacked: &Path,
) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for name in names {
        let Some(plain) = strip_folder("Common", name).or_else(|| strip_folder("PC", name)) else {
            continue;
        };
        let path = unpacked.join(&plain);
        let mut file = File::create(&path).map_err(|e| Error::io(&path, e))?;
        tome.copy(name, &mut file)
            .map_err(|e| Error::io(&path, e))?;
        file.sync_data().map_err(|e| Error::io(&path, e))?;
        files.push(plain);
    }
    Ok(files)
}

fn inject_parts_and_secrets(
    tome: &mpq::Archive,
    names: &[String],
    classic: &Classic,
    container: &Path,
    encrypted_key: &[u8; 72],
    encrypted_owner: &[u8; 72],
) -> Result<()> {
    let mut parts = Vec::new();
    for name in names {
        if let Some(plain) = strip_folder(classic.parts, name) {
            let mut content = Vec::new();
            tome.copy(name, &mut content)
                .map_err(|e| Error::io(container, e))?;
            parts.push((plain, content));
        }
    }
    let part_entries = parts
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
    let secrets = [
        (classic.key_file, encrypted_key.as_slice()),
        (OWNER_FILE, encrypted_owner.as_slice()),
    ];
    mpq::Archive::open_to_add(container)
        .and_then(|mut archive| archive.add(part_entries.chain(secrets)))
        .map_err(|e| Error::io(container, e))
}

fn strip_folder(folder: &str, name: &str) -> Option<String> {
    let rest = name.strip_prefix(folder)?.strip_prefix('\\')?;
    is_name(rest).then(|| rest.to_owned())
}

fn replace_file(src: &Path, dst: &Path) -> Result<()> {
    if let Err(err) = fs::rename(src, dst) {
        if dst.exists() {
            fs::remove_file(dst).map_err(|e| Error::io(dst, e))?;
            fs::rename(src, dst).map_err(|e| Error::io(dst, e))?;
        } else {
            return Err(Error::io(dst, err));
        }
    }
    Ok(())
}

/// Remove a flat staging directory without using recursive `remove_dir_all`.
fn remove_flat_dir(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| Error::io(dir, e))? {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
    }
    fs::remove_dir(dir).map_err(|e| Error::io(dir, e))
}

/// Remove the classic staging folder (`unpacked/` child + top-level files).
fn remove_staging_dir(dir: &Path) -> Result<()> {
    let unpacked = dir.join("unpacked");
    if unpacked.is_dir() {
        remove_flat_dir(&unpacked)?;
    }
    remove_flat_dir(dir)
}

fn check_cancel(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(any(test, feature = "fixtures"))]
pub use crate::classic::stub::build_test_stub;

#[cfg(test)]
#[path = "installer_tests.rs"]
mod tests;
