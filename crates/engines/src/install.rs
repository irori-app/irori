//! Managed installs: download a release (resumable, verified via inline
//! SHA-256 digests or published checksum files), stage it into a unique
//! partial folder, atomically swap it into `<data>/engines/<id>/<version>`
//! under an exclusive `fs4` file lock with automatic rollback on failure,
//! migrate legacy portable user data into `<data>/engines/home/<id>/`, and
//! record it. Removing a version deletes only its own folder.
//!
//! Installing never changes which version games use: the first managed
//! version becomes the engine's default, later ones only when the caller
//! asks (the Update button does).

mod maintenance;
pub use maintenance::{
    adopt_external_portable, detach_external_portable, install_external_portable,
    prune_old_versions, rollback, rollback_candidate, set_channel_override,
    set_track_only_override,
};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use fs4::FileExt;
use irori_core::util;
use irori_depot::{Algorithm, Digest, FileEntry, Finished, Job, Options};
use irori_settings_schema::{AppSettings, OpContext};

use crate::discovery::locate_program;
use crate::host::Os;
use crate::manifest::EngineManifest;
use crate::releases::{Release, ReleaseFile};
use crate::state::{self, ManagedInstall};

/// Exclusive per-engine filesystem lock (`<data>/engines/<id>/.install.lock`)
/// serializing installs, upgrades, and removals of the same engine.
pub(crate) struct InstallLock {
    file: Option<std::fs::File>,
}

impl InstallLock {
    pub(crate) async fn acquire(root: PathBuf) -> Result<Self> {
        let file = irori_core::task::spawn_blocking(move || -> Result<std::fs::File> {
            std::fs::create_dir_all(&root)
                .with_context(|| format!("creating {}", root.display()))?;
            let lock_path = root.join(".install.lock");
            let file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&lock_path)
                .with_context(|| format!("opening {}", lock_path.display()))?;
            FileExt::lock(&file).with_context(|| format!("locking {}", lock_path.display()))?;
            Ok(file)
        })
        .await
        .context("waiting for engine install lock stopped")??;
        Ok(Self { file: Some(file) })
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        if let Some(file) = self.file.take()
            && let Err(e) = FileExt::unlock(&file)
        {
            tracing::warn!("unlocking engine install lock: {e}");
        }
    }
}

/// Download `release` of `manifest` into the cache, resuming a partial
/// download. Returns the downloaded file.
pub async fn download(
    manifest: &EngineManifest,
    release: &Release,
    ctx: &OpContext,
) -> Result<Option<PathBuf>> {
    let main = ReleaseFile {
        url: release.url.clone(),
        file_name: release.file_name.clone(),
        size: release.size,
        sha256: release.sha256.clone(),
    };
    download_file(manifest, release, &main, ctx).await
}

/// Download one file of `release` (the main one or an extra).
pub(crate) async fn download_file(
    manifest: &EngineManifest,
    release: &Release,
    file: &ReleaseFile,
    ctx: &OpContext,
) -> Result<Option<PathBuf>> {
    let folder = crate::dirs::cache().join("downloads").join(&manifest.id);
    let name = format!("{}-{}", sanitize(&release.version), file.file_name);
    let expected = resolve_expected_sha256(file, release.checksum_url.as_deref()).await?;
    let size = match file.size {
        Some(size) => size,
        None => content_length(&file.url).await?,
    };
    let entry = FileEntry::whole(
        name.clone(),
        size,
        expected.map(|v| Digest::new(Algorithm::Sha256, v)),
        vec![file.url.clone()],
    );
    let progress_sink = ctx.progress.clone();
    let progress = Arc::new(move |p: irori_depot::Progress| {
        progress_sink(irori_core::InstallProgress {
            percent: (p.bytes_total > 0).then_some(p.percent),
            bytes_done: Some(p.bytes_done),
            bytes_total: (p.bytes_total > 0).then_some(p.bytes_total),
            eta_secs: p.eta_secs,
            download_speed: Some(p.download_speed),
            ..Default::default()
        })
    });
    let finished = irori_depot::download(
        &irori_core_io::http::download_client(),
        Job {
            root: &folder,
            files: &[entry],
            remove: &[],
        },
        &Options::default(),
        progress,
        &ctx.cancel,
    )
    .await
    .with_context(|| format!("Could not download {} {}", manifest.name, release.version))?;
    Ok(match finished {
        Finished::Done => Some(folder.join(name)),
        Finished::Cancelled => None,
    })
}

