//! Guided per-game executable hex patching with SHA-256 verified backups,
//! running-game guards, anti-cheat awareness, and 1-click restore / re-apply.

mod journal;
pub mod pattern;

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use anyhow::{Result, bail};
use irori_core::{GameId, GameInfo};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::Svc;
use crate::reshade::anticheat_of;

pub use pattern::{
    AspectBase, HexMatch, HexPattern, HexScanResult, MAX_PREVIEW_MATCHES, MAX_SCAN_FILE_BYTES,
    format_hex_bytes, parse_hex_pattern, parse_offset,
};

/// Single-operation-per-game lock so concurrent UI actions cannot race on disk.
static BUSY: Lazy<Mutex<HashSet<String>>> = Lazy::new(Default::default);

struct Busy(String);

impl Busy {
    fn take(id: &GameId) -> Result<Self> {
        let key = id.key();
        if !BUSY.lock().insert(key.clone()) {
            bail!("Another hex patch operation is already running for this game");
        }
        Ok(Self(key))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.lock().remove(&self.0);
    }
}

/// Whether `Hex patches` is available for this game: any locally installed game
/// (Steam or non-Steam, Windows or native).
pub fn supports_hex_patches(game: &GameInfo) -> bool {
    game.is_installed && game.install_path().is_some()
}

/// Mode describing how a patch locates the bytes to modify.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HexPatchMode {
    FindReplace { find: String, replace: String },
    AtOffset { offset: u64, replace: String },
}

/// One recorded patch applied to a file, stored in the backup journal so it can
/// be inspected or re-applied after a game update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexPatchRecord {
    pub id: String,
    pub label: String,
    pub mode: HexPatchMode,
    pub offsets: Vec<u64>,
    pub applied_at: String,
}

/// Live comparison between the file on disk and its backup journal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HexBackupState {
    Untouched,
    BackedUp,
    ModifiedExternally,
}

/// Persisted journal entry for one patched binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexFileEntry {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub backup_file: String,
    pub original_sha256: String,
    pub patched_sha256: String,
    pub patches: Vec<HexPatchRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct HexManifest {
    version: u32,
    entries: Vec<HexFileEntry>,
}

/// Live status of one backed-up file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexFileStatus {
    pub entry: HexFileEntry,
    pub state: HexBackupState,
    pub backup_exists: bool,
}

/// Candidate `.exe` / `.dll` / native binary discovered inside a game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexCandidateBinary {
    pub path: PathBuf,
    pub rel_path: String,
    pub size_bytes: u64,
    pub recommended: bool,
}

/// Full snapshot shown by the `Hex patches` panel for a game.
#[derive(Debug, Clone)]
pub struct HexGameStatus {
    pub game_root: PathBuf,
    pub candidates: Vec<HexCandidateBinary>,
    pub entries: Vec<HexFileStatus>,
    pub anticheat: Vec<String>,
}

/// Request to apply a patch to `target`.
#[derive(Debug, Clone)]
pub struct HexApplyRequest {
    pub target: PathBuf,
    pub label: String,
    pub mode: HexPatchMode,
    /// Specific match offsets to apply in `FindReplace` mode; empty means apply
    /// to every match found in the file.
    pub selected_offsets: Vec<u64>,
}

/// Outcome of re-applying saved patch recipes after a game update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexReapplyReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

use journal::{
    apply_patch_in, backup_dir_for, compute_entry_status, discover_candidates, load_manifest,
    reapply_file_in, restore_file_in, save_manifest, validate_target_inside_root,
};

/// Default byte window read when previewing an offset before replacement bytes are entered.
pub const DEFAULT_OFFSET_PREVIEW_BYTES: usize = 8;

/// Compute the byte length to inspect at `offset` given an optional replacement pattern.
pub(crate) fn preview_offset_len(
    path: &std::path::Path,
    offset: u64,
    replace: &str,
) -> Result<usize> {
    if !replace.trim().is_empty() {
        return Ok(parse_hex_pattern(replace)?.len());
    }
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let remaining = size.saturating_sub(offset);
    if remaining == 0 {
        // Let `pattern::preview_offset` return the canonical EOF error.
        return Ok(1);
    }
    Ok(remaining.min(DEFAULT_OFFSET_PREVIEW_BYTES as u64) as usize)
}

