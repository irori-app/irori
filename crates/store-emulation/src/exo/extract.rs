//! Safe extraction and removal for locally stored eXo `.zip` game archives.
//!
//! Operates strictly on local archives already present in the user's eXo
//! collection folder. Every archive entry is validated with
//! [`irori_depot::archive`] (which enforces [`irori_core_io::archive_guard`]) and
//! every destructive cleanup goes through
//! [`irori_core_io::store_helpers::remove_dir_protected`].

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::{InstallProgress, Outcome};
use irori_core_io::store_helpers;
use irori_depot::archive::{
    self, ArchiveFormat, ExtractLimits, ExtractOptions, ExtractOutcome, SymlinkPolicy,
};
use irori_settings_schema::{AppSettings, OpContext};

use super::ExoEntryMeta;

/// Maximum ZIP entries accepted for a single game archive.
const MAX_ZIP_ENTRIES: usize = 100_000;

/// Read the uncompressed byte size of a local eXo `.zip` archive from its
/// central directory (no extraction performed).
pub fn archive_uncompressed_size(zip_path: &Path) -> Result<u64> {
    archive::zip_uncompressed_size(zip_path, Some(MAX_ZIP_ENTRIES))
}

/// Extract `exo.archive_path` into `exo.game_dir` via an atomic sibling staging
/// folder, validating every path with [`irori_core_io::archive_guard`] and
/// honouring [`OpContext::cancel`].
pub fn extract_local_archive(exo: &ExoEntryMeta, ctx: &OpContext) -> Result<Outcome> {
    let zip_path = exo
        .archive_path
        .as_ref()
        .context("This eXo game has no local archive to extract")?;
    if !zip_path.is_file() {
        bail!("Local eXo archive {} was not found", zip_path.display());
    }
    let parent = exo
        .game_dir
        .parent()
        .context("eXo game directory has no parent folder")?;
    std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;

    (ctx.step)("Extracting local eXo archive");
    // Detect whether every file inside the zip is wrapped under `<shortcode>/`
    // (standard eXoDOS / eXoWin3x archive layout) so we do not double-nest it.
    let strip_prefix =
        archive::zip_uniform_prefix_ci(zip_path, &exo.shortcode, Some(MAX_ZIP_ENTRIES))?;

    let safe_code = irori_core::paths::sanitize(&exo.shortcode);
    let staging = parent.join(format!(".irori-exo-extract-{safe_code}"));
    if staging.exists() {
        irori_core_io::fs_guard::remove_dir_all(&staging)
            .with_context(|| format!("cleaning previous staging {}", staging.display()))?;
    }
    std::fs::create_dir_all(&staging)
        .with_context(|| format!("creating staging {}", staging.display()))?;

    let mut on_progress = |done: u64, total: u64| {
        let percent = if total > 0 {
            Some(((done as f64 / total as f64) * 100.0).min(100.0) as f32)
        } else {
            Some(100.0)
        };
        (ctx.progress)(InstallProgress {
            percent,
            bytes_done: Some(done),
            bytes_total: Some(total),
            ..Default::default()
        });
    };
    let result = archive::extract(
        zip_path,
        Some(ArchiveFormat::Zip),
        &staging,
        ExtractOptions {
            strip_prefix: strip_prefix.as_deref(),
            strip_prefix_case_insensitive: true,
            normalize_backslashes: true,
            symlinks: SymlinkPolicy::Reject,
            normalize_unix_modes: false,
            zip_progress_uncompressed: true,
            limits: ExtractLimits {
                max_entries: Some(MAX_ZIP_ENTRIES),
                ..Default::default()
            },
            progress: Some(&mut on_progress),
            ..Default::default()
        },
        &ctx.cancel,
    )
    .map(|outcome| match outcome {
        ExtractOutcome::Done => Outcome::Done,
        ExtractOutcome::Cancelled => Outcome::Abort,
    });

    match result {
        Ok(Outcome::Done) => {
            if exo.game_dir.exists() {
                if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&staging) {
                    tracing::warn!("cleaning staging {}: {e}", staging.display());
                }
                return Ok(Outcome::Done);
            }
            if let Err(e) = std::fs::rename(&staging, &exo.game_dir) {
                let _ = irori_core_io::fs_guard::remove_dir_all(&staging);
                return Err(e).with_context(|| {
                    format!("moving extracted game to {}", exo.game_dir.display())
                });
            }
            Ok(Outcome::Done)
        }
        Ok(other) => {
            if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&staging) {
                tracing::warn!("cleaning cancelled staging {}: {e}", staging.display());
            }
            Ok(other)
        }
        Err(e) => {
            if let Err(rm_err) = irori_core_io::fs_guard::remove_dir_all(&staging) {
                tracing::warn!("cleaning failed staging {}: {rm_err}", staging.display());
            }
            Err(e)
        }
    }
}

/// Delete ONLY the extracted game directory `exo.game_dir`, preserving the local
/// `.zip` archive and `!dos`/`!win3x`/`!ScummVM` config folder.
pub fn remove_extracted_game(exo: &ExoEntryMeta, app: &AppSettings) -> Result<()> {
    if exo.archive_path.is_none() {
        bail!("Refusing to delete an eXo game that has no local archive backup");
    }
    if !exo.game_dir.exists() {
        return Ok(());
    }
    let root_canon = std::fs::canonicalize(&exo.exo_root)
        .with_context(|| format!("resolving {}", exo.exo_root.display()))?;
    let game_canon = std::fs::canonicalize(&exo.game_dir)
        .with_context(|| format!("resolving {}", exo.game_dir.display()))?;
    if !game_canon.starts_with(&root_canon) || game_canon == root_canon {
        bail!(
            "Refusing to delete {} outside eXo collection root",
            exo.game_dir.display()
        );
    }
    store_helpers::remove_dir_protected(&game_canon, app)
}