/// Resolve the expected SHA-256 digest for `file`: inline `file.sha256` takes
/// priority over `checksum_url`.
async fn resolve_expected_sha256(
    file: &ReleaseFile,
    checksum_url: Option<&str>,
) -> Result<Option<Vec<u8>>> {
    if let Some(inline) = file.sha256.as_deref() {
        return Ok(Some(decode_sha256_hex(inline)?));
    }
    match checksum_url {
        Some(url) => Ok(Some(expected_sha256(url, &file.file_name).await?)),
        None => Ok(None),
    }
}

/// Decode a 64-character hex SHA-256 string (with an optional `sha256:`
/// prefix) into its 32-byte digest.
pub(crate) fn decode_sha256_hex(raw: &str) -> Result<Vec<u8>> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed);
    if stripped.len() != 64 || !stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid SHA-256 digest: expected 64 hex characters");
    }
    hex::decode(stripped).context("bad checksum")
}

/// The size of the file at `url`, which resumable downloads need up front.
pub(crate) async fn content_length(url: &str) -> Result<u64> {
    let response = irori_core_io::http::client()
        .head(url)
        .send()
        .await
        .map_err(|e| e.without_url())
        .and_then(|r| r.error_for_status().map_err(|e| e.without_url()))
        .context("Could not reach the download server")?;
    // `Response::content_length` describes the (empty) body of a HEAD
    // answer, not the header.
    response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .context("The download server did not say how big the file is")
}

/// The SHA-256 of `file_name` from a published checksum file.
async fn expected_sha256(url: &str, file_name: &str) -> Result<Vec<u8>> {
    let text = irori_core_io::http::client()
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url())
        .and_then(|r| r.error_for_status().map_err(|e| e.without_url()))
        .context("Could not fetch the checksums of the download")?
        .text()
        .await?;
    let digest = parse_sha256sums(&text, file_name)
        .context("The project's checksum file does not list this download")?;
    hex::decode(digest).context("bad checksum")
}

/// The digest for `file_name` in a `sha256sum` listing or a bare `.sha256`
/// file containing a single 64-character hex digest with no filename.
pub fn parse_sha256sums(text: &str, file_name: &str) -> Option<String> {
    if let Some(matched) = text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let digest = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (is_sha256_hex(digest) && name.rsplit(['/', '\\']).next() == Some(file_name))
            .then(|| digest.to_ascii_lowercase())
    }) {
        return Some(matched);
    }
    // Single-file `.sha256` payloads often contain only the 64-hex hash.
    let mut non_empty = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let only = non_empty.next()?;
    if non_empty.next().is_some() {
        return None;
    }
    let mut parts = only.split_whitespace();
    let digest = parts.next()?;
    (parts.next().is_none() && is_sha256_hex(digest)).then(|| digest.to_ascii_lowercase())
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Swap `staging` into `dir` using `backup` (`.<version>.old`) so any failure
/// rolls `backup` back to `dir`. Returns whether a backup was created (the
/// caller removes `backup` once post-swap finalization succeeds).
async fn swap_in(staging: &Path, dir: &Path, backup: &Path) -> Result<bool> {
    if tokio::fs::metadata(backup).await.is_ok() {
        irori_core_io::fs_guard::remove_dir_all_async(backup)
            .await
            .with_context(|| format!("cleaning stale backup {}", backup.display()))?;
    }
    let had_existing = tokio::fs::metadata(dir).await.is_ok();
    if had_existing {
        tokio::fs::rename(dir, backup)
            .await
            .with_context(|| format!("backing up {}", dir.display()))?;
    }
    if let Err(err) = tokio::fs::rename(staging, dir).await {
        if had_existing && let Err(rb) = tokio::fs::rename(backup, dir).await {
            tracing::warn!(
                "failed to roll back {} from {}: {rb}",
                dir.display(),
                backup.display()
            );
        }
        return Err(err).with_context(|| format!("saving {}", dir.display()));
    }
    Ok(had_existing)
}