impl Svc {
    fn hex_patch_game_root(&self, id: &GameId) -> Result<(std::sync::Arc<GameInfo>, PathBuf)> {
        let game = self.installed_game(id)?;
        let Some(root) = game.install_path() else {
            bail!("This game does not have a local install folder");
        };
        Ok((game, root))
    }

    fn ensure_not_running(&self, id: &GameId) -> Result<()> {
        if self.is_running(id) {
            bail!("Close the game before patching or restoring its files");
        }
        Ok(())
    }

    /// Inspect candidate binaries, existing backups, and anti-cheat status for a game.
    pub async fn hex_patch_status(&self, id: &GameId) -> Result<HexGameStatus> {
        let (game, game_root) = self.hex_patch_game_root(id)?;
        let configured = self.configured_exe(id, &game);
        let backup_dir = backup_dir_for(id);
        let ac_future = anticheat_of(&game);
        let root_clone = game_root.clone();
        let disk_task = irori_core::task::spawn_blocking(move || -> Result<_> {
            let candidates = discover_candidates(&root_clone, configured.as_deref());
            let manifest = load_manifest(&backup_dir)?;
            let entries = manifest
                .entries
                .into_iter()
                .map(|e| compute_entry_status(&backup_dir, e))
                .collect();
            Ok((candidates, entries))
        });
        let (anticheat, disk_res) = tokio::join!(ac_future, disk_task);
        let (candidates, entries) = disk_res??;
        Ok(HexGameStatus {
            game_root,
            candidates,
            entries,
            anticheat,
        })
    }

    /// Scan `target` for `find` pattern off the UI thread.
    pub async fn hex_patch_scan(
        &self,
        id: &GameId,
        target: PathBuf,
        find: String,
    ) -> Result<HexScanResult> {
        let (_, game_root) = self.hex_patch_game_root(id)?;
        irori_core::task::spawn_blocking(move || {
            let (canon, _) = validate_target_inside_root(&game_root, &target)?;
            let pat = parse_hex_pattern(&find)?;
            pattern::scan_file(&canon, &pat)
        })
        .await?
    }

    /// Preview current bytes at a hexadecimal offset inside `target`.
    /// When `replace` is empty, reads up to `DEFAULT_OFFSET_PREVIEW_BYTES` bytes.
    pub async fn hex_patch_preview_offset(
        &self,
        id: &GameId,
        target: PathBuf,
        offset_hex: String,
        replace: String,
    ) -> Result<HexMatch> {
        let (_, game_root) = self.hex_patch_game_root(id)?;
        irori_core::task::spawn_blocking(move || {
            let (canon, _) = validate_target_inside_root(&game_root, &target)?;
            let offset = parse_offset(&offset_hex)?;
            let len = preview_offset_len(&canon, offset, &replace)?;
            pattern::preview_offset(&canon, offset, len)
        })
        .await?
    }

    /// Apply a hex patch atomically, creating a SHA-256 backup of the original first.
    pub async fn hex_patch_apply(
        &self,
        id: &GameId,
        req: HexApplyRequest,
    ) -> Result<HexFileStatus> {
        self.ensure_not_running(id)?;
        let _busy = Busy::take(id)?;
        let (_, game_root) = self.hex_patch_game_root(id)?;
        let backup_dir = backup_dir_for(id);
        irori_core::task::spawn_blocking(move || apply_patch_in(&backup_dir, &game_root, &req))
            .await?
    }

    /// Restore a single patched file from its SHA-256 verified backup.
    pub async fn hex_patch_restore(&self, id: &GameId, target: PathBuf) -> Result<()> {
        self.ensure_not_running(id)?;
        let _busy = Busy::take(id)?;
        let (_, game_root) = self.hex_patch_game_root(id)?;
        let backup_dir = backup_dir_for(id);
        irori_core::task::spawn_blocking(move || restore_file_in(&backup_dir, &game_root, &target))
            .await?
    }