async fn rollback_swap(dir: &Path, backup: &Path, had_existing: bool) {
    if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(dir).await {
        tracing::warn!("cleaning failed install {}: {e}", dir.display());
    }
    if had_existing && let Err(e) = tokio::fs::rename(backup, dir).await {
        tracing::warn!(
            "rolling back {} from {}: {e}",
            dir.display(),
            backup.display()
        );
    }
}

/// Download, unpack and record `release`. Returns `None` when cancelled.
/// The download stays in the cache until the install succeeds, so a retry
/// resumes it.
pub async fn install(
    manifest: &EngineManifest,
    release: &Release,
    ctx: &OpContext,
) -> Result<Option<ManagedInstall>> {
    (ctx.step)("Downloading");
    let Some(file) = download(manifest, release, ctx).await? else {
        return Ok(None);
    };
    let mut extras = Vec::with_capacity(release.extras.len());
    for extra in &release.extras {
        let Some(path) = download_file(manifest, release, extra, ctx).await? else {
            return Ok(None);
        };
        extras.push((path, extra.file_name.clone()));
    }
    (ctx.step)("Unpacking");
    let root = crate::dirs::engine(&manifest.id);
    let _lock = InstallLock::acquire(root.clone()).await?;
    let ver_slug = sanitize(&release.version);
    let dir = root.join(&ver_slug);
    let staging = root.join(format!(".{ver_slug}.partial.{}", uuid::Uuid::new_v4()));
    let backup = root.join(format!(".{ver_slug}.old"));

    let kind = crate::archive::classify(&release.file_name);
    let unpacked = if kind == crate::archive::Kind::Dmg {
        let scratch = crate::dirs::cache().join("mount").join(&manifest.id);
        crate::archive::unpack_dmg(&file, &staging, &scratch).await
    } else {
        let (file, name, staging, cancel) = (
            file.clone(),
            release.file_name.clone(),
            staging.clone(),
            ctx.cancel.clone(),
        );
        irori_core::task::spawn_blocking(move || {
            crate::archive::unpack(&file, &name, &staging, &cancel)
        })
        .await
        .context("unpacking stopped")?
    };
    let unpacked = match unpacked {
        Ok(()) if !extras.is_empty() => {
            // Runtime files unpack beside the program.
            let (extras, staging, cancel) = (extras.clone(), staging.clone(), ctx.cancel.clone());
            irori_core::task::spawn_blocking(move || {
                extras.iter().try_for_each(|(extra, name)| {
                    crate::archive::unpack(extra, name, &staging, &cancel)
                })
            })
            .await
            .context("unpacking stopped")?
        }
        other => other,
    };
    if let Err(e) = unpacked {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        if ctx.cancel.is_cancelled() {
            return Ok(None);
        }
        return Err(e.context(format!(
            "Could not unpack {} {}",
            manifest.name, release.version
        )));
    }
    let names = manifest.binaries.get(Os::current()).clone();
    let Some(program) = locate_program(&staging, &names) else {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        bail!(
            "The {} download does not contain the program Irori expected ({}). The project may have changed how it packages releases.",
            manifest.name,
            names.join(", ")
        );
    };
    let relative = program
        .strip_prefix(&staging)
        .unwrap_or(&program)
        .to_path_buf();

    let had_existing = match swap_in(&staging, &dir, &backup).await {
        Ok(had) => had,
        Err(e) => {
            let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
            return Err(e);
        }
    };

    let program = dir.join(relative);
    if program
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("app"))
    {
        let _ = crate::archive::make_executable(&program);
    }

    // Migrate any legacy portable user data and sync preserved root files from
    // previous versions (including the backup of an overwritten version) into
    // `<data>/engines/home/<id>/`.
    if let Some(layout) = crate::portable::active_layout(manifest, Os::current()).cloned() {
        let engine_home = crate::dirs::home(&manifest.id);
        let prev_dirs = collect_previous_version_dirs(&root, &dir, had_existing.then_some(&backup));
        let manifest_clone = manifest.clone();
        if let Err(e) = irori_core::task::spawn_blocking(move || {
            for prev in &prev_dirs {
                if let Err(e) = crate::portable::sync_preserved_files_back(
                    &manifest_clone,
                    prev,
                    &engine_home,
                    Os::current(),
                ) {
                    tracing::debug!("syncing preserved files from {}: {e:#}", prev.display());
                }
            }
            crate::portable::migrate_legacy_portable(&layout, &prev_dirs, &engine_home)
        })
        .await
        .context("migrating portable data stopped")
        .and_then(|r| r)
        {
            tracing::warn!("migrating portable data for {}: {e:#}", manifest.id);
        }
    }

    let size = {
        let dir = dir.clone();
        irori_core::task::spawn_blocking(move || irori_runtime::download::dir_size(&dir))
            .await
            .unwrap_or(0)
    };
    let installed = ManagedInstall {
        version: release.version.clone(),
        dir: dir.clone(),
        program,
        size,
        installed_at: util::now_rfc3339(),
        url: release.url.clone(),
    };
    let (id, record) = (manifest.id.clone(), installed.clone());
    let saved = irori_core::task::spawn_blocking(move || {
        state::update(|s| {
            let list = s.managed.entry(id.clone()).or_default();
            list.retain(|m| m.version != record.version);
            list.push(record.clone());
            s.preferred
                .entry(id)
                .or_insert_with(|| format!("managed:{}", record.version));
        })
    })
    .await
    .context("saving the install")
    .and_then(|r| r);

    if let Err(e) = saved {
        rollback_swap(&dir, &backup, had_existing).await;
        return Err(e);
    }
    if had_existing && let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(&backup).await {
        tracing::warn!("removing backup {}: {e}", backup.display());
    }
    let _ = tokio::fs::remove_file(&file).await;
    for (extra, _) in &extras {
        let _ = tokio::fs::remove_file(extra).await;
    }
    Ok(Some(installed))
}