    /// Restore only the files still matching the recorded edits. A store update
    /// is never a request to install an earlier build of the game.
    pub async fn hex_patch_restore_all(&self, id: &GameId) -> Result<usize> {
        self.ensure_not_running(id)?;
        let _busy = Busy::take(id)?;
        let (_, game_root) = self.hex_patch_game_root(id)?;
        let backup_dir = backup_dir_for(id);
        irori_core::task::spawn_blocking(move || -> Result<usize> {
            let manifest = load_manifest(&backup_dir)?;
            let mut restored = 0usize;
            for entry in manifest.entries {
                let live = compute_entry_status(&backup_dir, entry);
                if live.state != HexBackupState::BackedUp || !live.backup_exists {
                    continue;
                }
                restore_file_in(&backup_dir, &game_root, &live.entry.abs_path)?;
                restored += 1;
            }
            Ok(restored)
        })
        .await?
    }

    /// Re-apply saved `FindReplace` patches onto a binary updated by the store.
    pub async fn hex_patch_reapply(
        &self,
        id: &GameId,
        target: PathBuf,
    ) -> Result<HexReapplyReport> {
        self.ensure_not_running(id)?;
        let _busy = Busy::take(id)?;
        let (_, game_root) = self.hex_patch_game_root(id)?;
        let backup_dir = backup_dir_for(id);
        irori_core::task::spawn_blocking(move || reapply_file_in(&backup_dir, &game_root, &target))
            .await?
    }