fn collect_previous_version_dirs(
    root: &Path,
    current_dir: &Path,
    backup: Option<&PathBuf>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path == current_dir || !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            dirs.push(path);
        }
    }
    if let Some(b) = backup
        && b.is_dir()
    {
        dirs.push(b.clone());
    }
    dirs
}

/// Delete a managed version and forget it. A default pointing at it falls
/// back to the newest remaining version.
pub async fn remove(engine: &str, version: &str, app: &AppSettings) -> Result<()> {
    let root = crate::dirs::engine(engine);
    let _lock = InstallLock::acquire(root.clone()).await?;
    let state = state::load();
    let Some(m) = state
        .managed_versions(engine)
        .iter()
        .find(|m| m.version == version)
        .cloned()
    else {
        return Ok(());
    };
    if !m.dir.starts_with(&root) {
        bail!("{} is not an engine folder Irori manages", m.dir.display());
    }
    if m.dir.exists() {
        irori_core_io::fs_guard::ensure_deletable(&m.dir, app)?;
        irori_core_io::fs_guard::remove_dir_all_async(&m.dir)
            .await
            .with_context(|| format!("Could not delete {}", m.dir.display()))?;
    }
    let (engine, version) = (engine.to_string(), version.to_string());
    irori_core::task::spawn_blocking(move || {
        state::update(|s| {
            let list = s.managed.entry(engine.clone()).or_default();
            list.retain(|m| m.version != version);
            let newest = list
                .iter()
                .max_by(|a, b| crate::releases::compare_versions(&a.version, &b.version))
                .map(|m| format!("managed:{}", m.version));
            if s.preferred.get(&engine) == Some(&format!("managed:{version}")) {
                match newest {
                    Some(n) => {
                        s.preferred.insert(engine, n);
                    }
                    None => {
                        s.preferred.remove(&engine);
                    }
                }
            }
        })
    })
    .await
    .context("saving the removal")??;
    Ok(())
}

/// Make `installation` (an [`Installation::id`](crate::Installation::id))
/// the default of `engine`.
pub fn set_preferred(engine: &str, installation: &str) -> Result<()> {
    state::update(|s| {
        s.preferred
            .insert(engine.to_string(), installation.to_string());
    })
}