    /// Discard a stale backup journal entry after an external update if the user
    /// chooses to keep the updated binary untouched.
    pub async fn hex_patch_dismiss_external(&self, id: &GameId, target: PathBuf) -> Result<()> {
        let _busy = Busy::take(id)?;
        let (_, game_root) = self.hex_patch_game_root(id)?;
        let backup_dir = backup_dir_for(id);
        irori_core::task::spawn_blocking(move || -> Result<()> {
            let (canon, rel) = validate_target_inside_root(&game_root, &target)?;
            let mut manifest = load_manifest(&backup_dir)?;
            if let Some(ix) = manifest
                .entries
                .iter()
                .position(|e| e.rel_path == rel || e.abs_path == canon)
            {
                let removed = manifest.entries.remove(ix);
                let live = compute_entry_status(&backup_dir, removed);
                if live.state != HexBackupState::ModifiedExternally {
                    bail!("This file no longer has an external update");
                }
                save_manifest(&backup_dir, &manifest)?;
                journal::remove_unused_backup(&backup_dir, &manifest, &live.entry.backup_file);
            }
            Ok(())
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_apply_restore_and_external_update_reapply_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let game_root = tmp.path().join("game");
        let backup_dir = tmp.path().join("backups");
        fs::create_dir_all(&game_root).unwrap();

        let exe = game_root.join("Game-Win64-Shipping.exe");
        let mut orig = vec![0x00u8; 128];
        // Embed 16:9 float32 (39 8E E3 3F) at offset 32.
        orig[32..36].copy_from_slice(&[0x39, 0x8E, 0xE3, 0x3F]);
        fs::write(&exe, &orig).unwrap();
        let orig_sha = pattern::sha256_file(&exe).unwrap();

        // Apply 21:9 3440x1440 patch.
        let status = apply_patch_in(
            &backup_dir,
            &game_root,
            &HexApplyRequest {
                target: exe.clone(),
                label: "21:9 (3440x1440)".into(),
                mode: HexPatchMode::FindReplace {
                    find: "39 8E E3 3F".into(),
                    replace: "8E E3 18 40".into(),
                },
                selected_offsets: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(status.state, HexBackupState::BackedUp);
        assert!(status.backup_exists);
        assert_eq!(status.entry.original_sha256, orig_sha);
        assert_eq!(&fs::read(&exe).unwrap()[32..36], &[0x8E, 0xE3, 0x18, 0x40]);

        // Simulate a game update shifting the float to offset 64.
        let mut updated = vec![0xAAu8; 128];
        updated[64..68].copy_from_slice(&[0x39, 0x8E, 0xE3, 0x3F]);
        fs::write(&exe, &updated).unwrap();
        let updated_sha = pattern::sha256_file(&exe).unwrap();

        let loaded = load_manifest(&backup_dir).unwrap();
        let live = compute_entry_status(&backup_dir, loaded.entries[0].clone());
        assert_eq!(live.state, HexBackupState::ModifiedExternally);

        // 1-click re-apply updates the backup to the new original and patches offset 64.
        let report = reapply_file_in(&backup_dir, &game_root, &exe).unwrap();
        assert_eq!(report.applied, 1);
        assert!(report.skipped.is_empty());
        assert_eq!(&fs::read(&exe).unwrap()[64..68], &[0x8E, 0xE3, 0x18, 0x40]);

        // 1-click restore returns exact byte-for-byte updated original.
        restore_file_in(&backup_dir, &game_root, &exe).unwrap();
        assert_eq!(pattern::sha256_file(&exe).unwrap(), updated_sha);
        assert!(load_manifest(&backup_dir).unwrap().entries.is_empty());
    }

    #[test]
    fn rejects_patch_outside_game_root_and_length_mismatch() {
        let tmp = tempfile::tempdir().unwrap();
        let game_root = tmp.path().join("game");
        let outside = tmp.path().join("outside.exe");
        let backup_dir = tmp.path().join("backups");
        fs::create_dir_all(&game_root).unwrap();
        fs::write(&outside, [0x39, 0x8E, 0xE3, 0x3F]).unwrap();

        let err = apply_patch_in(
            &backup_dir,
            &game_root,
            &HexApplyRequest {
                target: outside,
                label: "bad".into(),
                mode: HexPatchMode::FindReplace {
                    find: "39 8E E3 3F".into(),
                    replace: "8E E3 18 40".into(),
                },
                selected_offsets: Vec::new(),
            },
        );
        assert!(err.is_err());

        let inside = game_root.join("ok.exe");
        fs::write(&inside, [0x39, 0x8E, 0xE3, 0x3F]).unwrap();
        let mismatch = apply_patch_in(
            &backup_dir,
            &game_root,
            &HexApplyRequest {
                target: inside,
                label: "mismatch".into(),
                mode: HexPatchMode::FindReplace {
                    find: "39 8E E3 3F".into(),
                    replace: "8E E3".into(),
                },
                selected_offsets: Vec::new(),
            },
        );
        assert!(mismatch.is_err());
    }

    #[test]
    fn preview_offset_len_defaults_to_8_bytes_and_clamps_near_eof() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin.exe");
        fs::write(&bin, vec![0xAAu8; 20]).unwrap();

        assert_eq!(
            preview_offset_len(&bin, 0, "").unwrap(),
            DEFAULT_OFFSET_PREVIEW_BYTES
        );
        assert_eq!(preview_offset_len(&bin, 17, "   ").unwrap(), 3);
        assert_eq!(preview_offset_len(&bin, 0, "39 8E E3 3F").unwrap(), 4);
    }
    #[test]
    fn hex_review_unmatched_reapply_preserves_history() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("backups");
        let game = root.path().join("game");
        fs::create_dir(&game).unwrap();
        let target = game.join("Sample.exe");
        fs::write(&target, [0x11, 0x22, 0x33]).unwrap();
        let req = HexApplyRequest {
            target: target.clone(),
            label: "Sample".into(),
            selected_offsets: vec![0],
            mode: HexPatchMode::FindReplace {
                find: "11 22".into(),
                replace: "33 44".into(),
            },
        };
        let old = apply_patch_in(&dir, &game, &req).unwrap();
        fs::write(&target, b"store update").unwrap();
        let summary = reapply_file_in(&dir, &game, &target).unwrap();
        assert_eq!(summary.applied, 0);
        assert_eq!(summary.skipped.len(), 1);
        assert_eq!(fs::read(&target).unwrap(), b"store update");
        assert_eq!(
            load_manifest(&dir).unwrap().entries,
            vec![old.entry.clone()]
        );
        assert!(dir.join(old.entry.backup_file).is_file());
    }
}