/// Use the program at `path` for `engine` (or stop, with `None`).
pub fn set_custom(engine: &str, path: Option<&Path>) -> Result<()> {
    state::update(|s| match path {
        Some(p) => {
            s.custom.insert(engine.to_string(), p.to_path_buf());
        }
        None => {
            s.custom.remove(engine);
            if s.preferred.get(engine).map(String::as_str) == Some("custom") {
                s.preferred.remove(engine);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sha256sums_and_bare_sha256_files() {
        let text = "aa  other.zip\n".to_string() + &"b".repeat(64) + " *DuckStation-x64.AppImage\n";
        assert_eq!(
            parse_sha256sums(&text, "DuckStation-x64.AppImage").unwrap(),
            "b".repeat(64)
        );
        assert!(parse_sha256sums(&text, "missing").is_none());

        // Bare 64-hex `.sha256` file without a filename on the line.
        let bare = format!("  {}  \r\n", "A".repeat(64));
        assert_eq!(
            parse_sha256sums(&bare, "anything.tar.xz").unwrap(),
            "a".repeat(64)
        );

        // Named single-line file for a different filename must still not match.
        let other = format!("{}  other.tar.xz\n", "c".repeat(64));
        assert!(parse_sha256sums(&other, "wanted.tar.xz").is_none());

        // Non-hex 64-char strings are rejected.
        let invalid = format!("{}  file.zip\n", "z".repeat(64));
        assert!(parse_sha256sums(&invalid, "file.zip").is_none());
    }

    #[test]
    fn sanitizes_versions_for_folders() {
        assert_eq!(sanitize("1.21.0"), "1.21.0");
        assert_eq!(sanitize("../x y"), ".._x_y");
    }

    #[tokio::test]
    async fn atomic_swap_rolls_back_when_rename_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("1.0");
        let backup = tmp.path().join(".1.0.old");
        let missing_staging = tmp.path().join(".1.0.partial.missing");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("emu"), b"original-v1").unwrap();

        let err = swap_in(&missing_staging, &dir, &backup).await.unwrap_err();
        assert!(err.to_string().contains("saving"));
        // Original directory must be restored intact and backup gone.
        assert_eq!(std::fs::read(dir.join("emu")).unwrap(), b"original-v1");
        assert!(!backup.exists());
    }

    #[tokio::test]
    async fn installs_a_release_from_a_server_and_removes_it() {
        let root = crate::test_root("install");
        let zip = {
            use std::io::Write as _;
            let mut out = std::io::Cursor::new(Vec::new());
            let mut z = zip::ZipWriter::new(&mut out);
            let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            for name in ["emu/emu", "emu/emu.exe"] {
                z.start_file(name, o).unwrap();
                z.write_all(b"bin").unwrap();
            }
            z.finish().unwrap();
            out.into_inner()
        };
        let server = irori_depot::test_server::TestServer::start(move |req| {
            irori_depot::test_server::serve_bytes(req, &zip, true)
        });
        let manifest = EngineManifest::parse(
            &serde_json::json!({
                "id": "emu", "name": "Emu", "license": "MIT", "systems": ["nes"], "sources": [],
                "binaries": {"linux": ["emu"], "macos": ["emu"], "windows": ["emu.exe"]}
            })
            .to_string(),
        )
        .unwrap();
        let release = Release {
            version: "1.0".into(),
            date: None,
            url: server.url("/emu.zip"),
            file_name: "emu.zip".into(),
            size: None,
            sha256: None,
            checksum_url: None,
            extras: Vec::new(),
        };
        let installed = install(&manifest, &release, &OpContext::detached())
            .await
            .unwrap()
            .unwrap();
        assert!(
            installed
                .program
                .ends_with(if cfg!(windows) { "emu.exe" } else { "emu" })
        );
        assert!(installed.program.exists());
        let s = state::load();
        assert_eq!(s.preferred["emu"], "managed:1.0");

        let app = AppSettings {
            default_install_path: root.join("games").display().to_string(),
            ..Default::default()
        };
        remove("emu", "1.0", &app).await.unwrap();
        assert!(!installed.dir.exists());
        let s = state::load();
        assert!(s.managed_versions("emu").is_empty());
        assert!(!s.preferred.contains_key("emu"));
    }

    #[tokio::test]
    async fn inline_sha256_takes_priority_over_checksum_url_and_verifies_extras() {
        let _root = crate::test_root("install-sha256");
        let payload = b"binary-tool-payload";
        let main_sha = "230457801a33ebdb77ba08d62cc2d2b7034c4626290e0b22cb246bb86ebca772";
        let extra_payload = b"extra-lib";
        let extra_sha = "6ee92dd1254fc533630c772209a7d4645abf8daa4af3874450d4e48e40daf584";
        let server = irori_depot::test_server::TestServer::start(move |req| {
            if req.path.contains("SHA256SUMS") {
                // Must never be reached when inline sha256 is set.
                irori_depot::test_server::Resp::status(500)
            } else if req.path.starts_with("/extra.bin") {
                irori_depot::test_server::serve_bytes(req, extra_payload, true)
            } else {
                irori_depot::test_server::serve_bytes(req, payload, true)
            }
        });
        let manifest = EngineManifest::parse(
            &serde_json::json!({
                "id": "sha-emu", "name": "ShaEmu", "license": "MIT", "systems": ["nes"], "sources": [],
                "binaries": {"linux": ["sha-emu"], "macos": ["sha-emu"], "windows": ["sha-emu"]}
            })
            .to_string(),
        )
        .unwrap();
        let release = Release {
            version: "1.0".into(),
            date: None,
            url: server.url("/sha-emu"),
            file_name: "sha-emu".into(),
            size: Some(payload.len() as u64),
            sha256: Some(format!("sha256:{main_sha}")),
            checksum_url: Some(server.url("/SHA256SUMS")),
            extras: vec![ReleaseFile {
                url: server.url("/extra.bin"),
                file_name: "extra.bin".into(),
                size: Some(extra_payload.len() as u64),
                sha256: Some(extra_sha.into()),
            }],
        };
        let installed = install(&manifest, &release, &OpContext::detached())
            .await
            .unwrap()
            .unwrap();
        assert!(installed.program.exists());
        assert_eq!(
            std::fs::read(installed.dir.join("extra.bin")).unwrap(),
            extra_payload
        );
        assert!(decode_sha256_hex("not-hex").is_err());
        assert!(decode_sha256_hex(&"0".repeat(63)).is_err());
    }

    #[tokio::test]
    async fn installs_extra_files_beside_the_program() {
        let _root = crate::test_root("install-extras");
        let libs = {
            use std::io::Write as _;
            let mut out = std::io::Cursor::new(Vec::new());
            let mut z = zip::ZipWriter::new(&mut out);
            z.start_file(
                "libs/libkernel.prx",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(b"prx").unwrap();
            z.finish().unwrap();
            out.into_inner()
        };
        let server = irori_depot::test_server::TestServer::start(move |req| {
            if req.path.starts_with("/libs.zip") {
                irori_depot::test_server::serve_bytes(req, &libs, true)
            } else {
                irori_depot::test_server::serve_bytes(req, b"tool", true)
            }
        });
        let manifest = EngineManifest::parse(
            &serde_json::json!({
                "id": "tool", "name": "Tool", "license": "MIT", "systems": ["ps5"], "sources": [],
                "binaries": {"linux": ["tool-v*"], "macos": ["tool-v*"], "windows": ["tool-v*"]}
            })
            .to_string(),
        )
        .unwrap();
        let release = Release {
            version: "0.1".into(),
            date: None,
            url: server.url("/tool-v0.1"),
            file_name: "tool-v0.1".into(),
            size: None,
            sha256: None,
            checksum_url: None,
            extras: vec![ReleaseFile {
                url: server.url("/libs.zip"),
                file_name: "libs.zip".into(),
                size: None,
                sha256: None,
            }],
        };
        let installed = install(&manifest, &release, &OpContext::detached())
            .await
            .unwrap()
            .unwrap();
        assert!(installed.program.ends_with("tool-v0.1"));
        assert_eq!(
            std::fs::read(installed.dir.join("libs/libkernel.prx")).unwrap(),
            b"prx"
        );
    }
}
